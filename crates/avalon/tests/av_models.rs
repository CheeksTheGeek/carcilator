// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Host / Agent and Source / Sink model-to-model runs under the checkers, interrupts, and the AXI4 bridges against the `amba` checker and models.

use amba::check::Checker as AxiChecker;
use amba::mgr::{Manager, MgrCfg};
use amba::sub::{SubCfg, Subordinate};
use amba::types::{Cfg as AxiCfg, Xf};
use avalon::bridge::{AvmToAxi, AxiToAvm};
use avalon::credit;
use avalon::irq;
use avalon::mm::harness::{Pair, Report};
use avalon::mm::*;
use avalon::st;

fn run(cfg: AvmCfg, seed: u64, f: impl FnOnce(&mut HostCfg, &mut AgentCfg)) -> (Report, Pair) {
    let mut h = HostCfg::new(cfg.clone());
    let mut a = AgentCfg::new(cfg);
    h.seed = seed;
    a.seed = seed ^ 0x77;
    f(&mut h, &mut a);
    let mut p = Pair::new(h, a);
    let r = p.run(3, 600_000);
    (r, p)
}

fn assert_clean(r: &Report, what: &str) {
    assert!(r.clean(), "{what}: finished={} violations={:?} scoreboard={:?} mem={:?}", r.finished, r.violations.iter().take(5).map(|v| v.to_string()).collect::<Vec<_>>(), r.scoreboard.iter().take(5).collect::<Vec<_>>(), r.memory_mismatch);
}

fn bursting(bytes: usize) -> AvmCfg {
    let mut c = AvmCfg::new(bytes);
    c.burst_bits = 5;
    c.wrv = true;
    c.response = true;
    c.max_pending_reads = 6;
    c.max_pending_writes = 4;
    c
}

#[test]
fn single_beat_pipelined_clean_over_widths() {
    amba::trace::enable();
    for (bytes, seed) in [(1usize, 1u64), (4, 2), (8, 3), (16, 4), (64, 5)] {
        let (r, p) = run(AvmCfg::new(bytes), seed, |h, _| h.n_ops = 400);
        assert_clean(&r, &format!("{bytes}B"));
        assert!(p.ck.stats.max_pending_reads >= 2 || bytes == 64, "no read pipelining: {:?}", p.ck.stats);
    }
    amba::trace::check(0xb50cc8eed4680811);
}

#[test]
fn bursts_with_responses_clean() {
    amba::trace::enable();
    for (constant, boundary, seed) in [(false, false, 11u64), (true, false, 12), (false, true, 13), (true, true, 14)] {
        let mut c = bursting(4);
        c.constant_burst = constant;
        c.burst_boundary = boundary;
        c.beginburst = true;
        let (r, p) = run(c, seed, |h, _| h.n_ops = 500);
        assert_clean(&r, &format!("bursts constant={constant} boundary={boundary}"));
        let st = &p.ck.stats;
        assert!(st.bursts > 50 && st.read_beats > 200 && st.write_responses > 50, "{st:?}");
        assert!(p.host.stats.paused_beats > 0 && p.host.stats.read_bursts > 0 && p.host.stats.write_bursts > 0);
    }
    amba::trace::check(0xb98237c80c748d2c);
}

#[test]
fn fixed_latency_reads_clean() {
    amba::trace::enable();
    for lat in [1u32, 2, 4] {
        let mut c = AvmCfg::new(4);
        c.rdv = false;
        c.read_latency = lat;
        let (r, _) = run(c, 20 + u64::from(lat), |h, a| {
            h.n_ops = 300;
            a.wait_pct = 40;
        });
        assert_clean(&r, &format!("fixed latency {lat}"));
    }
    amba::trace::check(0x33d0924ee68270ee);
}

#[test]
fn waitrequest_allowance_clean() {
    amba::trace::enable();
    for (n, seed) in [(1u32, 31u64), (2, 32), (3, 33)] {
        let mut c = bursting(4);
        c.allowance = n;
        let (r, p) = run(c, seed, |h, a| {
            h.n_ops = 500;
            h.valid_pct = 100;
            h.pause_pct = 0;
            a.wait_pct = 40;
        });
        assert_clean(&r, &format!("allowance {n}"));
        assert!(p.host.stats.allowance_beats > 20 && p.ck.stats.allowance_transfers > 20, "{:?}", p.ck.stats);
    }
    amba::trace::check(0xc19bef7713d0254e);
}

