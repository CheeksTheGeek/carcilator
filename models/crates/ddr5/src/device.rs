// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The DDR5 device model: `Device::eval(t_ps, &PinsIn) -> PinsOut` (see docs/design/ddr5.md). All checks are named [`Rule`]s.

use crate::command::{decode_first, BankAddr, BlSel, First, Second};
use crate::config::{CheckMode, Config, Geometry, Width};
use crate::crc;
use crate::memory::{EccEvent, Memory};
use crate::mr::{ModeRegisters, MR13_TABLE, RTP_CODES, WR_CODES};
use crate::odt::{self, Odt, Win};
use crate::ppr::{self, Kind as PprKind, Phase as PprPhase, Ppr};
use crate::pins::{Bits, PinsIn, PinsOut};
use crate::rules::{Rule, Violation};
use crate::timing::Timings;
use std::collections::VecDeque;

const NONE: i64 = i64::MIN / 4;

/// Simulation options (all default to the specification).
#[derive(Clone, Copy, Debug)]
pub struct Options {
    /// `defined here`: divide the long power-up waits tINIT1, tINIT3, tINIT4 and tPW_RESET by this factor (simulation speed-up; 1 = spec).
    pub init_div: i64,
    /// `defined here`: ALERT_n assertion delay after a write CRC error, inside tCRC_ALERT 3..13 ns (Table 366).
    pub crc_alert_delay_ps: i64,
    /// `defined here`: ALERT_n pulse width in nCK, inside CRC_ALERT_PW 12..20 nCK (Table 366).
    pub crc_alert_pw_nck: i64,
    /// `defined here`: MR58 (read-only, vendor specific, 3.5.59 Tables 135/136): OP[0] RFM required, OP[4:1] RAAIMT code, OP[7:5] RAAMMT code.
    /// Default 0x69: RFM required, RAAIMT = 32 (16 in FGR), RAAMMT = 3 x RAAIMT = 96.
    pub mr58: u8,
    /// `defined here`: MR59 (read-only, 3.5.60 Tables 137/138): OP[7:6] = RAA decrement per REF (00 = RAAIMT, 01 = RAAIMT x 0.5).
    pub mr59: u8,
    /// `defined here`: code words per full ECS pass (0 = Table 358: 2^23 x density in Gb). A pass is 2^26..2^29 operations, far beyond a
    /// simulation, so tests and the E2E gate shrink the scanned window (the address counters wrap there; MR16-MR20 load at the wrap).
    pub ecs_total_cw: u64,
    /// `defined here`: the average periodic interval of the automatic ECS operations in ps (0 = tECSint of Table 359 = 24 h / passes).
    pub ecs_interval_ps: i64,
    /// `defined here`: divides the hPPR programming time tPGMa / tPGMb (1 s / 2 s, Table 342) by this factor, like `init_div` (1 = spec).
    pub ppr_div: i64,
    /// `defined here`: decode a CS_n pulse in the second-cycle position of a WR / RD / MRR as a non-target ODT command (the other rank's
    /// command, Table 241 note 8). Off by default: with a single rank the held CA of the previous cycle cannot be told from the first cycle
    /// of a command of this rank, so the E2E controller enables it only for its dedicated ODT test.
    pub nt_odt: bool,
}

impl Default for Options {
    fn default() -> Self {
        Options { init_div: 1, crc_alert_delay_ps: 8000, crc_alert_pw_nck: 16, mr58: 0x69, mr59: 0x00, ecs_total_cw: 0, ecs_interval_ps: 0, ppr_div: 1, nt_odt: false }
    }
}

/// An armed test fault: after the next write that completes the code word of `col` in (`bank`, `row`), data bit `bit` of that beat flips in
/// the array (a cell upset; the check bits keep the written value, so the ECC sees a single-bit error).
#[derive(Clone, Copy, Debug)]
pub struct Fault {
    pub bank: u32,
    pub row: u32,
    pub col: u32,
    pub bit: u32,
}

/// Error check and scrub state (4.36).
#[derive(Clone, Debug, Default)]
struct Ecs {
    /// Address counter: code word index within the pass (column, then row, bank, bank group).
    idx: u64,
    /// Error counter EC (rows or code words with errors, counted at the end of each row in row mode).
    ec: u64,
    /// Code words with errors on the current row, and the highest such count of the pass with its (flat bank, row).
    row_errs: u64,
    best: u64,
    best_bank: u32,
    best_row: u32,
    /// An ECS operation happened since the last reset (the mode bits may not change then).
    started: bool,
    /// MR14 OP[7]/OP[5] or MR15 OP[3] changed after the first operation and no reset followed: the next operation is undefined (4.36.1).
    dirty: bool,
    last_auto: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RankState {
    /// RESET_n low.
    Reset,
    /// RESET_n high, CS_n low waiting for tINIT3 / the first exit.
    InitWait,
    Idle,
    SelfRefresh,
    PowerDown,
    /// CA training mode (MPC 0000 0011).
    Catm,
    /// CS training mode (MPC 0000 0001).
    Cstm,
}

#[derive(Clone, Copy, Debug)]
pub struct BankState {
    pub open: bool,
    pub row: u32,
    t_act: i64,
    t_pre: i64,
    t_rd: i64,
    t_wr_end: i64,
    /// Scheduled internal precharge of an auto-precharge command.
    ap_at: i64,
    /// A timing rule was violated for this row: reads return X.
    bad: bool,
}

impl Default for BankState {
    fn default() -> Self {
        BankState { open: false, row: 0, t_act: NONE, t_pre: NONE, t_rd: NONE, t_wr_end: NONE, ap_at: NONE, bad: false }
    }
}

#[derive(Clone, Copy, Debug)]
struct ColCmd {
    t: i64,
    bg: u8,
    bl32: bool,
    /// Last data UI end time (writes: data end; reads unused).
    data_end: i64,
}

#[derive(Clone, Debug)]
struct RdBurst {
    start: i64,
    pre: Vec<bool>,
    post: Vec<bool>,
    ui: Vec<Bits>,
    /// The first UI is a data UI (always); `n` = ui.len().
    mrr: bool,
}

#[derive(Clone, Debug)]
struct WrExpect {
    exp: i64,
    bank: u32,
    row: u32,
    col: u32,
    bl: u32,
    bc8: bool,
    wrp: bool,
    bad: bool,
    t_cmd: i64,
    /// The write of a PPR sequence: its data selects the device and is not stored.
    ppr: bool,
}

#[derive(Clone, Debug)]
struct WrBurst {
    e: WrExpect,
    n_ui: usize,
    k: usize,
    dq: Vec<u16>,
    dmk: Vec<u8>,
    xmask: Vec<u16>,
    start: i64,
    badpre: bool,
}

#[derive(Clone, Copy, Debug)]
struct Pend {
    first: First,
    t0: i64,
    due: u64,
}

#[derive(Clone, Copy, Debug)]
struct Mc {
    kind: u8, // 0 MPC, 1 VrefCA, 2 VrefCS
    frame: u16,
    t_first: i64,
    t_last: i64,
    len: u32,
}

pub struct Device {
    cfg: Config,
    geo: Geometry,
    opt: Options,
    pub tm: Timings,
    tck: i64,
    pub mr: ModeRegisters,
    pub mem: Memory,
    now: i64,
    viol: Vec<Violation>,
    nviol: usize,
    // reset / init
    state: RankState,
    powered: bool,
    reset_fall: i64,
    reset_rise: i64,
    cs_low_since: i64,
    cs_exit: i64,
    init_done: bool,
    // clock
    ck_lv: Option<bool>,
    last_rise: i64,
    periods: VecDeque<i64>,
    edge_n: u64,
    // command assembly
    pend: Option<Pend>,
    low_run: u32,
    mc: Option<Mc>,
    mc_hold: Vec<(u16, u8)>,
    ca_hist: VecDeque<u16>,
    // banks
    banks: Vec<BankState>,
    last_act: i64,
    last_act_bg: Vec<i64>,
    faw: VecDeque<i64>,
    last_pre_any: i64,
    last_rd: Option<ColCmd>,
    last_wr: Option<ColCmd>,
    /// Last write per bank group: Tables 256 and 257 and the tWTR_L window relate every two commands of a bank group, not only neighbours (WR BG0, WR BG1,
    /// WR BG0 at tCCD_S spacing violates tCCD_L_WR between the first and the third; a read of BG0 after both can be inside tWTR_L of the first write).
    /// Reads need no such state: tCCD_L <= 2 x tCCD_S in every bin, so an intervening read at tCCD_S spacing cannot hide a tCCD_L violation.
    bg_wr: Vec<Option<ColCmd>>,
    last_col_bl32: Option<i64>,
    // refresh
    last_refab: i64,
    refab_busy: i64,
    last_refsb: Vec<i64>,
    refsb_any: i64,
    /// The last REFab / per-bank-address REFsb was an RFM command (its busy time is tRFM, Table 378).
    refab_rfm: bool,
    refsb_rfm: Vec<bool>,
    /// Rolling accumulated ACT count per bank (4.41; the checker's shadow of the controller's RAA counter).
    raa: Vec<u32>,
    ecs: Ecs,
    ppr: Ppr,
    odt_dq: Vec<Win>,
    odt_dqs: Vec<Win>,
    /// PDE with CA11 = L: ODT stays on in power down (Table 241 note 16).
    pd_odt: bool,
    /// The rule the first command after the last MRW owes: tMRD, or tMPSMX / tPGMPST_sPPR after the MPSM / sPPR exit MRW.
    mrw_rule: Rule,
    /// Time of the last MRW to a DFE register (MR111, MR112..MR255): the new setting is active tDFE later (Table 20 note 2).
    last_dfe_mrw: i64,
    faults: Vec<Fault>,
    ecc_corrected: u64,
    ecc_due: u64,
    last_ref_any: i64,
    /// Maximum power saving mode (4.12): MR2 OP[3] / (OP[5] with PDA Enumerate ID 15), Table 276.
    mpsm: bool,
    ref_times: VecDeque<i64>,
    ref_started: bool,
    ref_warned: bool,
    // mode-register-class commands
    last_mrw: i64,
    last_mrr: i64,
    last_mpc: i64,
    last_vref: i64,
    last_vref_cs: bool,
    last_wra: i64,
    last_wr_plain: i64,
    refab_fgr: bool,
    t_train_exit: i64,
    train_exit_cats: bool,
    last_mrr_end: i64,
    // zq / dll
    zq_start: i64,
    zq_latch: i64,
    dll_reset: i64,
    tdllk_nck: i64,
    shadow_mr13: u8,
    // power
    t_sre: i64,
    t_pde: i64,
    t_pdx: i64,
    t_srx: i64,
    srx_count: u32,
    last_rd_cmd: i64,
    // data
    rd: Vec<RdBurst>,
    wr_q: VecDeque<WrExpect>,
    wr: Option<WrBurst>,
    wr_end_edge: i64,
    dqs_lv: [Option<bool>; 2],
    dqs_hist: [VecDeque<(i64, bool)>; 2],
    alert: Option<(i64, i64)>,
    // training
    wl_dq: [Option<bool>; 2],
    cstm_out: Bits,
    catm_out: Bits,
    train_t0: i64,
    pda_enum_mode: bool,
    pda_enum_id: u8,
    pda_select: u8,
    manual_ecs_until: i64,
    vref_ca_shadow: u8,
    vref_cs_shadow: u8,
    pub vref_ca: u8,
    pub vref_cs: u8,
    last_cs_low_edge: u64,
}

/// ECS address counter (4.36.2): the column (code word) counter increments first, then the row, the bank and the bank group
/// (bank = flat index bank group x banks per group + bank, so the bank counter wraps into the bank group counter).
pub fn ecs_address(idx: u64, cws_per_row: u64, rows: u64, banks: u64) -> (usize, u32, u32) {
    ((idx % cws_per_row) as usize, ((idx / cws_per_row) % rows) as u32, ((idx / (cws_per_row * rows)) % banks) as u32)
}

/// MR16 (R[7:0]), MR17 (R[15:8]), MR18 (BG[2:0] on OP[6:4], BA[1:0] on OP[3:2], R[17:16] on OP[1:0]), Table 362.
pub fn ecs_row_registers(flat_bank: u32, row: u32, banks_per_group: u32) -> [u8; 3] {
    let (bg, ba) = (flat_bank / banks_per_group, flat_bank % banks_per_group);
    [row as u8, (row >> 8) as u8, ((row >> 16) & 3) as u8 | (ba as u8) << 2 | (bg as u8) << 4]
}

fn lv(t: Bits, c: Bits) -> Option<bool> {
    match (t.level(), c.level()) {
        (Some(a), Some(b)) if a != b => Some(a),
        _ => None,
    }
}

impl Device {
    pub fn new(cfg: Config) -> Device {
        Device::with_options(cfg, Options::default())
    }

    pub fn with_options(cfg: Config, opt: Options) -> Device {
        let geo = cfg.geometry();
        let tm = Timings::resolve(&cfg);
        let nb = geo.banks() as usize;
        let nbg = geo.bank_groups as usize;
        let mut mr = ModeRegisters::default();
        mr.r[58] = opt.mr58;
        mr.r[59] = opt.mr59;
        Device {
            cfg,
            geo,
            opt,
            tm,
            tck: cfg.tck_ps,
            mr,
            mem: Memory::new(geo.cols, cfg.width.bits()),
            now: 0,
            viol: vec![],
            nviol: 0,
            state: RankState::Reset,
            powered: false,
            reset_fall: NONE,
            reset_rise: NONE,
            cs_low_since: NONE,
            cs_exit: NONE,
            init_done: false,
            ck_lv: None,
            last_rise: NONE,
            periods: VecDeque::new(),
            edge_n: 0,
            pend: None,
            low_run: 0,
            mc: None,
            mc_hold: vec![],
            ca_hist: VecDeque::new(),
            banks: vec![BankState::default(); nb],
            last_act: NONE,
            last_act_bg: vec![NONE; nbg],
            faw: VecDeque::new(),
            last_pre_any: NONE,
            last_rd: None,
            last_wr: None,
            bg_wr: vec![None; geo.bank_groups as usize],
            last_col_bl32: None,
            last_refab: NONE,
            refab_busy: NONE,
            last_refsb: vec![NONE; geo.banks_per_group as usize],
            refsb_any: NONE,
            refab_rfm: false,
            refsb_rfm: vec![false; geo.banks_per_group as usize],
            raa: vec![0; nb],
            ecs: Ecs { last_auto: NONE, ..Ecs::default() },
            ppr: Ppr::new(nb, nbg),
            odt_dq: vec![],
            odt_dqs: vec![],
            pd_odt: false,
            mrw_rule: Rule::tMRD,
            last_dfe_mrw: NONE,
            faults: vec![],
            ecc_corrected: 0,
            ecc_due: 0,
            last_ref_any: NONE,
            mpsm: false,
            ref_times: VecDeque::new(),
            ref_started: false,
            ref_warned: false,
            last_mrw: NONE,
            last_mrr: NONE,
            last_mpc: NONE,
            last_vref: NONE,
            last_vref_cs: false,
            last_wra: NONE,
            last_wr_plain: NONE,
            refab_fgr: false,
            t_train_exit: NONE,
            train_exit_cats: false,
            last_mrr_end: NONE,
            zq_start: NONE,
            zq_latch: NONE,
            dll_reset: NONE,
            tdllk_nck: 1024,
            shadow_mr13: 0,
            t_sre: NONE,
            t_pde: NONE,
            t_pdx: NONE,
            t_srx: NONE,
            srx_count: 0,
            last_rd_cmd: NONE,
            rd: vec![],
            wr_q: VecDeque::new(),
            wr: None,
            wr_end_edge: NONE,
            dqs_lv: [None; 2],
            dqs_hist: [VecDeque::new(), VecDeque::new()],
            alert: None,
            wl_dq: [None; 2],
            cstm_out: Bits::known(0),
            catm_out: Bits::known(0),
            train_t0: NONE,
            pda_enum_mode: false,
            pda_enum_id: 0xf,
            pda_select: 0xf,
            manual_ecs_until: NONE,
            vref_ca_shadow: 0x2d,
            vref_cs_shadow: 0x2d,
            vref_ca: 0x2d,
            vref_cs: 0x2d,
            last_cs_low_edge: 0,
        }
    }

