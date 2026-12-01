// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Training modes of JESD209-6 §4.2: CS training (CST, §4.2.1), command bus training (CBT, §4.2.3, PRBS16) and WCK2CK leveling (§4.2.4), at the pins.
//!
//! Entry is the MRW to MR16 (OP[6] = CST, OP[5:4] = FSP, OP[2] = WCK2CK leveling); inside CBT / CST the DQ pins DQ[11] (FSP switch + CK sync off), DQ[10] (VREF strobe,
//! output-mode switch) and DQ[9] (LFSR / compare reset) are sampled by WCK_t rising edges. The set-up / hold margins of the DQ pins against the WCK edges are the
//! picosecond-exact rules of Tables 23 and 29; every limit goes through `Device::lit` so the mutation harness can offset it.
//!
//! Reading choices that are **defined here** (the specification does not fix them): a WCK_t rising edge is the sampling edge; the margin of a DQ change to the next
//! sampling edge is the set-up (`tWCK2DQ11H` / `tDStrain`), the margin of the previous sampling edge to a DQ change is the hold (`tDQ11HWCK` / `tDHtrain`); DQ[6:0] is
//! compared against the edge that samples the DQ[10] rising edge; the FSP-OP register set is not switched (frequency, termination and VREF levels are not simulated).

use crate::device::Device;
use crate::pins::{Bits, ScIn};
use crate::rules::Rule;

/// PRBS16 seed (§4.2.3.8) and Galois mask of x^16 + x^14 + x^9 + x^4 + 1 (Figure 23: the register shifts right, the 16 bits are the CA word of one command slot).
pub const PRBS_SEED: u16 = 0x4411;
const PRBS_MASK: u16 = 0xA108;

/// One PRBS16 step (the first word of a pattern after the seed is `prbs_step(0x4411) = 0x8300`, Table 28).
pub fn prbs_step(s: u16) -> u16 {
    (s >> 1) ^ if s & 1 == 1 { PRBS_MASK } else { 0 }
}

/// The CA word of a command slot: bits [3:0] = CA[3:0] at R1, [7:4] at F1, [11:8] at R2, [15:12] at F2 (Figure 23, Table 28).
pub fn ca_word(r1: u8, f1: u8, r2: u8, f2: u8) -> u16 {
    (r1 & 15) as u16 | ((f1 & 15) as u16) << 4 | ((r2 & 15) as u16) << 8 | ((f2 & 15) as u16) << 12
}

/// The DQ[7:0] error flags of a compare (Table 27): CA[i] at the rising edges (R1, R2) -> DQ[i], at the falling edges (F1, F2) -> DQ[4 + i].
pub fn dq_flags(diff: u16) -> u8 {
    (((diff | (diff >> 8)) & 0xf) | (((diff >> 4) | (diff >> 12)) & 0xf) << 4) as u8
}

/// Training state of one pin set.
#[derive(Clone, Default)]
pub struct Tr {
    /// 0 = off, 1 = CBT, 2 = CST (MR16 enabled the mode).
    pub mode: u8,
    pub arm_t: u64,
    first_wck_seen: bool,
    /// DQ[11] was sampled high (the mode's FSP is active).
    pub active: bool,
    dq_prev: Bits,
    dq_chg: [u64; 12],
    last_rise_t: Option<u64>,
    pend: [Option<u64>; 12],
    s11: bool,
    s10: bool,
    s9: bool,
    dq11_rise_t: u64,
    dq11_seen: bool,
    dq10_fall_t: Option<u64>,
    dq10_rise_t: u64,
    dq9_rise_t: Option<u64>,
    fsp_t: Option<u64>,
    fsp_chk: bool,
    vref_t: Option<u64>,
    vref_valid_t: u64,
    vref_chk: bool,
    vref_code: Option<u8>,
    hold_until: u64,
    pub lfsr: u16,
    pub err: u8,
    rst_chk: bool,
    pat_since_dq10: bool,
    last_pat_end: u64,
    pub out_en: bool,
    out_from: u64,
    // CST window
    cst_n: u32,
    cst_hi_ok: bool,
    cst_lo_ok: bool,
    cst_open: bool,
    cst_armed: bool,
    pub cst_flags: u8,
    // WCK validity (leveling entry) and leveling
    pub wck_valid_since: Option<u64>,
    pub lvl: bool,
    pub lvl_exit_t: Option<u64>,
    pub lvl_wff: Option<(u64, u64)>,
    pub lvl_fb: Option<bool>,
    pub lvl_wff_c: i64,
}

