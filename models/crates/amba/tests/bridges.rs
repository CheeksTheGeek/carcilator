// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The protocol bridges end to end with a checker on every interface: AHB -> APB (N Completers, ERROR mapping), AXI4-Lite -> APB (reusing
//! the AXI Lite driver), AXI4 -> AHB (reusing the AXI Manager; INCR split at 1KB, WRAP, FIXED, narrow, sparse strobes).

use amba::ahb::check::Checker as AhbChecker;
use amba::ahb::mgr::{Manager as AhbMgr, MgrCfg as AhbMgrCfg};
use amba::ahb::sub::{SubCfg, Subordinate};
use amba::ahb::{AhbCfg, AhbXf};
use amba::apb::{ApbCfg, ApbXf, Checker as ApbChecker, CmpCfg, Completer, ErrWin, Version};
use amba::bridge::*;
use amba::check::Checker as AxiChecker;
use amba::lite::LiteDriver;
use amba::mgr::{Manager as AxiMgr, MgrCfg as AxiMgrCfg};
use amba::{Cfg, Xf};

const WINDOW: u64 = 0x800;

fn ahb_apb(seed: u64, apb_ver: Version, bus: usize, err: bool) -> (AhbMgr, AhbApb, Vec<Completer>, AhbChecker, Vec<ApbChecker>, u64) {
    let ahb = AhbCfg { secure: true, ..AhbCfg::lite(bus) };
    let ahb = AhbCfg { excl: false, ..ahb };
    let mut apb = ApbCfg::new(apb_ver, 4);
    apb.timeout = 1000;
    let cfg = AhbApbCfg { ahb: ahb.clone(), apb: apb.clone(), n_sel: 2, region: WINDOW, base: 0 };
    let mut m = AhbMgrCfg::stress(ahb.clone(), seed);
    m.excl_pct = 0;
    m.addr_lo = 0;
    m.addr_hi = 2 * WINDOW;
    m.mem_size = 2 * WINDOW;
    m.unmapped_pct = if err { 10 } else { 0 };
    m.max_size = 2;
    // APB2 / APB3 have no PSTRB: sub-word writes cannot be bridged (listed gap), so those runs use word accesses only
    m.narrow = apb_ver >= Version::Apb4;
    m.n_txns = 400;
    m.cancel_pct = 40;
    m.err = if err { vec![amba::ahb::sub::ErrRange { lo: 0x40, hi: 0x80, read: true, write: true }, amba::ahb::sub::ErrRange { lo: WINDOW + 0x40, hi: WINDOW + 0x80, read: true, write: true }] } else { Vec::new() };
    let cmps: Vec<Completer> = (0..2)
        .map(|i| {
            let mut c = CmpCfg::new(apb.clone());
            c.seed = seed + i as u64;
            c.waits = (0, 3);
            c.err = if err { vec![ErrWin { lo: i as u64 * WINDOW + 0x40, hi: i as u64 * WINDOW + 0x80, read: true, write: true }] } else { Vec::new() };
            c.mem_base = i as u64 * WINDOW;
            c.noise = true;
            Completer::new(c)
        })
        .collect();
    let mut ck_cfg = ahb.clone();
    ck_cfg.timeout = 2000;
    (AhbMgr::new(m), AhbApb::new(cfg), cmps, AhbChecker::new(ck_cfg), (0..2).map(|_| ApbChecker::new(apb.clone())).collect(), seed)
}

