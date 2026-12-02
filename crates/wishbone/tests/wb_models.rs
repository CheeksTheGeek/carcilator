// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Master / Slave model-to-model runs under the checker (zero violations, scoreboard clean, memory equals the shadow), the known-answer
//! sequences of the burst address generator, and the AXI4 bridges against the `amba` checker and models.

use amba::check::Checker as AxiChecker;
use amba::mgr::{Manager, MgrCfg};
use amba::sub::{SubCfg, Subordinate};
use amba::types::{Cfg as AxiCfg, Xf};
use wishbone::bridge::{AxiToWb, WbToAxi};
use wishbone::check::Checker;
use wishbone::harness::Pair;
use wishbone::master::{Beat, ErrWin, Kind, MasterCfg, WbCycle};
use wishbone::slave::SlaveCfg;
use wishbone::*;

fn run(cfg: WbCfg, seed: u64, f: impl FnOnce(&mut MasterCfg, &mut SlaveCfg)) -> (wishbone::harness::Report, Pair) {
    let mut m = MasterCfg::new(cfg.clone());
    let mut s = SlaveCfg::new(cfg);
    m.seed = seed;
    s.seed = seed ^ 0x55;
    f(&mut m, &mut s);
    let mut p = Pair::new(m, s);
    let r = p.run(3, 400_000);
    (r, p)
}

fn assert_clean(r: &wishbone::harness::Report, what: &str) {
    assert!(r.clean(), "{what}: finished={} violations={:?} scoreboard={:?} mem={:?}", r.finished, r.violations.iter().take(5).map(|v| v.to_string()).collect::<Vec<_>>(), r.scoreboard.iter().take(5).collect::<Vec<_>>(), r.memory_mismatch);
}

#[test]
fn standard_mode_all_cycle_kinds_clean() {
    amba::trace::enable();
    for (bytes, seed) in [(1usize, 1u64), (2, 2), (4, 3), (8, 4)] {
        let (r, p) = run(WbCfg::new(bytes), seed, |m, _| m.n_cycles = 400);
        assert_clean(&r, &format!("std {bytes}B"));
        let st = &p.mgr.stats;
        assert!(st.cycles_single > 0 && st.cycles_block > 0 && st.cycles_rmw > 0 && st.cycles_burst > 0, "{st:?}");
        assert!(st.wrap_bursts > 0 && st.burst_beats > 100, "{st:?}");
        assert!(p.ck.stats.anticipated > 0, "no anticipated acknowledge exercised");
    }
    amba::trace::check(0x9bfd38b199a9a915);
}

#[test]
fn standard_mode_without_cti() {
    amba::trace::enable();
    let mut c = WbCfg::new(4);
    c.cti = false;
    let (r, p) = run(c, 7, |m, _| m.n_cycles = 300);
    assert_clean(&r, "std no cti");
    assert_eq!(p.mgr.stats.cycles_burst, 0);
    amba::trace::check(0xf331a9ebf3e19723);
}

#[test]
fn standard_mode_zero_wait_and_slow() {
    amba::trace::enable();
    let (r, _) = run(WbCfg::new(4), 11, |m, s| {
        m.stb_gap_pct = 0;
        m.idle_max = 0;
        s.waits = (0, 0);
        s.antic_skip_pct = 0;
    });
    assert_clean(&r, "zero wait");
    let (r, _) = run(WbCfg::new(4), 12, |m, s| {
        m.n_cycles = 100;
        s.waits = (3, 9);
    });
    assert_clean(&r, "slow");
    amba::trace::check(0x22d2e8246899c95a);
}

#[test]
fn pipelined_mode_clean() {
    amba::trace::enable();
    for (bytes, seed) in [(2usize, 21u64), (4, 22), (8, 23)] {
        let mut c = WbCfg::new(bytes);
        c.pipelined = true;
        let (r, p) = run(c, seed, |m, _| m.n_cycles = 400);
        assert_clean(&r, &format!("pipelined {bytes}B"));
        assert!(p.ck.stats.max_outstanding >= 2, "pipelining never overlapped: {:?}", p.ck.stats);
    }
    amba::trace::check(0x3d3481ed60c01ca3);
}