impl Tr {
    pub fn new() -> Tr {
        Tr { cst_flags: 0xc0, lfsr: PRBS_SEED, dq_prev: Bits::x(12), cst_hi_ok: true, cst_lo_ok: true, lvl_wff_c: i64::MIN / 2, ..Tr::default() }
    }
}

impl Device {
    fn nwck_ps(&self) -> i64 {
        (self.cfg.tck_ps / 2) as i64
    }
    /// `max(ns, n nWCK)` in ps (WCK runs at two clocks per CK period quarter: nWCK = tCK / 2, defined here).
    fn m_ns_nwck(&self, key: &str, ns: i64, n: i64) -> u64 {
        self.lit(key, (ns * 1000).max(n * self.nwck_ps()), 1).max(0) as u64
    }
    fn dq_en(&self, p: usize) -> bool {
        self.tr[p].mode != 0
    }

    /// MRW to MR16 completed: `op` is the new value, `old` the previous one (the MRW-2 R2 time is `fe.r2_t`).
    pub(crate) fn train_mr16(&mut self, p: usize, op: u8, old: u8) {
        let t = self.fe[p].r2_t;
        let tck = self.cfg.tck_ps as i64;
        let en = (op >> 4) & 3;
        let mode = if en == 0 { 0 } else if op & 0x40 != 0 { 2 } else { 1 };
        if self.tr[p].mode != 0 && mode == 0 && self.tr[p].active {
            self.flag(Rule::train_seq, "exit MRW while DQ[11] is still high (the mode is left by DQ[11] low, then a CK sync NOP, then the MRW)".into());
        }
        if mode != 0 && self.tr[p].mode == 0 {
            let tr = &mut self.tr[p];
            tr.arm_t = t;
            tr.first_wck_seen = false;
            tr.active = false;
            tr.s11 = false;
            tr.s10 = false;
            tr.s9 = false;
            tr.vref_code = None;
            tr.vref_t = None;
            tr.vref_valid_t = 0;
            tr.dq11_seen = false;
            tr.lfsr = PRBS_SEED;
            tr.err = 0;
            tr.cst_flags = 0xc0;
            tr.out_en = false;
            tr.dq9_rise_t = None;
            tr.dq10_fall_t = None;
            tr.cst_armed = false;
            tr.cst_open = false;
            tr.cst_n = 0;
            tr.fsp_chk = false;
            tr.vref_chk = false;
            tr.rst_chk = false;
            tr.hold_until = 0;
            tr.pat_since_dq10 = false;
        }
        if mode == 0 {
            let tr = &mut self.tr[p];
            tr.active = false;
            tr.out_en = false;
        }
        self.tr[p].mode = mode;
        // WCK2CK leveling (MR16 OP[2])
        let (lv_new, lv_old) = (op & 4 != 0, old & 4 != 0);
        if lv_new && !lv_old {
            let need = self.lit("tWLVWCKON", 2 * tck, 1).max(0) as u64;
            let valid = self.tr[p].wck_valid_since;
            match valid {
                Some(v) if t.saturating_sub(v) >= need => {}
                Some(v) => self.flag(Rule::tWLVWCKON, format!("WCK driven {} ps before the WCK2CK leveling entry MRW, tWLVWCKON = {need} ps", t.saturating_sub(v))),
                None => self.flag(Rule::tWLVWCKON, "WCK not driven at the WCK2CK leveling entry MRW".into()),
            }
            let tr = &mut self.tr[p];
            tr.lvl = true;
            tr.lvl_fb = None;
            tr.lvl_wff = None;
            tr.lvl_exit_t = None;
        }
        if !lv_new && lv_old {
            let tr = &mut self.tr[p];
            tr.lvl = false;
            tr.lvl_fb = None;
            tr.lvl_wff = None;
            tr.lvl_exit_t = Some(t);
        }
    }

