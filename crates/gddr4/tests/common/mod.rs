// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Pin-level test bench for the GDDR4 device: a clock, a per-cycle command / address driver, scheduled raw pin events and write-data
//! drivers, all fed to `Device::eval` in time order. Used by the KAT, CHK and scenario tests.
#![allow(dead_code)]

use gddr4::{
    Bits, CaFrame, Cmd, Config, Density, Device, Options, Page, PinsIn, PinsOut, Rule, Timings,
    Violation,
};
use std::collections::BTreeMap;

pub type PinFn = Box<dyn FnOnce(&mut PinsIn)>;

/// What the controller drives into one clock cycle.
#[derive(Clone, Copy, Debug)]
pub struct CycleDrive {
    pub cs: bool,
    pub ras: bool,
    pub cas: bool,
    pub we: bool,
    pub a: Bits,
    pub cke_hi: bool,
}

impl CycleDrive {
    pub fn nop() -> CycleDrive {
        CycleDrive {
            cs: false,
            ras: true,
            cas: true,
            we: true,
            a: Bits::known(0),
            cke_hi: false,
        }
    }
    pub fn des() -> CycleDrive {
        CycleDrive {
            cs: true,
            ..CycleDrive::nop()
        }
    }
    pub fn first(f: &CaFrame) -> CycleDrive {
        let (cs, ras, cas, we) = f.cmd.pins();
        CycleDrive {
            cs,
            ras,
            cas,
            we,
            a: Bits::known(f.pins1() as u32),
            cke_hi: false,
        }
    }
    pub fn second(f: &CaFrame) -> CycleDrive {
        CycleDrive {
            a: Bits::known(f.pins2() as u32),
            ..CycleDrive::nop()
        }
    }
}

/// A write data drive: WDQS edges, DQ / DM / flag changes (times in ps, signed so a test can nudge them).
#[derive(Clone, Debug)]
pub struct WriteDrive {
    /// (time, level) per lane
    pub wdqs: [Vec<(i64, bool)>; 4],
    pub dq: Vec<(i64, Bits)>,
    pub dm: Vec<(i64, Bits)>,
    pub rdqs: Vec<(i64, Bits)>,
}

pub struct Bench {
    pub dev: Device,
    pub p: PinsIn,
    pub tck: u64,
    /// Clock high time (ps), default tck / 2.
    pub hi: u64,
    pub base: u64,
    pub cl: u32,
    pub wl: u32,
    pub wr: u32,
    pub wpre: u32,
    cycles: BTreeMap<u64, CycleDrive>,
    events: BTreeMap<(u64, u64), PinFn>,
    seq: u64,
    next_cycle: u64,
    phase: u8,
    pub now: u64,
    pub log: Vec<(u64, PinsOut)>,
    pub viol: Vec<Violation>,
    pub keep_log: bool,
    /// MF high: the pins are driven mirrored (Table 26).
    pub mirror: bool,
}

pub fn cfg(bin: &str, tck: u32) -> Config {
    let mut c = Config::new(Density::Gb1, Page::Kb2, bin, tck).unwrap();
    c.opt = Options::fast_init(2_000_000, 2_000_000);
    c
}

pub fn cfg_with(density: Density, page: Page, bin: &str, tck: u32) -> Config {
    let mut c = Config::new(density, page, bin, tck).unwrap();
    c.opt = Options::fast_init(2_000_000, 2_000_000);
    c
}

/// Default mode register values of a bench (CL 21, WL 3, WR 16, preamble 1) for GDDR4-3200.
pub struct Modes {
    pub cl: u32,
    pub wl: u32,
    pub wr: u32,
    pub wpre: u32,
    pub dq_term: u16,
    pub rdbi: bool,
    pub wdbi: bool,
    pub dbi_ac: bool,
    pub term: u8,
}

impl Modes {
    pub fn new(cl: u32, wl: u32, wr: u32) -> Modes {
        Modes {
            cl,
            wl,
            wr,
            wpre: 1,
            dq_term: 2,
            rdbi: false,
            wdbi: false,
            dbi_ac: false,
            term: 0,
        }
    }
}

/// The CL / WL / WR a bin needs at its minimum clock period (what a controller programs).
pub fn modes_for(bin: &str, tck: u32) -> Modes {
    let tw = (10000u32).div_ceil(tck);
    let wr = [6, 8, 10, 12, 14, 16, 18, 20]
        .into_iter()
        .find(|w| *w >= tw)
        .unwrap();
    let cl = gddr4::timing::cl_min(13000, tck as u64);
    let _ = bin;
    Modes::new(cl, 3, wr)
}

