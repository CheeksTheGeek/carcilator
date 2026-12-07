// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Pin-level test bench for the LPDDR6 model: drives CK / WCK / CS / CA / DQ per quarter clock (one WCK edge) and records every violation and every read beat.
#![allow(dead_code)]

use lpddr6::command::encode;
use lpddr6::{Bits, Cmd, Config, Device, Options, PinsIn, Rule, Violation};
use std::collections::{BTreeMap, HashMap};

/// (tCK in ps, MR1 band) pairs used by the rule tests: three data rates in three latency regimes.
pub const RATES: [(u32, u8); 3] = [(2500, 1), (1252, 4), (628, 9)];

pub struct Tb {
    pub dev: Device,
    pub tck: u64,
    pub ui: u64,
    pub step: u64,
    rise: HashMap<u64, (Bits, Bits)>,
    fall: HashMap<u64, Bits>,
    dq: HashMap<u64, Bits>,
    wck: Vec<(u64, u64)>,
    cs_force: Vec<(u64, u64, bool)>,
    ck_stop: Vec<(u64, u64)>,
    reset_n: Vec<(u64, bool)>,
    x_ck: Vec<(u64, u64)>,
    pub viol: Vec<Violation>,
    pub reads: BTreeMap<u64, (Bits, u32)>,
    pub alert: BTreeMap<u64, bool>,
    pub band: u8,
    pub cur: u64,
    pub aon: bool,
    /// Picosecond-exact pin events (training tests): sorted by time, applied between the grid steps.
    ps_ev: Vec<(u64, PsEv)>,
    ps_pos: usize,
    dq_force: Option<Bits>,
    wck_force: Option<bool>,
    wck_x: bool,
    last_pins: PinsIn,
    /// Output of DQ on sub-channel 0, recorded whenever it changes: (ps, value, output-enable mask).
    pub outs: Vec<(u64, Bits, u32)>,
}

#[derive(Clone, Copy)]
pub enum PsEv {
    Dq(Option<Bits>),
    Wck(Option<bool>),
    WckX(bool),
}

impl Tb {
    pub fn raw(tck: u32, density: u16, opt: Options) -> Tb {
        let cfg = Config::new(tck, density, opt).unwrap();
        Tb {
            dev: Device::new(cfg),
            tck: tck as u64,
            ui: tck as u64 / 4,
            step: 0,
            rise: HashMap::new(),
            fall: HashMap::new(),
            dq: HashMap::new(),
            wck: Vec::new(),
            cs_force: Vec::new(),
            ck_stop: Vec::new(),
            reset_n: vec![(0, false), (20_000 / (tck as u64 / 4) + 1, true)],
            x_ck: Vec::new(),
            viol: Vec::new(),
            reads: BTreeMap::new(),
            alert: BTreeMap::new(),
            band: 0,
            cur: 0,
            aon: false,
            ps_ev: Vec::new(),
            ps_pos: 0,
            dq_force: None,
            wck_force: None,
            wck_x: false,
            last_pins: PinsIn::default(),
            outs: Vec::new(),
        }
    }

    pub fn opt() -> Options {
        Options { fast_init: Some((10_000, 10_000)), uninit: lpddr6::config::Uninit::Zero, ..Options::default() }
    }

    /// Boot: reset, first NOP (CK sync), tINIT5 wait, MR1 band write. `cur` is left on the first free even cycle.
    pub fn boot(tck: u32, band: u8, density: u16, opt: Options) -> Tb {
        Tb::boot_mode(tck, band, density, opt, true)
    }

    /// Boot with WCK always-on (`aon`: MR22 OP[5] and a CAS WS=1, so data commands carry WS=0) or in auto-sync-off mode.
    pub fn boot_mode(tck: u32, band: u8, density: u16, opt: Options, aon: bool) -> Tb {
        let mut t = Tb::raw(tck, density, opt);
        t.aon = aon;
        let c0 = (60_000 / t.tck + 2) & !1;
        t.cmd(c0, Cmd::Nop);
        let c1 = (c0 + 2 + 2_000_000 / t.tck + 4) & !1;
        t.mrw(c1, 1, band);
        t.band = band;
        t.cur = (c1 + 24) & !1;
        if aon {
            let m1 = c1 + 28;
            t.mrw(m1, 22, 0x20);
            t.cmd(m1 + 28, Cmd::Cas { ws: true, ws_off: false });
            t.cur = m1 + 36;
        }
        t.run_to(t.cur);
        let v = t.take();
        assert!(v.is_empty(), "boot violations: {v:?}");
        t
    }

