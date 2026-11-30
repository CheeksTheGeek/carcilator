// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The quad-channel PHY layer (SD4): WCK tracking, CA deframing with the RS(11,9) x 2 decoder, lane (de)serialisation of the four
//! HBM4 channels, RCK / ER / CATTRIP / WSO outputs, training status, reset and initialisation sequencing, the IEEE 1500 hookup.
//!
//! Time: the PHY works in fs and UI. UI n is the interval that starts at WCK edge n (both polarities count); frame f = UIs 8f..8f+7 is
//! the CA codeword of internal CK edge f (choices M1-M3, M7). A lane's value for UI n is the level at `E_n - UI/4` (choice M5).

use crate::chan::{Channel, Out};
use crate::ieee1500::{self, Port, Wrapped, bits_to_u128, instr, u128_to_bits};
use crate::mutation;
use crate::pins::{Bits, CA_LANES, CA_MASK, DQ_LANES, DQ_MASK, PinsIn, PinsOut};
use crate::rs::{self, FrameStatus};
use crate::rules::{Rule, Violation};
use crate::timing::{CheckMode, Config, InitLimits, Options};
use std::collections::VecDeque;

/// Lane history: the latest two changes of every lane, for sampling in the past.
#[derive(Clone, Debug)]
struct Hist {
    cur: Bits,
    prev: Bits,
    chg1: [u64; 18],
    chg2: [u64; 18],
    n: u32,
}

impl Hist {
    fn new(n: u32) -> Hist {
        Hist { cur: Bits::x(n), prev: Bits::x(n), chg1: [0; 18], chg2: [0; 18], n }
    }
    fn update(&mut self, now: Bits, t: u64) {
        let d = self.cur.diff(&now, (1u32 << self.n) - 1);
        if d == 0 {
            return;
        }
        for l in 0..self.n as usize {
            if (d >> l) & 1 == 1 {
                self.chg2[l] = self.chg1[l];
                self.chg1[l] = t;
            }
        }
        // `prev` keeps, per lane, the value before the latest change
        let keep = !d & ((1u32 << self.n) - 1);
        self.prev = Bits { val: (self.prev.val & keep) | (self.cur.val & d), unk: (self.prev.unk & keep) | (self.cur.unk & d) };
        self.cur = now;
    }
    /// Lane value at time `ts`.
    fn at(&self, l: u32, ts: u64) -> Option<bool> {
        if self.chg1[l as usize] <= ts { self.cur.get(l) } else { self.prev.get(l) }
    }
    /// Lanes with a change within `[ts - hw, ts + hw]`.
    fn near(&self, ts: u64, hw: u64) -> u32 {
        let mut m = 0;
        for l in 0..self.n as usize {
            for c in [self.chg1[l], self.chg2[l]] {
                if c != 0 && c + hw >= ts && c <= ts + hw {
                    m |= 1 << l;
                }
            }
        }
        m
    }
}

#[derive(Clone, Debug)]
struct RdBurst {
    ch: usize,
    start_ui: u64,
    val: [u128; 8],
    unk: [u128; 8],
    oe: [u128; 8],
}

#[derive(Clone, Debug)]
struct WrWin {
    ch: usize,
    pc: u8,
    start_ui: u64,
    start_tick: u64,
    beat_val: u128,
    beat_unk: u128,
}

#[derive(Clone, Copy, Debug, Default)]
struct WckState {
    lvl: Option<bool>,
    last_rise: Option<u64>,
    last_fall: Option<u64>,
    prev_rise: Option<u64>,
    last_edge: Option<u64>,
    static_since: Option<u64>,
    stable: u32,
    running: bool,
}

/// Training pattern generator / checker state of one lane group.
#[derive(Clone, Debug, Default)]
struct LaneTrain {
    /// last 32 received bits of each lane (bit 0 = latest)
    shreg: u32,
    ok_run: u32,
}

/// All device state except the IEEE 1500 port.
#[derive(Clone, Debug)]
pub struct Core {
    pub cfg: Config,
    pub opts: Options,
    init: InitLimits,
    pub ch: [Channel; 4],
    ca: Hist,
    dq: [Hist; 4],
    reset_n: bool,
    seen_reset_high: bool,
    reset_low_fs: Option<u64>,
    reset_rise_fs: Option<u64>,
    wrst_n: bool,
    wck: WckState,
    /// UI counter of the current sync segment (`None` = not synchronised).
    ui: Option<u64>,
    ui_abs: u64,
    frame_ui0: u64,
    tick0: u64,
    first_rise_fs: Option<u64>,
    armed: bool,
    frame_bits: [u8; 11],
    frame_unk: [u8; 11],
    frames: u64,
    pub t: u64,
    pub viol: Vec<Violation>,
    pub counts: std::collections::BTreeMap<&'static str, u64>,
    reads: Vec<RdBurst>,
    wins: Vec<WrWin>,
    rd_windows: Vec<(usize, u64, u64)>,
    wr_windows: Vec<(usize, u64, u64)>,
    er_queue: VecDeque<(u64, u8)>,
    er0: bool,
    er_train: u8,
    rck_t: bool,
    dq_out: [u32; 4],
    dq_out_unk: [u32; 4],
    dq_out_oe: [u32; 4],
    pub train_ctl: [u8; 2],
    pub lane_timing: [u8; 83],
    pub lane_offset: [u8; 83],
    train_ca: LaneTrain,
    train_dq: Vec<LaneTrain>,
    pub cattrip_sticky: bool,
    pub temp_c: i32,
    pub fec_ce: u64,
    pub fec_ue: u64,
    pub frames_decoded: u64,
    pub wsr: [bool; 4],
    pub hbm_reset: bool,
    pub resets: u32,
    pub stats_evals: u64,
}

