// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! CA interval oscillator (JESD239F §5.5.2, Tables 69-71): MR23 OP6 start / stop, the count in IRA 40 - 42, tCAOSCO and tCAOSCINT.
#![allow(clippy::needless_range_loop)]

use gddr7::bench::*;
use gddr7::ca::*;
use gddr7::*;

fn up() -> (Bench, Lats) {
    let mut b = Bench::new(Config::new(250, Density::Gb16).unwrap());
    let l = Bench::default_lats(b.dev.timings());
    b.bring_up(&l, &[]);
    b.take_violations();
    (b, l)
}

fn mr23(b: &mut Bench, on: bool) -> i64 {
    let c = b.cyc + 3;
    b.row(c, RowCmd::Mrs { mr: 23, op: (on as u16) << 6 });
    c
}

fn ird(b: &mut Bench, l: &Lats, ira: u8) -> u8 {
    let c = b.cyc + 3;
    b.col(c, ColCmd::Ird { ira });
    b.idle_to(c + (l.rl + l.dqerl) as i64 + 8);
    let ui = b.read_ui(c + l.rl as i64, 16, l.dqerl as i64);
    let mut v = 0u8;
    for p in 0..8 {
        if ui[0][p] == Some(Level::P1) {
            v |= 1 << p;
        }
    }
    b.idle_to(b.cyc + 20);
    v
}

fn rules(b: &mut Bench) -> Vec<Rule> {
    b.take_violations().iter().map(|v| v.rule).collect()
}

#[test]
fn the_count_follows_the_run_and_is_valid_only_after_the_stop() {
    let (mut b, l) = up();
    assert_eq!([ird(&mut b, &l, 40), ird(&mut b, &l, 41), ird(&mut b, &l, 42)], [0, 0, 0], "no run yet: invalid");
    let c0 = mr23(&mut b, true);
    b.idle_to(c0 + 5000);
    // while running the count is not valid
    assert_eq!(ird(&mut b, &l, 42) & 0x80, 0);
    let c1 = mr23(&mut b, false);
    let tm = b.dev.timings().clone();
    b.idle_to(c1 + tm.tcaosc_ps / tm.tck4_ps as i64 + 2);
    // 1 ns per CK4 cycle at 250 ps: the run lasted (c1 - c0) nCK4 = (c1 - c0) * 1000 ps = (c1 - c0) * 4 oscillator periods of 250 ps
    let n = (c1 - c0) * 4;
    let (lo, mid, hi) = (ird(&mut b, &l, 40), ird(&mut b, &l, 41), ird(&mut b, &l, 42));
    assert_eq!(hi & 0x80, 0x80, "CAOSC_COUNT_VALID");
    assert_eq!(lo as i64 | (mid as i64) << 8 | ((hi & 0x7f) as i64) << 16, n);
    assert!(rules(&mut b).is_empty());
    // a new start resets the count
    b.idle_to(b.cyc + 50);
    mr23(&mut b, true);
    b.idle_to(b.cyc + 20);
    assert_eq!(ird(&mut b, &l, 42) & 0x80, 0);
}

#[test]
fn tcaosco_and_tcaoscint_are_max_40_ns_8_nck4() {
    let (mut b, _) = up();
    assert_eq!(b.dev.timings().tcaosc_ps, 40_000);
    let (mut b4, _) = {
        let cfg = Config::new(500, Density::Gb16).unwrap();
        let mut b = Bench::new(cfg);
        let l = Bench::default_lats(b.dev.timings());
        b.bring_up(&l, &[]);
        (b, l)
    };
    assert_eq!(b4.dev.timings().tcaosc_ps, 40_000, "8 nCK4 = 16 ns at 500 ps");
    let _ = rules(&mut b);
    let _ = rules(&mut b4);
}