    pub fn config(&self) -> &Config {
        &self.cfg
    }
    pub fn state(&self) -> RankState {
        self.state
    }
    pub fn banks(&self) -> &[BankState] {
        &self.banks
    }
    /// Drain and return the violations reported since the last call.
    pub fn take_violations(&mut self) -> Vec<Violation> {
        std::mem::take(&mut self.viol)
    }
    /// All violations ever reported (count).
    pub fn violation_count(&self) -> usize {
        self.nviol
    }
    pub fn violations(&self) -> &[Violation] {
        &self.viol
    }
    pub fn rl(&self) -> i64 {
        self.mr.cl().unwrap_or(22)
    }
    pub fn wl(&self) -> i64 {
        self.rl() - 2
    }
    /// Resolved limit in nCK of a named timing row (the value the checker enforces).
    /// Whether `name` has a numeric minimum (symbolic rows such as tRDPDEN are resolved by the device, not tabulated).
    pub fn has_nck(&self, name: &str) -> bool {
        self.tm.has_min(name)
    }

    pub fn nck(&self, name: &str) -> i64 {
        self.tm.min(name).nck
    }
    pub fn is_2n(&self) -> bool {
        !self.mr.mode_1n()
    }

    fn v(&mut self, rule: Rule, msg: String) {
        let viol = Violation { time_ps: self.now, rule, msg };
        self.nviol += 1;
        if self.cfg.check == CheckMode::Fatal {
            panic!("{viol}");
        }
        self.viol.push(viol);
    }

    /// Report `rule` when fewer than `nck` clocks passed since `since` (a time in ps, `NONE` = never).
    fn need(&mut self, rule: Rule, since: i64, nck: i64, what: &str) -> bool {
        #[cfg(feature = "mutation")]
        let nck = nck + crate::mutation::rule_delta(rule.name());
        if since == NONE || nck <= 0 {
            return true;
        }
        let lim = nck * self.tck;
        if self.now - since < lim {
            self.v(rule, format!("{what}: {} ps since the previous event, need {} nCK = {} ps", self.now - since, nck, lim));
            return false;
        }
        true
    }

    /// Like [`Device::need`] for a limit in ps that is compared exactly (no rounding to the clock): hPPR programming time, tPGMPST.
    fn need_ps(&mut self, rule: Rule, since: i64, ps: i64, what: &str) -> bool {
        #[cfg(feature = "mutation")]
        let ps = ps + crate::mutation::rule_delta(rule.name());
        if since == NONE || ps <= 0 {
            return true;
        }
        if self.now - since < ps {
            self.v(rule, format!("{what}: {} ps since the previous event, need {ps} ps", self.now - since));
            return false;
        }
        true
    }

    fn lit(&self, key: &str, v: i64) -> i64 {
        #[cfg(feature = "mutation")]
        {
            v + crate::mutation::lit_delta(key)
        }
        #[cfg(not(feature = "mutation"))]
        {
            let _ = key;
            v
        }
    }

    // ------------------------------------------------------------------ eval
    pub fn eval(&mut self, t: i64, p: &PinsIn) -> PinsOut {
        self.now = t;
        self.track_cs(t, p);
        self.handle_reset(t, p);
        if self.state != RankState::Reset {
            let l = lv(p.ck_t, p.ck_c);
            match (self.ck_lv, l) {
                (Some(false), Some(true)) => self.on_rise(t, p),
                (Some(true), Some(false)) => self.on_fall(t, p),
                _ => {}
            }
            if l.is_some() {
                self.ck_lv = l;
            }
            self.handle_dqs(t, p);
        } else {
            self.ck_lv = lv(p.ck_t, p.ck_c);
        }
        self.outputs(t)
    }

    fn track_cs(&mut self, t: i64, p: &PinsIn) {
        match p.cs_n.level() {
            Some(false) => {
                if self.cs_low_since == NONE {
                    self.cs_low_since = t;
                }
            }
            Some(true) => {
                if self.cs_low_since != NONE && self.state == RankState::InitWait && self.cs_exit == NONE {
                    // CS_n rises for the first time after RESET_n high: it must have been low for tINIT3.
                    let lim = 4_000_000_000 / self.opt.init_div.max(1);
                    let lim = self.lit("tINIT3_ps", lim);
                    if t - self.reset_rise < lim {
                        self.v(Rule::tINIT3, format!("CS_n high {} ps after RESET_n high (min {} ps)", t - self.reset_rise, lim));
                    }
                    self.cs_exit = t;
                }
                self.cs_low_since = NONE;
            }
            None => {}
        }
    }

    fn handle_reset(&mut self, t: i64, p: &PinsIn) {
        match p.reset_n.level() {
            Some(false) => {
                if self.state != RankState::Reset {
                    self.reset_all();
                    self.reset_fall = t;
                } else if self.reset_fall == NONE {
                    self.reset_fall = t;
                }
            }
            Some(true) => {
                if self.state == RankState::Reset && self.reset_fall != NONE {
                    // RESET_n rising edge.
                    let lim = if self.powered { 1_000_000 } else { 200_000_000 } / self.opt.init_div.max(1);
                    let lim = self.lit("tINIT1_ps", lim);
                    if t - self.reset_fall < lim {
                        let r = if self.powered { Rule::tPW_RESET } else { Rule::tINIT1 };
                        self.v(r, format!("RESET_n low for {} ps (min {} ps)", t - self.reset_fall, lim));
                    }
                    let cs_ok = self.cs_low_since != NONE && t - self.cs_low_since >= self.lit("tINIT2_ps", 10_000);
                    if !cs_ok {
                        self.v(Rule::tINIT2, "CS_n not low at least tINIT2 (10 ns) before RESET_n high".to_string());
                    }
                    self.reset_rise = t;
                    self.state = RankState::InitWait;
                    self.powered = true;
                    self.cs_exit = NONE;
                }
            }
            None => {
                if self.state != RankState::Reset || self.reset_fall != NONE {
                    self.v(Rule::x_clock, "RESET_n is X/Z".to_string());
                }
            }
        }
    }

    fn reset_all(&mut self) {
        let keep_mem = std::mem::replace(&mut self.mem, Memory::new(self.geo.cols, self.cfg.width.bits()));
        // Array contents survive a reset in practice only if the host re-initialises; the model keeps them (DRAM cells are not cleared by RESET_n).
        self.mem = keep_mem;
        let (cfg, opt, powered, viol, nviol, cs_low) = (self.cfg, self.opt, self.powered, std::mem::take(&mut self.viol), self.nviol, self.cs_low_since);
        let mem = std::mem::take(&mut self.mem);
        let faults = std::mem::take(&mut self.faults);
        let hard = std::mem::take(&mut self.ppr.hard);
        *self = Device::with_options(cfg, opt);
        self.faults = faults;
        self.ppr.hard = hard; // hPPR is permanent (a fuse): it survives RESET_n, sPPR does not (4.29.2)
        self.powered = powered;
        self.cs_low_since = cs_low; // a pin history, not device state: tINIT2 counts across a reset
        self.viol = viol;
        self.nviol = nviol;
        self.mem = mem;
    }

    fn on_fall(&mut self, _t: i64, _p: &PinsIn) {}

    fn on_rise(&mut self, t: i64, p: &PinsIn) {
        self.edge_n += 1;
        if self.last_rise != NONE {
            self.periods.push_back(t - self.last_rise);
            if self.periods.len() > 200 {
                self.periods.pop_front();
            }
            if self.periods.len() == 200 {
                let avg = self.periods.iter().sum::<i64>() as f64 / 200.0;
                let gi = self.cfg.grade_index();
                let (mn, mx) = (crate::generated::TCK_MIN_PS[gi] as f64, crate::generated::TCK_MAX_PS[gi] as f64);
                #[cfg(feature = "mutation")]
                let (mn, mx) = (mn + crate::mutation::rule_delta("tCK(avg)") as f64, mx);
                if avg < mn || avg >= mx {
                    self.v(Rule::tCK_avg, format!("average clock period {avg:.1} ps outside [{mn}, {mx}) ps"));
                    self.periods.clear();
                }
            }
        }
        self.last_rise = t;
        if self.state == RankState::InitWait && self.cs_exit != NONE {
            // first command window tracking is done in dispatch
        }
        if self.state == RankState::InitWait && self.cs_exit == NONE {
            return; // CS_n is held low for tINIT3: the CA pins are don't care
        }
        let cs = p.cs_n;
        let ca = p.ca;
        // Remember the CA history for the multi-cycle MPC setup check.
        let ca_known = ca.unk & 0x3fff == 0;
        let frame = (ca.val & 0x3fff) as u16;
        if cs.level().is_none() {
            self.v(Rule::x_cmd, "CS_n is X/Z at a CK rising edge".to_string());
            self.ca_hist_push(if ca_known { Some(frame) } else { None });
            return;
        }
        let low = cs.level() == Some(false);
        self.sweep(t);
        if !low {
            if self.state == RankState::SelfRefresh && (1..self.lit("tCSL_SRexit_nck", 3) as u32).contains(&self.srx_count) {
                self.v(Rule::tCSL_SRexit, format!("SRX with only {} NOP cycles with CS_n low (min 3 nCK)", self.srx_count));
                self.srx_count = 0;
            }
            if self.state == RankState::Catm && self.low_run >= 2 {
                let run = self.low_run;
                if run > self.lit("tCATM_CS_Exit_max", 8) as u32 {
                    self.v(Rule::tCATM_CS_Exit, format!("CATM exit CS_n low for {run} cycles (2..8)"));
                }
                self.exit_train(t);
            }
            self.low_run = 0;
            if self.state == RankState::Cstm {
                self.cstm_out = Bits::known(1);
            }
            self.finish_mc(false);
            self.mc_hold_check(frame, ca_known);
            if let Some(pd) = self.pend
                && self.edge_n >= pd.due {
                    self.pend = None;
                    if ca_known {
                        self.exec2(pd.first, pd.t0, Second { raw: frame });
                    } else {
                        self.v(Rule::x_cmd, "CA is X/Z in the second cycle of a two-cycle command".to_string());
                    }
                }
            self.ca_hist_push(if ca_known { Some(frame) } else { None });
            return;
        }
        // CS_n low.
        self.low_run += 1;
        let consecutive = self.last_cs_low_edge + 1 == self.edge_n;
        self.last_cs_low_edge = self.edge_n;
        if let Some(pd) = self.pend
            && self.edge_n >= pd.due {
                self.pend = None;
                self.v(Rule::cs_second, format!("CS_n low in the second cycle of {:?}", pd.first));
            }
        if !ca_known {
            self.v(Rule::x_cmd, format!("CA[13:0] has X/Z bits at a CS_n-low edge (CA = {:#x}, unknown {:#x})", ca.val, ca.unk & 0x3fff));
            self.ca_hist_push(None);
            return;
        }
        if self.is_2n() && consecutive && self.state == RankState::Idle && !self.mc_extends(frame) && self.low_run == 2 {
            self.v(Rule::cs_2n, "two consecutive CS_n low cycles in 2N mode".to_string());
        }
        if self.opt.nt_odt && !consecutive && self.nt_odt(t) {
            self.ca_hist_push(Some(frame));
            return;
        }
        self.dispatch(t, frame);
        self.ca_hist_push(Some(frame));
    }

    fn ca_hist_push(&mut self, f: Option<u16>) {
        // a None (unknown) frame is stored as an impossible value
        self.ca_hist.push_back(f.unwrap_or(0xffff));
        if self.ca_hist.len() > 4 {
            self.ca_hist.pop_front();
        }
    }

    fn mc_extends(&self, frame: u16) -> bool {
        self.mc.is_some_and(|m| m.frame == frame)
    }

    /// Apply scheduled internal precharges (auto-precharge) up to `t`.
    fn sweep(&mut self, t: i64) {
        for b in &mut self.banks {
            if b.open && b.ap_at != NONE && b.ap_at <= t {
                b.open = false;
                b.t_pre = b.ap_at;
                b.ap_at = NONE;
            }
        }
        self.rd.retain(|r| t < r.start + (r.ui.len() as i64 + 8) * 2 * (self.tck / 2 + 1));
    }

    // ------------------------------------------------------------------ dispatch
    fn dispatch(&mut self, t: i64, frame: u16) {
        let first = decode_first(frame);
        match self.state {
            RankState::Reset => {}
            RankState::InitWait => {
                // The first command after the CS_n exit.
                if self.cs_exit == NONE {
                    return; // CS_n low during the tINIT3 hold: everything is ignored
                }
                if self.low_run == 1 && !matches!(first, First::Nop) || matches!(first, First::Mpc { .. } | First::Mrw { .. }) {
                    // Table 11 + steps 5-6: tINIT4 after CS_n high (Te), NOPs for tINIT5 (Te..Tf), then tXPR from Tf
                    let e4 = self.lit("tINIT4_ps", 2_000_000 / self.opt.init_div.max(1));
                    let te = self.cs_exit + e4;
                    let n5 = self.nck("tINIT5");
                    let tx = self.nck("tXPR");
                    if t < te {
                        self.v(Rule::tINIT4, format!("command {} ps after CS_n exit (min {e4})", t - self.cs_exit));
                    }
                    self.need(Rule::tINIT5, te, n5, "first command after the tINIT4 wait");
                    self.need(Rule::tXPR, te + n5 * self.tck, tx, "first command after the tINIT5 NOPs");
                    self.state = RankState::Idle;
                    self.init_done = true;
                    self.dispatch(t, frame);
                }
            }
            RankState::SelfRefresh => {
                if matches!(first, First::Nop) {
                    self.srx_count += 1;
                    if self.srx_count >= self.lit("tCSL_SRexit_nck", 3) as u32 {
                        self.srx_exit(t);
                    }
                } else {
                    self.v(Rule::state, format!("{first:?} while in self refresh"));
                }
            }
            RankState::PowerDown => {
                if matches!(first, First::Nop) {
                    let since = self.t_pde;
                    let n = self.nck("tPD");
                    self.need(Rule::tPD, since, n, "PDX");
                    self.state = RankState::Idle;
                    self.t_pdx = t;
                } else {
                    self.v(Rule::state, format!("{first:?} while in power down"));
                }
            }
            RankState::Catm => self.catm_sample(t, frame, first),
            RankState::Cstm => {
                // each CK edge with CS_n low is sampled and returned; exit by MPC 0000 0000
                self.cstm_out = Bits::known(0);
                let e = self.lit("tCSTM_Entry_nck", self.nck("tCSTM_Entry"));
                if let First::Mpc { op: 0 } = first {
                    self.exit_train(t);
                } else if self.train_t0 != NONE && t - self.train_t0 < e * self.tck && self.low_run == 1 {
                    self.v(Rule::tCSTM_Entry, "CS sampled inside tCSTM_Entry".to_string());
                }
            }
            RankState::Idle => {
                if self.mr.write_leveling() && !matches!(first, First::Mrw { .. } | First::Nop | First::Mpc { .. })
                    && matches!(first, First::Mrr { .. }) {
                        self.v(Rule::wl_mode, "MRR during write leveling".to_string());
                    }
                self.execute_first(t, frame, first)
            }
        }
    }

