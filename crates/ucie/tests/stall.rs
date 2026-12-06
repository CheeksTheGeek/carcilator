// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The stall handshake of 10.3.2 ("Stallreq/Ack Mechanism ... is mandatory for all FDI and RDI implementations"): the rules of the four-phase sequence, and its use before the RDI
//! status leaves Active for Retrain, PM, LinkReset or Disabled (UC-RD6, UC-RD7, UC-FD4, UC-FD5), judged on the sample sequences and on the Physical Layer / Adapter models.

mod common;
use common::*;
use ucie::chk::Checker;
use ucie::d2d::Adapter;
use ucie::ifc::{self, IfcChecker, Kind, Sample};
use ucie::link::Link;
use ucie::phy::{RDI_ACTIVE, RDI_L1, RDI_L2};
use ucie::pins::Geometry;

fn smp(sts: u8, req: bool, ack: bool) -> Sample {
    Sample { req: if sts == ifc::RESET { ifc::RESET } else { ifc::ACTIVE }, sts, stallreq: req, stallack: ack, ..Sample::default() }
}

/// Reset, NOP, Active, then `seq` ((status, req, ack) per clock).
fn run(kind: Kind, seq: &[(u8, bool, bool)]) -> Vec<&'static str> {
    let mut c = IfcChecker::new(kind);
    let rx = kind == Kind::Fdi;
    let wrap = |s: Sample| Sample { rx_req: rx, rx_sts: rx, ..s };
    c.sample(Sample { req: ifc::RESET, sts: ifc::RESET, ..Sample::default() });
    if rx {
        // the Rx_active handshake of the FDI (10.2.7)
        c.sample(Sample { req: ifc::RESET, sts: ifc::RESET, rx_req: true, ..Sample::default() });
        c.sample(Sample { req: ifc::ACTIVE, sts: ifc::RESET, rx_req: true, rx_sts: true, ..Sample::default() });
    } else {
        c.sample(Sample { req: ifc::ACTIVE, sts: ifc::RESET, ..Sample::default() });
    }
    c.sample(wrap(smp(ifc::ACTIVE, false, false)));
    for &(st, rq, ak) in seq {
        let mut s = smp(st, rq, ak);
        s.req = if matches!(st, ifc::L1 | ifc::L2) { st } else { s.req };
        c.sample(wrap(s));
    }
    c.rule_ids()
}

const A: u8 = ifc::ACTIVE;

#[test]
fn a_complete_handshake_with_the_exit_in_the_middle_is_clean_on_both_interfaces() {
    // first implementation of the Implementation Note: request, acknowledge, status update, request falls, acknowledge falls
    let seq = [(A, true, false), (A, true, true), (ifc::RETRAIN, true, true), (ifc::RETRAIN, false, true), (ifc::RETRAIN, false, false)];
    assert!(run(Kind::Rdi, &seq).is_empty(), "{:?}", run(Kind::Rdi, &seq));
    let seq = [(A, true, false), (A, true, true), (ifc::L1, true, true), (ifc::L1, false, true), (ifc::L1, false, false)];
    assert!(run(Kind::Fdi, &seq).is_empty(), "{:?}", run(Kind::Fdi, &seq));
    // the alternate implementation: the status is updated after pl_stallreq fell
    let seq = [(A, true, false), (A, true, true), (A, false, true), (ifc::L2, false, false)];
    assert!(run(Kind::Rdi, &seq).is_empty(), "{:?}", run(Kind::Rdi, &seq));
}

#[test]
fn the_four_phases_each_have_their_rule() {
    for kind in [Kind::Rdi, Kind::Fdi] {
        let (want, name) = if kind == Kind::Rdi { ("UC-RD6", "rdi") } else { ("UC-FD4", "fdi") };
        // 2: pl_stallreq rises while lp_stallack is still high
        let bad = [(A, true, false), (A, true, true), (A, false, true), (A, true, true), (A, false, true), (A, false, false)];
        assert_eq!(run(kind, &bad), vec![want], "{name}: a second request while the acknowledgement is up");
        // 3: pl_stallreq falls before lp_stallack rose
        assert_eq!(run(kind, &[(A, true, false), (A, false, false)]), vec![want], "{name}: request withdrawn");
        // 4: lp_stallack rises while pl_stallreq is low
        assert_eq!(run(kind, &[(A, false, false), (A, false, true), (A, false, false)]), vec![want], "{name}: acknowledgement without request");
        // 5: lp_stallack falls while pl_stallreq is still high
        assert_eq!(run(kind, &[(A, true, false), (A, true, true), (A, true, false)]), vec![want], "{name}: acknowledgement withdrawn");
    }
}

