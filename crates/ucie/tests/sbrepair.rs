// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Advanced Package sideband repair (UCIe 4.0 4.5.3.2 steps 1 .. 9, register 9.5.3.39 bits 23:16): defects on the four sideband pins of the channel leave the Link trainable as long as
//! one data / clock combination works, the Results travel in {SBINIT Out of Reset}, the register fields read them, and UC-SR1 .. UC-SR3 judge each step at the tick where it happens.

mod common;
use common::*;
use ucie::chk::Checker;
use ucie::link::Link;
use ucie::pindef::{PinDefects, PinId};
use ucie::pins::{Dir, Geometry, Level, TICK_PS};
use ucie::sbrepair::{self, combo_pins, expected_result, result_of, select, tx_pair};
use ucie::seq_table::S_SBINIT;

fn stuck(p: &[(PinId, Level)]) -> PinDefects {
    PinDefects { stuck: p.to_vec(), short: vec![] }
}

struct Out {
    ids: Vec<&'static str>,
    text: String,
    first: Vec<(String, u64)>,
    link: Link,
    reached: bool,
}

/// Two x64 Rust modules over a channel whose A -> B direction has `ab` and B -> A direction has `ba` defects; `tune` sets faults before the run.
fn run(ab: PinDefects, ba: PinDefects, tune: impl FnOnce(&mut Link)) -> Out {
    let (ca, cb) = cfgs(Geometry::ADV64);
    let mut l = Link::new(ca, cb, false);
    l.a_to_b.pins = ab.clone();
    l.b_to_a.pins = ba.clone();
    l.a.rdi_req = ucie::phy::RDI_ACTIVE;
    l.b.rdi_req = ucie::phy::RDI_ACTIVE;
    tune(&mut l);
    let mut chk = Checker::new(l.g, l.a.cfg.ms);
    chk.declare_pin_defects(0, ab);
    chk.declare_pin_defects(1, ba);
    for _ in 0..1_500_000u64 {
        l.step();
        chk.tick(&l.ta, &l.tb, l.a.st, l.b.st);
        if l.a.st == ucie::seq_table::S_ACTIVE && l.b.st == ucie::seq_table::S_ACTIVE {
            break;
        }
    }
    let reached = l.a.st == ucie::seq_table::S_ACTIVE && l.b.st == ucie::seq_table::S_ACTIVE;
    Out { ids: chk.rule_ids(), text: chk.v.iter().map(|v| v.to_string()).collect::<Vec<_>>().join("\n"), first: chk.v.iter().map(|v| (v.rule.id().to_string(), v.t)).collect(), link: l, reached }
}

// ---- the decisions ---------------------------------------------------------------------------------------------------------------

#[test]
fn the_priority_of_step_6_picks_the_lowest_detected_combination() {
    assert_eq!(select(0b1111), Some(0));
    assert_eq!(select(0b1110), Some(1));
    assert_eq!(select(0b1100), Some(2));
    assert_eq!(select(0b1000), Some(3));
    assert_eq!(select(0b0000), None, "Sideband is not functional");
    assert_eq!(select(0b1010), Some(1));
    // CKSB sampling DATASB = bit 0, CKSBRD sampling DATASB = bit 1, CKSB sampling DATASBRD = bit 2, CKSBRD sampling DATASBRD = bit 3
    assert_eq!(combo_pins(0), (false, false));
    assert_eq!(combo_pins(1), (false, true));
    assert_eq!(combo_pins(2), (true, false));
    assert_eq!(combo_pins(3), (true, true));
    assert_eq!(tx_pair(0b0100), Some((true, false)));
    assert_eq!(tx_pair(0), None);
}

#[test]
fn a_combination_is_detected_when_its_data_pin_and_its_clock_pin_work() {
    // pins in the order DATASB, CKSB, DATASBRD, CKSBRD
    assert_eq!(result_of([true; 4]), 0b1111);
    assert_eq!(result_of([false, true, true, true]), 0b1100, "DATASB dead: the combinations on DATASBRD");
    assert_eq!(result_of([true, false, true, true]), 0b1010, "CKSB dead: the combinations on CKSBRD");
    assert_eq!(result_of([true, true, false, true]), 0b0011);
    assert_eq!(result_of([true, true, true, false]), 0b0101);
    assert_eq!(result_of([false, false, true, true]), 0b1000, "one working pair of each kind: one combination");
    assert_eq!(result_of([true, true, false, false]), 0b0001);
    assert_eq!(result_of([false, true, false, true]), 0, "no data pin works");
    assert_eq!(result_of([true, false, true, false]), 0, "no clock pin works");
    assert_eq!(expected_result(&stuck(&[(PinId::Sbd, Level::Lo), (PinId::Sbckrd, Level::Hi)])), 0b0100);
}