/// Most violations a quad keeps for `drain_violations` / `violations`; `rule_counts` keeps counting.
pub const MAX_STORED_VIOLATIONS: usize = 100_000;

#[derive(Clone)]
pub struct Quad {
    pub core: Core,
    port: Port,
}

impl Core {
    fn new(cfg: &Config, opts: &Options) -> Core {
        let chans = [
            Channel::new(cfg, opts, 0),
            Channel::new(cfg, opts, 1),
            Channel::new(cfg, opts, 2),
            Channel::new(cfg, opts, 3),
        ];
        Core {
            cfg: *cfg,
            opts: opts.clone(),
            init: InitLimits::new(cfg, opts),
            ch: chans,
            ca: Hist::new(CA_LANES),
            dq: [Hist::new(DQ_LANES), Hist::new(DQ_LANES), Hist::new(DQ_LANES), Hist::new(DQ_LANES)],
            reset_n: false,
            seen_reset_high: false,
            reset_low_fs: None,
            reset_rise_fs: None,
            wrst_n: false,
            wck: WckState::default(),
            ui: None,
            ui_abs: 0,
            frame_ui0: 0,
            tick0: 0,
            first_rise_fs: None,
            armed: false,
            frame_bits: [0; 11],
            frame_unk: [0; 11],
            frames: 0,
            t: 0,
            viol: Vec::new(),
            counts: Default::default(),
            reads: Vec::new(),
            wins: Vec::new(),
            rd_windows: Vec::new(),
            wr_windows: Vec::new(),
            er_queue: VecDeque::new(),
            er0: false,
            er_train: 0,
            rck_t: false,
            dq_out: [0; 4],
            dq_out_unk: [0; 4],
            dq_out_oe: [0; 4],
            train_ctl: [0, 0xF0],
            lane_timing: [0x7F; 83],
            lane_offset: [0x7F; 83],
            train_ca: LaneTrain::default(),
            train_dq: vec![LaneTrain::default(); 72],
            cattrip_sticky: false,
            temp_c: 40,
            fec_ce: 0,
            fec_ue: 0,
            frames_decoded: 0,
            wsr: [false; 4],
            hbm_reset: false,
            resets: 0,
            stats_evals: 0,
        }
    }

    fn violate(&mut self, rule: Rule, ch: Option<(u8, u8)>, cmd: Option<&'static str>, detail: String) {
        *self.counts.entry(rule.name()).or_insert(0) += 1;
        let v = Violation { rule, t_fs: self.t, ui: self.ui_abs, chan: ch, command: cmd, detail, src: rule.src() };
        if self.opts.check == CheckMode::Strict {
            panic!("{v}");
        }
        // a limit that is violated on every cycle (a mutated one) must not eat the memory: the counts stay exact, the stored list is capped (defined here)
        if self.viol.len() < MAX_STORED_VIOLATIONS {
            self.viol.push(v);
        }
    }

    fn ui_fs(&self) -> u64 {
        self.cfg.ui_fs()
    }

    /// UI at which frame (tick) `tk` starts.
    fn frame_ui(&self, tk: u64) -> u64 {
        self.frame_ui0 + 8 * (tk - self.tick0)
    }

    fn functional_reset(&mut self) {
        for c in self.ch.iter_mut() {
            c.reset(0);
        }
        self.ui = None;
        self.armed = false;
        self.first_rise_fs = None;
        self.frames = 0;
        self.tick0 = 0;
        self.reads.clear();
        self.wins.clear();
        self.rd_windows.clear();
        self.wr_windows.clear();
        self.er_queue.clear();
        self.frame_bits = [0; 11];
        self.frame_unk = [0; 11];
        self.train_ctl = [0, 0xF0];
        self.lane_timing = [0x7F; 83];
        self.lane_offset = [0x7F; 83];
        self.er0 = false;
        self.er_train = 0;
        self.resets += 1;
    }

    // ---------------------------------------------------------------------------------------------------------------------------
    // pin level

    fn eval_pins(&mut self, t: u64, p: &PinsIn) {
        self.stats_evals += 1;
        self.t = t;
        self.ca.update(p.ca.masked(CA_MASK), t);
        for k in 0..4 {
            self.dq[k].update(p.dq[k].masked(DQ_MASK), t);
        }
        // RESET_n
        let rn = p.reset_n.level();
        if let Some(r) = rn {
            if !r && (self.reset_n || self.reset_low_fs.is_none()) {
                self.reset_low_fs = Some(if self.reset_low_fs.is_none() && !self.seen_reset_high { 0 } else { t });
                if self.reset_n || self.hbm_reset {
                    self.functional_reset();
                }
            }
            if r && !self.reset_n {
                self.reset_released(t);
            }
            self.reset_n = r;
        }
        // WRST_n: tINIT3
        if let Some(w) = p.wrst_n.level() {
            if w && !self.wrst_n
                && let Some(rise) = self.reset_rise_fs
                && t - rise < self.init.tinit3_fs
            {
                let need = mutation::adjust(Rule::tINIT3, self.init.tinit3_fs as i64);
                if ((t - rise) as i64) < need {
                    self.violate(Rule::tINIT3, None, None, format!("WRST_n HIGH {} fs after RESET_n HIGH, minimum {need} fs", t - rise));
                }
            }
            self.wrst_n = w;
        }
        // WCK
        let wt = p.wck_t.level();
        let wc = p.wck_c.level();
        let lvl = match (wt, wc) {
            (Some(a), Some(b)) if a != b => Some(a),
            _ => None,
        };
        match lvl {
            None => {
                if self.reset_n && self.seen_reset_high && self.armed {
                    self.violate(Rule::X_clock, None, None, "WCK_t/WCK_c unknown or equal while running".into());
                }
            }
            Some(l) => {
                if self.wck.static_since.is_none() && self.wck.lvl.is_none() && !l {
                    self.wck.static_since = Some(t);
                }
                if let Some(prev) = self.wck.lvl
                    && prev != l
                {
                    self.wck_edge(t, l);
                } else if self.wck.lvl.is_none() {
                    // first valid level: static low is the pre-toggle state (tINIT2)
                    self.wck.lvl = Some(l);
                    if !l {
                        self.wck.static_since = Some(t);
                    }
                }
            }
        }
    }

