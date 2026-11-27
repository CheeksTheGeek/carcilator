// SPDX-License-Identifier: GPL-3.0-or-later
//! Differential test (G2): `skp_sched` against the C header-only functions, through the `c/shims.c` wrappers. Rates are
//! covered over their whole 9-bit domain (rate id, flag bits and every unknown encoding), flags/indices over small ranges.

mod common;

use common::{is_gen8_rate, Rng};
use pcievhost::skp_sched::*;
use pcievhost_cref::skp_sched as c;

#[test]
fn encoding_kind_and_alternation_every_rate() {
    for rate in -2..=0x1FFi32 {
        if is_gen8_rate(rate) {
            continue; // Gen8 exists only in the Rust model
        }
        assert_eq!(skp_encoding_for_rate(rate) as i32, unsafe { c::cref_SkpEncodingForRate(rate) }, "rate {rate:#x}");
        for flit in [0, 1, 2, -1] {
            assert_eq!(skp_os_alternates(rate, flit), unsafe { c::cref_SkpOsAlternates(rate, flit) }, "rate {rate:#x} flit {flit}");
            for index in -4..=40 {
                assert_eq!(
                    skp_os_kind(rate, flit, index) as i32,
                    unsafe { c::cref_SkpOsKind(rate, flit, index) },
                    "rate {rate:#x} flit {flit} index {index}"
                );
            }
        }
    }
    let mut r = Rng::new(0x05c9_0001);
    for _ in 0..50_000 {
        let (rate, flit, index) = (r.i32(), r.i32(), r.i32());
        if is_gen8_rate(rate) {
            continue;
        }
        assert_eq!(skp_encoding_for_rate(rate) as i32, unsafe { c::cref_SkpEncodingForRate(rate) });
        assert_eq!(skp_os_alternates(rate, flit), unsafe { c::cref_SkpOsAlternates(rate, flit) });
        assert_eq!(skp_os_kind(rate, flit, index) as i32, unsafe { c::cref_SkpOsKind(rate, flit, index) });
    }
}

#[test]
fn scheduling_interval_and_legality() {
    for rate in -2..=0x1FFi32 {
        if is_gen8_rate(rate) {
            continue;
        }
        for sris in [0, 1, 2, -1] {
            assert_eq!(skp_sched_interval_symbols(rate, sris), unsafe { c::cref_SkpSchedIntervalSymbols(rate, sris) }, "rate {rate:#x} sris {sris}");
        }
    }
    // The legality checker over every interval of a window spanning every bound (the largest bound is 750 blocks = 12000
    // symbols), for one rate per encoding plus flag-bit variants and an unknown rate.
    let rates = [0x02, 0x06, 0x0E, 0x1E, 0x3E, 0x2F, 0x3F, 0x82, 0x4E, 0x00, 0x0A];
    for rate in rates {
        for sris in [0, 1, 2] {
            for interval in -5..=12_100 {
                assert_eq!(
                    skp_sched_interval_legal(rate, sris, interval),
                    unsafe { c::cref_SkpSchedIntervalLegal(rate, sris, interval) },
                    "rate {rate:#x} sris {sris} interval {interval}"
                );
            }
        }
    }
    let mut r = Rng::new(0x05c9_0002);
    for _ in 0..100_000 {
        let (rate, sris, interval) = (r.range(-2, 0x200), r.range(0, 2), r.i32());
        if is_gen8_rate(rate) {
            continue;
        }
        assert_eq!(skp_sched_interval_legal(rate, sris, interval), unsafe { c::cref_SkpSchedIntervalLegal(rate, sris, interval) });
    }
}

#[test]
fn flit_interval_table_and_clock_mode() {
    let modes = [SkpClockMode::CcSrns1b1b, SkpClockMode::CcSrns128b130b, SkpClockMode::Sris1b1b, SkpClockMode::Sris128b130b];
    for mode in modes {
        for width in -3..=40 {
            assert_eq!(skp_flit_interval_flits(mode, width), unsafe { c::cref_SkpFlitIntervalFlits(mode as i32, width) }, "mode {mode:?} width {width}");
        }
    }
    // The C range guard on the clocking mode: out-of-range selectors give 0. `SkpClockMode` cannot name them, so the Rust
    // port has nothing to compare; pin the C behaviour here so a change to the guard is noticed.
    for bad in [-1, 4, 5, 100] {
        for width in [16, 8, 4, 2, 1] {
            assert_eq!(unsafe { c::cref_SkpFlitIntervalFlits(bad, width) }, 0, "mode {bad}");
        }
    }
    for rate in -2..=0x1FFi32 {
        if is_gen8_rate(rate) {
            continue;
        }
        for sris in [0, 1, 2, -1] {
            assert_eq!(skp_clock_mode_for(rate, sris) as i32, unsafe { c::cref_SkpClockModeFor(rate, sris) }, "rate {rate:#x} sris {sris}");
        }
    }
}
