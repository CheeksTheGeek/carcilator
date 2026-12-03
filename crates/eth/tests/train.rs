// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! 10GBASE-KR link training (Clause 72.6.10): the training frame, the field encodings, PRBS11, the coefficient update protocol at its limits, the frame lock and training
//! diagrams, and a negative for every `TrainRule` that reports exactly that rule.
#![allow(clippy::collapsible_if, clippy::needless_range_loop, clippy::type_complexity, clippy::too_many_arguments, clippy::manual_is_multiple_of, clippy::unnecessary_to_owned, clippy::manual_memcpy)]
use eth::rules::TrainRule;
use eth::train::*;
use periph::MS;

fn cu(preset: bool, init: bool, tap: [u8; 3]) -> u16 {
    CoeffUpdate { preset, init, tap, reserved: 0 }.cells()
}

fn st(ready: bool, tap: [u8; 3]) -> u16 {
    Status { rx_ready: ready, tap, reserved: 0 }.cells()
}

fn check(frames: &[Vec<u8>]) -> TrainChecker {
    let mut c = TrainChecker::new();
    for (i, f) in frames.iter().enumerate() {
        c.frame(i as u64 * 425_000, f);
    }
    c
}

fn good(n: usize) -> Vec<Vec<u8>> {
    let mut level = 0u8;
    (0..n)
        .map(|i| {
            let f = frame(cu(false, false, [(i % 3) as u8, 0, 0]), st(i % 2 == 0, [0, (i % 4) as u8, 0]), level, 0x155 + i as u16);
            // the level after the control channel carries on into the next frame's first cell boundary: the pattern ends the frame, the DME level restarts from the last control cell
            level = f[MARKER_UI + 2 * CELLS * CELL_UI - 1];
            f
        })
        .collect()
}

#[test]
fn frame_layout_marker_pattern_and_dme() {
    let f = frame(0x2001, 0x8021, 0, 0x5A5);
    assert_eq!(f.len(), 548 * 8);
    assert_eq!(&f[..32], marker().as_slice());
    assert!(f[..16].iter().all(|&b| b == 1) && f[16..32].iter().all(|&b| b == 0));
    // PRBS11: 4094 bits (two periods of 2047) and two zeros
    let p = pattern(0x5A5);
    assert_eq!(p.len(), 4096);
    assert!((0..2047).all(|n| p[n] == p[n + 2047]));
    assert!(p[11..4094].iter().enumerate().all(|(n, &b)| b == p[n + 2] ^ p[n]));
    assert_eq!(&p[4094..], &[0, 0]);
    // the frame marker does not occur inside the control channel or the pattern
    let ones = |v: &[u8]| v.windows(32).any(|w| w == marker().as_slice());
    assert!(!ones(&f[32..]));
    // DME: cells of 8 UI, a transition at every cell boundary, a mid-cell transition for a one
    let (d, _) = dme(0b1010_0000_0000_0001, 0);
    assert_eq!(d.len(), 128);
    for c in 0..16 {
        let cell = &d[8 * c..8 * c + 8];
        let bit = 15 - c;
        assert!(cell[..4].iter().all(|&x| x == cell[0]) && cell[4..].iter().all(|&x| x == cell[4]));
        assert_eq!(cell[0] != cell[4], 0b1010_0000_0000_0001u16 >> bit & 1 == 1);
        if c > 0 {
            assert_ne!(d[8 * c - 1], cell[0], "a transition at the cell boundary");
        }
    }
    // field encodings (Tables 72-4 and 72-5): preset cell 13, initialize cell 12, taps in cells 1:0 (k = -1), 3:2 (k = 0), 5:4 (k = +1)
    assert_eq!(cu(true, false, [0; 3]), 1 << 13);
    assert_eq!(cu(false, true, [0; 3]), 1 << 12);
    assert_eq!(cu(false, false, [1, 2, 1]), 0b01_10_01);
    assert_eq!(st(true, [3, 0, 2]), 1 << 15 | 0b10_00_11);
    let c = CoeffUpdate::from_cells(0b01_10_01);
    assert_eq!(c.tap, [1, 2, 1]);
    assert_eq!(Status::from_cells(0x8023).tap, [3, 0, 2]);
}