    pub fn cmd(&mut self, cycle: u64, c: Cmd) {
        let f = encode(&c);
        self.rise.insert(cycle, (f.cs1, f.r1));
        self.fall.insert(cycle, f.f1);
        self.rise.insert(cycle + 1, (f.cs2, f.r2));
        self.fall.insert(cycle + 1, f.f2);
    }
    /// A raw command slot with CS high at both edges: a CBT PRBS word (R1 = bits [3:0], F1 [7:4], R2 [11:8], F2 [15:12]).
    pub fn pat(&mut self, cycle: u64, word: u16) {
        let r = |v: u16| Bits::known((v & 15) as u32);
        self.rise.insert(cycle, (Bits::known(1), r(word)));
        self.fall.insert(cycle, r(word >> 4));
        self.rise.insert(cycle + 1, (Bits::known(1), r(word >> 8)));
        self.fall.insert(cycle + 1, r(word >> 12));
    }
    pub fn mrw(&mut self, cycle: u64, ma: u8, op: u8) {
        self.cmd(cycle, Cmd::Mrw1 { ma, bc: false });
        self.cmd(cycle + 2, Cmd::Mrw2 { op });
    }
    pub fn act(&mut self, cycle: u64, bank: u8, row: u32) {
        self.cmd(cycle, Cmd::Act1 { row_hi: (row >> 11) as u8, bank, sc: 0 });
        self.cmd(cycle + 2, Cmd::Act2 { row_lo: (row & 0x7ff) as u16 });
    }
    pub fn wck_window(&mut self, from_cycle: u64, to_cycle: u64) {
        self.wck.push((from_cycle * 4, to_cycle * 4));
    }
    pub fn dq_beat(&mut self, t_ps: u64, v: Bits) {
        self.dq.insert(t_ps / self.ui, v);
    }
    pub fn force_cs(&mut self, from_ps: u64, to_ps: u64, level: bool) {
        self.cs_force.push((from_ps / self.ui, to_ps / self.ui, level));
    }
    pub fn stop_ck(&mut self, from_ps: u64, to_ps: u64) {
        self.ck_stop.push((from_ps / self.ui, to_ps / self.ui));
    }
    pub fn x_ck(&mut self, from_ps: u64, to_ps: u64) {
        self.x_ck.push((from_ps / self.ui, to_ps / self.ui));
    }
    pub fn x_cs(&mut self, cycle: u64) {
        self.rise.insert(cycle, (Bits::x(1), Bits::known(0)));
    }
    pub fn clear_reset(&mut self) {
        self.reset_n.clear();
    }
    pub fn reset_at(&mut self, t_ps: u64, level: bool) {
        self.reset_n.push((t_ps / self.ui, level));
        self.reset_n.sort();
    }

    /// Drive DQ to `v` (None = release to the default) from `t_ps` on.
    pub fn dq_at(&mut self, t_ps: u64, v: Option<Bits>) {
        self.ps_ev.push((t_ps, PsEv::Dq(v)));
        self.ps_ev.sort_by_key(|e| e.0);
    }
    /// Drive WCK_t to `level` (WCK_c complementary) from `t_ps` on (None = back to the burst windows).
    pub fn wck_at(&mut self, t_ps: u64, level: Option<bool>) {
        self.ps_ev.push((t_ps, PsEv::Wck(level)));
        self.ps_ev.sort_by_key(|e| e.0);
    }
    /// WCK_t / WCK_c unknown (X) from `t_ps` on while `x`.
    pub fn wck_x_at(&mut self, t_ps: u64, x: bool) {
        self.ps_ev.push((t_ps, PsEv::WckX(x)));
        self.ps_ev.sort_by_key(|e| e.0);
    }
    /// The DQ output (value, output-enable mask) of sub-channel 0 at `t_ps`.
    pub fn dq_out(&self, t_ps: u64) -> (Bits, u32) {
        self.outs.iter().rev().find(|o| o.0 <= t_ps).map(|o| (o.1, o.2)).unwrap_or((Bits::x(12), 0))
    }
    fn apply_force(&self, mut pins: PinsIn) -> PinsIn {
        for sc in pins.sc.iter_mut() {
            if let Some(d) = self.dq_force {
                sc.dq = d;
            }
            if let Some(w) = self.wck_force {
                sc.wck_t = Bits::known(w as u32);
                sc.wck_c = Bits::known(!w as u32);
            }
            if self.wck_x {
                sc.wck_t = Bits::x(1);
                sc.wck_c = Bits::x(1);
            } else if sc.wck_t.unk != 0 && self.wck_force.is_none() {
                sc.wck_t = Bits::known(0);
                sc.wck_c = Bits::known(1);
            }
        }
        pins
    }
    fn eval_rec(&mut self, t: u64, pins: PinsIn) {
        let o = self.dev.eval(t, &pins);
        self.viol.extend(self.dev.take_violations());
        let (v, oe) = (o.sc[0].dq, o.sc[0].dq_oe);
        if self.outs.last().map(|l| (l.1, l.2)) != Some((v, oe)) {
            self.outs.push((t, v, oe));
        }
        self.last_pins = pins;
    }

