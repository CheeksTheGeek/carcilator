// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Directed tests of the Avalon-MM monitor (`avalon::mm::check`) beyond the rule tests: its statistics against traffic whose counts are known from the script,
//! the SYS-1 watchdog boundary, and that a reset clears everything it tracks.

use avalon::mm::check::Checker;
use avalon::mm::harness::Pair;
use avalon::mm::host::{AvOp, ErrWin, HostCfg};
use avalon::mm::agent::AgentCfg;
use avalon::mm::*;

fn base(nb: usize, burst_bits: u32) -> AvmCfg {
    let mut c = AvmCfg::new(nb);
    c.burst_bits = burst_bits;
    c.wrv = true;
    c.response = true;
    c.beginburst = true;
    c.lock = true;
    c.max_pending_reads = 4;
    c.max_pending_writes = 3;
    c
}

fn quiet(c: &AvmCfg) -> AgentCfg {
    let mut a = AgentCfg::new(c.clone());
    a.wait_pct = 0;
    a.lat = (0, 0);
    a.gap_pct = 0;
    a
}

fn w(addr: u64, n: usize, k: u8) -> AvOp {
    AvOp::Write { addr, beats: (0..n).map(|i| (vec![k + i as u8; 4], 0xf)).collect(), tag: 0 }
}

fn r(addr: u64, n: u32) -> AvOp {
    AvOp::Read { addr, n, be: 0xf, tag: 0 }
}

#[test]
fn monitor_statistics_follow_the_traffic() {
    let c = base(4, 5);
    let mut h = HostCfg::new(c.clone());
    h.n_ops = 0;
    h.valid_pct = 100;
    h.pause_pct = 0;
    h.err = vec![ErrWin { lo: 0x80, hi: 0x90, resp: RESP_SLVERR }];
    let mut a = quiet(&c);
    a.err = h.err.clone();
    let mut p = Pair::new(h, a);
    // 3 reads (1, 4, 2 beats; one of them an error), 3 writes (1, 3, 2 beats; one an error), one read-modify-write (a locked read, a write)
    for op in [r(0x10, 1), r(0x20, 4), r(0x80, 2), w(0x30, 1, 1), w(0x40, 3, 5), w(0x88, 2, 9), AvOp::Rmw { addr: 0x50, k: 3 }] {
        p.host.push(op);
    }
    let rep = p.run(3, 20_000);
    assert!(rep.clean(), "{rep:?}");
    let s = &p.ck.stats;
    assert_eq!((s.reads, s.writes), (4, 4), "{s:?}");
    assert_eq!((s.read_beats, s.write_beats), (1 + 4 + 2 + 1, 1 + 3 + 2 + 1), "{s:?}");
    assert_eq!(s.bursts, 4, "R4, R2, W3, W2: {s:?}");
    assert_eq!(s.write_responses, 4, "{s:?}");
    assert_eq!(s.errors, 3, "the 2-beat read, the 2-beat write ... counted per erroring response beat / response: {s:?}");
    assert_eq!(s.locked_cmds, 1, "the locked read of the RMW: {s:?}");
    assert_eq!(s.samples, p.cycles, "one sample per cycle");
    assert_eq!((s.wait_cycles, s.allowance_transfers), (0, 0));
}

#[test]
fn monitor_counts_wait_cycles_and_allowance_transfers() {
    let mut c = base(4, 0);
    c.allowance = 2;
    c.lock = false;
    let mut h = HostCfg::new(c.clone());
    h.n_ops = 400;
    h.valid_pct = 100;
    let mut a = AgentCfg::new(c.clone());
    a.wait_pct = 50;
    let mut p = Pair::new(h, a);
    let rep = p.run(3, 100_000);
    assert!(rep.clean(), "{rep:?}");
    let s = &p.ck.stats;
    assert!(s.wait_cycles > 100 && s.allowance_transfers > 30, "{s:?}");
    assert_eq!(s.reads + s.writes, 400);
}

