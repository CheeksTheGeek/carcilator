// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The protocol checker of the R-tile Avalon-ST interface: every rule of `docs/ref/intel_rtile_rules.md` as an executable assertion,
//! evaluated once per `coreclkout_hip` edge on a [`Sample`] of the whole user-facing interface. A violation names its rule ID, the
//! cycle and what was seen; rules flagged `[I]` in the document set `Violation::inferred`. `tests/rules_gate.rs` ties [`RULES`], the
//! document's table and the negative tests together.

use crate::credit::{self, AppCredits, INIT_GAP};
use crate::{has_data, tlp, Cycle, Mode, Tlp};
use pcie4_axis::bypass::{self, Arrival, BpTrack, Role as BpRole};
use pcie4_axis::tlprules::{self, Class, CplTracker};
use std::collections::{HashMap, HashSet};

/// (rule ID, who: `A` application, `M` model, `AM` both).
pub const RULES: &[(&str, &str)] = &[
    ("RT-FR-01", "AM"), ("RT-FR-02", "AM"), ("RT-FR-03", "A"), ("RT-FR-04", "AM"), ("RT-FR-05", "AM"), ("RT-FR-06", "AM"),
    ("RT-FR-07", "M"), ("RT-FR-08", "A"), ("RT-FR-09", "M"), ("RT-FR-10", "A"),
    ("RT-RD-01", "A"), ("RT-RD-02", "M"), ("RT-RD-03", "A"),
    ("RT-RX-01", "M"), ("RT-RX-02", "M"),
    ("RT-CR-01", "M"), ("RT-CR-02", "A"), ("RT-CR-03", "A"), ("RT-CR-04", "A"), ("RT-CR-05", "M"), ("RT-CR-06", "M"),
    ("RT-CR-07", "M"), ("RT-CR-08", "M"), ("RT-CR-09", "A"), ("RT-CR-10", "A"),
    ("RT-ID-01", "A"), ("RT-ID-02", "A"), ("RT-ID-03", "A"), ("RT-ID-04", "A"), ("RT-ID-05", "M"),
    ("RT-IN-01", "A"), ("RT-IN-02", "A"), ("RT-IN-03", "A"), ("RT-IN-04", "A"), ("RT-IN-05", "A"),
    ("RT-RC-01", "A"), ("RT-RC-02", "A"), ("RT-RC-03", "M"),
    ("RT-FL-01", "A"), ("RT-FL-02", "M"), ("RT-FL-03", "A"), ("RT-FL-04", "A"),
    ("RT-TL-01", "AM"), ("RT-TL-02", "AM"), ("RT-TL-03", "AM"), ("RT-TL-04", "AM"), ("RT-TL-05", "AM"), ("RT-TL-06", "AM"),
    ("RT-TL-07", "AM"), ("RT-TL-08", "AM"),
    ("RT-VF-01", "A"), ("RT-VF-02", "A"), ("RT-VF-03", "M"), ("RT-VF-04", "M"),
    ("RT-FL-05", "M"), ("RT-FL-06", "A"), ("RT-FL-07", "A"), ("RT-FL-08", "M"),
    ("RT-MP-01", "M"),
    ("RT-CI-01", "M"), ("RT-CI-02", "M"), ("RT-CI-03", "M"), ("RT-CI-04", "A"), ("RT-CI-05", "A"), ("RT-CI-06", "M"),
    ("RT-RP-01", "A"), ("RT-RP-02", "A"), ("RT-RP-03", "A"), ("RT-RC-04", "A"),
    ("RT-FR-11", "A"),
    ("RT-HP-01", "A"), ("RT-AE-01", "A"), ("RT-PA-01", "A"), ("RT-PT-01", "A"),
    ("RT-HP-02", "A"), ("RT-PM-01", "A"), ("RT-PM-02", "A"), ("RT-RS-01", "A"), ("RT-RS-02", "A"), ("RT-PT-02", "A"), ("RT-PT-03", "M"), ("RT-PT-04", "M"),
    ("RT-PA-02", "M"), ("RT-PA-03", "M"), ("RT-BP-01", "A"),
    ("RT-BP-02", "M"), ("RT-BP-03", "M"), ("RT-BP-04", "M"), ("RT-BP-05", "M"), ("RT-BP-06", "M"), ("RT-BP-07", "M"), ("RT-BP-08", "A"), ("RT-BP-09", "A"),
];

/// The RT-BP rule of a finding of the Bypass receive judge (`pcie4_axis::bypass::BpTrack`): its number within the family.
fn bp_rule(n: u8) -> &'static str {
    ["RT-BP-02", "RT-BP-03", "RT-BP-04", "RT-BP-05", "RT-BP-06", "RT-BP-07"][usize::from(n - 2)]
}

/// The RT-TL rule of a PCIe Base Specification finding (`pcie4_axis::tlprules`).
fn tl_rule(c: Class) -> &'static str {
    match c {
        Class::Be => "RT-TL-01",
        Class::Addr => "RT-TL-02",
        Class::IoCfg => "RT-TL-03",
        Class::Atomic => "RT-TL-04",
        Class::Msg => "RT-TL-05",
        Class::CplFields => "RT-TL-06",
        Class::Split => "RT-TL-07",
        Class::CplVsReq => "RT-TL-08",
    }
}

/// Configuration intercept interface timing of the model (`[I]`: the guide gives no numbers; the CII runs on `slow_clk`, the divide-by-2 of
/// `coreclkout_hip`, so the P-tile's cycle counts are doubled): `cii_req_o` is high at least this many `coreclkout_hip` cycles, falls only once
/// `cii_halt_i` has been low for `CII_LAT` consecutive cycles, and two requests are separated by `CII_GAP` cycles with it low.
pub const CII_MIN: u32 = 12;
pub const CII_LAT: u32 = 6;
pub const CII_GAP: u32 = 4;
/// `coreclkout_hip` cycles after an FLR notification during which a TLP already queued in the IP may still reach the application (RT-FL-08 `[I]`).
pub const FLR_DISCARD_GRACE: u64 = 64;

/// The function the ID field of a TX header names (`tx_st<N>_hdr_i[95:80]`, guide 3.2.1): PF number `[82:80]`, `vf_active` `[83]`, VF number `[95:84]`.
pub fn fn_of_id(id: u32) -> (u8, bool, u16) {
    ((id & 7) as u8, id >> 3 & 1 != 0, (id >> 4 & 0xfff) as u16)
}

/// Rules whose statement rests on an `[I]` in the document.
pub const INFERRED: &[&str] = &[
    "RT-FR-03", "RT-FR-10", "RT-CR-03", "RT-CR-04", "RT-CR-08", "RT-RD-02", "RT-FL-02", "RT-FL-03", "RT-FL-04", "RT-ID-04", "RT-VF-02", "RT-VF-03", "RT-FL-05", "RT-FL-07",
    "RT-FL-08", "RT-CI-02", "RT-CI-04", "RT-CI-06", "RT-RP-02", "RT-RP-03", "RT-HP-02", "RT-PM-02", "RT-BP-01", "RT-BP-04", "RT-BP-08", "RT-BP-09",
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Violation {
    pub rule: &'static str,
    pub cycle: u64,
    pub msg: String,
    pub inferred: bool,
}

impl std::fmt::Display for Violation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} at cycle {}: {}{}", self.rule, self.cycle, self.msg, if self.inferred { " [I: the guide leaves this open]" } else { "" })
    }
}

/// The configuration the checker holds the application to (the shell supplies the endpoint's actual state each edge).
#[derive(Clone, Debug, Default)]
pub struct CfgSnap {
    pub msi_en: bool,
    pub mme: u8,
    pub msi_addr: u64,
    pub msi_data: u16,
    pub mps: usize,
    pub mrrs: usize,
    /// Device Control 2 bit 12: the 10-bit tag requester is enabled.
    pub ten_bit_tag_en: bool,
    /// Negotiated link width (Link Status [9:4]).
    pub neg_width: u8,
}

