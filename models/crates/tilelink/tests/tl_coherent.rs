// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! TL-C coherent system runs: N caching clients and the hub under one link checker per link and the golden scoreboard; fault runs that
//! the checkers and the scoreboard must catch (by rule ID or scoreboard line).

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

#[test]
fn coherent_systems_clean() {
    for (w, n, lines, seed) in [(8usize, 2usize, 4usize, 1u64), (16, 3, 6, 2), (32, 4, 8, 3), (8, 4, 3, 4), (64, 2, 4, 5)] {
        let (r, s) = run(SysCfg::new(w, n, lines, seed));
        assert!(r.clean(), "{w}B {n} clients {lines} lines: {}", show(&r));
        let (mut probes, mut pdata, mut rel, mut reld, mut btot, mut perm) = (0, 0, 0, 0, 0, 0);
        for c in &s.caches {
            probes += c.stats.probes;
            pdata += c.stats.probe_ack_data;
            rel += c.stats.releases;
            reld += c.stats.release_data;
            btot += c.stats.btot;
            perm += c.stats.acquire_perm;
        }
        assert!(probes > 20 && pdata > 3 && rel > 20 && reld > 3 && btot > 3 && perm > 1, "{w}B {n}x{lines}: probes {probes} pdata {pdata} rel {rel} reld {reld} btot {btot} perm {perm}");
        assert!(s.golden.stores() > 50);
        let st: u64 = s.checkers.iter().map(|c| c.stats.messages[3]).sum();
        assert!(st > 100);
    }
}

#[test]
fn concurrency_under_pressure() {
    // few lines, many clients, aggressive issue rate: probes while acquiring, deferred probes (Release outstanding), line waits
    let mut cfg = SysCfg::new(16, 4, 2, 11);
    cfg.issue_pct = 90;
    cfg.n_ops = 500;
    let (r, s) = run(cfg);
    assert!(r.clean(), "{}", show(&r));
    let deferred: u64 = s.caches.iter().map(|c| c.stats.deferred_probes).sum();
    let during: u64 = s.caches.iter().map(|c| c.stats.probes_while_acquiring).sum();
    assert!(during > 0 && s.hub.stats.waits_on_line > 0, "no contention exercised: during {during} deferred {deferred} waits {}", s.hub.stats.waits_on_line);
}

fn fault_run(fault: Fault, seed: u64) -> (SysReport, TlSystem) {
    let mut cfg = SysCfg::new(16, 3, 4, seed);
    cfg.fault = Some(fault);
    cfg.n_ops = 500;
    cfg.warm = 800;
    let (r, s) = run(cfg);
    assert!(s.fault_consumed(), "the fault was never exercised");
    (r, s)
}

#[test]
fn fault_stale_data_is_caught_by_the_data_scoreboard() {
    let (r, _) = fault_run(Fault::Hub(HubFault::StaleData), 41);
    assert!(r.scoreboard.iter().any(|e| e.contains("golden")), "{}", show(&r));
}

#[test]
fn fault_missing_probe_is_caught_by_the_single_writer_scoreboard() {
    let (r, _) = fault_run(Fault::Hub(HubFault::MissingProbe), 42);
    assert!(r.scoreboard.iter().any(|e| e.contains("single-writer") || e.contains("golden")), "{}", show(&r));
}

#[test]
fn fault_weak_grant_is_rule_d8() {
    let (r, _) = fault_run(Fault::Hub(HubFault::GrantTooWeak), 43);
    assert!(r.violations.iter().any(|(_, v)| v.rule == Rule::GrantInsufficient), "{}", show(&r));
}

#[test]
fn fault_bad_probe_ack_param_is_rule_c5() {
    let (r, _) = fault_run(Fault::Cache(CacheFault::BadProbeAckParam), 44);
    assert!(r.violations.iter().any(|(_, v)| v.rule == Rule::PermTransition), "{}", show(&r));
}

#[test]
fn fault_bad_grant_ack_sink_is_rule_e1() {
    let (r, _) = fault_run(Fault::Cache(CacheFault::BadGrantAckSink), 45);
    assert!(r.violations.iter().any(|(_, v)| v.rule == Rule::GrantAckMismatch), "{}", show(&r));
}
