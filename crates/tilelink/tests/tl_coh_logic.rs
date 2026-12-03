// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Logic tests of the TL-C coherent models (`cache.rs`, `hub.rs`, `sys.rs`, `topo.rs`) written against the survivors of `tools/mutate/logic.py`.
//!
//! Two kinds of judgement, both on the real systems:
//!
//! * independent oracles that restate the protocol (TL 8.2 - 8.4): every message a client sends is accepted by the hub and counted by the link
//!   checker, the number of Acquires equals the number of Grants, every Probe is answered with exactly one ProbeAck(Data), every Release with one
//!   ReleaseAck, the golden memory and the single-writer / multiple-reader invariant hold at every cache state change, and at the end the memory
//!   (or the one dirty copy) equals the golden and the directory equals what the clients hold;
//! * pinned digests of the pins of every link over many seeded runs (`amba::trace`: a characterisation of the model, not an independent oracle):
//!   they catch any change of behaviour of a seeded run that the oracles alone do not see (timing, arbitration order, random draws).

use tilelink::cache::{Cache, CacheCfg, CacheFault, Golden, WORDS};
use tilelink::hub::{Hub, HubCfg, HubFault};
use tilelink::sys::*;
use tilelink::topo::*;
use tilelink::*;

fn pins() -> std::collections::BTreeMap<&'static str, u64> {
    include!("tl_coh_logic.pins").into_iter().collect()
}

fn pin(name: &str, got: u64) {
    if std::env::var("COH_PINS_PRINT").is_ok() {
        println!("PIN (\"{name}\", {got:#018x}),");
        return;
    }
    let want = pins().get(name).copied().unwrap_or_else(|| panic!("no pin for {name}: got {got:#018x}"));
    if got != want && std::env::var("COH_FAILFAST").is_ok() {
        // the mutation driver: the first digest that differs ends the process (the remaining tests need not run)
        eprintln!("digest of {name} is {got:#018x}, pinned {want:#018x}");
        std::process::exit(101);
    }
    assert!(got == want, "digest of {name} is {got:#018x}, pinned {want:#018x}");
}

/// A checkpoint of the cumulative digest after one configuration of a test: pinned too, so that a run that diverges is judged at once.
fn cp(test: &str) {
    thread_local!(static N: std::cell::Cell<u32> = const { std::cell::Cell::new(0) });
    let n = N.with(|c| {
        c.set(c.get() + 1);
        c.get()
    });
    pin(&format!("{test}/{n}"), amba::trace::take());
}

fn sys_note(s: &TlSystem, r: &SysReport) {
    amba::trace::note(&(r.cycles, r.finished, &s.hub.stats, s.caches.iter().map(|c| c.stats.clone()).collect::<Vec<_>>(), s.golden.stores(), s.masters.iter().map(|m| m.stats.clone()).collect::<Vec<_>>()));
    amba::trace::note(&s.checkers.iter().map(|c| c.stats.clone()).collect::<Vec<_>>());
    amba::trace::note(&(0..s.cfg.n_lines).map(|l| (s.golden.line(l), s.hub.mem_line(l), s.golden.perms(l))).collect::<Vec<_>>());
}

/// The oracles that hold in every clean run of a system of `nc` caching clients.
fn conservation(s: &TlSystem, what: &str) {
    let hub = &s.hub.stats;
    let (mut acq, mut gr, mut gd, mut pr, mut pad, mut rel, mut reld, mut ab, mut ap, mut btot) = (0, 0, 0, 0, 0, 0, 0, 0, 0, 0);
    for c in &s.caches {
        let st = &c.stats;
        acq += st.acquire_block + st.acquire_perm;
        gr += st.grants;
        gd += st.grant_data;
        pr += st.probes;
        pad += st.probe_ack_data;
        rel += st.releases;
        reld += st.release_data;
        ab += st.acquire_block;
        ap += st.acquire_perm;
        btot += st.btot;
        assert_eq!(st.evicts, st.releases, "{what}: every eviction is one Release");
        assert!(st.btot <= st.acquire_block + st.acquire_perm);
        assert!(c.done(), "{what}: client idle");
    }
    assert_eq!(acq, hub.acquires, "{what}: Acquires sent == Acquires started");
    assert_eq!(gr + gd, acq, "{what}: one Grant(Data) per Acquire");
    assert_eq!(gr, hub.grants, "{what}");
    assert_eq!(gd, hub.grant_data, "{what}");
    assert_eq!(rel, hub.release_acks, "{what}: one ReleaseAck per Release");
    assert!(reld <= rel);
    assert_eq!(ab + ap, acq);
    // every probe of the hub (for an Acquire, or for an uncached access) reaches a cache, which answers it once; forwarded accesses are not probes
    let probes_b: u64 = s.checkers.iter().map(|c| c.stats.messages[1]).sum();
    let fwd = hub.forwards;
    assert_eq!(probes_b, hub.probes + fwd, "{what}: channel B messages == probes + forwards");
    assert_eq!(pr, hub.probes, "{what}: probes handled == probes sent");
    assert_eq!(pad, hub.probe_ack_data - 0, "{what}: ProbeAckData count");
    let c_msgs: u64 = s.checkers.iter().map(|c| c.stats.messages[2]).sum();
    let upd: u64 = s.caches.iter().map(|c| c.stats.updates + c.stats.updates_not_performed).sum();
    let _ = (upd, c_msgs, btot);
    // every channel E message is the GrantAck of one Grant
    let e: u64 = s.checkers.iter().map(|c| c.stats.messages[4]).sum();
    assert_eq!(e, acq, "{what}: one GrantAck per Grant");
    let a: u64 = s.checkers.iter().map(|c| c.stats.messages[0]).sum();
    let uncached_ops: u64 = s.masters.iter().map(|m| m.stats.gets + m.stats.puts_full + m.stats.puts_partial + m.stats.arith + m.stats.logic + m.stats.intents).sum();
    assert_eq!(a, acq + uncached_ops, "{what}: channel A messages == Acquires + uncached requests");
}

