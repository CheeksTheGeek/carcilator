// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Advanced Package x64 data lane repair (UCIe 4.0 4.3.1 .. 4.3.3, MBINIT.REPAIRMB steps 4 .. 6, MBTRAIN.REPAIR): the Rust die repairs one or two failed lanes per group of 32 onto the
//! redundant lanes, early (MBINIT.REPAIRMB) and late (MBTRAIN.REPAIR, adding to the repairs made before), with the board straight and reversed, and the checker is quiet. UC-LN5 (the
//! announced repair names the failed lanes) and UC-LN6 (the repair is checked by a second test) are judged at the tick of the message they judge, and at their limits (two failures
//! in a group are repairable and announced exactly; three are not repairable and no Apply repair is expected).

mod common;
use common::*;
use ucie::chk::Checker;
use ucie::d2d::Adapter;
use ucie::link::Link;
use ucie::phy::RDI_ACTIVE;
use ucie::seq_table::S_MBINIT_REPAIRMB;
use ucie::pins::{Dir, Geometry, Level};

struct Out {
    ids: Vec<&'static str>,
    text: String,
    a_bad: Vec<usize>,
    b_peer: usize,
    active: bool,
    trainerrors: u32,
}

/// Two x64 Advanced Package Rust modules; lanes `early` of A's Transmitter are stuck from the start, lanes `late` stick once A is in MBTRAIN.
fn run(reversed: bool, early: &[usize], late: &[usize]) -> Out {
    let (ca, cb) = cfgs(Geometry::ADV64);
    let mut l = Link::new(ca, cb, reversed);
    for &p in early {
        l.a_to_b.stuck.push((p, Level::Hi));
    }
    for &p in late {
        l.a_to_b.stuck_late.push((p, Level::Hi));
    }
    l.ada = Some(Adapter::new(60));
    l.adb = Some(Adapter::new(60));
    l.a.rdi_req = RDI_ACTIVE;
    l.b.rdi_req = RDI_ACTIVE;
    let mut chk = Checker::new(l.g, l.a.cfg.ms);
    for _ in 0..8_000_000u64 {
        if (0x30..=0x3c).contains(&l.a.st) {
            l.a_to_b.late_on = true;
        }
        l.step();
        chk.tick(&l.ta, &l.tb, l.a.st, l.b.st);
        if l.ada.as_ref().is_some_and(|a| a.done()) && l.adb.as_ref().is_some_and(|a| a.done()) {
            break;
        }
    }
    Out {
        ids: chk.rule_ids(),
        text: chk.v.iter().map(|v| v.to_string()).collect::<Vec<_>>().join("\n"),
        a_bad: l.a.mbtx.map.bad.clone(),
        b_peer: l.b.lane_repairs().1,
        active: l.ada.as_ref().is_some_and(|a| a.done()),
        trainerrors: l.a.stats.trainerrors + l.b.stats.trainerrors,
    }
}

#[test]
fn single_lane_repairs_at_the_ends_of_both_groups_are_quiet() {
    for rev in [false, true] {
        for lane in [0usize, 5, 31, 32, 63] {
            let o = run(rev, &[lane], &[]);
            assert!(o.active && o.ids.is_empty(), "rev {rev} lane {lane}: {:?}\n{}", o.ids, o.text);
            assert_eq!(o.a_bad, vec![lane], "rev {rev} lane {lane}");
            assert_eq!(o.b_peer, 1, "the Receiver follows the Apply repair");
        }
    }
}

#[test]
fn two_lane_repairs_in_one_group_and_in_both_groups_are_quiet() {
    for rev in [false, true] {
        for lanes in [vec![5usize, 20], vec![7, 40], vec![3, 4, 33, 62], vec![0, 31], vec![32, 63]] {
            let o = run(rev, &lanes, &[]);
            assert!(o.active && o.ids.is_empty(), "rev {rev} {lanes:?}: {:?}\n{}", o.ids, o.text);
            assert_eq!(o.a_bad, lanes, "rev {rev}");
            assert_eq!(o.b_peer, lanes.len());
        }
    }
}

#[test]
fn three_failures_in_a_group_are_not_repairable() {
    // the limit of the repair resources (4.3.3.2): two lanes per group of 32; the third ends in TRAINERROR (the handshake is legal), never in an Apply repair
    let o = run(false, &[1, 2, 3], &[]);
    assert!(!o.active && o.trainerrors >= 1, "active {} trainerrors {}", o.active, o.trainerrors);
    assert!(o.ids.is_empty(), "{:?}\n{}", o.ids, o.text);
}