    pub fn run_to(&mut self, cycle: u64) {
        let end = cycle * 4;
        while self.step < end {
            self.one();
        }
    }

    fn one(&mut self) {
        let s = self.step;
        let t0 = s * self.ui;
        while self.ps_pos < self.ps_ev.len() && self.ps_ev[self.ps_pos].0 <= t0 {
            let (t, ev) = self.ps_ev[self.ps_pos];
            self.ps_pos += 1;
            match ev {
                PsEv::Dq(v) => self.dq_force = v,
                PsEv::Wck(w) => self.wck_force = w,
                PsEv::WckX(x) => self.wck_x = x,
            }
            if t < t0 && t > 0 {
                let pins = self.apply_force(self.last_pins);
                self.eval_rec(t, pins);
            }
        }
        let (cycle, ph) = (s / 4, s % 4);
        let mut pins = PinsIn::default();
        let stopped = self.ck_stop.iter().any(|(a, b)| s >= *a && s < *b);
        let ck = ph < 2;
        let xck = self.x_ck.iter().any(|(a, b)| s >= *a && s < *b);
        let (ckt, ckc) = if xck { (Bits::x(1), Bits::x(1)) } else if stopped { (Bits::known(0), Bits::known(1)) } else { (Bits::known(ck as u32), Bits::known(!ck as u32)) };
        let rn = self.reset_n.iter().rev().find(|(x, _)| *x <= s).map(|x| x.1).unwrap_or(false);
        pins.reset_n = Bits::known(rn as u32);
        let mut cs = Bits::known(0);
        let mut ca = Bits::known(0);
        if ph < 2 {
            if let Some((c, a)) = self.rise.get(&cycle) {
                cs = *c;
                ca = *a;
            }
        } else {
            if let Some(a) = self.fall.get(&cycle) {
                ca = *a;
            }
            if let Some((_, a)) = self.rise.get(&cycle) {
                let _ = a;
            }
        }
        if let Some((_, _, l)) = self.cs_force.iter().find(|(a, b, _)| s >= *a && s < *b) {
            cs = Bits::known(*l as u32);
        }
        let on = self.wck.iter().any(|(a, b)| s >= *a && s < *b);
        let w = on && (s & 1) == 1;
        let dq = self.dq.get(&s).copied().unwrap_or(Bits::x(12));
        for p in 0..2 {
            let sc = &mut pins.sc[p];
            sc.ck_t = ckt;
            sc.ck_c = ckc;
            sc.wck_t = Bits::known(w as u32);
            sc.wck_c = Bits::known(!w as u32);
            sc.cs = cs;
            sc.ca = ca;
            sc.dq = dq;
        }
        let pins = self.apply_force(pins);
        let o = self.dev.eval(s * self.ui, &pins);
        self.viol.extend(self.dev.take_violations());
        if o.sc[0].dq_oe != 0 {
            self.reads.insert(s, (o.sc[0].dq, o.sc[0].dq_oe));
        }
        let (v, oe) = (o.sc[0].dq, o.sc[0].dq_oe);
        if self.outs.last().map(|l| (l.1, l.2)) != Some((v, oe)) {
            self.outs.push((s * self.ui, v, oe));
        }
        self.last_pins = pins;
        self.alert.insert(s, o.alert);
        self.step += 1;
    }

    pub fn take(&mut self) -> Vec<Violation> {
        std::mem::take(&mut self.viol)
    }
    pub fn rules(&self) -> Vec<Rule> {
        let mut v: Vec<Rule> = self.viol.iter().map(|x| x.rule).collect();
        v.sort();
        v.dedup();
        v
    }
}

/// Largest even value strictly below `limit` and smallest even value at or above it (commands sit on even cycles).
pub fn lo_hi(limit: i64) -> (u64, u64) {
    let hi = ((limit + 1) & !1).max(2);
    (hi as u64 - 2, hi as u64)
}