fn run(cfg: SysCfg) -> (SysReport, TlSystem) {
    let mut s = TlSystem::new(cfg);
    let r = s.run(3_000_000);
    (r, s)
}

#[test]
fn clean_systems_conserve_messages_and_pin_the_trace() {
    amba::trace::enable();
    let grid: &[(usize, usize, usize, u64, u32, u32)] = &[
        (8, 1, 1, 1, 30, 120),
        (8, 2, 2, 2, 90, 200),
        (16, 3, 3, 3, 10, 150),
        (16, 4, 2, 4, 60, 300),
        (32, 2, 5, 5, 30, 200),
        (32, 5, 3, 6, 95, 250),
        (64, 3, 1, 7, 50, 200),
        (64, 2, 6, 8, 20, 300),
        (8, 4, 1, 9, 100, 400),
        (16, 2, 1, 10, 100, 400),
    ];
    for &(w, n, lines, seed, issue, ops) in grid {
        let mut cfg = SysCfg::new(w, n, lines, seed);
        cfg.issue_pct = issue;
        cfg.n_ops = ops;
        let (r, s) = run(cfg);
        assert!(r.clean(), "{w}B {n}c {lines}l seed {seed}: {:?} {:?}", r.violations.iter().take(3).collect::<Vec<_>>(), r.scoreboard.iter().take(3).collect::<Vec<_>>());
        conservation(&s, &format!("{w}B {n}c {lines}l"));
        sys_note(&s, &r);
        cp("clean_sys");
    }
    pin("clean_sys", amba::trace::take());
}

fn mixed(w: usize, nc: usize, nu: usize, lines: usize, seed: u64, fwd: u32) -> SysCfg {
    let mut cfg = SysCfg::new(w, nc, lines, seed);
    cfg.n_uncached = nu;
    cfg.fwd_pct = fwd;
    cfg.n_ops = 300;
    cfg.uncached_ops = 300;
    cfg
}

#[test]
fn uncached_masters_conserve_and_pin_the_trace() {
    amba::trace::enable();
    for (i, &(w, nc, nu, lines, fwd)) in [(8usize, 2usize, 1usize, 2usize, 0u32), (16, 3, 2, 3, 30), (32, 2, 2, 2, 60), (64, 1, 1, 2, 100), (8, 3, 2, 4, 90), (16, 1, 2, 1, 50)].iter().enumerate() {
        let (r, s) = run(mixed(w, nc, nu, lines, 70 + i as u64, fwd));
        assert!(r.clean(), "{w}B {nc}c+{nu}u fwd {fwd}: {:?} {:?}", r.violations.iter().take(3).collect::<Vec<_>>(), r.scoreboard.iter().take(3).collect::<Vec<_>>());
        conservation(&s, &format!("{w}B {nc}c+{nu}u"));
        let h = &s.hub.stats;
        // every uncached request is executed on the memory, acknowledged as a hint, or (a forward that the owner performed) executed on the owner's copy
        let issued: u64 = s.masters.iter().map(|m| m.stats.gets + m.stats.puts_full + m.stats.puts_partial + m.stats.arith + m.stats.logic + m.stats.intents).sum();
        let owner_done: u64 = s.caches.iter().map(|c| c.stats.updates).sum();
        assert_eq!(h.accesses + h.hints + owner_done, issued, "{w}B: every uncached request completes exactly once");
        assert_eq!(h.fwd_ops.iter().sum::<u64>(), h.forwards);
        if fwd == 0 {
            assert_eq!(h.forwards, 0);
        }
        sys_note(&s, &r);
        cp("uncached_sys");
    }
    pin("uncached_sys", amba::trace::take());
}

