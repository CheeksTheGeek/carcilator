// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Group C of the coherent-model mutation triage: tests for the survivors of `tools/mutate/logic.py` in `ace_pin.rs` (the pin-level ACE system).
//!
//! Every oracle here is independent of the model code under test:
//!
//! * the AMBA handshake rule (IHI0022 A3.2.1: a transfer happens in the cycle in which VALID and READY are both HIGH): the bench of this file blocks the
//!   handshakes of chosen channels at random, the monitor sees the faithful wires (the source keeps VALID, READY is low), and every model must neither
//!   lose nor invent a beat (`stalled_*`);
//! * the response rules of ACE (H D3.2.1 / D5: a read response ends with RLAST, the beats of a transaction are counted, a DVM Sync is the message of
//!   type 4 only, the DVM Complete follows a Sync, H D13.2) driven through scripted counterparts (`lone_*`, `dvm_*`);
//! * the world scoreboard rules restated here (single-writer / multiple-reader, at most one dirty copy, the error log is capped, a store replaces the
//!   unknown bits of the words it writes) applied to hand-built states;
//! * counters read from the pins (handshakes of B / RACK / WACK / CR, the golden line that changes with every store, `ops_done`).
//!
//! Where a behaviour is an internal choice of the model with no clause the comment says "defined here".
#![allow(clippy::needless_range_loop, clippy::collapsible_if)]

use amba::ace::*;
use amba::ace_pin::*;
use amba::types::Rng;

type Mg<'a> = std::sync::MutexGuard<'a, World>;

fn wl(b: &AceBench) -> Mg<'_> {
    b.w.lock().unwrap_or_else(|e| e.into_inner())
}

// ---------------------------------------------------------------------------------------------------------------------------------
// the bench with blocked handshakes

/// Percent of the cycles in which a handshake of the channel is blocked (per port, independently); `no_rlast` hides RLAST from the managers.
#[derive(Clone, Copy, Default)]
struct Stalls {
    ar: u32,
    aw: u32,
    w: u32,
    b: u32,
    r: u32,
    ac: u32,
    cr: u32,
    cd: u32,
    no_rlast: bool,
}

impl Stalls {
    fn all(p: u32) -> Self {
        Stalls { ar: p, aw: p, w: p, b: p, r: p, ac: p, cr: p, cd: p, no_rlast: false }
    }
}

/// One edge of `AceBench::step` (normal order). A blocked handshake: the source's VALID is hidden from the sink and the sink's READY from the source
/// (so neither model sees a transfer), the monitor sees VALID of the source and READY low. Returns the faithful wires of the cycle.
fn step_with(b: &mut AceBench, rng: &mut Rng, st: &Stalls) -> (Vec<AceM>, Vec<AceS>) {
    b.cycle += 1;
    let nc = b.mgrs.len();
    let mut m: Vec<AceM> = b.mgrs.iter().map(|x| x.sig.clone()).collect();
    m.extend(b.lites.iter().map(|x| x.sig.clone()));
    let s = b.ic.sig.clone();
    let (mut m_ic, mut s_mgr, mut m_mon, mut s_mon) = (m.clone(), s.clone(), m.clone(), s.clone());
    for p in 0..m.len() {
        if st.ar > 0 && rng.pct(st.ar) {
            s_mgr[p].arready = false;
            m_ic[p].arvalid = false;
            s_mon[p].arready = false;
        }
        if st.aw > 0 && rng.pct(st.aw) {
            s_mgr[p].awready = false;
            m_ic[p].awvalid = false;
            s_mon[p].awready = false;
        }
        if st.w > 0 && rng.pct(st.w) {
            s_mgr[p].wready = false;
            m_ic[p].wvalid = false;
            s_mon[p].wready = false;
        }
        if st.b > 0 && rng.pct(st.b) {
            s_mgr[p].bvalid = false;
            m_ic[p].bready = false;
            m_mon[p].bready = false;
        }
        if st.r > 0 && rng.pct(st.r) {
            s_mgr[p].rvalid = false;
            m_ic[p].rready = false;
            m_mon[p].rready = false;
        }
        if st.ac > 0 && rng.pct(st.ac) {
            s_mgr[p].acvalid = false;
            m_ic[p].acready = false;
            m_mon[p].acready = false;
        }
        if st.cr > 0 && rng.pct(st.cr) {
            s_mgr[p].crready = false;
            m_ic[p].crvalid = false;
            s_mon[p].crready = false;
        }
        if st.cd > 0 && rng.pct(st.cd) {
            s_mgr[p].cdready = false;
            m_ic[p].cdvalid = false;
            s_mon[p].cdready = false;
        }
    }
    if st.no_rlast {
        for x in s_mgr.iter_mut() {
            x.rlast = false;
        }
    }
    b.mon.clock(true, &m_mon, &s_mon);
    for (i, g) in b.mgrs.iter_mut().enumerate() {
        g.clock(true, &s_mgr[i]);
    }
    for (i, l) in b.lites.iter_mut().enumerate() {
        l.clock(true, &s_mgr[nc + i]);
    }
    b.ic.clock(true, &m_ic);
    // the handshakes of the cycle: what the models agreed on
    for p in 0..m.len() {
        // a blocked channel has no transfer: valid is kept in `m` / `s`, ready is low in the effective view
        m[p].rready &= m_mon[p].rready;
        m[p].bready &= m_mon[p].bready;
        m[p].acready &= m_mon[p].acready;
    }
    let mut s_eff = s;
    for p in 0..s_eff.len() {
        s_eff[p].arready &= s_mon[p].arready;
        s_eff[p].awready &= s_mon[p].awready;
        s_eff[p].wready &= s_mon[p].wready;
        s_eff[p].crready &= s_mon[p].crready;
        s_eff[p].cdready &= s_mon[p].cdready;
    }
    (m, s_eff)
}

fn drain(b: &mut AceBench, rng: &mut Rng, st: &Stalls, max: u64) {
    while b.cycle < max && !b.all_done() {
        step_with(b, rng, st);
    }
    for _ in 0..300 {
        step_with(b, rng, &Stalls::default());
    }
    b.mon.finish();
}

fn report(b: &AceBench) -> String {
    let w = wl(b);
    format!(
        "cycle {} done {} busy {}; errors {:?}; violations {:?}; ops {:?}",
        b.cycle,
        b.all_done(),
        b.ic.busy(),
        w.errors.iter().take(3).collect::<Vec<_>>(),
        b.mon.ck.violations.iter().take(4).map(|v| v.to_string()).collect::<Vec<_>>(),
        w.ops
    )
}

fn assert_clean(b: &AceBench, what: &str) {
    assert!(b.all_done(), "{what}: not done: {}", report(b));
    assert_eq!(b.mon.violations(), 0, "{what}: {}", report(b));
}

// ---------------------------------------------------------------------------------------------------------------------------------
// the world: the error log, the single-writer / dirty-owner scoreboard

/// The error log keeps the first 50 messages, each prefixed with the cycle (defined here: the cap bounds the memory of a long faulty run).
#[test]
fn world_error_log_is_capped_at_fifty_and_prefixed_with_the_cycle() {
    let w = World::new(2, 2);
    let mut g = w.lock().unwrap();
    for i in 0..120u64 {
        g.error(i + 7, format!("m{i}"));
    }
    assert_eq!(g.errors.len(), 50);
    assert_eq!(g.errors[0], "cycle 7: m0");
    assert_eq!(g.errors[49], "cycle 56: m49");
}

/// Run a bench in which the world's cache states are overwritten with `pattern` (all lines, every cycle) with the data equal to the golden line, so that
/// only the single-writer / dirty-owner scoreboard can object. Returns the error log.
fn forced_states(pattern: &[St], seed: u64) -> Vec<String> {
    let mut b = AceBench::new(3, 1, 4, 3, seed, 3000, 60, None);
    for _ in 0..500 {
        {
            let mut w = wl(&b);
            for l in 0..4 {
                for (p, s) in pattern.iter().enumerate() {
                    w.st[p][l] = *s;
                    w.data[p][l] = w.golden[l];
                    w.xd[p][l] = w.golden_x[l];
                }
            }
        }
        b.step();
        if wl(&b).errors.len() >= 50 {
            break;
        }
    }
    let w = wl(&b);
    w.errors.clone()
}

