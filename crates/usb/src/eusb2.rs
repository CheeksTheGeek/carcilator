// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! eUSB2 (Embedded USB2 Physical Layer Supplement to the USB 2.0 Specification, revision 1.2, 2021-12-17), its two ECNs (Native Mode
//! Auto-Resume, Repeater HS SYNC), the USB 2.0 eUSB2 repeater effects ECN, the Double Isochronous IN ECN and the eUSB2 V2.0 supplement
//! (version 1.0, 2024-08): the pin-level single-ended signalling of the eD+ / eD- pair (control messages, XeSE1, Port / Repeater
//! Configuration, the register access protocol, Resume and Remote Wake) as a checker over resolved pin levels with picosecond
//! times, and the high-speed packet forwarding / HSx rules over structured packet events (defined here: the HS differential waveform is
//! not simulated).
//!
//! Units: FS UI = 83.33 ns, LS UI = 666.67 ns, HS UI = 2.0833 ns: all limits are compared with integer arithmetic on thirds of a ps
//! (`w * 3 >= n * UNIT_X3`), so a ps-exact limit test is exact. The control message clock (TCM_CLK, 2 - 3 FS UI) is the unit of TCMB2B.
//! Revisions: [`Ecn::EusbAutoResume`], [`Ecn::EusbHsSync`], [`Ecn::EusbRepeater`], [`Ecn::DoubleIsoIn`], [`Ecn::Eusb2V2`]; the base is eUSB2 1.2.

use crate::rev::{Ecn, Rev};
use crate::{Ps, Violation};
use periph::rule_enum;

pub const NS: Ps = 1_000;
pub const US: Ps = 1_000_000;
pub const MS: Ps = 1_000_000_000;
/// Three times the unit interval in ps.
pub const FS_UI_X3: u64 = 250_000;
pub const LS_UI_X3: u64 = 2_000_000;
pub const HS_UI_X3: u64 = 6_250;

/// `n` FS UI in ps, rounded up (the right value of a minimum limit).
pub fn fs_up(n: u64) -> Ps {
    (n * FS_UI_X3).div_ceil(3)
}
/// `n` FS UI in ps, rounded down (the right value of a maximum limit).
pub fn fs_down(n: u64) -> Ps {
    n * FS_UI_X3 / 3
}
pub fn ls_up(n: u64) -> Ps {
    (n * LS_UI_X3).div_ceil(3)
}
pub fn ls_down(n: u64) -> Ps {
    n * LS_UI_X3 / 3
}
pub fn hs_up(n: u64) -> Ps {
    (n * HS_UI_X3).div_ceil(3)
}
pub fn hs_down(n: u64) -> Ps {
    n * HS_UI_X3 / 3
}

/// `lo <= w <= hi` UI exactly (`unit_x3` = 3 x the unit in ps).
fn in_ui(w: Ps, lo: u64, hi: u64, unit_x3: u64) -> bool {
    u128::from(w) * 3 >= u128::from(lo) * u128::from(unit_x3) && u128::from(w) * 3 <= u128::from(hi) * u128::from(unit_x3)
}
fn ge_ui(w: Ps, n: u64, unit_x3: u64) -> bool {
    u128::from(w) * 3 >= u128::from(n) * u128::from(unit_x3)
}
fn le_ui(w: Ps, n: u64, unit_x3: u64) -> bool {
    u128::from(w) * 3 <= u128::from(n) * u128::from(unit_x3)
}

// Table 7-16
pub const T_CMRETRY: Ps = 10 * US;
pub const T_CM_TD: Ps = 25 * NS;
pub const T_CM_SETUP: Ps = 25 * NS;
pub const T_CM_HOLD: Ps = 25 * NS;
pub const T_STROBE_MIN: Ps = 500 * NS;
pub const T_STROBE_MAX: Ps = 1_500 * NS;
pub const T_XESE1_MIN: Ps = 2 * MS;
pub const T_XESE1_MAX: Ps = 4 * MS;
/// TXeSE1 receive minimum: 0.45 ms. Below it (and above the 8X SCM) an eSE1 is nothing defined.
pub const T_XESE1_RX: Ps = 450 * US;
pub const T_ESE0_DR_LSFS_MIN: Ps = 20 * NS;
pub const T_ESE0_DR_LSFS_MAX: Ps = 70 * NS;
/// USB 2.0 TURSM (7.1.7.7 / 11.9): the hub resumes within 1 ms of a Remote Wake.
pub const T_URSM: Ps = MS;
pub const T_HOST_DISC: Ps = 4 * MS;
pub const T_PR_RESET_MIN: Ps = 64 * US;
pub const T_PR_RESET_MAX: Ps = 128 * US;

