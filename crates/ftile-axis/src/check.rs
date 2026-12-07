// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The protocol checker of the F-tile Avalon-ST interface: every rule of `docs/ref/intel_ftile_rules.md` as an executable assertion,
//! evaluated once per `coreclkout_hip` edge on a [`Sample`] of the whole user-facing interface. A violation names its rule ID, the
//! cycle and what was seen; rules flagged `[I]` in the document (the guide leaves a point open) set `Violation::inferred`.
//! `tests/rules_gate.rs` ties [`RULES`], the document's tables and the negative tests together.

use crate::credit::{self, AppCredits};
use crate::{bus_to_hdr, has_data, tlp, Cycle, Mode, Seg, Tlp};
use pcie4_axis::bypass::{self, Arrival, BpTrack, Role as BpRole};
use pcie4_axis::tlprules::{self, Class, CplTracker};
use std::collections::{HashMap, HashSet, VecDeque};

/// (rule ID, who: `A` application, `M` model, `AM` both).
pub const RULES: &[(&str, &str)] = &[
    ("FT-FR-01", "AM"), ("FT-FR-02", "AM"), ("FT-FR-03", "AM"), ("FT-FR-04", "AM"), ("FT-FR-05", "AM"), ("FT-FR-06", "AM"),
    ("FT-FR-07", "AM"), ("FT-FR-08", "AM"), ("FT-FR-09", "AM"), ("FT-FR-10", "A"), ("FT-FR-11", "A"), ("FT-FR-12", "AM"),
    ("FT-RD-01", "A"), ("FT-RD-02", "A"), ("FT-RD-03", "M"), ("FT-RD-04", "M"), ("FT-RD-05", "M"), ("FT-RD-06", "M"),
    ("FT-RX-01", "M"), ("FT-RX-02", "M"), ("FT-RX-03", "M"), ("FT-RX-04", "M"),
    ("FT-CR-01", "M"), ("FT-CR-02", "M"), ("FT-CR-03", "M"), ("FT-CR-04", "M"), ("FT-CR-05", "A"), ("FT-CR-06", "A"), ("FT-CR-07", "A"),
    ("FT-ID-01", "A"), ("FT-ID-02", "A"), ("FT-ID-03", "A"), ("FT-ID-04", "M"), ("FT-ID-05", "M"), ("FT-ID-06", "A"),
    ("FT-TE-01", "A"),
    ("FT-IN-01", "A"), ("FT-IN-02", "A"), ("FT-IN-03", "A"), ("FT-IN-04", "A"),
    ("FT-CF-01", "M"), ("FT-CF-02", "M"), ("FT-ST-01", "M"), ("FT-ST-02", "M"),
    ("FT-FL-01", "A"), ("FT-FL-02", "M"), ("FT-FL-03", "A"), ("FT-FL-04", "M"), ("FT-ER-01", "A"),
    ("FT-VF-01", "A"), ("FT-VF-02", "A"), ("FT-VF-03", "M"), ("FT-VF-04", "M"),
    ("FT-FL-05", "M"), ("FT-FL-06", "A"), ("FT-FL-07", "A"), ("FT-FL-08", "M"), ("FT-FL-09", "A"),
    ("FT-MP-01", "A"), ("FT-MP-02", "M"),
    ("FT-CI-01", "M"), ("FT-CI-02", "M"), ("FT-CI-03", "M"), ("FT-CI-04", "A"), ("FT-CI-05", "A"), ("FT-CI-06", "M"),
    ("FT-TL-01", "AM"), ("FT-TL-02", "AM"), ("FT-TL-03", "AM"), ("FT-TL-04", "AM"), ("FT-TL-05", "AM"), ("FT-TL-06", "AM"),
    ("FT-TL-07", "AM"), ("FT-TL-08", "AM"),
    ("FT-RP-01", "A"), ("FT-RP-02", "A"), ("FT-RP-03", "A"),
    ("FT-HP-01", "A"), ("FT-AE-01", "A"), ("FT-PA-01", "A"), ("FT-PA-02", "M"), ("FT-BP-01", "A"),
    ("FT-BP-02", "M"), ("FT-BP-03", "M"), ("FT-BP-04", "M"), ("FT-BP-05", "M"), ("FT-BP-07", "M"), ("FT-BP-08", "A"), ("FT-BP-09", "A"), ("FT-BP-10", "M"),
];

/// The FT-BP rule of a finding of the Bypass receive judge (`pcie4_axis::bypass::BpTrack`): its number within the family.
fn bp_rule(n: u8) -> &'static str {
    // (finding 6, the digest of a TLP was not stripped, needs Strip ECRC: not an option of the F-tile, the judge runs with it off: that entry is never reached)
    ["FT-BP-02", "FT-BP-03", "FT-BP-04", "FT-BP-05", "FT-BP-07", "FT-BP-07", "FT-BP-10"][usize::from(n - 2)]
}

/// Configuration intercept interface timing of the model (`[I]`: the guide's Fig. 41 gives no numbers): `cii_req_o` is high at least this many cycles,
/// falls only once `cii_halt_i` has been low for `CII_LAT` consecutive cycles, and two requests are separated by `CII_GAP` cycles with it low.
pub const CII_MIN: u32 = 6;
pub const CII_LAT: u32 = 3;
pub const CII_GAP: u32 = 2;

/// The FT-TL rule of a PCIe Base Specification finding (`pcie4_axis::tlprules`).
fn tl_rule(c: Class) -> &'static str {
    match c {
        Class::Be => "FT-TL-01",
        Class::Addr => "FT-TL-02",
        Class::IoCfg => "FT-TL-03",
        Class::Atomic => "FT-TL-04",
        Class::Msg => "FT-TL-05",
        Class::CplFields => "FT-TL-06",
        Class::Split => "FT-TL-07",
        Class::CplVsReq => "FT-TL-08",
    }
}

/// Rules whose statement rests on an `[I]` in the document.
pub const INFERRED: &[&str] = &["FT-FR-09", "FT-FR-10", "FT-RD-03", "FT-RD-06", "FT-CR-04", "FT-CR-07", "FT-ID-04", "FT-ID-06", "FT-CF-01", "FT-ST-01", "FT-FL-04", "FT-VF-02", "FT-VF-03", "FT-FL-08", "FT-CI-02", "FT-CI-04", "FT-CI-06", "FT-RP-02", "FT-RP-03", "FT-HP-01", "FT-AE-01", "FT-BP-01", "FT-BP-04", "FT-BP-08", "FT-BP-09", "FT-BP-10"];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Violation {
    pub rule: &'static str,
    pub cycle: u64,
    pub msg: String,
    /// The rule rests on an open point of the guide (`[I]`).
    pub inferred: bool,
}

impl std::fmt::Display for Violation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} at cycle {}: {}{}", self.rule, self.cycle, self.msg, if self.inferred { " [I: the guide leaves this open]" } else { "" })
    }
}

/// Everything the checker looks at, sampled at one edge.
#[derive(Clone, Debug)]
pub struct Sample {
    pub rx: Cycle,
    pub rx_ready: bool,
    pub tx: Cycle,
    pub tx_ready: bool,
    /// X/Z seen on: `valid`/`sop`/`eop`/`ready` or (with sop) hdr of the TX bus; on rx_ready; on the error bus while valid.
    pub x_tx_ctl: bool,
    pub x_rx_ctl: bool,
    pub x_err: bool,
    pub cdts_limit: u16,
    pub cdts_idx: u8,
    pub rx_buf_limit: u16,
    pub rx_buf_idx: u8,
    pub link_up: bool,
    pub dl_up: bool,
    pub reset_n: bool,
    pub perst_n: bool,
    pub ltssm: u8,
    pub app_int: u8,
    pub tl_add: u8,
    pub tl_ctl: u16,
    pub tl_func: u8,
    pub dl_timer_update: bool,
    pub flr_rcvd_pf: u8,
    pub flr_completed_pf: u8,
    pub err_valid: bool,
    /// `p0_10bits_tag_req_en_o[0]`: the 10-bit tag request field of Device Control 2 is enabled.
    pub tag10_en: bool,
    /// VFs enabled now per PF (VF Enable set, below NumVFs): what the configuration spaces say, as the shell knows it.
    pub vf_enabled: [u16; 8],
    /// `flr_rcvd_vf_o` with `flr_rcvd_pf_num_o` / `flr_rcvd_vf_num_o`, `flr_completed_vf_i` with its numbers.
    pub flr_rcvd_vf: bool,
    pub flr_rcvd_pf_num: u8,
    pub flr_rcvd_vf_num: u16,
    pub flr_completed_vf: bool,
    pub flr_completed_pf_num: u8,
    pub flr_completed_vf_num: u16,
    /// The CII (guide 4.11 Tbl 76): the shell's outputs of the last edge and the application's inputs.
    pub cii_req: bool,
    pub cii_first_be: u8,
    pub cii_func: u8,
    pub cii_vf_active: bool,
    pub cii_vf_num: u16,
    pub cii_wr: bool,
    pub cii_addr: u16,
    pub cii_dout: u32,
    pub cii_halt: bool,
    pub cii_override_en: bool,
    /// Root Port mode: the Secondary Bus Number and the Memory Base / Limit registers of the Root Port's own configuration space (Type 1 header 0x19, 0x20, 0x22).
    pub rp_sec_bus: u8,
    pub rp_mem_base: u16,
    pub rp_mem_limit: u16,
    /// Root Port mode: the causes of `int_status_o` this cycle (bit 0 hot plug event, bit 1 AER root error, bit 2 legacy interrupt of the device); an accepted `hip_reconfig` write
    /// (`rc_write` with `rc_wait` low). FT-HP-01 / FT-AE-01.
    pub irq_src: u8,
    pub rc_write: bool,
    pub rc_wait: bool,
    /// TLP Bypass: the TLPs that arrived from the link since the last edge (as the link partner put them on the wire), `serr_out_o`, `TLPBYPASS_ERR_STATUS` (FT-BP-02 .. 07), and the
    /// `hip_reconfig` write accepted at this edge: (address, data) (FT-BP-08 / 09).
    pub bp_arrivals: Vec<Arrival>,
    pub serr: bool,
    pub bp_status: u32,
    pub rc_wr: Option<(u32, u8)>,
    /// A TX parity bit the application drove (byte parity ports enabled) differs from the parity of its byte: FT-PA-01.
    pub tx_par_bad: bool,
    /// `rx_par_err_o` was asserted on the previous cycle (the IP found a parity error at the input of its RX buffer): FT-PA-02.
    pub rx_par_err: bool,
}

