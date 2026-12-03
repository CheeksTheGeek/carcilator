// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Panel Replay (DP2 2.17): a clean cycle, the exact limits of the timing and granularity rules, the enable sequence and the register checks.

mod pr_neg;

use dp::Rule;
use dp::pr::{Ctx, PrChk, Vsc, build, caps_regs, parse};
use dp::rx::PrEv;
use pr_neg::*;
use std::collections::BTreeSet;

fn set(r: &[Rule]) -> BTreeSet<Rule> {
    r.iter().copied().collect()
}

/// A checker that read the capabilities (`caps`), got the enable write acknowledged before the link training and is in the context of a trained, FEC protected 32 x 6 link.
fn pc(caps: [u8; 5]) -> (PrChk, Ctx) {
    let mut c = PrChk::new();
    c.aux_read(0xb0, &caps);
    c.aux_write(0x1b0, &[1], false, 0);
    (c, Ctx { fec_on: true, trainings: 1, hw: 32, vh: 6 })
}

fn rules(c: &PrChk) -> Vec<Rule> {
    c.viol.iter().map(|v| v.0).collect()
}

fn su(x: u16, w: u16, y: u16, h: u16) -> Vsc {
    Vsc { rev: 6, pr_state: true, su_valid: true, x, w, y, h, ..Default::default() }
}

fn vsc_ev(c: &mut PrChk, x: &Ctx, t: u64, vblank: bool, v: &Vsc) {
    c.ev(&PrEv::Vsc { t, vblank, sdp: build(v) }, *x);
}

#[test]
fn a_clean_cycle_reports_nothing() {
    let mut l = up(&Sc::default());
    cycle(&mut l);
    assert_eq!(fin(l), set(&[]));
    // with Selective Update granularity registers and revision 07h
    let mut l = up(&Sc { gran: Some((8, 2)), ..Default::default() });
    let t = l.now + MS;
    vsc(&mut l, t, true, &Vsc { rev: 7, pr_state: true, su_valid: true, w: 32, h: 6, ..Default::default() });
    be(&mut l, t + 60 * US, 0);
    vsc(&mut l, t + 100 * US, true, &su(8, 8, 2, 2));
    be(&mut l, t + 200 * US + 300 * NS, 2);
    assert_eq!(fin(l), set(&[]));
}

#[test]
fn the_vsc_sdp_round_trips() {
    for rev in [6u8, 7] {
        let v = Vsc { rev, pr_state: true, crc_valid: true, su_valid: true, db1_reserved: 0, crc: [0x1234, 0x5678, 0x9abc], x: 16, w: 8, y: 3, h: 4 };
        let s = build(&v);
        assert_eq!(s.header, [0, 7, rev, if rev == 7 { 0x13 } else { 0x10 }]);
        assert_eq!(parse(&s), Some(v));
        assert!(dp::sdps::check_header(s.header).is_empty());
    }
    // other revisions are not Panel Replay
    assert_eq!(parse(&dp::sdps::vsc(1, 1, &[0])), None);
}

#[test]
fn the_entry_exit_vsc_ends_fifty_microseconds_before_the_first_active_line() {
    for (gap, ok) in [(50 * US - 1, false), (50 * US, true), (50 * US + 1, true), (0, false)] {
        let (mut c, x) = pc(caps_regs(true, None));
        vsc_ev(&mut c, &x, 1000 * US, true, &full(6));
        c.ev(&PrEv::Be { t: 1000 * US + gap, line: 0 }, x);
        assert_eq!(!rules(&c).contains(&Rule::PrVscTiming), ok, "gap {gap} ps: {:?}", rules(&c));
        // the exit has the same limit
        let (mut c, x) = pc(caps_regs(true, None));
        vsc_ev(&mut c, &x, 1000 * US, true, &full(6));
        c.ev(&PrEv::Be { t: 2000 * US, line: 0 }, x);
        vsc_ev(&mut c, &x, 3000 * US, true, &Vsc { rev: 6, ..Default::default() });
        c.ev(&PrEv::Be { t: 3000 * US + gap, line: 0 }, x);
        assert_eq!(!rules(&c).contains(&Rule::PrVscTiming), ok, "exit gap {gap} ps");
    }
    // outside the vertical blanking period
    let (mut c, x) = pc(caps_regs(true, None));
    vsc_ev(&mut c, &x, 1000 * US, false, &full(6));
    assert_eq!(rules(&c), vec![Rule::PrVscTiming]);
    // a VSC that does not change PR_STATE has no such limit
    let (mut c, x) = pc(caps_regs(true, None));
    vsc_ev(&mut c, &x, 1000 * US, true, &full(6));
    c.ev(&PrEv::Be { t: 1060 * US, line: 0 }, x);
    vsc_ev(&mut c, &x, 1100 * US, false, &Vsc { rev: 6, pr_state: true, ..Default::default() });
    c.ev(&PrEv::Be { t: 1100 * US + 1, line: 0 }, x);
    assert!(c.viol.is_empty(), "{:?}", rules(&c));
}

