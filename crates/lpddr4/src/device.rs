// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The die: state, the `eval` contract, clock / CKE / RESET_n handling. Command execution is in `exec.rs`, the data path in
//! `data.rs`, the training modes in `train.rs`.
//!
//! Conventions (docs/ref/lpddr4/commands.md): a command's time is the CK_t rising edge of its LAST cycle; every limit is resolved at the
//! clock period measured on the last two rising edges; CS / CA / CKE are sampled as they were before the edge's time step (a change in
//! the step of the edge counts as after it); the clock is CK_t (CK_c is not used); DQ is sampled `tdqs2dq` after its DQS edge.

use crate::config::{CheckMode, Config, Uninit};
use crate::mr::{self, ModeRegisters};
use crate::pins::{Bits, ChanIn, PinsIn, PinsOut};
use crate::rules::{Rule, Violation};
use crate::spec::Timings;
use std::collections::{HashMap, VecDeque};

pub(crate) const NEVER: i64 = i64::MIN / 4;

/// Command kinds (for gates and the last-event table).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum K {
    Des = 0,
    Act,
    Pre,
    Ref,
    Sre,
    Srx,
    Rd,
    Wr,
    Mwr,
    Mrw,
    Mrr,
    Mpc,
}
pub(crate) const NK: usize = 12;

impl K {
    pub fn name(self) -> &'static str {
        match self {
            K::Des => "DES",
            K::Act => "ACT",
            K::Pre => "PRE",
            K::Ref => "REF",
            K::Sre => "SRE",
            K::Srx => "SRX",
            K::Rd => "RD",
            K::Wr => "WR",
            K::Mwr => "MWR",
            K::Mrw => "MRW",
            K::Mrr => "MRR",
            K::Mpc => "MPC",
        }
    }
    pub(crate) fn bit(self) -> u16 {
        1 << self as u16
    }
}

pub(crate) const ALL_K: u16 = 0x0FFF;
pub(crate) const ONLY_DES: u16 = 1;

/// A recorded command.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Ev {
    pub t: i64,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Gate {
    pub rule: Rule,
    pub until: i64,
    pub allow: u16,
    pub what: &'static str,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Bank {
    pub row: Option<u32>,
    pub t_act: i64,
    /// Time of the last explicit PRECHARGE of this bank (or the all-bank one that covered it) and whether it was all-bank.
    pub t_pre: i64,
    pub pre_all: bool,
    /// An auto-precharge is in progress: the earliest time of the next ACT (and the rule's data).
    pub ap_ready: i64,
    pub ap_busy: bool,
    /// Time of the last per bank refresh (REFpb or RFMpb) of this bank, and whether it was an RFMpb (cycle time tRFMpb instead of tRFCpb).
    pub ref_t: i64,
    pub ref_rfm: bool,
    /// Earliest PRECHARGE after the last READ / WRITE (tRTP / WL + 1 + BL/2 + tWR) and earliest next MWR (tCCDMW).
    pub pre_ok_rd: i64,
    pub pre_ok_wr: i64,
    pub mwr_ready: i64,
    pub rd: Option<Ev>,
    pub wr: Option<Ev>,
    /// RAA counter (RFM).
    pub raa: u32,
    /// Time up to which tRAS(max) was reported for the open row.
    pub max_rep_t: i64,
}

impl Default for Bank {
    fn default() -> Self {
        Bank { row: None, t_act: NEVER, t_pre: NEVER, pre_all: false, ap_ready: NEVER, ap_busy: false, ref_t: NEVER, ref_rfm: false, pre_ok_rd: NEVER, pre_ok_wr: NEVER, mwr_ready: NEVER, rd: None, wr: None, raa: 0, max_rep_t: NEVER }
    }
}

/// The first half of a two-part command that must be followed by its second half.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Half {
    Act1 { bank: u8, r_hi: u32 },
    Cas { kind: K, bank: u8, bl: u32, ap: bool, c9: u32, mpc: u8 },
    Mrw1 { ma: u8, op7: u8 },
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum Dec {
    Act1,
    Act2,
    Mpc,
    Pre,
    Ref,
    Sre,
    Wr1,
    Srx,
    Mwr1,
    Rd1,
    Cas2,
    Mrw1,
    Mrw2,
    Mrr1,
    Rfu,
}

/// One burst the device drives (a read, MRR, MPC read, RD DQ calibration).
#[derive(Clone, Debug)]
pub(crate) struct RdBurst {
    /// Half-edge index (rising edges are even indices of the count of CK_t crossings) of beat 0.
    pub start: u64,
    /// One entry per beat: (dq value, dq unknown, dmi value 2 bits, dmi unknown), the beat's drive.
    pub beats: Vec<(u16, u16, u8, u8)>,
    pub dq_oe: u16,
    pub toggle_pre: bool,
    pub post_half: u64,
}

