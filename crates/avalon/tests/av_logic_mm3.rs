// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Directed tests of the Avalon-MM monitor (`avalon::mm::check`) and of the Agent model (`avalon::mm::agent`) against restatements of
//! the rules of `docs/ref/avalon/rules.md`: the catalogue, the state a fresh monitor starts with, what a reset clears, each condition of
//! the rule checks one by one, the exact statistics and the watchdog.

use avalon::mm::agent::{Agent, AgentCfg};
use avalon::mm::check::{Checker, Rule};
use avalon::mm::*;

const X: AvXf = AvXf { read: false, write: false, ctl: false, writedata: false, waitrequest: false, rdv: false, wrv: false, readdata: false, response: false };

fn cfg(burst_bits: u32) -> AvmCfg {
    let mut c = AvmCfg::new(4);
    c.burst_bits = burst_bits;
    c.wrv = true;
    c.response = true;
    c.max_pending_reads = 4;
    c.max_pending_writes = 3;
    c
}

fn sl(wait: bool) -> AvS {
    AvS { waitrequest: wait, readdata: vec![0; 4], ..Default::default() }
}

fn rdv() -> AvS {
    AvS { readdatavalid: true, ..sl(false) }
}

fn wrv() -> AvS {
    AvS { writeresponsevalid: true, ..sl(false) }
}

fn rd(addr: u64, bc: u32) -> AvM {
    AvM { read: true, address: addr, burstcount: bc, byteenable: 0xf, ..Default::default() }
}

fn wr(addr: u64, bc: u32) -> AvM {
    AvM { write: true, address: addr, burstcount: bc, byteenable: 0xf, writedata: vec![1; 4], ..Default::default() }
}

fn idle() -> AvM {
    AvM::default()
}

fn smp(ck: &mut Checker, m: &AvM, s: &AvS) {
    ck.sample(true, m, s, &X);
}

fn smpx(ck: &mut Checker, m: &AvM, s: &AvS, x: &AvXf) {
    ck.sample(true, m, s, x);
}

fn reset(ck: &mut Checker) {
    for _ in 0..3 {
        ck.sample(false, &idle(), &sl(false), &X);
    }
}

fn count(ck: &Checker, r: Rule) -> usize {
    ck.violations.iter().filter(|v| v.rule == r).count()
}

fn names(ck: &Checker) -> Vec<String> {
    ck.violations.iter().map(|v| v.to_string()).collect()
}

#[test]
fn rule_ids_and_citations_are_the_catalogue_of_the_document() {
    let doc = include_str!("../../../docs/ref/avalon/rules.md");
    let mut n = 0;
    let mut bad = Vec::new();
    for r in Rule::all() {
        let row = doc
            .lines()
            .filter(|l| l.starts_with("| "))
            .map(|l| l.split('|').map(str::trim).collect::<Vec<_>>())
            .find(|c| c.len() > 5 && c[1] == r.id() && c[2] == format!("{r:?}"))
            .unwrap_or_else(|| panic!("{r:?} {} is not a row of rules.md", r.id()));
        if row[4] != r.cite() {
            bad.push(format!("{r:?}: document {:?}, model {:?}", row[4], r.cite()));
        }
        n += 1;
    }
    assert!(bad.is_empty(), "{bad:#?}");
    assert_eq!(n, 29);
}

#[test]
fn a_monitor_that_was_never_reset_starts_from_the_idle_state() {
    // the first sample of a fresh monitor is cycle 1
    let mut ck = Checker::new(cfg(0));
    smp(&mut ck, &AvM { read: true, write: true, ..idle() }, &sl(false));
    assert_eq!(ck.violations.len(), 1);
    assert_eq!((ck.violations[0].rule, ck.violations[0].cycle), (Rule::ReadAndWrite, 1));
    smp(&mut ck, &idle(), &sl(false));
    smp(&mut ck, &AvM { read: true, write: true, ..idle() }, &sl(false));
    assert_eq!(ck.violations[1].cycle, 3);
    // no command is held: the first cycle of a burst needs beginbursttransfer
    let mut c = cfg(3);
    c.beginburst = true;
    let mut ck = Checker::new(c.clone());
    smp(&mut ck, &rd(8, 2), &sl(false));
    assert_eq!(count(&ck, Rule::BeginBurstMissing), 1, "{:?}", names(&ck));
    // no waitrequest run is running: the first command cycle of a run of an allowance-1 interface is within the allowance
    let mut c = cfg(0);
    c.allowance = 1;
    let mut ck = Checker::new(c);
    smp(&mut ck, &wr(1, 1), &sl(true));
    assert!(ck.violations.is_empty(), "{:?}", names(&ck));
    // no write burst is open: a read is not inside a write burst
    let mut ck = Checker::new(cfg(3));
    smp(&mut ck, &rd(8, 1), &sl(false));
    assert!(ck.violations.is_empty(), "{:?}", names(&ck));
    // no lock sequence is open
    let mut c = cfg(0);
    c.lock = true;
    let mut ck = Checker::new(c);
    ck.finish();
    assert!(ck.violations.is_empty());
    // no stall is counted: SYS-1 comes at the (timeout + 1)-th stalled cycle, counted from the first sample
    for timeout in [1u32, 4] {
        let mut c = cfg(0);
        c.timeout = timeout;
        let mut ck = Checker::new(c);
        let mut first = None;
        for k in 0..30u32 {
            smp(&mut ck, &rd(0, 1), &sl(true));
            if first.is_none() && count(&ck, Rule::Timeout) > 0 {
                first = Some(k);
            }
        }
        assert_eq!(first, Some(timeout), "timeout {timeout}");
    }
}