    /// DQ pins (called with every evaluation): change tracking, hold margins, pulse widths.
    pub(crate) fn train_dq(&mut self, p: usize, sc: &ScIn) {
        let t = self.now;
        let dq = sc.dq;
        let out = self.tr[p].out_en && t >= self.tr[p].out_from;
        let prev = self.tr[p].dq_prev;
        let mut changed = [false; 12];
        for (b, c) in changed.iter_mut().enumerate() {
            if out && b < 8 {
                continue;
            }
            if dq.get(b as u32) != prev.get(b as u32) {
                *c = true;
                self.tr[p].dq_chg[b] = t;
            }
        }
        self.tr[p].dq_prev = if out { Bits { val: (dq.val & !0xff) | (prev.val & 0xff), unk: (dq.unk & !0xff) | (prev.unk & 0xff) } } else { dq };
        if !self.dq_en(p) {
            return;
        }
        let rise = self.tr[p].last_rise_t;
        for (b, c) in changed.iter().enumerate() {
            if !*c {
                continue;
            }
            let lvl = dq.get(b as u32);
            if matches!(b, 9..=11) {
                let (rule, key, ns, nw) = if b == 11 { (Rule::tDQ11HWCK, "tDQ11HWCK", 5, 12) } else { (Rule::tDHtrain, "tDHtrain", 5, 12) };
                let lim = self.m_ns_nwck(key, ns, nw);
                if let Some(w) = rise {
                    if t - w < lim {
                        self.flag(rule, format!("DQ[{b}] changed {} ps after the last WCK sampling edge, limit {lim} ps", t - w));
                    }
                }
                self.tr[p].pend[b] = Some(t);
            }
            if b == 9 && lvl == Some(false) {
                if let Some(r) = self.tr[p].dq9_rise_t {
                    let lim = self.m_ns_nwck("tDQ9PW", 10, 12);
                    if t - r < lim {
                        self.flag(Rule::tDQ9PW, format!("DQ[9] pulse {} ps wide, tDQ9PW = {lim} ps", t - r));
                    }
                }
            }
            if b == 10 && lvl == Some(false) && self.tr[p].s10 && self.tr[p].mode == 1 && self.tr[p].pat_since_dq10 {
                let tck = self.cfg.tck_ps as i64;
                let lim = self.lit("tCA2DQ10L", (18_000 + 2 * tck).max(4 * tck), 1).max(0) as u64;
                let el = t.saturating_sub(self.tr[p].last_pat_end);
                if el < lim {
                    self.flag(Rule::tCA2DQ10L, format!("DQ[10] low {el} ps after the last PRBS CA beat, tCA2DQ10L = {lim} ps"));
                }
            }
            if b == 10 && lvl == Some(true) {
                if let Some(f) = self.tr[p].dq10_fall_t.take() {
                    let lim = self.m_ns_nwck("tCBTRTW", 20, 24);
                    if t - f < lim {
                        self.flag(Rule::tCBTRTW, format!("DQ[10] rose {} ps after it fell (DQ read-out mode disable), tCBTRTW = {lim} ps", t - f));
                    }
                }
                if self.tr[p].dq11_seen {
                    let lim = self.lit("tDQ112DQ", 250_000, 1).max(0) as u64;
                    let r11 = self.tr[p].dq11_rise_t;
                    if t - r11 < lim {
                        self.flag(Rule::tDQ112DQ, format!("DQ[10] rose {} ps after DQ[11], tDQ112DQ = {lim} ps", t - r11));
                    }
                }
            }
            if b == 9 && lvl == Some(true) {
                self.tr[p].dq9_rise_t = Some(t);
            }
            if b == 10 && lvl == Some(false) {
                self.tr[p].dq10_fall_t = Some(t);
            }
            if b == 11 && lvl == Some(true) {
                self.tr[p].dq11_rise_t = t;
                self.tr[p].dq11_seen = true;
            }
            if b < 7 && self.tr[p].hold_until > t {
                let hold = self.m_ns_nwck("tDHtrain", 5, 12);
                let el = hold.saturating_sub(self.tr[p].hold_until - t);
                self.flag(Rule::tDHtrain, format!("DQ[{b}] changed {el} ps after the DQ[10] strobe edge, tDHtrain = {hold} ps"));
            }
        }
    }

