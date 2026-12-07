// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Manager model <-> Subordinate model with the protocol checker watching: the positive streams.

use amba::harness::{Pair, Report};
use amba::mgr::MgrCfg;
use amba::sub::{ErrRange, SubCfg};
use amba::*;

fn run(m: MgrCfg, s: SubCfg) -> (Report, Pair) {
    let mut p = Pair::new(m, s);
    let r = p.run(3, 400_000);
    (r, p)
}

fn assert_clean(r: &Report, what: &str) {
    assert!(r.finished, "{what}: did not finish in {} cycles", r.cycles);
    assert!(r.violations.is_empty(), "{what}: checker: {}", r.violations.iter().take(5).map(|v| v.to_string()).collect::<Vec<_>>().join("\n"));
    assert!(r.scoreboard.is_empty(), "{what}: scoreboard: {:#?}", &r.scoreboard[..r.scoreboard.len().min(5)]);
    assert!(r.memory_mismatch.is_none(), "{what}: memory differs at {:?}", r.memory_mismatch);
}

fn stress_pair(cfg: Cfg, seed: u64, n: u32) -> (MgrCfg, SubCfg) {
    let mut m = MgrCfg::stress(cfg.clone(), seed);
    m.n_txns = n;
    let s = SubCfg::stress(cfg, seed.wrapping_mul(7) + 3);
    (m, s)
}

fn assert_exercised(p: &Pair) {
    let st = &p.ck.stats;
    // backpressure and gaps in both directions on every channel that carried traffic
    for (i, name) in ["AW", "W", "B", "AR", "R"].iter().enumerate() {
        assert!(st.hs[i] > 0, "{name}: no traffic");
        assert!(st.valid_stall[i] > 0, "{name}: VALID never waited for READY (no backpressure)");
        assert!(st.idle[i] > 0, "{name}: VALID never idle");
    }
    for i in [0usize, 1, 3] {
        assert!(st.ready_idle[i] > 0, "channel {i}: READY never high without VALID");
    }
}

#[test]
fn axi4_stress_all_features() {
    for seed in 1..=4u64 {
        let (m, s) = stress_pair(Cfg::axi4(8), seed, 400);
        let (r, p) = run(m, s);
        assert_clean(&r, &format!("axi4 seed {seed}"));
        assert_exercised(&p);
        let ms = &p.mgr.stats;
        assert!(ms.bursts.iter().all(|&n| n > 0), "all burst types issued: {:?}", ms.bursts);
        assert!(ms.narrow > 0 && ms.unaligned > 0, "narrow/unaligned exercised");
        assert!(ms.excl_ok > 0 && ms.excl_failed > 0, "exclusive success and failure exercised: {ms:?}");
        assert!(ms.max_out_r > 1 && ms.max_out_w > 1, "outstanding transactions");
        assert!(p.sub.stats.max_read_overlap > 1);
    }
}

#[test]
fn write_data_leads_address() {
    for proto in [Proto::Axi3, Proto::Axi4, Proto::Axi5] {
        let (mut m, mut s) = stress_pair(Cfg::new(proto, 8), 31, 300);
        m.w_lead_pct = 100;
        m.aw_lag_max = 12;
        m.max_len = 4; // short bursts: the next burst's data starts while its address is still held back
        m.max_out_w = 8;
        s.awready_pct = 20;
        s.wready_pct = 90;
        s.wbuf = 32;
        let (r, p) = run(m, s);
        assert_clean(&r, &format!("{proto:?} W before AW"));
        assert!(p.mgr.stats.w_before_aw > 20, "{proto:?}: write data led its address only {} times", p.mgr.stats.w_before_aw);
    }
}

#[test]
fn all_widths_and_protocols() {
    for bus in [1usize, 2, 4, 8, 16, 32, 64, 128] {
        for proto in [Proto::Axi3, Proto::Axi4, Proto::Axi5] {
            let cfg = Cfg::new(proto, bus);
            let (m, s) = stress_pair(cfg, bus as u64 + 11, 150);
            let (r, _) = run(m, s);
            assert_clean(&r, &format!("{proto:?} {bus}B"));
        }
    }
}

