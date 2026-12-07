// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Data buffer test bench: a BCOM host (script of pin events with ps times), an independent oracle monitor (`DbMon`: rebuilds the expected
//! enable windows from the observed BCOM samples) and the scenario library (one violating script or one device defect per rule).

use crate::db::{BCOML, Db, DbCfg, DbFault, DbIn, DbOut, DbRule, POST, PRE, burst_ui, code};
use ddr5::Bits;
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DEv {
    Bck(bool),
    Brst(bool),
    Bcs(bool),
    Bcom(u8),
    BcomX,
}

pub struct DbHost {
    pub tck: i64,
    pub next_rise: i64,
    pub cyc: i64,
    pub script: Vec<(i64, DEv)>,
    pub segs: Vec<(i64, i64)>,
}

impl DbHost {
    pub fn new(tck: i64) -> DbHost {
        DbHost { tck, next_rise: 4 * tck, cyc: 0, script: Vec::new(), segs: Vec::new() }
    }
    /// Record the rising edge `r` of a cycle in the clock segments.
    fn seg(&mut self, r: i64) {
        match self.segs.last_mut() {
            Some(s) if s.0 + s.1 * self.tck == r => s.1 += 1,
            _ => self.segs.push((r, 1)),
        }
    }
    pub fn push(&mut self, t: i64, e: DEv) {
        self.script.push((t, e));
    }
    /// One BCK cycle with the pins driven a quarter cycle before the rising edge.
    pub fn cycle(&mut self, bcs_low: bool, bcom: u8) {
        let r = self.next_rise;
        self.push(r - self.tck / 4, DEv::Bcs(!bcs_low));
        self.push(r - self.tck / 4, DEv::Bcom(bcom));
        self.push(r, DEv::Bck(true));
        self.seg(r);
        self.push(r + self.tck / 2, DEv::Bck(false));
        self.next_rise += self.tck;
        self.cyc += 1;
    }
    pub fn idle(&mut self, n: i64) {
        for _ in 0..n {
            self.cycle(false, 7);
        }
    }
    /// A cycle with BCS_n low and unknown BCOM.
    pub fn cycle_x(&mut self, _c: u8) {
        let r = self.next_rise;
        self.push(r - self.tck / 4, DEv::Bcs(false));
        self.push(r - self.tck / 4, DEv::BcomX);
        self.push(r, DEv::Bck(true));
        self.seg(r);
        self.push(r + self.tck / 2, DEv::Bck(false));
        self.next_rise += self.tck;
        self.cyc += 1;
    }
    /// Reset with the BCOM straps `strap` at the BRST_n rising edge, then `settle` idle cycles.
    pub fn reset(&mut self, strap: u8, settle: i64) {
        self.push(0, DEv::Brst(false));
        self.push(0, DEv::Bcom(strap));
        self.push(0, DEv::Bcs(true));
        self.push(0, DEv::Bck(false));
        let rel = self.next_rise - self.tck;
        self.push(rel, DEv::Brst(true));
        self.idle(settle);
    }
    /// A command: the command cycle then the data cycles (`dat` values on BCOM).
    pub fn command(&mut self, c: u8, dat: &[u8]) {
        self.cycle(true, c);
        for &d in dat {
            self.cycle(false, d);
        }
    }
    pub fn mrw(&mut self, cw: bool, mra: u8, op: u8) {
        let d = [u8::from(cw), (mra >> 6) & 3, (mra >> 3) & 7, mra & 7, (op >> 6) & 3, (op >> 3) & 7, op & 7];
        self.command(code::MRW, &d);
    }
    pub fn wr(&mut self, rank: u8, bl16: bool) {
        self.command(code::WR, &[u8::from(bl16) | (rank << 1)]);
    }
    pub fn rd(&mut self, rank: u8, bl16: bool) {
        self.command(code::RD, &[u8::from(bl16) | (rank << 1)]);
    }
    pub fn pde(&mut self) {
        self.command(code::PDE, &[0b010]);
    }
}