    /// WCK_t rising edge (sampling edge) at `now`.
    pub(crate) fn train_wck_rise(&mut self, p: usize, sc: &ScIn) {
        let t = self.now;
        if self.tr[p].mode == 0 {
            return;
        }
        if !self.tr[p].first_wck_seen {
            self.tr[p].first_wck_seen = true;
            let need = self.lit("tCBTWCKPRE", 20_000.max(2 * self.cfg.tck_ps as i64), 1).max(0) as u64;
            let el = t.saturating_sub(self.tr[p].arm_t);
            if el < need {
                self.flag(Rule::tCBTWCKPRE, format!("first WCK toggle {el} ps after the entry MRW, tCBTWCKPRE_static = {need} ps"));
            }
        }
        self.tr[p].last_rise_t = Some(t);
        // set-up margins of the changes since the last edge
        for b in 9..12 {
            if let Some(c) = self.tr[p].pend[b].take() {
                let (rule, key) = if b == 11 { (Rule::tWCK2DQ11H, "tWCK2DQ11H") } else { (Rule::tDStrain, "tDStrain") };
                let lim = self.m_ns_nwck(key, 5, 12);
                if t - c < lim {
                    self.flag(rule, format!("DQ[{b}] changed {} ps before the WCK sampling edge, limit {lim} ps", t - c));
                }
            }
        }
        let dq = sc.dq;
        let l = |b: u32| dq.get(b) == Some(true);
        let tck = self.cfg.tck_ps as u64;
        self.t_trace(format!("sc{p}: train WCK edge dq={:#05x} unk={:#05x} s11={} s10={} s9={} active={}", dq.val, dq.unk, self.tr[p].s11, self.tr[p].s10, self.tr[p].s9, self.tr[p].active));
        // DQ[11]: entry / exit of the mode's FSP and CK sync off
        if l(11) && !self.tr[p].s11 {
            self.tr[p].s11 = true;
            self.tr[p].active = true;
            self.tr[p].fsp_t = Some(t);
            self.tr[p].fsp_chk = true;
            self.fe[p].synced = false;
            self.lg[p].cksoff_c = self.cy(t);
            self.tr[p].lfsr = PRBS_SEED;
            self.tr[p].err = 0;
        } else if !l(11) && self.tr[p].s11 && dq.get(11).is_some() {
            self.tr[p].s11 = false;
            self.tr[p].active = false;
            self.tr[p].out_en = false;
            self.tr[p].fsp_t = Some(t);
            self.tr[p].fsp_chk = true;
            self.fe[p].synced = false;
            self.lg[p].cksoff_c = self.cy(t);
        }
        if !self.tr[p].active {
            self.tr[p].s10 = l(10);
            self.tr[p].s9 = l(9);
            return;
        }
        // DQ[10]: VREF strobe / output mode
        if l(10) && !self.tr[p].s10 {
            self.tr[p].s10 = true;
            self.tr[p].dq10_rise_t = self.tr[p].dq_chg[10];
            let setup = self.m_ns_nwck("tDStrain", 5, 12);
            let hold = self.m_ns_nwck("tDHtrain", 5, 12);
            let mut code = 0u8;
            for b in 0..7u32 {
                let c = self.tr[p].dq_chg[b as usize];
                if t - c < setup {
                    self.flag(Rule::tDStrain, format!("DQ[{b}] changed {} ps before the DQ[10] strobe edge, tDStrain = {setup} ps", t - c));
                }
                if dq.get(b) == Some(true) {
                    code |= 1 << b;
                }
            }
            self.tr[p].hold_until = t + hold;
            let old = match self.tr[p].vref_code {
                Some(c) => c,
                None => {
                    let sp = self.lg[p].mr.fsp_op();
                    self.lg[p].mr.raw(if self.tr[p].mode == 1 { 12 } else { 15 }, sp) & 0x7f
                }
            };
            let long = (old as i32 - code as i32).abs() >= 2;
            self.tr[p].vref_code = Some(code);
            self.tr[p].vref_t = Some(t);
            let (key, ns) = if self.tr[p].mode == 1 { ("tVREFCA_trn", if long { 250_000 } else { 200_000 }) } else { ("tVREFCS_trn", if long { 250_000 } else { 200_000 }) };
            self.tr[p].vref_valid_t = t + self.lit(key, ns + tck as i64 / 2, 1).max(0) as u64;
            self.tr[p].vref_chk = true;
            self.tr[p].out_en = true;
            self.tr[p].out_from = t + hold;
            self.tr[p].pat_since_dq10 = false;
        } else if !l(10) && self.tr[p].s10 && dq.get(10).is_some() {
            self.tr[p].s10 = false;
            self.tr[p].hold_until = 0;
            self.tr[p].out_en = false;
        }
        // DQ[9]: reset of the LFSR / compare logic (CBT) or the CS counter and compare results (CST)
        if l(9) && !self.tr[p].s9 {
            self.tr[p].s9 = true;
            self.tr[p].lfsr = PRBS_SEED;
            self.tr[p].err = 0;
            self.tr[p].cst_flags = 0xc0;
            self.tr[p].cst_open = false;
            self.tr[p].cst_armed = true;
            self.tr[p].cst_n = 0;
            self.tr[p].rst_chk = true;
        } else if !l(9) && self.tr[p].s9 && dq.get(9).is_some() {
            self.tr[p].s9 = false;
        }
    }