impl Bench {
    pub fn new(cfg: Config, base: u64) -> Bench {
        let tck = cfg.tck_ps as u64;
        let dev = Device::new(cfg);
        Bench {
            dev,
            p: PinsIn::default(),
            tck,
            hi: tck / 2,
            base,
            cl: 0,
            wl: 0,
            wr: 0,
            wpre: 1,
            cycles: BTreeMap::new(),
            events: BTreeMap::new(),
            seq: 0,
            next_cycle: 0,
            phase: 0,
            now: 0,
            log: Vec::new(),
            viol: Vec::new(),
            keep_log: true,
            mirror: false,
        }
    }

    pub fn rise(&self, n: u64) -> u64 {
        self.base.wrapping_add(n.wrapping_mul(self.tck))
    }
    pub fn fall(&self, n: u64) -> u64 {
        self.rise(n) + self.hi
    }

    /// Change the clock period from the next rising edge on (re-anchors the timeline at the last rising edge).
    pub fn set_period(&mut self, new: u64) {
        let n = self.next_cycle;
        assert!(self.phase == 0 && n > 0);
        let prev = self.rise(n - 1);
        self.tck = new;
        self.hi = new / 2;
        self.base = prev.wrapping_sub((n - 1).wrapping_mul(new));
    }

    /// Schedule a pin change at time `t` (ps).
    pub fn at(&mut self, t: u64, f: impl FnOnce(&mut PinsIn) + 'static) {
        self.seq += 1;
        self.events.insert((t, self.seq), Box::new(f));
    }

    /// Drive cycle `n` (what the pins carry at its rising edge).
    pub fn drive(&mut self, n: u64, d: CycleDrive) {
        self.cycles.insert(n, d);
    }

    pub fn drive_at(&self, n: u64) -> Option<CycleDrive> {
        self.cycles.get(&n).copied()
    }

    /// A command registered at the rising edge of cycle `n`; cycle n + 1 carries the second address cycle (unless something else is driven there).
    pub fn cmd(&mut self, n: u64, f: CaFrame) {
        self.cycles.insert(n, CycleDrive::first(&f));
        if f.cmd.two_cycle() {
            self.cycles
                .entry(n + 1)
                .or_insert_with(|| CycleDrive::second(&f));
            // an earlier default NOP at n+1 is replaced by the second cycle's address
            if let Some(d) = self.cycles.get_mut(&(n + 1))
                && d.ras
                && d.cas
                && d.we
                && !d.cs
            {
                d.a = Bits::known(f.pins2() as u32);
            }
        }
    }

    pub fn act(&mut self, n: u64, bank: u8, row: u32) {
        self.cmd(n, CaFrame::new(Cmd::Act, bank, row as u16));
    }
    pub fn rd(&mut self, n: u64, bank: u8, col: u32, ap: bool) {
        self.cmd(n, CaFrame::new(Cmd::Rd, bank, col_to_a(col, ap)));
    }
    pub fn wr_cmd(&mut self, n: u64, bank: u8, col: u32, ap: bool) {
        self.cmd(n, CaFrame::new(Cmd::Wr, bank, col_to_a(col, ap)));
    }
    pub fn pre(&mut self, n: u64, bank: u8) {
        self.cmd(n, CaFrame::new(Cmd::Pre, bank, 0));
    }
    pub fn pre_all(&mut self, n: u64) {
        self.cmd(n, CaFrame::new(Cmd::Pre, 0, 1 << 8));
    }
    pub fn aref(&mut self, n: u64) {
        self.cmd(n, CaFrame::new(Cmd::Aref, 0, 0));
    }
    pub fn mrs(&mut self, n: u64, reg: u8, op: u16) {
        self.cmd(n, CaFrame::new(Cmd::Mrs, reg, op));
    }
    pub fn dtd(&mut self, n: u64) {
        self.cmd(n, CaFrame::new(Cmd::Dtd, 0, 0));
    }
    pub fn cke(&mut self, n: u64, hi: bool) {
        let d = self.cycles.entry(n).or_insert_with(CycleDrive::nop);
        d.cke_hi = hi;
    }