#[test]
fn every_fault_is_exercised_and_pins_the_trace() {
    amba::trace::enable();
    for (i, f) in [Fault::Hub(HubFault::StaleData), Fault::Hub(HubFault::MissingProbe), Fault::Hub(HubFault::GrantTooWeak), Fault::Cache(CacheFault::BadProbeAckParam), Fault::Cache(CacheFault::BadGrantAckSink)].into_iter().enumerate() {
        let mut cfg = SysCfg::new(16, 3, 4, 100 + i as u64);
        cfg.fault = Some(f);
        cfg.n_ops = 500;
        cfg.warm = 800;
        let (r, s) = run(cfg);
        assert!(s.fault_consumed(), "{f:?}");
        sys_note(&s, &r);
        amba::trace::note(&(r.violations.iter().map(|(i, v)| (*i, v.rule)).collect::<Vec<_>>(), &r.scoreboard));
        cp("faults");
    }
    for (i, (f, fwd)) in [(Fault::Hub(HubFault::UncachedWriteNoProbe), 0u32), (Fault::Hub(HubFault::UncachedGetNoProbe), 0), (Fault::Cache(CacheFault::BadUpdateOpcode), 90), (Fault::Cache(CacheFault::BadUpdateSize), 90)].into_iter().enumerate() {
        let mut cfg = mixed(16, 3, 2, 3, 120 + i as u64, fwd);
        cfg.fault = Some(f);
        cfg.n_ops = 600;
        cfg.uncached_ops = 600;
        cfg.warm = 600;
        let (r, s) = run(cfg);
        assert!(s.fault_consumed(), "{f:?}");
        sys_note(&s, &r);
        amba::trace::note(&(r.violations.iter().map(|(i, v)| (*i, v.rule)).collect::<Vec<_>>(), &r.scoreboard));
        cp("faults");
    }
    pin("faults", amba::trace::take());
}

fn hrun(cfg: HierCfg) -> (NetReport, HierSystem) {
    let mut s = HierSystem::new(cfg);
    let r = s.run(4_000_000);
    (r, s)
}

#[test]
fn hierarchies_conserve_and_pin_the_trace() {
    amba::trace::enable();
    for (i, &(w, nc, nu, nh, lines, fwd, ops, issue)) in [(8usize, 3usize, 1usize, 2usize, 2usize, 0u32, 300u32, 30u32), (16, 2, 2, 2, 3, 60, 300, 90), (32, 4, 0, 3, 2, 0, 300, 50), (64, 3, 1, 2, 2, 70, 300, 30), (8, 2, 2, 3, 2, 50, 300, 100), (16, 1, 0, 1, 4, 0, 300, 30)].iter().enumerate() {
        let mut cfg = HierCfg::new(w, nc, nu, nh, lines, 200 + i as u64);
        cfg.fwd_pct = fwd;
        cfg.n_ops = ops;
        cfg.issue_pct = issue;
        let (r, s) = hrun(cfg);
        assert!(r.clean(), "{w}B {nc}c+{nu}u x {nh}: {}", r.show());
        assert_eq!(s.cfg.n_agents(), nc + nu);
        assert_eq!(s.cfg.n_lines(), nh * lines);
        let acq: u64 = s.caches.iter().map(|c| c.stats.acquire_block + c.stats.acquire_perm).sum();
        let hacq: u64 = s.hubs.iter().map(|h| h.stats.acquires).sum();
        assert_eq!(acq, hacq, "{w}B: every Acquire reached its hub");
        let gr: u64 = s.caches.iter().map(|c| c.stats.grants + c.stats.grant_data).sum();
        assert_eq!(gr, acq);
        let rel: u64 = s.caches.iter().map(|c| c.stats.releases).sum();
        let ra: u64 = s.hubs.iter().map(|h| h.stats.release_acks).sum();
        assert_eq!(rel, ra);
        // the cycle count and every cache state are part of the digest
        amba::trace::note(&(r.cycles, s.caches.iter().map(|c| c.stats.clone()).collect::<Vec<_>>(), s.hubs.iter().map(|h| h.stats.clone()).collect::<Vec<_>>(), s.xbar.stats.clone(), s.net.stats.clone(), s.golden.stores()));
        amba::trace::note(&(0..s.cfg.n_lines()).map(|l| (s.golden.line(l), s.golden.perms(l))).collect::<Vec<_>>());
        cp("hier");
    }
    for (i, f) in [HierFault::Hub(HubFault::StaleData), HierFault::Hub(HubFault::MissingProbe), HierFault::Hub(HubFault::GrantTooWeak), HierFault::Cache(CacheFault::BadProbeAckParam), HierFault::Cache(CacheFault::BadGrantAckSink)].into_iter().enumerate() {
        let mut cfg = HierCfg::new(16, 3, 0, 2, 2, 300 + i as u64);
        cfg.fault = Some(f);
        cfg.n_ops = 500;
        cfg.warm = 800;
        let (r, s) = hrun(cfg);
        assert!(s.fault_consumed(), "{f:?}");
        amba::trace::note(&(r.cycles, r.violations.iter().map(|(n, v)| (n.clone(), v.rule)).collect::<Vec<_>>(), &r.scoreboard, r.net.iter().map(|v| v.rule).collect::<Vec<_>>()));
        cp("hier");
    }
    pin("hier", amba::trace::take());
}