fn count_of(errs: &[String], what: &str, vec: &str) -> usize {
    let all = errs.iter().filter(|e| e.contains(what)).count();
    let exact = errs.iter().filter(|e| e.contains(what) && e.ends_with(&format!(": {vec}"))).count();
    assert_eq!(all, exact, "every `{what}` message carries the states of ALL ports: {vec}; got {:?}", errs.iter().filter(|e| e.contains(what)).take(2).collect::<Vec<_>>());
    all
}

#[test]
fn single_writer_and_two_dirty_owner_scoreboard() {
    use St::*;
    const SW: &str = "single-writer violation on line";
    const DD: &str = "two dirty owners of line";
    // (states of the four ports, single-writer expected, two dirty owners expected)
    let cases: [([St; 4], bool, bool); 8] = [
        ([UC, UC, I, I], true, false),  // two unique copies
        ([UC, SC, I, I], true, false),  // a unique copy with a sharer
        ([UD, UD, I, I], true, true),
        ([UC, I, I, I], false, false),  // a lone unique copy is fine
        ([SC, SC, SC, I], false, false), // sharers only
        ([SD, SD, I, I], false, true),  // two dirty owners (no unique copy)
        ([SD, SC, SC, I], false, false), // one dirty owner with sharers
        ([UD, I, I, I], false, false),
    ];
    for (pat, sw, dd) in cases {
        let errs = forced_states(&pat, 3);
        let v = format!("{:?}", pat.to_vec());
        let n_sw = count_of(&errs, SW, &v);
        let n_dd = count_of(&errs, DD, &v);
        assert_eq!(n_sw > 0, sw, "{pat:?}: single-writer errors {n_sw}: {errs:?}");
        assert_eq!(n_dd > 0, dd, "{pat:?}: two-dirty-owner errors {n_dd}: {errs:?}");
    }
}

// ---------------------------------------------------------------------------------------------------------------------------------
// constructors and the monitor adapter

#[test]
fn fresh_models_start_from_zero() {
    let w = World::new(2, 2);
    let cfg = PinMgrCfg { idx: 0, n_lines: 2, store_lines: 2, seed: 1, issue_pct: 0, n_ops: 0, fault: None, fault_at: 0, excl_pct: 0, dvm_pct: 0 };
    let m = AceMgr::new(cfg, w.clone());
    assert_eq!((m.cyc, m.ops_done, m.stats), (0, 0, [0; 4]));
    let l = AceLiteMgr::new(LiteCfg { idx: 1, n_lines: 2, own_lo: 0, own_stride: 1, own_off: 0, seed: 1, issue_pct: 0, n_ops: 0, xdata: false, barrier_pct: 0, bar_fault: 0 }, w.clone());
    assert_eq!((l.ops_done, l.checked), (0, 0));
    assert!(l.errors.is_empty());
    let ic = AceIc::new(IcCfg { classes: vec![Class::Ace, Class::Lite], n_lines: 2, seed: 1, fault: None, fault_at: 0 }, w.clone());
    assert_eq!((ic.cyc, ic.snoops, ic.busy()), (0, 0, 0));
}

/// `AceMon::unknown` counts every unknown value it is told about (rule X-1 reports) and `violations` is the sum of the checker's violations and the
/// scoreboard's errors.
#[test]
fn monitor_counts_unknown_values_and_sums_violations() {
    let w = World::new(1, 1);
    let mut mon = AceMon::new(vec![Class::Ace], w.clone());
    assert_eq!((mon.n_unknown, mon.violations()), (0, 0));
    mon.clock(true, &[AceM::default()], &[AceS::default()]);
    mon.unknown(0, "ARADDR".into());
    assert_eq!(mon.n_unknown, 1);
    mon.unknown(0, "RDATA".into());
    assert_eq!(mon.n_unknown, 2);
    let after = mon.ck.violations.len();
    assert!(after >= 2, "rule X-1: one violation per unknown value reported ({after})");
    assert_eq!(mon.violations(), after);
    w.lock().unwrap().error(1, "a".into());
    w.lock().unwrap().error(2, "b".into());
    w.lock().unwrap().error(3, "c".into());
    assert_eq!(mon.violations(), after + 3);
}

/// `AceBench::run` stops at `max` cycles (never one more) and then runs exactly 200 drain cycles.
#[test]
fn bench_run_steps_exactly_max_then_two_hundred() {
    let mut b = AceBench::new(2, 1, 4, 2, 5, 100_000, 30, None);
    b.run(10);
    assert_eq!(b.cycle, 10 + 200);
    let mut t = AceBench::new(2, 1, 4, 2, 5, 40, 80, None);
    while !t.all_done() {
        t.step();
    }
    let done_at = t.cycle;
    let mut r = AceBench::new(2, 1, 4, 2, 5, 40, 80, None);
    r.run(1_000_000);
    assert_eq!(r.cycle, done_at + 200);
}

// ---------------------------------------------------------------------------------------------------------------------------------
// handshakes: VALID and READY, RLAST

fn stalled(seed: u64, st: Stalls, nc: usize, nl: usize, f: impl Fn(AceBench) -> AceBench) -> AceBench {
    let lines = 4 + (seed % 3) as usize;
    let mut b = f(AceBench::new(nc, nl, lines, lines * 2 / 3, seed, 500, 50, None));
    let mut rng = Rng::new(seed ^ 0x57a11);
    drain(&mut b, &mut rng, &st, 500 * 600 + 50_000);
    b
}

/// A transfer happens in the cycle in which VALID and READY are both HIGH (IHI0022 A3.2.1): with the handshakes of every channel blocked in a third
/// of the cycles no beat is lost or invented, and the data, the single-writer rule and every checker rule still hold.
#[test]
fn stalled_handshakes_lose_and_invent_no_beat() {
    for seed in 0..10u64 {
        let st = Stalls::all(30);
        assert_clean(&stalled(seed, st, 3, 2, |b| b), &format!("plain {seed}"));
        assert_clean(&stalled(seed, st, 3, 2, |b| b.with_xdata()), &format!("xdata {seed}"));
        assert_clean(&stalled(seed, st, 3, 1, |b| b.with_dvm(20)), &format!("dvm {seed}"));
        assert_clean(&stalled(seed, st, 2, 2, |b| b.with_barriers(25, 0)), &format!("barriers {seed}"));
        assert_clean(&stalled(seed, st, 3, 2, |b| b.with_excl(30)), &format!("excl {seed}"));
    }
}

/// One channel at a time (heavily): the manager and the interconnect each wait for the handshake of the channel.
#[test]
fn stalled_single_channels() {
    for (i, st) in [
        Stalls { ar: 60, ..Default::default() },
        Stalls { aw: 60, ..Default::default() },
        Stalls { w: 60, ..Default::default() },
        Stalls { b: 60, ..Default::default() },
        Stalls { r: 60, ..Default::default() },
        Stalls { ac: 60, ..Default::default() },
        Stalls { cr: 60, ..Default::default() },
        Stalls { cd: 60, ..Default::default() },
    ]
    .into_iter()
    .enumerate()
    {
        for seed in 0..4u64 {
            assert_clean(&stalled(seed + 10 * i as u64, st, 3, 2, |b| b), &format!("channel {i} seed {seed}"));
        }
    }
}

/// A read response ends at RLAST or when the expected number of beats (one for the transactions without data, a line otherwise) has arrived: with RLAST
/// hidden from the managers (also from the ACE-Lite ones) every read still ends, after exactly its beats (defined here: the manager counts the beats).
#[test]
fn reads_end_by_count_when_rlast_is_missing() {
    let st = Stalls { no_rlast: true, ..Default::default() };
    for seed in 0..8u64 {
        assert_clean(&stalled(seed, st, 3, 2, |b| b), &format!("no RLAST {seed}"));
        assert_clean(&stalled(seed, st, 2, 2, |b| b.with_barriers(25, 0)), &format!("no RLAST, barriers {seed}"));
        assert_clean(&stalled(seed, st, 3, 1, |b| b.with_dvm(20)), &format!("no RLAST, dvm {seed}"));
    }
}

// ---------------------------------------------------------------------------------------------------------------------------------
// counters read from the pins

fn line_of(addr: u64) -> usize {
    ((addr - amba::ace_sys::BASE) as usize) / amba::ace_sys::LINE_BYTES
}

fn ar_kind(m: &AceM) -> Option<Kind> {
    decode_read(m.arbar & 1 != 0, m.ardomain, m.arsnoop)
}

