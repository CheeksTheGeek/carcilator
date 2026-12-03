// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The eUSB2 repeater state machines (eUSB2 1.2 chapter 5): a negative per rule (`RsmRule` is matched exhaustively), the table, the generated
//! SystemVerilog transition function, the bench against the Rust twin and its defects.

use std::collections::HashMap;
use usb::Ps;
use usb::bench::{Args, TickBench, make, run_twin, twin};
use usb::eusb2_rsm::*;

fn ids(c: &RsmChecker) -> Vec<&'static str> {
    c.rules().iter().map(|r| r.id()).collect()
}

fn fmt(c: &RsmChecker) -> String {
    c.violations().iter().map(|v| v.to_string()).collect::<Vec<_>>().join("; ")
}

/// A report: the state with the outputs of a repeater that processed `e` from `from`.
fn rep(from: Rs, e: Option<Ev>, to: Rs) -> RsDut {
    RsDut { state: to, out: good_outputs(from, e, to) }
}

const T: Ps = 62_500;

/// `from` reported, then `e` applied and `to` reported (outputs per the supplement unless `tweak` changes them).
fn one(from: Rs, e: Ev, to: Rs, tweak: impl FnOnce(&mut RsDut)) -> RsmChecker {
    let mut c = RsmChecker::new();
    c.step(0, None, &rep(from, None, from));
    let mut d = rep(from, Some(e), to);
    tweak(&mut d);
    c.step(T, Some(e), &d);
    c
}

fn scenario(rule: RsmRule) -> (RsmChecker, RsmChecker) {
    use Ev::*;
    use RsmRule::*;
    use Rs::*;
    let id = |_: &mut RsDut| {};
    match rule {
        DefaultState => (one(Default, CfgHost, HConnDetect, id), one(Default, CmReset, HCmReset, id)),
        ConnectStates => (one(HConnAnnounce, CmReset, HCmReset, id), one(HConnAnnounce, CmReset, HResetSe0, id)),
        ResetStates => (one(HResetSe0, DevChirp, HChirpDev, id), one(HResetSe0, DevChirp, HResetEor, id)),
        L0States => (one(HL0Idle, CmL1, HLxIdle, id), one(HL0Idle, CmL1, HLxResume, id)),
        LxStates => (one(PLxWake, WakeDoneIdle, PLxIdle, id), one(PLxWake, WakeDoneIdle, PL0Idle, id)),
        ResetToDefault => (one(HChirpHost, Ev::PortReset, Default, id), one(HChirpHost, Ev::PortReset, HChirpHost, id)),
        Mode => (one(HL0Idle, CmFs, HL0Idle, id), one(HL0Idle, CmFs, HL0Idle, |d| d.out.rep = true)),
        Outputs => (one(Default, CfgHost, HConnDetect, id), one(Default, CfgHost, HConnDetect, |d| d.out.ack = false)),
    }
}

#[test]
fn every_rule_has_a_clean_twin_and_a_negative() {
    for r in RsmRule::ALL.iter().copied() {
        let (clean, bad) = scenario(r);
        assert!(clean.violations().is_empty(), "{}: clean twin: {}", r.id(), fmt(&clean));
        assert!(ids(&bad).contains(&r.id()), "{}: defective twin raised {:?}: {}", r.id(), ids(&bad), fmt(&bad));
    }
}

#[test]
fn the_defective_twin_raises_only_its_rule() {
    for r in RsmRule::ALL.iter().copied() {
        let (_, bad) = scenario(r);
        assert_eq!(ids(&bad), vec![r.id()], "{}", fmt(&bad));
    }
}