#[test]
fn finish_reports_each_kind_of_outstanding_work_alone() {
    // nothing outstanding
    let mut ck = Checker::new(cfg(3));
    reset(&mut ck);
    smp(&mut ck, &rd(0, 1), &sl(false));
    smp(&mut ck, &idle(), &rdv());
    smp(&mut ck, &wr(0, 1), &sl(false));
    smp(&mut ck, &idle(), &wrv());
    ck.finish();
    assert!(ck.violations.is_empty(), "{:?}", names(&ck));
    // a held command only
    let mut ck = Checker::new(cfg(0));
    reset(&mut ck);
    smp(&mut ck, &rd(0, 1), &sl(true));
    assert!(ck.violations.is_empty());
    ck.finish();
    assert_eq!(count(&ck, Rule::OutstandingAtEnd), 1);
    // a read without its data only
    let mut ck = Checker::new(cfg(0));
    reset(&mut ck);
    smp(&mut ck, &rd(0, 1), &sl(false));
    ck.finish();
    assert_eq!(count(&ck, Rule::OutstandingAtEnd), 1);
    // a write without its response only
    let mut ck = Checker::new(cfg(0));
    reset(&mut ck);
    smp(&mut ck, &wr(0, 1), &sl(false));
    ck.finish();
    assert_eq!(count(&ck, Rule::OutstandingAtEnd), 1);
    // one beat of a two-beat write burst only (no write responses on the interface)
    let mut c = cfg(3);
    c.wrv = false;
    c.response = false;
    let mut ck = Checker::new(c);
    reset(&mut ck);
    smp(&mut ck, &wr(0, 2), &sl(false));
    ck.finish();
    assert_eq!(count(&ck, Rule::OutstandingAtEnd), 1, "{:?}", names(&ck));
    // a lock that was never released only
    let mut c = cfg(0);
    c.lock = true;
    let mut ck = Checker::new(c);
    reset(&mut ck);
    smp(&mut ck, &AvM { lock: true, ..rd(0, 1) }, &sl(false));
    smp(&mut ck, &idle(), &rdv());
    ck.finish();
    assert_eq!((count(&ck, Rule::LockNotReleased), count(&ck, Rule::OutstandingAtEnd)), (1, 0), "{:?}", names(&ck));
}

