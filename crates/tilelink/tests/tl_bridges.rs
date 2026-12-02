// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The TileLink <-> AXI bridges against the TileLink link checker, the `amba` AXI checker, the `amba` Manager / Subordinate models and
//! the TileLink Master / Slave models.

use amba::check::Checker as AxiChecker;
use amba::mgr::{Manager, MgrCfg};
use amba::sub::{SubCfg, Subordinate};
use amba::types::{Cfg as AxiCfg, Xf};
use tilelink::bridge::{AxiToTl, TlToAxi};
use tilelink::check::Checker;
use tilelink::master::{Master, MasterCfg};
use tilelink::slave::{Slave, SlaveCfg};
use tilelink::*;

fn tl_master_cfg(cfg: &TlCfg, seed: u64, n: u32, atomics: bool) -> MasterCfg {
    let mut m = MasterCfg::new(cfg.clone());
    m.seed = seed;
    m.n_ops = n;
    if !atomics {
        m.arith_pct = 0;
        m.logic_pct = 0;
    }
    m.addr_hi = 0x1000;
    m
}

/// TileLink master -> TlToAxi -> AXI subordinate model.
fn tl_to_axi(level: Level, w: usize, lite: bool, seed: u64) {
    tl_to_axi_atomics(level, w, lite, seed, Atom::Off);
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Atom {
    Off,
    /// read-modify-write through an AXI4 subordinate
    Rmw,
    /// AXI5 atomic transactions
    Axi5,
}

fn tl_to_axi_atomics(level: Level, w: usize, lite: bool, seed: u64, atom: Atom) {
    let cfg = TlCfg::new(level, w);
    let mut ac = if lite { AxiCfg::lite(w) } else if atom == Atom::Axi5 { AxiCfg::axi5(w) } else { AxiCfg::axi4(w) };
    if !lite {
        ac.id_bits = 4;
    }
    if atom == Atom::Axi5 {
        ac.atomics = true;
    }
    let mut mst = Master::new(tl_master_cfg(&cfg, seed, 400, atom != Atom::Off));
    let mut br = TlToAxi::new(cfg.clone(), lite).with_axi5_atomics(atom == Atom::Axi5);
    let mut sc = SubCfg::stress(ac.clone(), seed);
    sc.err = amba::trace::errs();
    let mut sub = Subordinate::new(sc);
    let mut lc = cfg.clone();
    lc.timeout = 5000;
    let mut tck = Checker::new(lc);
    let mut ack = AxiChecker::new(ac);
    for cyc in 0..amba::trace::limit(3_000_000) {
        let rst = cyc < 100;
        let (m, s, a, b) = (mst.out.clone(), br.out.clone(), br.axi.clone(), sub.sig.clone());
        tck.sample(rst, &Link::of(&m, &s), &TlXf::default());
        ack.sample(!rst, &a, &b, &Xf::default());
        mst.clock(rst, &s);
        br.clock(amba::trace::br_rst_hi(cyc, rst), &m, &b);
        sub.clock(!rst, &a);
        if !rst && mst.done() && br.idle() && sub.idle() {
            break;
        }
    }
    tck.finish();
    ack.finish();
    let what = format!("{level:?} {w}B lite={lite}");
    assert!(mst.done(), "{what}: not finished");
    assert!(tck.violations.is_empty(), "{what}: {:?}", tck.violations.iter().take(4).map(|v| v.to_string()).collect::<Vec<_>>());
    assert!(ack.violations.is_empty(), "{what}: {:?}", ack.violations.iter().take(4).map(|v| v.to_string()).collect::<Vec<_>>());
    assert!(mst.errors.is_empty(), "{what}: {:?}", mst.errors.iter().take(4).collect::<Vec<_>>());
    amba::trace::note(&(br.transfers, br.atomics));
    assert!(br.transfers > 300, "{what}: {}", br.transfers);
    if atom != Atom::Off {
        assert!(br.atomics > 20, "{what}: {atom:?} atomics carried out: {}", br.atomics);
    }
    for a in 0..0x1000u64 {
        assert_eq!(sub.mem.read_byte(a), mst.shadow().read_byte(a), "{what}: byte {a:#x}");
    }
}

/// TL-UH ArithmeticData / LogicalData through the bridge: as AXI5 atomics (Load / Swap) and as read-modify-write on an AXI4 subordinate; the
/// TileLink Master's scoreboard checks the old values and the final memory, the AXI memory must equal its shadow.
#[test]
fn tl_uh_atomics_through_the_bridge() {
    amba::trace::enable();
    for (w, seed) in [(4usize, 21u64), (8, 22), (16, 23)] {
        tl_to_axi_atomics(Level::Uh, w, false, seed, Atom::Rmw);
        tl_to_axi_atomics(Level::Uh, w, false, seed + 10, Atom::Axi5);
    }
    amba::trace::check(0xe69a0a5717c3ec8c);
}

#[test]
fn tl_ul_to_axi4_lite() {
    amba::trace::enable();
    tl_to_axi(Level::Ul, 4, true, 1);
    tl_to_axi(Level::Ul, 8, true, 2);
    amba::trace::check(0x9cf1765ede623978);
}

#[test]
fn tl_uh_to_axi4_with_bursts() {
    amba::trace::enable();
    tl_to_axi(Level::Uh, 4, false, 3);
    tl_to_axi(Level::Uh, 8, false, 4);
    tl_to_axi(Level::Uh, 16, false, 5);
    amba::trace::check(0xfbe62fb773477c9d);
}

/// AXI manager model -> AxiToTl -> TileLink slave model.
fn axi_to_tl(level: Level, w: usize, lite: bool, seed: u64) {
    axi_to_tl_kinds(level, w, lite, seed, false);
}

fn axi_to_tl_kinds(level: Level, w: usize, lite: bool, seed: u64, all_kinds: bool) {
    let cfg = TlCfg::new(level, w);
    let mut ac = if lite { AxiCfg::lite(w) } else { AxiCfg::axi4(w) };
    if !lite {
        ac.id_bits = 4;
    }
    let mut mc = MgrCfg::new(ac.clone());
    mc.seed = seed;
    mc.n_txns = 300;
    mc.fixed = all_kinds;
    mc.wrap = all_kinds;
    mc.narrow = all_kinds;
    mc.unaligned = all_kinds;
    mc.excl_pct = 0;
    mc.expect_excl = false;
    mc.max_len = 16;
    mc.addr_hi = 0x4000;
    mc.max_out_r = 2;
    mc.max_out_w = 2;
    let mut mgr = Manager::new(mc);
    let mut br = AxiToTl::new(cfg.clone(), lite);
    let mut sl = Slave::new(SlaveCfg::new(cfg.clone()));
    let mut lc = cfg.clone();
    lc.timeout = 5000;
    let mut tck = Checker::new(lc);
    let mut ack = AxiChecker::new(ac);
    for cyc in 0..amba::trace::limit(3_000_000) {
        let rst = cyc < 100;
        let (a, b) = (mgr.sig.clone(), br.axi.clone());
        let (m, s) = (br.master.out.clone(), sl.out.clone());
        ack.sample(!rst, &a, &b, &Xf::default());
        tck.sample(rst, &Link::of(&m, &s), &TlXf::default());
        mgr.clock(!rst, &b);
        br.clock(amba::trace::br_rst_hi(cyc, rst), &a, &s);
        sl.clock(rst, &m);
        if !rst && mgr.done() && br.idle() && sl.idle() {
            break;
        }
    }
    tck.finish();
    ack.finish();
    let what = format!("{level:?} {w}B lite={lite}");
    assert!(mgr.done(), "{what}: AXI manager not finished");
    assert!(tck.violations.is_empty(), "{what}: {:?}", tck.violations.iter().take(4).map(|v| v.to_string()).collect::<Vec<_>>());
    assert!(ack.violations.is_empty(), "{what}: {:?}", ack.violations.iter().take(4).map(|v| v.to_string()).collect::<Vec<_>>());
    assert!(mgr.errors.is_empty(), "{what}: {:?}", mgr.errors.iter().take(4).collect::<Vec<_>>());
    amba::trace::note(&(br.writes, br.reads, br.ops));
    assert!(br.writes > 20 && br.reads > 20, "{what}");
    if all_kinds {
        assert!(mgr.stats.narrow > 10 && mgr.stats.unaligned > 10 && mgr.stats.bursts[0] > 5 && mgr.stats.bursts[2] > 5, "{what}: {:?}", mgr.stats);
    }
}

#[test]
fn axi4_lite_to_tl_ul() {
    amba::trace::enable();
    axi_to_tl(Level::Ul, 4, true, 11);
    axi_to_tl(Level::Ul, 8, true, 12);
    amba::trace::check(0xfbf829dcb0ca76b8);
}

#[test]
fn axi4_to_tl_uh_bursts_split_into_aligned_operations() {
    amba::trace::enable();
    axi_to_tl(Level::Uh, 4, false, 13);
    axi_to_tl(Level::Uh, 8, false, 14);
    axi_to_tl(Level::Uh, 16, false, 15);
    amba::trace::check(0x2b50936d073e670b);
}

/// FIXED / WRAP bursts, narrow and unaligned transfers through AxiToTl (TL-UL and TL-UH).
#[test]
fn axi4_all_burst_kinds_to_tl() {
    amba::trace::enable();
    axi_to_tl_kinds(Level::Uh, 4, false, 31, true);
    axi_to_tl_kinds(Level::Uh, 8, false, 32, true);
    axi_to_tl_kinds(Level::Uh, 16, false, 33, true);
    axi_to_tl_kinds(Level::Ul, 4, false, 34, true);
    amba::trace::check(0x0ee39dfe287c56a0);
}

fn quiet<F: FnOnce()>(f: F) {
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f));
}