#[test]
fn every_state_and_every_event_is_judged() {
    use Ev::*;
    use Rs::*;
    // every pair of the machine: the table's row or the state stays; a Port Reset anywhere ends in Default
    for s in ALL_STATES {
        for e in ALL_EVENTS {
            let want = if e == Ev::PortReset { Default } else { TABLE.iter().find(|r| r.0 == s && r.1 == e).map_or(s, |r| r.2) };
            assert_eq!(next(s, e), want, "{s:?} {e:?}");
            // the correct next state is clean, every other state is a violation of the rule of the source state
            for t in ALL_STATES {
                let c = one(s, e, t, |_| {});
                if t == want {
                    assert!(c.violations().is_empty(), "{s:?} on {e:?} -> {t:?}: {}", fmt(&c));
                } else {
                    assert!(!c.violations().is_empty(), "{s:?} on {e:?} -> {t:?} was accepted");
                }
            }
        }
    }
    // the table names no pair twice and every state is reachable
    for (i, a) in TABLE.iter().enumerate() {
        for b in &TABLE[..i] {
            assert!(!(a.0 == b.0 && a.1 == b.1), "{:?} {:?} twice", a.0, a.1);
        }
    }
    for s in ALL_STATES {
        assert!(s == Default || !path_to(s).is_empty(), "{s:?} is unreachable");
    }
    let _ = (CmReset, SoResume);
}

#[test]
fn each_rule_names_the_state_group_of_the_source() {
    use Ev::*;
    use Rs::*;
    // the same wrong transition, from states of each group: the rule follows the source state
    let cases = [
        (Default, CmReset, HCmReset, "EUSB-30"),
        (PConnAck, AckDone, PL0Idle, "EUSB-31"),
        (PChirpEnd, Se0Seen, PL0Idle, "EUSB-32"),
        (PL0Tx, PktEnd, PLxIdle, "EUSB-33"),
        (HLxResume, EoResume, HLxIdle, "EUSB-34"),
        (PL0Rx, Ev::PortReset, PL0Rx, "EUSB-35"),
    ];
    for (s, e, t, want) in cases {
        let c = one(s, e, t, |_| {});
        assert!(ids(&c).contains(&want), "{s:?} on {e:?} -> {t:?}: {:?} {}", ids(&c), fmt(&c));
    }
}

#[test]
fn each_output_is_judged_on_its_own() {
    use Ev::*;
    use Rs::*;
    // RPD where it is required (and not elsewhere)
    assert_eq!(ids(&one(Default, PullUp, Default, |d| d.out.rpd = false)), vec!["EUSB-37"]);
    assert!(one(HL0Rx, PktEnd, HL0Idle, |d| d.out.rpd = false).violations().is_empty());
    // the USB 2.0 transceiver
    assert_eq!(ids(&one(Default, PullUp, Default, |d| d.out.tx2 = true)), vec!["EUSB-37"]);
    assert_eq!(ids(&one(HConnAnnounce, CmRap, HConnAnnounce, |d| d.out.ese1 = true)), vec!["EUSB-37"]);
    assert_eq!(ids(&one(PConnAnnounce, PullUp, PConnAnnounce, |d| d.out.tx2 = true)), vec!["EUSB-37"]);
    assert_eq!(ids(&one(PConnAck, PullUp, PConnAck, |d| d.out.tx2 = false)), vec!["EUSB-37"]);
    // the ACK of a Repeater Configuration (both) and none for another event
    assert_eq!(ids(&one(Default, CfgPeriph, PConnAnnounce, |d| d.out.ack = false)), vec!["EUSB-37"]);
    assert_eq!(ids(&one(Default, CmRap, Default, |d| d.out.ack = true)), vec!["EUSB-37"]);
    // the TSTROBE at the HS to FS entry of both repeaters
    assert_eq!(ids(&one(HL0Idle, JAfterCmFs, HLxIdle, |d| d.out.strobe = false)), vec!["EUSB-37"]);
    assert_eq!(ids(&one(PL0Idle, JAfterCmFs, PLxIdle, |d| d.out.strobe = false)), vec!["EUSB-37"]);
    assert_eq!(ids(&one(HL0Idle, PktEusb, HL0Tx, |d| d.out.strobe = true)), vec!["EUSB-37"]);
    // REP only in L0.Rx / L0.Tx
    for s in ALL_STATES {
        let c = one(s, Ev::PortReset, Default, |_| {});
        assert!(c.violations().is_empty() || s == Default, "{s:?}");
    }
    assert_eq!(ids(&one(HL0Idle, PktUsb2, HL0Rx, |d| d.out.rep = false)), vec!["EUSB-36"]);
    assert_eq!(ids(&one(PL0Idle, PktUsb2, PL0Tx, |d| d.out.rep = false)), vec!["EUSB-36"]);
}