    fn reset_released(&mut self, t: u64) {
        let low = self.reset_low_fs.unwrap_or(0);
        let dur = t - low;
        let (rule, min) = if !self.seen_reset_high { (Rule::tINIT1, self.init.tinit1_fs) } else { (Rule::tPW_RESET, self.init.tpw_reset_fs) };
        let m = mutation::adjust(rule, min as i64);
        if (dur as i64) < m {
            self.violate(rule, None, None, format!("RESET_n was LOW for {dur} fs, minimum {m} fs"));
        }
        // tINIT2: WCK static (t LOW, c HIGH) for >= 10 ns before RESET_n HIGH
        let quiet_since = self.wck.last_edge.unwrap_or(0);
        let ok = match self.wck.lvl {
            Some(false) => {
                let m = mutation::adjust(Rule::tINIT2, self.init.tinit2_fs as i64);
                (t - quiet_since) as i64 >= m
            }
            _ => false,
        };
        if !ok {
            self.violate(Rule::tINIT2, None, None, "WCK was not static (t LOW, c HIGH) for tINIT2 before RESET_n HIGH".into());
        }
        self.seen_reset_high = true;
        self.reset_rise_fs = Some(t);
        self.first_rise_fs = None;
        self.ui = None;
        self.armed = false;
    }

    fn wck_edge(&mut self, t: u64, new: bool) {
        let ui_fs = self.ui_fs();
        let per_cfg = self.cfg.wck_period_fs;
        let in_sr = self.ch.iter().all(|c| c.in_self_refresh());
        // period and pulse checks on the rising edge
        self.wck.lvl = Some(new);
        let gap_stopped = self.wck.last_edge.is_some_and(|e| t - e > 8 * per_cfg) && in_sr;
        if gap_stopped {
            self.wck.stable = 0;
            self.wck.last_rise = None;
            self.wck.last_fall = None;
            self.wck.prev_rise = None;
            self.ui = None; // resync on the next rising edge (WCK stopped in self refresh, §6.5)
        }
        if new {
            if let (Some(r), Some(f)) = (self.wck.last_rise, self.wck.last_fall) {
                let per = t - r;
                let bin = self.cfg.bin_info();
                let min = (bin.twck_min_ps * 1000.0) as i64;
                let m = mutation::adjust(Rule::tWCK, min);
                if (per as i64) < m && !in_sr {
                    self.violate(Rule::tWCK, None, None, format!("WCK period {per} fs, minimum {m} fs"));
                }
                let maxp = mutation::adjust_hi(Rule::tWCK, self.init.twck_max_fs);
                if (per as i64) > maxp && !in_sr {
                    self.violate(Rule::tWCK, None, None, format!("WCK period {per} fs, maximum {maxp} fs"));
                }
                if per.abs_diff(per_cfg) * 50 > per_cfg && !in_sr {
                    self.violate(Rule::tWCK, None, None, format!("WCK period {per} fs differs from the configured {per_cfg} fs by more than 2%"));
                }
                if f > r {
                    let high = f - r;
                    let low = t - f;
                    // Table 89 note 42: 0.47 .. 0.53 of the period (thousandths)
                    let hmin = mutation::adjust(Rule::tWCKH, (per * self.init.wck_pulse_min_milli / 1000) as i64);
                    let hmax = mutation::adjust_hi(Rule::tWCKH, (per * self.init.wck_pulse_max_milli / 1000) as i64);
                    if (high as i64) < hmin || (high as i64) > hmax {
                        self.violate(Rule::tWCKH, None, None, format!("WCK high {high} fs of period {per} fs (0.47..0.53)"));
                    }
                    let lmin = mutation::adjust(Rule::tWCKL, (per * self.init.wck_pulse_min_milli / 1000) as i64);
                    let lmax = mutation::adjust_hi(Rule::tWCKL, (per * self.init.wck_pulse_max_milli / 1000) as i64);
                    if (low as i64) < lmin || (low as i64) > lmax {
                        self.violate(Rule::tWCKL, None, None, format!("WCK low {low} fs of period {per} fs (0.47..0.53)"));
                    }
                }
                self.wck.stable += 1;
            }
            self.wck.prev_rise = self.wck.last_rise;
            self.wck.last_rise = Some(t);
        } else {
            self.wck.last_fall = Some(t);
        }
        self.wck.last_edge = Some(t);
        self.wck.running = true;
        self.wck.static_since = None;
        if !self.reset_n || !self.seen_reset_high {
            return;
        }
        // sync: the first rising edge after RESET_n HIGH (or after a WCK restart) is UI 0 / frame 0
        if self.ui.is_none() {
            if !new {
                return;
            }
            self.ui = Some(0);
            if self.first_rise_fs.is_none() {
                self.first_rise_fs = Some(t);
                self.frame_ui0 = self.ui_abs;
                self.tick0 = 0;
            } else {
                // restart after self refresh: frames continue with the next even tick
                let tk = (self.frames + 1) & !1;
                self.frame_ui0 = self.ui_abs;
                self.tick0 = tk;
                self.frames = tk;
            }
        }
        let n = self.ui.unwrap();
        self.ui_edge(t, n);
        self.ui = Some(n + 1);
        self.ui_abs += 1;
        let _ = ui_fs;
    }

