// SPDX-License-Identifier: GPL-3.0-or-later
//! Port of `test/kat/test_skp_sched.c`: per-rate SKP Ordered Set scheduling (Table 4-2 p.308 kinds, 4.2.8.4 pp.540-541
//! intervals, Table 4-21 p.392 in-Data-Stream flit intervals). Same vectors, same expected values.

use pcievhost::ltssm_rate::*;
use pcievhost::skp_sched::*;

/// Table 4-2 (p.308): encoding column.
#[test]
fn encoding_column() {
    assert_eq!(skp_encoding_for_rate(TS_DATA_RATE_GEN1), SkpEncoding::Enc8b10b, "2.5 GT/s must use 8b/10b");
    assert_eq!(skp_encoding_for_rate(TS_DATA_RATE_GEN2), SkpEncoding::Enc8b10b, "5.0 GT/s must use 8b/10b");
    assert_eq!(skp_encoding_for_rate(TS_DATA_RATE_GEN3), SkpEncoding::Enc128b130b, "8.0 GT/s must use 128b/130b");
    assert_eq!(skp_encoding_for_rate(TS_DATA_RATE_GEN4), SkpEncoding::Enc128b130b, "16.0 GT/s must use 128b/130b");
    assert_eq!(skp_encoding_for_rate(TS_DATA_RATE_GEN5), SkpEncoding::Enc128b130b, "32.0 GT/s must use 128b/130b");
    assert_eq!(skp_encoding_for_rate(TS_DATA_RATE_GEN6), SkpEncoding::Enc1b1b, "64.0 GT/s must use 1b/1b");

    // The change-speed / change-auto flag bits must not perturb the mapping.
    assert_eq!(skp_encoding_for_rate(TS_DATA_RATE_GEN6 | TS_DATA_RATE_CHANGE_SPEED), SkpEncoding::Enc1b1b);
    assert_eq!(skp_encoding_for_rate(TS_DATA_RATE_GEN1 | TS_DATA_RATE_CHANGE_AUTO), SkpEncoding::Enc8b10b);
}

/// Table 4-2 (p.308): the per-rate SKP OS kind, with the first four SKP OSs of a Data Stream pinned for every (rate, flit).
#[test]
fn table_4_2_skp_kinds() {
    use SkpOsKind::{Control as C, Skp8b10b as E, Standard as S};

    let vec: [(&str, i32, i32, [SkpOsKind; 4]); 12] = [
        // Row 1: "Same Ordered Sets are used in Flit Mode as well as Non-Flit Mode."
        ("2.5 GT/s non-flit", TS_DATA_RATE_GEN1, 0, [E, E, E, E]),
        ("2.5 GT/s flit", TS_DATA_RATE_GEN1, 1, [E, E, E, E]),
        ("5.0 GT/s non-flit", TS_DATA_RATE_GEN2, 0, [E, E, E, E]),
        ("5.0 GT/s flit", TS_DATA_RATE_GEN2, 1, [E, E, E, E]),
        // Row 2: 8.0 GT/s, Flit Mode "No" -> "Only Standard SKP Ordered Set sent when SKP OS needs to be sent."
        ("8.0 GT/s non-flit", TS_DATA_RATE_GEN3, 0, [S, S, S, S]),
        // Row 4: 8.0/16.0/32.0 GT/s, Flit Mode "Yes" -> alternates; 4.2.3.4.5 p.391 pins index 0 to Control.
        ("8.0 GT/s flit", TS_DATA_RATE_GEN3, 1, [C, S, C, S]),
        ("16.0 GT/s flit", TS_DATA_RATE_GEN4, 1, [C, S, C, S]),
        ("32.0 GT/s flit", TS_DATA_RATE_GEN5, 1, [C, S, C, S]),
        // Row 3: 16.0/32.0 GT/s, Flit Mode "No" -> alternates as well (Standard first is the model's documented choice).
        ("16.0 GT/s non-flit", TS_DATA_RATE_GEN4, 0, [S, C, S, C]),
        ("32.0 GT/s non-flit", TS_DATA_RATE_GEN5, 0, [S, C, S, C]),
        // Row 5: 64.0 GT/s -> "Only Control SKP OS sent"; pin both flit settings.
        ("64.0 GT/s flit", TS_DATA_RATE_GEN6, 1, [C, C, C, C]),
        ("64.0 GT/s non-flit", TS_DATA_RATE_GEN6, 0, [C, C, C, C]),
    ];

    for (name, rate, flit, expect) in vec.iter() {
        for (i, want) in expect.iter().enumerate() {
            let got = skp_os_kind(*rate, *flit, i as i32);
            assert_eq!(got, *want, "{name}: SKP OS #{i}");
        }
    }

    // The distinguishing cell of Table 4-2: 8.0 GT/s is Standard-ONLY without Flit Mode but ALTERNATES with Flit Mode.
    assert!(
        skp_os_kind(TS_DATA_RATE_GEN3, 0, 1) == S
            && skp_os_kind(TS_DATA_RATE_GEN3, 1, 1) == S
            && skp_os_kind(TS_DATA_RATE_GEN3, 0, 0) == S
            && skp_os_kind(TS_DATA_RATE_GEN3, 1, 0) == C,
        "8.0 GT/s Flit/non-Flit rows of Table 4-2 must differ at index 0"
    );

    assert_eq!(skp_os_alternates(TS_DATA_RATE_GEN3, 0), 0, "8.0 GT/s non-flit must NOT alternate");
    assert_eq!(skp_os_alternates(TS_DATA_RATE_GEN3, 1), 1, "8.0 GT/s flit must alternate");
    assert_eq!(skp_os_alternates(TS_DATA_RATE_GEN4, 0), 1, "16.0 GT/s non-flit must alternate");
    assert_eq!(skp_os_alternates(TS_DATA_RATE_GEN6, 1), 0, "64.0 GT/s must NOT alternate -- Control only");

    // A Standard SKP OS must NEVER be produced at 64.0 GT/s, at any index.
    for i in 0..32 {
        assert_ne!(skp_os_kind(TS_DATA_RATE_GEN6, 1, i), S, "64.0 GT/s index {i} produced a Standard SKP OS");
    }

    // A Control SKP OS must NEVER be produced at 2.5/5.0 GT/s nor at 8.0 GT/s without Flit Mode.
    for i in 0..32 {
        assert_eq!(skp_os_kind(TS_DATA_RATE_GEN1, 1, i), E, "2.5 GT/s index {i} must be the single 8b/10b SKP OS");
        assert_ne!(skp_os_kind(TS_DATA_RATE_GEN3, 0, i), C, "8.0 GT/s non-flit index {i} produced a Control SKP OS");
    }
}