#[test]
fn a_reset_clears_each_piece_of_state_it_must() {
    // held: after the reset the first cycle of a burst is a first cycle again
    let mut c = cfg(3);
    c.beginburst = true;
    let mut ck = Checker::new(c);
    reset(&mut ck);
    smp(&mut ck, &AvM { beginbursttransfer: true, ..rd(8, 2) }, &sl(true));
    reset(&mut ck);
    smp(&mut ck, &rd(8, 2), &sl(false));
    assert_eq!(count(&ck, Rule::BeginBurstMissing), 1, "{:?}", names(&ck));
    // run: the waitrequest run of an allowance-1 interface starts again
    let mut c = cfg(0);
    c.allowance = 1;
    let mut ck = Checker::new(c);
    reset(&mut ck);
    smp(&mut ck, &wr(1, 1), &sl(true));
    reset(&mut ck);
    smp(&mut ck, &wr(1, 1), &sl(true));
    assert!(ck.violations.is_empty(), "{:?}", names(&ck));
    // the pending write responses are forgotten: a response after the reset has no command
    let mut ck = Checker::new(cfg(0));
    reset(&mut ck);
    smp(&mut ck, &wr(1, 1), &sl(false));
    reset(&mut ck);
    ck.finish();
    assert!(ck.violations.is_empty(), "{:?}", names(&ck));
    smp(&mut ck, &idle(), &wrv());
    assert_eq!(count(&ck, Rule::WriteRespExcess), 1, "{:?}", names(&ck));
    // the pending read data is forgotten likewise
    let mut ck = Checker::new(cfg(0));
    reset(&mut ck);
    smp(&mut ck, &rd(1, 1), &sl(false));
    reset(&mut ck);
    smp(&mut ck, &idle(), &rdv());
    assert_eq!(count(&ck, Rule::ReadDataValidExcess), 1, "{:?}", names(&ck));
    // an open lock sequence is forgotten
    let mut c = cfg(0);
    c.lock = true;
    let mut ck = Checker::new(c);
    reset(&mut ck);
    smp(&mut ck, &AvM { lock: true, ..rd(1, 1) }, &sl(false));
    smp(&mut ck, &idle(), &rdv());
    reset(&mut ck);
    ck.finish();
    assert!(ck.violations.is_empty(), "{:?}", names(&ck));
    smp(&mut ck, &AvM { lock: true, ..idle() }, &sl(false));
    assert_eq!(count(&ck, Rule::LockIdle), 1, "{:?}", names(&ck));
    // the stall counter restarts: SYS-1 comes at the (timeout + 1)-th stalled cycle after the reset
    let mut c = cfg(0);
    c.timeout = 6;
    let mut ck = Checker::new(c);
    reset(&mut ck);
    for _ in 0..5 {
        smp(&mut ck, &rd(0, 1), &sl(true));
    }
    assert_eq!(count(&ck, Rule::Timeout), 0);
    reset(&mut ck);
    let mut first = None;
    for k in 0..30u32 {
        smp(&mut ck, &rd(0, 1), &sl(true));
        if first.is_none() && count(&ck, Rule::Timeout) > 0 {
            first = Some(k);
        }
    }
    assert_eq!(first, Some(6));
}

#[test]
fn burst_needs_pipeline_is_reported_once_and_for_any_burstcount_width() {
    for (bits, rdv_, wait, want) in [(1u32, false, true, 1usize), (1, true, false, 1), (2, false, false, 1), (0, false, false, 0), (1, true, true, 0), (2, true, true, 0)] {
        let mut c = cfg(bits);
        c.rdv = rdv_;
        c.waitrequest = wait;
        let mut ck = Checker::new(c);
        reset(&mut ck);
        for _ in 0..6 {
            smp(&mut ck, &idle(), &sl(false));
        }
        assert_eq!(count(&ck, Rule::BurstNeedsPipeline), want, "burst_bits {bits} rdv {rdv_} waitrequest {wait}");
    }
}

#[test]
fn response_latency_is_checked_to_the_cycle() {
    for lat in 1u32..=3 {
        for d in 0u32..=4 {
            // read
            let mut c = cfg(0);
            c.min_resp_latency = lat;
            let mut ck = Checker::new(c.clone());
            reset(&mut ck);
            if d == 0 {
                smp(&mut ck, &rd(0, 1), &rdv());
            } else {
                smp(&mut ck, &rd(0, 1), &sl(false));
                for _ in 1..d {
                    smp(&mut ck, &idle(), &sl(false));
                }
                smp(&mut ck, &idle(), &rdv());
            }
            assert_eq!(count(&ck, Rule::ReadTooEarly), usize::from(d < lat), "read: latency {lat}, response {d} cycle(s) after the command");
            // write
            let mut ck = Checker::new(c);
            reset(&mut ck);
            if d == 0 {
                smp(&mut ck, &wr(0, 1), &wrv());
            } else {
                smp(&mut ck, &wr(0, 1), &sl(false));
                for _ in 1..d {
                    smp(&mut ck, &idle(), &sl(false));
                }
                smp(&mut ck, &idle(), &wrv());
            }
            assert_eq!(count(&ck, Rule::WriteRespTooEarly), usize::from(d < lat), "write: latency {lat}, response {d} cycle(s) after the last beat");
        }
    }
}

