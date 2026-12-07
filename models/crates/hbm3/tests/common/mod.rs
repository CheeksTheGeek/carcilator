// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Pin-level test bench for the HBM3 channel: schedules R/C beats by half-cycle index, CK, WDQS and DQ events at absolute times and
//! feeds every distinct event time to `Channel::eval`.
// Shared by several test crates: each uses a different subset of the helpers.
#![allow(dead_code)]

use hbm3::command::{BankAddr, ColCmd, RowCmd, act_beat2, act_beat3, apar_for, encode_col, encode_row};
use hbm3::{Bits, Channel, Config, PinsIn, PinsOut, Rule, Violation};
use std::collections::BTreeMap;

mod chk;
pub mod lbh;
#[allow(unused_imports)]
pub use chk::*;

type Mutator = Box<dyn Fn(&mut PinsIn)>;

pub struct Bench {
    pub ch: Channel,
    pub p: PinsIn,
    pub tck: u64,
    pub half: u64,
    pub ui: u64,
    /// Edge time of every half cycle generated so far (index = hc; hc 0 = the anchor).
    pub edges: Vec<u64>,
    gap_next: u64,
    rows: BTreeMap<u64, u16>,
    cols: BTreeMap<u64, u16>,
    pub ev: BTreeMap<u64, Vec<Mutator>>,
    pub outs: Vec<(u64, PinsOut)>,
    pub viol: Vec<Violation>,
    pub now: u64,
    gen_hc: u64,
    /// Next free rising-edge hc for the high level helpers.
    pub cur: u64,
    pub mr: MrSetup,
    /// Setup lead of the command/address pins before each CK edge.
    pub q: u64,
    /// CK high and low widths (None = half period).
    pub hi: Option<u64>,
    pub lo: Option<u64>,
    pub bad_apar: std::collections::BTreeSet<u64>,
    /// Half cycles at which ARFU is driven HIGH (default LOW).
    pub arfu_hi: std::collections::BTreeSet<u64>,
}

#[derive(Clone, Debug)]
pub struct MrSetup {
    pub mr0: u8,
    pub pl: u8,
    pub wl: u8,
    pub rl: u8,
    pub wr: u8,
    pub ras: u8,
    pub rtp: u8,
    pub mr8: u8,
    pub mr9: u8,
}

impl Default for MrSetup {
    fn default() -> Self {
        MrSetup { mr0: 0b0000_0100, pl: 0, wl: 6, rl: 18, wr: 24, ras: 56, rtp: 4, mr8: 0, mr9: 0 }
    }
}

pub fn cfg_default() -> Config {
    Config::default_6400()
}

pub fn bank(pc: u8, sid: u8, ba: u8) -> BankAddr {
    BankAddr { pc, sid, ba }
}

impl Bench {
    pub fn new(cfg: Config) -> Bench {
        let tck = cfg.tck_ps as u64;
        let ui = cfg.ui_ps();
        Bench {
            ch: Channel::new(cfg),
            p: PinsIn::default(),
            tck,
            half: tck / 2,
            ui,
            edges: vec![0],
            gap_next: 0,
            rows: BTreeMap::new(),
            cols: BTreeMap::new(),
            ev: BTreeMap::new(),
            outs: Vec::new(),
            viol: Vec::new(),
            now: 0,
            gen_hc: 0,
            cur: 1,
            mr: MrSetup::default(),
            q: tck / 4,
            hi: None,
            lo: None,
            bad_apar: Default::default(),
            arfu_hi: Default::default(),
        }
    }

    // ----------------------------------------------------------------------------------------------- events
    pub fn at(&mut self, t: u64, f: impl Fn(&mut PinsIn) + 'static) {
        self.ev.entry(t).or_default().push(Box::new(f));
    }

    fn step(&mut self, t: u64) {
        if let Some(v) = self.ev.remove(&t) {
            for f in v {
                f(&mut self.p);
            }
        }
        let out = self.ch.eval(t, &self.p);
        self.now = t;
        self.outs.push((t, out));
        self.viol.extend(self.ch.take_violations());
    }

    pub fn process_until(&mut self, t: u64) {
        while let Some((&k, _)) = self.ev.iter().next() {
            if k > t {
                break;
            }
            self.step(k);
        }
    }

    pub fn flush(&mut self) {
        self.process_until(u64::MAX);
    }

    /// Evaluate at `t` (all events up to `t` first).
    pub fn eval_at(&mut self, t: u64) {
        self.process_until(t);
        if self.now != t || self.outs.is_empty() {
            self.step(t);
        }
    }