    /// The first CS after a DQ[11] transition / DQ[9] reset / VREF update (pattern start): the "first pattern" rules.
    fn train_pattern_start(&mut self, p: usize, t: u64, what: &str) {
        let mode = self.tr[p].mode;
        if self.tr[p].fsp_chk {
            self.tr[p].fsp_chk = false;
            if let Some(f) = self.tr[p].fsp_t {
                let lim = self.lit("tDQ11FSP", 20_000, 1).max(0) as u64;
                if t - f < lim {
                    self.flag(Rule::tDQ11FSP, format!("{what} {} ps after the DQ[11] transition, tDQ11FSP = {lim} ps", t - f));
                }
            }
        }
        if self.tr[p].vref_t.is_none() {
            self.flag(Rule::train_seq, format!("{what} before any VREF setting (at least one VREF({}) setting is required first)", if mode == 1 { "CA" } else { "CS" }));
        } else if self.tr[p].vref_chk {
            self.tr[p].vref_chk = false;
            if t < self.tr[p].vref_valid_t {
                let rule = if mode == 1 { Rule::tVREFCA_trn } else { Rule::tVREFCS_trn };
                self.flag(rule, format!("{what} {} ps after the VREF update, the new level settles for {} ps", t - self.tr[p].vref_t.unwrap(), self.tr[p].vref_valid_t - self.tr[p].vref_t.unwrap()));
            }
        }
        if self.tr[p].rst_chk {
            self.tr[p].rst_chk = false;
            if let Some(r) = self.tr[p].dq9_rise_t {
                let lim = self.m_ns_nwck("tRST2CBT", 20, 24);
                if t - r < lim {
                    self.flag(Rule::tRST2CBT, format!("{what} {} ps after the DQ[9] reset, tRST2CBT = {lim} ps", t - r));
                }
            }
        }
    }

    /// A command slot with CS high while CBT is active and the clock is in sync: a PRBS compare (returns true: the slot is not a command).
    pub(crate) fn train_cbt_frame(&mut self, p: usize, r1: Bits, f1: Bits, r2: Bits, f2: Bits, r1_t: u64) -> bool {
        if !(self.tr[p].mode == 1 && self.tr[p].active && self.fe[p].synced) {
            return false;
        }
        self.train_pattern_start(p, r1_t, "CA pattern");
        let nx = prbs_step(self.tr[p].lfsr);
        self.tr[p].lfsr = nx;
        let known = r1.unk | f1.unk | r2.unk | f2.unk;
        let word = ca_word(r1.val as u8, f1.val as u8, r2.val as u8, f2.val as u8);
        let mut flags = dq_flags(word ^ nx);
        if known != 0 {
            flags |= 0xff;
        }
        self.tr[p].err |= flags;
        self.tr[p].last_pat_end = self.now;
        self.tr[p].pat_since_dq10 = true;
        self.t_trace(format!("sc{p}: CBT pattern word {word:#06x} expected {nx:#06x} flags {:#04x}", self.tr[p].err));
        true
    }

    /// CK sync NOP while CBT is active: LFSR and compare reset (the flags are held "until the next sync NOP and LFSR reset").
    pub(crate) fn train_sync_nop(&mut self, p: usize, t: u64) {
        if self.tr[p].mode == 0 {
            return;
        }
        // tDQ11FSP: the first CS after a DQ[11] transition (the CK sync NOP, or a pattern)
        if self.tr[p].fsp_chk {
            self.tr[p].fsp_chk = false;
            if let Some(f) = self.tr[p].fsp_t {
                let lim = self.lit("tDQ11FSP", 20_000, 1).max(0) as u64;
                if t - f < lim {
                    self.flag(Rule::tDQ11FSP, format!("CK sync NOP {} ps after the DQ[11] transition, tDQ11FSP = {lim} ps", t - f));
                }
            }
        }
        if self.tr[p].mode == 1 && self.tr[p].active {
            self.tr[p].lfsr = PRBS_SEED;
            self.tr[p].err = 0;
        }
    }

