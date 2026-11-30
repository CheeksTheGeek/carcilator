// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The GDDR6 device: state, the `eval` contract, reset / initialization, CK handling, input timing and the rule plumbing.
//! Command execution is in `exec.rs`, the WCK / data path in `lane.rs`, training in `train.rs`.

use crate::command::WKind;
use crate::config::{CheckMode, Config};
use crate::memory::Memory;
use crate::mr::ModeRegisters;
use crate::pins::{Bits, ChOut, PinsIn, PinsOut};
use crate::rules::{Rule, Violation};
use crate::timing::Timings;
use std::collections::VecDeque;

/// One CK edge's worth of CA pins of a channel.
#[derive(Clone, Copy, Debug, Default)]
pub struct Frame {
    pub ca: u16,
    pub ca_unk: u16,
    pub cabi_n: Option<bool>,
    pub cke: Option<bool>,
    pub t: u64,
}

/// Bank state (JESD250D §7.23 Table 51).
#[derive(Clone, Copy, Debug, Default)]
pub struct Bank {
    pub open: bool,
    pub row: u32,
    pub last_act: Option<u64>,
    /// Cycle of the last explicit PRECHARGE.
    pub last_pre: Option<u64>,
    /// Cycle from which the bank is idle again (precharge complete); None = no precharge pending.
    pub idle_at: Option<u64>,
    /// Cycle at which an auto precharge starts (the bank is still counted open until then).
    pub ap_at: Option<u64>,
    pub last_rd: Option<u64>,
    /// Cycle of the last WRITE command to the bank.
    pub last_wr: Option<u64>,
    pub last_wr_masked: bool,
    /// Cycle until which a refresh blocks the bank (exclusive).
    pub ref_until: Option<u64>,
    /// tRCD was violated since the activation: reads return X.
    pub tainted: bool,
    pub last_ref_ps: Option<u64>,
}

/// Channel power / refresh mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Normal,
    PowerDown { active: bool },
    SelfRefresh { hib: bool },
}

/// A pending write burst (all enabled lanes).
#[derive(Clone, Debug)]
pub struct WrBurst {
    pub id: u64,
    pub kind: WKind,
    pub training: bool,
    pub bank: u8,
    pub row: u32,
    pub col: u16,
    pub ap: bool,
    pub ce: bool,
    pub cmd_cycle: u64,
    pub t_cmd: u64,
    pub start_ps: u64,
    /// Beat masks collected from the mask cycles: bit n = beat n inhibited, per byte lane.
    pub mask: [u16; 2],
    pub mask_cycles_left: u32,
    pub mask_got: u32,
    pub tainted: bool,
    pub lanes: [LaneWr; 2],
}

#[derive(Clone, Debug, Default)]
pub struct LaneWr {
    pub active: bool,
    pub origin: u64,
    pub taken: u8,
    pub samples: Vec<(u64, u8)>,
    pub resolved: u8,
    pub dq: [u8; 16],
    pub dq_unk: [u8; 16],
    pub dbi: [bool; 16],
    pub dbi_unk: [bool; 16],
    pub eye_hit: bool,
    pub done: bool,
}

/// A pending read burst of one lane.
#[derive(Clone, Debug)]
pub struct RdLane {
    pub start_ps: u64,
    pub dq: [u8; 16],
    pub unk: [u8; 16],
    /// DBI_n level per beat; None = X.
    pub dbi: [Option<bool>; 16],
    pub drive_dbi: bool,
    pub beat: u8,
}

/// A pending EDC burst of one lane (CRC data).
#[derive(Clone, Debug)]
pub struct EdcLane {
    pub start_ps: u64,
    pub bits: [Option<bool>; 16],
    pub k: u8,
}

/// WCK lane state: one WCK pair, the byte it clocks.
#[derive(Clone, Debug, Default)]
pub struct Lane {
    pub enabled: bool,
    pub wck: Option<bool>,
    pub wck90: Option<bool>,
    pub rise_count: u64,
    /// Time of the latest divided-WCK rising edge (every `ratio`-th rising crossing).
    pub div_edge_ps: Option<u64>,
    pub last_rise_ps: Option<u64>,
    /// The WCK period disagreed with MR10 OP9 (tWCK(ratio)) and was reported; cleared when the period matches again.
    pub ratio_bad: bool,
    pub last_event_ps: Option<u64>,
    /// Time since which WCK has been static (no crossing); None while toggling.
    pub static_since: Option<u64>,
    pub ui_cnt: u64,
    pub rd: VecDeque<RdLane>,
    pub edc: VecDeque<EdcLane>,
    pub out_dq: u8,
    pub out_dq_unk: u8,
    pub out_dq_oe: bool,
    pub out_dbi: Option<bool>,
    pub out_dbi_oe: bool,
    pub out_edc: Option<bool>,
    pub out_edc_oe: bool,
    /// The read burst of this lane ended; drive '1' for one more UI then release.
    pub post: bool,
    /// CA / WCK2CK training outputs hold until changed.
    pub force_out: bool,
    pub pd_bit: Option<bool>,
    pub div_phase: u64,
    pub drive_until_ps: u64,
    pub reset_div: bool,
    pub restart_ps: Option<u64>,
    pub eps: Option<i64>,
    pub sync_eps: i64,
    pub post_until: u64,
    pub info_dq: Option<u8>,
    pub grid: Option<u64>,
    pub stopped_ok: bool,
}