    pub fn out_at(&self, t: u64) -> PinsOut {
        let i = self.outs.partition_point(|(k, _)| *k <= t);
        if i == 0 { PinsOut::default() } else { self.outs[i - 1].1 }
    }

    // ----------------------------------------------------------------------------------------------- clock
    pub fn edge(&mut self, hc: u64) -> u64 {
        while self.edges.len() as u64 <= hc {
            let last = *self.edges.last().unwrap();
            let n = self.edges.len() as u64;
            let w = if n % 2 == 1 { self.lo.unwrap_or(self.half) } else { self.hi.unwrap_or(self.half) };
            let t = last + w + std::mem::take(&mut self.gap_next);
            self.edges.push(t);
        }
        self.edges[hc as usize]
    }

    /// The next CK edge to be generated is `ps` later than usual (a stopped clock).
    pub fn skip(&mut self, ps: u64) {
        self.gap_next += ps;
    }

    /// Create CK edge `h` (it must be the next edge) at exactly time `t`.
    pub fn align_edge(&mut self, h: u64, t: u64) {
        assert_eq!(self.edges.len() as u64, h, "edge {h} is not the next one");
        let nat = *self.edges.last().unwrap() + self.half;
        assert!(t >= nat, "edge {h} cannot be moved earlier");
        self.gap_next += t - nat;
        self.edge(h);
    }

    /// Create the CK edges up to a RISING edge (odd hc, at least `min_h`) placed exactly at `target`; returns its hc.
    pub fn align_rising(&mut self, target: u64, min_h: u64) -> u64 {
        let last = self.edges.len() as u64 - 1;
        let from = last.max(min_h.saturating_sub(1));
        self.edge(from);
        let t0 = self.edges[from as usize];
        let mut hp = from + (target - self.half - t0) / self.half;
        if hp % 2 == 1 {
            hp -= 1;
        }
        self.edge(hp);
        self.align_edge(hp + 1, target);
        hp + 1
    }

    pub fn set_anchor(&mut self, t: u64) {
        assert_eq!(self.edges.len(), 1);
        self.edges[0] = t;
    }

    /// Generate CK and command/address events up to half cycle `h` and process everything up to that edge.
    pub fn run_to(&mut self, h: u64) {
        self.gen_to(h);
        let t = self.edge(h);
        self.process_until(t);
    }

    pub fn gen_to(&mut self, h: u64) {
        while self.gen_hc < h {
            self.gen_hc += 1;
            let hc = self.gen_hc;
            let te = self.edge(hc);
            let r = self.rows.get(&hc).copied().unwrap_or(0b1111);
            let c = self.cols.get(&hc).copied().unwrap_or(0b111);
            let q = self.q;
            let arfu = self.arfu_hi.contains(&hc);
            let apar = apar_for(r, c, arfu) ^ self.bad_apar.contains(&hc);
            self.at(te - q, move |p| {
                p.r = Bits::known(r as u64);
                p.c = Bits::known(c as u64);
                p.arfu = Bits::known(arfu as u64);
                p.apar = Bits::known(apar as u64);
            });
            let hi = hc % 2 == 1;
            self.at(te, move |p| {
                p.ck_t = Bits::bit(hi);
                p.ck_c = Bits::bit(!hi);
            });
        }
    }

    // ----------------------------------------------------------------------------------------------- commands
    pub fn row_beat(&mut self, h: u64, code: u16) {
        self.rows.insert(h, code);
    }
    pub fn col_beat(&mut self, h: u64, code: u16) {
        self.cols.insert(h, code);
    }
    pub fn row(&mut self, h: u64, c: RowCmd) {
        self.rows.insert(h, encode_row(&c));
    }
    pub fn act(&mut self, h: u64, b: BankAddr, row: u32) {
        self.rows.insert(h, encode_row(&RowCmd::Act(b)));
        self.rows.insert(h + 1, act_beat2(row));
        self.rows.insert(h + 2, act_beat3(row));
    }
    pub fn pre(&mut self, h: u64, b: BankAddr) {
        self.row(h, RowCmd::PrePb(b));
    }
    pub fn pre_ab(&mut self, h: u64, pc: u8) {
        self.row(h, RowCmd::PreAb { pc });
    }
    pub fn refab(&mut self, h: u64, pc: u8) {
        self.row(h, RowCmd::RefAb { pc });
    }
    pub fn refpb(&mut self, h: u64, b: BankAddr) {
        self.row(h, RowCmd::RefPb(b));
    }
    pub fn col(&mut self, h: u64, c: ColCmd) {
        let (a, b) = encode_col(&c);
        self.cols.insert(h, a);
        self.cols.insert(h + 1, b);
    }
    pub fn rd(&mut self, h: u64, b: BankAddr, col: u8, ap: bool) {
        self.col(h, ColCmd::Rd { bank: b, col, ap });
    }
    pub fn wr(&mut self, h: u64, b: BankAddr, col: u8, ap: bool) {
        self.col(h, ColCmd::Wr { bank: b, col, ap });
    }
    pub fn mrs(&mut self, h: u64, ma: u8, op: u8) {
        self.col(h, ColCmd::Mrs { ma, op });
    }
    pub fn pde(&mut self, h: u64) {
        self.row(h, RowCmd::Pde);
        self.row(h + 1, RowCmd::Pde);
    }
    pub fn sre(&mut self, h: u64) {
        self.row(h, RowCmd::Sre);
        self.row(h + 1, RowCmd::Sre);
    }