impl Sample {
    pub fn idle(mode: Mode) -> Sample {
        Sample {
            rx: Cycle::idle(mode),
            rx_ready: true,
            tx: Cycle::idle(mode),
            tx_ready: true,
            x_tx_ctl: false,
            x_rx_ctl: false,
            x_err: false,
            cdts_limit: 0,
            cdts_idx: 0,
            rx_buf_limit: 0,
            rx_buf_idx: 0,
            link_up: true,
            dl_up: true,
            reset_n: true,
            perst_n: true,
            ltssm: 0x11,
            app_int: 0,
            tl_add: 0,
            tl_ctl: 0,
            tl_func: 0,
            dl_timer_update: false,
            flr_rcvd_pf: 0,
            flr_completed_pf: 0,
            err_valid: false,
            tag10_en: false,
            vf_enabled: [0; 8],
            flr_rcvd_vf: false,
            flr_rcvd_pf_num: 0,
            flr_rcvd_vf_num: 0,
            flr_completed_vf: false,
            flr_completed_pf_num: 0,
            flr_completed_vf_num: 0,
            cii_req: false,
            cii_first_be: 0,
            cii_func: 0,
            cii_vf_active: false,
            cii_vf_num: 0,
            cii_wr: false,
            cii_addr: 0,
            cii_dout: 0,
            cii_halt: false,
            cii_override_en: false,
            rp_sec_bus: 0,
            rp_mem_base: 0,
            rp_mem_limit: 0,
            irq_src: 0,
            rc_write: false,
            rc_wait: false,
            bp_arrivals: Vec::new(),
            serr: false,
            bp_status: 0,
            rc_wr: None,
            tx_par_bad: false,
            rx_par_err: false,
        }
    }
}

#[derive(Clone, Debug)]
pub struct CheckCfg {
    pub mode: Mode,
    /// The Base Specification revision whose rules apply (default 6.0, the behaviour before the setting existed): a Base rule that did not
    /// exist at it is off (`pcie_rev::HISTORY`); the message codes and TLP types are those of the revision.
    pub spec_rev: pcie_rev::SpecRev,
    /// Enabled physical functions.
    pub funcs: u8,
    pub sriov: bool,
    /// The configuration intercept interface is enabled (its rules are checked).
    pub cii: bool,
    /// FT-CI-04 `[I]`: cycles the application may hold `cii_halt_i` (a configuration request that waits longer is hung).
    pub cii_halt_limit: u64,
    /// Root Port mode (the user's logic is the root port): FT-RP-01..03; the function / VF / interrupt / FLR rules of the endpoint have nothing to check.
    pub rp: bool,
    /// TLP Bypass (guide 3.3): the IP checks no TLP and tracks no tag ("In the TLP bypass mode, there is no restriction on the tag allocation since the F-Tile PCIe Hard IP does not do any
    /// tag management", 4.4.8): the function / tag / Max Payload Size / Root Port ID rules do not apply to what the application sends; the framing, ready and credit rules do.
    /// FT-BP-01 `[I]`: a Configuration request forwarded to the application is completed within `cfg_limit` cycles.
    pub bp: bool,
    pub cfg_limit: u64,
    /// TLP Bypass role (`Some`: the receive filter of Appendix C is checked, FT-BP-02 .. 10; there is no Strip ECRC option in the F-tile guide); FT-BP-08 `[I]`: cycles a write-back of a Configuration write may take.
    pub bp_role: Option<BpRole>,
    pub wb_limit: u64,
    /// Cycles a forwarded TLP may take to reach the application / an error may take to be reported (`pcie4_axis::bypass::FORWARD_WINDOW`, `REPORT_WINDOW`).
    pub bp_windows: (u64, u64),
    /// Which port of a bifurcated IP this is (0..3); ports 1..3 are the x8 / x4 controllers.
    pub port: u8,
    /// Lanes of this port (0 = not checked).
    pub lanes: u8,
    /// TotalVFs of each PF (SR-IOV).
    pub vfs: [u16; 8],
    /// The guide's 100 ms limit for a VF FLR completion, in `coreclkout_hip` cycles (same default as `flr_limit`).
    pub flr_limit_vf: u64,
    /// The shell takes the IP's FLR behaviour for every function (functions in FLR get no RX traffic): multi-function configurations.
    pub flr_discard: bool,
    /// BARs enabled (bit i = BAR i); bit 6 = I/O BAR, bit 7 = expansion ROM.
    pub bars: u8,
    /// The RX flow control interface is in use (`rx_buffer_limit_i`).
    pub rx_fc: bool,
    /// Infinite Completion credits are advertised (EP default).
    pub infinite_cpl: bool,
    /// Non-posted header credits of the Completion buffer (Tbl 59: port 0 1144, port 1 572, ports 2/3 286).
    pub cpl_hdr_depth: u32,
    /// `coreclkout_hip` cycles of the 100 ms FLR limit.
    pub flr_limit: u64,
    /// FT-FL-04 [I]: cycles after the completion pulse within which `flr_rcvd_pf_o` must have fallen.
    pub flr_drop_limit: u64,
    /// The TDM must visit every counter within this many cycles (the guide does not give it: `[I]`).
    pub tdm_period: u64,
    /// Cycles within which `dl_timer_update_o` must follow a change of speed/width/MPS (`[I]`).
    pub dl_timer_window: u64,
    /// Credits (header, data) the IP's TX FIFO lets the application overdraw before `tx_st_ready_o` stops it (the guide gives no size: `[I]`).
    pub credit_slack: [u32; 2],
    /// Stop reporting after this many violations.
    pub max_violations: usize,
    /// Read Completion Boundary (bytes) of the completer, 64 or 128: FT-TL-07 flags a Split Completion that ends off it (64 is the
    /// smallest legal RCB and never reports a conforming completer).
    pub rcb: u32,
    /// FT-HP-01 / FT-AE-01 `[I]`: `coreclkout_hip` cycles `int_status_o` may stay high for a hot plug / AER cause before the application writes the register that clears it.
    pub irq_limit: u64,
}

impl CheckCfg {
    pub fn new(mode: Mode) -> Self {
        CheckCfg {
            mode,
            spec_rev: pcie_rev::SpecRev::V6_0,
            funcs: 1,
            sriov: false,
            cii: false,
            cii_halt_limit: 100_000,
            rp: false,
            bp: false,
            cfg_limit: 20_000,
            bp_role: None,
            wb_limit: 5000,
            bp_windows: (bypass::FORWARD_WINDOW, bypass::REPORT_WINDOW),
            port: 0,
            lanes: 0,
            vfs: [0; 8],
            flr_limit_vf: 25_000_000,
            flr_discard: false,
            bars: 0x01,
            rx_fc: false,
            infinite_cpl: true,
            cpl_hdr_depth: 1144,
            flr_limit: 25_000_000,
            flr_drop_limit: 1024,
            tdm_period: 64,
            dl_timer_window: 64,
            credit_slack: [0, 0],
            max_violations: 100,
            rcb: 64,
            irq_limit: 5000,
        }
    }
}

/// One direction's framing state.
#[derive(Default)]
struct Dir {
    open: Option<Tlp>,
    /// `data` DWs the open TLP has received; `slots` = segment slots used.
    slots: usize,
}

