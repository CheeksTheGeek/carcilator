// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! SuperSpeed Inter-Chip (SSIC, "Inter-Chip Supplement to the USB Revision 3.0 Specification", revision 1.02, 2014-05-19). SSIC runs the USB 3.0 link and protocol layers over the MIPI M-PHY;
//! the physical layer, the M-PHY attribute tables and the HS-BURST symbol mapping are M-PHY and PHY Adapter business (`docs/ref/usb3/ssic.md` lists every section and what is modelled).
//! What the supplement specifies as a digital protocol of its own is the Remote Register Access Protocol (RRAP, section 2.5.2): the 32-bit command / response packets a downstream port
//! (Master) and an upstream port (Target) exchange in PWM-BURST to configure the M-PHY, with odd parity, reserved bits, and the response times of Table 2-6. This module is the packet codec,
//! a register-file Target (the reset and reserved-register behaviour of Table 2-5) and `RrapChecker`, the rules `SSIC-1 .. SSIC-6`.

use periph::{rule_enum, Violation};

rule_enum! {
    /// An SSIC rule (RRAP, section 2.5.2 and Tables 2-5, 2-6 of the supplement).
    pub enum SsicRule {
        Parity => ("SSIC-1", "SSIC 2.5.2 (Figure 2-1)", "the P bit of an RRAP packet makes the parity of the entire 32-bit packet odd"),
        Reserved => ("SSIC-2", "SSIC 2.5.2 (Figure 2-1)", "the Rsvd fields of an RRAP packet are zero"),
        Pairing => ("SSIC-3", "SSIC 2.5.2", "a Target answers a Write Command with a Write Response and a Read Command with a Read Response, one response per command, and sends no response to a command that has not been received (with valid parity)"),
        TargetTime => ("SSIC-4", "SSIC 2.5.2, 2.5.4 Table 2-6 (tRRAPTargetResponse 50 ms)", "a Target transmits the response within tRRAPTargetResponse (50 ms) of receiving a Command whose parity is valid, writes to reserved and no-effect registers included"),
        MasterWait => ("SSIC-5", "SSIC 2.5.2, 2.5.4 Table 2-6 (tRRAPInitiatorResponse 60 ms)", "a Master issues no Command and does not retry one before the Target's Response or tRRAPInitiatorResponse (60 ms) after the Command"),
        ReservedRegs => ("SSIC-6", "SSIC 2.5.2 Table 2-5", "a Read Response from a reserved register (UpperAddr 6H .. DH, 4H / 05H .. FEH, 5H / 01H .. FFH) returns zero"),
    }
}

/// tRRAPTargetResponse (Table 2-6), ps.
pub const T_TARGET_RESPONSE_PS: u64 = 50_000_000_000;
/// tRRAPInitiatorResponse (Table 2-6), ps.
pub const T_INITIATOR_RESPONSE_PS: u64 = 60_000_000_000;

/// The four RRAP packet types (the two low bits of byte 0, Figure 2-1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    WriteCmd = 0,
    WriteRsp = 1,
    ReadCmd = 2,
    ReadRsp = 3,
}

/// An RRAP packet. Bit layout (**read from the figure of the extract, whose columns give the byte and the field order; the field extents inside a byte are inferred**): byte 3 bit 7 = P, bits 6..0
/// reserved; byte 2 = Data; byte 1 = LowerAddr; byte 0 bits 7..4 = UpperAddr, bits 3..2 reserved, bits 1..0 the type. A Write Response carries no Data / address (all reserved but P and the type); a
/// Read Command no Data; a Read Response only Data.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Packet {
    pub kind: Kind,
    pub data: u8,
    pub lower: u8,
    pub upper: u8,
}

/// The odd-parity bit for the other 31 bits of `w`.
pub fn parity_bit(w: u32) -> u32 {
    ((w & 0x7fff_ffff).count_ones() & 1) ^ 1
}