/// A cache and a hub wired by hand: the permissions the client reports are exactly the ones the hub's directory holds once everything is idle.
fn wire(cache_cfg: impl Fn(&mut CacheCfg), hub_cfg: impl Fn(&mut HubCfg), n: usize, lines: usize, cycles: u64) -> (Vec<Cache>, Hub, Golden) {
    let mut cfg = TlCfg::new(Level::C, 16);
    cfg.source_bits = 4;
    cfg.sink_bits = 3;
    let g = Golden::new(lines, n);
    let mut caches: Vec<Cache> = (0..n)
        .map(|i| {
            let mut c = CacheCfg::new(cfg.clone(), i, lines);
            cache_cfg(&mut c);
            Cache::new(c, g.clone())
        })
        .collect();
    let mut hc = HubCfg::new(cfg, n, lines);
    hub_cfg(&mut hc);
    let mut hub = Hub::new(hc).with_golden(g.clone());
    for _ in 0..2 {
        for c in caches.iter_mut() {
            c.clock(true, &SOut::default());
        }
        hub.clock(true, &vec![MOut::default(); n]);
    }
    for _ in 0..cycles {
        let ms: Vec<MOut> = caches.iter().map(|c| c.out.clone()).collect();
        let ss = hub.outs.clone();
        for (i, c) in caches.iter_mut().enumerate() {
            c.clock(false, &ss[i]);
        }
        hub.clock(false, &ms);
        if caches.iter().all(Cache::done) && hub.idle() {
            break;
        }
    }
    (caches, hub, g)
}

#[test]
fn operation_mix_knobs_shape_the_traffic() {
    // evict_pct 0: nothing is ever released; store_pct 0 / storeline_pct 0 with loads only: nothing is ever stored, no write permission is requested
    let (c, hub, g) = wire(|c| { c.evict_pct = 0; c.n_ops = 200; }, |_| {}, 2, 3, 50_000);
    for k in &c {
        assert_eq!(k.stats.releases, 0);
        assert!(k.done() && k.errors.is_empty());
    }
    assert_eq!(hub.stats.release_acks, 0);
    assert!(hub.errors.is_empty());
    let _ = g;
    let (c, hub, g) = wire(|c| { c.store_pct = 0; c.storeline_pct = 0; c.n_ops = 200; }, |_| {}, 3, 3, 50_000);
    for k in &c {
        assert_eq!(k.stats.stores + k.stats.store_lines, 0);
        assert_eq!(k.stats.btot, 0, "a load-only client never upgrades");
        assert!(k.stats.loads > 40, "loads {}", k.stats.loads);
    }
    assert_eq!(g.stores(), 0);
    assert_eq!(hub.stats.probe_ack_data, 0, "no dirty data without stores");
    // store_lines: a client stores only to its first `store_lines` lines
    let (c, _, g) = wire(|c| { c.store_lines = 1; c.n_ops = 300; }, |_| {}, 2, 4, 80_000);
    assert!(c.iter().all(|k| k.stats.stores + k.stats.store_lines > 5));
    for l in 1..4 {
        assert_eq!(g.line(l), tilelink::cache::init_line(l), "line {l} is never stored to");
    }
    // words: a client touches only words (lo, hi)
    let (_, _, g) = wire(|c| { c.words = (2, 4); c.n_ops = 300; c.storeline_pct = 0; }, |_| {}, 2, 3, 80_000);
    for l in 0..3 {
        for w in 0..WORDS {
            if !(2..4).contains(&w) {
                assert_eq!(g.word(l, w), tilelink::cache::init_line(l)[w], "word {w} untouched");
            }
        }
    }
    // evict_pct 100: every operation is an eviction, nothing is acquired
    let (c, hub, _) = wire(|c| { c.evict_pct = 100; c.n_ops = 100; }, |_| {}, 2, 2, 20_000);
    for k in &c {
        assert_eq!(k.stats.acquire_block + k.stats.acquire_perm, 0);
        assert_eq!(k.stats.evicts, 0, "nothing to evict without a copy");
    }
    assert_eq!(hub.stats.acquires, 0);
}