pub struct Checker {
    cfg: CheckCfg,
    cycle: u64,
    /// TLP Bypass: Configuration requests forwarded to the application and not completed yet: (requester ID, tag, cycle) (FT-BP-01).
    cfg_pend: Vec<(u16, u8, u64)>,
    /// TLP Bypass Upstream: the Lite-space bytes (address, masked value, cycle) a forwarded Configuration write obliges the application to write back (FT-BP-08), and the Configuration
    /// writes to the Power Management Control register not yet completed (requester ID, tag: FT-BP-09).
    wb_pend: Vec<(u32, u8, u64)>,
    pm_pend: Vec<(u16, u8)>,
    bp_track: Option<BpTrack>,
    out: Vec<Violation>,
    rx: Dir,
    tx: Dir,
    rx_ready_hist: VecDeque<bool>,
    tx_ready_hist: VecDeque<bool>,
    app: AppCredits,
    /// Completed TX TLPs this edge (taken by the shell).
    pub tx_done: Vec<Tlp>,
    /// Completed RX TLPs this edge.
    pub rx_done: Vec<Tlp>,
    last_limit: [Option<u32>; 6],
    seen_cdts: [u64; 6],
    first_limit_seen: [bool; 6],
    /// First limit seen per counter (a limit of half the counter range or more is an effectively infinite grant: not overdraw-checked).
    first_val: [Option<u32>; 6],
    rxbuf_last: [Option<u32>; 3],
    rxbuf_first: [bool; 3],
    outstanding: HashMap<u16, (u32, u8)>,
    tag10_en: bool,
    /// Requests the application sent -> completions delivered on RX (key: 10-bit tag; the IP rewrites the Requester ID).
    trk_tx: CplTracker,
    /// Requests delivered on RX -> completions the application sends (key: Requester ID and tag).
    trk_rx: CplTracker,
    np_hdr_out: u32,
    tl: HashMap<(u8, u8), u16>,
    prev_add: Option<(u8, u8)>,
    cfg_obs: (u8, u8, u8),
    dl_wait: Option<u64>,
    last_pulse: Option<u64>,
    int_prev: u8,
    int_since: [u64; 8],
    flr_wait: [Option<u64>; 8],
    flr_prev: u8,
    flr_done_prev: u8,
    flr_drop_wait: [Option<u64>; 8],
    reported: HashSet<(&'static str, u64)>,
    link_up_since: Option<u64>,
    /// VFs enabled per PF as of this edge.
    vf_en: [u16; 8],
    /// The function (PF, vf_active, VF number) that sent each outstanding non-posted request, by tag.
    owner: HashMap<u16, (u8, bool, u16)>,
    /// VFs whose FLR notification was seen and not yet completed: (PF, VF) -> cycle of the notification.
    vf_pending: HashMap<(u8, u16), u64>,
    vf_rcvd_prev: bool,
    /// FT-FL-09: `flr_completed_vf_i` on the previous edge and the cycle of its last rising edge.
    vf_done_prev: bool,
    vf_done_last: Option<u64>,
    /// The cycle each PF's FLR notification rose (FT-FL-08), None when not in FLR.
    pf_flr_since: [Option<u64>; 8],
    cii_was_req: bool,
    cii_fields: (u8, u8, bool, u16, bool, u16, u32),
    cii_age: u32,
    cii_halt_low: u32,
    cii_idle: u32,
    cii_seen: bool,
    cii_halt_run: u64,
    rp_sec: u8,
    rp_mem: (u16, u16),
    irq_hp_cnt: u64,
    irq_aer_cnt: u64,
}

fn bit(v: u32, i: u32) -> bool {
    v >> i & 1 != 0
}

/// The function the ID field of a TX header names (`tx_st_hdr_i[95:80]`, guide Tbl 56): PF number, `vf_active`, VF number.
pub fn fn_of_id(id: u32) -> (u8, bool, u16) {
    ((id & 7) as u8, bit(id, 3), (id >> 4 & 0xfff) as u16)
}

/// FT-FL-09: the minimum separation between two consecutive `flr_completed_vf_i` pulses, in clocks (Tbl 5-24).
pub const VF_DONE_GAP: u64 = 4;
/// `coreclkout_hip` cycles after a VF FLR notification during which a TLP already queued in the IP may still reach the application
/// (FT-FL-08 `[I]`: the guide does not say how fast the IP stops delivering).
pub const FLR_DISCARD_GRACE: u64 = 64;

/// (Fmt, Type) pairs the application may send or the IP delivers (header types of the guide, Tbl 53 and the PCIe base specification).
fn supported(dw0: u32) -> bool {
    let (f, t) = (tlp::fmt(dw0), tlp::typ(dw0));
    match t {
        0b00000 | 0b00001 => f <= 3,
        0b00010 | 0b00100 | 0b00101 => f == 0 || f == 2,
        0b01010 | 0b01011 => f == 0 || f == 2,
        0b01100..=0b01110 => f == 2 || f == 3,
        t if t >> 3 == 0b10 => f == 1 || f == 3,
        _ => false,
    }
}

impl Checker {
    pub fn new(cfg: CheckCfg) -> Self {
        let rcb = cfg.rcb;
        let bp_track = cfg.bp_role.map(|r| BpTrack::new(r, false).windows(cfg.bp_windows.0, cfg.bp_windows.1));
        Checker {
            cfg,
            cycle: 0,
            cfg_pend: Vec::new(),
            wb_pend: Vec::new(),
            pm_pend: Vec::new(),
            bp_track,
            out: Vec::new(),
            rx: Dir::default(),
            tx: Dir::default(),
            rx_ready_hist: VecDeque::new(),
            tx_ready_hist: VecDeque::new(),
            app: AppCredits::default(),
            tx_done: Vec::new(),
            rx_done: Vec::new(),
            last_limit: [None; 6],
            seen_cdts: [0; 6],
            first_limit_seen: [false; 6],
            first_val: [None; 6],
            rxbuf_last: [None; 3],
            rxbuf_first: [false; 3],
            outstanding: HashMap::new(),
            tag10_en: false,
            trk_tx: CplTracker::new(rcb, false),
            trk_rx: CplTracker::new(rcb, true),
            np_hdr_out: 0,
            tl: HashMap::new(),
            prev_add: None,
            cfg_obs: (0, 0, 0),
            dl_wait: None,
            last_pulse: None,
            int_prev: 0,
            int_since: [0; 8],
            flr_wait: [None; 8],
            flr_prev: 0,
            flr_done_prev: 0,
            flr_drop_wait: [None; 8],
            reported: HashSet::new(),
            link_up_since: None,
            vf_en: [0; 8],
            owner: HashMap::new(),
            vf_pending: HashMap::new(),
            vf_rcvd_prev: false,
            vf_done_prev: false,
            vf_done_last: None,
            pf_flr_since: [None; 8],
            cii_was_req: false,
            cii_fields: (0, 0, false, 0, false, 0, 0),
            cii_age: 0,
            cii_halt_low: 0,
            cii_idle: 0,
            cii_seen: false,
            cii_halt_run: 0,
            rp_sec: 0,
            rp_mem: (0, 0),
            irq_hp_cnt: 0,
            irq_aer_cnt: 0,
        }
    }

    pub fn violations(&self) -> &[Violation] {
        &self.out
    }

    pub fn take(&mut self) -> Vec<Violation> {
        std::mem::take(&mut self.out)
    }

    fn v(&mut self, rule: &'static str, msg: String) {
        if self.cfg.spec_rev != pcie_rev::SpecRev::V6_0 && !pcie_rev::applies(rule, self.cfg.spec_rev) {
            return;
        }
        if self.out.len() >= self.cfg.max_violations || !self.reported.insert((rule, self.cycle)) {
            return;
        }
        self.out.push(Violation { rule, cycle: self.cycle, msg, inferred: INFERRED.contains(&rule) });
    }

    /// Latest `tl_cfg` value (function, address).
    fn tlv(&self, f: u8, a: u8) -> Option<u16> {
        self.tl.get(&(f, a)).copied()
    }

    fn mps(&self) -> Option<usize> {
        self.tlv(0, 0).map(|c| 128usize << (c & 7).min(5))
    }

    fn mrrs(&self) -> Option<usize> {
        self.tlv(0, 0).map(|c| 128usize << ((c >> 3) & 7).min(5))
    }

    /// One edge.
    pub fn edge(&mut self, s: &Sample) {
        self.cycle += 1;
        self.tag10_en = s.tag10_en;
        self.vf_en = s.vf_enabled;
        self.rp_sec = s.rp_sec_bus;
        self.rp_mem = (s.rp_mem_base, s.rp_mem_limit);
        self.tx_done.clear();
        self.rx_done.clear();
        // ready history (index 0 = this cycle after the push)
        self.rx_ready_hist.push_front(s.rx_ready);
        self.rx_ready_hist.truncate(40);
        self.tx_ready_hist.push_front(s.tx_ready);
        self.tx_ready_hist.truncate(8);
        let tx_ready_cycle = self.tx_ready_hist.get(3).copied().unwrap_or(false);
        // FT-FR-12: unknowns on control
        if s.x_tx_ctl || s.x_rx_ctl {
            self.v("FT-FR-12", "X/Z on a valid/sop/eop/ready or header bit while qualified".into());
        }
        if let Some(t) = self.bp_track.as_mut() {
            t.arrive(&s.bp_arrivals);
        }
        self.direction(s, false, tx_ready_cycle);
        self.direction(s, true, tx_ready_cycle);
        self.bp_edge(s);
        self.status(s);
        self.credits(s);
        if !self.cfg.bp {
            self.cfgout(s); // (the configuration output tl_cfg_* is "not valid" in TLP Bypass mode: 4.10)
        }
        self.irq_flr_err(s);
        self.cii(s);
        // FT-PA-01: the TX parity the application supplies is the parity of its bytes (guide 4.4.5 Tbl 56: the IP uses the provided bits)
        if s.tx_par_bad {
            self.v("FT-PA-01", "tx_st_{data,hdr,tlp_prfx}_par_i differs from the parity of the bytes it covers".to_string());
        }
        // FT-PA-02: rx_par_err_o is a single-cycle pulse that says the IP's RX buffer input saw a parity error: the Hard IP must be reset (guide 4.4.5 Tbl 56)
        if s.rx_par_err {
            self.v("FT-PA-02", "rx_par_err_o asserted: a parity error at the input of the RX buffer (the Hard IP must be reset)".to_string());
        }
        // FT-BP-01 `[I]` (cfg_limit): a Configuration request forwarded to the application is completed
        if self.cfg.bp {
            let (now, lim) = (self.cycle, self.cfg.cfg_limit);
            let late: Vec<(u16, u8, u64)> = self.cfg_pend.iter().copied().filter(|q| now - q.2 > lim).collect();
            self.cfg_pend.retain(|q| now - q.2 <= lim);
            for q in late {
                self.v("FT-BP-01", format!("the Configuration request with requester ID {:#06x} tag {} forwarded to the application at cycle {} has no Completion after {lim} cycles", q.0, q.1, q.2));
            }
        }
        self.rp_irq(s);
    }