#[test]
fn allowance_with_fixed_latency_and_no_bursts() {
    amba::trace::enable();
    let mut c = AvmCfg::new(8);
    c.allowance = 2;
    let (r, p) = run(c, 36, |h, a| {
        h.n_ops = 300;
        h.valid_pct = 100;
        a.wait_pct = 50;
    });
    assert_clean(&r, "allowance, single beats");
    assert!(p.ck.stats.allowance_transfers > 10);
    amba::trace::check(0xa0182f3566a06231);
}

#[test]
fn minimum_response_latency_and_pending_limits() {
    amba::trace::enable();
    for (lat, pend) in [(1u32, 1u32), (2, 3), (3, 8)] {
        let mut c = bursting(8);
        c.min_resp_latency = lat;
        c.max_pending_reads = pend;
        let (r, p) = run(c, 40 + u64::from(lat), |h, _| h.n_ops = 300);
        assert_clean(&r, &format!("latency {lat} pending {pend}"));
        assert!(p.ck.stats.max_pending_reads <= u64::from(pend));
    }
    amba::trace::check(0x7cdbbe1ce3aeb51a);
}

#[test]
fn error_responses_from_windows() {
    amba::trace::enable();
    let mut c = bursting(4);
    c.beginburst = true;
    let (r, p) = run(c, 51, |h, a| {
        h.n_ops = 500;
        let w = vec![ErrWin { lo: 0x40, hi: 0x60, resp: RESP_SLVERR }, ErrWin { lo: 0x100, hi: 0x110, resp: RESP_DECODEERROR }];
        h.err = w.clone();
        a.err = w;
    });
    assert_clean(&r, "errors");
    assert!(p.host.stats.errors > 5, "{:?}", p.host.stats);
    amba::trace::check(0x60b38293edadf94f);
}

#[test]
fn lock_sequences() {
    amba::trace::enable();
    let mut c = bursting(4);
    c.lock = true;
    c.burst_bits = 0;
    c.max_pending_reads = 2;
    let (r, p) = run(c, 61, |h, _| {
        h.n_ops = 300;
        h.rmw_pct = 30;
    });
    assert_clean(&r, "lock");
    assert!(p.host.stats.rmw > 20 && p.ck.stats.locked_cmds > 20, "{:?} {:?}", p.host.stats, p.ck.stats);
    amba::trace::check(0xc903a908f61bcac9);
}

#[test]
fn no_byteenable_no_waitrequest_behaviour() {
    amba::trace::enable();
    let mut c = AvmCfg::new(4);
    c.byteenable = false;
    c.waitrequest = false;
    c.rdv = false;
    c.read_latency = 2;
    let (r, _) = run(c, 71, |h, _| h.n_ops = 200);
    assert_clean(&r, "no byteenable, no waitrequest");
    amba::trace::check(0x69fee07d472a932a);
}

#[test]
fn scoreboard_catches_a_corrupted_agent_memory() {
    amba::trace::enable();
    let mut c = bursting(4);
    c.max_pending_reads = 2;
    let mut h = HostCfg::new(c.clone());
    h.addr_hi = 0x40;
    h.n_ops = 300;
    let mut p = Pair::new(h, AgentCfg::new(c));
    for _ in 0..3 {
        p.step(false);
    }
    for i in 0..4000 {
        p.step(true);
        if i == 300 {
            for a in 0..0x400 {
                p.agent.mem.write_byte(a, 0xaa);
            }
        }
    }
    assert!(!p.host.errors.is_empty(), "the corruption went unnoticed");
    assert!(p.ck.violations.is_empty(), "{:?}", p.ck.violations);
    amba::trace::check(0x5a8194a0345e58f4);
}

// ---- Avalon-ST

