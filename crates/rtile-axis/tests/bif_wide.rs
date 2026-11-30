// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The double-width bifurcated ports (guide Tbl 50/51, `2x8w` / `4x4w`): a TLP may start in segment 1 under the two combinations of Tbl 60 and the checker
//! stays clean; everywhere else a start in segment 1 is RT-FR-11. The codecs round-trip in the two-segment x8 and x4 double-width modes.

mod common;
use common::*;
use rtile_axis::check::CheckCfg;
use rtile_axis::{tlp_slots, tlp_slots_n, Mode, RxPacker, Unpacker};

fn wide_baseline(mode: Mode) -> (Vec<rtile_axis::check::Sample>, CheckCfg) {
    let (mut s, _) = baseline();
    for x in s.iter_mut() {
        x.rx.0.truncate(2);
        x.tx.0.truncate(2);
    }
    (s, CheckCfg::new(mode))
}

#[test]
fn table_60_combinations_are_clean() {
    // (the baseline's 16-DW TLPs need two 256-bit segments; the x4 double-width codec is covered below)
    let mode = Mode::X8W;
    let (mut s, cfg) = wide_baseline(mode);
    let dws = mode.seg_dws();
    // row 1: segment 0 holds a whole TLP with data (sop, eop, hvalid, dvalid), segment 1 starts another with data
    let a = tlp_slots_n(&mwr(0x4000, 1), dws).remove(0);
    let b = tlp_slots_n(&mwr(0x5000, 1), dws).remove(0);
    s[150].tx.0[0] = a;
    s[150].tx.0[1] = b;
    // row 2: segment 0 carries the last slot of a TLP (no sop, eop, dvalid), segment 1 starts a TLP with data: the long TLP started in segment 1 the cycle before, behind a whole TLP of segment 0
    let long = tlp_slots_n(&mwr(0x6000, dws + 1), dws);
    s[160].tx.0[0] = tlp_slots_n(&mwr(0x8000, 1), dws).remove(0);
    s[160].tx.0[1] = long[0].clone();
    s[161].tx.0[0] = long[1].clone();
    s[161].tx.0[1] = tlp_slots_n(&mwr(0x7000, 1), dws).remove(0);
    let c = run(&s, cfg);
    assert!(c.violations().is_empty(), "{mode:?}: {:?}", c.violations());
}

#[test]
fn segment_1_start_elsewhere_is_rt_fr_11() {
    let (mut s, cfg) = wide_baseline(Mode::X8W);
    // segment 0 idle
    s[150].tx.0[1] = tlp_slots(&mwr(0x4000, 1)).remove(0);
    let c = run(&s, cfg.clone());
    assert!(fired(&c, "RT-FR-11"), "{:?}", c.violations());
    // segment 0 ends a TLP but the TLP in segment 1 has no data (a read)
    let (mut s, cfg) = wide_baseline(Mode::X8W);
    s[150].tx.0[0] = tlp_slots(&mwr(0x4000, 1)).remove(0);
    s[150].tx.0[1] = tlp_slots(&mrd(0x4000, 1, 3)).remove(0);
    let c = run(&s, cfg);
    assert!(fired(&c, "RT-FR-11"), "{:?}", c.violations());
    // the single-width x16 mode keeps RT-FR-03 for a start in segment 1
    let (mut s, cfg) = wide_baseline(Mode::X16);
    s[150].tx.0[0] = tlp_slots(&mwr(0x4000, 1)).remove(0);
    s[150].tx.0[1] = tlp_slots(&mwr(0x5000, 1)).remove(0);
    let c = run(&s, cfg);
    assert!(fired(&c, "RT-FR-03") && !fired(&c, "RT-FR-11"), "{:?}", c.violations());
}

#[test]
fn codec_round_trip_two_segments() {
    for mode in [Mode::X8W, Mode::X4W] {
        let mut p = RxPacker::new(mode);
        let ts = [mwr(0x1000, 3), mwr(0x2000, 20), mwr(0x3000, 9)];
        for t in &ts {
            p.push(t.clone());
        }
        let mut u = Unpacker::for_mode(mode, false);
        let mut got = Vec::new();
        while !p.is_empty() {
            got.extend(u.push(&p.pop(&mut |_| true)));
        }
        assert_eq!(got.len(), 3);
        for (g, t) in got.iter().zip(&ts) {
            assert_eq!((&g.hdr, &g.data), (&t.hdr, &t.data), "{mode:?}");
        }
    }
}