/// Replays a host script against a `Db` and a `DbMon` with the shell's read-path delay.
pub struct DbBench {
    pub dut: Db,
    pub mon: DbMon,
    pins: DbIn,
    core: DbOut,
    delayed: DbOut,
    pend: Vec<(i64, DbOut)>,
    pub t_end: i64,
    pub dut_findings: Vec<(DbRule, i64, String)>,
    pub mon_findings: Vec<(DbRule, i64, String)>,
}

impl DbBench {
    pub fn new(cfg: DbCfg) -> DbBench {
        let mut dut = Db::new(cfg);
        let pins = DbIn::IDLE;
        let core = dut.eval(0, &pins);
        DbBench { dut, mon: DbMon::new(cfg), pins, core, delayed: core, pend: Vec::new(), t_end: 0, dut_findings: Vec::new(), mon_findings: Vec::new() }
    }
    pub fn run(&mut self, h: &DbHost) {
        let mut s = h.script.clone();
        s.sort_by_key(|e| e.0);
        let mut i = 0;
        loop {
            let np = s.get(i).map(|e| e.0);
            let nd = self.pend.iter().map(|p| p.0).min();
            let t = match (np, nd) {
                (None, None) => break,
                (Some(a), None) => a,
                (None, Some(b)) => b,
                (Some(a), Some(b)) => a.min(b),
            };
            let mut last = None;
            self.pend.retain(|p| {
                if p.0 == t {
                    last = Some(p.1);
                    false
                } else {
                    true
                }
            });
            if let Some(o) = last {
                self.delayed = o;
                self.mon.observe(t, &self.pins, &self.core, &self.delayed);
            }
            while i < s.len() && s[i].0 == t {
                match s[i].1 {
                    DEv::Bck(b) => self.pins.bck = Bits::bit(b),
                    DEv::Brst(b) => self.pins.brst_n = Bits::bit(b),
                    DEv::Bcs(b) => self.pins.bcs_n = Bits::bit(b),
                    DEv::Bcom(v) => self.pins.bcom = Bits::known(u32::from(v)),
                    DEv::BcomX => self.pins.bcom = Bits::x(3),
                }
                let o = self.dut.eval(t, &self.pins);
                for f in self.dut.take_findings() {
                    self.dut_findings.push((f.rule, f.t_ps, f.msg));
                }
                if o != self.core {
                    self.core = o;
                    self.pend.push((t + o.dly_rd_ps, o));
                }
                self.mon.observe(t, &self.pins, &self.core, &self.delayed);
                i += 1;
            }
            self.t_end = t;
        }
        self.mon.finish(self.t_end + 1);
        for f in self.mon.take_findings() {
            self.mon_findings.push((f.rule, f.t_ps, f.msg));
        }
    }
    /// The fractional write delay (ps) of the lower nibble the DUT drove at its last window.
    pub fn dut_frac(&self) -> Option<i64> {
        Some(self.core.frac_wr_ps[0])
    }
    pub fn rules(&self) -> Vec<DbRule> {
        let mut v: Vec<DbRule> = self.dut_findings.iter().map(|f| f.0).chain(self.mon_findings.iter().map(|f| f.0)).collect();
        v.sort();
        v.dedup();
        v
    }
    pub fn summary(&self, n: usize) -> String {
        let mut s = format!("dut {} findings, mon {} findings\n", self.dut_findings.len(), self.mon_findings.len());
        for f in self.dut_findings.iter().take(n) {
            s += &format!("  DUT {} t={} {}\n", f.0.id(), f.1, f.2);
        }
        for f in self.mon_findings.iter().take(n) {
            s += &format!("  MON {} t={} {}\n", f.0.id(), f.1, f.2);
        }
        s
    }
}

/// CL (nCK) of MR0 for the oracle (JESD79-5 3.5.2: 22 + 2 x OP[6:2]); the model's own `cl_of` carries the mutation key.
fn cl_ref(mr0: u8) -> i64 {
    22 + 2 * i64::from((mr0 >> 2) & 0x1f)
}

// ------------------------------------------------------------------ the oracle monitor
#[derive(Clone, Copy, Debug)]
enum Cmd {
    Mrw { cw: bool, mra: u8, op: u8 },
    Wr { cmd: i64, rank: u8, bit: bool, nt: bool },
    Rd { cmd: i64, rank: u8, bit: bool },
    Pde,
    Nop,
}