/// Section 4.2.8.4 (pp.540-541): scheduling intervals.
#[test]
fn sched_intervals() {
    // Spec bound constants must equal the printed numbers.
    assert_eq!(SKP_INT_8B10B_MIN_SYM, 1180);
    assert_eq!(SKP_INT_8B10B_MAX_SYM, 1538);
    assert_eq!(SKP_INT_8B10B_SRIS_LT_SYM, 154);
    assert_eq!(SKP_INT_128B130B_MIN_BLK, 370);
    assert_eq!(SKP_INT_128B130B_MAX_BLK, 375);
    assert_eq!(SKP_INT_128B130B_SRIS_LT_BLK, 38);
    assert_eq!(SKP_INT_1B1B_MIN_BLK, 740);
    assert_eq!(SKP_INT_1B1B_MAX_BLK, 750);
    assert_eq!(SKP_INT_1B1B_SRIS_LT_BLK, 76);
    assert_eq!(SKP_SYMBOLS_PER_BLOCK, 16);

    // Scheduled interval, pinned to the arithmetic done by hand from the spec numbers.
    let vec: [(&str, i32, i32, i32); 10] = [
        ("2.5 GT/s  non-SRIS", TS_DATA_RATE_GEN1, 0, 1180),
        ("5.0 GT/s  non-SRIS", TS_DATA_RATE_GEN2, 0, 1180),
        ("2.5 GT/s  SRIS", TS_DATA_RATE_GEN1, 1, 153), // largest < 154
        ("8.0 GT/s  non-SRIS", TS_DATA_RATE_GEN3, 0, 370 * 16), // 5920
        ("16.0 GT/s non-SRIS", TS_DATA_RATE_GEN4, 0, 5920),
        ("32.0 GT/s non-SRIS", TS_DATA_RATE_GEN5, 0, 5920),
        ("8.0 GT/s  SRIS", TS_DATA_RATE_GEN3, 1, 37 * 16), // 592, largest < 38 blk
        ("32.0 GT/s SRIS", TS_DATA_RATE_GEN5, 1, 592),
        ("64.0 GT/s non-SRIS", TS_DATA_RATE_GEN6, 0, 740 * 16), // 11840
        ("64.0 GT/s SRIS", TS_DATA_RATE_GEN6, 1, 75 * 16),      // 1200, largest < 76 blk
    ];

    for (name, rate, sris, expect_sym) in vec.iter() {
        let got = skp_sched_interval_symbols(*rate, *sris);
        assert_eq!(got, *expect_sym, "{name}");

        // Independent bounds checker must accept what the scheduler picked.
        assert_ne!(skp_sched_interval_legal(*rate, *sris, got), 0, "{name}: scheduled interval {got} rejected");
    }

    // Gen1/Gen2 non-SRIS must be EXACTLY the existing model default (1180).
    assert!(skp_sched_interval_symbols(TS_DATA_RATE_GEN1, 0) == 1180 && skp_sched_interval_symbols(TS_DATA_RATE_GEN2, 0) == 1180);

    // Bounds checker must REJECT out-of-range values (proves it is not a constant-true function).
    assert_eq!(skp_sched_interval_legal(TS_DATA_RATE_GEN1, 0, 1179), 0);
    assert_eq!(skp_sched_interval_legal(TS_DATA_RATE_GEN1, 0, 1539), 0);
    assert_eq!(skp_sched_interval_legal(TS_DATA_RATE_GEN1, 1, 154), 0, "bound is strict");
    assert_eq!(skp_sched_interval_legal(TS_DATA_RATE_GEN3, 0, 369 * 16), 0);
    assert_eq!(skp_sched_interval_legal(TS_DATA_RATE_GEN3, 0, 376 * 16), 0);
    assert_eq!(skp_sched_interval_legal(TS_DATA_RATE_GEN6, 0, 739 * 16), 0);
    assert_eq!(skp_sched_interval_legal(TS_DATA_RATE_GEN6, 1, 76 * 16), 0, "bound is strict");

    // ...and ACCEPT the range endpoints.
    assert_ne!(skp_sched_interval_legal(TS_DATA_RATE_GEN1, 0, 1538), 0);
    assert_ne!(skp_sched_interval_legal(TS_DATA_RATE_GEN3, 0, 375 * 16), 0);
    assert_ne!(skp_sched_interval_legal(TS_DATA_RATE_GEN6, 0, 750 * 16), 0);

    // SRIS must always be strictly more frequent than non-SRIS.
    let rates = [TS_DATA_RATE_GEN1, TS_DATA_RATE_GEN2, TS_DATA_RATE_GEN3, TS_DATA_RATE_GEN4, TS_DATA_RATE_GEN5, TS_DATA_RATE_GEN6];
    for r in rates {
        assert!(skp_sched_interval_symbols(r, 1) < skp_sched_interval_symbols(r, 0), "rate 0x{r:02x}");
    }
}

