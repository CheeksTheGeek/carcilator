// SPDX-License-Identifier: GPL-3.0-or-later
//! A spec-correct LTSSM core for the spec mode (PCI Express Base 6.0 4.2.7: Detect, Polling, Configuration, L0 and the whole of
//! Recovery: RcvrLock, Equalization phases 0..3, Speed, RcvrCfg, Idle) written at the ordered-set level.
//!
//! The core is transport agnostic: one [`Ltssm::step`] is one *slot* (one ordered set of 16 symbol times on every lane: a TS at
//! 8b/10b, a block at 128b/130b, 16 symbols at 1b/1b). The caller passes what each lane received in the slot ([`RxOs`], `None` = nothing
//! new) and gets what each lane transmits in the next slot ([`TxOs`]). Bindings: `trainnode.rs` (lane pins), the PIPE MAC of
//! `crates/pcie-pipe` (PIPE words) and, as the model to transliterate, `rtl/pipe_ref`.
//!
//! Time. Timeouts of the specification are in milliseconds; a model that counts slots cannot afford 24 ms at 2.5 GT/s, so they are
//! scaled: one "model millisecond" is [`MS`] slots (defined here). Counted symbol/OS numbers (1024 TS1, 8 consecutive, 16 TS2 after
//! receiving one, 128 TS2 with speed_change, 32 TS between EIEOS) are the specification's. Electrical idle times of Recovery.Speed use the
//! slot duration of the rate being left (800 ns / 6 us from the text).
//!
//! Equalization. The evaluation of a link partner's transmitter settings is implementation specific (4.2.7.4.2); here the requester walks
//! a list of candidate presets, then one coefficient request derived from the best one, and, when `probe_illegal` is set, one request
//! that breaks rule 4.b of 4.2.4.1 and must come back with Reject Coefficient Values set. The score of a preset is [`score`] (defined
//! here). The coefficient values of the presets of Chapter 8 are not in the extract this was written from: [`preset_coef`] is defined here
//! (full swing 24, low frequency 8; every row satisfies the rules a to d of 4.2.4.1).
#![allow(clippy::collapsible_if, clippy::type_complexity, clippy::field_reassign_with_default, clippy::manual_memcpy, clippy::needless_range_loop)]

use super::compl::{self, Pat, Setting};
use super::os;
use super::tsx::{ModTs, TsKind, TsMsg};

pub const PAD: u8 = os::PAD;
/// Slots per "model millisecond" (defined here).
pub const MS: u32 = 600;
/// Full swing / low frequency advertised in Phase 1 (defined here).
pub const FS: u8 = 24;
pub const LF: u8 = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Dsp,
    Usp,
}

/// Rate index: 0 = 2.5, 1 = 5.0, 2 = 8.0, 3 = 16.0, 4 = 32.0, 5 = 64.0 GT/s.
pub type RateIx = u8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Coding {
    B8b10b,
    B128,
    B1b1b,
}

pub fn coding(r: RateIx) -> Coding {
    match r {
        0 | 1 => Coding::B8b10b,
        2..=4 => Coding::B128,
        _ => Coding::B1b1b,
    }
}

/// Slot duration in nanoseconds-times-1000 (16 symbol times; 130 bits / 128 for the 128b/130b rates is ignored).
pub fn slot_ps(r: RateIx) -> u64 {
    match r {
        0 => 64_000,
        1 => 32_000,
        2 => 16_000,
        3 => 8_000,
        4 => 4_000,
        _ => 2_000,
    }
}

/// Supported Link Speeds (Data Rate Identifier bits 5:1, Table 4-25) for a highest rate.
pub fn speeds_bits(max: RateIx) -> u8 {
    match max {
        0 => 0b00001,
        1 => 0b00011,
        2 => 0b00111,
        3 => 0b01111,
        4 => 0b11111,
        _ => 0b10111,
    }
}

/// The highest rate a Supported Link Speeds field names.
pub fn max_of_bits(b: u8) -> RateIx {
    match b & 0x1F {
        0b10111 => 5,
        0b11111 => 4,
        0b01111 => 3,
        0b00111 => 2,
        0b00011 => 1,
        _ => 0,
    }
}

/// Highest rate advertised by a Data Rate Identifier symbol.
pub fn adv_max(rate_id: u8) -> RateIx {
    max_of_bits(rate_id >> 1)
}

pub const RATE_SPEED_CHANGE: u8 = 0x80;
pub const RATE_AUTONOMOUS: u8 = 0x40;

/// What a lane received in a slot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RxOs {
    /// Electrical idle (nothing on the lane).
    Quiet,
    Ts(TsMsg),
    Eieos,
    Eios,
    Sds,
    /// A SKP OS (Standard or Control).
    Skp,
    /// A Control SKP OS at 128b/130b, as the receive side of a Retimer's Pseudo Port sees it (`TrainNode::rx_tap`): the Retimer forwards a Control SKP OS as one (it precedes the SDS
    /// at 16.0 GT/s and above, 4.2.7.4.5). Everywhere else a Control SKP OS is `Skp`.
    CtlSkp,
    /// Idle data (logical idle symbols in a Data Block / IDL tokens / an IDLE flit).
    Idle,
    /// Anything else (a Data Block carrying packets, a flit).
    Data,
}

/// What a lane transmits in a slot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TxOs {
    Quiet,
    Ts(TsMsg),
    Eieos,
    Eios,
    Sds,
    /// Control SKP OS (before the SDS at 16 GT/s and above, after it in flit mode).
    CtlSkp,
    /// A Retimer in Forwarding mode forwards the SKP Ordered Set it received (4.3.6.7) in the time the received one took (4 Symbol Times at 8b/10b, a Block above): it takes
    /// the place of the transmitter's own scheduled one.
    Skp,
    Idle,
    /// Loopback Follower in Loopback.Active / Exit: retransmit the received bits unmodified (4.2.7.10.2). The lane codec does it, not this core.
    Loop,
    /// One slot (16 symbol times) of the compliance pattern; the lane codec keeps the pattern position. `modified`: the Modified Compliance Pattern
    /// on every lane; `special`: a Jitter Measurement / Toggle Pattern on lane `n` and `n + 8` (`None` lane: on all lanes) and the Compliance Pattern
    /// on the others; `preset` is carried in block 2 / 3 of the 128b/130b pattern; `rate` the pattern's rate.
    Comp { modified: bool, special: Option<(Pat, Option<u8>)>, preset: u8 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum St {
    DetectQuiet,
    DetectActive,
    PollActive,
    PollConfig,
    PollCompliance,
    CfgLwStart,
    CfgLwAccept,
    CfgLnWait,
    CfgLnAccept,
    CfgComplete,
    CfgIdle,
    L0,
    LoopEntry,
    LoopActive,
    LoopExit,
    RcvrLock,
    Equalization,
    Speed,
    RcvrCfg,
    RecIdle,
}

/// Transmitter coefficient setting (magnitudes, 4.2.4.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Coef {
    pub pre: u8,
    pub pre2: u8,
    pub cur: u8,
    pub post: u8,
}

/// Coefficients of preset P0..P10 / Q0..Q10 (defined here, see the module comment).
pub fn preset_coef(p: u8) -> Option<Coef> {
    let t: [(u8, u8, u8); 11] = [(0, 18, 6), (0, 20, 4), (0, 19, 5), (0, 22, 2), (0, 24, 0), (3, 21, 0), (2, 22, 0), (3, 18, 3), (3, 19, 2), (2, 22, 0), (0, 16, 8)];
    t.get(p as usize).map(|&(pre, cur, post)| Coef { pre, pre2: 0, cur, post })
}

/// What a PHY says about its transmitter at one rate: the coefficients of presets P0..P10, and FS / LF (PIPE Rev 7.1 LocalFS / LocalLF,
/// LocalTxPresetCoefficients).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LocalRate {
    pub presets: [Coef; 11],
    pub fs: u8,
    pub lf: u8,
}

/// The local transmitter source of an [`Ltssm`]: per rate, the table a PHY reported, or nothing (the tables of this file, [`FS`], [`LF`]).
/// With `ext_eval` the evaluation of the partner's settings is not [`score`] but the Figure of Merit a PHY reports (the equalization
/// requester holds its search until [`Ltssm::eval_response`]).
#[derive(Clone, Debug, Default)]
pub struct LocalEq {
    pub rates: [Option<LocalRate>; 6],
    pub ext_eval: bool,
}

/// The rules a to d of 4.2.4.1 for a coefficient request against the receiver's own FS / LF.
pub fn coef_legal(c: Coef, fs: u8, lf: u8) -> bool {
    let a = c.pre <= fs / 4;
    let b = u16::from(c.pre) + u16::from(c.pre2) + u16::from(c.cur) + u16::from(c.post) == u16::from(fs);
    let cc = i16::from(c.cur) - i16::from(c.pre) + i16::from(c.pre2) - i16::from(c.post) >= i16::from(lf);
    let d = c.pre2 <= fs / 8;
    a && b && cc && d
}

/// Receiver evaluation of a transmitter setting (defined here): more cursor is better, preshoot costs less than de-emphasis.
pub fn score(c: Coef) -> i32 {
    i32::from(c.cur) * 4 - i32::from(c.pre) * 2 - i32::from(c.post) * 3
}

/// The Hamming-like check of the model: a request is a preset request or a coefficient request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Req {
    Preset(u8),
    Coef(Coef),
}

/// Alternate protocol / Modified TS configuration of a port (Table 4-27, 4-30).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AltCfg {
    /// Downstream Port: the request it makes; Upstream Port: the protocol it supports (vendor id, details).
    pub vendor: u16,
    pub details: u16,
    pub info2: [u8; 3],
}

#[derive(Clone, Debug)]
pub struct Cfg {
    pub role: Role,
    pub lanes: usize,
    /// Highest rate the port supports.
    pub max_rate: RateIx,
    /// Flit Mode Supported (Data Rate Identifier bit 0).
    pub flit: bool,
    /// Enhanced Link Behavior Control advertised (training control bits 7:6) while LinkUp = 0 at 32 GT/s and above.
    pub eq_adv: u8,
    /// This port's receivers ask the partner's transmitter to precode at 32 / 64 GT/s (Transmitter Precode Request).
    pub precode_req: bool,
    /// Downstream: preset the Downstream Port transmitter starts with, per rate (Lane Equalization Control entries).
    pub dsp_preset: [u8; 6],
    /// Downstream: preset it asks the Upstream Port to start with, per rate (sent in the EQ TS2).
    pub usp_preset: [u8; 6],
    /// Presets the requester evaluates in Phase 2 / 3 (best of them wins).
    pub cands: Vec<u8>,
    /// Per-lane candidate lists (lane index; an empty or missing entry uses `cands`): each Lane equalizes independently, its requests, the partner's
    /// reflections and the setting it ends with are its own (4.2.7.4.2: "per-Lane" EC, preset and coefficient fields).
    pub lane_cands: Vec<Vec<u8>>,
    /// L0p capability (Link Upconfigure / L0p Capability, TS2 Data Rate Identifier bit 6, 4.2.7.3.5): advertised in Configuration.Complete in Flit Mode.
    pub l0p: bool,
    /// This Ltssm is a Retimer Pseudo Port (4.3): at 2.5 GT/s its TS2 carry Retimer Present (symbol 5 bit 4) and, when the other Pseudo Port of the Retimer
    /// received a TS2 with that bit set, Two Retimers Present (bit 5) (4.3.6.7 p.578); at 16.0 GT/s and above its Phase 2 TS1 carry Retimer Equalization
    /// Extend (4.3.7.2.1.2 p.588) and its equalization timeouts are the Retimer's (Phase 2 32 ms, Phase 3 2.5 ms at 8.0 GT/s and 22 ms above, 4.3.7.2).
    pub pseudo_port: bool,
    /// Retimer Presence Detect Supported / Two Retimers Presence Detect Supported of Link Capabilities 2 (4.2.7.3.5): the Port records the Retimer Present and
    /// Two Retimers Present bits it received in the eight consecutive TS2 of Configuration.Complete at 2.5 GT/s.
    pub retimer_detect: bool,
    pub two_retimers_detect: bool,
    /// Make one illegal coefficient request per requesting phase (expects Reject Coefficient Values).
    pub probe_illegal: bool,
    /// Alternate protocol (Downstream: the request; Upstream: what it supports).
    pub alt: Option<AltCfg>,
    /// Target rate (Downstream: the rate it drives the link to once in L0).
    pub target: RateIx,
    /// Repeat the equalization of the next hop even if done (Perform Equalization / redo).
    pub redo_eq: bool,
    /// SRIS clocking bit (symbol 4 bit 7 in Configuration of a Downstream Port).
    pub sris: bool,
    /// Modified TS training control (Table 4-27 symbol 5 bits 0, 1): Equalization Bypass to Highest NRZ Rate Support, No Equalization Needed.
    pub mod_bypass: bool,
    pub mod_noeq: bool,
    /// Be the Loopback Lead once Configuration.Linkwidth.Start is reached (one shot: cleared when Loopback.Exit completes).
    pub loop_lead: Option<LbCfg>,
    /// Link Control 2 compliance bits and the test apparatus knob (all clear: Polling.Compliance is only entered by the sequence of 4.2.7.2.1 when
    /// the partner is silent for 24 ms).
    pub compl: ComplCfg,
    /// A x12 Link (Base 5.0 and earlier only: Base 6.0 4.2.5.11 p.441 lists x1, x2, x4, x8, x16; 5.0 4.2.4.11 p.310 adds x12 and x32). Non-flit,
    /// up to 32.0 GT/s; [`TrainNode`](super::trainnode::TrainNode) refuses 12 lanes without it.
    pub x12: bool,
}

impl Cfg {
    pub fn new(role: Role, lanes: usize, max_rate: RateIx) -> Cfg {
        Cfg {
            role,
            lanes,
            max_rate,
            flit: max_rate >= 5,
            eq_adv: 0,
            precode_req: false,
            dsp_preset: [4; 6],
            usp_preset: [7; 6],
            cands: vec![7, 5, 4],
            lane_cands: vec![],
            l0p: false,
            pseudo_port: false,
            retimer_detect: false,
            two_retimers_detect: false,
            probe_illegal: true,
            alt: None,
            target: max_rate,
            redo_eq: false,
            sris: false,
            mod_bypass: false,
            mod_noeq: false,
            loop_lead: None,
            compl: ComplCfg::default(),
            x12: false,
        }
    }
}

/// A Loopback Lead's directive (4.2.7.10.1, the Link has LinkUp = 0): the Port is "directed, in an implementation specific manner" to become the
/// Loopback Lead when it reaches Configuration.Linkwidth.Start.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LbCfg {
    /// The highest rate the Lead takes the Link to (it advertises no more than this in its Loopback.Entry TS1s).
    pub rate: RateIx,
    /// Compliance Receive bit (symbol 5 bit 4) in the Loopback.Entry TS1s: the Follower goes straight to Loopback.Active, the Lead after 2 ms.
    pub compliance_receive: bool,
    /// Transmit Modified Compliance Pattern in Loopback (symbol 5 bit 5); only meaningful with 32.0 GT/s or higher support (carried, not acted on).
    pub modified: bool,
    /// The 'Lane under test' (4.2.7.10.1 pp.522-523): the Lead is directed to perform the 32.0 / 64.0 GT/s equalization procedure on this one active Lane before
    /// Loopback.Active (`perform_equalization_for_loopback`; defined for LinkUp = 0 only). The 16 TS1 before the rate change carry Enhanced Link Behavior
    /// Control 01b on it, the Follower finds the lane by them.
    pub lut: Option<u8>,
}

/// Training Control bits of a Loopback.Entry TS1 (Table 4-25 symbol 5): Loopback bit 2, Compliance Receive bit 4, Transmit Modified Compliance
/// Pattern in Loopback bit 5.
pub const CTL_LOOPBACK: u8 = 0x04;
/// Training Control bits 7:6 of a TS1 / TS2: Enhanced Link Behavior Control (Table 4-25 symbol 5); 01b in the TS1 that start the Lane under test procedure.
pub const CTL_ELBC_01: u8 = 0x40;
pub const CTL_COMPLIANCE_RX: u8 = 0x10;
pub const CTL_MODIFIED_LB: u8 = 0x20;
/// TS2 Training Control (Table 4-26 symbol 5) at 2.5 GT/s: Retimer Present, Two Retimers Present.
pub const CTL_RETIMER_PRESENT: u8 = 0x10;
pub const CTL_TWO_RETIMERS: u8 = 0x20;

/// 4.2.7.10.1: a Lead sends this many consecutive TS1 before the EIOSQ that precedes a data rate change.
pub const LB_TS1_BEFORE_RATE_CHANGE: u32 = 16;
/// 4.2.7.10.1 / 4.2.7.10.3: electrical idle of the Lead (rate change) 1 ms, of the Follower (rate change) 2 ms, of both after Loopback.Exit 2 ms;
/// Compliance Receive: Loopback.Active after 2 ms. In picoseconds.
pub const LB_LEAD_EI_PS: u64 = 1_000_000_000;
pub const LB_FOLLOWER_EI_PS: u64 = 2_000_000_000;
pub const LB_EXIT_EI_PS: u64 = 2_000_000_000;
pub const LB_COMPLIANCE_RX_PS: u64 = 2_000_000_000;
/// 4.2.7.10.2: the Follower leaves Loopback.Active after this many consecutive EIOS; 4.2.7.10.3: the Lead sends one EIOS (2.5 GT/s only Ports)
/// or eight.
pub const LB_EXIT_EIOS: u32 = 4;
pub const LB_LEAD_EXIT_EIOS: u32 = 8;
/// Loopback.Entry gives up after this many slots of TS1 exchange (4.2.7.10.1 says "an implementation specific timeout of less than 100 ms":
/// 60 model milliseconds, defined here).
pub const LB_ENTRY_TIMEOUT_MS: u32 = 60;

/// The Link Control 2 Register bits that steer Polling.Compliance (4.2.7.2.1 p.457, 4.2.7.2.2 pp.458-462) and the test apparatus knob that enters
/// the partner into it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ComplCfg {
    /// Enter Compliance (bit 4): Polling.Active goes to Polling.Compliance at once, before any TS1 is sent.
    pub enter: bool,
    /// Enter Modified Compliance (with `enter`): the Modified Compliance Pattern.
    pub modified: bool,
    /// Target Link Speed (the rate of the pattern when entered by `enter`).
    pub target: RateIx,
    /// Compliance Preset / De-emphasis Value (bits 15:12) when `target` is 8.0 GT/s or above; at 5.0 GT/s 1 selects -3.5 dB.
    pub preset: u8,
    /// A test apparatus: the TS1 of Polling.Active carry the Compliance Receive bit (and not the Loopback bit), which sends the partner to
    /// Polling.Compliance with the Modified Compliance Pattern at the highest common rate.
    pub send_compliance_receive: bool,
}

