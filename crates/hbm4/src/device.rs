// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The HBM4 channel device (HD1-HD8): state, the `eval` entry point, clock / reset / initialization handling and reporting.
//! Commands are in `cmd.rs`, the data path (write capture, read bursts, DBI, parity, ECC) in `data.rs`.

use crate::config::{CheckMode, Config};
use crate::memory::Memory;
use crate::mr::ModeRegisters;
use crate::pins::{Bits, PinsIn, PinsOut};
use crate::rules::{Owner, Rule, Violation};
use crate::timing::Timings;
use std::collections::VecDeque;

/// Channel mode (§3.3 Fig 3, §4, §6.3.4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// RESET_n low (or never released).
    Reset,
    /// After RESET_n HIGH: the precharged power-down of the initialization sequence (§4.1 step 4), until PDX after tINIT3 and tINIT4.
    InitPd,
    Normal,
    PowerDown,
    SelfRefresh,
}

#[derive(Clone, Debug, Default)]
pub struct Bank {
    pub open: bool,
    pub row: u32,
    /// hc of the (second-rising-edge) activation.
    pub act_hc: Option<u64>,
    pub pre_hc: Option<u64>,
    pub pre_from_wra: bool,
    /// Earliest hc of an ACT or refresh after the last precharge (tRP, rounded to a rising edge).
    pub idle_hc: u64,
    pub ap: bool,
    pub last_rd_hc: Option<u64>,
    pub wr_end_hc: Option<u64>,
    pub ref_end_hc: u64,
    pub drfm_busy: bool,
    pub last_ref_fs: u64,
    pub ref_times: VecDeque<u64>,
    pub raa: u32,
    pub drfm: Option<u32>,
    pub drfm_cap_hc: Option<u64>,
    pub act_open_hc: Option<u64>,
    pub open_reported: bool,
    pub refresh_reported: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Burst {
    pub hc: u64,
    pub t_cmd: u64,
    pub bank: u32,
}

#[derive(Debug, Default)]
pub struct Pc {
    pub banks: Vec<Bank>,
    pub last_act_hc: Option<u64>,
    pub last_act_bg: Vec<Option<u64>>,
    pub act_hist: VecDeque<u64>,
    /// Last RD: (hc, t fs, bank).
    pub last_rd: Option<(u64, u64, u32)>,
    pub last_wr: Option<(u64, u32)>,
    pub last_pre_hc: Option<u64>,
    pub refab_end_hc: u64,
    pub refab_times: VecDeque<u64>,
    pub last_refpb: Option<(u64, u32)>,
    pub set_end_hc: Option<u64>,
    /// Banks refreshed in the current REFpb set, per SID (16 bits each).
    pub sid_done: [u32; 4],
    pub rd_active: u32,
    // ---- data path state (data.rs)
    pub d: crate::data::PcData,
}

/// What the row bus decoder expects on the next slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowSt {
    Idle,
    ActP2(ActInfo),
    ActP3(ActInfo),
    PdeP2,
    SreP2(bool),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ActInfo {
    pub pc: usize,
    pub bank: u32,
    pub row_hi: u32,
    pub drfm: bool,
}

/// What the rising-edge slot carried (for the PRE pairing of Table 35).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RSlot {
    Rnop,
    Act(usize, u32),
    Preab(usize),
    Prepb(usize, u32),
    Refab(usize),
    Refpb(usize, u32),
    Pwr,
}