    // ----------------------------------------------------------------------------------------------- init
    /// RESET_n / CK sequence of §4.1 followed by MR1-MR5, MR0, MR8, MR9 and the wait for tMOD; leaves `cur` at the first free rising edge.
    pub fn init(&mut self) {
        let k = InitKnobs { pattern_ps: 2 * self.tck, ..InitKnobs::default() };
        self.init_with(&k);
    }

    pub fn init_with(&mut self, k: &InitKnobs) {
        let m = self.mr.clone();
        let base = if k.again {
            self.edges = vec![0];
            self.gap_next = 0;
            self.gen_hc = 0;
            self.rows.clear();
            self.cols.clear();
            self.now + 10_000
        } else {
            0
        };
        self.p.ck_t = Bits::known(0);
        self.p.ck_c = Bits::known(1);
        self.p.reset_n = Bits::known(0);
        self.p.r = Bits::known(0b1010);
        self.p.c = Bits::known(0b111);
        self.p.apar = Bits::known(0);
        self.p.arfu = Bits::known(0);
        // CK high until `ck_static_ps` before RESET_n rises (tINIT2)
        let t_r = base + k.reset_low_ps;
        if k.ck_static_ps < t_r {
            self.p.ck_t = Bits::known(1);
            self.p.ck_c = Bits::known(0);
            let tl = t_r - k.ck_static_ps.min(t_r);
            self.at(tl, |p| {
                p.ck_t = Bits::known(0);
                p.ck_c = Bits::known(1);
            });
        }
        self.eval_at(base);
        self.at(t_r, |p| p.reset_n = Bits::known(1));
        let first = t_r + k.pattern_ps;
        self.set_anchor(first - self.half);
        let e = k.rises * 2 - 1; // hc of the last rising edge (R0 HIGH)
        for hc in 1..e {
            self.rows.insert(hc, 0b1010);
        }
        for hc in e..e + 60 {
            self.rows.insert(hc, 0b1111);
        }
        let p1 = 2.min(e - 1);
        self.run_to(p1);
        // place the edge of hc `e` at t_r + tINIT3
        let t_e_now = self.edge(p1);
        let target = t_r + k.tinit3_ps;
        let naturally = t_e_now + (e - p1) * self.half;
        if target > naturally {
            self.skip(target - naturally);
        }
        self.run_to(e + 60);
        if k.mrs_delay_ps == u64::MAX {
            self.cur = e + 61;
            if self.cur.is_multiple_of(2) {
                self.cur += 1;
            }
            return;
        }
        let t_e = self.edge(e);
        let mut h = e + 62;
        if let Some(off) = k.mrs_align {
            let target = (t_e + k.mrs_delay_ps) as i64 + off;
            let last = e + 60;
            let mut hp = last + ((target - self.half as i64 - self.edge(last) as i64).max(0) as u64) / self.half;
            if hp % 2 == 1 {
                hp -= 1; // the aligned edge hp + 1 must be a rising (odd) edge
            }
            self.edge(hp);
            self.align_edge(hp + 1, target as u64);
            h = hp + 1;
        } else if k.mrs_early {
            while self.edge(h + 2) < t_e + k.mrs_delay_ps {
                h += 2;
            }
            if h.is_multiple_of(2) {
                h += 1;
            }
        } else {
            while self.edge(h) < t_e + k.mrs_delay_ps || h.is_multiple_of(2) {
                h += 1;
            }
        }
        let mrs = [
            (1u8, (m.pl << 5) | m.wl),
            (2, m.rl),
            (3, m.wr),
            (4, m.ras),
            (5, m.rtp),
            (0, m.mr0),
            (8, m.mr8),
            (9, m.mr9),
        ];
        for (ma, op) in mrs {
            if k.skip_mr.contains(&ma) {
                continue;
            }
            self.mrs(h, ma, op);
            h += 2 * 12;
        }
        h += 2 * 40;
        if h.is_multiple_of(2) {
            h += 1;
        }
        self.run_to(h);
        self.cur = h + 2;
    }