    /// FT-HP-01 / FT-AE-01: a hot plug event or an AER root error that raises `int_status_o` is serviced: the application writes (clears) the Slot Status / Root Error Status
    /// register through the Hard IP reconfiguration interface within `irq_limit` cycles (any accepted write restarts the count `[I]`).
    fn rp_irq(&mut self, s: &Sample) {
        if !self.cfg.rp {
            return;
        }
        let wrote = s.rc_write && !s.rc_wait;
        for (k, rule) in [(0u8, "FT-HP-01"), (1, "FT-AE-01")] {
            let cnt = if k == 0 { &mut self.irq_hp_cnt } else { &mut self.irq_aer_cnt };
            if s.irq_src >> k & 1 == 0 || wrote {
                *cnt = 0;
                continue;
            }
            *cnt += 1;
            if *cnt == self.cfg.irq_limit {
                let what = if k == 0 { "a hot plug event" } else { "an AER root error" };
                self.v(rule, format!("int_status_o high for {} cycles because of {what} and the application has not written its status register", self.cfg.irq_limit));
            }
        }
    }

    /// End of run: a TLP still open on either interface was lost (FT-RD-04 for RX; an unfinished TX TLP is FT-FR-07).
    pub fn finish(&mut self) {
        if let Some(t) = self.rx.open.take() {
            self.v("FT-RD-04", format!("RX TLP {:08x?} never ended: lost or truncated", t.hdr));
        }
        if let Some(t) = self.tx.open.take() {
            self.v("FT-FR-07", format!("TX TLP {:08x?} never ended", t.hdr));
        }
    }

    fn direction(&mut self, s: &Sample, rx: bool, tx_ready_cycle: bool) {
        let cyc = if rx { &s.rx } else { &s.tx };
        let pfx = if rx { "rx" } else { "tx" };
        let n = cyc.0.len();
        // the IP pauses inside a TLP only as a consequence of backpressure within the last 28 cycles (readyAllowance 27)
        let rx_all_ready = rx && self.rx_ready_hist.len() >= 28 && self.rx_ready_hist.iter().take(28).all(|&r| r);
        let mut state = std::mem::take(if rx { &mut self.rx } else { &mut self.tx });
        // RX: valid is allowed unless ready has been low for the last 28 cycles (readyAllowance 27); TX: valid only in ready cycles
        let rx_stalled = rx && self.rx_ready_hist.iter().take(28).count() >= 28 && !self.rx_ready_hist.iter().take(28).any(|&r| r);
        for (k, sg) in cyc.0.iter().enumerate() {
            // FT-FR-01: sop / eop are meaningful only with valid. The RX interface is driven by the model, which must keep them low without
            // valid; on TX they are the application's, a cycle without valid ignores them (verilog-pcie's pcie_ptile_if_tx keeps sop / eop
            // of the last TLP high while idle and runs on the hardware, docs/ref/oss-verilog-pcie-ptile.md), so they are not a violation.
            if rx && !sg.valid && (sg.sop || sg.eop) {
                self.v("FT-FR-01", format!("{pfx}_st_{}[{k}] asserted without valid[{k}]", if sg.sop { "sop" } else { "eop" }));
            }
            if !rx && sg.valid && !tx_ready_cycle {
                self.v("FT-RD-01", format!("tx_st_valid_i[{k}] in a cycle that is not a ready cycle (tx_st_ready_o three cycles ago was low)"));
            }
            if rx && sg.valid && rx_stalled {
                self.v("FT-RD-03", "rx_st_valid_o high although rx_st_ready_i was low for the last 28 cycles (readyAllowance 27)".into());
            }
            if !sg.valid {
                if state.open.is_some() {
                    // a gap inside a TLP: legal only under backpressure
                    if !rx && tx_ready_cycle && !s.x_tx_ctl {
                        self.v("FT-RD-02", format!("tx_st_valid_i[{k}] low inside a TLP in a ready cycle"));
                    } else if rx && rx_all_ready {
                        self.v("FT-FR-05", format!("rx_st_valid_o[{k}] low inside a TLP while rx_st_ready_i is high"));
                    }
                }
                if !rx && sg.err {
                    self.v("FT-TE-01", format!("tx_st_err_i[{k}] without valid"));
                }
                continue;
            }
            if sg.sop {
                if state.open.is_some() {
                    // a TLP starts while another has not ended: in the upper segment that is the FT-FR-04 case
                    if k == 1 && n == 2 {
                        self.v("FT-FR-04", format!("{pfx}: sop[1] while the TLP in progress does not end in segment 0"));
                    } else {
                        self.v("FT-FR-02", format!("{pfx}: sop[{k}] while a TLP is still open (no eop)"));
                    }
                    state.open = None;
                }
                let hdr = bus_to_hdr(&sg.hdr);
                let dw0 = hdr[0];
                // (TL Bypass: what the IP forwards is FT-BP-02 / 03's business: an undefined Fmt / Type that reaches the application is the filter's fault, named there)
                if !supported(dw0) && !(rx && self.cfg.bp_role.is_some()) {
                    self.v("FT-FR-10", format!("{pfx} header DW0 {dw0:#010x}: Fmt/Type not carried on this interface (header {hdr:08x?})"));
                }
                if !rx && dw0 >> 31 != 0 {
                    self.v("FT-FR-11", format!("{pfx}: tx_st_hdr_i[127] is set (header DW0 {dw0:#010x}): the guide requires 0"));
                }
                if sg.prfx != 0 && sg.prfx >> 29 != 0b100 {
                    self.v("FT-FR-08", format!("{pfx}_st_tlp_prfx {:#010x}: nonzero without Fmt 100", sg.prfx));
                }
                let t = Tlp { prfx: sg.prfx, hdr, bar: sg.bar, func: sg.func, vf_active: sg.vf_active, vf_num: sg.vf_num, err: if rx { sg.abort } else { sg.err }, ..Default::default() };
                if rx {
                    self.rx_sop(&t);
                } else {
                    self.tx_sop(&t, sg);
                }
                state.open = Some(t);
                state.slots = 0;
            } else if state.open.is_none() {
                self.v("FT-FR-03", format!("{pfx}: valid[{k}] data with no TLP open (no sop)"));
                continue;
            }
            let t = state.open.as_mut().expect("open TLP");
            state.slots += 1;
            // TLP Bypass without Strip ECRC: the digest of a TLP with TD stays on the RX interface as one more data DW ("the PCIe Hard IP ... will not remove it if the received TLP has the ECRC")
            // (the framing accepts a TLP with TD with one DW more or less; whether the digest is there is FT-BP-07's business)
            let td_rx = rx && self.cfg.bp_role.is_some() && tlp::td(t.hdr[0]);
            let dg = td_rx;
            let hd = has_data(t.hdr[0]) || dg;
            let base = if has_data(t.hdr[0]) { usize::from(tlp::length_dw(t.hdr[0])) } else { 0 };
            let want = base + usize::from(td_rx);
            let want_min = base;
            if hd {
                // RX: `empty` says how many DWs of the last data cycle are valid; TX has no `empty` (Tbl 56): the Length field does
                let rem = want.saturating_sub(t.data.len());
                let rem_min = want_min.saturating_sub(t.data.len());
                if !rx && rem == 0 && !sg.sop {
                    self.v("FT-FR-07", format!("{pfx}: a data cycle beyond the Length field ({want} DW)"));
                }
                let dws = self.cfg.mode.seg_dws();
                let take = if rx && sg.eop { dws - usize::from(sg.empty & 7).min(dws) } else { rem.min(dws).max(if rx { dws } else { 0 }) };
                if rx && sg.eop && (1..=dws).contains(&rem) && !(rem_min..=rem).contains(&take) {
                    self.v("FT-FR-06", format!("{pfx}: empty {} leaves {take} valid DW(s) in the last data cycle, the Length field leaves {rem}", sg.empty));
                }
                t.data.extend_from_slice(&sg.data[..take.min(dws)]);
            } else if sg.sop && !sg.eop {
                self.v("FT-FR-09", format!("{pfx}: a TLP without payload ({:#010x}) must end in its sop segment", t.hdr[0]));
            }
            if sg.eop {
                let t = state.open.take().expect("open TLP");
                let base = if has_data(t.hdr[0]) { usize::from(tlp::length_dw(t.hdr[0])) } else { 0 };
                let want = base + usize::from(td_rx);
                let want_min = base;
                if !(want_min..=want).contains(&t.data.len()) {
                    self.v("FT-FR-07", format!("{pfx}: TLP {:08x?} has {} data DW(s), its Length field says {want}", t.hdr, t.data.len()));
                }
                if rx {
                    self.rx_done.push(t.clone());
                    self.bp_rx(&t);
                    self.rx_eop(&t);
                } else {
                    self.tx_eop(&t, sg);
                    self.tx_done.push(t);
                }
            }
            if !rx && sg.err && !(sg.eop && sg.valid) {
                self.v("FT-TE-01", format!("tx_st_err_i[{k}] without eop"));
            }
        }
        *(if rx { &mut self.rx } else { &mut self.tx }) = state;
    }