    /// Sampling instant of a CA lane / DQ lane for the edge at `t`: `E - UI/4 + trained offset`.
    fn sample_ts(&self, t: u64, code: u8) -> u64 {
        let ui = self.ui_fs() as i64;
        let off = (code as i64 - 127) * ui / 1000;
        (t as i64 - ui / 4 + off).max(0) as u64
    }

    fn eye_hw(&self) -> u64 {
        let ew = 650i64; // EW = 0.65 UI (Table 77), thousandths
        let hw = (self.ui_fs() as i64) * (1000 - ew) / 2 / 1000;
        mutation::adjust(Rule::EW_CA, hw).max(0) as u64
    }

    fn ui_edge(&mut self, t: u64, n: u64) {
        let abs = self.ui_abs;
        let k = (n % 8) as u32;
        // ---- CA lane sampling (always after arming, also used by training status)
        let hw = self.eye_hw();
        let train_wr = self.train_ctl[0] & 0xE0 != 0;
        let mut ca_bits = 0u32;
        let mut ca_unk = 0u32;
        let mut eye_ca = 0u32;
        for l in 0..CA_LANES {
            let ts = self.sample_ts(t, self.lane_timing[self.ca_index(l)]);
            match self.ca.at(l, ts) {
                Some(b) => ca_bits |= (b as u32) << l,
                None => ca_unk |= 1 << l,
            }
            if self.armed || train_wr {
                eye_ca |= self.ca.near(ts, hw) & (1 << l);
            }
        }
        if eye_ca != 0 && (self.armed || train_wr) {
            self.violate(Rule::EW_CA, None, None, format!("CA lanes {eye_ca:#05x} change inside the sampling eye of UI {n}"));
        }
        for l in 0..CA_LANES as usize {
            self.frame_bits[l] |= (((ca_bits >> l) & 1) as u8) << k;
            self.frame_unk[l] |= (((ca_unk >> l) & 1) as u8) << k;
        }
        // ---- DQ lanes: write windows and training
        self.dq_ui(t, abs);
        // ---- frame complete
        if k == 7 {
            let f = n / 8;
            let bytes = self.frame_bits;
            let unk = self.frame_unk;
            self.frame_bits = [0; 11];
            self.frame_unk = [0; 11];
            self.frame_done(t, f, bytes, unk);
        }
        // ---- outputs for this UI
        self.outputs_for_ui(abs);
    }

    fn ca_index(&self, l: u32) -> usize {
        // lane timing register layout of Table 128: DQ[0] 0..17, DQ[1] 18..35, CA 36..46, DQ[2] 47..64, DQ[3] 65..82 (lane index in 8-bit units)
        36 + l as usize
    }
    fn dq_index(&self, k: usize, l: u32) -> usize {
        match k {
            0 | 1 => 18 * k + l as usize,
            2 => 47 + l as usize,
            _ => 65 + l as usize,
        }
    }

    fn frame_done(&mut self, t: u64, f: u64, bytes: [u8; 11], unk: [u8; 11]) {
        // arming: the first rising-edge frame that starts tINIT10 after the first WCK rising edge
        let start_fs = self.first_rise_fs.unwrap_or(t) + f * 8 * self.ui_fs();
        if !self.armed {
            let t10 = mutation::adjust(Rule::tINIT10, self.init.tinit10_fs as i64);
            let early = (start_fs as i64) < self.first_rise_fs.unwrap_or(0) as i64 + t10;
            if early {
                // a valid PDE frame this early is a violation (WCK tree not up)
                if unk.iter().all(|&u| u == 0) {
                    let (d, st) = rs::decode_frame(&bytes);
                    if st == FrameStatus::Ne && self.row_of(d, 0) == 0b1010 && self.col_of(d, 0) & 7 == 7 {
                        self.violate(Rule::tINIT10, None, None, "CA frames carry commands before tINIT10 of WCK toggling".into());
                    }
                }
                return;
            }
            if !f.is_multiple_of(2) || self.train_ctl[0] & 0xFC != 0 {
                return;
            }
            self.armed = true;
            let at = self.tick0 + f;
            self.frames = at;
            for c in self.ch.iter_mut() {
                c.reset(at);
            }
        }
        if self.train_ctl[0] & 0xFC != 0 {
            return; // CA lanes carry training patterns
        }
        // X on a CA lane inside the frame
        if unk.iter().any(|&u| u != 0) {
            let lanes: Vec<usize> = unk.iter().enumerate().filter(|(_, u)| **u != 0).map(|(i, _)| i).collect();
            self.violate(Rule::X_ca, None, None, format!("CA lanes {lanes:?} unknown in frame {f}"));
            self.send_nop(f);
            return;
        }
        let (d, st) = rs::decode_frame(&bytes);
        self.frames_decoded += 1;
        // ER[0] status: delayed by two frames (tFECAC defined here as 1 nCK)
        let abs0 = self.frame_ui0 + 8 * f;
        let sev = rs::severity_bits(st);
        for b in 0..8u64 {
            self.er_queue.push_back((abs0 + 16 + b, (sev >> b) & 1));
        }
        match st {
            FrameStatus::Ne => {}
            FrameStatus::Ce => self.fec_ce += 1,
            FrameStatus::Ue => {
                self.fec_ue += 1;
                self.violate(Rule::FEC_UE, None, None, format!("CA frame {f} is an uncorrectable codeword"));
                self.send_nop(f);
                return;
            }
        }
        // tCKSRX: the exit frame needs a stable WCK for tCKSRX nCK = 2 frames per nCK since the WCK (re)started (counted in frames)
        let in_sr = self.ch.iter().any(|c| c.in_self_refresh());
        if in_sr {
            let any_exit = (0..4).any(|k| self.row_of(d, k) & 0xF == 0xF && self.ch[k].in_self_refresh());
            if any_exit && f.is_multiple_of(2) {
                let need = mutation::adjust(Rule::tCKSRX, 2 * self.init.tcksrx_ck as i64);
                if (f as i64) < need {
                    self.violate(Rule::tCKSRX, None, None, format!("self-refresh exit {f} frames after the WCK restart, need {need} (tCKSRX)"));
                }
            }
        }
        let tk = self.tick0 + f;
        self.frames = tk;
        for k in 0..4usize {
            let row = self.row_of(d, k);
            let col = self.col_of(d, k);
            let ui = self.frame_ui0 + 8 * f + 7;
            self.ch[k].set_ctx(t, ui);
            self.ch[k].edge(tk, row, col);
            self.collect_channel(k);
        }
    }