    pub fn ready(mut self) -> Bench {
        self.init();
        self
    }

    // ----------------------------------------------------------------------------------------------- data
    /// Strobe slot time for a burst anchored at `anchor`.
    pub fn wdqs_toggle(&mut self, pc: usize, t: u64, level: bool) {
        self.at(t, move |p| {
            p.wdqs_t = Bits::new((p.wdqs_t.val & !(1 << pc)) | (level as u64) << pc, p.wdqs_t.unk);
            p.wdqs_c = Bits::new((p.wdqs_c.val & !(1 << pc)) | (!level as u64) << pc, p.wdqs_c.unk);
        });
    }

    pub fn write_data(&mut self, pc: usize, h: u64, w: &WData) {
        let wl = self.ch.mode_registers().wl() as u64;
        let pl = self.ch.mode_registers().pl() as u64;
        let t0 = self.edge(h);
        let anchor = (t0 + (wl - 1) * self.tck) as i64 + w.off;
        let par = w.parity;
        let mut slots: Vec<usize> = (0..16).collect();
        if par.is_some() {
            let s = 4 * pl as usize;
            for x in s..s + 16 {
                if !slots.contains(&x) {
                    slots.push(x);
                }
            }
        }
        for s in slots {
            if w.drop.contains(&s) {
                continue;
            }
            let pitch = w.pitch.unwrap_or(self.ui) as i64;
            let t = (anchor + s as i64 * pitch + if s % 2 == 1 { w.fall_delay } else { 0 } + if s % 4 == 0 { w.wiggle } else { 0 }) as u64;
            self.wdqs_toggle(pc, t, s % 2 == 0);
        }
        if let Some((k, pulse)) = w.glitch {
            let t = (anchor + (4 + k as i64) * self.ui as i64 - 57) as u64;
            let v = w.dq[k] & 1 == 1;
            self.at(t, move |p| p.dq = Bits::new((p.dq.val & !(1 << (32 * pc))) | ((!v) as u64) << (32 * pc), p.dq.unk));
            self.at(t + pulse, move |p| p.dq = Bits::new((p.dq.val & !(1 << (32 * pc))) | (v as u64) << (32 * pc), p.dq.unk));
        }
        for &e in &w.extra {
            let t = (anchor + e * self.ui as i64) as u64;
            self.wdqs_toggle(pc, t, e.rem_euclid(2) == 0);
        }
        let ui = self.ui as i64;
        for k in 0..8usize {
            let t = (anchor + (4 + k as i64) * ui - ui / 2 + w.data_shift) as u64;
            let (dq, dbi, ecc) = (w.dq[k], w.dbi[k], w.ecc[k]);
            let (dqx, dbix, eccx) = (w.dqx[k], 0u8, 0u8);
            if let Some(s) = w.sev {
                let sv = s[k] as u64 & 3;
                self.at(t, move |p| p.sev = Bits::new((p.sev.val & !(3 << (2 * pc))) | sv << (2 * pc), p.sev.unk & !(3 << (2 * pc))));
            }
            self.at(t, move |p| {
                p.dq = Bits::new((p.dq.val & !(0xffff_ffffu64 << (32 * pc))) | (dq as u64) << (32 * pc), (p.dq.unk & !(0xffff_ffffu64 << (32 * pc))) | (dqx as u64) << (32 * pc));
                p.dbi = Bits::new((p.dbi.val & !(0xf << (4 * pc))) | (dbi as u64 & 0xf) << (4 * pc), (p.dbi.unk & !(0xf << (4 * pc))) | (dbix as u64) << (4 * pc));
                p.ecc = Bits::new((p.ecc.val & !(3 << (2 * pc))) | (ecc as u64 & 3) << (2 * pc), (p.ecc.unk & !(3 << (2 * pc))) | (eccx as u64) << (2 * pc));
            });
            if let Some(bad) = par {
                let ones = dq.count_ones() + if w.wdbi { (dbi & 0xf).count_ones() } else { 0 } + if w.md { (ecc & 3).count_ones() } else { 0 };
                let mut bit = ones % 2 == 1;
                if bad >> k & 1 == 1 {
                    bit = !bit;
                }
                let tp = (anchor + (4 + 4 * pl as i64 + k as i64) * ui - ui / 2) as u64;
                self.at(tp, move |p| p.dpar = Bits::new((p.dpar.val & !(1 << pc)) | (bit as u64) << pc, p.dpar.unk & !(1 << pc)));
            }
        }
        // release the data pins after the last UI
        let tend = (anchor + 12 * ui - ui / 2) as u64;
        if w.sev.is_some() {
            self.at(tend, move |p| p.sev = Bits::new(p.sev.val, p.sev.unk | (3 << (2 * pc))));
        }
        self.at(tend, move |p| {
            p.dq = Bits::new(p.dq.val, p.dq.unk | (0xffff_ffffu64 << (32 * pc)));
            p.dbi = Bits::new(p.dbi.val, p.dbi.unk | (0xf << (4 * pc)));
            p.ecc = Bits::new(p.ecc.val, p.ecc.unk | (3 << (2 * pc)));
        });
        if par.is_some() {
            let tp = (anchor + (12 + 4 * pl as i64) * ui - ui / 2) as u64;
            self.at(tp, move |p| p.dpar = Bits::new(p.dpar.val, p.dpar.unk | (1 << pc)));
        }
    }

