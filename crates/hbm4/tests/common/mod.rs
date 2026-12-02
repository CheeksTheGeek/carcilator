// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Test harness: drives a `hbm4::Device` like a controller + PHY would (reset / clock / command slots / strobes / data), at exact fs times.
#![allow(dead_code)]

pub mod ctx;
pub mod extra;
pub mod lbh;

use hbm4::*;
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug)]
pub enum Chg {
    Ck(bool),
    Reset(bool),
    Row(u64),
    RowX,
    CkX,
    ResetX,
    WdqsX(usize),
    Col(u64),
    Apar(bool),
    Arfu(bool),
    Dq(u64, u64),
    Dbi(u64, u64),
    Ecc(u64, u64),
    Dpar(u64, u64),
    Wdqs(usize, bool),
    DqX(u64),
    Sev(u64, u64),
    SevX(u64),
    Wrck(bool),
    WrstN(bool),
    Wsi(bool),
    SelWir(bool),
    CapWr(bool),
    ShfWr(bool),
    UpdWr(bool),
}

pub const R_RNOP: u64 = 0b1111;
pub const C_CNOP: u64 = 0b111;

/// Row slot encodings (Table 33): R0 is bit 0.
pub fn r_act1(pc: u64, sid: u64, ba: u64) -> u64 {
    (1 << 1) | (1 << 2) | pc << 3 | (sid & 1) << 4 | (sid >> 1) << 5 | ba << 6
}
pub fn r_act2(row: u64, drfm: bool) -> u64 {
    0b11 | ((row >> 8) & 0x3f) << 2 | (drfm as u64) << 9
}
pub fn r_act3(row: u64) -> u64 {
    0b11 | (row & 0xff) << 2
}
pub fn r_prepb(pc: u64, sid: u64, ba: u64) -> u64 {
    1 | pc << 3 | (sid & 1) << 4 | (sid >> 1) << 5 | ba << 6
}
pub fn r_preab(pc: u64) -> u64 {
    1 | 1 << 2 | pc << 3
}
pub fn r_refpb(pc: u64, sid: u64, ba: u64) -> u64 {
    pc << 3 | (sid & 1) << 4 | (sid >> 1) << 5 | ba << 6
}
pub fn r_rfmpb(pc: u64, sid: u64, ba: u64) -> u64 {
    r_refpb(pc, sid, ba) | 1 << 2
}
pub fn r_refab(pc: u64, ecs_l: bool) -> u64 {
    1 | 1 << 1 | pc << 3 | (!ecs_l as u64) << 4
}
pub fn r_rfmab(pc: u64) -> u64 {
    1 | 1 << 1 | pc << 3 | 1 << 8
}
pub const R_PDE: u64 = 0b1010;
pub const R_SRE: u64 = 0b0010;
pub fn c_rd(pc: u64, sid: u64, ba: u64, col: u64, ap: bool) -> (u64, u64) {
    (1 | 1 << 2 | (ap as u64) << 3 | pc << 4 | (sid & 1) << 5 | (sid >> 1) << 6 | (ba & 1) << 7, (ba >> 1) | col << 3)
}
pub fn c_wr(pc: u64, sid: u64, ba: u64, col: u64, ap: bool) -> (u64, u64) {
    (1 | (ap as u64) << 3 | pc << 4 | (sid & 1) << 5 | (sid >> 1) << 6 | (ba & 1) << 7, (ba >> 1) | col << 3)
}
pub fn c_mrs(ma: u64, op: u64) -> (u64, u64) {
    ((ma >> 4) << 3 | (op >> 5 & 1) << 4 | (op >> 6 & 1) << 5 | (op >> 7 & 1) << 6 | (ma & 1) << 7, (ma >> 1 & 7) | (op & 0x1f) << 3)
}