/// Everything the checker looks at, sampled at one edge.
#[derive(Clone, Debug)]
pub struct Sample {
    pub rx: Cycle,
    pub rx_ready: bool,
    pub tx: Cycle,
    pub tx_ready: bool,
    pub x_tx_ctl: bool,
    pub rx_init: [bool; 6],
    pub rx_update: [bool; 6],
    pub rx_cnt: [u32; 6],
    pub rx_ack: [bool; 6],
    pub tx_init: [bool; 6],
    pub tx_update: [bool; 6],
    pub tx_cnt: [u32; 6],
    pub tx_ack: [bool; 6],
    pub link_up: bool,
    pub reset_n: bool,
    pub app_int: u8,
    pub app_int_ready: u8,
    /// Root Port mode: the causes of `irq_status_o` this cycle (bit 0 hot plug event, bit 1 AER root error, bit 2 legacy interrupt of the device).
    pub irq_src: u8,
    /// A TX parity bit the application drove (parity ports enabled) differs from the XOR of its 32 bits: RT-PA-01.
    pub tx_par_bad: bool,
    /// The parity error status register of the IP (`hip_reconfig` 0x1319, guide 4.3.1.3): bit 2 `rx_parity_err` (RT-PA-02), bit 6 `tx_parity_err` at the back end of the datapath (RT-PA-03).
    pub par_st: u8,
    /// `ptm_manual_update_i`: RT-PT-01.
    pub ptm_manual: bool,
    /// PTM Enable of the PTM Control register (RT-PT-02), `ptm_context_valid_o` and `clk_updated_o` (RT-PT-03).
    pub ptm_en: bool,
    pub ptm_valid: bool,
    pub ptm_updated: bool,
    /// The error (ns) of the master time of the last PTM dialogue against the root's true master time (RT-PT-04).
    pub ptm_err: u32,
    /// Root Port: a Slot Control write changed an indicator / the power controller / the interlock and the hot plug controller has not completed the command (RT-HP-02);
    /// `apps_pm_xmt_turnoff_i` and a PME_Turn_Off the IP has not yet transmitted (RT-PM-01 / 02); `app_init_rst_i` and a hot reset in progress (RT-RS-01 / 02).
    pub cmd_pending: bool,
    pub pm_turnoff: bool,
    pub pm_pending: bool,
    pub init_rst: bool,
    pub hot_reset: bool,
    pub rc_read: bool,
    /// `hip_reconfig_write_i` (Root Port mode: the application programs its own configuration space through it).
    pub rc_write: bool,
    pub rc_wait: bool,
    pub rc_valid: bool,
    /// TL Bypass: the TLPs that arrived from the link since the last edge (as the link partner put them on the wire), `serr_out_o`, `TLPBYPASS_ERR_STATUS` (RT-BP-02 .. 07), and the
    /// `hip_reconfig` write accepted at this edge: (address, data) (RT-BP-08 / 09).
    pub bp_arrivals: Vec<Arrival>,
    pub serr: bool,
    pub bp_status: u32,
    pub rc_wr: Option<(u32, u8)>,
    pub flr_rcvd: u8,
    pub flr_completed: u8,
    /// VFs enabled now per PF (VF Enable set, below NumVFs).
    pub vf_enabled: [u16; 8],
    /// `flr_rcvd_vf_o` with `flr_rcvd_pf_num_o` / `flr_rcvd_vf_num_o`, `flr_completed_vf_i` with its numbers.
    pub flr_rcvd_vf: bool,
    pub flr_rcvd_pf_num: u8,
    pub flr_rcvd_vf_num: u16,
    pub flr_completed_vf: bool,
    pub flr_completed_pf_num: u8,
    pub flr_completed_vf_num: u16,
    /// The CII (guide 4.3.8 Tbl 72): the shell's outputs of the last edge and the application's inputs.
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
    pub cfg: CfgSnap,
}

impl Sample {
    pub fn idle(mode: Mode) -> Sample {
        Sample {
            rx: Cycle::idle(mode),
            rx_ready: true,
            tx: Cycle::idle(mode),
            tx_ready: false,
            x_tx_ctl: false,
            rx_init: [false; 6],
            rx_update: [false; 6],
            rx_cnt: [0; 6],
            rx_ack: [false; 6],
            tx_init: [false; 6],
            tx_update: [false; 6],
            tx_cnt: [0; 6],
            tx_ack: [false; 6],
            link_up: false,
            reset_n: true,
            app_int: 0,
            app_int_ready: 0xff,
            irq_src: 0,
            tx_par_bad: false,
            par_st: 0,
            ptm_manual: false,
            ptm_en: false,
            ptm_valid: false,
            ptm_updated: false,
            ptm_err: 0,
            cmd_pending: false,
            pm_turnoff: false,
            pm_pending: false,
            init_rst: false,
            hot_reset: false,
            rc_read: false,
            rc_write: false,
            rc_wait: false,
            rc_valid: false,
            bp_arrivals: Vec::new(),
            serr: false,
            bp_status: 0,
            rc_wr: None,
            flr_rcvd: 0,
            flr_completed: 0,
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
            cfg: CfgSnap { mps: 256, mrrs: 512, ..Default::default() },
        }
    }
}

#[derive(Clone, Debug)]
pub struct CheckCfg {
    pub mode: Mode,
    /// The Base Specification revision whose rules apply (default 6.0, the behaviour before the setting existed): a Base rule that did not
    /// exist at it is off (`pcie_rev::HISTORY`); the message codes and TLP types are those of the revision.
    pub spec_rev: pcie_rev::SpecRev,
    pub funcs: u8,
    /// Minimum finite credits per counter an application grants at initialisation (RT-CR-04 `[I]`).
    pub min_grant: i64,
    /// `coreclkout_hip` cycles of the 100 ms FLR limit.
    pub flr_limit: u64,
    /// RT-FL-02 `[I]`: longest `flr_rcvd_pf_o` pulse (cycles).
    pub flr_pulse_max: u64,
    /// RT-FL-03 `[I]`: longest `flr_completed_pf_i` pulse (cycles; one `slow_clk` cycle).
    pub flr_done_max: u64,
    /// Credits the IP's TX FIFO lets the application overdraw (the guide gives no size, `[I]`).
    pub credit_slack: [u64; 2],
    pub max_violations: usize,
    /// Read Completion Boundary (bytes) of the completer, 64 or 128: RT-TL-07 flags a Split Completion that ends off it (64 is the
    /// smallest legal RCB and never reports a conforming completer).
    pub rcb: u32,
    /// SR-IOV configuration: TotalVFs of each PF.
    pub sriov: bool,
    pub vfs: [u16; 8],
    /// `coreclkout_hip` cycles of the 100 ms limit for a VF's FLR completion.
    pub flr_limit_vf: u64,
    /// The IP discards the TLPs of functions in FLR (multi-function configurations).
    pub flr_discard: bool,
    /// The configuration intercept interface is enabled (its rules are checked); RT-CI-04's limit on `cii_halt_i` (`[I]`).
    pub cii: bool,
    pub cii_halt_limit: u64,
    /// Lanes of this port (0 = not checked): RT-MP-01.
    pub lanes: u8,
    /// Root Port mode (the user's logic is the root port): RT-RP-01..03; the function / VF / interrupt / FLR / CII rules of the endpoint have nothing to check.
    pub rp: bool,
    /// TL Bypass (guide 3.3): the IP checks no TLP and tracks no tag, so the TLP semantics rules of the function / tag / Max Payload Size kind do not apply to what the
    /// application sends; the framing, ready and credit rules do. RT-BP-01 `[I]`: a Configuration request forwarded to the application is completed within `cfg_limit` cycles.
    pub bp: bool,
    pub cfg_limit: u64,
    /// TL Bypass role (`Some`: the receive filter of Appendix D is checked, RT-BP-02 .. 09) and the Strip ECRC option; RT-BP-08 `[I]`: cycles a write-back of a Configuration write may take.
    pub bp_role: Option<BpRole>,
    pub bp_strip: bool,
    pub wb_limit: u64,
    /// Cycles a forwarded TLP may take to reach the application / an error may take to be reported (`pcie4_axis::bypass::FORWARD_WINDOW`, `REPORT_WINDOW`).
    pub bp_windows: (u64, u64),
    /// RT-HP-01 / RT-AE-01 `[I]`: `coreclkout_hip` cycles `irq_status_o` may stay high for a hot plug / AER cause before the application writes the register that clears it.
    pub irq_limit: u64,
    /// RT-HP-02 `[I]`: cycles a hot plug command (Slot Control write) may wait for `sys_cmd_cpled_int_i`.
    pub cmd_limit: u64,
    /// RT-PT-04: the accuracy of the PTM master time in ns (guide 4.3.2: +-50 ns in the common clock scheme).
    pub ptm_accuracy: u32,
    /// PTM is enabled in the IP (RT-PT-03 follows the context valid output).
    pub ptm: bool,
}

