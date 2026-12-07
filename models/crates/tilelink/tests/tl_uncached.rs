// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Uncached TL-UL / TL-UH masters next to caching clients on one coherent hub: their accesses to blocks the caches hold are made coherent
//! (probes before the memory access; or forwarded to the Trunk owner on channel B, TL 8.4), with the golden scoreboard as the judge.

use tilelink::cache::CacheFault;
use tilelink::check::Rule;
use tilelink::hub::HubFault;
use tilelink::sys::*;

fn run(cfg: SysCfg) -> (SysReport, TlSystem) {
    let mut s = TlSystem::new(cfg);
    let r = s.run(3_000_000);
    (r, s)
}

fn show(r: &SysReport) -> String {
    format!("finished={} violations={:?} scoreboard={:?}", r.finished, r.violations.iter().take(4).map(|(i, v)| format!("link{i}: {v}")).collect::<Vec<_>>(), r.scoreboard.iter().take(4).collect::<Vec<_>>())
}

fn mixed(w: usize, nc: usize, nu: usize, lines: usize, seed: u64, fwd: u32) -> SysCfg {
    let mut cfg = SysCfg::new(w, nc, lines, seed);
    cfg.n_uncached = nu;
    cfg.fwd_pct = fwd;
    cfg.n_ops = 400;
    cfg.uncached_ops = 400;
    cfg
}

#[test]
fn uncached_access_to_cached_blocks_is_coherent() {
    // TL-UH masters next to the caching clients on one hub: every access probes the holders before it executes on the memory
    for (w, nc, nu, lines, seed) in [(8usize, 2usize, 1usize, 3usize, 21u64), (16, 3, 2, 4, 22), (32, 2, 2, 2, 23), (64, 3, 1, 4, 24)] {
        let (r, s) = run(mixed(w, nc, nu, lines, seed, 0));
        assert!(r.clean(), "{w}B {nc}c+{nu}u: {}", show(&r));
        let st = &s.hub.stats;
        assert!(st.accesses > 100 && st.probed_for_access > 10 && st.hints > 5 && st.forwards == 0, "{w}B: hub stats {st:?}");
        assert!(s.masters.iter().all(|m| m.stats.ro_gets > 10 && m.stats.arith + m.stats.logic > 5 && m.stats.puts_partial > 5), "{w}B: master mix");
    }
}

#[test]
fn uncached_access_forwarded_on_channel_b_is_coherent() {
    // with a Trunk owner the hub forwards the access to it (Get / Put / atomic / Intent on B, AccessAck(Data) / HintAck on C): TL 8.4
    let mut total_fwd = 0;
    for (w, nc, nu, lines, seed) in [(8usize, 2usize, 1usize, 3usize, 31u64), (16, 3, 2, 4, 32), (32, 2, 2, 2, 33), (64, 3, 1, 4, 34)] {
        let (r, s) = run(mixed(w, nc, nu, lines, seed, 70));
        assert!(r.clean(), "{w}B {nc}c+{nu}u fwd: {}", show(&r));
        let st = &s.hub.stats;
        let (b, c) = s.checkers.iter().fold((0, 0), |a, k| (a.0 + k.stats.messages[1], a.1 + k.stats.messages[2]));
        let upd: u64 = s.caches.iter().map(|c| c.stats.updates).sum();
        assert!(st.forwards > 5 && upd > 3 && b > 10 && c > 10, "{w}B: forwards {} updates {upd} B {b} C {c}", st.forwards);
        total_fwd += st.forwards;
    }
    assert!(total_fwd > 40);
}

fn fault_run(fault: Fault, fwd: u32, seed: u64) -> (SysReport, TlSystem) {
    let mut cfg = mixed(16, 3, 2, 3, seed, fwd);
    cfg.fault = Some(fault);
    cfg.n_ops = 600;
    cfg.uncached_ops = 600;
    cfg.warm = 600;
    let (r, s) = run(cfg);
    assert!(s.fault_consumed(), "the fault was never exercised");
    (r, s)
}