fn st_run(cfg: st::StCfg, seed: u64, ready_pct: u32, valid_pct: u32, n: u32) -> (bool, Vec<st::Violation>, Vec<String>, st::Pair) {
    let mut s = st::SourceCfg::new(cfg.clone());
    s.gen_cfg = st::GenCfg { seed, n_packets: n, len: (1, 37) };
    s.valid_pct = valid_pct;
    s.seed = seed ^ 3;
    let mut k = st::SinkCfg::new(cfg);
    k.gen_cfg = s.gen_cfg.clone();
    k.ready_pct = ready_pct;
    k.seed = seed ^ 9;
    let mut p = st::Pair::new(s, k);
    let (f, v, e) = p.run(500_000);
    (f, v, e, p)
}

#[test]
fn st_packets_over_latency_and_allowance() {
    amba::trace::enable();
    for (sym, rl, ra, seed) in [(1usize, 0u32, 0u32, 1u64), (4, 0, 0, 2), (4, 0, 2, 3), (8, 1, 1, 4), (8, 2, 2, 5), (4, 3, 5, 6), (16, 8, 8, 7)] {
        let mut c = st::StCfg::new(sym);
        c.ready_latency = rl;
        c.ready_allowance = ra;
        c.max_channel = 5;
        c.channel_bits = 3;
        c.error_bits = 3;
        let (fin, v, e, p) = st_run(c, seed, 55, 75, 150);
        assert!(fin && v.is_empty() && e.is_empty(), "sym {sym} rl {rl} ra {ra}: finished={fin} {:?} {:?}", v.iter().take(3).map(|x| x.to_string()).collect::<Vec<_>>(), e.iter().take(3).collect::<Vec<_>>());
        assert_eq!(p.ck.stats.packets, 150);
        if sym > 1 {
            assert!(p.ck.stats.empty_beats > 0);
        }
    }
    amba::trace::check(0xcbf29ce484222325);
}

#[test]
fn st_without_backpressure_and_without_packets() {
    amba::trace::enable();
    let mut c = st::StCfg::new(4);
    c.ready = false;
    let (fin, v, e, _) = st_run(c, 11, 100, 80, 100);
    assert!(fin && v.is_empty() && e.is_empty(), "{v:?} {e:?}");
    let mut c = st::StCfg::new(4);
    c.packets = false;
    c.ready_latency = 2;
    c.ready_allowance = 3;
    let (fin, v, e, _) = st_run(c, 12, 50, 90, 100);
    assert!(fin && v.is_empty() && e.is_empty(), "{v:?} {e:?}");
    amba::trace::check(0xcbf29ce484222325);
}

#[test]
fn st_allowance_is_exercised() {
    amba::trace::enable();
    let mut c = st::StCfg::new(4);
    c.ready_allowance = 2;
    let (fin, v, e, p) = st_run(c, 21, 40, 100, 200);
    assert!(fin && v.is_empty() && e.is_empty());
    assert!(p.ck.stats.allowance_transfers > 10, "{:?}", p.ck.stats);
    amba::trace::check(0xcbf29ce484222325);
}

// ---- interrupts

#[test]
fn irq_sender_receiver_clean() {
    amba::trace::enable();
    let mut s = irq::Sender::new(8, 5, 8);
    let mut r = irq::Receiver::new(8, 6);
    let mut ck = irq::Checker::new(8);
    let mut ack = 0u64;
    for cyc in 0..5000 {
        let rst = cyc >= 3;
        ck.sample(rst, s.irq, ack, false);
        s.clock(rst, ack);
        ack = r.clock(rst, s.irq);
    }
    assert!(ck.violations.is_empty(), "{:?}", ck.violations);
    assert!(ck.raised > 40 && ck.cleared > 30 && r.serviced > 40, "{} {} {}", ck.raised, ck.cleared, r.serviced);
    amba::trace::check(0xcbf29ce484222325);
}

// ---- bridges

fn axi_mgr_cfg(c: &AxiCfg, seed: u64, n: u32) -> MgrCfg {
    let mut m = MgrCfg::new(c.clone());
    m.seed = seed;
    m.n_txns = n;
    m.fixed = false;
    m.wrap = false;
    m.narrow = false;
    m.unaligned = false;
    m.excl_pct = 0;
    m.expect_excl = false;
    m.max_len = 24;
    m.addr_hi = 0x4000;
    m.max_out_r = 2;
    m.max_out_w = 2;
    m
}