    fn apply_cycle(&mut self, n: u64) {
        let d = self.cycles.get(&n).copied().unwrap_or_else(CycleDrive::nop);
        if self.mirror {
            // Table 26, MF high: RAS# on the RFM ball, CAS# on the CS# ball, WE# on the CKE# ball, CS# on the CAS# ball, CKE# on the WE# ball,
            // and the address pin pairs swapped
            self.p.rfm = Bits::bit(d.ras);
            self.p.cs_n = Bits::bit(d.cas);
            self.p.cke_n = Bits::bit(d.we);
            self.p.cas_n = Bits::bit(d.cs);
            self.p.we_n = Bits::bit(d.cke_hi);
            let v = d.a.val;
            self.p.a = Bits::new(
                ((v & 0xf) << 4) | ((v >> 4) & 0xf),
                ((d.a.unk & 0xf) << 4) | ((d.a.unk >> 4) & 0xf),
            );
            self.p.mf = Bits::known(1);
        } else {
            self.p.cs_n = Bits::bit(d.cs);
            self.p.ras_n = Bits::bit(d.ras);
            self.p.cas_n = Bits::bit(d.cas);
            self.p.we_n = Bits::bit(d.we);
            self.p.a = d.a;
            self.p.cke_n = Bits::bit(d.cke_hi);
        }
    }

    /// Run the simulation up to and including time `t_end`.
    pub fn run_until(&mut self, t_end: u64) {
        loop {
            let n = self.next_cycle;
            let (t_clk, ph) = match self.phase {
                0 => (self.rise(n).saturating_sub(self.tck / 4), 0u8),
                1 => (self.rise(n), 1),
                _ => (self.fall(n), 2),
            };
            let next_ev = self.events.keys().next().copied();
            let (t, is_ev) = match next_ev {
                Some((te, _)) if te <= t_clk => (te, true),
                _ => (t_clk, false),
            };
            if t > t_end {
                break;
            }
            self.now = t.max(self.now);
            if is_ev {
                let key = *self.events.keys().next().unwrap();
                let f = self.events.remove(&key).unwrap();
                f(&mut self.p);
            } else {
                match ph {
                    0 => self.apply_cycle(n),
                    1 => {
                        self.p.ck = Bits::known(1);
                        self.p.ck_n = Bits::known(0);
                    }
                    _ => {
                        self.p.ck = Bits::known(0);
                        self.p.ck_n = Bits::known(1);
                    }
                }
                self.phase += 1;
                if self.phase == 3 {
                    self.phase = 0;
                    self.next_cycle += 1;
                }
            }
            let out = self.dev.eval(self.now, &self.p);
            if self.keep_log {
                self.log.push((self.now, out));
            }
            let v = self.dev.take_violations();
            self.viol.extend(v);
        }
        self.now = self.now.max(t_end);
    }

    /// Run through the end of cycle `n` (its falling edge).
    pub fn run_cycles(&mut self, n: u64) {
        let t = self.fall(n);
        self.run_until(t);
    }

    /// Time of the clock edge `h` half clocks after the rising edge of cycle `n` (negative `h` = before it).
    pub fn edge_t(&self, n: u64, h: i64) -> u64 {
        if h % 2 == 0 {
            self.rise((n as i64 + h / 2) as u64)
        } else {
            self.fall((n as i64 + (h - 1) / 2) as u64)
        }
    }

    /// The outputs after the evaluation at the edge `h` half clocks after cycle `n`.
    pub fn out_edge(&self, n: u64, h: i64) -> PinsOut {
        self.out_at(self.edge_t(n, h))
    }

    pub fn out_at(&self, t: u64) -> PinsOut {
        self.log
            .iter()
            .rev()
            .find(|(lt, _)| *lt <= t)
            .map(|(_, o)| *o)
            .unwrap_or_default()
    }

    pub fn rules(&self) -> Vec<Rule> {
        let mut r: Vec<Rule> = self.viol.iter().map(|v| v.rule).collect();
        r.sort();
        r.dedup();
        r
    }

    pub fn has(&self, r: Rule) -> bool {
        self.viol.iter().any(|v| v.rule == r)
    }

    pub fn only(&self, r: Rule) -> bool {
        !self.viol.is_empty() && self.viol.iter().all(|v| v.rule == r)
    }

    pub fn clear(&mut self) {
        self.viol.clear();
    }

    pub fn report(&self) -> String {
        self.viol
            .iter()
            .map(|v| v.to_string())
            .collect::<Vec<_>>()
            .join("\n")
    }