/// A write burst the device waits for.
#[derive(Clone, Debug)]
pub(crate) struct WrBurst {
    pub t_cmd: i64,
    pub bank: u8,
    pub col: u32,
    pub bl: u32,
    pub mask: bool,
    pub fifo: bool,
    pub lo: i64,
    pub hi: i64,
    pub dbi: bool,
    pub lane: [LaneCap; 2],
    pub row: u32,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct LaneCap {
    pub n: u32,
    pub t_first: i64,
    pub t_prev: i64,
    pub dq: Vec<(u8, u8)>,
    pub dmi: Vec<(u8, u8)>,
    pub done: bool,
}

/// Pending DQ sample (a DQS edge seen at `t`, sampled at `ts`).
#[derive(Clone, Copy, Debug)]
pub(crate) struct Sample {
    pub ts: i64,
    pub lane: usize,
    /// `t_cmd` of the write burst the sample belongs to.
    pub bt: i64,
}

#[derive(Clone, Debug)]
pub(crate) struct Chan {
    pub cur: ChanIn,
    pub settled: ChanIn,
    pub cur_t: i64,
    pub started: bool,
    // clock
    pub tck: i64,
    pub last_rise: i64,
    pub last_fall: i64,
    pub half: u64,
    pub rises: u64,
    pub clk_start: i64,
    pub clk_edges_since_start: u64,
    // mode
    pub mr: ModeRegisters,
    pub cke: bool,
    pub cke_fall_t: i64,
    pub cke_rise_t: i64,
    pub sr: bool,
    pub sre_t: i64,
    pub srx_t: i64,
    pub sr_ref_needed: bool,
    pub cbt_active: bool,
    pub cbt_enter_t: i64,
    pub cbt_vref_ca: Option<u8>,
    pub cbt_ca_cap: u8,
    pub cbt_cap_valid: bool,
    pub wl_en_t: i64,
    pub wl_lane_cap: [Option<bool>; 2],
    pub rpt_t: i64,
    pub init_done: bool,
    pub cke_first_rise: i64,
    // command assembly
    pub pend: Option<(u8, i64)>,
    pub expect: Option<Half>,
    pub des_need: u8,
    pub last: [Option<Ev>; NK],
    pub gates: Vec<Gate>,
    pub cmd_t: i64,
    // banks
    pub banks: [Bank; 8],
    pub act_log: VecDeque<i64>,
    // refresh
    pub ref_t0: i64,
    pub ref_units: i64,
    pub ref_log: VecDeque<(i64, u32)>,
    pub refpb_mask: u8,
    pub last_refab: i64,
    /// The last all-bank / per bank refresh-type command was an RFMab / RFMpb.
    pub last_refab_rfm: bool,
    pub last_refpb_rfm: bool,
    pub last_refpb: i64,
    pub last_refpb_bank: i32,
    pub pd_ref_reported: bool,
    pub last_pre: i64,
    // column command spacing
    pub ccd_ready: i64,
    pub wr_ready: i64,
    pub rd_ready: i64,
    pub last_wr_cmd: i64,
    pub last_wr_bl: u32,
    pub last_wr_wl: i64,
    pub last_rd_cmd: i64,
    pub last_rd_bl: u32,
    pub last_mrr: i64,
    pub last_mpc_rd: i64,
    pub last_wrfifo: i64,
    pub osc_run_clk: Option<i64>,
    pub cbt_class: usize,
    // data path
    pub rd_q: VecDeque<RdBurst>,
    pub wr_q: VecDeque<WrBurst>,
    pub samples: VecDeque<Sample>,
    pub dq_hist: VecDeque<(i64, Bits, Bits)>,
    pub dqs_fall_t: [i64; 2],
    pub dqs_rise_t: [i64; 2],
    pub wr_end_t: [i64; 2],
    pub last_dqs_edge: [i64; 2],
    pub fifo: [[(u16, u16, u8, u8); 16]; 5],
    pub fifo_w: usize,
    pub fifo_r: usize,
    // training state
    pub osc_start: Option<i64>,
    pub osc_count: Option<u16>,
    pub osc_stop_t: i64,
    pub zq_start: i64,
    pub zq_latched: bool,
    pub zq_busy_until: i64,
    pub temp_code: u8,
    pub tuf: bool,
    pub ppr_protect: bool,
    pub cbt_cs_t: i64,
    pub cbt_vref_t: i64,
    pub cbt_vref_wait: i64,
    pub cbt_hold_until: i64,
    /// CBT mode 2 of byte mode (MR12 OP7 of the set point in use during training, JESD209-4E §4.28.2.2): the mode, the DQS_t pulses of the
    /// current VREF(CA) update (count, time of the last), the asynchronous read window of the last CS sample (data valid, DQ7 rise, DQ7 fall,
    /// Hi-Z) and how far the output has been stepped through it, the time up to which the VREF(CA) level is still settling, and the exit of
    /// training (time, DQ ODT in ohms at that time).
    pub cbt2: bool,
    pub cbt2_edges: u32,
    pub cbt2_last_dqs: i64,
    pub cbt2_win: [i64; 4],
    pub cbt2_phase: u8,
    pub cbt2_settle: i64,
    pub cbt2_exit_t: i64,
    pub cbt2_ohm: u16,
    /// Write ODT windows (JESD209-4E §4.41.2): (ODTLon reference, ODTLoff reference) of the writes still to be reported.
    pub odt_wr: std::collections::VecDeque<(i64, i64)>,
    pub wl_dqs_t: i64,
    /// DQS_t level seen last and when each strobe pin last changed.
    pub dqs_chg_t: i64,
    /// A DQS_t edge of a write burst per lane waiting for the instant to end: (edge time, expected DQS_c level, DQS_c level last seen at that time).
    pub dqs_c_pend: [Option<(i64, bool, Option<bool>)>; 2],
    pub cs_chg_t: i64,
    pub pd_exit_t: i64,
    pub fsp_mrw_t: i64,
    pub freq_chg_t: i64,
    pub fsp_clk_chk: bool,
    pub tck_prev: i64,
    pub hi_pulse: i64,
    pub fifo_dirty: bool,
    pub fifo_pending: bool,
}

impl Chan {
    fn new(tck: i64) -> Chan {
        Chan {
            cur: ChanIn::default(),
            settled: ChanIn::default(),
            cur_t: NEVER,
            started: false,
            tck,
            last_rise: NEVER,
            last_fall: NEVER,
            half: 0,
            rises: 0,
            clk_start: NEVER,
            clk_edges_since_start: 0,
            mr: ModeRegisters::reset(),
            cke: false,
            cke_fall_t: 0,
            cke_rise_t: NEVER,
            sr: false,
            sre_t: NEVER,
            srx_t: NEVER,
            sr_ref_needed: false,
            cbt_active: false,
            cbt_enter_t: NEVER,
            cbt_vref_ca: None,
            cbt_ca_cap: 0,
            cbt_cap_valid: false,
            wl_en_t: NEVER,
            wl_lane_cap: [None; 2],
            rpt_t: NEVER,
            init_done: false,
            cke_first_rise: NEVER,
            pend: None,
            expect: None,
            des_need: 0,
            last: [None; NK],
            gates: Vec::new(),
            cmd_t: NEVER,
            banks: [Bank::default(); 8],
            act_log: VecDeque::new(),
            ref_t0: NEVER,
            ref_units: 0,
            ref_log: VecDeque::new(),
            refpb_mask: 0,
            last_refab: NEVER,
            last_refab_rfm: false,
            last_refpb_rfm: false,
            last_refpb: NEVER,
            last_refpb_bank: -1,
            pd_ref_reported: false,
            last_pre: NEVER,
            ccd_ready: NEVER,
            wr_ready: NEVER,
            rd_ready: NEVER,
            last_wr_cmd: NEVER,
            last_wr_bl: 16,
            last_wr_wl: 4,
            last_rd_cmd: NEVER,
            last_rd_bl: 16,
            last_mrr: NEVER,
            last_mpc_rd: NEVER,
            last_wrfifo: NEVER,
            osc_run_clk: None,
            cbt_class: 0,
            rd_q: VecDeque::new(),
            wr_q: VecDeque::new(),
            samples: VecDeque::new(),
            dq_hist: VecDeque::new(),
            dqs_fall_t: [NEVER; 2],
            dqs_rise_t: [NEVER; 2],
            wr_end_t: [NEVER; 2],
            last_dqs_edge: [NEVER; 2],
            fifo: [[(0, 0xFFFF, 0, 3); 16]; 5],
            fifo_w: 0,
            fifo_r: 0,
            osc_start: None,
            osc_count: None,
            osc_stop_t: NEVER,
            zq_start: NEVER,
            zq_latched: false,
            zq_busy_until: NEVER,
            temp_code: 0b011,
            tuf: false,
            ppr_protect: false,
            cbt_cs_t: NEVER,
            cbt_vref_t: NEVER,
            cbt_vref_wait: 0,
            cbt_hold_until: NEVER,
            cbt2: false,
            cbt2_edges: 0,
            cbt2_last_dqs: NEVER,
            cbt2_win: [NEVER; 4],
            cbt2_phase: 4,
            cbt2_settle: NEVER,
            cbt2_exit_t: NEVER,
            cbt2_ohm: 0,
            odt_wr: std::collections::VecDeque::new(),
            wl_dqs_t: NEVER,
            dqs_chg_t: NEVER,
            dqs_c_pend: [None; 2],
            cs_chg_t: NEVER,
            pd_exit_t: NEVER,
            fsp_mrw_t: NEVER,
            freq_chg_t: NEVER,
            fsp_clk_chk: false,
            tck_prev: tck,
            hi_pulse: NEVER,
            fifo_dirty: false,
            fifo_pending: false,
        }
    }
}

/// Sparse memory of one channel: row -> 1024 words of 16 bits (value in the low half, unknown mask in the high half).
pub(crate) type Mem = HashMap<(u8, u32), Vec<u32>>;

pub struct Device {
    pub(crate) cfg: Config,
    pub(crate) tm: Timings,
    pub(crate) ch: [Chan; 2],
    pub(crate) mem: [Mem; 2],
    viol: Vec<Violation>,
    fatal_idx: Option<usize>,
    pub(crate) n_viol: u64,
    // die level
    reset_prev: Option<bool>,
    reset_fall_t: i64,
    reset_rise_t: i64,
    pub(crate) powered_up: bool,
    pub(crate) temp_c: i32,
}

impl Device {
    pub fn new(cfg: Config) -> Device {
        let tm = cfg.timings();
        let tck = cfg.tck_ps;
        let mut d = Device {
            ch: [Chan::new(tck), Chan::new(tck)],
            mem: [Mem::new(), Mem::new()],
            viol: Vec::new(),
            fatal_idx: None,
            n_viol: 0,
            reset_prev: None,
            reset_fall_t: 0,
            reset_rise_t: NEVER,
            powered_up: false,
            temp_c: 60,
            cfg,
            tm,
        };
        d.load_static_mrs();
        d
    }