#[test]
fn a_late_failure_adds_to_the_early_repair_with_the_board_straight_and_reversed() {
    // MBTRAIN.REPAIR (LINKSPEED error): the failed Receiver lanes name Transmitter lanes (reversal undone) and join the repairs made in MBINIT.REPAIRMB
    let mut bad_cases = Vec::new();
    for rev in [false, true] {
        for (early, late) in [(vec![5usize], vec![20usize]), (vec![], vec![9]), (vec![40], vec![3])] {
            let o = run(rev, &early, &late);
            let mut want: Vec<usize> = early.iter().chain(late.iter()).copied().collect();
            want.sort_unstable();
            if !(o.active && o.ids.is_empty() && o.a_bad == want) {
                bad_cases.push(format!("rev {rev} {early:?} {late:?}: active {} ids {:?} bad {:?}", o.active, o.ids, o.a_bad));
            }
        }
    }
    assert!(bad_cases.is_empty(), "{bad_cases:#?}");
}

// ---- UC-LN5 / UC-LN6 on injected messages ---------------------------------------------------------------------------------------

const MS: u64 = 20_000;

fn checker() -> Checker {
    let mut c = Checker::new(Geometry::ADV64, MS);
    c.assume_state(0, S_MBINIT_REPAIRMB);
    c
}

fn tick(c: &mut Checker, n: u64) {
    let idle = Dir::reset(Geometry::ADV64);
    for _ in 0..n {
        c.tick(&idle, &idle, S_MBINIT_REPAIRMB, S_MBINIT_REPAIRMB);
    }
}

fn results(c: &mut Checker, failed: &[usize]) {
    c.inject(0, "Tx Init D to C results req", 0, 0);
    let mut d = u64::MAX;
    for &q in failed {
        d &= !(1u64 << q);
    }
    c.inject(1, "Tx Init D to C results resp", 0, d);
}

fn apply(c: &mut Checker, bytes: [u8; 4]) {
    let d = 0xFFFF_FFFF_0000_0000u64 | u64::from(u32::from_le_bytes(bytes));
    c.inject(0, "MBINIT.REPAIRMB Apply repair req", 0, d);
    c.inject(1, "MBINIT.REPAIRMB Apply repair resp", 0, 0);
}

fn ln(c: &Checker, id: &str) -> Vec<u64> {
    c.v.iter().filter(|v| v.rule.id() == id).map(|v| v.t).collect()
}

#[test]
fn ln5_exact_announcements_are_quiet_and_each_wrong_one_is_reported_at_its_tick() {
    // limit: two failures in group 0 and two in group 1, announced in order TRD_P[0..3]
    let mut c = checker();
    tick(&mut c, 10);
    results(&mut c, &[3, 20, 33, 62]);
    apply(&mut c, [3, 20, 33, 62]);
    assert!(ln(&c, "UC-LN5").is_empty(), "{:?}", c.v.iter().map(|v| v.to_string()).collect::<Vec<_>>());
    // negative: the lower lane of group 0 named wrongly, a lane that did not fail, a failed lane left out, a repair without a failure
    for (failed, ann) in [(vec![3usize], [4u8, 0xff, 0xff, 0xff]), (vec![3, 20], [3, 0xff, 0xff, 0xff]), (vec![3, 20], [3, 21, 0xff, 0xff]), (vec![], [3, 0xff, 0xff, 0xff])] {
        let mut c = checker();
        tick(&mut c, 17);
        results(&mut c, &failed);
        let t0 = c.now() * ucie::pins::TICK_PS;
        apply(&mut c, ann);
        assert_eq!(ln(&c, "UC-LN5"), vec![t0], "failed {failed:?} announced {ann:?}");
    }
    // three failures in a group: not repairable, no Apply repair is expected and none is judged
    let mut c = checker();
    results(&mut c, &[1, 2, 3]);
    apply(&mut c, [1, 2, 0xff, 0xff]);
    assert!(ln(&c, "UC-LN5").is_empty());
}

#[test]
fn ln6_a_repair_needs_a_repeated_test_before_the_end_of_the_substate() {
    // negative: end req straight after the Apply repair resp, reported at the tick of the end req
    let mut c = checker();
    tick(&mut c, 33);
    apply(&mut c, [5, 0xff, 0xff, 0xff]);
    tick(&mut c, 40);
    let t0 = c.now() * ucie::pins::TICK_PS;
    c.inject(0, "MBINIT.REPAIRMB end req", 0, 0);
    assert_eq!(ln(&c, "UC-LN6"), vec![t0]);
    // at the limit: no repair, no test needed
    let mut c = checker();
    tick(&mut c, 33);
    c.inject(0, "MBINIT.REPAIRMB end req", 0, 0);
    assert!(ln(&c, "UC-LN6").is_empty());
}
