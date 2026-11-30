// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Clean link training runs: no violation, the expected configuration.

use dp::link::Link;
use dp::lt::SrcCfg;
use dp::ml::{Mode, SstCfg};
use dp::sink::{Channel, SinkCfg};

fn show(l: &Link) -> String {
    l.chk.viol.iter().map(|v| format!("{} {:?} t={} {}", v.rule.id(), v.rule, v.t, v.msg)).collect::<Vec<_>>().join("\n")
}

fn run(scfg: SinkCfg, lanes: usize) -> (Link, dp::lt::LtResult) {
    let mut l = Link::new(scfg, SstCfg { lanes, ..Default::default() });
    l.plug(100_000_000_000);
    let r = l.train(SrcCfg { max_lanes: lanes, ..Default::default() });
    l.run_to(l.now + 2_000_000_000);
    l.finish();
    (l, r)
}

#[test]
fn clean_training_1_2_4_lanes() {
    for lanes in [1, 2, 4] {
        let (l, r) = run(SinkCfg { max_lanes: lanes as u8, ..Default::default() }, lanes);
        assert!(r.ok, "{lanes} lanes: {:?}", r.log);
        assert_eq!(r.lanes, lanes);
        assert!(l.chk.viol.is_empty(), "{lanes} lanes:\n{}", show(&l));
        assert_eq!(l.chk.trainings_ok, 1);
    }
}

#[test]
fn clean_training_tps2_and_tps3_sinks() {
    for (tps3, tps4) in [(false, false), (true, false)] {
        let (l, r) = run(SinkCfg { tps3, tps4, ..Default::default() }, 4);
        assert!(r.ok, "{:?} {:?}", r.log, r.tried);
        assert!(l.chk.viol.is_empty(), "tps3={tps3}:\n{}", show(&l));
    }
}

#[test]
fn fallback_to_lower_rate_and_lanes() {
    // clock recovery only works up to HBR: a fallback from HBR3 over HBR2 to HBR
    let ch = Channel { cr_max_rate: 0x0a, ..Default::default() };
    let (l, r) = run(SinkCfg { ch, ..Default::default() }, 4);
    assert!(r.ok, "{:?}", r.log);
    assert_eq!(r.bw, 0x0a);
    assert!(l.chk.viol.is_empty(), "\n{}", show(&l));
    // equalization works with at most two lanes at HBR3: the lane count is reduced first
    let ch = Channel { eq_max_lanes: 2, ..Default::default() };
    let (l, r) = run(SinkCfg { ch, ..Default::default() }, 4);
    assert!(r.ok, "{:?}", r.log);
    assert_eq!((r.bw, r.lanes), (0x1e, 2));
    assert!(l.chk.viol.is_empty(), "\n{}", show(&l));
    // only two lanes connected: clock recovery fails on lanes 2 and 3 at every rate, then the lane count is reduced
    let ch = Channel { lanes: 2, ..Default::default() };
    let (l, r) = run(SinkCfg { ch, ..Default::default() }, 4);
    assert!(r.ok, "{:?}", r.log);
    assert_eq!(r.lanes, 2);
    assert!(l.chk.viol.is_empty(), "\n{}", show(&l));
}

#[test]
fn video_after_training() {
    let (mut l, r) = run(SinkCfg::default(), 4);
    assert!(r.ok);
    l.enc.set_mode(Mode::Video);
    l.run_to(l.now + 20_000_000_000);
    l.finish();
    assert!(l.chk.viol.is_empty(), "\n{}", show(&l));
    assert!(l.chk.rx.frames.len() >= 3, "frames received: {}", l.chk.rx.frames.len());
    let f = &l.chk.rx.frames[0];
    assert_eq!(f.rows.len(), 6);
    for (y, row) in f.rows.iter().enumerate() {
        for (x, p) in row.iter().enumerate() {
            assert_eq!(*p, dp::ml::pixel(x, y), "pixel {x},{y}");
        }
    }
}