#[test]
fn the_generated_systemverilog_table_is_current() {
    let want = sv_table();
    let path = format!("{}/../../rtl/usb2x_ref/eusb2_rep_tbl.svh", env!("CARGO_MANIFEST_DIR"));
    if std::env::var_os("USB_WRITE_CATALOGUE").is_some() {
        std::fs::write(&path, &want).unwrap();
    }
    let have = std::fs::read_to_string(&path).unwrap_or_else(|_| panic!("{path} (USB_WRITE_CATALOGUE=1 writes it)"));
    assert_eq!(have, want, "rtl/usb2x_ref/eusb2_rep_tbl.svh is out of date (USB_WRITE_CATALOGUE=1 regenerates it)");
}

// ------------------------------------------------------------------------------------------------------------------------------
// the bench against the twin
// ------------------------------------------------------------------------------------------------------------------------------

struct A(HashMap<String, u64>);

impl Args for A {
    fn num(&self, n: &str) -> Option<u64> {
        self.0.get(n).copied()
    }
    fn flag(&self, n: &str) -> bool {
        self.0.contains_key(n)
    }
}

fn bench_run(plus: &str) -> (Vec<&'static str>, Result<String, String>) {
    let a = A(plus
        .split_whitespace()
        .map(|kv| match kv.split_once('=') {
            Some((k, v)) => (k.trim_start_matches('+').to_string(), v.parse().unwrap()),
            None => (kv.trim_start_matches('+').to_string(), 1),
        })
        .collect());
    let mut b: Box<dyn TickBench + Send> = make(9, usb::eusb2x_bench::RSM_TICK_PS, &a).unwrap();
    let mut dev = twin(9, usb::eusb2x_bench::RSM_TICK_PS, &a).unwrap();
    let (v, out) = run_twin(b.as_mut(), &mut *dev, usb::eusb2x_bench::RSM_TICK_PS, 2_000_000);
    if std::env::var_os("RSM_DEBUG").is_some() {
        for x in v.iter().take(20) {
            eprintln!("{plus}: {} t={} {}", x.id, x.t, x.msg);
        }
    }
    let mut ids: Vec<&'static str> = v.iter().map(|x| x.id).collect();
    ids.sort_unstable();
    ids.dedup();
    (ids, out)
}

#[test]
fn the_scenarios_against_the_twin_are_clean() {
    for s in [1, 2, 3, 4] {
        let (ids, out) = bench_run(&format!("+RSM_SCEN={s}"));
        assert!(ids.is_empty(), "scen {s}: {ids:?} {out:?}");
        let out = out.unwrap_or_else(|e| panic!("scen {s}: {e}"));
        eprintln!("{out}");
    }
    for seed in 1..=20u64 {
        let (ids, out) = bench_run(&format!("+SEED={seed}"));
        assert!(ids.is_empty(), "seed {seed}: {ids:?} {out:?}");
    }
}

#[test]
fn the_every_pair_scenario_takes_every_row_of_the_table() {
    let (_, out) = bench_run("+RSM_SCEN=3");
    let out = out.unwrap();
    assert!(out.contains(&format!("rows={}", TABLE.len())) && out.contains("states=31"), "{out}");
}

#[test]
fn the_device_faults_are_caught_by_their_rule() {
    for (f, scen, want) in [
        (1, 3, "EUSB-30"),
        (2, 3, "EUSB-31"),
        (3, 3, "EUSB-32"),
        (4, 3, "EUSB-33"),
        (5, 3, "EUSB-34"),
        (6, 3, "EUSB-35"),
        (7, 1, "EUSB-36"),
        (8, 1, "EUSB-37"),
        (9, 1, "EUSB-37"),
        (10, 1, "EUSB-37"),
        (11, 1, "EUSB-37"),
    ] {
        let (ids, out) = bench_run(&format!("+RSM_SCEN={scen} +FAULT={f}"));
        assert_eq!(ids, vec![want], "fault {f}: {out:?}");
    }
}