pub struct Device {
    pub(crate) cfg: Config,
    pub(crate) t: Timings,
    /// The pristine timings handed to users (the checker's `t` differs only under the test-only mutation hook).
    pub(crate) tp: Timings,
    pub(crate) mr: ModeRegisters,
    pub(crate) mem: Memory,
    pub(crate) mode: Mode,
    pub(crate) now: u64,
    pub(crate) hc: u64,
    pub(crate) viol: Vec<Violation>,
    pub(crate) det: Vec<Violation>,
    pub(crate) fatal: Option<Violation>,
    pub(crate) last_in: PinsIn,
    // IEEE 1500 port and lane repair (§13.2, §6.7)
    pub(crate) wsp: crate::port1500::Wsp,
    pub(crate) remap: crate::remap::Remap,
    pub(crate) lane_hard: crate::remap::LaneRepair,
    pub(crate) wsp_wso_field: u8,
    pub(crate) hard_wso_field: u8,
    // ---- clock
    pub(crate) ck_level: Option<bool>,
    pub(crate) last_rise_t: Option<u64>,
    pub(crate) last_fall_t: Option<u64>,
    pub(crate) last_ck_change_t: u64,
    pub(crate) rise_run: u64,
    pub(crate) ck_x_reported: bool,
    pub(crate) first_edge_done: bool,
    pub(crate) run_start_t: u64,
    pub(crate) retime_pending: bool,
    pub(crate) edges_since_entry: u64,
    // ---- command/address pin history
    pub(crate) ca_change_t: u64,
    pub(crate) ca_samples: VecDeque<(u64, u64)>,
    pub(crate) ca_prev: (Bits, Bits, Bits, Bits),
    pub(crate) ca_pulse_t: [u64; 20],
    // ---- reset / init
    pub(crate) reset_fall_t: Option<u64>,
    pub(crate) reset_rise_t: Option<u64>,
    pub(crate) powered_once: bool,
    pub(crate) ctl_drv: bool,
    pub(crate) disabled: bool,
    pub(crate) tr: crate::testregs::TestRegs,
    pub(crate) lb: crate::loopback::Loopback,
    pub(crate) rst_ck_static_since: Option<u64>,
    pub(crate) init_pdx_t: Option<u64>,
    pub(crate) init_first_mrs_done: bool,
    pub(crate) init_rc_since: u64,
    pub(crate) init_edge_check: bool,
    // ---- command decode
    pub(crate) row_st: RowSt,
    pub(crate) rslot: RSlot,
    pub(crate) col_r: Option<(u64, u64, u8, u64)>,
    pub(crate) col_hc: u64,
    // ---- channel state
    pub(crate) pcs: [Pc; 2],
    pub(crate) mod_until_hc: u64,
    pub(crate) mrd_until_hc: u64,
    pub(crate) last_mrs_hc: Option<u64>,
    pub(crate) xp_until_hc: u64,
    pub(crate) xs_until_hc: u64,
    pub(crate) xsmrs_until_hc: u64,
    pub(crate) pd_enter_hc: u64,
    pub(crate) pd_enter_t: u64,
    pub(crate) pd_cmds_until_hc: u64,
    pub(crate) pd_clock_edges: u64,
    pub(crate) last_pre_any_hc: Option<(u64, bool)>,
    pub(crate) last_act_any_hc: Option<u64>,
    pub(crate) last_ref_any_hc: Option<(u64, bool)>,
    pub(crate) last_rd_any: Option<u64>,
    pub(crate) last_wr_any: Option<u64>,
    pub(crate) last_wr_ap: bool,
    pub(crate) ref_seen: Option<(u64, bool)>,
    pub(crate) ref_next_fs: u64,
    pub(crate) ras_next_hc: u64,
    pub(crate) pd_stop_checked: bool,
    pub(crate) sr_enter_t: u64,
    pub(crate) sr_freq_changed: bool,
    pub(crate) parity_off_at_hc: Option<u64>,
    pub(crate) aerr_win: VecDeque<(u64, u64)>,
    pub(crate) derr_win: [VecDeque<(u64, u64)>; 2],
    pub(crate) cattrip_sticky: bool,
    pub(crate) init_t0_fs: u64,
    // ---- refresh bookkeeping
    pub(crate) raa_level: u8,
    pub(crate) ecs_started: bool,
    pub(crate) ecs_ptr: usize,
    pub(crate) errcnt: u32,
    pub(crate) ecs_log: [[Option<crate::data::EcsEntry>; 4]; 2],
    pub(crate) last_ecs_refab_t: Option<u64>,
    // ---- modes / training
    pub(crate) dcm_since: Option<u64>,
    pub(crate) rxoff_since: Option<u64>,
    pub(crate) ecc_test_vec: [Option<crate::memory::Word>; 2],
    pub(crate) temperature_c: i32,
    pub(crate) stats_evals: u64,
    pub(crate) hist: VecDeque<crate::data::Change>,
    pub(crate) strobe_chk: Vec<(usize, u64)>,
    pub(crate) trace_on: bool,
    pub(crate) trace: Vec<String>,
}