#[test]
fn a_clean_frame_sequence_passes() {
    let c = check(&good(12));
    assert!(c.log.is_empty(), "{:?}", c.log.v);
    assert_eq!(c.frames, 12);
}

#[test]
fn every_frame_rule_has_a_negative() {
    for &rule in TrainRule::ALL {
        match rule {
            TrainRule::FrameMarker => {
                let mut g = good(3);
                g[1][5] = 0;
                assert_eq!(check(&g).log.ids(), vec![rule.id()]);
            }
            TrainRule::DmeCoding => {
                // no transition at a cell boundary (cell 5 starts with the level the previous cell ended with)
                let mut g = good(3);
                let o = MARKER_UI + 5 * CELL_UI;
                for k in 0..4 {
                    g[1][o + k] ^= 1;
                }
                assert_eq!(check(&g).log.ids(), vec![rule.id()], "{:?}", check(&g).log.v);
                // an extra transition in the first half of a cell
                let mut g = good(3);
                g[1][MARKER_UI + 10 * CELL_UI + 2] ^= 1;
                assert_eq!(check(&g).log.ids(), vec![rule.id()]);
            }
            TrainRule::UpdateField => {
                for bad in [cu(false, false, [3, 0, 0]), cu(true, true, [0; 3]), cu(true, false, [1, 0, 0]), cu(false, true, [0, 2, 0]), cu(false, false, [0; 3]) | 1 << 7, cu(false, false, [0; 3]) | 1 << 15] {
                    let g0 = good(1)[0].clone();
                    let level = g0[MARKER_UI + 2 * CELLS * CELL_UI - 1];
                    let g = vec![g0, frame(bad, st(false, [0; 3]), level, 7)];
                    assert_eq!(check(&g).log.ids(), vec![rule.id()], "update field {bad:04X}");
                }
            }
            TrainRule::StatusField => {
                let g0 = good(1);
                let level = g0[0][MARKER_UI + 2 * CELLS * CELL_UI - 1];
                // the DME level of the status field follows the update field: compute the frame with the field chain
                let g = vec![g0[0].clone(), frame(cu(false, false, [0; 3]), st(false, [0; 3]) | 1 << 8, level, 7)];
                assert_eq!(check(&g).log.ids(), vec![rule.id()]);
            }
            TrainRule::Pattern => {
                for pos in [MARKER_UI + 256 + 40, MARKER_UI + 256 + 4094, MARKER_UI + 256 + 4095, MARKER_UI + 256 + 2047 + 100] {
                    let mut g = good(3);
                    g[1][pos] ^= 1;
                    assert_eq!(check(&g).log.ids(), vec![rule.id()], "pattern bit {pos}");
                }
            }
            TrainRule::Handshake | TrainRule::RequestSequence => {} // handshake_protocol
            TrainRule::FrameLock | TrainRule::Training => {}        // diagrams
        }
    }
}

fn hs(reqs: &[[u8; 3]], stats: &[[u8; 3]]) -> HandshakeChecker {
    let mut h = HandshakeChecker::new();
    for (i, (r, s)) in reqs.iter().zip(stats).enumerate() {
        h.frame(i as u64, &CoeffUpdate { tap: *r, ..Default::default() }, &Status { tap: *s, ..Default::default() });
    }
    h
}

