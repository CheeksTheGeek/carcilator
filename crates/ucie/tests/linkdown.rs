// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Adapter LSM / RDI LinkReset and Disabled (UCIe 4.0 3.5, 10.3.3.5, 10.3.3.6, 10.3.3.8, 10.3.5.1): the Protocol Layer stub of one die asks for the state after its batch, the Adapter
//! LSMs negotiate it with {LinkMgmt.Adapter0.Req / Rsp.LinkReset | Disable}, the RDI handshake takes the Link down to RESET, the stub asks for Active again and a second batch runs
//! over the retrained Link. Rules UC-LD1 / UC-LD2.

mod common;
use common::*;
use ucie::chk::Checker;
use ucie::d2d::Adapter;
use ucie::ifc::{IfcChecker, Kind};
use ucie::link::Link;
use ucie::phy::{RDI_ACTIVE, RDI_DISABLED, RDI_LINKRESET};
use ucie::pins::{Dir, Geometry};
use ucie::seq_table::{S_ACTIVE, S_RESET};

struct Out {
    ids: Vec<&'static str>,
    text: String,
    seen: [[bool; 2]; 3],
    payload: (u64, u64),
    trainerrors: u64,
    arcs_ok: bool,
}

/// Rust die A asks for `kind` (`from_a`) or die B does; `tune` sets defects.
fn run(kind: u8, from_a: bool, tune: impl FnOnce(&mut Link), ticks: u64) -> Out {
    let (ca, cb) = cfgs(Geometry::STD16);
    let mut l = Link::new(ca, cb, false);
    let (mut a, mut b) = (Adapter::new(100), Adapter::new(100));
    if from_a {
        a = a.with_link_down(kind);
    } else {
        b = b.with_link_down(kind);
    }
    l.ada = Some(a);
    l.adb = Some(b);
    l.a.rdi_req = RDI_ACTIVE;
    l.b.rdi_req = RDI_ACTIVE;
    tune(&mut l);
    let mut chk = Checker::new(l.g, l.a.cfg.ms);
    let mut cs = [IfcChecker::new(Kind::Rdi), IfcChecker::new(Kind::Fdi), IfcChecker::new(Kind::Rdi), IfcChecker::new(Kind::Fdi)];
    let mut seen = [[false; 2]; 3];
    let mut after = 0u64;
    for _ in 0..ticks {
        l.step();
        chk.tick(&l.ta, &l.tb, l.a.st, l.b.st);
        let (a, b) = (l.ada.as_ref().unwrap(), l.adb.as_ref().unwrap());
        if l.t > 8 {
            cs[0].sample(a.rdi_sample(&l.a));
            cs[1].sample(a.fdi_sample());
            cs[2].sample(b.rdi_sample(&l.b));
            cs[3].sample(b.fdi_sample());
        }
        for (k, x) in [&l.a, &l.b].into_iter().enumerate() {
            seen[0][k] |= x.rdi_sts == RDI_LINKRESET;
            seen[1][k] |= x.rdi_sts == RDI_DISABLED;
            seen[2][k] |= x.rdi_sts == RDI_ACTIVE && x.st == S_ACTIVE && seen[0][k] | seen[1][k];
        }
        if seen[2] == [true, true] && a.done() && b.done() {
            after += 1;
            if after > 3_000 {
                break;
            }
        }
    }
    let (a, b) = (l.ada.as_ref().unwrap(), l.adb.as_ref().unwrap());
    let arcs_ok = cs.iter().all(|c| !c.rule_ids().contains(&"UC-RD1") && !c.rule_ids().contains(&"UC-FD1"));
    Out { ids: chk.rule_ids(), text: chk.v.iter().map(|v| v.to_string()).collect::<Vec<_>>().join("\n"), seen, payload: (a.cnt.payload_rx_ok, b.cnt.payload_rx_ok), trainerrors: chk.trainerrors, arcs_ok }
}