#[test]
fn pipelined_deep_and_shallow() {
    amba::trace::enable();
    let mut c = WbCfg::new(4);
    c.pipelined = true;
    let (r, p) = run(c.clone(), 31, |m, s| {
        m.max_out = 8;
        s.depth = 8;
        s.stall_pct = 0;
        s.waits = (2, 5);
    });
    assert_clean(&r, "deep");
    assert!(p.ck.stats.max_outstanding >= 4);
    let (r, _) = run(c, 32, |m, s| {
        m.max_out = 1;
        s.depth = 1;
        s.stall_pct = 60;
    });
    assert_clean(&r, "shallow");
    amba::trace::check(0xaa63dffec7ab4346);
}

#[test]
fn tags_present() {
    amba::trace::enable();
    let mut c = WbCfg::new(4);
    c.tga_bits = 4;
    c.tgd_bits = 8;
    c.tgc_bits = 2;
    let (r, _) = run(c.clone(), 41, |_, _| {});
    assert_clean(&r, "tags std");
    c.pipelined = true;
    let (r, _) = run(c, 42, |_, _| {});
    assert_clean(&r, "tags pipelined");
    amba::trace::check(0xdfa68aea5b61ffb6);
}

#[test]
fn err_windows_and_retries() {
    amba::trace::enable();
    for pipelined in [false, true] {
        let mut c = WbCfg::new(4);
        c.pipelined = pipelined;
        let (r, p) = run(c, 51, |m, s| {
            m.n_cycles = 500;
            m.err = vec![ErrWin { lo: 0x40, hi: 0x50 }];
            s.err = m.err.clone();
            s.rty_pct = 5;
        });
        assert_clean(&r, &format!("err/rty pipelined={pipelined}"));
        assert!(p.mgr.stats.errors > 0 && p.mgr.stats.retries > 0, "{:?}", p.mgr.stats);
        assert!(p.ck.stats.errors > 0 && p.ck.stats.retries > 0);
    }
    amba::trace::check(0x3b3d78cf03cddca4);
}

#[test]
fn scripted_rmw_and_burst_known_answer() {
    amba::trace::enable();
    let mut p = {
        let mut m = MasterCfg::new(WbCfg::new(4));
        m.n_cycles = 0;
        Pair::new(m, SlaveCfg::new(WbCfg::new(4)))
    };
    // write 0x11111111 to word 0x10, RMW xor 0xff, read back through a 4-beat wrap burst starting at word 0x12
    let b = |write, adr, dat, cti, bte| Beat { write, adr, dat, sel: 0xf, cti, bte };
    p.mgr.push(WbCycle { tag: 0, kind: Kind::Single, beats: vec![b(true, 0x10, 0x1111_1111, CTI_CLASSIC, 0)] });
    p.mgr.push(WbCycle { tag: 0, kind: Kind::Rmw, beats: vec![b(false, 0x10, 0, CTI_CLASSIC, 0), b(true, 0x10, 0xff, CTI_CLASSIC, 0)] });
    p.mgr.push(WbCycle { tag: 0, kind: Kind::Burst, beats: vec![b(true, 0x12, 1, CTI_INC, 1), b(true, 0x13, 2, CTI_INC, 1), b(true, 0x10, 3, CTI_INC, 1), b(true, 0x11, 4, CTI_EOB, 1)] });
    let r = p.run(2, 10_000);
    assert_clean(&r, "scripted");
    // the burst wrapped 0x12, 0x13, 0x10, 0x11: word 0x10 holds 3, 0x11 holds 4, 0x12 holds 1, 0x13 holds 2
    for (adr, v) in [(0x10u64, 3u8), (0x11, 4), (0x12, 1), (0x13, 2)] {
        assert_eq!(p.sub.mem.read_byte(adr * 4), v, "word {adr:#x}");
    }
    amba::trace::check(0x7472229450272237);
}

#[test]
fn scoreboard_catches_a_corrupted_memory() {
    amba::trace::enable();
    let mut p = {
        let mut m = MasterCfg::new(WbCfg::new(4));
        m.adr_hi = 0x40;
        m.n_cycles = 300;
        Pair::new(m, SlaveCfg::new(WbCfg::new(4)))
    };
    for _ in 0..3 {
        p.step(true);
    }
    for i in 0..3000 {
        p.step(false);
        if i == 300 {
            for a in 0..0x100 {
                p.sub.mem.write_byte(a, 0xaa); // corrupt the memory behind the Master's back
            }
        }
    }
    assert!(!p.mgr.errors.is_empty(), "the corruption went unnoticed");
    assert!(p.ck.violations.is_empty(), "a data corruption is not a protocol violation: {:?}", p.ck.violations);
    amba::trace::check(0xd395f3d7a2855748);
}