/// Read FIFO of one channel (training, depth 6, JESD250D §5.4).
#[derive(Clone, Debug)]
pub struct Fifo {
    pub dq: [[[u8; 16]; 2]; 6],
    pub dbi: [[[bool; 16]; 2]; 6],
    pub edc: [[[bool; 16]; 2]; 6],
    pub loaded: [bool; 6],
    pub wptr: usize,
    pub rptr: usize,
    /// LDFF scratch (D[9:0] per burst position).
    pub scratch: [u16; 16],
    pub scratch_seen: u16,
    /// Stages loaded by LDFF15 / WRTR and not yet read by RDTR.
    pub dirty: u32,
    pub last_ldff: Option<(u64, u8)>,
}

impl Default for Fifo {
    fn default() -> Self {
        Fifo {
            dq: [[[0; 16]; 2]; 6],
            dbi: [[[true; 16]; 2]; 6],
            edc: [[[false; 16]; 2]; 6],
            loaded: [false; 6],
            wptr: 0,
            rptr: 0,
            scratch: [0; 16],
            scratch_seen: 0,
            dirty: 0,
            last_ldff: None,
        }
    }
}

/// One channel.
#[derive(Clone, Debug)]
pub struct Channel {
    pub mr: ModeRegisters,
    pub banks: [Bank; 16],
    pub mode: Mode,
    pub cke_prev: bool,
    pub r_frame: Option<Frame>,
    pub cke_change_ps: u64,
    pub cke_level_since: [u64; 2],
    pub last_ca_change_ps: u64,
    pub hold_until_ps: u64,
    // sequencing
    pub last_act_any: Option<u64>,
    pub last_act_bg: [Option<u64>; 4],
    pub act_hist: VecDeque<u64>,
    pub last_col: Option<(u64, u8, bool, bool)>,
    pub last_rd: Option<u64>,
    pub last_wr: Option<(u64, u8)>,
    pub last_pre_any: Option<u64>,
    pub last_mrs: Option<u64>,
    pub last_mrs_reg: u8,
    pub last_cmd_nonnop: Option<u64>,
    pub last_refab: Option<u64>,
    pub last_refab_ps: Option<u64>,
    pub refab_hist: VecDeque<u64>,
    pub last_pb: Option<u64>,
    pub ref_busy_until: Option<u64>,
    pub ref_busy_pb_until: Option<u64>,
    pub ko_until: Option<u64>,
    pub used_pb: bool,
    pub pb_mask: u16,
    pub pb_p2b: bool,
    pub pb_sets: u64,
    pub rd_end: u64,
    pub wr_end: u64,
    pub wr_data_end: u64,
    pub pde_cycle: Option<u64>,
    pub pde_ps: u64,
    pub sre_cycle: Option<u64>,
    pub sre_ps: u64,
    pub exit_cycle: Option<(u64, bool)>,
    pub hib_exit_ps: Option<u64>,
    /// Hibernate self refresh exit sequence: CKE_n has been pulled LOW (waiting for it to go HIGH again after tXHP).
    pub hib_low: bool,
    /// Time CKE_n went HIGH again after the hibernate exit pulse: the channel is in self refresh for at least tXSH from here.
    pub hib_rehigh_ps: Option<u64>,
    // initialization
    pub n_refab_init: u32,
    pub mrs_since_reset: u32,
    pub first_cmd_cycle: Option<u64>,
    pub first_ck_cycle: Option<u64>,
    // WCK2CK
    pub wck2ck_in: bool,
    pub synced: bool,
    pub sync_eps_ps: i64,
    pub train_mrs_ps: u64,
    pub train_wck_static_ok: bool,
    pub train_pll_reset_cycle: Option<u64>,
    pub train_restart_checked: bool,
    pub pll_toggle_cycle: Option<u64>,
    // training
    pub cadt: u32,
    pub fifo: Fifo,
    pub wr_bursts: Vec<WrBurst>,
    pub next_burst_id: u64,
    pub mask_pending: Option<u64>,
    pub ca_busy_until: u64,
    pub mrs_mod_until: u64,
    pub temp_readout_ok_ps: u64,
    pub rd_bus_end: u64,
    pub raw: Option<(Frame, Frame)>,
    pub last_wrtr: Option<u64>,
    pub last_rdtr: Option<u64>,
}

