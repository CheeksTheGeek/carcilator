// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Runtime Recalibration (UCIe 4.0 4.6, 5.5.1): the Receiver asks with {RECAL.track pattern init req}, the Module Partner answers {init resp}, enables its Track Transmitter and sends the
//! pattern of the forwarded clock (the clock is enabled for it if the Link is clock gated) until {done req}, answers {done resp}; between iterations an unterminated Link alternates
//! Track between low and high. Rules UC-RC1 and UC-RC2.

mod common;
use common::*;
use ucie::chk::Checker;
use ucie::link::Link;
use ucie::phy::RDI_ACTIVE;
use ucie::pins::{Dir, Geometry, Level};
use ucie::sb;
use ucie::seq_table::*;

struct Out {
    ids: Vec<&'static str>,
    text: String,
    served: [u64; 2],
    done: [u64; 2],
    recals: u64,
    /// Track toggles seen from each module while its pattern ran, and Track levels at the end of each of its iterations.
    toggles: [u64; 2],
    idle_levels: [Vec<Level>; 2],
}

fn run(plan_a: u8, plan_b: u8, tune: impl FnOnce(&mut Link), ticks: u64) -> Out {
    let (ca, cb) = cfgs(Geometry::STD16);
    let mut l = Link::new(ca, cb, false);
    l.a.rdi_req = RDI_ACTIVE;
    l.b.rdi_req = RDI_ACTIVE;
    l.a.recal_plan = plan_a;
    l.b.recal_plan = plan_b;
    if std::env::var_os("RECAL_TRAFFIC").is_some() {
        l.ada = Some(ucie::d2d::Adapter::new(300));
        l.adb = Some(ucie::d2d::Adapter::new(300));
    }
    tune(&mut l);
    let mut chk = Checker::new(l.g, MS);
    let mut toggles = [0u64; 2];
    let mut prev_trk = [Level::Lo; 2];
    let mut idle_levels: [Vec<Level>; 2] = [Vec::new(), Vec::new()];
    let mut was_pat = [false; 2];
    let mut after = 0u64;
    for _ in 0..ticks {
        l.step();
        chk.tick(&l.ta, &l.tb, l.a.st, l.b.st);
        for (k, (p, d)) in [(&l.a, &l.ta), (&l.b, &l.tb)].into_iter().enumerate() {
            let pat = p.mbtx.trk_pat;
            if pat && d.trk != prev_trk[k] {
                toggles[k] += 1;
            }
            if was_pat[k] && !pat {
                idle_levels[k].push(d.trk);
            }
            was_pat[k] = pat;
            prev_trk[k] = d.trk;
        }
        let want = [u64::from(plan_b), u64::from(plan_a)];
        if l.a.stats.recals_served >= want[0] && l.b.stats.recals_served >= want[1] && l.a.stats.recals_done >= u64::from(plan_a) && l.b.stats.recals_done >= u64::from(plan_b) {
            after += 1;
            if after > 3000 {
                break;
            }
        }
    }
    let text = chk.v.iter().map(|v| v.to_string()).collect::<Vec<_>>().join("\n");
    Out { ids: chk.rule_ids(), text, served: [l.a.stats.recals_served, l.b.stats.recals_served], done: [l.a.stats.recals_done, l.b.stats.recals_done], recals: chk.recals, toggles, idle_levels }
}

#[test]
fn the_partner_answers_sends_the_pattern_and_alternates_the_idle_track_level() {
    let o = run(3, 0, |_| {}, 6_000_000);
    assert!(o.ids.is_empty(), "{:?}\n{}", o.ids, o.text);
    assert_eq!(o.done, [3, 0]);
    assert_eq!(o.served, [0, 3], "module B served three iterations for A");
    assert_eq!(o.recals, 3);
    assert!(o.toggles[1] > 3 * 2000, "the Track pattern toggles with the clock for the whole calibration time: {}", o.toggles[1]);
    assert_eq!(o.toggles[0], 0);
    assert_eq!(o.idle_levels[1], vec![Level::Hi, Level::Lo, Level::Hi], "Track alternates between consecutive iterations");
}