#[test]
fn handshake_protocol() {
    let z = [0u8; 3];
    let inc = [0, 1, 0];
    let upd = [0, 1, 0];
    // a request, the status answers one frame later, the request returns to hold, the status reverts: clean (several times)
    let reqs = [z, inc, inc, z, z, z, inc, inc, z, z];
    let stats = [z, z, upd, upd, z, z, z, upd, upd, z];
    let h = hs(&reqs, &stats);
    assert!(h.log.is_empty(), "{:?}", h.log.v);
    assert_eq!(h.handshakes, 2);
    // R6: a request stays unanswered: 3 frames pass, a 4th does not (response time of 2 frames + 1: defined here)
    for (n, ok) in [(3usize, true), (4, false)] {
        let mut reqs = vec![z; 1];
        let mut stats = vec![z; 1];
        for _ in 0..n {
            reqs.push(inc);
            stats.push(z);
        }
        reqs.push(inc);
        stats.push(upd);
        reqs.push(z);
        stats.push(upd);
        reqs.push(z);
        stats.push(z);
        let h = hs(&reqs, &stats);
        assert_eq!(h.log.is_empty(), ok, "{n} unanswered frames: {:?}", h.log.v);
        if !ok {
            assert_eq!(h.log.ids(), vec![TrainRule::Handshake.id()]);
        }
    }
    // R6: the status stays after the request ended: 2 frames pass, a 3rd does not
    for (n, ok) in [(2usize, true), (3, false)] {
        let mut reqs = vec![z, inc, inc];
        let mut stats = vec![z, z, upd];
        for _ in 0..n {
            reqs.push(z);
            stats.push(upd);
        }
        reqs.push(z);
        stats.push(z);
        let h = hs(&reqs, &stats);
        assert_eq!(h.log.is_empty(), ok, "{n} frames with a stale status: {:?}", h.log.v);
        if !ok {
            assert_eq!(h.log.ids(), vec![TrainRule::Handshake.id()]);
        }
    }
    // R6: the request ends before it was answered
    let h = hs(&[z, inc, z, z], &[z, z, z, z]);
    assert_eq!(h.log.ids(), vec![TrainRule::Handshake.id()], "{:?}", h.log.v);
    // R7: a new request while the status of the tap has not reverted
    let h = hs(&[z, inc, inc, z, inc, z, z], &[z, z, upd, upd, upd, z, z]);
    assert!(h.log.ids().contains(&TrainRule::RequestSequence.id()), "{:?}", h.log.v);
    // R7: the request changes from increment to decrement before a status answered it
    let dec = [0, 2, 0];
    let h = hs(&[z, inc, dec, dec, z, z], &[z, z, z, upd, upd, z]);
    assert!(h.log.ids().contains(&TrainRule::RequestSequence.id()), "{:?}", h.log.v);
    // R7: preset while a status is not not_updated
    let mut h = HandshakeChecker::new();
    h.frame(0, &CoeffUpdate::default(), &Status { tap: [0, 1, 0], ..Default::default() });
    h.frame(1, &CoeffUpdate { preset: true, ..Default::default() }, &Status { tap: [0, 1, 0], ..Default::default() });
    assert!(h.log.ids().contains(&TrainRule::RequestSequence.id()), "{:?}", h.log.v);
    let mut h = HandshakeChecker::new();
    h.frame(0, &CoeffUpdate { preset: true, ..Default::default() }, &Status::default());
    h.frame(1, &CoeffUpdate { preset: true, ..Default::default() }, &Status { tap: [1, 1, 1], ..Default::default() });
    h.frame(2, &CoeffUpdate::default(), &Status { tap: [1, 1, 1], ..Default::default() });
    h.frame(3, &CoeffUpdate::default(), &Status::default());
    assert!(h.log.is_empty(), "{:?}", h.log.v);
}

#[test]
fn coefficient_update_diagram() {
    let mut t = TapFsm::new(5, 0, 10);
    assert_eq!(t.frame(1, false, false, 0, 0), 1);
    assert_eq!(t.coeff, 6);
    // the status persists while the request is held, a new request is not acted upon until it reverted
    assert_eq!(t.frame(1, false, false, 0, 0), 1);
    assert_eq!(t.coeff, 6);
    assert_eq!(t.frame(0, false, false, 0, 0), 0);
    assert_eq!(t.frame(2, false, false, 0, 0), 1);
    assert_eq!(t.coeff, 5);
    // maximum and minimum
    let mut t = TapFsm::new(9, 0, 10);
    assert_eq!(t.frame(1, false, false, 0, 0), 3);
    assert_eq!(t.coeff, 10);
    t.frame(0, false, false, 0, 0);
    assert_eq!(t.frame(1, false, false, 0, 0), 3, "maximum is reported again");
    let mut t = TapFsm::new(1, 0, 10);
    assert_eq!(t.frame(2, false, false, 0, 0), 2);
    assert_eq!(t.coeff, 0);
    // preset and initialize
    let mut t = TapFsm::new(5, 0, 10);
    assert_eq!(t.frame(0, true, false, 10, 3), 1);
    assert_eq!(t.coeff, 10);
    t.frame(0, false, false, 0, 0);
    assert_eq!(t.frame(0, false, true, 10, 3), 1);
    assert_eq!(t.coeff, 3);
}

