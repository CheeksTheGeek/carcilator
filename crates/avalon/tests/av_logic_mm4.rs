// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Directed tests of the Avalon-MM Host (`avalon::mm::host`), part 2: the generator against a restatement of its draw order, the scoreboard lane by lane,
//! read-modify-write with fixed-latency reads in flight, the result tags, the pending limits, the allowance statistics, the pauses and the reset.

use amba::types::Rng;
use avalon::mm::agent::{Agent, AgentCfg};
use avalon::mm::harness::Pair;
use avalon::mm::host::{AvOp, Host, HostCfg};
use avalon::mm::*;

fn base(nb: usize, burst_bits: u32) -> AvmCfg {
    let mut c = AvmCfg::new(nb);
    c.burst_bits = burst_bits;
    c.wrv = true;
    c.response = true;
    c.beginburst = true;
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

fn scripted(c: &AvmCfg, ops: Vec<AvOp>) -> (Host, Agent) {
    let mut h = HostCfg::new(c.clone());
    h.n_ops = 0;
    h.valid_pct = 100;
    h.pause_pct = 0;
    let mut host = Host::new(h);
    host.keep_results = true;
    for o in ops {
        host.push(o);
    }
    (host, Agent::new(quiet(c)))
}

/// Run to the end; every cycle's command pins (before the edge) and the Agent's pins are passed to `tap`.
fn run(host: &mut Host, ag: &mut Agent, tamper: impl Fn(u64, &mut AvS), mut tap: impl FnMut(u64, &AvM, &AvS)) {
    for cyc in 0..40_000u64 {
        let rn = cyc >= 3;
        let m = host.sig.clone();
        let mut s = ag.sig.clone();
        tamper(cyc, &mut s);
        if rn {
            tap(cyc, &m, &s);
        }
        host.clock(rn, &s);
        ag.clock(rn, &m);
        if cyc >= 40 && rn && host.done() && ag.idle() {
            break;
        }
    }
    for _ in 0..6 {
        let m = host.sig.clone();
        let s = ag.sig.clone();
        host.clock(true, &s);
        ag.clock(true, &m);
    }
}

fn wr(addr: u64, nb: usize, k: u8, tag: u64) -> AvOp {
    AvOp::Write { addr, beats: vec![(vec![k; nb], (1u128 << nb) - 1)], tag }
}

fn rd(addr: u64, nb: usize, tag: u64, be: u128) -> AvOp {
    let _ = nb;
    AvOp::Read { addr, n: 1, be, tag }
}

#[test]
fn host_config_defaults_to_bursts_on_every_interface_with_a_burstcount_pin() {
    for bits in 1u32..=6 {
        assert_eq!(HostCfg::new(base(4, bits)).burst_pct, 40, "burst_bits {bits}");
    }
    assert_eq!(HostCfg::new(base(4, 0)).burst_pct, 0);
}

#[test]
fn a_host_that_was_never_reset_has_no_waitrequest_run_behind_it() {
    // allowance 1, waitrequest HIGH at the very first edge: the first command may go out (the run has not used its allowance)
    let mut c = base(4, 0);
    c.allowance = 1;
    let mut h = HostCfg::new(c.clone());
    h.valid_pct = 100;
    h.n_ops = 5;
    let mut host = Host::new(h);
    host.clock(true, &AvS { waitrequest: true, readdata: vec![0; 4], ..Default::default() });
    assert!(host.sig.read || host.sig.write);
}

#[test]
fn generated_operations_carry_tag_zero_and_every_one_is_reported() {
    for wrv in [true, false] {
        let mut c = base(4, 3);
        c.wrv = wrv;
        c.response = wrv;
        let mut h = HostCfg::new(c.clone());
        h.n_ops = 30;
        h.valid_pct = 100;
        h.pause_pct = 0;
        let mut host = Host::new(h);
        host.keep_results = true;
        let mut ag = Agent::new(quiet(&c));
        run(&mut host, &mut ag, |_, _| {}, |_, _, _| {});
        assert!(host.errors.is_empty(), "{:?}", host.errors);
        assert_eq!(host.results.len(), 30, "wrv {wrv}: one result per operation");
        assert!(host.results.iter().all(|r| r.tag == 0), "wrv {wrv}");
        assert!(host.results.iter().any(|r| !r.data.is_empty()) && host.results.iter().any(|r| r.data.is_empty()), "reads and writes");
    }
}

#[test]
fn results_of_a_write_without_write_responses_come_at_the_last_beat() {
    let mut c = base(4, 3);
    c.wrv = false;
    c.response = false;
    c.max_pending_writes = 0;
    let (mut host, mut ag) = scripted(&c, vec![wr(0x10, 4, 1, 7), AvOp::Write { addr: 0x20, beats: vec![(vec![2; 4], 0xf), (vec![3; 4], 0xf)], tag: 9 }]);
    run(&mut host, &mut ag, |_, _| {}, |_, _, _| {});
    let r: Vec<_> = host.results.iter().map(|r| (r.tag, r.resp, r.data.len())).collect();
    assert_eq!(r, vec![(7, RESP_OKAY, 0), (9, RESP_OKAY, 0)]);
}

#[test]
fn pending_write_limits_hold_for_one_and_for_unlimited() {
    // maximumPendingWriteTransactions 1 against an Agent that answers late: the monitor sees at most one pending write
    let mut c = base(4, 0);
    c.max_pending_writes = 1;
    let mut h = HostCfg::new(c.clone());
    h.n_ops = 60;
    h.write_pct = 100;
    h.valid_pct = 100;
    let mut a = quiet(&c);
    a.lat = (3, 6);
    let mut p = Pair::new(h, a);
    let rep = p.run(3, 100_000);
    assert!(rep.clean(), "{rep:?}");
    assert_eq!(p.ck.stats.writes, 60);
    // 0 = no limit: the Host does not stop issuing writes
    let mut c = base(4, 0);
    c.max_pending_writes = 0;
    let mut h = HostCfg::new(c.clone());
    h.n_ops = 60;
    h.write_pct = 100;
    h.valid_pct = 100;
    let mut a = quiet(&c);
    a.lat = (3, 6);
    let mut p = Pair::new(h, a);
    let rep = p.run(3, 100_000);
    assert!(rep.clean(), "{rep:?}");
    assert_eq!(p.ck.stats.writes, 60);
}

fn lane_errors(c: &AvmCfg, be: u128, tamper: impl Fn(&mut AvS)) -> Vec<String> {
    let (mut host, mut ag) = scripted(c, vec![AvOp::Write { addr: 0x10, beats: vec![(vec![0x77; 4], 0xf)], tag: 1 }, rd(0x10, 4, 2, be)]);
    run(&mut host, &mut ag, |_, s| {
        if s.readdatavalid {
            tamper(s)
        }
    }, |_, _, _| {});
    host.errors.clone()
}

#[test]
fn scoreboard_compares_exactly_the_enabled_lanes() {
    let c = base(4, 0);
    assert!(lane_errors(&c, 0xf, |_| {}).is_empty());
    for l in 0..4usize {
        // only lane l enabled, only lane l wrong: one report that names the lane
        let e = lane_errors(&c, 1 << l, |s| s.readdata[l] ^= 0xff);
        assert_eq!(e.len(), 1, "lane {l}: {e:?}");
        assert!(e[0].contains(&format!("lane {l} got {:#04x}, expected 0x77", 0x77 ^ 0xffu8)), "{}", e[0]);
        // lane l wrong but not enabled
        for other in 0..4usize {
            if other != l {
                assert!(lane_errors(&c, 1 << other, |s| s.readdata[l] ^= 0xff).is_empty(), "lane {l} is not enabled in {:#x}", 1 << other);
            }
        }
    }
    // several enabled lanes wrong: one report (the first lane)
    let e = lane_errors(&c, 0xf, |s| {
        s.readdata[1] ^= 1;
        s.readdata[3] ^= 1;
    });
    assert_eq!(e.len(), 1);
    assert!(e[0].contains("lane 1 "), "{}", e[0]);
    // a short readdata: the missing lane reads as 0
    let e = lane_errors(&c, 0xf, |s| s.readdata.truncate(2));
    assert_eq!(e.len(), 1);
    assert!(e[0].contains("lane 2 got 0x00, expected 0x77"), "{}", e[0]);
}

#[test]
fn read_modify_write_takes_the_value_of_its_own_read_with_other_reads_in_flight() {
    for fixed in [true, false] {
        let mut c = base(4, 0);
        c.lock = true;
        c.rdv = !fixed;
        c.read_latency = 4;
        if fixed {
            // the Agent drives fixed-latency read data only on an interface without response signals
            c.wrv = false;
            c.response = false;
            c.max_pending_writes = 0;
        }
        let k = 0x0102_0304_0506_0708u64;
        let mut ops = vec![wr(0x10, 4, 0x80, 1), wr(0x20, 4, 0x11, 2)];
        ops.push(rd(0x20, 4, 3, 0xf));
        ops.push(AvOp::Rmw { addr: 0x10, k });
        let (mut host, mut ag) = scripted(&c, ops);
        let mut a = quiet(&c);
        a.lat = (2, 2);
        ag = Agent::new(a);
        let mut cmds = Vec::new();
        run(&mut host, &mut ag, |_, _| {}, |_, m, s| {
            if (m.read || m.write) && !s.waitrequest {
                cmds.push(m.clone());
            }
        });
        assert!(host.errors.is_empty(), "{:?}", host.errors);
        let w = cmds.iter().rposition(|m| m.write).unwrap();
        assert_eq!(cmds[w].address, 0x10);
        assert_eq!(cmds[w].writedata, (0..4).map(|i| 0x80u8 ^ (k >> (8 * i)) as u8).collect::<Vec<u8>>(), "fixed-latency reads: {fixed}");
        // results: the plain read (tag 3), the RMW read (tag 0), the RMW write (tag 0)
        let tags: Vec<u64> = host.results.iter().map(|r| r.tag).collect();
        assert_eq!(tags.iter().filter(|t| **t == 3).count(), 1, "{tags:?}");
        // the RMW write has a result only where there are write responses
        assert_eq!(tags.iter().filter(|t| **t == 0).count(), if fixed { 1 } else { 2 }, "the RMW read and write carry tag 0: {tags:?}");
    }
}

#[test]
fn allowance_beats_are_the_accepted_cycles_that_met_waitrequest() {
    for allowance in [1u32, 3] {
        let mut c = base(4, 0);
        c.allowance = allowance;
        let mut h = HostCfg::new(c.clone());
        h.n_ops = 200;
        h.valid_pct = 100;
        let mut a = AgentCfg::new(c.clone());
        a.wait_pct = 60;
        let mut p = Pair::new(h, a);
        let rep = p.run(3, 200_000);
        assert!(rep.clean(), "{rep:?}");
        assert!(p.ck.stats.allowance_transfers > 20, "{:?}", p.ck.stats);
        assert_eq!(p.host.stats.allowance_beats, p.ck.stats.allowance_transfers, "allowance {allowance}");
        assert_eq!(p.host.stats.reads + p.host.stats.writes, 200);
    }
    // an interface without allowance never counts any
    let c = base(4, 0);
    let mut h = HostCfg::new(c.clone());
    h.n_ops = 100;
    let mut p = Pair::new(h, AgentCfg::new(c));
    assert!(p.run(3, 200_000).clean());
    assert_eq!(p.host.stats.allowance_beats, 0);
}

#[test]
fn paused_beats_are_the_idle_cycles_inside_a_write_burst() {
    let c = base(4, 5);
    let mut h = HostCfg::new(c.clone());
    h.n_ops = 0;
    h.valid_pct = 100;
    h.pause_pct = 50;
    let mut host = Host::new(h);
    for i in 0..4 {
        host.push(AvOp::Write { addr: 0x40 * (i + 1), beats: (0..8u8).map(|b| (vec![b + 1; 4], 0xf)).collect(), tag: 0 });
    }
    let mut ag = Agent::new(quiet(&c));
    let (mut open, mut paused) = (0u32, 0u64);
    run(&mut host, &mut ag, |_, _| {}, |_, m, s| {
        if m.write && !s.waitrequest {
            open = if open + 1 == 8 { 0 } else { open + 1 };
        } else if !m.write && open > 0 {
            paused += 1;
        }
    });
    assert!(paused > 10, "{paused}");
    assert_eq!(host.stats.paused_beats, paused);
}

#[test]
fn ignore_accept_drops_one_acceptance_and_a_command_nobody_saw_is_a_first_cycle_again() {
    for allowance in [0u32, 1] {
        let mut c = base(4, 3);
        c.allowance = allowance;
        let (mut host, _) = scripted(&c, vec![AvOp::Read { addr: 0x10, n: 2, be: 0xf, tag: 5 }]);
        let go = AvS { waitrequest: false, readdata: vec![0; 4], ..Default::default() };
        for _ in 0..3 {
            host.clock(false, &go);
        }
        host.clock(true, &go);
        assert!(host.sig.read && host.sig.beginbursttransfer);
        host.ignore_accept = true;
        host.clock(true, &go);
        assert!(!host.ignore_accept, "the hook is for one edge");
        assert_eq!(host.stats.reads, 0, "the acceptance was ignored");
        assert!(host.sig.read, "the command is presented again");
        if allowance > 0 {
            assert!(host.sig.beginbursttransfer, "a command the Agent never saw starts again");
        }
        host.clock(true, &go);
        assert_eq!(host.stats.reads, 1, "allowance {allowance}: the next acceptance counts");
        assert!(!host.sig.read);
    }
}

#[test]
fn reset_forgets_fixed_latency_reads_and_the_waitrequest_run() {
    // a fixed-latency read in flight
    let mut c = base(4, 0);
    c.rdv = false;
    c.read_latency = 5;
    let (mut host, mut ag) = scripted(&c, vec![rd(0x10, 4, 1, 0xf)]);
    for cyc in 0..8u64 {
        let m = host.sig.clone();
        let s = ag.sig.clone();
        host.clock(cyc >= 3, &s);
        ag.clock(cyc >= 3, &m);
        if host.stats.reads == 1 {
            break;
        }
    }
    assert_eq!(host.stats.reads, 1);
    assert!(!host.done(), "the read is still expected");
    host.clock(false, &ag.sig.clone());
    assert!(host.done(), "the reset dropped the expected read");
    // a waitrequest run that has used its allowance
    let mut c = base(4, 0);
    c.allowance = 2;
    let mut h = HostCfg::new(c.clone());
    h.n_ops = 20;
    h.valid_pct = 100;
    let mut host = Host::new(h);
    let high = AvS { waitrequest: true, readdata: vec![0; 4], ..Default::default() };
    for _ in 0..3 {
        host.clock(false, &high);
    }
    let mut accepted = 0;
    for _ in 0..6 {
        host.clock(true, &high);
        accepted = host.stats.reads + host.stats.writes;
    }
    assert_eq!(accepted, 2, "the allowance of the run is two commands");
    for _ in 0..3 {
        host.clock(false, &high);
    }
    for _ in 0..3 {
        host.clock(true, &high);
    }
    assert_eq!(host.stats.reads + host.stats.writes, 4, "a new run after the reset: two more commands within its allowance");
}

/// Restatement of the draw order of the generator for read-only traffic on an interface with a burstcount pin: burst draw, burst length, address,
/// write draw, byteenable, then the draw of `valid_pct`.
fn mirror(c: &AvmCfg, h: &HostCfg, ops: usize) -> Vec<(u64, u32, u128)> {
    let mut r = Rng::new(h.seed);
    let mut out = Vec::new();
    for _ in 0..ops {
        let span = h.addr_hi - h.addr_lo;
        let burst = c.burst_bits > 0 && r.pct(h.burst_pct);
        let n = if burst { 2 + r.below(u64::from(c.max_burst() - 1).max(1)) as u32 } else { 1 }.min(c.max_burst());
        let n = if c.linewrap && n > 1 { 1 << n.ilog2() } else { n };
        let mut addr = h.addr_lo + r.below(span - u64::from(c.max_burst()));
        if c.burst_boundary && n > 1 {
            addr -= addr % u64::from(c.max_burst());
        }
        let wrt = r.pct(h.write_pct);
        assert!(!wrt);
        let be = if n > 1 {
            c.be_mask()
        } else if !c.byteenable || r.pct(40) {
            c.be_mask()
        } else {
            let lo = r.below(c.data_bytes as u64) as usize;
            let len = 1 + r.below((c.data_bytes - lo) as u64) as usize;
            ((1u128 << len) - 1) << lo
        };
        let _ = r.pct(h.valid_pct);
        out.push((addr, n, be));
    }
    out
}

#[test]
fn generator_draws_in_the_documented_order() {
    for (bits, wrap, boundary) in [(1u32, false, false), (3, false, false), (4, true, false), (3, false, true), (6, true, true)] {
        let mut c = base(4, bits);
        c.linewrap = wrap;
        c.burst_boundary = boundary;
        let mut h = HostCfg::new(c.clone());
        h.write_pct = 0;
        h.burst_pct = 50;
        h.valid_pct = 100;
        h.n_ops = 40;
        h.seed = 3 + u64::from(bits);
        let want = mirror(&c, &h, 40);
        let mut host = Host::new(h);
        let mut ag = Agent::new(quiet(&c));
        let mut got = Vec::new();
        run(&mut host, &mut ag, |_, _| {}, |_, m, s| {
            if m.read && !s.waitrequest {
                got.push((m.address, m.burstcount, m.byteenable));
            }
        });
        assert!(host.errors.is_empty(), "{:?}", host.errors);
        let g: Vec<_> = got.iter().map(|x| if bits == 0 { (x.0, 1, x.2) } else { *x }).collect();
        assert_eq!(g, want, "burst_bits {bits} wrap {wrap} boundary {boundary}");
    }
}