    fn load_static_mrs(&mut self) {
        for c in 0..2 {
            let m = &mut self.ch[c].mr;
            let g = crate::spec::geometry(self.cfg.density_gb).expect("density");
            // MR0: refresh mode, latency mode (byte), RFM support
            let mut mr0 = 0u8;
            if self.cfg.opts.modified_refresh_only {
                mr0 |= 1;
            }
            if self.cfg.byte_mode {
                mr0 |= 2;
            }
            if self.cfg.opts.rfm.is_some() {
                mr0 |= 4;
            }
            m.shared[0] = mr0;
            m.shared[8] = ((g.mr8_dual & 0xF) << 2) as u8;
            m.shared[25] = 0xFF;
            if let Some((raaimt, mult, dec)) = self.cfg.opts.rfm {
                m.shared[24] = 1 | (((raaimt / 8) as u8 & 0x1F) << 1) | (mult << 6);
                m.shared[36] = dec;
            }
        }
    }

    pub fn config(&self) -> &Config {
        &self.cfg
    }
    pub fn timings(&self) -> &Timings {
        &self.tm
    }
    pub fn mode_registers(&self, ch: usize) -> &ModeRegisters {
        &self.ch[ch].mr
    }
    /// The clock period the checker currently uses for channel `ch` (ps).
    pub fn tck_ps(&self, ch: usize) -> i64 {
        self.ch[ch].tck
    }
    /// The row open in `bank` of channel `ch`.
    pub fn open_row(&self, ch: usize, bank: usize) -> Option<u32> {
        self.ch[ch].banks[bank].row
    }
    pub fn take_violations(&mut self) -> Vec<Violation> {
        self.fatal_idx = None;
        std::mem::take(&mut self.viol)
    }
    pub fn violations(&self) -> &[Violation] {
        &self.viol
    }
    pub fn violation_count(&self) -> u64 {
        self.n_viol
    }
    /// The first violation in strict mode.
    pub fn fatal(&self) -> Option<&Violation> {
        if self.cfg.opts.check == CheckMode::Strict { self.fatal_idx.map(|i| &self.viol[i]) } else { None }
    }