    fn row_of(&self, d: u128, k: usize) -> u16 {
        ((d >> (18 * k)) & 0x3FF) as u16
    }
    fn col_of(&self, d: u128, k: usize) -> u8 {
        ((d >> (18 * k + 10)) & 0xFF) as u8
    }

    /// An uncorrectable frame: the four channels see RNOP / CNOP (defined here).
    fn send_nop(&mut self, f: u64) {
        let tk = self.tick0 + f;
        for k in 0..4usize {
            self.ch[k].set_ctx(self.t, self.ui_abs);
            self.ch[k].edge(tk, crate::cmd::R_RNOP, 0b111);
            self.collect_channel(k);
        }
    }

    fn collect_channel(&mut self, k: usize) {
        let vs = self.ch[k].drain_violations();
        for v in vs {
            *self.counts.entry(v.rule.name()).or_insert(0) += 1;
            if self.viol.len() < MAX_STORED_VIOLATIONS {
                self.viol.push(v);
            }
        }
        let aw = self.cfg.aw_l as u64;
        for o in self.ch[k].drain_out() {
            match o {
                Out::Read { pc, start_tick, val, unk, oe } => {
                    let su = self.frame_ui(start_tick) + 16 * (aw + 1);
                    let _ = pc;
                    // bus contention with write windows of the channel (lanes are shared by both PCs)
                    let slack = mutation::adjust(Rule::bus_contention, 0);
                    let ww: Vec<(usize, u64, u64)> = self.wr_windows.iter().copied().filter(|w| w.0 == k).collect();
                    for (_, a, b) in ww {
                        if (su as i64) < b as i64 + slack && (su + 32) as i64 > a as i64 - slack {
                            self.violate(Rule::bus_contention, Some((k as u8, pc)), Some("RD"), format!("read data [{su},{}) overlaps write data [{a},{b})", su + 32));
                        }
                    }
                    self.rd_windows.push((k, su, su + 32));
                    self.reads.push(RdBurst { ch: k, start_ui: su, val, unk, oe });
                }
                Out::Write { pc, start_tick } => {
                    let su = self.frame_ui(start_tick) + 16 * (aw - 1);
                    let slack = mutation::adjust(Rule::bus_contention, 0);
                    let rw: Vec<(usize, u64, u64)> = self.rd_windows.iter().copied().filter(|w| w.0 == k).collect();
                    for (_, a, b) in rw {
                        if (su as i64) < b as i64 + slack && (su + 32) as i64 > a as i64 - slack {
                            self.violate(Rule::bus_contention, Some((k as u8, pc)), Some("WR"), format!("write data [{su},{}) overlaps read data [{a},{b})", su + 32));
                        }
                    }
                    self.wr_windows.push((k, su, su + 32));
                    self.wins.push(WrWin { ch: k, pc, start_ui: su, start_tick, beat_val: 0, beat_unk: 0 });
                }
            }
        }
        if self.ch[k].cattrip {
            self.cattrip_sticky = true;
        }
    }

