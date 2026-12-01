// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! One HBM3 channel (two pseudo channels) at the pins: `Channel::eval(t_ps, &PinsIn) -> PinsOut` (docs/design/hbm3.md HD1-HD2).
//!
//! The model is event driven and idempotent: `eval` detects CK and WDQS crossings itself, samples R/C on every CK edge (both
//! edges: DDR command buses), samples write DQ at WDQS crossings and produces read RDQS/DQ at WDQS crossings. All sequencing
//! limits are counted in half cycles (`hc`, one per CK edge).

use crate::command::BankAddr;
use crate::config::{CheckMode, Config};
use crate::memory::Memory;
use crate::mr::ModeRegisters;
use crate::pins::{Bits, PinsIn, PinsOut};
use crate::rules::{Owner, Rule, Violation};
use crate::timing::Limits;
use std::collections::VecDeque;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// RESET_n low.
    Reset,
    /// RESET_n high, in the precharged power-down state of the initialization sequence (§4.1 step 4-5).
    PdInit,
    Normal,
    PowerDown,
    SelfRefresh,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BankState {
    Idle,
    Active,
}

#[derive(Clone, Debug)]
pub struct Bank {
    pub state: BankState,
    pub row: u32,
    pub act_hc: Option<u64>,
    /// Time (ps) of the ACT's reference (third) beat.
    pub act_t: u64,
    /// hc of the most recent PRECHARGE (explicit or internal).
    pub pre_hc: Option<u64>,
    /// The most recent precharge was an explicit PRE (tRP applies) or an auto precharge (tDAL applies).
    pub pre_explicit: bool,
    pub rd_hc: Option<u64>,
    pub wr_hc: Option<u64>,
    /// Pending internal precharge (RDA/WRA): the hc at which it starts, and the earliest hc of the next ACT (tDAL).
    pub ap_hc: Option<u64>,
    pub dal_hc: Option<u64>,
    pub refpb_hc: Option<u64>,
    /// Time of the last refresh (REFab or REFpb) in ps.
    pub last_ref_t: u64,
    pub raa: u32,
}

impl Bank {
    fn new() -> Bank {
        Bank {
            state: BankState::Idle,
            row: 0,
            act_hc: None,
            act_t: 0,
            pre_hc: None,
            pre_explicit: true,
            rd_hc: None,
            wr_hc: None,
            ap_hc: None,
            dal_hc: None,
            refpb_hc: None,
            last_ref_t: 0,
            raa: 0,
        }
    }
}

/// Per pseudo channel sequencing state.
#[derive(Clone, Debug)]
pub struct Pc {
    pub banks: Vec<Bank>,
    /// Last ACT or REFpb per bank group (for tRRDL) and overall (group, hc) (for tRRDS).
    pub last_act_group: Vec<Option<u64>>,
    pub last_act_any: Option<(u64, usize)>,
    pub faw: VecDeque<u64>,
    pub last_rd_group: Vec<Option<u64>>,
    pub last_rd_any: Option<(u64, usize)>,
    pub last_wr_group: Vec<Option<u64>>,
    pub last_wr_any: Option<(u64, usize)>,
    pub last_pre_hc: Option<u64>,
    pub refab_hc: Option<u64>,
    pub refpb_last: Option<(u64, usize)>,
    /// REFpb bank done masks per SID (16 banks) and the hc the last set completed.
    pub refpb_done: Vec<u16>,
    pub refpb_complete_hc: Vec<Option<u64>>,
    /// REFab times (ps) for the burst rule; the time the refresh obligation started (init / self refresh exit).
    pub refab_t: VecDeque<u64>,
    pub ref_epoch_t: u64,
    pub refpb_regime: bool,
    pub overdue_reported: bool,
    pub dbi_reset_on_read: bool,
}

