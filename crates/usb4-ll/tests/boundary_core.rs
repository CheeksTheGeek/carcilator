// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
#![allow(clippy::field_reassign_with_default, clippy::type_complexity)]
//! The pure decisions of `port.rs` (the Link Configuration a Port advertises, Table 4-20; the outcome of Phase 3, Table 4-30; the time scale) at every input. They were written for the
//! survivors of `tools/usb4-ll/mutate_port.py` on `port.rs` (docs/ref/usb4-ll/mutation-report.md).
use usb4_ll::line::Gen;
use usb4_ll::port::{decide, Cfg};
use usb4_ll::sb::lc;
use usb4_ll::t::*;

#[test]
fn the_link_configuration_register_carries_each_capability_in_its_own_bit() {
    // Table 4-20: one bit per capability; SB support is always 1; a Lane that is disabled or does not exist requests no Lane Enable
    let base = Cfg::default().link_cfg();
    assert_eq!(base & lc::SB_SUPPORT, lc::SB_SUPPORT);
    let flags: [(&str, fn(&mut Cfg), u32); 8] = [
        ("bonding", |c| c.bonding = true, lc::BONDING),
        ("rsfec2", |c| c.rsfec2 = true, lc::RSFEC_G2),
        ("rsfec3", |c| c.rsfec3 = true, lc::RSFEC_G3),
        ("gen4", |c| c.gen4 = true, lc::GEN4),
        ("asym3tx", |c| c.asym3tx = true, lc::ASYM3TX),
        ("asym3rx", |c| c.asym3rx = true, lc::ASYM3RX),
        ("req_asym_tx", |c| c.req_asym_tx = true, lc::REQ_ASYM_TX),
        ("req_asym_rx", |c| c.req_asym_rx = true, lc::REQ_ASYM_RX),
    ];
    for (n, set, bit) in flags {
        let mut c = Cfg::default();
        c.bonding = false;
        c.rsfec2 = false;
        c.rsfec3 = false;
        c.gen4 = false;
        c.asym3tx = false;
        c.asym3rx = false;
        c.req_asym_tx = false;
        c.req_asym_rx = false;
        let off = c.link_cfg();
        set(&mut c);
        let on = c.link_cfg();
        assert_eq!(off & bit, 0, "{n}: bit clear without the capability");
        assert_eq!(on & bit, bit, "{n}: bit set with it");
        assert_eq!(on ^ off, bit, "{n}: and nothing else changes");
    }
    let mut c = Cfg::default();
    c.gen3 = false;
    let off = c.link_cfg();
    c.gen3 = true;
    let on = c.link_cfg();
    assert_eq!((off & lc::GEN3, on & lc::GEN3), (0, lc::GEN3));
    assert_eq!(on ^ off, lc::GEN3);
}

#[test]
fn a_lane_requests_enable_only_when_it_exists_and_is_not_disabled_and_lane_1_needs_lane_0() {
    let want = |lanes: usize, dis: [bool; 2]| {
        let mut c = Cfg::default();
        c.lanes = lanes;
        c.ll.lane_disable = dis;
        let v = c.link_cfg();
        (v & lc::EN_REQ_L0 != 0, v & lc::EN_REQ_L1 != 0)
    };
    assert_eq!(want(1, [false, false]), (true, false));
    assert_eq!(want(2, [false, false]), (true, true));
    assert_eq!(want(2, [false, true]), (true, false), "Lane 1 disabled");
    assert_eq!(want(2, [true, false]), (false, false), "Lane 0 disabled: a Single-Lane Link cannot run on Lane 1");
    assert_eq!(want(2, [true, true]), (false, false));
    assert_eq!(want(1, [true, false]), (false, false));
}

#[test]
fn the_time_scale_divides_only_timers_of_1_ms_and_above() {
    // defined here (README, time scale): timers of 1 ms and above are divided by `tscale`
    let mut c = Cfg::default();
    c.tscale = 20;
    assert_eq!(c.scaled(MS - 1), MS - 1);
    assert_eq!(c.scaled(MS), MS / 20, "exactly 1 ms is scaled");
    assert_eq!(c.scaled(10 * MS), MS / 2);
    c.tscale = 0;
    assert_eq!(c.scaled(10 * MS), 10 * MS, "a scale of 0 is 1");
    assert_eq!(Cfg::default().t_lane_params, 2 * MS, "tLaneParams 1 .. 5 ms (README): the model sends the Broadcast RT every 2 ms");
}

/// Table 4-30, written out independently of `decide`.
fn reference(a: u32, b: u32, c3: bool, c4: bool, ca: bool) -> (bool, bool, bool, u8, bool, u8) {
    let both = |bit: u32| a & bit != 0 && b & bit != 0;
    let (l0, l1) = (both(lc::EN_REQ_L0), both(lc::EN_REQ_L1));
    let two = l0 && l1;
    let bonding = two && both(lc::BONDING);
    let g = if both(lc::GEN4) && c4 && two {
        4
    } else if both(lc::GEN3) && c3 {
        3
    } else {
        2
    };
    let fec = match g {
        2 => both(lc::RSFEC_G2),
        3 => both(lc::RSFEC_G3),
        _ => true,
    };
    let asym = if g == 4 && ca && a & lc::ASYM3TX != 0 && b & lc::ASYM3RX != 0 && a & lc::REQ_ASYM_TX != 0 && b & lc::REQ_ASYM_RX != 0 {
        1
    } else if g == 4 && ca && a & lc::ASYM3RX != 0 && b & lc::ASYM3TX != 0 && a & lc::REQ_ASYM_RX != 0 && b & lc::REQ_ASYM_TX != 0 {
        2
    } else {
        0
    };
    // Lane 0 not enabled: no Link at all, no generation
    (l0, l1, bonding, if l0 { g } else { 0 }, fec, asym)
}

#[test]
fn phase_3_decides_exactly_as_table_4_30_for_every_pair_of_link_configurations() {
    let bits = [lc::EN_REQ_L0, lc::EN_REQ_L1, lc::BONDING, lc::GEN3, lc::GEN4, lc::RSFEC_G2, lc::RSFEC_G3, lc::ASYM3TX, lc::ASYM3RX, lc::REQ_ASYM_TX, lc::REQ_ASYM_RX];
    let make = |m: u32| -> u32 { bits.iter().enumerate().filter(|(i, _)| m >> i & 1 == 1).fold(0, |v, (_, b)| v | b) };
    let n = 1u32 << bits.len();
    let mut checked = 0u64;
    for ma in 0..n {
        for mb in 0..n {
            let (a, b) = (make(ma), make(mb));
            for cable in 0..8u32 {
                let (c3, c4, ca) = (cable & 1 != 0, cable & 2 != 0, cable & 4 != 0);
                let d = decide(a, b, c3, c4, ca);
                let r = reference(a, b, c3, c4, ca);
                let g = match d.gn {
                    Some(Gen::G4) => 4,
                    Some(Gen::G3) => 3,
                    Some(_) => 2,
                    None => 0,
                };
                assert_eq!((d.en[0], d.en[1], d.bonding, g, d.fec, d.asym), r, "a {a:#x} b {b:#x} cable {c3} {c4} {ca}");
                checked += 1;
            }
        }
    }
    assert_eq!(checked, 8 * (n as u64) * (n as u64));
}