// ---- bridges

fn axi_mgr_cfg(c: &AxiCfg, seed: u64, n: u32, hi: u64) -> MgrCfg {
    let mut m = MgrCfg::new(c.clone());
    m.seed = seed;
    m.n_txns = n;
    m.fixed = false;
    m.wrap = false;
    m.narrow = false;
    m.unaligned = false;
    m.excl_pct = 0;
    m.expect_excl = false;
    m.max_len = 8;
    m.addr_hi = hi;
    m.max_out_r = 2;
    m.max_out_w = 2;
    m
}

fn wb_master_through_wb2axi_into_an_axi_subordinate_run() {
    for (pipelined, seed) in [(false, 61u64), (true, 62)] {
        let mut wc = WbCfg::new(4);
        wc.pipelined = pipelined;
        wc.adr_bits = 16;
        let mut ac = AxiCfg::axi4(4);
        ac.id_bits = 4;
        let mut mc = MasterCfg::new(wc.clone());
        mc.seed = seed;
        mc.n_cycles = 300;
        mc.err = vec![];
        let mut mst = wishbone::master::Master::new(mc);
        let mut br = WbToAxi::new(wc.clone());
        let mut sc = SubCfg::stress(ac.clone(), seed);
        sc.err = amba::trace::errs();
        let mut sub = Subordinate::new(sc);
        let mut wck = Checker::new(wc.clone());
        let mut ack = AxiChecker::new(ac);
        for cyc in 0..2_000_000u64 {
            let rst = cyc < 3;
            let (m, s, a, b) = (mst.sig.clone(), br.wb.clone(), br.axi.clone(), sub.sig.clone());
            wck.sample(rst, &m, &s, &WbXf::default());
            ack.sample(!rst, &a, &b, &Xf::default());
            mst.clock(rst, &s);
            br.clock(rst, &m, &b);
            sub.clock(!rst, &a);
            if !rst && mst.done() && br.idle() && sub.idle() {
                break;
            }
        }
        wck.finish();
        ack.finish();
        assert!(mst.done(), "pipelined={pipelined}: not finished");
        assert!(wck.violations.is_empty(), "{:?}", wck.violations);
        assert!(ack.violations.is_empty(), "{:?}", ack.violations);
        assert!(mst.errors.is_empty(), "{:?}", mst.errors);
        amba::trace::note(&(br.transfers, br.merged));
        assert!(br.transfers > 300);
        // standard mode with CTI merges the Wishbone bursts into AXI bursts; pipelined mode does not
        assert!(pipelined == (br.merged == 0), "pipelined={pipelined}: merged AXI bursts {}", br.merged);
        // the AXI memory holds what the Wishbone Master's shadow holds
        for a in 0..0x400u64 * 4 {
            assert_eq!(sub.mem.read_byte(a), mst.shadow().read_byte(a), "byte {a:#x}");
        }
    }
}

#[test]
fn wb_master_through_wb2axi_into_an_axi_subordinate() {
    amba::trace::enable();
    wb_master_through_wb2axi_into_an_axi_subordinate_run();
    amba::trace::check(0x1dfb47f2614173ec);
}