#[test]
fn axi5_atomics_and_unique_id() {
    for bus in [4usize, 8, 16, 32] {
        let mut cfg = Cfg::axi5(bus);
        cfg.unique_id = true;
        let (mut m, s) = stress_pair(cfg, 5 + bus as u64, 500);
        m.atomic_pct = 30;
        m.n_atomic_ids = 3;
        let (r, p) = run(m, s);
        assert_clean(&r, &format!("axi5 {bus}B"));
        assert!(p.mgr.stats.atomics > 20, "atomics issued: {}", p.mgr.stats.atomics);
        assert!(p.sub.stats.atomics > 20);
    }
}

#[test]
fn axi3_write_interleave_and_locked_free_traffic() {
    let mut cfg = Cfg::axi3(8);
    cfg.write_interleave_depth = 3;
    let (mut m, s) = stress_pair(cfg, 9, 300);
    m.w_interleave = true;
    let (r, p) = run(m, s);
    assert_clean(&r, "axi3 interleave");
    assert!(p.mgr.stats.writes > 50);
}

#[test]
fn read_interleaving_disabled_is_honoured() {
    let mut cfg = Cfg::axi5(8);
    cfg.read_interleave = false;
    let (m, s) = stress_pair(cfg, 21, 300);
    assert!(!s.interleave);
    let (r, _) = run(m, s);
    assert_clean(&r, "no read interleave");
}

#[test]
fn read_interleaving_happens_when_allowed() {
    let cfg = Cfg::axi4(8);
    let (m, mut s) = stress_pair(cfg.clone(), 3, 300);
    s.interleave = true;
    // count beats of different IDs alternating inside a burst
    let mut p = Pair::new(m, s);
    let mut interleaved = false;
    let mut open: Option<u32> = None;
    for _ in 0..3 {
        p.step(false);
    }
    for _ in 0..100_000 {
        p.step(true);
        let (v, rdy, id, last) = (p.sub.sig.rvalid, p.mgr.sig.rready, p.sub.sig.r.id, p.sub.sig.r.last);
        if v && rdy {
            if let Some(o) = open
                && o != id
            {
                interleaved = true;
            }
            open = if last { None } else { Some(id) };
        }
        if p.mgr.done() && p.sub.idle() {
            break;
        }
    }
    assert!(interleaved, "the Subordinate never interleaved read data");
    assert!(p.ck.violations.is_empty());
}

#[test]
fn error_injection_slverr_decerr_and_per_beat() {
    let cfg = Cfg::axi4(8);
    let (mut m, mut s) = stress_pair(cfg, 6, 400);
    let errs = vec![
        ErrRange { lo: 0x2000, hi: 0x3000, resp: SLVERR, read: true, write: true, beat: None },
        ErrRange { lo: 0x5000, hi: 0x6000, resp: DECERR, read: true, write: false, beat: None },
        ErrRange { lo: 0x8000, hi: 0x9000, resp: SLVERR, read: true, write: false, beat: Some(1) },
    ];
    s.err = errs.clone();
    m.err = errs;
    let (r, p) = run(m, s);
    assert!(r.finished && r.violations.is_empty() && r.scoreboard.is_empty(), "{:?} {:?}", r.violations.first().map(|v| v.to_string()), r.scoreboard.first());
    assert!(p.mgr.stats.err_resp > 5, "error responses seen: {}", p.mgr.stats.err_resp);
}

#[test]
fn decerr_outside_memory_window() {
    let cfg = Cfg::axi4(4);
    let (mut m, mut s) = stress_pair(cfg, 2, 200);
    s.mem_base = 0;
    s.mem_size = 0x8000;
    m.mem_base = 0;
    m.mem_size = 0x8000;
    let (r, p) = run(m, s);
    assert!(r.finished && r.violations.is_empty() && r.scoreboard.is_empty());
    assert!(p.mgr.stats.err_resp > 5);
}

#[test]
fn exclusive_unsupported_subordinate() {
    let cfg = Cfg::axi4(8);
    let (mut m, mut s) = stress_pair(cfg, 8, 300);
    m.expect_excl = false;
    s.exclusive = false;
    let (r, p) = run(m, s);
    assert_clean(&r, "no exclusive support");
    assert_eq!(p.mgr.stats.excl_ok, 0);
}

#[test]
fn no_reordering_sequential_subordinate() {
    let cfg = Cfg::axi4(16);
    let mut m = MgrCfg::new(cfg.clone());
    m.n_txns = 200;
    let s = SubCfg::new(cfg);
    let (r, _) = run(m, s);
    assert_clean(&r, "ideal channels");
}