    fn execute_first(&mut self, t: i64, frame: u16, first: First) {
        // 4.12.1: in MPSM Idle the DRAM ignores every command except MRW, ODT, PDE and SRE (it does not respond to them)
        if self.mpsm && !matches!(first, First::Mrw { .. } | First::Pde { .. } | First::Sre | First::Sref | First::Nop) {
            return;
        }
        // multi-cycle MPC / VrefCA / VrefCS (MR2 OP[4] = 0)
        let mc_kind = match first {
            First::Mpc { .. } => Some(0u8),
            First::VrefCa { .. } => Some(1),
            First::VrefCs { .. } => Some(2),
            First::Sre | First::Sref => Some(3),
            _ => None,
        };
        let multi = mc_kind == Some(3) || !self.mr.cs_single();
        if let Some(m) = self.mc {
            if m.frame == frame && Some(m.kind) == mc_kind && multi {
                let m2 = Mc { len: m.len + 1, t_last: t, ..m };
                self.mc = Some(m2);
                return;
            }
            self.finish_mc(false);
        }
        if let (Some(k), true) = (mc_kind, multi) {
            // setup: the CA bus must have held this frame for the three preceding cycles
            let n = self.lit("tMC_MPC_Setup", 3) as usize;
            let ok = self.ca_hist.len() >= n && self.ca_hist.iter().rev().take(n).all(|&f| f == frame);
            if !ok && k != 3 {
                self.v(Rule::tMC_MPC_Setup, format!("CA not stable for {n} cycles before the multi-cycle command"));
            }
            self.mc = Some(Mc { kind: k, frame, t_first: t, t_last: t, len: 1 });
            return;
        }
        // PDA select: MRW/MPC/VrefCA only when selected (4.16 Table 295)
        self.exec1(t, first);
        if first.two_cycle() {
            let ui = if self.is_2n() { 2 } else { 1 };
            self.pend = Some(Pend { first, t0: t, due: self.edge_n + ui });
        }
    }

    fn finish_mc(&mut self, _force: bool) {
        let Some(m) = self.mc.take() else { return };
        if m.kind == 3 {
            // SRE/SREF: CS_n low for at least tCSL (Table 270)
            let n = self.nck("tCSL");
            if (m.len as i64) < n + self.lit("tCSL_nck", 0) {
                self.v(Rule::tCSL, format!("self refresh entry with CS_n low for {} cycles (min {n})", m.len));
            }
            let first = decode_first(m.frame);
            let save = self.now;
            self.now = m.t_first;
            self.exec1(m.t_first, first);
            self.now = save;
            return;
        }
        let (mn, mx) = (self.lit("tMPC_CS_min", 4) as u32, self.lit("tMPC_CS_max", 8) as u32);
        if m.len < mn || m.len > mx {
            self.v(Rule::mpc_cs, format!("CS_n low for {} cycles (3.5..8 nCK)", m.len));
            return;
        }
        self.mc_hold = vec![(m.frame, self.lit("tMC_MPC_Hold", 3) as u8)];
        let first = decode_first(m.frame);
        let save = self.now;
        self.now = m.t_first;
        self.exec1(m.t_first, first);
        self.now = save;
        match first {
            First::Mpc { .. } => self.last_mpc = m.t_last,
            First::Sre | First::Sref => {}
            _ => {
                self.last_vref = m.t_last;
                self.last_vref_cs = matches!(first, First::VrefCs { .. });
            }
        }
    }

    fn mc_hold_check(&mut self, frame: u16, known: bool) {
        if let Some((f, n)) = self.mc_hold.pop() {
            if !known || frame != f {
                self.v(Rule::tMC_MPC_Hold, "CA changed within tMC_MPC_Hold after a multi-cycle command".to_string());
            } else if n > 1 {
                self.mc_hold.push((f, n - 1));
            }
        }
    }

    fn srx_exit(&mut self, t: i64) {
        self.state = RankState::Idle;
        self.srx_count = 0;
        self.t_srx = t;
        let t_sre = self.t_sre;
        if t_sre != NONE {
            self.auto_ecs_in_self_refresh(t_sre, t);
        }
        // 4.13.6: the postponed-REFab count does not change in self refresh, so the time spent there does not age the last refresh
        if self.last_ref_any != NONE && self.t_sre != NONE {
            self.last_ref_any += t - self.t_sre;
        }
        // tXS / tXS_DLL are checked by every following command.
    }

    // ------------------------------------------------------------------ first-cycle execution
    fn bank_idx(&self, b: BankAddr) -> Option<usize> {
        let (bgs, bpg) = (self.geo.bank_groups, self.geo.banks_per_group);
        if (b.bg as u32) < bgs && (b.ba as u32) < bpg { Some((b.bg as u32 * bpg + b.ba as u32) as usize) } else { None }
    }

    /// Common pre-checks of every non-NOP command: mode-register-class blackout, SR/PD exit, refresh busy.
    fn common(&mut self, first: First) {
        if matches!(first, First::Nop) {
            return;
        }
        let (mrw, mrr, mpc, vref) = (self.last_mrw, self.last_mrr, self.last_mpc, self.last_vref);
        let nmrd = self.nck("tMRD");
        if self.ppr.exit_kind == Some(PprKind::Hard) {
            let (te, lim) = (self.ppr.t_exit, self.lit("tPGMPST_ps", self.tm.min("tPGMPST").ps));
            self.need_ps(Rule::tPGMPST, te, lim, "command after the hPPR exit");
        }
        if !matches!(first, First::Mrw { .. }) {
            // 4.12.4 Table 277: MPSM exit to the first valid command delay tMPSMX = tMRD; 4.29.2.1 Table 344: tPGMPST_sPPR = tMRD
            let r = self.mrw_rule;
            self.need(r, mrw, nmrd, "command after MRW");
        }
        let nmrr = self.nck("tMRR");
        self.need(Rule::tMRR, mrr, nmrr, "command after MRR");
        let nmpc = self.nck("tMPC_Delay");
        self.need(Rule::tMPC_Delay, mpc, nmpc, "command after MPC");
        if vref != NONE {
            if self.last_vref_cs {
                let nv = self.nck("tVrefCS_Delay");
                self.need(Rule::tVrefCS_Delay, vref, nv, "command after VrefCS");
            } else {
                let nv = self.nck("tVrefCA_Delay");
                self.need(Rule::tVrefCA_Delay, vref, nv, "command after VrefCA");
            }
        }
        if self.manual_ecs_until != NONE && self.now < self.manual_ecs_until {
            self.v(Rule::tECSc, "command inside tECSc of a manual ECS operation".to_string());
        }
        if self.t_train_exit != NONE {
            let (r, name) = if self.train_exit_cats { (Rule::tCATM_Exit_Delay, "tCATM_Exit_Delay") } else { (Rule::tCSTM_Exit_Delay, "tCSTM_Exit_Delay") };
            let (n, tx) = (self.nck(name), self.t_train_exit);
            self.need(r, tx, n, "command after training mode exit");
        }
        if matches!(first, First::Rd { .. } | First::Wr { .. } | First::Wrp { .. }) {
            // Table 20 note 2: a new DFE setting is active tDFE after the MRW; a data burst before it would use an undefined equalizer (defined here)
            let (d, n) = (self.last_dfe_mrw, self.nck("tDFE"));
            self.need(Rule::tDFE, d, n, "RD / WR after an MRW to a DFE register");
        }
        let srx = self.t_srx;
        if srx != NONE {
            let n = self.nck("tXS");
            self.need(Rule::tXS, srx, n, "command after self refresh exit");
            if matches!(first, First::Rd { .. }) {
                let d = self.nck("tXS_DLL");
                self.need(Rule::tXS_DLL, srx, d.max(self.tdllk_nck), "read after self refresh exit");
            }
        }
        let pdx = self.t_pdx;
        let n = self.nck("tXP");
        self.need(Rule::tXP, pdx, n, "command after power down exit");
        if self.zq_latch != NONE {
            let n = self.nck("tZQLAT");
            let s = self.zq_latch;
            self.need(Rule::tZQLAT, s, n, "command after ZQCal latch");
        }
    }

    fn exec1(&mut self, t: i64, first: First) {
        if matches!(first, First::Rfu1 | First::Rfu2) {
            self.v(Rule::cmd_rfu, format!("RFU command encoding {first:?}"));
            return;
        }
        // Table 241 note 27: without MR58 OP[0] the CA9 bit of REF/RFM is only required to be valid: the command is a REF
        let first = match first {
            First::RfmAb if !self.rfm_required() => First::RefAb { rir: false, rm: false },
            First::RfmSb { ba } if !self.rfm_required() => First::RefSb { ba, rir: false, rm: false },
            f => f,
        };
        if self.ppr_gate(first) {
            return;
        }
        if matches!(first, First::PreAb | First::PreSb { .. } | First::PrePb { .. }) {
            self.ppr_pre(t, first);
        }
        self.common(first);
        match first {
            First::Nop | First::Rfu1 | First::Rfu2 => {}
            First::Act { bank, row_lo } => self.act_first(t, bank, row_lo),
            First::Wr { .. } | First::Rd { .. } | First::Wrp { .. } | First::Mrw { .. } | First::Mrr { .. } => {
                // second cycle completes the command
                self.col_first_checks(first);
            }
            First::VrefCa { op } | First::VrefCs { op } => {
                let cs = matches!(first, First::VrefCs { .. });
                if self.pda_blocked() {
                    return;
                }
                if cs {
                    self.vref_cs_shadow = op;
                } else {
                    self.vref_ca_shadow = op;
                }
                self.last_vref = t;
                self.last_vref_cs = cs;
            }
            First::RefAb { .. } | First::RfmAb => self.refab(t, matches!(first, First::RfmAb)),
            First::RefSb { ba, .. } | First::RfmSb { ba } => self.refsb(t, ba, matches!(first, First::RfmSb { .. })),
            First::PreAb => {
                self.ppd_check();
                self.pre_all(t)
            }
            First::PreSb { ba } => {
                self.ppd_check();
                self.pre_sb(t, ba)
            }
            First::PrePb { bank } => match self.bank_idx(bank) {
                Some(i) => {
                    self.ppd_check();
                    self.pre_bank(t, i)
                }
                None => self.v(Rule::state, format!("PRE to a bank that does not exist: {bank:?}")),
            },
            First::Sre | First::Sref => self.sre(t),
            First::Pde { odt_persist } => {
                self.pd_odt = odt_persist;
                self.pde(t)
            }
            First::Mpc { op } => {
                if !self.pda_blocked_mpc(op) {
                    self.mpc(t, op);
                }
                self.last_mpc = t;
            }
        }
    }

    fn pda_blocked(&mut self) -> bool {
        // 4.16 Table 295: with a Select ID that differs from the Enumerate ID the device ignores MRW/MPC/VrefCA.
        self.pda_select != 0xf && self.pda_select != self.pda_enum_id
    }

    fn pda_blocked_mpc(&mut self, op: u8) -> bool {
        // MPCs that execute regardless of the select ID: PDA enumerate/select programming and exits (4.16 Table 295).
        let always = matches!(op, 0x0a | 0x0b) || (op & 0xf0) == 0x60 || (op & 0xf0) == 0x70;
        !always && self.pda_blocked()
    }

    fn all_idle(&self) -> bool {
        self.banks.iter().all(|b| !b.open)
    }

    fn act_first(&mut self, t: i64, bank: BankAddr, row_lo: u32) {
        // The row high bits arrive in the second cycle: do all bank/timing checks there.
        let _ = (t, bank, row_lo);
    }

    fn col_first_checks(&mut self, _first: First) {}

    // ------------------------------------------------------------------ second-cycle execution
    fn exec2(&mut self, first: First, t0: i64, s: Second) {
        let save = self.now;
        self.now = t0;
        match first {
            First::Act { bank, row_lo } => {
                let row = row_lo | (s.row_hi() << 4);
                self.act(t0, bank, row);
            }
            First::Rd { bank, bl } => self.rd_cmd(t0, bank, bl, s),
            First::Wr { bank, bl } => self.wr_cmd(t0, bank, bl, s, false),
            First::Wrp { bank } => {
                if !s.wrp_marker() {
                    self.v(Rule::cmd_rfu, "WRP second cycle CA11 must be H".to_string());
                }
                self.wr_cmd(t0, bank, BlSel::Default, s, true)
            }
            First::Mrw { ma } => self.mrw(t0, ma, s),
            First::Mrr { ma } => self.mrr(t0, ma, s),
            _ => {}
        }
        self.now = save;
    }

    fn act(&mut self, t: i64, bank: BankAddr, row: u32) {
        let Some(i) = self.bank_idx(bank) else {
            self.v(Rule::state, format!("ACT to a bank that does not exist: {bank:?}"));
            return;
        };
        if row >= (1u32 << self.geo.row_bits) {
            self.v(Rule::state, format!("ACT row {row:#x} beyond the {}-bit row address of the density", self.geo.row_bits));
        }
        let mut bad = false;
        if self.banks[i].open {
            self.v(Rule::state, format!("ACT to bank {bank:?} that already has row {} open", self.banks[i].row));
            bad = true;
        }
        let (tact, tpre) = (self.banks[i].t_act, self.banks[i].t_pre);
        let n = self.nck("tRC");
        bad |= !self.need(Rule::tRC, tact, n, "ACT to ACT same bank");
        let n = self.nck("tRP");
        bad |= !self.need(Rule::tRP, tpre, n, "PRE to ACT same bank");
        let kb = if self.geo.page_kb == 1 { "1K" } else { "2K" };
        let nrs = self.nck(&format!("tRRD_S({kb})"));
        let nrl = self.nck(&format!("tRRD_L({kb})"));
        let bg = bank.bg as usize;
        for g in 0..self.geo.bank_groups as usize {
            let la = self.last_act_bg[g];
            if g == bg {
                bad |= !self.need(Rule::tRRD_L, la, nrl, "ACT to ACT same bank group");
            } else {
                bad |= !self.need(Rule::tRRD_S, la, nrs, "ACT to ACT different bank group");
            }
        }
        if self.faw.len() >= 4 {
            let oldest = self.faw[self.faw.len() - 4];
            let nf = self.nck(&format!("tFAW_{kb}"));
            bad |= !self.need(Rule::tFAW, oldest, nf, "fifth ACT inside tFAW");
        }
        // refresh interaction
        let (lr, rbusy) = (self.last_refab, self.refab_busy);
        if lr != NONE {
            let r = if self.refab_rfm { Rule::tRFM } else if self.refab_fgr { Rule::tRFC2 } else { Rule::tRFC1 };
            bad |= !self.need(r, lr, rbusy, "ACT after REFab");
        }
        let ba = bank.ba as usize;
        let (ls, lany) = (self.last_refsb[ba], self.refsb_any);
        if ls != NONE {
            let n = self.nck("tRFCsb");
            let r = if self.refsb_rfm[ba] { Rule::tRFM } else { Rule::tRFCsb };
            bad |= !self.need(r, ls, n, "ACT to a bank refreshed by REFsb");
        }
        // 4.41 Table 379: with RFM required the RAA count of the bank may not exceed RAAMMT
        if self.rfm_required() {
            let mmt = self.lit("RAAMMT_n", self.raa_mmt() as i64) as u32;
            if self.raa[i] >= mmt {
                self.v(Rule::RAAMMT, format!("ACT to bank {bank:?} with RAA = {} (RAAMMT = {mmt})", self.raa[i]));
            }
            self.raa[i] = (self.raa[i] + 1).min(mmt);
        }
        if lany != NONE {
            let n = self.nck("tREFSBRD");
            bad |= !self.need(Rule::tREFSBRD, lany, n, "ACT after REFsb");
        }
        self.check_refresh_overdue();
        if self.ppr.phase == PprPhase::Armed {
            self.ppr.phase = PprPhase::Target { bank: i, row };
        }
        let b = &mut self.banks[i];
        b.open = true;
        b.row = row;
        b.t_act = t;
        b.ap_at = NONE;
        b.bad = bad;
        self.last_act = t;
        self.last_act_bg[bg] = t;
        self.faw.push_back(t);
        if self.faw.len() > 8 {
            self.faw.pop_front();
        }
    }

    fn check_refresh_overdue(&mut self) {
        if !self.ref_started || self.mpsm {
            return;
        }
        let lim = self.tm.trefi_ps(self.mr.fgr(), false) * self.lit("tREFI_mult", if self.mr.fgr() { 9 } else { 5 }); // 4.13.6: 5 x tREFI1 normal, 9 x tREFI2 FGR (revision 2020)
        if self.last_ref_any != NONE && self.now - self.last_ref_any > lim && !self.ref_warned {
            self.ref_warned = true;
            let m = format!("no refresh for {} ps (limit 5 x tREFI = {} ps)", self.now - self.last_ref_any, lim);
            self.v(Rule::tREFI_postpone, m);
        }
    }

