// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Directed tests of the Avalon-MM Agent model, the interface helpers (`AvmCfg`) and the pair harness (`avalon::mm::harness`).

use avalon::mm::agent::{Agent, AgentCfg};
use avalon::mm::harness::{Pair, Report};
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

fn cmd_read(addr: u64, n: u32) -> AvM {
    AvM { read: true, address: addr, burstcount: n, byteenable: 0xf, ..Default::default() }
}

fn cmd_write(addr: u64, v: u8, n: u32) -> AvM {
    AvM { write: true, address: addr, burstcount: n, byteenable: 0xf, writedata: vec![v; 4], ..Default::default() }
}

fn started(c: &AvmCfg, a: AgentCfg) -> Agent {
    let _ = c;
    let mut ag = Agent::new(a);
    for _ in 0..3 {
        ag.clock(false, &AvM::default());
    }
    ag.clock(true, &AvM::default());
    ag
}

#[test]
fn agent_response_latency_is_exact() {
    for lat in 0u32..4 {
        let c = base(4, 0);
        let mut a = quiet_agent(&c);
        a.lat = (lat, lat);
        for kind in 0..2 {
            let mut ag = started(&c, a.clone());
            let m = if kind == 0 { cmd_read(0x10, 1) } else { cmd_write(0x10, 7, 1) };
            assert!(!ag.sig.waitrequest);
            ag.clock(true, &m);
            let mut seen = None;
            for t in 1..40u32 {
                if (kind == 0 && ag.sig.readdatavalid) || (kind == 1 && ag.sig.writeresponsevalid) {
                    seen = Some(t);
                    break;
                }
                ag.clock(true, &AvM::default());
            }
            let t = seen.expect("a response");
            let first = lat + 1;
            assert_eq!(t, first, "kind {kind} latency {lat}");
        }
    }
}

#[test]
fn agent_waitrequest_allowance_accepts_exactly_that_many_commands() {
    for allowance in [1u32, 2, 3] {
        let mut c = base(4, 0);
        c.allowance = allowance;
        let mut a = quiet_agent(&c);
        a.wait_pct = 100;
        let mut ag = started(&c, a);
        for i in 0..10u64 {
            ag.clock(true, &cmd_write(i, 0x11, 1));
        }
        let stored = (0..10u64).filter(|&i| ag.mem.read_byte(i * 4) == 0x11).count();
        assert_eq!(stored as u32, allowance, "allowance {allowance}");
    }
}

#[test]
fn agent_burstcount_handling_and_pending_limit() {
    // burst_bits 0: the pin is ignored, one beat
    let c = base(4, 0);
    let mut ag = started(&c, quiet_agent(&c));
    ag.clock(true, &cmd_read(0x10, 4));
    let mut got = 0;
    for _ in 0..20 {
        got += usize::from(ag.sig.readdatavalid);
        ag.clock(true, &AvM::default());
    }
    assert_eq!(got, 1);
    // burst_bits 3: burstcount 0 (illegal) is one beat, 1 is one, 4 is four
    for (bc, want) in [(0u32, 1usize), (1, 1), (4, 4)] {
        let c = base(4, 3);
        let mut ag = started(&c, quiet_agent(&c));
        ag.clock(true, &cmd_read(0x10, bc));
        let mut got = 0;
        for _ in 0..30 {
            got += usize::from(ag.sig.readdatavalid);
            ag.clock(true, &AvM::default());
        }
        assert_eq!(got, want, "read burstcount {bc}");
        let mut ag = started(&c, quiet_agent(&c));
        let beats = bc.max(1);
        for k in 0..beats {
            ag.clock(true, &cmd_write(0x20 + u64::from(k), 5, if k == 0 { bc } else { 1 }));
        }
        let mut resp = 0;
        for _ in 0..30 {
            resp += usize::from(ag.sig.writeresponsevalid);
            ag.clock(true, &AvM::default());
        }
        assert_eq!(resp, 1, "write burstcount {bc}");
        assert_eq!(ag.mem.read_byte((0x20 + u64::from(beats) - 1) * 4), 5, "the last beat of the burst is stored at the next word");
    }
    // max_pending_reads 0 behaves as 1: reads are still served
    let c = base(4, 0);
    let mut c0 = c.clone();
    c0.max_pending_reads = 0;
    let mut h = HostCfg::new(c.clone());
    h.n_ops = 30;
    h.write_pct = 0;
    h.valid_pct = 100;
    let mut p = Pair::new(h, quiet_agent(&c0));
    let r = p.run(3, 20_000);
    assert!(r.finished && r.scoreboard.is_empty(), "{r:?}");
}

