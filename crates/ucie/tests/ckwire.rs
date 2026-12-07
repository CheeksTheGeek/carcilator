// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The Advanced Package clock / track / Valid repair wired into the Physical Layer (UCIe 4.0 4.5.3.3.3, 4.5.3.3.4, 4.3.4 .. 4.3.7, register 9.5.3.39): defects on the pins of the
//! channel, the repair the modules take, the checker's judgement from the pins, and the result register.

mod common;
use common::*;
use ucie::ckrepair::{Pin, derive_remap};
use ucie::link::Link;
use ucie::pindef::{PinDefects, PinId};
use ucie::pins::{Geometry, Level};
use ucie::seq_table::S_ACTIVE;

fn run(g: Geometry, defects: PinDefects, both_ways: bool) -> (Link, Run) {
    let (a, b) = cfgs(g);
    let mut l = Link::new(a, b, false);
    l.a_to_b.pins = defects.clone();
    if both_ways {
        l.b_to_a.pins = defects;
    }
    let r = run_checked(&mut l, 1_500_000, 30_000);
    (l, r)
}

fn stuck(p: PinId, v: Level) -> PinDefects {
    PinDefects { stuck: vec![(p, v)], short: vec![] }
}

#[test]
fn no_defect_no_repair_register_reads_no_repair() {
    let (l, r) = run(Geometry::ADV64, PinDefects::default(), false);
    assert!(r.reached && r.ids.is_empty(), "{:?}\n{}", r.ids, r.text);
    // 9.5.3.39: every repair field reads "No Repair"
    assert_eq!(l.a.adv.reg(), 0xf | 0xf << 4 | 3 << 8 | 3 << 10);
    assert_eq!(l.b.adv.reg(), l.a.adv.reg());
}

#[test]
fn clock_track_and_redundant_lane_defects_repair_onto_the_redundant_lane() {
    for (pin, bad, enc) in [(PinId::Ckp, Pin::Ckp, 0u32), (PinId::Ckn, Pin::Ckn, 1), (PinId::Trk, Pin::Trk, 2)] {
        for lv in [Level::Lo, Level::Hi] {
            let (l, r) = run(Geometry::ADV64, stuck(pin, lv), false);
            assert!(r.reached && l.a.st == S_ACTIVE && l.b.st == S_ACTIVE, "{pin:?} {lv:?}: not ACTIVE");
            assert!(r.ids.is_empty(), "{pin:?} {lv:?}: {:?}\n{}", r.ids, r.text);
            // module A transmits over the defective pins: its Transmitter remapped (4.3.5), B's Receiver took the same repair
            assert_eq!(l.a.mbtx.ck_remap, derive_remap(Some(bad)), "{pin:?}");
            assert_eq!(l.b.mbrx.rx_remap, derive_remap(Some(bad)), "{pin:?}");
            assert_eq!(l.a.adv.reg() & 0xf, enc, "TRDCK_P of A");
            assert_eq!(l.b.adv.reg() >> 4 & 0xf, enc, "RRDCK_P of B");
            assert_eq!(l.b.mbtx.ck_remap, derive_remap(None));
        }
    }
}

#[test]
fn valid_defect_repairs_onto_the_redundant_valid_lane() {
    for lv in [Level::Lo, Level::Hi] {
        let (l, r) = run(Geometry::ADV64, stuck(PinId::Vld, lv), false);
        assert!(r.reached && r.ids.is_empty(), "{lv:?}: {:?}\n{}", r.ids, r.text);
        assert!(l.a.mbtx.val_repaired && l.b.mbrx.val_repaired);
        assert_eq!(l.a.adv.reg() >> 8 & 3, 0);
        assert_eq!(l.b.adv.reg() >> 10 & 3, 0);
    }
}

#[test]
fn defects_in_both_directions_repair_both() {
    let (l, r) = run(Geometry::ADV64, stuck(PinId::Ckn, Level::Lo), true);
    assert!(r.reached && r.ids.is_empty(), "{:?}\n{}", r.ids, r.text);
    assert_eq!(l.a.mbtx.ck_remap, derive_remap(Some(Pin::Ckn)));
    assert_eq!(l.b.mbtx.ck_remap, derive_remap(Some(Pin::Ckn)));
}