impl Channel {
    fn new() -> Channel {
        Channel {
            mr: ModeRegisters::default(),
            banks: [Bank::default(); 16],
            mode: Mode::Normal,
            cke_prev: false,
            r_frame: None,
            cke_change_ps: 0,
            cke_level_since: [0; 2],
            last_ca_change_ps: 0,
            hold_until_ps: 0,
            last_act_any: None,
            last_act_bg: [None; 4],
            act_hist: VecDeque::new(),
            last_col: None,
            last_rd: None,
            last_wr: None,
            last_pre_any: None,
            last_mrs: None,
            last_mrs_reg: 0,
            last_cmd_nonnop: None,
            last_refab: None,
            last_refab_ps: None,
            refab_hist: VecDeque::new(),
            last_pb: None,
            ref_busy_until: None,
            ref_busy_pb_until: None,
            ko_until: None,
            used_pb: false,
            pb_mask: 0,
            pb_p2b: false,
            pb_sets: 0,
            rd_end: 0,
            wr_end: 0,
            wr_data_end: 0,
            pde_cycle: None,
            pde_ps: 0,
            sre_cycle: None,
            sre_ps: 0,
            exit_cycle: None,
            hib_exit_ps: None,
            hib_low: false,
            hib_rehigh_ps: None,
            n_refab_init: 0,
            mrs_since_reset: 0,
            first_cmd_cycle: None,
            first_ck_cycle: None,
            wck2ck_in: false,
            synced: false,
            sync_eps_ps: 0,
            train_mrs_ps: 0,
            train_wck_static_ok: false,
            train_pll_reset_cycle: None,
            train_restart_checked: true,
            pll_toggle_cycle: None,
            cadt: 0,
            fifo: Fifo::default(),
            wr_bursts: Vec::new(),
            next_burst_id: 0,
            mask_pending: None,
            ca_busy_until: 0,
            mrs_mod_until: 0,
            temp_readout_ok_ps: 0,
            rd_bus_end: 0,
            raw: None,
            last_wrtr: None,
            last_rdtr: None,
        }
    }
}

/// Device-level reset and configuration state.
#[derive(Clone, Debug)]
pub struct ResetState {
    pub in_reset: bool,
    pub seen_first: bool,
    pub first_t: u64,
    pub low_since: u64,
    pub rise_ps: Option<u64>,
    pub first_reset: bool,
    pub strap_change_ps: u64,
    pub straps: Straps,
    pub straps_checked_ath: bool,
    pub ck_started: bool,
}

/// Configuration straps latched at the RESET_n rising edge (JESD250D §3.1 step 5).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Straps {
    pub x8: bool,
    pub pc_mode: bool,
    /// CK termination code CA[5:4] per channel; CA termination: CA[1:0]_A, CA[3:2]_B.
    pub ck_term: [u8; 2],
    pub ca_term: [u8; 2],
}

/// The device.
pub struct Device {
    pub(crate) cfg: Config,
    pub(crate) tim: Timings,
    pub(crate) tim0: Timings,
    pub(crate) t_now: u64,
    pub(crate) cycle: u64,
    pub(crate) rst: ResetState,
    pub(crate) ck: Option<bool>,
    pub(crate) last_rise_ps: Option<u64>,
    pub(crate) last_fall_ps: Option<u64>,
    pub(crate) ck_run: u64,
    pub(crate) ch: [Channel; 2],
    pub(crate) lanes: [[Lane; 2]; 2],
    pub(crate) mem: [Memory; 2],
    pub(crate) hist: [VecDeque<(u64, Bits, Bits)>; 2],
    pub(crate) last_in: PinsIn,
    pub(crate) out: PinsOut,
    pub(crate) viols: Vec<Violation>,
    pub(crate) fatal: Option<Violation>,
    pub(crate) trace: Vec<String>,
    pub(crate) tracing: bool,
    pub(crate) det_crc: u64,
}

/// A literal limit of the checker, offset by the mutation hook (feature `mutation`, see mutation.rs); the value itself otherwise.
#[cfg_attr(not(feature = "mutation"), allow(unused_variables))] // `key` only names the literal for the mutation runner
pub(crate) fn lit(key: &str, v: i64) -> i64 {
    #[cfg(feature = "mutation")]
    {
        v + crate::mutation::lit_delta(key)
    }
    #[cfg(not(feature = "mutation"))]
    {
        v
    }
}