#[test]
fn link_reset_and_disabled_take_the_link_down_and_it_comes_back_with_a_second_batch() {
    for kind in [RDI_LINKRESET, RDI_DISABLED] {
        for from_a in [true, false] {
            let o = run(kind, from_a, |_| {}, 6_000_000);
            let row = if kind == RDI_LINKRESET { 0 } else { 1 };
            assert_eq!(o.seen[row], [true, true], "kind {kind} from_a {from_a}: both RDIs reached the state");
            assert_eq!(o.seen[1 - row], [false, false], "the other state was never entered");
            assert_eq!(o.seen[2], [true, true], "both Links are Active again");
            assert_eq!(o.payload, (200, 200), "two batches of 100 flits each way");
            assert_eq!(o.trainerrors, 2, "each die passes through TRAINERROR once on its way down (4.5.3.8), no other TRAINERROR");
            assert!(o.ids.is_empty(), "kind {kind} from_a {from_a}: {:?}\n{}", o.ids, o.text);
            assert!(o.arcs_ok, "RDI and FDI arcs of kind {kind} from_a {from_a}");
        }
    }
}

#[test]
fn an_rdi_linkreset_request_before_the_adapter_handshake_is_ld1_alone() {
    let o = run(RDI_LINKRESET, true, |l| l.b.flt_ld_early = true, 1_200_000);
    assert_eq!(o.ids.first().copied(), Some("UC-LD1"), "{:?}\n{}", o.ids, o.text);
    let ld1: Vec<_> = o.text.lines().filter(|t| t.starts_with("UC-LD1")).collect();
    assert_eq!(ld1.len(), 1, "{}", o.text);
}

#[test]
fn a_link_that_stays_in_active_after_the_rdi_handshake_is_ld2() {
    let o = run(RDI_DISABLED, true, |l| l.a.flt_ld_stay = true, 2_400_000);
    assert_eq!(o.ids, vec!["UC-LD2"], "{}", o.text);
}

/// UC-LD2 at its limit: the module is in RESET exactly 8 ms (`ld_ms`) after the second {LinkMgmt.RDI.Rsp.Disable}; a tick later is too late and the report carries that tick.
fn ld_bare(wait: u64, reset_at_end: bool) -> Checker {
    let g = Geometry::STD16;
    let mut c = Checker::new(g, MS);
    c.assume_state(0, S_ACTIVE);
    c.assume_state(1, S_ACTIVE);
    c.inject(0, "LinkMgmt.Adapter0.Rsp.Disable", 0, 0);
    c.inject(0, "LinkMgmt.RDI.Req.Disable", 0, 0);
    c.inject(1, "LinkMgmt.RDI.Req.Disable", 0, 0);
    c.inject(0, "LinkMgmt.RDI.Rsp.Disable", 0, 0);
    c.inject(1, "LinkMgmt.RDI.Rsp.Disable", 0, 0);
    let idle = Dir::reset(g);
    for _ in 0..wait {
        c.tick(&idle, &idle, S_ACTIVE, S_ACTIVE);
    }
    if reset_at_end {
        c.tick(&idle, &idle, S_RESET, S_RESET);
    }
    c
}

#[test]
fn the_link_is_down_within_8_ms_of_the_rdi_linkreset_handshake() {
    let c = ld_bare(8 * MS - 1, true);
    assert!(!c.rule_ids().contains(&"UC-LD2") && !c.rule_ids().contains(&"UC-LD1"), "in time: {:?}", c.v);
    let c = ld_bare(8 * MS, false);
    assert!(!c.rule_ids().contains(&"UC-LD2"), "exactly at the limit: {:?}", c.v);
    let c = ld_bare(8 * MS + 1, false);
    let v: Vec<_> = c.v.iter().filter(|v| v.rule.id() == "UC-LD2").collect();
    assert_eq!(v.len(), 2, "both modules: {:?}", c.v);
    // the handshake was complete at checker tick 0 (injected before any tick); the first tick that is more than 8 ms later is tick 8 ms + 1
    assert_eq!(v[0].t, (8 * MS + 1) * ucie::pins::TICK_PS, "{:?}", v[0]);
}