#[test]
fn x_flags_of_the_commands_and_of_the_responses_are_each_enough() {
    let fire = |c: &AvmCfg, m: &AvM, s: &AvS, x: &AvXf, r: Rule| {
        let mut ck = Checker::new(c.clone());
        reset(&mut ck);
        smpx(&mut ck, m, s, x);
        count(&ck, r)
    };
    let c = cfg(0);
    // X-1: read, write, control with a command, write data with a write
    assert_eq!(fire(&c, &idle(), &sl(false), &AvXf { read: true, ..X }, Rule::XCtl), 1);
    assert_eq!(fire(&c, &idle(), &sl(false), &AvXf { write: true, ..X }, Rule::XCtl), 1);
    assert_eq!(fire(&c, &rd(0, 1), &sl(false), &AvXf { ctl: true, ..X }, Rule::XCtl), 1);
    assert_eq!(fire(&c, &wr(0, 1), &sl(false), &AvXf { ctl: true, ..X }, Rule::XCtl), 1);
    assert_eq!(fire(&c, &wr(0, 1), &sl(false), &AvXf { writedata: true, ..X }, Rule::XCtl), 1);
    assert_eq!(fire(&c, &idle(), &sl(false), &AvXf { ctl: true, ..X }, Rule::XCtl), 0, "no command: the control pins are not used");
    assert_eq!(fire(&c, &rd(0, 1), &sl(false), &AvXf { writedata: true, ..X }, Rule::XCtl), 0, "a read has no write data");
    assert_eq!(fire(&c, &idle(), &sl(false), &AvXf { writedata: true, ..X }, Rule::XCtl), 0);
    // X-3
    let ex = |x: AvXf, s: AvS| fire(&c, &idle(), &s, &x, Rule::XResp);
    assert_eq!(ex(AvXf { rdv: true, ..X }, sl(false)), 1);
    assert_eq!(ex(AvXf { wrv: true, ..X }, sl(false)), 1);
    assert_eq!(ex(AvXf { response: true, ..X }, rdv()), 1);
    assert_eq!(ex(AvXf { response: true, ..X }, wrv()), 1);
    assert_eq!(ex(AvXf { readdata: true, ..X }, rdv()), 1);
    assert_eq!(ex(AvXf { response: true, ..X }, sl(false)), 0, "response is not used without a valid");
    assert_eq!(ex(AvXf { readdata: true, ..X }, sl(false)), 0, "readdata is not used without readdatavalid");
    assert_eq!(ex(AvXf { readdata: true, ..X }, wrv()), 0, "readdata is not used with a write response");
    let mut c2 = cfg(0);
    c2.rdv = false;
    c2.wrv = false;
    c2.response = false;
    assert_eq!(fire(&c2, &idle(), &sl(false), &AvXf { rdv: true, wrv: true, ..X }, Rule::XResp), 0, "signals the interface does not have");
    assert_eq!(fire(&c2, &idle(), &AvS { readdatavalid: true, ..sl(false) }, &AvXf { response: true, ..X }, Rule::XResp), 0, "no response signal");
}

#[test]
fn byteenable_gaps_are_checked_on_commands_of_interfaces_with_byteenable() {
    let gap = |c: &AvmCfg, cmd: bool, be: u128| {
        let mut ck = Checker::new(c.clone());
        reset(&mut ck);
        let m = if cmd { AvM { byteenable: be, ..rd(0, 1) } } else { AvM { byteenable: be, ..idle() } };
        smp(&mut ck, &m, &sl(false));
        count(&ck, Rule::ByteenableGap)
    };
    let c = cfg(0);
    for be in [0u128, 1, 2, 3, 6, 0xf, 0xc, 8] {
        assert_eq!(gap(&c, true, be), 0, "{be:#x}");
    }
    for be in [5u128, 9, 0xd, 0xb] {
        assert_eq!(gap(&c, true, be), 1, "{be:#x}");
        assert_eq!(gap(&c, false, be), 0, "{be:#x} without a command");
    }
    let mut c = cfg(0);
    c.byteenable = false;
    assert_eq!(gap(&c, true, 5), 0, "no byteenable signal");
}

fn held_then(c: &AvmCfg, first: &AvM, second: &AvM) -> Checker {
    let mut ck = Checker::new(c.clone());
    reset(&mut ck);
    smp(&mut ck, first, &sl(true));
    smp(&mut ck, second, &sl(true));
    ck
}