#[test]
fn frame_lock_diagram() {
    let mut l = FrameLock::default();
    assert!(!l.marker(true));
    assert!(!l.frame_lock);
    assert!(!l.marker(true));
    assert!(l.frame_lock, "two good markers lock");
    for _ in 0..4 {
        assert!(!l.marker(false));
        assert!(l.frame_lock);
    }
    assert!(l.marker(false), "the fifth bad marker slips");
    assert!(!l.frame_lock);
    assert!(l.marker(false), "a bad marker while not locked slips at once");
    // a good marker resets the bad count
    let mut l = FrameLock::default();
    l.marker(true);
    l.marker(true);
    for _ in 0..4 {
        l.marker(false);
    }
    l.marker(true);
    for _ in 0..4 {
        assert!(!l.marker(false));
    }
    assert!(l.frame_lock);
}

#[test]
fn training_diagram_and_timers() {
    // SEND_TRAINING until frame_lock, TRAIN_LOCAL until rx_trained, TRAIN_REMOTE until the remote is ready, LINK_READY for wait_timer frames, SEND_DATA
    let mut f = TrainFsm::new(100);
    f.step(0, true, false, false, false, true);
    assert_eq!(f.state, TrainState::SendTraining);
    f.step(1, true, true, false, false, true);
    assert_eq!(f.state, TrainState::TrainLocal);
    f.step(2, true, true, true, false, true);
    assert_eq!(f.state, TrainState::TrainRemote);
    f.step(3, true, true, true, true, true);
    assert_eq!(f.state, TrainState::LinkReady);
    for _ in 0..99 {
        f.step(4, true, true, true, true, true);
        assert_eq!(f.state, TrainState::LinkReady);
    }
    f.step(5, true, true, true, true, true);
    assert_eq!(f.state, TrainState::SendData);
    // wait_timer is 100 .. 300 frames
    let mut f = TrainFsm::new(5);
    for (i, e) in [(true, false, false), (true, true, false), (true, true, true)].iter().enumerate() {
        f.step(i as u64, true, e.0, e.1, e.2, true);
    }
    f.step(9, true, true, true, true, true);
    assert_eq!(f.state, TrainState::LinkReady);
    for _ in 0..99 {
        f.step(10, true, true, true, true, true);
    }
    assert_eq!(f.state, TrainState::LinkReady, "wait_timer clamps to at least 100 frames");
    // max_wait_timer 500 ms: failure at 500 ms, not 1 ps earlier
    for (d, fail) in [(500 * MS - 1, false), (500 * MS, true)] {
        let mut f = TrainFsm::new(100);
        f.step(0, true, false, false, false, true);
        f.step(d, true, false, false, false, true);
        assert_eq!(f.state == TrainState::Failure, fail, "max_wait at {d}");
    }
}

#[test]
fn judge_negatives() {
    let mut j = TrainJudge::new(100);
    j.marker(0, true, false);
    j.marker(1, true, true);
    assert!(j.log.is_empty());
    j.marker(2, false, false);
    assert_eq!(j.log.ids(), vec![TrainRule::FrameLock.id()]);
    let mut j = TrainJudge::new(100);
    j.step(0, true, false, false, false, true, TrainState::SendTraining);
    j.step(1, true, true, false, false, true, TrainState::TrainLocal);
    assert!(j.log.is_empty());
    j.step(2, true, true, true, false, true, TrainState::SendData);
    assert_eq!(j.log.ids(), vec![TrainRule::Training.id()]);
}