    /// DQ lane sampling of UI `abs`: write data and the write training status.
    fn dq_ui(&mut self, t: u64, abs: u64) {
        let hw = {
            let ew = 650i64;
            let hw = (self.ui_fs() as i64) * (1000 - ew) / 2 / 1000;
            mutation::adjust(Rule::EW_DQ, hw).max(0) as u64
        };
        let mut chans: Vec<usize> = self.wins.iter().filter(|w| abs >= w.start_ui && abs < w.start_ui + 32).map(|w| w.ch).collect();
        chans.sort();
        chans.dedup();
        for k in chans {
            let mut bits = 0u32;
            let mut unk = 0u32;
            let mut eye = 0u32;
            for l in 0..DQ_LANES {
                let ts = self.sample_ts(t, self.lane_timing[self.dq_index(k, l)]);
                match self.dq[k].at(l, ts) {
                    Some(b) => bits |= (b as u32) << l,
                    None => unk |= 1 << l,
                }
                eye |= self.dq[k].near(ts, hw) & (1 << l);
            }
            if eye != 0 {
                self.violate(Rule::EW_DQ, Some((k as u8, 0)), None, format!("DQ lanes {eye:#07x} change inside the sampling eye of UI {abs}"));
            }
            let mut deliver: Vec<(usize, u8, u64, usize, u128, u128)> = Vec::new();
            for (i, w) in self.wins.iter_mut().enumerate() {
                if w.ch != k || abs < w.start_ui || abs >= w.start_ui + 32 {
                    continue;
                }
                let r = abs - w.start_ui;
                let u = (r % 4) as u32;
                let beat = (r / 4) as usize;
                for l in 0..DQ_LANES {
                    let b = 18 * u + l;
                    w.beat_val |= (((bits >> l) & 1) as u128) << b;
                    w.beat_unk |= (((unk >> l) & 1) as u128) << b;
                }
                if u == 3 {
                    deliver.push((i, w.pc, w.start_tick, beat, w.beat_val, w.beat_unk));
                    w.beat_val = 0;
                    w.beat_unk = 0;
                }
            }
            for (_i, pc, st, beat, v, u) in deliver {
                // X on a lane that carries data of this PC inside the burst (SEV lanes are ignored on writes, Table 20 note 4)
                let own = |b: u32| -> bool {
                    let owner = if b < 4 { (b >> 1) as u8 } else if b < 8 { ((b - 4) >> 1) as u8 } else { ((b - 8) / 32) as u8 };
                    owner == pc && b >= 4
                };
                let ecc_on = self.ch[k].mr.md();
                let bad = (0..72u32).any(|b| (u >> b) & 1 == 1 && own(b) && (b >= 8 || ecc_on));
                if bad {
                    self.violate(Rule::X_data, Some((k as u8, pc)), Some("WR"), format!("write beat {beat} has unknown lanes"));
                }
                self.ch[k].set_ctx(t, abs);
                self.ch[k].write_beat(pc, st, beat, v, u);
                if beat == 7 {
                    self.wins.retain(|w| !(w.ch == k && w.pc == pc && w.start_tick == st));
                }
            }
        }
        // write group / lane training status: every lane receives the training byte
        if self.train_ctl[0] & 0xE0 != 0 {
            self.train_status(t);
        }
        // keep the windows list short
        self.rd_windows.retain(|w| w.2 + 64 > abs);
        self.wr_windows.retain(|w| w.2 + 64 > abs);
    }

    /// Write group / lane training status (§6.1.3-6.1.4): per lane group, 1 when every lane of the group has received the training
    /// pattern correctly for the last two bytes (fixed pattern) or satisfied the LFSR recurrence for 2 x degree bits (LFSR patterns,
    /// self-synchronising check, defined here).
    fn train_status(&mut self, t: u64) {
        let pat = self.train_ctl[1];
        let sel = (self.train_ctl[0] & 3) as usize;
        let k = (self.ui_abs % 8) as u32;
        let deg = [0u32, 7, 15, 31][sel];
        let taps: &[u32] = match sel {
            1 => &[6, 5, 4, 0],
            2 => &[14, 13, 11, 0],
            _ => &[30, 29, 28, 0],
        };
        let upd = |s: &mut LaneTrain, b: Option<bool>| -> bool {
            let Some(bit) = b else {
                s.ok_run = 0;
                return false;
            };
            s.shreg = (s.shreg << 1) | bit as u32;
            if sel == 0 {
                if k == 7 {
                    let byte = ((s.shreg & 0xFF) as u8).reverse_bits();
                    s.ok_run = if byte == pat { s.ok_run + 1 } else { 0 };
                }
                s.ok_run >= 2
            } else {
                // s[n] = s[n-deg] ^ ... : the newest bit equals the XOR of the taps of the older bits
                let reg = s.shreg;
                let mut x = 0u32;
                for &tp in taps {
                    if tp == 0 {
                        x ^= (reg >> deg) & 1;
                    } else {
                        x ^= (reg >> (deg - tp)) & 1;
                    }
                }
                s.ok_run = if x == reg & 1 && reg & ((1u32 << deg.min(31)) - 1) != 0 { s.ok_run + 1 } else { 0 };
                s.ok_run >= 2 * deg
            }
        };
        let mut ca_ok = true;
        for l in 0..CA_LANES {
            let ts = self.sample_ts(t, self.lane_timing[self.ca_index(l)]);
            let b = self.ca.at(l, ts);
            ca_ok &= upd(&mut self.train_ca, b);
        }
        let mut grp = [true; 4];
        #[allow(clippy::needless_range_loop)]
        for g in 0..4usize {
            for l in 0..DQ_LANES {
                let ts = self.sample_ts(t, self.lane_timing[self.dq_index(g, l)]);
                let b = self.dq[g].at(l, ts);
                grp[g] &= upd(&mut self.train_dq[g * 18 + l as usize], b);
            }
        }
        // status: CH0 = ER[0], CH1 = ER[1], CA = ER[2], CH2 = RCK_t, CH3 = RCK_c (§6.1.2 list)
        self.er_train = (grp[0] as u8) | ((grp[1] as u8) << 1) | ((ca_ok as u8) << 2) | ((grp[2] as u8) << 3) | ((grp[3] as u8) << 4);
    }