#[test]
fn a_held_command_that_changes_is_reported_by_the_pin_that_changed() {
    let mut c = cfg(3);
    c.lock = true;
    let base_r = AvM { lock: false, ..rd(8, 2) };
    let base_w = AvM { lock: false, ..wr(8, 2) };
    let one = |m: &AvM, f: &dyn Fn(&mut AvM)| {
        let mut n = m.clone();
        f(&mut n);
        n
    };
    for (what, ck) in [
        ("address", held_then(&c, &base_r, &one(&base_r, &|m| m.address = 9))),
        ("byteenable", held_then(&c, &base_r, &one(&base_r, &|m| m.byteenable = 0x3))),
        ("writedata", held_then(&c, &base_w, &one(&base_w, &|m| m.writedata = vec![2; 4]))),
        ("burstcount", held_then(&c, &base_r, &one(&base_r, &|m| m.burstcount = 3))),
        ("lock", held_then(&c, &base_r, &one(&base_r, &|m| m.lock = true))),
    ] {
        assert_eq!(count(&ck, Rule::HoldChange), 1, "{what}: {:?}", names(&ck));
        assert!(ck.violations.iter().any(|v| v.msg.starts_with(what)), "{what}: {:?}", names(&ck));
        assert_eq!(count(&ck, Rule::CmdDropped), 0, "{what}");
    }
    // unchanged: nothing
    let ck = held_then(&c, &base_w, &base_w);
    assert!(ck.violations.is_empty(), "{:?}", names(&ck));
    // write data of a read is not part of the command
    let ck = held_then(&c, &base_r, &one(&base_r, &|m| m.writedata = vec![9; 4]));
    assert!(ck.violations.is_empty(), "{:?}", names(&ck));
    // pins the interface does not have
    let mut c = cfg(0);
    c.byteenable = false;
    let ck = held_then(&c, &rd(8, 1), &AvM { byteenable: 1, ..rd(8, 1) });
    assert!(ck.violations.is_empty(), "no byteenable signal: {:?}", names(&ck));
    let ck = held_then(&c, &rd(8, 1), &AvM { burstcount: 7, ..rd(8, 1) });
    assert!(ck.violations.is_empty(), "no burstcount signal: {:?}", names(&ck));
    let ck = held_then(&c, &rd(8, 1), &AvM { lock: true, ..rd(8, 1) });
    assert!(ck.violations.is_empty(), "no lock signal: {:?}", names(&ck));
    // a burstcount signal one bit wide is a signal
    let c = cfg(1);
    let ck = held_then(&c, &rd(8, 0), &rd(8, 1));
    assert_eq!(count(&ck, Rule::HoldChange), 1, "{:?}", names(&ck));
}

#[test]
fn a_held_command_that_is_dropped_or_swapped_is_cmd_dropped() {
    let c = cfg(0);
    let both = AvM { read: true, write: true, ..wr(8, 1) };
    let rw = [
        (rd(8, 1), idle()),
        (wr(8, 1), idle()),
        (rd(8, 1), wr(8, 1)),
        (wr(8, 1), rd(8, 1)),
        (wr(8, 1), both.clone()),
        (rd(8, 1), both.clone()),
        (both.clone(), wr(8, 1)),
        (both.clone(), rd(8, 1)),
    ];
    for (a, b) in rw {
        let ck = held_then(&c, &a, &b);
        assert_eq!(count(&ck, Rule::CmdDropped), 1, "{a:?} then {b:?}: {:?}", names(&ck));
    }
    let ck = held_then(&c, &wr(8, 1), &wr(8, 1));
    assert_eq!(count(&ck, Rule::CmdDropped), 0);
}

#[test]
fn allowance_run_is_counted_and_the_excess_command_is_not_accepted() {
    let mut c = cfg(0);
    c.allowance = 2;
    let mut ck = Checker::new(c);
    reset(&mut ck);
    // three command cycles with waitrequest HIGH: the first two are accepted, the third exceeds the allowance
    smp(&mut ck, &rd(1, 1), &sl(true));
    smp(&mut ck, &rd(2, 1), &sl(true));
    assert!(ck.violations.is_empty());
    assert_eq!((ck.stats.reads, ck.stats.wait_cycles, ck.stats.allowance_transfers), (2, 2, 2));
    smp(&mut ck, &rd(3, 1), &sl(true));
    assert_eq!(count(&ck, Rule::AllowanceExceeded), 1, "{:?}", names(&ck));
    assert_eq!((ck.stats.reads, ck.stats.wait_cycles, ck.stats.allowance_transfers), (2, 3, 2), "the third command cycle was not accepted");
    smp(&mut ck, &rd(3, 1), &sl(true));
    assert_eq!(count(&ck, Rule::AllowanceExceeded), 2);
    assert_eq!((ck.stats.reads, ck.stats.wait_cycles), (2, 4));
    // a cycle with waitrequest LOW ends the run; the next run is allowed two again
    smp(&mut ck, &rd(3, 1), &sl(false));
    assert_eq!((ck.stats.reads, ck.stats.allowance_transfers), (3, 2));
    smp(&mut ck, &rd(4, 1), &sl(true));
    smp(&mut ck, &rd(5, 1), &sl(true));
    assert_eq!((count(&ck, Rule::AllowanceExceeded), ck.stats.reads, ck.stats.allowance_transfers), (2, 5, 4));
    // an idle cycle with waitrequest HIGH does not count
    let mut c = cfg(0);
    c.allowance = 1;
    let mut ck = Checker::new(c);
    reset(&mut ck);
    smp(&mut ck, &idle(), &sl(true));
    smp(&mut ck, &idle(), &sl(true));
    assert_eq!(ck.stats.wait_cycles, 0);
    smp(&mut ck, &rd(1, 1), &sl(true));
    assert!(ck.violations.is_empty());
    assert_eq!(ck.stats.wait_cycles, 1);
}