    /// FT-BP-02 .. 07: the Bypass receive filter against Appendix D, for a TLP that just completed on the RX interface (before the TLP rules look at it).
    fn bp_rx(&mut self, t: &Tlp) {
        let Some(tr) = self.bp_track.as_mut() else { return };
        for (n, msg) in tr.rx_tlp(&t.hdr, &t.data, Some(t.err)) {
            self.v(bp_rule(n), msg);
        }
    }

    /// The end of an edge in TLP Bypass: `serr_out_o`, the status register, the write-back flow (FT-BP-04, 05, 08, 09).
    fn bp_edge(&mut self, s: &Sample) {
        if let Some(tr) = self.bp_track.as_mut() {
            for (n, msg) in tr.tick(s.serr, s.bp_status) {
                self.v(bp_rule(n), msg);
            }
        }
        if self.cfg.bp_role != Some(BpRole::Up) {
            return;
        }
        if let Some((a, d)) = s.rc_wr {
            let a = a & 0xffff;
            // the application's write-back byte: it settles the oldest obligation for that byte whose value it carries
            let m = bypass::lite::WRITE_BACK.iter().find(|&&(b, n, _)| (b..b + n).contains(&a)).map_or(0, |&(b, _, _)| bypass::lite::mask_byte(b, a - b));
            if let Some(i) = self.wb_pend.iter().position(|q| q.0 == a && q.1 == d & m) {
                self.wb_pend.remove(i);
            }
            if a == bypass::lite::PM_CAP + 4 && d & 3 != 0 && !self.pm_pend.is_empty() {
                self.v("FT-BP-09", format!("the Power State of the Power Management Control register was written back as D{} through the User Avalon-MM interface while the Completion of the Configuration write to it ({:?}) had not been sent: \"The application needs to prevent link programming side effects such as writing into low-power states before sending the Completion\"", d & 3, self.pm_pend));
            }
        }
        let (now, lim) = (self.cycle, self.cfg.wb_limit);
        let late: Vec<(u32, u8, u64)> = self.wb_pend.iter().copied().filter(|q| now - q.2 > lim).collect();
        self.wb_pend.retain(|q| now - q.2 <= lim);
        for q in late {
            self.v("FT-BP-08", format!("the byte {:#06x} of the Lite configuration space was written by a forwarded Configuration request at cycle {} and not written back through the User Avalon-MM interface (value {:#04x}) within {lim} cycles", q.0, q.2, q.1));
        }
    }

    /// FT-BP-08 / 09: a Configuration write forwarded to the application that targets a register of the Lite space obliges it to write the bytes back (Tbl 45 of the R-tile guide; the F-tile's
    /// Lite space is the same set of registers `[I]`).
    fn cfg_write_back(&mut self, t: &Tlp) {
        if self.cfg.bp_role != Some(BpRole::Up) || tlp::typ(t.hdr[0]) != 0b00100 || !has_data(t.hdr[0]) {
            return;
        }
        let off = ((t.hdr[2] >> 8 & 0xf) << 8) | ((t.hdr[2] >> 2 & 0x3f) << 2);
        let be = (t.hdr[1] & 0xf) as u8;
        let wb = bypass::lite::write_back_bytes(off, be, t.data.first().copied().unwrap_or(0));
        if wb.iter().any(|&(a, _)| a == bypass::lite::PM_CAP + 4) {
            self.pm_pend.push(((t.hdr[1] >> 16) as u16, (t.hdr[1] >> 8 & 0xff) as u8));
        }
        let now = self.cycle;
        self.wb_pend.extend(wb.into_iter().map(|(a, v)| (a, v, now)));
    }

    fn rx_sop(&mut self, t: &Tlp) {
        let dw0 = t.hdr[0];
        let (f, ty) = (tlp::fmt(dw0), tlp::typ(dw0));
        if ty == 0b00100 && !self.cfg.bp {
            self.v("FT-RX-03", format!("a configuration request {:08x?} was delivered on the RX interface", t.hdr));
        }
        // (TLP Bypass: the IP decodes no BAR, `bar_range` is meaningless for what it forwards: Appendix D forwards every address mismatch)
        if !self.cfg.bp && (ty == 0b00000 || ty == 0b00001 || ty == 0b00010 || (0b01100..=0b01110).contains(&ty)) {
            let io = ty == 0b00010;
            let ok = if io { t.bar == 6 } else { t.bar < 6 || t.bar == 7 };
            let enabled = self.cfg.bars >> t.bar & 1 != 0;
            if !ok || !enabled {
                self.v("FT-RX-01", format!("bar_range {} for {} request {:08x?} (BARs enabled {:#04x})", t.bar, if io { "an I/O" } else { "a memory" }, t.hdr, self.cfg.bars));
            }
        }
        if ty >> 3 != 0b10 && (t.func >= self.cfg.funcs || (t.vf_active && !self.cfg.sriov)) {
            self.v("FT-RX-02", format!("function {} vf_active {} is not an enabled function", t.func, t.vf_active));
        } else if ty >> 3 != 0b10 && t.vf_active && t.vf_num >= self.vf_en[usize::from(t.func)] {
            self.v("FT-VF-03", format!("rx_st_vf_num_o = {} of PF {} but {} VF(s) are enabled", t.vf_num, t.func, self.vf_en[usize::from(t.func)]));
        }
        if self.cfg.flr_discard && ty >> 3 != 0b10 {
            let since = if t.vf_active { self.vf_pending.get(&(t.func, t.vf_num)).copied() } else { self.pf_flr_since[usize::from(t.func & 7)] };
            if let Some(c) = since
                && self.cycle - c > FLR_DISCARD_GRACE
            {
                self.v("FT-FL-08", format!("a TLP {:08x?} for function {} (vf_active {} vf {}) was delivered {} cycles after its FLR was signalled and before the application completed it", t.hdr, t.func, t.vf_active, t.vf_num, self.cycle - c));
            }
        }
        let _ = f;
    }

    fn rx_eop(&mut self, t: &Tlp) {
        self.tl_checks(t, true);
        if self.cfg.bp {
            // TLP Bypass: every TLP reaches the application, Configuration requests included: it must complete them (3.3.4.1: "Application logic has the responsibility to respond with a
            // Completion TLP with a Completion code of Successful Completion (SC), Unsupported Request (UR), Configuration Request Retry Status (CRS), or Completer Abort (CA)")
            if matches!(tlp::typ(t.hdr[0]), 0b00100 | 0b00101) && t.hdr.len() >= 3 && self.cfg.bp_role != Some(BpRole::Dn) {
                self.cfg_pend.push(((t.hdr[1] >> 16) as u16, (t.hdr[1] >> 8 & 0xff) as u8, self.cycle));
                self.cfg_write_back(t);
            }
            return;
        }
        if let Some(m) = self.mps()
            && t.data.len() * 4 > m
            && has_data(t.hdr[0])
        {
            self.v("FT-RX-04", format!("RX payload {} bytes exceeds Max Payload Size {m}", t.data.len() * 4));
        }
        // completions: match an outstanding tag (the application owns the table; the IP delivers unexpected ones too, so [I])
        if tlp::typ(t.hdr[0]) == 0b01010 && t.hdr.len() >= 3 {
            let tag = (t.hdr[2] >> 8 & 0xff) as u16;
            let dw0 = t.hdr[0];
            let key = if bit(dw0, 23) || bit(dw0, 19) { u16::from(bit(dw0, 23)) << 9 | u16::from(bit(dw0, 19)) << 8 | tag } else { tag };
            if !self.outstanding.contains_key(&key) && self.outstanding.keys().any(|&o| o & 0xff == tag) {
                self.v("FT-ID-05", format!("a completion with tag {key:#x}: the request in flight has the same low 8 bits but other T9/T8 bits"));
                return;
            }
            match self.outstanding.get(&key).copied() {
                None => self.v("FT-ID-04", format!("a completion for tag {tag:#x} that no request of the application is waiting for")),
                Some((_, _)) => {
                    // FT-VF-04: the sideband of a completion names the function that sent the request
                    if let Some(o) = self.owner.get(&key).copied() {
                        let want = (o.0, o.1, if o.1 { o.2 } else { 0 });
                        let got = (t.func, t.vf_active, if t.vf_active { t.vf_num } else { 0 });
                        if got != want {
                            self.v("FT-VF-04", format!("a completion for tag {key:#x} carries function {got:?}, the request was sent by {want:?}"));
                        }
                    }
                    let bc = match (t.hdr[1] & 0xfff) as usize { 0 => 4096, n => n };
                    let lower = (t.hdr[2] & 3) as usize;
                    if t.data.len() * 4 >= bc + lower || !has_data(t.hdr[0]) {
                        let (need, _) = self.outstanding.remove(&key).unwrap_or((0, 0));
                        self.owner.remove(&key);
                        self.np_hdr_out = self.np_hdr_out.saturating_sub(need);
                    }
                }
            }
        }
    }