fn avalon_host_through_avm2axi_into_an_axi_subordinate_run() {
    for (bytes, seed) in [(4usize, 81u64), (8, 82)] {
        let mut c = bursting(bytes);
        c.beginburst = true;
        c.max_pending_reads = 1;
        c.max_pending_writes = 1;
        let mut ac = AxiCfg::axi4(bytes);
        ac.id_bits = 4;
        let mut hc = HostCfg::new(c.clone());
        hc.seed = seed;
        hc.n_ops = if bytes == 8 { 900 } else { 300 };
        let mut host = Host::new(hc);
        let mut br = AvmToAxi::new(c.clone());
        let mut sc = SubCfg::stress(ac.clone(), seed);
        sc.err = amba::trace::errs();
        let mut sub = Subordinate::new(sc);
        let mut vck = Checker::new(c.clone());
        let mut ack = AxiChecker::new(ac);
        for cyc in 0..amba::trace::limit(3_000_000) {
            let rst = cyc >= 3;
            let (m, s, a, b) = (host.sig.clone(), br.avs.clone(), br.axi.clone(), sub.sig.clone());
            vck.sample(rst, &m, &s, &AvXf::default());
            ack.sample(rst, &a, &b, &Xf::default());
            host.clock(rst, &s);
            br.clock(rst, &m, &b);
            sub.clock(rst, &a);
            if rst && host.done() && br.idle() && sub.idle() {
                break;
            }
        }
        vck.finish();
        ack.finish();
        assert!(ack.violations.is_empty(), "axi: {:?}", ack.violations.iter().take(3).map(|v| v.to_string()).collect::<Vec<_>>());
        assert!(host.done(), "{bytes}B: not finished: host {:?} avs {:?} axi aw{} w{} ar{} b{} r{} idle={} stats {:?} bridge {}", host.sig, br.avs, br.axi.awvalid, br.axi.wvalid, br.axi.arvalid, br.axi.bready, br.axi.rready, br.idle(), host.stats, br.describe());
        assert!(vck.violations.is_empty(), "{:?}", vck.violations.iter().take(5).map(|v| v.to_string()).collect::<Vec<_>>());
        assert!(ack.violations.is_empty(), "{:?}", ack.violations.iter().take(5).map(|v| v.to_string()).collect::<Vec<_>>());
        assert!(host.errors.is_empty(), "{:?}", host.errors.iter().take(5).collect::<Vec<_>>());
        amba::trace::note(&(br.transfers, br.splits));
        assert!(br.transfers > 200);
        // a burst that crosses a 4 KB boundary is split into AXI bursts that do not (AXI REQ-7)
        assert!(bytes == 4 || br.splits > 0, "{bytes}B: no burst crossed a 4 KB boundary");
        for a in 0..0x440 * bytes as u64 {
            assert_eq!(sub.mem.read_byte(a), host.shadow().read_byte(a), "byte {a:#x}");
        }
    }
}

#[test]
fn avalon_host_through_avm2axi_into_an_axi_subordinate() {
    amba::trace::enable();
    avalon_host_through_avm2axi_into_an_axi_subordinate_run();
    amba::trace::check(0xaca400def5fe6478);
}