fn run_ahb_apb(seed: u64, ver: Version, bus: usize, err: bool) -> (String, u64, u64) {
    let (mut mgr, mut br, mut cmps, mut ck, mut ackp, _) = ahb_apb(seed, ver, bus, err);
    let mut problems = Vec::new();
    for cyc in 0..amba::trace::limit(400_000) {
        let rn = cyc >= 3;
        let m = mgr.sig.clone();
        let s = br.ahb.clone();
        ck.sample(rn, &m, &s, &AhbXf::default());
        for (i, c) in cmps.iter().enumerate() {
            ackp[i].sample(rn, &br.apb_for(i), &c.sig, &ApbXf::default());
        }
        // the APB response seen by the bridge is the selected Completer's (PSEL decode is registered with the bridge)
        let sel = br.psel.iter().position(|&p| p).unwrap_or(0);
        let apb_s = cmps[sel].sig.clone();
        let apb_m: Vec<_> = (0..2).map(|i| br.apb_for(i)).collect();
        mgr.clock(rn, &s);
        br.clock(amba::trace::br_rst(cyc, rn), &m, true, s.hready, &apb_s);
        for (i, c) in cmps.iter_mut().enumerate() {
            c.clock(rn, &apb_m[i]);
        }
        if mgr.done() && br.idle() {
            break;
        }
    }
    ck.finish();
    for c in &mut ackp {
        c.finish();
    }
    problems.extend(ck.violations.iter().take(3).map(|v| v.to_string()));
    for c in &ackp {
        problems.extend(c.violations.iter().take(3).map(|v| v.to_string()));
    }
    problems.extend(mgr.errors.iter().take(3).cloned());
    if !mgr.done() {
        problems.push("manager did not finish".into());
    }
    // memory equality outside error windows is implied by the read-back scoreboard; also check the APB side saw the traffic
    amba::trace::note(&(br.transfers, br.errors));
    let (tr, er) = (br.transfers, br.errors);
    (problems.join(" | "), tr, er)
}

#[test]
fn ahb_to_apb_clean_all_apb_versions() {
    amba::trace::enable();
    for ver in [Version::Apb3, Version::Apb4] {
        for bus in [4usize, 8] {
            let (p, tr, _) = run_ahb_apb(3 + bus as u64, ver, bus, false);
            assert!(p.is_empty(), "{ver:?} {bus}: {p}");
            assert!(tr > 400);
        }
    }
    // APB2: no PREADY / PSLVERR (two-cycle transfers)
    let (p, tr, _) = run_ahb_apb(9, Version::Apb2, 4, false);
    assert!(p.is_empty(), "{p}");
    assert!(tr > 400);
    amba::trace::check(0x6df3ca314b1bc7ea);
}

#[test]
fn ahb_to_apb_maps_pslverr_and_decode_errors_to_hresp() {
    amba::trace::enable();
    let (p, tr, er) = run_ahb_apb(5, Version::Apb4, 4, true);
    assert!(p.is_empty(), "{p}");
    assert!(tr > 300 && er > 10, "transfers {tr} errors {er}");
    amba::trace::check(0xc28442bad6ac3341);
}

#[test]
fn axi_lite_to_apb_reuses_the_lite_driver() {
    amba::trace::enable();
    // APB4: the driver writes with sparse strobes, which need PSTRB
    for ver in [Version::Apb4, Version::Apb5] {
        let axi = Cfg::lite(4);
        let mut apb = ApbCfg::new(ver, 4);
        apb.timeout = 1000;
        let mut drv = LiteDriver::new(axi.clone(), 7, 0, 32, 0, 120);
        drv.mgr.valid_pct = 60;
        drv.mgr.ready_pct = 70;
        let mut br = AxiLiteApb::new(axi.clone(), apb.clone());
        br.window = Some((0, 32 * 4));
        let mut c = CmpCfg::new(apb.clone());
        c.waits = (0, 3);
        c.noise = true;
        let mut cmp = Completer::new(c);
        let mut ck_axi = AxiChecker::new({
            let mut c = axi.clone();
            c.timeout = 2000;
            c
        });
        let mut ck_apb = ApbChecker::new(apb);
        for cyc in 0..200_000u64 {
            let rn = cyc >= 3;
            let (m, s) = (drv.mgr.sig.clone(), br.axi.clone());
            ck_axi.sample(rn, &m, &s, &Xf::default());
            ck_apb.sample(rn, &br.apb, &cmp.sig, &ApbXf::default());
            let (am, cs) = (br.apb.clone(), cmp.sig.clone());
            drv.clock(rn, &s);
            br.clock(rn, &m, &cs);
            cmp.clock(rn, &am);
            if drv.done() && br.idle() {
                break;
            }
        }
        ck_axi.finish();
        ck_apb.finish();
        assert!(drv.done(), "{ver:?}: driver did not finish");
        assert!(drv.errors().is_empty(), "{ver:?}: {:?}", drv.errors());
        assert!(ck_axi.violations.is_empty(), "{ver:?}: {:?}", ck_axi.violations.first().map(|v| v.to_string()));
        assert!(ck_apb.violations.is_empty(), "{ver:?}: {:?}", ck_apb.violations.first().map(|v| v.to_string()));
        amba::trace::note(&(br.transfers, br.errors));
        assert!(br.transfers >= 120, "{}", br.transfers);
    }
    amba::trace::check(0x2cd14f8c9e0f0e25);
}