#[test]
fn fault_uncached_write_without_probe_is_caught_by_the_golden_scoreboard() {
    let (r, _) = fault_run(Fault::Hub(HubFault::UncachedWriteNoProbe), 0, 51);
    assert!(r.scoreboard.iter().any(|e| e.contains("golden")), "{}", show(&r));
}

#[test]
fn fault_uncached_get_without_probe_is_caught_by_the_golden_scoreboard() {
    let (r, _) = fault_run(Fault::Hub(HubFault::UncachedGetNoProbe), 0, 52);
    assert!(r.scoreboard.iter().any(|e| e.contains("golden")), "{}", show(&r));
}

#[test]
fn fault_update_response_opcode_is_rule_u1() {
    let (r, _) = fault_run(Fault::Cache(CacheFault::BadUpdateOpcode), 90, 53);
    assert!(r.violations.iter().any(|(_, v)| v.rule == Rule::UpdateRespOpcode), "{}", show(&r));
}

#[test]
fn fault_update_response_size_is_rule_u2() {
    let (r, _) = fault_run(Fault::Cache(CacheFault::BadUpdateSize), 90, 54);
    assert!(r.violations.iter().any(|(_, v)| v.rule == Rule::UpdateRespSize), "{}", show(&r));
}

#[test]
fn golden_covers_the_words_of_an_agent_that_reports_nothing() {
    // the tap of an RTL client: its own words are learned from its write-backs, every other word it writes back is compared, its permissions
    // reach the single-writer check
    use tilelink::Perm;
    use tilelink::cache::{Golden, WORDS, init_line};
    let g = Golden::with_words(2, 2, WORDS);
    let mut l = init_line(1);
    assert!(g.observe_writeback(1, &l, 4..5, true).is_empty());
    l[4] = 0xdead_beef;
    assert!(g.observe_writeback(1, &l, 4..5, true).is_empty());
    assert_eq!(g.word(1, 4), 0xdead_beef, "the golden learned the client's word");
    l[0] ^= 1;
    assert_eq!(g.observe_writeback(1, &l, 4..5, true), vec![0], "a word the client does not own differs from the golden");
    // with the client's stores reported to the golden, its own word is compared too
    g.store(1, 4, 0x1111);
    let mut m = g.line(1);
    assert!(g.observe_writeback(1, &m, 4..5, false).is_empty());
    m[4] = 0x2222;
    assert_eq!(g.observe_writeback(1, &m, 4..5, false), vec![4], "a write-back that lost the client's last store");
    assert!(g.report_perm(0, 1, Perm::T).is_empty());
    assert!(!g.report_perm(1, 1, Perm::B).is_empty(), "a Branch copy next to a Trunk copy violates single-writer");
}

#[test]
fn forwarded_accesses_cover_every_opcode_and_survive_a_release_crossing() {
    // fwd 95%: a Trunk owner that released the block while a request was on its way answers "not performed"; for a write the hub then probes the
    // copy the owner kept (Release TtoB) down to None before it writes the memory
    let (mut ops, mut fallbacks, mut not_performed, mut reprobes) = ([0u64; 6], 0u64, 0u64, 0u64);
    for seed in 60..140u64 {
        let mut cfg = mixed(8 + 8 * (seed as usize % 2), 3, 2, 2, seed, 95);
        cfg.n_ops = 500;
        cfg.uncached_ops = 500;
        let (r, s) = run(cfg);
        assert!(r.clean(), "seed {seed}: {}", show(&r));
        for (k, v) in s.hub.stats.fwd_ops.iter().enumerate() {
            ops[k] += v;
        }
        fallbacks += s.hub.stats.forward_fallbacks;
        reprobes += s.hub.stats.forward_reprobes;
        not_performed += s.caches.iter().map(|c| c.stats.updates_not_performed).sum::<u64>();
    }
    assert!(ops.iter().all(|&n| n > 0), "forwards per opcode (PutFull, PutPartial, Arith, Logic, Get, Intent): {ops:?}");
    assert!(fallbacks > 0 && not_performed > 0 && reprobes > 0, "no release crossing was exercised: fallbacks {fallbacks}, not performed {not_performed}, re-probed writes {reprobes}");
}