#[test]
fn agent_idle_and_reset() {
    let c = base(4, 3);
    for stage in 0..4 {
        let mut a = quiet_agent(&c);
        a.lat = (5, 5);
        let mut ag = started(&c, a);
        assert!(ag.idle());
        match stage {
            0 => ag.clock(true, &cmd_read(0x10, 4)),
            1 => ag.clock(true, &cmd_write(0x10, 1, 4)),
            2 => ag.clock(true, &cmd_write(0x10, 1, 1)),
            _ => {
                ag.clock(true, &cmd_read(0x10, 1));
                for _ in 0..3 {
                    ag.clock(true, &AvM::default());
                }
            }
        }
        assert!(!ag.idle(), "stage {stage}");
        ag.clock(false, &AvM::default());
        assert!(ag.idle(), "stage {stage}");
        assert!(ag.sig.waitrequest && !ag.sig.readdatavalid && !ag.sig.writeresponsevalid);
        let mut stale = 0;
        for _ in 0..30 {
            ag.clock(true, &AvM::default());
            stale += usize::from(ag.sig.readdatavalid || ag.sig.writeresponsevalid);
        }
        assert_eq!(stale, 0, "stage {stage}: a response of the interrupted command appeared");
        let mut got = 0;
        let mut sent = false;
        for _ in 0..60 {
            let cmd = if !sent && !ag.sig.waitrequest {
                sent = true;
                cmd_read(0x10, 1)
            } else {
                AvM::default()
            };
            ag.clock(true, &cmd);
            got += usize::from(ag.sig.readdatavalid);
        }
        assert_eq!(got, 1, "stage {stage}");
    }
}

#[test]
fn agent_write_response_codes_follow_the_error_windows() {
    let c = base(4, 0);
    let mut h = HostCfg::new(c.clone());
    h.n_ops = 0;
    h.valid_pct = 100;
    h.err = vec![ErrWin { lo: 0x10, hi: 0x30, resp: RESP_DECODEERROR }];
    let mut host = Host::new(h);
    for i in 0..40u64 {
        host.push(AvOp::Write { addr: 0x10 + (i % 24), beats: vec![(vec![i as u8; 4], 0xf)], tag: 0 });
    }
    let mut ac = quiet_agent(&c);
    ac.err = host.cfg.err.clone();
    let mut ag = Agent::new(ac);
    for cyc in 0..20_000u64 {
        let rn = cyc >= 3;
        let m = host.sig.clone();
        let s = ag.sig.clone();
        host.clock(rn, &s);
        ag.clock(rn, &m);
        if cyc > 40 && host.done() && ag.idle() {
            break;
        }
    }
    assert!(host.errors.is_empty(), "{:?}", host.errors);
    assert_eq!(host.stats.errors, 40, "every write is inside the window and answered with its error code");
}

#[test]
fn interface_helpers() {
    let mut c = AvmCfg::new(4);
    assert_eq!((c.read_latency, c.max_pending_writes, c.max_pending_reads, c.min_resp_latency), (1, 0, 4, 1));
    c.linewrap = true;
    assert_eq!(c.beat_addr(7, 1, 0), 7);
    assert_eq!((0..4).map(|i| c.beat_addr(7, 4, i)).collect::<Vec<_>>(), vec![7, 4, 5, 6]);
    assert_eq!((0..2).map(|i| c.beat_addr(5, 2, i)).collect::<Vec<_>>(), vec![5, 4]);
    assert_eq!((0..3).map(|i| c.beat_addr(5, 3, i)).collect::<Vec<_>>(), vec![5, 6, 7]);
    for (nb, want) in [(1usize, 1u128), (4, 0xf), (64, (1u128 << 64) - 1), (127, (1u128 << 127) - 1), (128, u128::MAX)] {
        assert_eq!(AvmCfg::new(nb).be_mask(), want, "{nb}");
    }
    let mb = |bits: u32| {
        let mut c = AvmCfg::new(4);
        c.burst_bits = bits;
        c.max_burst()
    };
    assert_eq!((mb(0), mb(1), mb(5)), (1, 1, 16));
}