    /// The PCIe Base Specification TLP rules (FT-TL-01..08) on a completed TLP: requests are checked on their own and recorded
    /// for the completions that answer them; completions are checked against the request and as a Split Completion chain.
    fn tl_checks(&mut self, t: &Tlp, rx: bool) {
        let dw0 = t.hdr[0];
        let mut found = tlprules::check_request_at(&t.hdr, self.cfg.spec_rev);
        if matches!(tlp::typ(dw0), 0b01010 | 0b01011) {
            found.extend(if rx { self.trk_tx.on_completion(&t.hdr) } else { self.trk_rx.on_completion(&t.hdr) });
        } else if rx {
            self.trk_rx.on_request(&t.hdr);
        } else {
            self.trk_tx.on_request(&t.hdr);
        }
        for f in found {
            self.v(tl_rule(f.class), format!("{} TLP {:08x?}: {}", if rx { "RX" } else { "TX" }, t.hdr, f.msg));
        }
    }

    fn tx_sop(&mut self, t: &Tlp, sg: &Seg) {
        // FT-ID-01: function numbers in the ID field of the header bus
        let id = sg.hdr[2] >> 16;
        if self.cfg.bp {
            return; // TLP Bypass: the application supplies the whole header, no function / VF / Root Port ID rule
        }
        if self.cfg.rp && id != 0 {
            self.v("FT-RP-01", format!("tx_st_hdr_i[95:80] = {id:#06x}: in Root Port mode the requester / completer ID field is 0 (the IP supplies the Root Port's ID)"));
        }
        let (func, vfa, vfn) = fn_of_id(id);
        if func >= self.cfg.funcs || (vfa && !self.cfg.sriov) {
            self.v("FT-ID-01", format!("tx_st_hdr_i[95:80] = {id:#06x}: function {func} vf_active {vfa} (enabled functions {}, SR-IOV {})", self.cfg.funcs, self.cfg.sriov));
        } else if vfa {
            let (total, enabled) = (self.cfg.vfs[usize::from(func)], self.vf_en[usize::from(func)]);
            if vfn >= total {
                self.v("FT-VF-01", format!("tx_st_hdr_i[95:80] = {id:#06x}: VF {vfn} of PF {func}, which has {total} VF(s)"));
            } else if vfn >= enabled {
                self.v("FT-VF-02", format!("tx_st_hdr_i[95:80] = {id:#06x}: VF {vfn} of PF {func} is not enabled ({enabled} enabled of {total})"));
            }
        }
        let _ = t;
    }

    fn tx_eop(&mut self, t: &Tlp, sg: &Seg) {
        let dw0 = t.hdr[0];
        let ty = tlp::typ(dw0);
        let len = usize::from(tlp::length_dw(dw0));
        self.tl_checks(t, false);
        if !self.cfg.bp && has_data(dw0) && let Some(m) = self.mps() && len * 4 > m {
            self.v("FT-ID-03", format!("TX payload {} bytes exceeds Max Payload Size {m}", len * 4));
        }
        if !self.cfg.bp && (ty == 0b00000 || ty == 0b00001) && !has_data(dw0) && let Some(m) = self.mrrs() && len * 4 > m {
            self.v("FT-ID-03", format!("read request of {} bytes exceeds Max Read Request Size {m}", len * 4));
        }
        // credits
        if let Some((c, _, _)) = credit::cost(dw0, t.data.len()) {
            self.app.consume(dw0, t.data.len());
            for k in [c, credit::PD + c] {
                if let Some(av) = self.app.avail(k)
                    && av >= credit::modulus(k) / 2
                    && credit::modulus(k) - av > self.cfg.credit_slack[usize::from(k >= credit::PD)]
                    && !self.infinite(k)
                {
                    self.v("FT-CR-05", format!("a TLP {:08x?} was accepted with counter {k} overdrawn (limit {:?}, consumed {})", t.hdr, self.app.limit[k], self.app.consumed[k]));
                }
            }
        }
        if self.cfg.bp {
            // a completion answers a Configuration request that was forwarded (FT-BP-01); the IP tracks no tag in TLP Bypass
            if matches!(ty, 0b01010 | 0b01011) && t.hdr.len() >= 3 {
                let (rid, tag) = ((t.hdr[2] >> 16) as u16, (t.hdr[2] >> 8 & 0xff) as u8);
                if let Some(p) = self.cfg_pend.iter().position(|q| q.0 == rid && q.1 == tag) {
                    self.cfg_pend.remove(p);
                }
                self.pm_pend.retain(|q| !(q.0 == rid && q.1 == tag));
            }
            return;
        }
        // MSI / interrupt rules
        self.check_msi(t);
        // non-posted requests: tag rules and the completion buffer
        if self.cfg.rp {
            // FT-RP-02: a Type 0 configuration request is for the bus below the Root Port; FT-RP-03: a memory request is inside the Memory Base / Limit window
            if ty == 0b00100 && t.hdr.len() >= 3 && (t.hdr[2] >> 24) as u8 != self.rp_sec {
                self.v("FT-RP-02", format!("a Type 0 configuration request for bus {} while the Secondary Bus Number is {}", t.hdr[2] >> 24, self.rp_sec));
            }
            if ty == 0b00000 && t.hdr.len() >= 3 {
                let addr = if t.hdr.len() == 4 { u64::from(t.hdr[2]) << 32 | u64::from(t.hdr[3]) } else { u64::from(t.hdr[2]) };
                let (base, limit) = (u64::from(self.rp_mem.0 & 0xfff0) << 16, u64::from(self.rp_mem.1 & 0xfff0) << 16 | 0xf_ffff);
                if addr < base || addr > limit {
                    self.v("FT-RP-03", format!("a memory request for {addr:#x} outside the Root Port's Memory Base / Limit window {base:#x}..{limit:#x}"));
                }
            }
        }
        let np = credit::class(dw0) == Some(1);
        if np && (ty != 0b00100 || self.cfg.rp) {
            let t8 = (t.hdr[1] >> 8 & 0xff) as u16;
            let t10 = if bit(dw0, 23) || bit(dw0, 19) { u16::from(bit(dw0, 23)) << 9 | u16::from(bit(dw0, 19)) << 8 | t8 } else { t8 };
            if t10 >= 256 && self.cfg.port > 0 {
                self.v("FT-MP-01", format!("tag {t10:#x} on port {}: the x8 / x4 controllers of Ports 1..3 have no 10-bit tag requester, tags are 0..255", self.cfg.port));
            } else if t10 >= 256 && !self.tag10_en {
                self.v("FT-ID-06", format!("tag {t10:#x} uses the 10-bit tag bits while p0_10bits_tag_req_en_o is low"));
            }
            if t10 > 767 {
                self.v("FT-ID-02", format!("tag {t10:#x} is outside 0..255 / 256..767"));
            }
            // the most completions a read can come back in: one header credit per 64 bytes (RCB) of the request, at least one
            let need = if has_data(dw0) { 1 } else { (len as u32 * 4).div_ceil(64).max(1) };
            self.owner.insert(t10, fn_of_id(t.hdr.get(1).map_or(0, |d| d >> 16)));
            if self.outstanding.insert(t10, (need, ty)).is_some() {
                self.v("FT-ID-02", format!("tag {t10:#x} reused while its request is outstanding"));
            } else {
                self.np_hdr_out += need;
                if self.np_hdr_out > self.cfg.cpl_hdr_depth {
                    self.v("FT-CR-07", format!("{} outstanding non-posted requests may need more Completion header buffer than {} credits", self.np_hdr_out, self.cfg.cpl_hdr_depth));
                }
            }
        }
        let _ = sg;
    }

    fn infinite(&self, k: usize) -> bool {
        (self.cfg.infinite_cpl && (k == credit::CPLH || k == credit::CPLD)) || self.first_val[k].is_some_and(|v| v >= credit::modulus(k) / 2)
    }