/// How Polling.Compliance was entered (selects the exit rules of 4.2.7.2.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ComplEntry {
    /// The Enter Compliance bit of Link Control 2.
    LinkControl2,
    /// Eight consecutive TS1 with the Compliance Receive bit.
    Ts1Bits,
    /// The compliance setting sequence (a load board toggling the Lane, or no Receiver activity within 24 ms).
    Sequence,
}

/// Electrical idle between the data rate leaving and the new data rate in Polling.Compliance: "greater than 1 ms but not to exceed 2 ms" (4.2.7.2.2
/// p.460); 1.5 ms. In picoseconds.
pub const COMPL_EI_PS: u64 = 1_500_000_000;
/// Consecutive EIOS before Polling.Compliance's electrical idle when leaving (4.2.7.2.2 p.462).
pub const COMPL_EXIT_EIOS: u32 = 8;

/// Bookkeeping of the equalization of one Recovery.Equalization visit.
#[derive(Clone, Debug, Default)]
struct EqState {
    phase: u8,
    /// Transmitter setting in use (what our TX does now) and the preset that produced it.
    tx_coef: Coef,
    tx_preset: u8,
    /// Responder: the last request accepted or rejected (reflected back) and its key.
    refl: Option<(Req, bool)>,
    last_key: Option<(bool, u8, Coef)>,
    /// Requester: requests not yet made, the request on the wire, slots since it started, and the best accepted one.
    todo: Vec<Req>,
    cur: Option<Req>,
    since: u32,
    best: Option<(Req, Coef, i32)>,
    /// All requests made and the final one re-made after the search.
    finishing: bool,
    done_req: bool,
    /// Peer's FS / LF from the phase where it advertises them (legality of our requests).
    peer_fs: u8,
    peer_lf: u8,
    rejected: u32,
    accepted: u32,
    /// 64 GT/s: the EC = 01b step of Phase 1 and the TS0 -> TS1 switch.
    p1_ec1: bool,
    ts1_now: bool,
    /// Requester search stage (presets, coefficient request, illegal probe, winner).
    stage: u8,
}

/// Counters the harnesses and tests read.
#[derive(Clone, Debug, Default)]
pub struct Stats {
    pub slots: u64,
    pub eq_phases: [u32; 4],
    pub eq_requests: u32,
    pub eq_rejects: u32,
    pub speed_changes: u32,
    pub fallbacks: u32,
    pub timeouts: u32,
    pub eieos: u32,
    pub ts_tx: [u32; 3],
    /// Loopback: entered, reached Active, rate changes made inside Loopback.Entry, Loopback.Exit completed.
    pub lb_entered: u32,
    pub lb_active: u32,
    pub lb_rate_changes: u32,
    pub lb_exits: u32,
    /// Polling.Compliance entered / left, and the number of the last compliance setting used.
    pub comp_entered: u32,
    pub comp_exits: u32,
    pub comp_setting: u32,
}

const SPEED_EI_OK_PS: u64 = 800_000;
const SPEED_EI_BAD_PS: u64 = 6_000_000;

pub struct Ltssm {
    pub cfg: Cfg,
    pub st: St,
    rate: RateIx,
    /// Rate to receive in (changes to the new rate while in Recovery.Speed).
    rx_rate: RateIx,
    slot: u64,
    in_st: u32,
    /// Link and lane numbers set after Configuration.
    link_no: u8,
    lane_no: Vec<u8>,
    /// Per-lane run of received TS that meet the state's predicate.
    runs: Vec<u32>,
    runs2: Vec<u32>,
    runs3: Vec<u32>,
    ei_lane: Vec<bool>,
    tx_mark: u32,
    tx_mark_sc: u32,
    sc_marked: bool,
    speed_rx: bool,
    got8: bool,
    key_run: (Option<(bool, u8, Coef)>, u32),
    seen_ts: Vec<Option<TsMsg>>,
    tx_ts: u32,
    ts_since_eieos: u32,
    eieos_burst: u8,
    rx_first_ts2: bool,
    ts2_after_rx: u32,
    ts_ctl_after: u32,
    idle_rx: u32,
    idle_tx: u32,
    // ---- Recovery variables (4.2.7.4)
    directed: bool,
    changed_speed_recovery: bool,
    successful: bool,
    entry_rate: RateIx,
    new_rate: RateIx,
    start_eq_w_preset: bool,
    eq_done: [bool; 6],
    idle_to_rlock: u8,
    /// What the partner advertised (last eight consecutive TS2 / Configuration.Complete).
    pub remote_rate_id: u8,
    remote_adv: RateIx,
    remote_eq_adv: u8,
    remote_mod_ctl: u8,
    /// Highest rate this visit to Recovery advertises.
    adv_rate: RateIx,
    pub flit_neg: bool,
    pub eq_bypass: bool,
    pub no_eq: bool,
    /// Where the local transmitter's presets, FS / LF and the evaluation of the partner's settings come from (a PIPE PHY behind the message bus,
    /// `crates/pcie-pipe`); the defaults are the tables of this file.
    pub local: LocalEq,
    /// Lane `l`'s pending evaluation request (the accepted setting of the partner's transmitter to be evaluated by the receiver) and its answer.
    eval_req: Vec<Option<Coef>>,
    eval_val: Vec<Option<(Coef, i32)>>,
    /// Count of requests the partner answered with Reject Coefficient Values, per lane (an `InvalidRequest` for a MAC).
    eval_rej: Vec<u32>,
    /// Presets recorded from the received EQ TS2 (per rate).
    rx_preset: [Option<u8>; 6],
    /// Peer asked us to precode at this rate / we precode at this rate.
    peer_precode_req: [bool; 6],
    pub tx_precode: bool,
    pub rx_precode: bool,
    eq: EqState,
    entered_from: St,
    ei_wait: u32,
    ei_started: bool,
    eios_sent: u8,
    /// Persisted settings per rate (4.2.4: stored from the last equalization).
    pub stored: [Option<(u8, Coef)>; 6],
    /// Per-lane equalization state: `eq` is Lane 0's, `eq_l[l]` (l >= 1) the others'; [`Ltssm::lane_in`] swaps one in. The setting each lane ended
    /// with per rate is in `stored_l`.
    eq_l: Vec<EqState>,
    key_run_l: Vec<(Option<(bool, u8, Coef)>, u32)>,
    stored_l: Vec<[Option<(u8, Coef)>; 6]>,
    cur_lane: usize,
    /// Retimer Presence Detected / Two Retimers Presence Detected (Link Status 2) and the bits of the last TS2 received at 2.5 GT/s (this side / the other
    /// Pseudo Port of the Retimer).
    pub retimer_present_detected: bool,
    pub two_retimers_detected: bool,
    rt_rx: (bool, bool),
    rt_other: bool,
    ext0: Vec<u32>,
    force_recovery: bool,
    /// Alternate protocol negotiation result.
    pub alt_result: Option<(u16, u16)>,
    alt_state: u8,
    modts_on: bool,
    pub log: Vec<(u64, St, RateIx)>,
    pub stats: Stats,
    /// A speed change the caller (Downstream Port) asked for and that is waiting for L0.
    want: Option<RateIx>,
    req_eq_pending: bool,
    pub linkup: bool,
    /// L0p was negotiated in Configuration.Complete (both Ports sent and received the L0p Capability bit, TS2 Data Rate Identifier bit 6, in Flit Mode).
    pub l0p_capable: bool,
    /// Pre-recovery L0 flit state: Flit Mode is only known after Configuration.Complete.
    pub eq_log: Vec<String>,
    // ---- Loopback (4.2.7.10)
    lb_lead: bool,
    /// 0 TS1 exchange, 1 EIOS, 2 electrical idle, 3 (Follower) TS1 exchange after a rate change
    lb_stage: u8,
    lb_common: RateIx,
    lb_ts: u32,
    lb_wait: u64,
    lb_comp_tx: bool,
    lb_rx_comp: bool,
    lb_eios: u32,
    lb_start: u32,
    lb_exit_req: bool,
    /// Loopback entered from Recovery (LinkUp = 1, 4.2.7.10.1 "entered from Recovery"): the Lead armed by [`Ltssm::request_loopback`], and the run of consecutive
    /// TS1 with the Loopback bit the Follower received in Recovery.Idle.
    loop_req: Option<LbCfg>,
    lb_from_rec: bool,
    lb_ts1_run: u32,
    lb_rate_done: bool,
    lb_quiet_seen: bool,
    /// The 'Lane under test' procedure (4.2.7.10.1 pp.522-526): the lane, the rates the equalization is performed at (32.0, then 64.0 GT/s), how many are done,
    /// Recovery.Equalization entered from Loopback.Entry (`perform_equalization_for_loopback` = 1b), Loopback.Entry entered from Recovery.Equalization.
    lb_lut: Option<usize>,
    lb_eq_rates: Vec<RateIx>,
    lb_eq_idx: usize,
    lb_in_eq: bool,
    lb_from_eq: bool,
    lb_lut_hint: Option<usize>,
    /// `transmit_modified_compliance_pattern_in_loopback` (4.2.7.10.1 p.525): the Lead's TS1 that directed the Follower carried the Transmit Modified Compliance Pattern in
    /// Loopback bit; the Lead's own choice (`LbCfg::modified`).
    lb_mcp: bool,
    // ---- Polling.Compliance (4.2.7.2.2)
    comp_idx: usize,
    comp_entry: ComplEntry,
    comp_stage: u8,
    comp_wait: u64,
    comp_target: RateIx,
    comp_eios: u32,
    comp_modified: bool,
    comp_special: Option<(Pat, Option<u8>)>,
    comp_preset: u8,
    comp_exit_req: bool,
    ei_exit: bool,
    ei_exit_seen: bool,
    /// Electrical idle of each Lane's Receiver as the pins showed it at the last clock (bit set: idle); a Retimer's Pseudo Port reads it for the Lanes where it saw an exit (4.3.7.1.3).
    pub rx_idle_mask: u16,
    pub comp_log: Vec<String>,
    // ---- Retimer Execution mode (4.3.7, `specphy::retltssm`): this Ltssm is a Pseudo Port adopted into Recovery.Equalization
    /// The Retimer holds this Pseudo Port's Phase 2 Passive / Phase 3 Passive: its request search is done but the phase does not end (4.3.7.2.2.4, 4.3.7.2.1.4).
    pub rt_hold: bool,
    /// Retimer Equalization Extend of the TS1 this Pseudo Port transmits (set by the Retimer from the other Pseudo Port's phase, 4.3.7.2.1.2, 4.3.7.2.2.5).
    pub rt_ree: Option<bool>,
    /// Adopted by a Retimer: the equalization timeouts are 4.3.7.2's per role, and a timeout is Force Timeout (`rt_timeout`), not Recovery.Speed.
    pub rt_adopted: bool,
    /// A Retimer's Pseudo Port: the stream it transmits changed over from the Execution mode to the forwarded one (or back); the lane checker starts a new Equalization Control chain.
    pub rt_chain_break: bool,
    /// A Retimer's Pseudo Port with a Flit Mode port that wants the SDS of the Data Stream it starts to leave when its transmit flit framing lines up with the receive framing of the other
    /// Pseudo Port (`FlitPort::hold_sds`): Recovery.RcvrCfg goes on sending TS2 instead of going to Recovery.Idle (TS2 may be sent for as long as the Port stays in the state, 4.2.7.4.4).
    pub rt_sds_hold: bool,
    /// A Retimer's Pseudo Port in Forwarding mode: the SKP Ordered Sets it forwards are the received ones (`TxOs::Skp`), the lane codec schedules its own only when the received
    /// ones stop for the longest interval the specification allows between two (4.2.8.4 p.405), not at its own, shorter, interval.
    pub rt_fwd_skp: bool,
    /// A deliberate defect for the Retimer's negative tests (`PHY-RTX-05`): the Active phases use the other role's timeout.
    pub rt_wrong_timeout: bool,
    pub rt_timeout: bool,
    rt_done: bool,
    rt_timeout_slots: u32,
}

impl Ltssm {
    pub fn new(cfg: Cfg) -> Ltssm {
        let l = cfg.lanes;
        let mut s = Ltssm {
            st: St::DetectQuiet,
            rate: 0,
            rx_rate: 0,
            slot: 0,
            in_st: 0,
            link_no: PAD,
            lane_no: vec![PAD; l],
            runs: vec![0; l],
            runs2: vec![0; l],
            runs3: vec![0; l],
            ei_lane: vec![false; l],
            tx_mark: 0,
            tx_mark_sc: 0,
            sc_marked: false,
            speed_rx: false,
            got8: false,
            key_run: (None, 0),
            seen_ts: vec![None; l],
            tx_ts: 0,
            ts_since_eieos: 0,
            eieos_burst: 0,
            rx_first_ts2: false,
            ts2_after_rx: 0,
            ts_ctl_after: 0,
            idle_rx: 0,
            idle_tx: 0,
            directed: false,
            changed_speed_recovery: false,
            successful: false,
            entry_rate: 0,
            new_rate: 0,
            start_eq_w_preset: false,
            eq_done: [false; 6],
            idle_to_rlock: 0,
            remote_rate_id: 0,
            remote_adv: 0,
            remote_eq_adv: 0,
            remote_mod_ctl: 0,
            adv_rate: 0,
            flit_neg: false,
            eq_bypass: false,
            no_eq: false,
            local: LocalEq::default(),
            eval_req: vec![None; l],
            eval_val: vec![None; l],
            eval_rej: vec![0; l],
            rx_preset: [None; 6],
            peer_precode_req: [false; 6],
            tx_precode: false,
            rx_precode: false,
            eq: EqState::default(),
            entered_from: St::L0,
            ei_wait: 0,
            ei_started: false,
            eios_sent: 0,
            stored: [None; 6],
            eq_l: vec![EqState::default(); l],
            key_run_l: vec![(None, 0); l],
            stored_l: vec![[None; 6]; l],
            cur_lane: 0,
            retimer_present_detected: false,
            two_retimers_detected: false,
            rt_rx: (false, false),
            rt_other: false,
            ext0: vec![0; l],
            force_recovery: false,
            alt_result: None,
            alt_state: 0,
            modts_on: false,
            log: vec![],
            stats: Stats::default(),
            want: None,
            req_eq_pending: false,
            linkup: false,
            l0p_capable: false,
            eq_log: vec![],
            lb_lead: false,
            lb_stage: 0,
            lb_common: 0,
            lb_ts: 0,
            lb_wait: 0,
            lb_comp_tx: false,
            lb_rx_comp: false,
            lb_eios: 0,
            lb_start: 0,
            lb_exit_req: false,
            loop_req: None,
            lb_from_rec: false,
            lb_ts1_run: 0,
            lb_rate_done: false,
            lb_quiet_seen: false,
            lb_lut: None,
            lb_eq_rates: vec![],
            lb_eq_idx: 0,
            lb_in_eq: false,
            lb_from_eq: false,
            lb_lut_hint: None,
            lb_mcp: false,
            comp_idx: 0,
            comp_entry: ComplEntry::Sequence,
            comp_stage: 0,
            comp_wait: 0,
            comp_target: 0,
            comp_eios: 0,
            comp_modified: false,
            comp_special: None,
            comp_preset: 0,
            comp_exit_req: false,
            ei_exit: false,
            ei_exit_seen: false,
            rx_idle_mask: 0xffff,
            comp_log: vec![],
            rt_hold: false,
            rt_ree: None,
            rt_adopted: false,
            rt_chain_break: false,
            rt_fwd_skp: false,
            rt_sds_hold: false,
            rt_wrong_timeout: false,
            rt_timeout: false,
            rt_done: false,
            rt_timeout_slots: 0,
            cfg,
        };
        s.adv_rate = s.cfg.max_rate;
        s
    }

    pub fn rate(&self) -> RateIx {
        self.rate
    }

    /// The rate the receivers must decode in (the new rate from the start of Recovery.Speed).
    pub fn rx_rate(&self) -> RateIx {
        self.rx_rate
    }

    pub fn state(&self) -> St {
        self.st
    }

    /// The last TS each lane matched (debug).
    pub fn dbg_seen(&self) -> Vec<Option<TsMsg>> {
        self.seen_ts.clone()
    }

    pub fn lanes(&self) -> usize {
        self.cfg.lanes
    }

    pub fn eq_done(&self, r: RateIx) -> bool {
        self.eq_done[r as usize]
    }

    pub fn is_l0(&self) -> bool {
        self.st == St::L0
    }

    /// Downstream Port: drive the link to `rate` (one equalized hop at a time, 4.2.4); Upstream: ignored.
    pub fn request_speed(&mut self, rate: RateIx) {
        self.want = Some(rate);
    }

    /// Direct this Port to be the Loopback Lead from L0 (4.2.7.4.7 "Next state is Loopback if directed"): it goes through Recovery with the Loopback bit set in its TS1 / TS2
    /// (4.2.7.4.4 p.503 "the Loopback bit of the TS2 must be set if the Port intends to drive the Link to Loopback") and leaves Recovery.Idle for Loopback.Entry at the data
    /// rate it is at (`l.rate` is clamped to it); the Follower takes the Lead's Loopback.Entry TS1 in Recovery.Idle (Non-Flit Mode only: "Next state is Loopback if any configured
    /// Lane has the Loopback bit asserted in two consecutive TS1").
    pub fn request_loopback(&mut self, l: LbCfg) {
        self.loop_req = Some(LbCfg { rate: self.rate, ..l });
    }

    pub fn flit(&self) -> bool {
        self.flit_neg
    }

    /// The Loopback Follower retransmits what it receives (Loopback.Active, and Loopback.Exit until its Receivers go idle).
    pub fn lb_echo(&self) -> bool {
        !self.lb_lead && (self.st == St::LoopActive || (self.st == St::LoopExit && !self.lb_quiet_seen))
    }

    /// A Loopback Follower that entered Loopback.Active from Recovery.Equalization (the Lane under test procedure) with `transmit_modified_compliance_pattern_in_loopback` = 1b:
    /// the Lanes that are not under test transmit the Modified Compliance Pattern instead of being idle (4.2.7.10.2 p.527).
    pub fn lb_mcp_lanes(&self) -> bool {
        !self.lb_lead && self.st == St::LoopActive && self.lb_lut.is_some() && self.lb_from_eq && self.lb_mcp
    }

    /// The Loopback Lead is in Loopback.Active (it sends valid data and compares what comes back).
    pub fn lb_lead_active(&self) -> bool {
        self.lb_lead && self.st == St::LoopActive
    }

    /// This Port is the Loopback Lead (valid inside Loopback).
    pub fn lb_is_lead(&self) -> bool {
        self.lb_lead
    }

