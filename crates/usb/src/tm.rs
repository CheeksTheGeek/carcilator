// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! USB 2.0 test modes (7.1.20: Test_J, Test_K, Test_SE0_NAK, Test_Packet, Test_Force_Enable; 9.4.9 SetFeature(TEST_MODE), Table 9-7 with
//! the TEST_MODE selector ECN) and the Embedded Hi-speed Host Electrical Test procedure (EHSET 1.01: VID 0x1A0A fixture, PID to test
//! mode map, 15 s SOF delays, suspend / resume timing, packet gaps). Versions: the errata of 2000-12-07 and 2002-05-28 changed
//! Test_SE0_NAK, Test_Force_Enable and Test_Packet; `Ecn::TestModeSelectors` added selectors 06H and 07H ([`Rev`]).
//!
//! The checker takes digital events (times in ps): the SetFeature request with the device's answer, the moment the port is in the mode,
//! the packets on the wire, line state changes in the J / K modes, and the EHSET host steps.

use crate::line::Speed;
use crate::pkt::{Packet, Parsed, Pid, parse};
use crate::rev::{Ecn, Rev};
use crate::{Ps, Violation};
use periph::rule_enum;

pub const US: Ps = 1_000_000;
pub const MS: Ps = 1_000_000_000;
pub const SEC: Ps = 1_000 * MS;

/// The transition to test mode completes no later than 3 ms after the status stage of the request (7.1.20).
pub const T_ENTRY_MAX: Ps = 3 * MS;
/// Test_Packet inter-packet timing: at most 125 us (7.1.20).
pub const T_PACKET_GAP_MAX: Ps = 125 * US;
/// EHSET: the host issues SOFs for 15 seconds before the step (3.4); the upper bound is "defined here".
pub const T_EHSET_DELAY: Ps = 15 * SEC;
pub const T_EHSET_DELAY_MAX: Ps = 20 * SEC;
/// EHSET EL_39: last SOF to the full-speed J state of a suspending host port: 3.0 - 3.125 ms (also TWTREV, 7.1.7.5).
pub const T_EHSET_SUSP_MIN: Ps = 3 * MS;
pub const T_EHSET_SUSP_MAX: Ps = 3_125 * US;
/// EHSET EL_41: ResumeK end to the first SOF below 3 ms.
pub const T_EHSET_RESUME_SOF: Ps = 3 * MS;
/// EHSET VID of the test fixture (3: "VID 0x1A0A").
pub const EHSET_VID: u16 = 0x1A0A;

/// The test modes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TestMode {
    J,
    K,
    Se0Nak,
    Packet,
    ForceEnable,
    /// selectors 06H / 07H: OTG and embedded host test functions (TEST_MODE selector ECN)
    OtgEh,
}

impl TestMode {
    pub fn selector(self) -> u8 {
        match self {
            TestMode::J => 1,
            TestMode::K => 2,
            TestMode::Se0Nak => 3,
            TestMode::Packet => 4,
            TestMode::ForceEnable => 5,
            TestMode::OtgEh => 6,
        }
    }
    /// The mode of a Table 9-7 selector under `rev`; `None` for reserved and vendor values.
    pub fn of_selector(sel: u8, rev: Rev) -> Option<TestMode> {
        match sel {
            1 => Some(TestMode::J),
            2 => Some(TestMode::K),
            3 => Some(TestMode::Se0Nak),
            4 => Some(TestMode::Packet),
            5 => Some(TestMode::ForceEnable),
            6 | 7 if rev.has(Ecn::TestModeSelectors) => Some(TestMode::OtgEh),
            _ => None,
        }
    }
}

/// The EHSET PID to mode map (3.3). 0x0105 is reserved.
pub fn ehset_mode(pid: u16) -> Option<EhsetMode> {
    match pid {
        0x0101 => Some(EhsetMode::Test(TestMode::Se0Nak)),
        0x0102 => Some(EhsetMode::Test(TestMode::J)),
        0x0103 => Some(EhsetMode::Test(TestMode::K)),
        0x0104 => Some(EhsetMode::Test(TestMode::Packet)),
        0x0106 => Some(EhsetMode::SuspendResume),
        0x0107 => Some(EhsetMode::SingleStepGetDesc),
        0x0108 => Some(EhsetMode::SingleStepSetFeature),
        _ => None,
    }
}