    fn burst_len(&self, bl: BlSel) -> (u32, bool) {
        // (data UIs, bc8)
        // 3.5.1 MR0 OP[1:0]: 00 fixed BL16, 01 BC8 OTF (BL16 default), 10 fixed BL32, 11 BL32 OTF (BL16 default); CA5 = L selects the alternate
        match (self.mr.bl_code(), bl) {
            (1, BlSel::Alt) => (8, true),
            (2, _) | (3, BlSel::Alt) => (32, false),
            _ => (16, false),
        }
    }

    fn open_check(&mut self, t: i64, bank: BankAddr, what: &str) -> Option<usize> {
        let i = self.bank_idx(bank);
        let Some(i) = i else {
            self.v(Rule::state, format!("{what} to a bank that does not exist: {bank:?}"));
            return None;
        };
        if !self.banks[i].open {
            self.v(Rule::state, format!("{what} to bank {bank:?} with no open row"));
            return Some(i);
        }
        let tact = self.banks[i].t_act;
        let n = self.nck("tRCD");
        if !self.need(Rule::tRCD, tact, n, what) {
            self.banks[i].bad = true;
        }
        let _ = t;
        Some(i)
    }

    fn burst_beats(&self, col: u32, n_ui: u32, bc8: bool, read: bool) -> Vec<u32> {
        let mut v = Vec::with_capacity(n_ui as usize);
        for i in 0..n_ui {
            let beat = if read {
                match n_ui {
                    32 => (col & !0x1f) + (((((i >> 2) & 7) ^ ((col >> 2) & 7)) << 2) | (i & 3)),
                    8 if bc8 => (col & !7) + (((((i >> 2) & 1) ^ ((col >> 2) & 1)) << 2) | (i & 3)),
                    _ => (col & !0xf) + (((((i >> 2) & 3) ^ ((col >> 2) & 3)) << 2) | (i & 3)),
                }
            } else {
                match n_ui {
                    32 => (col & !0x1f) + i,
                    8 => (col & !7) + i,
                    _ => (col & !0xf) + i,
                }
            };
            v.push(beat & (self.geo.cols - 1));
        }
        v
    }

    fn rd_cmd(&mut self, t: i64, bank: BankAddr, bl: BlSel, s: Second) {
        let Some(i) = self.open_check(t, bank, "RD") else { return };
        let (n_ui, bc8) = self.burst_len(bl);
        if self.mr.read_crc() && n_ui == 32 {
            self.v(Rule::mr_combination, "read CRC with BL32 is not modelled".to_string());
        }
        // CAS to CAS
        let (nccd_s, nccd_l) = (self.nck("tCCD_S"), self.nck("tCCD_L"));
        let bg = bank.bg;
        let mut bad = self.banks[i].bad;
        if let Some(p) = self.last_rd {
            let same = p.bg == bg;
            let (r, n) = if same { (Rule::tCCD_L, nccd_l) } else { (Rule::tCCD_S, nccd_s) };
            bad |= !self.need(r, p.t, n, "RD to RD");
            if p.bl32 {
                bad |= !self.need(Rule::tCCD_BL32, p.t, 16, "read after BL32");
            }
        }
        if let Some(p) = self.last_wr {
            let same = p.bg == bg;
            // write to read: from the end of the write data
            let (r, n) = if same && s.ap() && self.banks[i].t_wr_end == p.data_end {
                // 4.7.4 Table 252 note 5: tWTRA replaces tWTR_L for the same bank when the read has auto precharge
                (Rule::tWTRA, self.nck("tWTRA"))
            } else if same {
                (Rule::tWTR_L, self.nck("tWTR_L"))
            } else {
                (Rule::tWTR_S, self.nck("tWTR_S"))
            };
            bad |= !self.need(r, p.data_end, n, "WR to RD");
        }
        if let Some(q) = self.bg_wr[bg as usize]
            && self.last_wr.is_some_and(|p| p.bg != bg)
        {
            let n = self.nck("tWTR_L");
            bad |= !self.need(Rule::tWTR_L, q.data_end, n, "WR to RD (same bank group, not adjacent)");
        }
        if self.dll_reset != NONE {
            let n = self.tdllk_nck;
            let s0 = self.dll_reset;
            bad |= !self.need(Rule::tDLLK, s0, n, "RD after DLL RESET");
        }
        if self.mr.read_preamble_training() {
            self.v(Rule::rd_train_mode, "RD while read preamble training is enabled (MRR only)".to_string());
        }
        self.last_rd = Some(ColCmd { t, bg, bl32: n_ui == 32,  data_end: NONE });
        if n_ui == 32 {
            self.last_col_bl32 = Some(t);
        }
        self.last_rd_cmd = t;
        self.banks[i].t_rd = t;
        self.banks[i].bad |= bad;
        let col = s.rd_col();
        let row = self.ppr.phys_row(i, self.geo.banks_per_group, self.banks[i].row);
        let beats = self.burst_beats(col, n_ui, bc8, true);
        let mut ui: Vec<Bits> = Vec::new();
        let w = self.cfg.width.bits();
        let mut worst = EccEvent::None;
        for &b in &beats {
            let (v, x) = if bad {
                (0, ((1u32 << w) - 1) as u16)
            } else {
                // 4.35: the DRAM corrects any single-bit error before returning the data and does not write the correction back
                let (v, x, ev) = self.mem.read_ecc(i as u32, row, b);
                worst = match (worst, ev) {
                    (EccEvent::Due, _) | (_, EccEvent::Due) => EccEvent::Due,
                    (EccEvent::None, e) | (e, EccEvent::None) => e,
                    (a, _) => a,
                };
                (v, x)
            };
            ui.push(Bits::new(v as u32, x as u32));
        }
        match worst {
            EccEvent::Corrected(_) => self.ecc_corrected += 1,
            EccEvent::Due => self.ecc_due += 1,
            EccEvent::None => {}
        }
        let mut data = ui.clone();
        if bc8 && self.mr.read_crc() {
            for _ in 0..8 {
                data.push(Bits::known((1u32 << w) - 1));
            }
        }
        if self.mr.read_crc() && n_ui <= 16 {
            self.append_crc(&mut data, bc8);
        }
        self.start_read(t, data, false);
        self.odt_read(t, n_ui as i64 / 2);
        if s.ap() {
            let end = t + (self.rl() + data_clocks(n_ui)) * self.tck;
            let _ = end;
            let (nr, nras) = (self.mr.rtp_nck().unwrap_or(self.nck("tRTP")).max(self.nck("tRTP")), self.nck("tRAS"));
            let at = (t + nr * self.tck).max(self.banks[i].t_act + nras * self.tck);
            self.banks[i].ap_at = at;
        }
    }

    fn append_crc(&mut self, data: &mut Vec<Bits>, bc8: bool) {
        let w = self.cfg.width.bits();
        let words: Vec<u16> = data.iter().map(|b| if b.unk != 0 { 0 } else { b.val as u16 }).collect();
        let xs = data.iter().any(|b| b.unk != 0);
        let nn = w / 4;
        let (mut c0, mut c1) = (0u32, 0u32);
        for n in 0..nn {
            let d = crc::nibble_data(&words, n, bc8);
            let c = crc::crc8(d) as u32;
            c0 |= (c & 0xf) << (4 * n);
            c1 |= (c >> 4) << (4 * n);
        }
        if xs {
            data.push(Bits::x(w));
            data.push(Bits::x(w));
        } else {
            data.push(Bits::known(c0));
            data.push(Bits::known(c1));
        }
    }

    fn start_read(&mut self, t: i64, data: Vec<Bits>, mrr: bool) {
        let pre = self.mr.rd_pre_bits().map(|b| b.to_vec()).unwrap_or_else(|| vec![true, false]);
        let post = if self.mr.rd_post_15() { vec![false, true, false] } else { vec![false] };
        let start = t + self.rl() * self.tck;
        self.rd.push(RdBurst { start, pre, post, ui: data, mrr });
    }

    fn wr_cmd(&mut self, t: i64, bank: BankAddr, bl: BlSel, s: Second, wrp: bool) {
        let Some(i) = self.open_check(t, bank, if wrp { "WRP" } else { "WR" }) else { return };
        let (n_ui, bc8) = self.burst_len(bl);
        if wrp && (bc8 || n_ui == 8) {
            self.v(Rule::state, "Write Pattern supports only BL16/BL32 (4.1 note 18)".to_string());
        }
        let bg = bank.bg;
        let rmw = self.cfg.width != Width::X4 && (bc8 || s.partial()) && !wrp;
        let mut bad = self.banks[i].bad;
        let (nccd_s, nl_wr, nl_wr2) = (self.nck("tCCD_S"), self.nck("tCCD_L_WR"), self.nck("tCCD_L_WR2"));
        if let Some(p) = self.last_wr {
            if p.bg == bg {
                let (r, n) = if self.cfg.width == Width::X4 || rmw { (Rule::tCCD_L_WR, nl_wr) } else { (Rule::tCCD_L_WR2, nl_wr2) };
                bad |= !self.need(r, p.t, n, "WR to WR same bank group");
            } else {
                bad |= !self.need(Rule::tCCD_S, p.t, nccd_s, "WR to WR different bank group");
            }
            if p.bl32 {
                bad |= !self.need(Rule::tCCD_BL32, p.t, 16, "write after BL32");
            }
        }
        if let Some(q) = self.bg_wr[bg as usize]
            && self.last_wr.is_some_and(|p| p.bg != bg)
        {
            let (r, n) = if self.cfg.width == Width::X4 || rmw { (Rule::tCCD_L_WR, nl_wr) } else { (Rule::tCCD_L_WR2, nl_wr2) };
            bad |= !self.need(r, q.t, n, "WR to WR (same bank group, not adjacent)");
        }
        if let Some(p) = self.last_rd {
            // read to write (Table 252): CL - CWL + RBL/2 + 2 + (tRPST - 0.5) + tWPRE
            let post = if self.mr.rd_post_15() { 1 } else { 0 };
            let wpre = self.mr.wpre_tck().unwrap_or(2);
            let rbl2 = if p.bl32 { 16 } else { 8 };
            let n = (self.rl() - self.wl()) + rbl2 + 2 + post + wpre;
            bad |= !self.need(Rule::tRTW, p.t, n, "RD to WR");
        }
        let wl = self.wl();
        let crc_on = {
            let (lo, up) = self.mr.write_crc();
            lo || up
        };
        let data_clocks_n = (n_ui as i64 + if crc_on { 2 } else { 0 } + 1) / 2;
        let data_end = t + (wl + data_clocks_n) * self.tck;
        self.last_wr = Some(ColCmd { t, bg, bl32: n_ui == 32, data_end: t + (wl + wbl2(n_ui, bc8)) * self.tck });
        self.bg_wr[bg as usize] = self.last_wr;
        if n_ui == 32 {
            self.last_col_bl32 = Some(t);
        }
        self.banks[i].t_wr_end = data_end;
        if s.ap() {
            self.last_wra = t;
        } else {
            self.last_wr_plain = t;
        }
        self.banks[i].bad |= bad;
        let col = s.wr_col();
        let mut ppr_wr = false;
        if let PprPhase::Target { bank: tb, row: tr } = self.ppr.phase {
            let kind = self.ppr.kind;
            let wrong_cmd = n_ui != 16 || bc8 || wrp || s.partial() || (kind == Some(PprKind::Hard)) != s.ap();
            if tb != i {
                self.ppr_fail(Rule::ppr_cmd, "WR to another bank than the PPR fail row".to_string());
            } else if wrong_cmd {
                self.ppr_fail(Rule::ppr_cmd, "the PPR write is a BL16 WRA (hPPR) or WR (sPPR) (4.29.1.1 step 6, 4.29.2.1 step 7)".to_string());
            } else {
                ppr_wr = true;
                self.ppr.phase = PprPhase::Wrote { bank: tb, row: tr, t_wr: t, exec: false };
            }
        }
        let bpg = self.geo.banks_per_group;
        let e = WrExpect {
            exp: t + wl * self.tck,
            bank: i as u32,
            row: self.ppr.phys_row(i, bpg, self.banks[i].row),
            col,
            bl: n_ui,
            bc8,
            wrp,
            bad: self.banks[i].bad,
            t_cmd: t,
            ppr: ppr_wr,
        };
        if s.ap() && !ppr_wr {
            let (nw, nras) = (self.nck("tWR"), self.nck("tRAS"));
            let at = (data_end + nw * self.tck).max(self.banks[i].t_act + nras * self.tck);
            self.banks[i].ap_at = at;
        }
        if !ppr_wr {
            self.odt_write(t, n_ui as i64 / 2);
        }
        self.wr_q.push_back(e);
    }

    // ------------------------------------------------------------------ MRW / MRR
    fn mrw(&mut self, t: i64, ma: u8, s: Second) {
        if self.pda_blocked() {
            return;
        }
        if !self.all_idle() {
            self.v(Rule::mr_all_idle, "MRW with a row open".to_string());
        }
        let nw = self.nck("tMRW");
        let m = self.last_mrw;
        self.need(Rule::tMRW, m, nw, "MRW to MRW");
        let nmrd = self.nck("tMRD");
        if self.mrw_rule != Rule::tMRD {
            let r = self.mrw_rule;
            self.need(r, m, nmrd, "MRW after the exit MRW");
        }
        let (mp, mv) = (self.last_mpc, self.last_vref);
        self.need(Rule::tMRD, mp, nmrd, "MRW after MPC");
        self.need(Rule::tMRD, mv, nmrd, "MRW after VrefCA/CS");
        if self.last_mrr_end != NONE {
            let n = self.rl() + 9;
            let me = self.last_mrr;
            self.need(Rule::tMRR, me, n, "MRW after MRR data (CL + BL/2 + 1)");
        }
        self.last_mrw = t;
        self.mrw_rule = Rule::tMRD;
        if s.cw() {
            if matches!(self.ppr.phase, PprPhase::Keys(_)) {
                self.ppr_fail(Rule::ppr_guard, "MRW with CW = H inside the guard key sequence".to_string());
            }
            return; // CW = H: the DRAM ignores the MRW (Table 241 note 13)
        }
        let op = s.mrw_op();
        if matches!(self.ppr.phase, PprPhase::Keys(_)) && ma != 23 && ma != 24 {
            self.ppr_fail(Rule::ppr_guard, format!("MRW to MR{ma} inside the guard key sequence"));
        }
        if ma == 24 {
            self.ppr_key(t, op, m);
            return; // MR24 is write-only: nothing is stored
        }
        if ma == 23 && !self.ppr_mr23(t, op) {
            return;
        }
        let was = self.mpsm;
        self.write_mr(ma, op);
        if ma == 2 || ma == 1 {
            self.update_mpsm(was);
        }
    }

    /// 4.12 Table 276: MPSM is entered by MR2 OP[3] = 1, or MR2 OP[5] = 1 on the device whose PDA Enumerate ID is 15; it is left
    /// when neither holds. Data retention is not guaranteed in any MPSM state (4.12): the array becomes unknown on entry (defined here);
    /// mode registers and the soft-PPR state are preserved.
    fn update_mpsm(&mut self, was: bool) {
        let r2 = self.mr.r[2];
        let now = r2 & 0x08 != 0 || (r2 & 0x20 != 0 && self.pda_enum_id == 0xf);
        self.mpsm = now;
        if now && !was {
            self.mem.clear();
            self.ref_started = false;
            self.last_ref_any = NONE;
            self.ref_times.clear();
        }
        if was && !now {
            self.mrw_rule = Rule::tMPSMX;
            // the refresh obligation restarts at the exit (no REF is owed for the time spent in MPSM, 4.12.1)
            self.ref_started = false;
            self.last_ref_any = NONE;
            self.ref_times.clear();
        }
    }

    /// Whether the device is in a maximum power saving mode state (idle, power down or deep power down).
    pub fn in_mpsm(&self) -> bool {
        self.mpsm
    }