impl Device {
    pub fn new(cfg: Config) -> Device {
        let t = Timings::resolve(&cfg, cfg.tck_fs);
        let tp = t.clone();
        #[cfg(feature = "mutation")]
        let t = crate::mutation::mutated(t);
        let nb = cfg.stack.banks() as usize;
        let bgs = cfg.stack.bank_groups() as usize;
        let mk = || Pc {
            banks: vec![Bank::default(); nb],
            last_act_bg: vec![None; bgs],
            ..Default::default()
        };
        let mem = Memory::new(cfg.options.uninit);
        Device {
            t,
            tp,
            mr: ModeRegisters::default(),
            mem,
            mode: Mode::Reset,
            now: 0,
            hc: 0,
            viol: vec![],
            det: vec![],
            fatal: None,
            last_in: PinsIn::default(),
            wsp: crate::port1500::Wsp::new(cfg.options.channel as u8),
            remap: crate::remap::Remap::default(),
            lane_hard: crate::remap::LaneRepair::default(),
            wsp_wso_field: 0x1f,
            hard_wso_field: 0x1f,
            ck_level: None,
            last_rise_t: None,
            last_fall_t: None,
            last_ck_change_t: 0,
            rise_run: 0,
            ck_x_reported: false,
            first_edge_done: false,
            run_start_t: 0,
            retime_pending: false,
            edges_since_entry: 0,
            ca_change_t: 0,
            ca_samples: VecDeque::new(),
            ca_prev: (Bits::default(), Bits::default(), Bits::default(), Bits::default()),
            ca_pulse_t: [0; 20],
            reset_fall_t: None,
            reset_rise_t: None,
            powered_once: false,
            ctl_drv: false,
            disabled: false,
            tr: crate::testregs::TestRegs::default(),
            lb: crate::loopback::Loopback::default(),
            rst_ck_static_since: None,
            init_pdx_t: None,
            init_first_mrs_done: false,
            init_rc_since: 0,
            init_edge_check: false,
            row_st: RowSt::Idle,
            rslot: RSlot::Rnop,
            col_r: None,
            col_hc: 0,
            pcs: [mk(), mk()],
            mod_until_hc: 0,
            mrd_until_hc: 0,
            last_mrs_hc: None,
            xp_until_hc: 0,
            xs_until_hc: 0,
            xsmrs_until_hc: 0,
            pd_enter_hc: 0,
            pd_enter_t: 0,
            pd_cmds_until_hc: 0,
            pd_clock_edges: 0,
            last_pre_any_hc: None,
            last_act_any_hc: None,
            last_ref_any_hc: None,
            last_rd_any: None,
            last_wr_any: None,
            last_wr_ap: false,
            ref_seen: None,
            ref_next_fs: 0,
            ras_next_hc: 0,
            pd_stop_checked: false,
            sr_enter_t: 0,
            sr_freq_changed: false,
            parity_off_at_hc: None,
            aerr_win: VecDeque::new(),
            derr_win: [VecDeque::new(), VecDeque::new()],
            cattrip_sticky: false,
            init_t0_fs: 0,
            raa_level: 0,
            ecs_started: false,
            ecs_ptr: 0,
            errcnt: 0,
            ecs_log: [[None; 4]; 2],
            last_ecs_refab_t: None,
            dcm_since: None,
            rxoff_since: None,
            ecc_test_vec: [None, None],
            temperature_c: 25,
            stats_evals: 0,
            hist: VecDeque::new(),
            strobe_chk: vec![],
            trace_on: false,
            trace: vec![],
            cfg,
        }
    }

