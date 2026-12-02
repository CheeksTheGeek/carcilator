// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! hPPR (JESD239F §7.7, Tables 126-128, IRA 25 / 26): the repair consumes the e-fuse resource of the bank (permanent: it survives RESET_n), an
//! incomplete procedure does not, the array is not retained during hPPR, and the resource is read through Info Read.
#![allow(clippy::needless_range_loop)]

use gddr7::bench::*;
use gddr7::ca::*;
use gddr7::mgmt::{Feat, HPPR_KEYS};
use gddr7::*;

fn bench(mask: u16) -> (Bench, Lats) {
    let mut cfg = Config::new(500, Density::Gb16).unwrap();
    cfg.options.feat = Feat { hppr_mask: mask, ..Feat::default() };
    let mut b = Bench::new(cfg);
    let l = Bench::default_lats(b.dev.timings());
    b.bring_up(&l, &[]);
    b.take_violations();
    (b, l)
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
    b.idle_to(b.cyc + 40);
    v
}

/// The complete procedure for (bank, row); `pre_early` shortens the repair time by one nCK4.
fn repair(b: &mut Bench, bank: u8, row: u32, pre_early: bool) {
    let tm = b.dev.timings().clone();
    let tck4 = tm.tck4_ps as i64;
    let mut cy = b.cyc + 4;
    for k in 0..4 {
        b.row(cy, RowCmd::Mrs { mr: 31, op: HPPR_KEYS[k] });
        cy += if k == 3 { tm.tmod } else { tm.tmrd } + 1;
    }
    b.row(cy, RowCmd::Act { bank, row });
    let m = 40;
    b.advance((tm.tpgm_ps as i64 - m * tck4 - if pre_early { tck4 } else { 0 }) as u64);
    b.row(cy + m, RowCmd::Preab);
    b.row(cy + m + tm.trp, RowCmd::Mrs { mr: 31, op: 0 });
    b.advance((tm.tpgmpst_ps as i64 - 8 * tck4) as u64);
    b.idle_to(cy + m + tm.trp + 8);
}

fn reset(b: &mut Bench, l: &Lats) {
    b.bring_up(l, &[]);
    b.take_violations();
}

#[test]
fn resource_is_read_through_ira_25_and_26_and_consumed_by_a_complete_repair() {
    let (mut b, l) = bench(0xffff);
    assert_eq!((ird(&mut b, &l, 25), ird(&mut b, &l, 26)), (0xff, 0xff));
    repair(&mut b, 5, 0x123, false);
    assert!(b.take_violations().is_empty());
    assert_eq!(b.dev.hppr().avail >> 5 & 1, 0, "the e-fuse of bank 5 is used at the exit");
    reset(&mut b, &l);
    assert_eq!(ird(&mut b, &l, 25), 0xdf, "bank 5 has no resource left after the reset (permanent)");
    assert_eq!(ird(&mut b, &l, 26), 0xff);
    assert_eq!(b.dev.hppr().repaired, vec![(5, 0x123)]);
    // a second repair in another bank, bank 5 again has none
    repair(&mut b, 12, 7, false);
    reset(&mut b, &l);
    assert_eq!((ird(&mut b, &l, 25), ird(&mut b, &l, 26)), (0xdf, 0xef));
    assert_eq!(b.dev.hppr().repaired, vec![(5, 0x123), (12, 7)]);
}

#[test]
fn a_repair_with_too_short_tpgm_does_not_complete() {
    let (mut b, l) = bench(0xffff);
    repair(&mut b, 3, 1, true);
    let v: Vec<Rule> = b.take_violations().iter().map(|v| v.rule).collect();
    assert_eq!(v, vec![Rule::tPGM]);
    reset(&mut b, &l);
    assert_eq!(ird(&mut b, &l, 25), 0xff, "the resource is preserved");
    assert!(b.dev.hppr().repaired.is_empty());
}

#[test]
fn default_device_advertises_no_hppr_resource() {
    let (mut b, l) = bench(0);
    assert_eq!((ird(&mut b, &l, 25), ird(&mut b, &l, 26)), (0, 0));
}

#[test]
fn the_array_is_not_retained_during_hppr() {
    let (mut b, _) = bench(0xffff);
    b.dev.memory_mut().load(0, 0, 0, [7; 8]);
    assert!(b.dev.memory().has(0, 0, 0));
    repair(&mut b, 1, 1, false);
    assert!(!b.dev.memory().has(0, 0, 0), "defined here: the contents are lost");
}
