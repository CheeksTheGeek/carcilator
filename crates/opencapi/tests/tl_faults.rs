// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
#![allow(clippy::needless_range_loop, clippy::collapsible_if, clippy::field_reassign_with_default)]
//! TL fault isolation over the DL: every fault knob of the host / AFU models is caught by exactly its own `OC-TL-*` rule (and no DL rule), the same scenarios are clean
//! without the fault, and every rule has a scenario (exhaustive match).

use opencapi::tlmodel::*;
use opencapi::tlrules::TlRule;
use opencapi::tlspec::*;

struct Sc {
    rev: Rev,
    fault: TlFault,
    host_side: bool,
    reqs: Vec<Req>,
    rate: u8,
    grant_vc: u8,
    grant_dcp: u8,
    batch: usize,
    slots: u64,
}

fn reads(n: usize) -> Vec<Req> {
    (0..n).map(|i| Req::Read { pa: 0x1000 + 64 * i as u64, bytes: 64 }).collect()
}

fn writes(n: usize, bytes: usize) -> Vec<Req> {
    (0..n).map(|i| Req::Write { pa: 0x8000 + 256 * i as u64, data: vec![i as u8 + 1; bytes] }).collect()
}

fn sc(rev: Rev, fault: TlFault) -> Sc {
    Sc { rev, fault, host_side: true, reqs: reads(8), rate: 0, grant_vc: 12, grant_dcp: 40, batch: 1, slots: 1500 }
}

fn scenario(r: TlRule) -> Sc {
    match r {
        TlRule::Opcode => sc(Rev::Tl31, TlFault::Opcode),
        TlRule::Slots => sc(Rev::Tl40, TlFault::Slots),
        TlRule::Template => sc(Rev::Tl30, TlFault::Template),
        TlRule::Reserved => sc(Rev::Tl40, TlFault::Reserved),
        TlRule::CreditSlot => sc(Rev::Tl31, TlFault::CreditSlot),
        TlRule::VcCredit => {
            let mut s = sc(Rev::Tl30, TlFault::VcCredit);
            s.grant_vc = 1;
            s.reqs = reads(12);
            s
        }
        TlRule::DcpCredit => {
            let mut s = sc(Rev::Tl40, TlFault::DcpCredit);
            s.grant_dcp = 4;
            s.reqs = writes(8, 256);
            s
        }
        TlRule::CreditMax => {
            let mut s = sc(Rev::Tl31, TlFault::CreditMax);
            s.slots = 3000;
            s
        }
        TlRule::CreditPool => sc(Rev::Tl30, TlFault::CreditPool),
        TlRule::DataRun => {
            let mut s = sc(Rev::Tl40, TlFault::DataRun);
            s.reqs = writes(6, 128);
            s
        }
        TlRule::TagMatch => sc(Rev::Tl31, TlFault::TagMatch),
        TlRule::TagReuse => {
            let mut s = sc(Rev::Tl40, TlFault::TagReuse);
            s.reqs = reads(12);
            s
        }
        TlRule::Dlength => {
            let mut s = sc(Rev::Tl30, TlFault::Dlength);
            s.reqs = (0..6).map(|i| Req::Read { pa: 0x2000 + 128 * i, bytes: 128 }).collect();
            s
        }
        TlRule::Rate => {
            let mut s = sc(Rev::Tl40, TlFault::Rate);
            s.rate = 2;
            s.reqs = reads(10);
            s
        }
    }
}

fn run(s: &Sc, fault: TlFault) -> TlLink {
    let mut h = HostCfg::new(s.rev);
    h.rate = s.rate;
    h.batch = s.batch;
    let mut a = AfuCfg::new(s.rev);
    a.grant_vc = s.grant_vc;
    a.grant_dcp = s.grant_dcp;
    let mut l = TlLink::with(h, a);
    l.link.train(5_000_000);
    let t0 = l.link.now();
    if s.host_side {
        l.host.fault = fault;
        l.host.after = t0;
    } else {
        l.afu.fault = fault;
        l.afu.after = t0;
    }
    for q in &s.reqs {
        l.host.submit(q.clone());
    }
    l.run(s.slots);
    l
}

#[test]
fn every_tl_rule_has_a_scenario_and_its_fault_is_caught_by_exactly_that_rule() {
    for r in TlRule::ALL.iter().copied() {
        let mut s = scenario(r);
        // the AFU side faults
        s.host_side = !matches!(r, TlRule::TagMatch | TlRule::Dlength);
        let l = run(&s, s.fault);
        let got = l.chk.rules();
        let dump = l.chk.violations().iter().take(4).map(|v| v.to_string()).collect::<Vec<_>>().join("; ");
        assert_eq!(got, vec![r], "{r:?} ({}): {dump}", r.id());
        assert!(l.dl_clean(), "{r:?}: the TL fault disturbed the DL: {:?}", l.link.chk.violations().first().map(|v| v.to_string()));
    }
}

#[test]
fn the_tl_scenarios_are_clean_without_the_fault() {
    for r in TlRule::ALL.iter().copied() {
        let mut s = scenario(r);
        s.host_side = !matches!(r, TlRule::TagMatch | TlRule::Dlength);
        let l = run(&s, TlFault::None);
        let dump = l.chk.violations().iter().take(4).map(|v| v.to_string()).collect::<Vec<_>>().join("; ");
        assert!(l.chk.violations().is_empty(), "{r:?} without its fault: {dump}");
        assert!(l.dl_clean());
        assert_eq!(l.host.mismatches, 0);
    }
}

#[test]
fn every_tl_fault_is_distinct() {
    let mut f: Vec<String> = TlRule::ALL.iter().map(|r| format!("{:?}", scenario(*r).fault)).collect();
    let n = f.len();
    f.sort();
    f.dedup();
    assert_eq!(f.len(), n);
}