    fn outputs_for_ui(&mut self, abs: u64) {
        // ER[0]
        self.er0 = false;
        while let Some(&(u, b)) = self.er_queue.front() {
            if u < abs {
                self.er_queue.pop_front();
            } else {
                if u == abs {
                    self.er0 = b == 1;
                    self.er_queue.pop_front();
                }
                break;
            }
        }
        // DQ read lanes
        let mut val = [0u32; 4];
        let mut unk = [0u32; 4];
        let mut oe = [0u32; 4];
        for r in self.reads.iter() {
            if abs < r.start_ui || abs >= r.start_ui + 32 {
                continue;
            }
            let rel = abs - r.start_ui;
            let (j, u) = ((rel / 4) as usize, (rel % 4) as u32);
            for l in 0..DQ_LANES {
                let b = 18 * u + l;
                if (r.oe[j] >> b) & 1 == 1 {
                    val[r.ch] |= (((r.val[j] >> b) & 1) as u32) << l;
                    unk[r.ch] |= (((r.unk[j] >> b) & 1) as u32) << l;
                    oe[r.ch] |= 1 << l;
                }
            }
        }
        // read training pattern on all read lanes
        if self.train_ctl[0] & 0x1C != 0 {
            let pat = self.train_ctl[1];
            let bit = ((pat >> (abs % 8)) & 1) as u32;
            for k in 0..4 {
                val[k] = if bit == 1 { DQ_MASK } else { 0 };
                unk[k] = 0;
                oe[k] = DQ_MASK;
            }
        }
        self.reads.retain(|r| r.start_ui + 32 > abs);
        self.dq_out = val;
        self.dq_out_unk = unk;
        self.dq_out_oe = oe;
        self.rck_t = self.wck.lvl.unwrap_or(false);
    }
}

impl Wrapped for Core {
    fn channels(&self) -> [u8; 4] {
        self.cfg.channels()
    }
    fn capture(&mut self, i: u8, k: usize) -> Vec<bool> {
        let o = &self.opts;
        match i {
            instr::BYPASS => vec![false],
            instr::DEVICE_ID => {
                let mut v: u128 = 0;
                let mut set = |lo: u32, w: u32, val: u128| v |= (val & ((1u128 << w) - 1)) << lo;
                // fields of Table 114 (bits 181..0)
                let _ = &mut set;
                let mut id = [0u64; 3];
                let put = |id: &mut [u64; 3], lo: u32, w: u32, val: u64| {
                    for b in 0..w {
                        if (val >> b) & 1 == 1 {
                            let p = lo + b;
                            id[(p / 64) as usize] |= 1u64 << (p % 64);
                        }
                    }
                };
                put(&mut id, 181, 1, 1);
                put(&mut id, 180, 1, o.ecs_flag as u64);
                put(&mut id, 179, 1, o.extended_mr as u64);
                put(&mut id, 172, 1, o.per_pc_vrefd as u64);
                put(&mut id, 137, 1, o.raadec as u64);
                put(&mut id, 135, 2, o.raammt_code as u64);
                put(&mut id, 132, 3, o.raaimt_code as u64);
                put(&mut id, 131, 2, ((o.brc_max - 2) as u64).min(2));
                put(&mut id, 129, 1, o.arfm as u64);
                put(&mut id, 128, 1, o.rfm as u64);
                put(&mut id, 127, 8, 6);
                put(&mut id, 119, 8, 40);
                put(&mut id, 111, 64, o.serial_no);
                put(&mut id, 47, 4, 0xF);
                put(&mut id, 40, 4, self.cfg.density_code() as u64);
                put(&mut id, 8, 32, 0xFFFF_FFFF);
                (0..182).map(|b| (id[b / 64] >> (b % 64)) & 1 == 1).collect()
            }
            instr::TEMPERATURE => {
                let code = (self.temp_c + 40).clamp(0, 254) as u128;
                u128_to_bits((code << 1) | 1, 9)
            }
            instr::CHANNEL_TEMPERATURE => {
                let code = (self.temp_c + 40).clamp(0, 254) as u128;
                u128_to_bits(((code << 1) | 1) & 0x1FF, 36)
            }
            instr::MODE_REGISTER_DUMP_SET => {
                if let Some(m) = self.ch[k].last_mrs_fs() {
                    let need = mutation::adjust(Rule::tMRSS, self.ch[k].lim.tmod as i64) as i128 * self.cfg.tick_fs() as i128;
                    if ((self.t - m) as i128) < need {
                        self.violate(Rule::tMRSS, None, None, format!("MODE_REGISTER_DUMP_SET capture {} fs after MRS, need {need} fs (tMOD)", self.t - m));
                    }
                }
                let mut v: u128 = 0;
                for (n, r) in self.ch[k].mr.r.iter().enumerate() {
                    v |= (*r as u128) << (8 * n);
                }
                (0..160).map(|b| (v >> b) & 1 == 1).collect::<Vec<_>>()
            }
            instr::TRAINING_CONTROL => u128_to_bits(self.train_ctl[0] as u128 | ((self.train_ctl[1] as u128) << 8), 16),
            instr::LANE_TIMING | instr::LANE_OFFSET => {
                let regs = if i == instr::LANE_TIMING { &self.lane_timing } else { &self.lane_offset };
                // bit order of Table 127/128: DQ[0] 0..143, DQ[1] 144..287, CA 288..375, DQ[2] 376..519, DQ[3] 520..663
                let mut bits = vec![false; 664];
                for (n, r) in regs.iter().enumerate() {
                    for b in 0..8 {
                        bits[8 * n + b] = (r >> b) & 1 == 1;
                    }
                }
                bits
            }
            instr::ECS_ERROR_LOG => {
                let mut bits = vec![false; 216];
                // per PC (2) and SID (4): {valid, type[1:0], bank[5:0], row[13:0], col[4:0]} = 28 bits, 8 entries = 224 > 216: sid 3 omitted
                for pc in 0..2u8 {
                    for sid in 0..3u8 {
                        let base = (pc as usize * 3 + sid as usize) * 28;
                        if let Some(e) = self.ch[k].ecs_log(pc, sid) {
                            let v: u64 = 1 | ((e.etype as u64) << 1) | ((e.bank as u64 & 0x3F) << 3) | ((e.row as u64 & 0x3FFF) << 9) | ((e.col as u64 & 0x1F) << 23);
                            for b in 0..28 {
                                if base + b < 216 {
                                    bits[base + b] = (v >> b) & 1 == 1;
                                }
                            }
                        }
                    }
                }
                if self.ch[k].mr.ecslog() {
                    // reset on read-out is applied by the next MRS ECSRES in this model; the log is returned as is
                }
                bits
            }
            _ => vec![false; ieee1500::wdr_len(i).unwrap_or(1)],
        }
    }