pub struct DbMon {
    cfg: DbCfg,
    cyc: i64,
    last_t: i64,
    prev_clk: Option<bool>,
    in_reset: bool,
    snap: Option<(i64, i64)>,
    last_core: Option<DbOut>,
    samples: Vec<(i64, bool, u8)>,
    parsed_upto: usize,
    cw: BTreeMap<(u8, u8), u8>,
    page: u8,
    mr0: u8,
    snooped: bool,
    pd: bool,
    wins: Vec<(i64, i64, usize, bool, i64)>, // (a, b, nibble, is_write, frac_ps)
    nt_at: Vec<i64>,
    train: bool,
    xors: Vec<bool>,
    fb: Option<bool>,
    start_bad: [[bool; 2]; 2],
    findings: Vec<crate::rule::Finding<DbRule>>,
    checks: u64,
    core_prev: [u64; 3],
    del_prev: u64,
    pending: std::collections::VecDeque<i64>,
}

impl DbMon {
    pub fn new(cfg: DbCfg) -> DbMon {
        DbMon {
            cfg,
            cyc: 0,
            last_t: -1,
            prev_clk: None,
            in_reset: true,
            snap: None,
            last_core: None,
            samples: Vec::new(),
            parsed_upto: 0,
            cw: BTreeMap::new(),
            page: 0,
            mr0: 0x08,
            snooped: false,
            pd: false,
            wins: Vec::new(),
            nt_at: Vec::new(),
            train: false,
            xors: Vec::new(),
            fb: None,
            start_bad: [[false; 2]; 2],
            findings: Vec::new(),
            checks: 0,
            core_prev: [u64::MAX; 3],
            del_prev: u64::MAX,
            pending: Default::default(),
        }
    }
    pub fn checks(&self) -> u64 {
        self.checks
    }
    pub fn take_findings(&mut self) -> Vec<crate::rule::Finding<DbRule>> {
        std::mem::take(&mut self.findings)
    }
    fn v(&mut self, rule: DbRule, t: i64, msg: String) {
        self.findings.push(crate::rule::Finding { rule, t_ps: t, msg });
    }
    fn rwp(&self, page: u8, mra: u8) -> u8 {
        *self.cw.get(&(page, mra)).unwrap_or(&0)
    }

    pub fn observe(&mut self, t: i64, p: &DbIn, core: &DbOut, delayed: &DbOut) {
        if t > self.last_t {
            if let (Some((te, _)), Some(c)) = (self.snap.take(), self.last_core) {
                self.settle(te, &c);
            }
            self.last_t = t;
        }
        self.track_delay(t, core, delayed);
        self.last_core = Some(*core);
        let rst = p.brst_n.level() != Some(true);
        if rst {
            if !self.in_reset {
                *self = DbMon { findings: std::mem::take(&mut self.findings), checks: self.checks, ..DbMon::new(self.cfg) };
            }
            self.prev_clk = p.bck.level();
            return;
        }
        if self.in_reset {
            self.in_reset = false;
            if p.bcom.unk & 7 == 0 {
                self.train = p.bcom.val & 7 == 1;
            }
            self.fb = if self.train { Some(true) } else { None };
        }
        let lvl = p.bck.level();
        if let (Some(false), Some(true)) = (self.prev_clk, lvl) {
            self.cyc += 1;
            let bcs = p.bcs_n.val & 1 == 1;
            let bcom = (p.bcom.val & 7) as u8;
            if self.train {
                self.xors.push((bcom.count_ones() % 2 == 1) ^ bcs);
                if self.xors.len() == 4 {
                    let s = &self.xors;
                    self.fb = Some((s[0] || !s[1]) || (s[2] || !s[3]));
                    self.xors.clear();
                }
            } else {
                self.samples.push((self.cyc, bcs, bcom));
                self.parse(t);
            }
            self.snap = Some((t, self.cyc));
        }
        if lvl.is_some() {
            self.prev_clk = lvl;
        }
    }

    pub fn finish(&mut self, t: i64) {
        let (_, max) = self.cfg.tpdm_ps();
        if let Some(&f) = self.pending.front()
            && t - f > max
        {
            self.v(DbRule::O7, t, "a host-side window edge never reached the delayed output".to_string());
        }
    }