// ---- the Link --------------------------------------------------------------------------------------------------------------------

#[test]
fn a_clean_sideband_reads_fh_fh_and_the_pattern_and_messages_run_on_the_main_pair() {
    let o = run(PinDefects::default(), PinDefects::default(), |_| {});
    assert!(o.reached && o.ids.is_empty(), "{:?}\n{}", o.ids, o.text);
    assert_eq!(o.link.a.sb_fields(), 0x00ff_0000);
    assert_eq!(o.link.b.sb_fields(), 0x00ff_0000);
}

#[test]
fn every_single_pin_defect_is_repaired_in_both_directions_with_both_stuck_levels() {
    for pin in [PinId::Sbd, PinId::Sbck, PinId::Sbdrd, PinId::Sbckrd] {
        for lv in [Level::Lo, Level::Hi] {
            for dir in 0..2 {
                let d = stuck(&[(pin, lv)]);
                let (ab, ba) = if dir == 0 { (d.clone(), PinDefects::default()) } else { (PinDefects::default(), d.clone()) };
                let o = run(ab, ba, |_| {});
                assert!(o.reached && o.ids.is_empty(), "{pin:?} {lv:?} dir {dir}: reached {} {:?}\n{}", o.reached, o.ids, o.text);
                // the Receiver that sees the defect sent the Result, the other module's Transmitter follows it
                let res = u32::from(expected_result(&d));
                let (rx, tx) = if dir == 0 { (&o.link.b, &o.link.a) } else { (&o.link.a, &o.link.b) };
                assert_eq!(rx.sb_fields() >> 20 & 0xf, res, "{pin:?} {lv:?} dir {dir}: Receiver field");
                assert_eq!(tx.sb_fields() >> 16 & 0xf, res, "{pin:?} {lv:?} dir {dir}: Transmitter field");
                assert_eq!(rx.sb_fields() >> 16 & 0xf, 0xf);
                assert_eq!(tx.sb_fields() >> 20 & 0xf, 0xf);
            }
        }
    }
}

#[test]
fn only_one_working_combination_is_enough_each_of_the_four() {
    // limit: three of the four pins' worth of combinations dead, the Link still trains on the one that is left
    for (dead, want) in [
        (vec![PinId::Sbckrd, PinId::Sbdrd], 0b0001u8),
        (vec![PinId::Sbck, PinId::Sbdrd], 0b0010),
        (vec![PinId::Sbd, PinId::Sbckrd], 0b0100),
        (vec![PinId::Sbd, PinId::Sbck], 0b1000),
    ] {
        let d = stuck(&dead.iter().map(|p| (*p, Level::Lo)).collect::<Vec<_>>());
        let o = run(d, PinDefects::default(), |_| {});
        assert!(o.reached && o.ids.is_empty(), "{dead:?}: reached {} {:?}\n{}", o.reached, o.ids, o.text);
        assert_eq!(o.link.b.sb_fields() >> 20 & 0xf, u32::from(want), "{dead:?}");
        assert_eq!(o.link.a.sb_fields() >> 16 & 0xf, u32::from(want), "{dead:?}");
    }
}

#[test]
fn defects_in_both_directions_use_different_combinations_in_each() {
    let o = run(stuck(&[(PinId::Sbd, Level::Lo)]), stuck(&[(PinId::Sbck, Level::Hi)]), |_| {});
    assert!(o.reached && o.ids.is_empty(), "{:?}\n{}", o.ids, o.text);
    // A -> B has DATASB dead: B's Result is 1100b (combinations on DATASBRD); B -> A has CKSB dead: A's Result is 1010b (combinations on CKSBRD)
    assert_eq!(o.link.a.sb_fields(), sbrepair::reg_bits(0b1100, 0b1010));
    assert_eq!(o.link.b.sb_fields(), sbrepair::reg_bits(0b1010, 0b1100));
}

#[test]
fn an_unrepairable_sideband_ends_in_trainerror_without_a_rule_broken() {
    // both data pins of one direction dead (no combination can detect the pattern): the Receiver stays in SBINIT, the 8 ms timeout ends the attempt
    let o = run(stuck(&[(PinId::Sbd, Level::Lo), (PinId::Sbdrd, Level::Lo)]), PinDefects::default(), |_| {});
    assert!(!o.reached);
    assert!(o.link.a.stats.trainerrors + o.link.b.stats.trainerrors >= 1);
    assert!(o.ids.is_empty(), "{:?}\n{}", o.ids, o.text);
}

// ---- UC-SR1 .. UC-SR3 on faults of the Rust die: each caught by its own rule alone -------------------------------------------------