    // ----------------------------------------------------------------------------------------------------------------------------
    // initialization (s3)
    // ----------------------------------------------------------------------------------------------------------------------------
    /// Power-up up to the end of the 200 us wait: the clock runs, RESET is low for `reset_ps`, CKE# / A0 carry the termination code
    /// (`cke_hi`, `a0`: Table 1) from the start until tATH after RESET rises, then CKE# is low. Returns (release time ps, first cycle at
    /// which the wait is over).
    pub fn power_up(
        &mut self,
        reset_ps: u64,
        cke_ps: u64,
        tats: u64,
        tath: u64,
        cke_hi: bool,
        a0: bool,
    ) -> (u64, u64) {
        let tck = self.tck;
        let t_release = self.base + reset_ps;
        let c_hold_end = (t_release + tath - self.base) / tck + 2;
        for c in 0..c_hold_end {
            self.drive(
                c,
                CycleDrive {
                    cke_hi,
                    a: Bits::known(a0 as u32),
                    ..CycleDrive::nop()
                },
            );
        }
        self.at(t_release, |p| p.reset = Bits::known(1));
        let wait_end = t_release - tats + cke_ps;
        (t_release, (wait_end - self.base) / tck + 2)
    }

    /// Power-up and the 14-step initialization. Returns the first free cycle number. `m` are the register values.
    pub fn init(&mut self, m: &Modes) -> u64 {
        self.cl = m.cl;
        self.wl = m.wl;
        self.wr = m.wr;
        self.wpre = m.wpre;
        // CKE# and A0 for the requested termination (Table 1): 0 = 60 ohm (L, H), 1 = 120 (H, H), 2 = 240 (H, L)
        let (cke_hi, a0) = match m.term {
            0 => (false, true),
            1 => (true, true),
            _ => (true, false),
        };
        let (_, first_cycle) = self.power_up(2_000_000, 2_000_000, 10_000, 10_000, cke_hi, a0);
        let mut c = first_cycle + 4;
        self.pre_all(c);
        c += 2 + self.dev.timings().trp as u64 + 2;
        let ops = [
            (0u8, gddr4::mr::mr_opcode(m.cl, m.wl, m.wr, false)),
            (
                1u8,
                gddr4::mr::emr_opcode(m.wpre, m.dq_term, true, m.rdbi, m.wdbi, m.dbi_ac),
            ),
            (2u8, 0u16),
            (3u8, 0u16),
        ];
        let tmrd = self.dev.timings().tmrd as u64;
        for (reg, op) in ops {
            self.mrs(c, reg, op);
            c += 2 + tmrd;
        }
        self.aref(c);
        c += 2 + self.dev.timings().trfc as u64 + 2;
        self.aref(c);
        c += 2 + self.dev.timings().trfc as u64 + 2;
        c += self.dev.timings().tdl as u64 + 4;
        self.run_cycles(c);
        c + 1
    }
}

impl WriteDrive {
    /// The standard write drive: preamble of `wpre` cycles, 8 beats centred on the WDQS edges, postamble. `d0` is the nominal time (ps) of the
    /// first WDQS rising edge.
    pub fn new(
        d0: u64,
        tck: u64,
        wpre: u32,
        data: &[u32; 8],
        dm: &[u8; 8],
        flags: Option<&[u8; 8]>,
    ) -> WriteDrive {
        let d0 = d0 as i64;
        let t = tck as i64;
        let mut w = WriteDrive {
            wdqs: Default::default(),
            dq: Vec::new(),
            dm: Vec::new(),
            rdqs: Vec::new(),
        };
        let mut edges: Vec<(i64, bool)> = Vec::new();
        // idle high before: the first falling edge of the preamble
        for j in (1..=wpre as i64).rev() {
            edges.push((d0 - (2 * j - 1) * t / 2, false));
            edges.push((d0 - (j - 1) * t, true));
        }
        // the last "rise" above is D0 itself (j = 1); beats 1..7 alternate falling / rising
        for k in 1..8i64 {
            edges.push((d0 + k * t / 2, k % 2 == 0));
        }
        // postamble rising edge after beat 7 (falling)
        edges.push((d0 + 7 * t / 2 + t / 2, true));
        for lane in 0..4 {
            w.wdqs[lane] = edges.clone();
        }
        let setup = t / 4;
        for k in 0..8usize {
            let te = d0 + k as i64 * t / 2 - setup;
            w.dq.push((te, Bits::known(data[k])));
            w.dm.push((te, Bits::known(dm[k] as u32 & 0xf)));
            if let Some(f) = flags {
                w.rdqs.push((te, Bits::known(f[k] as u32 & 0xf)));
            }
        }
        w
    }
}

impl Bench {
    /// Schedule a write drive: WDQS levels (initial high at t = 0 of the drive), DQ, DM and the DBI flags.
    pub fn schedule_write(&mut self, w: &WriteDrive) {
        for lane in 0..4usize {
            for &(t, lv) in &w.wdqs[lane] {
                self.at(t as u64, move |p| {
                    let mut b = p.wdqs;
                    b.val = (b.val & !(1 << lane)) | ((lv as u32) << lane);
                    b.unk &= !(1 << lane);
                    p.wdqs = b;
                });
            }
        }
        for &(t, v) in &w.dq {
            self.at(t as u64, move |p| p.dq = v);
        }
        for &(t, v) in &w.dm {
            self.at(t as u64, move |p| p.dm = v);
        }
        for &(t, v) in &w.rdqs {
            self.at(t as u64, move |p| p.rdqs = v);
        }
    }