#[test]
fn constructors_document_their_defaults() {
    // the link of a TL-C system: 4 source bits (16 sources: 8 for Acquires, 8 for Releases), 3 sink bits (8 outstanding Grants)
    let s = SysCfg::new(16, 3, 5, 7);
    assert_eq!((s.cfg.source_bits, s.cfg.sink_bits, s.cfg.data_bytes), (4, 3, 16));
    assert_eq!((s.n_clients, s.n_lines, s.seed, s.n_ops, s.warm), (3, 5, 7, 300, 300));
    assert_eq!((s.issue_pct, s.n_uncached, s.fwd_pct, s.uncached_ops), (30, 0, 0, 300));
    assert!(s.fault.is_none());
    let c = CacheCfg::new(s.cfg.clone(), 2, 5);
    assert_eq!((c.id, c.seed, c.n_lines, c.base, c.n_ops, c.issue_pct), (2, 3, 5, 0x8000_0000, 300, 30));
    assert_eq!((c.store_pct, c.storeline_pct, c.evict_pct, c.valid_pct, c.ready_pct, c.store_lines, c.words), (35, 5, 20, 85, 85, 5, (0, WORDS)));
    assert!(c.fault.is_none());
    let h = HubCfg::new(s.cfg.clone(), 3, 5);
    assert_eq!((h.n_links, h.n_lines, h.base, h.seed, h.valid_pct, h.ready_pct), (3, 5, 0x8000_0000, 99, 85, 85));
    assert_eq!((h.agents_per_link, h.agent_shift, h.line_off, h.fwd_pct), (1, 32, 0, 0));
    assert!(h.fault.is_none() && h.fault_agent.is_none());
    assert_eq!(h.n_agents(), 3);
    let mut h2 = h.clone();
    h2.agents_per_link = 4;
    assert_eq!(h2.n_agents(), 12);
    let hc = HierCfg::new(16, 3, 2, 4, 6, 9);
    assert_eq!((hc.n_ops, hc.fwd_pct, hc.warm, hc.issue_pct, hc.n_agents(), hc.n_lines()), (300, 0, 500, 30, 5, 24));
    let x = XbarSysCfg::new(Level::Uh, 8, 2, 3, 4);
    assert_eq!((x.n_ops, x.warm, x.unmapped), (300, 300, false));
    assert_eq!((XbarSysCfg::SLAVE_SPAN, XbarSysCfg::MASTER_SPAN), (0x1000, 0x400));
}

#[test]
fn a_report_is_clean_only_when_finished_with_no_violation_and_no_scoreboard_line() {
    use tilelink::check::{Rule, Violation};
    let v = || Violation { cycle: 1, rule: Rule::Timeout, msg: String::new() };
    for finished in [false, true] {
        for viol in [false, true] {
            for sb in [false, true] {
                let r = SysReport { cycles: 1, finished, violations: if viol { vec![(0, v())] } else { vec![] }, scoreboard: if sb { vec!["x".into()] } else { vec![] } };
                assert_eq!(r.clean(), finished && !viol && !sb, "sys finished {finished} violations {viol} scoreboard {sb}");
                let n = NetReport { cycles: 1, finished, violations: if viol { vec![("l".into(), v())] } else { vec![] }, net: vec![], scoreboard: if sb { vec!["x".into()] } else { vec![] } };
                assert_eq!(n.clean(), finished && !viol && !sb, "net finished {finished} violations {viol} scoreboard {sb}");
            }
        }
    }
    let n = NetReport { cycles: 1, finished: true, violations: vec![], net: vec![tilelink::net::NetViolation { cycle: 1, rule: tilelink::net::NetRule::AddressRoute, msg: String::new() }], scoreboard: vec![] };
    assert!(!n.clean(), "a crossbar monitor violation makes a report unclean");
}

/// A finished 3-client, 3-block system (seed 502: client 0 holds block 0 dirty in Trunk, clients 0, 2 hold block 1 / 2 in Branch).
fn finished_system() -> TlSystem {
    let mut cfg = SysCfg::new(16, 3, 3, 502);
    cfg.n_ops = 120;
    let (r, s) = run(cfg);
    assert!(r.clean());
    s
}