impl CheckCfg {
    pub fn new(mode: Mode) -> Self {
        CheckCfg { mode, spec_rev: pcie_rev::SpecRev::V6_0, funcs: 1, min_grant: 32, flr_limit: 25_000_000, flr_pulse_max: 8, flr_done_max: 2, credit_slack: [0, 0], max_violations: 64,
            sriov: false, vfs: [0; 8], flr_limit_vf: 25_000_000, flr_discard: false, cii: false, cii_halt_limit: 100_000, lanes: 0, rp: false, bp: false, cfg_limit: 20_000, bp_role: None, bp_strip: false, wb_limit: 5000, bp_windows: (bypass::FORWARD_WINDOW, bypass::REPORT_WINDOW), rcb: 64, irq_limit: 5000, cmd_limit: 5000, ptm_accuracy: 50, ptm: false,
        }
    }
}

#[derive(Default)]
struct Dir {
    open: Option<Tlp>,
    /// Data DWs counted on the wire for the open TLP.
    got: usize,
    /// Segment where the next slot of the open TLP is expected.
    next_seg: usize,
}

pub struct Checker {
    cfg: CheckCfg,
    cycle: u64,
    tx: Dir,
    rx: Dir,
    out: Vec<Violation>,
    reported: HashSet<(&'static str, u64)>,
    pub tx_done: Vec<Tlp>,
    pub rx_done: Vec<Tlp>,
    tx_low: u64,
    tx_high: u64,
    rx_ready_seen: bool,
    // credits
    rx_ack_prev: [bool; 6],
    rx_init_prev: [bool; 6],
    rx_last_update: [u64; 6],
    rx_acked: [bool; 6],
    rx_total: [i64; 6],
    rx_inf: [bool; 6],
    rx_done_all: [bool; 6],
    rx_grant: [i64; 6],
    rx_used: [i64; 6],
    tx_init_prev: [bool; 6],
    tx_last_update: [u64; 6],
    tx_acked: [bool; 6],
    tx_ack_prev: [bool; 6],
    app: AppCredits,
    // interrupts
    int_prev: u8,
    int_pending: [bool; 8],
    /// Cycles `irq_status_o` has been high for a hot plug / an AER cause since the application last wrote a register through `hip_reconfig`.
    irq_hp_cnt: u64,
    irq_aer_cnt: u64,
    ptm_prev: bool,
    /// TL Bypass: Configuration requests forwarded to the application and not completed yet: (requester ID, tag, cycle) (RT-BP-01).
    cfg_pend: Vec<(u16, u8, u64)>,
    /// TL Bypass Upstream: the Lite-space bytes (address, masked value, cycle) a forwarded Configuration write obliges the application to write back (RT-BP-08), and the Configuration
    /// writes to the Power Management Control register not yet completed (requester ID, tag: RT-BP-09).
    wb_pend: Vec<(u32, u8, u64)>,
    pm_pend: Vec<(u16, u8)>,
    bp_track: Option<BpTrack>,
    par_prev: u8,
    cmd_cnt: u64,
    pm_prev: bool,
    rst_prev: bool,
    ptm_dialog: bool,
    ptm_age: u32,
    ptm_upd_prev: bool,
    // reconfig
    rc_busy: bool,
    rc_read_prev: bool,
    rc_wait_prev: bool,
    rc_write_prev: bool,
    rp_sec: u8,
    rp_mem: (u16, u16),
    // FLR
    flr_prev: u8,
    flr_since: [Option<u64>; 8],
    flr_done_since: [u64; 8],
    flr_rcvd_since: [u64; 8],
    flr_open: [bool; 8],
    outstanding: HashMap<u16, u32>,
    /// Requests the application sent -> completions delivered on RX (key: 10-bit tag; the IP rewrites the Requester ID).
    trk_tx: CplTracker,
    /// Requests delivered on RX -> completions the application sends (key: Requester ID and tag).
    trk_rx: CplTracker,
    last_cfg: CfgSnap,
    vf_en: [u16; 8],
    cur_fn: (u8, bool, u16),
    /// The function that sent each outstanding non-posted request, by tag.
    owner: HashMap<u16, (u8, bool, u16)>,
    /// VFs whose FLR notification was seen and not yet completed: (PF, VF) -> cycle of the notification.
    vf_pending: HashMap<(u8, u16), u64>,
    vf_rcvd_prev: bool,
    vf_rcvd_run: u64,
    vf_done_run: u64,
    pf_flr_since: [Option<u64>; 8],
    cii_was_req: bool,
    cii_fields: (u8, u8, bool, u16, bool, u16, u32),
    cii_age: u32,
    cii_halt_low: u32,
    cii_idle: u32,
    cii_seen: bool,
    cii_halt_run: u64,
    width_seen: bool,
}

fn bit(v: u32, i: u32) -> bool {
    v >> i & 1 != 0
}

impl Checker {
    pub fn new(cfg: CheckCfg) -> Checker {
        let rcb = cfg.rcb;
        let bp_track = cfg.bp_role.map(|r| BpTrack::new(r, cfg.bp_strip).windows(cfg.bp_windows.0, cfg.bp_windows.1));
        Checker {
            cfg,
            cycle: 0,
            tx: Dir::default(),
            rx: Dir::default(),
            out: Vec::new(),
            reported: HashSet::new(),
            tx_done: Vec::new(),
            rx_done: Vec::new(),
            tx_low: 0,
            tx_high: 0,
            rx_ready_seen: false,
            rx_ack_prev: [false; 6],
            rx_init_prev: [false; 6],
            rx_last_update: [0; 6],
            rx_acked: [false; 6],
            rx_total: [0; 6],
            rx_inf: [false; 6],
            rx_done_all: [false; 6],
            rx_grant: [0; 6],
            rx_used: [0; 6],
            tx_init_prev: [false; 6],
            tx_last_update: [0; 6],
            tx_acked: [false; 6],
            tx_ack_prev: [false; 6],
            app: AppCredits::default(),
            int_prev: 0,
            int_pending: [false; 8],
            irq_hp_cnt: 0,
            irq_aer_cnt: 0,
            ptm_prev: false,
            cfg_pend: Vec::new(),
            wb_pend: Vec::new(),
            pm_pend: Vec::new(),
            bp_track,
            par_prev: 0,
            cmd_cnt: 0,
            pm_prev: false,
            rst_prev: false,
            ptm_dialog: false,
            ptm_age: 0,
            ptm_upd_prev: false,
            rc_busy: false,
            rc_read_prev: false,
            rc_wait_prev: false,
            rc_write_prev: false,
            rp_sec: 0,
            rp_mem: (0, 0),
            flr_prev: 0,
            flr_since: [None; 8],
            flr_done_since: [0; 8],
            flr_rcvd_since: [0; 8],
            flr_open: [false; 8],
            outstanding: HashMap::new(),
            trk_tx: CplTracker::new(rcb, false),
            trk_rx: CplTracker::new(rcb, true),
            last_cfg: CfgSnap::default(),
            vf_en: [0; 8],
            cur_fn: (0, false, 0),
            owner: HashMap::new(),
            vf_pending: HashMap::new(),
            vf_rcvd_prev: false,
            vf_rcvd_run: 0,
            vf_done_run: 0,
            pf_flr_since: [None; 8],
            cii_was_req: false,
            cii_fields: (0, 0, false, 0, false, 0, 0),
            cii_age: 0,
            cii_halt_low: 0,
            cii_idle: 0,
            cii_seen: false,
            cii_halt_run: 0,
            width_seen: false,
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

    /// One edge.
    pub fn edge(&mut self, s: &Sample) {
        self.cycle += 1;
        self.tx_done.clear();
        self.rx_done.clear();
        self.root_port_events(s);
        if s.x_tx_ctl {
            self.v("RT-FR-08", "X/Z on a valid/sop/eop or (with sop) header bit of the TX interface".into());
        }
        self.ready(s);
        if let Some(t) = self.bp_track.as_mut() {
            t.arrive(&s.bp_arrivals);
        }
        self.direction(s, false);
        self.direction(s, true);
        self.bp_edge(s);
        self.rx_credits(s);
        self.tx_credits(s);
        self.irq(s);
        // RT-PA-01: the TX parity the application supplies is the XOR of every 32 bits (guide 4.3.1.4 Tbl 58)
        if s.tx_par_bad {
            self.v("RT-PA-01", "tx_stN_{data,hdr,prefix}_par_i differs from the 32:1 XOR of the bits it covers".to_string());
        }
        // RT-PA-02 / RT-PA-03: the IP's own parity checks stay clean: bit 2 (RX) and bit 6 (TX, back end of the datapath) of the error status register 0x1319 are never set (guide 4.3.1.3)
        for (bit, rule, what) in [(0x04u8, "RT-PA-02", "rx_parity_err (bit 2): the IP's parity check of the received data failed"), (0x40, "RT-PA-03", "tx_parity_err at the back end of the datapath (bit 6)")] {
            if s.par_st & bit != 0 && self.par_prev & bit == 0 {
                self.v(rule, format!("hip_reconfig 0x1319 {what}: the Hard IP datapath was corrupted"));
            }
        }
        self.par_prev = s.par_st;
        // RT-BP-01 `[I]` (cfg_limit): a Configuration request forwarded to the application is completed
        if self.cfg.bp {
            let (now, lim) = (self.cycle, self.cfg.cfg_limit);
            let late: Vec<(u16, u8, u64)> = self.cfg_pend.iter().copied().filter(|q| now - q.2 > lim).collect();
            self.cfg_pend.retain(|q| now - q.2 <= lim);
            for q in late {
                self.v("RT-BP-01", format!("the Configuration request with requester ID {:#06x} tag {} forwarded to the application at cycle {} has no Completion after {lim} cycles", q.0, q.1, q.2));
            }
        }
        // RT-PT-01: ptm_manual_update_i is asserted for one coreclkout_hip clock (guide 4.3.2 Tbl 63)
        if s.ptm_manual && self.ptm_prev {
            self.v("RT-PT-01", "ptm_manual_update_i held for more than one coreclkout_hip cycle".to_string());
        }
        self.ptm_prev = s.ptm_manual;
        self.rp_irq(s);
        self.reconfig(s);
        self.flr(s);
        self.cii(s);
        if self.cfg.lanes != 0 && s.cfg.neg_width != 0 && s.cfg.neg_width > self.cfg.lanes && !self.width_seen {
            self.width_seen = true;
            self.v("RT-MP-01", format!("negotiated link width x{} on a port of {} lane(s)", s.cfg.neg_width, self.cfg.lanes));
        }
    }

    pub fn finish(&mut self) {
        if let Some(t) = self.rx.open.take() {
            self.v("RT-RX-02", format!("RX TLP {:08x?} never ended: lost or truncated", t.hdr));
        }
        if let Some(t) = self.tx.open.take() {
            self.v("RT-FR-06", format!("TX TLP {:08x?} never ended", t.hdr));
        }
    }

    fn direction(&mut self, s: &Sample, rx: bool) {
        let cyc = if rx { &s.rx } else { &s.tx };
        let pfx = if rx { "rx" } else { "tx" };
        let n = cyc.0.len();
        let sdw = self.cfg.mode.seg_dws();
        let mut st = std::mem::take(if rx { &mut self.rx } else { &mut self.tx });
        let started_open = st.open.is_some();
        let mut sops = 0;
        for (k, sg) in cyc.0.iter().enumerate() {
            if !sg.valid() {
                if sg.sop || sg.eop {
                    self.v("RT-FR-01", format!("{pfx}_st{k}_{} asserted without hvalid/dvalid/pvalid", if sg.sop { "sop" } else { "eop" }));
                }
                continue;
            }
            // RT-FR-04: the header is valid exactly with sop
            if sg.hvalid != sg.sop {
                self.v("RT-FR-04", format!("{pfx}_st{k}: hvalid {} with sop {}", sg.hvalid, sg.sop));
            }
            // RT-FR-05: the prefix is valid only with sop and is a prefix (Fmt 100)
            if sg.pvalid && (!sg.sop || sg.prfx >> 29 != 0b100) {
                self.v("RT-FR-05", format!("{pfx}_st{k}: pvalid with sop {} and prefix {:#010x}", sg.sop, sg.prfx));
            }
            if sg.sop {
                sops += 1;
                if !rx && !self.cfg.mode.tx_sop_ok(k) {
                    self.v("RT-FR-03", format!("tx_st{k}_sop_i: a TLP may start only in segment 0{}", if self.cfg.mode == Mode::X16W { " or 2" } else { "" }));
                }
                // RT-FR-11 (Tbl 60): in the double-width bifurcated modes segment 1 starts a TLP only while segment 0 ends one with data
                if !rx && k == 1 && self.cfg.mode.bif_wide() {
                    let s0 = &cyc.0[0];
                    if !(s0.valid() && s0.eop && s0.dvalid && sg.hvalid && sg.dvalid) {
                        self.v("RT-FR-11", "tx_st1_sop_i: segment 1 starts a TLP although segment 0 does not end a TLP with data (Tbl 60), or the TLP has no data".to_string());
                    }
                }
                if st.open.is_some() {
                    self.v("RT-FR-01", format!("{pfx}_st{k}_sop while the previous TLP has not ended"));
                }
                let hdr = crate::bus_to_hdr(&sg.hdr);
                let t = Tlp { prfx: if sg.pvalid { sg.prfx } else { 0 }, hdr, bar: sg.bar, func: sg.func, vf_active: sg.vf_active, vf_num: sg.vf_num, ..Default::default() };
                if rx {
                    self.rx_sop(&t);
                } else {
                    self.tx_sop(&t);
                }
                st.open = Some(t);
                st.got = 0;
            } else if st.open.is_none() {
                self.v("RT-FR-02", format!("{pfx}_st{k} valid outside a TLP (no sop)"));
                continue;
            } else if rx && k != st.next_seg {
                self.v("RT-RX-01", format!("rx_st{k} carries the next slot of the TLP in progress; segment {} was expected (process in segment order)", st.next_seg));
            } else if !rx && k != st.next_seg {
                self.v("RT-FR-10", format!("tx_st{k} carries the next slot of the TLP in progress; segment {} was expected (a segment was skipped inside the TLP)", st.next_seg));
            }
            let Some(t) = st.open.as_mut() else { continue };
            // TL Bypass: the digest of a TLP with TD stays on the RX interface as one more data DW without Strip ECRC ("the PCIe Hard IP ... will not remove it if the received TLP has the ECRC"),
            // and is gone with it. Whether it is there is RT-BP-06 / 07's business (they name the rule); the framing accepts both, `len_min` .. `len` DWs.
            let dg = rx && self.cfg.bp_role.is_some() && tlp::td(t.hdr[0]);
            let hd = has_data(t.hdr[0]) || dg;
            let base = if has_data(t.hdr[0]) { usize::from(tlp::length_dw(t.hdr[0])) } else { 0 };
            let len = base + usize::from(dg);
            let len_min = base;
            // RT-FR-06: dvalid only for a TLP with data, never beyond Length
            if sg.dvalid && !hd {
                self.v("RT-FR-06", format!("{pfx}_st{k}_dvalid for a TLP without data {:08x?}", t.hdr));
            }
            if len_min > 0 && sg.sop && !sg.dvalid {
                self.v("RT-FR-06", format!("{pfx}_st{k}: the sop slot of a TLP with data has no dvalid"));
            }
            if sg.dvalid && hd {
                let n_dw = if sg.eop && rx { sdw - usize::from(sg.empty & 7) } else { sdw.min(len.saturating_sub(st.got)) };
                if st.got + n_dw > len {
                    self.v("RT-FR-06", format!("{pfx}: {} data DWs for Length {len}", st.got + n_dw));
                }
                t.data.extend_from_slice(&sg.data[..n_dw.min(sdw)]);
                st.got += n_dw;
            }
            st.next_seg = (k + 1) % n;
            if sg.eop {
                if hd && !(len_min..=len).contains(&st.got) {
                    self.v("RT-FR-06", format!("{pfx}: TLP {:08x?} ended with {} of {len} data DWs", t.hdr, st.got));
                }
                let tail = |n: usize| if n == 0 { sdw } else { n - (n.div_ceil(sdw) - 1) * sdw };
                if rx && sg.dvalid && hd && usize::from(sg.empty) + tail(len) != sdw && usize::from(sg.empty) + tail(len_min) != sdw {
                    self.v("RT-FR-07", format!("rx_st{k}_empty {} does not match the last slot of a Length-{len} TLP", sg.empty));
                }
                let t = st.open.take().expect("open");
                if rx {
                    self.bp_rx(&t);
                    self.rx_eop(&t);
                    self.rx_done.push(t);
                } else {
                    self.tx_eop(&t);
                    self.tx_done.push(t);
                }
            } else if hd && st.got >= len && st.got != 0 {
                self.v("RT-FR-06", format!("{pfx}: all {len} data DWs sent but eop is not asserted"));
            }
        }
        if rx && sops > 3 {
            self.v("RT-FR-09", format!("{sops} sop in one RX cycle (at most three, Tbl 57)"));
        }
        // RT-FR-10: no idle cycle inside a TX TLP while the IP is ready
        if !rx && started_open && !cyc.any_valid() && self.tx_high >= 3 {
            self.v("RT-FR-10", "tx: no valid segment between sop and eop in a cycle with tx_st_ready_o high".into());
        }
        *(if rx { &mut self.rx } else { &mut self.tx }) = st;
    }

    /// RT-BP-02 .. 07: the Bypass receive filter against Appendix D, for a TLP that just completed on the RX interface (before the TLP rules look at it).
    fn bp_rx(&mut self, t: &Tlp) {
        let Some(tr) = self.bp_track.as_mut() else { return };
        for (n, msg) in tr.rx_tlp(&t.hdr, &t.data, None) {
            self.v(bp_rule(n), msg);
        }
    }

    /// The end of an edge in TL Bypass: `serr_out_o`, the status register, the write-back flow (RT-BP-04, 05, 08, 09).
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
                self.v("RT-BP-09", format!("the Power State of the Power Management Control register was written back as D{} through hip_reconfig while the Completion of the Configuration write to it ({:?}) had not been sent: \"The application logic needs to prevent link programming side effects such as writing into low-power states before sending the Completion\"", d & 3, self.pm_pend));
            }
        }
        let (now, lim) = (self.cycle, self.cfg.wb_limit);
        let late: Vec<(u32, u8, u64)> = self.wb_pend.iter().copied().filter(|q| now - q.2 > lim).collect();
        self.wb_pend.retain(|q| now - q.2 <= lim);
        for q in late {
            self.v("RT-BP-08", format!("the byte {:#06x} of the Lite configuration space was written by a forwarded Configuration request at cycle {} and not written back through hip_reconfig (value {:#04x}) within {lim} cycles", q.0, q.2, q.1));
        }
    }