    /// The die temperature (degrees C) behind MR4 (defined here: `mr::rate_code_for_temp`).
    pub fn set_temperature(&mut self, c: i32) {
        self.temp_c = c;
        let code = mr::rate_code_for_temp(c);
        for ch in self.ch.iter_mut() {
            let rro = ch.mr.shared[13] & 0x10 != 0;
            let shown = if !rro && matches!(code, 0b001 | 0b010) { 0b011 } else { code };
            if shown != ch.temp_code {
                ch.temp_code = shown;
                ch.tuf = true;
            }
        }
    }

    /// Backdoor: write a 16-bit word (`col` = 16-bit word address C9..C0).
    pub fn poke(&mut self, ch: usize, bank: usize, row: u32, col: u32, v: u16) {
        let r = self.row_mut(ch, bank as u8, row);
        r[(col & 1023) as usize] = v as u32;
    }

    /// Backdoor: read a 16-bit word; None = X.
    pub fn peek(&self, ch: usize, bank: usize, row: u32, col: u32) -> Option<u16> {
        match self.mem[ch].get(&(bank as u8, row)) {
            Some(r) => {
                let w = r[(col & 1023) as usize];
                if w >> 16 != 0 { None } else { Some(w as u16) }
            }
            None => match self.cfg.opts.uninit {
                Uninit::X => None,
                Uninit::Zero => Some(0),
                Uninit::Pattern(p) => Some(p),
            },
        }
    }

    // ---- violation plumbing
    pub(crate) fn v(&mut self, c: usize, rule: Rule, t: i64, cmd: Option<&'static str>, bank: Option<u32>, detail: String) {
        self.n_viol += 1;
        self.viol.push(Violation { rule, t_ps: t.max(0) as u64, ch: c, command: cmd, bank, detail });
        if self.fatal_idx.is_none() {
            self.fatal_idx = Some(self.viol.len() - 1);
        }
    }

    /// `now - since >= limit`, else a violation. `limit` is passed through the mutation hook under `name`.
    #[allow(clippy::too_many_arguments)] // one rule check: the channel, rule, limit name, both timestamps, the limit and the report fields are all distinct inputs (the mutation hook keys on the name)
    pub(crate) fn need(&mut self, c: usize, rule: Rule, name: &str, since: i64, limit: i64, now: i64, cmd: Option<K>, bank: Option<u32>, what: &str) {
        if since <= NEVER / 2 {
            return;
        }
        let limit = self.lim(c, name, limit);
        if now - since < limit {
            let detail = format!("{what}: {} ps after the earlier event, limit {limit} ps (clock {} ps)", now - since, self.ch[c].tck);
            self.v(c, rule, now, cmd.map(K::name), bank, detail);
        }
    }