    fn write_mr(&mut self, ma: u8, op: u8) {
        let ro = matches!(ma, 1 | 11 | 12 | 16..=20 | 31 | 54..=57 | 58 | 59);
        if ro {
            self.v(Rule::mr_reserved, format!("MRW to read-only register MR{ma}"));
            return;
        }
        match ma {
            0 => {
                let code = (op >> 2) & 0x1f;
                if code > 22 {
                    self.v(Rule::mr_reserved, format!("MR0 CL code {code:#x} reserved"));
                    return;
                }
                let cl = 22 + 2 * code as i64;
                let min = self.cfg.bin_cl() as i64;
                if cl < min {
                    self.v(Rule::mr_cl, format!("CL {cl} below the bin's CL {min} (tAA)"));
                }
                if op & 0x80 != 0 {
                    self.v(Rule::mr_reserved, "MR0 OP[7] is RFU".to_string());
                }
                if matches!(op & 3, 2 | 3) && self.cfg.width != Width::X4 {
                    self.v(Rule::mr_reserved, "BL32 is optional and x4 only (4.2.1)".to_string());
                }
            }
            2 => {
                // OP[2] is MPC-only (2N mode); OP[6] reserved
                if (op ^ self.mr.r[2]) & 0x04 != 0 {
                    self.v(Rule::mr_reserved, "MR2 OP[2] (2N mode) is programmed only by MPC".to_string());
                    return;
                }
            }
            5 => {
                if op & 0x20 != 0 && self.cfg.width == Width::X4 {
                    self.v(Rule::mr_combination, "DM enable on a x4 device".to_string());
                }
                if op & 0x10 != 0 && self.cfg.width != Width::X8 {
                    self.v(Rule::mr_combination, "TDQS enable on a non-x8 device".to_string());
                }
                let (lo, up) = self.mr.write_crc();
                if op & 0x20 != 0 && (lo || up) {
                    self.v(Rule::mr_combination, "DM enable with write CRC enabled".to_string());
                }
            }
            6 => {
                let (wr, rtp) = ((op & 0xf) as usize, (op >> 4) as usize);
                match WR_CODES.get(wr) {
                    None => self.v(Rule::mr_reserved, format!("MR6 WR code {wr} reserved")),
                    Some(&c) => {
                        let need = self.nck("tWR");
                        if c < need {
                            self.v(Rule::mr_wr, format!("WR {c} nCK below tWR = {need} nCK"));
                        }
                    }
                }
                match RTP_CODES.get(rtp) {
                    None => self.v(Rule::mr_reserved, format!("MR6 tRTP code {rtp} reserved")),
                    Some(&c) => {
                        let need = self.nck("tRTP");
                        if c < need {
                            self.v(Rule::mr_rtp, format!("tRTP {c} nCK below {need} nCK"));
                        }
                    }
                }
            }
            8 => {
                let (r, w) = (op & 7, (op >> 3) & 3);
                if r > 4 || w == 0 || op & 0x20 != 0 {
                    self.v(Rule::mr_reserved, format!("MR8 reserved preamble code (read {r}, write {w})"));
                    return;
                }
            }
            13 => {
                let c = (op & 0xf) as usize;
                match MR13_TABLE.get(c) {
                    None => {
                        self.v(Rule::mr_reserved, format!("MR13 code {c} reserved"));
                        return;
                    }
                    Some(&(l, _, d)) => {
                        let need = self.nck("tCCD_L");
                        if l < need {
                            self.v(Rule::mr_tccd_l, format!("MR13 tCCD_L {l} nCK below the AC-table {need} nCK"));
                        }
                        self.tdllk_nck = d;
                    }
                }
            }
            50 => {
                let wc = op & 6 != 0;
                if wc && self.mr.dm_enable() {
                    self.v(Rule::mr_combination, "write CRC with DM enabled".to_string());
                }
            }
            0x6f..=0xff => {
                if !self.dfe_register_ok(ma, op) {
                    return;
                }
                self.last_dfe_mrw = self.now;
            }
            33 => {
                self.v(Rule::mr_reserved, "MR33 (CA ODT, DQS_RTT_PARK) is programmed via an explicit MPC command only (Table 89 note 1)".to_string());
                return;
            }
            34 => {
                // OP[2:0] RTT_PARK is programmed via an explicit MPC command only (Table 91 note 1); OP[5:3] RTT_WR is R/W
                if (op ^ self.mr.r[34]) & 7 != 0 {
                    self.v(Rule::mr_reserved, "MR34 OP[2:0] (RTT_PARK) is programmed via an explicit MPC command only".to_string());
                    self.mr.r[34] = (self.mr.r[34] & 7) | (op & 0x38);
                    return;
                }
                if op & 0xc0 != 0 {
                    self.v(Rule::mr_reserved, "MR34 OP[7:6] are RFU".to_string());
                }
            }
            37 | 38 => {
                // Tables 97 / 99: ODTLon / ODTLoff offsets (000 RFU); Table 386: ODTLoff - ODTLon >= BL/2, i.e. off offset >= on offset
                match (odt::wr_on_offset(op), odt::wr_off_offset(op >> 3)) {
                    (Some(on), Some(off)) => {
                        if !odt::offsets_valid(on, off) {
                            self.v(Rule::mr_odtl, format!("MR{ma}: ODTLon offset {on} with ODTLoff offset {off} violates ODTLoff - ODTLon >= BL/2"));
                            return;
                        }
                    }
                    _ => {
                        self.v(Rule::mr_reserved, format!("MR{ma} {op:#04x}: RFU offset code"));
                        return;
                    }
                }
                if op & 0xc0 != 0 {
                    self.v(Rule::mr_reserved, format!("MR{ma} OP[7:6] are RFU"));
                }
            }
            39 => {
                match (odt::rd_nt_on_offset(op), odt::rd_nt_off_offset(op >> 3)) {
                    (Some(on), Some(off)) => {
                        if !odt::offsets_valid(on, off) {
                            self.v(Rule::mr_odtl, format!("MR39: ODTLon_RD_NT offset {on} with ODTLoff_RD_NT offset {off} violates ODTLoff - ODTLon >= BL/2"));
                            return;
                        }
                    }
                    _ => {
                        self.v(Rule::mr_reserved, format!("MR39 {op:#04x}: RFU offset code"));
                        return;
                    }
                }
            }
            14 => {
                // 4.36.1 Table 356: OP[7] manual ECS, OP[6] reset the ECS counters (0 -> 1 edge), OP[5] code word mode; OP[3:0] CID (single die: ignored)
                let old = self.mr.r[14];
                if self.ecs.started && (op ^ old) & 0xa0 != 0 {
                    self.ecs.dirty = true;
                }
                if op & 0x10 != 0 {
                    self.v(Rule::mr_reserved, "MR14 OP[4] is RFU".to_string());
                }
                if op & 0x40 != 0 && old & 0x40 == 0 {
                    self.ecs_reset();
                }
            }
            15 => {
                // Table 360: OP[2:0] threshold (110 / 111 RFU), OP[3] automatic ECS in self refresh, OP[7:4] RFU
                if op & 7 > 5 || op & 0xf0 != 0 {
                    self.v(Rule::mr_reserved, format!("MR15 {op:#04x}: reserved ETC code or RFU bits"));
                    return;
                }
                if self.ecs.started && (op ^ self.mr.r[15]) & 0x08 != 0 {
                    self.ecs.dirty = true;
                }
            }
            4 => {
                if op & 0xe0 != 0 && op & 0x60 != 0 {
                    self.v(Rule::mr_reserved, "MR4 OP[6:5] RFU".to_string());
                }
                // OP[2:0] and OP[7] are read-only status: the host write only affects OP[3] and OP[4]
                let keep = self.mr.r[4] & 0xe7;
                self.mr.r[4] = keep | (op & 0x18);
                return;
            }
            _ => {}
        }
        self.mr.r[ma as usize] = op;
        if ma == 2 && op & 2 == 0 {
            self.wl_dq = [None; 2];
        }
    }

    /// DFE registers (3.5.74-3.5.79): MR111 global enables, and per DM / DQ pin MA = 0x70 + 8 x pin + {0 gain bias, 1..4 tap bias}.
    /// Only the pins the component has exist (x4: DQL0-3; x8: DML, DQL0-7; x16: all); steps beyond the table, RFU bits and the unused
    /// addresses MA[2:0] = 5..7 are reserved. The settings have no datapath effect in the model (the eye is not modelled): they are state.
    fn dfe_register_ok(&mut self, ma: u8, op: u8) -> bool {
        if ma == 111 {
            if op & 0xe0 != 0 {
                self.v(Rule::mr_reserved, "MR111 OP[7:5] are RFU".to_string());
                return false;
            }
            return true;
        }
        let (pin, k) = ((ma - 0x70) / 8, ma & 7);
        let exists = match self.cfg.width {
            Width::X4 => (2..=5).contains(&pin),
            Width::X8 => pin == 0 || (2..=9).contains(&pin),
            Width::X16 => true,
        };
        if !exists {
            self.v(Rule::mr_reserved, format!("MR{ma}: the DFE register of a DQ / DM pin this component does not have"));
            return false;
        }
        let ok = match k {
            0 => op & 7 <= 3 && op & 0xf0 == 0,
            1..=4 => (op & 0x3f) <= [40, 15, 12, 9][k as usize - 1],
            _ => false,
        };
        if !ok {
            self.v(Rule::mr_reserved, format!("MR{ma} {op:#04x}: reserved DFE code or unused register address"));
        }
        ok
    }

    fn mrr(&mut self, t: i64, ma: u8, s: Second) {
        if !s.mrr_ok() {
            self.v(Rule::cmd_rfu, "MRR second cycle CA[1:0] must be L:L (note 25)".to_string());
        }
        if !self.all_idle() {
            self.v(Rule::mr_all_idle, "MRR with a row open".to_string());
        }
        if self.mr.write_leveling() {
            self.v(Rule::wl_mode, "MRR while write leveling is enabled".to_string());
        }
        if self.last_mrr != NONE && self.mr.read_crc() {
            // nothing: CRC on MRR handled below
        }
        self.last_mrr = t;
        self.last_mrr_end = t;
        let w = self.cfg.width.bits();
        let mut ui = Vec::new();
        if ma == 31 {
            ui = self.read_training_pattern();
        } else {
            let op = self.reg_read(ma);
            for k in 0..16u32 {
                let mut v = 0u32;
                for dq in 0..w {
                    let even = dq % 2 == 0;
                    let bit = if k < 8 { !even } else { let b = (op >> (k - 8)) & 1 == 1; if even { b } else { !b } };
                    v |= (bit as u32) << dq;
                }
                ui.push(Bits::known(v));
            }
        }
        if self.mr.read_crc() {
            self.append_crc(&mut ui, false);
        }
        self.start_read(t, ui, true);
        self.odt_read(t, 8);
    }

    fn reg_read(&self, ma: u8) -> u8 {
        match ma {
            1 => ((self.pda_select & 0xf) << 4) | (self.pda_enum_id & 0xf),
            11 => self.vref_ca,
            12 => self.vref_cs,
            54..=57 => self.ppr.resource_register((ma - 54) as u32, self.geo.bank_groups, self.geo.banks_per_group),
            24 => 0, // write-only
            _ => self.mr.r[ma as usize],
        }
    }

    /// Read training pattern (4.17): serial pattern of MR26/MR27 per DQ with MR28/MR29 inversion (the LFSR format is
    /// implemented as the documented reading: an 8-bit Galois LFSR x^8+x^6+x^5+x^4+1 seeded from MR26/MR27, "defined here").
    fn read_training_pattern(&self) -> Vec<Bits> {
        let w = self.cfg.width.bits();
        let lfsr_mode = self.mr.r[25] & 1 != 0;
        let mut out = Vec::new();
        let mut lf = [self.mr.r[26], self.mr.r[27]];
        for k in 0..16u32 {
            let mut v = 0u32;
            for dq in 0..w {
                let sel1 = (self.mr.r[30] >> (dq % 8)) & 1 == 1;
                let inv = if dq < 8 { (self.mr.r[28] >> dq) & 1 } else { (self.mr.r[29] >> (dq - 8)) & 1 } == 1;
                let bit = if lfsr_mode {
                    let s = if sel1 { lf[1] } else { lf[0] };
                    s & 1 == 1
                } else {
                    let pat = ((self.mr.r[27] as u16) << 8) | self.mr.r[26] as u16;
                    (pat >> k) & 1 == 1
                };
                v |= ((bit ^ inv) as u32) << dq;
            }
            if lfsr_mode {
                for l in lf.iter_mut() {
                    let fb = *l & 1;
                    *l >>= 1;
                    if fb == 1 {
                        *l ^= 0xb8; // x^8 + x^6 + x^5 + x^4 + 1 (Galois, right shift)
                    }
                }
            }
            out.push(Bits::known(v));
        }
        out
    }

    // ------------------------------------------------------------------ precharge / refresh
    /// tPPD once per precharge command (PREab / PREsb act on several banks at the same instant).
    fn ppd_check(&mut self) {
        if let Some(p) = self.last_pre_pb() {
            let n = self.nck("tPPD");
            self.need(Rule::tPPD, p, n, "PRE to PRE");
        }
    }

    fn pre_bank(&mut self, t: i64, i: usize) {
        self.last_pre_any = t;
        let b = self.banks[i];
        if !b.open {
            return; // precharge of a precharged bank is a NOP (allowed)
        }
        let (nras, nrtp, nwr) = (self.nck("tRAS"), self.mr.rtp_nck().unwrap_or(self.nck("tRTP")).max(self.nck("tRTP")), self.mr.wr_nck().unwrap_or(self.nck("tWR")).max(self.nck("tWR")));
        self.need(Rule::tRAS, b.t_act, nras, "ACT to PRE");
        let maxras = self.tm.trefi_ps(false, false) * self.tm.tras_max_refi; // 5 x tREFI1 also in FGR mode (Tables 467-475)
        let maxras = self.lit("tRAS_max_ps", maxras);
        // the PPR write programs the repair, not the array: no tRAS(max) (the row is open for tPGM) and no write recovery of data
        let ppr_row = matches!(self.ppr.phase, PprPhase::Wrote { bank, .. } | PprPhase::Closed { bank, .. } if bank == i);
        if b.t_act != NONE && self.now - b.t_act > maxras && !ppr_row {
            self.v(Rule::tRAS_max, format!("row open {} ps (max 5 x tREFI1 = {maxras} ps)", self.now - b.t_act));
        }
        self.need(Rule::tRTP, b.t_rd, nrtp, "RD to PRE");
        if !ppr_row {
            self.need(Rule::tWR, b.t_wr_end, nwr, "write data end to PRE");
        }
        let bk = &mut self.banks[i];
        bk.open = false;
        bk.t_pre = t;
        bk.ap_at = NONE;
        bk.bad = false;
    }

    fn last_pre_pb(&self) -> Option<i64> {
        if self.last_pre_any == NONE { None } else { Some(self.last_pre_any) }
    }

    fn pre_all(&mut self, t: i64) {
        for i in 0..self.banks.len() {
            if self.banks[i].open {
                self.pre_bank(t, i);
            }
        }
        self.last_pre_any = t;
    }

    fn pre_sb(&mut self, t: i64, ba: u8) {
        let bpg = self.geo.banks_per_group;
        if ba as u32 >= bpg {
            self.v(Rule::state, format!("PREsb bank address {ba} beyond banks per group {bpg}"));
            return;
        }
        for g in 0..self.geo.bank_groups {
            let i = (g * bpg + ba as u32) as usize;
            if self.banks[i].open {
                self.pre_bank(t, i);
            }
        }
        self.last_pre_any = t;
    }

    fn ref_common(&mut self, t: i64) {
        self.ref_started = true;
        self.ref_warned = false;
        self.last_ref_any = t;
    }