#[test]
fn burstcount_is_one_beat_without_the_pin_and_zero_is_one_beat_with_it() {
    // no burstcount pin: whatever the pin carries, one beat
    let mut ck = Checker::new(cfg(0));
    reset(&mut ck);
    smp(&mut ck, &wr(0, 4), &sl(false));
    assert_eq!((ck.stats.writes, ck.stats.write_beats, ck.stats.bursts), (1, 1, 0));
    smp(&mut ck, &idle(), &wrv());
    smp(&mut ck, &wr(0, 0), &sl(false));
    smp(&mut ck, &rd(0, 99), &sl(false));
    smp(&mut ck, &idle(), &rdv());
    smp(&mut ck, &idle(), &wrv());
    ck.finish();
    assert!(ck.violations.is_empty(), "burstcount is not a signal here: {:?}", names(&ck));
    assert_eq!((ck.stats.writes, ck.stats.reads, ck.stats.bursts), (2, 1, 0));
    // burstcount 0 (BC-1) is treated as one beat by the rest of the monitor
    let mut ck = Checker::new(cfg(3));
    reset(&mut ck);
    smp(&mut ck, &wr(0, 0), &sl(false));
    assert_eq!((ck.stats.writes, ck.stats.write_beats), (1, 1));
    smp(&mut ck, &idle(), &wrv());
    smp(&mut ck, &rd(0, 0), &sl(false));
    smp(&mut ck, &idle(), &rdv());
    ck.finish();
    assert_eq!((count(&ck, Rule::BurstcountZero), count(&ck, Rule::OutstandingAtEnd)), (2, 0), "{:?}", names(&ck));
    assert_eq!(ck.stats.read_beats, 1);
    // a one-bit burstcount can be 0
    let mut ck = Checker::new(cfg(1));
    reset(&mut ck);
    smp(&mut ck, &rd(0, 0), &sl(false));
    assert_eq!(count(&ck, Rule::BurstcountZero), 1);
    // the burst statistic counts the bursts only
    let mut ck = Checker::new(cfg(3));
    reset(&mut ck);
    smp(&mut ck, &rd(0, 1), &sl(false));
    assert_eq!(ck.stats.bursts, 0);
    smp(&mut ck, &rd(0, 2), &sl(false));
    assert_eq!(ck.stats.bursts, 1);
    smp(&mut ck, &wr(0, 1), &sl(false));
    assert_eq!(ck.stats.bursts, 1);
    smp(&mut ck, &wr(0, 3), &sl(false));
    assert_eq!(ck.stats.bursts, 2);
}