#[test]
fn sr1_the_redundant_pair_does_not_mirror_the_message_words() {
    let o = run(PinDefects::default(), PinDefects::default(), |l| l.a.flt_sb.no_mirror = true);
    assert_eq!(o.ids, vec!["UC-SR1"], "{}", o.text);
}

#[test]
fn sr2_a_result_that_is_not_what_the_receiver_saw() {
    // module A reports 1110b on a clean channel and listens on combination 1 from then on; B's Transmitter follows the reported Result, the Link trains
    let o = run(PinDefects::default(), PinDefects::default(), |l| l.a.flt_sb.result_xor = 0b0001);
    assert_eq!(o.ids, vec!["UC-SR2"], "{}", o.text);
    assert!(o.reached);
    // the limit: every other single bit flipped (a combination named detected that is not, or one named dead that works) is reported alike
    for x in [0b0010u8, 0b0100, 0b1000] {
        let o = run(PinDefects::default(), PinDefects::default(), |l| l.a.flt_sb.result_xor = x);
        assert_eq!(o.ids, vec!["UC-SR2"], "xor {x:04b}: {}", o.text);
    }
}

#[test]
fn sr3_a_word_on_the_pin_outside_the_functional_sideband() {
    let o = run(PinDefects::default(), PinDefects::default(), |l| l.a.flt_sb.extra_pin = true);
    assert_eq!(o.ids, vec!["UC-SR3"], "{}", o.text);
    // with the functional sideband on the redundant pair the main data pin is the extra one
    let o = run(PinDefects::default(), stuck(&[(PinId::Sbd, Level::Lo)]), |l| l.b.flt_sb.extra_pin = true);
    assert!(o.ids.contains(&"UC-SR3"), "{:?}\n{}", o.ids, o.text);
}

// ---- tick-exact judgements on injected messages ----------------------------------------------------------------------------------------

fn sb_checker() -> Checker {
    let g = Geometry::ADV64;
    let mut c = Checker::new(g, 20_000);
    c.tick(&Dir::reset(g), &Dir::reset(g), S_SBINIT, S_SBINIT);
    c
}

#[test]
fn sr2_is_judged_at_the_tick_of_the_message_and_a_matching_result_is_quiet() {
    let mut c = sb_checker();
    for _ in 0..17 {
        c.tick(&Dir::reset(Geometry::ADV64), &Dir::reset(Geometry::ADV64), S_SBINIT, S_SBINIT);
    }
    let t0 = c.now() * TICK_PS;
    c.inject(0, "SBINIT out of Reset", 0b1110, 0);
    let ts: Vec<u64> = c.v.iter().filter(|v| v.rule.id() == "UC-SR2").map(|v| v.t).collect();
    assert_eq!(ts, vec![t0]);
    // matching: with the declared defect on module 1's DATASB (what module 0's Transmitter drives toward 1), module 1 must report 1100b
    let mut c = sb_checker();
    c.declare_pin_defects(0, stuck(&[(PinId::Sbd, Level::Lo)]));
    c.inject(1, "SBINIT out of Reset", 0b1100, 0);
    c.inject(0, "SBINIT out of Reset", 0b1111, 0);
    assert!(c.rule_ids().is_empty(), "{:?}", c.rule_ids());
    c.inject(1, "SBINIT out of Reset", 0b1101, 0);
    assert_eq!(c.rule_ids(), vec!["UC-SR2"]);
}

#[test]
fn sr3_the_pair_is_applied_at_the_first_gap_after_both_messages_and_judged_from_then_on() {
    let g = Geometry::ADV64;
    let mut c = sb_checker();
    c.declare_pin_defects(1, stuck(&[(PinId::Sbd, Level::Lo)]));
    c.inject(0, "SBINIT out of Reset", 0b1100, 0);
    c.inject(1, "SBINIT out of Reset", 0b1111, 0);
    // module 0 follows module 1's Result 1111b (main pair), module 1 follows module 0's Result 1100b: combination 2, DATASBRD / CKSB
    let idle = Dir::reset(g);
    for _ in 0..30 {
        c.tick(&idle, &idle, S_SBINIT, S_SBINIT);
    }
    assert!(c.rule_ids().is_empty());
    // module 1: the redundant data pin is its functional one, a high main data pin is the defect, reported at its tick
    let mut b = Dir::reset(g);
    let t0 = c.now() * TICK_PS;
    b.sb_d = Level::Hi;
    c.tick(&idle, &b, S_SBINIT, S_SBINIT);
    let ts: Vec<u64> = c.v.iter().filter(|v| v.rule.id() == "UC-SR3").map(|v| v.t).collect();
    assert_eq!(ts.first(), Some(&(t0 + TICK_PS)), "{:?}", c.v.iter().map(|v| v.to_string()).collect::<Vec<_>>());
    let _ = sbrepair::reg_bits(0, 0);
}