/// What the host does after enumerating a fixture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EhsetMode {
    Test(TestMode),
    SuspendResume,
    SingleStepGetDesc,
    SingleStepSetFeature,
}

/// The data of the Test_Packet (7.1.20): the NRZ bit strings of the table with the stuffed bits removed, packed LSb first.
pub fn test_packet_data() -> Vec<u8> {
    let rep = |s: &str, n: usize| s.repeat(n);
    let fields = [
        rep("00000000", 9),
        rep("01010101", 8),
        rep("01110111", 8),
        format!("0{}111111", rep("111111", 15)),
        format!("111111{}", rep("0111111", 7)),
        format!("00111111{}0", rep("0111111", 9)),
    ];
    let bits: Vec<bool> = fields.concat().bytes().map(|b| b == b'1').collect();
    assert_eq!(bits.len() % 8, 0);
    bits.chunks(8).map(|c| c.iter().enumerate().fold(0u8, |a, (i, &b)| a | (u8::from(b) << i))).collect()
}

/// The whole Test_Packet as it goes on the wire after SYNC: DATA0 PID, the data, CRC16.
pub fn test_packet_bytes() -> Vec<u8> {
    Packet::data(Pid::Data0, &test_packet_data()).to_bytes()
}

rule_enum! {
    /// A test-mode / EHSET rule.
    pub enum TmRule {
        Se0NakIn => ("TM-1", "USB 2.0 7.1.20 Test_SE0_NAK; errata 2000-12-07 and 2002-05-28 (7.1.20)", "in Test_SE0_NAK an upstream facing port answers an IN token with a correct CRC directed to the device (a supported endpoint) with a NAK within the normal device response time, and never answers a token with a bad CRC (before the errata: any IN token)"),
        Selector => ("TM-2", "USB 2.0 9.4.9, Table 9-7; TEST_MODE selector ECN (06H - 07H)", "SetFeature(TEST_MODE) is accepted (ACK status) for the selectors 01H - 05H (and 06H - 07H with the ECN, when the device implements the OTG / embedded host test functions) addressed to the device, and answered with a request error (STALL) for reserved or vendor selectors, a non-zero wIndex low byte or a recipient other than the device"),
        ForceEnable => ("TM-3", "USB 2.0 7.1.20 Test_Force_Enable", "Test_Force_Enable is entered only by a downstream facing hub port; an upstream facing port or a host port that enters it violates the rule (it answers a request error)"),
        PacketGap => ("TM-4", "USB 2.0 7.1.20 Test_Packet; errata 2000-12-07 (upstream port: 8 bit times), 7.1.18.2 (THSIPDSD 88 bit times)", "in Test_Packet the inter-packet gap is at least the minimum inter-packet gap (88 high-speed bit times; 8 for an upstream facing port from the errata on) and at most 125 us"),
        EntryTime => ("TM-5", "USB 2.0 7.1.20 (Test Mode Entry and Exit)", "the port is in the test mode no later than 3 ms after the status stage of the SetFeature request"),
        ExitAction => ("TM-6", "USB 2.0 7.1.20 (Test Mode Entry and Exit)", "a port leaves a test mode only by the exit action: a power cycle of the device (upstream facing port) or a hub reset (downstream facing port)"),
        PacketPattern => ("TM-7", "USB 2.0 7.1.20 Test_Packet (the table of the test packet)", "every Test_Packet is the DATA0 packet of the 7.1.20 table: 53 data bytes (9 x 00, 8 x AA, 8 x EE, then the stuffing-stress pattern) and its CRC16"),
        JkState => ("TM-8", "USB 2.0 7.1.20 Test_J, Test_K", "in Test_J (Test_K) the port holds the high-speed J (K) state until the exit action"),
        EhsetMap => ("TM-9", "EHSET 1.01 3.3, 3.4", "a host that enumerates the fixture VID 0x1A0A with PID 0x0101 - 0x0108 enters the mode of the PID map (0x0105 is reserved and enters none) and no other mode"),
        EhsetDelay => ("TM-10", "EHSET 1.01 3.4 (SINGLE_STEP_*, HS_HOST_PORT_SUSPEND_RESUME), 4.2, 4.4", "after enumeration the host issues SOFs for 15 s before the first step (single-step request, suspend); the upper bound of 20 s is defined here"),
        EhsetSuspend => ("TM-11", "EHSET 1.01 4.4.1 (EL_39), USB 2.0 7.1.7.5 (TWTREV)", "a suspending host port leaves high-speed 3.0 to 3.125 ms after its last SOF"),
        EhsetResume => ("TM-12", "EHSET 1.01 4.4.2 (EL_41)", "the host sends its first SOF less than 3 ms after the end of its ResumeK"),
        EhsetGap => ("TM-13", "EHSET 1.01 4.2.1 (EL_23), 4.2.2 (EL_22)", "the host sends the DATA packet of a SETUP 88 to 192 bit times after the SETUP token and its ACK 8 to 192 bit times after the device's data"),
    }
}