impl Pc {
    fn new(cfg: &Config) -> Pc {
        let nb = cfg.banks_per_pc() as usize;
        Pc {
            banks: (0..nb).map(|_| Bank::new()).collect(),
            last_act_group: vec![None; nb / 4],
            last_act_any: None,
            faw: VecDeque::new(),
            last_rd_group: vec![None; nb / 4],
            last_rd_any: None,
            last_wr_group: vec![None; nb / 4],
            last_wr_any: None,
            last_pre_hc: None,
            refab_hc: None,
            refpb_last: None,
            refpb_done: vec![0; cfg.n_sid() as usize],
            refpb_complete_hc: vec![None; cfg.n_sid() as usize],
            refab_t: VecDeque::new(),
            ref_epoch_t: 0,
            refpb_regime: false,
            overdue_reported: false,
            dbi_reset_on_read: true,
        }
    }
}

/// Row sequencing: an ACT in progress and the command of the last rising beat (Table 32).
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct ActSeq {
    pub bank: BankAddr,
    pub row: u32,
    /// 1 = the next beat (falling) carries RA[14:8]; 2 = the next beat (rising) carries RA[7:0].
    pub stage: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Ctx {
    None,
    Rnop,
    /// A command with a bank/pseudo channel on the rising beat (ACT's second rising beat, PREpb, REFpb, RFMpb).
    Bank(BankAddr),
    /// PREab, REFab, RFMab on the rising beat.
    Pc(u8),
}

/// Channel-wide "last command" history for the power-down entry rules.
#[derive(Clone, Debug, Default)]
pub(crate) struct History {
    pub act: Option<u64>,
    pub pre: Option<(u64, bool)>,
    pub refab: Option<u64>,
    pub refpb: Option<u64>,
    pub mrs: Option<u64>,
    pub rd: Option<u64>,
    pub wr: Option<(u64, bool)>,
    pub any_cmd: Option<u64>,
}

#[derive(Clone, Debug)]
pub struct Channel {
    pub(crate) cfg: Config,
    pub(crate) lim: Limits,
    pub(crate) mr: ModeRegisters,
    pub(crate) mem: Memory,
    pub(crate) pcs: [Pc; 2],
    pub(crate) hist: History,
    // time and clock
    pub(crate) now: u64,
    pub(crate) hc: u64,
    pub(crate) ck_level: Option<bool>,
    pub(crate) last_edge_t: Option<u64>,
    pub(crate) last_rise_t: Option<u64>,
    pub(crate) last_fall_t: Option<u64>,
    pub(crate) rise_edges: u64,
    pub(crate) rises_since_start: u64,
    pub(crate) prev: Option<PinsIn>,
    pub(crate) ca_changed: [Option<u64>; 20],
    pub(crate) last_sample_t: Option<u64>,
    // mode and power
    pub(crate) mode: Mode,
    pub(crate) pow: crate::power::Power,
    // row/column sequencing
    pub(crate) act: Option<ActSeq>,
    pub(crate) rctx: Ctx,
    pub(crate) col_first: Option<(u16, u64, u64, bool)>,
    pub(crate) pde_pending: Option<(u64, u64, bool)>,
    pub(crate) mrs_hc: Option<u64>,
    // parity and error outputs
    pub(crate) parity_until_hc: Option<u64>,
    pub(crate) aerr_win: Vec<(u64, u64)>,
    pub(crate) derr_win: [Vec<(u64, u64)>; 2],
    pub(crate) detected_ca: u64,
    pub(crate) detected_data: u64,
    // data path
    pub(crate) dp: [crate::datapath::DataPath; 2],
    pub(crate) ecc: crate::ecc::Ecc,
    // temperature
    pub(crate) temp_c: i32,
    pub(crate) cattrip_latched: bool,
    // refresh rate factor in 1/4 steps from TEMP (4 = 1.0, 2 = 0.5, 1 = 0.25)
    pub(crate) rate_q: u64,
    // violations
    pub(crate) viol: Vec<Violation>,
    pub(crate) fatal: Option<Violation>,
    pub(crate) disabled: bool,
    pub(crate) trace: Option<Vec<String>>,
    pub(crate) first_eval: bool,
    // IEEE 1500 port and lane repair (§13.2, §6.7)
    pub(crate) wsp: crate::port1500::Wsp,
    pub(crate) remap: crate::remap::Remap,
    pub(crate) lane_hard: crate::remap::LaneRepair,
    pub(crate) tr: crate::testregs::TestRegs,
    pub(crate) lb: crate::loopback::Loopback,
    pub(crate) dcm: crate::dcm::Dcm,
}

impl Channel {
    pub fn new(cfg: Config) -> Channel {
        let lim = Limits::new(&cfg);
        let temp_c = cfg.opts.temp_c;
        let mut ch = Channel {
            pcs: [Pc::new(&cfg), Pc::new(&cfg)],
            lim,
            mr: ModeRegisters::reset(),
            mem: Memory::default(),
            hist: History::default(),
            now: 0,
            hc: 0,
            ck_level: None,
            last_edge_t: None,
            last_rise_t: None,
            last_fall_t: None,
            rise_edges: 0,
            rises_since_start: 0,
            prev: None,
            ca_changed: [None; 20],
            last_sample_t: None,
            mode: Mode::Reset,
            pow: crate::power::Power::new(),
            act: None,
            rctx: Ctx::None,
            col_first: None,
            pde_pending: None,
            mrs_hc: None,
            parity_until_hc: None,
            aerr_win: Vec::new(),
            derr_win: [Vec::new(), Vec::new()],
            detected_ca: 0,
            detected_data: 0,
            dp: [crate::datapath::DataPath::new(), crate::datapath::DataPath::new()],
            ecc: crate::ecc::Ecc::new(),
            temp_c,
            cattrip_latched: false,
            rate_q: 4,
            viol: Vec::new(),
            fatal: None,
            disabled: false,
            trace: None,
            first_eval: true,
            tr: crate::testregs::TestRegs::default(),
            lb: crate::loopback::Loopback::default(),
            dcm: crate::dcm::Dcm::default(),
            wsp: crate::port1500::Wsp::new(cfg.opts.channel),
            remap: crate::remap::Remap::default(),
            lane_hard: crate::remap::LaneRepair::default(),
            cfg,
        };
        ch.update_temp();
        ch
    }

    // ------------------------------------------------------------------------------------------------------ public API
    pub fn config(&self) -> &Config {
        &self.cfg
    }
    pub fn mode_registers(&self) -> &ModeRegisters {
        &self.mr
    }
    pub fn memory(&self) -> &Memory {
        &self.mem
    }
    pub fn memory_mut(&mut self) -> &mut Memory {
        &mut self.mem
    }
    pub fn mode(&self) -> Mode {
        self.mode
    }
    /// Half-cycle index of the latest CK edge.
    pub fn hc(&self) -> u64 {
        self.hc
    }
    pub fn bank(&self, b: BankAddr) -> &Bank {
        &self.pcs[b.pc as usize].banks[b.index()]
    }
    pub fn take_violations(&mut self) -> Vec<Violation> {
        std::mem::take(&mut self.viol)
    }
    pub fn fatal(&self) -> Option<&Violation> {
        self.fatal.as_ref()
    }
    /// Count of CA parity errors the device detected (AERR pulses started) and write data parity errors (DERR).
    pub fn detected(&self) -> (u64, u64) {
        (self.detected_ca, self.detected_data)
    }
    pub fn enable_trace(&mut self) {
        self.trace = Some(Vec::new());
    }
    pub fn take_trace(&mut self) -> Vec<String> {
        self.trace.as_mut().map(std::mem::take).unwrap_or_default()
    }
    /// The pristine half-cycle limit of a gap rule under the current mode registers (what the CHK tests derive boundaries from).
    pub fn limit_hc(&self, r: Rule) -> Option<u64> {
        self.lim.hc(r, &self.mr)
    }
    /// The limit as the checker sees it (the mutation hook offsets it).
    pub(crate) fn lim(&self, r: Rule) -> u64 {
        let v = self.lim.hc(r, &self.mr).unwrap_or_else(|| panic!("no gap limit for {}", r.name()));
        #[cfg(feature = "mutation")]
        {
            let d = crate::mutation::rule_delta(r.name());
            return (v as i64 + d).max(0) as u64;
        }
        #[cfg(not(feature = "mutation"))]
        v
    }
    pub(crate) fn lit(&self, key: &str, v: u64) -> u64 {
        #[cfg(feature = "mutation")]
        {
            return (v as i64 + crate::mutation::lit_delta(key)).max(0) as u64;
        }
        #[cfg(not(feature = "mutation"))]
        {
            let _ = key;
            v
        }
    }

    pub fn set_temperature_c(&mut self, c: i32) {
        self.temp_c = c;
        self.update_temp();
    }
    pub(crate) fn update_temp(&mut self) {
        let t = self.cfg.opts.trip_c;
        self.rate_q = if self.temp_c < t[0] {
            4
        } else if self.temp_c < t[1] {
            2
        } else {
            1
        };
        if self.temp_c >= t[2] {
            self.cattrip_latched = true;
        }
    }
    /// TEMP[1:0] (Table 44): 00 = 1 x tREFI, 01 = 0.5 x, 11 = 0.25 x.
    pub fn temp_code(&self) -> u8 {
        match self.rate_q {
            4 => 0b00,
            2 => 0b01,
            _ => 0b11,
        }
    }
    pub fn set_disabled(&mut self, d: bool) {
        self.disabled = d;
    }
    pub fn is_disabled(&self) -> bool {
        self.disabled
    }
    /// Write a mode register as the IEEE 1500 MODE_REGISTER_DUMP_SET update does (no command-bus timing, no checks).
    pub fn set_mode_register(&mut self, ma: usize, op: u8) {
        let old = self.mr.r[ma & 15];
        self.mr.r[ma & 15] = op;
        self.mr.written |= 1 << (ma & 15);
        if ma & 15 == 7 {
            self.lb_mr7_written();
        }
        if matches!(ma & 15, 8 | 11) {
            let t = self.now;
            self.dcm_mrs((ma & 15) as u8, old, t);
        }
        self.dbi_reset();
    }
    /// Functional reset of the state (RESET_n low or HBM_RESET): mode registers, banks, data path. The memory array is kept.
    pub fn functional_reset(&mut self) {
        self.mr = ModeRegisters::reset();
        self.pcs = [Pc::new(&self.cfg), Pc::new(&self.cfg)];
        self.hist = History::default();
        self.tr_reset();
        self.lb_reset();
        self.dcm = crate::dcm::Dcm::default();
        self.act = None;
        self.rctx = Ctx::None;
        self.col_first = None;
        self.pde_pending = None;
        self.mrs_hc = None;
        self.parity_until_hc = None;
        self.aerr_win.clear();
        self.derr_win = [Vec::new(), Vec::new()];
        self.dp = [crate::datapath::DataPath::new(), crate::datapath::DataPath::new()];
        self.ecc.reset_log();
    }

    // ------------------------------------------------------------------------------------------------------ reporting
    pub(crate) fn report(&mut self, rule: Rule, cmd: Option<&'static str>, bank: Option<(u8, u16)>, detail: String) {
        let v = Violation { rule, t_ps: self.now, hc: self.hc, command: cmd, bank, detail, src: rule.src() };
        if let Some(tr) = self.trace.as_mut() {
            tr.push(format!("{} @{}ps hc{}: {}", rule.name(), self.now, self.hc, v.detail));
        }
        if rule.owner() == Owner::Detect {
            match rule {
                Rule::ca_parity_error => self.detected_ca += 1,
                _ => self.detected_data += 1,
            }
        } else if self.cfg.opts.check == CheckMode::Strict && self.fatal.is_none() {
            self.fatal = Some(v.clone());
        }
        self.viol.push(v);
    }

    /// Report `rule` when fewer than `limit` half cycles passed since `since`.
    pub(crate) fn gap(&mut self, rule: Rule, since: Option<u64>, now: u64, limit: u64, cmd: &'static str, bank: Option<(u8, u16)>) -> bool {
        if let Some(s) = since
            && now.saturating_sub(s) < limit
        {
            self.report(rule, Some(cmd), bank, format!("{} half cycles after hc {s}, limit {limit}", now.saturating_sub(s)));
            return false;
        }
        true
    }

    // ------------------------------------------------------------------------------------------------------ eval
    /// Evaluate the channel at `t_ps` with the given pin values; returns the pins it drives. Idempotent for equal inputs.
    pub fn eval(&mut self, t_ps: u64, p: &PinsIn) -> PinsOut {
        self.now = t_ps.max(self.now);
        let t = self.now;
        let prev = self.prev;
        self.watch_wsp(p);
        let wso = self.wsp.wso();
        if let Some(mut o) = self.bscan_outputs() {
            self.prev = Some(*p);
            o.wso = wso;
            return o;
        }
        let mapped = self.remap.map_in(p);
        let p = &mapped;
        if self.disabled {
            self.prev = Some(*p);
            return self.idle_outputs();
        }
        self.handle_reset(t, p, prev.as_ref());
        if self.mode != Mode::Reset {
            self.track_inputs(t, p, prev.as_ref());
            self.handle_clock(t, p, prev.as_ref());
            self.handle_wdqs(t, p, prev.as_ref());
            self.expire_slots(t);
        } else {
            // keep the clock level tracked while in reset (tINIT2: CK static LOW/HIGH before RESET_n rises)
            self.track_clock_in_reset(t, p);
        }
        self.prev = Some(*p);
        self.first_eval = false;
        let o = self.outputs();
        let mut o = self.remap.map_out(&o);
        o.wso = wso;
        if self.tr.chan_id {
            o = PinsOut { wso, ..self.chan_id_outputs() };
        }
        o
    }

    fn handle_reset(&mut self, t: u64, p: &PinsIn, prev: Option<&PinsIn>) {
        let low = p.reset_n.level() == Some(false);
        let high = p.reset_n.level() == Some(true);
        if !low && !high {
            // before the first known level RESET_n is simply not driven yet (power-up)
            if self.pow.reset_low_since.is_some() && self.prev.map(|q| q.reset_n) != Some(p.reset_n) {
                self.report(Rule::x_clock, None, None, "RESET_n is X/Z".into());
            }
            return;
        }
        let was_low = prev.map(|q| q.reset_n.level() == Some(false)).unwrap_or(true) || self.mode == Mode::Reset;
        if low {
            if self.mode != Mode::Reset || self.first_eval || self.pow.reset_low_since.is_none() {
                // entering reset (asynchronous full reset, §4.1; HBM3 Fig 3)
                if self.mode != Mode::Reset {
                    self.functional_reset();
                }
                self.mode = Mode::Reset;
                // RESET_n low copies the hard lane repair register into the shadow register (§13.5.15)
                self.remap = crate::remap::Remap::new(self.lane_hard);
                self.pow.reset_low_since = Some(t);
                self.pow.ck_static_since = None;
            }
            return;
        }
        if high && (self.mode == Mode::Reset) && was_low {
            self.reset_released(t, p);
        }
    }
}

/// Convenience used by tests and the stack: all pins released (idle levels).
impl Channel {
    pub(crate) fn idle_outputs(&self) -> PinsOut {
        PinsOut {
            rdqs_t: Bits::known(0),
            rdqs_c: Bits::known(3),
            aerr: Bits::known(0),
            derr: Bits::known(0),
            temp: Bits::known(self.temp_code() as u64),
            cattrip: Bits::bit(self.cattrip_latched || self.mr.cattrip_force()),
            ..PinsOut::default()
        }
    }
}
