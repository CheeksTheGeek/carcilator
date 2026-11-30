// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Pin-level test bench for the HBM3 channel: schedules R/C beats by half-cycle index, CK, WDQS and DQ events at absolute times and
//! feeds every distinct event time to `Channel::eval`.
#![allow(dead_code)]

use hbm3::command::{BankAddr, ColCmd, RowCmd, act_beat2, act_beat3, apar_for, encode_col, encode_row};
use hbm3::{Bits, Channel, Config, PinsIn, PinsOut, Rule, Violation};
use std::collections::BTreeMap;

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
            let t = last + self.half + std::mem::take(&mut self.gap_next);
            self.edges.push(t);
        }
        self.edges[hc as usize]
    }

    /// The next CK edge to be generated is `ps` later than usual (a stopped clock).
    pub fn skip(&mut self, ps: u64) {
        self.gap_next += ps;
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
        let q = self.tck / 4;
        while self.gen_hc < h {
            self.gen_hc += 1;
            let hc = self.gen_hc;
            let te = self.edge(hc);
            let r = self.rows.get(&hc).copied().unwrap_or(0b1111);
            let c = self.cols.get(&hc).copied().unwrap_or(0b111);
            let apar = apar_for(r, c, false);
            self.at(te - q, move |p| {
                p.r = Bits::known(r as u64);
                p.c = Bits::known(c as u64);
                p.arfu = Bits::known(0);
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
    /// RESET_n / CK sequence of §4.1 followed by MR0-MR5 (+MR8, MR9) and the wait for tMOD; leaves `cur` at the first free rising edge.
    pub fn init(&mut self) {
        let m = self.mr.clone();
        self.p.reset_n = Bits::known(0);
        self.p.r = Bits::known(0b1010);
        self.p.c = Bits::known(0b111);
        self.p.apar = Bits::known(0);
        self.p.arfu = Bits::known(0);
        self.eval_at(0);
        let t_r = 200_000_000 + 1_000;
        self.at(t_r, |p| p.reset_n = Bits::known(1));
        self.set_anchor(t_r + 2 * self.tck);
        for hc in 1..=26 {
            self.rows.insert(hc, 0b1010);
        }
        // first six cycles, then a long quiet period (tINIT3), then twelve more cycles
        self.run_to(12);
        self.skip(4_000_000_000);
        self.rows.insert(25, 0b1111);
        for hc in 26..=40 {
            self.rows.insert(hc, 0b1111);
        }
        self.run_to(40);
        let mut h = 40 + 2 * 340 + 1; // tINIT5 = 200 ns after R[3:0] HIGH
        if h % 2 == 0 {
            h += 1;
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
            self.mrs(h, ma, op);
            h += 2 * 12;
        }
        h += 2 * 40;
        if h % 2 == 0 {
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
    fn wdqs_toggle(&mut self, pc: usize, t: u64, level: bool) {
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
            let t = (anchor + s as i64 * self.ui as i64) as u64;
            self.wdqs_toggle(pc, t, s % 2 == 0);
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
    pub off: i64,
    pub data_shift: i64,
    pub drop: Vec<usize>,
    pub extra: Vec<i64>,
    /// Some(mask): drive DPAR (good parity) with the UIs of `mask` flipped.
    pub parity: Option<u8>,
    pub wdbi: bool,
    pub md: bool,
}

impl WData {
    pub fn pattern(seed: u32) -> WData {
        let mut dq = [0u32; 8];
        for (k, d) in dq.iter_mut().enumerate() {
            *d = seed.wrapping_mul(0x9e37_79b9).rotate_left(k as u32 * 5) ^ (k as u32 * 0x0101_0101);
        }
        WData { dq, dqx: [0; 8], dbi: [0; 8], ecc: [0; 8], off: 0, data_shift: 0, drop: vec![], extra: vec![], parity: None, wdbi: false, md: false }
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