/// What kind of port runs the mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Port {
    /// an upstream facing port of a device
    Upstream,
    /// a downstream facing hub port
    HubDownstream,
    /// a host controller root port
    Host,
}

/// The state of the device when the request arrives.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DevState {
    Default,
    Address,
    Configured,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hs {
    J,
    K,
    Se0,
    Idle,
}

/// Events (times in ps).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TmEv {
    /// The status stage of a SetFeature(TEST_MODE) request ended at `t`; `accepted`: the device ACKed it.
    Request { t: Ps, selector: u8, bm_request_type: u8, w_index_lo: u8, recipient_ok: bool, accepted: bool, state: DevState },
    /// The port is in `mode` (the line shows it) from `t`.
    Mode { t: Ps, mode: TestMode },
    /// The port left the test mode; `cause_power_cycle` is the exit action.
    Exit { t: Ps, power_cycle: bool },
    /// A line state change in the J / K modes.
    Line { t: Ps, st: Hs },
    /// A packet: SYNC start, end, source (`true` = host / the port under test), the bytes after SYNC.
    Pkt { t0: Ps, t1: Ps, from_host: bool, bytes: Vec<u8> },
    /// EHSET: the fixture was enumerated (`t` = end of the enumeration), VID / PID.
    Enumerated { t: Ps, vid: u16, pid: u16 },
    /// EHSET: the first step after the SOF delay began (the SETUP of GetDescriptor, the IN token, the suspend) at `t`.
    Step { t: Ps },
    /// EHSET: the host's high-speed termination went away (the port suspended) at `t`.
    TermOff { t: Ps },
    /// EHSET: the end of ResumeK at `t` (the K to idle / SE0 transition).
    ResumeKEnd { t: Ps },
}

/// The checker.
pub struct TmChecker {
    rev: Rev,
    port: Port,
    /// the device implements the OTG / embedded host test functions (selectors 06H, 07H)
    otg_fn: bool,
    /// the device's address and highest endpoint number (a token to another address or an unsupported endpoint need not be NAKed)
    addr: u8,
    max_ep: u8,
    v: Vec<Violation<TmRule>>,
    req: Option<(Ps, TestMode)>,
    mode: Option<TestMode>,
    last_pkt_end: Option<Ps>,
    pending_in: Option<Ps>,
    enumerated: Option<Ps>,
    /// PID of the EHSET fixture that was enumerated (VID 0x1A0A) and whether the host entered a mode for it
    fixture: Option<(u16, bool)>,
    resume_k_end: Option<Ps>,
    last_sof_end: Option<Ps>,
    setup_end: Option<Ps>,
    last_dev_data_end: Option<Ps>,
    pub requests: u32,
    pub modes: u32,
    pub packets: u32,
    pub naks: u32,
}

impl TmChecker {
    pub fn new(rev: Rev, port: Port, addr: u8, max_ep: u8) -> TmChecker {
        TmChecker {
            rev,
            port,
            otg_fn: false,
            addr,
            max_ep,
            v: Vec::new(),
            req: None,
            mode: None,
            last_pkt_end: None,
            pending_in: None,
            enumerated: None,
            fixture: None,
            resume_k_end: None,
            last_sof_end: None,
            setup_end: None,
            last_dev_data_end: None,
            requests: 0,
            modes: 0,
            packets: 0,
            naks: 0,
        }
    }

    pub fn with_otg_functions(mut self) -> TmChecker {
        self.otg_fn = true;
        self
    }