    /// A derived limit (ps) through the mutation hook.
    pub(crate) fn lim(&self, c: usize, name: &str, v: i64) -> i64 {
        #[cfg(feature = "mutation")]
        {
            return crate::mutation::apply(name, v, self.ch[c].tck);
        }
        #[allow(unreachable_code)]
        {
            let _ = (c, name);
            v
        }
    }

    pub(crate) fn min_ps(&self, c: usize, name: &str) -> i64 {
        self.tm.min_ps(name, self.ch[c].tck)
    }
    pub(crate) fn max_ps(&self, c: usize, name: &str) -> i64 {
        self.tm.max_ps(name, self.ch[c].tck)
    }

    pub(crate) fn gate(&mut self, c: usize, rule: Rule, until: i64, allow: u16, what: &'static str) {
        self.ch[c].gates.push(Gate { rule, until, allow, what });
    }

    // ---- eval
    /// Advance to time `t` (ps) with the given pins and return the outputs. Call on every input change and at least on every CK edge.
    pub fn eval(&mut self, t_ps: u64, pins: &PinsIn) -> PinsOut {
        let t = t_ps as i64;
        self.eval_reset(t, pins.reset_n);
        for c in 0..self.cfg.channels {
            self.eval_chan(c, t, &pins.ch[c]);
        }
        self.outputs(t)
    }

    fn eval_reset(&mut self, t: i64, r: Bits) {
        let lvl = r.level();
        match (self.reset_prev, lvl) {
            (None, None) => {} // before the first defined level the supplies are not up (simulation start): not an error
            (_, None) => {
                self.v(0, Rule::x_clock, t, None, None, "RESET_n is unknown".into());
            }
            (None, Some(false)) | (Some(true), Some(false)) => {
                // reset asserted (power-up or a later reset): every channel returns to the reset state
                self.reset_fall_t = if self.reset_prev.is_none() { 0 } else { t };
                self.powered_up = false;
                let (tck, cfg_tck) = (self.ch[0].tck, self.cfg.tck_ps);
                let _ = tck;
                let was_init = self.ch.iter().any(|c| c.init_done);
                for c in 0..2 {
                    let (temp, cke, fall) = (self.ch[c].temp_code, self.ch[c].cke, self.ch[c].cke_fall_t);
                    let (cur, cur_t, started) = (self.ch[c].cur, self.ch[c].cur_t, self.ch[c].started);
                    self.ch[c] = Chan::new(cfg_tck);
                    let n = &mut self.ch[c];
                    n.temp_code = temp;
                    n.init_done = was_init;
                    // the pins keep their levels across a reset: CKE and the strobes are not reset
                    n.cke = cke;
                    n.cke_fall_t = fall;
                    n.cur = cur;
                    n.settled = cur;
                    n.cur_t = cur_t;
                    n.started = started;
                }
                self.load_static_mrs();
            }
            (Some(false), Some(true)) | (None, Some(true)) => {
                // reset released: tINIT1 (power-up) / tPW_RESET (reset with stable power), tINIT2 (CKE low before)
                let low = t - self.reset_fall_t;
                let was_init = self.ch.iter().any(|c| c.init_done);
                if self.reset_prev.is_some() {
                    if was_init {
                        let lim = self.lim(0, "tPW_RESET", self.tm.min_ps("tPW_RESET", self.cfg.tck_ps));
                        if low < lim {
                            self.v(0, Rule::tPW_RESET, t, None, None, format!("RESET_n low {low} ps, minimum {lim} ps"));
                        }
                    } else {
                        let lim = self.lim(0, "tINIT1", self.cfg.opts.t_init1_ps as i64);
                        if low < lim {
                            self.v(0, Rule::tINIT1, t, None, None, format!("RESET_n low {low} ps after power-up, minimum {lim} ps"));
                        }
                    }
                }
                self.powered_up = true;
                self.reset_rise_t = t;
                for c in 0..self.cfg.channels {
                    let (cke, fall) = (self.ch[c].cke, self.ch[c].cke_fall_t);
                    let lim = self.lim(c, "tINIT2", self.tm.min_ps("tINIT2", self.cfg.tck_ps));
                    if cke || t - fall < lim {
                        self.v(c, Rule::tINIT2, t, None, None, format!("CKE low {} ps before RESET_n rises, minimum {lim} ps", if cke { -1 } else { t - fall }));
                    }
                }
            }
            _ => {}
        }
        self.reset_prev = lvl;
    }

    fn eval_chan(&mut self, c: usize, t: i64, inp: &ChanIn) {
        {
            let ch = &mut self.ch[c];
            if t > ch.cur_t {
                ch.settled = ch.cur;
                ch.cur_t = t;
            }
            if !ch.started {
                ch.started = true;
                ch.cur = *inp;
                ch.settled = *inp;
                ch.cke = inp.cke.level() == Some(true);
                ch.cke_fall_t = t;
                return self.after_pins(c, t, *inp, *inp);
            }
        }
        let prev = self.ch[c].cur;
        self.ch[c].cur = *inp;
        self.after_pins(c, t, prev, *inp);
    }