impl Tb {
    pub fn tm(&mut self) -> lpddr6::exec::Tm {
        self.dev.tm(0).unwrap()
    }
    /// Read command with its WCK window; `c` is the R1 cycle.
    pub fn rd(&mut self, c: u64, bank: u8, col: u8, ws: bool, ap: bool) {
        let tm = self.tm();
        let ws = ws && !self.aon;
        self.cmd(c, Cmd::Rd { long: false, ws, ap, col, bank, sc: 0 });
        let d = c + 1 + tm.lat.rl as u64;
        self.wck_window(d - 2, d + 8);
    }
    /// Write command with its WCK window and a fixed payload.
    pub fn wr(&mut self, c: u64, bank: u8, col: u8, ws: bool, ap: bool) {
        let tm = self.tm();
        let ws = ws && !self.aon;
        self.cmd(c, Cmd::Wr { long: false, ws, ap, col, bank, sc: 0, target: true });
        let d = c + 1 + tm.lat.wl as u64;
        self.wck_window(d - 2, d + 8);
        let mut p = [0u8; 32];
        for (i, b) in p.iter_mut().enumerate() {
            *b = (i as u8).wrapping_mul(13).wrapping_add(c as u8);
        }
        let beats = lpddr6::packet::pack(&p, lpddr6::packet::Side::default());
        for (k, b) in beats.iter().enumerate() {
            self.dq_beat(d * self.tck + k as u64 * self.ui, Bits::known(*b as u32));
        }
    }
    pub fn mrr(&mut self, c: u64, ma: u8) {
        let tm = self.tm();
        self.cmd(c, Cmd::Mrr { ws: false, ma, sc: 0 });
        let d = c + 1 + tm.lat.rl as u64;
        self.wck_window(d - 2, d + 8);
    }
    pub fn rdc(&mut self, c: u64) {
        let tm = self.tm();
        self.cmd(c, Cmd::Rdc { ws: false });
        let d = c + 1 + tm.lat.rl as u64;
        self.wck_window(d - 2, d + 8);
    }
    pub fn rff(&mut self, c: u64) {
        let tm = self.tm();
        self.cmd(c, Cmd::Rff { ws: false });
        let d = c + 1 + tm.lat.rl as u64;
        self.wck_window(d - 2, d + 8);
    }
    pub fn wff(&mut self, c: u64) {
        let tm = self.tm();
        self.cmd(c, Cmd::Wff { ws: false, target: true });
        let d = c + 1 + tm.lat.wl as u64;
        self.wck_window(d - 2, d + 8);
        for k in 0..24u64 {
            self.dq_beat(d * self.tck + k * self.ui, Bits::known((0x5a5 ^ (k as u32 * 37)) & 0xfff));
        }
    }
    /// Schedule `cmd` with the CA parity bit (CA3 at R1, or at R2 for CAS) filled in; `bad` flips it.
    pub fn cmd_par(&mut self, c: u64, cmd: Cmd, bad: bool) {
        let mut f = encode(&cmd);
        let is_cas = matches!(cmd, Cmd::Cas { .. });
        let p = lpddr6::command::parity_bit(&f, is_cas).unwrap() ^ bad;
        if is_cas {
            f.r2 = Bits::known((f.r2.val & 7) | (p as u32) << 3);
        } else {
            f.r1 = Bits::known((f.r1.val & 7) | (p as u32) << 3);
        }
        self.rise.insert(c, (f.cs1, f.r1));
        self.fall.insert(c, f.f1);
        self.rise.insert(c + 1, (f.cs2, f.r2));
        self.fall.insert(c + 1, f.f2);
    }
    /// BL48 write (columns col and col + 1) with its WCK window.
    pub fn wr_long(&mut self, c: u64, bank: u8, col: u8) {
        let tm = self.tm();
        let ws = !self.aon;
        self.cmd(c, Cmd::Wr { long: true, ws, ap: false, col, bank, sc: 0, target: true });
        let d = c + 1 + tm.lat.wl as u64;
        self.wck_window(d - 2, d + 14);
        for k in 0..48u64 {
            self.dq_beat(d * self.tck + k * self.ui, Bits::known(((k as u32) * 77 + 5) & 0xfff));
        }
    }
    pub fn pre(&mut self, c: u64, bank: u8, ab: bool) {
        self.cmd(c, Cmd::Pre { ab, bank, sc: 0 });
    }
    pub fn refab(&mut self, c: u64) {
        self.cmd(c, Cmd::Ref { ab: true, rfm: false, bank: 0, other: 0, sc: 0 });
    }
    pub fn refdb(&mut self, c: u64, bank: u8, other: u8) {
        self.cmd(c, Cmd::Ref { ab: false, rfm: false, bank, other, sc: 0 });
    }
    /// Open banks (one ACT per `ev(tRRD)` cycles, honouring tFAW) from `b`; returns the first even R1 cycle at which both a read and a write are legal.
    pub fn open_banks(&mut self, b: u64, banks: &[u8]) -> u64 {
        let tm = self.tm();
        let e = ((tm.trrd + 1) & !1) as u64;
        let f = ((tm.tfaw + 1) & !1) as u64;
        let mut at = b;
        let mut hist: Vec<u64> = vec![];
        for &bk in banks {
            if hist.len() >= 4 {
                at = at.max(hist[hist.len() - 4] + f);
            }
            self.act(at, bk, 0x10 + bk as u32);
            hist.push(at);
            at += e;
        }
        let last = hist.last().copied().unwrap_or(b);
        let first = hist[0];
        let ready = (last + 3 + tm.trcdr.max(tm.trcdw) as u64 + 2).max(first + 3 + tm.tras as u64 + 2);
        ready + ((ready - b) & 1)
    }
}