    fn track_delay(&mut self, t: i64, core: &DbOut, del: &DbOut) {
        let (min, max) = self.cfg.tpdm_ps();
        let k = |o: &DbOut| u64::from(o.host_oe[0]) | u64::from(o.host_oe[1]) << 1;
        let (c, d) = (k(core), k(del));
        if self.core_prev[0] == u64::MAX {
            self.core_prev[0] = c;
            self.del_prev = d;
            return;
        }
        if c != self.core_prev[0] {
            self.core_prev[0] = c;
            self.pending.push_back(t);
        }
        if d != self.del_prev {
            self.del_prev = d;
            match self.pending.pop_front() {
                None => self.v(DbRule::O7, t, "host-side output changed with no window edge".to_string()),
                Some(t0) => {
                    if t - t0 < min || t - t0 > max {
                        self.v(DbRule::O7, t, format!("tPDM_RD {} ps outside [{min}, {max}]", t - t0));
                    }
                }
            }
        }
    }

    /// Decode the BCOM samples independently of the model: a pure scan over `samples` from the last unparsed command.
    fn parse(&mut self, t: i64) {
        loop {
            let s = &self.samples;
            let i = self.parsed_upto;
            if i >= s.len() {
                return;
            }
            let (cy, bcs, c) = s[i];
            if bcs {
                self.parsed_upto += 1;
                continue;
            }
            let n = crate::db::data_cycles(c) as usize;
            if c == code::NOP {
                self.parsed_upto += 1;
                self.pd = false;
                self.apply(t, Cmd::Nop);
                continue;
            }
            if c == code::RFU {
                self.parsed_upto += 1;
                continue;
            }
            if i + n >= s.len() {
                return; // sequence not complete yet
            }
            let nt = c == code::WR && !s[i + 1].1;
            let data: Vec<u8> = s[i + 1..=i + n].iter().map(|x| x.2).collect();
            if nt {
                self.parsed_upto += 2;
                self.apply(t, Cmd::Wr { cmd: cy, rank: 0, bit: false, nt: true });
                continue;
            }
            if s[i + 1..=i + n].iter().any(|x| !x.1) {
                // a command inside the data cycles: skip the broken sequence (the host-side rule I1 reports it)
                self.parsed_upto += 1;
                continue;
            }
            self.parsed_upto += n + 1;
            let cmd = match c {
                code::MRW => Cmd::Mrw {
                    cw: data[0] & 1 == 1,
                    mra: ((data[1] & 3) << 6) | ((data[2] & 7) << 3) | (data[3] & 7),
                    op: ((data[4] & 3) << 6) | ((data[5] & 7) << 3) | (data[6] & 7),
                },
                code::WR => Cmd::Wr { cmd: cy, rank: u8::from(data[0] & 2 != 0), bit: data[0] & 1 == 1, nt: false },
                code::RD => Cmd::Rd { cmd: cy, rank: u8::from(data[0] & 2 != 0), bit: data[0] & 1 == 1 },
                code::PDE => Cmd::Pde,
                _ => continue,
            };
            self.apply(t, cmd);
        }
    }

    fn apply(&mut self, _t: i64, c: Cmd) {
        let tck = self.cfg.tck_ps;
        match c {
            Cmd::Mrw { cw, mra, op } => {
                if cw {
                    if mra == 0xDF {
                        self.page = op;
                    }
                    let pg = if mra >= 0xE0 { self.page } else { 0 };
                    self.cw.insert((pg, mra), op);
                } else if mra == 0 {
                    self.mr0 = op;
                    self.snooped = true;
                }
            }
            Cmd::Wr { cmd, rank, bit, nt } => {
                if nt {
                    self.nt_at.push(cmd + 1);
                    return;
                }
                let second = cmd + 1;
                let ui = burst_ui(self.mr0 & 3, bit);
                for nib in 0..2usize {
                    let dwl = self.rwp(rank, 0xE1);
                    let ext = i64::from(if nib == 0 { dwl & 0xf } else { dwl >> 4 });
                    let frac = i64::from(self.rwp(rank, if nib == 0 { 0xE8 } else { 0xE9 }) & 0x3f) * tck / 64;
                    let first = second + (cl_ref(self.mr0) - 2) + ext - BCOML;
                    self.wins.push((first - PRE, first + ui / 2 + POST, nib, true, frac));
                }
            }
            Cmd::Rd { cmd, rank, bit } => {
                let second = cmd + 1;
                let ui = burst_ui(self.mr0 & 3, bit);
                for nib in 0..2usize {
                    let mre = self.rwp(rank, 0xE0);
                    let ext = i64::from(if nib == 0 { mre & 0xf } else { mre >> 4 });
                    let frac = i64::from(self.rwp(rank, if nib == 0 { 0xE2 } else { 0xE3 }) & 0x3f) * tck / 64;
                    let first = second + cl_ref(self.mr0) + ext - BCOML;
                    self.wins.push((first - PRE, first + ui / 2 + POST, nib, false, frac));
                }
            }
            Cmd::Pde => self.pd = true,
            Cmd::Nop => {}
        }
    }