impl Device {
    pub fn new(cfg: Config) -> Device {
        let tim = Timings::resolve_checker(&cfg);
        let tim0 = Timings::resolve(&cfg);
        let u = cfg.options.uninit;
        let mut d = Device {
            cfg,
            tim,
            tim0,
            t_now: 0,
            cycle: 0,
            rst: ResetState {
                in_reset: true,
                seen_first: false,
                first_t: 0,
                low_since: 0,
                rise_ps: None,
                first_reset: true,
                strap_change_ps: 0,
                straps: Straps::default(),
                straps_checked_ath: true,
                ck_started: false,
            },
            ck: None,
            last_rise_ps: None,
            last_fall_ps: None,
            ck_run: 0,
            ch: [Channel::new(), Channel::new()],
            lanes: Default::default(),
            mem: [Memory::new(u), Memory::new(u)],
            hist: [VecDeque::new(), VecDeque::new()],
            last_in: PinsIn::default(),
            out: PinsOut::default(),
            viols: Vec::new(),
            fatal: None,
            trace: Vec::new(),
            tracing: false,
            det_crc: 0,
        };
        d.set_lanes_enabled();
        d
    }

    pub fn config(&self) -> &Config {
        &self.cfg
    }
    /// The pristine timings (the checker uses its own copy: see `mutation`).
    pub fn timings(&self) -> &Timings {
        &self.tim0
    }
    pub fn mode_registers(&self, ch: usize) -> &ModeRegisters {
        &self.ch[ch].mr
    }
    pub fn straps(&self) -> Straps {
        self.rst.straps
    }
    pub fn cycle(&self) -> u64 {
        self.cycle
    }
    pub fn violations(&self) -> &[Violation] {
        &self.viols
    }
    pub fn take_violations(&mut self) -> Vec<Violation> {
        std::mem::take(&mut self.viols)
    }
    pub fn fatal(&self) -> Option<&Violation> {
        self.fatal.as_ref()
    }
    pub fn memory(&self, ch: usize) -> &Memory {
        &self.mem[ch]
    }
    pub fn memory_mut(&mut self, ch: usize) -> &mut Memory {
        &mut self.mem[ch]
    }
    pub fn bank(&self, ch: usize, bank: usize) -> &Bank {
        &self.ch[ch].banks[bank]
    }
    pub fn mode(&self, ch: usize) -> Mode {
        self.ch[ch].mode
    }
    pub fn wck2ck_synced(&self, ch: usize) -> bool {
        self.ch[ch].synced
    }
    /// Errors the device itself reports through EDC (the controller compares CRCs): counted, not violations.
    pub fn detected_crc(&self) -> u64 {
        self.det_crc
    }
    pub fn enable_trace(&mut self) {
        self.tracing = true;
    }
    pub fn take_trace(&mut self) -> Vec<String> {
        std::mem::take(&mut self.trace)
    }
    pub fn set_wck2dqi_ps(&mut self, ps: i32) {
        self.cfg.options.wck2dqi_ps = ps;
    }
    pub fn set_wck2ckpin_ps(&mut self, ps: i32) {
        self.cfg.options.wck2ckpin_ps = ps;
    }

    pub(crate) fn tr(&mut self, s: String) {
        if self.tracing {
            self.trace.push(format!("{} ps c{} {}", self.t_now, self.cycle, s));
        }
    }

    pub(crate) fn set_lanes_enabled(&mut self) {
        let x8 = self.rst.straps.x8;
        for c in 0..2 {
            for b in 0..2 {
                self.lanes[c][b].enabled = !x8 || b == c;
                self.lanes[c][b].div_phase = ((self.cfg.options.wck_div_init >> (2 * (2 * c + b))) & 3) as u64;
            }
        }
    }

    /// Report a violation of `rule` on channel `ch`.
    pub(crate) fn viol(&mut self, ch: usize, rule: Rule, detail: impl Into<String>) {
        let v = Violation { rule, t_ps: self.t_now, cycle: self.cycle, ch: ch as u8, detail: detail.into() };
        match self.cfg.options.check {
            CheckMode::Panic => panic!("{v}"),
            CheckMode::Strict => {
                if self.fatal.is_none() {
                    self.fatal = Some(v.clone());
                }
            }
            CheckMode::Report => {}
        }
        self.viols.push(v);
    }