    fn refab(&mut self, t: i64, rfm: bool) {
        if self.banks.iter().any(|b| b.open) {
            self.v(Rule::state, "REFab with a bank open".to_string());
        }
        let nrp = self.nck("tRP");
        let lp = self.last_pre_any;
        let tpre = self.banks.iter().map(|b| b.t_pre).max().unwrap_or(NONE).max(lp);
        self.need(Rule::tRP, tpre, nrp, "PRE to REFab");
        let (lr, rb) = (self.last_refab, self.refab_busy);
        if lr != NONE {
            let r = if self.refab_rfm { Rule::tRFM } else { Rule::tRFC1 };
            self.need(r, lr, rb, "REFab to REFab");
        }
        let ls = self.refsb_any;
        let nsb = self.nck("tRFCsb");
        self.need(Rule::tRFCsb, ls, nsb, "REFab after REFsb");
        let rfc = if self.mr.fgr() { self.nck("tRFC2") } else { self.nck("tRFC1") };
        if !rfm {
            // burst: at most 5 REFab in one tREFI1
            let (win, maxn) = (self.tm.trefi_ps(self.mr.fgr(), false), self.lit("tREFI_burst_n", if self.mr.fgr() { 9 } else { 5 }) as usize);
            while self.ref_times.front().is_some_and(|&x| t - x >= win) {
                self.ref_times.pop_front();
            }
            self.ref_times.push_back(t);
            if self.ref_times.len() > maxn {
                self.v(Rule::tREFI_burst, format!("{} REFab inside one tREFI1", self.ref_times.len()));
            }
            if self.ref_started && self.last_ref_any != NONE && t - self.last_ref_any > self.tm.trefi_ps(self.mr.fgr(), false) * self.lit("tREFI_mult", if self.mr.fgr() { 9 } else { 5 }) {
                let m = format!("REFab {} ps after the previous refresh (limit 5 x tREFI)", t - self.last_ref_any);
                self.v(Rule::tREFI_postpone, m);
            }
        }
        self.last_refab = t;
        self.refab_busy = rfc;
        self.refab_fgr = self.mr.fgr();
        self.refab_rfm = rfm;
        self.raa_decrement(None, rfm);
        if !rfm {
            self.auto_ecs(t);
        }
        self.ref_common(t);
        // a refresh restarts the activity: first-time starts counting here
        for b in &mut self.banks {
            b.t_pre = t;
        }
        // tRP is not owed after a refresh, tRFC is: avoid double counting
        for b in &mut self.banks {
            b.t_pre = NONE;
        }
    }

    fn refsb(&mut self, t: i64, ba: u8, rfm: bool) {
        if !self.mr.fgr() && !rfm {
            self.v(Rule::refsb_mode, "REFsb while MR4 OP[4] = 0 (normal refresh mode)".to_string());
        }
        let bpg = self.geo.banks_per_group;
        if ba as u32 >= bpg {
            self.v(Rule::state, format!("REFsb bank address {ba} beyond banks per group {bpg}"));
            return;
        }
        for g in 0..self.geo.bank_groups {
            let i = (g * bpg + ba as u32) as usize;
            if self.banks[i].open {
                self.v(Rule::state, format!("REFsb with bank {i} open"));
            }
            let nrp = self.nck("tRP");
            let tp = self.banks[i].t_pre;
            self.need(Rule::tRP, tp, nrp, "PRE to REFsb");
        }
        let (lr, rb) = (self.last_refab, self.refab_busy);
        let r = if self.refab_rfm { Rule::tRFM } else { Rule::tRFC1 };
        self.need(r, lr, rb, "REFsb after REFab");
        let ls = self.last_refsb[ba as usize];
        let nsb = self.nck("tRFCsb");
        let r = if self.refsb_rfm[ba as usize] { Rule::tRFM } else { Rule::tRFCsb };
        self.need(r, ls, nsb, "REFsb to the same bank again");
        let nrd = self.nck("tREFSBRD");
        let la = self.refsb_any;
        self.need(Rule::tREFSBRD, la, nrd, "REFsb to REFsb");
        self.last_refsb[ba as usize] = t;
        self.refsb_rfm[ba as usize] = rfm;
        self.refsb_any = t;
        self.raa_decrement(Some(ba), rfm);
        if !rfm {
            self.auto_ecs(t);
        }
        self.ref_common(t);
    }

    // ------------------------------------------------------------------ on-die termination (5.1-5.3)
    /// The state of the DQ and DQS termination at `t` (the pins' termination, not an output pin of the device: see `PinsOut::odt_*`).
    pub fn odt_at(&self, t: i64) -> (Odt, Odt) {
        (odt::state_at(self.odt_base(false), &self.odt_dq, t), odt::state_at(self.odt_base(true), &self.odt_dqs, t))
    }

    /// RTT_PARK (MR34 OP[2:0]) / DQS_RTT_PARK (MR33 OP[5:3]) when termination is on: off in self refresh and in a power down without the ODT option.
    fn odt_base(&self, dqs: bool) -> Odt {
        let off = match self.state {
            RankState::SelfRefresh | RankState::Reset => true,
            RankState::PowerDown => !self.pd_odt,
            _ => false,
        };
        let code = if dqs { (self.mr.r[33] >> 3) & 7 } else { self.mr.r[34] & 7 };
        if off || code == 0 { Odt::Off } else { Odt::Park }
    }

    /// Target write (4.7): RTT_WR from WL + ODTLon_WR_Offset to WL + BL/2 + ODTLoff_WR_Offset when MR34 OP[5:3] enables it.
    fn odt_write(&mut self, t: i64, bl2: i64) {
        if (self.mr.r[34] >> 3) & 7 == 0 {
            return;
        }
        let (on, off) = (odt::wr_on_offset(self.mr.r[37]), odt::wr_off_offset(self.mr.r[37] >> 3));
        if let (Some(on), Some(off)) = (on, off) {
            let wl = self.wl();
            self.odt_dq.push(Win { t0: t + (wl + on) * self.tck, t1: t + (wl + bl2 + off) * self.tck, state: Odt::Wr });
        }
    }

    /// Target read / MRR: the DRAM drives from RL - 1 (data) / RL - 1 - tRPRE (strobe) to RL + BL/2 (data) / RL + BL/2 + tRPST - 0.5 (strobe).
    fn odt_read(&mut self, t: i64, bl2: i64) {
        let rl = self.rl();
        let tprpre = self.mr.rd_pre_bits().map_or(1, |b| (b.len() as i64 / 2).max(1));
        let post = if self.mr.rd_post_15() { 1 } else { 0 };
        self.odt_dq.push(Win { t0: t + (rl - 1) * self.tck, t1: t + (rl + bl2) * self.tck, state: Odt::Drive });
        self.odt_dqs.push(Win { t0: t + (rl - 1 - tprpre) * self.tck, t1: t + (rl + bl2 + post) * self.tck, state: Odt::Drive });
    }

    /// A non-target ODT command: CS_n low in the second cycle of a WR / RD / MRR whose first cycle was not selected (Table 241 note 8).
    /// Returns whether the CS_n pulse was decoded as one. The latencies count from the command's first cycle.
    fn nt_odt(&mut self, t: i64) -> bool {
        if !matches!(self.state, RankState::Idle | RankState::PowerDown) || (self.state == RankState::PowerDown && !self.pd_odt) {
            return false;
        }
        let n = self.ca_hist.len();
        let back = if self.is_2n() { 2 } else { 1 };
        let Some(i) = n.checked_sub(back) else { return false };
        let prev = self.ca_hist[i];
        if prev == 0xffff {
            return false;
        }
        let (write, bl2) = match decode_first(prev) {
            First::Wr { bl, .. } => (true, self.burst_len(bl).0 as i64 / 2),
            First::Rd { bl, .. } => (false, self.burst_len(bl).0 as i64 / 2),
            First::Mrr { .. } => (false, 8),
            _ => return false,
        };
        let t0 = t - back as i64 * self.tck;
        if write {
            let (on, off) = (odt::wr_on_offset(self.mr.r[38]), odt::wr_off_offset(self.mr.r[38] >> 3));
            if let (Some(on), Some(off)) = (on, off) {
                let wl = self.wl();
                let state = if self.mr.r[35] & 7 == 0 { Odt::HiZ } else { Odt::NomWr };
                self.odt_dq.push(Win { t0: t0 + (wl + on) * self.tck, t1: t0 + (wl + bl2 + off) * self.tck, state });
            }
        } else {
            let (on, off) = (odt::rd_nt_on_offset(self.mr.r[39]), odt::rd_nt_off_offset(self.mr.r[39] >> 3));
            if let (Some(on), Some(off)) = (on, off) {
                let rl = self.rl();
                let state = if (self.mr.r[35] >> 3) & 7 == 0 { Odt::HiZ } else { Odt::NomRd };
                self.odt_dq.push(Win { t0: t0 + (rl + on) * self.tck, t1: t0 + (rl + bl2 + off) * self.tck, state });
            }
        }
        true
    }

    // ------------------------------------------------------------------ post package repair (4.29)
    fn ppr_fail(&mut self, rule: Rule, msg: String) {
        self.v(rule, msg);
        self.ppr.phase = PprPhase::Failed;
    }

    /// MRW to MR23: enter or leave hPPR / sPPR. Returns whether the register takes the value.
    fn ppr_mr23(&mut self, t: i64, op: u8) -> bool {
        let (h, sp) = (op & 1 != 0, op & 2 != 0);
        if h && sp {
            self.v(Rule::ppr_entry, "hPPR and sPPR enabled at the same time (4.29.2)".to_string());
            return false;
        }
        let want = if h { Some(PprKind::Hard) } else if sp { Some(PprKind::Soft) } else { None };
        match (self.ppr.kind, want) {
            (None, Some(k)) => {
                let (wl, rl) = (self.wl(), self.rl());
                let _ = (wl, rl);
                let (lo, up) = self.mr.write_crc();
                if lo || up || self.mr.read_crc() {
                    self.v(Rule::ppr_entry, "PPR entry with CRC enabled (4.29.1.1 step 2)".to_string());
                }
                if k == PprKind::Hard && self.ppr.soft.iter().any(|x| x.is_some()) {
                    self.v(Rule::ppr_entry, "hPPR entry with an sPPR repair outstanding: sPPR must be cleared first (4.29.2)".to_string());
                }
                self.ppr.kind = Some(k);
                self.ppr.phase = PprPhase::Keys(0);
                true
            }
            (Some(a), Some(b)) if a == b => true,
            (Some(_), Some(_)) => {
                self.v(Rule::ppr_entry, "MR23 changed from hPPR to sPPR (or back) without clearing it first".to_string());
                false
            }
            (Some(k), None) => {
                self.ppr_exit(t, k);
                true
            }
            (None, None) => true,
        }
    }

    /// Leave the PPR mode (MR23 -> 0): the repair is recognised when the sequence ran to the PRE (4.29.1.1 steps 8-10).
    fn ppr_exit(&mut self, t: i64, k: PprKind) {
        let phase = self.ppr.phase;
        match phase {
            PprPhase::Closed { bank, row, t_pre, exec } => {
                let n = self.nck("tRP");
                let ok = self.need(Rule::tPGM_Exit, t_pre, n, "MR23 exit after the PRE");
                if exec && ok {
                    let bpg = self.geo.banks_per_group;
                    let (bg, ba) = (bank as u32 / bpg, bank as u32 % bpg);
                    if self.ppr.hard[bank].is_none() {
                        match k {
                            PprKind::Hard => {
                                self.ppr.hard[bank] = Some(row);
                                // Table 343: array data is not retained by a hard repair (conservative: every cell becomes unknown, defined here)
                                self.mem.clear();
                            }
                            PprKind::Soft => self.ppr.soft[bg as usize] = Some((ba, row)),
                        }
                    }
                }
            }
            PprPhase::Wrote { .. } => self.v(Rule::ppr_cmd, "PPR exit before the PRE: the repair is incomplete".to_string()),
            _ => {}
        }
        if k == PprKind::Hard {
            // the array is not guaranteed during and after a hard repair (4.29.1.1, Table 343): no refresh is owed for that time
            self.ref_started = false;
            self.last_ref_any = NONE;
            self.ref_times.clear();
        }
        self.ppr.kind = None;
        self.ppr.phase = PprPhase::Off;
        self.ppr.t_exit = t;
        self.ppr.exit_kind = Some(k);
        if k == PprKind::Soft {
            self.mrw_rule = Rule::tPGMPST_sPPR;
        }
    }

    /// MRW to MR24 (the guard key), `prev` = time of the previous MRW.
    fn ppr_key(&mut self, t: i64, op: u8, prev: i64) {
        let _ = t;
        match self.ppr.phase {
            PprPhase::Keys(n) => {
                let nmrd = self.nck("tMRD");
                self.need(Rule::tMRD, prev, nmrd, "MR24 guard key after the previous MRW");
                if op == ppr::GUARD_KEYS[n as usize] {
                    self.ppr.phase = if n == 3 { PprPhase::Armed } else { PprPhase::Keys(n + 1) };
                } else {
                    self.ppr_fail(Rule::ppr_guard, format!("guard key {} is {op:#04x}, expected {:#04x}", n + 1, ppr::GUARD_KEYS[n as usize]));
                }
            }
            PprPhase::Off => {}
            _ => self.ppr_fail(Rule::ppr_guard, "MR24 written outside the guard key sequence".to_string()),
        }
    }

    /// First cycle of every command while a PPR mode is enabled. Returns true when the command is consumed (REF during hPPR is ignored).
    fn ppr_gate(&mut self, first: First) -> bool {
        let Some(kind) = self.ppr.kind else { return false };
        if matches!(first, First::Nop) {
            return false;
        }
        let is_ref = matches!(first, First::RefAb { .. } | First::RefSb { .. } | First::RfmAb | First::RfmSb { .. });
        let is_mr23 = matches!(first, First::Mrw { ma: 23 });
        match self.ppr.phase {
            PprPhase::Off | PprPhase::Failed => false,
            PprPhase::Keys(_) => {
                if !matches!(first, First::Mrw { .. }) {
                    self.ppr_fail(Rule::ppr_guard, format!("{first:?} inside the guard key sequence"));
                }
                false
            }
            phase => {
                if is_ref {
                    if kind == PprKind::Hard {
                        return true; // 4.29.1.1: REF is allowed in hPPR mode, the DRAM may ignore it
                    }
                    self.ppr_fail(Rule::ppr_cmd, "REF between sPPR entry and exit (4.29.2.1 step 12)".to_string());
                    return false;
                }
                let ok = match phase {
                    PprPhase::Armed => matches!(first, First::Act { .. }) || is_mr23,
                    PprPhase::Target { .. } => matches!(first, First::Wr { .. }) || is_mr23,
                    PprPhase::Wrote { .. } => matches!(first, First::PrePb { .. } | First::PreAb | First::PreSb { .. }) || is_mr23,
                    _ => is_mr23,
                };
                if !ok {
                    self.ppr_fail(Rule::ppr_cmd, format!("{first:?} during the PPR sequence"));
                }
                false
            }
        }
    }

    /// A precharge while the repair is programming: the PRE ends it no earlier than tPGM after the write (4.29.1.1 step 8).
    fn ppr_pre(&mut self, t: i64, first: First) {
        let PprPhase::Wrote { bank, row, t_wr, exec } = self.ppr.phase else { return };
        if let First::PrePb { bank: b } = first
            && self.bank_idx(b) != Some(bank)
        {
            self.ppr_fail(Rule::ppr_cmd, "PRE to another bank during the PPR sequence".to_string());
            return;
        }
        let mut ok = true;
        match self.ppr.kind {
            Some(PprKind::Hard) => {
                let (name, rule) = if self.cfg.width == Width::X16 { ("tPGMb", Rule::tPGMb) } else { ("tPGMa", Rule::tPGMa) };
                let lim = self.lit("tPGM_ps", self.tm.min(name).ps / self.opt.ppr_div.max(1));
                ok = self.need_ps(rule, t_wr, lim, "WRA to PRE (hPPR programming time)");
            }
            Some(PprKind::Soft) => {
                let n = self.wl() + 8 + self.nck("tWR");
                ok = self.need(Rule::tPGM_sPPR, t_wr, n, "WR to PRE (sPPR programming time)");
            }
            None => {}
        }
        self.ppr.phase = PprPhase::Closed { bank, row, t_pre: t, exec: exec && ok };
    }

    // ------------------------------------------------------------------ on-die ECC, error check and scrub (4.35, 4.36)
    /// Code words in one full ECS pass: Table 358 (2^26 at 8 Gb .. 2^29 at 64 Gb), or the `ecs_total_cw` window of the options.
    pub fn ecs_total(&self) -> u64 {
        if self.opt.ecs_total_cw != 0 { self.opt.ecs_total_cw } else { (1u64 << 23) * self.cfg.density_gb as u64 }
    }