#[test]
fn irdy_while_the_acknowledgement_is_up_is_reported_on_the_rdi() {
    let mut c = IfcChecker::new(Kind::Rdi);
    for s in [Sample { req: ifc::RESET, sts: ifc::RESET, ..Sample::default() }, Sample { req: ifc::ACTIVE, sts: ifc::RESET, ..Sample::default() }, smp(A, false, false), smp(A, true, false), Sample { irdy: true, ..smp(A, true, true) }] {
        c.sample(s);
    }
    assert_eq!(c.rule_ids(), vec!["UC-RD6"]);
}

#[test]
fn leaving_active_without_the_handshake_is_reported_for_each_rdi_exit_and_the_fdi_pm_exits() {
    for to in [ifc::RETRAIN, ifc::L1, ifc::L2, ifc::LINKRESET, ifc::DISABLED] {
        assert_eq!(run(Kind::Rdi, &[(to, false, false)]), vec!["UC-RD7"], "rdi to {to}");
    }
    for to in [ifc::L1, ifc::L2] {
        assert_eq!(run(Kind::Fdi, &[(to, false, false)]), vec!["UC-FD5"], "fdi to {to}");
    }
    // LinkError is not an exit that needs the handshake (10.3.3.7), and neither are the FDI exits to Retrain (Flit Mode: "the Adapter must simply de-assert pl_trdy")
    assert!(run(Kind::Rdi, &[(ifc::LINKERROR, false, false)]).is_empty());
    assert!(run(Kind::Fdi, &[(ifc::RETRAIN, false, false)]).is_empty());
}

#[test]
fn a_handshake_of_an_earlier_visit_does_not_count_for_the_next_exit() {
    // Active -> Retrain behind a handshake, back to Active, then the next exit without one
    let seq = [(A, true, false), (A, true, true), (ifc::RETRAIN, true, true), (ifc::RETRAIN, false, true), (ifc::RETRAIN, false, false), (A, false, false), (ifc::L1, false, false)];
    assert_eq!(run(Kind::Rdi, &seq), vec!["UC-RD7"]);
}

// ---- the models ----------------------------------------------------------------------------------------------------------------------------------------------------------------

fn pair(total: u64, plan: &[u8]) -> Link {
    let (ca, cb) = cfgs(Geometry::STD16);
    let mut l = Link::new(ca, cb, false);
    let (mut a, mut b) = (Adapter::new(total), Adapter::new(total));
    a.pm_plan = plan.to_vec();
    b.pm_plan = plan.to_vec();
    l.ada = Some(a);
    l.adb = Some(b);
    l.a.rdi_req = RDI_ACTIVE;
    l.b.rdi_req = RDI_ACTIVE;
    l
}

struct Out {
    ids: Vec<&'static str>,
    text: String,
    stalls: [u64; 4],
    chk: Checker,
    done: bool,
}

fn run_link(l: &mut Link, ticks: u64, each: impl FnMut(&mut Link)) -> Out {
    run_link_until(l, ticks, each, |l| l.ada.as_ref().unwrap().done() && l.adb.as_ref().unwrap().done())
}

/// Run until `stop` (and, once a rule was reported, 3000 ticks more: the settle time of the end-to-end runs).
fn run_link_until(l: &mut Link, ticks: u64, mut each: impl FnMut(&mut Link), stop: impl Fn(&Link) -> bool) -> Out {
    let mut chk = Checker::new(l.g, MS);
    let mut cs = [IfcChecker::new(Kind::Rdi), IfcChecker::new(Kind::Fdi), IfcChecker::new(Kind::Rdi), IfcChecker::new(Kind::Fdi)];
    let mut done = false;
    let mut first_v: Option<u64> = None;
    for _ in 0..ticks {
        l.step();
        each(l);
        chk.tick(&l.ta, &l.tb, l.a.st, l.b.st);
        let (a, b) = (l.ada.as_ref().unwrap(), l.adb.as_ref().unwrap());
        if l.t > 8 {
            cs[0].sample(a.rdi_sample(&l.a));
            cs[1].sample(a.fdi_sample());
            cs[2].sample(b.rdi_sample(&l.b));
            cs[3].sample(b.fdi_sample());
        }
        if first_v.is_none() && (!chk.v.is_empty() || cs.iter().any(|c| !c.v.is_empty())) {
            first_v = Some(l.t);
        }
        if first_v.is_some_and(|t0| l.t - t0 >= 3000) {
            break;
        }
        if stop(l) {
            done = true;
            break;
        }
    }
    let mut ids = chk.rule_ids();
    let mut text = chk.v.iter().map(|v| v.to_string()).collect::<Vec<_>>().join("\n");
    for c in &cs {
        ids.extend(c.rule_ids());
        for v in &c.v {
            text.push_str(&format!("\n{v}"));
        }
    }
    ids.sort_unstable();
    ids.dedup();
    Out { ids, text, stalls: [cs[0].stalls, cs[1].stalls, cs[2].stalls, cs[3].stalls], chk, done }
}