pub struct H {
    pub dev: Device,
    pub p: PinsIn,
    pub now: u64,
    pub tck: u64,
    pub ui: u64,
    /// Time of CK rising edge number 0 (hc 0).
    pub t0: u64,
    pub row: BTreeMap<u64, u64>,
    pub col: BTreeMap<u64, (u64, u64)>,
    pub q: BTreeMap<u64, Vec<Chg>>,
    pub viol: Vec<Violation>,
    pub det: Vec<Violation>,
    pub outs: Vec<(u64, PinsOut)>,
    pub parity: bool,
    /// Next hc whose slot pins have not been generated.
    pub next_hc: u64,
    pub ck_started: bool,
    pub keep_outs: bool,
    /// Offset of the data eye behind its WDQS edge (the PHY's trained delay), fs.
    pub x_fs: u64,
    /// CK high time (fs) when not 50 %.
    pub high_fs: Option<u64>,
    /// Half-cycle ranges [from, to) where no CK edge is generated (clock stopped).
    pub ck_off: Vec<(u64, u64)>,
    /// Half cycles at which R[9:0] is driven X.
    pub xrow: Vec<u64>,
    /// How long before its CK edge the command / address pins change (fs); default a quarter clock.
    pub ca_lead: Option<u64>,
    /// Half cycles whose APAR is inverted (a CA parity error).
    pub bad_par: Vec<u64>,
    /// Phase steps of the clock grid: from half cycle `.0` on every edge is `.1` fs later than before (see [`H::phase_from`]).
    pub offs: Vec<(u64, i64)>,
    /// Half cycles at which ARFU is driven HIGH (default LOW).
    pub arfu_hi: std::collections::BTreeSet<u64>,
}

pub fn cfg(stack: Stack, rate: u32) -> Config {
    cfg_with(stack, rate, Variant::Hbm4, |_| {})
}

pub fn cfg_with(stack: Stack, rate: u32, v: Variant, f: impl FnOnce(&mut Options)) -> Config {
    let mut o = Options { fast_init: Some((200_000_000, 2_000_000_000)), ..Options::default() };
    f(&mut o);
    Config::with_options(stack, rate, Config::tck_of_rate(rate), v, o).unwrap()
}

impl H {
    pub fn new(cfg: Config) -> H {
        let tck = cfg.tck_fs;
        let x = cfg.options.wdqs2dq_i_ps as u64 * 1000;
        H {
            dev: Device::new(cfg),
            p: PinsIn::default(),
            now: 0,
            tck,
            ui: tck / 4,
            t0: 0,
            row: BTreeMap::new(),
            col: BTreeMap::new(),
            q: BTreeMap::new(),
            viol: vec![],
            det: vec![],
            outs: vec![],
            parity: false,
            next_hc: 0,
            ck_started: false,
            keep_outs: false,
            x_fs: x,
            high_fs: None,
            ck_off: vec![],
            xrow: vec![],
            ca_lead: None,
            bad_par: vec![],
            offs: vec![],
            arfu_hi: Default::default(),
        }
    }

    /// Move edge `x` (and every later edge) to exactly `t` fs by spreading the shift evenly over the half cycles `from + 1 ..= x`, so no single clock
    /// period or pulse width changes by more than a few ps per half cycle. Must be called before the harness generates edge `from + 1`.
    pub fn place_edge(&mut self, from: u64, x: u64, t: u64) {
        assert!(x > from && from + 1 >= self.next_hc, "edges {from}..{x} already generated");
        let total = t as i64 - self.edge(x) as i64;
        let n = (x - from) as i64;
        for k in 1..=n {
            let step = total * k / n - total * (k - 1) / n;
            self.offs.push((from + k as u64, step));
        }
    }

    /// Move edge `hc` (and with it every later edge of the grid) to exactly `t` fs. Must be called before the harness generates edge `hc`.
    pub fn phase_from(&mut self, hc: u64, t: u64) {
        assert!(hc >= self.next_hc, "edge {hc} was already generated");
        let cur = self.edge(hc);
        self.offs.push((hc, t as i64 - cur as i64));
    }

