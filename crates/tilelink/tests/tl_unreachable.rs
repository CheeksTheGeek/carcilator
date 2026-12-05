// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The proof test of the one state that `flush_check` of `sys.rs` and `topo.rs` cannot be shown a difference in by any run of the models:
//! two dirty copies of one block.
//!
//! The mutants `dirty.len() > 1` -> `> 2` (sys.rs, topo.rs) differ from the original only when exactly two caches hold a dirty copy of one block and the first
//! equals the golden. This file shows, cycle by cycle over seeded runs of every topology, that this state is never reached:
//!
//! * a copy is dirty only while its cache holds the block in Trunk (TL 8.4: write permission; `cache.rs` sets `dirty` only under `perm == T`, the three store sites
//!   and the forwarded write, and clears it whenever the permission drops: the ReleaseData and the ProbeAck with data);
//! * at most one cache holds Trunk of a block, and a Trunk holder has no other holder (TL 8.3, the single-writer / multiple-reader invariant, which
//!   `Golden::report` checks at every change: `tl_golden_logic`);
//! * hence at most one copy is dirty at any cycle, and `flush_check` reaches its `dirty.len() > 1` operand only with `len` 0 or 1.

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