/// Table 4-21 (p.392): Ordered Set insertion interval once Data Stream starts, in number of Flits.
#[test]
fn table_4_21() {
    let widths: [i32; SKP_FLIT_TBL_WIDTHS] = [16, 8, 4, 2, 1];

    // Verbatim from the spec page.
    let expect: [[i32; SKP_FLIT_TBL_WIDTHS]; SKP_CLK_NUM_MODES] = [
        /* Common Clock/SRNS Mode with 1b/1b encoding     */ [748, 374, 187, 93, 46],
        /* Common Clock/SRNS Mode with 128b/130b encoding */ [374, 187, 93, 46, 23],
        /* SRIS Mode with 1b/1b encoding                  */ [74, 37, 18, 9, 4],
        /* SRIS Mode with 128b/130b encoding              */ [37, 18, 9, 4, 2],
    ];
    let modes = [SkpClockMode::CcSrns1b1b, SkpClockMode::CcSrns128b130b, SkpClockMode::Sris1b1b, SkpClockMode::Sris128b130b];

    for (m, mode) in modes.iter().enumerate() {
        for w in 0..SKP_FLIT_TBL_WIDTHS {
            let got = skp_flit_interval_flits(*mode, widths[w]);
            assert_eq!(got, expect[m][w], "Table 4-21 [mode {m}][x{}]", widths[w]);
        }
    }

    // Widths that are not columns of the table must not fabricate a number.
    assert_eq!(skp_flit_interval_flits(SkpClockMode::CcSrns1b1b, 12), 0, "x12 is not a Table 4-21 column");
    assert_eq!(skp_flit_interval_flits(SkpClockMode::CcSrns1b1b, 0), 0, "x0 is not a Table 4-21 column");

    // Row selector.
    assert_eq!(skp_clock_mode_for(TS_DATA_RATE_GEN6, 0), SkpClockMode::CcSrns1b1b);
    assert_eq!(skp_clock_mode_for(TS_DATA_RATE_GEN6, 1), SkpClockMode::Sris1b1b);
    assert_eq!(skp_clock_mode_for(TS_DATA_RATE_GEN5, 0), SkpClockMode::CcSrns128b130b);
    assert_eq!(skp_clock_mode_for(TS_DATA_RATE_GEN3, 1), SkpClockMode::Sris128b130b);

    // The implementation-note cross-check (spec p.392): x1 SRIS 128b/130b is 2 Flits.
    assert_eq!(skp_flit_interval_flits(SkpClockMode::Sris128b130b, 1), 2);
}
