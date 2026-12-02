// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! TL-UL / TL-UH Master and Slave model-to-model runs under the link checker (zero violations, scoreboard clean, memory equals the shadow).

use tilelink::harness::{Pair, Report};
use tilelink::master::{MasterCfg, Win};
use tilelink::slave::SlaveCfg;
use tilelink::*;

fn run(cfg: TlCfg, seed: u64, f: impl FnOnce(&mut MasterCfg, &mut SlaveCfg)) -> (Report, Pair) {
    let mut m = MasterCfg::new(cfg.clone());
    let mut s = SlaveCfg::new(cfg);
    m.seed = seed;
    s.seed = seed ^ 0x77;
    f(&mut m, &mut s);
    let mut p = Pair::new(m, s);
    let r = p.run(100, 600_000);
    (r, p)
}

fn assert_clean(r: &Report, what: &str) {
    assert!(r.clean(), "{what}: finished={} violations={:?} scoreboard={:?} mem={:?}", r.finished, r.violations.iter().take(5).map(|v| v.to_string()).collect::<Vec<_>>(), r.scoreboard.iter().take(5).collect::<Vec<_>>(), r.memory_mismatch);
}

#[test]
fn tl_ul_clean_over_widths() {
    amba::trace::enable();
    for (w, seed) in [(1usize, 1u64), (2, 2), (4, 3), (8, 4), (16, 5)] {
        let (r, p) = run(TlCfg::new(Level::Ul, w), seed, |m, _| m.n_ops = 500);
        assert_clean(&r, &format!("TL-UL {w}B"));
        assert!(p.mgr.stats.gets > 50 && p.mgr.stats.puts_full > 20 && p.mgr.stats.puts_partial > 10, "{:?}", p.mgr.stats);
        assert!(p.ck.stats.reordered > 0 || w == 1, "responses never reordered: {:?}", p.ck.stats);
    }
    amba::trace::check(0x3924e78816275d69);
}

#[test]
fn tl_uh_bursts_atomics_hints_clean() {
    amba::trace::enable();
    for (w, seed) in [(4usize, 11u64), (8, 12), (16, 13), (32, 14)] {
        let (r, p) = run(TlCfg::new(Level::Uh, w), seed, |m, _| m.n_ops = 600);
        assert_clean(&r, &format!("TL-UH {w}B"));
        let s = &p.mgr.stats;
        assert!(s.bursts > 20 && s.arith > 10 && s.logic > 10 && s.intents > 5, "{s:?}");
        assert!(p.ck.stats.bursts[0] > 10 && p.ck.stats.bursts[3] > 10, "{:?}", p.ck.stats);
    }
    amba::trace::check(0xc587e972da3ea59d);
}

#[test]
fn backpressure_and_ordering_variants() {
    amba::trace::enable();
    let (r, _) = run(TlCfg::new(Level::Uh, 8), 21, |m, s| {
        m.valid_pct = 100;
        m.d_ready_pct = 100;
        s.a_ready_pct = 100;
        s.lat = (1, 1);
        s.gap_pct = 0;
    });
    assert_clean(&r, "no backpressure");
    let (r, _) = run(TlCfg::new(Level::Uh, 8), 22, |m, s| {
        m.valid_pct = 40;
        m.d_ready_pct = 30;
        s.a_ready_pct = 30;
        s.lat = (5, 25);
        s.gap_pct = 50;
        s.reorder = false;
    });
    assert_clean(&r, "heavy backpressure, in order");
    let (r, p) = run(TlCfg::new(Level::Uh, 4), 23, |m, _| {
        m.max_out = 16;
    });
    assert_clean(&r, "16 outstanding");
    assert!(p.mgr.stats.max_inflight >= 8);
    amba::trace::check(0xaf9fab8d6b618076);
}

#[test]
fn denied_and_corrupt_windows() {
    amba::trace::enable();
    for level in [Level::Ul, Level::Uh] {
        let (r, p) = run(TlCfg::new(level, 8), 31, |m, s| {
            m.n_ops = 500;
            let d = vec![Win { lo: 0x400, hi: 0x500 }];
            let c = vec![Win { lo: 0x800, hi: 0x900 }];
            m.denied = d.clone();
            m.corrupt = c.clone();
            s.denied = d;
            s.corrupt = c;
        });
        assert_clean(&r, &format!("{level:?} denied / corrupt"));
        assert!(p.mgr.stats.denied > 5 && p.mgr.stats.corrupt > 5, "{:?}", p.mgr.stats);
        assert!(p.ck.stats.denied > 5 && p.ck.stats.corrupt_beats > 5);
    }
    amba::trace::check(0xcc11013e26ccd9db);
}

#[test]
fn atomic_known_answers() {
    amba::trace::enable();
    use tilelink::master::atomic;
    // ADD, MIN / MAX signed, MINU / MAXU unsigned on 1, 2, 4 bytes
    assert_eq!(atomic(true, ARITH_ADD, 2, &[0xff, 0xff, 0xff, 0xff], &[2, 0, 0, 0]), vec![1, 0, 0, 0]);
    assert_eq!(atomic(true, ARITH_MIN, 0, &[0xff], &[1]), vec![0xff]);
    assert_eq!(atomic(true, ARITH_MINU, 0, &[0xff], &[1]), vec![1]);
    assert_eq!(atomic(true, ARITH_MAX, 1, &[0xff, 0xff], &[1, 0]), vec![1, 0]);
    assert_eq!(atomic(true, ARITH_MAXU, 1, &[0xff, 0xff], &[1, 0]), vec![0xff, 0xff]);
    assert_eq!(atomic(false, LOGIC_XOR, 1, &[0xf0, 0x0f], &[0xff, 0xff]), vec![0x0f, 0xf0]);
    assert_eq!(atomic(false, LOGIC_OR, 0, &[0xf0], &[0x0f]), vec![0xff]);
    assert_eq!(atomic(false, LOGIC_AND, 0, &[0xf0], &[0x3c]), vec![0x30]);
    assert_eq!(atomic(false, LOGIC_SWAP, 0, &[0xf0], &[0x3c]), vec![0x3c]);
    amba::trace::check(0xcbf29ce484222325);
}
