// SPDX-License-Identifier: GPL-3.0-or-later
//! Gen8 scenario tests (docs/design/pcie-gen8.md). No C oracle exists for Gen8, so they validate by construction and
//! differentially: the same closed-loop traffic at Gen6, Gen7 and Gen8 must give identical transaction-level results (the TLPs
//! delivered at each node and the scoreboard), because only the PHY rate differs.

use pcievhost::bus::{Control, Params, PinsIn, PinsOut};
use pcievhost::exec::Runner;
use pcievhost::ltssm_rate::PcieGen;
use pcievhost_scenarios::uc_genrate::{opts_for, Opts, Rec, Recorder};
use std::cell::RefCell;
use std::rc::Rc;

/// The back-to-back wiring of `src/bin/b2b.rs` (same edge order), in-process. Returns the finish edge.
fn run(o: Opts) -> u64 {
    let mk = |node: u32| {
        let make = pcievhost_scenarios::closed_loop(o.clone(), node);
        let params = Params { node, link_width: 16, endpoint: node, disable_scrambling: 0, disable_8b10b: 0 };
        Runner::new(params, make)
    };
    let mut n = [mk(0), mk(1)];
    let mut last = [PinsOut::default(), PinsOut::default()];
    last[0].elec_idle_out = 0xffff;
    last[1].elec_idle_out = 0xffff;
    for e in 1..=200_000u64 {
        let not_reset = e > 3;
        let out0 = n[0].clock(PinsIn { link_in: last[1].link_out, elec_idle_in: last[1].elec_idle_out & 1, rx_detect: 0, not_reset });
        let out1 = n[1].clock(PinsIn { link_in: last[0].link_out, elec_idle_in: out0.elec_idle_out & 1, rx_detect: 0, not_reset });
        last = [out0, out1];
        if last.iter().any(|o| o.control != Control::Run) {
            return e;
        }
    }
    panic!("no finish");
}

fn with_rec(name: &str) -> (Opts, Rec) {
    let rec: Rec = Rc::new(RefCell::new(Recorder::default()));
    let mut o = opts_for(name).unwrap();
    o.rec = Some(rec.clone());
    (o, rec)
}

fn go(name: &str) -> Recorder {
    let (o, rec) = with_rec(name);
    run(o);
    #[allow(clippy::let_and_return)] // ends the RefCell borrow before `rec` is dropped
    let r = rec.borrow().clone();
    r
}

#[test]
fn every_gen8_scenario_passes_its_scoreboard() {
    for name in ["usercodeGen7Rate", "usercodeGen8", "usercodeGen8Pam4", "usercodeGen8Degrade", "usercodeGen8DynRate", "usercodeGen8Mixed"] {
        let r = go(name);
        let (errors, checked, _unexpected, cpls) = r.scoreboard.unwrap_or_else(|| panic!("{name}: host never summarised"));
        assert_eq!(errors, 0, "{name}");
        assert!(checked >= 1 && cpls >= 1, "{name}: nothing verified");
    }
}

#[test]
fn settled_rates() {
    let rate = |g: PcieGen| pcievhost::ltssm_rate::gen_to_ts_rate(g);
    // Gen8 pair: both ends at 0x37; Mixed (Gen8 host, Gen7-max endpoint): both settle at Gen7, never above, never below.
    let r = go("usercodeGen8");
    assert_eq!((r.settled[0].last(), r.settled[1].last()), (Some(&rate(PcieGen::Gen8)), Some(&rate(PcieGen::Gen8))));
    let r = go("usercodeGen8Mixed");
    assert_eq!((r.settled[0].last(), r.settled[1].last()), (Some(&rate(PcieGen::Gen7)), Some(&rate(PcieGen::Gen7))));
    // the same pair the other way round (Gen7-max host, Gen8 endpoint) must also settle at Gen7
    let (mut o, rec) = with_rec("usercodeGen8Mixed");
    (o.host_gen, o.ep_gen) = (PcieGen::Gen7, PcieGen::Gen8);
    run(o);
    #[allow(clippy::let_and_return)] // ends the RefCell borrow before `rec` is dropped
    let r = rec.borrow().clone();
    assert_eq!((r.settled[0].last(), r.settled[1].last()), (Some(&rate(PcieGen::Gen7)), Some(&rate(PcieGen::Gen7))));
    assert_eq!(r.scoreboard.unwrap().0, 0);
    // Gen8 host against a Gen5-max partner: Gen5
    let (mut o, rec) = with_rec("usercodeGen8Mixed");
    (o.ep_gen, o.expect) = (PcieGen::Gen5, PcieGen::Gen5);
    run(o);
    #[allow(clippy::let_and_return)] // ends the RefCell borrow before `rec` is dropped
    let r = rec.borrow().clone();
    assert_eq!((r.settled[0].last(), r.settled[1].last()), (Some(&rate(PcieGen::Gen5)), Some(&rate(PcieGen::Gen5))));
    assert_eq!(r.scoreboard.unwrap().0, 0);
    // dynamic: Gen1 -> Gen5 -> Gen8 on both nodes
    let r = go("usercodeGen8DynRate");
    let want = vec![rate(PcieGen::Gen1), rate(PcieGen::Gen5), rate(PcieGen::Gen8)];
    assert_eq!(r.settled[0], want);
    assert_eq!(r.settled[1], want);
    // degrade: x16 -> x8
    let r = go("usercodeGen8Degrade");
    assert_eq!(r.width, [8, 8]);
}