#[test]
fn unrepairable_defects_go_to_trainerror_without_a_violation() {
    let cases = [
        ("two of the clock pins", PinDefects { stuck: vec![(PinId::Ckp, Level::Lo), (PinId::Trk, Level::Lo)], short: vec![] }),
        ("the redundant clock pin and one more", PinDefects { stuck: vec![(PinId::Ckn, Level::Lo), (PinId::Rdck, Level::Lo)], short: vec![] }),
        ("an electrical short", PinDefects { stuck: vec![], short: vec![PinId::Ckp, PinId::Ckn, PinId::Rdck, PinId::Trk] }),
        ("both Valid lanes", PinDefects { stuck: vec![(PinId::Vld, Level::Lo), (PinId::Rdvld, Level::Lo)], short: vec![] }),
        ("Valid and the redundant Valid shorted to high", PinDefects { stuck: vec![(PinId::Vld, Level::Lo), (PinId::Rdvld, Level::Hi)], short: vec![] }),
    ];
    for (name, d) in cases {
        let (a, b) = cfgs(Geometry::ADV64);
        let mut l = Link::new(a, b, false);
        l.a_to_b.pins = d;
        let r = run_checked(&mut l, 800_000, 1000);
        assert!(!r.reached, "{name}: reached ACTIVE");
        assert!(r.ids.is_empty(), "{name}: {:?}\n{}", r.ids, r.text);
        assert!(l.a.stats.trainerrors + l.b.stats.trainerrors >= 1, "{name}: no TRAINERROR");
    }
}

/// Each defect of the Transmitter / Receiver of module A is caught by exactly its own rule (the checker sees only pins and sideband messages).
fn only(rule: &str, setup: impl Fn(&mut Link)) {
    let (a, b) = cfgs(Geometry::ADV64);
    let mut l = Link::new(a, b, false);
    setup(&mut l);
    let r = run_checked(&mut l, 1_500_000, 5_000);
    assert!(!r.ids.is_empty() && r.ids.iter().all(|i| *i == rule), "{rule}: got {:?}\n{}", r.ids, r.text);
}

#[test]
fn cr1_two_pins_drive_the_pattern_of_a_round() {
    only("UC-CR1", |l| l.a.mbtx.flt.ck_extra = Some((Pin::Trk, Pin::Rdck)));
}

#[test]
fn cr1_fewer_than_eight_cycles_low_between_iterations() {
    // 40 UI per iteration: 32 UI of clock and 8 UI (4 cycles) low
    only("UC-CR1", |l| l.a.mbtx.flt.clk_iter = 40);
}

#[test]
fn cr1_wrong_number_of_iterations() {
    only("UC-CR1", |l| l.a.mbtx.flt.ck_iters = 127);
}

#[test]
fn cr2_the_log_of_a_receiver_does_not_follow_the_pins() {
    // B's Receiver reports RCKN_L as not detected in every round
    only("UC-CR2", |l| l.b.flt_ck.log_xor = 0b0010);
}

#[test]
fn cr3_a_repair_without_a_failed_lane() {
    only("UC-CR3", |l| l.a.flt_ck.force_repair = Some(Pin::Ckp));
}

#[test]
fn cr4_the_repair_is_announced_but_the_transmitter_is_not_remapped() {
    only("UC-CR4", |l| {
        l.a_to_b.pins = stuck(PinId::Ckp, Level::Lo);
        l.a.flt_ck.no_remap = true;
    });
}

#[test]
fn cr5_a_good_check_is_called_a_failure() {
    only("UC-CR5", |l| {
        l.a_to_b.pins = stuck(PinId::Ckn, Level::Lo);
        l.a.flt_ck.fail_check = true;
    });
}

#[test]
fn cr6_valtrain_on_both_valid_lanes_of_a_round() {
    only("UC-CR6", |l| l.a.mbtx.flt.val_extra = true);
}

#[test]
fn cr7_the_valid_log_does_not_follow_the_pins() {
    only("UC-CR7", |l| l.b.flt_ck.val_log_xor = 0b01);
}
