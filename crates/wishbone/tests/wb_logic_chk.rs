// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Directed tests of the Wishbone monitor (`wishbone::check`): each condition of each rule is isolated, so that a rule that fires too often, too rarely or
//! one sample late is told from the original; plus the statistics, the watchdog, the reset handling and the interconnect rules. The oracle is
//! `docs/ref/wishbone/rules.md` (restated in the comments).

#![allow(clippy::type_complexity)]

use wishbone::check::{Checker, IcSample, Rule};
use wishbone::types::*;

const X: WbXf = WbXf { cyc: false, stb: false, ctl: false, wdat: false, term: false, stall: false, rdat: false };

fn cfg() -> WbCfg {
    WbCfg::new(4)
}

fn m(cyc: bool, stb: bool) -> WbM {
    WbM { cyc, stb, sel: 0xf, ..Default::default() }
}

fn req(adr: u64, we: bool) -> WbM {
    WbM { cyc: true, stb: true, we, adr, sel: 0xf, ..Default::default() }
}

fn ack() -> WbS {
    WbS { ack: true, ..Default::default() }
}

fn none() -> WbS {
    WbS::default()
}

fn rst(c: &mut Checker, n: usize) {
    for _ in 0..n {
        c.sample(true, &m(false, false), &none(), &X);
    }
}

fn smp(c: &mut Checker, mm: &WbM, s: &WbS) {
    c.sample(false, mm, s, &X);
}

fn count(c: &Checker, r: Rule) -> usize {
    c.violations.iter().filter(|v| v.rule == r).count()
}

fn names(c: &Checker) -> Vec<String> {
    c.violations.iter().map(|v| v.to_string()).collect()
}

fn fresh(cfg: WbCfg) -> Checker {
    let mut c = Checker::new(cfg);
    rst(&mut c, 3);
    smp(&mut c, &m(false, false), &none());
    c
}

