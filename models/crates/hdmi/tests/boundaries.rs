// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Exact boundaries of the numeric limits the checkers enforce (each limit is read through `mutation::lim`): one character or one unit inside is clean, one
//! outside is the rule. These pin both directions of every limit for the mutation run.
mod common;
use common::*;
use hdmi::packet::Packet;
use hdmi::rules::Rule;
use hdmi::stream::Stream;
use hdmi::tmds;

#[test]
fn preamble_of_9_is_p2() {
    let mut s = lead();
    s.control(3, 0, true, true);
    s.control(9, tmds::CTL_ISLAND, true, true);
    s.island(&[Packet::null()], true, true);
    tail(&mut s);
    assert_eq!(rules_of(&s.v, hdmi_cfg()), vec![Rule::Preamble]);
}

#[test]
fn extended_control_gap_is_exact() {
    // control(32) resets the gap at its 32nd character; then m blocks of 48 characters (control run 12) follow
    let stream = |m: usize| {
        let mut s = Stream::new();
        s.control(32, 0, true, true);
        for _ in 0..m {
            s.control(4, 0, true, true);
            s.preamble(true, true, true);
            s.island(&[Packet::null()], true, true);
        }
        s.v
    };
    let mut cc = hdmi_cfg();
    cc.ext_gap_chars = 96;
    assert!(check(&stream(2), cc.clone()).violations.is_empty(), "exactly 96 clocks since the extended control period is allowed");
    cc.ext_gap_chars = 95;
    assert_eq!(rules_of(&stream(2), cc), vec![Rule::ExtendedControl]);
}

#[test]
fn acr_n_and_cts_boundaries() {
    let mut cc = hdmi_cfg();
    cc.fs_hz = Some(48_000);
    let rules = |n: u32, cts: u32| rules_of(&pk_stream(&[Packet::acr(n, cts)]), cc.clone());
    assert!(rules(4096, 16800).is_empty());
    assert_eq!(rules(4095, 16797), vec![Rule::AcrN]);
    assert!(rules(20480, 84000).is_empty());
    assert_eq!(rules(20481, 84004), vec![Rule::AcrN]);
    assert!(rules(4096, 16798).is_empty());
    assert_eq!(rules(4096, 16797), vec![Rule::AcrCts]);
    assert!(rules(4096, 0).is_empty(), "CTS = 0 means no new value (5.3.3)");
}