    fn settle(&mut self, te: i64, core: &DbOut) {
        self.checks += 1;
        let k = self.cyc;
        if self.train {
            if let Some(f) = self.fb
                && core.dq_fb != Some(f)
            {
                self.v(DbRule::O6, te, format!("training DQ {:?} expected {f}", core.dq_fb));
            }
            return;
        }
        if core.pd != self.pd {
            self.v(DbRule::O5, te, format!("power-down state {} expected {}", core.pd, self.pd));
        }
        let nt = self.nt_at.contains(&k);
        if core.nt_term != nt {
            self.v(DbRule::O4, te, format!("non-target termination {} expected {nt}", core.nt_term));
        }
        for nib in 0..2usize {
            for side_write in [true, false] {
                let on = self.wins.iter().any(|w| w.2 == nib && w.3 == side_write && k >= w.0 && k < w.1) && !self.pd;
                let obs = if side_write { core.dram_oe[nib] } else { core.host_oe[nib] };
                let key = usize::from(side_write);
                if on == obs {
                    if !on {
                        self.start_bad[nib][key] = false;
                    }
                    continue;
                }
                let at_start = self.wins.iter().any(|w| w.2 == nib && w.3 == side_write && (k == w.0 || k + 1 == w.0));
                let near = self.wins.iter().any(|w| w.2 == nib && w.3 == side_write && (k - w.0).abs() <= 40);
                let rule = if self.pd && obs {
                    DbRule::O5
                } else if self.snooped && (near || self.start_bad[nib][key]) {
                    DbRule::O8
                } else if at_start || self.start_bad[nib][key] {
                    if side_write { DbRule::O1 } else { DbRule::O2 }
                } else {
                    DbRule::O3
                };
                if at_start {
                    self.start_bad[nib][key] = true;
                }
                self.v(rule, te, format!("nibble {nib} {} window: driver {obs}, expected {on} at cycle {k}", if side_write { "write" } else { "read" }));
            }
            // fractional delay words
            for (w, got, kind) in [(true, core.frac_wr_ps[nib], 0), (false, core.frac_rd_ps[nib], 1)] {
                if let Some(e) = self.wins.iter().rev().find(|x| x.2 == nib && x.3 == w && k >= x.0 && k < x.1).map(|x| x.4)
                    && got != e
                {
                    let rule = if w { DbRule::O1 } else { DbRule::O2 };
                    let _ = kind;
                    self.v(rule, te, format!("nibble {nib} fractional delay {got} ps expected {e}"));
                }
            }
        }
        self.wins.retain(|w| w.1 + 8 > k);
    }
}

// ------------------------------------------------------------------ scenarios
pub struct DbCase {
    pub name: String,
    pub host: DbHost,
    pub cfg: DbCfg,
    pub expect: Option<DbRule>,
}

fn base(tck: i64) -> DbHost {
    let mut h = DbHost::new(tck);
    h.reset(0b111, 20);
    h
}

fn mrw_sp(h: &mut DbHost, cw: bool, mra: u8, op: u8) {
    h.mrw(cw, mra, op);
    h.idle(4);
}

