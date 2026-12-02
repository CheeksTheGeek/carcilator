// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
#![allow(non_snake_case, clippy::collapsible_if, clippy::single_element_loop, clippy::identity_op, clippy::needless_range_loop, clippy::field_reassign_with_default, clippy::type_complexity, clippy::manual_range_contains)]
//! Gen 4 asymmetric Link transitions between two reference Ports (USB4 4.2.2.5, 4.2.2.6, CTS TD 4.105, 4.106): Symmetric to 3 receivers / 3 transmitters and back.
mod common;
use common::Pair;
use usb4_ll::line::*;
use usb4_ll::t::*;

pub fn pair(retimers: u8) -> Pair {
    let (mut a, mut b) = Pair::default_cfgs(20);
    for c in [&mut a, &mut b] {
        c.gen4 = true;
        c.cable_gen4 = true;
        c.cable_asym = true;
        c.asym3tx = true;
        c.asym3rx = true;
        c.retimers = retimers;
    }
    let mut p = Pair::new(a, b);
    p.chk.cfg.cable_asym = true;
    p.chk.cfg.retimers = retimers;
    p
}

pub fn link_up(p: &mut Pair) {
    assert!(p.run_until(|p| p.a.lane[0].st == AdapterState::Cl0 && p.b.lane[0].st == AdapterState::Cl0 && p.a.lane[1].st == AdapterState::Cl0 && p.b.lane[1].st == AdapterState::Cl0, 8 * MS), "{}", p.dump());
    p.run_until(|_| false, 100 * US);
}

/// `init` is the Port whose Connection Manager starts the flow; `to` the Target Asymmetric Link of the initiator (2: it ends with 3 receivers, 0: Symmetric).
pub fn transition(p: &mut Pair, a_initiates: bool, to: u8) {
    let partner_target = match to {
        2 => 1,
        _ => 0,
    };
    let (i, r) = if a_initiates { (&mut p.a, &mut p.b) } else { (&mut p.b, &mut p.a) };
    i.cfg.ll.target_asym = to;
    r.cfg.ll.target_asym = partner_target;
    i.cfg.ll.start_asym_flow = true;
    let (da, db) = (p.a.asym_done, p.b.asym_done);
    assert!(p.run_until(|p| p.a.asym_done > da && p.b.asym_done > db, 12 * MS), "no transition to {to}\n{}", p.dump());
    p.run_until(|_| false, 20 * US);
}

#[test]
fn symmetric_to_3_receivers_to_symmetric_and_the_other_way() {
    let mut p = pair(0);
    link_up(&mut p);
    // A switches Tx1 to Rx2: A has 3 receivers, B 3 transmitters
    transition(&mut p, true, 2);
    assert_eq!((p.a.asym, p.a.ntx_v(), p.a.nrx_v()), (2, 1, 3));
    assert_eq!((p.b.asym, p.b.ntx_v(), p.b.nrx_v()), (1, 3, 1));
    let rx0 = p.a.tl_rx.len();
    p.run_until(|_| false, 3 * US);
    assert!(p.a.tl_rx.len() > rx0, "data flows over the three receivers");
    let rx0 = p.b.tl_rx.len();
    p.run_until(|_| false, 3 * US);
    assert!(p.b.tl_rx.len() > rx0, "data flows on the single receiver");
    assert!(p.a.err_log.is_empty() && p.b.err_log.is_empty(), "{:?} {:?}", p.a.err_log, p.b.err_log);
    // back to Symmetric: B has 3 transmitters, so B switches Tx2 to Rx1
    transition(&mut p, false, 0);
    assert_eq!((p.a.asym, p.a.ntx_v(), p.a.nrx_v()), (0, 2, 2));
    assert_eq!((p.b.asym, p.b.ntx_v(), p.b.nrx_v()), (0, 2, 2));
    p.run_until(|_| false, 3 * US);
    assert!(p.a.err_log.is_empty() && p.b.err_log.is_empty(), "{:?} {:?}", p.a.err_log, p.b.err_log);
    // the other way round: B switches Tx1 to Rx2
    transition(&mut p, false, 2);
    assert_eq!((p.b.asym, p.b.ntx_v(), p.b.nrx_v()), (2, 1, 3));
    assert_eq!((p.a.asym, p.a.ntx_v(), p.a.nrx_v()), (1, 3, 1));
    transition(&mut p, true, 0);
    assert_eq!((p.a.asym, p.b.asym), (0, 0));
    p.chk.finish(p.t);
    eprintln!("VIOL {}", p.violations());
}