    fn after_pins(&mut self, c: usize, t: i64, prev: ChanIn, now: ChanIn) {
        if prev.cs != now.cs && self.powered_up {
            self.cs_change(c, t);
        }
        // CKE (asynchronous)
        let (pc, nc) = (prev.cke.level(), now.cke.level());
        if nc.is_none() {
            if self.powered_up {
                self.v(c, Rule::x_cmd, t, None, None, "CKE is unknown".into());
            }
        } else if pc != nc && self.ch[c].started {
            self.cke_change(c, t, nc == Some(true));
        }
        // clock
        match (prev.ck_t.level(), now.ck_t.level()) {
            (Some(false), Some(true)) => self.rise(c, t),
            (Some(true), Some(false)) => self.fall(c, t),
            (_, None)
                if (self.ch[c].init_done || self.ch[c].cke) => {
                    self.v(c, Rule::x_clock, t, None, None, "CK_t is unknown".into());
                }
            _ => {}
        }
        // data strobes and DQ (writes, write leveling, CBT, RPT)
        self.pins_data(c, t, &prev, &now);
    }

    /// A CK_t falling edge: high pulse width.
    fn fall(&mut self, c: usize, t: i64) {
        let ch = &mut self.ch[c];
        ch.half += 1;
        if !self.powered_up {
            ch.last_fall = t;
            return;
        }
        ch.last_fall = t;
        let lr = ch.last_rise;
        // the high pulse is checked at the next rising edge, against the period of its own cycle
        ch.hi_pulse = if lr > NEVER / 2 { t - lr } else { NEVER };
        self.data_edge(c, t);
    }

    /// A CK_t rising edge.
    fn rise(&mut self, c: usize, t: i64) {
        // period and low pulse
        let gap_ok = {
            let ch = &self.ch[c];
            ch.last_rise > NEVER / 2 && t - ch.last_rise < 4 * ch.tck.max(1) + 8
        };
        if gap_ok {
            let ch = &mut self.ch[c];
            let per = t - ch.last_rise;
            ch.tck_prev = ch.tck;
            ch.tck = per;
            ch.clk_edges_since_start += 1;
            let lf = ch.last_fall;
            let tck = ch.tck;
            let rate = self.cfg.rate;
            // tCK(abs) >= tCK(avg)min - tJIT(per) (Table 218, p.317): only for the speed classes the table gives numbers for
            if let (Some(avg), Some(jit)) = (self.row_ps(c, "tCK(avg)", false), self.row_ps(c, "tJIT(per)", true)) {
                let lim = self.lim(c, "tCK(abs)", avg - jit);
                if per < lim {
                    self.v(c, Rule::tCK_abs, t, None, None, format!("CK period {per} ps below {lim} ps (LPDDR4-{rate})"));
                }
            }
            // a period change of more than 25 % is a frequency change (tCKFSPE / tCKFSPX), not jitter
            let freq_change = (per - self.ch[c].tck_prev).abs() * 4 > self.ch[c].tck_prev;
            if let Some(cc) = self.row_ps(c, "tJIT(cc)", true) {
                let pv = self.ch[c].tck_prev;
                let lim = self.lim(c, "tCK(abs)", cc);
                if pv > 0 && !freq_change && (per - pv).abs() > lim {
                    self.v(c, Rule::tCK_abs, t, None, None, format!("cycle-to-cycle jitter {} ps above {lim} ps", (per - pv).abs()));
                }
            }
            // a frequency change: tCKFSPE after an FSP switch MRW, tCKFSPX before the next command
            if freq_change && self.ch[c].tck_prev > 0 {
                self.ch[c].freq_chg_t = t;
                let m = self.ch[c].fsp_mrw_t;
                if m > NEVER / 2 && self.ch[c].fsp_clk_chk {
                    let lim = self.min_ps(c, "tCKFSPE");
                    self.need(c, Rule::tCKFSPE, "tCKFSPE", m, lim, t, None, None, "clock frequency change after the FSP switch");
                    self.ch[c].fsp_clk_chk = false;
                }
            }
            let hi = self.ch[c].hi_pulse;
            if hi > NEVER / 2 && self.ch[c].clk_edges_since_start >= 2 {
                let (m, mx) = (
                    self.tm.row("tCH(abs)", false).map(|p| p.ps(tck)).unwrap_or(0),
                    self.tm.row("tCH(abs)", true).map(|p| p.ps(tck)).unwrap_or(i64::MAX),
                );
                let m = self.lim(c, "tCH(abs)", m);
                if hi < m || hi > mx {
                    self.v(c, Rule::tCH_abs, t, None, None, format!("CK high pulse {hi} ps at tCK {tck} ps, allowed {m}..{mx} ps"));
                }
            }
            if lf > NEVER / 2 && lf > t - per {
                let lo = t - lf;
                let (m, mx) = (
                    self.tm.row("tCL(abs)", false).map(|p| p.ps(tck)).unwrap_or(0),
                    self.tm.row("tCL(abs)", true).map(|p| p.ps(tck)).unwrap_or(i64::MAX),
                );
                let m = self.lim(c, "tCL(abs)", m);
                if lo < m || lo > mx {
                    self.v(c, Rule::tCL_abs, t, None, None, format!("CK low pulse {lo} ps at tCK {tck} ps, allowed {m}..{mx} ps"));
                }
            }
        } else {
            let ch = &mut self.ch[c];
            let (lr, kf, cke) = (ch.last_rise, ch.cke_fall_t, ch.cke);
            ch.clk_start = t;
            ch.clk_edges_since_start = 0;
            if lr > NEVER / 2 {
                ch.freq_chg_t = t;
                if !cke && ch.init_done {
                    // the clock must run tCKELCK after CKE low before it may stop (Table 174)
                    let lim = self.min_ps(c, "tCKELCK");
                    self.need(c, Rule::tCKELCK, "tCKELCK", kf, lim, lr, None, None, "clock stopped after CKE low");
                }
                let m = self.ch[c].fsp_mrw_t;
                if m > NEVER / 2 && self.ch[c].fsp_clk_chk {
                    let lim = self.min_ps(c, "tCKFSPE");
                    self.need(c, Rule::tCKFSPE, "tCKFSPE", m, lim, lr, None, None, "clock stopped after the FSP switch");
                    self.ch[c].fsp_clk_chk = false;
                }
            }
        }
        {
            let ch = &mut self.ch[c];
            ch.last_rise = t;
            ch.half += 1;
            ch.rises += 1;
        }
        if !self.powered_up {
            return;
        }
        self.tick(c, t);
        self.data_edge(c, t);
        self.sample_cmd(c, t);
    }