    /// WDQS idle high, DQ / DM known zero, from time `t`.
    pub fn idle_write_pins(&mut self, t: u64) {
        self.at(t, |p| {
            p.wdqs = Bits::known(0xf);
            p.dq = Bits::known(0);
            p.dm = Bits::known(0);
            p.rdqs = Bits::known(0);
        });
    }

    /// WRITE command at cycle `n` with the standard drive; returns the drive for further tweaking before `schedule_write`.
    pub fn write(&mut self, n: u64, bank: u8, col: u32, ap: bool, data: &[u32; 8]) {
        self.wr_cmd(n, bank, col, ap);
        let d0 = self.rise(n) + self.wl as u64 * self.tck;
        let w = WriteDrive::new(d0, self.tck, self.wpre, data, &[0; 8], None);
        self.schedule_write(&w);
    }
}

pub fn ready() -> (Bench, u64) {
    ready_bin("GDDR4-3200", 625)
}

pub fn ready_bin(bin: &str, tck: u32) -> (Bench, u64) {
    let mut b = Bench::new(cfg(bin, tck), 10_000);
    b.keep_log = false;
    let m = modes_for(bin, tck);
    let c = b.init(&m);
    assert!(b.viol.is_empty(), "init: {}", b.report());
    assert!(b.dev.init_done());
    let now = b.now;
    b.idle_write_pins(now);
    (b, c + 2)
}

pub fn tm(b: &Bench) -> Timings {
    b.dev.timings().clone()
}

pub fn cy(base: u64, d: i64) -> u64 {
    (base as i64 + d) as u64
}

pub const DATA: [u32; 8] = [
    0x1111_1111,
    0x2222_2222,
    0x3333_3333,
    0x4444_4444,
    0x5555_5555,
    0x6666_6666,
    0x7777_7777,
    0x8888_8888,
];

/// At the limit nothing is reported; one clock under it exactly `rule` is.
pub fn bnd(rule: Rule, f: impl Fn(i64) -> Bench) {
    let b = f(0);
    assert!(b.viol.is_empty(), "{:?} at the limit: {}", rule, b.report());
    let b = f(-1);
    assert!(
        b.only(rule),
        "{:?} one clock under the limit: {}",
        rule,
        if b.viol.is_empty() {
            "nothing reported".to_string()
        } else {
            b.report()
        }
    );
}

/// A maximum limit: at the limit nothing is reported; one clock over it exactly `rule` is.
pub fn bnd_max(rule: Rule, f: impl Fn(i64) -> Bench) {
    let b = f(0);
    assert!(b.viol.is_empty(), "{:?} at the limit: {}", rule, b.report());
    let b = f(1);
    assert!(
        b.only(rule),
        "{:?} one clock over the limit: {}",
        rule,
        if b.viol.is_empty() {
            "nothing reported".to_string()
        } else {
            b.report()
        }
    );
}

/// Like `bnd` but the violation also corrupts data (overlapping bursts): the rule is reported, other data-path reports are allowed.
pub fn bnd_has(rule: Rule, f: impl Fn(i64) -> Bench) {
    let b = f(0);
    assert!(b.viol.is_empty(), "{:?} at the limit: {}", rule, b.report());
    let b = f(-1);
    assert!(
        b.has(rule),
        "{:?} one clock under the limit: {}",
        rule,
        if b.viol.is_empty() {
            "nothing reported".to_string()
        } else {
            b.report()
        }
    );
}

/// A bench with the output log on (read data tests), initialised with `m`.
pub fn ready_modes(bin: &str, tck: u32, m: &Modes) -> (Bench, u64) {
    let mut b = Bench::new(cfg(bin, tck), 10_000);
    let c = b.init(m);
    assert!(b.viol.is_empty(), "init: {}", b.report());
    let now = b.now;
    b.idle_write_pins(now);
    (b, c + 2)
}

/// The A12:A0 value of a column command: column bits 7:0 on A7:A0, column bit 8 on A9, bit 9 on A10, auto precharge on A8.
pub fn col_to_a(col: u32, ap: bool) -> u16 {
    (col & 0xff) as u16
        | (ap as u16) << 8
        | ((col >> 8 & 1) as u16) << 9
        | ((col >> 9 & 1) as u16) << 10
}