    pub fn in_loopback(&self) -> bool {
        matches!(self.st, St::LoopEntry | St::LoopActive | St::LoopExit)
    }

    /// Link Control 2: set / clear the Enter Compliance bit (a cleared bit takes Polling.Compliance back to Polling.Active).
    pub fn set_enter_compliance(&mut self, on: bool) {
        self.cfg.compl.enter = on;
    }

    /// "If directed": leave Polling.Compliance for Detect (entry by TS1 Compliance Receive bits).
    pub fn request_compliance_exit(&mut self) {
        self.comp_exit_req = true;
    }

    /// Training Sequence slots (TS1 / TS2, not EIEOS) sent since the state was entered.
    pub fn ts_sent_in_state(&self) -> u32 {
        self.tx_ts
    }

    /// The lane codec saw electrical idle exit on the Receivers (the Lane stopped being idle).
    pub fn rx_ei_exit(&mut self) {
        self.ei_exit = true;
        self.ei_exit_seen = true;
    }

    /// In Polling.Compliance: what the lanes send now and at which rate (`None` outside).
    pub fn compliance_pattern(&self) -> Option<(bool, Option<(Pat, Option<u8>)>, u8)> {
        (self.st == St::PollCompliance && self.comp_stage == 3).then_some((self.comp_modified, self.comp_special, self.comp_preset))
    }

    /// The pattern a lane checker holds the transmit pins to: the pattern itself and the eight EIOS that end it (stages 3 to 5).
    pub fn compliance_checking(&self) -> Option<(bool, Option<(Pat, Option<u8>)>, u8)> {
        (self.st == St::PollCompliance && self.comp_stage >= 3).then_some((self.comp_modified, self.comp_special, self.comp_preset))
    }

    pub fn in_compliance(&self) -> bool {
        self.st == St::PollCompliance
    }

    /// A TS1 / TS2 for a lane being activated by an L0p up-size (4.2.6.7 p.447): the requirements of the TS1 of Recovery.RcvrLock, this lane's link and lane
    /// numbers and transmitter setting, `speed_change` clear.
    pub fn l0p_ts(&self, l: usize, ts2: bool) -> TsMsg {
        let mut t = self.base_ts(if ts2 { TsKind::Ts2 } else { TsKind::Ts1 }, l);
        t.rate_id = self.rate_id(false);
        if self.rate >= 2 && !ts2 {
            let (preset, coef) = if l == 0 { (self.eq.tx_preset, self.eq.tx_coef) } else { (self.eq_l[l].tx_preset, self.eq_l[l].tx_coef) };
            t.ec = 0;
            t.preset = preset;
            t.pre = coef.pre;
            t.pre2 = coef.pre2;
            t.cur = coef.cur;
            t.post = coef.post;
            t.precode_on = self.tx_precode && self.rate >= 4;
        }
        t
    }

    /// The lanes being activated did not join within 24 ms: the LTSSM is directed to Recovery (4.2.6.7 p.447).
    pub fn l0p_recovery(&mut self) {
        self.force_recovery = true;
    }

    /// The other Pseudo Port of this Retimer last received a TS2 with Retimer Present set (it makes this port set Two Retimers Present).
    pub fn rt_other_side(&mut self, retimer_present: bool) {
        self.rt_other = retimer_present;
    }

    /// A Retimer in Forwarding mode keeps the codec of this Pseudo Port at the rate of the Link (the rate the Ports are at, 4.3.6).
    pub fn rt_set_rate(&mut self, r: RateIx, flit: bool) {
        self.rate = r;
        self.rx_rate = r;
        self.cfg.flit = flit;
        self.flit_neg = flit;
    }

    /// The Retimer enters Execution mode Link Equalization (4.3.5, 4.3.7.2): this Pseudo Port starts Recovery.Equalization in `phase` at `rate` with the Link and
    /// Lane numbers the Retimer captured (RT_captured_link_number / RT_captured_lane_number) and the FS / LF of the Port it will adjust (stored in Phase 1).
    pub fn rt_adopt_eq(&mut self, rate: RateIx, link: u8, lanes: &[u8], phase: u8, peer: (u8, u8)) {
        self.rate = rate;
        self.rx_rate = rate;
        self.link_no = link;
        self.lane_no = lanes.to_vec();
        self.rt_adopted = true;
        self.rt_timeout = false;
        self.rt_hold = false;
        self.linkup = true;
        self.enter_eq();
        self.eq.peer_fs = peer.0;
        self.eq.peer_lf = peer.1;
        for e in &mut self.eq_l {
            e.peer_fs = peer.0;
            e.peer_lf = peer.1;
        }
        if phase != self.eq.phase {
            self.eq_phase_to(phase);
        }
    }

    /// A Pseudo Port that switches into Execution mode in the middle of the Forwarding mode's TS1 stream goes on counting the TS1 since the last EIEOS the Retimer transmitted
    /// (4.3.5 p.568: 16 .. 64 TS1 between the last EIEOS of one mode and the first of the next), instead of starting with an EIEOS of its own.
    pub fn rt_continue_eieos(&mut self, since: u32) {
        self.eieos_burst = 0;
        self.ts_since_eieos = since;
    }

    /// The Retimer enters Execution mode Follower Loopback with this Pseudo Port as the Loopback Follower (4.3.7.3.1): it behaves as a Port in
    /// Configuration.Linkwidth.Start with RT_LinkUp = 0 ("Follower.Loopback.Entry was entered when RT_LinkUp = 0b"), two consecutive TS1 with the Loopback bit
    /// take it to Loopback.Entry (4.2.7.10.1).
    pub fn rt_adopt_follower(&mut self, rate: RateIx) {
        self.rate = rate;
        self.rx_rate = rate;
        self.rt_adopted = true;
        self.linkup = false;
        self.goto(St::CfgLwStart);
    }

    /// The Loopback Follower has left Loopback (Loopback.Exit completed, 4.3.7.3.3).
    pub fn rt_loopback_over(&self) -> bool {
        !matches!(self.st, St::CfgLwStart | St::LoopEntry | St::LoopActive | St::LoopExit)
    }

    /// The request search of the phase is complete (the Active phase is over, the Passive one may follow), the Pseudo Port timed out (Force Timeout of the Retimer)
    /// and the slots it had spent in the phase when it did.
    pub fn rt_search_done(&self) -> bool {
        self.rt_done
    }

    pub fn rt_timed_out(&self) -> bool {
        self.rt_timeout
    }

    pub fn rt_slots_in_state(&self) -> u32 {
        self.rt_timeout_slots
    }

    /// Recovery.Equalization of an adopted Pseudo Port: its phase.
    pub fn rt_eq_phase(&self) -> Option<u8> {
        self.eq_phase()
    }

    /// Retimer Present / Two Retimers Present of the last TS2 this port received at 2.5 GT/s.
    pub fn rt_received(&self) -> (bool, bool) {
        self.rt_rx
    }

    /// Direct the Loopback Lead to Loopback.Exit (4.2.7.10.2: "if directed").
    pub fn request_loop_exit(&mut self) {
        self.lb_exit_req = true;
    }

    /// Does this lane count, are all (or any) lanes at `n`?
    fn all(&self, v: &[u32], n: u32) -> bool {
        v.iter().all(|&x| x >= n)
    }

    fn any(&self, v: &[u32], n: u32) -> bool {
        v.iter().any(|&x| x >= n)
    }

    fn goto(&mut self, st: St) {
        self.log.push((self.slot, st, self.rate));
        self.entered_from = self.st;
        self.st = st;
        self.in_st = 0;
        self.runs.iter_mut().for_each(|r| *r = 0);
        self.runs2.iter_mut().for_each(|r| *r = 0);
        self.runs3.iter_mut().for_each(|r| *r = 0);
        self.ei_lane.iter_mut().for_each(|r| *r = false);
        self.tx_mark = 0;
        self.tx_mark_sc = 0;
        self.sc_marked = false;
        self.speed_rx = false;
        self.got8 = false;
        self.key_run = (None, 0);
        self.tx_ts = 0;
        self.rx_first_ts2 = false;
        self.ts2_after_rx = 0;
        self.ts_ctl_after = 0;
        self.idle_rx = 0;
        self.idle_tx = 0;
        self.ei_started = false;
        self.ei_wait = 0;
        self.eios_sent = 0;
        for s in &mut self.seen_ts {
            *s = None;
        }
    }

    /// Update the run counters of every lane with `pred` over the TS received this slot.
    fn runs_from(&mut self, rx: &[Option<RxOs>], pred: &dyn Fn(&TsMsg, usize) -> bool) {
        for l in 0..self.cfg.lanes {
            match &rx[l] {
                Some(RxOs::Ts(t)) => {
                    let ok = pred(t, l);
                    if ok {
                        self.runs[l] += 1;
                        self.seen_ts[l] = Some(*t);
                    } else {
                        self.runs[l] = 0;
                        self.seen_ts[l] = None;
                    }
                }
                Some(RxOs::Eieos) | Some(RxOs::Skp) | None => {}
                Some(_) => {
                    self.runs[l] = 0;
                    self.seen_ts[l] = None;
                }
            }
        }
    }

    // ------------------------------------------------------------------ transmit helpers

    fn rate_id(&self, speed_change: bool) -> u8 {
        let max = self.adv_rate.min(self.cfg.max_rate);
        let mut r = speeds_bits(max) << 1;
        if self.cfg.flit {
            r |= 1;
        }
        if speed_change {
            r |= RATE_SPEED_CHANGE;
        }
        r
    }

    /// Training control symbol: Enhanced Link Behavior Control only while LinkUp = 0 (Polling, Configuration) at 32 GT/s and above.
    fn ctl(&self) -> u8 {
        if self.loop_req.is_some() && matches!(self.st, St::RcvrLock | St::RcvrCfg | St::RecIdle) {
            return CTL_LOOPBACK;
        }
        if !self.linkup && self.cfg.max_rate >= 4 && matches!(self.st, St::PollActive | St::PollConfig | St::CfgLwStart | St::CfgLwAccept | St::CfgLnWait | St::CfgLnAccept | St::CfgComplete) {
            (self.cfg.eq_adv & 3) << 6
        } else {
            0
        }
    }

    fn base_ts(&self, kind: TsKind, l: usize) -> TsMsg {
        let mut t = TsMsg::new(kind);
        t.link = self.link_no;
        t.lane = self.lane_no[l];
        t.n_fts = 64;
        t.rate_id = self.rate_id(self.directed);
        if kind == TsKind::Ts2 && self.st == St::CfgComplete && self.cfg.l0p && self.cfg.flit && !self.linkup {
            // Link Upconfigure / L0p Capability (Table 4-26 symbol 4 bit 6, 4.2.7.3.5.1 pp.475-476)
            t.rate_id |= RATE_AUTONOMOUS;
        }
        t.ctl = self.ctl();
        if self.cfg.pseudo_port && self.rate == 0 && kind == TsKind::Ts2 {
            t.ctl |= CTL_RETIMER_PRESENT;
            if self.rt_other {
                t.ctl |= CTL_TWO_RETIMERS;
            }
        }
        t
    }

    /// One slot of TS: an EIEOS first when one is due.
    fn ts_slot(&mut self, f: &dyn Fn(&Ltssm, usize) -> TsMsg) -> Vec<TxOs> {
        let n = self.cfg.lanes;
        if self.eieos_due() {
            self.eieos_burst = self.eieos_burst.saturating_sub(1);
            self.ts_since_eieos = 0;
            self.stats.eieos += 1;
            return vec![TxOs::Eieos; n];
        }
        self.ts_since_eieos += 1;
        self.tx_ts += 1;
        let v: Vec<TxOs> = (0..n).map(|l| TxOs::Ts(f(self, l))).collect();
        if let Some(TxOs::Ts(t)) = v.first() {
            self.stats.ts_tx[match t.kind {
                TsKind::Ts0 => 0,
                TsKind::Ts1 => 1,
                TsKind::Ts2 => 2,
            }] += 1;
        }
        v
    }

    fn eieos_due(&self) -> bool {
        // 2.5 GT/s does not use EIEOS (4.2.5.3 starts at 5.0 GT/s)
        self.rate >= 1 && (self.eieos_burst > 0 || self.ts_since_eieos >= 32)
    }

    /// Request an EIEOSQ before the next TS: 2 at 32 GT/s, 4 at 64 GT/s on entry from Speed (4.2.5.3), else 1.
    fn eieos_first(&mut self, from_speed: bool) {
        if self.rate >= 1 {
            self.eieos_burst = match self.rate {
                4 => 2,
                5 if from_speed => 4,
                _ => 1,
            };
        }
        self.ts_since_eieos = 0;
    }

    fn quiet(&self) -> Vec<TxOs> {
        vec![TxOs::Quiet; self.cfg.lanes]
    }

    // ------------------------------------------------------------------ step

    /// The Lane under test while only it takes part (Recovery.Equalization of the Loopback procedure and what follows it, 4.2.7.10.1 p.526: "the equalization
    /// procedure is only performed on the Lane under test"; 4.2.7.10.2: the other Lanes are in electrical idle in Loopback.Active).
    pub fn lb_lut_lane(&self) -> Option<usize> {
        self.lb_lut.filter(|_| self.lb_in_eq || self.lb_from_eq)
    }

    /// Recovery.Equalization or Loopback.Entry entered from it, for the Lane under test procedure.
    pub fn lb_from_eq(&self) -> bool {
        self.lb_from_eq
    }

    /// The Lane under test procedure is part of this Loopback (the Lead was directed, the Follower found it in the TS1 of Configuration.Linkwidth.Start).
    pub fn lb_lut(&self) -> Option<usize> {
        self.lb_lut
    }

    /// One slot. `rx[l]`: what lane `l` received (`None`: nothing new); `detected`: a receiver was detected on every lane.
    pub fn step(&mut self, rx: &[Option<RxOs>], detected: bool) -> Vec<TxOs> {
        // only the Lane under test takes part: the others are idle and their state follows its (every lane sees what the Lane under test receives)
        let r: Vec<Option<RxOs>> = match self.lb_lut_lane() {
            Some(lut) => vec![rx[lut].clone(); rx.len()],
            None => rx.to_vec(),
        };
        let mut tx = self.step_inner(&r, detected);
        if let Some(lut) = self.lb_lut_lane() {
            for (l, t) in tx.iter_mut().enumerate() {
                if l != lut {
                    *t = TxOs::Quiet;
                }
            }
        }
        tx
    }

    fn step_inner(&mut self, rx: &[Option<RxOs>], detected: bool) -> Vec<TxOs> {
        assert_eq!(rx.len(), self.cfg.lanes);
        if self.rate == 0 {
            for r in rx.iter().flatten() {
                if let RxOs::Ts(t) = r {
                    if t.kind == TsKind::Ts2 {
                        self.rt_rx = (t.ctl & CTL_RETIMER_PRESENT != 0, t.ctl & CTL_TWO_RETIMERS != 0);
                    }
                }
            }
        }
        self.slot += 1;
        self.in_st += 1;
        self.stats.slots += 1;
        match self.st {
            St::DetectQuiet => {
                if self.in_st >= 8 {
                    self.goto(St::DetectActive);
                }
                self.quiet()
            }
            St::DetectActive => {
                if detected {
                    self.reset_link_vars();
                    self.goto(St::PollActive);
                    return self.poll_tx(false);
                }
                self.quiet()
            }
            St::PollActive => {
                // Enter Compliance (Link Control 2): immediately, before a TS1 is sent (4.2.7.2.1 p.457)
                if self.cfg.compl.enter {
                    return self.enter_compliance(ComplEntry::LinkControl2, rx);
                }
                // 4.2.7.2.1: TS1 with PAD numbers and the Compliance Receive bit clear, TS1 with the Loopback bit, or TS2 with PAD numbers
                self.runs_from(rx, &|t, _| {
                    t.link == PAD && t.lane == PAD && (t.kind == TsKind::Ts2 || (t.kind == TsKind::Ts1 && (t.ctl & CTL_COMPLIANCE_RX == 0 || t.ctl & CTL_LOOPBACK != 0)))
                });
                // eight consecutive TS1 with the Compliance Receive bit and without the Loopback bit (runs3)
                for l in 0..self.cfg.lanes {
                    match Self::ts_of(rx, l) {
                        Some(t) if t.kind == TsKind::Ts1 && t.link == PAD && t.lane == PAD && t.ctl & CTL_COMPLIANCE_RX != 0 && t.ctl & CTL_LOOPBACK == 0 => self.runs3[l] += 1,
                        Some(_) => self.runs3[l] = 0,
                        None => {}
                    }
                }
                if rx.iter().any(|r| matches!(r, Some(RxOs::Ts(_)) | Some(RxOs::Eieos) | Some(RxOs::Idle) | Some(RxOs::Data))) {
                    self.ei_exit_seen = true;
                }
                if self.cfg.compl.send_compliance_receive {
                    // a test apparatus that only drives the Compliance Receive TS1
                    return self.poll_tx(false);
                }
                if self.tx_ts >= 1024 && self.all(&self.runs.clone(), 8) {
                    self.note_remote(rx);
                    self.goto(St::PollConfig);
                    self.comp_idx = 0;
                    return self.poll_tx(true);
                }
                if self.in_st > 24 * MS {
                    // after the 24 ms timeout (4.2.7.2.1 p.457): Polling.Configuration if a Lane saw eight consecutive qualifying sets (not modelled: the
                    // 1024 TS1 rule above fires first in a healthy Link), else Polling.Compliance when a Lane saw eight Compliance Receive TS1 or no
                    // Receiver activity was seen, else Detect
                    if self.runs3.iter().any(|&x| x >= 8) {
                        self.note_remote(rx);
                        return self.enter_compliance(ComplEntry::Ts1Bits, rx);
                    }
                    if !self.ei_exit_seen {
                        return self.enter_compliance(ComplEntry::Sequence, rx);
                    }
                    self.stats.timeouts += 1;
                    self.goto(St::DetectQuiet);
                    return self.quiet();
                }
                self.poll_tx(false)
            }
            St::PollConfig => {
                self.runs_from(rx, &|t, _| t.kind == TsKind::Ts2 && t.link == PAD && t.lane == PAD);
                if self.any(&self.runs.clone(), 1) {
                    self.ts2_after_rx += 1;
                }
                if self.all(&self.runs.clone(), 8) && self.ts2_after_rx >= 16 {
                    self.note_remote(rx);
                    self.goto(St::CfgLwStart);
                    // a directed Loopback Lead leaves for Loopback.Entry before it sends a Configuration TS1 (4.2.7.3.1)
                    if let Some(l) = self.cfg.loop_lead {
                        return self.enter_loopback(true, Some(l), None);
                    }
                    return self.cfg_tx();
                }
                if self.in_st > 48 * MS {
                    self.stats.timeouts += 1;
                    self.goto(St::DetectQuiet);
                    return self.quiet();
                }
                self.poll_tx(true)
            }
            St::CfgLwStart | St::CfgLwAccept | St::CfgLnWait | St::CfgLnAccept | St::CfgComplete | St::CfgIdle => self.configuration(rx),
            St::L0 => self.l0(rx),
            St::PollCompliance => self.poll_compliance(rx),
            St::LoopEntry => self.loop_entry(rx),
            St::LoopActive => self.loop_active(rx),
            St::LoopExit => self.loop_exit(rx),
            St::RcvrLock => self.rcvr_lock(rx),
            St::Equalization => self.equalization(rx),
            St::Speed => self.speed(rx),
            St::RcvrCfg => self.rcvr_cfg(rx),
            St::RecIdle => self.rec_idle(rx),
        }
    }