/// A lone caching manager (nobody to snoop it, nothing to retry): its counters follow the pins. `stats[3]` counts the write responses it accepted (one B
/// handshake each); `stats[1]` the stores (every store writes fresh tokens into the golden line, one store per clock at most); `stats[0]` the load hits:
/// every completed operation is a load hit, a store done locally (no bus operation) or an operation that ended with RACK / WACK.
#[test]
fn counters_of_a_lone_caching_manager_follow_the_pins() {
    let (mut hits_seen, mut stores_seen, mut wb_seen) = (0u64, 0u64, 0u64);
    for seed in 0..12u64 {
        let lines = 1 + (seed % 4) as usize;
        let mut b = AceBench::new(1, 0, lines, lines, seed, 700, 40 + (seed % 3) as u32 * 25, None);
        let mut rng = Rng::new(seed);
        let (mut acks, mut b_hs, mut s_bus, mut g_changes) = (0u64, 0u64, 0u64, 0u64);
        let mut extra = 0;
        while b.cycle < 700 * 600 && extra < 100 {
            if b.all_done() {
                extra += 1;
            }
            let before = wl(&b).golden.clone();
            let (m, s) = step_with(&mut b, &mut rng, &Stalls::default());
            if wl(&b).golden != before {
                g_changes += 1;
            }
            if m[0].rack || m[0].wack {
                acks += 1;
            }
            if s[0].bvalid && m[0].bready {
                b_hs += 1;
            }
            if s[0].arready && m[0].arvalid && matches!(ar_kind(&m[0]), Some(Kind::ReadUnique | Kind::MakeUnique | Kind::CleanUnique)) {
                s_bus += 1;
            }
        }
        assert_clean(&b, "lone");
        let g = &b.mgrs[0];
        let local_stores = g_changes - s_bus;
        assert_eq!(g.stats[1], g_changes, "seed {seed}: stores");
        assert_eq!(g.stats[3], b_hs, "seed {seed}: write responses");
        assert_eq!(g.stats[2], 0, "seed {seed}: nothing to retry");
        assert_eq!(g.stats[0], g.ops_done - acks - local_stores, "seed {seed}: load hits");
        hits_seen += g.stats[0];
        stores_seen += g.stats[1];
        wb_seen += g.stats[3];
    }
    assert!(hits_seen > 100 && stores_seen > 100 && wb_seen > 50, "{hits_seen} {stores_seen} {wb_seen}");
}

/// A CleanUnique whose line is lost while the request is in flight is answered but obtains no unique copy: the manager stays Invalid and requests the line
/// again with ReadUnique (partial store) / MakeUnique (full line) (H Table D4-14). `stats[2]` counts these retries, once each (and no snoop answer).
#[test]
fn a_clean_unique_for_a_line_lost_meanwhile_is_retried_once() {
    let mut total = 0;
    for seed in 0..10u64 {
        let mut b = AceBench::new(3, 1, 5, 4, seed, 1200, 60, None);
        let mut rng = Rng::new(seed);
        let mut last: Vec<Option<(Kind, usize)>> = vec![None; 3];
        let mut expect_retry: Vec<Option<usize>> = vec![None; 3];
        let mut done = [0u64; 3];
        let mut extra = 0;
        while b.cycle < 1200 * 600 && extra < 100 {
            if b.all_done() {
                extra += 1;
            }
            let (m, s) = step_with(&mut b, &mut rng, &Stalls::default());
            let mut pokes = Vec::new();
            for p in 0..3 {
                if s[p].arready && m[p].arvalid {
                    let k = ar_kind(&m[p]).unwrap();
                    let l = line_of(m[p].araddr);
                    if let Some(want) = expect_retry[p].take() {
                        assert!(matches!(k, Kind::ReadUnique | Kind::MakeUnique) && l == want, "seed {seed}: the request after a lost CleanUnique is {k:?} of line {l}, line {want} expected");
                    }
                    last[p] = Some((k, l));
                    if k == Kind::CleanUnique {
                        pokes.push((p, l));
                    }
                }
                if s[p].rvalid && m[p].rready && s[p].rlast {
                    if let Some((Kind::CleanUnique, l)) = last[p].take() {
                        done[p] += 1;
                        expect_retry[p] = Some(l);
                    }
                }
            }
            // the line is lost while the CleanUnique is on its way
            let mut w = wl(&b);
            for (p, l) in pokes {
                w.st[p][l] = St::I;
            }
        }
        for p in 0..3 {
            assert_eq!(b.mgrs[p].stats[2], done[p], "seed {seed} mgr {p}: retries");
        }
        total += done.iter().sum::<u64>();
    }
    assert!(total > 20, "CleanUnique requests: {total}");
}

/// An Exclusive Load that was answered EXOKAY arms the Manager exclusive monitor; when the line is lost before the Exclusive Store the sequence is counted as a
/// failed exclusive store once, the monitor is reset (no second failure for the same sequence) and the manager goes on with an ordinary operation in the same
/// cycle (defined here: `excl_step` returns false when it starts nothing, and `issue` then picks an ordinary operation).
#[test]
fn an_exclusive_sequence_that_loses_its_line_fails_once_and_continues() {
    let (mut total_pokes, mut passes) = (0u64, 0u64);
    for seed in 0..8u64 {
        let lines = 2 + (seed % 3) as usize;
        let mut b = AceBench::new(1, 0, lines, lines, seed, 800, 100, None).with_excl(100);
        let mut rng = Rng::new(seed);
        let mut last: Option<(Kind, usize, bool)> = None;
        let (mut exokay, mut pokes) = (0, 0u64);
        let mut pending: Option<(u64, u64)> = None;
        let mut extra = 0;
        while b.cycle < 800 * 600 && extra < 100 {
            if b.all_done() {
                extra += 1;
            }
            let (m, s) = step_with(&mut b, &mut rng, &Stalls::default());
            if let Some((ops0, f0)) = pending.take() {
                // the cycle in which the Exclusive Load's acknowledge ended and the manager looked for its next operation
                let g = &b.mgrs[0];
                assert_eq!(wl(&b).excl[1], f0 + 1, "seed {seed}: one failed exclusive store for the lost line");
                assert!(g.sig.arvalid || g.sig.awvalid || g.ops_done >= ops0 + 2, "seed {seed}: no operation was started after the failed sequence");
            }
            if s[0].arready && m[0].arvalid {
                last = Some((ar_kind(&m[0]).unwrap(), line_of(m[0].araddr), m[0].arlock));
            }
            if s[0].rvalid && m[0].rready && s[0].rlast {
                if let Some((Kind::ReadClean | Kind::ReadShared, l, true)) = last.take() {
                    if s[0].rresp & 3 == 1 {
                        exokay += 1;
                        if exokay % 2 == 0 && b.mgrs[0].ops_done < 780 {
                            let mut w = wl(&b);
                            w.st[0][l] = St::I;
                            pending = Some((b.mgrs[0].ops_done, w.excl[1]));
                            pokes += 1;
                        }
                    }
                }
            }
        }
        assert!(b.all_done(), "{}", report(&b));
        let w = wl(&b);
        assert_eq!(w.excl[1], pokes, "seed {seed}: failed exclusive stores = lost lines");
        passes += w.excl[0];
        total_pokes += pokes;
    }
    assert!(total_pokes > 10 && passes > 10, "{total_pokes} {passes}");
}

// ---------------------------------------------------------------------------------------------------------------------------------
// DVM: a Sync is the message of type 4 only (H D13.2, the DVM message type is ARADDR / ACADDR [14:12])

fn lone_mgr(idx: usize, n_ops: u64, w: Shared) -> AceMgr {
    AceMgr::new(PinMgrCfg { idx, n_lines: 1, store_lines: 1, seed: 3 + idx as u64, issue_pct: if n_ops > 0 { 100 } else { 0 }, n_ops, fault: None, fault_at: 0, excl_pct: 0, dvm_pct: 0 }, w)
}