    fn update(&mut self, i: u8, k: usize, bits: &[bool]) {
        match i {
            instr::HBM_RESET => {
                let on = bits.first().copied().unwrap_or(false);
                if on && !self.hbm_reset {
                    self.functional_reset();
                }
                self.hbm_reset = on;
                if !on {
                    self.reset_rise_fs = Some(self.t);
                    self.first_rise_fs = None;
                    self.ui = None;
                    self.armed = false;
                }
            }
            instr::MODE_REGISTER_DUMP_SET => {
                let v = bits_to_u128(bits);
                for n in 0..20usize {
                    if 8 * n < bits.len() {
                        self.ch[k].mr.r[n] = ((v >> (8 * n)) & 0xFF) as u8;
                        self.ch[k].mr.written |= 1 << n;
                    }
                }
            }
            instr::TRAINING_CONTROL => {
                let v = bits_to_u128(bits);
                self.train_ctl = [(v & 0xFF) as u8, ((v >> 8) & 0xFF) as u8];
                if self.train_ctl[0] & 0xFC == 0 {
                    self.train_ca = LaneTrain::default();
                    self.train_dq.iter_mut().for_each(|s| *s = LaneTrain::default());
                    self.er_train = 0;
                }
            }
            instr::LANE_TIMING | instr::LANE_OFFSET => {
                let regs = if i == instr::LANE_TIMING { &mut self.lane_timing } else { &mut self.lane_offset };
                #[allow(clippy::needless_range_loop)]
                for n in 0..83usize {
                    let mut b = 0u8;
                    for x in 0..8 {
                        if bits.get(8 * n + x).copied().unwrap_or(false) {
                            b |= 1 << x;
                        }
                    }
                    regs[n] = b;
                }
            }
            _ => {}
        }
    }

    fn report(&mut self, rule: Rule, detail: String) {
        self.violate(rule, None, None, detail);
    }
    fn ck_started(&self) -> bool {
        self.armed
    }
}

impl Quad {
    pub fn new(cfg: &Config, opts: &Options) -> Quad {
        Quad { core: Core::new(cfg, opts), port: Port::new() }
    }

    /// Time resolution of the API: femtoseconds (SD2).
    pub fn out_delay_fs(&self) -> u64 {
        self.core.ui_fs()
    }

    /// Evaluate the device at `t_fs` with the resolved input pins (called on every input change).
    pub fn eval(&mut self, t_fs: u64, p: &PinsIn) -> PinsOut {
        self.core.eval_pins(t_fs, p);
        let l = |b: Bits| b.level();
        self.core.t = t_fs;
        let Quad { core, port } = self;
        port.eval(t_fs, l(p.wrck), l(p.wrst_n), l(p.wsi), l(p.select_wir), l(p.capture_wr), l(p.shift_wr), l(p.update_wr), core);
        if p.wrst_n.level() == Some(false) && !core.reset_n {
            port.reenable();
        }
        let mut wso = 0u8;
        let sel = port.selected(&core.cfg.channels());
        #[allow(clippy::needless_range_loop)]
        for k in 0..4 {
            if sel[k] && port.wso {
                wso |= 1 << k;
            }
        }
        let c = &self.core;
        let trip = c.cattrip_sticky || c.temp_c > c.opts.trip_c || c.ch.iter().any(|x| x.mr.cattrip_force());
        let mut er = (c.er0 as u8) & 1;
        let (mut rck_t, mut rck_c) = (c.rck_t, !c.rck_t);
        if c.train_ctl[0] & 0xE0 != 0 {
            er = c.er_train & 7;
            rck_t = c.er_train & 8 != 0;
            rck_c = c.er_train & 16 != 0;
        }
        PinsOut { dq: c.dq_out, dq_unk: c.dq_out_unk, dq_oe: c.dq_out_oe, rck_t, rck_c, rck_oe: true, er, cattrip: trip, wso }
    }

    pub fn drain_violations(&mut self) -> Vec<Violation> {
        std::mem::take(&mut self.core.viol)
    }
    pub fn violations(&self) -> &[Violation] {
        &self.core.viol
    }
    pub fn channel(&self, k: usize) -> &Channel {
        &self.core.ch[k]
    }
    pub fn channel_mut(&mut self, k: usize) -> &mut Channel {
        &mut self.core.ch[k]
    }
    pub fn set_temperature(&mut self, c: i32) {
        self.core.temp_c = c;
        for ch in self.core.ch.iter_mut() {
            ch.temp_c = c;
        }
    }
    /// Inform the device that the WCK frequency was changed in self refresh (new configured period).
    pub fn retune(&mut self, cfg: &Config) {
        self.core.cfg = *cfg;
        for c in self.core.ch.iter_mut() {
            c.retune(cfg);
        }
    }
    pub fn cfg(&self) -> &Config {
        &self.core.cfg
    }
    pub fn opts(&self) -> &Options {
        &self.core.opts
    }
    pub fn rule_counts(&self) -> &std::collections::BTreeMap<&'static str, u64> {
        &self.core.counts
    }
    pub fn fec_counts(&self) -> (u64, u64) {
        (self.core.fec_ce, self.core.fec_ue)
    }
    pub fn evals(&self) -> u64 {
        self.core.stats_evals
    }
}
