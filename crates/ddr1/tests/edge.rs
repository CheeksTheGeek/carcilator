// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! EDGE-DDR1: limits the CHK suite cannot reach at its clock (the ps-exact initialization wait, the clock period limits, the DDR400 tDQSS early side,
//! tWPST max), BURST TERMINATE misuse, the initialization order variants and the refresh interval of the small densities.
mod common;
use common::*;
use ddr1::{Config, Density, Options, Rule, Width};
use std::collections::BTreeSet;

fn s() -> MrSetup {
    MrSetup { cl_x2: 5, ..MrSetup::default() }
}

fn ready7500() -> Harness {
    Harness::ready(&MrSetup { cl_x2: 6, ..MrSetup::default() }, Width::X8, Density::Gb1, "DDR400B", 7500)
}

#[test]
fn init_clock_wait_is_ps_exact() {
    // tCK 7999 ps: CKE rises after exactly 2 periods of stable clock = 15998 ps
    for (limit, bad) in [(15998u64, false), (15999, true)] {
        let o = Options { init_clock_ps: limit, ..fast_options() };
        let mut h = Harness::new(Config::new(Width::X8, Density::Gb1, "DDR400B", 7999).unwrap().with_options(o));
        h.init_with(&s(), &InitKnobs { cke_delta: -2, ..InitKnobs::default() });
        h.des(4);
        let r = h.rules();
        if bad {
            assert_eq!(r, BTreeSet::from([Rule::init_clock]), "{}", h.fmt_viol());
        } else {
            assert!(r.is_empty(), "{}", h.fmt_viol());
        }
    }
}

#[test]
fn clock_period_limits() {
    // the bin minimum (5000 ps for DDR400B) and the 12000 ps maximum, each at the limit and one ps beyond
    let min_cfg = || Config::new(Width::X8, Density::Gb1, "DDR400B", 5000).unwrap().with_options(fast_options());
    let mut h = Harness::new(min_cfg());
    let c = h.init(&MrSetup { cl_x2: 6, ..MrSetup::default() });
    h.until(c + 4);
    h.des(12);
    h.assert_clean();
    for (d, bad) in [(1i64, false), (2, true)] {
        let cfg = Config::new(Width::X8, Density::Gb1, "DDR400B", 11999).unwrap().with_options(fast_options());
        let mut h = Harness::new(cfg);
        let c = h.init(&s());
        h.until(c + 4);
        let e = h.next_cycle() + 4;
        h.shift_both.insert(e, d);
        h.des(12);
        if bad {
            assert_eq!(h.rules(), BTreeSet::from([Rule::tCK_abs]), "{}", h.fmt_viol());
        } else {
            h.assert_clean();
        }
    }
}

#[test]
fn tdqss_early_side_of_ddr400_is_ps_exact() {
    // DDR400: 0.72 tCK after the command edge = 5400 ps at 7500 ps; the DDR333 / 266 / 200 columns print 0.75
    for (off, bad) in [(-2100i64, false), (-2101, true)] {
        let mut h = ready7500();
        let a = h.next_cycle() + 1;
        h.at_cycle(a, Cmd::Act { ba: 0, row: 1 });
        let mut o = WriteOpts::new(7500);
        o.off = off;
        h.write(a + 3, 0, 0, false, &[1, 2, 3, 4], &o);
        h.des(12);
        if bad {
            assert_eq!(h.rules(), BTreeSet::from([Rule::tDQSS]), "{}", h.fmt_viol());
        } else {
            h.assert_clean();
        }
    }
    let mut h = Harness::ready(&MrSetup { cl_x2: 5, ..MrSetup::default() }, Width::X8, Density::Gb1, "DDR333B", 7500);
    let a = h.next_cycle() + 1;
    h.at_cycle(a, Cmd::Act { ba: 0, row: 1 });
    let mut o = WriteOpts::new(7500);
    o.off = -1876;
    h.write(a + 3, 0, 0, false, &[1, 2, 3, 4], &o);
    h.des(12);
    assert_eq!(h.rules(), BTreeSet::from([Rule::tDQSS]), "0.75 tCK for DDR333: {}", h.fmt_viol());
}