rule_enum! {
    /// An eUSB2 rule.
    pub enum EusbRule {
        ScmWidth => ("EUSB-1", "eUSB2 1.2 3.3.8, Table 7-16 (TCM_eSE1_1X 4 - 6 FS UI, TCM_eSE1_8X 32 - 48 FS UI), Table 3-4 note 3", "a control message starts with eSE1 of 4 - 6 FS UI; CM.Test, and CM.Reset after CM.L2 was sent, use 32 - 48 FS UI; any other eSE1 shorter than 0.45 ms is not defined"),
        CmSe0Gap => ("EUSB-2", "eUSB2 1.2 3.3.8, Table 7-16 (TCM_eSE0 4 - 6 FS UI)", "after the start of control message the bus is eSE0 for 4 - 6 FS UI before the first clock"),
        CmClock => ("EUSB-3", "eUSB2 1.2 3.3.8, Figure 3-22, Table 7-16 (TCM_CLK 2 - 3 FS UI, 50 +- 5 percent duty, TD 0 - 25 ns, TSETUP / THOLD 25 ns)", "the CM clock on eD+ has a period of 2 - 3 FS UI and 45 - 55 percent duty, data on eD- changes 0 - 25 ns after the rising edge and is stable 25 ns around the falling edge; a CM has 10 clocks"),
        CmParity => ("EUSB-4", "eUSB2 1.2 3.3.8, Table 3-4", "the 4-bit control message, least significant bit first, is followed by an odd parity bit"),
        CmEncoding => ("EUSB-5", "eUSB2 1.2 Table 3-4, eUSB2 V2.0 Table 2-2", "only CM.FS / CM.L1 (0), CM.L2 (1), CM.Reset (2), CM.Test (7), CM.RAP (15) and, with eUSB2 V2.0, CM.14 are defined; the other encodings are reserved"),
        CmAck => ("EUSB-6", "eUSB2 1.2 3.3.8", "after the parity bit the transmitter drives 0 for two clocks, the receiver answers ACK (1) in the third only if the parity is correct (a peripheral repeater always ACKs) and drives 0 in the fourth"),
        CmB2B => ("EUSB-7", "eUSB2 1.2 3.3.8, 6.1, Table 7-16 (TCMB2B 2 TCM_CLK)", "back to back control messages (and RAP operations) are at least 2 CM clock periods apart, end to start"),
        CmRetry => ("EUSB-8", "eUSB2 1.2 3.3.8.1, Table 7-16 (TCMRETRY 10 us)", "after a NACK eDSPr retries once, at least 10 us after the end of the CM, then issues Port Reset; eUSPr never retries (it issues Port Reset); CM.RAP is exempt"),
        XeSe1Width => ("EUSB-9", "eUSB2 1.2 3.3.9, Table 7-16 (TXeSE1 2 - 4 ms transmit)", "an extended eSE1 (Port Reset, device disconnect announcement) lasts 2 - 4 ms"),
        XeSe1Source => ("EUSB-10", "eUSB2 1.2 3.3.9.1, 3.3.9.2", "a peripheral repeater never transmits XeSE1; eUSPn, eUSPh do not transmit XeSE1 upon power-on (before the port was enabled)"),
        ConfigCmpl => ("EUSB-11", "eUSB2 1.2 3.3.10, Table 7-16 (TCONFIG_CMPL 1 LS UI)", "the initiator of Port / Repeater Configuration ends its logic 1 within 1 LS UI of the acknowledge on the other line"),
        ConfigIdle => ("EUSB-12", "eUSB2 1.2 3.3.9.2, Table 7-16 (TCONFIG_IDLE 1 LS UI)", "after XeSE1 or Port / Repeater Configuration the bus is idle (eSE0) for at least 1 LS UI before the next signalling"),
        Se0Drive => ("EUSB-13", "eUSB2 1.2 3.2.2, 3.2.4, Table 7-16 (TeSE0_DR_LSFS 20 - 70 ns, TeSE0_DR_HS 1 - 4 HS UI)", "a port drives eSE0 actively for 20 - 70 ns (LS / FS) or 1 - 4 HS UI (HS) before releasing the bus to the pull-downs"),
        SoResume => ("EUSB-14", "eUSB2 1.2 3.3.6, 3.3.7, Table 7-16 (TDR_K_eSE1_1X 4 - 6, TDR_K_eSE1_8X 32 - 48 FS UI)", "Resume and Remote Wake start with eSE1 of 4 - 6 FS UI (32 - 48 if CM.L2 was sent) followed immediately by K"),
        Strobe => ("EUSB-15", "eUSB2 1.2 3.3.6.2, 3.3.7, Table 7-16 (TSTROBE 0.5 - 1.5 us)", "a strobe (HS EOResume, EOWake, disconnect report) lasts 0.5 - 1.5 us"),
        AutoResume => ("EUSB-16", "eUSB2 1.2 ECN Native Mode Auto-Resume (3.3.7.1.1), USB 2.0 TURSM", "eDSPn drives Resume K in response to a Remote Wake within 1 ms (TURSM); a host that cannot shall remain in L2 (the base text: may)"),
        HsDisconnect => ("EUSB-17", "eUSB2 1.2 4.2.3.3, Table 7-16 (TDISC_DLY 32 HS UI, THSDISC_eSE1 16 - 50 HS UI)", "a high-speed disconnect report (eSE1) starts at least 32 HS UI after the end of the uSOF and lasts at least 50 HS UI (the receive window maximum; defined here as the transmit minimum)"),
        HsEntry => ("EUSB-18", "eUSB2 1.2 3.3.5.2, 3.3.4.2.2, Table 7-16 (TPR_RESET_FROM_HS 64 - 128 us)", "after CM.FS the strobe from the repeater arrives within the 4 ms HostDisconnect timer and CM.L1 / CM.L2 follows only after it; the peripheral repeater timer expires in 64 - 128 us"),
        NativeCm => ("EUSB-19", "eUSB2 1.2 3.3.8", "in native mode only CM.RAP is used by eDSPn"),
        RapFormat => ("EUSB-20", "eUSB2 1.2 6.1, Figure 6-2", "after CM.RAP: operand (2 bits), address (6), LSB first; write / set / clear: 8 data bits then logic 0 for two clocks; read: 3 - 64 turnaround clocks, S = 1, 8 data bits, 0 for one driven clock"),
        RapDefault => ("EUSB-21", "eUSB2 1.2 6.1", "RAP can only be initiated in Default, before Port / Repeater Configuration"),
        RapData => ("EUSB-22", "eUSB2 1.2 6.2, Table 6-1; eUSB2 V2.0 Table 3-11", "a read returns the value of the register: the last write, with set (OR) and clear (AND NOT) applied; the read-only registers 0 - 3 are not changed by a write"),
        RapRegValue => ("EUSB-23", "eUSB2 V2.0 3.9.2 - 3.9.6, Tables 3-15 - 3-26", "a register is not written a reserved value: Data Rate DS / US in HS1 - HS10 and not 11H, Mode not 3, TP not 6 / 7, Vswing not 6 / 7, CTLE 0 - 8, VGA not 7"),
        HsSyncFwd => ("EUSB-24", "eUSB2 1.2 5.3.4.3 and the ECN Repeater HS SYNC; USB 2.0 eUSB2 repeater effects ECN", "a repeater consumes at most 4 SYNC bits; the first forwarded SYNC bit is a K of any amplitude or UI, or a J of at least a full UI"),
        EopDribble => ("EUSB-25", "eUSB2 1.2 5.3.4.3; USB 2.0 eUSB2 repeater effects ECN", "a repeater adds at most 4 UI of random K / J EOP dribble without SE0; partial UI toggles are allowed by the ECN"),
        DoubleIsoIn => ("EUSB-26", "USB 2.0 Double Isochronous IN ECN (5.9.2.1, 9.6.6)", "a high bandwidth eUSB2 isochronous IN endpoint sends up to 6 transactions per microframe, DATA2 / DATA1 / DATA0 repeating and ending in DATA0, all but the last 1024 bytes, bcdUSB 0220H"),
        HsxSync => ("EUSB-27", "eUSB2 V2.0 3.6.2", "the HSx SYNC is 40 bits: 24 K, seven KJ pairs, two K"),
        HsxScramble => ("EUSB-28", "eUSB2 V2.0 3.6.1", "the bytes after the PID are scrambled with the LFSR G(X) = X16 + X5 + X4 + X3 + 1, seed FFFFh, eight shifts per byte, then bit-stuffed starting at the first J of the SYNC"),
        HsxIpd => ("EUSB-29", "eUSB2 V2.0 3.6.3, Table 3-2", "HSx inter-packet delay is at least 32 bit times in the same and the opposite direction; a response comes within 1920 HS10 bit times"),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sym {
    Idle,
    J,
    K,
    Se0,
}

/// The port that transmits (eUSB2 port names).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// eDSPn (host, native) / eDSPr (host side repeater port)
    Host,
    /// eUSPn (device, native)
    Device,
    /// eUSPh: the host repeater
    HostRepeater,
    /// eDSPp: the peripheral repeater
    PeriphRepeater,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Intent {
    /// the next logic 1 on one line is Port / Repeater Configuration
    Config,
    /// the next pulse on eD+ is a strobe
    Strobe,
    /// the next control message is corrupted on the line (no tx-rule applies to its parity / encoding)
    LineError,
}

#[derive(Clone, Debug, PartialEq)]
pub enum EuEv {
    /// the resolved eD+ / eD- levels from `t`
    Pin { t: Ps, dp: bool, dm: bool },
    Intent { t: Ps, what: Intent },
    /// an active eSE0 drive (`hs` high-speed timing) from `t` while `on`
    Se0Drive { t: Ps, on: bool, hs: bool },
    /// the XeSE1 that starts at (or after) `t` is transmitted by `role`
    XeSource { t: Ps, role: Role },
    /// the host detected a Remote Wake
    RemoteWake { t: Ps },
    /// Resume K starts; `response`: in response to the Remote Wake
    ResumeStart { t: Ps, response: bool },
    /// the host cannot drive Resume within TURSM and remains in L2
    HostStaysL2 { t: Ps },
    /// a high-speed disconnect report: the end of the uSOF, the eSE1 start and end
    HsDisconnect { sof_end: Ps, start: Ps, end: Ps },
    /// HS to FS entry: end of CM.FS, the strobe (None: none came), CM.Lx start (None: none sent), the HostDisconnect timer expiry
    HsEntry { cm_fs_end: Ps, strobe: Option<Ps>, cm_lx: Option<Ps> },
    /// the peripheral repeater timer TPR_RESET_FROM_HS (from the end of CM.FS to its expiry)
    PrTimer { cm_fs_end: Ps, expire: Ps },
    /// a forwarded HS packet: the first forwarded SYNC bit (symbol and duration; a partial first bit counts as consumed), the whole UI of
    /// SYNC bits forwarded after it, the dribble symbols and durations after the last data bit
    HsPacket { t: Ps, first: Sym, first_dur: Ps, sync_ui: u32, dribble: Vec<(Sym, Ps)> },
    /// an HSx packet as symbols (J / K, one per UI) without EOP: SYNC, PID, scrambled and stuffed payload; `plain` is the payload before
    /// scrambling (the bytes after the PID)
    HsxPacket { t: Ps, syms: Vec<Sym>, plain: Vec<u8> },
    /// the inter-packet delay in transmit bit times
    Ipd { t: Ps, same_dir: bool, bits: u32 },
    /// a response delay in HS10 bit times
    HsxResponse { t: Ps, bits: u32 },
    /// the transactions of one microframe of an isochronous IN endpoint
    IsoIn { t: Ps, bcd: u16, pids: Vec<u8>, sizes: Vec<u16> },
}

#[derive(Clone, Copy, Debug)]
pub struct EuCfg {
    pub rev: Rev,
    /// native mode (eDSPn - eUSPn): only CM.RAP
    pub native: bool,
    /// the sender of CMs may retry (eDSPr); an eUSPr never retries
    pub retry_allowed: bool,
    /// the receiver is a peripheral repeater (always ACKs)
    pub rx_always_acks: bool,
    pub hybrid: bool,
}

impl EuCfg {
    pub fn repeater(rev: Rev) -> EuCfg {
        EuCfg { rev, native: false, retry_allowed: true, rx_always_acks: false, hybrid: false }
    }
    pub fn native(rev: Rev) -> EuCfg {
        EuCfg { rev, native: true, retry_allowed: true, rx_always_acks: false, hybrid: false }
    }
}

struct Msg {
    scm_start: Ps,
    scm_end: Ps,
    scm_w: Ps,
    /// the start of control message is 4 - 6 / 32 - 48 FS UI
    one: bool,
    eight: bool,
    edges: Vec<(Ps, bool, bool)>,
    last_dp: Ps,
    line_error: bool,
}

pub struct EusbChecker {
    cfg: EuCfg,
    v: Vec<Violation<EusbRule>>,
    pin: (bool, bool),
    se1_t: Ps,
    se1_open: bool,
    msg: Option<Msg>,
    prev_end: Option<(Ps, Ps)>,
    nack: Option<(Ps, u8, u8)>,
    l2_sent: bool,
    quiet_until: Option<Ps>,
    want_config: bool,
    want_strobe: bool,
    line_error: bool,
    cfgst: Cfg,
    configured: bool,
    xe_role: Option<Role>,
    enabled: bool,
    pulse_t: Option<Ps>,
    se0_on: Option<(Ps, bool)>,
    wake_t: Option<Ps>,
    regs: [Option<u8>; 64],
    pub cms: u32,
    pub raps: u32,
    pub xese1s: u32,
    pub configs: u32,
    pub resumes: u32,
    pub hs_packets: u32,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Cfg {
    Idle,
    /// logic 1 on `line` (false: eD+, true: eD-) since t
    Pulse(Ps, bool),
    Acked(Ps, bool),
    Dropped(Ps),
}

impl EusbChecker {
    pub fn new(cfg: EuCfg) -> EusbChecker {
        EusbChecker {
            cfg,
            v: Vec::new(),
            pin: (false, false),
            se1_t: 0,
            se1_open: false,
            msg: None,
            prev_end: None,
            nack: None,
            l2_sent: false,
            quiet_until: None,
            want_config: false,
            want_strobe: false,
            line_error: false,
            cfgst: Cfg::Idle,
            configured: false,
            xe_role: None,
            enabled: false,
            pulse_t: None,
            se0_on: None,
            wake_t: None,
            regs: [None; 64],
            cms: 0,
            raps: 0,
            xese1s: 0,
            configs: 0,
            resumes: 0,
            hs_packets: 0,
        }
    }

    pub fn violations(&self) -> &[Violation<EusbRule>] {
        &self.v
    }

    pub fn rules(&self) -> Vec<EusbRule> {
        let mut r: Vec<EusbRule> = self.v.iter().map(|x| x.rule).collect();
        r.sort();
        r.dedup();
        r
    }

    fn viol(&mut self, rule: EusbRule, t: Ps, msg: String) {
        self.v.push(Violation { rule, t, msg });
    }

    pub fn ev(&mut self, e: &EuEv) {
        match e {
            EuEv::Pin { t, dp, dm } => self.on_pin(*t, *dp, *dm),
            EuEv::Intent { what, .. } => match what {
                Intent::Config => self.want_config = true,
                Intent::Strobe => self.want_strobe = true,
                Intent::LineError => self.line_error = true,
            },
            EuEv::Se0Drive { t, on, hs } => {
                if *on {
                    self.se0_on = Some((*t, *hs));
                } else if let Some((s, h)) = self.se0_on.take() {
                    let w = t - s;
                    let ok = if h { in_ui(w, 1, 4, HS_UI_X3) } else { (T_ESE0_DR_LSFS_MIN..=T_ESE0_DR_LSFS_MAX).contains(&w) };
                    if !ok {
                        self.viol(EusbRule::Se0Drive, s, format!("eSE0 driven for {w} ps ({})", if h { "1 - 4 HS UI" } else { "20 - 70 ns" }));
                    }
                }
            }
            EuEv::XeSource { role, .. } => self.xe_role = Some(*role),
            EuEv::RemoteWake { t } => self.wake_t = Some(*t),
            EuEv::ResumeStart { t, response } => {
                self.resumes += 1;
                if *response && self.cfg.rev.has(Ecn::EusbAutoResume)
                    && let Some(w) = self.wake_t
                        && t.saturating_sub(w) > T_URSM {
                            self.viol(EusbRule::AutoResume, *t, format!("Resume K {} ps after the Remote Wake (TURSM 1 ms); the host shall have stayed in L2", t - w));
                        }
                self.wake_t = None;
                self.l2_sent = false;
            }
            EuEv::HostStaysL2 { .. } => self.wake_t = None,
            EuEv::HsDisconnect { sof_end, start, end } => {
                let dly = start.saturating_sub(*sof_end);
                if !ge_ui(dly, 32, HS_UI_X3) {
                    self.viol(EusbRule::HsDisconnect, *start, format!("disconnect eSE1 {dly} ps after the uSOF (32 HS UI)"));
                }
                if !ge_ui(end - start, 50, HS_UI_X3) {
                    self.viol(EusbRule::HsDisconnect, *start, format!("disconnect eSE1 of {} ps (50 HS UI)", end - start));
                }
            }
            EuEv::HsEntry { cm_fs_end, strobe, cm_lx } => {
                match strobe {
                    Some(s) if *s - *cm_fs_end <= T_HOST_DISC => {}
                    Some(s) => self.viol(EusbRule::HsEntry, *s, format!("strobe {} ps after CM.FS (4 ms HostDisconnect timer)", *s - *cm_fs_end)),
                    None => {}
                }
                if let Some(l) = cm_lx {
                    match strobe {
                        Some(s) if *l >= *s => {}
                        _ => self.viol(EusbRule::HsEntry, *l, "CM.L1 / CM.L2 before the strobe of the host repeater".to_string()),
                    }
                }
            }
            EuEv::PrTimer { cm_fs_end, expire } => {
                let d = expire - cm_fs_end;
                if !(T_PR_RESET_MIN..=T_PR_RESET_MAX).contains(&d) {
                    self.viol(EusbRule::HsEntry, *expire, format!("TPR_RESET_FROM_HS expired {d} ps after CM.FS (64 - 128 us)"));
                }
            }
            EuEv::HsPacket { t, first, first_dur, sync_ui, dribble } => self.hs_packet(*t, *first, *first_dur, *sync_ui, dribble),
            EuEv::HsxPacket { t, syms, plain } => self.hsx_packet(*t, syms, plain),
            EuEv::Ipd { t, same_dir, bits } => {
                if *bits < 32 {
                    self.viol(EusbRule::HsxIpd, *t, format!("HSx inter-packet delay of {bits} bit times ({}, 32)", if *same_dir { "same direction" } else { "opposite direction" }));
                }
            }
            EuEv::HsxResponse { t, bits } => {
                if *bits > 1920 {
                    self.viol(EusbRule::HsxIpd, *t, format!("HSx response after {bits} HS10 bit times (1920)"));
                }
            }
            EuEv::IsoIn { t, bcd, pids, sizes } => self.iso_in(*t, *bcd, pids, sizes),
        }
    }

    fn iso_in(&mut self, t: Ps, bcd: u16, pids: &[u8], sizes: &[u16]) {
        let n = pids.len();
        if self.cfg.rev.has(Ecn::DoubleIsoIn) {
            if bcd != 0x0220 {
                self.viol(EusbRule::DoubleIsoIn, t, format!("bcdUSB {bcd:#06x} of a device with double isochronous IN bandwidth (0220H)"));
            }
            if n == 0 || n > 6 {
                self.viol(EusbRule::DoubleIsoIn, t, format!("{n} transactions in a microframe (1 - 6)"));
            } else {
                // the sequence DATA2, DATA1, DATA0 repeating, ending with DATA0: the last `n` of an endless "2 1 0 2 1 0" aligned to the last 0
                let want: Vec<u8> = match n {
                    1 => vec![0],
                    2 => vec![1, 0],
                    3 => vec![2, 1, 0],
                    4 => vec![2, 1, 0, 0],
                    5 => vec![2, 1, 0, 1, 0],
                    _ => vec![2, 1, 0, 2, 1, 0],
                };
                if pids != want.as_slice() {
                    self.viol(EusbRule::DoubleIsoIn, t, format!("DATA PID sequence {pids:?}, expected {want:?}"));
                }
            }
            for (i, s) in sizes.iter().enumerate() {
                if i + 1 < sizes.len() && *s != 1024 {
                    self.viol(EusbRule::DoubleIsoIn, t, format!("packet {i} of {s} bytes (all but the last are 1024)"));
                }
            }
        } else if n > 3 {
            self.viol(EusbRule::DoubleIsoIn, t, format!("{n} transactions in a microframe (3 without the Double Isochronous IN ECN)"));
        }
    }

    fn hs_packet(&mut self, t: Ps, first: Sym, first_dur: Ps, sync_ui: u32, dribble: &[(Sym, Ps)]) {
        self.hs_packets += 1;
        let max_consume = if self.cfg.hybrid { 8 } else { 4 };
        let fwd = sync_ui + u32::from(ge_ui(first_dur, 1, HS_UI_X3));
        if fwd + max_consume < 32 {
            self.viol(EusbRule::HsSyncFwd, t, format!("{fwd} whole SYNC bits forwarded: more than {max_consume} consumed (32 - {max_consume})"));
        }
        if self.cfg.rev.has(Ecn::EusbHsSync) && !self.cfg.hybrid {
            match first {
                Sym::J if !ge_ui(first_dur, 1, HS_UI_X3) => self.viol(EusbRule::HsSyncFwd, t, format!("first forwarded SYNC bit is a J of {first_dur} ps (a full UI)")),
                Sym::J | Sym::K => {}
                _ => self.viol(EusbRule::HsSyncFwd, t, "first forwarded SYNC bit is neither K nor J".to_string()),
            }
        }
        let total: Ps = dribble.iter().map(|d| d.1).sum();
        if !le_ui(total, 4, HS_UI_X3) {
            self.viol(EusbRule::EopDribble, t, format!("EOP dribble of {total} ps (4 UI)"));
        }
        for (s, d) in dribble {
            if *s == Sym::Se0 {
                self.viol(EusbRule::EopDribble, t, "SE0 within the EOP dribble".to_string());
            }
            if !self.cfg.rev.has(Ecn::EusbRepeater) && !ge_ui(*d, 1, HS_UI_X3) {
                self.viol(EusbRule::EopDribble, t, format!("a dribble toggle of {d} ps (a partial UI needs the repeater effects ECN)"));
            }
        }
    }

    fn hsx_packet(&mut self, t: Ps, syms: &[Sym], plain: &[u8]) {
        if !self.cfg.rev.has(Ecn::Eusb2V2) {
            return;
        }
        let k = Sym::K;
        let j = Sym::J;
        let mut sync = vec![k; 24];
        for _ in 0..7 {
            sync.push(k);
            sync.push(j);
        }
        sync.push(k);
        sync.push(k);
        if syms.len() < 40 || syms[..40] != sync[..] {
            self.viol(EusbRule::HsxSync, t, "SYNC is not 24 K, seven KJ, two K".to_string());
            return;
        }
        // NRZI decode from the first J: a repeated symbol is a 1
        let mut bits: Vec<bool> = Vec::new();
        let mut prev = syms[24];
        for s in &syms[25..] {
            bits.push(*s == prev);
            prev = *s;
        }
        // un-stuff: counting starts at the first J, after six 1s a stuffed 0 follows
        let mut out: Vec<bool> = Vec::new();
        let mut ones = 0;
        let mut i = 0;
        while i < bits.len() {
            let b = bits[i];
            out.push(b);
            if b {
                ones += 1;
                if ones == 6 {
                    if i + 1 < bits.len() {
                        if bits[i + 1] {
                            self.viol(EusbRule::HsxScramble, t, "no stuffed 0 after six 1s".to_string());
                            return;
                        }
                        i += 1;
                    }
                    ones = 0;
                }
            } else {
                ones = 0;
            }
            i += 1;
        }
        // the logical stream starts at the first J (index 25 of the symbols); the bits before the PID are the 12 of SYNC: 24 .. 40
        let skip = 40 - 25;
        if out.len() < skip + 8 {
            self.viol(EusbRule::HsxScramble, t, "packet shorter than SYNC and PID".to_string());
            return;
        }
        let body = &out[skip + 8..];
        let nbytes = body.len() / 8;
        if nbytes != plain.len() {
            self.viol(EusbRule::HsxScramble, t, format!("{nbytes} payload bytes on the wire, {} sent", plain.len()));
            return;
        }
        let want = scramble(plain);
        for (n, w) in want.iter().enumerate() {
            let mut b = 0u8;
            for q in 0..8 {
                if body[n * 8 + q] {
                    b |= 1 << q;
                }
            }
            if b != *w {
                self.viol(EusbRule::HsxScramble, t, format!("payload byte {n}: wire {b:#04x}, scrambled {w:#04x}"));
                return;
            }
        }
    }

    fn on_pin(&mut self, t: Ps, dp: bool, dm: bool) {
        self.flush(t);
        let (pdp, pdm) = self.pin;
        if (pdp, pdm) == (dp, dm) {
            return;
        }
        // the start of the next control message ends the previous one
        let mut new_se1 = false;
        if (pdp, pdm) == (false, false) && (dp, dm) == (true, true) {
            match &self.msg {
                None => new_se1 = true,
                Some(m) => {
                    let ref_t = if m.edges.iter().any(|e| e.1) { m.last_dp } else { m.scm_end };
                    if t > ref_t + fs_up(3) {
                        new_se1 = true;
                        self.decode();
                    }
                }
            }
            if new_se1 {
                self.se1_open = true;
            }
        } else if (pdp, pdm) == (false, true) && (dp, dm) == (true, true) && self.msg.is_none() && self.cfgst == Cfg::Idle {
            // a SOResume over a Remote Wake K
            self.se1_open = true;
            self.se1_t = t;
        }
        // activity out of idle: TCONFIG_IDLE
        if (pdp, pdm) == (false, false)
            && let Some(q) = self.quiet_until.take()
                && t < q {
                    self.viol(EusbRule::ConfigIdle, t, format!("signalling {} ps after XeSE1 / Configuration (1 LS UI = {} ps)", t - (q - ls_up(1)), ls_up(1)));
                }
        if let Some(m) = &mut self.msg {
            m.edges.push((t, dp, dm));
            if dp != pdp {
                m.last_dp = t;
            }
        }
        match ((pdp, pdm), (dp, dm)) {
            ((false, false), (true, true)) => {
                if new_se1 {
                    self.se1_t = t;
                }
            }
            ((true, true), (false, false)) if self.se1_open => {
                self.se1_open = false;
                self.ese1_end(t, false)
            }
            ((true, true), (false, true)) if self.se1_open => {
                self.se1_open = false;
                self.ese1_end(t, true)
            }
            ((false, false), (true, false)) => self.dp_rise(t, false),
            ((false, false), (false, true)) => self.dp_rise(t, true),
            ((true, false), (true, true)) | ((false, true), (true, true)) => {
                if let Cfg::Pulse(_, line) = self.cfgst
                    && ((pdp && !line) || (pdm && line)) {
                        self.cfgst = Cfg::Acked(t, line);
                    }
            }
            ((true, false), (false, false)) => self.pulse_end(t, false),
            ((false, true), (false, false)) => self.pulse_end(t, true),
            _ => {}
        }
        // configuration: the initiator drops its line, the responder its acknowledge
        if let Cfg::Acked(ta, line) = self.cfgst {
            let initiator_low = if line { !dm } else { !dp };
            if initiator_low {
                let w = t - ta;
                if !le_ui(w, 1, LS_UI_X3) {
                    self.viol(EusbRule::ConfigCmpl, t, format!("Configuration ended {w} ps after the acknowledge (1 LS UI = {} ps)", ls_down(1)));
                }
                self.cfgst = Cfg::Dropped(t);
            }
        }
        if let Cfg::Dropped(_) = self.cfgst
            && !dp && !dm {
                self.cfgst = Cfg::Idle;
                self.configured = true;
                self.enabled = true;
                self.configs += 1;
                self.quiet_until = Some(t + ls_up(1));
            }
        self.pin = (dp, dm);
    }

    fn dp_rise(&mut self, t: Ps, line: bool) {
        if self.msg.is_some() {
            return;
        }
        if self.want_config {
            self.want_config = false;
            self.cfgst = Cfg::Pulse(t, line);
        } else if self.want_strobe {
            self.pulse_t = Some(t);
        }
    }

    fn pulse_end(&mut self, t: Ps, _line: bool) {
        if let Some(s) = self.pulse_t.take() {
            self.want_strobe = false;
            let w = t - s;
            if !(T_STROBE_MIN..=T_STROBE_MAX).contains(&w) {
                self.viol(EusbRule::Strobe, s, format!("strobe of {w} ps (0.5 - 1.5 us)"));
            }
        }
    }

    fn ese1_end(&mut self, t: Ps, to_k: bool) {
        let w = t - self.se1_t;
        let start = self.se1_t;
        if to_k {
            // SOResume / SOWake
            let x8 = self.l2_sent;
            let ok = if x8 { in_ui(w, 32, 48, FS_UI_X3) } else { in_ui(w, 4, 6, FS_UI_X3) };
            if !ok {
                self.viol(EusbRule::SoResume, start, format!("SOResume / SOWake of {w} ps ({})", if x8 { "32 - 48 FS UI after CM.L2" } else { "4 - 6 FS UI" }));
            }
            return;
        }
        if w >= T_XESE1_RX {
            self.xese1s += 1;
            if !(T_XESE1_MIN..=T_XESE1_MAX).contains(&w) {
                self.viol(EusbRule::XeSe1Width, start, format!("XeSE1 of {w} ps (2 - 4 ms)"));
            }
            if let Some(r) = self.xe_role.take() {
                if r == Role::PeriphRepeater {
                    self.viol(EusbRule::XeSe1Source, start, "XeSE1 from a peripheral repeater".to_string());
                } else if matches!(r, Role::Device | Role::HostRepeater) && !self.enabled {
                    self.viol(EusbRule::XeSe1Source, start, "XeSE1 from a device-side port upon power-on".to_string());
                }
            }
            self.configured = false;
            self.l2_sent = false;
            self.nack = None;
            self.msg = None;
            self.cfgst = Cfg::Idle;
            self.quiet_until = Some(t + ls_up(1));
            self.reset_regs();
            return;
        }
        let one = in_ui(w, 4, 6, FS_UI_X3);
        let eight = in_ui(w, 32, 48, FS_UI_X3);
        if !one && !eight {
            self.viol(EusbRule::ScmWidth, start, format!("eSE1 of {w} ps is neither a control message (4 - 6 / 32 - 48 FS UI) nor XeSE1"));
        }
        // the start of a control message: retry / back to back
        if let Some((end, cm, fails)) = self.nack.take() {
            let _ = cm;
            if !self.cfg.retry_allowed {
                self.viol(EusbRule::CmRetry, start, "a CM after a NACK from a port that never retries (Port Reset)".to_string());
            } else if fails >= 2 {
                self.viol(EusbRule::CmRetry, start, "a CM after two failures instead of Port Reset".to_string());
            } else if start - end < T_CMRETRY {
                self.viol(EusbRule::CmRetry, start, format!("retry {} ps after the NACKed CM (10 us)", start - end));
            }
            self.nack = Some((end, cm, fails));
        }
        if let Some((end, per)) = self.prev_end
            && start - end < 2 * per {
                self.viol(EusbRule::CmB2B, start, format!("CM {} ps after the previous one (2 CM clocks = {} ps)", start - end, 2 * per));
            }
        self.msg = Some(Msg { scm_start: start, scm_end: t, scm_w: w, one, eight, edges: vec![(t, false, false)], last_dp: t, line_error: std::mem::take(&mut self.line_error) });
    }

    /// A message ends when no clock edge came for more than 3 CM clock periods.
    fn flush(&mut self, t: Ps) {
        let due = match &self.msg {
            None => false,
            Some(m) => {
                let no_clock = m.edges.iter().all(|e| !e.1);
                if no_clock { t > m.scm_end + fs_up(8) } else { t > m.last_dp + fs_up(4) }
            }
        };
        if due {
            self.decode();
        }
    }

    pub fn finish(&mut self, t: Ps) {
        let _ = t;
        if self.msg.is_some() {
            self.decode();
        }
        if let Some((s, _)) = self.se0_on.take() {
            self.viol(EusbRule::Se0Drive, s, "eSE0 drive never released".to_string());
        }
    }

    fn reset_regs(&mut self) {
        let keep = self.cfg.rev.has(Ecn::Eusb2V2);
        for a in 0..64 {
            if keep && (a == 4 || (7..=10).contains(&a)) {
                continue;
            }
            if a >= 4 {
                self.regs[a] = None;
            }
        }
    }

    fn decode(&mut self) {
        let m = match self.msg.take() {
            Some(m) => m,
            None => return,
        };
        self.cms += 1;
        let rise: Vec<Ps> = m.edges.windows(2).filter(|w| !w[0].1 && w[1].1).map(|w| w[1].0).collect();
        let fall: Vec<Ps> = m.edges.windows(2).filter(|w| w[0].1 && !w[1].1).map(|w| w[1].0).collect();
        let t0 = m.scm_start;
        if rise.is_empty() {
            self.viol(EusbRule::CmSe0Gap, t0, "no clock after the start of control message".to_string());
            return;
        }
        let gap = rise[0] - m.scm_end;
        if !in_ui(gap, 4, 6, FS_UI_X3) {
            self.viol(EusbRule::CmSe0Gap, t0, format!("eSE0 interval of {gap} ps (4 - 6 FS UI)"));
        }
        let nclk = rise.len().min(fall.len());
        if nclk < 10 {
            self.viol(EusbRule::CmClock, t0, format!("a control message with {nclk} clocks (10)"));
            self.prev_end = fall.last().map(|f| (*f, fs_up(2)));
            return;
        }
        let dm_at = |t: Ps| -> bool { m.edges.iter().rev().find(|e| e.0 <= t).is_some_and(|e| e.2) };
        // clock and data timing
        let mut period_max = 0;
        for k in 0..nclk {
            if k + 1 < rise.len() {
                let per = rise[k + 1] - rise[k];
                period_max = per;
                if !in_ui(per, 2, 3, FS_UI_X3) {
                    self.viol(EusbRule::CmClock, rise[k], format!("clock {k}: period {per} ps (2 - 3 FS UI)"));
                }
                let high = fall[k] - rise[k];
                if high * 20 < per * 9 || high * 20 > per * 11 {
                    self.viol(EusbRule::CmClock, rise[k], format!("clock {k}: high {high} ps of {per} ps (45 - 55 percent)"));
                }
            }
        }
        if period_max == 0 {
            period_max = fs_up(2);
        }
        // data edges
        let data_edges: Vec<(Ps, bool)> = m.edges.windows(2).filter(|w| w[0].2 != w[1].2).map(|w| (w[1].0, w[1].2)).collect();
        for (e, _) in &data_edges {
            if *e < rise[0] {
                self.viol(EusbRule::CmClock, *e, "eD- changed before the first clock".to_string());
                continue;
            }
            if *e > fall[nclk - 1] + T_CM_HOLD {
                continue;
            }
            let k = rise.iter().rposition(|r| *r <= *e).unwrap_or_default();
            if *e - rise[k] > T_CM_TD {
                self.viol(EusbRule::CmClock, *e, format!("eD- changed {} ps after the clock edge (TD 25 ns)", *e - rise[k]));
            }
        }
        let mut samples = Vec::new();
        for (k, &f) in fall.iter().enumerate().take(nclk) {
            samples.push(dm_at(f));
            // setup: no change within 25 ns before; hold: none within 25 ns after
            for (e, _) in &data_edges {
                if *e > f.saturating_sub(T_CM_SETUP) && *e <= f + T_CM_HOLD && *e >= rise[0] {
                    if *e <= f {
                        self.viol(EusbRule::CmClock, *e, format!("clock {k}: eD- changes {} ps before the falling edge (TSETUP 25 ns)", f - *e));
                    } else if *e < f + T_CM_HOLD {
                        self.viol(EusbRule::CmClock, *e, format!("clock {k}: eD- changes {} ps after the falling edge (THOLD 25 ns)", *e - f));
                    }
                }
            }
        }
        let cm = u8::from(samples[0]) | (u8::from(samples[1]) << 1) | (u8::from(samples[2]) << 2) | (u8::from(samples[3]) << 3);
        let par = samples[4];
        let ones = cm.count_ones() + u32::from(par);
        let parity_ok = ones % 2 == 1;
        let ack = samples[7];
        let v2 = self.cfg.rev.has(Ecn::Eusb2V2);
        if !parity_ok && !m.line_error {
            self.viol(EusbRule::CmParity, t0, format!("CM {cm} with parity bit {}: not odd", u8::from(par)));
        }
        let defined = matches!(cm, 0 | 1 | 2 | 7 | 15) || (cm == 14 && v2);
        if !defined && !m.line_error {
            self.viol(EusbRule::CmEncoding, t0, format!("CM {cm} is reserved"));
        }
        // width of the start of control message
        let (one, eight) = (m.one, m.eight);
        let want8 = match cm {
            7 => true,
            2 => self.l2_sent,
            _ => false,
        };
        if ((want8 && !eight) || (!want8 && !one)) && !m.line_error {
                self.viol(EusbRule::ScmWidth, t0, format!("CM {cm}: start of control message {} ps ({})", m.scm_w, if want8 { "32 - 48 FS UI" } else { "4 - 6 FS UI" }));
            }
        if self.cfg.native && cm != 15 && !m.line_error {
            self.viol(EusbRule::NativeCm, t0, format!("CM {cm} in native mode (only CM.RAP)"));
        }
        // acknowledge
        let want_ack = parity_ok || self.cfg.rx_always_acks;
        if ack != want_ack {
            self.viol(EusbRule::CmAck, t0, format!("CM {cm}: {} for a CM with {} parity", if ack { "ACK" } else { "NACK" }, if parity_ok { "correct" } else { "wrong" }));
        }
        for k in [5usize, 6, 8, 9] {
            if samples[k] {
                self.viol(EusbRule::CmAck, t0, format!("CM {cm}: eD- is 1 in clock {k} of the acknowledge frame"));
            }
        }
        // retry bookkeeping (CM.RAP exempt)
        let mut end = fall[nclk - 1];
        if cm != 15 && cm != 14 {
            if ack {
                self.nack = None;
                if cm == 1 {
                    self.l2_sent = true;
                } else if cm == 2 {
                    self.l2_sent = false;
                }
            } else {
                let fails = self.nack.map_or(1, |(_, c, f)| if c == cm { f + 1 } else { 1 });
                self.nack = Some((end, cm, fails));
            }
        } else {
            self.nack = None;
        }
        let is_rap = (cm == 15 || (cm == 14 && v2)) && ack && parity_ok;
        if !is_rap && nclk > 10 && !m.line_error {
            self.viol(EusbRule::CmClock, t0, format!("a control message with {nclk} clocks (10)"));
        }
        if is_rap {
            self.raps += 1;
            end = self.rap(t0, &rise, &fall, &samples, nclk, end, &data_edges, &m);
        }
        let per = period_max;
        self.prev_end = Some((end, per));
    }

    #[allow(clippy::too_many_arguments)]
    fn rap(&mut self, t0: Ps, rise: &[Ps], fall: &[Ps], samples: &[bool], nclk: usize, end: Ps, _de: &[(Ps, bool)], m: &Msg) -> Ps {
        let _ = (rise, m);
        if self.configured {
            self.viol(EusbRule::RapDefault, t0, "CM.RAP after Port / Repeater Configuration".to_string());
        }
        let bit = |k: usize| samples.get(k).copied();
        if nclk < 18 {
            self.viol(EusbRule::RapFormat, t0, format!("RAP command truncated after {nclk} clocks"));
            return end;
        }
        let op = u8::from(bit(10).unwrap_or(false)) | (u8::from(bit(11).unwrap_or(false)) << 1);
        let mut addr = 0u8;
        for q in 0..6 {
            addr |= u8::from(bit(12 + q).unwrap_or(false)) << q;
        }
        let val = |from: usize| -> Option<u8> {
            if samples.len() < from + 8 {
                return None;
            }
            let mut d = 0u8;
            for q in 0..8 {
                d |= u8::from(samples[from + q]) << q;
            }
            Some(d)
        };
        let v2 = self.cfg.rev.has(Ecn::Eusb2V2);
        let mut used = nclk;
        if op != 1 {
            // write (0), clear (2), set (3)
            match val(18) {
                None => self.viol(EusbRule::RapFormat, t0, format!("RAP op {op} data truncated ({nclk} clocks)")),
                Some(d) => {
                    if nclk < 28 {
                        self.viol(EusbRule::RapFormat, t0, format!("RAP write ends after {nclk} clocks (28: 2 clocks of 0 after the data)"));
                    } else {
                        if samples[26] || samples[27] {
                            self.viol(EusbRule::RapFormat, t0, "eD- is not 0 for two clocks after the last data bit".to_string());
                        }
                        if nclk > 28 {
                            self.viol(EusbRule::RapFormat, t0, format!("{} clocks after the end of the RAP write", nclk - 28));
                        }
                    }
                    used = nclk.min(28);
                    let a = usize::from(addr);
                    if v2 && matches!(op, 0) {
                        self.reg_value(t0, addr, d);
                    }
                    match op {
                        0 => {
                            if !(a < 4 && v2) {
                                self.regs[a] = Some(d);
                            }
                        }
                        2 => self.regs[a] = self.regs[a].map(|r| r & !d),
                        _ => self.regs[a] = self.regs[a].map(|r| r | d),
                    }
                    if a < 4 && v2 && op != 0 { /* read-only: ignored */ }
                }
            }
        } else {
            // read: turnaround zeros then S = 1
            let mut n = 0;
            while 18 + n < nclk && !samples[18 + n] {
                n += 1;
            }
            if 18 + n >= nclk {
                if n > 64 {
                    self.viol(EusbRule::RapFormat, t0, format!("read turnaround of more than 64 clocks ({n})"));
                } else {
                    self.viol(EusbRule::RapFormat, t0, format!("read: no start bit after {n} turnaround clocks"));
                }
            } else {
                if !(3..=64).contains(&n) {
                    self.viol(EusbRule::RapFormat, t0, format!("read turnaround of {n} clocks (3 - 64)"));
                }
                match val(18 + n + 1) {
                    None => self.viol(EusbRule::RapFormat, t0, "read data truncated".to_string()),
                    Some(d) => {
                        let tail = 18 + n + 1 + 8;
                        if nclk < tail + 2 {
                            self.viol(EusbRule::RapFormat, t0, format!("read ends after {nclk} clocks, {} expected", tail + 2));
                        } else {
                            if samples[tail] || samples[tail + 1] {
                                self.viol(EusbRule::RapFormat, t0, "eD- is not 0 after the last read data bit".to_string());
                            }
                            if nclk > tail + 2 {
                                self.viol(EusbRule::RapFormat, t0, format!("{} clocks after the end of the RAP read", nclk - tail - 2));
                            }
                        }
                        let a = usize::from(addr);
                        match self.regs[a] {
                            Some(r) if r != d => self.viol(EusbRule::RapData, t0, format!("read of register {addr}: {d:#04x}, expected {r:#04x}")),
                            Some(_) => {}
                            None => self.regs[a] = Some(d),
                        }
                        used = nclk.min(tail + 2);
                    }
                }
            }
        }
        fall[..used].last().copied().unwrap_or(end)
    }

    fn reg_value(&mut self, t0: Ps, addr: u8, d: u8) {
        let bad = match addr {
            4 => {
                let ds = d >> 4;
                let us = d & 0xF;
                !(1..=10).contains(&ds) || !(1..=10).contains(&us) || d == 0x11
            }
            5 => (d & 3) == 3 || ((d >> 3) & 7) >= 6,
            7 => (d & 7) >= 6,
            10 => (d & 0xF) > 8 || ((d >> 4) & 7) == 7,
            _ => false,
        };
        if bad {
            self.viol(EusbRule::RapRegValue, t0, format!("register {addr} written {d:#04x}: a reserved value"));
        }
    }
}

/// The eUSB2 V2.0 scrambler (3.6.1): G(X) = X16 + X5 + X4 + X3 + 1, seed FFFFh, output D15 XORed with D0 first, eight shifts per byte.
pub fn scramble(plain: &[u8]) -> Vec<u8> {
    let mut l: u16 = 0xFFFF;
    plain
        .iter()
        .map(|p| {
            let mut o = 0u8;
            for i in 0..8 {
                let out = (l >> 15) & 1;
                o |= (((*p >> i) & 1) ^ (out as u8)) << i;
                l <<= 1;
                if out == 1 {
                    l ^= 0x0039;
                }
            }
            o
        })
        .collect()
}

/// The HSx symbols of a packet: SYNC (40), the PID, the scrambled payload, bit-stuffed starting at the first J (NRZI: a 0 is a toggle).
pub fn hsx_symbols(pid: u8, plain: &[u8]) -> Vec<Sym> {
    let mut syms = vec![Sym::K; 24];
    for _ in 0..7 {
        syms.push(Sym::K);
        syms.push(Sym::J);
    }
    syms.push(Sym::K);
    syms.push(Sym::K);
    let mut logical: Vec<bool> = Vec::new();
    for i in 0..8 {
        logical.push((pid >> i) & 1 == 1);
    }
    for b in scramble(plain) {
        for i in 0..8 {
            logical.push((b >> i) & 1 == 1);
        }
    }
    // the run of 1s starts at the first J of SYNC: the final K after K of SYNC is one 1
    let mut ones = 1;
    let mut cur = *syms.last().unwrap_or(&Sym::K);
    for b in logical {
        let stuffed = |cur: &mut Sym, bit: bool, syms: &mut Vec<Sym>| {
            if !bit {
                *cur = if *cur == Sym::K { Sym::J } else { Sym::K };
            }
            syms.push(*cur);
        };
        stuffed(&mut cur, b, &mut syms);
        if b {
            ones += 1;
            if ones == 6 {
                stuffed(&mut cur, false, &mut syms);
                ones = 0;
            }
        } else {
            ones = 0;
        }
    }
    syms
}

/// Pin waveform of one control message (all times ps): the start of control message, the eSE0 interval, the clocks and the data of
/// every clock cycle (the value of eD- from `td` after the rising edge).
#[derive(Clone, Copy, Debug)]
pub struct CmWf {
    pub scm: Ps,
    pub gap: Ps,
    pub period: Ps,
    pub high: Ps,
    pub td: Ps,
}

impl CmWf {
    /// 5 UI, 5 UI, a 2.5 UI clock with 50 percent duty, TD 20 ns.
    pub fn nominal() -> CmWf {
        CmWf { scm: fs_up(5), gap: fs_up(5), period: fs_up(5) / 2, high: fs_up(5) / 4, td: 20 * NS }
    }
}

/// The 10 cycle data of a CM: `cm`, its parity bit (None: the correct one) and the acknowledge (`Some(true)` ACK, `Some(false)` none).
pub fn cm_bits(cm: u8, parity: Option<bool>, ack: bool) -> Vec<bool> {
    let p = parity.unwrap_or(cm.count_ones().is_multiple_of(2));
    vec![cm & 1 != 0, cm & 2 != 0, cm & 4 != 0, cm & 8 != 0, p, false, false, ack, false, false]
}

/// The RAP bits that follow the 10 CM cycles (write / set / clear: op, addr, data, two zeros; read: op, addr, `turn` zeros, S, data, 0, 0).
pub fn rap_bits(op: u8, addr: u8, data: u8, turn: usize) -> Vec<bool> {
    let mut v = vec![op & 1 != 0, op & 2 != 0];
    for q in 0..6 {
        v.push((addr >> q) & 1 != 0);
    }
    if op == 1 {
        v.extend(std::iter::repeat_n(false, turn));
        v.push(true);
        for q in 0..8 {
            v.push((data >> q) & 1 != 0);
        }
        v.push(false);
        v.push(false);
    } else {
        for q in 0..8 {
            v.push((data >> q) & 1 != 0);
        }
        v.push(false);
        v.push(false);
    }
    v
}

/// Pin events of a message starting at `t0` with the cycle data `bits`; returns the events and the end time (last falling edge).
pub fn cm_wave(t0: Ps, wf: &CmWf, bits: &[bool]) -> (Vec<EuEv>, Ps) {
    let mut ev = vec![EuEv::Pin { t: t0, dp: true, dm: true }, EuEv::Pin { t: t0 + wf.scm, dp: false, dm: false }];
    let mut dm = false;
    let mut r = t0 + wf.scm + wf.gap;
    let mut end = r;
    for b in bits {
        ev.push(EuEv::Pin { t: r, dp: true, dm });
        let old = dm;
        if *b != dm {
            dm = *b;
            ev.push(EuEv::Pin { t: r + wf.td, dp: wf.td < wf.high, dm });
        }
        end = r + wf.high;
        // a data change later than the falling edge (a defective transmitter) is not yet there at the edge
        ev.push(EuEv::Pin { t: end, dp: false, dm: if wf.td < wf.high { dm } else { old } });
        r += wf.period;
    }
    ev.push(EuEv::Pin { t: end + wf.td.max(1), dp: false, dm: false });
    // a data edge later than the falling edge (a defective transmitter) is emitted after it
    ev.sort_by_key(|e| match e {
        EuEv::Pin { t, .. } => *t,
        _ => 0,
    });
    (ev, end)
}