    pub fn violations(&self) -> &[Violation<TmRule>] {
        &self.v
    }

    pub fn rules(&self) -> Vec<TmRule> {
        let mut r: Vec<TmRule> = self.v.iter().map(|x| x.rule).collect();
        r.sort();
        r.dedup();
        r
    }

    fn viol(&mut self, rule: TmRule, t: Ps, msg: String) {
        self.v.push(Violation { rule, t, msg });
    }

    pub fn ev(&mut self, e: &TmEv) {
        match e {
            TmEv::Request { t, selector, bm_request_type, w_index_lo, recipient_ok, accepted, state } => {
                self.requests += 1;
                let mode = TestMode::of_selector(*selector, self.rev);
                let supported = match mode {
                    Some(TestMode::OtgEh) => self.otg_fn,
                    Some(_) => true,
                    None => false,
                };
                let well_formed = *bm_request_type == 0 && *w_index_lo == 0 && *recipient_ok;
                let _ = state; // every state may accept the request: Default must (9.4.9), Address and Configured may
                let want = supported && well_formed;
                if mode == Some(TestMode::ForceEnable) && self.port != Port::HubDownstream {
                    // a valid selector the port cannot run: refusing it is right, accepting it is rule TM-3
                    if *accepted {
                        self.viol(TmRule::ForceEnable, *t, "Test_Force_Enable accepted by a port that is not a downstream facing hub port".to_string());
                    }
                } else if *accepted != want {
                    self.viol(
                        TmRule::Selector,
                        *t,
                        format!("selector {selector:#04x} (bmRequestType {bm_request_type:#04x}, wIndex low {w_index_lo:#04x}): the device {} the request, it should {}", if *accepted { "accepted" } else { "refused" }, if want { "accept" } else { "refuse" }),
                    );
                }
                self.req = if *accepted { mode.map(|m| (*t, m)) } else { None };
            }
            TmEv::Mode { t, mode } => {
                self.modes += 1;
                if let Some((t0, m)) = self.req.take() {
                    if *t > t0 + T_ENTRY_MAX {
                        self.viol(TmRule::EntryTime, *t, format!("the port entered the test mode {} ps after the status stage (limit {T_ENTRY_MAX} ps)", *t - t0));
                    }
                    let _ = m;
                }
                self.mode = Some(*mode);
                self.last_pkt_end = None;
            }
            TmEv::Exit { t, power_cycle } => {
                if !*power_cycle && self.mode.is_some() {
                    self.viol(TmRule::ExitAction, *t, "the port left the test mode without the exit action".to_string());
                }
                self.mode = None;
                self.pending_in = None;
            }
            TmEv::Line { t, st } => match (self.mode, st) {
                (Some(TestMode::J), Hs::J) | (Some(TestMode::K), Hs::K) => {}
                (Some(m @ (TestMode::J | TestMode::K)), s) => self.viol(TmRule::JkState, *t, format!("{m:?} mode and the line is {s:?}")),
                _ => {}
            },
            TmEv::Pkt { t0, t1, from_host, bytes } => self.pkt(*t0, *t1, *from_host, bytes),
            TmEv::Enumerated { t, vid, pid } => {
                self.enumerated = Some(*t);
                self.fixture = if *vid == EHSET_VID { Some((*pid, false)) } else { None };
                self.last_sof_end = None;
            }
            TmEv::Step { t } => {
                if let Some(t0) = self.enumerated {
                    let d = t.saturating_sub(t0);
                    if !(T_EHSET_DELAY..=T_EHSET_DELAY_MAX).contains(&d) {
                        self.viol(TmRule::EhsetDelay, *t, format!("first step {d} ps after the enumeration (15 s to 20 s)"));
                    }
                }
            }
            TmEv::TermOff { t } => {
                if let Some(s) = self.last_sof_end {
                    let d = t.saturating_sub(s);
                    if !(T_EHSET_SUSP_MIN..=T_EHSET_SUSP_MAX).contains(&d) {
                        self.viol(TmRule::EhsetSuspend, *t, format!("the port left high-speed {d} ps after the last SOF (3.0 - 3.125 ms)"));
                    }
                }
            }
            TmEv::ResumeKEnd { t } => self.resume_k_end = Some(*t),
        }
        // the mode event of an EHSET run answers the enumeration of the fixture
        if let (TmEv::Mode { mode, t }, Some((pid, seen))) = (e, self.fixture) {
            let _ = seen;
            let bad = match ehset_mode(pid) {
                Some(EhsetMode::Test(m)) => (m != *mode).then(|| format!("entered {mode:?}, the PID map of {pid:#06x} says {m:?}")),
                Some(other) => Some(format!("entered {mode:?}, the PID {pid:#06x} runs {other:?}")),
                None => Some(format!("entered {mode:?} for the reserved PID {pid:#06x}")),
            };
            if let Some(m) = bad {
                self.viol(TmRule::EhsetMap, *t, m);
            }
            self.fixture = Some((pid, true));
        }
    }