    /// RT-BP-08 / 09: a Configuration write forwarded to the application that targets a register of the Lite space obliges it to write the bytes back through `hip_reconfig` (Tbl 45).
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
        let ty = tlp::typ(t.hdr[0]);
        if ty >> 3 != 0b10 && !t.vf_active && t.func >= self.cfg.funcs.max(1) {
            self.v("RT-VF-03", format!("rx_st_pfnum_o = {} is not an enabled function ({} enabled)", t.func, self.cfg.funcs));
        } else if ty >> 3 != 0b10 && t.vf_active && (!self.cfg.sriov || t.vf_num >= self.vf_en[usize::from(t.func & 7)]) {
            self.v("RT-VF-03", format!("rx_st_vfnum_o = {} of PF {} but {} VF(s) are enabled (SR-IOV {})", t.vf_num, t.func, self.vf_en[usize::from(t.func & 7)], self.cfg.sriov));
        }
        if self.cfg.flr_discard && ty >> 3 != 0b10 {
            let since = if t.vf_active { self.vf_pending.get(&(t.func, t.vf_num)).copied() } else { self.pf_flr_since[usize::from(t.func & 7)] };
            if let Some(c) = since
                && self.cycle - c > FLR_DISCARD_GRACE
            {
                self.v("RT-FL-08", format!("a TLP {:08x?} for function {} (vf_active {} vf {}) was delivered {} cycles after its FLR was signalled and before the application completed it", t.hdr, t.func, t.vf_active, t.vf_num, self.cycle - c));
            }
        }
        if !self.rx_done_all.iter().all(|&d| d) {
            self.v("RT-CR-06", format!("an RX TLP {:08x?} before the RX credit initialisation finished", t.hdr));
        }
        if let Some((c, h, d)) = credit::cost(t.hdr[0], t.data.len().max(usize::from(has_data(t.hdr[0])) * usize::from(tlp::length_dw(t.hdr[0])))) {
            for (k, need) in [(c, i64::from(h)), (credit::PD + c, i64::from(d))] {
                self.rx_used[k] += need;
                if !self.rx_inf[k] && self.rx_used[k] > self.rx_grant[k] {
                    self.v("RT-CR-05", format!("RX TLP {:08x?} overdraws counter {k}: {} used of {} granted", t.hdr, self.rx_used[k], self.rx_grant[k]));
                }
            }
        }
    }

    fn rx_eop(&mut self, t: &Tlp) {
        self.tl_checks(t, true);
        if self.cfg.bp {
            // TL Bypass: every TLP reaches the application, Configuration requests included: it must complete them (3.3.4.1: "Application logic has the responsibility to respond
            // with a Completion TLP with a Completion code of Successful Completion (SC), Unsupported Request (UR), Configuration Request Retry Status (CRS), or Completer Abort (CA)")
            if matches!(tlp::typ(t.hdr[0]), 0b00100 | 0b00101) && t.hdr.len() >= 3 && self.cfg.bp_role != Some(BpRole::Dn) {
                self.cfg_pend.push(((t.hdr[1] >> 16) as u16, (t.hdr[1] >> 8 & 0xff) as u8, self.cycle));
                self.cfg_write_back(t);
            }
            return;
        }
        if has_data(t.hdr[0]) && t.data.len() * 4 > self.cfg_mps() {
            self.v("RT-ID-03", format!("RX payload {} bytes exceeds Max Payload Size {}", t.data.len() * 4, self.cfg_mps()));
        }
        // completions free their tag (the application owns the table; a completion nobody waits for is the application's concern)
        if tlp::typ(t.hdr[0]) == 0b01010 && t.hdr.len() >= 3 {
            let key = tag10(t.hdr[0], t.hdr[2] >> 8);
            if !self.outstanding.contains_key(&key) && self.outstanding.keys().any(|&o| o & 0xff == key & 0xff) {
                self.v("RT-ID-05", format!("a completion with tag {key:#x}: the request in flight has the same low 8 bits but other T9/T8 bits"));
            }
            if self.outstanding.contains_key(&key) {
                if let Some(o) = self.owner.get(&key).copied() {
                    let want = (o.0, o.1, if o.1 { o.2 } else { 0 });
                    let got = (t.func, t.vf_active, if t.vf_active { t.vf_num } else { 0 });
                    if got != want {
                        self.v("RT-VF-04", format!("a completion for tag {key:#x} carries function {got:?}, the request was sent by {want:?}"));
                    }
                }
                let bc = match (t.hdr[1] & 0xfff) as usize { 0 => 4096, n => n };
                if t.data.len() * 4 >= bc + (t.hdr[2] & 3) as usize || !has_data(t.hdr[0]) {
                    self.outstanding.remove(&key);
                    self.owner.remove(&key);
                }
            }
        }
    }

    /// The PCIe Base Specification TLP rules (RT-TL-01..08) on a completed TLP: requests are checked on their own and recorded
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

    fn tx_sop(&mut self, t: &Tlp) {
        // RT-ID-01: the function in the requester / completer ID field (the IP supplies bus and device)
        let id = t.hdr.get(1).copied().unwrap_or(0) >> 16;
        if self.cfg.bp {
            // TL Bypass: the application supplies the whole header ("sent out as-is, without any tracking for completion", 3.3.4.2): no function, VF or Root Port ID rule
            self.cur_fn = (0, false, 0);
            return;
        }
        if self.cfg.rp {
            // RT-RP-01: in Root Port mode the requester / completer ID is 0 (683501 4.3.1.4: the IP translates it to the port's fixed B:D.F)
            if id != 0 {
                self.v("RT-RP-01", format!("tx_st_hdr_i[95:80] = {id:#06x}: in Root Port mode the requester / completer ID field must be 0 (the IP supplies 00:0<port>.0)"));
            }
            self.cur_fn = (0, false, 0);
            return;
        }
        let (func, vfa, vfn) = fn_of_id(id);
        if func >= self.cfg.funcs || (vfa && !self.cfg.sriov) {
            self.v("RT-ID-01", format!("function {func} (vf_active {vfa}) in the header ID field {id:#06x}: {} function(s) enabled, SR-IOV {}", self.cfg.funcs, self.cfg.sriov));
        } else if vfa {
            let (total, enabled) = (self.cfg.vfs[usize::from(func)], self.vf_en[usize::from(func)]);
            if vfn >= total {
                self.v("RT-VF-01", format!("tx_st_hdr_i[95:80] = {id:#06x}: VF {vfn} of PF {func}, which has {total} VF(s)"));
            } else if vfn >= enabled {
                self.v("RT-VF-02", format!("tx_st_hdr_i[95:80] = {id:#06x}: VF {vfn} of PF {func} is not enabled ({enabled} enabled of {total})"));
            }
        }
        self.cur_fn = (func, vfa, vfn);
    }

    fn tx_eop(&mut self, t: &Tlp) {
        let dw0 = t.hdr[0];
        let ty = tlp::typ(dw0);
        let len = usize::from(tlp::length_dw(dw0));
        self.tl_checks(t, false);
        if self.cfg.bp {
            // TL Bypass: the IP checks no TLP and tracks no tag (3.3.4.2; "there is no restriction on the tag allocation since the R-Tile PCIe Hard IP does not do any tag
            // management", 4.3.1.5): only the credits are the IP's concern; a completion answers a Configuration request that was forwarded (RT-BP-01)
            if matches!(ty, 0b01010 | 0b01011) && t.hdr.len() >= 3 {
                let (rid, tag) = ((t.hdr[2] >> 16) as u16, (t.hdr[2] >> 8 & 0xff) as u8);
                if let Some(p) = self.cfg_pend.iter().position(|q| q.0 == rid && q.1 == tag) {
                    self.cfg_pend.remove(p);
                }
                self.pm_pend.retain(|q| !(q.0 == rid && q.1 == tag));
            }
            if !self.app.consume(dw0, t.data.len()) {
                let over: Vec<usize> = (0..6).filter(|&k| !self.app.infinite[k] && self.app.consumed[k] > self.app.granted[k] + self.cfg.credit_slack[usize::from(k >= credit::PD)]).collect();
                if !over.is_empty() {
                    self.v("RT-CR-10", format!("a TLP {:08x?} was sent with counters {over:?} overdrawn (granted {:?}, consumed {:?})", t.hdr, self.app.granted, self.app.consumed));
                }
            }
            return;
        }
        if has_data(dw0) && len * 4 > self.cfg_mps() {
            self.v("RT-ID-03", format!("TX payload {} bytes exceeds Max Payload Size {}", len * 4, self.cfg_mps()));
        }
        if (ty == 0b00000 || ty == 0b00001) && !has_data(dw0) && len * 4 > self.last_cfg.mrrs.max(128) {
            self.v("RT-ID-03", format!("read request of {} bytes exceeds Max Read Request Size {}", len * 4, self.last_cfg.mrrs.max(128)));
        }
        // credits
        if !self.app.consume(dw0, t.data.len()) {
            let over: Vec<usize> = (0..6).filter(|&k| !self.app.infinite[k] && self.app.consumed[k] > self.app.granted[k] + self.cfg.credit_slack[usize::from(k >= credit::PD)]).collect();
            if !over.is_empty() {
                self.v("RT-CR-10", format!("a TLP {:08x?} was sent with counters {over:?} overdrawn (granted {:?}, consumed {:?})", t.hdr, self.app.granted, self.app.consumed));
            }
        }
        self.check_msi(t);
        if self.cfg.rp {
            // RT-RP-02: a Type 0 configuration request is for the bus below the Root Port; RT-RP-03: a memory request is inside the Memory Base / Limit window
            if ty == 0b00100 && t.hdr.len() >= 3 && (t.hdr[2] >> 24) as u8 != self.rp_sec {
                self.v("RT-RP-02", format!("a Type 0 configuration request for bus {} while the Secondary Bus Number is {}", t.hdr[2] >> 24, self.rp_sec));
            }
            if ty == 0b00000 && t.hdr.len() >= 3 {
                let addr = if t.hdr.len() == 4 { u64::from(t.hdr[2]) << 32 | u64::from(t.hdr[3]) } else { u64::from(t.hdr[2]) };
                let (base, limit) = (u64::from(self.rp_mem.0 & 0xfff0) << 16, u64::from(self.rp_mem.1 & 0xfff0) << 16 | 0xf_ffff);
                if addr < base || addr > limit {
                    self.v("RT-RP-03", format!("a memory request for {addr:#x} outside the Root Port's Memory Base / Limit window {base:#x}..{limit:#x}"));
                }
            }
        }
        if credit::class(dw0) == Some(1) && (ty != 0b00100 || self.cfg.rp) {
            let key = tag10(dw0, t.hdr[1] >> 8);
            let wide = bit(dw0, 23) || bit(dw0, 19);
            if wide && !self.last_cfg.ten_bit_tag_en {
                self.v("RT-ID-04", format!("tag {key:#x} uses the 10-bit tag bits while 10-bit tag requests are not enabled (Device Control 2)"));
            }
            self.owner.insert(key, self.cur_fn);
            if self.outstanding.insert(key, 1).is_some() {
                self.v("RT-ID-02", format!("tag {key:#x} reused while its request is outstanding"));
            }
            // the low 8 bits of 8-bit and 10-bit tags must not be shared (683501 4.3.1.5)
            let low = key & 0xff;
            if self.outstanding.keys().any(|&o| o != key && o & 0xff == low && ((o >= 256) != (key >= 256))) {
                self.v("RT-ID-02", format!("tag {key:#x} shares its low 8 bits with an outstanding tag of the other kind"));
            }
        }
    }

    fn cfg_mps(&self) -> usize {
        self.last_cfg.mps.max(128)
    }

    fn check_msi(&mut self, t: &Tlp) {
        let dw0 = t.hdr[0];
        if tlp::typ(dw0) != 0 || tlp::fmt(dw0) & 2 == 0 || t.data.len() != 1 {
            return;
        }
        let c = self.last_cfg.clone();
        let addr = if t.hdr.len() == 4 { u64::from(t.hdr[2]) << 32 | u64::from(t.hdr[3]) } else { u64::from(t.hdr[2]) };
        if c.msi_addr == 0 || addr != c.msi_addr & !3 {
            return;
        }
        if !c.msi_en {
            self.v("RT-IN-05", format!("an MSI write to {addr:#x} while MSI is not enabled"));
        }
        let mask = (1u32 << c.mme) - 1;
        if (t.data[0] ^ u32::from(c.msi_data)) & 0xffff & !mask != 0 {
            self.v("RT-IN-04", format!("an MSI write with data {:#x}: outside the {} vector(s) enabled it differs from the base data {:#x}", t.data[0], 1u32 << c.mme, c.msi_data));
        }
        if ((c.msi_addr >> 32 == 0) != (t.hdr.len() == 3)) || t.data.len() != 1 {
            self.v("RT-IN-03", format!("an MSI write with a {}-DW header although the upper address is {:#x}", t.hdr.len(), c.msi_addr >> 32));
        }
    }

    fn ready(&mut self, s: &Sample) {
        self.last_cfg = s.cfg.clone();
        self.vf_en = s.vf_enabled;
        self.rp_sec = s.rp_sec_bus;
        self.rp_mem = (s.rp_mem_base, s.rp_mem_limit);
        // RT-RD-01: valid drops within 16 cycles of ready falling
        if s.tx_ready {
            self.tx_low = 0;
            self.tx_high += 1;
        } else {
            self.tx_low += 1;
            self.tx_high = 0;
        }
        if s.tx.any_valid() && self.tx_low > 16 {
            self.v("RT-RD-01", format!("a TX segment valid {} cycles after tx_st_ready_o fell (at most 16)", self.tx_low));
        }
        if s.tx_ready && !(s.link_up && s.reset_n) {
            self.v("RT-RD-02", "tx_st_ready_o high while the link is down or the IP is in reset".into());
        }
        // RT-RD-03: rx_st_ready_i is tied high
        if s.reset_n && !s.rx_ready && self.rx_ready_seen {
            self.v("RT-RD-03", "rx_st_ready_i low: it must be tied high (683501 4.3.1.3)".into());
        }
        if s.rx_ready {
            self.rx_ready_seen = true;
        }
    }

    fn rx_credits(&mut self, s: &Sample) {
        for k in 0..6 {
            let init = s.rx_init[k];
            if s.rx_ack[k] && !self.rx_init_prev[k] {
                self.v("RT-CR-01", format!("rx credit counter {k}: init_ack without init"));
            }
            if init && s.rx_ack[k] {
                self.rx_acked[k] = true;
            }
            if s.rx_update[k] {
                if init && !self.rx_acked[k] && !self.rx_ack_prev[k] {
                    self.v("RT-CR-02", format!("rx credit counter {k}: update before init_ack"));
                }
                if init || self.rx_done_all[k] {
                    if s.rx_cnt[k] == 0 && init {
                        self.rx_inf[k] = true;
                    }
                    self.rx_grant[k] += i64::from(s.rx_cnt[k]);
                    self.rx_total[k] += i64::from(s.rx_cnt[k]);
                }
                self.rx_last_update[k] = self.cycle;
            }
            if self.rx_init_prev[k] && !init {
                if self.cycle - self.rx_last_update[k] < INIT_GAP && self.rx_last_update[k] != 0 {
                    self.v("RT-CR-03", format!("rx credit counter {k}: init fell {} cycle(s) after the last update (at least 2 apart)", self.cycle - self.rx_last_update[k]));
                }
                if !self.rx_inf[k] && self.rx_total[k] < self.cfg.min_grant {
                    self.v("RT-CR-04", format!("rx credit counter {k}: only {} credits granted at initialisation (the IP halts below 32)", self.rx_total[k]));
                }
                self.rx_done_all[k] = true;
                self.rx_acked[k] = false;
            }
            self.rx_ack_prev[k] = s.rx_ack[k];
            self.rx_init_prev[k] = init;
        }
    }

    fn tx_credits(&mut self, s: &Sample) {
        for k in 0..6 {
            let init = s.tx_init[k];
            if init && !self.tx_init_prev[k] {
                // a new flow control initialisation (the link came back after a retrain / disable): CREDITS_CONSUMED is "Set to all 0's at interface initialization"
                // (PCIe Base 6.0 2.6.1.1) and the limit restarts from the new grant, so the counts of the previous initialisation must not be added to this one's (RT-CR-10)
                self.app.restart(k);
            }
            if s.tx_ack[k] && !init {
                self.v("RT-CR-09", format!("tx credit counter {k}: init_ack while init is low"));
            }
            if init && s.tx_ack[k] {
                self.tx_acked[k] = true;
            }
            if s.tx_update[k] {
                if init && !self.tx_acked[k] && !self.tx_ack_prev[k] {
                    self.v("RT-CR-07", format!("tx credit counter {k}: update_o before the application's init_ack"));
                }
                self.app.update(k, s.tx_cnt[k], init);
                self.tx_last_update[k] = self.cycle;
            }
            if self.tx_init_prev[k] && !init {
                if self.cycle - self.tx_last_update[k] < INIT_GAP {
                    self.v("RT-CR-08", format!("tx credit counter {k}: init_o fell {} cycle(s) after the last update_o (at least 2 apart)", self.cycle - self.tx_last_update[k]));
                }
                self.tx_acked[k] = false;
            }
            self.tx_ack_prev[k] = s.tx_ack[k];
            self.tx_init_prev[k] = init;
        }
    }

    fn irq(&mut self, s: &Sample) {
        for f in 0..8 {
            let (now, was) = (bit(u32::from(s.app_int), f), bit(u32::from(self.int_prev), f));
            if now != was {
                // RT-IN-01: the previous value must have been held until app_int_ready_o
                if self.int_pending[f as usize] {
                    self.v("RT-IN-01", format!("app_int_i[{f}] changed again before app_int_ready_o[{f}] acknowledged the last value"));
                }
                self.int_pending[f as usize] = true;
                if now && s.cfg.msi_en {
                    self.v("RT-IN-02", format!("legacy INTx for PF {f} requested while MSI is enabled"));
                }
            } else if bit(u32::from(s.app_int_ready), f) && self.int_pending[f as usize] {
                self.int_pending[f as usize] = false;
            }
        }
        self.int_prev = s.app_int;
    }

    /// RT-HP-02, RT-PM-01 / 02, RT-RS-01 / 02, RT-PT-02 / 03 (events of the Root Port's hot plug, power management and reset interfaces and of the PTM interface).
    fn root_port_events(&mut self, s: &Sample) {
        // RT-RS-02 first: a TLP started while a hot reset is in progress is this rule's, whatever else it breaks (the link is down: tx_st_ready_o is low too)
        if s.hot_reset && s.tx.0.iter().any(|g| g.hvalid && g.sop) {
            self.v("RT-RS-02", "a TLP was started on the TX interface while the hot reset requested with app_init_rst_i is in progress".to_string());
        }
        if s.pm_turnoff && self.pm_prev {
            self.v("RT-PM-01", "apps_pm_xmt_turnoff_i held for more than one clock cycle: the request is a single-cycle pulse".to_string());
        }
        if s.pm_turnoff && !self.pm_prev && s.pm_pending {
            self.v("RT-PM-02", "apps_pm_xmt_turnoff_i pulsed again before the previous PME_Turn_Off message was transmitted".to_string());
        }
        self.pm_prev = s.pm_turnoff;
        if s.init_rst && self.rst_prev {
            self.v("RT-RS-01", "app_init_rst_i held for more than one clock cycle: the hot reset request is a single-cycle pulse".to_string());
        }
        self.rst_prev = s.init_rst;
        if s.cmd_pending {
            self.cmd_cnt += 1;
            if self.cmd_cnt == self.cfg.cmd_limit {
                self.v("RT-HP-02", format!("a hot plug command written to Slot Control was not completed by sys_cmd_cpled_int_i within {} cycles", self.cfg.cmd_limit));
            }
        } else {
            self.cmd_cnt = 0;
        }
        if s.ptm_manual && !s.ptm_en {
            self.v("RT-PT-02", "ptm_manual_update_i while PTM Enable of the PTM Control register is clear".to_string());
        }
        // RT-PT-03: between a manual update and clk_updated_o ptm_context_valid_o is low; clk_updated_o is a single-cycle pulse that follows an update
        if s.ptm_manual || (!s.ptm_valid && !s.ptm_updated && self.cfg.ptm) {
            self.ptm_dialog = true;
            self.ptm_age = 0;
        } else if self.ptm_dialog {
            self.ptm_age += 1;
        }
        if self.ptm_dialog && self.ptm_age >= 4 && s.ptm_valid && !s.ptm_updated {
            self.v("RT-PT-03", "ptm_context_valid_o high while a PTM dialog is in progress".to_string());
        }
        if s.ptm_updated {
            if self.ptm_upd_prev || !self.ptm_dialog {
                self.v("RT-PT-03", "clk_updated_o is not a single-cycle pulse that completes a PTM dialog".to_string());
            }
            self.ptm_dialog = false;
        }
        self.ptm_upd_prev = s.ptm_updated;
        if s.ptm_err > self.cfg.ptm_accuracy {
            self.v("RT-PT-04", format!("the PTM master time of the last dialogue is {} ns off the root's (the guide: +-{} ns with a common clock)", s.ptm_err, self.cfg.ptm_accuracy));
        }
    }

    /// RT-HP-01 / RT-AE-01: a hot plug event or an AER root error that raises `irq_status_o` is serviced: the application writes (clears) the Slot Status /
    /// Root Error Status register within `irq_limit` cycles (any accepted `hip_reconfig` write restarts the count `[I]`).
    fn rp_irq(&mut self, s: &Sample) {
        if !self.cfg.rp {
            return;
        }
        let wrote = s.rc_write && !s.rc_wait;
        for (k, rule) in [(0u8, "RT-HP-01"), (1, "RT-AE-01")] {
            let cnt = if k == 0 { &mut self.irq_hp_cnt } else { &mut self.irq_aer_cnt };
            if s.irq_src >> k & 1 == 0 || wrote {
                *cnt = 0;
                continue;
            }
            *cnt += 1;
            if *cnt == self.cfg.irq_limit {
                let what = if k == 0 { "a hot plug event" } else { "an AER root error" };
                self.v(rule, format!("irq_status_o high for {} cycles because of {what} and the application has not written its status register", self.cfg.irq_limit));
            }
        }
    }

    fn reconfig(&mut self, s: &Sample) {
        // the request is accepted in a cycle with read high and waitrequest low
        let accepted = s.rc_read && !s.rc_wait;
        if self.rc_read_prev && self.rc_wait_prev && !s.rc_read {
            self.v("RT-RC-01", "hip_reconfig_read_i dropped while hip_reconfig_waitrequest_o was high: the request must be held until accepted".into());
        }
        if accepted && self.rc_busy && !s.rc_valid {
            self.v("RT-RC-02", "a hip_reconfig read was issued before the data of the previous one was returned (the interface is not pipelined)".into());
        }
        if s.rc_valid {
            if !self.rc_busy {
                self.v("RT-RC-03", "hip_reconfig_readdatavalid_o without an accepted read".into());
            }
            self.rc_busy = false;
        }
        if accepted {
            self.rc_busy = true;
        }
        // RT-RC-04: a write is held until waitrequest is low
        if self.rc_write_prev && self.rc_wait_prev && !s.rc_write {
            self.v("RT-RC-04", "hip_reconfig_write_i dropped while hip_reconfig_waitrequest_o was high: the request must be held until accepted".into());
        }
        self.rc_write_prev = s.rc_write;
        self.rc_read_prev = s.rc_read;
        self.rc_wait_prev = s.rc_wait;
    }

    fn flr(&mut self, s: &Sample) {
        for f in 0..8u8 {
            let i = usize::from(f);
            let (rcvd, done) = (bit(u32::from(s.flr_rcvd), u32::from(f)), bit(u32::from(s.flr_completed), u32::from(f)));
            let was = bit(u32::from(self.flr_prev), u32::from(f));
            if rcvd && !was {
                self.pf_flr_since[i] = Some(self.cycle);
                self.flr_since[i] = Some(self.cycle);
                self.flr_rcvd_since[i] = self.cycle;
                self.flr_open[i] = true;
            }
            if rcvd && self.cycle - self.flr_rcvd_since[i] >= self.cfg.flr_pulse_max {
                self.v("RT-FL-02", format!("flr_rcvd_pf_o[{f}] high for more than {} cycles: it is a pulse", self.cfg.flr_pulse_max));
            }
            if done {
                let first = !was_done(self.flr_done_since[i]);
                if first {
                    self.flr_done_since[i] = self.cycle;
                }
                if self.cycle - self.flr_done_since[i] >= self.cfg.flr_done_max {
                    self.v("RT-FL-03", format!("flr_completed_pf_i[{f}] high for more than {} cycles: a one-cycle pulse", self.cfg.flr_done_max));
                }
                if first && !self.flr_open[i] {
                    self.v("RT-FL-04", format!("flr_completed_pf_i[{f}] without a pending FLR"));
                }
                self.flr_open[i] = false;
                self.pf_flr_since[i] = None;
                self.flr_since[i] = None;
            } else {
                self.flr_done_since[i] = 0;
            }
            if let Some(c) = self.flr_since[i]
                && self.cycle - c > self.cfg.flr_limit
            {
                self.v("RT-FL-01", format!("PF {f} FLR not completed within {} cycles of flr_rcvd_pf_o", self.cfg.flr_limit));
                self.flr_since[i] = None;
            }
        }
        self.flr_prev = s.flr_rcvd;
        // VF FLR: `flr_rcvd_vf_o` is a pulse (one `slow_clk` cycle: at most `flr_pulse_max` of ours) naming the VF; the application answers with a
        // `flr_completed_vf_i` pulse carrying the same numbers within 100 ms
        if s.flr_rcvd_vf {
            let (pf, vf) = (s.flr_rcvd_pf_num, s.flr_rcvd_vf_num);
            self.vf_rcvd_run = if self.vf_rcvd_prev { self.vf_rcvd_run + 1 } else { 1 };
            if self.vf_rcvd_run > self.cfg.flr_pulse_max {
                self.v("RT-FL-05", format!("flr_rcvd_vf_o high for more than {} cycles: it is a pulse", self.cfg.flr_pulse_max));
            }
            if usize::from(pf) >= self.cfg.vfs.len() || vf >= self.cfg.vfs[usize::from(pf)] {
                self.v("RT-FL-05", format!("flr_rcvd_vf_o names VF {vf} of PF {pf}, which does not exist (TotalVFs {:?})", self.cfg.vfs));
            }
            self.vf_pending.entry((pf, vf)).or_insert(self.cycle);
        }
        self.vf_rcvd_prev = s.flr_rcvd_vf;
        if s.flr_completed_vf {
            self.vf_done_run += 1;
            let key = (s.flr_completed_pf_num, s.flr_completed_vf_num);
            if self.vf_done_run == 1 && self.vf_pending.remove(&key).is_none() {
                self.v("RT-FL-07", format!("flr_completed_vf_i for VF {} of PF {}: no FLR of that VF is pending (a pulse carrying the numbers of the VF that was reset)", key.1, key.0));
            }
            if self.vf_done_run > self.cfg.flr_done_max {
                self.v("RT-FL-07", format!("flr_completed_vf_i high for more than {} cycles: a one-cycle pulse of slow_clk", self.cfg.flr_done_max));
            }
        } else {
            self.vf_done_run = 0;
        }
        let limit = self.cfg.flr_limit_vf;
        let late: Vec<(u8, u16)> = self.vf_pending.iter().filter(|(_, c)| self.cycle - **c > limit).map(|(k, _)| *k).collect();
        for k in late {
            self.v("RT-FL-06", format!("VF {} of PF {}: FLR not completed within {limit} cycles of flr_rcvd_vf_o", k.1, k.0));
            self.vf_pending.remove(&k);
        }
    }

    /// The configuration intercept interface (guide 4.3.8 Tbl 72): RT-CI-01..06.
    fn cii(&mut self, s: &Sample) {
        if !self.cfg.cii {
            return;
        }
        let f = (s.cii_first_be, s.cii_func, s.cii_vf_active, s.cii_vf_num, s.cii_wr, s.cii_addr, s.cii_dout);
        if s.cii_req {
            if !self.cii_was_req {
                if self.cii_seen && self.cii_idle < CII_GAP {
                    self.v("RT-CI-06", format!("cii_req_o rose {} cycle(s) after it fell, requests are separated by at least {CII_GAP}", self.cii_idle));
                }
                self.cii_seen = true;
                self.cii_fields = f;
                self.cii_age = 0;
                self.cii_halt_low = 0;
                if s.cii_func >= self.cfg.funcs || (s.cii_vf_active && (!self.cfg.sriov || s.cii_vf_num >= self.cfg.vfs[usize::from(s.cii_func & 7)])) {
                    self.v("RT-CI-03", format!("cii request for function {} vf_active {} VF {}: not a function of the configuration (PFs {}, SR-IOV {})", s.cii_func, s.cii_vf_active, s.cii_vf_num, self.cfg.funcs, self.cfg.sriov));
                }
            } else if f != self.cii_fields {
                self.v("RT-CI-01", format!("the cii_* fields changed while cii_req_o was high: {:x?} -> {f:x?}", self.cii_fields));
            }
            self.cii_age += 1;
            self.cii_halt_low = if s.cii_halt { 0 } else { self.cii_halt_low + 1 };
            self.cii_idle = 0;
        } else {
            if self.cii_was_req && (self.cii_age < CII_MIN || self.cii_halt_low < CII_LAT) {
                self.v("RT-CI-02", format!("cii_req_o fell after {} cycles with cii_halt_i low for the last {} (at least {CII_MIN} and {CII_LAT})", self.cii_age, self.cii_halt_low));
            }
            if f != (0, 0, false, 0, false, 0, 0) {
                self.v("RT-CI-01", format!("cii_* fields {f:x?} not zero while cii_req_o is low"));
            }
            self.cii_idle += 1;
        }
        self.cii_was_req = s.cii_req;
        // (an application that registers its override sees cii_req_o fall a cycle late: two idle cycles of grace)
        if s.cii_override_en && !s.cii_req && self.cii_idle > 2 {
            self.v("RT-CI-05", "cii_override_en_i while cii_req_o is low".into());
        }
        self.cii_halt_run = if s.cii_halt { self.cii_halt_run + 1 } else { 0 };
        if self.cii_halt_run == self.cfg.cii_halt_limit + 1 {
            self.v("RT-CI-04", format!("cii_halt_i held for {} cycles: the configuration request is hung", self.cfg.cii_halt_limit));
        }
    }
}

fn was_done(since: u64) -> bool {
    since != 0
}

/// The 10-bit tag of a request or completion: T9 = DW0 bit 23, T8 = DW0 bit 19, bits 7:0 from the tag field.
pub fn tag10(dw0: u32, dw1_or_2_shifted: u32) -> u16 {
    (u16::from(bit(dw0, 23)) << 9) | (u16::from(bit(dw0, 19)) << 8) | (dw1_or_2_shifted & 0xff) as u16
}