/// `kind`: "neg" / "limit" for the `I*` rules, "fault" / "clean" for the `O*` rules.
pub fn build(rule: DbRule, kind: &str, tck: i64) -> Option<DbCase> {
    let id = rule.id();
    let is_o = id.starts_with("DB-O");
    if is_o && !matches!(kind, "fault" | "clean") || !is_o && !matches!(kind, "neg" | "limit") {
        return None;
    }
    let neg = kind == "neg";
    let cfg0 = DbCfg::new(tck);
    let mk = |h: DbHost, fault: Option<DbFault>, exp: Option<DbRule>| {
        let mut cfg = cfg0;
        cfg.fault = fault;
        DbCase { name: format!("{id}_{kind}"), host: h, cfg, expect: exp }
    };
    let fault = if kind == "fault" { DbFault::ALL.iter().find(|f| f.2 == rule).map(|f| f.0) } else { None };
    let oexp = if kind == "fault" { Some(rule) } else { None };
    let mut h = base(tck);
    let c = match rule {
        DbRule::I1 => {
            // an MRW command, then a command inside its seven data cycles (neg) / after them (limit)
            h.cycle(true, code::MRW);
            let data = if neg { 2 } else { 7 };
            for _ in 0..data {
                h.cycle(false, 0);
            }
            h.cycle(true, code::NOP);
            h.idle(20);
            mk(h, None, neg.then_some(rule))
        }
        DbRule::I2 => {
            h.cycle(true, if neg { code::RFU } else { code::NOP });
            h.idle(20);
            mk(h, None, neg.then_some(rule))
        }
        DbRule::I3 => {
            h.command(code::WR, &[if neg { 0b100 } else { 0b000 }]);
            h.idle(30);
            mk(h, None, neg.then_some(rule))
        }
        DbRule::I4 => {
            if neg {
                h.cycle_x(code::NOP);
            } else {
                h.cycle(true, code::NOP);
            }
            h.idle(20);
            mk(h, None, neg.then_some(rule))
        }
        DbRule::I5 => {
            h.pde();
            h.idle(6);
            h.cycle(true, if neg { code::WR } else { code::NOP });
            if neg {
                h.cycle(false, 0);
            }
            h.idle(20);
            mk(h, None, neg.then_some(rule))
        }
        DbRule::O5 => {
            // a read followed at once by power-down entry: the window that was queued must not open
            h.rd(0, true);
            h.pde();
            h.idle(60);
            h.cycle(true, code::NOP);
            h.idle(40);
            mk(h, fault, oexp)
        }
        DbRule::O1 | DbRule::O3 | DbRule::O4 | DbRule::O7 => {
            h.wr(0, true);
            h.idle(60);
            h.wr(1, false);
            if rule == DbRule::O4 {
                h.cycle(true, code::WR);
                h.cycle(true, code::WR);
                h.idle(40);
            }
            h.rd(0, true);
            h.idle(60);
            if rule == DbRule::O5 {
                h.pde();
                h.idle(40);
                h.cycle(true, code::NOP);
                h.idle(20);
            }
            h.idle(20);
            mk(h, fault, oexp)
        }
        DbRule::O2 | DbRule::O8 => {
            if rule == DbRule::O8 {
                mrw_sp(&mut h, false, 0x00, 0x14); // MR0: CL 32 (snooped)
            } else {
                mrw_sp(&mut h, true, 0xDF, 0x01); // page 1: rank 1 words
                mrw_sp(&mut h, true, 0xE0, 0x21); // PG[1]RWE0: extra cycles lower 1 / upper 2
                mrw_sp(&mut h, true, 0xE2, 0x10); // PG[1]RWE2 fraction 16/64 tCK
                mrw_sp(&mut h, true, 0xDF, 0x00);
            }
            h.rd(if rule == DbRule::O2 { 1 } else { 0 }, true);
            h.idle(80);
            h.wr(0, true);
            h.idle(80);
            mk(h, fault, oexp)
        }
        DbRule::O6 => {
            let mut t = DbHost::new(tck);
            t.reset(0b001, 4);
            for (bcs, v) in [(true, 0u8), (false, 1), (true, 0), (false, 1), (false, 3), (true, 2), (false, 4), (true, 5), (true, 1), (false, 0), (true, 0), (false, 6)] {
                t.cycle(!bcs, v);
            }
            t.idle(20);
            mk(t, fault, oexp)
        }
    };
    Some(c)
}

