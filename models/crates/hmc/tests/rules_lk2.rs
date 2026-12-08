// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The limits of LK4, LK5 and LK8 at exact picoseconds, with hand-fed beats.
mod common;
use common::*;
use hmc::chk::{C2H, H2C};
use hmc::cmd;
use hmc::pkt::{Packet, Rev};

pub fn flow(code: u8, seq: u8, frp: u16, rrp: u16, flag: u16) -> Packet {
    let mut p = Packet::new(Rev::V2_1, code);
    p.set_seq(seq);
    p.set_frp(if code == cmd::IRTRY { flag } else { frp });
    p.set_rrp(rrp);
    p.seal();
    p
}

pub fn feed_at(s: &mut Sim, d: usize, mut t: u64, p: &Packet) -> u64 {
    for f in p.to_flits() {
        s.chk.beat(t, d, 3, f);
        t += CLK;
    }
    t
}

/// A trained link with NULL FLITs in both directions and the cube's first TRET; returns the time of the next free beat.
pub fn base_link() -> (Sim, u64) {
    let mut s = Sim::new(Rev::V2_1, 1, 0);
    s.train();
    let mut t = s.t();
    for _ in 0..40 {
        s.chk.beat(t, H2C, 3, 0);
        s.chk.beat(t, C2H, 3, 0);
        t += CLK;
    }
    feed_at(&mut s, C2H, t, &flow(cmd::TRET, 1, 1, 0, 0));
    t += CLK;
    (s, t)
}

#[test]
fn lk5_limit_and_picosecond_the_startretry_stream_begins_64_clocks_after_the_corrupted_tail() {
    for (delta, ok) in [(0i64, true), (1, false), (-1, true)] {
        let (mut s, t) = base_link();
        s.chk.wire_hit(t, H2C);
        feed_at(&mut s, H2C, t, &flow(cmd::TRET, 1, 1, 0, 0));
        let due = t + 64 * CLK;
        let start = (due as i64 + delta) as u64;
        let mut tt = start;
        for _ in 0..6 {
            tt = feed_at(&mut s, C2H, tt, &flow(cmd::IRTRY, 0, 0, 1, 1));
        }
        let mut th = start + 8 * CLK;
        for _ in 0..6 {
            th = feed_at(&mut s, H2C, th, &flow(cmd::IRTRY, 0, 0, 1, 2));
        }
        s.chk.beat(th, H2C, 3, 0);
        s.chk.beat(tt, C2H, 3, 0);
        let ids = s.ids();
        if ok {
            assert!(ids.is_empty(), "delta {delta}: {}", s.dump());
        } else {
            assert_eq!(ids, ["HMC-LK5"], "delta {delta}: {}", s.dump());
            assert_eq!(s.chk.violations[0].t, start, "reported at the first IRTRY beat, to the picosecond");
        }
    }
}

#[test]
fn lk8_limit_and_picosecond_the_clear_stream_begins_within_the_programmed_length_plus_64_clocks() {
    for (delta, ok) in [(0i64, true), (1, false)] {
        let (mut s, t) = base_link();
        let mut tt = t;
        for _ in 0..6 {
            tt = feed_at(&mut s, C2H, tt, &flow(cmd::IRTRY, 0, 0, 0, 1));
        }
        s.chk.beat(tt, C2H, 3, 0);
        let due = t + (6 + 64) * CLK;
        let start = (due as i64 + delta) as u64;
        let mut th = start;
        for _ in 0..6 {
            th = feed_at(&mut s, H2C, th, &flow(cmd::IRTRY, 0, 0, 0, 2));
        }
        s.chk.beat(th, H2C, 3, 0);
        let ids = s.ids();
        if ok {
            assert!(ids.is_empty(), "{}", s.dump());
        } else {
            assert_eq!(ids, ["HMC-LK8"], "{}", s.dump());
            assert_eq!(s.chk.violations[0].t, start);
        }
    }
}

#[test]
fn lk4_picosecond_the_report_is_at_the_first_beat_after_the_stream() {
    for (n, ok) in [(6u32, true), (5, false), (7, false)] {
        let (mut s, t) = base_link();
        let mut tt = t;
        for _ in 0..n {
            tt = feed_at(&mut s, C2H, tt, &flow(cmd::IRTRY, 0, 0, 0, 1));
        }
        s.chk.beat(tt, C2H, 3, 0);
        let mut th = t + 5 * CLK;
        for _ in 0..6 {
            th = feed_at(&mut s, H2C, th, &flow(cmd::IRTRY, 0, 0, 0, 2));
        }
        s.chk.beat(th, H2C, 3, 0);
        if ok {
            assert!(s.ids().is_empty(), "{}", s.dump());
        } else {
            assert_eq!(s.ids(), ["HMC-LK4"], "n={n}: {}", s.dump());
            assert_eq!(s.chk.violations[0].t, tt);
        }
    }
}

#[test]
fn lk4_an_irtry_packet_with_neither_or_both_flags_is_reported_at_its_beat() {
    for flag in [0u16, 3] {
        let (mut s, t) = base_link();
        feed_at(&mut s, H2C, t, &flow(cmd::IRTRY, 0, 0, 0, flag));
        assert_eq!(s.ids(), ["HMC-LK4"], "flag {flag}: {}", s.dump());
        assert_eq!(s.chk.violations[0].t, t);
    }
}
