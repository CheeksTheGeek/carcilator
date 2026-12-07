// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! EDGE-DDR2: limits the CHK suite cannot reach at its clock (ps-exact initialization waits, the clock period limits at DDR2-800 where the pulse
//! limits shadow them, the DDR2-400 clock maximum, the CKE high pulse, the DLL re-enable lock, the hot refresh interval).
mod common;
use common::*;
use ddr2::{Config, Density, Options, Rule, Width};
use std::collections::BTreeSet;

fn bin400(tck: u32, init_clock: u64, init_pall: u64) -> Harness {
    let o = Options { init_clock_ps: init_clock, init_pall_ps: init_pall, ..fast_options() };
    Harness::new(Config::new(Width::X8, Density::Gb1, "DDR2-400B", tck).unwrap().with_options(o))
}

fn s400() -> MrSetup {
    MrSetup { cl: 3, wr: 2, ..MrSetup::default() }
}

#[test]
fn init_clock_wait_is_ps_exact() {
    // tCK 7999 ps: CKE rises after exactly 2 periods of stable clock = 15998 ps
    for (limit, bad) in [(15998u64, false), (15999, true)] {
        let mut h = bin400(7999, limit, 20_000);
        h.init_with(&s400(), &InitKnobs { cke_delta: -(limit as i64 / 7999 + 3 - 3), ..InitKnobs::default() });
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
fn init_pall_wait_is_ps_exact() {
    // PRECHARGE ALL exactly 2 periods = 15998 ps after CKE high
    for (limit, bad) in [(15998u64, false), (15999, true)] {
        let mut h = bin400(7999, 20_000, limit);
        // pall cycles = div_ceil(limit / tck) + 1 + delta: choose delta so that the wait is exactly 2 periods
        let base = limit.div_ceil(7999) + 1;
        h.init_with(&s400(), &InitKnobs { pall_delta: 2 - base as i64, ..InitKnobs::default() });
        h.des(4);
        let r = h.rules();
        if bad {
            assert_eq!(r, BTreeSet::from([Rule::init_pall]), "{}", h.fmt_viol());
        } else {
            assert!(r.is_empty(), "{}", h.fmt_viol());
        }
    }
}

/// A clock cycle of `period` ps built from the nominal edges: the rise of edge e moves by `period - tck` (both edges of the cycle), the falls
/// are placed so the pulses keep the legal fractions.
fn periods_800(h: &mut Harness, e: u64, d: i64, fall_prev: i64, fall_cur: i64) {
    h.shift_both.insert(e, d);
    h.shift_fall.insert(e - 1, fall_prev);
    h.shift_fall.insert(e, fall_cur);
}

#[test]
fn clock_period_limits_at_ddr2_800_are_shadowed_by_the_pulse_limits() {
    // tJIT(per) = +-100 ps: the periods 2400 and 2600 ps are legal only with both pulses at their limits (0.48 / 0.52 tCK avg)
    let mut h = Harness::ready(&MrSetup { cl: 6, wr: 6, ..MrSetup::default() }, Width::X8, Density::Gb1, "DDR2-800E", 2500);
    let e = h.next_cycle() + 4;
    periods_800(&mut h, e, -100, -50, 50);
    h.des(12);
    h.assert_clean();
    // one ps beyond: the period is reported, and so are the pulses that necessarily go with it
    let mut h = Harness::ready(&MrSetup { cl: 6, wr: 6, ..MrSetup::default() }, Width::X8, Density::Gb1, "DDR2-800E", 2500);
    let e = h.next_cycle() + 4;
    periods_800(&mut h, e, -101, -50, 50);
    h.des(12);
    assert_eq!(h.rules(), BTreeSet::from([Rule::tCK_abs, Rule::tCL_abs]), "{}", h.fmt_viol());
    // a period 101 ps long: the other pulse is the long one
    let mut h = Harness::ready(&MrSetup { cl: 6, wr: 6, ..MrSetup::default() }, Width::X8, Density::Gb1, "DDR2-800E", 2500);
    let e = h.next_cycle() + 4;
    periods_800(&mut h, e, 101, 50, -50);
    h.des(12);
    assert!(h.rules().contains(&Rule::tCK_abs), "{}", h.fmt_viol());
}

#[test]
fn clock_period_maximum_at_ddr2_400() {
    // DDR2-400 bounds the period to [tCK(min), 8000 ps]
    for (d, bad) in [(1i64, false), (2, true)] {
        let mut h = bin400(7999, 20_000, 20_000);
        let c = h.init(&s400());
        h.until(c + 210);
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
fn cke_high_pulse_needs_tcke_clocks() {
    for (gap, bad) in [(3u64, false), (2, true)] {
        let mut h = Harness::ready(&MrSetup { cl: 6, wr: 6, ..MrSetup::default() }, Width::X8, Density::Gb1, "DDR2-800E", 2500);
        let e = h.next_cycle() + 2;
        h.cmd_cke(e, false, Cmd::Nop);
        h.cmd_cke(e + 4, true, Cmd::Nop);
        h.cmd_cke(e + 4 + gap, false, Cmd::Nop);
        h.des(gap + 2);
        if bad {
            assert_eq!(h.rules(), BTreeSet::from([Rule::tCKE]), "{}", h.fmt_viol());
        } else {
            h.assert_clean();
        }
    }
}

#[test]
fn dll_enable_restarts_the_lock() {
    // EMR(1) with the DLL disabled, then enabled again: a READ needs 200 clocks after the enabling EMRS
    for (gap, bad) in [(200u64, false), (199, true)] {
        let s = MrSetup { cl: 6, wr: 6, ..MrSetup::default() };
        let mut h = Harness::ready(&s, Width::X8, Density::Gb1, "DDR2-800E", 2500);
        let m = h.next_cycle() + 2;
        h.at_cycle(m, Cmd::Mrs { sel: 1, op: s.emr1(0, true) });
        h.at_cycle(m + 2, Cmd::Mrs { sel: 1, op: s.emr1(0, false) });
        h.at_cycle(m + 4, Cmd::Act { ba: 0, row: 1 });
        h.at_cycle(m + 2 + gap, Cmd::Rd { ba: 0, col: 0, ap: false });
        h.des(30);
        if bad {
            assert_eq!(h.rules(), BTreeSet::from([Rule::dll_lock]), "{}", h.fmt_viol());
        } else {
            h.assert_clean();
        }
    }
}

#[test]
fn hot_devices_refresh_twice_as_often() {
    for (hot, lim_us) in [(false, 70_200_000u64), (true, 35_100_000)] {
        let o = Options { hot, ..fast_options() };
        let mut h = Harness::new(Config::new(Width::X8, Density::Gb1, "DDR2-800E", 2500).unwrap().with_options(o));
        let c = h.init(&MrSetup { cl: 6, wr: 6, ..MrSetup::default() });
        h.until(c + 210);
        let r = h.next_cycle() + 1;
        h.at_cycle(r, Cmd::Ref);
        let lim = lim_us / 2500;
        h.at_cycle(r + lim, Cmd::Ref);
        h.des(2);
        h.assert_clean();
        h.at_cycle(r + lim + lim + 1, Cmd::Ref);
        h.des(2);
        assert_eq!(h.rules(), BTreeSet::from([Rule::tREFI_postpone]), "hot={hot}: {}", h.fmt_viol());
    }
}

#[test]
fn power_down_exit_needs_the_open_row_state_and_data_survives() {
    // active power down keeps the row open: a read after the exit hits the same row
    let s = MrSetup { cl: 6, wr: 6, ..MrSetup::default() };
    let mut h = Harness::ready(&s, Width::X8, Density::Gb1, "DDR2-800E", 2500);
    let a = h.next_cycle() + 1;
    h.at_cycle(a, Cmd::Act { ba: 5, row: 9 });
    let w = a + 6;
    h.write(w, 5, 8, false, &[0x61, 0x62, 0x63, 0x64], &WriteOpts::new(2500));
    let e = w + 14;
    h.cmd_cke(e, false, Cmd::Nop);
    h.cmd_cke(e + 20, true, Cmd::Nop);
    h.at_cycle(e + 20 + 2, Cmd::Rd { ba: 5, col: 8, ap: false });
    h.take_reads();
    h.des(20);
    let got: Vec<u32> = h.take_reads().iter().map(|x| x.1.val).collect();
    assert!(got.windows(4).any(|w| w == [0x61, 0x62, 0x63, 0x64]), "{got:x?}");
    h.assert_clean();
}

#[test]
fn tdqss_early_side_is_ps_exact() {
    for (off, bad) in [(-625i64, false), (-626, true)] {
        let mut h = Harness::ready(&MrSetup { cl: 6, wr: 6, ..MrSetup::default() }, Width::X8, Density::Gb1, "DDR2-800E", 2500);
        let a = h.next_cycle() + 1;
        h.at_cycle(a, Cmd::Act { ba: 0, row: 1 });
        let mut o = WriteOpts::new(2500);
        o.off = off;
        h.write(a + 6, 0, 0, false, &[1, 2, 3, 4], &o);
        h.des(12);
        if bad {
            assert_eq!(h.rules(), BTreeSet::from([Rule::tDQSS]), "{}", h.fmt_viol());
        } else {
            h.assert_clean();
        }
    }
}

#[test]
fn write_postamble_maximum_is_ps_exact() {
    // tWPST max = 0.6 tCK = 1500 ps: the strobe leaves the driven state at most 1500 ps after the last falling edge
    for (post, bad) in [(1500i64, false), (1501, true)] {
        let mut h = Harness::ready(&MrSetup { cl: 6, wr: 6, ..MrSetup::default() }, Width::X8, Density::Gb1, "DDR2-800E", 2500);
        let a = h.next_cycle() + 1;
        h.at_cycle(a, Cmd::Act { ba: 0, row: 1 });
        let mut o = WriteOpts::new(2500);
        o.post = post;
        h.write(a + 6, 0, 0, false, &[1, 2, 3, 4], &o);
        h.des(12);
        if bad {
            assert_eq!(h.rules(), BTreeSet::from([Rule::tWPST]), "{}", h.fmt_viol());
        } else {
            h.assert_clean();
        }
    }
}
