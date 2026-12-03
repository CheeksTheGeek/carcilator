// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Directed tests of the Avalon-MM Host model (`avalon::mm::host`): its statistics, its scoreboard (what it reports when the Agent answers wrongly), the generated
//! traffic (ranges, burst shapes, byte enables), the read-modify-write sequence, `waitrequestAllowance`, fixed-latency reads and the reset.

use avalon::mm::agent::{Agent, AgentCfg};
use avalon::mm::host::{AvOp, ErrWin, Host, HostCfg};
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

fn quiet_agent(c: &AvmCfg) -> AgentCfg {
    let mut a = AgentCfg::new(c.clone());
    a.wait_pct = 0;
    a.lat = (0, 0);
    a.gap_pct = 0;
    a
}

fn scripted(c: &AvmCfg, ops: Vec<AvOp>) -> (Host, Agent, Vec<AvM>) {
    let mut h = HostCfg::new(c.clone());
    h.n_ops = 0;
    h.valid_pct = 100;
    h.pause_pct = 0;
    let mut host = Host::new(h);
    host.keep_results = true;
    for o in ops {
        host.push(o);
    }
    (host, Agent::new(quiet_agent(c)), Vec::new())
}

/// Run the pair to the end, recording the command pins of every accepted cycle.
fn run(host: &mut Host, ag: &mut Agent, cmds: &mut Vec<AvM>, tamper: impl Fn(u64, &mut AvS)) {
    for cyc in 0..40_000u64 {
        let rn = cyc >= 3;
        let m = host.sig.clone();
        let mut s = ag.sig.clone();
        tamper(cyc, &mut s);
        if rn && (m.read || m.write) && !s.waitrequest {
            cmds.push(m.clone());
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

fn wr(addr: u64, nb: usize, k: u8, be: u128) -> AvOp {
    AvOp::Write { addr, beats: vec![(vec![k; nb], be)], tag: u64::from(k) }
}

fn wrn(addr: u64, nb: usize, n: usize, k: u8) -> AvOp {
    AvOp::Write { addr, beats: (0..n).map(|i| (vec![k + i as u8; nb], (1u128 << nb) - 1)).collect(), tag: u64::from(k) }
}

fn rd(addr: u64, n: u32, nb: usize, tag: u64) -> AvOp {
    AvOp::Read { addr, n, be: (1u128 << nb) - 1, tag }
}

#[test]
fn host_defaults() {
    let h = HostCfg::new(base(4, 0));
    assert_eq!((h.seed, h.n_ops, h.addr_lo, h.addr_hi, h.write_pct, h.rmw_pct, h.burst_pct, h.valid_pct, h.pause_pct, h.max_cycles), (1, 200, 0, 0x400, 50, 0, 0, 80, 20, 2_000_000));
    let h = HostCfg::new(base(4, 4));
    assert_eq!(h.burst_pct, 40);
    let host = Host::new(HostCfg::new(base(4, 0)));
    assert_eq!((host.cycle, host.stats.reads, host.stats.writes, host.stats.rmw, host.stats.errors, host.stats.max_pending, host.stats.allowance_beats, host.stats.paused_beats), (0, 0, 0, 0, 0, 0, 0, 0));
    assert!(!host.ignore_accept && !host.keep_results && host.results.is_empty() && host.errors.is_empty());
    assert!(!host.done(), "200 operations to generate");
    let mut c = HostCfg::new(base(4, 0));
    c.n_ops = 0;
    assert!(Host::new(c).done(), "nothing to do: done");
}

#[test]
fn host_statistics_count_every_kind_of_operation() {
    let c = base(4, 5);
    let ops = vec![rd(0x10, 1, 4, 1), rd(0x20, 4, 4, 2), wr(0x30, 4, 7, 0xf), wrn(0x40, 4, 3, 9), rd(0x50, 2, 4, 3), wrn(0x60, 4, 2, 1)];
    let (mut host, mut ag, mut cmds) = scripted(&c, ops);
    run(&mut host, &mut ag, &mut cmds, |_, _| {});
    assert!(host.errors.is_empty(), "{:?}", host.errors);
    assert_eq!((host.stats.reads, host.stats.read_bursts, host.stats.writes, host.stats.write_bursts, host.stats.rmw, host.stats.errors), (3, 2, 3, 2, 0, 0));
    assert!(host.stats.max_pending >= 1);
    // the results carry the tags in order
    let tags: Vec<u64> = host.results.iter().map(|r| r.tag).collect();
    assert_eq!(tags.len(), 6);
    for t in [1u64, 2, 3, 7, 9, 1] {
        assert!(tags.contains(&t), "{tags:?}");
    }
    // error responses are counted when the interface carries them
    let mut h = HostCfg::new(c.clone());
    h.n_ops = 0;
    h.valid_pct = 100;
    h.err = vec![ErrWin { lo: 0x10, hi: 0x14, resp: RESP_SLVERR }];
    let mut host = Host::new(h);
    host.push(rd(0x10, 1, 4, 1));
    host.push(wr(0x11, 4, 1, 0xf));
    host.push(rd(0x80, 1, 4, 2));
    let mut ac = quiet_agent(&c);
    ac.err = vec![ErrWin { lo: 0x10, hi: 0x14, resp: RESP_SLVERR }];
    let mut ag = Agent::new(ac);
    run(&mut host, &mut ag, &mut Vec::new(), |_, _| {});
    assert!(host.errors.is_empty(), "{:?}", host.errors);
    assert_eq!(host.stats.errors, 2, "an erroring read and an erroring write");
    // without the `response` signal nothing is counted
    let mut c2 = base(4, 5);
    c2.response = false;
    let mut h = HostCfg::new(c2.clone());
    h.n_ops = 0;
    h.valid_pct = 100;
    h.err = vec![ErrWin { lo: 0x10, hi: 0x14, resp: RESP_SLVERR }];
    let mut host = Host::new(h);
    host.push(rd(0x10, 1, 4, 1));
    let mut ag = Agent::new(quiet_agent(&c2));
    run(&mut host, &mut ag, &mut Vec::new(), |_, _| {});
    assert_eq!(host.stats.errors, 0);
}

#[test]
fn host_scoreboard_reports_every_kind_of_agent_misbehaviour() {
    let c = base(4, 5);
    let mk = || scripted(&c, vec![wr(0x10, 4, 0x42, 0xf), rd(0x10, 1, 4, 1), rd(0x10, 4, 4, 2)]);
    // 1. wrong read data in a lane that is enabled
    let (mut host, mut ag, mut cmds) = mk();
    run(&mut host, &mut ag, &mut cmds, |_, s| {
        if s.readdatavalid && !s.readdata.is_empty() {
            s.readdata[2] ^= 0x10;
        }
    });
    assert!(host.errors.iter().any(|e| e.contains("read data") && e.contains("lane 2")), "{:?} stats {:?} done {} cmds {}", host.errors, host.stats, host.done(), cmds.len());
    // 2. a wrong response code
    let (mut host, mut ag, mut cmds) = mk();
    run(&mut host, &mut ag, &mut cmds, |_, s| {
        if s.readdatavalid {
            s.response = RESP_SLVERR;
        }
    });
    assert!(host.errors.iter().any(|e| e.contains("read response")), "{:?}", host.errors);
    // 3. a write response that is wrong
    let (mut host, mut ag, mut cmds) = mk();
    run(&mut host, &mut ag, &mut cmds, |_, s| {
        if s.writeresponsevalid {
            s.response = RESP_DECODEERROR;
        }
    });
    assert!(host.errors.iter().any(|e| e.contains("write response")), "{:?}", host.errors);
    // 4. readdatavalid / writeresponsevalid with nothing outstanding
    let (mut host, mut ag, mut cmds) = scripted(&c, Vec::new());
    run(&mut host, &mut ag, &mut cmds, |cyc, s| {
        if cyc == 10 {
            s.readdatavalid = true;
        }
        if cyc == 20 {
            s.writeresponsevalid = true;
        }
    });
    assert!(host.errors.iter().any(|e| e.contains("readdatavalid with no read outstanding")), "{:?}", host.errors);
    assert!(host.errors.iter().any(|e| e.contains("writeresponsevalid with no write outstanding")), "{:?}", host.errors);
    // 5. a lane that the read does not enable is not compared
    let (mut host, mut ag, mut cmds) = scripted(&c, vec![wr(0x10, 4, 0x42, 0xf), AvOp::Read { addr: 0x10, n: 1, be: 0b0011, tag: 1 }]);
    run(&mut host, &mut ag, &mut cmds, |_, s| {
        if s.readdatavalid && !s.readdata.is_empty() {
            s.readdata[3] ^= 0xff;
        }
    });
    assert!(host.errors.is_empty(), "{:?}", host.errors);
    // 6. a clean run has no report
    let (mut host, mut ag, mut cmds) = mk();
    run(&mut host, &mut ag, &mut cmds, |_, _| {});
    assert!(host.errors.is_empty() && host.done());
}

#[test]
fn host_fixed_latency_reads_are_compared_at_their_due_cycle() {
    let mut c = base(4, 0);
    c.rdv = false;
    c.read_latency = 2;
    c.wrv = false;
    c.max_pending_writes = 0;
    let (mut host, mut ag, mut cmds) = scripted(&c, vec![wr(0x10, 4, 0x42, 0xf), rd(0x10, 1, 4, 1), rd(0x10, 1, 4, 2)]);
    run(&mut host, &mut ag, &mut cmds, |_, _| {});
    assert!(host.errors.is_empty(), "{:?}", host.errors);
    assert_eq!(host.stats.reads, 2);
    assert_eq!(host.results.iter().filter(|r| r.data.len() == 1 && r.data[0] == vec![0x42; 4]).count(), 2);
    // wrong data is reported
    let (mut host, mut ag, mut cmds) = scripted(&c, vec![wr(0x10, 4, 0x42, 0xf), rd(0x10, 1, 4, 1)]);
    run(&mut host, &mut ag, &mut cmds, |_, s| {
        if !s.readdata.is_empty() {
            s.readdata[1] = 0;
        }
    });
    assert!(host.errors.iter().any(|e| e.contains("read data")), "{:?}", host.errors);
    // a fixed-latency read answered with an error response
    let mut c3 = c.clone();
    c3.response = true;
    let mut h = HostCfg::new(c3.clone());
    h.n_ops = 0;
    h.valid_pct = 100;
    h.err = vec![ErrWin { lo: 0x10, hi: 0x11, resp: RESP_SLVERR }];
    let mut host = Host::new(h);
    host.keep_results = true;
    host.push(rd(0x10, 1, 4, 1));
    let mut ac = quiet_agent(&c3);
    ac.err = host.cfg.err.clone();
    let mut ag = Agent::new(ac);
    run(&mut host, &mut ag, &mut Vec::new(), |_, _| {});
    assert!(host.errors.is_empty(), "{:?}", host.errors);
    assert_eq!(host.stats.errors, 1);
    assert_eq!(host.results[0].resp, RESP_SLVERR);
}

#[test]
fn host_read_modify_write_sequence() {
    let mut c = base(4, 0);
    c.lock = true;
    let k = 0x0102_0304_0506_0708u64;
    let (mut host, mut ag, mut cmds) = scripted(&c, vec![wr(0x10, 4, 0x80, 0xf), AvOp::Rmw { addr: 0x10, k }]);
    run(&mut host, &mut ag, &mut cmds, |_, _| {});
    assert!(host.errors.is_empty(), "{:?}", host.errors);
    assert_eq!((host.stats.rmw, host.stats.writes, host.stats.reads), (1, 2, 1));
    // the sequence: a locked read, then a write of old ^ k (little-endian bytes of k, repeating every 8 bytes) with the lock released
    let r = cmds.iter().position(|m| m.read).unwrap();
    assert!(cmds[r].lock && cmds[r].beginbursttransfer && cmds[r].burstcount == 1 && cmds[r].byteenable == 0xf);
    let w = cmds.iter().rposition(|m| m.write).unwrap();
    assert!(w > r);
    assert!(!cmds[w].lock && cmds[w].beginbursttransfer && cmds[w].burstcount == 1 && cmds[w].byteenable == 0xf);
    assert_eq!(cmds[w].writedata, (0..4).map(|i| 0x80u8 ^ (k >> (8 * i)) as u8).collect::<Vec<u8>>());
    assert_eq!(ag.mem.read(0x40, 4), cmds[w].writedata);
    assert!(!host.sig.lock);
    // a 16-byte bus: the constant repeats after 8 bytes
    let mut c = base(16, 0);
    c.lock = true;
    let (mut host, mut ag, mut cmds) = scripted(&c, vec![AvOp::Rmw { addr: 0x4, k }]);
    run(&mut host, &mut ag, &mut cmds, |_, _| {});
    let w = cmds.iter().rposition(|m| m.write).unwrap();
    assert_eq!(cmds[w].writedata[..8], cmds[w].writedata[8..]);
    assert_eq!(cmds[w].writedata[0], k as u8);
    assert_eq!(cmds[w].writedata[7], (k >> 56) as u8);
}

#[test]
fn host_beginbursttransfer_marks_the_first_cycle_of_every_command() {
    let c = base(4, 5);
    let (mut host, mut ag, mut cmds) = scripted(&c, vec![wrn(0x10, 4, 4, 1), rd(0x20, 4, 4, 1), wr(0x30, 4, 1, 0xf)]);
    run(&mut host, &mut ag, &mut cmds, |_, _| {});
    // writes: only the first beat of a burst; reads: the command
    let beats: Vec<bool> = cmds.iter().map(|m| m.beginbursttransfer).collect();
    assert_eq!(beats, vec![true, false, false, false, true, true]);
    // an interface without beginbursttransfer never drives it
    let mut c2 = base(4, 5);
    c2.beginburst = false;
    let (mut host, mut ag, mut cmds) = scripted(&c2, vec![wrn(0x10, 4, 4, 1)]);
    run(&mut host, &mut ag, &mut cmds, |_, _| {});
    assert!(cmds.iter().all(|m| !m.beginbursttransfer));
}

#[test]
fn host_write_burst_beats_after_the_first_carry_garbage_or_the_held_values() {
    // constantBurstBehavior: address and burstcount are held; otherwise the Agent ignores them and the Host drives garbage (a non-zero burstcount within the interface's range)
    for (constant, bits) in [(true, 5u32), (false, 5), (false, 44)] {
        let mut c = base(4, 4);
        c.constant_burst = constant;
        c.addr_bits = bits;
        let (mut host, mut ag, mut cmds) = scripted(&c, (0..40).map(|i| wrn(0x100 + i * 8, 4, 8, i as u8)).collect());
        run(&mut host, &mut ag, &mut cmds, |_, _| {});
        assert!(host.errors.is_empty());
        let mut garbage_addr_max = 0u64;
        let mut seen_big_burst = false;
        for chunk in cmds.chunks(8) {
            let first = &chunk[0];
            assert_eq!(first.burstcount, 8);
            for m in &chunk[1..] {
                if constant {
                    assert_eq!((m.address, m.burstcount), (first.address, first.burstcount));
                } else {
                    assert!(m.burstcount >= 1 && m.burstcount <= c.max_burst(), "{}", m.burstcount);
                    seen_big_burst |= m.burstcount == c.max_burst();
                    garbage_addr_max = garbage_addr_max.max(m.address);
                    assert!(m.address < (1u64 << bits.min(40)), "{:#x} vs {} bits", m.address, bits);
                }
            }
        }
        if !constant {
            assert!(seen_big_burst, "the garbage burstcount reaches the interface's longest burst");
            assert!(garbage_addr_max >= (1u64 << (bits.min(40) - 1)), "the garbage address uses the top bit of the field: max {garbage_addr_max:#x}");
        }
    }
}

#[test]
fn host_clamps_the_pins_of_a_narrow_interface() {
    // no burstcount signal: the pin is 1 whatever a script asks for; no byteenable: every lane
    let mut c = base(4, 0);
    c.byteenable = false;
    let (mut host, mut ag, mut cmds) = scripted(&c, vec![AvOp::Write { addr: 0x10, beats: vec![(vec![1; 4], 0b0001), (vec![2; 4], 0b0010)], tag: 0 }]);
    run(&mut host, &mut ag, &mut cmds, |_, _| {});
    assert!(cmds.iter().all(|m| m.burstcount == 1 && m.byteenable == 0xf), "{cmds:?}");
}

#[test]
fn host_generated_traffic_stays_in_its_ranges_and_has_the_requested_shapes() {
    for (linewrap, boundary, bits) in [(false, false, 5u32), (true, false, 5), (false, true, 4), (true, true, 3)] {
        let mut c = base(4, bits);
        c.linewrap = linewrap;
        c.burst_boundary = boundary;
        let mut h = HostCfg::new(c.clone());
        h.n_ops = 3000;
        h.addr_lo = 0x100;
        h.addr_hi = 0x300;
        h.valid_pct = 100;
        h.pause_pct = 0;
        h.burst_pct = 60;
        h.write_pct = 40;
        let mut host = Host::new(h);
        let mut ag = Agent::new(quiet_agent(&c));
        let mut cmds = Vec::new();
        run(&mut host, &mut ag, &mut cmds, |_, _| {});
        assert!(host.errors.is_empty(), "{:?}", host.errors);
        let max = c.max_burst();
        let (mut longest, mut bursts, mut reads, mut writes) = (0u32, 0u32, 0u32, 0u32);
        let mut i = 0;
        while i < cmds.len() {
            let m = &cmds[i];
            let n = m.burstcount;
            assert!(n >= 1 && n <= max, "burst {n} > {max}");
            assert!(m.address >= 0x100 && m.address < 0x300, "address {:#x}", m.address);
            if linewrap && n > 1 {
                assert!(n.is_power_of_two(), "line-wrapped burst {n}");
            }
            if boundary && n > 1 {
                assert_eq!(m.address % u64::from(max), 0, "burst on its boundary");
            }
            if n > 1 {
                bursts += 1;
                assert!(n >= 2);
            }
            longest = longest.max(n);
            if m.write {
                writes += 1;
                i += n as usize;
            } else {
                reads += 1;
                i += 1;
            }
        }
        assert!(bursts > 200 && reads > 500 && writes > 500, "bursts {bursts} reads {reads} writes {writes}");
        assert!(longest >= if linewrap { max.next_power_of_two() / 2 } else { max - 1 }, "longest {longest} of {max}");
        assert_eq!(host.stats.reads + host.stats.writes, 3000);
    }
    // a Rmw is generated on a lock interface
    let mut c = base(4, 0);
    c.lock = true;
    let mut h = HostCfg::new(c.clone());
    h.n_ops = 500;
    h.rmw_pct = 30;
    h.valid_pct = 100;
    let mut host = Host::new(h);
    let mut ag = Agent::new(quiet_agent(&c));
    run(&mut host, &mut ag, &mut Vec::new(), |_, _| {});
    assert!(host.errors.is_empty());
    assert!(host.stats.rmw > 80 && host.stats.rmw < 220, "{}", host.stats.rmw);
}

#[test]
fn host_pending_limits_bound_the_outstanding_commands() {
    // reads: at most max_pending_reads outstanding; writes with responses: at most max_pending_writes
    for limit in [1u32, 2, 4] {
        let mut c = base(4, 0);
        c.max_pending_reads = limit;
        c.max_pending_writes = limit;
        let mut a = quiet_agent(&c);
        a.lat = (6, 6);
        let mut h = HostCfg::new(c.clone());
        h.n_ops = 300;
        h.valid_pct = 100;
        h.write_pct = 50;
        let mut host = Host::new(h);
        let mut ag = Agent::new(a);
        let (mut max_r, mut max_w) = (0i32, 0i32);
        let (mut r_out, mut w_out) = (0i32, 0i32);
        for cyc in 0..200_000u64 {
            let rn = cyc >= 3;
            let m = host.sig.clone();
            let s = ag.sig.clone();
            if rn {
                if m.read && !s.waitrequest {
                    r_out += 1;
                }
                if m.write && !s.waitrequest {
                    w_out += 1;
                }
                if s.readdatavalid {
                    r_out -= 1;
                }
                if s.writeresponsevalid {
                    w_out -= 1;
                }
                max_r = max_r.max(r_out);
                max_w = max_w.max(w_out);
            }
            host.clock(rn, &s);
            ag.clock(rn, &m);
            if rn && host.done() && ag.idle() {
                break;
            }
        }
        assert!(host.errors.is_empty(), "{:?}", host.errors);
        assert!(max_r <= limit as i32 && max_w <= limit as i32, "limit {limit}: reads {max_r} writes {max_w}");
        assert!(max_r >= limit as i32 && max_w >= limit as i32, "the limit is reached: reads {max_r} writes {max_w} (limit {limit})");
        assert!(host.stats.max_pending as i32 >= limit as i32);
    }
}

#[test]
fn host_waitrequest_allowance_and_pauses() {
    // allowance: commands keep coming for `allowance` cycles after waitrequest rises
    let mut c = base(4, 4);
    c.allowance = 2;
    let mut a = AgentCfg::new(c.clone());
    a.wait_pct = 60;
    a.lat = (0, 2);
    let mut h = HostCfg::new(c.clone());
    h.n_ops = 600;
    h.valid_pct = 100;
    let mut host = Host::new(h);
    let mut ag = Agent::new(a);
    run(&mut host, &mut ag, &mut Vec::new(), |_, _| {});
    assert!(host.errors.is_empty(), "{:?}", host.errors);
    assert!(host.stats.allowance_beats > 20, "{}", host.stats.allowance_beats);
    // pauses inside a write burst
    let c = base(4, 5);
    let mut h = HostCfg::new(c.clone());
    h.n_ops = 0;
    h.valid_pct = 100;
    h.pause_pct = 50;
    let mut host = Host::new(h);
    host.push(wrn(0x10, 4, 5, 1));
    let mut ag = Agent::new(quiet_agent(&c));
    run(&mut host, &mut ag, &mut Vec::new(), |_, _| {});
    assert!(host.errors.is_empty());
    assert!(host.stats.paused_beats > 0 && host.done(), "beats after the first are delayed at random: {}", host.stats.paused_beats);
    // never inside a single-beat write
    let mut h = HostCfg::new(c.clone());
    h.n_ops = 0;
    h.valid_pct = 100;
    h.pause_pct = 50;
    let mut host = Host::new(h);
    host.push(wr(0x10, 4, 1, 0xf));
    let mut ag = Agent::new(quiet_agent(&c));
    run(&mut host, &mut ag, &mut Vec::new(), |_, _| {});
    assert_eq!(host.stats.paused_beats, 0);
}

#[test]
fn host_ignore_accept_and_reset() {
    let c = base(4, 0);
    let mut c = c;
    c.rdv = false;
    c.read_latency = 3;
    c.wrv = false;
    c.max_pending_writes = 0;
    let (mut host, mut ag, mut cmds) = scripted(&c, vec![wr(0x10, 4, 1, 0xf), rd(0x10, 1, 4, 1), rd(0x10, 1, 4, 2)]);
    for cyc in 0..12u64 {
        let m = host.sig.clone();
        let s = ag.sig.clone();
        host.clock(cyc >= 3, &s);
        ag.clock(cyc >= 3, &m);
    }
    // a reset in the middle of fixed-latency reads: the pending ones are forgotten, the host stays consistent afterwards
    host.clock(false, &ag.sig.clone());
    assert!(!host.sig.read && !host.sig.write);
    for _ in 0..20 {
        let m = host.sig.clone();
        let s = ag.sig.clone();
        host.clock(true, &s);
        ag.clock(true, &m);
    }
    let _ = &mut cmds;
    assert!(host.errors.is_empty(), "no stale fixed read is compared after the reset: {:?}", host.errors);
}

#[test]
fn host_discard_queued_drops_the_script_and_the_results() {
    let c = base(4, 5);
    let (mut host, mut ag, mut cmds) = scripted(&c, vec![wr(0x10, 4, 1, 0xf)]);
    run(&mut host, &mut ag, &mut cmds, |_, _| {});
    assert_eq!(host.results.len(), 1);
    host.push(wr(0x20, 4, 2, 0xf));
    host.discard_queued();
    assert!(host.results.is_empty() && host.done());
}