impl Packet {
    /// The 32 bits a transmitter sends (reserved bits zero, P giving odd parity).
    pub fn encode(&self) -> u32 {
        let mut w = self.kind as u32;
        match self.kind {
            Kind::WriteCmd => w |= (u32::from(self.data) << 16) | (u32::from(self.lower) << 8) | (u32::from(self.upper & 15) << 4),
            Kind::ReadCmd => w |= (u32::from(self.lower) << 8) | (u32::from(self.upper & 15) << 4),
            Kind::ReadRsp => w |= u32::from(self.data) << 16,
            Kind::WriteRsp => {}
        }
        w | (parity_bit(w) << 31)
    }
    /// The packet a word is, and whether its parity and reserved bits are as the supplement says.
    pub fn decode(w: u32) -> (Packet, bool, bool) {
        let kind = match w & 3 {
            0 => Kind::WriteCmd,
            1 => Kind::WriteRsp,
            2 => Kind::ReadCmd,
            _ => Kind::ReadRsp,
        };
        let p = Packet { kind, data: (w >> 16) as u8, lower: (w >> 8) as u8, upper: ((w >> 4) & 15) as u8 };
        let parity_ok = w.count_ones() & 1 == 1;
        let used = p.encode() & 0x7fff_ffff;
        let rsvd_ok = w & 0x7fff_ffff == used;
        (p, parity_ok, rsvd_ok)
    }
}

/// Is (UpperAddr, LowerAddr) a reserved register of Table 2-5 (writes ignored, reads return zero)?
pub fn reserved_register(upper: u8, lower: u8) -> bool {
    match upper {
        4 => (5..=0xfe).contains(&lower),
        5 => lower >= 1,
        6..=0xd => true,
        _ => false,
    }
}

/// A Target's register file: the registers of PAIR0..3 (`0x0..0x3`, 256 each, written into a shadow bank), DSP_DISCONNECT (4H / 00H), PAIR_CAPABILITY (5H / 00H), the vendor space (FH) and the
/// reserved addresses; a response is made for every command received with valid parity.
pub struct Target {
    regs: std::collections::BTreeMap<(u8, u8), u8>,
}

impl Default for Target {
    fn default() -> Self {
        Target { regs: std::collections::BTreeMap::new() }
    }
}

impl Target {
    /// The response to a command (`None` for a response packet, which a Target does not answer).
    pub fn respond(&mut self, cmd: &Packet) -> Option<Packet> {
        match cmd.kind {
            Kind::WriteCmd => {
                if !reserved_register(cmd.upper, cmd.lower) && cmd.upper != 0xe {
                    self.regs.insert((cmd.upper, cmd.lower), cmd.data);
                }
                Some(Packet { kind: Kind::WriteRsp, data: 0, lower: 0, upper: 0 })
            }
            Kind::ReadCmd => {
                let d = if reserved_register(cmd.upper, cmd.lower) { 0 } else { self.regs.get(&(cmd.upper, cmd.lower)).copied().unwrap_or(0) };
                Some(Packet { kind: Kind::ReadRsp, data: d, lower: 0, upper: 0 })
            }
            _ => None,
        }
    }
}

/// Rules `SSIC-1 .. SSIC-6` over the packets seen on the PWM-BURST line of one PAIR: `master` / `target` give the direction.
pub struct RrapChecker {
    pub v: Vec<Violation<SsicRule>>,
    /// The Command the Target has not answered (packet, time) and whether its parity was valid.
    open: Option<(Packet, u64, bool)>,
    /// The time of the last Command the Master sent (for the retry rule).
    last_cmd: Option<u64>,
}

impl Default for RrapChecker {
    fn default() -> Self {
        RrapChecker::new()
    }
}

