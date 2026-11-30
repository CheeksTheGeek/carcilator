// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! CHK-GDDR5X: for every rule of the checker a negative test (violate the limit by one clock, or by one picosecond for the rules
//! whose limit is not a whole number of clocks) that must report the rule, and a positive test at exactly the limit that must not.
//! `catalogue` proves that every rule of `Rule::ALL` has a case.

mod common;
use common::*;
use gddr5x::{Bits, Config, Density, Mask, Rule, Width};
use std::collections::BTreeSet;

type CaseFn = Box<dyn Fn(&mut Ctl, bool)>;
struct Case {
    rule: Rule,
    name: &'static str,
    grade: usize,
    density: Density,
    /// Do not run `bring_up` (the test drives the power-up itself).
    raw: bool,
    /// The positive run may report other rules (only the case's own rule must be absent).
    lenient: bool,
    /// Bring the device up in the QDR operating mode (MR8 A9 = 1, PLL/DLL on, quarter-phase WCK).
    qdr: bool,
    f: CaseFn,
}

fn lim(c: &Ctl, n: &str) -> i64 {
    c.dev.timings().min_ps(n)
}
fn lmax(c: &Ctl, n: &str) -> i64 {
    c.dev.timings().max_ps(n)
}
thread_local! {
    /// Picosecond-exact mode: a negative run separates the two events by the limit minus (a maximum: plus) ONE PICOSECOND instead of one clock,
    /// by shortening (lengthening) the last clock period; the clock-granular run cannot tell a limit that is off by less than a clock.
    static EXACT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}
fn exact() -> bool {
    EXACT.with(|e| e.get())
}
fn go(c: &mut Ctl, since: u64, gap: i64) {
    let t = (since as i64 + gap) as u64;
    assert!(t >= c.slot, "gap {gap} ps from {since} is in the past (slot {})", c.slot);
    let tck = c.tck as i64;
    // the last period may be shortened by less than a quarter clock (the next command pins move a quarter clock before its edge) or lengthened
    let n = (gap + tck / 4 - 2).div_euclid(tck);
    let d = gap - n * tck;
    if d == 0 {
        c.nop_until(t);
    } else {
        // n whole clocks, the last period one picosecond (d) shorter / longer
        c.nop_until((since as i64 + (n - 1) * tck) as u64);
        c.nop(1);
        c.slot = t;
    }
    assert_eq!(c.slot, t);
}
/// Step of a negative run: one clock (one picosecond in exact mode).
fn gp(c: &Ctl, limit: i64, neg: bool) -> i64 {
    if neg { limit - if exact() { 1 } else { c.tck as i64 } } else { limit }
}
/// Step of a negative run for a MAXIMUM: one clock (one picosecond) above it.
fn gx(c: &Ctl, limit: i64, neg: bool) -> i64 {
    if neg { limit + if exact() { 1 } else { c.tck as i64 } } else { limit }
}
fn gap_cmd(c: &mut Ctl, since: u64, limit: i64, neg: bool, cmd: C) -> u64 {
    let g = gp(c, limit, neg);
    go(c, since, g);
    c.cmd(cmd)
}
fn act(c: &mut Ctl, bank: u32) -> u64 {
    c.cmd(C::Act { bank, row: 1 })
}
fn words16() -> [u32; 16] {
    let w = words();
    let mut v = [0u32; 16];
    for k in 0..16 {
        v[k] = w[k % 8] ^ if k >= 8 { 0x5555_AAAA } else { 0 };
    }
    v
}
fn words() -> [u32; 8] {
    [0x01234567, 0x89ABCDEF, 0xFEDCBA98, 0x76543210, 0x0F0F0F0F, 0xF0F0F0F0, 0x55555555, 0xAAAAAAAA]
}
fn wl_ps(c: &Ctl) -> i64 {
    (c.dev.mode_registers().wlmrs() as i64 + 2) * c.tck as i64
}
fn flush(c: &mut Ctl) {
    c.nop(30);
}
/// A complete LDFF burst (burst positions 0..n-1, tLTLTR apart); returns the time of the LDFF to the last position.
fn ldff_all(c: &mut Ctl, n: u32) -> u64 {
    let mut t = 0;
    for p in 0..n {
        t = c.cmd(C::Ldff { pos: p, dq: 1, dbi: false, edc: false });
        if p + 1 < n {
            c.nop(c.nck("tLTLTR") - 1);
        }
    }
    t
}