#[test]
fn monitor_watchdog_fires_at_exactly_the_timeout() {
    for timeout in [5u32, 20] {
        let mut c = base(4, 0);
        c.timeout = timeout;
        let mut ck = Checker::new(c.clone());
        let idle_s = AvS { waitrequest: true, readdata: vec![0; 4], ..Default::default() };
        let m = AvM { read: true, address: 0, burstcount: 1, byteenable: 0xf, ..Default::default() };
        // reset, then a command held with waitrequest HIGH for ever
        for _ in 0..3 {
            ck.sample(false, &AvM::default(), &idle_s, &AvXf::default());
        }
        let mut first = None;
        for k in 0..100u32 {
            ck.sample(true, &m, &idle_s, &AvXf::default());
            if first.is_none() && ck.violations.iter().any(|v| v.to_string().contains("SYS-1")) {
                first = Some(k);
            }
        }
        // the command is accepted-or-waited from sample 0 on: the (timeout + 1)-th stalled cycle raises SYS-1
        assert_eq!(first, Some(timeout), "timeout {timeout}");
        assert_eq!(ck.violations.iter().filter(|v| v.to_string().contains("SYS-1")).count(), 1, "reported once");
    }
    // timeout 0 = off
    let c = base(4, 0);
    let mut ck = Checker::new(c.clone());
    let s = AvS { waitrequest: true, readdata: vec![0; 4], ..Default::default() };
    let m = AvM { read: true, address: 0, burstcount: 1, byteenable: 0xf, ..Default::default() };
    for _ in 0..3 {
        ck.sample(false, &AvM::default(), &s, &AvXf::default());
    }
    for _ in 0..100 {
        ck.sample(true, &m, &s, &AvXf::default());
    }
    assert!(!ck.violations.iter().any(|v| v.to_string().contains("SYS-1")));
}

#[test]
fn monitor_reset_forgets_everything_it_tracked() {
    let c = base(4, 5);
    let s0 = AvS { waitrequest: false, readdata: vec![0; 4], ..Default::default() };
    let x = AvXf::default();
    // outstanding read, half a write burst, a held command, an open lock: then reset, then an idle bus must end without any hygiene / protocol report
    let mut ck = Checker::new(c.clone());
    for _ in 0..3 {
        ck.sample(false, &AvM::default(), &s0, &x);
    }
    let rd = AvM { read: true, address: 1, burstcount: 4, byteenable: 0xf, lock: true, ..Default::default() };
    ck.sample(true, &rd, &s0, &x);
    let wr = AvM { write: true, address: 2, burstcount: 4, byteenable: 0xf, writedata: vec![1; 4], ..Default::default() };
    ck.sample(true, &wr, &s0, &x);
    ck.sample(true, &AvM { write: true, writedata: vec![2; 4], byteenable: 0xf, burstcount: 4, address: 2, ..Default::default() }, &AvS { waitrequest: true, readdata: vec![0; 4], ..Default::default() }, &x);
    let n_before = ck.violations.len();
    for _ in 0..3 {
        ck.sample(false, &AvM::default(), &s0, &x);
    }
    for _ in 0..20 {
        ck.sample(true, &AvM::default(), &s0, &x);
    }
    ck.finish();
    assert_eq!(ck.violations.len(), n_before, "a reset cleared the pending read, write beats, held command, lock and the stall counter: {:?}", ck.violations.iter().skip(n_before).map(|v| v.to_string()).collect::<Vec<_>>());
    // after the reset a clean write burst and read are accepted without a report
    let beat = |k: u8, first: bool| AvM { write: true, address: if first { 0x20 } else { 0 }, burstcount: if first { 2 } else { 1 }, byteenable: 0xf, writedata: vec![k; 4], beginbursttransfer: first, ..Default::default() };
    ck.sample(true, &beat(1, true), &s0, &x);
    ck.sample(true, &beat(2, false), &s0, &x);
    for _ in 0..4 {
        ck.sample(true, &AvM::default(), &AvS { writeresponsevalid: true, readdata: vec![0; 4], ..Default::default() }, &x);
        break;
    }
    ck.finish();
    assert_eq!(ck.violations.len(), n_before, "{:?}", ck.violations.iter().skip(n_before).map(|v| v.to_string()).collect::<Vec<_>>());
    assert_eq!(ck.stats.writes, 1, "only the clean burst completed");
}