impl RrapChecker {
    pub fn new() -> RrapChecker {
        RrapChecker { v: Vec::new(), open: None, last_cmd: None }
    }
    pub fn rule_set(&self) -> Vec<&'static str> {
        let mut s: Vec<&'static str> = self.v.iter().map(|v| v.rule.id()).collect();
        s.sort_unstable();
        s.dedup();
        s
    }
    fn flag(&mut self, rule: SsicRule, t: u64, msg: String) {
        self.v.push(Violation { rule, t, msg });
    }
    /// A word the Master sent at `t` (ps).
    pub fn master(&mut self, t: u64, w: u32) {
        let (p, parity_ok, rsvd_ok) = Packet::decode(w);
        if !parity_ok {
            self.flag(SsicRule::Parity, t, format!("Master packet {w:08x} has even parity"));
        }
        if !rsvd_ok {
            self.flag(SsicRule::Reserved, t, format!("Master packet {w:08x} has reserved bits set"));
        }
        if matches!(p.kind, Kind::WriteRsp | Kind::ReadRsp) {
            self.flag(SsicRule::Pairing, t, "the Master sent a response packet".into());
            return;
        }
        if let Some(l) = self.last_cmd {
            if self.open.is_some() && t < l + T_INITIATOR_RESPONSE_PS {
                self.flag(SsicRule::MasterWait, t, format!("a Command {} ms after the previous one, which no Response answered", (t - l) / 1_000_000_000));
            }
        }
        if let Some((cmd, t0, true)) = self.open {
            if t > t0 + T_TARGET_RESPONSE_PS {
                self.flag(SsicRule::TargetTime, t, format!("no response {} ms after a {:?}", (t - t0) / 1_000_000_000, cmd.kind));
            }
        }
        self.last_cmd = Some(t);
        self.open = Some((p, t, parity_ok));
    }
    /// A word the Target sent at `t` (ps).
    pub fn target(&mut self, t: u64, w: u32) {
        let (p, parity_ok, rsvd_ok) = Packet::decode(w);
        if !parity_ok {
            self.flag(SsicRule::Parity, t, format!("Target packet {w:08x} has even parity"));
        }
        if !rsvd_ok {
            self.flag(SsicRule::Reserved, t, format!("Target packet {w:08x} has reserved bits set"));
        }
        let Some((cmd, t0, cmd_parity_ok)) = self.open.take() else {
            self.flag(SsicRule::Pairing, t, "a response without a Command".into());
            return;
        };
        if !cmd_parity_ok {
            self.flag(SsicRule::Pairing, t, "a response to a Command whose parity was invalid".into());
            return;
        }
        let want = if cmd.kind == Kind::WriteCmd { Kind::WriteRsp } else { Kind::ReadRsp };
        if p.kind != want {
            self.flag(SsicRule::Pairing, t, format!("{:?} answers a {:?}", p.kind, cmd.kind));
        }
        if t > t0 + T_TARGET_RESPONSE_PS {
            self.flag(SsicRule::TargetTime, t, format!("response {} ms after the Command", (t - t0) / 1_000_000_000));
        }
        if cmd.kind == Kind::ReadCmd && reserved_register(cmd.upper, cmd.lower) && p.kind == Kind::ReadRsp && p.data != 0 {
            self.flag(SsicRule::ReservedRegs, t, format!("a read of reserved register {:x}H / {:02x}H returned {:02x}H", cmd.upper, cmd.lower, p.data));
        }
    }
    /// Time has reached `t`: a Command the Target must have answered by now.
    pub fn advance(&mut self, t: u64) {
        if let Some((cmd, t0, true)) = self.open {
            if t > t0 + T_TARGET_RESPONSE_PS {
                self.flag(SsicRule::TargetTime, t, format!("no response {} ms after a {:?}", (t - t0) / 1_000_000_000, cmd.kind));
                self.open = None;
            }
        }
    }
}

/// Link layer timing parameters of SSIC (Table 3-2), in ps: name, min, max (0 = none).
pub const LINK_TIMERS: &[(&str, u64, u64)] = &[
    ("PENDING_HP_TIMER", 0, 100_000_000),
    ("PM_LC_TIMER", 0, 100_000_000),
    ("PM_ENTRY_TIMER", 0, 120_000_000),
    ("tRetrain", 40_000_000, 50_000_000),
    ("tResetDIFN", 60_000_000_000, 80_000_000_000),
    ("tPollingSTALLResidency", 0, 40_000_000_000),
    ("tPollingActiveTimeout", 0, 58_000_000_000),
    ("tPortConfiguration", 0, 110_000_000),
];

/// The `Timing` of a SuperSpeed port with the SSIC values of Table 3-2 where the models have the timer (PENDING_HP_TIMER, PM_LC_TIMER, PM_ENTRY_TIMER, tPollingActiveTimeout; the Polling.STALL
/// residency, tRetrain and the HS-BURST entry belong to the M-PHY mapping of the LTSSM, which is not modelled; tPortConfiguration is the checker's `portcap_timeout`).
pub fn ssic_timing() -> crate::mac::Timing {
    let t = crate::mac::Timing::default();
    crate::mac::Timing { pending_hp: crate::mac::us2(100), pm_lc: crate::mac::us2(100), pm_entry: crate::mac::us2(120), active_timeout: crate::mac::ms2(58), ..t }
}