#[test]
fn axi_lite_to_apb_maps_pslverr_to_slverr() {
    amba::trace::enable();
    let axi = Cfg::lite(4);
    let apb = ApbCfg::new(Version::Apb4, 4);
    let mut br = AxiLiteApb::new(axi.clone(), apb.clone());
    let mut c = CmpCfg::new(apb);
    c.err = vec![ErrWin { lo: 0x10, hi: 0x20, read: true, write: true }];
    let mut cmp = Completer::new(c);
    let mut mgr = amba::lite::LiteManager::new(axi, 1);
    mgr.push(amba::lite::LiteOp::Write { addr: 0x14, data: vec![1, 2, 3, 4], strb: 0xf });
    mgr.push(amba::lite::LiteOp::Read { addr: 0x14 });
    mgr.push(amba::lite::LiteOp::Write { addr: 0x04, data: vec![5, 6, 7, 8], strb: 0xf });
    mgr.push(amba::lite::LiteOp::Read { addr: 0x04 });
    for cyc in 0..500u64 {
        let rn = cyc >= 2;
        let (m, s) = (mgr.sig.clone(), br.axi.clone());
        let (am, cs) = (br.apb.clone(), cmp.sig.clone());
        mgr.clock(rn, &s);
        br.clock(rn, &m, &cs);
        cmp.clock(rn, &am);
    }
    use amba::lite::LiteResult::*;
    // reads and writes complete independently: look results up by kind and address
    assert_eq!(mgr.results.len(), 4);
    let w = |a: u64| mgr.results.iter().find_map(|r| if let Write { addr, resp } = r { (*addr == a).then_some(*resp) } else { None });
    let r = |a: u64| mgr.results.iter().find_map(|x| if let Read { addr, resp, data } = x { (*addr == a).then(|| (*resp, data.clone())) } else { None });
    assert_eq!(w(0x14), Some(2));
    assert_eq!(r(0x14).map(|x| x.0), Some(2));
    assert_eq!(w(0x04), Some(0));
    assert_eq!(r(0x04), Some((0, vec![5, 6, 7, 8])));
    amba::trace::check(0xcbf29ce484222325);
}