    /// tECSint (Table 359) in ps: 86 400 s over the code words of a pass, or the option.
    pub fn ecs_interval_ps(&self) -> i64 {
        if self.opt.ecs_interval_ps != 0 {
            return self.opt.ecs_interval_ps;
        }
        // Table 359 as printed (the 24 Gb entry, 0.483 ms, is not 24 h / the Table 358 count of 1.5 x 2^27: the table is used)
        match self.cfg.density_gb {
            8 => 1_287_000_000,
            16 => 644_000_000,
            24 => 483_000_000,
            32 => 322_000_000,
            _ => 161_000_000,
        }
    }

    /// The ECS address counter (code word index within the pass).
    pub fn ecs_index(&self) -> u64 {
        self.ecs.idx
    }

    /// Single-bit errors corrected / DUEs seen by reads (not by ECS), for tests.
    pub fn ecc_read_counts(&self) -> (u64, u64) {
        (self.ecc_corrected, self.ecc_due)
    }

    /// Arm a test fault (see [`Fault`]); applied after the next write that completes the code word.
    pub fn arm_fault(&mut self, f: Fault) {
        self.faults.push(f);
    }

    fn apply_faults(&mut self, bank: u32, row: u32) {
        if self.faults.is_empty() {
            return;
        }
        let mut keep = Vec::with_capacity(self.faults.len());
        for f in std::mem::take(&mut self.faults) {
            if f.bank == bank && f.row == row && self.mem.inject_protected_flip(bank, row, f.col, f.bit) {
                continue;
            }
            keep.push(f);
        }
        self.faults = keep;
    }

    /// Reset the ECS counters and registers (RESET_n, or MR14 OP[6] = 1, 4.36.1).
    fn ecs_reset(&mut self) {
        self.ecs = Ecs { last_auto: NONE, ..Ecs::default() };
        for ma in 16..=20 {
            self.mr.r[ma] = 0;
        }
    }

    /// One ECS operation: ACT, RD, WR (read-modify-write of the code word at the address counter) and PRE, self-timed (Figure 129).
    fn ecs_op(&mut self) {
        let total = self.ecs_total();
        let cpr = self.mem.cws_per_row() as u64;
        let rows = 1u64 << self.geo.row_bits;
        let banks = self.geo.banks() as u64;
        let idx = self.ecs.idx;
        let (cw, row, bank) = ecs_address(idx, cpr, rows, banks);
        let cw_mode = self.mr.r[14] & 0x20 != 0;
        if self.ecs.dirty {
            self.ecs.dirty = false;
            self.v(Rule::ecs_config, "ECS operation after MR14 OP[7]/OP[5] or MR15 OP[3] changed without a reset".to_string());
        }
        let ev = self.mem.scrub(bank, row, cw);
        self.ecs.started = true;
        if ev != EccEvent::None {
            self.ecs.row_errs += 1;
            if cw_mode {
                self.ecs.ec += 1;
            }
        }
        self.ecs.idx = idx + 1;
        let row_end = cw as u64 == cpr - 1 || self.ecs.idx >= total;
        if row_end {
            // 4.36.3: row mode counts the rows with at least one error; the row with the most code word errors is remembered (strictly greater replaces)
            if !cw_mode && self.ecs.row_errs > 0 {
                self.ecs.ec += 1;
            }
            if self.ecs.row_errs > self.ecs.best {
                self.ecs.best = self.ecs.row_errs;
                self.ecs.best_bank = bank;
                self.ecs.best_row = row;
            }
            self.ecs.row_errs = 0;
        }
        if self.ecs.idx >= total {
            self.ecs_latch();
        }
    }

    /// The bank group counter wrapped: load MR20 (EC), MR16-MR19 (EpRC and its row address), reset the counters (4.36.3).
    fn ecs_latch(&mut self) {
        const ETC: [u64; 6] = [4, 16, 64, 256, 1024, 4096];
        let etc = ETC.get((self.mr.r[15] & 7) as usize).copied().unwrap_or(256);
        let min0 = self.lit("ECS_EC0_min", (etc * self.cfg.density_gb as u64) as i64) as u64;
        let ec = self.ecs.ec;
        let mut mr20 = 0u8;
        for x in 0..8 {
            let lo = min0 << x;
            let hi = if x == 7 { u64::MAX } else { 2 * lo - 1 };
            if ec >= lo && ec <= hi {
                mr20 |= 1 << x;
            }
        }
        self.mr.r[20] = mr20;
        // "once the ETC has been exceeded" the EpRC information is loaded as well (4.36.2); below it the registers load 0
        let (mut m16, mut m17, mut m18, mut m19) = (0u8, 0u8, 0u8, 0u8);
        if ec >= min0 {
            [m16, m17, m18] = ecs_row_registers(self.ecs.best_bank, self.ecs.best_row, self.geo.banks_per_group);
            let retc = self.lit("ECS_RETC", 4) as u64; // Table 363
            for x in 0..6 {
                let lo = retc << x;
                let hi = if x == 5 { u64::MAX } else { 2 * lo - 1 };
                if self.ecs.best >= lo && self.ecs.best <= hi {
                    m19 |= 1 << x;
                }
            }
        }
        self.mr.r[16] = m16;
        self.mr.r[17] = m17;
        self.mr.r[18] = m18;
        self.mr.r[19] = m19;
        let last = self.ecs.last_auto;
        let dirty = self.ecs.dirty;
        self.ecs = Ecs { last_auto: last, started: true, dirty, ..Ecs::default() };
    }

    /// Automatic ECS (MR14 OP[7] = 0): one operation per tECSint, taken at a REF (4.36.2).
    fn auto_ecs(&mut self, t: i64) {
        if self.mr.r[14] & 0x80 != 0 {
            return;
        }
        let iv = self.ecs_interval_ps();
        if self.ecs.last_auto == NONE || t - self.ecs.last_auto >= iv {
            self.ecs.last_auto = t;
            self.ecs_op();
        }
    }

    /// Automatic ECS operations of the time in self refresh: MR14 OP[7] = 0 or MR15 OP[3] = 1 (4.36.2), one per tECSint.
    fn auto_ecs_in_self_refresh(&mut self, t_enter: i64, t_exit: i64) {
        if self.mr.r[14] & 0x80 != 0 && self.mr.r[15] & 0x08 == 0 {
            return;
        }
        let iv = self.ecs_interval_ps();
        let n = ((t_exit - t_enter) / iv).clamp(0, 1 << 16);
        for _ in 0..n {
            self.ecs_op();
        }
        if n > 0 {
            self.ecs.last_auto = t_exit;
        }
    }

    // ------------------------------------------------------------------ refresh management (4.41)
    /// MR58 OP[0]: the device requires RFM. Without it CA9 of REF/RFM is only required to be valid (Table 241 note 27) and the
    /// command is a REF.
    pub fn rfm_required(&self) -> bool {
        self.mr.r[58] & 1 != 0
    }

    /// RAAIMT of MR58 OP[4:1] (Table 376): 32 + 8 x (code - 4) normal, half of it in FGR mode; `0` for the RFU codes.
    pub fn raa_imt(&self) -> u32 {
        let c = ((self.mr.r[58] >> 1) & 0xf) as u32;
        if !(4..=10).contains(&c) {
            return 0;
        }
        let n = 32 + 8 * (c - 4);
        if self.mr.fgr() { n / 2 } else { n }
    }

    /// RAAMMT of MR58 OP[7:5] (Table 379): 3x..6x RAAIMT in normal mode, 6x..12x in FGR mode (the FGR RAAIMT is half).
    pub fn raa_mmt(&self) -> u32 {
        let c = ((self.mr.r[58] >> 5) & 7) as u32;
        if !(3..=6).contains(&c) {
            return 0;
        }
        let mult = if self.mr.fgr() { 2 * c } else { c };
        mult * self.raa_imt()
    }

    /// RAA decrement of a REF command: MR59 OP[7:6] (Table 380).
    fn raa_ref_dec(&self) -> u32 {
        match self.mr.r[59] >> 6 {
            0 => self.raa_imt(),
            1 => self.raa_imt() / 2,
            _ => 0,
        }
    }

    /// The rolling accumulated ACT count of a bank (flat bank index).
    pub fn raa(&self, flat_bank: usize) -> u32 {
        self.raa[flat_bank]
    }

    /// REF / RFM decrement the RAA count of the banks they address (`None` = all banks, `Some(ba)` = bank `ba` of every group), never below 0.
    fn raa_decrement(&mut self, ba: Option<u8>, rfm: bool) {
        if !self.rfm_required() {
            return;
        }
        let dec = if rfm { self.raa_imt() } else { self.raa_ref_dec() };
        let bpg = self.geo.banks_per_group as usize;
        for (i, c) in self.raa.iter_mut().enumerate() {
            if ba.is_none_or(|b| i % bpg == b as usize) {
                *c = c.saturating_sub(dec);
            }
        }
    }

    // ------------------------------------------------------------------ power
    fn sre(&mut self, t: i64) {
        if self.banks.iter().any(|b| b.open) {
            self.v(Rule::state, "SRE with a bank open".to_string());
        }
        let nrp = self.nck("tRP");
        let tpre = self.banks.iter().map(|b| b.t_pre).max().unwrap_or(NONE).max(self.last_pre_any);
        self.need(Rule::tRP, tpre, nrp, "PRE to SRE");
        let (lr, rb) = (self.last_refab, self.refab_busy);
        let r = if self.refab_rfm { Rule::tRFM } else { Rule::tRFC1 };
        self.need(r, lr, rb, "REFab to SRE");
        self.state = RankState::SelfRefresh;
        self.t_sre = t;
        self.srx_count = 0;
        self.t_srx = NONE;
        self.t_pdx = NONE;
        if self.shadow_mr13 != 0 {
            // MPC tDLLK/tCCD_L shadow applied at SRE with CA9 = L
        }
    }

    fn pde(&mut self, t: i64) {
        let n = self.nck("tACTPDEN");
        let la = self.last_act;
        self.need(Rule::tACTPDEN, la, n, "ACT to PDE");
        let n = self.nck("tPRPDEN");
        let lp = self.last_pre_any;
        self.need(Rule::tPRPDEN, lp, n, "PRE to PDE");
        let n = self.nck("tREFPDEN");
        let lr = self.last_ref_any;
        self.need(Rule::tREFPDEN, lr, n, "REF to PDE");
        let bl = |p: Option<ColCmd>| p.is_some_and(|c| c.bl32);
        let rbl2 = if bl(self.last_rd) { 16 } else { 8 };
        let n = self.rl() + rbl2 + 1;
        let lrd = self.last_rd_cmd;
        self.need(Rule::tRDPDEN, lrd, n, "RD to PDE");
        if let Some(w) = self.last_wr {
            let wbl2 = if w.bl32 { 16 } else { 8 };
            let n = self.wl() + wbl2 + self.nck("tWR") + 1;
            let wp = self.last_wr_plain;
            self.need(Rule::tWRPDEN, wp, n, "WR to PDE");
            let n = self.wl() + wbl2 + self.mr.wr_nck().unwrap_or(self.nck("tWR")) + 1;
            let wa = self.last_wra;
            self.need(Rule::tWRAPDEN, wa, n, "WRA to PDE");
        }
        let n = self.rl() + 8 + 1;
        let m = self.last_mrr;
        self.need(Rule::tMRRPDEN, m, n, "MRR to PDE");
        let n = self.nck("tMRWPDEN");
        let m = self.last_mrw;
        self.need(Rule::tMRWPDEN, m, n, "MRW to PDE");
        let n = self.nck("tMPCPDEN");
        let m = self.last_mpc;
        self.need(Rule::tMPCPDEN, m, n, "MPC to PDE");
        self.state = RankState::PowerDown;
        self.t_pde = t;
    }

    // ------------------------------------------------------------------ MPC
    fn mpc(&mut self, t: i64, op: u8) {
        use crate::command::mpc as m;
        let state_ok = self.all_idle();
        match op {
            m::DLL_RESET => {
                if !state_ok {
                    self.v(Rule::state, "DLL RESET with a bank open".to_string());
                }
                if self.shadow_mr13 != 0 {
                    // apply the shadow (tDLLK/tCCD_L) to MR13
                    self.mr.r[13] = self.shadow_mr13 & 0xf;
                    let c = (self.shadow_mr13 & 0xf) as usize;
                    if let Some(&(_, _, d)) = MR13_TABLE.get(c) {
                        self.tdllk_nck = d;
                    }
                }
                self.dll_reset = t;
            }
            m::ZQ_START => {
                self.zq_start = t;
                self.zq_latch = NONE;
            }
            m::ZQ_LATCH => {
                if self.zq_start == NONE {
                    self.v(Rule::zq_order, "ZQCal Latch without a preceding ZQCal Start".to_string());
                } else {
                    let n = self.nck("tZQCAL");
                    let s = self.zq_start;
                    self.need(Rule::tZQCAL, s, n, "ZQCal Start to Latch");
                    self.zq_latch = t;
                    self.zq_start = NONE;
                }
            }
            m::SET_2N => self.mr.r[2] &= !4,
            m::SET_1N => self.mr.r[2] |= 4,
            m::ENTER_PDA_ENUM => self.pda_enum_mode = true,
            m::EXIT_PDA_ENUM => self.pda_enum_mode = false,
            m::MANUAL_ECS => {
                let manual = self.mr.r[14] & 0x80 != 0;
                if !manual {
                    self.v(Rule::ecs_manual, "manual ECS with MR14 OP[7] = 0 (automatic ECS mode)".to_string());
                }
                if !state_ok {
                    self.v(Rule::state, "manual ECS with a bank open".to_string());
                }
                let n = self.lit("tECSc_nck", self.nck("tECSc"));
                let until = t + n * self.tck;
                let busy = self.manual_ecs_until;
                if busy != NONE && t < busy {
                    self.v(Rule::tECSc, "manual ECS inside tECSc".to_string());
                }
                self.manual_ecs_until = until;
                if manual && state_ok {
                    self.ecs_op();
                }
            }
            m::START_OSC | m::STOP_OSC => {}
            m::ENTER_CATM => {
                self.state = RankState::Catm;
                self.train_t0 = t;
                self.catm_out = Bits::known(0);
            }
            m::ENTER_CSTM => {
                self.state = RankState::Cstm;
                self.train_t0 = t;
                self.cstm_out = Bits::known(1);
            }
            m::EXIT_CSTM => {}
            m::APPLY_VREF => {
                self.vref_ca = self.vref_ca_shadow;
                self.vref_cs = self.vref_cs_shadow;
            }
            _ if op & 0xf0 == m::PDA_ENUM_ID => {
                if self.pda_enum_mode {
                    self.pda_enum_id = op & 0xf;
                } else {
                    self.v(Rule::pda_select, "PDA Enumerate ID outside PDA Enumerate Programming Mode".to_string());
                }
            }
            _ if op & 0xf0 == m::PDA_SELECT_ID => self.pda_select = op & 0xf,
            _ if op & 0xf0 == m::CFG_TCCD => {
                self.shadow_mr13 = op & 0xf;
                if MR13_TABLE.get((op & 0xf) as usize).is_none() {
                    self.v(Rule::mr_reserved, format!("MPC tDLLK/tCCD_L code {} reserved", op & 0xf));
                    self.shadow_mr13 = 0;
                }
            }
            0x50..=0x57 => self.mr.r[33] = (self.mr.r[33] & !0x38) | ((op & 7) << 3), // DQS_RTT_PARK (MR33 OP[5:3], Table 290)
            0x58..=0x5f => self.mr.r[34] = (self.mr.r[34] & !7) | (op & 7),           // RTT_PARK (MR34 OP[2:0])
            0x20..=0x4f => {} // RTT_CK / RTT_CS / RTT_CA: state only
            _ => self.v(Rule::cmd_rfu, format!("MPC opcode {op:#04x} is RFU")),
        }
    }