    fn reset_link_vars(&mut self) {
        self.link_no = PAD;
        self.lane_no.iter_mut().for_each(|x| *x = PAD);
        self.rate = 0;
        self.rx_rate = 0;
        self.linkup = false;
        self.directed = false;
        self.changed_speed_recovery = false;
        self.successful = false;
        self.eq_done = [false; 6];
        self.idle_to_rlock = 0;
        self.tx_precode = false;
        self.rx_precode = false;
        self.adv_rate = self.cfg.max_rate;
        self.rx_preset = [None; 6];
        self.peer_precode_req = [false; 6];
        self.flit_neg = false;
        self.l0p_capable = false;
        self.eq_bypass = false;
        self.no_eq = false;
        self.alt_result = None;
        self.alt_state = 0;
        self.modts_on = false;
    }

    fn poll_tx(&mut self, ts2: bool) -> Vec<TxOs> {
        let k = if ts2 { TsKind::Ts2 } else { TsKind::Ts1 };
        let cr = self.cfg.compl.send_compliance_receive && !ts2 && self.st == St::PollActive;
        self.ts_slot(&|s, l| {
            let mut t = s.base_ts(k, l);
            t.link = PAD;
            t.lane = PAD;
            if cr {
                t.ctl |= CTL_COMPLIANCE_RX;
            }
            t
        })
    }

    /// Note what the partner advertises (rate identifier, Enhanced Link Behavior Control) from the latest TS.
    fn note_remote(&mut self, rx: &[Option<RxOs>]) {
        for r in rx.iter().flatten() {
            if let RxOs::Ts(t) = r {
                self.remote_rate_id = t.rate_id;
                self.remote_adv = adv_max(t.rate_id);
                if !self.linkup && matches!(self.st, St::PollActive | St::PollConfig | St::CfgLwStart | St::CfgLwAccept | St::CfgLnWait | St::CfgLnAccept | St::CfgComplete) {
                    self.remote_eq_adv = t.ctl >> 6;
                    if t.modts.is_some() {
                        self.remote_mod_ctl = t.ctl & 3;
                    }
                }
                return;
            }
        }
    }

    // ------------------------------------------------------------------ Configuration

    fn cfg_tx(&mut self) -> Vec<TxOs> {
        let dsp = self.cfg.role == Role::Dsp;
        let st = self.st;
        match st {
            St::CfgLwStart => {
                self.eieos_first(false);
                self.ts_slot(&|s, l| {
                    let mut t = s.base_ts(TsKind::Ts1, l);
                    t.link = if dsp { 0 } else { PAD };
                    t.lane = PAD;
                    t
                })
            }
            St::CfgLwAccept => self.ts_slot(&|s, l| {
                let mut t = s.base_ts(TsKind::Ts1, l);
                t.link = s.link_no;
                t.lane = if dsp { s.lane_no[l] } else { PAD };
                t
            }),
            St::CfgLnWait | St::CfgLnAccept => {
                let m = self.modts_on;
                self.ts_slot(&|s, l| {
                    let t = s.base_ts(TsKind::Ts1, l);
                    if m { s.attach_modts(t, false) } else { t }
                })
            }
            St::CfgComplete => {
                let m = self.modts_on;
                self.ts_slot(&|s, l| {
                    let t = s.base_ts(TsKind::Ts2, l);
                    if m { s.attach_modts(t, true) } else { t }
                })
            }
            _ => {
                self.idle_tx += 1;
                vec![TxOs::Idle; self.cfg.lanes]
            }
        }
    }

    /// Attach the Modified TS fields (alternate protocol negotiation, Table 4-30) to a TS.
    fn attach_modts(&self, mut t: TsMsg, ts2: bool) -> TsMsg {
        let dsp = self.cfg.role == Role::Dsp;
        let alt = self.cfg.alt;
        let (usage, vendor, details, info2, status) = match (dsp, alt) {
            (true, Some(a)) => (2u8, a.vendor, a.details, a.info2, 0u16),
            (false, Some(a)) if self.alt_state >= 1 => {
                // the Upstream Port answers: 10b supported (it reflects the request), 01b not supported
                let sup = self.alt_state == 2;
                (2, a.vendor, a.details, if sup { a.info2 } else { [0; 3] }, if sup { 2 } else { 1 })
            }
            (false, _) => (0, 0, 0, [0; 3], 0),
            (true, None) => (0, 0, 0, [0; 3], 0),
        };
        t.ctl = 0xC0 | u8::from(self.cfg.mod_bypass || self.cfg.mod_noeq) | u8::from(self.cfg.mod_noeq) << 1;
        let _ = ts2;
        t.modts = Some(ModTs { usage, info1: status | details << 2, vendor, info2 });
        t
    }

    fn configuration(&mut self, rx: &[Option<RxOs>]) -> Vec<TxOs> {
        let dsp = self.cfg.role == Role::Dsp;
        let n = self.cfg.lanes;
        match self.st {
            St::CfgLwStart => {
                // "Next state is Loopback if directed ..." / "if ... the Loopback bit asserted in two consecutive TS1 Ordered Sets" (4.2.7.3.1)
                for l in 0..n {
                    match Self::ts_of(rx, l) {
                        Some(t) if t.kind == TsKind::Ts1 && t.ctl & CTL_LOOPBACK != 0 => self.runs2[l] += 1,
                        Some(_) => self.runs2[l] = 0,
                        None => {}
                    }
                }
                // the Lane under test is the one that received two TS1 with Enhanced Link Behavior Control 01b (4.2.7.10.1 p.526)
                let elbc = |l: usize| Self::ts_of(rx, l).is_some_and(|t| t.ctl & 0xC0 == CTL_ELBC_01);
                if let Some(l) = (0..n).find(|&l| self.runs2[l] >= 2 && elbc(l)).or_else(|| (0..n).find(|&l| self.runs2[l] >= 2)) {
                    if let Some(t) = Self::ts_of(rx, l).copied() {
                        self.lb_lut_hint = Some(l);
                        return self.enter_loopback(false, None, Some(t));
                    }
                }
                if dsp {
                    self.runs_from(rx, &|t, _| t.kind == TsKind::Ts1 && t.link == 0 && t.lane == PAD);
                } else {
                    self.runs_from(rx, &|t, _| t.kind == TsKind::Ts1 && t.link != PAD && t.lane == PAD);
                }
                if self.any(&self.runs.clone(), 2) {
                    if dsp {
                        self.link_no = 0;
                        for l in 0..n {
                            self.lane_no[l] = l as u8;
                        }
                    } else if let Some(t) = rx.iter().flatten().find_map(|r| if let RxOs::Ts(t) = r { Some(*t) } else { None }) {
                        self.link_no = t.link;
                    }
                    self.note_remote(rx);
                    self.goto(St::CfgLwAccept);
                }
                self.cfg_tx()
            }
            St::CfgLwAccept => {
                if dsp {
                    self.runs_from(rx, &|t, l| t.kind == TsKind::Ts1 && t.link == 0 && t.lane == l as u8);
                } else {
                    self.runs_from(rx, &|t, _| t.kind == TsKind::Ts1 && t.link == 0 && t.lane != PAD);
                }
                if self.any(&self.runs.clone(), 2) {
                    if !dsp {
                        for l in 0..n {
                            if let Some(t) = &self.seen_ts[l] {
                                self.lane_no[l] = t.lane;
                            }
                        }
                    }
                    self.alt_negotiate_start(rx);
                    self.goto(St::CfgLnWait);
                }
                self.cfg_tx()
            }
            St::CfgLnWait => {
                self.alt_observe(rx);
                self.runs_from(rx, &|t, l| t.kind == TsKind::Ts1 && t.link == 0 && t.lane != PAD && t.lane == l as u8);
                if self.all(&self.runs.clone(), 2) {
                    self.goto(St::CfgLnAccept);
                }
                self.cfg_tx()
            }
            St::CfgLnAccept => {
                self.alt_observe(rx);
                // Lanenum.Accept: move on once the partner's TS2 (or Modified TS2) match
                self.runs_from(rx, &|t, l| t.link == 0 && t.lane == l as u8 && t.kind != TsKind::Ts0);
                if self.all(&self.runs.clone(), 2) {
                    self.goto(St::CfgComplete);
                }
                self.cfg_tx()
            }
            St::CfgComplete => {
                self.alt_observe(rx);
                self.runs_from(rx, &|t, l| t.kind == TsKind::Ts2 && t.link == 0 && t.lane == l as u8);
                if self.any(&self.runs.clone(), 1) {
                    self.ts2_after_rx += 1;
                }
                if self.all(&self.runs.clone(), 8) && self.ts2_after_rx >= 16 {
                    self.note_remote(rx);
                    self.negotiate_after_complete(rx);
                    self.goto(St::CfgIdle);
                    return self.cfg_tx();
                }
                if self.in_st > 2 * MS * 12 {
                    self.stats.timeouts += 1;
                    self.goto(St::DetectQuiet);
                    return self.quiet();
                }
                self.cfg_tx()
            }
            St::CfgIdle => {
                match &rx[0] {
                    Some(RxOs::Idle) => self.idle_rx += 1,
                    Some(RxOs::Sds) | Some(RxOs::Skp) | None => {}
                    Some(RxOs::Ts(_)) | Some(RxOs::Eieos) => self.idle_rx = 0,
                    Some(_) => {}
                }
                if self.idle_rx >= 1 && self.idle_tx >= 4 {
                    self.linkup = true;
                    self.goto(St::L0);
                    return vec![TxOs::Idle; n];
                }
                self.cfg_tx()
            }
            _ => unreachable!(),
        }
    }

    /// Flit Mode, Enhanced Link Behavior Control and speeds as negotiated by Configuration.Complete (4.2.7.3.4, 4.2.4).
    fn negotiate_after_complete(&mut self, rx: &[Option<RxOs>]) {
        let _ = rx;
        if self.rate == 0 {
            // Link Status 2: Retimer Presence Detected / Two Retimers Presence Detected (4.2.7.3.5.1 pp.475-476)
            let any = |m: u8| self.seen_ts.iter().flatten().any(|t| t.kind == TsKind::Ts2 && t.ctl & m != 0);
            if self.cfg.retimer_detect {
                self.retimer_present_detected = any(CTL_RETIMER_PRESENT);
            }
            if self.cfg.two_retimers_detect {
                self.two_retimers_detected = any(CTL_TWO_RETIMERS);
            }
        }
        self.flit_neg = self.cfg.flit && self.remote_rate_id & 1 != 0;
        self.l0p_capable = self.flit_neg && self.cfg.l0p && !self.linkup && self.remote_rate_id & RATE_AUTONOMOUS != 0;
        let (a, b) = (self.cfg.eq_adv & 3, self.remote_eq_adv & 3);
        // 4.2.4: one side NoEq (10b) and the other Bypass (01b) operates as Bypass; with Modified TS (11b) the options are in symbol 5 of the Modified TS
        let hi = |x: u8| x == 1 || x == 2;
        let (mut by_l, mut by_r, mut ne_l, mut ne_r) = (hi(a), hi(b), a == 2, b == 2);
        if a == 3 {
            by_l = self.cfg.mod_bypass || self.cfg.mod_noeq;
            ne_l = self.cfg.mod_noeq;
        }
        if b == 3 {
            by_r = self.remote_mod_ctl & 3 != 0;
            ne_r = self.remote_mod_ctl & 2 != 0;
        }
        self.eq_bypass = self.cfg.max_rate >= 4 && self.remote_adv >= 4 && by_l && by_r;
        self.no_eq = self.eq_bypass && ne_l && ne_r;
    }

    fn alt_negotiate_start(&mut self, rx: &[Option<RxOs>]) {
        let _ = rx;
        if self.cfg.eq_adv == 3 && self.remote_eq_adv == 3 {
            self.modts_on = true;
        }
    }

    /// Alternate protocol negotiation (4.2.5.2): the Downstream Port requests, the Upstream Port answers 10b / 01b, both confirm in
    /// the Modified TS2.
    fn alt_observe(&mut self, rx: &[Option<RxOs>]) {
        if !self.modts_on {
            return;
        }
        let dsp = self.cfg.role == Role::Dsp;
        for r in rx.iter().flatten() {
            let RxOs::Ts(t) = r else { continue };
            let Some(m) = t.modts else { continue };
            if m.usage != 2 {
                continue;
            }
            let status = m.info1 & 3;
            let details = m.info1 >> 2;
            if dsp {
                // answer to our request
                if let (Some(a), true) = (self.cfg.alt, t.kind == TsKind::Ts1) {
                    if m.vendor == a.vendor && details == a.details && status == 2 && self.alt_state == 0 {
                        self.alt_state = 2;
                        self.alt_result = Some((a.vendor, a.details));
                    } else if status == 1 {
                        self.alt_state = 3;
                    }
                }
            } else if self.alt_state == 0 && t.kind == TsKind::Ts1 {
                // two consecutive Modified TS1 with the request were seen (the run counter is the caller's): evaluate
                match self.cfg.alt {
                    Some(a) if a.vendor == m.vendor && a.details == details => {
                        self.alt_state = 2;
                        self.alt_result = Some((a.vendor, a.details));
                    }
                    _ => self.alt_state = 1,
                }
            }
        }
    }

    // ------------------------------------------------------------------ L0

    fn l0(&mut self, rx: &[Option<RxOs>]) -> Vec<TxOs> {
        let n = self.cfg.lanes;
        // a TS1 / TS2 or an EIEOS on any lane: the partner went to Recovery
        let enter = rx.iter().flatten().any(|r| matches!(r, RxOs::Ts(_) | RxOs::Eieos)) || std::mem::take(&mut self.force_recovery);
        let mut start = false;
        if self.loop_req.is_some() {
            // directed to Loopback: Recovery without a speed change (the TS carry the Loopback bit)
            self.adv_rate = self.rate;
            self.directed = false;
            self.enter_recovery(false);
            self.directed = false;
            self.adv_rate = self.rate;
            return self.rcvr_lock_tx();
        }
        if self.cfg.role == Role::Dsp {
            if let Some(w) = self.want {
                if w > self.rate && self.remote_adv > self.rate {
                    let hop = self.next_hop(w);
                    if hop > self.rate {
                        self.begin_hop(hop);
                        start = true;
                    }
                } else if w <= self.rate {
                    self.want = None;
                }
            }
        }
        if enter || start {
            self.enter_recovery(start);
            return self.rcvr_lock_tx();
        }
        vec![TxOs::Idle; n]
    }

    /// The next rate the Downstream Port moves to, never advertising more than the rate equalization is needed at (4.2.4).
    fn next_hop(&self, target: RateIx) -> RateIx {
        let t = target.min(self.remote_adv).min(self.cfg.max_rate);
        if self.no_eq {
            return t;
        }
        let eqd = |r: RateIx| self.eq_done[r as usize] && !self.cfg.redo_eq;
        if self.eq_bypass && self.rate < 2 {
            // 4.2.4: equalization starts at the highest NRZ rate; 8.0 and 16.0 GT/s are skipped
            return t.min(4).max(self.rate + 1);
        }
        // 5.0 GT/s needs no equalization: when a rate above it is the goal the first hop goes straight to 8.0 GT/s (4.2.4)
        let mut r = self.rate + 1;
        while r < t && (r < 2 || eqd(r)) {
            r += 1;
        }
        r.min(t)
    }

    fn begin_hop(&mut self, hop: RateIx) {
        self.adv_rate = hop;
        self.directed = true;
    }

    fn enter_recovery(&mut self, initiator: bool) {
        self.entry_rate = self.rate;
        self.changed_speed_recovery = false;
        self.successful = false;
        if !initiator {
            self.directed = false;
            self.adv_rate = self.cfg.max_rate;
        }
        self.goto(St::RcvrLock);
        self.eieos_first(false);
    }
}

// ======================================================================================================================
// Polling.Compliance (4.2.7.2.2)
// ======================================================================================================================

impl Ltssm {
    /// Enter Polling.Compliance. The data rate and the preset come from the entry: Link Control 2 (Target Link Speed, Compliance Preset), the
    /// highest common rate of the eight Compliance Receive TS1 (Modified Compliance Pattern), or the next setting of Table 4-49.
    fn enter_compliance(&mut self, how: ComplEntry, rx: &[Option<RxOs>]) -> Vec<TxOs> {
        let _ = rx;
        // (read before `goto` starts the new state's counters over: TS1 sent in Polling.Active decide whether an EIOS goes out before the rate change, 4.2.7.2.2 p.459)
        let ts_before = self.tx_ts;
        self.stats.comp_entered += 1;
        self.comp_entry = how;
        self.comp_exit_req = false;
        self.comp_special = None;
        let max = self.cfg.max_rate;
        let (rate, preset, modified) = match how {
            ComplEntry::LinkControl2 => (self.cfg.compl.target.min(max), self.cfg.compl.preset, self.cfg.compl.modified),
            ComplEntry::Ts1Bits => (self.remote_adv.min(max), 4, true),
            ComplEntry::Sequence => {
                let seq: Vec<Setting> = compl::sequence(max);
                let st = seq[self.comp_idx % seq.len()];
                self.comp_idx += 1;
                self.stats.comp_setting = st.number;
                self.comp_special = st.special;
                (st.rate, st.preset, false)
            }
        };
        let (rate, rate0) = if max == 0 { (0, true) } else { (rate, rate == 0) };
        let _ = rate0;
        // a Port that supports only 2.5 GT/s uses 2.5 GT/s (4.2.7.2.2 p.458)
        self.comp_target = rate;
        self.comp_modified = modified;
        self.comp_preset = preset;
        self.comp_log.push(format!("{:?} Polling.Compliance via {:?}: rate {} preset {} modified {} special {:?}", self.cfg.role, how, rate, preset, modified, self.comp_special));
        self.goto(St::PollCompliance);
        self.comp_wait = 0;
        self.comp_eios = 0;
        // TS1 were transmitted in Polling.Active unless the Enter Compliance bit was set before entry (then no EIOS is needed)
        self.comp_stage = if rate != self.rate { if how == ComplEntry::LinkControl2 && ts_before == 0 { 2 } else { 1 } } else { 3 };
        if self.comp_stage == 3 {
            return self.comp_tx();
        }
        self.comp_stage_tx()
    }