    /// Spacing check in whole clocks: `now >= since + nck` else violation. `nck` is the checker's limit (mutated under the `mutation` feature).
    pub(crate) fn need(&mut self, ch: usize, rule: Rule, since: Option<u64>, nck: u32, what: &str) {
        #[cfg(feature = "mutation")]
        let nck = ((nck as i64) + crate::mutation::rule_delta(rule.name())).max(0) as u32;
        if let Some(s) = since
            && self.cycle < s + nck as u64
        {
            self.viol(ch, rule, format!("{what}: {} clocks after the reference, {} required", self.cycle - s, nck));
        }
    }

    /// Like `need` but the limit is a ps duration since a ps timestamp.
    pub(crate) fn need_ps(&mut self, ch: usize, rule: Rule, since_ps: Option<u64>, ps: u64, what: &str) {
        #[cfg(feature = "mutation")]
        let ps = ((ps as i64) + crate::mutation::rule_delta(rule.name()) * self.tck() as i64).max(0) as u64;
        if let Some(s) = since_ps
            && self.t_now < s + ps
        {
            self.viol(ch, rule, format!("{what}: {} ps after the reference, {} ps required", self.t_now - s, ps));
        }
    }

    pub(crate) fn tck(&self) -> u64 {
        self.cfg.tck_ps as u64
    }
    pub(crate) fn ui(&self) -> u64 {
        self.cfg.tck_ps as u64 / 8
    }

    // ------------------------------------------------------------------------------------------------------------------------------
    // eval

    /// Evaluate the device at time `t_ps` with the pins `p` (JESD250D; docs/design/gddr6.md G2): call on every input change.
    pub fn eval(&mut self, t_ps: u64, p: &PinsIn) -> PinsOut {
        assert!(t_ps >= self.t_now, "gddr6: time went backwards: {} < {}", t_ps, self.t_now);
        self.t_now = t_ps;
        self.reset_logic(p);
        if !self.rst.in_reset {
            self.track_inputs(p);
            self.clock(p);
            self.lanes_eval(p);
            self.lazy_checks();
        }
        self.last_in = *p;
        self.compose_out();
        self.out
    }

    fn reset_logic(&mut self, p: &PinsIn) {
        let t = self.t_now;
        let r = p.reset_n.level();
        if !self.rst.seen_first {
            self.rst.seen_first = true;
            self.rst.first_t = t;
            self.rst.low_since = t;
            self.rst.strap_change_ps = t;
        }
        // strap pins stability tracking (CA[6:0] and EDC of both channels)
        for c in 0..2 {
            let (a, b) = (&p.ch[c], &self.last_in.ch[c]);
            if a.ca.diff(&b.ca, 0x7F) != 0 || a.edc.diff(&b.edc, 3) != 0 {
                if !self.rst.in_reset && self.rst.rise_ps.is_some_and(|rp| t < rp + self.tim.ps("tATH")) && !self.rst.straps_checked_ath {
                    self.viol(c, Rule::tATH, "CA[6:0] / EDC changed within tATH after RESET_n rising");
                }
                self.rst.strap_change_ps = t;
            }
        }
        match r {
            Some(false) => {
                if !self.rst.in_reset {
                    // entering reset: everything is lost except the array
                    self.rst.in_reset = true;
                    self.rst.low_since = t;
                    self.rst.rise_ps = None;
                    self.rst.first_reset = false;
                    self.reset_state();
                }
            }
            Some(true) => {
                if self.rst.in_reset {
                    self.rst_rise(p);
                }
            }
            None => {
                if !self.rst.in_reset || self.last_in.reset_n.level().is_some() {
                    self.viol(0, Rule::x_clock, "RESET_n is X/Z");
                }
            }
        }
    }

    fn reset_state(&mut self) {
        let straps = self.rst.straps;
        self.ch = [Channel::new(), Channel::new()];
        self.lanes = Default::default();
        self.set_lanes_enabled();
        self.rst.straps = straps;
        self.ck = None;
        self.last_rise_ps = None;
        self.last_fall_ps = None;
        self.ck_run = 0;
        self.cycle = 0;
        self.hist = [VecDeque::new(), VecDeque::new()];
        self.out = PinsOut::default();
        self.rst.ck_started = false;
    }