#[test]
fn pair_report_and_harness() {
    let rep = |f: bool, s: bool, m: bool| Report { cycles: 0, violations: Vec::new(), scoreboard: if s { vec!["x".into()] } else { Vec::new() }, finished: f, memory_mismatch: if m { Some(1) } else { None } };
    assert!(rep(true, false, false).clean());
    assert!(!rep(false, false, false).clean());
    assert!(!rep(true, true, false).clean());
    assert!(!rep(true, false, true).clean());
    let c = base(4, 0);
    let mut h = HostCfg::new(c.clone());
    h.n_ops = 50;
    h.valid_pct = 100;
    let mut p = Pair::new(h, quiet_agent(&c));
    assert_eq!(p.cycles, 0);
    let r = p.run(3, 50_000);
    assert!(r.clean(), "{r:?}");
    assert_eq!(r.cycles, p.cycles);
    assert!(p.cycles > 53);
    let mut h = HostCfg::new(c.clone());
    h.n_ops = 500;
    let mut p = Pair::new(h, quiet_agent(&c));
    let r = p.run(3, 40);
    assert!(!r.finished && !r.clean());
    assert_eq!(r.cycles, 40 + 4);
    // memory corruption at the last checked byte is seen, one byte beyond is not
    let mk = || {
        let mut h = HostCfg::new(c.clone());
        h.n_ops = 0;
        h.addr_lo = 0x10;
        h.addr_hi = 0x20;
        Pair::new(h, quiet_agent(&c))
    };
    let mut p = mk();
    p.agent.mem.write_byte((0x20 + 64) * 4 - 1, 1);
    assert_eq!(p.run(3, 1000).memory_mismatch, Some((0x20 + 64) * 4 - 1));
    let mut p = mk();
    p.agent.mem.write_byte((0x20 + 64) * 4, 1);
    p.agent.mem.write_byte(0x10 * 4 - 1, 1);
    assert!(p.run(3, 1000).memory_mismatch.is_none(), "outside [lo * nb, (hi + 64) * nb) nothing is compared");
    let mut p = mk();
    p.agent.mem.write_byte(0x10 * 4, 1);
    assert_eq!(p.run(3, 1000).memory_mismatch, Some(0x10 * 4));
    // with error windows the memory is not compared at all
    let mut h = HostCfg::new(c.clone());
    h.n_ops = 0;
    h.err = vec![ErrWin { lo: 0, hi: 1, resp: RESP_SLVERR }];
    let mut p = Pair::new(h, quiet_agent(&c));
    p.agent.mem.write_byte(0x40, 1);
    assert!(p.run(3, 1000).memory_mismatch.is_none());
    // the checker's watchdog is 2000 cycles
    let mut ac = quiet_agent(&c);
    ac.wait_pct = 100;
    let mut h = HostCfg::new(c.clone());
    h.n_ops = 5;
    h.valid_pct = 100;
    let mut p = Pair::new(h, ac);
    let r = p.run(3, 2600);
    assert!(r.violations.iter().any(|v| v.to_string().contains("SYS-1")), "a command held for more than 2000 cycles is a violation: {:?}", r.violations.iter().map(|v| v.to_string()).collect::<Vec<_>>());
    let mut ac = quiet_agent(&c);
    ac.wait_pct = 100;
    let mut h = HostCfg::new(c.clone());
    h.n_ops = 5;
    h.valid_pct = 100;
    let mut p = Pair::new(h, ac);
    let r = p.run(3, 1990);
    assert!(!r.violations.iter().any(|v| v.to_string().contains("SYS-1")), "within the watchdog: {:?}", r.violations.iter().map(|v| v.to_string()).collect::<Vec<_>>());
}