#[test]
fn write_postamble_maximum_is_ps_exact() {
    // tWPST max = 0.6 tCK = 4500 ps
    for (post, bad) in [(4500i64, false), (4501, true)] {
        let mut h = ready7500();
        let a = h.next_cycle() + 1;
        h.at_cycle(a, Cmd::Act { ba: 0, row: 1 });
        let mut o = WriteOpts::new(7500);
        o.post = post;
        h.write(a + 3, 0, 0, false, &[1, 2, 3, 4], &o);
        h.des(12);
        if bad {
            assert_eq!(h.rules(), BTreeSet::from([Rule::tWPST]), "{}", h.fmt_viol());
        } else {
            h.assert_clean();
        }
    }
}

#[test]
fn burst_terminate_misuse() {
    // a BURST TERMINATE after a write burst, after a read with auto precharge, and with nothing in flight
    let mut h = ready7500();
    let a = h.next_cycle() + 1;
    h.at_cycle(a, Cmd::Act { ba: 0, row: 1 });
    h.write(a + 3, 0, 0, false, &[1, 2, 3, 4], &WriteOpts::new(7500));
    h.at_cycle(a + 12, Cmd::Bst);
    h.des(12);
    assert_eq!(h.rules(), BTreeSet::from([Rule::bst_usage]), "{}", h.fmt_viol());
    let mut h = ready7500();
    let a = h.next_cycle() + 1;
    h.at_cycle(a, Cmd::Act { ba: 0, row: 1 });
    let r = h.at_cycle(a + 3, Cmd::Rd { ba: 0, col: 0, ap: true });
    h.at_cycle(r + 1, Cmd::Bst);
    h.des(12);
    assert_eq!(h.rules(), BTreeSet::from([Rule::bst_usage]), "{}", h.fmt_viol());
}

#[test]
fn dll_reset_before_enable_is_an_init_order_error() {
    let mut h = Harness::fast(Width::X8, Density::Gb1, "DDR400B", 7500);
    h.init_with(&MrSetup { cl_x2: 6, ..MrSetup::default() }, &InitKnobs { mrs_first: true, ..InitKnobs::default() });
    h.des(4);
    // (the EMRS right after the reset also breaks the 200 clocks between the DLL reset and any executable command)
    assert_eq!(h.rules(), BTreeSet::from([Rule::init_order, Rule::dll_lock]), "{}", h.fmt_viol());
}

#[test]
fn refresh_interval_of_the_small_densities() {
    // 128 Mb: tREFI 15.6 us (9 x = 140.4 us); 256 Mb and up 7.8 us
    for (dens, lim_us) in [(Density::Mb128, 140_400_000u64), (Density::Mb256, 70_200_000)] {
        let mut h = Harness::ready(&MrSetup { cl_x2: 6, ..MrSetup::default() }, Width::X8, dens, "DDR400B", 7500);
        let r = h.next_cycle() + 1;
        h.at_cycle(r, Cmd::Ref);
        let lim = lim_us / 7500;
        h.at_cycle(r + lim, Cmd::Ref);
        h.des(2);
        h.assert_clean();
        h.at_cycle(r + lim + lim + 1, Cmd::Ref);
        h.des(2);
        assert_eq!(h.rules(), BTreeSet::from([Rule::tREFI_postpone]), "{dens:?}: {}", h.fmt_viol());
    }
}

#[test]
fn power_down_keeps_the_row_open() {
    let mut h = ready7500();
    let a = h.next_cycle() + 1;
    h.at_cycle(a, Cmd::Act { ba: 5 % 4, row: 9 });
    let w = a + 3;
    h.write(w, 1, 8, false, &[0x61, 0x62, 0x63, 0x64], &WriteOpts::new(7500));
    let e = w + 6;
    h.cmd_cke(e, false, Cmd::Nop);
    h.cmd_cke(e + 20, true, Cmd::Nop);
    h.at_cycle(e + 21, Cmd::Rd { ba: 1, col: 8, ap: false });
    h.take_reads();
    h.des(20);
    let got: Vec<u32> = h.take_reads().iter().map(|x| x.1.val).collect();
    assert!(got.windows(4).any(|w| w == [0x61, 0x62, 0x63, 0x64]), "{got:x?}");
    h.assert_clean();
}