    /// Change the clock period from the next undelivered edge on.
    pub fn retime_clock(&mut self, new_tck: u64) {
        let e = self.edge(self.next_hc);
        self.tck = new_tck;
        self.ui = new_tck / 4;
        self.t0 = e.wrapping_sub(self.next_hc * (new_tck / 2));
    }

    pub fn at(&mut self, t: u64, c: Chg) {
        assert!(t >= self.now, "event in the past: {t} < {}", self.now);
        self.q.entry(t).or_default().push(c);
    }

    /// Time of CK edge `hc` (even = rising).
    pub fn edge(&self, hc: u64) -> u64 {
        let shift: i64 = self.offs.iter().filter(|(f, _)| *f <= hc).map(|(_, d)| *d).sum();
        self.t0.wrapping_add(hc * (self.tck / 2)).wrapping_add_signed(shift)
    }

    fn apply(&mut self, c: Chg) {
        match c {
            Chg::Ck(h) => {
                self.p.ck_t = Bits::bit(h);
                self.p.ck_c = Bits::bit(!h);
            }
            Chg::Reset(h) => self.p.reset_n = Bits::bit(h),
            Chg::Row(v) => self.p.r = Bits::known(v),
            Chg::RowX => self.p.r = Bits::x(10),
            Chg::CkX => {
                self.p.ck_t = Bits::x(1);
                self.p.ck_c = Bits::x(1);
            }
            Chg::ResetX => self.p.reset_n = Bits::x(1),
            Chg::WdqsX(pc) => {
                let b = 1u64 << pc;
                self.p.wdqs_t = Bits::new(self.p.wdqs_t.val, self.p.wdqs_t.unk | b);
                self.p.wdqs_c = Bits::new(self.p.wdqs_c.val, self.p.wdqs_c.unk | b);
            }
            Chg::Col(v) => self.p.c = Bits::known(v),
            Chg::Apar(v) => self.p.apar = Bits::bit(v),
            Chg::Arfu(v) => self.p.arfu = Bits::bit(v),
            Chg::Dq(v, m) => self.p.dq = Bits::new((self.p.dq.val & !m) | (v & m), self.p.dq.unk & !m),
            Chg::DqX(m) => self.p.dq = Bits::new(self.p.dq.val & !m, self.p.dq.unk | m),
            Chg::Dbi(v, m) => self.p.dbi = Bits::new((self.p.dbi.val & !m) | (v & m), self.p.dbi.unk & !m),
            Chg::Sev(v, m) => self.p.sev = Bits::new((self.p.sev.val & !m) | (v & m), self.p.sev.unk & !m),
            Chg::SevX(m) => self.p.sev = Bits::new(self.p.sev.val & !m, self.p.sev.unk | m),
            Chg::Wrck(v) => self.p.wrck = Bits::bit(v),
            Chg::WrstN(v) => self.p.wrst_n = Bits::bit(v),
            Chg::Wsi(v) => self.p.wsi = Bits::bit(v),
            Chg::SelWir(v) => self.p.select_wir = Bits::bit(v),
            Chg::CapWr(v) => self.p.capture_wr = Bits::bit(v),
            Chg::ShfWr(v) => self.p.shift_wr = Bits::bit(v),
            Chg::UpdWr(v) => self.p.update_wr = Bits::bit(v),
            Chg::Ecc(v, m) => self.p.ecc = Bits::new((self.p.ecc.val & !m) | (v & m), self.p.ecc.unk & !m),
            Chg::Dpar(v, m) => self.p.dpar = Bits::new((self.p.dpar.val & !m) | (v & m), self.p.dpar.unk & !m),
            Chg::Wdqs(pc, h) => {
                let b = 1u64 << pc;
                self.p.wdqs_t = Bits::known((self.p.wdqs_t.val & !b) | if h { b } else { 0 });
                self.p.wdqs_c = Bits::known((self.p.wdqs_c.val & !b) | if h { 0 } else { b });
            }
        }
    }