    fn rst_rise(&mut self, p: &PinsIn) {
        let t = self.t_now;
        // reset low time
        let low = t - self.rst.low_since;
        if self.rst.first_reset {
            let need = self.cfg.options.init1_ps;
            if low < need {
                self.viol(0, Rule::tINIT1, format!("RESET_n low {low} ps at power-up, {need} ps required"));
            }
        } else {
            let need = self.tim.ps("tRES");
            if low < need {
                self.viol(0, Rule::tRES, format!("RESET_n low {low} ps with stable power, {need} ps required"));
            }
        }
        // straps
        let mut s = Straps::default();
        let (a, b) = (&p.ch[0], &p.ch[1]);
        let tats = self.tim.ps("tATS");
        if t < self.rst.strap_change_ps + tats {
            self.viol(0, Rule::tATS, format!("CA[6:0] / EDC changed {} ps before RESET_n rising, tATS = {tats} ps", t - self.rst.strap_change_ps));
        }
        match (a.ca.get(6), b.ca.get(6)) {
            (Some(x), Some(y)) if x == y => s.pc_mode = !x,
            _ => self.viol(0, Rule::init_order, "CA6 of channels A and B must both be driven HIGH (2 channel) or LOW (pseudo-channel) at RESET_n rising"),
        }
        match (a.edc.get(1), b.edc.get(0)) {
            (Some(x), Some(y)) if x == y => s.x8 = !x,
            _ => self.viol(0, Rule::init_order, "EDC1_A and EDC0_B must both be driven HIGH (x16) or LOW (x8) at RESET_n rising"),
        }
        s.ck_term = [(a.ca.val >> 4 & 3) as u8, (b.ca.val >> 4 & 3) as u8];
        s.ca_term = [(a.ca.val & 3) as u8, (b.ca.val >> 2 & 3) as u8];
        self.rst.straps = s;
        self.set_lanes_enabled();
        self.rst.in_reset = false;
        self.rst.rise_ps = Some(t);
        self.rst.straps_checked_ath = false;
        self.tr(format!("RESET_n rising: x8={} pc={}", s.x8, s.pc_mode));
        for c in 0..2 {
            self.ch[c].cke_level_since = [t; 2];
            self.ch[c].cke_prev = true;
        }
    }

    /// CA / CKE_n input timing tracking (tAS, tAH reference, tATH window end).
    fn track_inputs(&mut self, p: &PinsIn) {
        let t = self.t_now;
        if let Some(rp) = self.rst.rise_ps
            && !self.rst.straps_checked_ath
            && t >= rp + self.tim.ps("tATH")
        {
            self.rst.straps_checked_ath = true;
        }
        for c in 0..2 {
            let (a, b) = (&p.ch[c], &self.last_in.ch[c].clone());
            let changed = a.ca.diff(&b.ca, 0x7FF) != 0 || a.cabi_n != b.cabi_n || a.cke_n != b.cke_n;
            if changed {
                if t < self.ch[c].hold_until_ps {
                    let tah = self.tim.ps("tAH");
                    self.viol(c, Rule::tAH, format!("CA/CABI_n/CKE_n changed {} ps after the CK edge, tAH = {tah} ps", t + tah - self.ch[c].hold_until_ps));
                }
                self.ch[c].last_ca_change_ps = t;
            }
            // CKE_n pulse tracking
            if a.cke_n.level() != b.cke_n.level() && let Some(l) = a.cke_n.level() {
                let idx = l as usize;
                self.ch[c].cke_level_since[idx] = t;
            }
        }
        // DQ / DBI history for write sampling (the device's own drive is reflected on the net and recorded too)
        for c in 0..2 {
            let (a, b) = (&p.ch[c], &self.last_in.ch[c]);
            if a.dq != b.dq || a.dbi_n != b.dbi_n || self.hist[c].is_empty() {
                self.hist[c].push_back((t, a.dq, a.dbi_n));
                while self.hist[c].len() > 256 {
                    self.hist[c].pop_front();
                }
            }
        }
    }

    fn clock(&mut self, p: &PinsIn) {
        let (ct, cc) = (p.ck_t.level(), p.ck_c.level());
        let state = match (ct, cc) {
            (Some(a), Some(b)) if a != b => Some(a),
            (Some(_), Some(_)) => return,
            _ => {
                if self.ck.is_some() {
                    self.viol(0, Rule::x_clock, "CK_t / CK_c unknown");
                }
                return;
            }
        };
        if self.ck == state {
            return;
        }
        let prev = self.ck;
        self.ck = state;
        let Some(high) = state else { return };
        if prev.is_none() {
            return;
        }
        if high {
            self.ck_rise(p);
        } else {
            self.ck_fall(p);
        }
    }