    fn check_msi(&mut self, t: &Tlp) {
        let dw0 = t.hdr[0];
        if tlp::typ(dw0) != 0 || tlp::fmt(dw0) & 2 == 0 || t.data.len() != 1 {
            return;
        }
        let lo = u32::from(self.tlv(0, 6).unwrap_or(0)) | u32::from(self.tlv(0, 7).unwrap_or(0)) << 16;
        let hi = u32::from(self.tlv(0, 8).unwrap_or(0)) | u32::from(self.tlv(0, 9).unwrap_or(0)) << 16;
        let addr = if t.hdr.len() == 4 { u64::from(t.hdr[2]) << 32 | u64::from(t.hdr[3]) } else { u64::from(t.hdr[2]) };
        let want = u64::from(hi) << 32 | u64::from(lo);
        let en = self.tlv(0, 0x0c).is_some_and(|c| c & 1 != 0);
        if lo == 0 && hi == 0 || addr != want {
            return;
        }
        if !en {
            self.v("FT-IN-02", format!("an MSI write to {addr:#x} while MSI is not enabled (tl_cfg 0x0C bit 0)"));
        }
        // FT-IN-04: the data is the base data of tl_cfg 0x0D with the vector in the low Multiple Message Enable bits
        let mme = u32::from(self.tlv(0, 0x0c).unwrap_or(0) >> 2 & 7);
        let base = u32::from(self.tlv(0, 0x0d).unwrap_or(0));
        let vec_mask = (1u32 << mme) - 1;
        if (t.data[0] ^ base) & 0xffff & !vec_mask != 0 {
            self.v("FT-IN-04", format!("an MSI write with data {:#x}: outside the {} vector(s) enabled the data differs from the base data {base:#x}", t.data[0], 1u32 << mme));
        }
        if (hi == 0) != (t.hdr.len() == 3) {
            self.v("FT-IN-03", format!("an MSI write with a {}-DW header although the upper address is {hi:#x}", t.hdr.len()));
        }
    }

    fn status(&mut self, s: &Sample) {
        // FT-RD-05: ready high without a link
        if s.tx_ready && !(s.link_up && s.reset_n) {
            self.v("FT-RD-05", "tx_st_ready_o high while the link is down or the IP is in reset".into());
        }
        // FT-RD-06: a TLP accepted without a link
        let accepted = s.tx.0.iter().any(|g| g.valid) && self.tx_ready_hist.get(3).copied().unwrap_or(false);
        if accepted && !(s.link_up && s.reset_n) {
            self.v("FT-RD-06", "a TLP was accepted before reset_status_n was high and the link up".into());
        }
        if s.link_up && !s.dl_up {
            self.v("FT-ST-01", "link_up_o without dl_up_o".into());
        }
        if s.link_up && !matches!(s.ltssm, 0x0d..=0x12 | 0x20..=0x23) {
            self.v("FT-ST-01", format!("link_up_o in LTSSM state {:#04x}", s.ltssm));
        }
        if s.reset_n && !s.perst_n {
            self.v("FT-ST-01", "reset_status_n high while pin_perst_n is asserted".into());
        }
        if s.link_up {
            self.link_up_since.get_or_insert(self.cycle);
        } else {
            self.link_up_since = None;
        }
    }

    fn credits(&mut self, s: &Sample) {
        // the limits mean something only while the link is up; a new link restarts the cumulative counters
        if !s.link_up {
            self.last_limit = [None; 6];
            self.first_limit_seen = [false; 6];
            self.first_val = [None; 6];
            return;
        }
        // TX limit stream
        match credit::counter_of_idx(s.cdts_idx) {
            None => self.v("FT-CR-02", format!("tx_cdts_limit_tdm_idx_o = {:#05b} is reserved", s.cdts_idx)),
            Some(k) => {
                let m = credit::modulus(k);
                let val = u32::from(s.cdts_limit) % m;
                if let Some(prev) = self.last_limit[k] {
                    let behind = prev.wrapping_add(m).wrapping_sub(val) % m;
                    if behind != 0 && behind < m / 2 {
                        self.v("FT-CR-01", format!("tx_cdts_limit for counter {k} went from {prev:#x} back to {val:#x}"));
                    }
                } else if self.cfg.infinite_cpl && !self.first_limit_seen[k] {
                    let inf = (k == credit::CPLH && val != 0xfff) || (k == credit::CPLD && val != 0xffff);
                    if inf && (k == credit::CPLH || k == credit::CPLD) && s.link_up {
                        self.v("FT-CR-03", format!("initial Completion {} limit {val:#x}, infinite credits are advertised as {}", if k == credit::CPLH { "header" } else { "data" }, if k == credit::CPLH { "0xFFF" } else { "0xFFFF" }));
                    }
                }
                self.first_limit_seen[k] |= s.link_up;
                self.first_val[k].get_or_insert(val);
                self.last_limit[k] = Some(val);
                self.seen_cdts[k] = self.cycle;
                self.app.observe(s.cdts_limit, s.cdts_idx);
            }
        }
        if s.link_up && let Some(since) = self.link_up_since {
            for k in 0..6 {
                let last = self.seen_cdts[k].max(since);
                if self.cycle - last > self.cfg.tdm_period && self.cycle.is_multiple_of(self.cfg.tdm_period) {
                    self.v("FT-CR-04", format!("tx_cdts_limit counter {k} not reported for {} cycles", self.cycle - last));
                }
            }
        }
        // RX buffer limit (application): only when the interface is in use
        if self.cfg.rx_fc {
            let i = usize::from(s.rx_buf_idx);
            if i == 3 {
                self.v("FT-CR-06", "rx_buffer_limit_tdm_idx_i = 11 is reserved".into());
            } else {
                let val = u32::from(s.rx_buf_limit) & 0xfff;
                if let Some(prev) = self.rxbuf_last[i] {
                    let behind = prev.wrapping_add(4096).wrapping_sub(val) % 4096;
                    if behind != 0 && behind < 2048 {
                        self.v("FT-CR-06", format!("rx_buffer_limit_i for type {i} went from {prev:#x} back to {val:#x}"));
                    }
                } else if val > 2048 && !self.rxbuf_first[i] {
                    self.v("FT-CR-06", format!("initial rx_buffer_limit_i {val} exceeds 2048 TLPs"));
                }
                self.rxbuf_first[i] = true;
                self.rxbuf_last[i] = Some(val);
            }
        }
    }

    fn cfgout(&mut self, s: &Sample) {
        let key = (s.tl_func, s.tl_add);
        if s.tl_func >= self.cfg.funcs {
            self.v("FT-CF-01", format!("tl_cfg_func_o = {} but {} function(s) are enabled", s.tl_func, self.cfg.funcs));
        }
        if let Some(prev) = self.prev_add {
            let nf = self.cfg.funcs;
            let next_same = (prev.0, (prev.1 + 1) % 0x1e);
            let next_func = ((prev.0 + 1) % nf, 0);
            let wrap = prev.1 + 1 == 0x1e;
            let ok = key == prev || key == next_same && !wrap || (wrap && key == next_func) || (wrap && nf == 1 && key == (0, 0));
            if !ok {
                self.v("FT-CF-01", format!("tl_cfg sequence went from function {} address {:#04x} to function {} address {:#04x}", prev.0, prev.1, key.0, key.1));
            }
        }
        self.prev_add = Some(key);
        self.tl.insert(key, s.tl_ctl);
        if s.tl_add == 0x05 {
            let sp = s.tl_ctl >> 12;
            if !matches!(sp, 1 | 2 | 4 | 8) {
                self.v("FT-CF-02", format!("tl_cfg 0x05 link speed field {sp:#x} is not a one-hot Gen1..4 value"));
            }
        }
        if s.tl_add == 0x1c {
            let w = s.tl_ctl & 0x3f;
            if self.cfg.lanes != 0 && w > u16::from(self.cfg.lanes) {
                self.v("FT-MP-02", format!("tl_cfg 0x1C negotiated link width x{w} on a port of {} lane(s)", self.cfg.lanes));
            }
            if !matches!(w, 1 | 2 | 4 | 8 | 16) {
                self.v("FT-CF-02", format!("tl_cfg 0x1C negotiated link width {w:#x} is not x1/x2/x4/x8/x16"));
            }
        }
        if s.tl_add == 0 && (s.tl_ctl & 7 > 5 || (s.tl_ctl >> 3) & 7 > 5) {
            self.v("FT-CF-02", format!("tl_cfg 0x00 Max Payload / Max Read Request encoding {:#x} is reserved", s.tl_ctl & 0x3f));
        }
        // FT-ST-02: a change of (speed, width, MPS) of function 0 is followed by a dl_timer_update_o pulse
        if s.tl_func == 0 && matches!(s.tl_add, 0 | 5 | 0x1c) {
            let obs = (
                self.tlv(0, 0).map_or(0, |c| (c & 7) as u8),
                self.tlv(0, 5).map_or(0, |c| (c >> 12) as u8),
                self.tlv(0, 0x1c).map_or(0, |c| (c & 0x3f) as u8),
            );
            if obs != self.cfg_obs && self.tlv(0, 5).is_some() && self.tlv(0, 0x1c).is_some() {
                // the pulse may have come before the (multiplexed) value was observed: accept one within the window before
                let recent = self.last_pulse.is_some_and(|p| self.cycle - p <= self.cfg.dl_timer_window);
                if self.cfg_obs != (0, 0, 0) && self.dl_wait.is_none() && !recent {
                    self.dl_wait = Some(self.cycle);
                }
                self.cfg_obs = obs;
            }
        }
        if s.dl_timer_update {
            self.dl_wait = None;
            self.last_pulse = Some(self.cycle);
        }
        if let Some(c) = self.dl_wait && self.cycle - c > self.cfg.dl_timer_window {
            self.v("FT-ST-02", format!("link speed/width/MPS changed {} cycles ago without a dl_timer_update_o pulse", self.cycle - c));
            self.dl_wait = None;
        }
    }