    /// Process every event with time <= `t` in time order.
    pub fn advance_to(&mut self, t: u64) {
        while let Some((&et, _)) = self.q.iter().next() {
            if et > t {
                break;
            }
            let evs = self.q.remove(&et).unwrap();
            for c in evs {
                self.apply(c);
            }
            self.now = et;
            let out = self.dev.eval(et, &self.p);
            self.viol.extend(self.dev.take_violations());
            self.det.extend(self.dev.take_detections());
            if self.keep_outs {
                self.outs.push((et, out));
            }
        }
        self.now = self.now.max(t);
    }

    /// Generate the slot pin events and the clock edges for half-cycles up to (excluding) `hc_end` and run the device up to the last edge.
    pub fn run_hc(&mut self, hc_end: u64) {
        let half = self.tck / 2;
        if !self.ck_started {
            self.ck_started = true;
            // CK edges are generated as we go
        }
        for hc in self.next_hc..hc_end {
            let et = self.edge(hc);
            let r = self.row.remove(&hc).unwrap_or(R_RNOP);
            let (c0, c1) = self.col.remove(&hc).map(|x| (x.0, x.1)).unwrap_or((C_CNOP, 0));
            let cc = if hc % 2 == 0 { c0 } else { self.col_f(hc, c1) };
            // pins for the slot sampled by edge hc are set a quarter clock before it
            let tp = et - self.ca_lead.unwrap_or(half / 2);
            if tp >= self.now {
                if self.xrow.contains(&hc) {
                    self.at(tp, Chg::RowX);
                } else {
                    self.at(tp, Chg::Row(r));
                }
                self.at(tp, Chg::Col(cc));
                let ap = if self.parity { (r.count_ones() + cc.count_ones()) % 2 == 1 } else { false };
                let ap = if self.bad_par.contains(&hc) { !ap } else { ap };
                self.at(tp, Chg::Apar(ap));
                self.at(tp, Chg::Arfu(self.arfu_hi.contains(&hc)));
            }
            let ek = match (hc % 2, self.high_fs) {
                (1, Some(hi)) => self.edge(hc - 1) + hi,
                _ => et,
            };
            if !self.ck_off.iter().any(|(a, b)| hc >= *a && hc < *b) {
                self.at(ek, Chg::Ck(hc % 2 == 0));
            }
        }
        self.next_hc = hc_end;
        self.advance_to(self.edge(hc_end.saturating_sub(1)));
    }

    fn col_f(&mut self, _hc: u64, c1: u64) -> u64 {
        c1
    }

    pub fn run_cycles(&mut self, n: u64) {
        let end = self.next_hc + 2 * n;
        self.run_hc(end);
    }

    /// Run until half-cycle `hc` (exclusive) and then a little past its edge so that all events of it have been delivered.
    pub fn run_to_hc(&mut self, hc: u64) {
        if hc > self.next_hc {
            self.run_hc(hc);
        }
    }