    fn ck_rise(&mut self, p: &PinsIn) {
        let t = self.t_now;
        if let Some(lr) = self.last_rise_ps {
            let period = t - lr;
            let both_sr = self.ch.iter().all(|c| matches!(c.mode, Mode::SelfRefresh { .. }));
            if period > 4 * self.tck() {
                // CK may only stop in self refresh (after tCKSRE, both channels)
                for c in 0..2 {
                    // CK must keep running tCKSRE clocks after SRE entry: the last edge before the stop is cycle `self.cycle`
                    if let Mode::SelfRefresh { .. } = self.ch[c].mode {
                        let sre = self.ch[c].sre_cycle;
                        let n = self.tim.nck("tCKSRE");
                        self.need(c, Rule::tCKSRE, sre, n, "SRE to CK stop");
                    }
                }
                let ok = both_sr || self.ch.iter().any(|c| c.hib_exit_ps.is_some());
                if !ok && self.cycle >= self.tim.nck("tINIT3") as u64 {
                    self.viol(0, Rule::init_no_clock, format!("CK stopped for {period} ps outside self refresh"));
                }
                self.ck_run = 0;
            } else {
                let min = self.tim.ps("tCK");
                if period * 1000 < min * 980 {
                    self.viol(0, Rule::tCK_min, format!("CK period {period} ps < tCK(min) {min} ps"));
                }
            }
        }
        if !self.rst.ck_started {
            self.rst.ck_started = true;
            let need = self.cfg.options.init2_ps;
            if let Some(rp) = self.rst.rise_ps
                && t < rp + need
            {
                self.viol(0, Rule::tINIT2, format!("CK started {} ps after RESET_n rising, tINIT2 = {need} ps", t - rp));
            }
            for c in 0..2 {
                self.ch[c].first_ck_cycle = Some(self.cycle + 1);
            }
        }
        // tCL: low width = rise - last fall
        if let Some(lf) = self.last_fall_ps {
            let w = t - lf;
            let tck = self.tck();
            if let Some(lr) = self.last_rise_ps && t - lr <= 4 * tck {
                let tcl = self.tim.row("tCL").and_then(|r| r.min).map_or(0, |x| x.ps);
                if tcl > 0 && w < tcl {
                    self.viol(0, Rule::tCL, format!("CK low {w} ps < tCL(min) {tcl} ps"));
                }
                if let Some(m) = self.tim.row("tCL").and_then(|r| r.max)
                    && w > m.ps
                {
                    self.viol(0, Rule::tCL, format!("CK low {w} ps > tCL(max) {} ps", m.ps));
                }
            }
        }
        self.last_rise_ps = Some(t);
        self.cycle += 1;
        self.ck_run += 1;
        for c in 0..2 {
            let a = &p.ch[c];
            let fr = Frame {
                ca: a.ca.val as u16 & 0x7FF,
                ca_unk: a.ca.unk as u16 & 0x7FF,
                cabi_n: a.cabi_n.level(),
                cke: a.cke_n.level(),
                t,
            };
            // setup
            let tas = self.tim.ps("tAS");
            let since = t - self.ch[c].last_ca_change_ps;
            if self.cycle > 1 && since < tas && !matches!(self.ch[c].mode, Mode::SelfRefresh { .. }) {
                self.viol(c, Rule::tAS, format!("CA/CKE_n changed {since} ps before the CK rising edge, tAS = {tas} ps"));
            }
            self.ch[c].hold_until_ps = t + self.tim.ps("tAH");
            self.ch[c].r_frame = Some(fr);
        }
        // WCK2CK phase detector (training outputs)
        self.phase_detector_at_ck();
    }

    fn ck_fall(&mut self, p: &PinsIn) {
        let t = self.t_now;
        if let Some(lr) = self.last_rise_ps {
            let w = t - lr;
            let tch = self.tim.row("tCH").and_then(|r| r.min).map_or(0, |x| x.ps);
            if tch > 0 && w < tch {
                self.viol(0, Rule::tCH, format!("CK high {w} ps < tCH(min) {tch} ps"));
            }
            if let Some(m) = self.tim.row("tCH").and_then(|r| r.max)
                && w > m.ps
                && w <= 4 * self.tck()
            {
                self.viol(0, Rule::tCH, format!("CK high {w} ps > tCH(max) {} ps", m.ps));
            }
        }
        self.last_fall_ps = Some(t);
        for c in 0..2 {
            let a = &p.ch[c];
            let fr = Frame {
                ca: a.ca.val as u16 & 0x7FF,
                ca_unk: a.ca.unk as u16 & 0x7FF,
                cabi_n: a.cabi_n.level(),
                cke: a.cke_n.level(),
                t,
            };
            let tas = self.tim.ps("tAS");
            let since = t - self.ch[c].last_ca_change_ps;
            if since < tas && !matches!(self.ch[c].mode, Mode::SelfRefresh { .. }) {
                self.viol(c, Rule::tAS, format!("CA changed {since} ps before the CK falling edge, tAS = {tas} ps"));
            }
            self.ch[c].hold_until_ps = t + self.tim.ps("tAH");
            let Some(r) = self.ch[c].r_frame.take() else { continue };
            self.process_cycle(c, r, fr);
        }
    }