#[test]
fn watchdog_counts_consecutive_stalled_cycles_of_every_kind_of_outstanding_work() {
    let first_timeout = |c: &AvmCfg, script: &[(AvM, AvS)], tail: (AvM, AvS), n: u32| {
        let mut ck = Checker::new(c.clone());
        reset(&mut ck);
        for (m, s) in script {
            smp(&mut ck, m, s);
        }
        let base = script.len() as u32;
        for k in 0..n {
            smp(&mut ck, &tail.0, &tail.1);
            if count(&ck, Rule::Timeout) > 0 {
                return Some(base + k);
            }
        }
        None
    };
    let mut c = cfg(0);
    c.timeout = 4;
    // pending read only: accepted at sample 0, stalled from sample 1: the 5th stalled cycle is sample 5
    assert_eq!(first_timeout(&c, &[(rd(0, 1), sl(false))], (idle(), sl(false)), 20), Some(5));
    // pending write only
    assert_eq!(first_timeout(&c, &[(wr(0, 1), sl(false))], (idle(), sl(false)), 20), Some(5));
    // progress by an acceptance, by a read beat, by a write response resets the count
    for (name, prog) in [("accepted command", (rd(7, 1), sl(false))), ("readdata", (idle(), rdv())), ("write response", (idle(), wrv()))] {
        let mut c = cfg(0);
        c.timeout = 3;
        let mut ck = Checker::new(c);
        reset(&mut ck);
        // two reads and two writes pending (so the monitor stays busy after one beat), then 2 stalled cycles, the progress, 2 stalled cycles: never 4 in a row
        smp(&mut ck, &rd(1, 1), &sl(false));
        smp(&mut ck, &rd(2, 1), &sl(false));
        smp(&mut ck, &wr(3, 1), &sl(false));
        smp(&mut ck, &wr(4, 1), &sl(false));
        for _ in 0..2 {
            smp(&mut ck, &idle(), &sl(false));
        }
        smp(&mut ck, &prog.0, &prog.1);
        for _ in 0..2 {
            smp(&mut ck, &idle(), &sl(false));
        }
        assert_eq!(count(&ck, Rule::Timeout), 0, "{name}: {:?}", names(&ck));
        // without the progress cycle the 4th stalled cycle fires
        smp(&mut ck, &idle(), &sl(false));
        smp(&mut ck, &idle(), &sl(false));
        assert_eq!(count(&ck, Rule::Timeout), 1, "{name}");
    }
    // a progress cycle forgets the earlier stall even when the monitor goes idle in between and busy again
    let mut c = cfg(0);
    c.timeout = 3;
    let mut ck = Checker::new(c);
    reset(&mut ck);
    smp(&mut ck, &rd(1, 1), &sl(false));
    for _ in 0..3 {
        smp(&mut ck, &idle(), &sl(false));
    }
    smp(&mut ck, &idle(), &rdv());
    smp(&mut ck, &rd(2, 1), &sl(false));
    smp(&mut ck, &idle(), &sl(false));
    assert_eq!(count(&ck, Rule::Timeout), 0, "{:?}", names(&ck));
}

fn agent(c: &AvmCfg) -> AgentCfg {
    let mut a = AgentCfg::new(c.clone());
    a.wait_pct = 0;
    a.lat = (0, 0);
    a.gap_pct = 0;
    a
}

fn cmd_r(addr: u64, n: u32) -> AvM {
    AvM { read: true, address: addr, burstcount: n, byteenable: 0xf, ..Default::default() }
}

fn cmd_w(addr: u64, v: u8, n: u32) -> AvM {
    AvM { write: true, address: addr, burstcount: n, byteenable: 0xf, writedata: vec![v; 4], ..Default::default() }
}

fn reset_agent(ag: &mut Agent) {
    for _ in 0..3 {
        ag.clock(false, &AvM::default());
    }
}

fn start_agent(ag: &mut Agent) {
    reset_agent(ag);
    ag.clock(true, &AvM::default());
}

#[test]
fn agent_without_a_reset_has_nothing_pending() {
    // maximumPendingReadTransactions 1: with nothing pending the Agent does not force waitrequest
    let mut c = cfg(0);
    c.max_pending_reads = 1;
    let mut ag = Agent::new(agent(&c));
    ag.clock(true, &AvM::default());
    assert!(!ag.sig.waitrequest);
}

#[test]
fn agent_reset_forgets_the_waitrequest_run_the_fixed_latency_reads_and_the_pending_commands() {
    // waitrequest run: allowance 1, waitrequest always HIGH
    let mut c = cfg(0);
    c.allowance = 1;
    let mut a = agent(&c);
    a.wait_pct = 100;
    let mut ag = Agent::new(a);
    reset_agent(&mut ag);
    ag.clock(true, &cmd_w(1, 0x11, 1));
    ag.clock(true, &cmd_w(2, 0x22, 1));
    assert_eq!((ag.mem.read_byte(4), ag.mem.read_byte(8)), (0x11, 0), "the first command cycle of the run is accepted, the second is not");
    reset_agent(&mut ag);
    ag.clock(true, &cmd_w(3, 0x33, 1));
    assert_eq!(ag.mem.read_byte(12), 0x33, "a new run after the reset");
    // fixed-latency read in flight
    let mut c = cfg(0);
    c.rdv = false;
    c.read_latency = 4;
    let mut ag = Agent::new(agent(&c));
    reset_agent(&mut ag);
    ag.clock(true, &AvM::default());
    ag.clock(true, &cmd_r(1, 1));
    assert!(!ag.idle());
    reset_agent(&mut ag);
    assert!(ag.idle());
    // a pending read command: maximumPendingReadTransactions 1
    let mut c = cfg(0);
    c.max_pending_reads = 1;
    let mut a = agent(&c);
    a.lat = (6, 6);
    let mut ag = Agent::new(a);
    start_agent(&mut ag);
    ag.clock(true, &cmd_r(1, 1));
    assert!(ag.sig.waitrequest, "one read pending: the Agent must stall a second one");
    reset_agent(&mut ag);
    ag.clock(true, &AvM::default());
    assert!(!ag.sig.waitrequest, "the reset dropped the read");
}