#[test]
fn every_pm_entry_runs_behind_a_stall_handshake_on_the_rdi_and_the_fdi() {
    let mut l = pair(60, &[RDI_L1, RDI_L2]);
    let o = run_link(&mut l, 80_000_000, |_| {});
    assert!(o.done && o.ids.is_empty(), "{:?}\n{}", o.ids, o.text);
    assert_eq!(o.stalls, [2, 2, 2, 2], "two PM rounds: one RDI and one FDI handshake per die per round");
}

#[test]
fn a_retrain_runs_behind_a_stall_handshake_and_the_flits_go_on() {
    let mut l = pair(80, &[]);
    let mut asked = false;
    let o = run_link(&mut l, 20_000_000, |l| {
        if !asked && l.ada.as_ref().unwrap().cnt.payload_tx >= 20 && l.a.st == ucie::seq_table::S_ACTIVE {
            l.a.want_retrain = Some(ucie::phy::RT_TXSELFCAL);
            asked = true;
        }
    });
    assert!(asked && o.done, "retrain requested {asked}, done {}", o.done);
    assert!(o.ids.is_empty(), "{:?}\n{}", o.ids, o.text);
    assert!(o.chk.retrains >= 1);
    assert!(o.stalls[0] >= 1 && o.stalls[2] >= 1, "both Physical Layers stalled their Adapter before the Retrain: {:?}", o.stalls);
}

#[test]
fn link_reset_and_disabled_run_behind_a_stall_handshake() {
    // either die may be the one whose Protocol Layer asks: the partner's TRAINERROR request can arrive before this die's handshake is through and is then answered after it
    for kind in [ucie::phy::RDI_LINKRESET, ucie::phy::RDI_DISABLED] {
        for from_a in [true, false] {
            let mut l = pair(40, &[]);
            if from_a {
                l.ada = Some(Adapter::new(40).with_link_down(kind));
            } else {
                l.adb = Some(Adapter::new(40).with_link_down(kind));
            }
            let o = run_link_until(&mut l, 30_000_000, |_| {}, |l| (l.ada.as_ref().unwrap().ld_done || l.adb.as_ref().unwrap().ld_done) && l.ada.as_ref().unwrap().done() && l.adb.as_ref().unwrap().done());
            assert!(o.done && o.ids.is_empty(), "kind {kind} from_a {from_a}: {:?}\n{}", o.ids, o.text);
            assert!(o.stalls[0] >= 1 && o.stalls[2] >= 1, "kind {kind} from_a {from_a}: {:?}", o.stalls);
        }
    }
}

#[test]
fn a_physical_layer_that_leaves_active_without_the_handshake_is_rd7_alone() {
    let mut l = pair(60, &[RDI_L1]);
    l.a.flt_no_stall = true;
    let o = run_link(&mut l, 80_000_000, |_| {});
    assert_eq!(o.ids, vec!["UC-RD7"], "{}", o.text);
}

#[test]
fn a_physical_layer_that_withdraws_the_request_early_is_rd6_alone() {
    let mut l = pair(60, &[RDI_L1]);
    l.b.flt_stall_drop = true;
    let o = run_link(&mut l, 3_000_000, |_| {});
    assert_eq!(o.ids, vec!["UC-RD6"], "{}", o.text);
}

#[test]
fn an_fdi_that_goes_to_l1_without_the_handshake_is_fd5_alone() {
    let mut l = pair(60, &[RDI_L1]);
    l.ada.as_mut().unwrap().flt_fdi_no_stall = true;
    let o = run_link(&mut l, 80_000_000, |_| {});
    assert_eq!(o.ids, vec!["UC-FD5"], "{}", o.text);
}