    fn catm_sample(&mut self, t: i64, frame: u16, first: First) {
        // Table 313: output XOR(CA[13:0]) at each CS_n assertion; exit with CS_n low for 2..8 cycles (NOP decode)
        let e = self.lit("tCATM_Entry_nck", self.nck("tCATM_Entry"));
        let s = self.train_t0;
        if s != NONE && t - s < self.lit("tCATM_Entry_ps", 20_000).max(e * self.tck) && self.low_run == 1 {
            self.v(Rule::tCATM_Entry, "CA sampled inside tCATM_Entry".to_string());
        }
        let mut f = frame as u32;
        if self.geo.row_bits < 18 {
            f &= 0x1fff; // CA13 only exists for 64 Gb (note 1: logical 0 when unused)
        }
        let _ = first;
        // Exit: CS_n low for 2..8 consecutive cycles (tCATM_CS_Exit), handled at the CS_n-high edge in `on_rise`.
        if self.low_run < 2 {
            self.catm_out = Bits::known(f.count_ones() & 1);
        }
    }

    fn exit_train(&mut self, t: i64) {
        self.train_exit_cats = self.state == RankState::Catm;
        self.state = RankState::Idle;
        self.t_train_exit = t;
        self.train_t0 = NONE;
    }

    pub fn tdllk(&self) -> i64 {
        self.tdllk_nck
    }

    // ------------------------------------------------------------------ DQS (writes, write leveling)
    fn handle_dqs(&mut self, t: i64, p: &PinsIn) {
        let w16 = self.cfg.width == Width::X16;
        for pair in 0..(if w16 { 2 } else { 1 }) {
            let l = lv(Bits::known(p.dqs_t.get(pair).map_or(0, |b| b as u32)).with_unk(p.dqs_t.unk >> pair & 1),
                       Bits::known(p.dqs_c.get(pair).map_or(0, |b| b as u32)).with_unk(p.dqs_c.unk >> pair & 1));
            let prev = self.dqs_lv[pair as usize];
            if let (Some(lvl), true) = (l, l != prev) {
                self.dqs_lv[pair as usize] = l;
                let h = &mut self.dqs_hist[pair as usize];
                h.push_back((t, lvl));
                if h.len() > 16 {
                    h.pop_front();
                }
                if pair == 0 {
                    self.dqs_edge(t, p, lvl);
                }
                if self.mr.write_leveling() && l == Some(true) && prev == Some(false) {
                    // write leveling: DQS_t rising samples CK_t
                    let ck = lv(p.ck_t, p.ck_c);
                    self.wl_dq[pair as usize] = ck;
                }
            }
        }
        // discard write expectations whose window has passed without a strobe
        let half = self.lit("tDQSS_half_ps", self.tck / 2);
        while let Some(e) = self.wr_q.front() {
            let pre = self.mr.wpre_tck().unwrap_or(2) * self.tck;
            if self.wr.is_none() && t > e.exp + half + 2 * self.tck && t > e.exp + pre {
                let e = self.wr_q.pop_front().unwrap();
                self.v(Rule::tDQSS, format!("no DQS rising edge within +-0.5 tCK of WL for the write issued at {} ps", e.t_cmd));
                self.finish_write_x(&e);
            } else {
                break;
            }
        }
    }

    fn dqs_level_at(&self, pair: usize, t: i64) -> Option<bool> {
        let mut lv = None;
        for &(te, l) in &self.dqs_hist[pair] {
            if te <= t {
                lv = Some(l);
            }
        }
        lv
    }

    fn dqs_edge(&mut self, t: i64, p: &PinsIn, level: bool) {
        let ui = self.tck / 2;
        if let Some(wb) = self.wr.as_mut() {
            // sample one UI
            let w = self.cfg.width.bits();
            let mask = ((1u32 << w) - 1) as u16;
            let unk = (p.dq.unk as u16) & mask;
            if unk != 0 {
                wb.xmask[wb.k] = unk;
            }
            wb.dq[wb.k] = (p.dq.val as u16) & mask;
            let dm = p.dm_n;
            wb.dmk[wb.k] = ((dm.val & 3) as u8) | (((dm.unk & 3) as u8) << 2);
            wb.k += 1;
            if wb.k >= wb.n_ui {
                let done = self.wr.take().unwrap();
                self.wr_end_edge = t;
                self.complete_write(done);
            }
            let _ = level;
            return;
        }
        if !level {
            return;
        }
        // a rising edge outside a burst: the start of a write burst when a write is expected
        let Some(e) = self.wr_q.front().cloned() else { return };
        let half = self.lit("tDQSS_half_ps", self.tck / 2);
        let off = t - e.exp;
        let pre = self.mr.wpre_tck().unwrap_or(2);
        // preamble pulses precede the data start by 2 UI (a '1' bit): a rising edge more than 1 UI before the window is a preamble pulse
        if off <= -half - ui {
            return;
        }
        if off > half {
            // too late: the expected burst was missed
            let e = self.wr_q.pop_front().unwrap();
            self.v(Rule::tDQSS, format!("first DQS rising edge {off} ps after WL (window +-{half} ps)"));
            self.finish_write_x(&e);
            return;
        }
        if off <= -half {
            // within one UI before the window start: could be the preamble pulse of a 2 tCK preamble; look for the data edge
            let past = self.dqs_level_at(0, t - 1);
            let _ = past;
            if pre >= 2 {
                return;
            }
            let e = self.wr_q.pop_front().unwrap();
            self.v(Rule::tDQSS, format!("first DQS rising edge {off} ps before WL (window +-{half} ps)"));
            self.finish_write_x(&e);
            return;
        }
        // data start edge: check the preamble pattern preceding it
        let continuous = self.wr_end_edge != NONE && (t - self.wr_end_edge - ui).abs() <= 1;
        let mut badpre = false;
        if !continuous {
            let pat: &[bool] = match pre {
                2 => &[false, false, true, false],
                3 => &[false, false, false, false, true, false],
                _ => &[false, false, false, false, true, false, true, false],
            };
            // pattern bit j (earliest first) occupies [t - (len-j)*ui, t - (len-j-1)*ui)
            for (j, &bit) in pat.iter().enumerate() {
                let tj = t - (pat.len() - j) as i64 * ui + ui / 2;
                // 4.5.2: where the preamble overlaps the toggling of the previous write burst, the toggles take precedence over the static preamble
                if self.wr_end_edge != NONE && tj < self.wr_end_edge + ui {
                    continue;
                }
                if self.dqs_level_at(0, tj) != Some(bit) {
                    // the first low bit may precede any history (DQS was Hi-Z/low)
                    if !(j == 0 && self.dqs_level_at(0, tj).is_none()) && !(!bit && self.dqs_level_at(0, tj).is_none()) {
                        badpre = true;
                    }
                }
            }
            if badpre {
                self.v(Rule::tWPRE, format!("write preamble does not match the MR8 pattern ({pre} tCK)"));
            }
        }
        let e = self.wr_q.pop_front().unwrap();
        let (lo, up) = self.mr.write_crc();
        let crc_n = if (lo || up) && e.bl <= 16 { 2 } else { 0 };
        let n_ui = e.bl as usize + crc_n;
        let n_ui = if e.bc8 && crc_n > 0 { 18 } else { n_ui };
        let mut wb = WrBurst { e, n_ui, k: 0, dq: vec![0; n_ui], dmk: vec![0xc; n_ui], xmask: vec![0; n_ui], start: t, badpre };
        // sample UI 0 now
        let w = self.cfg.width.bits();
        let mask = ((1u32 << w) - 1) as u16;
        wb.xmask[0] = (p.dq.unk as u16) & mask;
        wb.dq[0] = (p.dq.val as u16) & mask;
        wb.dmk[0] = ((p.dm_n.val & 3) as u8) | (((p.dm_n.unk & 3) as u8) << 2);
        wb.k = 1;
        self.wr = Some(wb);
    }

    fn finish_write_x(&mut self, e: &WrExpect) {
        if e.ppr {
            return; // the PPR write data is not stored
        }
        // the write never got its data: the targeted cells become unknown
        let w = self.cfg.width.bits();
        let beats = self.burst_beats(e.col, e.bl, e.bc8, false);
        for b in beats {
            self.mem.write(e.bank, e.row, b, 0, ((1u32 << w) - 1) as u16);
        }
    }

    fn complete_write(&mut self, wb: WrBurst) {
        let e = wb.e.clone();
        let w = self.cfg.width.bits();
        let full = ((1u32 << w) - 1) as u16;
        if e.ppr {
            // 4.29.1.1 step 7 / 4.29.2.1 step 8: every DQ low for the 8 tCK burst selects this device, every DQ high deselects it
            let n = wb.dq.len().min(16);
            let unk = wb.xmask[..n].iter().any(|&x| x != 0);
            let low = !unk && wb.dq[..n].iter().all(|&d| d & full == 0);
            let high = !unk && wb.dq[..n].iter().all(|&d| d & full == full);
            if !low && !high {
                self.v(Rule::ppr_select, "PPR write data is neither all low nor all high: execution unknown".to_string());
            }
            if let PprPhase::Wrote { bank, row, t_wr, .. } = self.ppr.phase {
                self.ppr.phase = PprPhase::Wrote { bank, row, t_wr, exec: low };
            }
            return;
        }
        let n_data = if e.bc8 { 8 } else { e.bl as usize };
        let beats = self.burst_beats(e.col, e.bl, e.bc8, false);
        let mut anyx = false;
        let mut crc_err = false;
        let (lo, up) = self.mr.write_crc();
        if (lo || up) && wb.n_ui > n_data {
            let nn = w / 4;
            for n in 0..nn {
                let en = if n < 2 { lo } else { up };
                if !en {
                    continue;
                }
                let d = crc::nibble_data(&wb.dq, n, e.bc8);
                let c = crc::crc8(d);
                let (c0, c1) = (((wb.dq[16] >> (4 * n)) & 0xf) as u8, ((wb.dq[17] >> (4 * n)) & 0xf) as u8);
                if (wb.xmask[16] | wb.xmask[17]) >> (4 * n) & 0xf != 0 || c != (c0 | (c1 << 4)) {
                    crc_err = true;
                }
            }
        }
        let dm_on = self.mr.dm_enable() && self.cfg.width != Width::X4;
        for (k, &b) in beats.iter().enumerate() {
            if k >= n_data {
                break;
            }
            let (mut v, mut x) = (wb.dq[k], wb.xmask[k]);
            if x != 0 {
                anyx = true;
            }
            if crc_err || e.bad || wb.badpre {
                x = full;
                v = 0;
            }
            if e.wrp {
                v = self.mr.r[48] as u16 | ((self.mr.r[48] as u16) << 8);
                x = 0;
                if crc_err || e.bad {
                    x = full;
                }
            }
            if dm_on {
                let dmk = wb.dmk[k];
                let (dv, du) = (dmk & 3, (dmk >> 2) & 3);
                // x8: DM_n bit 0 masks the byte; x16: bit 0 masks DQ[7:0], bit 1 masks DQ[15:8]
                let mut keep = full;
                let lanes = if w == 16 { 2 } else { 1 };
                let mut unk_dm = false;
                for lane in 0..lanes {
                    let lane_mask = if w == 16 { 0xffu16 << (8 * lane) } else { full };
                    if (du >> lane) & 1 == 1 {
                        // unknown mask bit: the byte becomes unknown
                        unk_dm = true;
                        x |= lane_mask;
                    } else if (dv >> lane) & 1 == 0 {
                        keep &= !lane_mask;
                    }
                }
                if unk_dm {
                    anyx = true;
                }
                if keep == 0 {
                    continue;
                }
                let (ov, ox, _) = self.mem.read_ecc(e.bank, e.row, b);
                self.mem.write(e.bank, e.row, b, (v & keep) | (ov & !keep), (x & keep) | (ox & !keep));
            } else {
                self.mem.write(e.bank, e.row, b, v, x);
            }
        }
        self.apply_faults(e.bank, e.row);
        if anyx {
            self.v(Rule::x_data, "X/Z on DQ or DM_n during a write burst; the cells are stored unknown".to_string());
        }
        if crc_err {
            self.v(Rule::crc_write, "write CRC mismatch: data discarded (stored unknown), ALERT_n asserted".to_string());
            self.mr.r[50] |= 0x08;
            let (a0, a1) = (wb.start + wb.n_ui as i64 * (self.tck / 2) + self.opt.crc_alert_delay_ps, self.opt.crc_alert_pw_nck * self.tck);
            self.alert = Some((a0, a0 + a1));
        }
    }

    // ------------------------------------------------------------------ outputs
    fn outputs(&mut self, t: i64) -> PinsOut {
        let mut o = PinsOut { alert_n: Bits::known(1), ..PinsOut::default() };
        if self.state == RankState::Reset {
            return o;
        }
        if !self.odt_dq.is_empty() || !self.odt_dqs.is_empty() {
            let keep = t - 64 * self.tck;
            self.odt_dq.retain(|w| w.t1 >= keep);
            self.odt_dqs.retain(|w| w.t1 >= keep);
        }
        let (dq, dqs) = self.odt_at(t);
        o.odt_dq = dq.out_code();
        o.odt_dqs = dqs.out_code();
        let w = self.cfg.width.bits();
        let full = (1u32 << w) - 1;
        let tck = self.tck;
        let lanes = if self.cfg.width == Width::X16 { 3 } else { 1 };
        if let Some((a, b)) = self.alert {
            if t >= a && t < b {
                o.alert_n = Bits::known(0);
                o.alert_oe = true;
            }
            if t >= b {
                self.alert = None;
            }
        }
        // training outputs
        match self.state {
            RankState::Catm => {
                o.dq = self.catm_out_dq(full);
                o.dq_oe = full;
                return o;
            }
            RankState::Cstm => {
                o.dq = Bits::known(if self.cstm_out.val != 0 { full } else { 0 });
                o.dq_oe = full;
                return o;
            }
            _ => {}
        }
        if self.mr.write_leveling() {
            let lane = |l: Option<bool>| l.map_or(Bits::x(w), |b| Bits::known(if b { full } else { 0 }));
            if self.cfg.width == Width::X16 {
                let lo = lane(self.wl_dq[0]);
                let hi = lane(self.wl_dq[1]);
                o.dq = Bits::new((lo.val & 0xff) | (hi.val & 0xff00), (lo.unk & 0xff) | (hi.unk & 0xff00));
            } else {
                o.dq = lane(self.wl_dq[0]);
            }
            o.dq_oe = full;
            return o;
        }
        // read bursts
        let mut dqs_drive: Option<bool> = None;
        for r in &self.rd {
            let ui = tck as f64 / 2.0;
            let k = ((t - r.start) as f64 / ui).round() as i64;
            let npre = r.pre.len() as i64;
            let nui = r.ui.len() as i64;
            // number of DQS UIs: data UIs (the CRC UIs are included in `ui`); postamble after
            if k >= -npre && k < 0 {
                dqs_drive = Some(r.pre[(npre + k) as usize]);
            } else if k >= 0 && k < nui {
                dqs_drive = Some(k % 2 == 0);
                let d = r.ui[k as usize];
                o.dq = Bits::new(d.val & full, d.unk & full);
                o.dq_oe = full;
            } else if k >= nui && k < nui + r.post.len() as i64 {
                dqs_drive = Some(r.post[(k - nui) as usize]);
            }
            let _ = r.mrr;
        }
        if self.mr.read_preamble_training() && dqs_drive.is_none() {
            dqs_drive = Some(false);
        }
        if let Some(d) = dqs_drive {
            o.dqs_t = Bits::known(if d { lanes } else { 0 } & 3);
            o.dqs_c = Bits::known(if d { 0 } else { lanes } & 3);
            o.dqs_oe = lanes & 3;
        }
        o
    }

    fn catm_out_dq(&self, full: u32) -> Bits {
        Bits::known(if self.catm_out.val != 0 { full } else { 0 })
    }
}

trait WithUnk {
    fn with_unk(self, u: u32) -> Bits;
}
impl WithUnk for Bits {
    fn with_unk(self, u: u32) -> Bits {
        Bits::new(self.val, u & 1)
    }
}

fn data_clocks(n_ui: u32) -> i64 {
    (n_ui as i64 + 1) / 2
}

fn wbl2(n_ui: u32, bc8: bool) -> i64 {
    // WBL/2 of Table 252: 16/2 for BL16 and BC8, 32/2 for BL32
    let _ = bc8;
    if n_ui == 32 { 16 } else { 8 }
}