    /// Controller side of a read: WDQS for `slots` slots (20, plus the parity copy).
    pub fn read_strobe(&mut self, pc: usize, h: u64, off: i64, parity: bool) -> u64 {
        self.read_strobe_x(pc, h, off, parity, &[])
    }

    pub fn read_strobe_x(&mut self, pc: usize, h: u64, off: i64, parity: bool, drop: &[usize]) -> u64 {
        let rl = self.ch.mode_registers().rl() as u64;
        let pl = self.ch.mode_registers().pl() as u64;
        let t0 = self.edge(h);
        let anchor = (t0 + (rl - 2) * self.tck) as i64 + off;
        let mut slots: Vec<usize> = (0..20).collect();
        if parity {
            let s = 4 * pl as usize;
            for x in s..s + 20 {
                if !slots.contains(&x) {
                    slots.push(x);
                }
            }
        }
        for s in slots {
            if drop.contains(&s) {
                continue;
            }
            let t = (anchor + s as i64 * self.ui as i64) as u64;
            self.wdqs_toggle(pc, t, s % 2 == 0);
        }
        anchor as u64
    }

    /// Device outputs of read data UI `k` given the anchor returned by `read_strobe`.
    pub fn read_ui(&self, pc: usize, anchor: u64, k: usize) -> ReadUi {
        let o = self.out_at(anchor + (8 + k as u64) * self.ui);
        ReadUi {
            dq: (o.dq.val >> (32 * pc)) as u32,
            dqx: (o.dq.unk >> (32 * pc)) as u32,
            oe: (o.dq_oe >> (32 * pc)) as u32 == u32::MAX,
            dbi: ((o.dbi.val >> (4 * pc)) & 0xf) as u8,
            dbi_oe: (o.dbi_oe >> (4 * pc)) & 0xf == 0xf,
            ecc: ((o.ecc.val >> (2 * pc)) & 3) as u8,
            ecc_oe: (o.ecc_oe >> (2 * pc)) & 3 == 3,
            sev: ((o.sev.val >> (2 * pc)) & 3) as u8,
            sev_oe: (o.sev_oe >> (2 * pc)) & 3 == 3,
        }
    }

    // ----------------------------------------------------------------------------------------------- verdicts
    pub fn count(&self, r: Rule) -> usize {
        self.viol.iter().filter(|v| v.rule == r).count()
    }
    pub fn has(&self, r: Rule) -> bool {
        self.count(r) > 0
    }
    pub fn rules(&self) -> Vec<Rule> {
        let mut v: Vec<Rule> = self.viol.iter().map(|v| v.rule).collect();
        v.sort();
        v.dedup();
        v
    }
    pub fn assert_clean(&self) {
        assert!(self.viol.is_empty(), "unexpected violations: {:#?}", self.viol.iter().map(|v| v.to_string()).collect::<Vec<_>>());
    }
    pub fn clear(&mut self) {
        self.viol.clear();
    }
}