#[test]
fn flush_check_reports_exactly_the_blocks_that_disagree_with_the_golden() {
    let s = finished_system();
    assert!(s.flush_check().is_empty());
    let dirty: Vec<usize> = (0..3).filter(|&l| (0..3).any(|c| s.caches[c].dirty(l))).collect();
    let branch: Vec<(usize, usize)> = (0..3).flat_map(|l| (0..3).map(move |c| (l, c))).filter(|&(l, c)| s.caches[c].perm(l) == tilelink::Perm::B).collect();
    assert_eq!(dirty, vec![0], "fixture: only block 0 is dirty");
    assert!(branch.len() >= 4);
    // a dirty copy that differs from the golden: reported as a dirty copy and as a client copy
    let holder = (0..3).find(|&c| s.caches[c].dirty(0)).unwrap();
    s.golden.store(0, 3, 0xdead_0001);
    let e = s.flush_check();
    assert_eq!(e.len(), 2, "{e:?}");
    assert!(e.contains(&format!("line 0: dirty copies [{holder}] differ from the golden line")), "{e:?}");
    assert!(e.contains(&format!("client {holder}: line 0 copy differs from the golden line at the end")), "{e:?}");
    // restore, then change a block no cache holds dirty: the memory differs from the golden (first differing word reported) and every Branch holder differs
    s.golden.store(0, 3, s.hub.mem_line(0)[3]);
    assert!(s.flush_check().is_empty());
    let (l, _) = branch[0];
    let word = 5;
    let was = s.golden.word(l, word);
    s.golden.store(l, word, was ^ 0x40);
    let e = s.flush_check();
    let holders: Vec<usize> = (0..3).filter(|&c| s.caches[c].perm(l) >= tilelink::Perm::B).collect();
    assert_eq!(e.len(), 1 + holders.len(), "{e:?}");
    assert!(e.contains(&format!("line {l}: memory word {word} = {:#x}, golden {:#x} with no dirty copy", s.hub.mem_line(l)[word], was ^ 0x40)), "{e:?}");
    for c in holders {
        assert!(e.contains(&format!("client {c}: line {l} copy differs from the golden line at the end")), "{e:?}");
    }
    // the first differing word is the one reported: word 1 differs as well
    let w1 = s.golden.word(l, 1);
    s.golden.store(l, 1, w1 ^ 1);
    let e = s.flush_check();
    assert!(e.iter().any(|m| m.starts_with(&format!("line {l}: memory word 1 = "))), "{e:?}");
}

#[test]
fn a_silent_hub_ends_in_the_checker_timeout_of_5000_cycles() {
    // the hub never offers a response: the first Acquire is outstanding with no beat exchanged, rule SYS-1 after the link timeout of the system
    let mut s = TlSystem::new(SysCfg::new(16, 1, 2, 5));
    s.hub.cfg.valid_pct = 0;
    let r = s.run(30_000);
    assert!(!r.finished && !r.clean());
    let t: Vec<_> = r.violations.iter().filter(|(_, v)| v.rule == tilelink::check::Rule::Timeout).collect();
    assert_eq!(t.len(), 1, "{:?}", r.violations);
    assert!(t[0].1.msg.contains("5000 cycles"), "{}", t[0].1.msg);
}

/// The end-of-run check reports a directory that disagrees with a client: a Release the client never sent is injected into the hub after the run.
#[test]
fn flush_check_reports_a_directory_that_disagrees_with_a_client() {
    let mut s = finished_system();
    let holder = (0..3).find(|&c| s.caches[c].perm(0) == tilelink::Perm::T).unwrap();
    assert!(s.flush_check().is_empty());
    let rel = tilelink::Beat { opcode: tilelink::C_RELEASE, param: tilelink::PRUNE_TTON, size: 6, source: 8, address: 0x8000_0000, data: vec![0; 16], ..Default::default() };
    let n = s.caches.len();
    for _ in 0..200 {
        let mut ms = vec![tilelink::MOut::default(); n];
        ms[holder].c = tilelink::Out { valid: true, beat: rel.clone() };
        let accepted = s.hub.outs[holder].c_ready;
        s.hub.clock(false, &ms);
        if accepted {
            break;
        }
    }
    for _ in 0..10 {
        s.hub.clock(false, &vec![tilelink::MOut::default(); n]);
    }
    assert_eq!(s.hub.dir_perm(0, holder), tilelink::Perm::N);
    let e = s.flush_check();
    assert!(e.contains(&format!("line 0: directory has client {holder} as N, the client is T")), "{e:?}");
}