    fn pkt(&mut self, t0: Ps, t1: Ps, from_host: bool, bytes: &[u8]) {
        self.packets += 1;
        let bit = |n: f64| Speed::Hs.bits_f(n);
        let parsed = parse(bytes);
        // EHSET steps: SOFs, SETUP + DATA gap, ACK gap
        if let Parsed::Ok(Packet::Sof { .. }) = parsed {
            self.last_sof_end = Some(t1);
        }
        if from_host {
            if let Parsed::Ok(Packet::Token { pid: Pid::Setup, .. }) = parsed {
                self.setup_end = Some(t1);
            } else if let (Parsed::Ok(Packet::Data { .. }), Some(se)) = (&parsed, self.setup_end.take()) {
                let g = t0.saturating_sub(se);
                if g < bit(88.0) || g > bit(192.0) {
                    self.viol(TmRule::EhsetGap, t0, format!("DATA {g} ps after the SETUP token (88 - 192 bit times)"));
                }
            } else if let (Parsed::Ok(Packet::Handshake(Pid::Ack)), Some(de)) = (&parsed, self.last_dev_data_end.take()) {
                let g = t0.saturating_sub(de);
                if g < bit(8.0) || g > bit(192.0) {
                    self.viol(TmRule::EhsetGap, t0, format!("ACK {g} ps after the device data (8 - 192 bit times)"));
                }
            }
        } else if let Parsed::Ok(Packet::Data { .. }) = parsed {
            self.last_dev_data_end = Some(t1);
        }
        // the first SOF after a ResumeK
        if let (Parsed::Ok(Packet::Sof { .. }), Some(k)) = (&parsed, self.resume_k_end.take()) {
            let d = t0.saturating_sub(k);
            if d >= T_EHSET_RESUME_SOF {
                self.viol(TmRule::EhsetResume, t0, format!("first SOF {d} ps after the end of ResumeK (below 3 ms)"));
            }
        }
        match self.mode {
            Some(TestMode::Packet) => {
                if bytes != test_packet_bytes().as_slice() {
                    self.viol(TmRule::PacketPattern, t0, "the test packet differs from the 7.1.20 table".to_string());
                }
                if let Some(e) = self.last_pkt_end {
                    let gap = t0.saturating_sub(e);
                    let min = if self.port == Port::Upstream && self.rev.has(Ecn::Errata2000) { bit(8.0) } else { bit(88.0) };
                    if gap < min || gap > T_PACKET_GAP_MAX {
                        self.viol(TmRule::PacketGap, t0, format!("test packet gap {gap} ps (limits {min} ps - {T_PACKET_GAP_MAX} ps)"));
                    }
                }
                self.last_pkt_end = Some(t1);
            }
            Some(TestMode::Se0Nak) => {
                if from_host {
                    // an IN token to the device with a good CRC is NAKed; a pending one that was never answered is a violation
                    if let Some(tok_end) = self.pending_in.take() {
                        self.viol(TmRule::Se0NakIn, t0, format!("no NAK to the IN token that ended at {tok_end} ps"));
                    }
                    if let Parsed::Ok(Packet::Token { pid: Pid::In, addr, ep }) = parsed {
                        let for_me = addr == self.addr && ep <= self.max_ep;
                        let must = for_me || !self.rev.has(Ecn::Errata2000);
                        if must {
                            self.pending_in = Some(t1);
                        }
                    }
                } else if let Some(tok_end) = self.pending_in.take() {
                    let g = t0.saturating_sub(tok_end);
                    let ok = parsed == Parsed::Ok(Packet::Handshake(Pid::Nak)) && g >= bit(8.0) && g <= bit(192.0);
                    self.naks += 1;
                    if !ok {
                        self.viol(TmRule::Se0NakIn, t0, format!("answer {parsed:?} {g} ps after the IN token (NAK 8 - 192 bit times)"));
                    }
                } else if parsed == Parsed::Ok(Packet::Handshake(Pid::Nak)) || matches!(parsed, Parsed::Ok(_)) {
                    // an answer nobody asked for: a token with a bad CRC or to another device must not be answered (errata)
                    self.viol(TmRule::Se0NakIn, t0, "the port answered a token it must not answer (bad CRC or not addressed to it)".to_string());
                }
            }
            _ => {}
        }
    }