    // ---------------------------------------------------------------- row / column slot helpers (cycle = rising edge index, hc = 2 * cycle (+1 falling))
    pub fn act(&mut self, cyc: u64, pc: u64, bank: u64, row: u64) {
        self.act_d(cyc, pc, bank, row, false)
    }
    pub fn act_d(&mut self, cyc: u64, pc: u64, bank: u64, row: u64, drfm: bool) {
        let (sid, ba) = (bank >> 4, bank & 15);
        self.row.insert(2 * cyc, r_act1(pc, sid, ba));
        self.row.insert(2 * cyc + 1, r_act2(row, drfm));
        self.row.insert(2 * cyc + 2, r_act3(row));
    }
    pub fn prepb(&mut self, hc: u64, pc: u64, bank: u64) {
        self.row.insert(hc, r_prepb(pc, bank >> 4, bank & 15));
    }
    pub fn preab(&mut self, hc: u64, pc: u64) {
        self.row.insert(hc, r_preab(pc));
    }
    pub fn refpb(&mut self, cyc: u64, pc: u64, bank: u64) {
        self.row.insert(2 * cyc, r_refpb(pc, bank >> 4, bank & 15));
    }
    pub fn rfmpb(&mut self, cyc: u64, pc: u64, bank: u64) {
        self.row.insert(2 * cyc, r_rfmpb(pc, bank >> 4, bank & 15));
    }
    pub fn refab(&mut self, cyc: u64, pc: u64) {
        self.row.insert(2 * cyc, r_refab(pc, true));
    }
    pub fn rfmab(&mut self, cyc: u64, pc: u64) {
        self.row.insert(2 * cyc, r_rfmab(pc));
    }
    pub fn pde(&mut self, cyc: u64) {
        self.row.insert(2 * cyc, R_PDE);
        self.row.insert(2 * cyc + 1, R_PDE);
    }
    pub fn sre(&mut self, cyc: u64) {
        self.row.insert(2 * cyc, R_SRE);
        self.row.insert(2 * cyc + 1, R_SRE);
    }
    /// PDX / SRX: R[3:0] = HHHH on the rising slot, then RNOP; while powered down R0 is LOW from the PDE on.
    pub fn pd_hold(&mut self, from_hc: u64, to_hc: u64) {
        for hc in from_hc..to_hc {
            self.row.insert(hc, R_PDE); // PDE held (R0 LOW)
        }
    }
    pub fn rd(&mut self, cyc: u64, pc: u64, bank: u64, col: u64, ap: bool) {
        let (r, f) = c_rd(pc, bank >> 4, bank & 15, col, ap);
        self.col.insert(2 * cyc, (r, f));
        self.col.insert(2 * cyc + 1, (r, f));
    }
    pub fn wr(&mut self, cyc: u64, pc: u64, bank: u64, col: u64, ap: bool) {
        let (r, f) = c_wr(pc, bank >> 4, bank & 15, col, ap);
        self.col.insert(2 * cyc, (r, f));
        self.col.insert(2 * cyc + 1, (r, f));
    }
    pub fn mrs(&mut self, cyc: u64, ma: u64, op: u64) {
        let (r, f) = c_mrs(ma, op);
        self.col.insert(2 * cyc, (r, f));
        self.col.insert(2 * cyc + 1, (r, f));
    }

    // ---------------------------------------------------------------- init
    /// Reset and power-up per §4.1 with the fast waits of the harness config. Returns the cycle index at which the first MRS may be issued.
    pub fn init(&mut self) -> u64 {
        let (reset_fs, init3_fs) = self.dev.config().options.fast_init.unwrap();
        // RESET_n low from 0; CK static LOW/HIGH; R/C at the PDE/CNOP state
        self.at(0, Chg::Reset(false));
        self.at(0, Chg::Ck(false));
        self.at(0, Chg::Row(R_PDE));
        self.at(0, Chg::Col(C_CNOP));
        self.at(0, Chg::Apar(false));
        self.at(0, Chg::Arfu(false));
        self.advance_to(1000);
        let rel = reset_fs + 10_000_000; // reset low long enough, CK static > tINIT2
        self.advance_to(rel - 1);
        self.at(rel, Chg::Reset(true));
        self.advance_to(rel);
        // the clock starts 3 tCK later (R/C held >= tINIT7)
        let start = rel + 3 * self.tck;
        // align hc 0 to `start`
        self.t0 = start;
        self.next_hc = 0;
        for hc in 0..2 * 12 {
            self.row.insert(hc, R_PDE);
            self.col.insert(hc, (C_CNOP, 0));
        }
        // PDX at the first rising edge after tINIT3
        let pdx_hc = {
            let need = rel + init3_fs;
            let mut hc = 2 * 12;
            while self.edge(hc) < need {
                hc += 2;
            }
            hc
        };
        for hc in 24..pdx_hc {
            self.row.insert(hc, R_PDE);
        }
        self.row.insert(pdx_hc, 0b1111);
        self.run_to_hc(pdx_hc + 1);
        // after PDX: RNOP; first MRS after tINIT5 (200 ns)
        let t5 = 200_000_000 / self.tck + 2;
        pdx_hc / 2 + t5.max(20)
    }