#[test]
fn both_modules_request_at_the_same_time() {
    let o = run(2, 2, |_| {}, 6_000_000);
    assert!(o.ids.is_empty(), "{:?}\n{}", o.ids, o.text);
    assert_eq!((o.done, o.served), ([2, 2], [2, 2]));
    assert_eq!(o.recals, 4);
}

#[test]
fn it_works_in_continuous_and_in_strobe_clock_mode() {
    for cont in [false, true] {
        let o = run(
            2,
            0,
            |l| {
                l.a.cfg.cont = cont;
                l.b.cfg.cont = cont;
            },
            4_000_000,
        );
        assert!(o.ids.is_empty(), "cont {cont}: {:?}\n{}", o.ids, o.text);
        assert_eq!(o.served, [0, 2], "cont {cont}");
    }
}

#[test]
fn a_partner_that_does_not_send_the_pattern_is_rc1_alone() {
    let o = run(1, 0, |l| l.b.mbtx.flt_recal_no_pattern = true, 4_000_000);
    assert_eq!(o.ids, vec!["UC-RC1"], "{}", o.text);
}

#[test]
fn a_partner_whose_idle_track_does_not_alternate_is_rc2_alone() {
    let o = run(1, 0, |l| l.b.mbtx.flt_recal_no_flip = true, 4_000_000);
    assert_eq!(o.ids, vec!["UC-RC2"], "{}", o.text);
    // and after an even number of iterations the level is low again: two iterations, no defect, the second iteration's level is checked by the clean test above
}

/// A synthetic module 0 in ACTIVE sends {RECAL.track pattern init resp} (word at tick 100), and from tick `start` Track follows its clock (which toggles every tick, 8 GT/s).
fn pattern_from(start: u64) -> Vec<&'static str> {
    let m = ucie::msg::by_name("RECAL.track pattern init resp");
    let h = sb::msg_hdr(sb::SRC_PHY, sb::DST_REMOTE | 2, m.code, m.sub, 0, None);
    let q = ucie::msg::by_name("RECAL.track pattern init req");
    let hq = sb::msg_hdr(sb::SRC_PHY, sb::DST_REMOTE | 2, q.code, q.sub, 0, None);
    let mut s = Syn::new();
    s.state(5, 0, S_ACTIVE, true).state(5, 1, S_ACTIVE, true);
    s.pkt(20, 1, hq, None);
    s.pkt(100, 0, h, None);
    s.tweak(move |t, i, d: &mut Dir| {
        if i == 0 {
            let ck = t % 2 == 0;
            d.ckp = Level::from_bool(ck);
            d.ckn = Level::from_bool(!ck);
            d.trk = if t >= start { Level::from_bool(ck) } else { Level::Lo };
        } else {
            d.trk = Level::Lo;
        }
    });
    s.run(start.max(1000) + 3000)
}

#[test]
fn the_pattern_is_judged_from_a_fixed_number_of_ticks_after_the_response() {
    // the decode tick of the response word is calibrated by scanning: the pattern may start up to RC_GRACE_TICKS after it, one tick later is UC-RC1
    let first_bad = (700..1100).find(|t| pattern_from(*t).contains(&"UC-RC1"));
    let b = first_bad.expect("a pattern that starts late is reported");
    assert!(!pattern_from(b - 1).contains(&"UC-RC1"), "one tick earlier is in time");
    assert!((730..=800).contains(&b), "the boundary is the decode tick of the word plus the grace: {b}");
}

#[test]
fn a_checker_that_never_saw_a_recalibration_still_demands_low() {
    let g = Geometry::STD16;
    let mut c = Checker::new(g, MS);
    c.assume_state(0, S_ACTIVE);
    c.assume_state(1, S_ACTIVE);
    let mut d = Dir::reset(g);
    d.trk = Level::Hi;
    for _ in 0..40 {
        c.tick(&d, &Dir::reset(g), S_ACTIVE, S_ACTIVE);
    }
    assert!(c.rule_ids().contains(&"UC-PN3"));
}