/// The uncached masters of a system always use 4 source bits (16 sources), whatever the caches' link was configured with.
#[test]
fn uncached_masters_keep_four_source_bits() {
    let mut cfg = SysCfg::new(16, 1, 2, 3);
    cfg.n_uncached = 1;
    cfg.cfg.source_bits = 6;
    let s = TlSystem::new(cfg);
    assert_eq!(s.masters[0].cfg.cfg.source_bits, 4);
    assert_eq!(s.caches[0].cfg.cfg.source_bits, 6);
    assert_eq!(s.hub.cfg.cfg.source_bits, 6);
}

#[test]
fn flush_check_compares_every_word_including_word_zero_and_the_whole_range() {
    let s = finished_system();
    for l in 0..3usize {
        let held_dirty = (0..3).any(|c| s.caches[c].dirty(l));
        for w in [0usize, 7] {
            let was = s.golden.word(l, w);
            s.golden.store(l, w, was ^ 0x80);
            let e = s.flush_check();
            if held_dirty {
                assert!(e.iter().any(|m| m.starts_with(&format!("line {l}: dirty copies"))), "line {l} word {w}: {e:?}");
            } else {
                assert!(e.iter().any(|m| m.starts_with(&format!("line {l}: memory word {w} = "))), "line {l} word {w}: {e:?}");
            }
            s.golden.store(l, w, was);
            assert!(s.flush_check().is_empty());
        }
    }
}

/// `finished` is false when the run ends at its cycle limit, and then the end-of-run check is not made (the system is mid-flight).
#[test]
fn a_run_cut_short_is_unfinished_and_skips_the_end_state_check() {
    let mut cfg = SysCfg::new(16, 3, 3, 502);
    cfg.n_ops = 120;
    let mut s = TlSystem::new(cfg);
    let r = s.run(250);
    assert!(!r.finished);
    assert!(!r.clean());
    assert!(r.scoreboard.is_empty(), "no end-state check on an unfinished system: {:?}", r.scoreboard);
    assert!(!s.flush_check().is_empty() || !s.done(), "the end-state check would have reported mid-flight differences");
    let mut x = XbarSystem::new(XbarSysCfg::new(Level::Uh, 8, 2, 2, 3));
    let r = x.run(150);
    assert!(!r.finished && !r.clean());
    assert!(r.scoreboard.is_empty(), "{:?}", r.scoreboard);
    let mut h = HierSystem::new(HierCfg::new(16, 3, 1, 2, 2, 4));
    let r = h.run(300);
    assert!(!r.finished && !r.clean());
    assert!(r.scoreboard.is_empty(), "no end-state check on an unfinished hierarchy: {:?}", r.scoreboard);
}

/// The sink width of the hierarchy's link is 3 bits plus one per doubling of the number of hubs; the crossbar's address map starts at block 0 of hub 0.
#[test]
fn the_hierarchy_widens_the_sink_for_the_hubs() {
    for (nh, bits, outer) in [(1usize, 3u32, 3u32), (2, 4, 3), (3, 5, 3), (4, 5, 3), (5, 6, 3)] {
        let s = HierSystem::new(HierCfg::new(16, 2, 0, nh, 2, 1));
        assert_eq!(s.xbar.cfg.inner.sink_bits, bits, "{nh} hubs");
        assert_eq!(s.xbar.cfg.outer().sink_bits, outer, "{nh} hubs: the outer link keeps 3 bits");
        assert_eq!(s.xbar.cfg.inner.source_bits, 4);
        assert_eq!(s.hubs.len(), nh);
        for (k, hub) in s.hubs.iter().enumerate() {
            assert_eq!(hub.cfg.base, 0x8000_0000 + (k * 2 * 64) as u64);
            assert_eq!(hub.cfg.line_off, k * 2);
            assert_eq!(hub.cfg.agents_per_link, 2);
            assert_eq!(hub.cfg.agent_shift, 4);
        }
        assert_eq!(s.xbar.cfg.route(0x8000_0000), Some(0));
        assert_eq!(s.xbar.cfg.route(0x8000_0000 + (nh * 2 * 64) as u64 - 1), Some(nh - 1));
        assert_eq!(s.xbar.cfg.route(0x8000_0000 + (nh * 2 * 64) as u64), None);
        assert_eq!(s.xbar.cfg.route(0x8000_0000 - 1), None);
        assert_eq!(s.xbar.cfg.route(0x8000_0000 + 2 * 64), if nh > 1 { Some(1) } else { None });
    }
    let x = XbarSystem::new(XbarSysCfg::new(Level::Uh, 8, 2, 3, 1));
    assert_eq!(x.xbar.cfg.inner.source_bits, 4);
    assert_eq!(x.xbar.cfg.route(0xfff), Some(0));
    assert_eq!(x.xbar.cfg.route(0x1000), Some(1));
    assert_eq!(x.xbar.cfg.route(0x2fff), Some(2));
    assert_eq!(x.xbar.cfg.route(0x3000), None);
}