#[test]
fn a_selective_update_vsc_ends_a_hundred_nanoseconds_before_its_first_line() {
    for (gap, ok) in [(100 * NS - 1, false), (100 * NS, true), (100 * NS + 1, true)] {
        let (mut c, x) = pc(caps_regs(true, None));
        vsc_ev(&mut c, &x, 1000 * US, true, &full(6));
        c.ev(&PrEv::Be { t: 1060 * US, line: 0 }, x);
        vsc_ev(&mut c, &x, 2000 * US, false, &su(16, 8, 2, 2));
        // lines other than the region's first one do not count
        c.ev(&PrEv::Be { t: 2000 * US + 1, line: 1 }, x);
        c.ev(&PrEv::Be { t: 2000 * US + gap, line: 2 }, x);
        assert_eq!(rules(&c), if ok { vec![] } else { vec![Rule::PrSuTiming] }, "gap {gap}");
    }
}

#[test]
fn the_su_region_follows_the_granularity() {
    let none = caps_regs(true, None);
    // 16 / 4 without granularity registers
    for (x, w, ok) in [(0, 4, true), (16, 8, true), (15, 8, false), (17, 8, false), (16, 3, false), (16, 5, false), (16, 0, false), (0, 32, true), (16, 20, false)] {
        let (mut c, cx) = pc(none);
        vsc_ev(&mut c, &cx, 1000 * US, true, &su(x, w, 1, 1));
        assert_eq!(rules(&c).contains(&Rule::PrVscPayload), !ok, "x {x} w {w}");
    }
    // granularity 8 in X (SU_X_GRANULARITY non-zero replaces 16 / 4), Y granularity 2
    let g = caps_regs(true, Some((8, 2)));
    for (x, w, y, h, ok) in [(8, 8, 2, 2, true), (8, 16, 0, 2, true), (4, 8, 2, 2, false), (8, 4, 2, 2, false), (8, 8, 1, 2, false), (8, 8, 2, 1, false), (24, 8, 4, 2, true)] {
        let (mut c, cx) = pc(g);
        vsc_ev(&mut c, &cx, 1000 * US, true, &su(x, w, y, h));
        assert_eq!(rules(&c).contains(&Rule::PrVscPayload), !ok, "{x} {w} {y} {h}");
    }
    // Y granularity 1 (and 0) places no restriction
    for gy in [0u8, 1] {
        let (mut c, cx) = pc(caps_regs(true, Some((0, gy))));
        vsc_ev(&mut c, &cx, 1000 * US, true, &su(16, 8, 1, 3));
        assert!(!rules(&c).contains(&Rule::PrVscPayload), "gy {gy}");
    }
    // outside the 32 x 6 frame
    for (x, w, y, h, ok) in [(0, 32, 0, 6, true), (16, 20, 0, 6, false), (0, 32, 1, 6, false), (0, 32, 6, 1, false), (16, 16, 5, 1, true)] {
        let (mut c, cx) = pc(none);
        vsc_ev(&mut c, &cx, 1000 * US, true, &su(x, w, y, h));
        assert_eq!(rules(&c).contains(&Rule::PrVscPayload), !ok, "{x} {w} {y} {h}");
    }
    // reserved bits of DB1
    for b in [0x02u8, 0x10, 0x20, 0x40, 0x80] {
        let (mut c, cx) = pc(none);
        vsc_ev(&mut c, &cx, 1000 * US, true, &Vsc { rev: 6, pr_state: true, su_valid: false, db1_reserved: b, ..Default::default() });
        assert!(rules(&c).contains(&Rule::PrVscPayload), "{b:02x}");
    }
}