    /// A SetFeature(TEST_MODE) from an upstream port that stays in `mode` is judged at the end: an IN token never answered.
    pub fn finish(&mut self, t: Ps) {
        if let Some(tok_end) = self.pending_in.take() {
            self.viol(TmRule::Se0NakIn, t, format!("no NAK to the IN token that ended at {tok_end} ps"));
        }
        if let Some((pid, false)) = self.fixture.take() {
            if let Some(EhsetMode::Test(m)) = ehset_mode(pid) {
                self.viol(TmRule::EhsetMap, t, format!("no mode entered after the enumeration of PID {pid:#06x}: the map says {m:?}"));
            }
        }
    }
}

// ------------------------------------------------------------------------------------------------------------------------------
// Tick models: the device's test-mode controller and the EHSET host (the Rust twins of `tm_dev.sv` and `ehset_host.sv`).
// ------------------------------------------------------------------------------------------------------------------------------

/// What the test-mode controller sees in a tick (the `a` word of `tm_dev.sv`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TmIn {
    pub req_v: bool,
    pub sel: u8,
    /// bmRequestType 0, wIndex low byte 0, recipient the device
    pub req_ok: bool,
    pub pwr_cycle: bool,
    pub bus_reset: bool,
    pub tok_v: bool,
    pub tok_in: bool,
    pub tok_addr: u8,
    pub tok_ep: u8,
    pub tok_crc_ok: bool,
    /// the port is a downstream facing hub port
    pub hub: bool,
}

impl TmIn {
    pub fn from_word(w: u32) -> TmIn {
        TmIn {
            req_v: w & 1 != 0,
            sel: ((w >> 1) & 0xFF) as u8,
            req_ok: w & (1 << 9) != 0,
            pwr_cycle: w & (1 << 10) != 0,
            bus_reset: w & (1 << 11) != 0,
            tok_v: w & (1 << 12) != 0,
            tok_in: w & (1 << 13) != 0,
            tok_addr: ((w >> 14) & 0x7F) as u8,
            tok_ep: ((w >> 21) & 0xF) as u8,
            tok_crc_ok: w & (1 << 25) != 0,
            hub: w & (1 << 26) != 0,
        }
    }

    pub fn to_word(&self) -> u32 {
        u32::from(self.req_v)
            | (u32::from(self.sel) << 1)
            | (u32::from(self.req_ok) << 9)
            | (u32::from(self.pwr_cycle) << 10)
            | (u32::from(self.bus_reset) << 11)
            | (u32::from(self.tok_v) << 12)
            | (u32::from(self.tok_in) << 13)
            | (u32::from(self.tok_addr & 0x7F) << 14)
            | (u32::from(self.tok_ep & 0xF) << 21)
            | (u32::from(self.tok_crc_ok) << 25)
            | (u32::from(self.hub) << 26)
    }
}

/// What it drives (the `b` word).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TmOut {
    pub acc_v: bool,
    pub acc: bool,
    /// 0 none, else the selector of the mode
    pub mode: u8,
    pub nak_v: bool,
    pub pkt_v: bool,
    pub pkt_bad: bool,
    /// 0 idle, 1 J, 2 K
    pub line: u8,
    pub exited: bool,
}

impl TmOut {
    pub fn to_word(&self) -> u32 {
        u32::from(self.acc_v) | (u32::from(self.acc) << 1) | (u32::from(self.mode & 7) << 2) | (u32::from(self.nak_v) << 5) | (u32::from(self.pkt_v) << 6) | (u32::from(self.pkt_bad) << 7) | (u32::from(self.line & 3) << 8) | (u32::from(self.exited) << 10)
    }