/// A caching manager that receives the DVM message parts `parts` on AC (answered on CR) and owes a DVM Complete on AR afterwards if and only if one
/// of them is a Sync (a first part, never a second one).
fn complete_requested(parts: &[u64]) -> bool {
    let w = World::new(1, 1);
    let mut m = lone_mgr(0, 0, w);
    let mut s = AceS { crready: true, ..Default::default() };
    m.clock(true, &s);
    let mut asked = false;
    for payload in parts {
        assert!(m.sig.acready, "the manager takes the next DVM message");
        s.acvalid = true;
        s.acsnoop = 0b1111;
        s.acaddr = *payload;
        m.clock(true, &s);
        s.acvalid = false;
        for _ in 0..4 {
            m.clock(true, &s);
            asked |= m.sig.arvalid && m.sig.arsnoop == 0b1110;
        }
    }
    for _ in 0..8 {
        m.clock(true, &s);
        asked |= m.sig.arvalid && m.sig.arsnoop == 0b1110;
    }
    asked
}

#[test]
fn only_a_dvm_message_of_type_four_is_a_sync_that_a_manager_completes() {
    for ty in 0..8u64 {
        let payload = 0x1230_0000 | ty << 12 | 0xA0;
        assert_eq!(complete_requested(&[payload]), ty == 4, "single-part message of type {ty}");
    }
    // a two-part message: the type is that of its first part; the second part carries other payload and is never a Sync
    assert!(!complete_requested(&[0x1230_0000 | 1 << 12 | 1, 0x2340_0000 | 4 << 12]), "two-part message of type 1, second part with bits [14:12] = 4");
    assert!(complete_requested(&[0x1230_0000 | 4 << 12 | 1, 0x2340_0000 | 4 << 12]), "two-part Sync");
}

/// The interconnect registers a DVM message as a Sync (counted, a DVM Complete to its initiator once every recipient's Complete is in) only when the
/// type is 4: port 0 sends a message of type `ty`, port 1 is a real manager.
fn ic_dvm(ty: u64) -> (u64, u64) {
    let w = World::new(2, 1);
    let mut ic = AceIc::new(IcCfg { classes: vec![Class::Ace, Class::Ace], n_lines: 1, seed: 1, fault: None, fault_at: 0 }, w.clone());
    let mut g = lone_mgr(1, 0, w.clone());
    let mut m0 = AceM { rready: true, acready: true, ..Default::default() };
    let (mut sent, mut rack_next, mut completes) = (false, false, 0u64);
    for _ in 0..300 {
        let m = [m0.clone(), g.sig.clone()];
        let s = ic.sig.clone();
        if s[0].acvalid && m0.acready && s[0].acsnoop == 0b1110 {
            completes += 1;
        }
        let ar_taken = s[0].arready && m0.arvalid;
        let r_last = s[0].rvalid && m0.rready && s[0].rlast;
        g.clock(true, &s[1]);
        ic.clock(true, &m);
        if ar_taken {
            m0.arvalid = false;
        }
        m0.rack = rack_next;
        rack_next = r_last;
        if !sent && s[0].arready {
            sent = true;
            m0.arvalid = true;
            m0.arid = 3;
            m0.araddr = 0x1230_0000 | ty << 12 | 0xA0;
            m0.arlen = 0;
            m0.arsize = 4;
            m0.arburst = 1;
            m0.arcache = 0b0010;
            m0.ardomain = 2;
            m0.arsnoop = 0b1111;
        }
    }
    let syncs = w.lock().unwrap().dvm[1];
    (syncs, completes)
}