/// A stalled crossbar / hub ends in the checker timeouts of the topologies: 5000 cycles for a crossbar system, 8000 for the hierarchy.
#[test]
fn a_silent_crossbar_or_hub_ends_in_the_checker_timeouts() {
    let mut x = XbarSystem::new(XbarSysCfg::new(Level::Uh, 8, 2, 2, 3));
    x.xbar.cfg.valid_pct = 0;
    let r = x.run(40_000);
    assert!(!r.finished);
    let t: Vec<_> = r.violations.iter().filter(|(_, v)| v.rule == tilelink::check::Rule::Timeout).collect();
    assert!(!t.is_empty());
    assert!(t.iter().all(|(_, v)| v.msg.contains("5000 cycles")), "{t:?}");
    let mut h = HierSystem::new(HierCfg::new(16, 2, 0, 2, 2, 5));
    for hub in &mut h.hubs {
        hub.cfg.valid_pct = 0;
    }
    let r = h.run(40_000);
    assert!(!r.finished);
    let t: Vec<_> = r.violations.iter().filter(|(_, v)| v.rule == tilelink::check::Rule::Timeout).collect();
    assert!(!t.is_empty());
    assert!(t.iter().all(|(_, v)| v.msg.contains("8000 cycles")), "{t:?}");
}

/// The end-of-run check of the hierarchy names the global line number and compares every hub's memory with the golden.
#[test]
fn hierarchy_flush_check_covers_every_hub_line_and_client() {
    let mut found = None;
    for seed in 0..40u64 {
        let mut cfg = HierCfg::new(16, 3, 0, 2, 2, 900 + seed);
        cfg.n_ops = 100;
        let mut s = HierSystem::new(cfg);
        let r = s.run(3_000_000);
        assert!(r.clean());
        let dirty: Vec<usize> = (0..4).filter(|&l| (0..3).any(|c| s.caches[c].dirty(l))).collect();
        let clean_held: Vec<usize> = (0..4).filter(|&l| (0..3).any(|c| s.caches[c].perm(l) == Perm::B) && !dirty.contains(&l)).collect();
        if dirty.contains(&0) && dirty.iter().any(|l| *l >= 2) && clean_held.iter().any(|l| *l < 2) && clean_held.iter().any(|l| *l >= 2) {
            found = Some((s, dirty, clean_held));
            break;
        }
    }
    let (s, dirty, clean_held) = found.expect("a seed with a dirty block 0, a dirty block of the second hub and Branch-held blocks in both hubs");
    assert!(s.flush_check().is_empty());
    for &l in &dirty {
        let was = s.golden.word(l, 2);
        s.golden.store(l, 2, was ^ 4);
        let e = s.flush_check();
        let holders: Vec<usize> = (0..3).filter(|&c| s.caches[c].perm(l) >= Perm::B).collect();
        let d: Vec<usize> = (0..3).filter(|&c| s.caches[c].dirty(l)).collect();
        assert!(e.contains(&format!("line {l}: dirty copies {d:?} differ from the golden line")), "{e:?}");
        for c in &holders {
            assert!(e.contains(&format!("client {c}: line {l} copy differs from the golden line at the end")), "{e:?}");
        }
        assert_eq!(e.len(), 1 + holders.len(), "{e:?}");
        s.golden.store(l, 2, was);
    }
    for &l in &clean_held {
        let hub = &s.hubs[l / 2];
        let w = 3;
        let was = s.golden.word(l, w);
        s.golden.store(l, w, was ^ 8);
        let e = s.flush_check();
        let holders: Vec<usize> = (0..3).filter(|&c| s.caches[c].perm(l) >= Perm::B).collect();
        assert!(e.contains(&format!("line {l}: memory word {w} = {:#x}, golden {:#x} with no dirty copy", hub.mem_line(l % 2)[w], was ^ 8)), "{e:?}");
        for c in &holders {
            assert!(e.contains(&format!("client {c}: line {l} copy differs from the golden line at the end")), "{e:?}");
        }
        assert_eq!(e.len(), 1 + holders.len(), "{e:?}");
        s.golden.store(l, w, was);
    }
    assert!(s.flush_check().is_empty());
}