    pub fn from_word(w: u32) -> TmOut {
        TmOut { acc_v: w & 1 != 0, acc: w & 2 != 0, mode: ((w >> 2) & 7) as u8, nak_v: w & 0x20 != 0, pkt_v: w & 0x40 != 0, pkt_bad: w & 0x80 != 0, line: ((w >> 8) & 3) as u8, exited: w & 0x400 != 0 }
    }
}

/// Fault knobs of the controller (`tm_dev.sv` `fault` input 1 - 10).
pub type TmFault = u8;

/// The device's test-mode controller; `tick` is 100 ns.
#[derive(Clone, Debug)]
pub struct TmDevice {
    pub fault: TmFault,
    entry_ticks: u64,
    gap_ticks: u64,
    pending: u8,
    cnt: u64,
    mode: u8,
    pkt_cnt: u64,
    line_cnt: u64,
}

impl TmDevice {
    pub fn new(tick: Ps, fault: TmFault) -> TmDevice {
        let t = |us: Ps| (us * US).div_ceil(tick);
        TmDevice {
            fault,
            entry_ticks: if fault == 1 { t(3_500) } else { t(1_000) },
            gap_ticks: if fault == 4 { t(130) } else { t(60) },
            pending: 0,
            cnt: 0,
            mode: 0,
            pkt_cnt: 0,
            line_cnt: 0,
        }
    }

    pub fn tick(&mut self, i: &TmIn) -> TmOut {
        let f = self.fault;
        let mut o = TmOut::default();
        if i.pwr_cycle {
            self.mode = 0;
            self.pending = 0;
            self.cnt = 0;
            o.exited = true;
        } else {
            if i.req_v {
                let mut valid = (1..=4).contains(&i.sel) || (i.sel == 5 && (i.hub || f == 9));
                if f == 5 && i.sel == 9 {
                    valid = true;
                }
                if f == 10 && i.sel == 1 {
                    valid = false;
                }
                valid &= i.req_ok;
                o.acc_v = true;
                o.acc = valid;
                if valid {
                    self.pending = i.sel;
                    self.cnt = 0;
                }
            }
            if self.pending != 0 {
                self.cnt += 1;
                if self.cnt >= self.entry_ticks {
                    self.mode = self.pending;
                    self.pending = 0;
                    self.pkt_cnt = 0;
                    self.line_cnt = 0;
                }
            }
            if f == 6 && i.bus_reset && self.mode != 0 {
                self.mode = 0;
                o.exited = true;
            }
            if self.mode == 4 {
                self.pkt_cnt += 1;
                if self.pkt_cnt >= self.gap_ticks {
                    o.pkt_v = true;
                    o.pkt_bad = f == 7;
                    self.pkt_cnt = 0;
                }
            }
            if self.mode == 3 && i.tok_v && i.tok_in {
                let mut respond = i.tok_crc_ok && i.tok_addr == 5 && i.tok_ep <= 3;
                if f == 2 {
                    respond |= !i.tok_crc_ok;
                }
                if f == 3 {
                    respond = false;
                }
                o.nak_v = respond;
            }
        }
        o.mode = self.mode;
        if self.mode == 1 || self.mode == 2 {
            self.line_cnt += 1;
            o.line = self.mode;
            if f == 8 && self.mode == 1 && self.line_cnt == 300 {
                o.line = 2;
            }
        }
        o
    }
}

/// The EHSET host's inputs / outputs (the words of `ehset_host.sv`; one tick = one microframe, 125 us).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EhIn {
    pub enum_v: bool,
    pub pid: u16,
    pub vid_ok: bool,
}

impl EhIn {
    pub fn from_word(w: u32) -> EhIn {
        EhIn { enum_v: w & 1 != 0, pid: ((w >> 1) & 0xFFFF) as u16, vid_ok: w & (1 << 17) != 0 }
    }