    fn comp_tx(&mut self) -> Vec<TxOs> {
        vec![TxOs::Comp { modified: self.comp_modified, special: self.comp_special, preset: self.comp_preset }; self.cfg.lanes]
    }

    fn comp_stage_tx(&mut self) -> Vec<TxOs> {
        match self.comp_stage {
            1 => vec![TxOs::Eios; self.cfg.lanes],
            2 | 5 => self.quiet(),
            4 => vec![TxOs::Eios; self.cfg.lanes],
            _ => self.comp_tx(),
        }
    }

    fn poll_compliance(&mut self, rx: &[Option<RxOs>]) -> Vec<TxOs> {
        let usp = self.cfg.role == Role::Usp;
        match self.comp_stage {
            1 => {
                // one EIOS (two at 5.0 GT/s) before the electrical idle in which the rate changes
                self.comp_wait += 1;
                if self.comp_wait >= if self.rate == 1 { 2 } else { 1 } {
                    self.comp_stage = 2;
                    self.comp_wait = 0;
                    self.rx_rate = self.comp_target;
                }
                self.comp_stage_tx()
            }
            2 => {
                self.comp_wait += 1;
                if self.comp_wait >= COMPL_EI_PS.div_ceil(slot_ps(self.rate)) {
                    self.rate = self.comp_target;
                    self.rx_rate = self.comp_target;
                    self.comp_stage = 3;
                    self.ei_exit_seen = false;
                    self.eieos_first(true);
                    return self.comp_tx();
                }
                self.quiet()
            }
            3 => {
                // exits (4.2.7.2.2 pp.461-462)
                let eios = rx.iter().any(|r| matches!(r, Some(RxOs::Eios)));
                let exit = match self.comp_entry {
                    ComplEntry::LinkControl2 => !self.cfg.compl.enter || (usp && eios),
                    ComplEntry::Ts1Bits => self.comp_exit_req,
                    // an exit of electrical idle at the Receiver of any Lane (a compliance load board's 100 MHz signal)
                    ComplEntry::Sequence => self.ei_exit,
                };
                self.ei_exit = false;
                if exit {
                    if usp && eios {
                        self.cfg.compl.enter = false;
                    }
                    if self.comp_entry == ComplEntry::Ts1Bits {
                        // "Next state is Detect if directed"
                        self.stats.comp_exits += 1;
                        self.goto(St::DetectQuiet);
                        return self.quiet();
                    }
                    // eight EIOS and the electrical idle in which the rate returns to 2.5 GT/s, when leaving at another rate or by Link Control 2
                    if self.rate != 0 || self.comp_entry == ComplEntry::LinkControl2 {
                        self.comp_stage = 4;
                        self.comp_wait = 0;
                        self.comp_eios = 1;
                        return vec![TxOs::Eios; self.cfg.lanes];
                    }
                    return self.comp_leave();
                }
                self.comp_tx()
            }
            4 => {
                if self.comp_eios >= COMPL_EXIT_EIOS {
                    self.comp_stage = 5;
                    self.comp_wait = 0;
                    return self.quiet();
                }
                self.comp_eios += 1;
                vec![TxOs::Eios; self.cfg.lanes]
            }
            _ => {
                self.comp_wait += 1;
                if self.comp_wait >= COMPL_EI_PS.div_ceil(slot_ps(self.rate)) {
                    self.rate = 0;
                    self.rx_rate = 0;
                    return self.comp_leave();
                }
                self.quiet()
            }
        }
    }

    fn comp_leave(&mut self) -> Vec<TxOs> {
        self.stats.comp_exits += 1;
        self.goto(St::PollActive);
        self.ei_exit_seen = false;
        self.poll_tx(false)
    }
}

// ======================================================================================================================
// Loopback (4.2.7.10)
// ======================================================================================================================

impl Ltssm {
    /// Enter Loopback.Entry from Configuration.Linkwidth.Start with LinkUp = 0. The Lead takes the highest common rate of its target and the
    /// partner's advertised rates; the Follower of its own and the Lead's TS1 (the rates received in the two consecutive TS1 that directed it).
    fn enter_loopback(&mut self, lead: bool, l: Option<LbCfg>, t: Option<TsMsg>) -> Vec<TxOs> {
        self.lb_lead = lead;
        self.stats.lb_entered += 1;
        self.lb_exit_req = false;
        self.lb_rate_done = false;
        self.lb_quiet_seen = false;
        self.lb_comp_tx = false;
        self.lb_rx_comp = false;
        self.lb_lut = None;
        self.lb_mcp = false;
        self.lb_eq_rates.clear();
        self.lb_eq_idx = 0;
        self.lb_in_eq = false;
        self.lb_from_eq = false;
        if let (true, Some(l)) = (lead, l) {
            self.lb_mcp = l.modified;
            self.adv_rate = l.rate.min(self.cfg.max_rate);
            self.lb_common = l.rate.min(self.cfg.max_rate).min(self.remote_adv);
            self.lb_comp_tx = l.compliance_receive;
            if !self.lb_from_rec {
                self.cfg.flit = self.cfg.flit && self.lb_common >= 5;
            }
            // 4.2.7.10.1 p.522: the Lane under test procedure (LinkUp = 0 only): at 64.0 GT/s the equalization at 32.0 GT/s comes first
            if let (Some(lut), false) = (l.lut, self.lb_from_rec) {
                if self.lb_common >= 4 && usize::from(lut) < self.cfg.lanes {
                    self.lb_lut = Some(usize::from(lut));
                    self.lb_eq_rates = if self.lb_common >= 5 { vec![4, 5] } else { vec![4] };
                    self.lb_common = self.lb_eq_rates[0];
                }
            }
        } else if let Some(t) = t {
            self.lb_common = adv_max(t.rate_id).min(self.cfg.max_rate);
            self.lb_rx_comp = t.ctl & CTL_COMPLIANCE_RX != 0;
            self.lb_mcp = t.ctl & CTL_MODIFIED_LB != 0;
            // the TS1 that directed the Follower carried Enhanced Link Behavior Control 01b on the Lane under test (found by the caller)
            if t.ctl & 0xC0 == CTL_ELBC_01 && self.lb_common >= 4 {
                if let Some(l) = self.lb_lut_hint.take() {
                    self.lb_lut = Some(l);
                    self.lb_eq_rates = if self.lb_common >= 5 { vec![4, 5] } else { vec![4] };
                    self.lb_common = self.lb_eq_rates[0];
                }
            }
        }
        self.goto(St::LoopEntry);
        self.lb_ts = 0;
        self.lb_stage = if !lead && self.lb_common != self.rate { 1 } else { 0 };
        if !lead && self.lb_stage == 0 && self.lb_rx_comp {
            return self.loop_to_active();
        }
        self.lb_stage_tx()
    }

    /// The Loopback.Entry TS1 of this port: Loopback bit (and the Lead's Compliance Receive / Modified Compliance bits), Link and Lane PAD.
    fn lb_ts1(&self, l: usize) -> TsMsg {
        let mut t = self.base_ts(TsKind::Ts1, l);
        t.link = PAD;
        t.lane = PAD;
        t.ctl = CTL_LOOPBACK;
        // the 16 TS1 before a rate change to a rate the equalization is performed at carry Enhanced Link Behavior Control 01b on the Lane under test
        if self.lb_lead && self.lb_lut == Some(l) && !self.lb_rate_done && self.lb_eq_idx < self.lb_eq_rates.len() && self.lb_eq_rates[self.lb_eq_idx] != self.rate {
            t.ctl |= CTL_ELBC_01;
        }
        if self.lb_lead {
            if self.lb_comp_tx {
                t.ctl |= CTL_COMPLIANCE_RX;
            }
            if let Some(c) = self.cfg.loop_lead {
                if c.modified {
                    t.ctl |= CTL_MODIFIED_LB;
                }
            }
        }
        t
    }

    fn lb_stage_tx(&mut self) -> Vec<TxOs> {
        let n = self.cfg.lanes;
        match self.lb_stage {
            0 | 3 => {
                let o = self.ts_slot(&|s, l| s.lb_ts1(l));
                if matches!(o.first(), Some(TxOs::Ts(_))) {
                    self.lb_ts += 1;
                }
                o
            }
            1 => vec![TxOs::Eios; n],
            _ => self.quiet(),
        }
    }

    fn lb_slots(&self, ps: u64) -> u64 {
        ps.div_ceil(slot_ps(self.rate))
    }

    fn loop_to_active(&mut self) -> Vec<TxOs> {
        self.stats.lb_active += 1;
        self.lb_start = 0;
        self.lb_eios = 0;
        self.lb_quiet_seen = false;
        self.goto(St::LoopActive);
        self.loop_active_tx()
    }

    fn loop_entry(&mut self, rx: &[Option<RxOs>]) -> Vec<TxOs> {
        let n = self.cfg.lanes;
        let lead = self.lb_lead;
        // runs of TS1 with the Loopback bit (runs2) and of any TS1 (runs3), per lane
        for l in 0..n {
            match Self::ts_of(rx, l) {
                Some(t) if t.kind == TsKind::Ts1 && t.ctl & CTL_LOOPBACK != 0 => self.runs2[l] += 1,
                Some(_) => self.runs2[l] = 0,
                None => {}
            }
            match Self::ts_of(rx, l) {
                Some(t) if t.kind == TsKind::Ts1 => self.runs3[l] += 1,
                Some(_) => self.runs3[l] = 0,
                None => {}
            }
        }
        match self.lb_stage {
            0 | 3 => {
                // a rate change is due: the Lead after 16 consecutive TS1, the Follower at once (stage 1)
                // the Lead sends 16 TS1 before the EIOSQ of a rate change; so does a Downstream Port Follower after Recovery.Equalization (p.525)
                let sender = lead || (self.lb_from_eq && self.cfg.role == Role::Dsp);
                if sender && self.lb_common != self.rate && !self.lb_rate_done && self.lb_ts >= LB_TS1_BEFORE_RATE_CHANGE {
                    self.lb_stage = 1;
                    return self.lb_stage_tx();
                }
                let rate_ok = self.lb_common == self.rate || self.lb_rate_done;
                if rate_ok {
                    if lead {
                        if self.lb_comp_tx {
                            if self.lb_wait >= self.lb_slots(LB_COMPLIANCE_RX_PS) {
                                return self.loop_to_active();
                            }
                        } else if self.runs2.iter().all(|&x| x >= 2) {
                            return self.loop_to_active();
                        }
                    } else {
                        let ok = if self.rate < 2 { self.runs3.iter().all(|&x| x >= 1) } else { self.runs3.iter().all(|&x| x >= 2) };
                        if ok {
                            return self.loop_to_active();
                        }
                    }
                }
                self.lb_wait += 1;
                if self.lb_wait > u64::from(LB_ENTRY_TIMEOUT_MS * MS) + self.lb_slots(LB_COMPLIANCE_RX_PS) && lead {
                    self.stats.timeouts += 1;
                    return self.loop_to_exit();
                }
                self.lb_stage_tx()
            }
            1 => {
                // the EIOSQ (two EIOS at 5.0 GT/s) before the rate change
                self.lb_wait += 1;
                let need = if self.rate == 1 { 2 } else { 1 };
                if self.lb_wait >= need {
                    self.lb_stage = 2;
                    self.lb_wait = 0;
                    self.rx_rate = self.lb_common;
                    return self.quiet();
                }
                self.lb_stage_tx()
            }
            _ => {
                self.lb_wait += 1;
                let ps = if lead { LB_LEAD_EI_PS } else { LB_FOLLOWER_EI_PS };
                if self.lb_wait >= self.lb_slots(ps) {
                    // the rate changes inside the electrical idle (4.2.7.10.1); a 64 GT/s hop starts with the EIEOS burst
                    let from = self.rate;
                    self.rate = self.lb_common;
                    self.rx_rate = self.lb_common;
                    self.lb_rate_done = true;
                    self.stats.lb_rate_changes += 1;
                    self.eq_log.push(format!("{:?} Loopback.Entry rate {} -> {}", self.cfg.role, from, self.rate));
                    self.runs.iter_mut().for_each(|r| *r = 0);
                    self.runs2.iter_mut().for_each(|r| *r = 0);
                    self.runs3.iter_mut().for_each(|r| *r = 0);
                    self.lb_wait = 0;
                    self.lb_ts = 0;
                    self.eieos_first(true);
                    // "Next state is Recovery.Equalization if the data rate was changed to 32.0 or 64.0 GT/s and 16 consecutive TS1 with Enhanced Link
                    // Behavior Control 01b were sent" (the Follower: the same, p.526): perform_equalization_for_loopback = 1b
                    if self.lb_lut.is_some() && self.lb_eq_idx < self.lb_eq_rates.len() && self.lb_eq_rates[self.lb_eq_idx] == self.rate {
                        return self.lb_enter_eq();
                    }
                    if !lead && self.lb_rx_comp {
                        return self.loop_to_active();
                    }
                    self.lb_stage = if lead { 0 } else { 3 };
                    return self.lb_stage_tx();
                }
                self.quiet()
            }
        }
    }

    /// The first slots of Loopback.Active of the Lead: an Ordered Set that resynchronises the descrambler of its own receiver on the looped-back
    /// stream (a TS1 at 8b/10b, whose COM re-initialises the 16-bit LFSR; an EIEOS at 5.0 GT/s and above), at 64.0 GT/s followed by the SDS pair and
    /// a Control SKP OS (the Lead is not required to send them, 4.2.2.6, but its receiver needs them to find the flit stream).
    fn loop_active_tx(&mut self) -> Vec<TxOs> {
        let n = self.cfg.lanes;
        if !self.lb_lead {
            return vec![TxOs::Loop; n];
        }
        let i = self.lb_start;
        self.lb_start += 1;
        let r = self.rate;
        match (coding(r), i) {
            (Coding::B8b10b, 0 | 1) => self.ts_slot_plain_lb(),
            (Coding::B8b10b, _) => vec![TxOs::Idle; n],
            (Coding::B128, 0) => vec![TxOs::Eieos; n],
            (Coding::B128, _) => vec![TxOs::Idle; n],
            (Coding::B1b1b, 0) => vec![TxOs::Eieos; n],
            (Coding::B1b1b, 1) => vec![TxOs::Sds; n],
            (Coding::B1b1b, 2) => vec![TxOs::CtlSkp; n],
            (Coding::B1b1b, _) => vec![TxOs::Idle; n],
        }
    }

    fn ts_slot_plain_lb(&mut self) -> Vec<TxOs> {
        let n = self.cfg.lanes;
        (0..n).map(|l| TxOs::Ts(self.lb_ts1(l))).collect()
    }

    fn loop_active(&mut self, rx: &[Option<RxOs>]) -> Vec<TxOs> {
        if self.lb_lead {
            if self.lb_exit_req {
                return self.loop_to_exit();
            }
            return self.loop_active_tx();
        }
        // Follower: four consecutive EIOS on any lane lead to Loopback.Exit (4.2.7.10.2)
        for l in 0..self.cfg.lanes {
            match &rx[l] {
                Some(RxOs::Eios) => self.runs[l] += 1,
                Some(RxOs::Skp) | None => {}
                Some(_) => self.runs[l] = 0,
            }
        }
        if self.runs.iter().any(|&x| x >= LB_EXIT_EIOS) || self.lb_exit_req {
            return self.loop_to_exit();
        }
        vec![TxOs::Loop; self.cfg.lanes]
    }

    fn loop_to_exit(&mut self) -> Vec<TxOs> {
        self.goto(St::LoopExit);
        self.lb_eios = 0;
        self.lb_wait = 0;
        self.lb_quiet_seen = false;
        self.loop_exit_tx(&vec![None; self.cfg.lanes])
    }

    fn loop_exit_tx(&mut self, rx: &[Option<RxOs>]) -> Vec<TxOs> {
        let n = self.cfg.lanes;
        if self.lb_lead {
            // eight consecutive EIOS (one for a Port that supports 2.5 GT/s only), then electrical idle for 2 ms
            let want = if self.cfg.max_rate == 0 { 1 } else { LB_LEAD_EXIT_EIOS };
            if self.lb_eios < want {
                self.lb_eios += 1;
                return vec![TxOs::Eios; n];
            }
            self.lb_wait += 1;
            if self.lb_wait >= self.lb_slots(LB_EXIT_EI_PS) {
                return self.loop_done();
            }
            return self.quiet();
        }
        // Follower: everything received before its Receivers go idle is looped back, then electrical idle for 2 ms
        if !self.lb_quiet_seen && rx.iter().any(|r| matches!(r, Some(RxOs::Quiet))) {
            self.lb_quiet_seen = true;
            self.lb_wait = 0;
        }
        if self.lb_quiet_seen {
            self.lb_wait += 1;
            if self.lb_wait >= self.lb_slots(LB_EXIT_EI_PS) {
                return self.loop_done();
            }
            return self.quiet();
        }
        vec![TxOs::Loop; n]
    }

    fn loop_exit(&mut self, rx: &[Option<RxOs>]) -> Vec<TxOs> {
        self.loop_exit_tx(rx)
    }

    /// Recovery.Equalization from Loopback.Entry (4.2.7.10.1 pp.522-526): the equalization phases on the Lane under test at the rate just reached.
    fn lb_enter_eq(&mut self) -> Vec<TxOs> {
        self.lb_in_eq = true;
        self.lb_from_eq = false;
        self.lb_eq_idx += 1;
        self.enter_eq();
        self.eq_tx()
    }

    /// The end of the equalization of the Loopback procedure, successful or after its timeout: Loopback.Entry with TS1 of Equalization Control 00b; if the
    /// procedure goes on at 64.0 GT/s the Lead sends 16 TS1 (Enhanced Link Behavior Control 01b), an EIOSQ and idles 1 ms before the rate change, the Follower
    /// an EIOSQ and 2 ms (a Downstream Port Follower the 16 TS1 first), then Recovery.Equalization again.
    fn lb_eq_exit(&mut self) -> Vec<TxOs> {
        self.lb_in_eq = false;
        self.lb_from_eq = true;
        self.lb_rate_done = false;
        self.lb_ts = 0;
        self.lb_wait = 0;
        self.lb_eios = 0;
        self.goto(St::LoopEntry);
        let lead = self.lb_lead;
        if self.lb_eq_idx < self.lb_eq_rates.len() {
            self.lb_common = self.lb_eq_rates[self.lb_eq_idx];
            self.lb_stage = if lead || self.cfg.role == Role::Dsp { 0 } else { 1 };
        } else {
            self.lb_common = self.rate;
            self.lb_stage = if lead { 0 } else { 3 };
            if self.lb_rx_comp && !lead {
                return self.loop_to_active();
            }
        }
        self.lb_stage_tx()
    }