#[test]
fn reset_in_flight_tl_bridges() {
    amba::trace::enable();
    for at in [700u64, 1000, 1700, 2500] {
        amba::trace::reset_bridge_at(at);
        quiet(|| tl_to_axi(Level::Uh, 4, false, 3));
        quiet(|| tl_to_axi(Level::Ul, 4, true, 1));
        quiet(|| axi_to_tl_kinds(Level::Uh, 4, false, 7, true));
        quiet(|| axi_to_tl_kinds(Level::Ul, 4, true, 8, false));
    }
    amba::trace::check(0x53eac67572570a22);
}

#[test]
fn sweep_tl_bridges() {
    amba::trace::enable();
    amba::trace::cap_cycles(6000);
    for seed in 1..=4u64 {
        for w in [4usize, 8, 16] {
            quiet(|| tl_to_axi(Level::Uh, w, false, seed));
            quiet(|| axi_to_tl_kinds(Level::Uh, w, false, seed, true));
            quiet(|| axi_to_tl_kinds(Level::Uh, w, false, seed, false));
            quiet(|| tl_to_axi(Level::Ul, w, true, seed));
            quiet(|| axi_to_tl_kinds(Level::Ul, w, true, seed, false));
        }
    }
    amba::trace::check(0x705e276ad54bbb4d);
}

#[test]
fn sweep_tl2axi_with_axi_errors() {
    amba::trace::enable();
    amba::trace::cap_cycles(8000);
    amba::trace::set_errors(true);
    for seed in 1..=3u64 {
        for w in [4usize, 8] {
            quiet(|| tl_to_axi(Level::Uh, w, false, seed));
            quiet(|| tl_to_axi(Level::Ul, w, true, seed));
            quiet(|| tl_to_axi_atomics(Level::Uh, w, false, seed, Atom::Axi5));
        }
    }
    amba::trace::check(0x68bef289ebd4432d);
}