    // ---------------------------------------------------------------- public API
    pub fn config(&self) -> &Config {
        &self.cfg
    }
    pub fn timings(&self) -> &Timings {
        &self.tp
    }
    pub fn mode_registers(&self) -> &ModeRegisters {
        &self.mr
    }
    pub fn mode(&self) -> Mode {
        self.mode
    }
    pub fn hc(&self) -> u64 {
        self.hc
    }
    pub fn memory(&self) -> &Memory {
        &self.mem
    }
    pub fn memory_mut(&mut self) -> &mut Memory {
        &mut self.mem
    }
    pub fn take_violations(&mut self) -> Vec<Violation> {
        std::mem::take(&mut self.viol)
    }
    pub fn take_detections(&mut self) -> Vec<Violation> {
        std::mem::take(&mut self.det)
    }
    pub fn fatal(&self) -> Option<&Violation> {
        self.fatal.as_ref()
    }
    pub fn raa(&self, pc: usize, bank: u32) -> u32 {
        self.pcs[pc].banks[bank as usize].raa
    }
    pub fn bank_open(&self, pc: usize, bank: u32) -> Option<u32> {
        let b = &self.pcs[pc].banks[bank as usize];
        b.open.then_some(b.row)
    }
    /// ERRCNT of §6.9.4 (CEs found by ECS); CEs are shown on SEV only above ERRTH. Backdoor (HD6).
    pub fn set_errcnt(&mut self, n: u32) {
        self.errcnt = n;
    }
    pub fn errcnt(&self) -> u32 {
        self.errcnt
    }
    pub fn set_temperature_c(&mut self, c: i32) {
        self.temperature_c = c;
    }
    /// TEMPERATURE WDR readout (HD6): 8-bit code of Table 133 (0 = -40 C).
    pub fn temperature_code(&self) -> u8 {
        (self.temperature_c + 40).clamp(0, 254) as u8
    }
    pub fn cattrip(&self) -> bool {
        self.cattrip_sticky || self.mr.cattrip()
    }
    /// Backdoor: the temperature sensor exceeded the catastrophic trip point (sticky until power-off, §6.6).
    pub fn force_cattrip(&mut self) {
        self.cattrip_sticky = true;
    }
    /// Retime the checker to a new clock period (frequency change in self refresh, §6.5): resolves every limit again.
    pub fn retime(&mut self, tck_fs: u64) {
        self.cfg.tck_fs = tck_fs;
        self.tp = Timings::resolve(&self.cfg, tck_fs);
        #[cfg(feature = "mutation")]
        {
            self.t = crate::mutation::mutated(self.tp.clone());
        }
        #[cfg(not(feature = "mutation"))]
        {
            self.t = self.tp.clone();
        }
    }

    /// Debug trace of the executed commands (printed by the foreign module under +HBM4_TRACE).
    pub fn enable_trace(&mut self) {
        self.trace_on = true;
    }
    pub fn take_trace(&mut self) -> Vec<String> {
        std::mem::take(&mut self.trace)
    }
    pub(crate) fn tr(&mut self, s: impl FnOnce() -> String) {
        if self.trace_on {
            let l = format!("{} ps hc {}: {}", self.now as f64 / 1000.0, self.hc, s());
            self.trace.push(l);
        }
    }

    // ---------------------------------------------------------------- reporting
    pub(crate) fn report(&mut self, rule: Rule, bank: Option<(u32, u32)>, detail: String) {
        self.report_cmd(rule, None, bank, detail)
    }

    pub(crate) fn report_cmd(&mut self, rule: Rule, command: Option<&'static str>, bank: Option<(u32, u32)>, detail: String) {
        let v = Violation { rule, t_fs: self.now, hc: self.hc, command, bank, detail, src: rule.src() };
        if rule.owner() == Owner::Detect {
            self.det.push(v);
            return;
        }
        if self.cfg.options.check == CheckMode::Strict && self.fatal.is_none() {
            self.fatal = Some(v.clone());
        }
        self.viol.push(v);
    }

    /// Limit `need` half clocks since `from` (hc).
    pub(crate) fn need_hc(&mut self, rule: Rule, from: Option<u64>, need: u64, bank: Option<(u32, u32)>, what: &str) -> bool {
        let Some(from) = from else { return true };
        #[cfg(feature = "mutation")]
        let need = (need as i64 + crate::mutation::rule_delta(rule.name())).max(0) as u64;
        let have = self.hc.saturating_sub(from);
        if have < need {
            self.report(rule, bank, format!("{what}: {have} half-clocks < {need}"));
            false
        } else {
            true
        }
    }

    /// Limit `need` fs since `from` (fs).
    pub(crate) fn need_fs(&mut self, rule: Rule, from: Option<u64>, need: u64, bank: Option<(u32, u32)>, what: &str) -> bool {
        let Some(from) = from else { return true };
        #[cfg(feature = "mutation")]
        let need = (need as i64 + 1000 * crate::mutation::rule_delta(rule.name())).max(0) as u64;
        let have = self.now.saturating_sub(from);
        if have < need {
            self.report(rule, bank, format!("{what}: {have} fs < {need} fs"));
            false
        } else {
            true
        }
    }

