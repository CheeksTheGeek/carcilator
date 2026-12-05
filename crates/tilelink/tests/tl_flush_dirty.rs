// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! `flush_check` of `sys.rs` and `topo.rs` and its "dirty copies" rule: a block with two dirty copies is an error whatever the data (TL 8.3, the
//! single-writer / multiple-reader invariant; `Golden::report` is the per-change check, `flush_check` the end-of-run one).
//!
//! * `two_dirty_copies_are_reported_by_flush_check_*`: the injected fault `HubFault::MissingProbe` (a holder is not probed when write permission is
//!   granted) does reach exactly two dirty copies of one block with the first copy equal to the golden line (found by sweeping seeds); `flush_check`
//!   called at that moment must report the block. This kills `dirty.len() > 1` -> `> 2` of both models (it is *not* unreachable: the earlier label
//!   "UNREACHABLE" was wrong for fault runs).
//! * the sweeps of clean runs: at most one dirty copy per block in every cycle, and a copy is dirty only under Trunk (`cache.rs` sets `dirty` only
//!   under `perm == T`), supporting evidence that a fault-free run never reaches the state.

use tilelink::hub::HubFault;
use tilelink::cache::Cache;
use tilelink::sys::*;
use tilelink::topo::*;
use tilelink::*;

fn check(caches: &[Cache], n_lines: usize, what: &str, cycle: u64) {
    for line in 0..n_lines {
        let dirty: Vec<usize> = (0..caches.len()).filter(|&i| caches[i].dirty(line)).collect();
        assert!(dirty.len() <= 1, "{what}: cycle {cycle}: block {line} is dirty in {dirty:?}");
        for &i in &dirty {
            assert_eq!(caches[i].perm(line), Perm::T, "{what}: cycle {cycle}: cache {i} holds block {line} dirty without Trunk");
        }
        let trunk = (0..caches.len()).filter(|&i| caches[i].perm(line) == Perm::T).count();
        let any = (0..caches.len()).filter(|&i| caches[i].perm(line) != Perm::N).count();
        assert!(trunk <= 1 && (trunk == 0 || any == 1), "{what}: cycle {cycle}: block {line}: {trunk} Trunk holders of {any}");
    }
}

#[test]
fn at_most_one_dirty_copy_of_a_block_in_every_cycle_of_the_flat_systems() {
    let mut seen_dirty = 0u64;
    for seed in 1..=12u64 {
        for (clients, lines, unc) in [(2usize, 2usize, 0usize), (3, 2, 0), (4, 1, 0), (3, 3, 1)] {
            let mut cfg = SysCfg::new(16, clients, lines, seed);
            cfg.n_ops = 120;
            cfg.n_uncached = unc;
            cfg.uncached_ops = 80;
            cfg.fwd_pct = if seed % 2 == 0 { 40 } else { 0 };
            let mut s = TlSystem::new(cfg);
            for _ in 0..100 {
                s.step(true);
            }
            let mut c = 0;
            while !s.done() && c < 60_000 {
                s.step(false);
                c += 1;
                check(&s.caches, lines, "flat", s.cycles);
                seen_dirty += (0..lines).filter(|&l| s.caches.iter().any(|k| k.dirty(l))).count() as u64;
            }
            assert!(s.done(), "flat {clients}x{lines} seed {seed} did not finish");
        }
    }
    assert!(seen_dirty > 1000, "the runs must have dirty copies for the check to mean anything ({seen_dirty})");
}

#[test]
fn at_most_one_dirty_copy_of_a_block_in_every_cycle_of_the_hierarchical_systems() {
    let mut seen_dirty = 0u64;
    for seed in 1..=8u64 {
        for (caches, unc, hubs, lph) in [(2usize, 0usize, 2usize, 1usize), (3, 1, 2, 2), (4, 0, 1, 2)] {
            let mut cfg = HierCfg::new(16, caches, unc, hubs, lph, seed);
            cfg.n_ops = 120;
            cfg.fwd_pct = if seed % 2 == 0 { 40 } else { 0 };
            let n_lines = cfg.n_lines();
            let mut s = HierSystem::new(cfg);
            for _ in 0..100 {
                s.step(true);
            }
            let mut c = 0;
            while !s.done() && c < 60_000 {
                s.step(false);
                c += 1;
                check(&s.caches, n_lines, "hier", s.cycles);
                seen_dirty += (0..n_lines).filter(|&l| s.caches.iter().any(|k| k.dirty(l))).count() as u64;
            }
            assert!(s.done(), "hier seed {seed} did not finish");
        }
    }
    assert!(seen_dirty > 500, "the runs must have dirty copies for the check to mean anything ({seen_dirty})");
}

#[test]
fn two_dirty_copies_are_reported_by_flush_check_of_the_flat_system() {
    let mut checked = 0;
    for seed in 1..=40u64 {
        for (clients, lines) in [(2usize, 2usize), (3, 1)] {
            let mut cfg = SysCfg::new(16, clients, lines, seed);
            cfg.n_ops = 150;
            cfg.fault = Some(Fault::Hub(HubFault::MissingProbe));
            let mut s = TlSystem::new(cfg);
            for _ in 0..100 {
                s.step(true);
            }
            let mut c = 0;
            while !s.done() && c < 80_000 && checked < 3 {
                s.step(false);
                c += 1;
                for line in 0..lines {
                    let d: Vec<usize> = (0..clients).filter(|&i| s.caches[i].dirty(line)).collect();
                    if d.len() == 2 && s.caches[d[0]].line_data(line) == s.golden.line(line) {
                        let e = s.flush_check();
                        let want = format!("line {line}: dirty copies {d:?} differ from the golden line");
                        assert!(e.contains(&want), "seed {seed} cycle {}: {want:?} not in {e:?}", s.cycles);
                        checked += 1;
                    }
                }
            }
        }
    }
    assert!(checked >= 3, "the fault must reach two dirty copies ({checked})");
}

#[test]
fn two_dirty_copies_are_reported_by_flush_check_of_the_hierarchical_system() {
    let mut checked = 0;
    for seed in 1..=40u64 {
        for (caches, hubs, lph) in [(2usize, 1usize, 1usize), (3, 2, 1), (4, 1, 2)] {
            let mut cfg = HierCfg::new(16, caches, 0, hubs, lph, seed);
            cfg.n_ops = 150;
            cfg.fault = Some(HierFault::Hub(HubFault::MissingProbe));
            let nl = cfg.n_lines();
            let mut s = HierSystem::new(cfg);
            for _ in 0..100 {
                s.step(true);
            }
            let mut c = 0;
            while !s.done() && c < 80_000 && checked < 3 {
                s.step(false);
                c += 1;
                for line in 0..nl {
                    let d: Vec<usize> = (0..caches).filter(|&i| s.caches[i].dirty(line)).collect();
                    if d.len() == 2 && s.caches[d[0]].line_data(line) == s.golden.line(line) {
                        let e = s.flush_check();
                        let want = format!("line {line}: dirty copies {d:?} differ from the golden line");
                        assert!(e.contains(&want), "seed {seed} cycle {}: {want:?} not in {e:?}", s.cycles);
                        checked += 1;
                    }
                }
            }
        }
    }
    assert!(checked >= 3, "the fault must reach two dirty copies ({checked})");
}