    /// Program the usual mode registers: WL, RL, PL, WR, RAS, RTP, flags. Returns the next free cycle.
    pub fn setup_modes(&mut self, mut cyc: u64, wl: u64, rl: u64, pl: u64, mr0: u64) -> u64 {
        let gap = (self.dev.timings().tmod / 2).max(2) + 2;
        let t = self.dev.timings().clone();
        let wr = crate::common::ru(t.twr_fs, self.tck).max(4);
        let ras = crate::common::ru(t.tras_fs, self.tck).max(4);
        let rtp = crate::common::ru(t.trtp_fs, self.tck).max(2);
        for (ma, op) in [(1, (pl << 5) | wl), (2, rl), (3, wr), (4, ras), (5, rtp), (0, mr0)] {
            self.mrs(cyc, ma, op);
            cyc += gap;
        }
        self.run_to_hc(2 * cyc);
        cyc
    }

    // ---------------------------------------------------------------- data
    /// Toggle WDQS of `pc` with an edge at every UI from `first` (fs, a rising edge), `n_edges` edges.
    pub fn wdqs(&mut self, pc: usize, first: u64, n_edges: u64) {
        for j in 0..n_edges {
            self.at(first + j * self.ui, Chg::Wdqs(pc, j % 2 == 0));
        }
    }

    /// A complete write burst on `pc`: command at cycle `cyc`, WL `wl`, eight 32-bit beats, DBI/ECC/DPAR optional.
    pub fn write_data(&mut self, cyc: u64, pc: usize, wl: u64, beats: [u32; 8], md: Option<[u8; 8]>) {
        let n0 = self.edge(2 * cyc) + wl * self.tck;
        // WDQS: 8 preamble edges, 8 data edges, 4 postamble edges (rising on even j, aligned to CK rising at j = 0 mod 4)
        self.wdqs(pc, n0 - 8 * self.ui, 20);
        for k in 0..8u64 {
            let t = n0 + k * self.ui + self.x_fs - self.ui / 2;
            self.at(t, Chg::Dq((beats[k as usize] as u64) << (32 * pc), 0xffff_ffffu64 << (32 * pc)));
            if let Some(m) = md {
                self.at(t, Chg::Ecc((m[k as usize] as u64) << (2 * pc), 3u64 << (2 * pc)));
            }
        }
        // release (X) after the last beat
        let tl = n0 + 8 * self.ui + self.x_fs - self.ui / 2;
        self.at(tl, Chg::DqX(0xffff_ffffu64 << (32 * pc)));
    }

    /// The WDQS the controller supplies around a read (16 pulses before, 4 after).
    pub fn read_strobe(&mut self, cyc: u64, pc: usize, rl: u64) -> u64 {
        let t0 = self.edge(2 * cyc) + rl * self.tck;
        self.wdqs(pc, t0 - 32 * self.ui, 48);
        t0
    }

    /// The pins of beat `k` of a read burst starting at `t0` (fs), taken from the recorded outputs.
    pub fn out_at(&self, t: u64) -> Option<PinsOut> {
        self.outs.iter().rev().find(|(et, _)| *et == t).map(|x| x.1)
    }
}

pub fn ru(x: u64, y: u64) -> u64 {
    x.div_ceil(y)
}

pub fn rules(v: &[Violation]) -> Vec<&'static str> {
    v.iter().map(|x| x.rule.name()).collect()
}