    #[cfg(feature = "mutation")]
    pub(crate) fn lit(&self, key: &str, v: u64) -> u64 {
        (v as i64 + crate::mutation::lit_delta(key)).max(0) as u64
    }

    #[cfg(not(feature = "mutation"))]
    pub(crate) fn lit(&self, _key: &str, v: u64) -> u64 {
        v
    }

    /// A literal limit in fs: the mutation offsets it by whole picoseconds.
    #[cfg(feature = "mutation")]
    pub(crate) fn lit_fs(&self, key: &str, v: u64) -> u64 {
        (v as i64 + 1000 * crate::mutation::lit_delta(key)).max(0) as u64
    }

    #[cfg(not(feature = "mutation"))]
    pub(crate) fn lit_fs(&self, _key: &str, v: u64) -> u64 {
        v
    }

    pub(crate) fn tck(&self) -> u64 {
        self.t.tck_fs
    }

    // ---------------------------------------------------------------- eval
    /// Evaluate the channel at time `t_fs` (never decreasing) with the pin snapshot `p`; returns the outputs.
    pub fn eval(&mut self, t_fs: u64, p: &PinsIn) -> PinsOut {
        debug_assert!(t_fs >= self.now);
        self.now = t_fs;
        self.stats_evals += 1;
        self.watch_wsp(p);
        let wso = self.wsp.wso();
        if let Some(mut o) = self.bscan_outputs() {
            o.wso = wso;
            self.last_in = *p;
            return o;
        }
        if self.disabled {
            // a disabled channel is in a safe low-power state: every buffer off, the WSO drives low (§13.5.16)
            self.last_in = *p;
            return PinsOut::default();
        }
        let mapped = self.remap.map_in(p);
        let p = &mapped;
        self.handle_reset(p);
        if self.mode != Mode::Reset {
            self.track_ca(p);
            self.record_history(p);
            self.process_wdqs(p);
            self.process_ck(p);
            self.data_housekeeping(p);
        } else {
            self.process_ck_in_reset(p);
        }
        self.last_in = *p;
        let o = self.outputs();
        let mut o = self.remap.map_out(&o);
        o.wso = wso;
        if self.tr.chan_id {
            o = PinsOut { wso, ..self.chan_id_outputs() };
        }
        o
    }

    pub fn set_disabled(&mut self, d: bool) {
        self.disabled = d;
    }
    pub fn is_disabled(&self) -> bool {
        self.disabled
    }

    fn handle_reset(&mut self, p: &PinsIn) {
        match p.reset_n.level() {
            Some(false) => {
                if self.reset_fall_t.is_none() {
                    self.reset_fall_t = Some(self.now);
                    self.reset_rise_t = None;
                    self.full_reset();
                }
                if !self.ctl_drv && self.now - self.reset_fall_t.unwrap() >= crate::generated::TINIT6_NS as u64 * 1_000_000 {
                    self.ctl_drv = true;
                }
                self.mode = Mode::Reset;
            }
            Some(true) => {
                if let Some(f) = self.reset_fall_t.take() {
                    self.on_reset_release(f, p);
                }
            }
            None => {
                if self.mode != Mode::Reset && !self.ck_x_reported {
                    self.ck_x_reported = true;
                    self.report(Rule::x_clock, None, "RESET_n is X or Z".into());
                }
            }
        }
    }