    fn compose_out(&mut self) {
        for c in 0..2 {
            let mut o = ChOut::default();
            for b in 0..2 {
                let l = &self.lanes[c][b];
                let m = 0xFFu32 << (8 * b);
                if l.out_dq_oe {
                    o.dq_oe |= m;
                    o.dq.val |= (l.out_dq as u32) << (8 * b);
                    o.dq.unk |= (l.out_dq_unk as u32) << (8 * b);
                }
                if l.out_dbi_oe {
                    o.dbi_oe |= 1 << b;
                    match l.out_dbi {
                        Some(v) => o.dbi_n.val |= (v as u32) << b,
                        None => o.dbi_n.unk |= 1 << b,
                    }
                }
                if l.out_edc_oe {
                    o.edc_oe |= 1 << b;
                    match l.out_edc {
                        Some(v) => o.edc.val |= (v as u32) << b,
                        None => o.edc.unk |= 1 << b,
                    }
                }
            }
            self.out.ch[c] = o;
        }
    }

    /// Checks that need no command: refresh debt, burst timeouts, power-down limits.
    fn lazy_checks(&mut self) {
        let t = self.t_now;
        let trefi = self.tim.max("tREFI").ps;
        for c in 0..2 {
            if !matches!(self.ch[c].mode, Mode::Normal) || self.cycle < self.tim.nck("tINIT3") as u64 {
                continue;
            }
            if (self.ch[c].n_refab_init as i64) < lit("init_refabs", 2) {
                continue;
            }
            // 9 x tREFI between REFab (or per-bank refresh of each bank)
            let limit = lit("refi_postpone_mult", 9) as u64 * trefi;
            let stale = if self.ch[c].used_pb {
                self.ch[c].banks.iter().filter_map(|b| b.last_ref_ps).min().filter(|_| self.ch[c].banks.iter().all(|b| b.last_ref_ps.is_some()))
            } else {
                self.ch[c].last_refab_ps
            };
            if let Some(s) = stale
                && t > s + limit
            {
                self.viol(c, Rule::tREFI_postpone, format!("{} ps since the last refresh, 9 x tREFI = {limit} ps", t - s));
                // report once per interval
                if self.ch[c].used_pb {
                    for b in self.ch[c].banks.iter_mut() {
                        b.last_ref_ps = Some(t);
                    }
                } else {
                    self.ch[c].last_refab_ps = Some(t);
                }
            }
            if self.ch[c].used_pb
                && let Some(s) = self.ch[c].last_refab_ps
            {
                let ab = self.tim.max("tABREF").ps;
                if t > s + ab {
                    self.viol(c, Rule::tABREF, format!("{} ps since the last REFab while per-bank refresh is used, tABREF = {ab} ps", t - s));
                    self.ch[c].last_refab_ps = Some(t);
                }
            }
        }
        // a row may stay active at most 9 x tREFI (Table 73 tRAS max)
        let max_cyc = lit("ras_max_mult", 9) as u64 * trefi / self.tck();
        for c in 0..2 {
            for b in 0..16 {
                let bk = self.ch[c].banks[b];
                if bk.open
                    && let Some(a) = bk.last_act
                    && self.cycle > a + max_cyc
                {
                    self.viol(c, Rule::tRAS_max, format!("bank {b} active for {} clocks, 9 x tREFI = {max_cyc}", self.cycle - a));
                    self.ch[c].banks[b].last_act = Some(self.cycle);
                }
            }
        }
        // power-down duration
        for c in 0..2 {
            if let Mode::PowerDown { .. } = self.ch[c].mode {
                let lim = self.tim.max("tPD").ps;
                if t > self.ch[c].pde_ps + lim && self.ch[c].pde_ps > 0 {
                    self.viol(c, Rule::tPD_max, format!("in power-down for {} ps, 9 x tREFI = {lim} ps", t - self.ch[c].pde_ps));
                    self.ch[c].pde_ps = t;
                }
            }
        }
        self.expire_bursts();
    }
}

impl Device {
    /// Test hook: the time CKE_n went HIGH again after the hibernate self refresh exit pulse of channel `c`.
    pub fn hib_rehigh_ps(&self, c: usize) -> Option<u64> {
        self.ch[c].hib_rehigh_ps
    }

    /// Test hook: time of the latest WCK crossing seen on lane `b` of channel `c`.
    pub fn lane_last_event_ps(&self, c: usize, b: usize) -> Option<u64> {
        self.lanes[c][b].last_event_ps
    }

    /// Test hook: (phase detector reading in ps, trained reading) of lane `b` of channel `c`.
    pub fn lane_dbg(&self, c: usize, b: usize) -> (Option<i64>, i64) {
        (self.lanes[c][b].eps, self.lanes[c][b].sync_eps)
    }
}