    /// Per rising edge time-based checks.
    fn tick(&mut self, c: usize, t: i64) {
        // tRAS(max): a row open too long
        let tref = self.trefi_eff(c);
        let lim = (9 * tref).min(self.max_ps(c, "tRAS(max)"));
        let lim = self.lim(c, "tRAS(max)", lim);
        for b in 0..8 {
            let bk = self.ch[c].banks[b];
            if bk.row.is_some() && t - bk.t_act > lim && bk.t_act > NEVER / 2 && !self.ch[c].sr && t - bk.max_rep_t > 100_000_000_000 {
                self.ch[c].banks[b].max_rep_t = t; // reported once per 100 ms of simulated time
                self.v(c, Rule::tRAS_max, t, None, Some(b as u32), format!("row open {} ps, maximum {lim} ps", t - bk.t_act));
            }
        }
        self.refresh_tick(c, t);
    }

    /// The effective tREFI (ps): 3.904 us x the refresh rate multiplier of MR4 (Table 25, 116).
    pub(crate) fn trefi_eff(&self, c: usize) -> i64 {
        let base = self.lim(c, "tREFI", self.tm.max_ps("tREFI", self.ch[c].tck));
        let m = mr::rate_mult_x4(self.ch[c].temp_code).unwrap_or(4) as i64;
        base * m / 4
    }

    // ---- CKE
    fn cke_change(&mut self, c: usize, t: i64, high: bool) {
        self.ch[c].cke = high;
        if !self.powered_up {
            if !high {
                self.ch[c].cke_fall_t = t;
            }
            return;
        }
        if !high {
            self.cke_fall(c, t);
        } else {
            self.cke_rise(c, t);
        }
    }

    /// A change of CS: it must be stable around CKE edges (Table 174: tCSCKE, tCKELCS, tCSCKEH, tCKEHCS).
    fn cs_change(&mut self, c: usize, t: i64) {
        let ch = &self.ch[c];
        let (cke, fall, rise, cbt) = (ch.cke, ch.cke_fall_t, ch.cke_rise_t, ch.cbt_active);
        if !cke && !cbt && ch.init_done {
            let lim = self.min_ps(c, "tCKELCS");
            self.need(c, Rule::tCKELCS, "tCKELCS", fall, lim, t, None, None, "CS changed after CKE low");
        } else if cke && rise > NEVER / 2 && ch.init_done {
            let lim = self.min_ps(c, "tCKEHCS");
            self.need(c, Rule::tCKEHCS, "tCKEHCS", rise, lim, t, None, None, "CS changed after CKE high");
        }
        self.ch[c].cs_chg_t = t;
    }