    /// Asynchronous reset (§4): all state except the memory array contents, CATTRIP and the ECS/DRFM logs that survive in the array is cleared.
    fn full_reset(&mut self) {
        let t = self.t.clone();
        let cfg = self.cfg.clone();
        let mem = std::mem::replace(&mut self.mem, Memory::new(cfg.options.uninit));
        let sticky = self.cattrip_sticky;
        let temp = self.temperature_c;
        let (fall, ctl, powered) = (self.reset_fall_t, self.ctl_drv, self.powered_once);
        let (wsp, hard, hard_wso) = (self.wsp.clone(), self.lane_hard, self.hard_wso_field);
        let mut tr = std::mem::take(&mut self.tr);
        let (viol, det, fatal) = (std::mem::take(&mut self.viol), std::mem::take(&mut self.det), self.fatal.take());
        let now = self.now;
        let hc = self.hc;
        *self = Device::new(cfg);
        self.t = t;
        self.mem = mem;
        // the port is not reset by RESET_n; RESET_n low copies the hard lane repair register into the shadow register (§13.5.15)
        self.wsp = wsp;
        // soft repairs revert on a reset (§13.5.5), hard repairs stay; the oscillator, the self repair and the pin takeover stop
        tr.reset_by_resetn();
        self.tr = tr;
        self.lane_hard = hard;
        self.hard_wso_field = hard_wso;
        self.remap = crate::remap::Remap::new(hard);
        self.cattrip_sticky = sticky;
        self.temperature_c = temp;
        self.reset_fall_t = fall;
        self.ctl_drv = ctl;
        self.powered_once = powered;
        self.viol = viol;
        self.det = det;
        self.fatal = fatal;
        self.now = now;
        self.hc = hc;
        self.rst_ck_static_since = Some(now);
        self.last_ck_change_t = now;
    }

    fn on_reset_release(&mut self, fell: u64, p: &PinsIn) {
        let low = self.now - fell;
        if low >= crate::generated::TINIT6_NS as u64 * 1_000_000 {
            self.ctl_drv = true;
        }
        let first = !self.powered_once;
        let (need, rule) = if first {
            (self.lit_fs("tINIT1", self.cfg.options.fast_init.map_or(crate::generated::TINIT1_US as u64 * 1_000_000_000, |f| f.0)), Rule::tINIT1)
        } else {
            (self.lit_fs("tPW_RESET", crate::generated::TPW_RESET_US as u64 * 1_000_000_000), Rule::tPW_RESET)
        };
        if low < need {
            self.report(rule, None, format!("RESET_n was LOW {low} fs < {need} fs"));
        }
        // CK must be static LOW / HIGH tINIT2 before RESET_n goes HIGH (§4.1 step 3)
        let static_ok = p.ck_t.level() == Some(false) && p.ck_c.level() == Some(true);
        let since = self.rst_ck_static_since.unwrap_or(self.now);
        let t2 = self.lit_fs("tINIT2", crate::generated::TINIT2_NS as u64 * 1_000_000);
        if !static_ok || self.now - since < t2 {
            self.report(Rule::tINIT2, None, format!("CK static for {} fs (< {t2} fs) or not LOW/HIGH at RESET_n release", self.now - since));
        }
        self.powered_once = true;
        self.mode = Mode::InitPd;
        self.reset_rise_t = Some(self.now);
        self.init_edge_check = true;
        self.init_t0_fs = self.now;
        self.ck_level = None;
        self.first_edge_done = false;
        self.rise_run = 0;
        self.rst_ck_static_since = None;
        self.init_rc_since = self.now;
        self.ca_prev = (p.r, p.c, p.apar, p.arfu);
    }

    fn process_ck_in_reset(&mut self, p: &PinsIn) {
        let st = (p.ck_t.level(), p.ck_c.level());
        let was = (self.last_in.ck_t.level(), self.last_in.ck_c.level());
        if st != was {
            self.rst_ck_static_since = Some(self.now);
        }
        self.last_ck_change_t = self.now;
    }

    // ---------------------------------------------------------------- clock
    fn process_ck(&mut self, p: &PinsIn) {
        let (t, c) = (p.ck_t.level(), p.ck_c.level());
        let level = match (t, c) {
            (Some(true), Some(false)) => Some(true),
            (Some(false), Some(true)) => Some(false),
            (Some(_), Some(_)) => return, // transient (both equal): wait for the crossing to complete
            _ => {
                if self.first_edge_done && !self.ck_x_reported && self.mode != Mode::SelfRefresh {
                    self.ck_x_reported = true;
                    self.report(Rule::x_clock, None, "CK_t / CK_c is X or Z".into());
                }
                return;
            }
        };
        if level == self.ck_level {
            return;
        }
        let prev = self.ck_level;
        self.ck_level = level;
        if prev.is_none() {
            // first defined level after reset: not an edge
            self.last_ck_change_t = self.now;
            return;
        }
        self.on_edge(level.unwrap(), p);
        self.first_edge_done = true;
        self.last_ck_change_t = self.now;
    }