fn run_axi2wb(pipelined: bool, cti: bool, seed: u64, all_bursts: bool) -> (u64, u64, u64) {
    let mut wc = WbCfg::new(4);
    wc.pipelined = pipelined;
    wc.cti = cti;
    wc.adr_bits = 16;
    let mut ac = AxiCfg::axi4(4);
    ac.id_bits = 4;
    let mut mc = axi_mgr_cfg(&ac, seed, 250, 0x4000);
    if all_bursts {
        mc.fixed = true;
        mc.wrap = true;
        mc.narrow = true;
        mc.unaligned = true;
        mc.max_len = 16;
    }
    let mut mgr = Manager::new(mc);
    let mut br = AxiToWb::new(wc.clone(), seed);
    let mut sl = SlaveCfg::new(wc.clone());
    sl.seed = seed;
    let mut sub = wishbone::slave::Slave::new(sl);
    let mut wck = Checker::new(wc.clone());
    let mut ack = AxiChecker::new(ac);
    for cyc in 0..amba::trace::limit(3_000_000) {
        let rst = cyc < 3;
        let (a, b) = (mgr.sig.clone(), br.axi.clone());
        let (m, s) = (br.master.sig.clone(), sub.sig.clone());
        ack.sample(!rst, &a, &b, &Xf::default());
        wck.sample(rst, &m, &s, &WbXf::default());
        mgr.clock(!rst, &b);
        br.clock(amba::trace::br_rst_hi(cyc, rst), &a, &s);
        sub.clock(rst, &m);
        if !rst && mgr.done() && br.idle() && sub.idle() {
            break;
        }
    }
    wck.finish();
    ack.finish();
    assert!(mgr.done(), "pipelined={pipelined} cti={cti}: AXI manager not finished: {} in flight {}; wb: {:?} / {:?}", br.describe(), mgr.in_flight(), wck.violations.first().map(|v| v.to_string()), ack.violations.first().map(|v| v.to_string()));
    assert!(wck.violations.is_empty(), "{:?}", wck.violations.iter().take(5).map(|v| v.to_string()).collect::<Vec<_>>());
    assert!(ack.violations.is_empty(), "{:?}", ack.violations.iter().take(5).map(|v| v.to_string()).collect::<Vec<_>>());
    assert!(mgr.errors.is_empty(), "{:?}", mgr.errors);
    assert!(br.master.errors.is_empty(), "{:?}", br.master.errors);
    amba::trace::note(&(br.writes, br.reads));
    assert!(br.writes > 20 && br.reads > 20);
    let st = &mgr.stats;
    (st.narrow, st.unaligned, st.bursts[0] + st.bursts[2])
}

#[test]
fn axi_manager_through_axi2wb_into_a_wishbone_slave() {
    amba::trace::enable();
    for (pipelined, cti, seed) in [(false, true, 71u64), (false, false, 72), (true, true, 73)] {
        run_axi2wb(pipelined, cti, seed, false);
    }
    amba::trace::check(0xeb24cf8a18818167);
}

/// FIXED, WRAP, narrow and unaligned AXI bursts through the bridge: the Wishbone side stays legal (checker) and every AXI read is
/// answered with the data of the shadow memory (the AXI Manager scoreboard).
#[test]
fn axi_manager_all_burst_kinds_through_axi2wb_into_a_wishbone_slave() {
    amba::trace::enable();
    for (pipelined, cti, seed) in [(false, true, 81u64), (false, false, 82), (true, true, 83), (false, true, 84)] {
        let (narrow, unaligned, fw) = run_axi2wb(pipelined, cti, seed, true);
        assert!(narrow > 5 && unaligned > 5 && fw > 5, "the run must exercise narrow={narrow} unaligned={unaligned} fixed+wrap={fw}");
    }
    amba::trace::check(0x6c810d9b1cae2fb1);
}

fn quiet<F: FnOnce()>(f: F) {
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f));
}

#[test]
fn reset_in_flight_axi2wb() {
    amba::trace::enable();
    for at in [300u64, 650, 1000, 1700] {
        amba::trace::reset_bridge_at(at);
        quiet(|| {
            run_axi2wb(false, true, 5, true);
        });
        quiet(|| {
            run_axi2wb(true, false, 6, false);
        });
    }
    amba::trace::check(0x6dba6d1e9d3b3060);
}

#[test]
fn sweep_axi2wb() {
    amba::trace::enable();
    amba::trace::cap_cycles(6000);
    for seed in 1..=6u64 {
        for pipelined in [false, true] {
            for cti in [false, true] {
                for all in [false, true] {
                    quiet(|| {
                        run_axi2wb(pipelined, cti, seed, all);
                    });
                }
            }
        }
    }
    amba::trace::check(0xc0332053f33d8628);
}

#[test]
fn sweep_wb2axi_with_axi_errors() {
    amba::trace::enable();
    amba::trace::cap_cycles(6000);
    amba::trace::set_errors(true);
    quiet(wb_master_through_wb2axi_into_an_axi_subordinate_run);
    amba::trace::check(0x10f91f65f4447bb1);
}