fn axi_ahb(seed: u64, bytes: usize, err: bool) -> (u64, u64, u64, String) {
    let axi = Cfg::axi4(bytes);
    let ahb = AhbCfg { ext_mem: false, ..AhbCfg::ahb5(bytes) };
    let mut mc = AxiMgrCfg::stress(axi.clone(), seed);
    mc.excl_pct = 0;
    mc.unaligned = false;
    mc.w_lead_pct = 0;
    mc.aw_lag_max = 0;
    mc.n_txns = 300;
    mc.addr_hi = 0x4000;
    mc.max_len = 64;
    if err {
        mc.err = vec![amba::sub::ErrRange { lo: 0x1000, hi: 0x1100, read: true, write: true, resp: amba::SLVERR, beat: None }];
    }
    let mut sc = SubCfg::stress(ahb.clone(), seed + 9);
    sc.mem_size = 0;
    if err {
        sc.err = vec![amba::ahb::sub::ErrRange { lo: 0x1000, hi: 0x1100, read: true, write: true }];
    }
    let mut mgr = AxiMgr::new(mc);
    let mut br = AxiAhb::new(axi.clone(), ahb.clone());
    let mut sub = Subordinate::new(sc);
    let mut ck_axi = AxiChecker::new({
        let mut c = axi;
        c.timeout = 4000;
        c
    });
    let mut ahb_ck = AhbChecker::new({
        let mut c = ahb;
        c.timeout = 4000;
        c
    });
    for cyc in 0..amba::trace::limit(2_000_000) {
        let rn = cyc >= 3;
        let (m, s) = (mgr.sig.clone(), br.axi.clone());
        let (hm, hs) = (br.ahb.sig.clone(), sub.sig.clone());
        ck_axi.sample(rn, &m, &s, &Xf::default());
        ahb_ck.sample(rn, &hm, &hs, &AhbXf::default());
        mgr.clock(rn, &s);
        br.clock(amba::trace::br_rst(cyc, rn), &m, &hs);
        sub.clock(rn, &hm, true, hs.hready);
        if mgr.done() && br.idle() {
            break;
        }
    }
    ck_axi.finish();
    ahb_ck.finish();
    let mut problems = Vec::new();
    problems.extend(ck_axi.violations.iter().take(3).map(|v| v.to_string()));
    problems.extend(ahb_ck.violations.iter().take(3).map(|v| v.to_string()));
    problems.extend(mgr.errors.iter().take(3).cloned());
    if !mgr.done() {
        problems.push("AXI manager did not finish".into());
    }
    if !err {
        let (lo, hi) = (0u64, 0x4000u64);
        if let Some(a) = (lo..hi).find(|&a| sub.mem.read_byte(a) != mgr.shadow().read_byte(a)) {
            problems.push(format!("memory mismatch at {a:#x}"));
        }
    }
    amba::trace::note(&(br.split_1kb, br.bursts, br.errors));
    (br.split_1kb, br.bursts.iter().filter(|&&b| b > 0).count() as u64, br.errors, problems.join(" | "))
}

#[test]
fn axi4_to_ahb_splits_at_1kb_and_maps_bursts() {
    amba::trace::enable();
    for (seed, bytes) in [(1u64, 8usize), (2, 4), (3, 16)] {
        let (split, kinds, _, p) = axi_ahb(seed, bytes, false);
        assert!(p.is_empty(), "{bytes}: {p}");
        assert!(split > 0, "no INCR burst was split at 1KB");
        assert!(kinds >= 6, "only {kinds} AHB burst kinds used");
    }
    amba::trace::check(0x8f7257f0f95f0924);
}

#[test]
fn axi4_to_ahb_maps_ahb_error_to_slverr() {
    amba::trace::enable();
    let (_, _, errs, p) = axi_ahb(4, 8, true);
    assert!(p.is_empty(), "{p}");
    assert!(errs > 0);
    amba::trace::check(0xa649b136d483fb0e);
}

fn quiet<F: FnOnce()>(f: F) {
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f));
}

/// Each bridge is reset alone while transactions are in flight (its peers are not): the pins afterwards are pinned (`amba::trace`). The runs end in errors of their managers, which is not
/// what is judged here.
#[test]
fn reset_in_flight_ahb_apb_and_axi_ahb() {
    amba::trace::enable();
    for at in [300u64, 650, 1000, 1700] {
        amba::trace::reset_bridge_at(at);
        quiet(|| {
            run_ahb_apb(5, Version::Apb4, 4, true);
        });
        quiet(|| {
            axi_ahb(3, 4, true);
        });
    }
    amba::trace::check(0x07508e20a26fa4c1);
}

/// A sweep over the AHB -> APB (versions, bus widths, errors) and AXI -> AHB (widths, errors) configurations with a cycle cap: the pins of every run are pinned.
#[test]
fn sweep_ahb_bridges() {
    amba::trace::enable();
    amba::trace::cap_cycles(6000);
    for seed in 1..=6u64 {
        for ver in [Version::Apb2, Version::Apb3, Version::Apb4] {
            for bus in [4usize, 8] {
                for err in [false, true] {
                    quiet(|| {
                        run_ahb_apb(seed, ver, bus, err);
                    });
                }
            }
        }
        for bytes in [4usize, 8] {
            for err in [false, true] {
                quiet(|| {
                    axi_ahb(seed, bytes, err);
                });
            }
        }
    }
    amba::trace::check(0x9e5edb3619dd39b4);
}