fn cases() -> Vec<Case> {
    let mut v: Vec<Case> = Vec::new();
    macro_rules! case {
        ($rule:ident, $name:expr, |$c:ident, $neg:ident| $body:block) => {
            v.push(Case { rule: Rule::$rule, name: $name, grade: 1, density: Density::Gb4, raw: false, lenient: false, qdr: false, f: Box::new(|$c: &mut Ctl, $neg: bool| $body) })
        };
        ($rule:ident, $name:expr, lenient, |$c:ident, $neg:ident| $body:block) => {
            v.push(Case { rule: Rule::$rule, name: $name, grade: 1, density: Density::Gb4, raw: false, lenient: true, qdr: false, f: Box::new(|$c: &mut Ctl, $neg: bool| $body) })
        };
        ($rule:ident, $name:expr, raw, |$c:ident, $neg:ident| $body:block) => {
            v.push(Case { rule: Rule::$rule, name: $name, grade: 1, density: Density::Gb4, raw: true, lenient: false, qdr: false, f: Box::new(|$c: &mut Ctl, $neg: bool| $body) })
        };
        ($rule:ident, $name:expr, density $d:expr, |$c:ident, $neg:ident| $body:block) => {
            v.push(Case { rule: Rule::$rule, name: $name, grade: 1, density: $d, raw: false, lenient: false, qdr: false, f: Box::new(|$c: &mut Ctl, $neg: bool| $body) })
        };
        // the same in the QDR operating mode (`qcase!(.., lenient, ..)`: the positive run may report other rules)
        ($rule:ident, $name:expr, qdr, |$c:ident, $neg:ident| $body:block) => {
            v.push(Case { rule: Rule::$rule, name: $name, grade: 1, density: Density::Gb4, raw: false, lenient: false, qdr: true, f: Box::new(|$c: &mut Ctl, $neg: bool| $body) })
        };
        ($rule:ident, $name:expr, qdr lenient, |$c:ident, $neg:ident| $body:block) => {
            v.push(Case { rule: Rule::$rule, name: $name, grade: 1, density: Density::Gb4, raw: false, lenient: true, qdr: true, f: Box::new(|$c: &mut Ctl, $neg: bool| $body) })
        };
    }

    // ------------------------------------------------------------------------------------------------ clocks and pins
    case!(tCK, "CK period", |c, neg| {
        let min = lim(c, "tCK");
        let p = if neg { min - 1 } else { min } as u64;
        let t0 = c.slot;
        for i in 0..6u64 {
            c.push(t0 + i * p, Ev::CkT(true));
            c.push(t0 + i * p + p / 2, Ev::CkT(false));
        }
        c.slot = (t0 + 6 * p).div_ceil(c.tck) * c.tck + c.tck;
        c.run_until(c.slot - c.tck / 4 - 1);
        flush(c);
    });
    case!(tCH, "CK high time", |c, neg| {
        let l = lim(c, "tCH");
        let h = if neg { l - 1 } else { l } as u64;
        let t0 = c.slot;
        for i in 0..6u64 {
            c.push(t0 + i * c.tck, Ev::CkT(true));
            c.push(t0 + i * c.tck + h, Ev::CkT(false));
        }
        c.slot = t0 + 6 * c.tck;
        c.run_until(c.slot - c.tck / 4 - 1);
        flush(c);
    });
    case!(tCL, "CK low time", |c, neg| {
        let l = lim(c, "tCL");
        let low = if neg { l - 1 } else { l } as u64;
        let h = c.tck - low;
        let t0 = c.slot;
        for i in 0..6u64 {
            c.push(t0 + i * c.tck, Ev::CkT(true));
            c.push(t0 + i * c.tck + h, Ev::CkT(false));
        }
        c.slot = t0 + 6 * c.tck;
        c.run_until(c.slot - c.tck / 4 - 1);
        flush(c);
    });
    // command pin setup / hold: DES -> NOP changes around a CK_t rising edge
    case!(tCMDS, "command setup", |c, neg| {
        let s = lim(c, "tCMDS") - neg as i64;
        let t0 = c.slot + c.tck;
        c.push(t0 - c.tck / 2, Ev::Cmd(false, true, true, false));
        c.push((t0 as i64 - s) as u64, Ev::Cmd(false, true, true, true));
        c.push(t0, Ev::CkT(true));
        c.push(t0 + c.tck / 4, Ev::Cmd(false, true, true, false));
        c.push(t0 + c.tck / 2, Ev::CkT(false));
        c.slot = t0 + c.tck;
        c.run_until(c.slot - c.tck / 4 - 1);
        flush(c);
    });
    case!(tCMDH, "command hold", |c, neg| {
        let h = lim(c, "tCMDH") - neg as i64;
        let t0 = c.slot + c.tck;
        c.push(t0 - c.tck / 2, Ev::Cmd(false, true, true, false));
        c.push(t0 - c.tck / 4, Ev::Cmd(false, true, true, true));
        c.push(t0, Ev::CkT(true));
        c.push((t0 as i64 + h) as u64, Ev::Cmd(false, true, true, false));
        c.push(t0 + c.tck / 2, Ev::CkT(false));
        c.slot = t0 + c.tck;
        c.run_until(c.slot - c.tck / 4 - 1);
        flush(c);
    });
    case!(tAS, "address setup (first half)", |c, neg| {
        let s = lim(c, "tAS") - neg as i64;
        let t0 = c.slot + c.tck;
        c.push(t0 - c.tck / 2, Ev::Ad(0x0F0, false));
        c.push((t0 as i64 - s) as u64, Ev::Ad(0x1A5, false));
        c.push(t0, Ev::CkT(true));
        c.push(t0 + c.tck / 4, Ev::Ad(0x0F0, false));
        c.push(t0 + c.tck / 2, Ev::CkT(false));
        c.slot = t0 + c.tck;
        c.run_until(c.slot - c.tck / 4 - 1);
        flush(c);
    });
    case!(tAS, "address setup (second half)", |c, neg| {
        let s = lim(c, "tAS") - neg as i64;
        let t0 = c.slot + c.tck;
        c.push(t0 - c.tck / 4, Ev::Ad(0x1A5, false));
        c.push(t0, Ev::CkT(true));
        c.push(t0 + c.tck / 4, Ev::Ad(0x0F0, false));
        c.push((t0 as i64 + c.tck as i64 / 2 - s) as u64, Ev::Ad(0x1A5, false));
        c.push(t0 + c.tck / 2, Ev::CkT(false));
        c.slot = t0 + c.tck;
        c.run_until(c.slot - c.tck / 4 - 1);
        flush(c);
    });
    case!(tAH, "address hold (first half)", |c, neg| {
        let h = lim(c, "tAH") - neg as i64;
        let t0 = c.slot + c.tck;
        c.push(t0 - c.tck / 4, Ev::Ad(0x1A5, false));
        c.push(t0, Ev::CkT(true));
        c.push((t0 as i64 + h) as u64, Ev::Ad(0x0F0, false));
        c.push(t0 + c.tck / 2, Ev::CkT(false));
        c.slot = t0 + c.tck;
        c.run_until(c.slot - c.tck / 4 - 1);
        flush(c);
    });
    case!(tAH, "address hold (second half)", |c, neg| {
        let h = lim(c, "tAH") - neg as i64;
        let t0 = c.slot + c.tck;
        c.push(t0 - c.tck / 4, Ev::Ad(0x1A5, false));
        c.push(t0, Ev::CkT(true));
        c.push(t0 + c.tck / 4, Ev::Ad(0x0F0, false));
        c.push(t0 + c.tck / 2, Ev::CkT(false));
        c.push((t0 as i64 + c.tck as i64 / 2 + h) as u64, Ev::Ad(0x1A5, false));
        c.slot = t0 + c.tck;
        c.run_until(c.slot - c.tck / 4 - 1);
        flush(c);
    });
    case!(x_pin, "X on RAS_n", |c, neg| {
        if neg {
            let t0 = c.slot;
            c.push(t0 - c.tck / 4 + 1, Ev::XRas);
        }
        c.cmd(C::Act { bank: 0, row: 1 });
        flush(c);
    });

    // ------------------------------------------------------------------------------------------------ initialization (raw)
    #[derive(Default)]
    struct Up {
        rise_abs: Option<u64>,
        cke_hi_adj: i64,
        strap: Option<bool>,
        mf: Option<bool>,
        first_adj: i64,
        /// the first command is this many ps after the CKE_n low edge instead of the nominal wait (None = nominal)
        after_cke_ps: Option<i64>,
    }
    fn raw_up(c: &mut Ctl, up: Up, first: C) {
        let Up { rise_abs, cke_hi_adj, strap, mf, first_adj, after_cke_ps } = up;
        let rise_adj = 0i64;
        let tck = c.tck;
        let ats = lim(c, "tATS");
        let ath = lim(c, "tATH");
        let fast = c.dev.config().opts.fast_init_ps.unwrap();
        // choose the first command slot so that tINIT2 ends on a slot: ready = rise - ats + fast
        let k0 = (2 * fast / tck + 40) * tck; // slot of the first command at the limit
        let rise_nom = k0 as i64 + ats - fast as i64;
        let rise = match rise_abs {
            Some(r) => r,
            None => (rise_nom + rise_adj) as u64,
        };
        let k = if rise_abs.is_some() { ((rise as i64 - ats + fast as i64) as u64).div_ceil(tck) * tck + 5 * tck } else { k0 };
        // CKE_n high (ODT select) tATS before RESET_n rising; low edge tATH after
        c.push((rise as i64 - ats + cke_hi_adj) as u64, Ev::CkeN(true));
        let edge = ((rise + ath as u64) / tck + 2) * tck; // a CK_t edge at least tATH after the rise
        let edge_adj = match after_cke_ps {
            Some(d) => (k as i64 - d) as u64,
            None => edge,
        };
        c.push(edge_adj - tck / 4, Ev::CkeN(false));
        c.push(rise, Ev::ResetN(true));
        if let Some(s) = strap {
            c.push(1, Ev::Strap(s));
        }
        if let Some(m) = mf {
            c.push(1, Ev::Mf(m));
        }
        c.slot = 8 * tck;
        if exact() && first_adj < 0 {
            // one picosecond early instead of one clock
            let g = k as i64 - 1 - c.slot as i64;
            go(c, c.slot, g);
        } else {
            c.nop_until((k as i64 + first_adj * tck as i64) as u64);
        }
        c.cmd(first);
        c.nop(20);
    }
    fn fresh_raw(c: &Ctl) -> bool {
        c.dev.config().opts.fast_init_ps.is_some()
    }
    case!(tINIT1, "RESET_n low time at power-up", raw, |c, neg| {
        assert!(fresh_raw(c));
        let fast = c.dev.config().opts.fast_init_ps.unwrap();
        raw_up(c, Up { rise_abs: Some(fast - neg as u64), ..Up::default() }, C::PreAll);
    });
    case!(tINIT2, "first command after power-up", raw, |c, neg| {
        raw_up(c, Up { first_adj: if neg { -1 } else { 0 }, ..Up::default() }, C::PreAll);
    });
    case!(tATS, "CKE_n setup before RESET_n", raw, |c, neg| {
        raw_up(c, Up { cke_hi_adj: neg as i64, ..Up::default() }, C::PreAll);
    });
    case!(tATH, "CKE_n hold after RESET_n", raw, |c, neg| {
        // CKE_n low at the first CK edge: tATH after the rise (positive), one ps earlier (negative: the rise moves 1 ps later)
        let ath = lim(c, "tATH");
        let tck = c.tck;
        let fast = c.dev.config().opts.fast_init_ps.unwrap();
        let edge = (fast / tck + 40) * tck;
        let rise = (edge as i64 - ath - 400) as u64; // earlier edges see CKE_n high
        let _ = rise;
        let rise = if neg { edge - ath as u64 + 1 } else { edge - ath as u64 };
        c.push(rise - lim(c, "tATS") as u64 - 1000, Ev::CkeN(true));
        c.push(edge - tck / 4, Ev::CkeN(false));
        c.push(rise, Ev::ResetN(true));
        c.slot = 8 * tck;
        c.nop_until(edge + 20 * tck);
    });
    case!(tINIT3, "stable CK clocks before PRECHARGE ALL", raw, |c, neg| {
        let n = lim(c, "tINIT3") - neg as i64 * c.tck as i64;
        raw_up(c, Up { after_cke_ps: Some(n), ..Up::default() }, C::PreAll);
    });
    case!(init_cmd, "first command must be PRECHARGE ALL", raw, |c, neg| {
        raw_up(c, Up::default(), if neg { C::Act { bank: 0, row: 0 } } else { C::PreAll });
    });
    case!(cfg_strap, "x32 strap with an x16 configuration", raw, |c, neg| {
        // the configuration is x32: the strap pin low selects x16
        raw_up(c, Up { strap: if neg { Some(false) } else { None }, ..Up::default() }, C::PreAll);
    });
    case!(cfg_strap, "MF strap", raw, |c, neg| {
        raw_up(c, Up { mf: if neg { Some(true) } else { None }, ..Up::default() }, C::PreAll);
    });
    case!(tRES, "RESET_n low time with stable power", |c, neg| {
        let low = lim(c, "tRES") - neg as i64;
        // the release falls in the middle of a clock cycle
        let t = c.slot + 2 * c.tck + (c.tck / 2 + c.tck - low as u64 % c.tck) % c.tck;
        c.push(t, Ev::ResetN(false));
        c.push(t + 1000, Ev::CkeN(true));
        c.push(t + low as u64, Ev::ResetN(true));
        let edge = (t + low as u64).div_ceil(c.tck) * c.tck + 20 * c.tck;
        c.push(edge - c.tck / 2, Ev::CkeN(false));
        c.nop_until((t + low as u64 + 200_000).div_ceil(c.tck) * c.tck);
    });
    case!(mr_unset, "ACTIVE before MR0", raw, |c, neg| {
        c.power_up();
        if !neg {
            c.mrs(1, 0x300);
            let (m8, m0) = c.mr0_ops();
            c.mrs(8, m8);
            c.mrs(0, m0);
        }
        c.cmd(C::Act { bank: 0, row: 1 });
        flush(c);
    });
    case!(mr_reserved, "reserved MR0 write latency", |c, neg| {
        // WLmrs = 0 is RFU (4.1)
        let (_, mr0) = c.mr0_ops();
        c.mrs(0, if neg { mr0 & !7 } else { mr0 });
        flush(c);
    });

    // ------------------------------------------------------------------------------------------------ state rules
    case!(state_act_open, "ACTIVE to an open bank", |c, neg| {
        let t = act(c, 0);
        if !neg {
            go(c, t, lim(c, "tRAS"));
            c.cmd(C::Pre { bank: 0 });
            c.nop(c.nck("tRP") - 1);
        } else {
            go(c, t, lim(c, "tRC"));
        }
        act(c, 0);
        flush(c);
    });
    case!(state_rw_closed, "READ without ACTIVE", |c, neg| {
        if !neg {
            let t = act(c, 0);
            go(c, t, lim(c, "tRCDRD"));
        }
        c.cmd(C::Rd { bank: 0, col: 0, ap: false });
        flush(c);
    });
    case!(state_ref_open, "REFRESH with an open row", |c, neg| {
        let t = act(c, 0);
        if !neg {
            go(c, t, lim(c, "tRAS"));
            let tp = c.cmd(C::Pre { bank: 0 });
            go(c, tp, lim(c, "tRP"));
        } else {
            go(c, t, lim(c, "tRC"));
        }
        c.cmd(C::Ref);
        flush(c);
    });
    case!(state_mrs_busy, "MODE REGISTER SET with an open row", |c, neg| {
        let t = act(c, 0);
        if !neg {
            go(c, t, lim(c, "tRAS"));
            let tp = c.cmd(C::Pre { bank: 0 });
            go(c, tp, lim(c, "tRP"));
        } else {
            c.nop(4);
        }
        c.cmd(C::Mrs { mr: 5, op: 0 });
        flush(c);
    });
    case!(state_pd_busy, "SELF REFRESH ENTRY with an open row", |c, neg| {
        let t = act(c, 0);
        if !neg {
            go(c, t, lim(c, "tRAS"));
            let tp = c.cmd(C::Pre { bank: 0 });
            go(c, tp, lim(c, "tRP"));
        } else {
            go(c, t, lim(c, "tRAS"));
        }
        c.cmd(C::Sre);
        c.nop(10);
    });
    case!(cke_cmd, "CKE_n rising with a command", |c, neg| {
        if neg {
            let t = c.slot;
            c.push(t - c.tck / 4, Ev::CkeN(true));
            c.cmd(C::Act { bank: 0, row: 1 });
        } else {
            c.cmd(C::Pde);
        }
        c.nop(6);
    });
    case!(adt_cmd, "ACTIVE during address training mode", |c, neg| {
        c.mrs(15, 0x400);
        c.mrs(1, 0x700);
        if neg {
            c.cmd(C::Act { bank: 0, row: 1 });
        } else {
            c.adt_read(0x0AA, 0x155);
        }
        c.nop(4);
        c.mrs(15, 0);
        flush(c);
    });
    case!(dm_cycle, "command in a data mask cycle", |c, neg| {
        let t = act(c, 0);
        go(c, t, lim(c, "tRCDWR"));
        let t0 = c.slot;
        c.write_data(t0 + c.dev.mode_registers().wlmrs() as u64 * c.tck, &words(), &[0xF; 8]);
        c.cmd(C::Wr { bank: 0, col: 0, ap: false, mask: Mask::Double });
        if neg {
            c.cmd(C::Pre { bank: 3 });
        } else {
            c.dm_cycle(0, 0);
        }
        flush(c);
    });
    case!(cmd_reserved, "RAS_n H, CAS_n H, WE_n L", |c, neg| {
        let t0 = c.slot;
        if neg {
            c.cycle_at(t0, false, true, true, false, 0x3FF, 0x3FF);
        } else {
            c.cycle_at(t0, false, true, true, true, 0x3FF, 0x3FF);
        }
        c.slot += c.tck;
        flush(c);
    });
    case!(addr_range, "row beyond the density", |c, neg| {
        c.cmd(C::Act { bank: 0, row: if neg { 0x2000 } else { 0x1FFF } });
        flush(c);
    });

    // ------------------------------------------------------------------------------------------------ core timings
    case!(tRCDRD, "ACTIVE to READ", |c, neg| {
        let t = act(c, 0);
        gap_cmd(c, t, lim(c, "tRCDRD"), neg, C::Rd { bank: 0, col: 0, ap: false });
        flush(c);
    });
    case!(tRCDWR, "ACTIVE to WRITE", |c, neg| {
        let t = act(c, 0);
        let g = gp(c, lim(c, "tRCDWR"), neg);
        go(c, t, g);
        c.wr(0, 0, false, &words());
        flush(c);
    });
    case!(tRCDRTR, "ACTIVE to RDTR", |c, neg| {
        let t = act(c, 0);
        gap_cmd(c, t, lim(c, "tRCDRTR"), neg, C::Rdtr);
        flush(c);
    });
    case!(tRCDWTR, "ACTIVE to WRTR", |c, neg| {
        let t = act(c, 0);
        let g = gp(c, lim(c, "tRCDWTR"), neg);
        go(c, t, g);
        let t0 = c.slot;
        c.write_data(t0 + c.dev.mode_registers().wlmrs() as u64 * c.tck, &words(), &[0xF; 8]);
        c.cmd(C::Wrtr);
        flush(c);
    });
    case!(tRCDLTR, "ACTIVE to LDFF", |c, neg| {
        let t = act(c, 0);
        gap_cmd(c, t, lim(c, "tRCDLTR"), neg, C::Ldff { pos: 0, dq: 0x55, dbi: false, edc: false });
        flush(c);
    });
    case!(tRAS, "ACTIVE to PRECHARGE", |c, neg| {
        let t = act(c, 0);
        gap_cmd(c, t, lim(c, "tRAS"), neg, C::Pre { bank: 0 });
        flush(c);
    });
    case!(tRAS_max, "row open longer than 9 x tREFI", lenient, |c, neg| {
        let t = act(c, 0);
        let max = lmax(c, "tRASmax");
        let g = gx(c, max, neg);
        go(c, t, g);
        c.cmd(C::Pre { bank: 0 });
        flush(c);
    });
    case!(tRC, "ACTIVE to ACTIVE, same bank", lenient, |c, neg| {
        let t = act(c, 0);
        go(c, t, lim(c, "tRAS"));
        c.cmd(C::Pre { bank: 0 });
        gap_cmd(c, t, lim(c, "tRC"), neg, C::Act { bank: 0, row: 2 });
        flush(c);
    });
    case!(tRP, "PRECHARGE to ACTIVE", |c, neg| {
        let t = act(c, 0);
        go(c, t, lim(c, "tRAS"));
        let tp = c.cmd(C::Pre { bank: 0 });
        gap_cmd(c, tp, lim(c, "tRP"), neg, C::Act { bank: 0, row: 2 });
        flush(c);
    });
    case!(tRRDS, "ACTIVE to ACTIVE, other bank group", |c, neg| {
        let t = act(c, 0);
        gap_cmd(c, t, lim(c, "tRRDS"), neg, C::Act { bank: 4, row: 1 });
        flush(c);
    });
    case!(tRRDL, "ACTIVE to ACTIVE, same bank group", |c, neg| {
        c.mrs(3, 1 << 11);
        let t = act(c, 0);
        gap_cmd(c, t, lim(c, "tRRDL"), neg, C::Act { bank: 1, row: 1 });
        flush(c);
    });
    case!(tFAW, "five ACTIVE in tFAW", |c, neg| {
        let rrd = c.nck("tRRDS");
        let t = act(c, 0);
        for b in [4u32, 8, 12] {
            c.nop(rrd - 1);
            act(c, b);
        }
        gap_cmd(c, t, lim(c, "tFAW"), neg, C::Act { bank: 1, row: 1 });
        flush(c);
    });
    case!(t32AW, "33 ACTIVE in t32AW", |c, neg| {
        let s = (lim(c, "tFAW") / 4) as u64;
        let s = s.div_ceil(c.tck) * c.tck;
        let base = c.slot;
        let mut ev: Vec<(u64, C)> = Vec::new();
        for i in 0..32u64 {
            ev.push((base + i * s, C::Act { bank: (i % 16) as u32, row: 1 }));
            ev.push((base + i * s + 56 * c.tck, C::Pre { bank: (i % 16) as u32 }));
        }
        let t33 = (base as i64 + gp(c, lim(c, "t32AW"), neg)) as u64;
        ev.push((t33, C::Act { bank: 0, row: 3 }));
        // no other command within two clocks of the 33rd ACTIVE (a picosecond-exact slot must not collide with a neighbour)
        let tck2 = 2 * c.tck;
        ev.retain(|(t, e)| matches!(e, C::Act { row: 3, .. }) || *t + tck2 < t33 || *t > t33 + tck2 + 80 * c.tck || !matches!(e, C::Pre { .. }) && *t + tck2 < t33);
        ev.sort_by_key(|x| x.0);
        for (t, e) in ev {
            if t < c.slot {
                continue;
            }
            let g = (t - c.slot) as i64;
            go(c, c.slot, g);
            c.cmd(e);
        }
        flush(c);
    });
    case!(tCCDS, "READ to READ, other bank group", |c, neg| {
        act(c, 0);
        c.nop(c.nck("tRRDS") - 1);
        act(c, 4);
        c.nop(c.nck("tRCDRD"));
        let t = c.cmd(C::Rd { bank: 0, col: 0, ap: false });
        gap_cmd(c, t, lim(c, "tCCDS"), neg, C::Rd { bank: 4, col: 0, ap: false });
        flush(c);
    });
    case!(tCCDL, "READ to READ, same bank group", |c, neg| {
        c.mrs(3, 1 << 11);
        act(c, 0);
        c.nop(c.nck("tRRDL") - 1);
        act(c, 1);
        c.nop(c.nck("tRCDRD"));
        let t = c.cmd(C::Rd { bank: 0, col: 0, ap: false });
        gap_cmd(c, t, lim(c, "tCCDL4"), neg, C::Rd { bank: 1, col: 0, ap: false });
        flush(c);
    });
    case!(tWTRS, "WRITE to READ, other bank group", |c, neg| {
        act(c, 0);
        c.nop(c.nck("tRRDS") - 1);
        act(c, 4);
        c.nop(c.nck("tRCDWR"));
        let t = c.wr(0, 0, false, &words());
        let l = wl_ps(c) + lim(c, "tWTRS");
        gap_cmd(c, t, l, neg, C::Rd { bank: 4, col: 0, ap: false });
        flush(c);
    });
    case!(tWTRL, "WRITE to READ, same bank group", |c, neg| {
        c.mrs(3, 1 << 11);
        act(c, 0);
        c.nop(c.nck("tRRDL") - 1);
        act(c, 1);
        c.nop(c.nck("tRCDWR"));
        let t = c.wr(0, 0, false, &words());
        let l = wl_ps(c) + lim(c, "tWTRL");
        gap_cmd(c, t, l, neg, C::Rd { bank: 1, col: 0, ap: false });
        flush(c);
    });
    case!(tRTPS, "READ to PRECHARGE, bank groups off", |c, neg| {
        let t = act(c, 0);
        let g = lim(c, "tRTPS");
        go(c, t, lim(c, "tRAS") - g);
        let tr = c.cmd(C::Rd { bank: 0, col: 0, ap: false });
        gap_cmd(c, tr, g, neg, C::Pre { bank: 0 });
        flush(c);
    });
    case!(tRTPL, "READ to PRECHARGE, bank groups on", |c, neg| {
        c.mrs(3, 1 << 11);
        let t = act(c, 0);
        let g = lim(c, "tRTPL");
        go(c, t, lim(c, "tRAS") - g);
        let tr = c.cmd(C::Rd { bank: 0, col: 0, ap: false });
        gap_cmd(c, tr, g, neg, C::Pre { bank: 0 });
        flush(c);
    });
    case!(tWR, "WRITE to PRECHARGE", |c, neg| {
        let t = act(c, 0);
        go(c, t, lim(c, "tRAS"));
        let tw = c.wr(0, 0, false, &words());
        let l = wl_ps(c) + lim(c, "tWR");
        gap_cmd(c, tw, l, neg, C::Pre { bank: 0 });
        flush(c);
    });
    case!(tDAL, "WRITE with auto precharge to ACTIVE", |c, neg| {
        let t = act(c, 0);
        go(c, t, lim(c, "tRAS"));
        let tw = c.wr(0, 0, true, &words());
        let l = wl_ps(c) + lim(c, "tWR") + lim(c, "tRP");
        gap_cmd(c, tw, l, neg, C::Act { bank: 0, row: 2 });
        flush(c);
    });
    case!(tPPD, "PRECHARGE to PRECHARGE", |c, neg| {
        let t = act(c, 0);
        c.nop(c.nck("tRRDS") - 1);
        act(c, 4);
        go(c, t, lim(c, "tRAS") + lim(c, "tRRDS") + c.tck as i64);
        let tp = c.cmd(C::Pre { bank: 0 });
        gap_cmd(c, tp, lim(c, "tPPD"), neg, C::Pre { bank: 4 });
        flush(c);
    });

    // ------------------------------------------------------------------------------------------------ mode register set
    case!(tMRD, "MODE REGISTER SET to MODE REGISTER SET", |c, neg| {
        let t = c.cmd(C::Mrs { mr: 5, op: 0 });
        gap_cmd(c, t, lim(c, "tMRD"), neg, C::Mrs { mr: 7, op: 0 });
        flush(c);
    });
    case!(tLK, "PLL/DLL enable to WCK2CK training exit", |c, neg| {
        let t = c.mrs(1, 0x380);
        c.mrs(3, 0x10);
        c.nop(8);
        let g = gp(c, lim(c, "tLK"), neg);
        go(c, t, g);
        c.cmd(C::Mrs { mr: 3, op: 0 });
        flush(c);
    });

    // ------------------------------------------------------------------------------------------------ refresh
    case!(tRFC, "REFRESH to REFRESH", |c, neg| {
        let t = c.cmd(C::Ref);
        gap_cmd(c, t, lim(c, "tRFC"), neg, C::Ref);
        flush(c);
    });
    case!(tRFCPB, "PER-BANK REFRESH to ACTIVE, same bank", |c, neg| {
        let t = c.cmd(C::RefPb { bank: 0 });
        gap_cmd(c, t, lim(c, "tRFCPB"), neg, C::Act { bank: 0, row: 1 });
        flush(c);
    });
    case!(tRREFD, "PER-BANK REFRESH to PER-BANK REFRESH", |c, neg| {
        let t = c.cmd(C::RefPb { bank: 0 });
        gap_cmd(c, t, lim(c, "tRREFD"), neg, C::RefPb { bank: 1 });
        flush(c);
    });
    case!(tREFTR, "REFRESH to RDTR", |c, neg| {
        let t = c.cmd(C::Ref);
        gap_cmd(c, t, lim(c, "tREFTR"), neg, C::Rdtr);
        flush(c);
    });
    case!(refpb_cycle, "PER-BANK REFRESH of a bank twice in a set", |c, neg| {
        let n = if neg { 1 } else { 16 };
        for b in 0..n {
            c.cmd(C::RefPb { bank: b });
            c.nop(c.nck("tRREFD") - 1);
        }
        c.nop(c.nck("tRFCPB"));
        c.cmd(C::RefPb { bank: 0 });
        flush(c);
    });
    case!(tREFI_postpone, "no REFRESH for 9 x tREFI", |c, neg| {
        let max = lmax(c, "tREFI") * 9;
        let t = c.last_ref;
        let g = gx(c, max, neg);
        go(c, t, g);
        c.cmd(C::Ref);
        flush(c);
    });
    case!(tABREF, "no REFRESH for 1 ms", lenient, |c, neg| {
        let abx = lmax(c, "tABREF");
        // at the limit: the last whole clock not beyond it; negative: one clock (one picosecond in exact mode) beyond the limit
        let ab = abx / c.tck as i64 * c.tck as i64;
        let t0 = c.last_ref;
        let step = (lmax(c, "tREFI") * 4) / c.tck as i64 * c.tck as i64;
        let target = (t0 as i64 + if !neg { if exact() { abx } else { ab } } else if exact() { abx + 1 } else { ab + c.tck as i64 }) as u64;
        let mut t = t0 as i64;
        // keep the array refreshed with per-bank refresh sets so only the all-bank interval is exceeded
        while (t + step) as u64 + 100 * c.tck < target {
            t += step;
            c.nop_until(t as u64);
            for b in 0..16 {
                c.cmd(C::RefPb { bank: b });
                c.nop(c.nck("tRREFD") - 1);
            }
        }
        let g = target as i64 - c.slot as i64;
        go(c, c.slot, g);
        c.cmd(C::Ref);
        flush(c);
    });

    // ------------------------------------------------------------------------------------------------ power
    case!(tCKE, "CKE_n high pulse width", |c, neg| {
        let t = c.cmd(C::Pde);
        gap_cmd(c, t, lim(c, "tCKE"), neg, C::Pdx);
        c.nop(c.nck("tXP") + 2);
    });
    case!(tPD, "power-down duration", lenient, |c, neg| {
        let t = c.cmd(C::Pde);
        gap_cmd(c, t, lim(c, "tPD"), neg, C::Pdx);
        c.nop(c.nck("tXP") + 2);
    });
    case!(tPD_max, "power-down longer than 9 x tREFI", lenient, |c, neg| {
        let t = c.cmd(C::Pde);
        let max = lmax(c, "tPDmax");
        let g = gx(c, max, neg);
        go(c, t, g);
        c.cmd(C::Pdx);
        c.nop(c.nck("tXP") + 2);
    });
    case!(tXP, "power-down exit to a command", |c, neg| {
        c.cmd(C::Pde);
        c.nop(4);
        let t = c.cmd(C::Pdx);
        gap_cmd(c, t, lim(c, "tXP"), neg, C::Act { bank: 0, row: 1 });
        flush(c);
    });
    case!(tCPDED, "command within tCPDED after PDE", |c, neg| {
        c.cmd(C::Pde);
        // the last cycle inside the window (negative) / the first cycle after it (positive: the command passes the disabled input)
        c.nop(c.nck("tCPDED") - 1 + !neg as u64);
        c.cmd(C::Pre { bank: 0 });
        c.nop(6);
        c.cmd(C::Pdx);
        c.nop(c.nck("tXP"));
        flush(c);
    });
    case!(tRDSRE, "READ to power-down entry", lenient, |c, neg| {
        let t = act(c, 0);
        go(c, t, lim(c, "tRCDRD"));
        let tr = c.cmd(C::Rd { bank: 0, col: 0, ap: true });
        let crcrl = c.dev.mode_registers().crcrl(&c.cfg.opts) as i64;
        let l = (c.dev.mode_registers().clmrs() as i64 + crcrl + 4) * c.tck as i64;
        gap_cmd(c, tr, l, neg, C::Pde);
        c.nop(8);
        c.cmd(C::Pdx);
        flush(c);
    });
    case!(tWRSRE, "WRITE to power-down entry", lenient, |c, neg| {
        let t = act(c, 0);
        go(c, t, lim(c, "tRCDWR"));
        let tw = c.wr(0, 0, true, &words());
        let m = c.dev.mode_registers();
        let tck = c.tck as i64;
        let l = (m.wlmrs() as i64 + m.crcwl() as i64 + 4) * tck + (lim(c, "tWR") + tck - 1) / tck * tck;
        gap_cmd(c, tw, l, neg, C::Pde);
        c.nop(8);
        c.cmd(C::Pdx);
        flush(c);
    });
    case!(tCKSRE, "CK stops before tCKSRE clocks of self refresh", lenient, |c, neg| {
        c.cmd(C::Sre);
        let n = c.nck("tCKSRE") - neg as u64;
        c.nop(n);
        c.stop_clock(40);
        c.nop(8);
    });
    case!(tCKSRX, "CK restarted less than tCKSRX before SRX", lenient, |c, neg| {
        c.cmd(C::Sre);
        c.nop(c.nck("tCKSRE") + c.nck("tCKE") + 2);
        c.stop_clock(40);
        let n = c.nck("tCKSRX") - neg as u64;
        c.nop(n);
        c.cmd(C::Pdx);
        c.nop(8);
    });
    // hibernate self refresh (7.12.1): MR8 A3, SRE, CKE_n low for tXHP, CKE_n high for at least tXSH, SRX
    fn hib_enter(c: &mut Ctl) -> u64 {
        let m8 = c.dev.mode_registers().reg[8] as u32;
        c.mrs(8, m8 | 8);
        c.cmd(C::Sre);
        c.nop(c.nck("tCKSRE") + c.nck("tCKE") + 2);
        c.cmd(C::Pdx)
    }
    case!(tXHP, "CKE_n low pulse width of the hibernate exit", |c, neg| {
        let t = hib_enter(c);
        let t1 = gap_cmd(c, t, lim(c, "tXHP"), neg, C::Pde);
        c.nop(4);
        let _ = t1;
        let ts = c.slot;
        go(c, ts, lim(c, "tXSH") / c.tck as i64 * c.tck as i64 + c.tck as i64);
        c.cmd(C::Pdx);
        c.nop(c.nck("tXS") + 2);
    });
    case!(tXSH, "hibernate exit to self refresh exit", |c, neg| {
        let t = hib_enter(c);
        let t1 = gap_cmd(c, t, lim(c, "tXHP"), false, C::Pde);
        let tsh = (lim(c, "tXSH") + c.tck as i64 - 1) / c.tck as i64 * c.tck as i64;
        gap_cmd(c, t1, tsh, neg, C::Pdx);
        c.nop(c.nck("tXS") + 2);
    });
    case!(tXS, "self refresh exit to a command", lenient, |c, neg| {
        c.cmd(C::Sre);
        c.nop(c.nck("tCKSRE") + c.nck("tCKE") + 2);
        let t = c.cmd(C::Pdx);
        gap_cmd(c, t, lim(c, "tXS"), neg, C::PreAll);
        flush(c);
    });

    // ------------------------------------------------------------------------------------------------ training
    case!(tLTLTR, "LDFF to LDFF", |c, neg| {
        let t = act(c, 0);
        go(c, t, lim(c, "tRCDLTR"));
        let t1 = c.cmd(C::Ldff { pos: 0, dq: 1, dbi: false, edc: false });
        gap_cmd(c, t1, lim(c, "tLTLTR"), neg, C::Ldff { pos: 1, dq: 1, dbi: false, edc: false });
        flush(c);
    });
    case!(tLTLFTR, "LDFF at burst position 7 to LDFF", |c, neg| {
        let t = act(c, 0);
        go(c, t, lim(c, "tRCDLTR"));
        let t1 = ldff_all(c, 8);
        gap_cmd(c, t1, lim(c, "tLTLFTR"), neg, C::Ldff { pos: 0, dq: 1, dbi: false, edc: false });
        flush(c);
    });
    case!(tLTRTR, "LDFF at burst position 7 to RDTR", |c, neg| {
        let t = act(c, 0);
        go(c, t, lim(c, "tRCDLTR"));
        let t1 = ldff_all(c, 8);
        gap_cmd(c, t1, lim(c, "tLTRTR"), neg, C::Rdtr);
        flush(c);
    });
    case!(tRDTLT, "RDTR to LDFF", |c, neg| {
        let t = act(c, 0);
        go(c, t, lim(c, "tRCDRTR"));
        let t1 = c.cmd(C::Rdtr);
        gap_cmd(c, t1, lim(c, "tRDTLT"), neg, C::Ldff { pos: 0, dq: 1, dbi: false, edc: false });
        flush(c);
    });
    case!(tWRTLT, "WRITE to LDFF", |c, neg| {
        let t = act(c, 0);
        go(c, t, lim(c, "tRCDWR"));
        let tw = c.wr(0, 0, false, &words());
        gap_cmd(c, tw, lim(c, "tWRTLT"), neg, C::Ldff { pos: 0, dq: 1, dbi: false, edc: false });
        flush(c);
    });
    case!(tWTRTR, "WRTR to RDTR", |c, neg| {
        let t = act(c, 0);
        go(c, t, lim(c, "tRCDWTR"));
        let t0 = c.slot;
        c.write_data(t0 + c.dev.mode_registers().wlmrs() as u64 * c.tck, &words(), &[0xF; 8]);
        let t1 = c.cmd(C::Wrtr);
        gap_cmd(c, t1, lim(c, "tWTRTR"), neg, C::Rdtr);
        flush(c);
    });
    case!(tWRWTR, "WRITE to WRTR", |c, neg| {
        let t = act(c, 0);
        go(c, t, lim(c, "tRCDWR"));
        let tw = c.wr(0, 0, false, &words());
        let g = gp(c, lim(c, "tWRWTR"), neg);
        go(c, tw, g);
        let t0 = c.slot;
        c.write_data(t0 + c.dev.mode_registers().wlmrs() as u64 * c.tck, &words(), &[0xF; 8]);
        c.cmd(C::Wrtr);
        flush(c);
    });
    case!(train_nobank, "RDTR without an open bank", |c, neg| {
        if !neg {
            act(c, 0);
            c.nop(c.nck("tRCDRTR"));
        }
        c.cmd(C::Rdtr);
        flush(c);
    });
    case!(train_lp3, "RDTR during REFRESH with LP3", |c, neg| {
        if neg {
            c.mrs(5, 4);
        }
        let t = c.cmd(C::Ref);
        go(c, t, lim(c, "tREFTR"));
        c.cmd(C::Rdtr);
        flush(c);
    });
    case!(train_seq, "READ between LDFF and RDTR", |c, neg| {
        let t = act(c, 0);
        go(c, t, lim(c, "tRCDLTR"));
        let t1 = ldff_all(c, 8);
        go(c, t1, lim(c, "tLTRTR"));
        if neg {
            c.cmd(C::Rd { bank: 0, col: 0, ap: false });
            c.nop(c.nck("tCCDS"));
            c.cmd(C::Rdtr);
        } else {
            let tr = c.cmd(C::Rdtr);
            go(c, tr, lim(c, "tCCDS") + lim(c, "tCCDS"));
            c.cmd(C::Rd { bank: 0, col: 0, ap: false });
        }
        flush(c);
    });
    case!(tWCK2MRS, "WCK stopped less than tWCK2MRS before the MRS", lenient, |c, neg| {
        c.nop(4);
        let ts = c.wck_stop();
        let want = ts + lim(c, "tWCK2MRS") as u64;
        if exact() {
            // the WCK crossing is not on the CK grid: the MRS goes exactly tWCK2MRS (minus one picosecond) after it, one clock period shortened
            let g = (want - neg as u64) as i64 - c.slot as i64;
            go(c, c.slot, g);
        } else {
            let mut slot = want.div_ceil(c.tck) * c.tck;
            if neg {
                slot -= c.tck;
            }
            c.nop_until(slot);
        }
        c.cmd(C::Mrs { mr: 3, op: 0x10 });
        c.nop(c.nck("tMRSTWCK") + 2);
        c.wck_start();
        c.nop(20);
    });
    case!(tMRSTWCK, "WCK restart before tMRSTWCK after the MRS", lenient, |c, neg| {
        c.nop(4);
        let ts = c.wck_stop();
        c.nop_until((ts + lim(c, "tWCK2MRS") as u64 + 3 * c.tck).div_ceil(c.tck) * c.tck);
        let tm = c.cmd(C::Mrs { mr: 3, op: 0x10 });
        let g = lim(c, "tMRSTWCK") - if neg { if exact() { 1 } else { c.tck as i64 / 2 } } else { 0 };
        if exact() {
            // a WCK rising edge exactly at the instant under test
            c.wck_off = (tm as i64 + g).rem_euclid(2 * c.ui as i64);
        }
        c.wck_start_at((tm as i64 + g) as u64);
        c.nop(c.nck("tMRSTWCK") + 12);
    });
    case!(tWCK2CKSYNC, "WCK/CK offset at WCK2CK training exit", lenient, |c, neg| {
        let sync = lim(c, "tWCK2CKSYNC");
        c.mrs(3, 0x10);
        c.nop(4);
        c.wck_shift(sync + neg as i64);
        c.nop(6);
        c.cmd(C::Mrs { mr: 3, op: 0 });
        flush(c);
    });
    case!(tWCK2CK, "WCK/CK drift beyond tWCK2CK", lenient, |c, neg| {
        let d = lim(c, "tWCK2CK");
        let t = act(c, 0);
        c.wck_shift(d + neg as i64);
        c.nop(6);
        go(c, t, lim(c, "tRCDRD") + 8 * c.tck as i64);
        c.cmd(C::Rd { bank: 0, col: 0, ap: false });
        flush(c);
    });
    case!(wck2ck_untrained, "READ after a latency change without retraining", |c, neg| {
        c.mrs(0, c.dev.mode_registers().reg[0] as u32 + 8); // CL + 1
        if !neg {
            c.train_wck();
        }
        let t = act(c, 0);
        go(c, t, lim(c, "tRCDRD"));
        c.cmd(C::Rd { bank: 0, col: 0, ap: false });
        flush(c);
    });
    case!(pll_unlocked, "READ before the PLL/DLL locked", lenient, |c, neg| {
        let t = c.mrs(1, 0x380);
        let a = act(c, 0);
        let _ = a;
        let g = gp(c, lim(c, "tLK"), neg);
        go(c, t, g);
        c.cmd(C::Rd { bank: 0, col: 0, ap: false });
        flush(c);
    });
    case!(tDIVW, "write data setup to the WCK crossing", lenient, |c, neg| {
        let t = act(c, 0);
        go(c, t, lim(c, "tRCDWR"));
        let half = lim(c, "tDIVW") / 2;
        let skew = c.ui as i64 / 2 - half + neg as i64; // setup margin = UI / 2 - skew
        let t0 = c.slot;
        let wl = c.dev.mode_registers().wlmrs() as u64;
        c.write_data_skew(t0 + wl * c.tck, &words(), skew);
        c.cmd(C::Wr { bank: 0, col: 0, ap: false, mask: Mask::None });
        flush(c);
    });
    case!(tDIVW, "write data hold after the WCK crossing", lenient, |c, neg| {
        let t = act(c, 0);
        go(c, t, lim(c, "tRCDWR"));
        let half = lim(c, "tDIVW") / 2;
        let skew = -(c.ui as i64 / 2 - half + neg as i64); // hold margin = UI / 2 + skew
        let t0 = c.slot;
        let wl = c.dev.mode_registers().wlmrs() as u64;
        c.write_data_skew(t0 + wl * c.tck, &words(), skew);
        c.cmd(C::Wr { bank: 0, col: 0, ap: false, mask: Mask::None });
        flush(c);
    });

    // ------------------------------------------------------------------------------------------------ QDR operating mode, training counts
    case!(qdr_pll, "data command in QDR mode with the PLL/DLL off", qdr, |c, neg| {
        if neg {
            c.mrs(1, 0x300);
            c.train_wck();
        }
        let t = act(c, 0);
        go(c, t, lim(c, "tRCDRD"));
        c.cmd(C::Rd { bank: 0, col: 0, ap: false });
        flush(c);
    });
    case!(qdr_rdqs, "RDQS mode enabled in QDR mode", qdr, |c, neg| {
        if neg {
            c.mrs(3, 0x20);
        }
        flush(c);
    });
    case!(qdr_rdqs, "QDR mode selected with RDQS mode enabled", |c, neg| {
        c.mrs(3, 0x20);
        if neg {
            let (mr8, _) = c.mr0_ops();
            c.mrs(8, mr8 | 0x200);
        }
        flush(c);
    });
    case!(preamble_ddr, "DQ preamble enabled in DDR mode", |c, neg| {
        if neg {
            c.mrs(7, 0x20);
        }
        let t = act(c, 0);
        go(c, t, lim(c, "tRCDRD"));
        c.cmd(C::Rd { bank: 0, col: 0, ap: false });
        flush(c);
    });
    case!(dm_reserved, "LDM = UDM = 1", qdr, |c, neg| {
        let t = act(c, 0);
        go(c, t, lim(c, "tRCDWR"));
        let t0 = c.slot;
        c.write_data(t0 + c.dev.mode_registers().wlmrs() as u64 * c.tck, &words16(), &[0xF; 16]);
        c.cmd(C::Wr { bank: 0, col: 0, ap: false, mask: Mask::Double });
        // A12 = LDM (CK_t half pin 7), A13 = UDM (CK_c half pin 7)
        c.dm_cycle(1 << 7, if neg { 1 << 7 } else { 0 });
        flush(c);
    });
    case!(wck_q_missing, "no quarter-phase WCK crossing in QDR mode", qdr, |c, neg| {
        if neg {
            c.q_on = false;
        }
        c.nop(8);
        let t = act(c, 0);
        go(c, t, lim(c, "tRCDRD"));
        c.cmd(C::Rd { bank: 0, col: 0, ap: false });
        flush(c);
    });
    case!(tWCKQ, "quarter-phase WCK late against tCK / 8", qdr, |c, neg| {
        // a ONE picosecond step in both modes: a clock-sized step would move the edge past the next WCK_t edge
        c.q_delay = c.tck as i64 / 8 + lmax(c, "tWCKQ") + neg as i64;
        c.nop(8);
        flush(c);
    });
    case!(tWCKQ, "quarter-phase WCK early against tCK / 8", qdr, |c, neg| {
        c.q_delay = c.tck as i64 / 8 - lmax(c, "tWCKQ") - neg as i64;
        c.nop(8);
        flush(c);
    });
    case!(ldff_incomplete, "LDFF to burst position 7 with positions never loaded", |c, neg| {
        let t = act(c, 0);
        go(c, t, lim(c, "tRCDLTR"));
        if neg {
            c.cmd(C::Ldff { pos: 7, dq: 1, dbi: false, edc: false });
        } else {
            ldff_all(c, 8);
        }
        flush(c);
    });
    case!(ldff_incomplete, "LDFF to burst position 15 with positions never loaded", qdr, |c, neg| {
        let t = act(c, 0);
        go(c, t, lim(c, "tRCDLTR"));
        if neg {
            c.cmd(C::Ldff { pos: 15, dq: 1, dbi: false, edc: false });
        } else {
            ldff_all(c, 16);
        }
        flush(c);
    });
    fn count_case(c: &mut Ctl, neg: bool, n: u32) {
        let t = act(c, 0);
        go(c, t, lim(c, "tRCDLTR"));
        let t1 = ldff_all(c, n);
        go(c, t1, lim(c, "tLTRTR"));
        let t2 = c.cmd(C::Rdtr);
        let mut last = t2;
        if neg {
            last = gap_cmd(c, t2, lim(c, "tCCDS"), false, C::Rdtr);
        }
        go(c, last, 2 * lim(c, "tCCDS"));
        c.cmd(C::Rd { bank: 0, col: 0, ap: false });
        flush(c);
    }
    case!(ldff_rdtr_count, "LDFF15 and RDTR counts differ modulo 6 (DDR: LDFF7)", |c, neg| { count_case(c, neg, 8) });
    case!(ldff_rdtr_count, "LDFF15 and RDTR counts differ modulo 6", qdr, |c, neg| { count_case(c, neg, 16) });
    // seven stages loaded (the six stage FIFO loops) and one read: 7 = 1 modulo 6, balanced; two reads are not
    case!(ldff_rdtr_count, "seven LDFF15 against one or two RDTR (modulo 6)", |c, neg| {
        let t = act(c, 0);
        go(c, t, lim(c, "tRCDLTR"));
        for _ in 0..7 {
            ldff_all(c, 8);
            c.nop(c.nck("tLTLFTR").max(c.nck("tLTRTR")));
        }
        let t2 = c.cmd(C::Rdtr);
        let mut last = t2;
        if neg {
            last = gap_cmd(c, t2, lim(c, "tCCDS"), false, C::Rdtr);
        }
        go(c, last, 2 * lim(c, "tCCDS"));
        c.cmd(C::Rd { bank: 0, col: 0, ap: false });
        flush(c);
    });
    fn wrtr_count_case(c: &mut Ctl, neg: bool) {
        let t = act(c, 0);
        go(c, t, lim(c, "tRCDWTR"));
        let t0 = c.slot;
        let n = c.nui();
        let w: Vec<u32> = words16()[..n].to_vec();
        c.write_data(t0 + c.dev.mode_registers().wlmrs() as u64 * c.tck, &w, &vec![0xF; n]);
        let t1 = c.cmd(C::Wrtr);
        go(c, t1, lim(c, "tWTRTR"));
        let t2 = c.cmd(C::Rdtr);
        let mut last = t2;
        if neg {
            last = gap_cmd(c, t2, lim(c, "tCCDS"), false, C::Rdtr);
        }
        go(c, last, 2 * lim(c, "tCCDS"));
        c.cmd(C::Rd { bank: 0, col: 0, ap: false });
        flush(c);
    }
    case!(wrtr_rdtr_count, "WRTR and RDTR counts differ modulo 6", |c, neg| { wrtr_count_case(c, neg) });
    case!(wrtr_rdtr_count, "WRTR and RDTR counts differ modulo 6 (QDR)", qdr, |c, neg| { wrtr_count_case(c, neg) });
    // ---- the timings of the training and data paths at the QDR unit interval tCK / 8
    case!(tLTLFTR, "LDFF at burst position 15 to LDFF", qdr, |c, neg| {
        let t = act(c, 0);
        go(c, t, lim(c, "tRCDLTR"));
        let t1 = ldff_all(c, 16);
        gap_cmd(c, t1, lim(c, "tLTLFTR"), neg, C::Ldff { pos: 0, dq: 1, dbi: false, edc: false });
        flush(c);
    });
    case!(tLTRTR, "LDFF at burst position 15 to RDTR", qdr, |c, neg| {
        let t = act(c, 0);
        go(c, t, lim(c, "tRCDLTR"));
        let t1 = ldff_all(c, 16);
        gap_cmd(c, t1, lim(c, "tLTRTR"), neg, C::Rdtr);
        flush(c);
    });
    case!(tDIVW, "QDR write data setup to the quarter-phase WCK crossing", qdr lenient, |c, neg| {
        let t = act(c, 0);
        go(c, t, lim(c, "tRCDWR"));
        let half = lim(c, "tDIVW") / 2;
        let skew = c.dui() as i64 / 2 - half + neg as i64;
        let t0 = c.slot;
        let wl = c.dev.mode_registers().wlmrs() as u64;
        c.write_data_skew(t0 + wl * c.tck, &words16(), skew);
        c.cmd(C::Wr { bank: 0, col: 0, ap: false, mask: Mask::None });
        flush(c);
    });
    case!(tDIVW, "QDR write data hold after the quarter-phase WCK crossing", qdr lenient, |c, neg| {
        let t = act(c, 0);
        go(c, t, lim(c, "tRCDWR"));
        let half = lim(c, "tDIVW") / 2;
        // the eye of UI k begins ui - ui / 2 after the crossing of UI k - 1 (the unit interval 91 ps of some bins is odd)
        let skew = -((c.dui() - c.dui() / 2) as i64 - half + neg as i64);
        let t0 = c.slot;
        let wl = c.dev.mode_registers().wlmrs() as u64;
        c.write_data_skew(t0 + wl * c.tck, &words16(), skew);
        c.cmd(C::Wr { bank: 0, col: 0, ap: false, mask: Mask::None });
        flush(c);
    });
    case!(wck2ck_untrained, "READ after QDR / DDR mode change without retraining", |c, neg| {
        let (mr8, _) = c.mr0_ops();
        c.mrs(8, mr8 | 0x200);
        c.qdr = true;
        c.q_on = true;
        if !neg {
            c.mrs(1, 0x380);
            c.nop(c.nck("tLK"));
            c.train_wck();
        }
        let t = act(c, 0);
        go(c, t, lim(c, "tRCDRD"));
        c.cmd(C::Rd { bank: 0, col: 0, ap: false });
        flush(c);
    });
    v
}