#[test]
fn the_adapter_handshake_must_be_of_the_same_state() {
    let g = Geometry::STD16;
    for (adapter, rdi, bad) in [("LinkMgmt.Adapter0.Rsp.Disable", "LinkMgmt.RDI.Req.Disable", false), ("LinkMgmt.Adapter0.Rsp.LinkReset", "LinkMgmt.RDI.Req.Disable", true), ("LinkMgmt.Adapter0.Rsp.Disable", "LinkMgmt.RDI.Req.LinkReset", true)] {
        let mut c = Checker::new(g, MS);
        c.assume_state(0, S_ACTIVE);
        c.inject(1, adapter, 0, 0);
        c.inject(0, rdi, 0, 0);
        assert_eq!(c.rule_ids().contains(&"UC-LD1"), bad, "{adapter} then {rdi}: {:?}", c.v);
    }
    // no Adapter handshake at all
    let mut c = Checker::new(g, MS);
    c.assume_state(0, S_ACTIVE);
    c.inject(0, "LinkMgmt.RDI.Req.LinkReset", 0, 0);
    assert!(c.rule_ids().contains(&"UC-LD1"));
}

/// The 8 ms of the TRAINERROR handshake (4.5.3.8) run from the start of the requester's word, which the checker sees 64 UI (640 ticks) later: an entry 8 ms after the word was decoded
/// is in time, one 640 ticks before that is in time too (the word start), one tick earlier is UC-LT8.
fn te_timeout_at(after_decode: u64) -> Vec<&'static str> {
    let g = Geometry::STD16;
    let mut c = Checker::new(g, MS);
    c.assume_state(0, S_ACTIVE);
    c.inject(0, "TRAINERROR Entry req", 0, 0);
    let idle = Dir::reset(g);
    for _ in 0..after_decode {
        c.tick(&idle, &idle, S_ACTIVE, S_ACTIVE);
    }
    c.tick(&idle, &idle, ucie::seq_table::S_TRAINERROR, S_ACTIVE);
    c.rule_ids()
}

#[test]
fn the_trainerror_timeout_is_8_ms_from_the_start_of_the_request_word() {
    assert!(!te_timeout_at(8 * MS - 640 - 1).contains(&"UC-LT8"), "the entry tick is after_decode + 1 = 8 ms - 640");
    assert!(te_timeout_at(8 * MS - 640 - 2).contains(&"UC-LT8"), "one tick before the 8 ms from the word start");
}

/// A response of the other state ({Rsp.Disable} for {Req.LinkReset}) answers nothing: it is UC-SB13 and the requester does not move on (so no RDI request follows and UC-LD1 stays quiet).
#[test]
fn a_response_of_the_other_state_is_sb13_alone_and_the_requester_waits() {
    for (kind, ) in [(RDI_LINKRESET,), (RDI_DISABLED,)] {
        let (ca, cb) = cfgs(Geometry::STD16);
        let mut l = Link::new(ca, cb, false);
        l.ada = Some(Adapter::new(100).with_link_down(kind));
        let mut b = Adapter::new(100);
        b.flt_ld_wrong = true;
        l.adb = Some(b);
        l.a.rdi_req = RDI_ACTIVE;
        l.b.rdi_req = RDI_ACTIVE;
        let mut chk = Checker::new(l.g, l.a.cfg.ms);
        for _ in 0..1_300_000u64 {
            l.step();
            chk.tick(&l.ta, &l.tb, l.a.st, l.b.st);
        }
        assert_eq!(chk.rule_ids(), vec!["UC-SB13"], "kind {kind}: {:?}", chk.v);
        assert_eq!(l.a.rdi_sts, RDI_ACTIVE, "the requester is still waiting for its response");
    }
}