    fn loop_done(&mut self) -> Vec<TxOs> {
        self.lb_lut = None;
        self.lb_mcp = false;
        self.lb_eq_rates.clear();
        self.lb_in_eq = false;
        self.lb_from_eq = false;
        self.lb_from_rec = false;
        self.stats.lb_exits += 1;
        self.cfg.loop_lead = None;
        self.goto(St::DetectQuiet);
        self.quiet()
    }
}

// ======================================================================================================================
// Recovery
// ======================================================================================================================

impl Ltssm {
    fn ts_of(rx: &[Option<RxOs>], l: usize) -> Option<&TsMsg> {
        match &rx[l] {
            Some(RxOs::Ts(t)) => Some(t),
            _ => None,
        }
    }

    fn any_quiet(rx: &[Option<RxOs>]) -> bool {
        rx.iter().any(|r| matches!(r, Some(RxOs::Quiet) | Some(RxOs::Eios)))
    }

    /// Coefficients of preset `p` at `rate` (the PHY's table when one was reported, else [`preset_coef`]).
    fn pcoef_at(&self, rate: RateIx, p: u8) -> Option<Coef> {
        match self.local.rates.get(rate as usize).copied().flatten() {
            Some(r) => r.presets.get(p as usize).copied(),
            None => preset_coef(p),
        }
    }

    fn pcoef(&self, p: u8) -> Option<Coef> {
        self.pcoef_at(self.rate, p)
    }

    /// The local FS / LF at the current rate.
    fn fs(&self) -> u8 {
        self.local.rates.get(self.rate as usize).copied().flatten().map_or(FS, |r| r.fs)
    }

    fn lf(&self) -> u8 {
        self.local.rates.get(self.rate as usize).copied().flatten().map_or(LF, |r| r.lf)
    }

    /// Lane `l`'s evaluation request of the partner's transmitter setting, if the requester is waiting for an evaluation (`LocalEq::ext_eval`).
    pub fn eval_request(&self, l: usize) -> Option<Coef> {
        self.eval_req.get(l).copied().flatten()
    }

    /// The receiver's answer to [`Ltssm::eval_request`] (a Figure of Merit: higher is better).
    pub fn eval_response(&mut self, l: usize, c: Coef, fom: i32) {
        self.eval_val[l] = Some((c, fom));
        self.eval_req[l] = None;
    }

    /// Requests lane `l`'s partner answered with Reject Coefficient Values so far.
    pub fn eval_rejects(&self, l: usize) -> u32 {
        self.eval_rej.get(l).copied().unwrap_or(0)
    }

    /// The equalization phase and, per lane, the setting of the local transmitter (what `TxDeemph` must carry) while in Recovery.Equalization.
    pub fn eq_phase(&self) -> Option<u8> {
        (self.st == St::Equalization).then_some(self.eq.phase)
    }

    /// Lane `l`'s current transmitter setting (preset, coefficients).
    pub fn tx_setting(&mut self, l: usize) -> (u8, Coef) {
        self.lane_in(l);
        let o = (self.eq.tx_preset, self.eq.tx_coef);
        self.lane_in(l);
        o
    }

    /// Swap Lane `l`'s equalization state in (and, called again, out): between calls `self.eq` is Lane 0's.
    fn lane_in(&mut self, l: usize) {
        if l == 0 {
            return;
        }
        std::mem::swap(&mut self.eq, &mut self.eq_l[l]);
        std::mem::swap(&mut self.key_run, &mut self.key_run_l[l]);
        self.cur_lane = if self.cur_lane == l { 0 } else { l };
    }

    /// The transmitter setting (preset, coefficients) of every lane now.
    fn lane_settings(&mut self) -> Vec<(u8, Coef)> {
        let n = self.cfg.lanes;
        (0..n)
            .map(|l| {
                self.lane_in(l);
                let o = (self.eq.tx_preset, self.eq.tx_coef);
                self.lane_in(l);
                o
            })
            .collect()
    }

    /// The setting Lane `l` ended its last equalization at `rate` with.
    pub fn eq_result(&self, l: usize, rate: RateIx) -> Option<(u8, Coef)> {
        self.stored_l.get(l).and_then(|s| s[rate as usize])
    }

    fn rcvr_lock_tx(&mut self) -> Vec<TxOs> {
        let r = self.rate;
        let st = self.lane_settings();
        let pc = self.tx_precode && r >= 4;
        self.ts_slot(&|s, l| {
            let (preset, coef) = st[l];
            let mut t = s.base_ts(TsKind::Ts1, l);
            if r >= 2 {
                t.ec = 0;
                t.preset = preset;
                t.pre = coef.pre;
                t.pre2 = coef.pre2;
                t.cur = coef.cur;
                t.post = coef.post;
                t.precode_on = pc;
            }
            t
        })
    }

    fn rcvr_lock(&mut self, rx: &[Option<RxOs>]) -> Vec<TxOs> {
        let n = self.cfg.lanes;
        let r = self.rate;
        let b1 = coding(r) == Coding::B1b1b;
        // directed_speed_change is set when any lane receives eight consecutive TS1 with speed_change = 1 (4.2.7.4.1 note a)
        for l in 0..n {
            match Self::ts_of(rx, l) {
                Some(t) if t.kind == TsKind::Ts1 && t.rate_id & RATE_SPEED_CHANGE != 0 => self.runs2[l] += 1,
                Some(_) => self.runs2[l] = 0,
                None => {}
            }
            match Self::ts_of(rx, l) {
                Some(t) if t.kind == TsKind::Ts1 && t.ec != 0 => self.runs3[l] += 1,
                Some(_) => self.runs3[l] = 0,
                None => {}
            }
        }
        if !self.directed && self.runs2.iter().any(|&x| x >= 8) {
            self.directed = true;
        }
        let dir = self.directed;
        let (lk, ln) = (self.link_no, self.lane_no.clone());
        let eqrate = r >= 2;
        self.runs_from(rx, &|t, l| {
            matches!(t.kind, TsKind::Ts1 | TsKind::Ts2) && (b1 || (t.link == lk && t.lane == ln[l])) && ((t.rate_id & RATE_SPEED_CHANGE != 0) == dir) && (!eqrate || t.kind == TsKind::Ts2 || t.ec == 0)
        });
        if eqrate && self.start_eq_w_preset {
            self.enter_eq();
            return self.eq_tx();
        }
        let usp_redo = self.cfg.role == Role::Usp && eqrate && self.runs3.iter().all(|&x| x >= 8) && self.entered_from != St::RecIdle;
        if usp_redo {
            self.enter_eq();
            return self.eq_tx();
        }
        if self.runs.iter().all(|&x| x >= 8) {
            self.note_remote(rx);
            self.goto(St::RcvrCfg);
            self.start_eq_w_preset = false;
            return self.rcvr_cfg_tx();
        }
        if self.in_st > 24 * MS {
            self.stats.timeouts += 1;
            self.stats.fallbacks += 1;
            self.want = None;
            if self.changed_speed_recovery || self.rate > 0 {
                return self.enter_speed(false);
            }
            self.goto(St::DetectQuiet);
            return self.quiet();
        }
        self.rcvr_lock_tx()
    }

    // ------------------------------------------------------------------ Recovery.Equalization

    fn enter_eq(&mut self) {
        let rate = self.rate as usize;
        let dsp = self.cfg.role == Role::Dsp;
        self.eq_done[rate] = true;
        self.start_eq_w_preset = false;
        let preset = match self.rx_preset[rate] {
            Some(p) => p,
            None if dsp => self.cfg.dsp_preset[rate],
            None => self.cfg.usp_preset[rate],
        };
        let tx_coef = self.pcoef(preset).unwrap_or(self.pcoef(4).unwrap());
        self.eq = EqState { phase: if dsp { 1 } else { 0 }, tx_preset: preset, tx_coef, peer_fs: FS, peer_lf: LF, ..Default::default() };
        self.eq_l = vec![self.eq.clone(); self.cfg.lanes];
        self.ext0 = vec![0; self.cfg.lanes];
        self.key_run_l = vec![(None, 0); self.cfg.lanes];
        self.cur_lane = 0;
        self.goto(St::Equalization);
        self.stats.eq_phases[self.eq.phase as usize] += 1;
        if self.rate == 5 {
            self.eieos_first(false);
        }
        self.eq_log.push(format!("{:?} enters Recovery.Equalization at rate {} phase {} preset P{}", self.cfg.role, self.rate, self.eq.phase, preset));
    }

    /// The EC value this port transmits in its phase, and whether it is a requester there.
    fn eq_role(&self) -> (u8, bool) {
        match (self.cfg.role, self.eq.phase) {
            (Role::Dsp, 1) => (if self.rate == 5 && !self.eq.p1_ec1 { 0 } else { 1 }, false),
            (Role::Dsp, 2) => (2, false),
            (Role::Dsp, _) => (3, true),
            (Role::Usp, 0) => (0, false),
            (Role::Usp, 1) => (1, false),
            (Role::Usp, 2) => (2, true),
            (Role::Usp, _) => (3, false),
        }
    }

    /// Table 4-51: which of TS0 / TS1 each phase transmits at 64.0 GT/s.
    fn eq_uses_ts0(&self) -> bool {
        if self.rate != 5 {
            return false;
        }
        match (self.cfg.role, self.eq.phase) {
            (_, 0) | (_, 1) => true,
            (Role::Dsp, 2) => !self.eq.ts1_now,
            (Role::Usp, 2) => true,
            (Role::Dsp, _) => false,
            (Role::Usp, _) => !self.eq.ts1_now,
        }
    }

    fn eq_msg(&self) -> TsMsg {
        let (ec, requester) = self.eq_role();
        let mut t = TsMsg::new(if self.eq_uses_ts0() { TsKind::Ts0 } else { TsKind::Ts1 });
        t.n_fts = 64;
        t.rate_id = self.rate_id(false);
        t.ec = ec;
        t.precode_on = self.tx_precode && self.rate >= 4;
        // a Pseudo Port in Phase 2 Active (4.3.7.2.1.2): the Retimer's partners wait for two TS1 with the bit clear
        t.retimer_ext = match self.rt_ree {
            Some(v) => v,
            None => self.cfg.pseudo_port && self.rate >= 3 && self.rate < 5 && self.cfg.role == Role::Usp && self.eq.phase == 2,
        };
        let cur = self.eq.tx_coef;
        let set = |t: &mut TsMsg, c: Coef| {
            t.pre = c.pre;
            t.pre2 = c.pre2;
            t.cur = c.cur;
            t.post = c.post;
        };
        if ec <= 1 {
            t.preset = self.eq.tx_preset;
            set(&mut t, cur);
            t.fs = self.fs();
            t.lf = self.lf();
        } else if requester {
            match self.eq.cur {
                Some(Req::Preset(p)) => {
                    t.use_preset = true;
                    t.preset = p;
                    set(&mut t, self.pcoef(p).unwrap_or_default());
                }
                Some(Req::Coef(c)) => {
                    t.use_preset = false;
                    t.preset = self.eq.tx_preset;
                    set(&mut t, c);
                }
                None => {
                    t.preset = self.eq.tx_preset;
                    set(&mut t, cur);
                }
            }
        } else {
            match self.eq.refl {
                Some((Req::Preset(p), ok)) => {
                    t.use_preset = true;
                    t.preset = p;
                    set(&mut t, if ok { cur } else { self.pcoef(p).unwrap_or(cur) });
                    t.reject = !ok;
                }
                Some((Req::Coef(c), ok)) => {
                    t.use_preset = false;
                    t.preset = self.eq.tx_preset;
                    set(&mut t, if ok { cur } else { c });
                    t.reject = !ok;
                }
                None => {
                    t.preset = self.eq.tx_preset;
                    set(&mut t, cur);
                }
            }
        }
        t
    }

    fn eq_tx(&mut self) -> Vec<TxOs> {
        let n = self.cfg.lanes;
        let msgs: Vec<TsMsg> = (0..n)
            .map(|l| {
                self.lane_in(l);
                let m = self.eq_msg();
                self.lane_in(l);
                m
            })
            .collect();
        self.ts_slot(&|s, l| {
            let mut t = msgs[l];
            if coding(s.rate) != Coding::B1b1b {
                t.link = s.link_no;
                t.lane = s.lane_no[l];
            }
            t
        })
    }

    /// Responder side of a phase: two consecutive TS with this phase's EC and the same request change our transmitter (4.2.7.4.2).
    fn eq_respond(&mut self, ec: u8, t: &TsMsg) {
        let key = (t.use_preset, if t.use_preset { t.preset } else { 0 }, if t.use_preset { Coef::default() } else { Coef { pre: t.pre, pre2: t.pre2, cur: t.cur, post: t.post } });
        if t.ec != ec {
            return;
        }
        if self.key_run.0 == Some(key) {
            self.key_run.1 += 1;
        } else {
            self.key_run = (Some(key), 1);
        }
        if self.key_run.1 >= 2 && self.eq.last_key != Some(key) {
            let req = if key.0 { Req::Preset(key.1) } else { Req::Coef(key.2) };
            let coef = match req {
                Req::Preset(p) => self.pcoef(p),
                Req::Coef(c) => coef_legal(c, self.fs(), self.lf()).then_some(c),
            };
            let ok = coef.is_some();
            if let Some(c) = coef {
                self.eq.tx_coef = c;
                if let Req::Preset(p) = req {
                    self.eq.tx_preset = p;
                }
            }
            self.eq.refl = Some((req, ok));
            self.eq.last_key = Some(key);
            if self.cur_lane == 0 {
                self.eq_log.push(format!("{:?} phase {} answers {:?}: {}", self.cfg.role, self.eq.phase, req, if ok { "accepted" } else { "Reject Coefficient Values" }));
            }
        }
    }

    fn eq_min_slots(&self) -> u32 {
        // a request is held for at least 1 us (4.2.7.4.2.1.3)
        (1_000_000u64.div_ceil(slot_ps(self.rate))) as u32
    }

    /// The requester's next request: the candidate presets, then one coefficient request derived from the best accepted setting, then
    /// (`probe_illegal`) one request that breaks rule a of 4.2.4.1, then the winner again.
    fn eq_next_request(&mut self) {
        if self.eq.stage == 0 {
            let c = self.cfg.lane_cands.get(self.cur_lane).filter(|v| !v.is_empty()).unwrap_or(&self.cfg.cands);
            self.eq.todo = c.iter().map(|&p| Req::Preset(p)).collect();
            self.eq.stage = 1;
        }
        if self.eq.stage == 1 {
            if !self.eq.todo.is_empty() {
                self.eq.cur = Some(self.eq.todo.remove(0));
                return;
            }
            self.eq.stage = 2;
        }
        if self.eq.stage == 2 {
            self.eq.stage = 3;
            if let Some((_, b, _)) = self.eq.best {
                // move one step of post-cursor into the cursor (keeps rule b) if that stays legal for the partner
                let mut c = b;
                if c.post > 0 {
                    c.post -= 1;
                    c.cur += 1;
                }
                if !coef_legal(c, self.eq.peer_fs, self.eq.peer_lf) {
                    c = b;
                }
                self.eq.cur = Some(Req::Coef(c));
                return;
            }
        }
        if self.eq.stage == 3 {
            self.eq.stage = 4;
            if self.cfg.probe_illegal {
                // |C-1| above Floor(FS/4) while the sum still equals FS
                self.eq.cur = Some(Req::Coef(Coef { pre: FS / 4 + 2, pre2: 0, cur: FS - (FS / 4 + 2), post: 0 }));
                return;
            }
        }
        // the winner, held until it is reflected
        self.eq.finishing = true;
        self.eq.cur = self.eq.best.map(|(r, _, _)| r).or(Some(Req::Preset(self.eq.tx_preset)));
    }

    /// Requester side of a phase: hold each request >= 1 us, read the reflection, keep the best accepted setting.
    fn eq_request(&mut self, ec: u8, t: Option<&TsMsg>) {
        if self.eq.done_req {
            return;
        }
        if self.eq.cur.is_none() {
            self.eq_next_request();
            self.eq.since = 0;
            self.stats.eq_requests += u32::from(self.cur_lane == 0);
        }
        self.eq.since += 1;
        let min = self.eq_min_slots();
        let Some(cur) = self.eq.cur else { return };
        let mut resolved = None;
        if let Some(t) = t {
            if t.ec == ec && self.eq.since >= 3 {
                let m = match cur {
                    Req::Preset(p) => t.preset == p,
                    Req::Coef(c) => Coef { pre: t.pre, pre2: t.pre2, cur: t.cur, post: t.post } == c,
                };
                if m {
                    resolved = Some((t.reject, Coef { pre: t.pre, pre2: t.pre2, cur: t.cur, post: t.post }));
                }
            }
        }
        if resolved.is_some() && self.eq.since < min {
            return;
        }
        if resolved.is_none() && self.eq.since < min * 3 {
            return;
        }
        match resolved {
            Some((true, _)) => {
                self.eval_rej[self.cur_lane] += 1;
                self.eq.rejected += 1;
                self.stats.eq_rejects += u32::from(self.cur_lane == 0);
                if self.cur_lane == 0 {
                    self.eq_log.push(format!("{:?} phase {}: {:?} rejected", self.cfg.role, self.eq.phase, cur));
                }
            }
            Some((false, c)) => {
                let sc = if self.local.ext_eval && !self.eq.finishing {
                    let l = self.cur_lane;
                    match self.eval_val[l] {
                        Some((cc, s)) if cc == c => {
                            self.eval_val[l] = None;
                            s
                        }
                        _ => {
                            // the receiver's evaluation is not here yet: hold this request (its reflection stays on the wire)
                            self.eval_val[l] = None;
                            self.eval_req[l] = Some(c);
                            return;
                        }
                    }
                } else {
                    score(c)
                };
                self.eq.accepted += 1;
                if !self.eq.finishing && self.eq.best.is_none_or(|(_, _, b)| sc > b) {
                    self.eq.best = Some((cur, c, sc));
                }
                if self.cur_lane == 0 {
                    self.eq_log.push(format!("{:?} phase {}: {:?} accepted score {}", self.cfg.role, self.eq.phase, cur, sc));
                }
            }
            None => {
                if self.cur_lane == 0 {
                    self.eq_log.push(format!("{:?} phase {}: {:?} not reflected", self.cfg.role, self.eq.phase, cur));
                }
            }
        }
        if self.eq.finishing {
            self.eq.done_req = resolved.is_some_and(|(rej, _)| !rej);
            self.eq.since = 0;
            return;
        }
        self.eq_next_request();
        self.eq.since = 0;
        self.stats.eq_requests += u32::from(self.cur_lane == 0);
    }