/// What a section of the supplement is to the models.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    /// Modelled here: the RRAP codec, Target and checker (`SSIC-n`) and the Table 3-2 timers.
    Modelled,
    /// The USB 3.x model or rule applies unchanged (the supplement says "as in [USB 3.0]" or changes nothing a pin shows).
    Reused,
    /// Digital and specified, not modelled: the reason is the note.
    Gap,
    /// M-PHY / PHY Adapter business: electrical, M-PHY attributes and states, or the symbol mapping onto the M-PHY; no digital behaviour of USB links to check.
    Mphy,
    /// Informative (overview, terminology, figures).
    Info,
}

pub struct Section {
    pub key: &'static str,
    pub title: &'static str,
    pub class: Class,
    pub rules: &'static [&'static str],
    pub note: &'static str,
}

macro_rules! sec {
    ($k:expr, $t:expr, $c:expr, [$($r:expr),*], $n:expr) => {
        Section { key: $k, title: $t, class: $c, rules: &[$($r),*], note: $n }
    };
}

/// Every numbered section of the supplement (the dotted headings are checked against the extract by `tests/ssic.rs`).
pub const SECTIONS: &[Section] = &[
    sec!("1", "Introduction", Class::Info, [], "overview of SSIC, M-PHY as the physical layer, hubs out of scope"),
    sec!("1.1", "SSIC Significant Features", Class::Info, [], "feature summary"),
    sec!("1.2", "SSIC and Standard SuperSpeed Comparison", Class::Info, [], "what changes against SuperSpeed: physical layer, link training mapping, RRAP"),
    sec!("1.3", "Related Documents", Class::Info, [], "references"),
    sec!("1.4", "Terminology", Class::Info, [], "shall / should"),
    sec!("1.5", "Acronyms and Terms", Class::Info, [], "definitions"),
    sec!("2", "M-PHY Configuration", Class::Mphy, [], "chapter heading"),
    sec!("2.1", "M-PHY for SSIC Overview", Class::Mphy, [], "M-PHY features, LANE / SUB-LINK / LINK architecture"),
    sec!("2.1.1", "M-PHY Architecture and the Definition of PAIRs", Class::Mphy, [], "a PAIR is the M-TX / M-RX LANE pair of one direction pair; PAIR0 carries the configuration traffic; no USB link behaviour"),
    sec!("2.2", "M-PHY MODULE Capabilities", Class::Mphy, [], "profiles SSIC-Ggr-Ll, multi-LANE capabilities, Tables 2-1 .. 2-3 of M-TX / M-RX capability attributes: values of M-PHY attributes, electrical"),
    sec!("2.2.1", "Profile Definitions", Class::Mphy, [], "HS-GEAR 1 / 2, series A / B, 1 / 2 / 4 lanes: the speed is carried at the link layer by the Port Capability LMP (4.1)"),
    sec!("2.2.2", "Multi-LANE Capabilities", Class::Mphy, [], "LANE-to-LANE skew by MK0, Table 2-1: PHY parameters (the USB 3.x lane layer models Gen 1x2 skew, rule U3-W1; x4 is not modelled)"),
    sec!("2.2.3", "M-TX and M-RX Capabilities", Class::Mphy, [], "Tables 2-2, 2-3: M-PHY capability attribute values"),
    sec!("2.3", "M-PHY Configuration Attributes", Class::Mphy, [], "Table 2-4: M-PHY TX configuration attributes"),
    sec!("2.4", "M-PHY State Machine", Class::Mphy, [], "the Type-I M-PHY state machine (LS-MODE, HS-BURST, STALL, SLEEP, HIBERN8): states of the PHY, observable at the RMMI and the line, not at PIPE"),
    sec!("2.5", "LS-MODE Support", Class::Gap, [], "PWM-BURST mode and its use for RRAP; the M-PHY burst mechanics are M-PHY"),
    sec!("2.5.1", "PWM-BURST Entry in Rx.Detect", Class::Gap, [], "the order in which DSP and USP start PWM-BURST on PAIR0 and the other PAIRs' SLEEP state: M-PHY state transitions of the PHY Adapter, no pin of the models carries them"),
    sec!("2.5.2", "Remote Register Access Protocol (RRAP)", Class::Modelled, ["SSIC-1", "SSIC-2", "SSIC-3", "SSIC-4", "SSIC-5", "SSIC-6"], "Figure 2-1 packets, parity, reserved fields, response pairing and the Table 2-5 address map (reserved registers); the field extents inside a byte are inferred from the text figure"),
    sec!("2.5.3", "PWM-BURST Closure", Class::Gap, [], "the closure sequence and the re-configuration trigger (RCT) applying the shadow bank: M-PHY configuration state, not a USB packet exchange"),
    sec!("2.5.4", "RRAP Timing Parameters", Class::Modelled, ["SSIC-4", "SSIC-5"], "Table 2-6: tRRAPTargetResponse 50 ms, tRRAPInitiatorResponse 60 ms"),
    sec!("3", "Link Layer", Class::Reused, [], "chapter heading: the USB 3.0 link layer over the M-PHY, with the changes of 3.1 .. 3.8"),
    sec!("3.1", "Bit and Byte Ordering", Class::Mphy, [], "big-endian bit order and byte-to-LANE mapping of 1, 2 and 4 LANEs (Figures 3-1 .. 3-4): the PHY Adapter's serialisation; the two-lane striping of the Gen 1x2 model is the same mapping"),
    sec!("3.2", "Logical Idle and FLR non-insertion", Class::Reused, ["U3-C2"], "Logical Idle is D0.0 scrambled whenever no packet is sent (U3-C2); no FLR is inserted in HS-BURST (an M-PHY symbol)"),
    sec!("3.3", "Line Coding", Class::Mphy, [], "Table 3-1: the SuperSpeed K symbols map to M-PHY markers (MK0, FLR for SKP, a different K code for SDP); a PHY Adapter mapping below PIPE"),
    sec!("3.4", "Clock Compensation", Class::Gap, ["U3-C4", "U3-C7"], "the SKP rules for 1, 2 and 4 LANEs (the same count on every lane, Y/354 per lane): x1 and x2 are the Gen 1 rules U3-C4 / U3-C7 of the models; x4 is not modelled"),
    sec!("3.5", "Data Scrambling", Class::Reused, ["U3-C2", "U3-W3"], "per-lane scrambling with the Gen 1 LFSR, MK0 resetting it: the Gen 1x2 lane layer (U3-W3); the MK0 reset is the M-PHY marker"),
    sec!("3.6", "PowerOn Reset and Inband Reset", Class::Reused, [], "chapter heading"),
    sec!("3.6.1", "PowerOn Reset", Class::Gap, [], "the LTSSM enters Rx.Detect on PowerOn Reset and the modules the M-PHY DISABLED state: a power-on input of the PHY Adapter"),
    sec!("3.6.2", "Inband Reset (Hot Reset and Warm Reset)", Class::Reused, ["U3-T4", "U3-P10", "U3-P11"], "Hot Reset and Warm Reset keep the USB 3.0 meaning"),
    sec!("3.6.2.1", "Hot Reset", Class::Reused, ["U3-T4"], "TS2 ordered sets with the Reset bit, as USB 3.0 (U3-T4); a failed Hot Reset escalates to Warm Reset"),
    sec!("3.6.2.2", "Warm Reset", Class::Gap, ["U3-P10"], "signalled by the M-PHY LINE-RESET on PAIR0 after tResetDIFN (60 .. 80 ms of DIF-N): the LINE-RESET is an M-PHY line state, not the LFPS of U3-P10"),
    sec!("3.7", "Link Layer Timing Requirements", Class::Modelled, [], "Table 3-2 (`ssic::LINK_TIMERS`, `ssic::ssic_timing`): PENDING_HP_TIMER 100 us, PM_LC_TIMER 100 us, PM_ENTRY_TIMER 120 us, tPollingActiveTimeout 58 ms, tPortConfiguration 110 us in the model timing; tRetrain, tResetDIFN and tPollingSTALLResidency belong to the M-PHY mapping"),
    sec!("3.8", "SSIC Link Training and Status State Machine (LTSSM)", Class::Gap, [], "the SSIC LTSSM (Figure 3-7) is the SuperSpeed LTSSM with SS.Disabled, Rx.Detect (.Reset, .Active, .LS-MODE), Polling (.STALL), U0 with a STALL sub-state, MPHY.TEST: every difference is a mapping onto M-PHY states (HIBERN8, STALL, LS-MODE); the SuperSpeed states are modelled by the Mac"),
    sec!("3.8.1", "SS.Disabled", Class::Gap, [], "the M-PHY DISABLED state; the exit conditions are the USB 3.2 eSS.Disabled ones (U3-P16)"),
    sec!("3.8.1.1", "SS.Disabled Requirements", Class::Mphy, [], "modules in DISABLED"),
    sec!("3.8.1.2", "Exit from SS.Disabled", Class::Gap, ["U3-P16"], "when directed the LTSSM goes to Rx.Detect.Active (the HIBERN8 exit is M-PHY)"),
    sec!("3.8.2", "RX.Detect", Class::Gap, [], "Rx.Detect.Reset / Active / LS-MODE sub-states: DIF-N / DIF-Z detection and HIBERN8 exit are M-PHY line states"),
    sec!("3.8.2.1", "RX.Detect.Reset Requirements", Class::Mphy, [], "RESET, DISABLED state of the RX on all PAIRs"),
    sec!("3.8.2.2", "Exit from RX.Detect.Reset", Class::Mphy, [], "HIBERN8 entry"),
    sec!("3.8.2.3", "RX.Detect.Active Requirements", Class::Mphy, [], "DIF-N driven on all PAIRs, HIBERN8 exit"),
    sec!("3.8.2.4", "Exit from RX.Detect.Active", Class::Mphy, [], "Tactivate before LS-MODE"),
    sec!("3.8.2.5", "RX.Detect.LS-MODE Requirements", Class::Gap, ["SSIC-1"], "RRAP traffic of PWM-BURST (2.5.2)"),
    sec!("3.8.2.6", "Exit from RX.Detect.LS-MODE", Class::Gap, [], "the CONFIGURE_FOR_HS write and the PWM-BURST closure lead to Polling; a TEST_MODE write to MPHY.TEST: RRAP register effects on M-PHY state"),
    sec!("3.8.3", "Polling", Class::Gap, [], "Polling.STALL then Polling.Active / Configuration / Idle with the tRetrain timer: the USB 3.0 Polling sub-states over an HS-BURST that must be trained (M-PHY)"),
    sec!("3.8.3.1.1", "Polling.STALL Requirements", Class::Mphy, [], "M-PHY STALL residency (tPollingSTALLResidency); numbered 3.8.3.1.1 in the supplement"),
    sec!("3.8.3.2", "Exit from Polling.STALL", Class::Mphy, [], "HS-BURST entry"),
    sec!("3.8.3.3", "Polling.Active/Configuration/Idle Requirements", Class::Reused, ["U3-T6"], "no TSEQ and no LFPS handshake; the TS1 / TS2 exchange and the idle symbols are the USB 3.0 ones, tPollingActiveTimeout 58 ms (3.7)"),
    sec!("3.8.4", "U0", Class::Gap, [], "U0 with a STALL sub-state (Figure 3-11): the M-PHY STALL / HS-BURST toggling is below the link layer"),
    sec!("3.8.4.1", "Exit from U0", Class::Gap, [], "the order of PWM-BURST, HIBERN8 and LAU / LPMA steps of a U1 / U2 / U3 entry: M-PHY"),
    sec!("3.8.5", "U1", Class::Reused, [], "chapter"),
    sec!("3.8.5.1", "U1 Requirements", Class::Reused, ["U3-P8", "U3-P9"], "U1 as USB 3.0 (M-TX in STALL)"),
    sec!("3.8.5.2", "Exit from U1", Class::Gap, [], "exit by an M-PHY burst instead of LFPS"),
    sec!("3.8.6", "U2", Class::Reused, [], "chapter"),
    sec!("3.8.6.1", "U2 Requirements", Class::Reused, [], "U2 as USB 3.0 (HIBERN8)"),
    sec!("3.8.6.2", "Exit from U2", Class::Gap, [], "exit through HIBERN8 exit and a burst: M-PHY"),
    sec!("3.8.7", "U3", Class::Reused, [], "chapter"),
    sec!("3.8.7.1", "U3 Requirements", Class::Reused, [], "U3 as USB 3.0"),
    sec!("3.8.7.2", "Exit from U3", Class::Gap, [], "exit through HIBERN8 exit and a burst: M-PHY"),
    sec!("3.8.8", "Recovery", Class::Gap, [], "Recovery with the tRetrain timer over STALL: M-PHY"),
    sec!("3.8.8.1", "Recovery.Active Requirements", Class::Gap, [], "as 3.8.5.2 exit"),
    sec!("3.8.8.2", "Recovery.Active/Configuration/Idle Requirements", Class::Reused, ["U3-T6"], "as Polling.Active / Configuration / Idle (3.8.3.3)"),
    sec!("3.8.9", "Hot Reset", Class::Reused, ["U3-T4"], "implemented as specified in USB 3.0"),
    sec!("3.8.9.1", "Hot Reset Requirements", Class::Reused, ["U3-T4"], "as USB 3.0"),
    sec!("3.8.10", "SS.Inactive", Class::Gap, [], "the error state: the link is non-operational and the PHY issues a LINE-RESET on PAIR0 (M-PHY); the SuperSpeed eSS.Inactive of the Mac is modelled"),
    sec!("3.8.11", "MPHY.TEST", Class::Gap, [], "the M-PHY test state, entered by a TEST_MODE write over RRAP (chapter 6)"),
    sec!("4", "Protocol Layer", Class::Reused, [], "chapter heading: the USB 3.0 protocol layer"),
    sec!("4.1", "Port Capability Link Management Packet (LMP)", Class::Reused, ["U3-N7"], "the link speed field carries the SSIC profile (2.2.1); the LMP format is USB 3.0's"),
    sec!("4.2", "Timing Parameters", Class::Gap, ["U3-X7"], "Table 4-1: tIsochTimestampGranularity and the relaxed ITP timestamp accuracy: the ITP window of the models is the USB 3.2 8 us one (U3-X7)"),
    sec!("5", "Dynamic Attachment and Removal", Class::Gap, [], "chapter heading"),
    sec!("5.1", "Dynamic Attachment and Removal", Class::Gap, [], "disconnect and reconnect signalled with LINE-RESET and the DSP_DISCONNECT register (Table 2-5)"),
    sec!("5.1.1", "USP Disconnect", Class::Gap, [], "an M-PHY LINE-RESET sequence with RRAP (Figure 7-8): M-PHY line states"),
    sec!("5.1.2", "DSP Disconnect", Class::Gap, [], "DSP_DISCONNECT write over RRAP and LINE-RESET (Figure 7-9)"),
    sec!("5.1.3", "Disconnect Timing Parameters", Class::Gap, [], "Table 5-1: timings of the LINE-RESET sequences"),
    sec!("6", "MPHY.TEST", Class::Gap, [], "chapter heading: the test state and its register block, entered by a TEST_MODE write over RRAP"),
    sec!("6.1", "Overview", Class::Gap, [], "MPHY.TEST block, registers behind UpperAddr EH (Table 6-1)"),
    sec!("6.2", "Entering MPHY.TEST", Class::Gap, [], "TEST_MODE write over RRAP from Test Equipment"),
    sec!("6.3", "Loopback Testing", Class::Gap, [], "HS loopback of a PAIR under test with at least one SKP every 354 symbols: the M-PHY lane loopback, not the USB loopback of 7.5.11"),
    sec!("6.4", "Receive Burst Testing", Class::Gap, [], "RX counters of bursts and errors"),
    sec!("6.5", "Tx Compliance Mode", Class::Gap, [], "M-PHY Annex B.1.2 compliance pattern"),
    sec!("6.6", "Analog Loopback Mode", Class::Mphy, [], "analog loopback of the M-RX to the M-TX"),
    sec!("6.7", "MPHY.TEST Block Registers", Class::Gap, [], "Table 6-1: the register map of the test block behind RRAP address EH (reserved writes ignored, reads zero as 2.5.2)"),
    sec!("7", "State Transition Diagrams", Class::Info, [], "chapter heading: informative timelines"),
    sec!("7.1", "SS.DISABLED TO RX.DETECT", Class::Info, [], "informative figure"),
    sec!("7.2", "RX.DETECT TO POLLING", Class::Info, [], "informative figure"),
    sec!("7.3", "POLLING TO U0", Class::Info, [], "informative figure"),
    sec!("7.4", "U0 TO U1", Class::Info, [], "informative figure"),
    sec!("7.5", "U1 TO U0", Class::Info, [], "informative figure"),
    sec!("7.6", "U0 TO U2/U3", Class::Info, [], "informative figure"),
    sec!("7.7", "U2/U3 TO U0", Class::Info, [], "informative figure"),
    sec!("7.8", "USP Disconnect", Class::Info, [], "informative figure"),
    sec!("7.9", "DSP Disconnect", Class::Info, [], "informative figure"),
];