#[test]
fn the_interconnect_registers_only_type_four_messages_as_syncs() {
    for ty in 0..8u64 {
        let (syncs, completes) = ic_dvm(ty);
        if ty == 4 {
            assert_eq!((syncs, completes), (1, 1), "a Sync is counted and its initiator gets one DVM Complete");
        } else {
            assert_eq!((syncs, completes), (0, 0), "a DVM message of type {ty} is not a Sync");
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------------------------
// a read response that ends early: the beats that never came read as zero (defined here); a scripted slave

#[derive(Default)]
struct Slave {
    rd: Option<(u32, bool)>,
    wr: Option<u32>,
    b: Option<u32>,
}

impl Slave {
    /// Read data is 0xAA bytes, one beat with RLAST at once whatever the transaction.
    fn drive(&self) -> AceS {
        let mut s = AceS { arready: self.rd.is_none(), awready: self.wr.is_none() && self.b.is_none(), wready: self.wr.is_some(), ..Default::default() };
        if let Some((id, _)) = self.rd {
            s.rvalid = true;
            s.rid = id;
            s.rdata = [0xAA; DB];
            s.rlast = true;
        }
        if let Some(id) = self.b {
            s.bvalid = true;
            s.bid = id;
        }
        s
    }
    fn update(&mut self, m: &AceM, s: &AceS) {
        if s.rvalid && m.rready {
            self.rd = None;
        } else if s.arready && m.arvalid {
            self.rd = Some((m.arid, false));
        }
        if s.bvalid && m.bready {
            self.b = None;
        }
        if s.awready && m.awvalid {
            self.wr = Some(m.awid);
        }
        if s.wready && m.wvalid && m.wlast {
            self.b = self.wr.take();
        }
    }
}

#[test]
fn unreceived_beats_of_a_short_read_response_read_as_zero() {
    // a caching manager
    let w = World::new(1, 1);
    let mut m = lone_mgr(0, 20, w.clone());
    let mut sl = Slave::default();
    for _ in 0..300 {
        let (s, p) = (sl.drive(), m.sig.clone());
        m.clock(true, &s);
        sl.update(&p, &s);
    }
    let errs = w.lock().unwrap().errors.clone();
    let want = "received stale data [aaaaaaaaaaaaaaaa, aaaaaaaaaaaaaaaa, 0, 0, 0, 0, 0, 0] (unknown bits [0, 0, 0, 0, 0, 0, 0, 0])";
    assert!(errs.iter().any(|e| e.contains(want)), "{errs:?}");
    // an ACE-Lite manager that reads back the line it owns
    let w = World::new(1, 1);
    let mut l = AceLiteMgr::new(LiteCfg { idx: 0, n_lines: 1, own_lo: 0, own_stride: 1, own_off: 0, seed: 4, issue_pct: 100, n_ops: 20, xdata: false, barrier_pct: 0, bar_fault: 0 }, w);
    let mut sl = Slave::default();
    for _ in 0..300 {
        let (s, p) = (sl.drive(), l.sig.clone());
        l.clock(true, &s);
        sl.update(&p, &s);
    }
    let want = "returned [aaaaaaaaaaaaaaaa, aaaaaaaaaaaaaaaa, 0, 0, 0, 0, 0, 0] (unknown bits [0, 0, 0, 0, 0, 0, 0, 0])";
    assert!(l.errors.iter().any(|e| e.contains(want)), "{:?}", l.errors);
}

// ---------------------------------------------------------------------------------------------------------------------------------
// configurations

/// `AceBench::new` with the configuration open to change (every default of `AceBench::new` is repeated here).
#[allow(clippy::too_many_arguments)]
fn build(nc: usize, nl: usize, lines: usize, store_lines: usize, seed: u64, ops: u64, issue: u32, fault: Option<PinFault>, fault_at: u64, tune_mgr: impl Fn(usize, &mut PinMgrCfg), tune_lite: impl Fn(usize, &mut LiteCfg)) -> AceBench {
    let w = World::new(nc + nl, lines);
    let mut classes = vec![Class::Ace; nc];
    classes.extend(vec![Class::Lite; nl]);
    let mgr_fault = matches!(fault, Some(PinFault::IllegalState | PinFault::MissingRack | PinFault::DvmBadCache | PinFault::DvmSplitId));
    let mgrs = (0..nc)
        .map(|i| {
            let mut c = PinMgrCfg { idx: i, n_lines: lines, store_lines, seed: seed * 31 + i as u64, issue_pct: issue, n_ops: ops, fault: if mgr_fault && i == 0 { fault } else { None }, fault_at, excl_pct: 0, dvm_pct: 0 };
            tune_mgr(i, &mut c);
            AceMgr::new(c, w.clone())
        })
        .collect();
    let lites = (0..nl)
        .map(|i| {
            let mut c = LiteCfg { idx: nc + i, n_lines: lines, own_lo: store_lines, own_stride: nl, own_off: i, seed: seed * 77 + i as u64, issue_pct: issue, n_ops: ops, xdata: false, barrier_pct: 0, bar_fault: 0 };
            tune_lite(i, &mut c);
            AceLiteMgr::new(c, w.clone())
        })
        .collect();
    let ic = AceIc::new(IcCfg { classes: classes.clone(), n_lines: lines, seed: seed * 13 + 5, fault: if mgr_fault { None } else { fault }, fault_at }, w.clone());
    let mon = AceMon::new(classes, w.clone());
    AceBench { w, mgrs, lites, ic, mon, cycle: 0, reverse: false }
}

fn plain(_: usize, _: &mut PinMgrCfg) {}
fn plain_l(_: usize, _: &mut LiteCfg) {}

fn state_digest(b: &AceBench) -> String {
    let v = b.mon.violations();
    let w = wl(b);
    format!("{:?}|{:?}|{:?}|{}|{:?}|{:?}|{}", w.ops, w.errors, b.mon.ck.counts, b.mon.n_events, w.golden, w.excl, v)
}

/// `AceBench::new` arms its one-shot fault at cycle 2000 (defined here, the number the documentation of the benches and the fault tests rely on): the
/// bench behaves exactly like the same system configured with `fault_at: 2000`, and a run with the fault one cycle earlier / later is another run for
/// the seeds that were picked (the fault fires at the first event of its kind at or after the cycle).
#[test]
fn the_bench_arms_its_faults_at_cycle_two_thousand() {
    // the managers' faults and the interconnect's faults take their cycle from two different places
    for class in [[PinFault::MissingRack, PinFault::IllegalState], [PinFault::StaleData, PinFault::MissingSnoop]] {
        let (mut early, mut late) = (0, 0);
        for f in class {
            for seed in 0..120u64 {
                let (nc, nl, lines) = (2 + (seed % 2) as usize, 1 + (seed / 2 % 2) as usize, 4 + (seed / 4 % 4) as usize);
                let issue = 20 + (seed % 3) as u32 * 20;
                let run = |mut b: AceBench| {
                    for _ in 0..2600 {
                        b.step();
                    }
                    state_digest(&b)
                };
                let mk = |at: u64| build(nc, nl, lines, lines * 2 / 3, seed, 100_000, issue, Some(f), at, plain, plain_l);
                let (d, lo, hi) = (run(mk(2000)), run(mk(1999)), run(mk(2001)));
                let new = run(AceBench::new(nc, nl, lines, lines * 2 / 3, seed, 100_000, issue, Some(f)));
                assert_eq!(new, d, "{f:?} seed {seed}: AceBench::new arms the fault at cycle 2000");
                early += usize::from(lo != d);
                late += usize::from(hi != d);
            }
        }
        assert!(early > 0 && late > 0, "{class:?}: seeds that tell cycle 1999 / 2001 from 2000: {early} / {late}");
    }
}

/// The interconnect that is told to hand a DVM Complete to a manager without a Sync in progress (DVM-5) picks the lowest-numbered ACE manager that is neither
/// initiator nor busy with DVM (defined here): with only manager 1 initiating Syncs, manager 0 is the target.
#[test]
fn an_early_dvm_complete_goes_to_the_lowest_idle_manager() {
    let mut to = [0u64; 4];
    for seed in 0..12u64 {
        let mut b = build(3, 1, 4, 3, seed, 100_000, 40, Some(PinFault::DvmEarlyComplete), 1000, |i, c| c.dvm_pct = if i == 1 { 30 } else { 0 }, plain_l);
        let mut rng = Rng::new(seed);
        for _ in 0..4000 {
            let (m, s) = step_with(&mut b, &mut rng, &Stalls::default());
            for p in 0..3 {
                if p != 1 && s[p].acvalid && m[p].acready && s[p].acsnoop == 0b1110 {
                    to[p] += 1;
                }
            }
        }
        assert!(b.mon.ck.fired(Rule::DvmSyncComplete), "seed {seed}: the early Complete is a DVM-5 violation");
    }
    // manager 0 is a candidate (it is busy while it owes its own Complete of the same Sync: then manager 2 is next); the initiator is never the target
    assert!(to[0] > 0 && to[2] > 0 && to[1] == 0, "DVM Completes to managers that initiated no Sync: {to:?}");
}

/// A DVM message with no other ACE manager to distribute it to (H D13.2.1) is answered at once, and a Sync with no recipient is completed at once (H D13.2.2
/// step 7, E C12.3.2 step 7: "when it has received a DVM Complete from each participating component" holds for the empty set): the interconnect sends the DVM
/// Complete on the initiator's AC channel and the checker accepts it (it raised DVM-5 "DVM Complete on AC for no DVM Sync": 97 times at seed 0).
#[test]
fn a_dvm_message_without_a_recipient_is_answered_and_its_sync_completed() {
    let (mut completes, mut syncs) = (0u64, 0u64);
    for seed in 0..4u64 {
        let mut b = AceBench::new(1, 1, 4, 3, seed, 1500, 50, None).with_dvm(40);
        let mut rng = Rng::new(seed);
        // the Completes on the lone manager's AC channel, counted from the wires
        for _ in 0..(1500 * 600 + 50_000) {
            if b.all_done() {
                break;
            }
            let (_, s) = step_with(&mut b, &mut rng, &Stalls::default());
            completes += u64::from(s[0].acvalid && s[0].acsnoop == 0b1110);
        }
        assert_clean(&b, &format!("seed {seed}"));
        assert!(wl(&b).errors.is_empty(), "{}", report(&b));
        assert!(wl(&b).dvm[0] > 100, "DVM messages: {}", wl(&b).dvm[0]);
        syncs += wl(&b).dvm[1];
    }
    assert!(syncs > 20, "Syncs: {syncs}");
    assert!(completes >= syncs, "every Sync of a lone manager is completed on its AC channel: {completes} Completes for {syncs} Syncs");
}

/// Fault isolation: the situation the old checker mistook for a bug (a DVM Complete on AC and no Sync) is a real violation when the interconnect sends a second
/// Complete: the fault `DvmEarlyComplete` with a lone ACE manager does that, and DVM-5 is the only rule that fires.
#[test]
fn a_second_complete_to_a_lone_manager_fires_dvm_5_and_only_dvm_5() {
    for seed in 0..6u64 {
        let mut b = AceBench::new(1, 1, 4, 3, seed, 100_000, 40, Some(PinFault::DvmEarlyComplete)).with_dvm(30);
        let mut rng = Rng::new(seed);
        let mut n = 0u64;
        for _ in 0..40_000 {
            let (_, s) = step_with(&mut b, &mut rng, &Stalls::default());
            n += u64::from(s[0].acvalid && s[0].acsnoop == 0b1110);
        }
        assert!(b.mon.ck.fired(Rule::DvmSyncComplete), "seed {seed}: {}", report(&b));
        assert!(b.mon.ck.violations.iter().all(|v| v.rule == Rule::DvmSyncComplete), "seed {seed}: only DVM-5: {}", report(&b));
        assert_eq!(b.mon.ck.violations.len(), 1, "seed {seed}: one injection, one violation");
        assert!(n >= 2);
    }
}

/// The PoS exclusive monitor (H D9.3.1, rule EXC-2): an Exclusive Load registers the Manager; an Exclusive CleanUnique passes with EXOKAY while the Manager
/// is registered and fails with OKAY otherwise, and a failed attempt registers the Manager too (the next one passes).
fn raw_responses(seq: &[(u8, bool)]) -> Vec<u8> {
    let w = World::new(1, 2);
    let mut ic = AceIc::new(IcCfg { classes: vec![Class::Ace], n_lines: 2, seed: 1, fault: None, fault_at: 0 }, w);
    let mut m = AceM { rready: true, ..Default::default() };
    let (mut idx, mut busy, mut first, mut rack_next) = (0, false, false, false);
    let mut out = Vec::new();
    for _ in 0..600 {
        let s = ic.sig.clone();
        let sent = m.arvalid && s[0].arready;
        if s[0].rvalid && m.rready && first {
            out.push(s[0].rresp);
            first = false;
        }
        let r_last = s[0].rvalid && m.rready && s[0].rlast;
        ic.clock(true, std::slice::from_ref(&m));
        if sent {
            m.arvalid = false;
        }
        m.rack = rack_next;
        rack_next = r_last;
        if r_last {
            busy = false;
        }
        if !busy && !m.arvalid && !m.rack && idx < seq.len() && s[0].arready {
            let (snoop, lock) = seq[idx];
            m = AceM { arvalid: true, arid: idx as u32, araddr: line_addr(0), arlen: 3, arsize: 4, arburst: 1, arcache: 0b1111, ardomain: 2, arsnoop: snoop, arlock: lock, rready: true, ..Default::default() };
            idx += 1;
            busy = true;
            first = true;
        }
    }
    out
}

#[test]
fn the_pos_monitor_registers_a_manager_whose_exclusive_store_failed() {
    const CU: u8 = 0b1011;
    const RS: u8 = 0b0001;
    let ex = |v: Vec<u8>| v.into_iter().map(|r| r & 3).collect::<Vec<_>>();
    assert_eq!(ex(raw_responses(&[(CU, true), (CU, true), (CU, true)])), [0, 1, 1], "the first Exclusive Store fails, the failed attempt registers the Manager");
    assert_eq!(ex(raw_responses(&[(RS, true), (CU, true), (CU, false)])), [1, 1, 0], "an Exclusive Load registers the Manager; without ARLOCK there is no EXOKAY");
    assert_eq!(ex(raw_responses(&[(CU, false), (CU, true)])), [0, 0], "a CleanUnique without ARLOCK registers nothing");
}

/// DVM transactions have no line (line 0): a one-line system and 1 percent of the operations are enough.
#[test]
fn dvm_exclusive_and_barrier_traffic_at_one_percent_and_with_one_line() {
    for seed in 0..4u64 {
        let mut b = AceBench::new(3, 0, 1, 1, seed, 2500, 40, None).with_dvm(30);
        b.run(2500 * 600 + 50_000);
        assert_clean(&b, "one line");
        assert!(wl(&b).dvm[0] > 100, "DVM messages with one line: {}", wl(&b).dvm[0]);
    }
    let mut b = AceBench::new(3, 1, 8, 5, 1, 30_000, 60, None).with_dvm(1);
    b.run(30_000 * 600);
    assert!(wl(&b).dvm[0] > 20, "1 percent DVM: {}", wl(&b).dvm[0]);
    let mut b = AceBench::new(3, 2, 8, 5, 2, 30_000, 60, None).with_excl(1);
    b.run(30_000 * 600);
    {
        let w = wl(&b);
        assert!(w.excl[0] + w.excl[1] > 10, "1 percent exclusive sequences: {:?}", w.excl);
    }
    let mut b = AceBench::new(2, 2, 8, 5, 3, 4000, 40, None).with_barriers(1, 0);
    b.run(4000 * 600);
    assert_clean(&b, "barriers at 1 percent");
    assert!(wl(&b).bars > 20, "1 percent barrier pairs: {}", wl(&b).bars);
}

/// With barrier pairs enabled the IDs of the ordinary transactions stay below 0x80 (the pairs use 0x80 and up, H D8.4.1 needs the pair's ID to be free:
/// defined here), also when the barrier probability is small.
#[test]
fn ordinary_ids_stay_below_the_barrier_ids() {
    let mut b = AceBench::new(1, 2, 8, 5, 4, 3000, 60, None).with_barriers(1, 0);
    let mut rng = Rng::new(1);
    let (mut max, mut n) = (0u32, 0);
    for _ in 0..40_000 {
        let (m, s) = step_with(&mut b, &mut rng, &Stalls::default());
        for p in 1..3 {
            if s[p].arready && m[p].arvalid && m[p].arbar & 1 == 0 {
                max = max.max(m[p].arid);
                n += 1;
            }
            if s[p].awready && m[p].awvalid && m[p].awbar & 1 == 0 {
                max = max.max(m[p].awid);
                n += 1;
            }
        }
    }
    assert!(n > 500 && max < 0x80 && max > 100, "ordinary requests {n}, highest ID {max:#x}");
}

// ---------------------------------------------------------------------------------------------------------------------------------
// the ACE-Lite manager's own lines

fn owns(line: usize, lo: usize, stride: usize, off: usize) -> bool {
    line >= lo && (line - lo) % stride.max(1) == off
}

/// Lines `own_lo + k * own_stride + own_off` belong to one ACE-Lite manager: it writes only those, reads them back and compares (`checked`), and reads the
/// others without a check. Three layouts (a zero stride counts as one).
#[test]
fn a_lite_manager_writes_and_checks_exactly_its_own_lines() {
    // (lite managers, lines, own_lo, stride, offsets)
    let layouts: [(usize, usize, usize, usize, [usize; 3]); 3] = [(1, 6, 0, 0, [0, 0, 0]), (3, 9, 0, 3, [0, 1, 2]), (2, 9, 1, 3, [0, 1, 0])];
    for (li, (nl, lines, lo, stride, offs)) in layouts.into_iter().enumerate() {
        for seed in 0..3u64 {
            let mut b = build(2, nl, lines, 0, seed + 7 * li as u64, 500, 80, None, 2000, plain, |i, c| {
                c.own_lo = lo;
                c.own_stride = stride;
                c.own_off = offs[i];
            });
            let mut rng = Rng::new(seed);
            let mut last_ar: Vec<Option<usize>> = vec![None; nl];
            let (mut want_checked, mut written) = (vec![0u64; nl], vec![vec![false; lines]; nl]);
            for _ in 0..500 * 600 {
                if b.all_done() {
                    break;
                }
                let (m, s) = step_with(&mut b, &mut rng, &Stalls::default());
                for i in 0..nl {
                    let p = 2 + i;
                    if s[p].awready && m[p].awvalid && m[p].awbar & 1 == 0 {
                        let l = line_of(m[p].awaddr);
                        assert!(owns(l, lo, stride, offs[i]), "layout {li} lite {i} wrote line {l}");
                        written[i][l] = true;
                    }
                    if s[p].arready && m[p].arvalid && m[p].arbar & 1 == 0 {
                        last_ar[i] = Some(line_of(m[p].araddr));
                    }
                    if s[p].rvalid && m[p].rready && s[p].rlast {
                        if let Some(l) = last_ar[i].take() {
                            want_checked[i] += u64::from(owns(l, lo, stride, offs[i]));
                        }
                    }
                }
            }
            for _ in 0..200 {
                b.step();
            }
            b.mon.finish();
            assert_clean(&b, "lite lines");
            for i in 0..nl {
                assert_eq!(b.lites[i].checked, want_checked[i], "layout {li} lite {i}: reads of own lines compared");
                for l in 0..lines {
                    assert_eq!(written[i][l], owns(l, lo, stride, offs[i]), "layout {li} lite {i} line {l}: written iff owned");
                }
            }
        }
    }
}

/// A Lite write that carries unknown bits is read back unchanged; a read that returns the unknown bits dropped is reported by the manager itself (its own
/// log and the world's) with the `X-MASK MISMATCH` prefix.
#[test]
fn a_lite_manager_logs_what_it_reports() {
    // the one-shot fault drops the unknown bits of the first line that has any (a read of a line without unknown bits does not spend it)
    let mut own_total = 0;
    for seed in 0..8u64 {
        let mut b = AceBench::new(3, 2, 8, 5, seed, 3000, 40, Some(PinFault::XLost)).with_xdata();
        b.run(3000 * 400 + 50_000);
        let w = wl(&b);
        assert!(w.errors.iter().any(|e| e.contains("X-MASK MISMATCH")), "seed {seed}: the dropped unknown bits are caught: {:?}", w.errors.iter().take(3).collect::<Vec<_>>());
        let own: Vec<&String> = b.lites.iter().flat_map(|l| l.errors.iter()).collect();
        assert!(own.iter().all(|e| e.contains("X-MASK MISMATCH: lite mgr")), "seed {seed}: {own:?}");
        for e in &own {
            assert!(w.errors.iter().any(|x| x.ends_with(e.as_str())), "the manager's message is in the world's log too: {e}");
        }
        own_total += own.len();
    }
    assert!(own_total > 0, "no ACE-Lite manager ever reported a mismatch");
}


// ---------------------------------------------------------------------------------------------------------------------------------
// a store replaces the unknown bits of the words it writes

fn token(v: u64) -> bool {
    v >> 40 == 0 && (v & 0xFFFF_FFFF) >= 0x2000_0000 && (v & 0xFFFF_FFFF) < 0x3000_0000
}

/// A lone manager holds lines whose words are all unknown: every word a store writes (a token of the manager) is known afterwards, in its copy and in the
/// golden line (defined here: a store of known data replaces unknown bits).
#[test]
fn a_store_replaces_the_unknown_bits_of_the_words_it_writes() {
    let mut tokens = 0u64;
    for seed in 0..6u64 {
        let lines = 3;
        let mut b = AceBench::new(1, 0, lines, lines, seed, 1500, 80, None);
        {
            let mut w = wl(&b);
            for l in 0..lines {
                w.st[0][l] = St::UC;
                w.data[0][l] = w.golden[l];
                w.golden_x[l] = [!0; amba::ace_sys::WORDS];
                w.xd[0][l] = [!0; amba::ace_sys::WORDS];
            }
        }
        for _ in 0..30_000 {
            b.step();
            let w = wl(&b);
            for l in 0..lines {
                for i in 0..amba::ace_sys::WORDS {
                    if token(w.golden[l][i]) {
                        assert_eq!(w.golden_x[l][i], 0, "seed {seed}: golden word {i} of line {l} is a stored token but has unknown bits");
                        tokens += 1;
                    }
                    if w.st[0][l].valid() && token(w.data[0][l][i]) {
                        assert_eq!(w.xd[0][l][i], 0, "seed {seed}: cached word {i} of line {l} is a stored token but has unknown bits");
                    }
                }
            }
        }
    }
    assert!(tokens > 1000, "{tokens}");
}

/// Unknown bits written by the ACE-Lite managers into lines that the caching managers also load and store travel with the data through snoops (also the data
/// passed dirty), write-backs and memory: every data check of the scoreboard compares the unknown-bit masks too. The lines are shared between the two kinds of
/// manager, so the ACE-Lite managers' read-back of their own lines (which cannot know about the caches' stores) is left out of the verdict.
#[test]
fn unknown_bits_survive_shared_lines_dirty_data_and_write_backs() {
    let (mut xbeats, mut ops) = ([0u64; 3], 0u64);
    for seed in 0..12u64 {
        let mut b = build(3, 2, 3, 3, seed, 2000, 60, None, 2000, plain, |i, c| {
            c.own_lo = 0;
            c.own_stride = 2;
            c.own_off = i;
            c.xdata = true;
        });
        let mut rng = Rng::new(seed);
        let mut bad = Vec::new();
        let mut extra = 0;
        while b.cycle < 2000 * 600 && extra < 100 {
            if b.all_done() {
                extra += 1;
            }
            step_with(&mut b, &mut rng, &Stalls::default());
            let errs = std::mem::take(&mut wl(&b).errors);
            bad.extend(errs.into_iter().filter(|e| !e.contains("lite mgr")));
        }
        assert!(b.all_done(), "{}", report(&b));
        assert!(bad.is_empty() && b.mon.ck.violations.is_empty(), "seed {seed}: {:?} {:?}", bad.iter().take(3).collect::<Vec<_>>(), b.mon.ck.violations.iter().take(3).map(|v| v.to_string()).collect::<Vec<_>>());
        for (acc, n) in xbeats.iter_mut().zip(b.mon.x_beats) {
            *acc += n;
        }
        ops += wl(&b).ops.iter().sum::<u64>();
    }
    assert!(xbeats.iter().all(|n| *n > 100) && ops > 10_000, "{xbeats:?} {ops}");
}

// ---------------------------------------------------------------------------------------------------------------------------------
// the interconnect's snoop counter

/// `AceIc::snoops` counts the snoop responses (CR handshakes) it received.
#[test]
fn the_interconnect_counts_its_snoop_responses() {
    let mut total = 0;
    for seed in 0..6u64 {
        let mut b = AceBench::new(3, 1, 5, 4, seed, 800, 50, None);
        let mut rng = Rng::new(seed);
        let st = Stalls { cr: 40, ..Default::default() };
        let mut n = 0u64;
        for _ in 0..800 * 600 {
            if b.all_done() {
                break;
            }
            let (m, s) = step_with(&mut b, &mut rng, &st);
            n += (0..3).filter(|&p| s[p].crready && m[p].crvalid).count() as u64;
        }
        assert_eq!(b.ic.snoops, n, "seed {seed}");
        total += n;
    }
    assert!(total > 200, "{total}");
}

// ---------------------------------------------------------------------------------------------------------------------------------
// barrier pairs with a fault: BAR-2 (the write barrier in another domain) and BAR-3 (the pair takes the ID of a transaction in flight)

#[derive(Default)]
struct BarCur {
    ar_sent: bool,
    aw_sent: bool,
    id_checked: bool,
    dom_checked: bool,
    exp_id: u32,
    exp_dom: u8,
}

#[derive(Default)]
struct BarTrack {
    cur: Option<BarCur>,
    started: u32,
    done: bool,
    wop: Option<u32>,
}

/// Runs barrier pairs with `fault` (0 none, 1 BAR-2, 2 BAR-3) and checks every pair against the documented rule (defined here): pair number k has the ID
/// 0x80 + (k mod 64) and the domain 2 on both halves, except the first pair started after more than 20 operations of the manager (BAR-2: the write half in
/// domain 1; BAR-3: the ID of the write in flight, if there is one: otherwise the next pair is the first). Returns the (operations done, write in flight)
/// at every pair start of the faulty kind and the number of faults applied.
fn bar_run(seed: u64, fault: u8, starts: &mut Vec<(u64, bool)>) -> u32 {
    let mut b = AceBench::new(1, 2, 8, 5, seed, 150, 80, None).with_barriers(60, fault);
    let mut rng = Rng::new(seed);
    let mut trk: Vec<BarTrack> = (0..2).map(|_| BarTrack::default()).collect();
    let mut applied = 0;
    let mut extra = 0;
    while b.cycle < 150 * 600 && extra < 100 {
        if b.all_done() {
            extra += 1;
        }
        let (m, s) = step_with(&mut b, &mut rng, &Stalls::default());
        for i in 0..2 {
            let p = 1 + i;
            let tr = &mut trk[i];
            if let Some(c) = tr.cur.as_mut() {
                if s[p].arready && m[p].arvalid && m[p].arbar & 1 == 1 {
                    c.ar_sent = true;
                }
                if s[p].awready && m[p].awvalid && m[p].awbar & 1 == 1 {
                    c.aw_sent = true;
                }
            }
            if s[p].bvalid && m[p].bready && tr.wop == Some(s[p].bid) {
                tr.wop = None;
            }
            let (sg, ops) = (&b.lites[i].sig, b.lites[i].ops_done);
            if sg.awvalid && sg.awbar & 1 == 0 {
                tr.wop = Some(sg.awid);
            }
            let (pin_ar, pin_aw) = (sg.arvalid && sg.arbar & 1 == 1, sg.awvalid && sg.awbar & 1 == 1);
            let new = (pin_ar && tr.cur.as_ref().is_none_or(|c| c.ar_sent)) || (pin_aw && tr.cur.as_ref().is_none_or(|c| c.aw_sent));
            if new {
                let ctr = tr.started;
                tr.started += 1;
                let (mut exp_id, mut exp_dom) = (0x80 + (ctr & 0x3F), 2u8);
                if fault > 0 {
                    starts.push((ops, tr.wop.is_some()));
                }
                if let Some(w) = tr.wop
                    && fault == 2
                    && !tr.done
                    && ops > 20
                {
                    tr.done = true;
                    exp_id = w;
                    applied += 1;
                }
                if fault == 1 && !tr.done && ops > 20 {
                    tr.done = true;
                    exp_dom = 1;
                    applied += 1;
                }
                tr.cur = Some(BarCur { exp_id, exp_dom, ..Default::default() });
            }
            if let Some(c) = tr.cur.as_mut() {
                if !c.id_checked && (pin_ar || pin_aw) {
                    let id = if pin_ar { sg.arid } else { sg.awid };
                    assert_eq!(id, c.exp_id, "seed {seed} fault {fault} lite {i}: ID of barrier pair {} (after {ops} operations)", tr.started - 1);
                    c.id_checked = true;
                }
                if !c.dom_checked && pin_aw {
                    assert_eq!(sg.awdomain, c.exp_dom, "seed {seed} fault {fault} lite {i}: domain of the write barrier of pair {} (after {ops} operations)", tr.started - 1);
                    c.dom_checked = true;
                }
            }
        }
    }
    applied
}

#[test]
fn barrier_faults_fire_once_at_the_first_pair_after_twenty_operations() {
    for fault in 0..3u8 {
        let mut starts = Vec::new();
        let mut applied = 0;
        for seed in 0..60u64 {
            applied += bar_run(seed, fault, &mut starts);
        }
        if fault == 0 {
            continue;
        }
        assert!(applied >= 30, "fault {fault}: faults applied {applied}");
        for ops in [20u64, 21] {
            let n = starts.iter().filter(|(o, w)| *o == ops && (fault == 1 || *w)).count();
            assert!(n >= 1, "fault {fault}: no pair started with exactly {ops} operations done (and a write in flight)");
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------------------------
// an Exclusive Store whose monitor was reset by a snoop while the transaction was on its way fails without storing a thing

/// The Manager exclusive monitor is reset when the line is snooped away (H D9.2.3); when the line is Unique again (here: put back by the test) by the time
/// the Exclusive CleanUnique is answered, the store still fails (one failed exclusive store, no store, no pass).
#[test]
fn an_exclusive_store_after_a_reset_monitor_fails_without_storing() {
    let mut events = 0;
    for seed in 0..80u64 {
        let mut b = AceBench::new(2, 0, 1, 1, seed, 600, 100, None).with_excl(100);
        let mut rng = Rng::new(seed);
        let mut cu_lock = [false; 2];
        let mut reset = [false; 2];
        let mut extra = 0;
        while b.cycle < 600 * 600 && extra < 100 {
            if b.all_done() {
                extra += 1;
            }
            let (e0, st0) = {
                let w = wl(&b);
                (w.excl, [b.mgrs[0].stats[1], b.mgrs[1].stats[1]])
            };
            let (m, s) = step_with(&mut b, &mut rng, &Stalls::default());
            let rlast: Vec<bool> = (0..2).map(|p| s[p].rvalid && m[p].rready && s[p].rlast).collect();
            let mut put_back = Vec::new();
            for p in 0..2 {
                if s[p].crready && m[p].crvalid && m[p].crresp & 8 == 0 && cu_lock[p] && !rlast[p] {
                    reset[p] = true;
                    put_back.push(p);
                }
                if rlast[p] && cu_lock[p] {
                    cu_lock[p] = false;
                    if reset[p] && !rlast[1 - p] {
                        let w = wl(&b);
                        assert_eq!((w.excl[0] - e0[0], w.excl[1] - e0[1]), (0, 1), "seed {seed} mgr {p}: the Exclusive Store with a reset monitor fails once");
                        assert_eq!(b.mgrs[p].stats[1], st0[p], "seed {seed} mgr {p}: and stores nothing");
                        events += 1;
                    }
                    reset[p] = false;
                }
                if s[p].arready && m[p].arvalid && m[p].arlock && ar_kind(&m[p]) == Some(Kind::CleanUnique) {
                    cu_lock[p] = true;
                    reset[p] = false;
                }
            }
            let mut w = wl(&b);
            for p in put_back {
                w.st[p][0] = St::SC;
            }
        }
    }
    assert!(events >= 3, "exclusive stores that met a reset monitor: {events}");
}

/// Syncs of two initiators in flight (E C12.2: a component counts the Completes it owes): the interconnect gives a recipient's DVM Complete to the oldest Sync that
/// reached that recipient, and the checker attributes the Completes of a Manager the same way. Seeds 21 (the checker reported DVM-5 "Complete before the Sync's AC
/// handshake" for a legal Complete of a Manager that had two Syncs in flight) and 126 (the interconnect completed a Sync before a recipient had: DVM-5 "to the
/// initiator with Completes ...") were found by the end-to-end seed sweep; the others are the sweep of the Rust bench.
#[test]
fn syncs_of_two_initiators_in_flight_are_clean_over_many_seeds() {
    let mut syncs = 0;
    for seed in [21u64, 126].into_iter().chain(0..60) {
        for (nc, nl, dvm) in [(3usize, 2usize, 20u32), (4, 1, 40)] {
            let mut b = AceBench::new(nc, nl, 8, 5, seed, 3000, 30, None).with_dvm(dvm).with_excl(15);
            b.run(3000 * 600 + 50_000);
            assert_clean(&b, &format!("seed {seed}, {nc} caching managers"));
            assert!(wl(&b).errors.is_empty(), "{}", report(&b));
            syncs += wl(&b).dvm[1];
        }
    }
    // the heavy-DVM configuration in which Syncs of all three managers overlap most
    for seed in 0..60u64 {
        let mut b = AceBench::new(3, 0, 8, 5, seed, 1500, 80, None).with_dvm(90);
        b.run(1500 * 600 + 50_000);
        assert_clean(&b, &format!("seed {seed}, 90 percent DVM"));
        syncs += wl(&b).dvm[1];
    }
    assert!(syncs > 1000, "Syncs answered: {syncs}");
}

/// Fault isolation: `DvmSyncAttribution` is the pre-fix attribution (the first Sync answered, not the oldest that reached the recipient). It completes a Sync before one
/// of its recipients did, which the checker reports as DVM-5 and nothing else, on the seeds where Syncs of two initiators overlap.
#[test]
fn the_pre_fix_sync_attribution_is_caught_by_dvm_5_alone() {
    let mut caught = Vec::new();
    // three caching managers that issue DVM messages 90 percent of the time keep several Syncs in flight (seeds 43, 79, 89 of this range overlap them in the bad order)
    for seed in 0..120u64 {
        let mut bad = AceBench::new(3, 0, 8, 5, seed, 1500, 80, Some(PinFault::DvmSyncAttribution)).with_dvm(90);
        bad.run(1500 * 600 + 50_000);
        let v = &bad.mon.ck.violations;
        assert!(v.iter().all(|x| x.rule == Rule::DvmSyncComplete), "seed {seed}: DVM-5 alone: {}", report(&bad));
        let mut good = AceBench::new(3, 0, 8, 5, seed, 1500, 80, None).with_dvm(90);
        good.run(1500 * 600 + 50_000);
        assert_clean(&good, &format!("seed {seed}, no fault"));
        if !v.is_empty() {
            caught.push(seed);
        }
    }
    assert_eq!(caught, vec![43, 79, 89], "the seeds of this range in which the pre-fix attribution completes a Sync early (defined here: the pre-fix behaviour is deterministic)");
}

/// `DvmEarlyComplete` is injected once, and the Manager it picks as the wrong recipient of a DVM Complete must have no Sync in progress (the interconnect model skips a
/// Manager that waits for the DVM Complete of its own Sync or has a DVM message in flight): then the checker can tell, and the one injection is one DVM-5 report. With
/// the Syncs of all three managers in flight a target with a Sync of its own makes the injection invisible or a second violation follow (H D13.2.2 step 7).
#[test]
fn the_early_complete_fault_is_exactly_one_violation_while_every_manager_has_syncs_in_flight() {
    for seed in 0..100u64 {
        let mut b = AceBench::new(3, 0, 8, 5, seed, 1500, 80, Some(PinFault::DvmEarlyComplete)).with_dvm(90);
        b.run(1500 * 600 + 50_000);
        let v = &b.mon.ck.violations;
        assert_eq!(v.len(), 1, "seed {seed}: one injection, one report: {}", report(&b));
        assert_eq!(v[0].rule, Rule::DvmSyncComplete, "seed {seed}");
    }
}

/// The mask of a partial store (a store that is not a whole line) has at least one word and not all eight (defined here: a whole-line store takes the MakeUnique /
/// WriteLineUnique path, not the partial one): the draw skips 0 and 0xFF and nothing else, so every other mask from 1 to 254 is drawn (the rarest, 0xFE and the
/// other seven-word masks, once in about 22000 draws).
#[test]
fn a_random_store_mask_is_every_value_but_none_and_all() {
    let w = World::new(1, 4);
    let mut m = AceMgr::new(PinMgrCfg { idx: 0, n_lines: 4, store_lines: 4, seed: 7, issue_pct: 0, n_ops: 0, fault: None, fault_at: 2000, excl_pct: 0, dvm_pct: 0 }, w);
    let mut seen = [0u32; 256];
    for _ in 0..1_000_000 {
        seen[usize::from(m.rand_mask())] += 1;
    }
    assert_eq!((seen[0], seen[255]), (0, 0), "no empty store and no whole line");
    assert!(seen[1..255].iter().all(|&n| n > 0), "every mask 1..=254 is drawn: {:?}", seen.iter().enumerate().filter(|(_, n)| **n == 0).map(|(i, _)| i).collect::<Vec<_>>());
}