    fn eq_phase_lane(&mut self, ph: u8) {
        self.eq.phase = ph;
        self.eq.cur = None;
        self.eq.todo.clear();
        self.eq.refl = None;
        self.eq.last_key = None;
        self.eq.done_req = false;
        self.eq.finishing = false;
        self.eq.best = None;
        self.eq.accepted = 0;
        self.eq.rejected = 0;
        self.eq.stage = 0;
        self.key_run = (None, 0);
    }

    /// The same phase on every lane (the phases are the Link's; each Lane's requests and settings within them are its own).
    fn eq_phase_to(&mut self, ph: u8) {
        for l in 0..self.cfg.lanes {
            self.lane_in(l);
            self.eq_phase_lane(ph);
            self.lane_in(l);
        }
        self.runs.iter_mut().for_each(|r| *r = 0);
        self.runs2.iter_mut().for_each(|r| *r = 0);
        self.in_st = 0;
        self.rt_done = false;
        self.stats.eq_phases[ph as usize] += 1;
        self.eq_log.push(format!("{:?} -> Phase {} (rate {})", self.cfg.role, ph, self.rate));
    }

    fn equalization(&mut self, rx: &[Option<RxOs>]) -> Vec<TxOs> {
        let dsp = self.cfg.role == Role::Dsp;
        let ph = self.eq.phase;
        let is64 = self.rate == 5;
        // the equalization of the Lane under test procedure runs between nodes whose electrical idle times are real (1 ms / 2 ms of the rate change), so its
        // timeouts are real time too (defined here: the model's scaled milliseconds are 600 slots)
        let lb = self.lb_in_eq;
        let msq: u32 = if lb { (1_000_000_000u64 / slot_ps(self.rate)) as u32 } else { MS };
        let lim = |ms: u32| ms * msq * if is64 && !lb { 2 } else { 1 };
        if rx.iter().flatten().any(|o| matches!(o, RxOs::Ts(t) if t.reset_eieos)) {
            self.ts_since_eieos = 0;
        }
        let is_ts = |t: &TsMsg| t.kind != TsKind::Ts2;
        for l in 0..self.cfg.lanes {
            match Self::ts_of(rx, l) {
                Some(t) if is_ts(t) && !t.retimer_ext => self.ext0[l] += 1,
                Some(t) if is_ts(t) => self.ext0[l] = 0,
                _ => {}
            }
        }
        // 16.0 GT/s and above: the Port moves on only after two consecutive TS1 with Retimer Equalization Extend clear (4.2.7.4.2 pp.490-502)
        let ext_ok = self.rate < 3 || self.ext0.iter().all(|&x| x >= 2);
        let pseudo = self.cfg.pseudo_port;
        let lim2 = |s: &Self| if pseudo { 32 * MS * if s.rate == 5 { 2 } else { 1 } } else { lim(24) };
        let lim3 = |s: &Self| if !pseudo { lim(24) } else if s.rate == 2 { 5 * MS / 2 } else { 22 * MS * if s.rate == 5 { 2 } else { 1 } };
        let _ = lb;
        match (dsp, ph) {
            (true, 1) => {
                // 64 GT/s: two consecutive TS0 with EC 00b (Retimer Equalization Extend clear) let the Downstream Port start EC 01b
                if is64 && !self.eq.p1_ec1 {
                    for l in 0..self.cfg.lanes {
                        match Self::ts_of(rx, l) {
                            Some(t) if t.kind == TsKind::Ts0 && t.ec == 0 && !t.retimer_ext => self.runs2[l] += 1,
                            Some(_) => self.runs2[l] = 0,
                            None => {}
                        }
                    }
                    if self.runs2.iter().all(|&x| x >= 2) {
                        self.eq.p1_ec1 = true;
                        self.eq_l.iter_mut().for_each(|e| e.p1_ec1 = true);
                    }
                }
                self.runs_from(rx, &|t, _| is_ts(t) && t.ec == 1);
                if self.runs.iter().all(|&x| x >= 2) {
                    self.eq_peer_fs_lf(rx);
                    self.eq_phase_to(2);
                } else if self.in_st > lim(12) {
                    return self.eq_fail();
                }
            }
            (true, 2) => {
                self.eq_each_respond(2, rx);
                if is64 && !self.eq.ts1_now {
                    for l in 0..self.cfg.lanes {
                        match Self::ts_of(rx, l) {
                            Some(t) if t.kind == TsKind::Ts0 && t.ec == 2 => self.runs2[l] += 1,
                            Some(_) => self.runs2[l] = 0,
                            None => {}
                        }
                    }
                    if self.runs2.iter().all(|&x| x >= 2) {
                        self.eq.ts1_now = true;
                        self.eq_l.iter_mut().for_each(|e| e.ts1_now = true);
                    }
                }
                self.runs_from(rx, &|t, _| is_ts(t) && t.ec == 3);
                if self.runs.iter().all(|&x| x >= 2) {
                    self.eq_phase_to(3);
                } else if self.in_st > if self.rt_wrong_timeout { lim3(self) } else { lim2(self) } {
                    return self.eq_fail();
                }
            }
            (true, _) => {
                let done = self.eq_each_request(3, rx) && ext_ok;
                self.rt_done = done;
                if done && !self.rt_hold {
                    return self.eq_end();
                }
                if !(done && self.rt_hold) && self.in_st > if self.rt_wrong_timeout { lim2(self) } else { lim3(self) } {
                    return self.eq_fail();
                }
            }
            (false, 0) => {
                self.runs_from(rx, &|t, _| is_ts(t) && t.ec == 1 && !t.retimer_ext);
                if self.runs.iter().all(|&x| x >= 2) {
                    self.eq_peer_fs_lf(rx);
                    self.eq_phase_to(1);
                } else if self.in_st > lim(12) {
                    return self.eq_fail();
                }
            }
            (false, 1) => {
                self.runs_from(rx, &|t, _| is_ts(t) && t.ec == 2);
                for l in 0..self.cfg.lanes {
                    match Self::ts_of(rx, l) {
                        Some(t) if is_ts(t) && t.ec == 0 => self.runs2[l] += 1,
                        Some(_) => self.runs2[l] = 0,
                        None => {}
                    }
                }
                if self.runs.iter().all(|&x| x >= 2) {
                    self.eq_phase_to(2);
                } else if self.runs2.iter().all(|&x| x >= 8) {
                    // the Downstream Port left the equalization: Recovery.RcvrLock
                    return self.eq_end();
                } else if self.in_st > lim(12) {
                    return self.eq_fail();
                }
            }
            (false, 2) => {
                let done = self.eq_each_request(2, rx) && ext_ok;
                self.rt_done = done;
                if done && !self.rt_hold {
                    self.eq_phase_to(3);
                } else if !(done && self.rt_hold) && self.in_st > if self.rt_adopted != self.rt_wrong_timeout { lim3(self) } else { lim2(self) } {
                    return self.eq_fail();
                }
            }
            (false, _) => {
                self.eq_each_respond(3, rx);
                if is64 && !self.eq.ts1_now {
                    for l in 0..self.cfg.lanes {
                        match Self::ts_of(rx, l) {
                            Some(t) if t.kind == TsKind::Ts1 && t.ec == 3 => self.runs2[l] += 1,
                            Some(_) => self.runs2[l] = 0,
                            None => {}
                        }
                    }
                    if self.runs2.iter().all(|&x| x >= 2) {
                        self.eq.ts1_now = true;
                        self.eq_l.iter_mut().for_each(|e| e.ts1_now = true);
                    }
                }
                self.runs_from(rx, &|t, _| t.kind == TsKind::Ts1 && t.ec == 0);
                if self.runs.iter().all(|&x| x >= 2) {
                    return self.eq_end();
                } else if self.in_st > if self.rt_adopted != self.rt_wrong_timeout { lim2(self) } else { lim3(self) } {
                    return self.eq_fail();
                }
            }
        }
        self.eq_tx()
    }

    /// The partner's FS / LF as every lane received them (stored for the lane's own Phase 3 requests).
    fn eq_peer_fs_lf(&mut self, rx: &[Option<RxOs>]) {
        for l in 0..self.cfg.lanes {
            self.lane_in(l);
            if let Some(RxOs::Ts(t)) = &rx[l] {
                self.eq.peer_fs = t.fs;
                self.eq.peer_lf = t.lf;
            }
            self.lane_in(l);
        }
    }

    /// Responder side of a phase on every lane, each with its own TS.
    fn eq_each_respond(&mut self, ec: u8, rx: &[Option<RxOs>]) {
        for l in 0..self.cfg.lanes {
            self.lane_in(l);
            if let Some(RxOs::Ts(t)) = &rx[l] {
                let t = *t;
                self.eq_respond(ec, &t);
            }
            self.lane_in(l);
        }
    }

    /// Requester side of a phase on every lane; true when every lane's request search is done.
    fn eq_each_request(&mut self, ec: u8, rx: &[Option<RxOs>]) -> bool {
        let mut all = true;
        for l in 0..self.cfg.lanes {
            self.lane_in(l);
            let t = match &rx[l] {
                Some(RxOs::Ts(t)) => Some(*t),
                _ => None,
            };
            self.eq_request(ec, t.as_ref());
            all &= self.eq.done_req;
            self.lane_in(l);
        }
        all
    }

    /// The equalization of this state is done: Recovery.RcvrLock, or Loopback.Entry for the Lane under test procedure.
    fn eq_end(&mut self) -> Vec<TxOs> {
        self.eq_finish();
        if self.lb_in_eq {
            return self.lb_eq_exit();
        }
        self.rcvr_lock_tx()
    }

    fn eq_finish(&mut self) {
        let rt = self.rate as usize;
        for l in 0..self.cfg.lanes {
            self.lane_in(l);
            self.stored_l[l][rt] = Some((self.eq.tx_preset, self.eq.tx_coef));
            self.lane_in(l);
        }
        self.stored[self.rate as usize] = Some((self.eq.tx_preset, self.eq.tx_coef));
        self.eq_log.push(format!("{:?} equalization at rate {} done: preset P{} coefficients {:?} (accepted {}, rejected {})", self.cfg.role, self.rate, self.eq.tx_preset, self.eq.tx_coef, self.eq.accepted, self.eq.rejected));
        self.goto(St::RcvrLock);
        self.eieos_first(false);
    }

    fn eq_fail(&mut self) -> Vec<TxOs> {
        self.stats.timeouts += 1;
        self.eq_log.push(format!("{:?} equalization timeout in phase {}", self.cfg.role, self.eq.phase));
        if self.rt_adopted {
            // a Retimer's Pseudo Port: the Retimer goes to Force Timeout (4.3.7.2.3); this port keeps its last transmission until it does
            self.rt_timeout = true;
            self.rt_timeout_slots = self.in_st;
            self.in_st = 0;
            return self.eq_tx();
        }
        if self.lb_in_eq {
            // "Next state is Loopback.Entry after a 12 / 24 / 48 ms timeout if perform_equalization_for_loopback is 1b"
            return self.lb_eq_exit();
        }
        self.want = None;
        self.enter_speed(false)
    }

    // ------------------------------------------------------------------ Recovery.Speed

    fn enter_speed(&mut self, successful: bool) -> Vec<TxOs> {
        self.successful = successful;
        self.goto(St::Speed);
        self.stats.fallbacks += u32::from(!successful);
        let none: Vec<Option<RxOs>> = vec![None; self.cfg.lanes];
        self.speed(&none)
    }

    fn speed_target(&self) -> RateIx {
        if self.successful {
            self.new_rate
        } else if self.changed_speed_recovery {
            self.entry_rate
        } else if coding(self.rate) == Coding::B1b1b {
            4
        } else {
            0
        }
    }

    fn speed(&mut self, rx: &[Option<RxOs>]) -> Vec<TxOs> {
        let n = self.cfg.lanes;
        let need_eios = if self.rate == 1 { 2 } else { 1 };
        if self.eios_sent < need_eios {
            self.eios_sent += 1;
            return vec![TxOs::Eios; n];
        }
        for l in 0..n {
            if matches!(rx[l], Some(RxOs::Quiet) | Some(RxOs::Eios)) {
                self.ei_lane[l] = true;
            }
        }
        let target = self.speed_target();
        if !self.ei_started && self.ei_lane.iter().all(|&x| x) {
            self.ei_started = true;
            self.ei_wait = 0;
            self.rx_rate = target;
        }
        if self.ei_started {
            self.ei_wait += 1;
            let ps = if self.successful { SPEED_EI_OK_PS } else { SPEED_EI_BAD_PS };
            let need = ps.div_ceil(slot_ps(self.rate)) as u32;
            if self.ei_wait >= need {
                return self.speed_done(target);
            }
        }
        if self.in_st > 48 * MS {
            self.stats.timeouts += 1;
            self.goto(St::DetectQuiet);
        }
        self.quiet()
    }

    fn speed_done(&mut self, target: RateIx) -> Vec<TxOs> {
        let old = self.rate;
        if self.successful {
            self.changed_speed_recovery = true;
        } else if self.changed_speed_recovery {
            self.changed_speed_recovery = false;
        }
        self.directed = false;
        self.rate = target;
        self.rx_rate = target;
        if target != old {
            self.stats.speed_changes += 1;
        }
        if target >= 4 {
            self.tx_precode = self.peer_precode_req[target as usize];
            self.rx_precode = self.cfg.precode_req;
        } else {
            self.tx_precode = false;
            self.rx_precode = false;
        }
        if target >= 2 {
            let (p, c) = self.stored[target as usize].unwrap_or_else(|| {
                let p = self.rx_preset[target as usize].unwrap_or(4);
                (p, self.pcoef_at(target, p).unwrap_or_default())
            });
            self.eq.tx_preset = p;
            self.eq.tx_coef = c;
            for l in 1..self.cfg.lanes {
                let (pl, cl) = self.stored_l[l][target as usize].unwrap_or((p, c));
                self.eq_l[l].tx_preset = pl;
                self.eq_l[l].tx_coef = cl;
            }
        }
        self.goto(St::RcvrLock);
        self.eieos_first(true);
        self.rcvr_lock_tx()
    }

    // ------------------------------------------------------------------ Recovery.RcvrCfg

    fn rcvr_cfg_tx(&mut self) -> Vec<TxOs> {
        let dsp = self.cfg.role == Role::Dsp;
        let sc = self.directed;
        let hop = self.adv_rate.min(self.cfg.max_rate);
        let r = self.rate;
        let eq_needed = dsp && sc && hop >= 2 && hop > r && !self.no_eq && (!self.eq_done[hop as usize] || self.cfg.redo_eq) && !(self.eq_bypass && hop < 4);
        let usp_pref = !dsp && sc && hop >= 3 && hop > r && !self.eq_done[hop as usize] && !self.no_eq;
        let eqts = eq_needed || usp_pref;
        let preset = if eq_needed { self.cfg.usp_preset[hop as usize] } else { self.cfg.dsp_preset[hop as usize] };
        let pc = eqts && self.cfg.precode_req && hop >= 4;
        let req_eq = self.req_eq_pending;
        self.ts_slot(&|s, l| {
            let mut t = s.base_ts(TsKind::Ts2, l);
            t.eq_ts = eqts;
            t.ts2_preset = if eqts { preset } else { 0 };
            t.precode_req = pc;
            if req_eq && r >= 2 {
                t.req_eq = true;
                t.req_rate = match r {
                    2 => 0,
                    3 => 2,
                    4 => 1,
                    _ => 3,
                };
            }
            t
        })
    }

    fn rcvr_cfg(&mut self, rx: &[Option<RxOs>]) -> Vec<TxOs> {
        let n = self.cfg.lanes;
        let r = self.rate;
        let dsp = self.cfg.role == Role::Dsp;
        let b1 = coding(r) == Coding::B1b1b;
        let (lk, ln) = (self.link_no, self.lane_no.clone());
        let matches_ts2 = move |t: &TsMsg, l: usize| t.kind == TsKind::Ts2 && (b1 || (t.link == lk && t.lane == ln[l]));
        for l in 0..n {
            match Self::ts_of(rx, l) {
                Some(t) if matches_ts2(t, l) => {
                    self.runs[l] += 1;
                    if t.rate_id & RATE_SPEED_CHANGE != 0 {
                        self.runs2[l] += 1;
                        self.runs3[l] = 0;
                    } else {
                        self.runs3[l] += 1;
                        self.runs2[l] = 0;
                    }
                    self.seen_ts[l] = Some(*t);
                }
                Some(_) => {
                    self.runs[l] = 0;
                    self.runs2[l] = 0;
                    self.runs3[l] = 0;
                }
                None => {}
            }
        }
        let any_ts2 = (0..n).any(|l| Self::ts_of(rx, l).is_some_and(|t| t.kind == TsKind::Ts2));
        if any_ts2 && !self.rx_first_ts2 {
            self.rx_first_ts2 = true;
            self.ts_since_eieos = 0;
            self.tx_mark = self.tx_ts;
        }
        if self.rx_first_ts2 {
            self.ts2_after_rx = self.tx_ts - self.tx_mark;
        }
        let sc_rx = (0..n).any(|l| Self::ts_of(rx, l).is_some_and(|t| t.kind == TsKind::Ts2 && t.rate_id & RATE_SPEED_CHANGE != 0));
        if sc_rx && !self.sc_marked {
            self.sc_marked = true;
            self.tx_mark_sc = self.tx_ts;
        }
        if self.runs2.iter().any(|&x| x >= 8) {
            self.speed_rx = true;
        }
        if self.runs3.iter().all(|&x| x >= 8) {
            self.got8 = true;
        }
        // -> Recovery.Speed: eight consecutive TS2 with speed_change on any lane, and 32 (8b/10b) / 128 TS2 sent after receiving one
        if self.speed_rx {
            let t = self.seen_ts.iter().flatten().find(|t| t.rate_id & RATE_SPEED_CHANGE != 0).copied();
            let local = self.adv_rate.min(self.cfg.max_rate);
            let remote = t.map_or(0, |t| adv_max(t.rate_id));
            let ok_rate = r > 0 || (local > 0 && remote > 0);
            let need = if coding(r) == Coding::B8b10b { 32 } else { 128 };
            let sent = self.tx_ts - self.tx_mark_sc >= need;
            // a partner that already left (its EIOS reached us before our last TS2 went out) does not hold us (defined here)
            if ok_rate && (sent || Self::any_quiet(rx)) {
                if let Some(t) = t {
                    return self.rcvr_cfg_to_speed(&t, dsp);
                }
            }
        }
        // -> Recovery.Idle: eight consecutive TS2 with speed_change clear on all lanes and 16 TS2 sent after receiving one
        if self.got8 && self.ts2_after_rx >= 16 && !self.rt_sds_hold {
            self.directed = false;
            self.changed_speed_recovery = false;
            let lb_ts2 = self.seen_ts.iter().flatten().find(|t| t.kind == TsKind::Ts2 && t.ctl & CTL_LOOPBACK != 0).copied();
            self.goto(St::RecIdle);
            // 4.2.7.4.5 p.511: "'if directed' also applies to a Port in Flit Mode that transitioned to this state with the Loopback bit set in the training control
            // field in any configured Lane in the eight consecutive TS2 Ordered Sets that resulted in the transition to this state. This Port becomes the Loopback
            // follower." (Non-Flit Mode: two consecutive TS1 with the Loopback bit in Recovery.Idle itself.)
            if self.flit_neg && self.loop_req.is_none() {
                if let Some(t) = lb_ts2 {
                    self.lb_from_rec = true;
                    self.runs2.iter_mut().for_each(|x| *x = 0);
                    self.runs3.iter_mut().for_each(|x| *x = 0);
                    return self.enter_loopback(false, None, Some(t));
                }
            }
            if let Some(l) = self.loop_req.take() {
                // directed to Loopback: Recovery.Idle is left at once, no idle data is sent (4.2.7.4.7: "If directed to other states, Idle Symbols do not have to be sent")
                self.lb_from_rec = true;
                return self.enter_loopback(true, Some(l), None);
            }
            return self.rec_idle_tx();
        }
        // the partner left (EIOS / idle) before any TS2 arrived: revert (4.2.7.4.4)
        if !self.rx_first_ts2 && Self::any_quiet(rx) && self.in_st > 2 && (self.changed_speed_recovery || r > 0) {
            return self.enter_speed(false);
        }
        if self.in_st > 48 * MS {
            self.stats.timeouts += 1;
            if r <= 1 || self.idle_to_rlock == 0xFF {
                self.goto(St::DetectQuiet);
                return self.quiet();
            }
            self.directed = false;
            self.changed_speed_recovery = false;
            self.goto(St::RecIdle);
            return self.rec_idle_tx();
        }
        self.rcvr_cfg_tx()
    }