    pub fn to_word(&self) -> u32 {
        u32::from(self.enum_v) | (u32::from(self.pid) << 1) | (u32::from(self.vid_ok) << 17)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EhOut {
    pub sof_v: bool,
    pub mode_v: bool,
    /// selector of the entered mode
    pub mode: u8,
    pub step_v: bool,
    pub term_off: bool,
    pub k_end: bool,
    pub done: bool,
}

impl EhOut {
    pub fn to_word(&self) -> u32 {
        u32::from(self.sof_v) | (u32::from(self.mode_v) << 1) | (u32::from(self.mode & 7) << 2) | (u32::from(self.step_v) << 5) | (u32::from(self.term_off) << 6) | (u32::from(self.k_end) << 7) | (u32::from(self.done) << 8)
    }

    pub fn from_word(w: u32) -> EhOut {
        EhOut { sof_v: w & 1 != 0, mode_v: w & 2 != 0, mode: ((w >> 2) & 7) as u8, step_v: w & 0x20 != 0, term_off: w & 0x40 != 0, k_end: w & 0x80 != 0, done: w & 0x100 != 0 }
    }
}

/// The EHSET host: reacts to the fixture's VID / PID (3.3, 3.4). Phases are counted in ticks (microframes).
#[derive(Clone, Debug)]
pub struct EhsetHost {
    pub fault: u8,
    st: EhSt,
    cnt: u64,
    pid: u16,
    delay: u64,
    susp: u64,
    sof_after: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum EhSt {
    Idle,
    ModeWait,
    Sofs,
    Suspending,
    Suspended,
    ResumeK,
    AfterK,
    Done,
}

/// 15 s in microframes.
pub const EH_DELAY_TICKS: u64 = 120_000;
/// ResumeK of 20 ms in microframes.
pub const EH_K_TICKS: u64 = 160;

impl EhsetHost {
    pub fn new(fault: u8) -> EhsetHost {
        EhsetHost {
            fault,
            st: EhSt::Idle,
            cnt: 0,
            pid: 0,
            delay: if fault == 2 { 112_000 } else { EH_DELAY_TICKS },
            susp: if fault == 3 { 26 } else { 24 },
            sof_after: if fault == 4 { 25 } else { 2 },
        }
    }

    pub fn tick(&mut self, i: &EhIn) -> EhOut {
        let mut o = EhOut::default();
        let st0 = self.st;
        if i.enum_v && self.st == EhSt::Idle {
            self.pid = i.pid;
            self.cnt = 0;
            self.st = match (i.vid_ok, i.pid) {
                (true, 0x0101..=0x0104) => EhSt::ModeWait,
                (true, 0x0106..=0x0108) => EhSt::Sofs,
                _ => EhSt::Done,
            };
        }
        match st0 {
            EhSt::ModeWait => {
                self.cnt += 1;
                if self.cnt >= 8 {
                    let m = match self.pid {
                        0x0101 => 3,
                        0x0102 => 1,
                        0x0103 => 2,
                        _ => 4,
                    };
                    o.mode_v = true;
                    o.mode = if self.fault == 1 && self.pid == 0x0102 { 2 } else { m };
                    self.st = EhSt::Done;
                }
            }
            EhSt::Sofs => {
                o.sof_v = true;
                self.cnt += 1;
                if self.cnt >= self.delay {
                    o.step_v = true;
                    match self.pid {
                        0x0106 => {
                            o.sof_v = false;
                            self.cnt = 0;
                            self.st = EhSt::Suspending;
                        }
                        _ => self.st = EhSt::Done,
                    }
                }
            }
            EhSt::Suspending => {
                self.cnt += 1;
                if self.cnt >= self.susp {
                    o.term_off = true;
                    self.cnt = 0;
                    self.st = EhSt::Suspended;
                }
            }
            EhSt::Suspended => {
                self.cnt += 1;
                if self.cnt >= EH_DELAY_TICKS {
                    self.cnt = 0;
                    self.st = EhSt::ResumeK;
                }
            }
            EhSt::ResumeK => {
                self.cnt += 1;
                if self.cnt >= EH_K_TICKS {
                    o.k_end = true;
                    self.cnt = 0;
                    self.st = EhSt::AfterK;
                }
            }
            EhSt::AfterK => {
                self.cnt += 1;
                if self.cnt >= self.sof_after {
                    o.sof_v = true;
                    self.st = EhSt::Done;
                }
            }
            EhSt::Idle | EhSt::Done => {}
        }
        o.done = self.st == EhSt::Done && !o.sof_v;
        o
    }
}