#[test]
fn agent_burstcount_pin_is_ignored_without_burst_support() {
    // a write whose (absent) burstcount pin carries 4 is one beat: the next command is a new command at its own address
    let c = cfg(0);
    let mut ag = Agent::new(agent(&c));
    start_agent(&mut ag);
    ag.clock(true, &cmd_w(2, 0x44, 4));
    ag.clock(true, &AvM::default());
    ag.clock(true, &cmd_w(9, 0x55, 4));
    assert_eq!((ag.mem.read_byte(2 * 4), ag.mem.read_byte(9 * 4)), (0x44, 0x55));
}

#[test]
fn pending_write_limit_of_one_is_a_limit() {
    // maximumPendingWriteTransactions = 1: the second write before the first response is one too many; 0 = unlimited
    let mut c = cfg(0);
    c.max_pending_writes = 1;
    let mut ck = Checker::new(c);
    reset(&mut ck);
    smp(&mut ck, &wr(0, 1), &sl(false));
    assert_eq!(count(&ck, Rule::PendingWritesExceeded), 0);
    smp(&mut ck, &wr(1, 1), &sl(false));
    assert_eq!(count(&ck, Rule::PendingWritesExceeded), 1, "{:?}", names(&ck));
    let mut c = cfg(0);
    c.max_pending_writes = 0;
    let mut ck = Checker::new(c);
    reset(&mut ck);
    for a in 0..8 {
        smp(&mut ck, &wr(a, 1), &sl(false));
    }
    assert_eq!(count(&ck, Rule::PendingWritesExceeded), 0);
}

#[test]
fn too_early_messages_state_the_distance_in_cycles() {
    let mut c = cfg(0);
    c.min_resp_latency = 3;
    let mut ck = Checker::new(c.clone());
    reset(&mut ck);
    smp(&mut ck, &rd(0, 1), &sl(false));
    smp(&mut ck, &idle(), &rdv());
    assert!(ck.violations.iter().any(|v| v.msg.starts_with("response 1 cycle(s) after the command, minimumResponseLatency is 3")), "{:?}", names(&ck));
    let mut ck = Checker::new(c);
    reset(&mut ck);
    smp(&mut ck, &wr(0, 1), &sl(false));
    smp(&mut ck, &idle(), &sl(false));
    smp(&mut ck, &idle(), &wrv());
    assert!(ck.violations.iter().any(|v| v.msg.starts_with("write response 2 cycle(s) after the last beat, minimumResponseLatency is 3")), "{:?}", names(&ck));
}

#[test]
fn the_pair_harness_watchdog_is_two_thousand_cycles() {
    use avalon::mm::harness::Pair;
    use avalon::mm::host::{AvOp, HostCfg};
    let c = cfg(0);
    let mut h = HostCfg::new(c.clone());
    h.n_ops = 0;
    h.valid_pct = 100;
    let mut a = AgentCfg::new(c);
    a.wait_pct = 100;
    let mut p = Pair::new(h, a);
    p.host.push(AvOp::Read { addr: 1, n: 1, be: 0xf, tag: 0 });
    for _ in 0..3 {
        p.step(false);
    }
    let (mut start, mut fired) = (None, None);
    for k in 0..4000u32 {
        p.step(true);
        if start.is_none() && (p.host.sig.read || p.host.sig.write) {
            start = Some(k);
        }
        if fired.is_none() && p.ck.fired(Rule::Timeout) {
            fired = Some(k);
        }
    }
    // the command is presented from the sample after `start`; the watchdog fires at the 2001st stalled sample
    assert_eq!(fired.unwrap() - start.unwrap(), 2001, "start {start:?} fired {fired:?}");
}