#[test]
fn the_entry_needs_the_enable_the_training_after_it_and_fec() {
    let caps = caps_regs(true, None);
    // no enable
    let mut c = PrChk::new();
    c.aux_read(0xb0, &caps);
    let x = Ctx { fec_on: true, trainings: 1, hw: 32, vh: 6 };
    vsc_ev(&mut c, &x, 1000 * US, true, &full(6));
    assert_eq!(rules(&c), vec![Rule::PrEntry]);
    // the training that followed the enable did not complete
    let mut c = PrChk::new();
    c.aux_read(0xb0, &caps);
    c.aux_write(0x1b0, &[1], false, 3);
    vsc_ev(&mut c, &Ctx { trainings: 3, ..x }, 1000 * US, true, &full(6));
    assert_eq!(rules(&c), vec![Rule::PrEntry]);
    let mut c = PrChk::new();
    c.aux_read(0xb0, &caps);
    c.aux_write(0x1b0, &[1], false, 3);
    vsc_ev(&mut c, &Ctx { trainings: 4, ..x }, 1000 * US, true, &full(6));
    assert!(c.viol.is_empty());
    // no FEC
    let (mut c, x) = pc(caps);
    vsc_ev(&mut c, &Ctx { fec_on: false, ..x }, 1000 * US, true, &full(6));
    assert_eq!(rules(&c), vec![Rule::PrEntry]);
}

#[test]
fn the_entry_is_the_full_active_frame() {
    let caps = caps_regs(true, None);
    for (v, ok) in [
        (Vsc { rev: 6, pr_state: true, su_valid: true, w: 32, h: 6, ..Default::default() }, true),
        (Vsc { rev: 6, pr_state: true, su_valid: false, w: 32, h: 6, ..Default::default() }, false),
        (Vsc { rev: 6, pr_state: true, su_valid: true, x: 16, w: 16, h: 6, ..Default::default() }, false),
        (Vsc { rev: 6, pr_state: true, su_valid: true, w: 32, y: 2, h: 4, ..Default::default() }, false),
        (Vsc { rev: 6, pr_state: true, su_valid: true, w: 32, h: 5, ..Default::default() }, false),
        (Vsc { rev: 6, pr_state: true, su_valid: true, w: 28, h: 6, ..Default::default() }, false),
    ] {
        let (mut c, x) = pc(caps);
        vsc_ev(&mut c, &x, 1000 * US, true, &v);
        assert!(!rules(&c).contains(&Rule::PrFullFrame) == ok, "{v:?}");
    }
}

#[test]
fn a_crc_follows_an_active_frame_of_panel_replay() {
    let (mut c, x) = pc(caps_regs(true, None));
    let crc = Vsc { rev: 6, pr_state: true, crc_valid: true, ..Default::default() };
    // in Live Active Frame mode
    vsc_ev(&mut c, &x, 900 * US, true, &Vsc { rev: 6, crc_valid: true, ..Default::default() });
    assert_eq!(rules(&c), vec![Rule::PrCrc]);
    let (mut c, x) = pc(caps_regs(true, None));
    vsc_ev(&mut c, &x, 1000 * US, true, &full(6));
    vsc_ev(&mut c, &x, 1001 * US, true, &crc);
    assert_eq!(rules(&c), vec![Rule::PrCrc]);
    let (mut c, x) = pc(caps_regs(true, None));
    vsc_ev(&mut c, &x, 1000 * US, true, &full(6));
    c.ev(&PrEv::Be { t: 1060 * US, line: 0 }, x);
    vsc_ev(&mut c, &x, 1100 * US, true, &crc);
    assert!(c.viol.is_empty());
    assert_eq!((c.entries, c.exits, c.vscs, c.crc_vscs), (1, 0, 2, 1));
}