    fn cke_fall(&mut self, c: usize, t: i64) {
        let cs = self.ch[c].cs_chg_t;
        let lim = self.min_ps(c, "tCSCKE");
        self.need(c, Rule::tCSCKE, "tCSCKE", cs, lim, t, None, None, "CKE low after a CS change");
        let (cmd_t, last_rise, tck) = (self.ch[c].cmd_t, self.ch[c].last_rise, self.ch[c].tck);
        // tCMDCKE: delay from the last command to CKE low
        let lim = self.min_ps(c, "tCMDCKE");
        self.need(c, Rule::tCMDCKE, "tCMDCKE", cmd_t, lim, t, None, None, "CKE low after a command");
        // tMRWCKEL after an MRW (entry to CBT is MRW, then CKE low)
        if let Some(e) = self.ch[c].last[K::Mrw as usize] {
            let lim = self.min_ps(c, "tMRWCKEL");
            self.need(c, Rule::tMRWCKEL, "tMRWCKEL", e.t, lim, t, Some(K::Mrw), None, "CKE low after an MRW");
        }
        if let Some(e) = self.ch[c].last[K::Mpc as usize]
            && self.ch[c].zq_start == e.t {
                let lim = self.min_ps(c, "tZQCKE");
                self.need(c, Rule::tZQCKE, "tZQCKE", e.t, lim, t, Some(K::Mpc), None, "CKE low after ZQCal Start");
            }
        // a partially issued command, or CKE low inside the two-cycle sequences
        if self.ch[c].pend.is_some() || self.ch[c].expect.is_some() {
            self.v(c, Rule::cmd_seq, t, None, None, "CKE went low inside a multi-cycle command".into());
            self.ch[c].pend = None;
            self.ch[c].expect = None;
        }
        let _ = (last_rise, tck);
        self.ch[c].cke_fall_t = t;
        if self.ch[c].mr.cbt() {
            self.cbt_enter(c, t);
        } else if self.ch[c].sr {
            let sre = self.ch[c].sre_t;
            let lim = self.min_ps(c, "tESCKE");
            self.need(c, Rule::tESCKE, "tESCKE", sre, lim, t, Some(K::Sre), None, "CKE low after SRE");
        } else {
            // power-down: not while a MRW-driven mode change or the DQS oscillator is running
            if self.ch[c].osc_start.is_some() {
                self.v(c, Rule::pd_illegal, t, None, None, "CKE low while the DQS interval oscillator runs".into());
            }
            if self.ch[c].mr.vrcg() && self.ch[c].gates.iter().any(|g| g.rule == Rule::tVRCG && g.until > t) {
                self.v(c, Rule::pd_illegal, t, None, None, "CKE low during a VRCG transition".into());
            }
        }
    }

    fn cke_rise(&mut self, c: usize, t: i64) {
        if self.ch[c].init_done {
            let (cs, lim) = (self.ch[c].cs_chg_t, self.min_ps(c, "tCSCKEH"));
            self.need(c, Rule::tCSCKEH, "tCSCKEH", cs, lim, t, None, None, "CKE high after a CS change");
        }
        
        let first = self.ch[c].cke_rise_t <= NEVER / 2 && !self.ch[c].init_done;
        if first {
            // power-up / reset: tINIT2 is checked at RESET_n release, tINIT3 here, tINIT4 (clock) here
            let since_reset = t - self.reset_rise_t;
            let lim = self.lim(c, "tINIT3", self.cfg.opts.t_init3_ps as i64);
            if since_reset < lim {
                self.v(c, Rule::tINIT3, t, None, None, format!("CKE high {since_reset} ps after RESET_n, minimum {lim} ps"));
            }
            let lim = self.lim(c, "tINIT4", 5 * self.ch[c].tck);
            let run = if self.ch[c].last_rise > NEVER / 2 { t - self.ch[c].clk_start } else { 0 };
            let enough = self.ch[c].clk_edges_since_start >= 5 || run >= lim;
            if !enough || self.ch[c].last_rise <= NEVER / 2 {
                self.v(c, Rule::tINIT4, t, None, None, format!("clock stable for {run} ps before CKE high, minimum {lim} ps (5 tCK)"));
            }
            self.ch[c].cke_first_rise = t;
            self.ch[c].init_done = true;
            let until = t + self.lim(c, "tINIT5", self.tm.min_ps("tINIT5", self.ch[c].tck));
            self.gate(c, Rule::tINIT5, until, ONLY_DES, "first MRW/MRR after CKE high");
            self.ch[c].cke_rise_t = t;
            self.ch[c].ref_t0 = t;
            return;
        }
        // tCKE: minimum low pulse
        let lim = self.min_ps(c, "tCKE");
        self.need(c, Rule::tCKE, "tCKE", self.ch[c].cke_fall_t, lim, t, None, None, "CKE low pulse");
        // tCKCKEH: valid clock before CKE high
        let lim = self.min_ps(c, "tCKCKEH");
        let clk = self.ch[c].clk_start;
        if clk > NEVER / 2 && clk > self.ch[c].cke_fall_t {
            self.need(c, Rule::tCKCKEH, "tCKCKEH", clk, lim, t, None, None, "clock restarted before CKE high");
        }
        self.ch[c].cke_rise_t = t;
        if self.ch[c].cbt_active {
            self.cbt_exit(c, t);
        } else if self.ch[c].sr {
            // CKE high in self refresh: only SRX / MRR / MRW / MPC / DES until SRX
        } else {
            self.ch[c].pd_exit_t = t;
            let until = t + self.lim(c, "tXP", self.min_ps(c, "tXP"));
            self.gate(c, Rule::tXP, until, ONLY_DES, "command after power-down exit");
            let mrri = until + self.lim(c, "tMRRI", self.min_ps(c, "tRCD") + self.tm.min_ps("tMRRI_add", self.ch[c].tck));
            self.gate(c, Rule::tMRRI, mrri, ALL_K & !K::Mrr.bit(), "MRR after power-down exit (tXP + tMRRI)");
        }
    }
}