/// `limit(tb)` = the rule's limit in nCK between the reference and the probe; `build(tb, base, gap)` schedules both with the probe `gap` cycles
/// (R2 to R2) after the reference and returns the last cycle used.
pub fn check(rule: Rule, limit: impl Fn(&mut Tb) -> i64, build: impl Fn(&mut Tb, u64, u64) -> u64) {
    check_min(rule, 2, limit, build)
}

/// As `check`, but the negative run is skipped at rates where the smallest legal command spacing `min_gap` already meets the limit (the rule cannot be violated there).
pub fn check_min(rule: Rule, min_gap: u64, limit: impl Fn(&mut Tb) -> i64, build: impl Fn(&mut Tb, u64, u64) -> u64) {
    // `flip`: a CK sync off / sync NOP on an odd edge first: every later command sits on the other parity of the clock count, so absolute limits
    // (a reference plus a latency compared with an R2 cycle) are probed on both parities
    for flip in [false, true] {
        for (tck, band) in RATES {
            for neg in [true, false] {
                let mut t = Tb::boot(tck, band, 16, Tb::opt());
                let lim = limit(&mut t);
                let (lo, hi) = lo_hi(lim);
                let gap = if neg { lo } else { hi };
                if neg && lo < min_gap {
                    continue;
                }
                let mut base = (t.cur + 4) & !1;
                if flip {
                    t.cmd(base, Cmd::Mpc { op: 0x90 });
                    t.cmd(base + 5, Cmd::Nop);
                    t.cmd(base + 5 + 12, Cmd::Cas { ws: true, ws_off: false });
                    base += 5 + 12 + 24;
                }
                let end = build(&mut t, base, gap);
                t.run_to(end + 160);
                if neg {
                    assert!(t.rules().contains(&rule), "{rule:?} at {tck} ps (flip {flip}): gap {gap} < limit {lim} not reported: {:?}", t.viol);
                } else {
                    assert!(t.viol.is_empty(), "{rule:?} at {tck} ps (flip {flip}): gap {gap} = limit {lim} flagged: {:?}", t.viol);
                }
            }
        }
    }
}

/// As `check`, after the mode register writes `mrs` (a different latency / timing variant: write link protection, read DBI, ...).
pub fn check_mrs(rule: Rule, mrs: &[(u8, u8)], limit: impl Fn(&mut Tb) -> i64, build: impl Fn(&mut Tb, u64, u64) -> u64) {
    for (tck, band) in RATES {
        for neg in [true, false] {
            let mut t = Tb::boot(tck, band, 16, Tb::opt());
            let mut at = (t.cur + 4) & !1;
            for (ma, op) in mrs {
                t.mrw(at, *ma, *op);
                at += 40;
            }
            t.run_to(at);
            let lim = limit(&mut t);
            let (lo, hi) = lo_hi(lim);
            let gap = if neg { lo } else { hi };
            let base = (at + 4) & !1;
            let end = build(&mut t, base, gap);
            t.run_to(end + 160);
            if neg {
                assert!(t.rules().contains(&rule), "{rule:?} at {tck} ps {mrs:?}: gap {gap} < limit {lim} not reported: {:?}", t.viol);
            } else {
                let bad: Vec<_> = t.viol.iter().filter(|v| v.rule == rule).collect();
                assert!(bad.is_empty(), "{rule:?} at {tck} ps {mrs:?}: gap {gap} = limit {lim} flagged: {bad:?}");
            }
        }
    }
}
