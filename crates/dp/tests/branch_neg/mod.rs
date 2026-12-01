// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The MST branch device scenario: a DPTX sends two video streams (VC payloads 1 and 2) to a branch whose downstream ports 1 and 2 were assigned them by ALLOCATE_PAYLOAD; the
//! downstream links' receivers and the sinks behind them judge what the branch sends; a sideband message addressed to a device behind the branch is forwarded.

#![allow(dead_code)]

use dp::Rule;
use dp::branch::{Action, Branch, BranchFault, PortSink, check_forward};
use dp::mst::{MstChk, MstEnc, SbHeader};
use dp::mstvid::{self, StreamRx};
use std::collections::BTreeSet;

pub struct Outcome(pub BTreeSet<Rule>, pub [u64; 2], pub [u64; 2], pub u64);

/// Run `mtps` upstream MTPs through a branch with `fault`; `.0` the rules reported by the upstream and downstream receivers and the port sinks, `.1` symbols forwarded
/// correctly per port, `.2` bit-exact video frames per port, `.3` downstream ACTs seen.
pub fn run_n(fault: BranchFault, mtps: u64) -> Outcome {
    let mut b = Branch::new();
    b.fault = fault;
    let mut rules: BTreeSet<Rule> = BTreeSet::new();
    // the branch learns its ports from two ALLOCATE_PAYLOAD messages addressed to it (LCT 1, Link_Count_Remaining 0 on arrival)
    let h = SbHeader { lct: 1, lcr: 0, rad: vec![], broadcast: false, path: false, smt: true, emt: true, msn: false };
    for (port, vc, pbn) in [(1u8, 1u8, 400u16), (2, 2, 200)] {
        let r = b.down_req(&h, &[0x11, port << 4, vc, (pbn >> 8) as u8, pbn as u8]);
        assert!(matches!(r, Action::Reply(_)), "{r:?}");
    }
    // the DPTX: stream 1 in 20 slots, stream 2 in 10
    let mut up = MstEnc::new();
    up.stage(&[(1, 1, 20), (2, 21, 10)]);
    for a in up.programmed.clone() {
        b.table_write(a.0, a.1, a.2);
    }
    up.request_act();
    let mut cnt = [0u64; 3];
    let mut down_chk = [MstChk::new(), MstChk::new()];
    let mut sink = [PortSink::new(1), PortSink::new(2)];
    let mut rx = [StreamRx::new(1), StreamRx::new(2)];
    let mut staged = [false; 2];
    for _ in 0..mtps {
        let m = up.next_mtp(&mut |id, _| {
            let i = usize::from(id);
            let s = mstvid::symbol(id, cnt[i]);
            cnt[i] += 1;
            s
        });
        let outs = b.mtp(&m);
        for p in 0..2 {
            // the downstream receiver is programmed with the table the branch wrote to it
            if !staged[p] && b.rx.acts > 0 {
                let t = b.down_table(p);
                if !t.is_empty() {
                    for a in &t {
                        down_chk[p].table_write(a.0, a.1, a.2);
                    }
                    staged[p] = true;
                }
            }
            down_chk[p].mtp(&outs[p]);
            if staged[p] && down_chk[p].acts > 0 {
                for s in b.payload(p, &outs[p]) {
                    sink[p].push(s);
                    rx[p].push(s);
                }
            }
        }
    }
    rules.extend(b.rx.viol.iter().map(|v| v.0));
    for p in 0..2 {
        rules.extend(down_chk[p].viol.iter().map(|v| v.0));
        rules.extend(sink[p].viol.iter().map(|v| v.0));
    }
    Outcome(rules, [sink[0].ok, sink[1].ok], [rx[0].bit_exact, rx[1].bit_exact], down_chk[0].acts + down_chk[1].acts)
}

/// A message to a device behind the branch (LCT 3 as in Figure 2-140): the header check on the forwarded copy.
pub fn run_rad(fault: BranchFault) -> BTreeSet<Rule> {
    let mut b = Branch::new();
    b.fault = fault;
    let h = SbHeader { lct: 3, lcr: 2, rad: vec![2, 2], broadcast: false, path: false, smt: true, emt: true, msn: false };
    match b.down_req(&h, &[0x01]) {
        Action::Forward { port, header } => {
            assert_eq!(port, 2);
            check_forward(&h, &header, 0).into_iter().map(|x| x.0).collect()
        }
        other => panic!("{other:?}"),
    }
}

pub fn run(fault: BranchFault) -> (BTreeSet<Rule>, Option<Outcome>) {
    match fault {
        BranchFault::RadNotShifted | BranchFault::LcrNotDecremented | BranchFault::InputPortMissing => (run_rad(fault), None),
        _ => {
            let o = run_n(fault, 900);
            (o.0.clone(), Some(o))
        }
    }
}