thread_local! {
    /// Run the DDR cases of the catalogue with the device brought up in QDR mode (the QDR sweep).
    static QDR_SWEEP: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

fn build(c: &Case) -> Ctl {
    let mut cf: Config = cfg(Width::X32, c.density, c.grade);
    if c.rule == Rule::pll_unlocked {
        cf.opts.require_training = false;
    }
    let mut ctl = Ctl::new(cf);
    if !c.raw {
        if c.qdr || QDR_SWEEP.with(|q| q.get()) {
            ctl.bring_up_qdr();
        } else {
            ctl.bring_up();
        }
        ctl.dev.take_violations();
    }
    ctl
}

fn run_all_cases(exact_mode: bool) {
    EXACT.with(|e| e.set(exact_mode));
    let mut failures = Vec::new();
    let mut covered = BTreeSet::new();
    let sweep = QDR_SWEEP.with(|q| q.get());
    let all = cases();
    for case in &all {
        if sweep && !qdr_sweep_applies(case) {
            continue;
        }
        covered.insert(case.rule);
        eprintln!("case {} / {}", case.rule.name(), case.name);
        // negative
        let mut c = build(case);
        (case.f)(&mut c, true);
        let neg = c.rules();
        if !neg.contains(&case.rule) {
            failures.push(format!("{} / {}: the negative run did not report {} (got {:?}: {:?})", case.rule.name(), case.name, case.rule.name(), neg, c.violations()));
        }
        // positive
        let mut c = build(case);
        (case.f)(&mut c, false);
        let pos = c.rules();
        let bad: Vec<_> = if case.lenient { pos.iter().filter(|r| **r == case.rule).collect() } else { pos.iter().collect() };
        if !bad.is_empty() {
            failures.push(format!("{} / {}: the at-limit run reported {:?}: {:?}", case.rule.name(), case.name, pos, c.violations()));
        }
    }
    let missing: Vec<_> = Rule::ALL.iter().filter(|r| !covered.contains(r)).map(|r| r.name()).collect();
    println!("{} cases, {} of {} rules covered; missing: {:?}", all.len(), covered.len(), Rule::ALL.len(), missing);
    assert!(failures.is_empty(), "\n{}", failures.join("\n"));
    if sweep {
        return;
    }
    assert!(missing.is_empty(), "rules without a case: {missing:?}");
    // every timing.toml row that names a rule is covered by a case of that rule
    let uncovered: Vec<_> = gddr5x::generated::PARAMS
        .iter()
        .filter(|p| matches!(gddr5x::rules::classify_param(p.rule), Some(gddr5x::rules::Class::Rule(r)) if !covered.contains(&r)))
        .map(|p| p.name)
        .collect();
    assert!(uncovered.is_empty(), "timing rows whose rule has no case: {uncovered:?}");
    let _ = Bits::x(1);
}

#[test]
fn every_rule_has_a_negative_and_an_at_limit_positive_test() {
    run_all_cases(false);
}

/// The same cases with the negative run one picosecond away from the limit: kills a checker limit that is off by less than a clock.
#[test]
fn exact_one_picosecond_negatives() {
    run_all_cases(true);
}

/// The DDR cases that are meaningful with the device in QDR mode: everything except the cases that are about the mode itself, the power-up, the PLL/DLL
/// enable / lock (QDR mode has the PLL/DLL on by construction) and the WCK stop / restart of WCK2CK training (the harness stops the quarter phase with
/// WCK, but these cases move the WCK edge relative to CK, which moves the quarter phase with it: covered by the DDR run).
fn qdr_sweep_applies(c: &Case) -> bool {
    use Rule::*;
    !c.raw
        && !c.qdr
        && !matches!(c.rule, tLK | pll_unlocked | tWCK2MRS | tMRSTWCK | tWCK2CKSYNC | tWCK2CK | wck2ck_untrained | qdr_rdqs | preamble_ddr | ldff_incomplete | ldff_rdtr_count | wrtr_rdtr_count
                | tLTLFTR | tLTRTR | train_seq | tDIVW)
}

/// The catalogue of DDR cases (every timing and state rule) again with the device in QDR mode: the limits do not depend on the operating mode (both
/// bursts last two tCK), and the QDR data path must not disturb any of them.
#[test]
fn qdr_mode_sweep_of_the_catalogue() {
    QDR_SWEEP.with(|q| q.set(true));
    run_all_cases(false);
    run_all_cases(true);
    QDR_SWEEP.with(|q| q.set(false));
}