fn axi2avm_run(cases: &[(usize, u32, u64)], all_kinds: bool, linewrap: bool) {
    for &(bytes, burst_bits, seed) in cases {
        let mut c = bursting(bytes);
        c.linewrap = linewrap;
        c.burst_bits = burst_bits;
        c.beginburst = true;
        c.constant_burst = seed % 2 == 0;
        let mut ac = AxiCfg::axi4(bytes);
        ac.id_bits = 4;
        let mut mc = axi_mgr_cfg(&ac, seed, 250);
        if all_kinds {
            mc.fixed = true;
            mc.wrap = true;
            mc.narrow = true;
            mc.unaligned = true;
        }
        let mut mgr = Manager::new(mc);
        let mut br = AxiToAvm::new(c.clone(), seed);
        let mut ag = Agent::new(AgentCfg::new(c.clone()));
        let mut vck = Checker::new(c.clone());
        let mut ack = AxiChecker::new(ac);
        for cyc in 0..amba::trace::limit(3_000_000) {
            let rst = cyc >= 3;
            let (a, b) = (mgr.sig.clone(), br.axi.clone());
            let (m, s) = (br.host.sig.clone(), ag.sig.clone());
            ack.sample(rst, &a, &b, &Xf::default());
            vck.sample(rst, &m, &s, &AvXf::default());
            mgr.clock(rst, &b);
            br.clock(amba::trace::br_rst(cyc, rst), &a, &s);
            ag.clock(rst, &m);
            if rst && mgr.done() && br.idle() && ag.idle() {
                break;
            }
        }
        vck.finish();
        ack.finish();
        assert!(mgr.done(), "{bytes}B: AXI manager not finished");
        assert!(vck.violations.is_empty(), "{:?}", vck.violations.iter().take(5).map(|v| v.to_string()).collect::<Vec<_>>());
        assert!(ack.violations.is_empty(), "{:?}", ack.violations.iter().take(5).map(|v| v.to_string()).collect::<Vec<_>>());
        assert!(mgr.errors.is_empty(), "{:?}", mgr.errors.iter().take(5).collect::<Vec<_>>());
        assert!(br.host.errors.is_empty(), "{:?}", br.host.errors.iter().take(5).collect::<Vec<_>>());
        amba::trace::note(&(br.writes, br.reads));
        assert!(br.writes > 20 && br.reads > 20);
        if all_kinds {
            assert!(mgr.stats.narrow > 10 && mgr.stats.unaligned > 10 && mgr.stats.bursts[0] > 5 && mgr.stats.bursts[2] > 5, "{:?}", mgr.stats);
        }
    }
}
#[test]
fn axi_manager_through_axi2avm_into_an_avalon_agent() {
    amba::trace::enable();
    axi2avm_run(&[(4, 5, 91), (8, 3, 92)], false, false);
    amba::trace::check(0x6356735219f9fac6);
}

/// FIXED / WRAP bursts, narrow and unaligned transfers through the bridge, on an interface with and without `linewrapBursts`.
#[test]
fn axi_manager_all_burst_kinds_through_axi2avm() {
    amba::trace::enable();
    axi2avm_run(&[(4, 5, 93), (8, 4, 94), (2, 5, 95)], true, false);
    axi2avm_run(&[(4, 5, 96), (8, 4, 97), (2, 5, 98)], true, true);
    amba::trace::check(0xddfa86b03e172b60);
}

/// Line-wrapped bursts (AV 3.5.5.3): the spec's example, a 64-byte line read at 0xC, returns 0xC, 0x10, .. 0x3C, 0x0, 0x4, 0x8.
#[test]
fn line_wrapped_burst_address_order_known_answer() {
    amba::trace::enable();
    let mut c = AvmCfg::new(4);
    c.linewrap = true;
    let order: Vec<u64> = (0..16).map(|i| c.beat_addr(3, 16, i)).collect();
    assert_eq!(order, vec![3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 0, 1, 2], "word addresses of the 0xC burst");
    assert_eq!((0..4).map(|i| c.beat_addr(6, 4, i)).collect::<Vec<_>>(), vec![6, 7, 4, 5]);
    c.linewrap = false;
    assert_eq!((0..4).map(|i| c.beat_addr(6, 4, i)).collect::<Vec<_>>(), vec![6, 7, 8, 9]);
    amba::trace::check(0xcbf29ce484222325);
}

#[test]
fn line_wrapped_bursts_clean_and_the_scoreboard_sees_a_missing_wrap() {
    amba::trace::enable();
    for (bytes, seed) in [(4usize, 41u64), (8, 42)] {
        let mut c = bursting(bytes);
        c.linewrap = true;
        let (r, _) = run(c, seed, |h, _| {
            h.n_ops = 400;
            h.burst_pct = 70;
        });
        assert_clean(&r, &format!("linewrap {bytes}B"));
    }
    // an Agent that increments instead of wrapping is caught by the Host's read-back scoreboard
    let mut hc = bursting(4);
    hc.linewrap = true;
    let ac = bursting(4);
    let mut h = HostCfg::new(hc);
    h.n_ops = 400;
    h.burst_pct = 70;
    let a = AgentCfg::new(ac);
    let mut p = Pair::new(h, a);
    let r = p.run(3, 600_000);
    assert!(!r.scoreboard.is_empty() || r.memory_mismatch.is_some(), "a non-wrapping agent was not noticed");
    amba::trace::check(0xff29aee519f6af28);
}

