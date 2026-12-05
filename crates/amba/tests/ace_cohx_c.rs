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
