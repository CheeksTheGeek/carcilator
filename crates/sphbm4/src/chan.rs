// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! One internal HBM4 channel of a quad channel (SD4): two pseudo channels, mode registers, bank state machines, the timing checker,
//! refresh / RFM / DRFM, power-down and self refresh, the sparse memory and the data path with ECC severity.
//!
//! The channel works in ticks: one tick = one internal CK edge slot (half a CK period). Even ticks are rising edges. It is fed by the
//! PHY layer one `(R[9:0], C[7:0])` pair per tick (`Channel::edge`), emits read bursts (`Out::Read`) and write windows (`Out::Write`)
//! as tick numbers, and receives the captured write beats (`Channel::write_beat`).

use crate::cmd::*;
use crate::mr::{self, ModeRegs};
use crate::mutation;
use crate::rules::{Rule, Violation};
use crate::timing::{CheckMode, Config, Limits, Options, Uninit};
use std::collections::{BTreeMap, HashMap, VecDeque};

/// What the channel asks the PHY to put on / take from the lanes.
#[derive(Clone, Debug)]
#[allow(clippy::large_enum_variant)] // transient value returned per burst, never stored in bulk
pub enum Out {
    /// A read burst: 8 beats of 72-bit words (choice M4); `oe` marks the word bits this PC drives (ECC/SEV only when enabled).
    Read { pc: u8, start_tick: u64, val: [u128; 8], unk: [u128; 8], oe: [u128; 8] },
    /// A write burst whose data arrives from `start_tick` (8 beats of 4 ticks/8... beat = half a tick).
    Write { pc: u8, start_tick: u64 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BState {
    Idle,
    Active,
}

#[derive(Clone, Debug)]
struct Bank {
    state: BState,
    row: u32,
    act_tick: u64,
    /// Tick of the most recent precharge (explicit or auto) and whether it was an auto precharge.
    pre_tick: Option<(u64, bool)>,
    /// Auto precharge scheduled for this tick (the bank is Active until then).
    ap_at: Option<u64>,
    last_rd: Option<u64>,
    /// Tick of the last WR command to this bank (for tWR).
    last_wr: Option<u64>,
    /// Refresh or RFM in progress until this tick, and the rule violated by a command before it.
    busy_until: u64,
    busy_rule: Rule,
    /// Tick of the ACT that opened the row (not a DRFM capture).
    open_tick: u64,
    drfm_row: Option<u32>,
    /// Tick of the latest ACT (capture or open) with DRFM = 1, for tDRFM2PRE.
    drfm_act: Option<u64>,
    last_act: Option<u64>,
    raa: u32,
    last_ref: u64,
    ras_max_reported: bool,
}

impl Bank {
    fn new() -> Bank {
        Bank {
            state: BState::Idle,
            row: 0,
            act_tick: 0,
            pre_tick: None,
            ap_at: None,
            last_rd: None,
            last_wr: None,
            busy_until: 0,
            busy_rule: Rule::tRFCpb,
            open_tick: 0,
            drfm_row: None,
            drfm_act: None,
            last_act: None,
            raa: 0,
            last_ref: 0,
            ras_max_reported: false,
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct ColEv {
    tick: u64,
    bg: u32,
    sid: u8,
    wr: bool,
}

#[derive(Clone, Debug)]
struct Pc {
    banks: Vec<Bank>,
    acts: VecDeque<u64>,
    last_act: Option<(u64, u32)>,
    last_refpb: Option<(u64, u32)>,
    last_pre: Option<u64>,
    last_col: Option<ColEv>,
    last_rd: Option<ColEv>,
    last_wr: Option<ColEv>,
    /// Time of the last REFab/RFMab on this PC.
    last_refab: Option<u64>,
    refab_hist: VecDeque<u64>,
    /// REFpb rounds: per SID a bitmask of banks refreshed in the current round.
    refpb_mask: [u16; 4],
    /// Last read / write with auto-precharge (for tRDPDE / tWRAPDE).
    last_rda: Option<u64>,
    last_wra: Option<u64>,
    last_pre_edge: Option<(u64, bool)>,
    last_refresh_cmd: Option<u64>,
    last_refpb_cmd: Option<u64>,
    ecs_log: [Option<EcsEntry>; 4],
    errcnt: u32,
}

/// One ECS error log entry (Table 122 content, §6.9.4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EcsEntry {
    pub bank: u32,
    pub row: u32,
    pub col: u8,
    /// 1 = CEs, 2 = CEm, 3 = UE (Table 56 priority order).
    pub etype: u8,
}

impl Pc {
    fn new(n: usize) -> Pc {
        Pc {
            banks: vec![Bank::new(); n],
            acts: VecDeque::new(),
            last_act: None,
            last_refpb: None,
            last_pre: None,
            last_col: None,
            last_rd: None,
            last_wr: None,
            last_refab: None,
            refab_hist: VecDeque::new(),
            refpb_mask: [0; 4],
            last_rda: None,
            last_wra: None,
            last_pre_edge: None,
            last_refresh_cmd: None,
            last_refpb_cmd: None,
            ecs_log: [None; 4],
            errcnt: 0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Power {
    /// Power-down entered by reset (§4.1): waiting for the first PDX.
    Reset { armed: u64 },
    Pd { entry: u64 },
    Sr { entry: u64, entry_fs: u64 },
    Run,
}

#[derive(Clone, Copy, Debug)]
struct Cell {
    dq: [u32; 8],
    dq_unk: [u32; 8],
    md: [u8; 8],
    md_unk: [u8; 8],
}

#[derive(Clone, Copy, Debug)]
struct Rise {
    pc: u8,
    /// bank index when the rising command names one, else None
    bank: Option<u32>,
    /// 0 = RNOP or no command, 1 = ACT/PREpb/REFpb/RFMpb (PREpb to another bank may share the cycle), 2 = PREab/REFab/RFMab (only the other PC)
    kind: u8,
}

#[derive(Clone, Debug)]
struct PendWrite {
    pc: u8,
    start_tick: u64,
    bank: u32,
    row: u32,
    col: u8,
    beats: [(u128, u128); 8],
    got: u8,
}

/// An injected storage fault (backdoor, choice M8).
#[derive(Clone, Copy, Debug)]
pub struct Fault {
    pub symbol: u8,
    pub mask: u16,
}

#[derive(Clone, Debug)]
pub struct Channel {
    pub cfg: Config,
    pub opts: Options,
    pub lim: Limits,
    pub idx: u8,
    pub mr: ModeRegs,
    pcs: [Pc; 2],
    now_fs: u64,
    now_ui: u64,
    tick: u64,
    pub viol: Vec<Violation>,
    pub out: Vec<Out>,
    mem: HashMap<u64, Cell>,
    faults: BTreeMap<u64, Vec<Fault>>,
    ecs_cursor: u64,
    act_stage: u8,
    act: (u8, u8, u8, u32, bool),
    col_pending: Option<u8>,
    row_nop: [bool; 2],
    rise: Option<Rise>,
    pd_pending: Option<(bool, u64)>,
    power: Power,
    last_mrs: Option<u64>,
    last_mrs_fs: Option<u64>,
    last_rd_any: Option<u64>,
    last_wr_any: Option<(u64, bool)>,
    blocked: Option<(u64, Rule)>,
    /// MRS allowed from this tick after a self-refresh exit (tXSMRS / tXSMRSF), and the rule it belongs to.
    mrs_gate: Option<(u64, Rule)>,
    first_gate: Option<u64>,
    pending_writes: Vec<PendWrite>,
    pub freq_changed: bool,
    pub temp_c: i32,
    pub cattrip: bool,
    pub counts: BTreeMap<&'static str, u64>,
    pub fec_ce_seen: bool,
    last_pdx: Option<u64>,
    started_run: bool,
    ref_epoch: u64,
}

fn key(pc: u8, bank: u32, row: u32, col: u8) -> u64 {
    ((pc as u64) << 32) | ((bank as u64) << 20) | ((row as u64) << 5) | col as u64
}

impl Channel {
    pub fn new(cfg: &Config, opts: &Options, idx: u8) -> Channel {
        let n = cfg.height.banks_per_pc() as usize;
        Channel {
            cfg: *cfg,
            opts: opts.clone(),
            lim: Limits::new(cfg, opts),
            idx,
            mr: ModeRegs::default(),
            pcs: [Pc::new(n), Pc::new(n)],
            now_fs: 0,
            now_ui: 0,
            tick: 0,
            viol: Vec::new(),
            out: Vec::new(),
            mem: HashMap::new(),
            faults: BTreeMap::new(),
            ecs_cursor: 0,
            act_stage: 0,
            act: (0, 0, 0, 0, false),
            col_pending: None,
            row_nop: [true; 2],
            rise: None,
            pd_pending: None,
            power: Power::Reset { armed: 0 },
            last_mrs: None,
            last_mrs_fs: None,
            last_rd_any: None,
            last_wr_any: None,
            blocked: None,
            mrs_gate: None,
            first_gate: None,
            pending_writes: Vec::new(),
            freq_changed: false,
            temp_c: 40,
            cattrip: false,
            counts: BTreeMap::new(),
            fec_ce_seen: false,
            last_pdx: None,
            started_run: false,
            ref_epoch: 0,
        }
    }

    /// Functional reset (RESET_n LOW or HBM_RESET): mode registers, bank and refresh state go to power-on, memory is kept (undefined in
    /// the standard), CATTRIP is sticky (§4.2).
    pub fn reset(&mut self, armed_tick: u64) {
        let n = self.cfg.height.banks_per_pc() as usize;
        self.pcs = [Pc::new(n), Pc::new(n)];
        self.mr = ModeRegs::default();
        self.act_stage = 0;
        self.col_pending = None;
        self.rise = None;
        self.pd_pending = None;
        self.power = Power::Reset { armed: armed_tick };
        self.last_mrs = None;
        self.last_mrs_fs = None;
        self.last_rd_any = None;
        self.last_wr_any = None;
        self.blocked = None;
        self.mrs_gate = None;
        self.first_gate = None;
        self.pending_writes.clear();
        self.out.clear();
        self.freq_changed = false;
        self.started_run = false;
        self.last_pdx = None;
        self.row_nop = [true; 2];
        self.tick = armed_tick;
    }

    /// Re-resolve the limits (WCK frequency change in self refresh, option changes).
    pub fn retune(&mut self, cfg: &Config) {
        self.cfg = *cfg;
        self.lim = Limits::new(cfg, &self.opts);
        self.freq_changed = true;
    }

    pub fn set_ctx(&mut self, t_fs: u64, ui: u64) {
        self.now_fs = t_fs;
        self.now_ui = ui;
    }

    pub fn last_mrs_fs(&self) -> Option<u64> {
        self.last_mrs_fs
    }
    pub fn in_run(&self) -> bool {
        matches!(self.power, Power::Run)
    }
    pub fn in_power_down(&self) -> bool {
        matches!(self.power, Power::Pd { .. } | Power::Reset { .. })
    }
    pub fn in_self_refresh(&self) -> bool {
        matches!(self.power, Power::Sr { .. })
    }
    pub fn bank_open(&self, pc: u8, bank: u32) -> Option<u32> {
        let b = &self.pcs[pc as usize].banks[bank as usize];
        if b.state == BState::Active { Some(b.row) } else { None }
    }
    pub fn raa(&self, pc: u8, bank: u32) -> u32 {
        self.pcs[pc as usize].banks[bank as usize].raa
    }
    pub fn ecs_log(&self, pc: u8, sid: u8) -> Option<EcsEntry> {
        self.pcs[pc as usize].ecs_log[sid as usize & 3]
    }
    pub fn errcnt(&self, pc: u8) -> u32 {
        self.pcs[pc as usize].errcnt
    }

    // ------------------------------------------------------------------------------------------------------------------------------
    // checker plumbing

    fn violate(&mut self, rule: Rule, cmd: Option<&'static str>, pc: Option<u8>, detail: String) {
        *self.counts.entry(rule.name()).or_insert(0) += 1;
        let v = Violation {
            rule,
            t_fs: self.now_fs,
            ui: self.now_ui,
            chan: pc.map(|p| (self.idx, p)),
            command: cmd,
            detail,
            src: rule.src(),
        };
        if self.opts.check == CheckMode::Strict {
            panic!("{v}");
        }
        self.viol.push(v);
    }

    /// `tick >= since + min`, else violation. `min` goes through the mutation hook.
    #[allow(clippy::too_many_arguments)]
    fn need(&mut self, rule: Rule, tick: u64, since: u64, min: u64, cmd: &'static str, pc: Option<u8>, what: &str) -> bool {
        let m = mutation::adjust(rule, min as i64);
        if (tick as i64) < since as i64 + m {
            self.violate(rule, Some(cmd), pc, format!("{what}: {} ticks after the reference, need >= {}", tick as i64 - since as i64, m));
            return false;
        }
        true
    }

    /// A bank index (SID x 16 + BA) checked against the configuration.
    fn bank_of(&mut self, sid: u8, ba: u8, cmd: &'static str, pc: u8) -> Option<u32> {
        if sid as u32 >= self.cfg.height.sids() {
            self.violate(Rule::cmd_illegal, Some(cmd), Some(pc), format!("SID {sid} does not exist in this stack height (Table 4 notes 6, 8)"));
            return None;
        }
        Some(sid as u32 * 16 + ba as u32)
    }

    // ------------------------------------------------------------------------------------------------------------------------------
    // the per-tick entry

    /// One internal CK edge slot. `row` = R[9:0] (bit i = R_i), `col` = C[7:0].
    pub fn edge(&mut self, tick: u64, row: u16, col: u8) {
        self.tick = tick;
        let rising = tick.is_multiple_of(2);
        self.settle_auto_precharges(tick);
        // power states take over the buses
        match self.power {
            Power::Reset { .. } | Power::Pd { .. } | Power::Sr { .. } => {
                self.edge_powered_down(tick, row, col, rising);
                return;
            }
            Power::Run => {}
        }
        // a PDE / SRE spans the rising and the falling edge: the falling edge must repeat it
        if let Some((is_sre, t0)) = self.pd_pending.take()
            && !rising && t0 + 1 == tick {
                let want = if is_sre { decode_row(row) == decode_row(encode_row(RowCmd::Sre { ecs_low: true })) || matches!(decode_row(row), RowCmd::Sre { .. }) } else { decode_row(row) == RowCmd::Pde };
                if !want {
                    self.violate(Rule::cmd_illegal, Some(if is_sre { "SRE" } else { "PDE" }), None, "PDE/SRE must be driven on both edges of its cycle (Table 37)".into());
                } else {
                    self.enter_power_down(t0, is_sre);
                }
                return;
            }
        self.row_nop[(tick & 1) as usize] = matches!(decode_row(row), RowCmd::Rnop) && self.act_stage == 0;
        // complete the column command whose rising slot came one tick ago
        if !rising
            && let Some(e0) = self.col_pending.take() {
                let c = decode_col(e0, col);
                self.exec_col(tick - 1, c);
            }
        self.exec_row(tick, row, rising);
        if rising {
            // the next slot completes it; CNOP needs no further handling
            let e0 = col;
            match decode_col(e0, 0) {
                ColCmd::Cnop => {
                    self.col_pending = None;
                    self.check_blocked(tick, "CNOP", false, true);
                }
                _ => self.col_pending = Some(e0),
            }
        }
        if tick.is_multiple_of(1024) {
            self.check_ras_max(tick);
        }
    }

    fn check_ras_max(&mut self, tick: u64) {
        let lim = self.lim.tras_max;
        let mut hits = Vec::new();
        for (p, pc) in self.pcs.iter().enumerate() {
            for (i, b) in pc.banks.iter().enumerate() {
                if b.state == BState::Active && !b.ras_max_reported && tick > b.open_tick + lim {
                    hits.push((p as u8, i));
                }
            }
        }
        for (p, i) in hits {
            let t = self.pcs[p as usize].banks[i].open_tick;
            self.pcs[p as usize].banks[i].ras_max_reported = true; // report once
            self.violate(Rule::tRAS_max, None, Some(p), format!("bank {i} open since tick {t}, longer than 9 x tREFI"));
        }
    }

    /// Auto-precharges whose time has come close their bank (pre_tick = the internal precharge time).
    fn settle_auto_precharges(&mut self, tick: u64) {
        for pc in self.pcs.iter_mut() {
            for b in pc.banks.iter_mut() {
                if let Some(at) = b.ap_at
                    && at <= tick
                    && b.state == BState::Active
                {
                    b.state = BState::Idle;
                    b.pre_tick = Some((at, true));
                    b.ap_at = None;
                }
            }
        }
    }

    // ------------------------------------------------------------------------------------------------------------------------------
    // blocked windows (tXP, tXS, tMOD, tINIT5, tRFC)

    /// A command other than RNOP/CNOP while a blocking window is open.
    fn check_blocked(&mut self, tick: u64, cmd: &'static str, is_row: bool, nop: bool) {
        let _ = is_row;
        if nop {
            return;
        }
        if let Some((until, rule)) = self.blocked {
            if tick < until {
                self.violate(rule, Some(cmd), None, format!("{cmd} {} ticks before the end of the window", until - tick));
            } else {
                self.blocked = None;
            }
        }
        if let Some(g) = self.first_gate {
            if tick < g {
                self.violate(Rule::tINIT5, Some(cmd), None, format!("{cmd} within tINIT5 of the power-down exit"));
            } else {
                self.first_gate = None;
            }
        }
        if let Some(m) = self.last_mrs {
            let mm = mutation::adjust(Rule::tMOD, self.lim.tmod as i64);
            if cmd != "MRS" && cmd != "PDE" && cmd != "SRE" && tick >= m + 2 && (tick as i64) < m as i64 + mm {
                self.violate(Rule::tMOD, Some(cmd), None, format!("{cmd} {} ticks after MRS, tMOD = {mm}", tick - m));
            }
        }
    }

    // ------------------------------------------------------------------------------------------------------------------------------
    // power-down / self refresh

    fn edge_powered_down(&mut self, tick: u64, row: u16, col: u8, rising: bool) {
        let r0 = row & 1;
        match self.power {
            Power::Reset { armed } => {
                let rel = tick - armed;
                if r0 == 0 {
                    // tINIT7: R[3:0] = PDE and C[2:0] = CNOP from the first decoded frame for 2 nCK (4 ticks)
                    let t7 = mutation::adjust(Rule::tINIT7, 2 * crate::timing::row("tINIT7", "*").unwrap().min.unwrap().round() as i64);
                    if (rel as i64) < t7 && (row & 0xF != 0b1010 || col & 7 != 7) {
                        self.violate(Rule::tINIT7, None, None, format!("first frames after arming must carry PDE (R[3:0] = LHLH) and CNOP, got R={:#06x} C={:#04x}", row & 0xF, col));
                    }
                } else if rising && row & 0xF == 0xF {
                    let need = 2 * crate::timing::row("tINIT4", "*").unwrap().min.unwrap().round() as i64; // tINIT4 nCK of valid frames before R[3:0] HIGH
                    let m = mutation::adjust(Rule::tINIT4, need);
                    if (rel as i64) < m {
                        self.violate(Rule::tINIT4, Some("PDX"), None, format!("R[3:0] HIGH {rel} ticks after the first valid frame, need >= {m} (tINIT4)"));
                    }
                    self.power = Power::Run;
                    self.started_run = true;
                    self.last_pdx = Some(tick);
                    let t5 = ((self.opts_init5_fs() as u128).div_ceil(self.cfg.tick_fs() as u128)) as i64;
                    self.first_gate = Some((tick as i64 + mutation::adjust(Rule::tINIT5, t5)) as u64);
                    self.blocked = None;
                    self.ref_epoch = tick;
                    for pc in self.pcs.iter_mut() {
                        pc.last_refab = Some(tick);
                    }
                }
            }
            Power::Pd { entry } | Power::Sr { entry, .. } => {
                let sr = matches!(self.power, Power::Sr { .. });
                let rel = tick - entry;
                if r0 == 0 {
                    let win = mutation::adjust(Rule::tCPDED, self.lim.tcpded as i64);
                    if (rel as i64) < win && (row & 0xF != 0b1010 && !(sr && matches!(decode_row(row), RowCmd::Sre { .. }))) && tick > entry + 1 {
                        self.violate(Rule::tCPDED, None, None, format!("only PDE may be driven during tCPDED, got R[3:0]={:#x}", row & 0xF));
                    }
                    if (rel as i64) < win && col & 7 != 7 && tick > entry + 1 {
                        self.violate(Rule::pd_content, None, None, "only CNOP may be driven during tCPDED".into());
                    }
                } else if rising && row & 0xF == 0xF {
                    self.exit_power_down(tick, sr);
                } else if r0 == 1 {
                    self.violate(Rule::cmd_illegal, Some("PDX"), None, format!("power-down / self-refresh exit must carry R[3:0] = HHHH on a rising edge, got {:#x}", row & 0xF));
                }
            }
            _ => {}
        }
    }

    fn opts_init5_fs(&self) -> u64 {
        crate::timing::InitLimits::new(&self.cfg, &self.opts).tinit5_fs
    }

    fn exit_power_down(&mut self, tick: u64, sr: bool) {
        let (entry, entry_fs) = match self.power {
            Power::Pd { entry } => (entry, 0),
            Power::Sr { entry, entry_fs } => (entry, entry_fs),
            _ => unreachable!(),
        };
        let early = false; // an exit inside tCPDED is also inside tPD / tCKSR (= tCPDED + 6 tCK), reported there
        if sr {
            let min_fs = self.lim.tcksr as u128 * self.cfg.tick_fs() as u128;
            let min = mutation::adjust(Rule::tCKSR, (min_fs / self.cfg.tick_fs() as u128) as i64) as i128;
            let el = (self.now_fs - entry_fs) as i128 / self.cfg.tick_fs() as i128;
            if !early && el < min {
                self.violate(Rule::tCKSR, Some("SRX"), None, format!("self refresh lasted {el} ticks, minimum {min}"));
            }
            self.blocked = Some((tick + mutation::adjust(Rule::tXS, self.lim.txs as i64) as u64, Rule::tXS));
            let (g, r) = if self.freq_changed { (self.lim.txsmrsf, Rule::tXSMRSF) } else { (self.lim.txsmrs, Rule::tXSMRS) };
            self.mrs_gate = Some((tick + mutation::adjust(r, g as i64) as u64, r));
            // self refresh: all banks idle, refresh counters keep their elapsed time, REFpb round restarts (§6.3.2.5.2), RAA reset (tRAASRF)
            for pc in self.pcs.iter_mut() {
                for b in pc.banks.iter_mut() {
                    b.state = BState::Idle;
                    b.ap_at = None;
                    b.pre_tick = Some((entry, false));
                    b.raa = 0;
                    b.busy_until = 0;
                }
                pc.refpb_mask = [0; 4];
                let shift = tick - entry;
                if let Some(t) = pc.last_refab.as_mut() {
                    *t += shift;
                }
                pc.refab_hist.iter_mut().for_each(|t| *t += shift);
            }
            self.freq_changed = false;
        } else {
            let m = mutation::adjust(Rule::tPD, self.lim.tpd as i64);
            if !early && (tick as i64) < entry as i64 + m {
                self.violate(Rule::tPD, Some("PDX"), None, format!("power-down lasted {} ticks, minimum {m}", tick - entry));
            }
            let maxm = mutation::adjust(Rule::tPD_max, self.lim.tpd_max as i64);
            if (tick as i64) > entry as i64 + maxm {
                self.violate(Rule::tPD_max, Some("PDX"), None, format!("power-down lasted {} ticks, maximum {maxm}", tick - entry));
            }
            self.blocked = Some((tick + mutation::adjust(Rule::tXP, self.lim.txp as i64) as u64, Rule::tXP));
            // refresh is not performed in power-down: shift the refresh clocks by the elapsed time (the host owns the postponing budget)
        }
        self.power = Power::Run;
        self.last_pdx = Some(tick);
    }

    fn enter_power_down(&mut self, t0: u64, sre: bool) {
        if sre {
            self.power = Power::Sr { entry: t0, entry_fs: self.now_fs.saturating_sub(self.cfg.tick_fs()) };
            for pc in self.pcs.iter_mut() {
                pc.refpb_mask = [0; 4];
            }
            if self.mr.ecssrf() {
                self.ecs_step(0);
                self.ecs_step(1);
            }
        } else {
            self.power = Power::Pd { entry: t0 };
        }
    }

    /// Preconditions of PDE (sre = false) and SRE.
    fn check_pd_entry(&mut self, tick: u64, sre: bool) {
        let cmd = if sre { "SRE" } else { "PDE" };
        let (rl, wl, pl) = (self.mr.rl() as u64, self.mr.wl() as u64, self.mr.pl() as u64);
        let wr = self.mr.wr() as u64;
        let lim = self.lim.clone();
        for p in 0..2usize {
            let pcs = self.pcs[p].clone();
            if let Some(e) = pcs.last_rd {
                let (rule, min) = if sre { (Rule::tRDSRE, 2 * (rl + pl + 3)) } else { (Rule::tRDPDE, 2 * (rl + pl + 2)) };
                self.need(rule, tick, e.tick, min, cmd, Some(p as u8), "READ to entry");
            }
            if let Some(e) = pcs.last_wr {
                let is_ap = pcs.last_wra == Some(e.tick);
                let (rule, min) = match (sre, is_ap) {
                    (false, false) => (Rule::tWRPDE, 2 * (wl + pl + 3) + lim.twr),
                    (false, true) => (Rule::tWRAPDE, 2 * (wl + pl + 3 + wr)),
                    (true, false) => (Rule::tWRSRE, 2 * (wl + pl + 3) + lim.twr + 2 * lim.trp_ck as u64),
                    (true, true) => (Rule::tWRASRE, 2 * (wl + pl + 3 + wr) + 2 * lim.trp_ck as u64),
                };
                self.need(rule, tick, e.tick, min, cmd, Some(p as u8), "WRITE to entry");
            }
            if let Some(t) = pcs.banks.iter().filter_map(|b| b.last_act).max()
                && !sre {
                    self.need(Rule::tACTPDE, tick, t, 2, cmd, Some(p as u8), "ACTIVATE to entry");
                }
            if let Some((t, falling)) = pcs.last_pre_edge
                && !sre {
                    let (rule, min) = if falling { (Rule::tPRPDEF, 3) } else { (Rule::tPRPDER, 2) };
                    self.need(rule, tick, t, min, cmd, Some(p as u8), "PRECHARGE to entry");
                }
            if let Some(t) = pcs.last_refab
                && !sre && pcs.last_refresh_cmd == Some(t) {
                    self.need(Rule::tREFPDE, tick, t, 2, cmd, Some(p as u8), "REFRESH to entry");
                }
            if let Some(t) = pcs.last_refpb_cmd
                && !sre {
                    self.need(Rule::tREFPBPDE, tick, t, 2, cmd, Some(p as u8), "REFpb to entry");
                }
            if sre {
                // all banks precharged with tRP, no refresh in flight
                for (i, b) in pcs.banks.iter().enumerate() {
                    if b.state == BState::Active {
                        self.violate(Rule::state, Some(cmd), Some(p as u8), format!("bank {i} is open at self-refresh entry"));
                    } else if let Some((pt, auto)) = b.pre_tick {
                        let r = if auto { Rule::tDAL } else { Rule::tRP };
                        self.need(r, tick, pt, lim.trp, cmd, Some(p as u8), "precharge to self-refresh entry");
                    }
                    if tick < b.busy_until {
                        self.violate(b.busy_rule, Some(cmd), Some(p as u8), "refresh in progress at self-refresh entry".into());
                    }
                }
            }
        }
        if let Some(m) = self.last_mrs {
            let rule = Rule::tMRSPDE;
            self.need(rule, tick, m, self.lim.tmod, cmd, None, "MRS to entry");
        }
    }

    // ------------------------------------------------------------------------------------------------------------------------------
    // row commands

    fn exec_row(&mut self, tick: u64, row: u16, rising: bool) {
        // ACT continuation slots
        match self.act_stage {
            1 => {
                match decode_act_part2(row) {
                    Some((hi, drfm)) => {
                        self.act.3 = (self.act.3 & 0xFF) | (hi << 8);
                        self.act.4 = drfm;
                        if hi & 0x40 != 0 {
                            self.violate(Rule::cmd_illegal, Some("ACT"), Some(self.act.0), "RA14 must be 0 (Table 4 RA[13:0], erratum E7)".into());
                        }
                        if (hi >> 4) & 3 == 3 {
                            self.violate(Rule::cmd_illegal, Some("ACT"), Some(self.act.0), "RA[13:12] = 11 is invalid (Table 4 note 5)".into());
                        }
                        self.act_stage = 2;
                    }
                    None => {
                        self.violate(Rule::cmd_illegal, Some("ACT"), Some(self.act.0), "second slot of ACT must carry R0 = R1 = HIGH".into());
                        self.act_stage = 0;
                    }
                }
                return;
            }
            2 => {
                self.act_stage = 0;
                match decode_act_part3(row) {
                    Some(lo) => {
                        self.act.3 = (self.act.3 & !0xFF) | lo;
                        let (pc, sid, ba, rowa, drfm) = self.act;
                        self.rise = Some(Rise { pc, bank: Some(sid as u32 * 16 + ba as u32), kind: 1 });
                        self.do_act(tick, pc, sid, ba, rowa & 0x3FFF, drfm);
                    }
                    None => self.violate(Rule::cmd_illegal, Some("ACT"), Some(self.act.0), "third slot of ACT must carry R0 = R1 = HIGH".into()),
                }
                return;
            }
            _ => {}
        }
        let cmd = decode_row(row);
        let name = row_name(&cmd);
        if rising {
            self.rise = Some(Rise { pc: 0, bank: None, kind: 0 });
        }
        match cmd {
            RowCmd::Rnop => {}
            RowCmd::Rfu => self.violate(Rule::cmd_rfu, Some("RFU"), None, format!("row encoding {:#x} is reserved", row & 0xF)),
            RowCmd::ActP1 { pc, sid, ba } => {
                if !rising {
                    self.violate(Rule::cmd_illegal, Some("ACT"), Some(pc), "ACT starts on a rising edge (Table 37)".into());
                } else {
                    self.act = (pc, sid, ba, 0, false);
                    self.act_stage = 1;
                    self.check_blocked(tick, "ACT", true, false);
                    self.rise = Some(Rise { pc, bank: None, kind: 3 });
                }
            }
            RowCmd::Prepb { pc, sid, ba } => {
                self.check_pre_pairing(rising, pc, Some(sid as u32 * 16 + ba as u32), "PREpb");
                self.check_blocked(tick, "PREpb", true, false);
                if let Some(bank) = self.bank_of(sid, ba, "PREpb", pc) {
                    self.do_prepb(tick, pc, bank, rising);
                }
                if rising {
                    self.rise = Some(Rise { pc, bank: Some(sid as u32 * 16 + ba as u32), kind: 1 });
                }
            }
            RowCmd::Preab { pc } => {
                self.check_pre_pairing(rising, pc, None, "PREab");
                self.check_blocked(tick, "PREab", true, false);
                self.do_preab(tick, pc, rising);
                if rising {
                    self.rise = Some(Rise { pc, bank: None, kind: 2 });
                }
            }
            RowCmd::Refpb { pc, sid, ba } | RowCmd::Rfmpb { pc, sid, ba } => {
                let is_rfm = matches!(cmd, RowCmd::Rfmpb { .. });
                self.fall_check(rising, name);
                self.check_blocked(tick, name, true, false);
                if let Some(bank) = self.bank_of(sid, ba, name, pc) {
                    self.rise = Some(Rise { pc, bank: Some(bank), kind: 1 });
                    self.do_refpb(tick, pc, bank, is_rfm);
                }
            }
            RowCmd::Refab { pc, ecs_low } => {
                self.fall_check(rising, name);
                self.check_blocked(tick, name, true, false);
                self.rise = Some(Rise { pc, bank: None, kind: 2 });
                self.do_refab(tick, pc, false, ecs_low);
            }
            RowCmd::Rfmab { pc } => {
                self.fall_check(rising, name);
                self.check_blocked(tick, name, true, false);
                self.rise = Some(Rise { pc, bank: None, kind: 2 });
                self.do_refab(tick, pc, true, false);
            }
            RowCmd::Pde | RowCmd::Sre { .. } => {
                let sre = matches!(cmd, RowCmd::Sre { .. });
                if !rising {
                    self.violate(Rule::cmd_illegal, Some(name), None, "PDE/SRE start on a rising edge".into());
                } else {
                    self.check_blocked(tick, name, true, false);
                    if self.mr.latencies_programmed() || sre || true {
                        self.check_pd_entry(tick, sre);
                    }
                    if let RowCmd::Sre { ecs_low } = cmd {
                        let _ = ecs_low;
                    }
                    self.pd_pending = Some((sre, tick));
                }
            }
        }
    }

    fn fall_check(&mut self, rising: bool, name: &'static str) {
        if !rising {
            self.violate(Rule::cmd_illegal, Some(name), None, format!("{name} is a rising-edge command (Table 37)"));
        }
    }

    /// PRE on a falling edge may share the cycle with a rising command only as Table 39 allows (p.60).
    fn check_pre_pairing(&mut self, rising: bool, pc: u8, bank: Option<u32>, name: &'static str) {
        if rising {
            return;
        }
        if let Some(r) = self.rise {
            if r.kind == 3 {
                return; // ACT slot 2 is not a command slot; handled by the ACT sequence
            }
            let same_pc = r.pc == pc || r.kind == 0;
            if r.kind != 0 && same_pc {
                let ok = match (r.kind, bank, r.bank) {
                    (1, Some(b), Some(rb)) => b != rb,
                    _ => false,
                };
                if !ok {
                    self.violate(Rule::cmd_illegal, Some(name), Some(pc), format!("{name} may not share the cycle with the rising-edge command to the same PC/bank (Table 39)"));
                }
            }
        }
    }

    fn do_act(&mut self, tick: u64, pc: u8, sid: u8, ba: u8, row: u32, drfm: bool) {
        let p = pc as usize;
        self.check_blocked_act(tick);
        let bank = match self.bank_of(sid, ba, "ACT", pc) {
            Some(b) => b as usize,
            None => return,
        };
        if drfm && !self.mr.drfm() {
            // DRFM bit with MR0 DRFM disabled is a plain ACT (the bit is a don't care then): no rule
        }
        let lim = self.lim.clone();
        let bg = bank as u32 / 8;
        let b = self.pcs[p].banks[bank].clone();
        // a second ACT with DRFM = 1 to the open row only captures the row address (§6.3.2.5.5, Fig 35)
        if b.state == BState::Active && drfm && self.mr.drfm() {
            if b.row != row {
                self.violate(Rule::drfm_act, Some("ACT"), Some(pc), format!("DRFM ACT to open bank {bank} row {} names row {row}", b.row));
                return;
            }
            self.need(Rule::tRRDL, tick, b.drfm_act.or(b.last_act).unwrap_or(0), lim.trrdl, "ACT", Some(pc), "DRFM capture ACT after the previous ACT of the bank");
            let bk = &mut self.pcs[p].banks[bank];
            bk.drfm_row = Some(row);
            bk.drfm_act = Some(tick);
            return;
        }
        if b.state == BState::Active {
            self.violate(Rule::state, Some("ACT"), Some(pc), format!("ACT to bank {bank} with row {} open", b.row));
            return;
        }
        if !self.mr.latencies_programmed() {
            self.violate(Rule::init_incomplete, Some("ACT"), Some(pc), "ACT before MR1-MR5 were programmed".into());
        }
        if let Some(ra) = self.raa_limit()
            && b.raa as i64 >= mutation::adjust(Rule::raa_max, ra.1 as i64)
        {
            self.violate(Rule::raa_max, Some("ACT"), Some(pc), format!("bank {bank} RAA count {} reached RAAMMT {}", b.raa, ra.1));
        }
        if let Some(t) = b.last_act {
            self.need(Rule::tRC, tick, t, lim.trc, "ACT", Some(pc), "ACT to ACT, same bank");
        }
        if let Some((pt, auto)) = b.pre_tick {
            let (rule, min) = if auto { (Rule::tDAL, lim.trp) } else { (Rule::tRP, lim.trp) };
            // an ACT lands on a rising edge: a precharge that ends on a falling edge costs the extra half cycle (§6.3.2.4)
            let end = pt + min;
            let min2 = if end % 2 == 1 { min + 1 } else { min };
            self.need(rule, tick, pt, min2, "ACT", Some(pc), "precharge to ACT");
        }
        if tick < b.busy_until {
            self.violate(b.busy_rule, Some("ACT"), Some(pc), format!("ACT {} ticks before the refresh of bank {bank} completes", b.busy_until - tick));
        }
        let pcs = self.pcs[p].clone();
        if let Some((t, g)) = pcs.last_act {
            let (rule, min) = if g == bg { (Rule::tRRDL, lim.trrdl) } else { (Rule::tRRDS, lim.trrds) };
            self.need(rule, tick, t, min, "ACT", Some(pc), "ACT to ACT, different bank");
        }
        if let Some((t, rb)) = pcs.last_refpb
            && rb as usize != bank {
                self.need(Rule::tRREFD, tick, t, lim.trrefd, "ACT", Some(pc), "REFpb to ACT, different bank");
            }
        if let Some(t) = pcs.last_refab
            && pcs.last_refresh_cmd == Some(t) {
                self.need(Rule::tRFCab, tick, t, lim.trfcab, "ACT", Some(pc), "REFab to ACT");
            }
        if pcs.acts.len() >= 4 {
            let t = pcs.acts[pcs.acts.len() - 4];
            self.need(Rule::tFAW, tick, t, lim.tfaw, "ACT", Some(pc), "fifth ACT/REFpb within tFAW");
        }
        let pcm = &mut self.pcs[p];
        pcm.acts.push_back(tick);
        if pcm.acts.len() > 8 {
            pcm.acts.pop_front();
        }
        pcm.last_act = Some((tick, bg));
        let bk = &mut pcm.banks[bank];
        bk.state = BState::Active;
        bk.row = row;
        bk.act_tick = tick;
        bk.open_tick = tick;
        bk.ras_max_reported = false;
        bk.last_act = Some(tick);
        bk.last_rd = None;
        bk.last_wr = None;
        bk.ap_at = None;
        bk.raa += 1;
        bk.drfm_row = None;
        bk.drfm_act = None;
        if drfm && self.mr.drfm() {
            bk.drfm_row = Some(row);
            bk.drfm_act = Some(tick);
        }
    }

    fn check_blocked_act(&mut self, _tick: u64) {}

    /// (RAAIMT, RAAMMT, decrement) when refresh management applies (DEVICE_ID RFM = 1, or an ARFM level selected), else None.
    fn raa_limit(&self) -> Option<(u32, u32, u32)> {
        let lvl = self.mr.rfml();
        if !self.opts.rfm && lvl == 0 {
            return None;
        }
        let imt = 32 + 8 * self.opts.raaimt_code as u32;
        let mmt = (3 + self.opts.raammt_code as u32) * imt;
        let dec = if self.opts.raadec { imt / 2 } else { imt };
        Some((imt, mmt, dec))
    }

    fn do_prepb(&mut self, tick: u64, pc: u8, bank: u32, rising: bool) {
        let p = pc as usize;
        let lim = self.lim.clone();
        let pcs = self.pcs[p].clone();
        if let Some(t) = pcs.last_pre {
            self.need(Rule::tPPD, tick, t, lim.tppd, "PREpb", Some(pc), "PRECHARGE to PRECHARGE, same PC");
        }
        self.pcs[p].last_pre = Some(tick);
        self.pcs[p].last_pre_edge = Some((tick, !rising));
        let b = self.pcs[p].banks[bank as usize].clone();
        if b.state == BState::Active {
            self.close_row_checks(tick, pc, bank as usize, "PREpb");
        } else if tick < b.busy_until {
            self.violate(b.busy_rule, Some("PREpb"), Some(pc), "PREpb to a bank being refreshed".into());
            return;
        }
        let bk = &mut self.pcs[p].banks[bank as usize];
        bk.state = BState::Idle;
        bk.ap_at = None;
        bk.pre_tick = Some((tick, false));
    }

    /// Checks of closing an open row by an explicit precharge at `tick`.
    fn close_row_checks(&mut self, tick: u64, pc: u8, bank: usize, cmd: &'static str) {
        let p = pc as usize;
        let lim = self.lim.clone();
        let b = self.pcs[p].banks[bank].clone();
        self.need(Rule::tRAS, tick, b.open_tick, lim.tras, cmd, Some(pc), "ACT to PRECHARGE");
        if tick as i64 > b.open_tick as i64 + mutation::adjust(Rule::tRAS_max, lim.tras_max as i64) {
            self.violate(Rule::tRAS_max, Some(cmd), Some(pc), "row open longer than 9 x tREFI".into());
        }
        if let Some(r) = b.last_rd {
            self.need(Rule::tRTP, tick, r, lim.trtp, cmd, Some(pc), "READ to PRECHARGE");
        }
        if let Some(w) = b.last_wr {
            let wl = self.mr.wl() as u64;
            self.need(Rule::tWR, tick, w, 2 * (wl + 2) + lim.twr, cmd, Some(pc), "WRITE to PRECHARGE");
        }
        if let Some(d) = b.drfm_act {
            self.need(Rule::tDRFM2PRE, tick, d, lim.tdrfm2pre, cmd, Some(pc), "DRFM ACT to PRECHARGE");
        }
    }

    fn do_preab(&mut self, tick: u64, pc: u8, rising: bool) {
        let p = pc as usize;
        let lim = self.lim.clone();
        if let Some(t) = self.pcs[p].last_pre {
            self.need(Rule::tPPD, tick, t, lim.tppd, "PREab", Some(pc), "PRECHARGE to PRECHARGE, same PC");
        }
        self.pcs[p].last_pre = Some(tick);
        self.pcs[p].last_pre_edge = Some((tick, !rising));
        for i in 0..self.pcs[p].banks.len() {
            let b = self.pcs[p].banks[i].clone();
            if b.state == BState::Active {
                self.close_row_checks(tick, pc, i, "PREab");
                let bk = &mut self.pcs[p].banks[i];
                bk.state = BState::Idle;
                bk.ap_at = None;
                bk.pre_tick = Some((tick, false));
            } else if tick >= b.busy_until && b.pre_tick.is_some() {
                // PREab to an idle bank restarts its precharge time (the most recent PRECHARGE rules, §6.3.2.3)
                self.pcs[p].banks[i].pre_tick = Some((tick, false));
            }
        }
    }

    fn all_idle_check(&mut self, tick: u64, pc: u8, cmd: &'static str) {
        let p = pc as usize;
        let lim = self.lim.clone();
        for i in 0..self.pcs[p].banks.len() {
            let b = self.pcs[p].banks[i].clone();
            if b.state == BState::Active {
                self.violate(Rule::state, Some(cmd), Some(pc), format!("bank {i} is open"));
            } else {
                if let Some((pt, auto)) = b.pre_tick {
                    let r = if auto { Rule::tDAL } else { Rule::tRP };
                    self.need(r, tick, pt, lim.trp, cmd, Some(pc), "precharge to refresh");
                }
                if tick < b.busy_until {
                    self.violate(b.busy_rule, Some(cmd), Some(pc), format!("bank {i} is still being refreshed"));
                }
            }
        }
    }

    fn do_refab(&mut self, tick: u64, pc: u8, rfm: bool, ecs_low: bool) {
        let p = pc as usize;
        let name = if rfm { "RFMab" } else { "REFab" };
        if rfm && self.raa_limit().is_none() {
            return; // RNOP when refresh management is not required (Table 37 note 7, Table 44)
        }
        let lim = self.lim.clone();
        self.all_idle_check(tick, pc, name);
        let pcs = self.pcs[p].clone();
        if let Some(t) = pcs.last_refab
            && pcs.last_refresh_cmd == Some(t) {
                self.need(Rule::tRFCab, tick, t, lim.trfcab, name, Some(pc), "REFRESH to REFRESH");
            }
        if let Some(t) = pcs.last_refpb_cmd {
            self.need(Rule::tRFCpb, tick, t, lim.trfcpb, name, Some(pc), "REFpb to REFab");
        }
        if !rfm {
            // postponing: at most 8 postponed (<= 9 x tREFI between REFab) and at most 9 per tREFI (§6.3.2.5.1)
            let since = pcs.last_refab.unwrap_or(self.ref_epoch);
            let m = mutation::adjust(Rule::tREFI_postpone, (9 * lim.trefi) as i64);
            if self.started_run && (tick as i64) > since as i64 + m {
                self.violate(Rule::tREFI_postpone, Some(name), Some(pc), format!("{} ticks since the previous REFab, maximum 9 x tREFI = {m}", tick - since));
            }
            let pcm = &mut self.pcs[p];
            pcm.refab_hist.push_back(tick);
            while pcm.refab_hist.front().is_some_and(|&t| t + lim.trefi <= tick) {
                pcm.refab_hist.pop_front();
            }
            let n = pcm.refab_hist.len();
            let cap = mutation::adjust(Rule::tREFI_postpone, 9) as usize;
            if n > cap {
                self.violate(Rule::tREFI_postpone, Some(name), Some(pc), format!("{n} REFab within one tREFI, at most 9 (pull-in limit)"));
            }
        }
        let dec = self.raa_limit().map(|r| if rfm { r.0 } else { r.2 }).unwrap_or(0);
        let pcm = &mut self.pcs[p];
        pcm.last_refab = Some(tick);
        pcm.last_refresh_cmd = Some(tick);
        pcm.refpb_mask = [0; 4];
        for b in pcm.banks.iter_mut() {
            b.busy_until = (tick as i64 + mutation::adjust(Rule::tRFCab, lim.trfcab as i64)) as u64;
            b.busy_rule = Rule::tRFCab;
            b.raa = b.raa.saturating_sub(dec);
            b.last_ref = tick;
        }
        if !rfm && ecs_low && self.mr.ecsref() {
            self.ecs_step(pc);
        }
    }

    fn do_refpb(&mut self, tick: u64, pc: u8, bank: u32, rfm: bool) {
        let p = pc as usize;
        let name = if rfm { "RFMpb" } else { "REFpb" };
        if rfm && self.raa_limit().is_none() {
            return;
        }
        let lim = self.lim.clone();
        let b = self.pcs[p].banks[bank as usize].clone();
        if b.state == BState::Active {
            self.violate(Rule::state, Some(name), Some(pc), format!("bank {bank} is open"));
        } else {
            if let Some((pt, auto)) = b.pre_tick {
                self.need(if auto { Rule::tDAL } else { Rule::tRP }, tick, pt, lim.trp, name, Some(pc), "precharge to refresh");
            }
            if tick < b.busy_until {
                self.violate(b.busy_rule, Some(name), Some(pc), "bank is still being refreshed".into());
            }
        }
        let pcs = self.pcs[p].clone();
        let bg = bank / 8;
        if let Some((t, g)) = pcs.last_act {
            let (rule, min) = if g == bg { (Rule::tRRDL, lim.trrdl) } else { (Rule::tRRDS, lim.trrds) };
            self.need(rule, tick, t, min, name, Some(pc), "ACT to REFpb");
        }
        if let Some((t, rb)) = pcs.last_refpb {
            let (rule, min) = if rb == bank { (Rule::tRFCpb, lim.trfcpb) } else { (Rule::tRREFD, lim.trrefd) };
            self.need(rule, tick, t, min, name, Some(pc), "REFpb to REFpb");
        }
        if let Some(t) = pcs.last_refab
            && pcs.last_refresh_cmd == Some(t) {
                self.need(Rule::tRFCab, tick, t, lim.trfcab, name, Some(pc), "REFab to REFpb");
            }
        if pcs.acts.len() >= 4 {
            let t = pcs.acts[pcs.acts.len() - 4];
            self.need(Rule::tFAW, tick, t, lim.tfaw, name, Some(pc), "fifth ACT/REFpb within tFAW");
        }
        let sid = (bank / 16) as usize;
        let bit = 1u16 << (bank % 16);
        if !rfm {
            if pcs.refpb_mask[sid] & bit != 0 {
                self.violate(Rule::refpb_order, Some(name), Some(pc), format!("bank {bank} refreshed again before all banks of SID {sid} were"));
            }
            // per-bank refresh interval: 9 x tREFI
            let since = if b.last_ref == 0 { self.ref_epoch } else { b.last_ref };
            let m = mutation::adjust(Rule::tREFI_postpone, (9 * lim.trefi) as i64);
            if self.started_run && (tick as i64) > since as i64 + m {
                self.violate(Rule::tREFI_postpone, Some(name), Some(pc), format!("bank {bank} not refreshed for {} ticks, maximum 9 x tREFI", tick - since));
            }
        }
        let drfm_pending = rfm && b.drfm_row.is_some();
        let busy = if drfm_pending { mutation::adjust(Rule::tDRFM, lim.trfcpb.max(2 * lim.trrf * self.mr.brc() as u64) as i64) as u64 } else { lim.trfcpb };
        let dec = self.raa_limit().map(|r| if rfm { r.0 } else { r.2 }).unwrap_or(0);
        let pcm = &mut self.pcs[p];
        pcm.acts.push_back(tick);
        if pcm.acts.len() > 8 {
            pcm.acts.pop_front();
        }
        pcm.last_refpb = Some((tick, bank));
        pcm.last_refpb_cmd = Some(tick);
        if !rfm {
            pcm.refpb_mask[sid] |= bit;
            if pcm.refpb_mask[sid] == 0xFFFF {
                pcm.refpb_mask[sid] = 0;
            }
        }
        let bk = &mut pcm.banks[bank as usize];
        bk.busy_until = if drfm_pending { tick + busy } else { (tick as i64 + mutation::adjust(Rule::tRFCpb, busy as i64)) as u64 };
        bk.busy_rule = if drfm_pending { Rule::tDRFM } else { Rule::tRFCpb };
        bk.pre_tick = None;
        bk.raa = if drfm_pending { bk.raa } else { bk.raa.saturating_sub(dec) };
        bk.last_ref = tick;
        if drfm_pending {
            bk.drfm_row = None;
            bk.drfm_act = None;
        }
    }

    // ------------------------------------------------------------------------------------------------------------------------------
    // column commands

    fn exec_col(&mut self, tick: u64, c: ColCmd) {
        let name = col_name(&c);
        match c {
            ColCmd::Cnop => {}
            ColCmd::Rfu => self.violate(Rule::cmd_rfu, Some("RFU"), None, "column encoding is reserved".into()),
            ColCmd::Mrs { ma, op } => self.do_mrs(tick, ma, op),
            ColCmd::Rd { pc, sid, ba, col, ap } => {
                self.check_blocked(tick, name, false, false);
                if let Some(bank) = self.bank_of(sid, ba, name, pc) {
                    self.do_rd(tick, pc, bank, col, ap);
                }
            }
            ColCmd::Wr { pc, sid, ba, col, ap } => {
                self.check_blocked(tick, name, false, false);
                if let Some(bank) = self.bank_of(sid, ba, name, pc) {
                    self.do_wr(tick, pc, bank, col, ap);
                }
            }
        }
    }

    fn col_common(&mut self, tick: u64, pc: u8, bank: u32, wr: bool, name: &'static str) -> bool {
        let p = pc as usize;
        let lim = self.lim.clone();
        let b = self.pcs[p].banks[bank as usize].clone();
        if !self.mr.latencies_programmed() {
            self.violate(Rule::init_incomplete, Some(name), Some(pc), "column command before MR1-MR5 were programmed".into());
        }
        if b.state != BState::Active || b.ap_at.is_some() {
            self.violate(Rule::state, Some(name), Some(pc), format!("{name} to bank {bank} without an open row (or with auto precharge pending)"));
            return false;
        }
        let (rule, min) = if wr { (Rule::tRCDWR, lim.trcdwr) } else { (Rule::tRCDRD, lim.trcdrd) };
        // a DRFM-capture ACT does not restart tRCD (the row was open); only the ACT that opened it counts
        self.need(rule, tick, b.open_tick, min, name, Some(pc), "ACT to column command");
        let bg = bank / 8;
        let sid = (bank / 16) as u8;
        let (rl, wl) = (self.mr.rl() as u64, self.mr.wl() as u64);
        let pcs = self.pcs[p].clone();
        if let Some(l) = pcs.last_col {
            if l.wr == wr {
                let (rule, min) = if l.bg == bg {
                    (Rule::tCCDL, lim.tccdl)
                } else if !wr && l.sid != sid {
                    (Rule::tCCDR, lim.tccdr)
                } else {
                    (Rule::tCCDS, lim.tccds)
                };
                self.need(rule, tick, l.tick, min, name, Some(pc), "column to column");
            } else if l.wr {
                // WRITE -> READ: WL + 2 + tWTR (Table 40)
                let (rule, w) = if l.bg == bg { (Rule::tWTRL, lim.twtrl) } else { (Rule::tWTRS, lim.twtrs) };
                self.need(rule, tick, l.tick, 2 * (wl + 2) + w, name, Some(pc), "WRITE to READ");
            } else {
                // READ -> WRITE: (RL + BL/4 - WL + DW_L + DR_L + 0.5) tCK rounded up (Table 90 note 18; the tWDQS2DQ terms are 0 here)
                let n = (rl + 2 + 1 + 1).saturating_sub(wl) + 1; // + 0.5 rounded up to a whole nCK
                self.need(Rule::tRTW, tick, l.tick, 2 * n, name, Some(pc), "READ to WRITE");
            }
        }
        true
    }

    fn do_rd(&mut self, tick: u64, pc: u8, bank: u32, col: u8, ap: bool) {
        let p = pc as usize;
        let name = if ap { "RDA" } else { "RD" };
        let ok = self.col_common(tick, pc, bank, false, name);
        let lim = self.lim.clone();
        let bg = bank / 8;
        let sid = (bank / 16) as u8;
        let ev = ColEv { tick, bg, sid, wr: false };
        {
            let pcm = &mut self.pcs[p];
            pcm.last_col = Some(ev);
            pcm.last_rd = Some(ev);
            if ap {
                pcm.last_rda = Some(tick);
            }
        }
        self.last_rd_any = Some(tick);
        if !ok {
            return;
        }
        let b = self.pcs[p].banks[bank as usize].clone();
        if let Some(d) = b.drfm_act
            && ap {
                self.need(Rule::tDRFM2PRE, tick, d, lim.tdrfm2pre, name, Some(pc), "DRFM ACT to RDA");
            }
        {
            let bk = &mut self.pcs[p].banks[bank as usize];
            bk.last_rd = Some(tick);
        }
        if ap {
            let rtp = 2 * self.mr.rtp() as u64;
            let ras = (2 * self.mr.ras() as u64).max(lim.tras);
            let at = (tick + rtp).max(b.open_tick + ras);
            self.pcs[p].banks[bank as usize].ap_at = Some(at);
            let _ = lim;
        }
        // data
        let rl = self.mr.rl() as u64;
        let (val, unk, oe) = self.read_burst(pc, bank, b.row, col);
        self.out.push(Out::Read { pc, start_tick: tick + 2 * rl, val, unk, oe });
    }

    fn do_wr(&mut self, tick: u64, pc: u8, bank: u32, col: u8, ap: bool) {
        let p = pc as usize;
        let name = if ap { "WRA" } else { "WR" };
        let ok = self.col_common(tick, pc, bank, true, name);
        let bg = bank / 8;
        let sid = (bank / 16) as u8;
        let ev = ColEv { tick, bg, sid, wr: true };
        {
            let pcm = &mut self.pcs[p];
            pcm.last_col = Some(ev);
            pcm.last_wr = Some(ev);
            if ap {
                pcm.last_wra = Some(tick);
            }
        }
        self.last_wr_any = Some((tick, ap));
        if !ok {
            return;
        }
        let lim = self.lim.clone();
        let b = self.pcs[p].banks[bank as usize].clone();
        if let Some(d) = b.drfm_act
            && ap {
                self.need(Rule::tDRFM2PRE, tick, d, lim.tdrfm2pre, name, Some(pc), "DRFM ACT to WRA");
            }
        self.pcs[p].banks[bank as usize].last_wr = Some(tick);
        let wl = self.mr.wl() as u64;
        if ap {
            let wr = self.mr.wr() as u64;
            let ras = (2 * self.mr.ras() as u64).max(lim.tras);
            let at = (tick + 2 * (wl + 2 + wr)).max(b.open_tick + ras);
            self.pcs[p].banks[bank as usize].ap_at = Some(at);
        }
        let start = tick + 2 * wl;
        self.out.push(Out::Write { pc, start_tick: start });
        self.pending_writes.push(PendWrite { pc, start_tick: start, bank, row: b.row, col, beats: [(0, 0); 8], got: 0 });
    }

    fn do_mrs(&mut self, tick: u64, ma: u8, op: u8) {
        // MRS needs RNOP on the row bus in both slots of its cycle (§6.3.3.4)
        if !(self.row_nop[0] && self.row_nop[1]) {
            self.violate(Rule::cmd_illegal, Some("MRS"), None, "MRS needs RNOP on the row bus (§6.3.3.4)".into());
        }
        if let Some(b) = self.blocked
            && tick < b.0 && b.1 != Rule::tXS {
                self.violate(b.1, Some("MRS"), None, "MRS inside the exit window".into());
            }
        if let Some((until, rule)) = self.mrs_gate {
            if tick < until {
                self.violate(rule, Some("MRS"), None, "MRS before the post-self-refresh MRS window".into());
            } else {
                self.mrs_gate = None;
            }
        } else if let Some((until, _)) = self.blocked {
            let _ = until;
        }
        if let Some(g) = self.first_gate {
            if tick < g {
                self.violate(Rule::tINIT5, Some("MRS"), None, "first MRS within tINIT5 of the power-down exit".into());
            } else {
                self.first_gate = None;
            }
        }
        let lim = self.lim.clone();
        let (rl, pl) = (self.mr.rl() as u64, self.mr.pl() as u64);
        if let Some(t) = self.last_mrs {
            self.need(Rule::tMRD, tick, t, lim.tmrd, "MRS", None, "MRS to MRS");
        }
        if let Some(t) = self.last_rd_any {
            self.need(Rule::tRDMRS, tick, t, 2 * (rl + pl + 2), "MRS", None, "READ to MRS");
        }
        if let Some((t, _)) = self.last_wr_any {
            let wr_ck = (lim.twr_ck + lim.trp_ck) as u64;
            self.need(Rule::tWRMRS, tick, t, 2 * wr_ck.max(pl).max(6), "MRS", None, "WRITE to MRS");
        }
        for p in 0..2usize {
            self.all_idle_check(tick, p as u8, "MRS");
        }
        for (rule, d) in mr::validate(ma, op, &lim, &self.opts) {
            self.violate(rule, Some("MRS"), None, d);
        }
        self.last_mrs = Some(tick);
        self.last_mrs_fs = Some(self.now_fs);
        if (ma as usize) < mr::NUM_MR {
            self.mr.r[ma as usize] = op;
            self.mr.written |= 1 << ma;
            if ma == 9 && op & 0x80 != 0 {
                // ECSRES is self clearing: reset the error logs (§6.9.4)
                self.mr.r[9] &= 0x7F;
                for pc in self.pcs.iter_mut() {
                    pc.ecs_log = [None; 4];
                }
            }
            if ma == 7 {
                self.cattrip |= op & 0x80 != 0;
            }
        }
    }

    // ------------------------------------------------------------------------------------------------------------------------------
    // data path

    fn read_burst(&mut self, pc: u8, bank: u32, row: u32, col: u8) -> ([u128; 8], [u128; 8], [u128; 8]) {
        let k = key(pc, bank, row, col);
        let cell = self.mem.get(&k).copied().unwrap_or(match self.opts.uninit {
            Uninit::X => Cell { dq: [0; 8], dq_unk: [u32::MAX; 8], md: [0; 8], md_unk: [3; 8] },
            Uninit::Zero => Cell { dq: [0; 8], dq_unk: [0; 8], md: [0; 8], md_unk: [0; 8] },
            Uninit::Pattern(p) => Cell { dq: [p; 8], dq_unk: [0; 8], md: [(p & 3) as u8; 8], md_unk: [0; 8] },
        });
        let sev = self.severity(pc, bank, row, col);
        let (sev0, sev1): (u8, u8) = match sev {
            1 => (0xF0, 0),
            2 => (0xF0, 0xF0),
            3 => (0, 0xF0),
            _ => (0, 0),
        };
        let mut val = [0u128; 8];
        let mut unk = [0u128; 8];
        let mut oe = [0u128; 8];
        let pcs = pc as u32;
        let md = self.mr.md();
        let sevr = self.mr.sevr();
        for j in 0..8usize {
            let mut v: u128 = 0;
            let mut u: u128 = 0;
            let mut o: u128 = 0;
            let dq_unk = if sev == 3 { u32::MAX } else { cell.dq_unk[j] };
            v |= (cell.dq[j] as u128 & !(dq_unk as u128)) << (8 + 32 * pcs);
            u |= (dq_unk as u128) << (8 + 32 * pcs);
            o |= 0xFFFF_FFFFu128 << (8 + 32 * pcs);
            if md {
                let mu = if sev == 3 { 3 } else { cell.md_unk[j] };
                v |= ((cell.md[j] & 3 & !mu) as u128) << (4 + 2 * pcs);
                u |= (mu as u128 & 3) << (4 + 2 * pcs);
                o |= 3u128 << (4 + 2 * pcs);
            }
            if sevr {
                let b0 = (sev0 >> j) & 1;
                let b1 = (sev1 >> j) & 1;
                v |= (((b1 << 1) | b0) as u128) << (2 * pcs);
                o |= 3u128 << (2 * pcs);
            }
            val[j] = v;
            unk[j] = u;
            oe[j] = o;
        }
        (val, unk, oe)
    }

    /// 0 = NE, 1 = CEs, 2 = CEm, 3 = UE (Tables 59-60, choice M8).
    fn severity(&mut self, pc: u8, bank: u32, row: u32, col: u8) -> u8 {
        let k = key(pc, bank, row, col);
        let Some(fs) = self.faults.get(&k) else { return 0 };
        let mut syms: Vec<&Fault> = fs.iter().filter(|f| f.mask != 0).collect();
        syms.sort_by_key(|f| f.symbol);
        syms.dedup_by_key(|f| f.symbol);
        match syms.len() {
            0 => 0,
            1 => {
                if syms[0].mask.count_ones() == 1 {
                    let pcm = &self.pcs[pc as usize];
                    if pcm.errcnt > self.opts.errth { 1 } else { 0 }
                } else {
                    2
                }
            }
            _ => 3,
        }
    }

    /// Backdoor: inject a fault into one 16-bit symbol of the codeword of an access (choice M8).
    pub fn inject_fault(&mut self, pc: u8, bank: u32, row: u32, col: u8, symbol: u8, mask: u16) {
        self.faults.entry(key(pc, bank, row, col)).or_default().push(Fault { symbol, mask });
    }

    pub fn clear_faults(&mut self) {
        self.faults.clear();
    }

    /// One ECS operation on the next faulty codeword of the PC (Auto ECS in REFab / self refresh, §6.9.4, Tables 54-57).
    fn ecs_step(&mut self, pc: u8) {
        let cursor = self.ecs_cursor;
        let next = self.faults.range(cursor..).find(|(k, _)| ((*k >> 32) as u8) == pc).map(|(k, v)| (*k, v.clone()));
        let next = next.or_else(|| self.faults.iter().find(|(k, _)| ((**k >> 32) as u8) == pc).map(|(k, v)| (*k, v.clone())));
        let Some((k, fs)) = next else { return };
        self.ecs_cursor = k + 1;
        let mut syms: Vec<u8> = fs.iter().filter(|f| f.mask != 0).map(|f| f.symbol).collect();
        syms.sort();
        syms.dedup();
        let bank = ((k >> 20) & 0x3F) as u32;
        let row = ((k >> 5) & 0x3FFF) as u32;
        let col = (k & 0x1F) as u8;
        let etype = match syms.len() {
            0 => return,
            1 => {
                if fs.iter().filter(|f| f.mask != 0).map(|f| f.mask.count_ones()).sum::<u32>() == 1 {
                    1
                } else {
                    2
                }
            }
            _ => 3,
        };
        let cem = self.mr.ecscem();
        if etype == 1 || (etype == 2 && cem) {
            self.faults.remove(&k); // corrected and written back
        }
        let sid = (bank / 16) as usize & 3;
        let pcm = &mut self.pcs[pc as usize];
        if etype == 1 {
            pcm.errcnt += 1;
        }
        let new = EcsEntry { bank, row, col, etype };
        let upd = match pcm.ecs_log[sid] {
            None => true,
            Some(old) => new.etype >= old.etype, // Table 56: the log keeps the more severe error
        };
        if upd {
            pcm.ecs_log[sid] = Some(new);
        }
    }

    /// A captured write beat (word bits per choice M4) for the burst starting at `start_tick`.
    pub fn write_beat(&mut self, pc: u8, start_tick: u64, beat: usize, word: u128, unk: u128) {
        let Some(i) = self.pending_writes.iter().position(|w| w.pc == pc && w.start_tick == start_tick) else { return };
        let w = &mut self.pending_writes[i];
        w.beats[beat] = (word, unk);
        w.got += 1;
        if w.got == 8 {
            let w = self.pending_writes.remove(i);
            let pcs = pc as u32;
            let md = self.mr.md();
            let mut cell = Cell { dq: [0; 8], dq_unk: [0; 8], md: [0; 8], md_unk: [0; 8] };
            for j in 0..8 {
                let (v, u) = w.beats[j];
                cell.dq[j] = ((v >> (8 + 32 * pcs)) & 0xFFFF_FFFF) as u32;
                cell.dq_unk[j] = ((u >> (8 + 32 * pcs)) & 0xFFFF_FFFF) as u32;
                if md {
                    cell.md[j] = ((v >> (4 + 2 * pcs)) & 3) as u8;
                    cell.md_unk[j] = ((u >> (4 + 2 * pcs)) & 3) as u8;
                }
            }
            self.mem.insert(key(pc, w.bank, w.row, w.col), cell);
            // ECC test mode and fresh data clear injected faults of the location
            self.faults.remove(&key(pc, w.bank, w.row, w.col));
        }
    }

    /// Backdoor memory access (never-written locations: `None`). dq words are DQ[31:0] of beats 0..7.
    pub fn peek(&self, pc: u8, bank: u32, row: u32, col: u8) -> Option<([u32; 8], [u32; 8])> {
        self.mem.get(&key(pc, bank, row, col)).map(|c| (c.dq, c.dq_unk))
    }
    pub fn poke(&mut self, pc: u8, bank: u32, row: u32, col: u8, dq: [u32; 8]) {
        self.mem.insert(key(pc, bank, row, col), Cell { dq, dq_unk: [0; 8], md: [0; 8], md_unk: [0; 8] });
    }

    pub fn drain_violations(&mut self) -> Vec<Violation> {
        std::mem::take(&mut self.viol)
    }
    pub fn drain_out(&mut self) -> Vec<Out> {
        std::mem::take(&mut self.out)
    }

    pub fn mode_registers_bytes(&self) -> [u8; mr::NUM_MR] {
        self.mr.r
    }
}
