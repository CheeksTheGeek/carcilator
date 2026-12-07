// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The 97.6 % bandwidth cap of a FEC-ready link (`DP-F14`, DP2 3.5.1.5): exact window arithmetic, the stream generator of arbitrary fill, and the rule on a live SST stream.

mod fec_neg;

use dp::Rule;
use dp::fecbw::{self, FecBw, WINDOW, fill_stream, judge, max_valid_per_tu};

/// Feed a window of `total` cycles with `counted` counted ones first, then the rest uncounted; the judged result.
fn window(counted: u64, total: u64) -> Option<String> {
    let mut b = FecBw::new();
    b.start();
    for i in 0..total {
        b.cycle(i < counted);
    }
    assert_eq!(b.closed.len(), usize::from(total == WINDOW), "{total} cycles");
    b.closed.first().and_then(|&(c, t)| judge(c, t))
}

#[test]
fn the_cap_is_976_per_mille_in_integer_arithmetic() {
    // 0.976 x 8192 = 7995.39: 7995 cycles pass, 7996 do not
    assert_eq!(fecbw::max_counted(WINDOW), 7995);
    assert!(window(7995, WINDOW).is_none());
    assert!(window(7996, WINDOW).is_some());
    assert!(window(WINDOW, WINDOW).is_some());
    assert!(window(0, WINDOW).is_none());
}

#[test]
fn the_window_is_8192_cycles() {
    // 7996 counted cycles first: judged over 8192 cycles that is a violation; if the window were one cycle longer it would pass (7996 <= 976 x 8193 / 1000), one shorter: the 7995 case below
    let mut b = FecBw::new();
    b.start();
    for _ in 0..7996 {
        b.cycle(true);
    }
    for _ in 7996..WINDOW - 1 {
        b.cycle(false);
    }
    assert!(b.closed.is_empty(), "window closed early");
    b.cycle(false);
    assert_eq!(b.closed, vec![(7996, WINDOW)]);
    // 7995 counted and the rest uncounted passes at 8192 but would fail a 8191-cycle window (limit 7994)
    let mut b = FecBw::new();
    b.start();
    for i in 0..WINDOW {
        b.cycle(i < 7995);
    }
    assert_eq!(b.closed, vec![(7995, WINDOW)]);
    assert!(judge(7995, WINDOW).is_none());
    // windows follow one another without overlap and without a gap
    let mut b = FecBw::new();
    b.start();
    for _ in 0..3 * WINDOW + 100 {
        b.cycle(true);
    }
    assert_eq!(b.windows, 3);
    assert_eq!(b.closed.len(), 3);
}

#[test]
fn windows_start_with_the_first_stream() {
    let mut b = FecBw::new();
    for _ in 0..2 * WINDOW {
        b.cycle(true);
    }
    assert!(b.closed.is_empty() && !b.running());
    b.start();
    for _ in 0..WINDOW {
        b.cycle(true);
    }
    assert_eq!(b.closed, vec![(WINDOW, WINDOW)]);
}

#[test]
fn fec_code_groups_take_link_cycles_but_do_not_count() {
    // 250 counted + 6 FEC parity cycles per block: 250 / 256 = 97.66 % counted if every LL cycle counts: the window of 8192 = 32 blocks holds 8000 counted cycles = over the cap
    let mut b = FecBw::new();
    b.start();
    for i in 0..WINDOW {
        if i % 256 < 250 {
            b.cycle(true);
        } else {
            b.other();
        }
    }
    assert_eq!(b.closed, vec![(8000, WINDOW)]);
    assert!(judge(8000, WINDOW).is_some(), "a stream that fills every Link Layer cycle fills 97.66 % of a FEC link: over the cap by 5 cycles of 8192");
    // one stuffing symbol per 31 in the Link Layer stream brings it under
    let mut b = FecBw::new();
    b.start();
    let mut ll = 0u64;
    for i in 0..WINDOW {
        if i % 256 < 250 {
            b.cycle(ll % 32 != 31);
            ll += 1;
        } else {
            b.other();
        }
    }
    assert!(b.closed.first().is_some_and(|&(c, t)| judge(c, t).is_none()));
}

#[test]
fn the_generator_fill_per_transfer_unit_meets_the_cap_up_to_the_last_integer() {
    // largest valid count per TU of every legal TU size: floor(0.976 tu), checked over a window made of whole TUs where the size allows
    for tu in 32..=64u64 {
        let v = max_valid_per_tu(tu);
        assert_eq!(v, tu * 976 / 1000);
        assert!(v < tu, "TU {tu}: some stuffing is always needed");
        let s = fill_stream(tu as usize, v as usize, WINDOW as usize);
        let mut b = FecBw::new();
        b.start();
        for c in s {
            b.cycle(c);
        }
        let (c, t) = b.closed[0];
        assert!(judge(c, t).is_none(), "TU {tu}: {v} valid symbols per TU is within the cap, got {c} of {t}");
        let s = fill_stream(tu as usize, tu as usize, WINDOW as usize);
        let mut b = FecBw::new();
        b.start();
        for c in s {
            b.cycle(c);
        }
        let (c, t) = b.closed[0];
        assert!(judge(c, t).is_some(), "TU {tu}: no stuffing at all");
    }
    assert_eq!(max_valid_per_tu(32), 31);
    assert_eq!(max_valid_per_tu(64), 62);
}

// ---- on a live stream ----------------------------------------------------------------------------------------------------------------

#[test]
fn a_stuffed_stream_is_within_the_cap() {
    // 31 of 32 symbols valid on 99 of 100 lines: about 96 % of the link cycles
    assert!(fec_neg::cap_run(31, true, 99).is_empty());
}

#[test]
fn a_stream_without_stuffing_is_over_the_cap_once_fec_is_ready() {
    let r = fec_neg::cap_run(32, true, 99);
    assert_eq!(r.into_iter().collect::<Vec<_>>(), vec![Rule::FecBandwidth]);
}

#[test]
fn without_fec_ready_a_full_stream_is_legal() {
    assert!(fec_neg::cap_run(32, false, 99).is_empty());
}