#[derive(Clone, Debug)]
pub struct WData {
    pub dq: [u32; 8],
    pub dqx: [u32; 8],
    pub dbi: [u8; 8],
    pub ecc: [u8; 8],
    /// SEV[1:0] per UI, driven by the controller in the DWORD loopback modes (None = not driven).
    pub sev: Option<[u8; 8]>,
    pub off: i64,
    pub data_shift: i64,
    pub drop: Vec<usize>,
    pub extra: Vec<i64>,
    /// Some(mask): drive DPAR (good parity) with the UIs of `mask` flipped.
    pub parity: Option<u8>,
    pub wdbi: bool,
    pub md: bool,
    /// Strobe slot pitch in ps (None = UI).
    pub pitch: Option<u64>,
    /// Delay of every falling WDQS edge (duty cycle error).
    pub fall_delay: i64,
    /// Delay of the rising edges of slots 0 mod 4 (alternating periods).
    pub wiggle: i64,
    /// (UI, pulse ps): a glitch on DQ0 after the edge of that UI.
    pub glitch: Option<(usize, u64)>,
}

impl WData {
    pub fn pattern(seed: u32) -> WData {
        let mut dq = [0u32; 8];
        for (k, d) in dq.iter_mut().enumerate() {
            *d = seed.wrapping_mul(0x9e37_79b9).rotate_left(k as u32 * 5) ^ (k as u32 * 0x0101_0101);
        }
        WData { dq, dqx: [0; 8], dbi: [0; 8], ecc: [0; 8], sev: None, off: 0, data_shift: 0, drop: vec![], extra: vec![], parity: None, wdbi: false, md: false, pitch: None, fall_delay: 0, wiggle: 0, glitch: None }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct ReadUi {
    pub dq: u32,
    pub dqx: u32,
    pub oe: bool,
    pub dbi: u8,
    pub dbi_oe: bool,
    pub ecc: u8,
    pub ecc_oe: bool,
    pub sev: u8,
    pub sev_oe: bool,
}

#[derive(Clone, Debug)]
pub struct InitKnobs {
    /// Time RESET_n rises (= how long it was low).
    pub reset_low_ps: u64,
    /// CK static LOW for this long before RESET_n rises.
    pub ck_static_ps: u64,
    /// R[3:0] = PDE, C[2:0] = CNOP before the first CK toggle.
    pub pattern_ps: u64,
    /// Rising CK edges up to and including the one that samples R[3:0] HIGH.
    pub rises: u64,
    pub tinit3_ps: u64,
    /// Delay from R[3:0] HIGH to the first MRS (u64::MAX = no MRS).
    pub mrs_delay_ps: u64,
    pub skip_mr: Vec<u8>,
    /// Place the first MRS on the last rising edge before the delay has elapsed.
    pub mrs_early: bool,
    /// Place the first MRS exactly `delay + off` ps after R[3:0] HIGH (a rising edge aligned to that time).
    pub mrs_align: Option<i64>,
    /// A second reset of a running device (stable power).
    pub again: bool,
}

impl Default for InitKnobs {
    fn default() -> Self {
        InitKnobs { reset_low_ps: 200_001_000, ck_static_ps: 200_001_000, pattern_ps: 2 * 628, rises: 13, tinit3_ps: 4_000_000_000, mrs_delay_ps: 400_000, skip_mr: vec![], mrs_early: false, mrs_align: None, again: false }
    }
}

#[allow(unused_macros)]
macro_rules! chk {
    ($name:ident, $rule:expr, [$($comp:expr),*], $f:expr) => {
        mod $name {
            use super::*;
            #[test]
            fn negative() {
                let b: Bench = ($f)(true);
                verdict($rule, &[], true, &b);
            }
            #[test]
            fn at_limit() {
                let b: Bench = ($f)(false);
                verdict($rule, &[$($comp),*], false, &b);
            }
        }
    };
}

/// A rule whose limit cannot be undershot on the half-cycle lattice: only the at-limit run is checked.
#[allow(unused_macros)]
macro_rules! chk_pos {
    ($name:ident, $rule:expr, [$($comp:expr),*], $f:expr) => {
        #[test]
        fn $name() {
            let b: Bench = ($f)(false);
            verdict($rule, &[$($comp),*], false, &b);
        }
    };
}

/// A negative-only extra scenario of a rule.
#[allow(unused_macros)]
macro_rules! chk_neg {
    ($name:ident, $rule:expr, $f:expr) => {
        #[test]
        fn $name() {
            let b: Bench = ($f)(true);
            verdict($rule, &[], true, &b);
        }
    };
}