    pub(crate) fn process_wdqs(&mut self, p: &PinsIn) {
        for pc in 0..2 {
            let (t, c) = (p.wdqs_t.get(pc as u32), p.wdqs_c.get(pc as u32));
            let level = match (t, c) {
                (Some(true), Some(false)) => Some(true),
                (Some(false), Some(true)) => Some(false),
                (Some(_), Some(_)) => continue,
                _ => {
                    self.wdqs_unknown(pc);
                    continue;
                }
            };
            self.wdqs_level(pc, level.unwrap());
        }
    }

    fn on_edge(&mut self, rising: bool, p: &PinsIn) {
        // half-cycle index: rising edges are even
        self.hc = if rising { (self.hc + 2) & !1 } else { (self.hc + 1) | 1 };
        if rising && self.hc & 1 == 1 {
            self.hc += 1;
        }
        let t = self.now;
        let gap_clock_stopped = if rising { self.last_rise_t.is_some_and(|l| t - l > 3 * self.tck()) } else { false };
        // clock quality
        let tck = self.tck();
        if rising && gap_clock_stopped && matches!(self.mode, Mode::PowerDown | Mode::SelfRefresh) && !self.pd_stop_checked {
            self.pd_stop_checked = true;
            let (rule, need) = if self.mode == Mode::PowerDown { (Rule::tCKPDE, self.t.tckpde) } else { (Rule::tCKSRE, self.t.tcksre) };
            let need = self.lit(rule.name(), need);
            if self.pd_clock_edges < need {
                self.report(rule, None, format!("clock stopped after {} half-clocks < {need} required after PDE / SRE", self.pd_clock_edges));
            }
        }
        if rising {
            if let Some(l) = self.last_rise_t {
                let per = t - l;
                if per <= 3 * tck && self.mode != Mode::InitPd {
                    let lo = if self.cfg.variant == crate::config::Variant::Sphbm4Hbi { 348_000 } else { self.t.tck_min_fs };
                    if per < lo {
                        self.report(Rule::tCK, None, format!("CK period {per} fs below tCK(min) {lo} fs"));
                    }
                    if let Some(f) = self.last_fall_t.filter(|f| *f > l) {
                        let (high, low) = (f - l, t - f);
                        let (plo, phi) = (self.lit("tCH_pct_lo", 45), self.lit("tCH_pct_hi", 55));
                        if high * 100 < plo * per || high * 100 > phi * per {
                            self.report(Rule::tCH, None, format!("CK high {high} fs of period {per} fs outside 0.45..0.55"));
                        }
                        let (plo, phi) = (self.lit("tCL_pct_lo", 45), self.lit("tCL_pct_hi", 55));
                        if low * 100 < plo * per || low * 100 > phi * per {
                            self.report(Rule::tCL, None, format!("CK low {low} fs of period {per} fs outside 0.45..0.55"));
                        }
                    }
                }
            }
            if gap_clock_stopped {
                self.rise_run = 0;
            }
            self.rise_run += 1;
            if self.rise_run == 1 {
                self.run_start_t = t;
            }
            self.last_rise_t = Some(t);
        } else {
            self.last_fall_t = Some(t);
        }
        self.edges_since_entry += 1;
        // retime after a frequency change in self refresh (§6.5): adopt the measured period at the 4th rising edge after SRX
        if self.retime_pending && rising && self.rise_run == 4 {
            self.retime_pending = false;
            self.adopt_measured_period();
        }
        self.sample_slot(rising, p);
    }

    /// After self refresh exit the clock may run at another frequency (§6.5): adopt the measured period.
    pub(crate) fn adopt_measured_period(&mut self) {
        let n = self.rise_run.saturating_sub(1);
        if n < 2 {
            return;
        }
        let per = (self.last_rise_t.unwrap_or(self.now) - self.run_start_t) / n;
        let per = per / 4 * 4;
        let tck = self.tck();
        if per * 100 > tck * 101 || per * 100 < tck * 99 {
            self.sr_freq_changed = true;
            let old = (self.xs_until_hc, self.xsmrs_until_hc);
            self.retime(per);
            // keep the exit windows that were measured in the old clock
            self.xs_until_hc = old.0;
            self.xsmrs_until_hc = old.1.max(self.hc + self.t.txsmrsf);
        }
    }

}