    fn rcvr_cfg_to_speed(&mut self, t: &TsMsg, dsp: bool) -> Vec<TxOs> {
        let r = self.rate;
        self.remote_rate_id = t.rate_id;
        self.remote_adv = adv_max(t.rate_id);
        let local = self.adv_rate.min(self.cfg.max_rate);
        let neg = local.min(self.remote_adv);
        self.new_rate = neg;
        let nr = neg as usize;
        if t.req_eq {
            self.eq_log.push(format!("{:?} saw Request Equalization (rate code {})", self.cfg.role, t.req_rate));
        }
        if dsp {
            self.start_eq_w_preset = neg >= 2 && neg > r && !self.no_eq && !(self.eq_bypass && neg < 4) && (!self.eq_done[nr] || self.cfg.redo_eq);
            if t.eq_ts && neg >= 3 {
                self.rx_preset[nr] = Some(t.ts2_preset);
            }
        } else if t.eq_ts && neg >= 2 && neg > r && !self.no_eq {
            self.start_eq_w_preset = true;
            self.rx_preset[nr] = Some(t.ts2_preset);
        }
        if neg >= 4 && t.eq_ts {
            self.peer_precode_req[nr] = t.precode_req;
        }
        self.enter_speed(true)
    }

    // ------------------------------------------------------------------ Recovery.Idle

    fn rec_idle_tx(&mut self) -> Vec<TxOs> {
        let n = self.cfg.lanes;
        let r = self.rate;
        let i = self.idle_tx;
        self.idle_tx += 1;
        let flit = self.flit_neg;
        let o = match coding(r) {
            Coding::B8b10b => TxOs::Idle,
            // 8.0 GT/s: one SDS, then idle data; 16.0 GT/s and above in non-flit mode: a Control SKP OS, then the SDS (4.2.7.4.5)
            Coding::B128 if !flit && r == 2 => {
                if i == 0 {
                    TxOs::Sds
                } else {
                    TxOs::Idle
                }
            }
            Coding::B128 if !flit => match i {
                0 => TxOs::CtlSkp,
                1 => TxOs::Sds,
                _ => TxOs::Idle,
            },
            // flit mode and 1b/1b: the SDS first, then a Control SKP OS, then IDLE flits
            _ => match i {
                0 => TxOs::Sds,
                1 => TxOs::CtlSkp,
                _ => TxOs::Idle,
            },
        };
        vec![o; n]
    }

    /// Idle slots sent so far (the SDS and the Control SKP OS are not idle data).
    fn idle_sent(&self) -> u32 {
        let lead = match coding(self.rate) {
            Coding::B8b10b => 0,
            Coding::B128 if !self.flit_neg => 1 + u32::from(self.rate != 2),
            _ => 2,
        };
        self.idle_tx.saturating_sub(lead)
    }

    fn rec_idle(&mut self, rx: &[Option<RxOs>]) -> Vec<TxOs> {
        let r = self.rate;
        let flit = self.flit_neg;
        if !flit {
            // two consecutive TS1 with the Loopback bit on any configured Lane
            let t = (0..self.cfg.lanes).find_map(|l| Self::ts_of(rx, l).filter(|t| t.kind == TsKind::Ts1 && t.ctl & CTL_LOOPBACK != 0).copied());
            if rx.iter().any(|x| matches!(x, Some(RxOs::Ts(_)))) {
                self.lb_ts1_run = if t.is_some() { self.lb_ts1_run + 1 } else { 0 };
            }
            if self.lb_ts1_run >= 2 {
                self.lb_ts1_run = 0;
                self.lb_from_rec = true;
                self.runs2.iter_mut().for_each(|x| *x = 0);
                self.runs3.iter_mut().for_each(|x| *x = 0);
                return self.enter_loopback(false, None, t);
            }
        }
        match &rx[0] {
            Some(RxOs::Idle) => self.idle_rx += 1,
            Some(RxOs::Ts(_)) | Some(RxOs::Quiet) | Some(RxOs::Eieos) => self.idle_rx = 0,
            _ => {}
        }
        // 8 symbol times of idle data (one block); in flit mode two IDLE flits received and 4 (8 at 1b/1b) sent
        let (need_rx, need_tx) = if flit { (2, if coding(r) == Coding::B1b1b { 8 } else { 4 }) } else { (1, 1) };
        if self.idle_rx >= need_rx && self.idle_sent() >= need_tx {
            self.idle_to_rlock = 0;
            self.goto(St::L0);
            if self.want.is_some_and(|w| w <= self.rate) {
                self.want = None;
            }
            return vec![TxOs::Idle; self.cfg.lanes];
        }
        if self.in_st > 2 * MS {
            self.stats.timeouts += 1;
            if r >= 2 && self.idle_to_rlock < 0xFF {
                self.idle_to_rlock += 1;
            } else {
                self.goto(St::DetectQuiet);
                return self.quiet();
            }
            self.goto(St::RcvrLock);
            self.eieos_first(false);
            return self.rcvr_lock_tx();
        }
        self.rec_idle_tx()
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub fn to_rx(t: &TxOs) -> RxOs {
        match t {
            TxOs::Quiet => RxOs::Quiet,
            TxOs::Ts(m) => RxOs::Ts(*m),
            TxOs::Eieos => RxOs::Eieos,
            TxOs::Eios => RxOs::Eios,
            TxOs::Sds => RxOs::Sds,
            TxOs::CtlSkp | TxOs::Skp => RxOs::Skp,
            TxOs::Idle => RxOs::Idle,
            TxOs::Loop | TxOs::Comp { .. } => RxOs::Data,
        }
    }

    /// Two cores back to back, one slot of latency, until `done` or `max` slots.
    pub fn run_pair(d: &mut Ltssm, u: &mut Ltssm, max: u64, done: &dyn Fn(&Ltssm, &Ltssm) -> bool) -> u64 {
        let n = d.cfg.lanes;
        let mut dtx: Vec<TxOs> = vec![TxOs::Quiet; n];
        let mut utx: Vec<TxOs> = vec![TxOs::Quiet; n];
        for s in 0..max {
            let drx: Vec<Option<RxOs>> = utx.iter().map(|t| Some(to_rx(t))).collect();
            let urx: Vec<Option<RxOs>> = dtx.iter().map(|t| Some(to_rx(t))).collect();
            dtx = d.step(&drx, true);
            utx = u.step(&urx, true);
            if done(d, u) {
                return s;
            }
        }
        max
    }

    pub fn pair(max_rate: RateIx, lanes: usize) -> (Ltssm, Ltssm) {
        let cd = Cfg::new(Role::Dsp, lanes, max_rate);
        let cu = Cfg::new(Role::Usp, lanes, max_rate);
        (Ltssm::new(cd), Ltssm::new(cu))
    }

    #[test]
    fn trains_to_gen1_l0() {
        let (mut d, mut u) = pair(0, 2);
        let n = run_pair(&mut d, &mut u, 20_000, &|d, u| d.is_l0() && u.is_l0());
        assert!(n < 20_000, "no L0: {:?} {:?}", d.state(), u.state());
        assert_eq!((d.rate(), u.rate()), (0, 0));
        assert_eq!(d.lane_no, vec![0, 1]);
        assert_eq!(u.lane_no, vec![0, 1]);
    }

    /// Loopback entered from Recovery (LinkUp = 1) at the OS level: the Lead is directed from L0, both go through Recovery.RcvrLock / RcvrCfg / Idle and the
    /// Follower takes the Lead's Loopback.Entry TS1.
    #[test]
    fn loopback_from_recovery_core() {
        let (mut d, mut u) = pair(0, 2);
        let n = run_pair(&mut d, &mut u, 20_000, &|d, u| d.is_l0() && u.is_l0());
        assert!(n < 20_000);
        d.request_loopback(LbCfg { rate: 0, compliance_receive: false, modified: false, lut: None });
        // (the Follower's echo of the Lead's TS1 only exists on the pins: at the OS level the Lead stays in Loopback.Entry, see trainnode.rs)
        let n = run_pair(&mut d, &mut u, 20_000, &|d, u| d.state() == St::LoopEntry && u.state() == St::LoopActive);
        assert!(n < 20_000, "{:?} {:?}\nD {:?}\nU {:?}", d.state(), u.state(), d.log.iter().rev().take(12).collect::<Vec<_>>(), u.log.iter().rev().take(12).collect::<Vec<_>>());
    }

    #[test]
    fn gen2_speed_change_without_equalization() {
        let (mut d, mut u) = pair(1, 2);
        d.request_speed(1);
        let n = run_pair(&mut d, &mut u, 100_000, &|d, u| d.is_l0() && u.is_l0() && d.rate() == 1 && u.rate() == 1);
        assert!(n < 100_000, "{:?} {:?} {:?}", d.state(), u.state(), d.log);
        assert_eq!((d.stats.fallbacks, d.stats.timeouts), (0, 0));
    }

    #[test]
    fn gen3_equalizes_and_reaches_l0() {
        let (mut d, mut u) = pair(2, 4);
        d.request_speed(2);
        let n = run_pair(&mut d, &mut u, 200_000, &|d, u| d.is_l0() && u.is_l0() && d.rate() == 2 && u.rate() == 2);
        assert!(n < 200_000, "no Gen3 L0: {:?} {:?} {:?}", d.state(), u.state(), d.log.iter().rev().take(8).collect::<Vec<_>>());
        assert!(d.eq_done(2) && u.eq_done(2));
        assert!(d.stats.eq_phases[1..].iter().all(|&p| p >= 1), "{:?}", d.stats.eq_phases);
        assert!(u.stats.eq_phases.iter().all(|&p| p >= 1), "{:?}", u.stats.eq_phases);
        assert!(d.stats.eq_rejects >= 1 && u.stats.eq_rejects >= 1, "the illegal probe must be rejected: {:?} {:?}", d.stats, u.stats);
    }
}

#[cfg(test)]
mod tests2 {
    use super::tests::*;

    #[test]
    fn ladder_to_each_rate() {
        for target in 2..=5u8 {
            let (mut d, mut u) = pair(5, 4);
            d.cfg.precode_req = true;
            u.cfg.precode_req = true;
            d.request_speed(target);
            let n = run_pair(&mut d, &mut u, 2_000_000, &|d, u| d.is_l0() && u.is_l0() && d.rate() == target && u.rate() == target);
            assert!(n < 2_000_000, "target {target}: {:?} {:?} rate {} {} log {:?}", d.state(), u.state(), d.rate(), u.rate(), d.log.iter().rev().take(10).collect::<Vec<_>>());
            for r in 2..=target {
                assert!(d.eq_done(r) && u.eq_done(r), "eq at {r}");
            }
            if std::env::var("T_LOG").is_ok() {
                for l in d.eq_log.iter().chain(u.eq_log.iter()) {
                    eprintln!("{l}");
                }
                eprintln!("{:?}\n{:?}", d.stats, u.stats);
            }
            assert_eq!(d.tx_precode, target >= 4, "tx precode at {target}");
            assert_eq!(u.tx_precode, target >= 4);
        }
    }
}

#[cfg(test)]
mod tests3 {
    use super::tests::*;
    use super::*;

    fn l0_at(r: RateIx) -> impl Fn(&Ltssm, &Ltssm) -> bool {
        move |d, u| d.is_l0() && u.is_l0() && d.rate() == r && u.rate() == r && d.stats.speed_changes > 0 || (r == 0 && d.is_l0() && u.is_l0())
    }

    #[test]
    fn equalization_bypass_to_the_highest_nrz_rate_skips_8_and_16() {
        let (mut d, mut u) = pair(5, 2);
        d.cfg.eq_adv = 1;
        u.cfg.eq_adv = 2; // No Equalization Needed on one side, Bypass on the other: Bypass (4.2.4)
        d.request_speed(4);
        let n = run_pair(&mut d, &mut u, 2_000_000, &l0_at(4));
        assert!(n < 2_000_000, "{:?} {:?}", d.state(), u.state());
        assert!(d.eq_bypass && u.eq_bypass && !d.no_eq);
        assert!(!d.eq_done(2) && !d.eq_done(3) && d.eq_done(4), "equalization only at the highest NRZ rate");
        assert_eq!(d.stats.speed_changes, 1, "one hop from 2.5 GT/s");
    }

    #[test]
    fn no_equalization_needed_goes_straight_to_64() {
        let (mut d, mut u) = pair(5, 2);
        d.cfg.eq_adv = 2;
        u.cfg.eq_adv = 2;
        d.request_speed(5);
        let n = run_pair(&mut d, &mut u, 2_000_000, &l0_at(5));
        assert!(n < 2_000_000, "{:?} {:?}", d.state(), u.state());
        assert!(d.no_eq && u.no_eq);
        assert_eq!(d.stats.eq_phases, [0; 4], "no equalization phase");
        assert_eq!(d.stats.speed_changes, 1);
    }

    #[test]
    fn modified_ts_negotiates_an_alternate_protocol_and_the_bypass_options() {
        let (mut d, mut u) = pair(5, 2);
        for c in [&mut d.cfg, &mut u.cfg] {
            c.eq_adv = 3;
            c.mod_bypass = true;
        }
        let alt = AltCfg { vendor: 0x1234, details: 0x2A5, info2: [1, 2, 3] };
        d.cfg.alt = Some(alt);
        u.cfg.alt = Some(alt);
        d.request_speed(4);
        let n = run_pair(&mut d, &mut u, 2_000_000, &l0_at(4));
        assert!(n < 2_000_000, "{:?} {:?}", d.state(), u.state());
        assert_eq!(d.alt_result, Some((0x1234, 0x2A5)));
        assert_eq!(u.alt_result, Some((0x1234, 0x2A5)));
        assert!(d.eq_bypass, "Modified TS symbol 5 bit 0 negotiates the bypass");
        // an Upstream Port that does not know the protocol answers 01b and no protocol is selected
        let (mut d, mut u) = pair(5, 2);
        for c in [&mut d.cfg, &mut u.cfg] {
            c.eq_adv = 3;
        }
        d.cfg.alt = Some(alt);
        u.cfg.alt = Some(AltCfg { vendor: 0x9999, ..alt });
        let n = run_pair(&mut d, &mut u, 20_000, &|d, u| d.is_l0() && u.is_l0());
        assert!(n < 20_000);
        assert_eq!(d.alt_result, None);
        assert_eq!(u.alt_result, None);
    }

    /// A lane that cannot work at `bad`: the Upstream Port sees nothing and drives nothing there.
    fn run_blind(d: &mut Ltssm, u: &mut Ltssm, bad: RateIx, max: u64, done: &dyn Fn(&Ltssm, &Ltssm) -> bool) -> u64 {
        let n = d.cfg.lanes;
        let mut dtx: Vec<TxOs> = vec![TxOs::Quiet; n];
        let mut utx: Vec<TxOs> = vec![TxOs::Quiet; n];
        for s in 0..max {
            let blind = u.rx_rate() == bad;
            let drx: Vec<Option<RxOs>> = utx.iter().map(|t| Some(to_rx(t))).collect();
            let urx: Vec<Option<RxOs>> = dtx.iter().map(|t| Some(if blind { RxOs::Quiet } else { to_rx(t) })).collect();
            dtx = d.step(&drx, true);
            utx = u.step(&urx, true);
            if u.rate() == bad {
                utx = vec![TxOs::Quiet; n];
            }
            if done(d, u) {
                return s;
            }
        }
        max
    }

    #[test]
    fn a_failing_new_rate_falls_back_to_the_old_rate() {
        // 4.2.7.4.1 / 4.2.7.4.3: RcvrLock times out at the new rate, Recovery.Speed reverts to the rate Recovery was entered at
        let (mut d, mut u) = pair(3, 2);
        d.request_speed(3);
        let n = run_blind(&mut d, &mut u, 2, 400_000, &|d, u| d.stats.fallbacks > 0 && d.is_l0() && u.is_l0() && d.stats.slots > 20_000);
        assert!(n < 400_000, "{:?} {:?} {:?}", d.state(), u.state(), d.log.iter().rev().take(10).collect::<Vec<_>>());
        assert_eq!((d.rate(), u.rate()), (0, 0), "both ends are back at 2.5 GT/s");
        assert!(d.stats.timeouts >= 1 && u.stats.timeouts >= 1);
    }

    #[test]
    fn precoding_is_requested_in_eq_ts2_and_announced_in_ts1() {
        let (mut d, mut u) = pair(4, 2);
        d.cfg.precode_req = true; // the Downstream Port's receiver asks the Upstream Port's transmitter to precode
        d.request_speed(4);
        let n = run_pair(&mut d, &mut u, 2_000_000, &l0_at(4));
        assert!(n < 2_000_000);
        assert!(u.tx_precode && !d.tx_precode, "only the requested direction precodes");
        assert!(d.rx_precode && !u.rx_precode);
    }
}