#[test]
fn the_enable_sequence() {
    let caps = caps_regs(true, None);
    let run = |reads: Option<[u8; 5]>, writes: &[(u8, bool)]| -> Vec<Rule> {
        let mut c = PrChk::new();
        if let Some(r) = reads {
            c.aux_read(0xb0, &r);
        }
        for &(b, started) in writes {
            c.aux_write(0x1b0, &[b], started, 0);
        }
        rules(&c)
    };
    assert_eq!(run(Some(caps), &[(1, false)]), vec![]);
    assert_eq!(run(Some(caps), &[(0, false), (1, false)]), vec![]);
    // the capability was not read / is not there
    assert_eq!(run(None, &[(1, false)]), vec![Rule::PrConfig]);
    assert_eq!(run(Some([0; 5]), &[(1, false)]), vec![Rule::PrConfig]);
    // after the link training was started
    assert_eq!(run(Some(caps), &[(1, true)]), vec![Rule::PrConfig]);
    // the configuration with the enable in one write, and a different configuration
    assert_eq!(run(Some(caps), &[(0x41, false)]), vec![Rule::PrConfig]);
    assert_eq!(run(Some(caps), &[(0x40, false), (0x41, false)]), vec![]);
    assert_eq!(run(Some(caps), &[(0x40, false), (0x21, false)]), vec![Rule::PrConfig]);
    assert_eq!(run(Some(caps), &[(0x20, false), (0x21, false)]), vec![]);
    // reserved bits 7 and 2:1, Selective Update without support
    for b in [0x80u8, 0x02, 0x04] {
        assert_eq!(run(Some(caps), &[(b, false)]), vec![Rule::PrConfig], "{b:02x}");
    }
    assert_eq!(run(Some(caps_regs(false, None)), &[(0x40, false)]), vec![Rule::PrConfig]);
    assert_eq!(run(Some(caps_regs(false, None)), &[(0x08, false), (0x09, false)]), vec![]);
}

#[test]
fn the_sink_registers() {
    let rd = |a: u32, d: &[u8]| -> usize {
        let mut c = PrChk::new();
        c.aux_read(a, d);
        c.viol.len()
    };
    assert_eq!(rd(0xb0, &caps_regs(true, None)), 0);
    assert_eq!(rd(0xb0, &caps_regs(false, Some((16, 4)))), 0);
    for b in [0x04u8, 0x08, 0x10, 0x20, 0x40, 0x80] {
        assert_eq!(rd(0xb0, &[1 | b]), 1, "{b:02x}");
    }
    // Selective Update without Panel Replay
    assert_eq!(rd(0xb0, &[2]), 1);
    assert_eq!(rd(0xb0, &[0]), 0);
    for b in [0x01u8, 0x02, 0x04, 0x08, 0x10, 0x40, 0x80] {
        assert_eq!(rd(0xb1, &[b]), 1, "000B1h {b:02x}");
    }
    assert_eq!(rd(0xb1, &[0x20]), 0);
    for (b, ok) in [(0u8, true), (1, true), (2, true), (3, false), (4, true), (5, false), (8, true), (0x10, true), (0x20, false)] {
        assert_eq!(rd(0xb4, &[b]) == 0, ok, "SU_Y_GRANULARITY {b:02x}");
    }
    for b in [0x08u8, 0x10, 0x20, 0x40, 0x80] {
        assert_eq!(rd(0x2020, &[b]), 1, "02020h {b:02x}");
    }
    for b in [0u8, 1, 2, 4] {
        assert_eq!(rd(0x2020, &[b]), 0, "02020h {b:02x}");
    }
    for (b, ok) in [(0u8, true), (7, true), (1, false), (6, false), (8, false)] {
        assert_eq!(rd(0x2022, &[b]) == 0, ok, "02022h {b:02x}");
    }
}