// ---- Avalon-ST credit interface

fn cr_run(symbols: usize, max_credit: u32, seed: u64, f: impl FnOnce(&mut credit::SourceCfg, &mut credit::SinkCfg)) -> (bool, Vec<credit::Violation>, Vec<String>, credit::Pair) {
    let cfg = credit::CrCfg::new(symbols, max_credit);
    let mut s = credit::SourceCfg::new(cfg.clone());
    let mut k = credit::SinkCfg::new(cfg);
    s.seed = seed;
    s.gen_cfg.seed = seed;
    k.gen_cfg.seed = seed;
    k.seed = seed ^ 0x33;
    f(&mut s, &mut k);
    let mut p = credit::Pair::new(s, k);
    let (done, v, e) = p.run(400_000);
    (done, v, e, p)
}

#[test]
fn credit_interface_clean_over_depths_and_rates() {
    amba::trace::enable();
    for (sym, max, seed, valid, pop) in [(4usize, 8u32, 1u64, 90u32, 50u32), (4, 1, 2, 100, 100), (8, 3, 3, 100, 20), (1, 256, 4, 100, 90), (4, 16, 5, 30, 100)] {
        let (done, v, e, p) = cr_run(sym, max, seed, |s, k| {
            s.valid_pct = valid;
            k.pop_pct = pop;
        });
        assert!(done && v.is_empty() && e.is_empty(), "sym {sym} max {max}: done={done} violations={:?} scoreboard={:?}", v.iter().take(3).map(|x| x.to_string()).collect::<Vec<_>>(), e.iter().take(3).collect::<Vec<_>>());
        assert!(p.ck.stats.beats > 100 && p.ck.stats.max_outstanding <= u64::from(max), "{:?}", p.ck.stats);
    }
    amba::trace::check(0xcbf29ce484222325);
}

#[test]
fn credit_backpressure_is_exercised_and_returns_happen() {
    amba::trace::enable();
    let (done, v, e, p) = cr_run(4, 4, 7, |s, k| {
        s.valid_pct = 60;
        s.return_pct = 50;
        k.pop_pct = 30;
        k.update_pct = 40;
    });
    assert!(done && v.is_empty() && e.is_empty());
    assert!(p.ck.stats.starved_cycles > 50, "the Source was never out of credit: {:?}", p.ck.stats);
    assert!(p.src.returned > 5, "no credit was returned: {}", p.src.returned);
    assert!(p.snk.max_buffered <= 4, "the Sink buffer exceeded maxCredit: {}", p.snk.max_buffered);
    amba::trace::check(0xcbf29ce484222325);
}

fn quiet<F: FnOnce()>(f: F) {
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f));
}

#[test]
fn reset_in_flight_axi2avm() {
    amba::trace::enable();
    for at in [300u64, 650, 1000, 1700] {
        amba::trace::reset_bridge_at(at);
        quiet(|| axi2avm_run(&[(4, 5, 91), (8, 3, 92)], true, false));
        quiet(|| axi2avm_run(&[(4, 5, 96)], true, true));
    }
    amba::trace::check(0x923547fa6ed85d90);
}

#[test]
fn sweep_axi2avm() {
    amba::trace::enable();
    amba::trace::cap_cycles(6000);
    for seed in 1..=4u64 {
        for bytes in [2usize, 4, 8] {
            for bb in [1u32, 3, 5] {
                for (all, lw) in [(false, false), (true, false), (true, true)] {
                    quiet(|| axi2avm_run(&[(bytes, bb, 100 + seed)], all, lw));
                }
            }
        }
    }
    amba::trace::check(0xd3ec786946d12b66);
}

#[test]
fn sweep_avm2axi_with_axi_errors() {
    amba::trace::enable();
    amba::trace::cap_cycles(6000);
    amba::trace::set_errors(true);
    quiet(avalon_host_through_avm2axi_into_an_axi_subordinate_run);
    amba::trace::check(0xcbeaed0ffef778bc);
}