    /// The configuration intercept interface (guide 4.11): FT-CI-01..06.
    fn cii(&mut self, s: &Sample) {
        if !self.cfg.cii {
            return;
        }
        let f = (s.cii_first_be, s.cii_func, s.cii_vf_active, s.cii_vf_num, s.cii_wr, s.cii_addr, s.cii_dout);
        if s.cii_req {
            if !self.cii_was_req {
                if self.cii_seen && self.cii_idle < CII_GAP {
                    self.v("FT-CI-06", format!("cii_req_o rose {} cycle(s) after it fell, requests are separated by at least {CII_GAP}", self.cii_idle));
                }
                self.cii_seen = true;
                self.cii_fields = f;
                self.cii_age = 0;
                self.cii_halt_low = 0;
                if s.cii_func >= self.cfg.funcs || (s.cii_vf_active && (!self.cfg.sriov || s.cii_vf_num >= self.cfg.vfs[usize::from(s.cii_func & 7)])) {
                    self.v("FT-CI-03", format!("cii request for function {} vf_active {} VF {}: not a function of the configuration (PFs {}, SR-IOV {})", s.cii_func, s.cii_vf_active, s.cii_vf_num, self.cfg.funcs, self.cfg.sriov));
                }
            } else if f != self.cii_fields {
                self.v("FT-CI-01", format!("the cii_* fields changed while cii_req_o was high: {:x?} -> {f:x?}", self.cii_fields));
            }
            self.cii_age += 1;
            self.cii_halt_low = if s.cii_halt { 0 } else { self.cii_halt_low + 1 };
            self.cii_idle = 0;
        } else {
            if self.cii_was_req && (self.cii_age < CII_MIN || self.cii_halt_low < CII_LAT) {
                self.v("FT-CI-02", format!("cii_req_o fell after {} cycles with cii_halt_i low for the last {} (at least {CII_MIN} and {CII_LAT})", self.cii_age, self.cii_halt_low));
            }
            if f != (0, 0, false, 0, false, 0, 0) {
                self.v("FT-CI-01", format!("cii_* fields {f:x?} not zero while cii_req_o is low"));
            }
            self.cii_idle += 1;
        }
        self.cii_was_req = s.cii_req;
        // (an application that registers its override sees cii_req_o fall a cycle late: two idle cycles of grace)
        if s.cii_override_en && !s.cii_req && self.cii_idle > 2 {
            self.v("FT-CI-05", "cii_override_en_i while cii_req_o is low".into());
        }
        self.cii_halt_run = if s.cii_halt { self.cii_halt_run + 1 } else { 0 };
        if self.cii_halt_run == self.cfg.cii_halt_limit + 1 {
            self.v("FT-CI-04", format!("cii_halt_i held for {} cycles: the configuration request is hung", self.cfg.cii_halt_limit));
        }
    }

    fn irq_flr_err(&mut self, s: &Sample) {
        // FT-IN-01: app_int_i held >= 8 cycles
        for f in 0..8 {
            let (now, was) = (bit(u32::from(s.app_int), f), bit(u32::from(self.int_prev), f));
            if now != was {
                if self.int_since[f as usize] != 0 && self.cycle - self.int_since[f as usize] < 8 && self.cycle > 1 {
                    self.v("FT-IN-01", format!("app_int_i[{f}] changed after {} cycles (< 8)", self.cycle - self.int_since[f as usize]));
                }
                self.int_since[f as usize] = self.cycle;
            }
            if now && self.tlv(0, 0x0c).is_some_and(|c| c & 1 != 0) && !was {
                self.v("FT-IN-02", format!("legacy INTx for PF {f} requested while MSI is enabled"));
            }
        }
        self.int_prev = s.app_int;
        // FLR
        for f in 0..8u8 {
            let (rcvd, done) = (bit(u32::from(s.flr_rcvd_pf), u32::from(f)), bit(u32::from(s.flr_completed_pf), u32::from(f)));
            let was = bit(u32::from(self.flr_prev), u32::from(f));
            if rcvd && !was {
                self.flr_wait[usize::from(f)] = Some(self.cycle);
                self.pf_flr_since[usize::from(f)] = Some(self.cycle);
            }
            if !rcvd && was && !done && !bit(u32::from(s.flr_completed_pf), u32::from(f)) {
                // fell without a completion pulse this cycle: the pulse may be a cycle earlier (the IP clears on seeing it)
                if self.flr_wait[usize::from(f)].is_some() {
                    self.v("FT-FL-02", format!("flr_rcvd_pf_o[{f}] fell before flr_completed_pf_i[{f}] was pulsed"));
                }
            }
            if done {
                if self.flr_wait[usize::from(f)].is_some() {
                    self.flr_drop_wait[usize::from(f)] = Some(self.cycle);
                }
                self.flr_wait[usize::from(f)] = None;
                self.pf_flr_since[usize::from(f)] = None;
            }
            // FT-FL-03: a one-cycle pulse
            if done && bit(u32::from(self.flr_done_prev), u32::from(f)) {
                self.v("FT-FL-03", format!("flr_completed_pf_i[{f}] high for more than one cycle (the guide: a one-cycle pulse)"));
            }
            // FT-FL-04 [I]: the output drops once the completion was seen
            if let Some(c) = self.flr_drop_wait[usize::from(f)] {
                if !rcvd {
                    self.flr_drop_wait[usize::from(f)] = None;
                } else if self.cycle - c > self.cfg.flr_drop_limit {
                    self.v("FT-FL-04", format!("flr_rcvd_pf_o[{f}] still high {} cycles after the completion pulse", self.cfg.flr_drop_limit));
                    self.flr_drop_wait[usize::from(f)] = None;
                }
            }
            if let Some(c) = self.flr_wait[usize::from(f)] && rcvd && self.cycle - c > self.cfg.flr_limit {
                self.v("FT-FL-01", format!("PF {f} FLR not completed within {} cycles of flr_rcvd_pf_o", self.cfg.flr_limit));
                self.flr_wait[usize::from(f)] = None;
            }
        }
        self.flr_prev = s.flr_rcvd_pf;
        self.flr_done_prev = s.flr_completed_pf;
        // VF FLR (guide Tbl 49): `flr_rcvd_vf_o` is a one-cycle pulse naming the VF (parent PF number, VF number offset); the application
        // answers with a one-cycle `flr_completed_vf_i` carrying the same numbers within 100 ms
        if s.flr_rcvd_vf {
            let (pf, vf) = (s.flr_rcvd_pf_num, s.flr_rcvd_vf_num);
            if self.vf_rcvd_prev {
                self.v("FT-FL-05", "flr_rcvd_vf_o high for more than one cycle (the guide: a one-cycle pulse)".into());
            }
            if usize::from(pf) >= self.cfg.vfs.len() || vf >= self.cfg.vfs[usize::from(pf)] {
                self.v("FT-FL-05", format!("flr_rcvd_vf_o names VF {vf} of PF {pf}, which does not exist (TotalVFs {:?})", self.cfg.vfs));
            }
            self.vf_pending.entry((pf, vf)).or_insert(self.cycle);
        }
        self.vf_rcvd_prev = s.flr_rcvd_vf;
        if s.flr_completed_vf && !self.vf_done_prev {
            // Tbl 5-24: "The minimum separation between two consecutive pulses is 4 clocks"
            if let Some(last) = self.vf_done_last && self.cycle - last < VF_DONE_GAP {
                self.v("FT-FL-09", format!("flr_completed_vf_i pulses {} cycles apart (the guide: at least {VF_DONE_GAP} clocks)", self.cycle - last));
            }
            self.vf_done_last = Some(self.cycle);
        }
        self.vf_done_prev = s.flr_completed_vf;
        if s.flr_completed_vf {
            let key = (s.flr_completed_pf_num, s.flr_completed_vf_num);
            if self.vf_pending.remove(&key).is_none() {
                self.v("FT-FL-07", format!("flr_completed_vf_i for VF {} of PF {}: no FLR of that VF is pending (a one-cycle pulse carrying the numbers of the VF that was reset)", key.1, key.0));
            }
        }
        let limit = self.cfg.flr_limit_vf;
        let late: Vec<(u8, u16)> = self.vf_pending.iter().filter(|(_, c)| self.cycle - **c > limit).map(|(k, _)| *k).collect();
        for k in late {
            self.v("FT-FL-06", format!("VF {} of PF {}: FLR not completed within {limit} cycles of flr_rcvd_vf_o", k.1, k.0));
            self.vf_pending.remove(&k);
        }
        if s.x_err && s.err_valid {
            self.v("FT-ER-01", "X/Z on app_err_info_i / app_err_func_num_i with app_err_valid_i".into());
        }
    }
}