#[test]
fn a_wrong_expectation_fails_the_scoreboard() {
    // The check has teeth: the Mixed link settles at Gen7, so expecting Gen8 must fail.
    let (mut o, rec) = with_rec("usercodeGen8Mixed");
    o.expect = PcieGen::Gen8;
    run(o);
    assert_eq!(rec.borrow().scoreboard.unwrap().0, 1);
}

/// Differential: the transaction-level result of the closed loop is independent of the PHY rate.
#[test]
fn transaction_level_results_equal_across_gen6_gen7_gen8() {
    let mk = |host: PcieGen| {
        let rec: Rec = Rc::new(RefCell::new(Recorder::default()));
        let o = Opts {
            label: "GENx",
            summary: "diff",
            host_gen: host,
            ep_gen: host,
            expect: host,
            si: false,
            fail_lanes: 0,
            dynamic: false,
            rec: Some(rec.clone()),
        };
        run(o);
        #[allow(clippy::let_and_return)] // ends the RefCell borrow before `rec` is dropped
    let r = rec.borrow().clone();
        r
    };
    let g6 = mk(PcieGen::Gen6);
    let g7 = mk(PcieGen::Gen7);
    let g8 = mk(PcieGen::Gen8);
    // not vacuous: packets were delivered at BOTH nodes, the scoreboard verified a completion, and the rates differ
    for r in [&g6, &g7, &g8] {
        assert!(r.rx[0].len() >= 3, "host received {}", r.rx[0].len());
        // the endpoint's memory holds the written data (76 a5 70 at 0x12345679, 40.. at 0xa0000001, config 0x30)
        assert_eq!(&r.ep_state[1..4], &[0x76, 0xa5, 0x70], "endpoint RAM");
        assert_eq!(&r.ep_state[8 + 1..8 + 5], &[0x40, 0x41, 0x42, 0x43]);
        let sb = r.scoreboard.unwrap();
        assert_eq!(sb.0, 0);
        assert!(sb.1 >= 1);
    }
    let rates: Vec<i32> = [&g6, &g7, &g8].iter().map(|r| *r.settled[0].last().unwrap()).collect();
    assert_eq!(rates, [0x2F, 0x3F, 0x37]);
    // identical TLP sequences at each node, and identical scoreboard contents
    for node in 0..2 {
        assert_eq!(g6.rx[node], g7.rx[node], "node {node}: Gen6 vs Gen7");
        assert_eq!(g6.rx[node], g8.rx[node], "node {node}: Gen6 vs Gen8");
    }
    assert_eq!(g6.ep_state, g7.ep_state);
    assert_eq!(g6.ep_state, g8.ep_state);
    assert_eq!(g6.scoreboard, g7.scoreboard);
    assert_eq!(g6.scoreboard, g8.scoreboard);
    // the SI (PAM4 on the wire) variant of Gen8 also delivers the same transactions
    let pam4 = go("usercodeGen8Pam4");
    for node in 0..2 {
        assert_eq!(g8.rx[node], pam4.rx[node], "node {node}: Gen8 vs Gen8 PAM4");
    }
    assert_eq!(g8.ep_state, pam4.ep_state);
    assert_eq!(g8.scoreboard, pam4.scoreboard);
}