#[test]
fn catalogue_ids_and_citations_are_those_of_the_document() {
    let doc = include_str!("../../../docs/ref/wishbone/rules.md");
    let mut bad = Vec::new();
    for r in Rule::all() {
        let row = doc.lines().filter(|l| l.starts_with("| ")).map(|l| l.split('|').map(str::trim).collect::<Vec<_>>()).find(|c| c.len() > 5 && c[1] == r.id() && c[2] == format!("{r:?}"));
        match row {
            None => bad.push(format!("{r:?} {} is not a row", r.id())),
            Some(row) if row[4] != r.cite() => bad.push(format!("{r:?}: document {:?}, model {:?}", row[4], r.cite())),
            _ => {}
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");
}

#[test]
fn reset_samples_the_first_may_show_the_old_drive_the_later_ones_may_not() {
    // RST-1: CYC / STB asserted during reset, except in the first sample of the reset
    for (cyc, stb) in [(true, false), (false, true), (true, true)] {
        let mut c = Checker::new(cfg());
        c.sample(true, &m(cyc, stb), &none(), &X);
        assert_eq!(count(&c, Rule::ResetNotNegated), 0, "first reset sample");
        c.sample(true, &m(cyc, stb), &none(), &X);
        assert_eq!(count(&c, Rule::ResetNotNegated), 1, "second reset sample ({cyc} {stb})");
    }
    let mut c = Checker::new(cfg());
    c.sample(true, &m(false, false), &none(), &X);
    c.sample(true, &m(false, false), &none(), &X);
    assert!(c.violations.is_empty());
    // the first edge after the reset
    for (cyc, stb) in [(true, false), (false, true)] {
        let mut c = Checker::new(cfg());
        rst(&mut c, 2);
        c.sample(false, &m(cyc, stb), &none(), &X);
        assert_eq!(count(&c, Rule::ResetNotNegated), 1, "first edge after reset ({cyc} {stb})");
    }
    // a bus that was never reset is not in reset
    let mut c = Checker::new(cfg());
    c.sample(false, &req(0, false), &none(), &X);
    assert_eq!(count(&c, Rule::ResetNotNegated), 0);
    // the exemption of the first sample comes back with the next reset
    let mut c = Checker::new(cfg());
    rst(&mut c, 3);
    smp(&mut c, &m(false, false), &none());
    c.sample(true, &m(true, true), &none(), &X);
    assert_eq!(count(&c, Rule::ResetNotNegated), 0, "{:?}", names(&c));
}

#[test]
fn x_rules() {
    let fire = |cfgv: WbCfg, mm: &WbM, s: &WbS, x: WbXf, r: Rule| {
        let mut c = fresh(cfgv);
        c.sample(false, mm, s, &x);
        count(&c, r)
    };
    assert_eq!(fire(cfg(), &m(false, false), &none(), WbXf { cyc: true, ..X }, Rule::XCycStb), 1);
    assert_eq!(fire(cfg(), &m(false, false), &none(), WbXf { stb: true, ..X }, Rule::XCycStb), 1);
    assert_eq!(fire(cfg(), &req(0, false), &none(), WbXf { ctl: true, ..X }, Rule::XCtl), 1);
    assert_eq!(fire(cfg(), &req(0, true), &none(), WbXf { wdat: true, ..X }, Rule::XCtl), 1);
    assert_eq!(fire(cfg(), &req(0, false), &none(), WbXf { wdat: true, ..X }, Rule::XCtl), 0, "a read has no write data");
    assert_eq!(fire(cfg(), &m(true, false), &none(), WbXf { ctl: true, ..X }, Rule::XCtl), 0, "no request");
    assert_eq!(fire(cfg(), &m(false, true), &none(), WbXf { ctl: true, ..X }, Rule::XCtl), 0, "STB without CYC is no request");
    assert_eq!(fire(cfg(), &m(true, false), &none(), WbXf { term: true, ..X }, Rule::XTerm), 1);
    assert_eq!(fire(cfg(), &m(false, false), &none(), WbXf { term: true, ..X }, Rule::XTerm), 0, "no cycle");
    let mut p = cfg();
    p.pipelined = true;
    assert_eq!(fire(p.clone(), &req(0, false), &none(), WbXf { stall: true, ..X }, Rule::XStall), 1);
    assert_eq!(fire(p.clone(), &m(true, false), &none(), WbXf { stall: true, ..X }, Rule::XStall), 0, "no request");
    assert_eq!(fire(cfg(), &req(0, false), &none(), WbXf { stall: true, ..X }, Rule::XStall), 0, "no STALL in standard mode");
    // X-4: DAT_I at the end of a read only
    assert_eq!(fire(cfg(), &req(0, false), &ack(), WbXf { rdat: true, ..X }, Rule::XRdat), 1);
    assert_eq!(fire(cfg(), &req(0, true), &ack(), WbXf { rdat: true, ..X }, Rule::XRdat), 0, "a write");
    assert_eq!(fire(cfg(), &req(0, false), &WbS { err: true, ..none() }, WbXf { rdat: true, ..X }, Rule::XRdat), 0, "an error");
    assert_eq!(fire(cfg(), &req(0, false), &WbS { rty: true, ..none() }, WbXf { rdat: true, ..X }, Rule::XRdat), 0, "a retry");
    assert_eq!(fire(cfg(), &req(0, false), &none(), WbXf { rdat: true, ..X }, Rule::XRdat), 0, "not yet finished");
}

#[test]
fn simple_signal_rules() {
    let mut c = fresh(cfg());
    smp(&mut c, &WbM { lock: true, ..m(false, false) }, &none());
    assert_eq!(count(&c, Rule::LockWithoutCyc), 1);
    smp(&mut c, &WbM { lock: true, ..m(true, false) }, &none());
    assert_eq!(count(&c, Rule::LockWithoutCyc), 1);
    let mut c = fresh(cfg());
    smp(&mut c, &m(false, true), &none());
    assert_eq!(count(&c, Rule::StbWithoutCyc), 1);
    smp(&mut c, &m(true, true), &ack());
    assert_eq!(count(&c, Rule::StbWithoutCyc), 1);
    // TM-1: more than one termination
    for (a, e, r, want) in [(true, false, false, 0), (true, true, false, 1), (true, false, true, 1), (false, true, true, 1), (true, true, true, 1), (false, true, false, 0)] {
        let mut c = fresh(cfg());
        smp(&mut c, &m(true, false), &WbS { ack: a, err: e, rty: r, ..none() });
        assert_eq!(count(&c, Rule::MultipleTerm), want, "{a} {e} {r}");
    }
    // TM-3: ERR / RTY on an interface without them
    for (has_err, has_rty, s_err, s_rty, want) in [(false, true, true, false, 1), (true, false, false, true, 1), (true, true, true, false, 0), (true, true, false, true, 0), (false, false, true, false, 1), (false, false, false, true, 1), (false, true, false, true, 0), (true, false, true, false, 0)] {
        let mut k = cfg();
        k.err = has_err;
        k.rty = has_rty;
        let mut c = fresh(k);
        smp(&mut c, &m(true, false), &WbS { err: s_err, rty: s_rty, ..none() });
        assert_eq!(count(&c, Rule::UnsupportedTerm), want, "err {has_err} rty {has_rty}: {s_err} {s_rty}");
    }
    // CF-2: BTE without CTI
    for (cti, bte, rq, want) in [(false, 1, true, 1), (false, 0, true, 0), (true, 1, true, 0), (false, 1, false, 0)] {
        let mut k = cfg();
        k.cti = cti;
        let mut c = fresh(k);
        let mut mm = if rq { req(0, false) } else { m(true, false) };
        mm.bte = bte;
        smp(&mut c, &mm, &none());
        assert_eq!(count(&c, Rule::BteNeedsCti), want, "cti {cti} bte {bte} req {rq}");
    }
    // CF-1: the data width
    for (nb, want) in [(1usize, 0usize), (2, 0), (4, 0), (8, 0), (3, 1), (16, 1), (5, 1)] {
        let mut c = Checker::new(WbCfg { data_bytes: nb, ..cfg() });
        smp(&mut c, &m(false, false), &none());
        smp(&mut c, &m(false, false), &none());
        assert_eq!(count(&c, Rule::DataWidth), want, "{nb} bytes");
    }
    // the cycle tag holds for the whole cycle
    let mut c = fresh(cfg());
    smp(&mut c, &WbM { tgc: 1, ..m(true, false) }, &none());
    smp(&mut c, &WbM { tgc: 2, ..m(true, false) }, &none());
    assert_eq!(count(&c, Rule::CycleTagChange), 1);
    smp(&mut c, &WbM { tgc: 3, ..m(false, false) }, &none());
    smp(&mut c, &WbM { tgc: 4, ..m(true, false) }, &none());
    assert_eq!(count(&c, Rule::CycleTagChange), 1, "a new cycle may have a new tag");
}

fn held_then(k: &WbCfg, a: &WbM, b: &WbM) -> Checker {
    let mut c = fresh(k.clone());
    smp(&mut c, a, &none());
    smp(&mut c, b, &none());
    c
}

#[test]
fn a_request_not_yet_accepted_is_presented_unchanged() {
    let k = cfg();
    let a = WbM { tga: 1, tgd: 1, cti: CTI_INC, bte: 0, we: true, dat: 5, ..req(8, true) };
    let ch = |f: &dyn Fn(&mut WbM)| {
        let mut b = a.clone();
        f(&mut b);
        b
    };
    for (what, b) in [
        ("ADR", ch(&|b| b.adr = 9)),
        ("ADR", ch(&|b| b.tga = 2)),
        ("WE", ch(&|b| b.we = false)),
        ("SEL", ch(&|b| b.sel = 3)),
        ("DAT/TGD", ch(&|b| b.dat = 6)),
        ("DAT/TGD", ch(&|b| b.tgd = 2)),
        ("CTI/BTE", ch(&|b| b.cti = CTI_CONST)),
        ("CTI/BTE", ch(&|b| b.bte = 1)),
    ] {
        let c = held_then(&k, &a, &b);
        assert_eq!(count(&c, Rule::RequestChange), 1, "{what}: {:?}", names(&c));
        assert!(c.violations.iter().any(|v| v.msg.starts_with(what)), "{what}: {:?}", names(&c));
    }
    assert!(held_then(&k, &a, &a).violations.is_empty());
    // the data of a read is not part of the request
    let r = WbM { dat: 1, tgd: 1, ..req(8, false) };
    let r2 = WbM { dat: 2, tgd: 2, ..req(8, false) };
    assert!(held_then(&k, &r, &r2).violations.is_empty());
    // no CTI on the interface: CTI / BTE are not compared
    let mut k2 = cfg();
    k2.cti = false;
    let c = held_then(&k2, &req(8, false), &WbM { cti: 2, ..req(8, false) });
    assert!(c.violations.is_empty(), "{:?}", names(&c));
    // dropping CYC / STB
    let c = held_then(&k, &req(8, false), &m(false, false));
    assert_eq!((count(&c, Rule::CycDroppedEarly), count(&c, Rule::StbDroppedEarly)), (1, 0));
    let c = held_then(&k, &req(8, false), &m(true, false));
    assert_eq!((count(&c, Rule::CycDroppedEarly), count(&c, Rule::StbDroppedEarly)), (0, 1));
    // an accepted request may be followed by anything
    let mut c = fresh(k.clone());
    smp(&mut c, &req(8, false), &ack());
    smp(&mut c, &m(false, false), &none());
    assert!(c.violations.is_empty(), "{:?}", names(&c));
    // an error or retry ends the request too
    for s in [WbS { err: true, ..none() }, WbS { rty: true, ..none() }] {
        let mut c = fresh(k.clone());
        smp(&mut c, &req(8, false), &s);
        smp(&mut c, &m(false, false), &none());
        assert!(c.violations.is_empty(), "{:?}", names(&c));
    }
}

#[test]
fn termination_without_a_request() {
    // TM-2 (standard mode): ACK / ERR / RTY without CYC and STB
    for (cyc, stb, want) in [(false, false, 1usize), (true, false, 1), (false, true, 1), (true, true, 0)] {
        let mut c = fresh(cfg());
        smp(&mut c, &m(cyc, stb), &ack());
        assert_eq!(count(&c, Rule::TermWithoutStb), want, "{cyc} {stb}");
    }
    // an anticipated acknowledge inside a registered-feedback burst is allowed and counted
    let mut c = fresh(cfg());
    smp(&mut c, &WbM { cti: CTI_INC, ..req(0, false) }, &ack());
    assert_eq!(c.stats.burst_beats, 1);
    smp(&mut c, &WbM { cti: CTI_INC, ..m(true, false) }, &ack());
    assert_eq!((count(&c, Rule::TermWithoutStb), c.stats.anticipated), (0, 1), "{:?}", names(&c));
    // ... but not without CYC, nor without an open burst, nor on an interface without CTI
    let mut c = fresh(cfg());
    smp(&mut c, &WbM { cti: CTI_INC, ..req(0, false) }, &ack());
    smp(&mut c, &m(false, false), &ack());
    assert_eq!(count(&c, Rule::TermWithoutStb), 1);
    let mut c = fresh(cfg());
    smp(&mut c, &m(true, false), &ack());
    assert_eq!(count(&c, Rule::TermWithoutStb), 1);
    let mut k = cfg();
    k.cti = false;
    let mut c = fresh(k);
    smp(&mut c, &req(0, false), &ack());
    smp(&mut c, &m(true, false), &ack());
    assert_eq!(count(&c, Rule::TermWithoutStb), 1);
}

#[test]
fn statistics_are_exact() {
    let mut c = fresh(cfg());
    assert_eq!(c.stats.samples, 4);
    smp(&mut c, &req(1, true), &none());
    smp(&mut c, &req(1, true), &none());
    assert_eq!((c.stats.wait_cycles, c.stats.writes), (2, 0));
    smp(&mut c, &req(1, true), &ack());
    smp(&mut c, &req(2, false), &ack());
    smp(&mut c, &req(3, false), &WbS { err: true, ..none() });
    smp(&mut c, &req(4, false), &WbS { rty: true, ..none() });
    smp(&mut c, &m(false, false), &none());
    assert_eq!((c.stats.writes, c.stats.reads, c.stats.errors, c.stats.retries, c.stats.wait_cycles, c.stats.samples), (1, 1, 1, 1, 2, 11));
    assert!(c.violations.is_empty(), "{:?}", names(&c));
    // an error / retry is not a wait cycle
    let mut c = fresh(cfg());
    smp(&mut c, &req(3, false), &WbS { err: true, ..none() });
    assert_eq!(c.stats.wait_cycles, 0);
    // burst beats: CONST / INC beats and the EOB beat count once each; a classic beat none; an error ends the burst without counting it
    let mut c = fresh(cfg());
    smp(&mut c, &WbM { cti: CTI_INC, ..req(0, false) }, &ack());
    smp(&mut c, &WbM { cti: CTI_INC, ..req(1, false) }, &ack());
    smp(&mut c, &WbM { cti: CTI_EOB, ..req(2, false) }, &ack());
    smp(&mut c, &WbM { cti: CTI_CLASSIC, ..req(9, false) }, &ack());
    assert_eq!(c.stats.burst_beats, 3);
    assert!(c.violations.is_empty(), "{:?}", names(&c));
    let mut c = fresh(cfg());
    smp(&mut c, &WbM { cti: CTI_INC, ..req(0, false) }, &WbS { err: true, ..none() });
    assert_eq!(c.stats.burst_beats, 0);
    smp(&mut c, &WbM { cti: CTI_CONST, ..req(0, false) }, &ack());
    assert_eq!(c.stats.burst_beats, 1);
    // an interface without CTI counts no burst beat
    let mut k = cfg();
    k.cti = false;
    let mut c = fresh(k);
    smp(&mut c, &WbM { cti: CTI_INC, ..req(0, false) }, &ack());
    assert_eq!(c.stats.burst_beats, 0);
}

#[test]
fn burst_sequencing() {
    // CTI-1: 3..6 reserved, on a request only, on an interface with CTI only
    for cti in 0u8..8 {
        let mut c = fresh(cfg());
        smp(&mut c, &WbM { cti, ..req(0, false) }, &none());
        assert_eq!(count(&c, Rule::ReservedCti), usize::from((3..=6).contains(&cti)), "cti {cti}");
    }
    let mut c = fresh(cfg());
    smp(&mut c, &WbM { cti: 3, ..m(true, false) }, &none());
    assert_eq!(count(&c, Rule::ReservedCti), 0);
    let mut k = cfg();
    k.cti = false;
    let mut c = fresh(k);
    smp(&mut c, &WbM { cti: 3, ..req(0, false) }, &none());
    assert_eq!(count(&c, Rule::ReservedCti), 0);
    // an incrementing burst: next address (linear / wrapping), same WE and SEL, BTE unchanged, ends with EOB
    let inc = |adr: u64, bte: u8, cti: u8| WbM { cti, bte, ..req(adr, false) };
    let ok = |a: WbM, b: WbM| {
        let mut c = fresh(cfg());
        smp(&mut c, &a, &ack());
        smp(&mut c, &b, &ack());
        c
    };
    let c = ok(inc(3, 0, CTI_INC), inc(4, 0, CTI_INC));
    assert!(c.violations.is_empty(), "{:?}", names(&c));
    let c = ok(inc(3, 1, CTI_INC), inc(0, 1, CTI_INC));
    assert!(c.violations.is_empty(), "wrap 4: {:?}", names(&c));
    let c = ok(inc(7, 2, CTI_INC), inc(0, 2, CTI_EOB));
    assert!(c.violations.is_empty(), "wrap 8 and EOB: {:?}", names(&c));
    let c = ok(inc(3, 0, CTI_INC), inc(5, 0, CTI_INC));
    assert_eq!(count(&c, Rule::IncBurstBreak), 1);
    let c = ok(inc(3, 0, CTI_INC), WbM { we: true, ..inc(4, 0, CTI_INC) });
    assert_eq!(count(&c, Rule::IncBurstBreak), 1);
    let c = ok(inc(3, 0, CTI_INC), WbM { sel: 3, ..inc(4, 0, CTI_INC) });
    assert_eq!(count(&c, Rule::IncBurstBreak), 1);
    let c = ok(inc(3, 1, CTI_INC), inc(0, 2, CTI_INC));
    assert_eq!((count(&c, Rule::BteChange), count(&c, Rule::IncBurstBreak)), (1, 0), "{:?}", names(&c));
    let c = ok(inc(3, 1, CTI_INC), inc(0, 2, CTI_EOB));
    assert_eq!(count(&c, Rule::BteChange), 0, "BTE is free on the last beat");
    // continuing with the wrong type
    let c = ok(inc(3, 0, CTI_INC), inc(4, 0, CTI_CONST));
    assert_eq!(count(&c, Rule::BurstNotEnded), 1);
    let c = ok(inc(3, 0, CTI_INC), inc(4, 0, CTI_CLASSIC));
    assert_eq!(count(&c, Rule::BurstNotEnded), 1);
    // a constant address burst
    let cst = |adr: u64, cti: u8| WbM { cti, ..req(adr, false) };
    let c = ok(cst(3, CTI_CONST), cst(3, CTI_CONST));
    assert!(c.violations.is_empty(), "{:?}", names(&c));
    let c = ok(cst(3, CTI_CONST), cst(3, CTI_EOB));
    assert!(c.violations.is_empty(), "{:?}", names(&c));
    for b in [cst(4, CTI_CONST), WbM { we: true, ..cst(3, CTI_CONST) }, WbM { sel: 1, ..cst(3, CTI_CONST) }] {
        let c = ok(cst(3, CTI_CONST), b);
        assert_eq!(count(&c, Rule::ConstBurstBreak), 1, "{:?}", names(&c));
    }
    let c = ok(cst(3, CTI_CONST), cst(3, CTI_INC));
    assert_eq!(count(&c, Rule::BurstNotEnded), 1);
    // CYC negated inside a burst
    let mut c = fresh(cfg());
    smp(&mut c, &inc(3, 0, CTI_INC), &ack());
    smp(&mut c, &m(false, false), &none());
    assert_eq!(count(&c, Rule::BurstNotEnded), 1);
    smp(&mut c, &m(false, false), &none());
    assert_eq!(count(&c, Rule::BurstNotEnded), 1, "reported once");
    // an error ends the burst: nothing continues it
    let mut c = fresh(cfg());
    smp(&mut c, &inc(3, 0, CTI_INC), &WbS { err: true, ..none() });
    smp(&mut c, &inc(40, 0, CTI_CLASSIC), &ack());
    assert!(c.violations.is_empty(), "{:?}", names(&c));
    // the first cycle of a new request is judged against the last accepted beat, not while the request is held
    let mut c = fresh(cfg());
    smp(&mut c, &inc(3, 0, CTI_INC), &ack());
    smp(&mut c, &inc(4, 0, CTI_INC), &none());
    smp(&mut c, &inc(4, 0, CTI_INC), &none());
    smp(&mut c, &inc(4, 0, CTI_INC), &ack());
    assert!(c.violations.is_empty(), "{:?}", names(&c));
}

#[test]
fn pipelined_requests_and_responses() {
    let mut k = cfg();
    k.pipelined = true;
    let stall = WbS { stall: true, ..none() };
    // two requests accepted, answered later
    let mut c = fresh(k.clone());
    smp(&mut c, &req(1, true), &none());
    smp(&mut c, &req(2, false), &none());
    assert_eq!(c.stats.max_outstanding, 2);
    smp(&mut c, &m(true, false), &ack());
    smp(&mut c, &m(true, false), &ack());
    assert!(c.violations.is_empty(), "{:?}", names(&c));
    assert_eq!((c.stats.writes, c.stats.reads), (1, 1), "answers in the order of the requests");
    c.finish();
    assert!(c.violations.is_empty());
    // a request in the same cycle as its answer counts as outstanding for that answer
    let mut c = fresh(k.clone());
    smp(&mut c, &req(1, false), &ack());
    assert!(c.violations.is_empty(), "{:?}", names(&c));
    // an answer with nothing outstanding
    let mut c = fresh(k.clone());
    smp(&mut c, &m(true, false), &ack());
    assert_eq!(count(&c, Rule::AckWithoutRequest), 1);
    let mut c = fresh(k.clone());
    smp(&mut c, &req(1, false), &stall);
    smp(&mut c, &m(true, false), &ack());
    assert_eq!(count(&c, Rule::AckWithoutRequest), 1, "the stalled request was not accepted");
    // a stalled request is not outstanding, held until accepted
    let mut c = fresh(k.clone());
    smp(&mut c, &req(1, false), &stall);
    assert_eq!((c.stats.max_outstanding, c.stats.wait_cycles), (0, 1));
    c.finish();
    assert_eq!(count(&c, Rule::OutstandingAtEnd), 1);
    // CYC negated with requests unanswered
    let mut c = fresh(k.clone());
    smp(&mut c, &req(1, false), &none());
    smp(&mut c, &m(false, false), &none());
    assert_eq!(count(&c, Rule::CycDropOutstanding), 1);
    smp(&mut c, &m(false, false), &none());
    assert_eq!(count(&c, Rule::CycDropOutstanding), 1);
    c.finish();
    assert_eq!(count(&c, Rule::OutstandingAtEnd), 0, "the dropped request is forgotten");
    // not for a standard-mode interface, nor when nothing is outstanding
    let mut c = fresh(k.clone());
    smp(&mut c, &req(1, false), &none());
    smp(&mut c, &m(true, false), &ack());
    smp(&mut c, &m(false, false), &none());
    assert_eq!(count(&c, Rule::CycDropOutstanding), 0);
    // an error flushes the outstanding requests
    let mut c = fresh(k.clone());
    smp(&mut c, &req(1, false), &none());
    smp(&mut c, &req(2, false), &WbS { err: true, ..none() });
    c.finish();
    assert!(c.violations.is_empty(), "{:?}", names(&c));
    let mut c = fresh(k.clone());
    smp(&mut c, &req(1, false), &none());
    smp(&mut c, &m(true, false), &WbS { rty: true, ..none() });
    c.finish();
    assert!(c.violations.is_empty(), "{:?}", names(&c));
    assert_eq!(c.stats.retries, 1);
}

#[test]
fn watchdog_counts_stalled_cycles_with_work_outstanding() {
    for (pipelined, timeout) in [(false, 1u32), (false, 5), (true, 3)] {
        let mut k = cfg();
        k.timeout = timeout;
        k.pipelined = pipelined;
        let mut c = fresh(k);
        let mut first = None;
        for i in 0..40u32 {
            if pipelined {
                // one request accepted, then silence: busy through the outstanding queue
                if i == 0 {
                    smp(&mut c, &req(0, false), &none());
                } else {
                    smp(&mut c, &m(true, false), &none());
                }
            } else {
                smp(&mut c, &req(0, false), &none());
            }
            if first.is_none() && count(&c, Rule::Timeout) > 0 {
                first = Some(i);
            }
        }
        // the first held / outstanding sample is the first stalled cycle (pipelined: the accepted request is progress, the next sample is the first stall)
        let want = if pipelined { timeout + 1 } else { timeout };
        assert_eq!(first, Some(want), "pipelined {pipelined} timeout {timeout}");
        assert_eq!(count(&c, Rule::Timeout), 1);
    }
    // timeout 0: off
    let mut c = fresh(cfg());
    for _ in 0..50 {
        smp(&mut c, &req(0, false), &none());
    }
    assert_eq!(count(&c, Rule::Timeout), 0);
    // progress resets the count
    let mut k = cfg();
    k.timeout = 3;
    let mut c = fresh(k);
    for _ in 0..3 {
        smp(&mut c, &req(0, false), &none());
    }
    smp(&mut c, &req(0, false), &ack());
    for _ in 0..3 {
        smp(&mut c, &req(1, false), &none());
    }
    assert_eq!(count(&c, Rule::Timeout), 0);
    // a reset clears it
    let mut k = cfg();
    k.timeout = 3;
    let mut c = fresh(k);
    for _ in 0..3 {
        smp(&mut c, &req(0, false), &none());
    }
    rst(&mut c, 2);
    smp(&mut c, &m(false, false), &none());
    for _ in 0..3 {
        smp(&mut c, &req(1, false), &none());
    }
    assert_eq!(count(&c, Rule::Timeout), 0, "{:?}", names(&c));
}

#[test]
fn reset_clears_what_the_monitor_tracks() {
    let mut k = cfg();
    k.pipelined = true;
    let mut c = fresh(k);
    smp(&mut c, &WbM { cti: CTI_INC, ..req(1, false) }, &none());
    smp(&mut c, &WbM { cti: CTI_INC, ..req(2, false) }, &WbS { stall: true, ..none() });
    rst(&mut c, 2);
    smp(&mut c, &m(false, false), &none());
    c.finish();
    assert!(c.violations.is_empty(), "{:?}", names(&c));
    smp(&mut c, &m(true, false), &ack());
    assert_eq!(count(&c, Rule::AckWithoutRequest), 1, "the outstanding request was forgotten");
    // a burst open at the reset is forgotten
    let mut c = fresh(cfg());
    smp(&mut c, &WbM { cti: CTI_INC, ..req(1, false) }, &ack());
    rst(&mut c, 2);
    smp(&mut c, &m(false, false), &none());
    smp(&mut c, &WbM { cti: CTI_CLASSIC, ..req(90, false) }, &ack());
    assert!(c.violations.is_empty(), "{:?}", names(&c));
    // a held request is forgotten
    let mut c = fresh(cfg());
    smp(&mut c, &req(1, false), &none());
    rst(&mut c, 2);
    smp(&mut c, &m(false, false), &none());
    c.finish();
    smp(&mut c, &req(7, true), &ack());
    assert!(c.violations.is_empty(), "{:?}", names(&c));
}

#[test]
fn finish_reports_a_held_or_outstanding_request() {
    let mut c = fresh(cfg());
    smp(&mut c, &req(0, false), &none());
    c.finish();
    assert_eq!(count(&c, Rule::OutstandingAtEnd), 1);
    let mut c = fresh(cfg());
    smp(&mut c, &req(0, false), &ack());
    c.finish();
    assert!(c.violations.is_empty());
    let mut k = cfg();
    k.pipelined = true;
    let mut c = fresh(k);
    smp(&mut c, &req(0, false), &none());
    c.finish();
    assert_eq!(count(&c, Rule::OutstandingAtEnd), 1);
}

fn ic(masters: &[WbM], to_masters: &[WbS], slaves: &[WbM], grant: &[u32], shared: bool) -> IcSample<'static> {
    // leak: the samples of these tests are tiny and live for one call
    IcSample { masters: Box::leak(masters.to_vec().into_boxed_slice()), to_masters: Box::leak(to_masters.to_vec().into_boxed_slice()), slaves: Box::leak(slaves.to_vec().into_boxed_slice()), grant: Box::leak(grant.to_vec().into_boxed_slice()), shared }
}

#[test]
fn interconnect_rules() {
    let rq = |adr: u64| req(adr, false);
    // ARB-4: one master per slave; on a shared bus one master on the whole bus
    let mut c = Checker::new(cfg());
    c.sample_ic(&ic(&[rq(1), rq(1)], &[none(), none()], &[rq(1), m(false, false)], &[0b01, 0b10], false));
    assert!(c.violations.is_empty(), "{:?}", names(&c));
    c.sample_ic(&ic(&[rq(1), rq(1)], &[none(), none()], &[rq(1), m(false, false)], &[0b11, 0b10], false));
    assert_eq!(count(&c, Rule::GrantNotExclusive), 1);
    let mut c = Checker::new(cfg());
    c.sample_ic(&ic(&[rq(1), rq(1)], &[none(), none()], &[rq(1), rq(1)], &[0b01, 0b10], true));
    assert_eq!(count(&c, Rule::GrantNotExclusive), 1, "{:?}", names(&c));
    let mut c = Checker::new(cfg());
    c.sample_ic(&ic(&[rq(1), rq(1)], &[none(), none()], &[rq(1), rq(1)], &[0b01, 0b01], true));
    assert!(c.violations.is_empty(), "{:?}", names(&c));
    // ARB-3: a request reaches a slave only from its granted master, unchanged
    let mut c = Checker::new(cfg());
    c.sample_ic(&ic(&[m(false, false)], &[none()], &[rq(1)], &[0], false));
    assert_eq!(count(&c, Rule::RouteMismatch), 1, "CYC without a granted master");
    let base = WbM { dat: 5, sel: 3, ..req(4, true) };
    let ch = |f: &dyn Fn(&mut WbM)| {
        let mut b = base.clone();
        f(&mut b);
        b
    };
    for (what, bad) in [("adr", ch(&|b| b.adr = 5)), ("we", ch(&|b| b.we = false)), ("sel", ch(&|b| b.sel = 1)), ("dat", ch(&|b| b.dat = 6)), ("stb", ch(&|b| b.stb = false)), ("cyc", ch(&|b| b.cyc = false))] {
        let mut c = Checker::new(cfg());
        let sl = if what == "stb" || what == "cyc" { WbM { cyc: true, stb: true, ..base.clone() } } else { bad.clone() };
        let ms = if what == "stb" || what == "cyc" { bad.clone() } else { base.clone() };
        c.sample_ic(&ic(&[ms], &[none()], &[sl], &[1], false));
        assert_eq!(count(&c, Rule::RouteMismatch), 1, "{what}: {:?}", names(&c));
    }
    let mut c = Checker::new(cfg());
    c.sample_ic(&ic(std::slice::from_ref(&base), &[none()], std::slice::from_ref(&base), &[1], false));
    assert!(c.violations.is_empty());
    // the write data of a read is not compared; a slave that sees CYC without STB is not compared
    let rd = WbM { dat: 1, ..req(4, false) };
    let mut c = Checker::new(cfg());
    c.sample_ic(&ic(std::slice::from_ref(&rd), &[none()], &[WbM { dat: 2, ..rd.clone() }], &[1], false));
    assert!(c.violations.is_empty(), "{:?}", names(&c));
    let mut c = Checker::new(cfg());
    c.sample_ic(&ic(std::slice::from_ref(&rd), &[none()], &[WbM { adr: 9, stb: false, ..rd.clone() }], &[1], false));
    assert!(c.violations.is_empty(), "{:?}", names(&c));
    // ARB-1: a started locked cycle keeps its grant
    let lk = WbM { lock: true, ..req(4, false) };
    let mut c = Checker::new(cfg());
    c.sample_ic(&ic(&[lk.clone(), rq(4)], &[none(), none()], std::slice::from_ref(&lk), &[0b01], false));
    c.sample_ic(&ic(&[lk.clone(), rq(4)], &[none(), none()], &[rq(4)], &[0b10], false));
    assert_eq!(count(&c, Rule::LockInterrupted), 1, "{:?}", names(&c));
    // the lock ended (LOCK negated): the grant may move
    let mut c = Checker::new(cfg());
    c.sample_ic(&ic(&[lk.clone(), rq(4)], &[none(), none()], std::slice::from_ref(&lk), &[0b01], false));
    c.sample_ic(&ic(&[rq(4), rq(4)], &[none(), none()], &[rq(4)], &[0b10], false));
    assert_eq!(count(&c, Rule::LockInterrupted), 0, "{:?}", names(&c));
    // a lock without STB has not started
    let lk0 = WbM { lock: true, ..m(true, false) };
    let mut c = Checker::new(cfg());
    c.sample_ic(&ic(&[lk0.clone(), rq(4)], &[none(), none()], &[m(false, false)], &[0b01], false));
    c.sample_ic(&ic(&[lk0.clone(), rq(4)], &[none(), none()], &[rq(4)], &[0b10], false));
    assert_eq!(count(&c, Rule::LockInterrupted), 0, "{:?}", names(&c));
    // ARB-2: a termination reaches only a granted master (with CYC)
    let mut c = Checker::new(cfg());
    c.sample_ic(&ic(&[rq(1), rq(1)], &[none(), ack()], &[rq(1)], &[0b01], false));
    assert_eq!(count(&c, Rule::TermToNonOwner), 1);
    let mut c = Checker::new(cfg());
    c.sample_ic(&ic(&[rq(1), rq(1)], &[ack(), none()], &[rq(1)], &[0b01], false));
    assert_eq!(count(&c, Rule::TermToNonOwner), 0);
    let mut c = Checker::new(cfg());
    c.sample_ic(&ic(&[rq(1), m(false, false)], &[none(), ack()], &[rq(1)], &[0b01], false));
    assert_eq!(count(&c, Rule::TermToNonOwner), 0, "a master without CYC");
    for t in [WbS { err: true, ..none() }, WbS { rty: true, ..none() }] {
        let mut c = Checker::new(cfg());
        c.sample_ic(&ic(&[rq(1), rq(1)], &[none(), t], &[rq(1)], &[0b01], false));
        assert_eq!(count(&c, Rule::TermToNonOwner), 1);
    }
    // a master granted by any slave is an owner
    let mut c = Checker::new(cfg());
    c.sample_ic(&ic(&[rq(1), rq(1)], &[none(), ack()], &[rq(1), rq(1)], &[0b01, 0b10], false));
    assert_eq!(count(&c, Rule::TermToNonOwner), 0);
    // master 0 is a master too
    let mut c = Checker::new(cfg());
    c.sample_ic(&ic(&[rq(1), rq(1)], &[ack(), none()], &[rq(1)], &[0b10], false));
    assert_eq!(count(&c, Rule::TermToNonOwner), 1);
    // the interconnect samples are numbered from 1
    let mut c = Checker::new(cfg());
    c.sample_ic(&ic(&[rq(1), rq(1)], &[none(), none()], &[rq(1)], &[0b11], false));
    c.sample_ic(&ic(&[rq(1), rq(1)], &[none(), none()], &[rq(1)], &[0b11], false));
    assert_eq!(c.violations.iter().map(|v| v.cycle).collect::<Vec<_>>(), vec![1, 2]);
}

#[test]
fn a_monitor_that_was_never_reset_starts_idle_and_numbers_its_samples_from_one() {
    let mut c = Checker::new(cfg());
    c.finish();
    assert!(c.violations.is_empty(), "nothing held");
    let mut c = Checker::new(cfg());
    c.sample(false, &WbM { lock: true, ..m(false, false) }, &none(), &X);
    smp(&mut c, &m(false, false), &none());
    c.sample(false, &WbM { lock: true, ..m(false, false) }, &none(), &X);
    assert_eq!(c.violations.iter().map(|v| v.cycle).collect::<Vec<_>>(), vec![1, 3]);
    // no stall is counted yet: SYS-1 comes at the (timeout + 1)-th stalled sample
    for timeout in [1u32, 4] {
        let mut k = cfg();
        k.timeout = timeout;
        let mut c = Checker::new(k);
        let mut first = None;
        for i in 0..20u32 {
            smp(&mut c, &req(0, false), &none());
            if first.is_none() && count(&c, Rule::Timeout) > 0 {
                first = Some(i);
            }
        }
        assert_eq!(first, Some(timeout), "timeout {timeout}");
    }
    // the data width message states the width in bits
    let mut c = Checker::new(WbCfg { data_bytes: 3, ..cfg() });
    smp(&mut c, &m(false, false), &none());
    assert!(c.violations[0].msg.starts_with("data width is 24 bits"), "{}", c.violations[0].msg);
}

#[test]
fn reset_clears_each_piece_of_state_immediately() {
    // the previous sample: the cycle tag of the cycle before the reset is not compared with the first cycle after it
    let mut c = fresh(cfg());
    smp(&mut c, &WbM { tgc: 1, ..m(true, false) }, &none());
    rst(&mut c, 2);
    smp(&mut c, &WbM { tgc: 2, ..m(true, false) }, &none());
    assert_eq!(count(&c, Rule::CycleTagChange), 0, "{:?}", names(&c));
    // a held request is forgotten at once
    let mut c = fresh(cfg());
    smp(&mut c, &req(0, false), &none());
    rst(&mut c, 2);
    c.finish();
    assert_eq!(count(&c, Rule::OutstandingAtEnd), 0);
    // the stall count restarts
    for timeout in [1u32, 3] {
        let mut k = cfg();
        k.timeout = timeout;
        let mut c = fresh(k);
        for _ in 0..timeout {
            smp(&mut c, &req(0, false), &none());
        }
        rst(&mut c, 2);
        smp(&mut c, &req(0, false), &none());
        assert_eq!(count(&c, Rule::Timeout), 0, "timeout {timeout}: {:?}", names(&c));
    }
    // every reset period has its first sample exempt and its first edge afterwards checked
    let mut c = fresh(cfg());
    rst(&mut c, 2);
    c.sample(false, &m(true, false), &none(), &X);
    assert_eq!(count(&c, Rule::ResetNotNegated), 1, "{:?}", names(&c));
}

#[test]
fn a_burst_ends_with_the_cycle_the_error_the_retry_or_the_reset() {
    let inc = |adr: u64| WbM { cti: CTI_INC, ..req(adr, false) };
    let classic = WbM { cti: CTI_CLASSIC, ..req(90, false) };
    // CYC negated inside the burst: reported, and the burst is over
    let mut c = fresh(cfg());
    smp(&mut c, &inc(3), &ack());
    smp(&mut c, &m(false, false), &none());
    smp(&mut c, &classic, &ack());
    assert_eq!(count(&c, Rule::BurstNotEnded), 1, "{:?}", names(&c));
    // an error / retry while the burst is open and no request is presented (standard mode, anticipated termination)
    for t in [WbS { err: true, ..none() }, WbS { rty: true, ..none() }] {
        let mut c = fresh(cfg());
        smp(&mut c, &inc(3), &ack());
        smp(&mut c, &m(true, false), &t);
        assert_eq!(c.stats.anticipated, 1);
        smp(&mut c, &classic, &ack());
        assert!(c.violations.is_empty(), "{:?}", names(&c));
    }
    // an acknowledge without a request does not end it
    let mut c = fresh(cfg());
    smp(&mut c, &inc(3), &ack());
    smp(&mut c, &m(true, false), &ack());
    smp(&mut c, &classic, &ack());
    assert_eq!(count(&c, Rule::BurstNotEnded), 1);
}

#[test]
fn a_pipelined_interface_that_is_idle_is_not_busy() {
    let mut k = cfg();
    k.pipelined = true;
    k.timeout = 3;
    let mut c = fresh(k);
    for _ in 0..12 {
        smp(&mut c, &m(false, false), &none());
    }
    assert_eq!(count(&c, Rule::Timeout), 0);
}