    /// CS level at a CK rising edge while CST is active (the pattern is 1010...: even samples high, odd samples low, 32 samples per window).
    pub(crate) fn train_cst_sample(&mut self, p: usize, cs: Option<bool>, t: u64) {
        if !(self.tr[p].mode == 2 && self.tr[p].active && self.tr[p].cst_armed) {
            return;
        }
        if !self.tr[p].cst_open {
            if self.tr[p].cst_n == 0 && cs == Some(true) {
                self.train_pattern_start(p, t, "CS toggle pattern");
                self.tr[p].cst_open = true;
                self.tr[p].cst_hi_ok = true;
                self.tr[p].cst_lo_ok = true;
            } else {
                return;
            }
        }
        let k = self.tr[p].cst_n;
        if k.is_multiple_of(2) {
            self.tr[p].cst_hi_ok &= cs == Some(true);
        } else {
            self.tr[p].cst_lo_ok &= cs == Some(false);
        }
        self.tr[p].cst_n += 1;
        if self.tr[p].cst_n == 32 {
            self.tr[p].cst_open = false;
            self.tr[p].cst_armed = false;
            if self.tr[p].cst_hi_ok {
                self.tr[p].cst_flags &= !0x40;
            }
            if self.tr[p].cst_lo_ok {
                self.tr[p].cst_flags &= !0x80;
            }
            self.t_trace(format!("sc{p}: CST window done, DQ[7:6] = {:#04x}", self.tr[p].cst_flags));
        }
    }

    /// The training outputs on DQ[7:0] (CBT: per-CA-lane error flags; CST: DQ[7] = CS low pulse fail, DQ[6] = CS high pulse fail, DQ[5:0] low).
    pub(crate) fn train_out(&self, p: usize) -> Option<(u32, u32)> {
        let tr = &self.tr[p];
        if tr.lvl {
            return tr.lvl_fb.map(|f| (if f { 0xfff } else { 0 }, 0xfff));
        }
        if tr.mode == 0 || !tr.active || !tr.out_en || self.now < tr.out_from {
            return None;
        }
        Some((if tr.mode == 1 { tr.err as u32 } else { tr.cst_flags as u32 }, 0xff))
    }

    // ---------------------------------------------------------------------------------------------------- WCK2CK leveling
    /// A WFF in WCK2CK leveling mode: the internal WLV pulse starts at WL and lasts two clocks; the DQ feedback follows the last sampled WCK rising edge.
    pub(crate) fn train_wff(&mut self, p: usize, wl_nck: i64, r2_t: u64, c2: i64) {
        let tck = self.cfg.tck_ps as u64;
        let start = r2_t + wl_nck as u64 * tck;
        let w = self.lit("tWLV_Pulse_Width", 2 * tck as i64, 1).max(0) as u64;
        self.tr[p].lvl_wff = Some((start, start + w));
        self.tr[p].lvl_wff_c = c2;
    }

    /// WCK rising edge in leveling mode: the sample of the WLV pulse.
    pub(crate) fn train_lvl_sample(&mut self, p: usize) {
        let t = self.now;
        if !self.tr[p].lvl {
            return;
        }
        if let Some((a, b)) = self.tr[p].lvl_wff {
            let tck = self.cfg.tck_ps as u64;
            // edges up to tWLV_Write after the WFF belong to its sample
            if t < a + b.saturating_sub(a) + 3 * tck {
                self.tr[p].lvl_fb = Some(t >= a && t < b);
            }
        }
    }

    pub(crate) fn lvl_write_gap(&mut self, p: usize, tm_wl: i64, c2: i64) {
        if !self.tr[p].lvl || self.tr[p].lvl_wff_c < -(1 << 40) {
            return;
        }
        let o = self.cfg.max_ns_nck(20.0, 2);
        let need = tm_wl + 2 + o + 2;
        let since = self.tr[p].lvl_wff_c;
        self.need(Rule::tWLV_Write, since, need, c2, true, "WFF to the next command in WCK2CK leveling");
    }
}

impl Tr {
    /// Time of the last DQ[11] rising edge.
    pub fn dq11_rise_t(&self) -> u64 {
        self.dq11_rise_t
    }
}
