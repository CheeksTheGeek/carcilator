// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Survivors of group D of `tools/mutate/logic.py` for the ACE system model (`ace_sys.rs`) and the ACE monitor (`ace.rs`).
//!
//! Every test asserts a value or a message that the code documents ("defined here") or that a clause of IHI0022 H gives (rule ids of `docs/ref/ace/rules.md`);
//! none of them is a digest. The scoreboard tests replay the event tap of the system with an independent shadow of the cache states.

use amba::ace::*;
use amba::ace_sys::*;
use amba::types::INCR;

fn shadow_system(cfg: AceSysCfg, steps: usize, cap: usize) -> (u32, u32, u32, u32) {
    // returns the number of (single-writer, two-dirty, stale-after-store-hit, steps checked) cases that the replay found; asserts the scoreboard agrees with the shadow
    let n = cfg.n_cached + cfg.n_lite;
    let lines = cfg.n_lines;
    let mut s = AceSystem::new(cfg);
    s.ck.tap = Some(Vec::new());
    s.arm_fault();
    let mut st = vec![vec![St::I; lines]; n];
    let mut seen = 0usize;
    let (mut swmr, mut two_dirty, mut stale, mut checked) = (0, 0, 0, 0);
    for _ in 0..steps {
        let before = s.errors.len();
        let gold: Vec<_> = (0..lines).map(|l| s.golden_line(l)).collect();
        let stores = s.stats.stores;
        s.step();
        let mut touched = std::collections::BTreeSet::new();
        let tap = s.ck.tap.as_ref().unwrap();
        for (_, ev) in &tap[seen..] {
            if let Ev::Trans { mgr, addr, to, .. } = ev {
                let l = ((addr - BASE) / LINE_BYTES as u64) as usize;
                st[*mgr][l] = *to;
                touched.insert(l);
            }
        }
        seen = tap.len();
        let changed: Vec<usize> = (0..lines).filter(|&l| s.golden_line(l) != gold[l]).collect();
        // a store applied to a line the manager already owned (no state change to report): only `apply_store` touches the line
        let hit_store = s.stats.stores > stores && changed.len() == 1;
        if s.errors.len() >= cap {
            break;
        }
        if hit_store {
            touched.insert(changed[0]);
        }
        let new: Vec<String> = s.errors[before..].to_vec();
        for &l in &touched {
            let col: Vec<St> = (0..n).map(|m| st[m][l]).collect();
            let uniq = col.iter().filter(|x| x.unique()).count();
            let valid = col.iter().filter(|x| x.valid()).count();
            let dirty = col.iter().filter(|x| x.dirty()).count();
            let want_swmr = uniq > 1 || (uniq == 1 && valid > 1);
            let got_swmr = new.iter().any(|e| e.contains(&format!("single-writer violation on line {l}:")));
            assert_eq!(got_swmr, want_swmr, "cycle {} line {l} {col:?}: {new:?}", s.now);
            let got_dirty = new.iter().any(|e| e.contains(&format!("two dirty owners of line {l}:")));
            assert_eq!(got_dirty, dirty > 1, "cycle {} line {l} {col:?}: {new:?}", s.now);
            swmr += u32::from(want_swmr);
            two_dirty += u32::from(dirty > 1);
            checked += 1;
        }
        if hit_store {
            let l = changed[0];
            let holders = (0..n).filter(|&m| st[m][l].valid()).count();
            if holders > 1 {
                // every other valid copy holds the old words: the scoreboard reports it in the cycle of the store (module doc: after every cycle ...)
                assert!(new.iter().any(|e| e.contains(&format!("holds stale copy of line {l} "))), "cycle {} line {l}: store hit left a stale copy unreported: {new:?}", s.now);
                stale += 1;
            }
        }
    }
    (swmr, two_dirty, stale, checked)
}

#[test]
fn scoreboard_reports_swmr_two_dirty_and_stale_copies_in_the_cycle_they_arise() {
    // `MissingSnoop` leaves a copy behind a ReadUnique: two Unique owners, two Dirty owners, a Unique owner next to a sharer, and stores that make the sharer stale
    let (mut swmr, mut dirty, mut stale, mut checked) = (0, 0, 0, 0);
    for seed in 1..=60u64 {
        let mut cfg = AceSysCfg::new(3, 0, 1 + (seed % 2) as usize, seed);
        cfg.fault = Some(AceFault::MissingSnoop);
        cfg.issue_pct = 60;
        let (a, b, c, d) = shadow_system(cfg, 4000, 40);
        swmr += a;
        dirty += b;
        stale += c;
        checked += d;
    }
    assert!(swmr > 0 && dirty > 0 && stale > 0, "coverage: swmr {swmr} dirty {dirty} stale {stale} checked {checked}");
}

#[test]
fn the_error_list_keeps_the_first_fifty_errors() {
    // defined here (`error`): at most 50 scoreboard errors are kept (the 51st and later are dropped); with 6 caching managers on one line the injected
    // fault makes the scoreboard report far more than 50 in some runs
    let mut hit_cap = 0;
    for seed in 1..=6u64 {
        let mut cfg = AceSysCfg::new(6, 0, 1, seed);
        cfg.fault = Some(AceFault::MissingSnoop);
        cfg.issue_pct = 90;
        let mut s = AceSystem::new(cfg);
        s.arm_fault();
        s.run(4000, 400_000);
        assert!(s.errors.len() <= 50, "seed {seed}: {}", s.errors.len());
        hit_cap += usize::from(s.errors.len() == 50);
    }
    assert!(hit_cap > 0, "no run reached the cap");
}

#[test]
fn memory_starts_with_the_documented_pattern() {
    // defined here (`new`): word w of line l holds 0x1000_0000 + l * WORDS + w, in memory and in the golden copy
    let s = AceSystem::new(AceSysCfg::new(2, 1, 5, 1));
    for l in 0..5 {
        for w in 0..WORDS {
            let v = 0x1000_0000 + (l * WORDS + w) as u64;
            assert_eq!(s.mem_line(l)[w], v, "mem {l}/{w}");
            assert_eq!(s.golden_line(l)[w], v, "golden {l}/{w}");
        }
    }
}

#[test]
fn the_fault_is_armed_after_cycle_2000_and_consumed_afterwards() {
    // defined here (`run`, `fault_consumed`): a configured fault arms when the loop starts a cycle with now == 2000 and counts as consumed
    // only once it is disarmed after cycle 2000; `issue_pct = 0` keeps the system idle so that nothing can consume it
    let mut cfg = AceSysCfg::new(2, 0, 1, 7);
    cfg.fault = Some(AceFault::MissingRack);
    cfg.issue_pct = 0;
    // run 1: the last loop iteration starts at now == 1999 -> never armed, and the cycle counter has not passed 2000
    let mut s = AceSystem::new(cfg.clone());
    s.run(1, 2000);
    assert_eq!(s.now, 2000);
    assert!(!s.fault_consumed(), "now == 2000 is not past 2000");
    s.step();
    assert_eq!(s.now, 2001);
    assert!(s.fault_consumed(), "never armed (the loop stopped before the iteration at now == 2000), cycle 2001 > 2000");
    // run 2: one more iteration (now == 2000) arms the fault; it stays armed (idle system) so it is not consumed
    let mut s = AceSystem::new(cfg.clone());
    s.run(1, 2001);
    assert_eq!(s.now, 2001);
    assert!(!s.fault_consumed(), "armed at now == 2000 and still pending");
    // the predicate steps: no fault, never consumed
    let mut none = AceSystem::new(AceSysCfg::new(2, 0, 1, 7));
    for _ in 0..2002 {
        none.step();
    }
    assert!(!none.fault_consumed());
    // the cycle bound: a fault that is not armed is consumed from cycle 2001 on and not at 2000
    let mut s = AceSystem::new(cfg.clone());
    for _ in 0..1999 {
        s.step();
    }
    assert!(!s.fault_consumed());
    s.step();
    assert_eq!(s.now, 2000);
    assert!(!s.fault_consumed());
    s.step();
    assert!(s.fault_consumed());
    // arm_fault arms at once: the fault is consumed during a short run, well before cycle 2000
    let mut cfg2 = AceSysCfg::new(3, 1, 2, 11);
    cfg2.fault = Some(AceFault::StaleData);
    let mut s = AceSystem::new(cfg2);
    s.arm_fault();
    s.run(400, 20_000);
    assert!(!s.errors.is_empty() || !s.ck.violations.is_empty(), "armed fault left no trace");
}

#[test]
fn arm_fault_makes_a_short_run_fail() {
    for (f, seed) in [(AceFault::IllegalState, 5u64), (AceFault::MissingSnoop, 9), (AceFault::StaleData, 4)] {
        let mut cfg = AceSysCfg::new(3, 1, 2, seed);
        cfg.fault = Some(f);
        let mut s = AceSystem::new(cfg);
        s.arm_fault();
        s.run(100, 1500);
        assert!(s.now < 2000, "short run");
        assert!(!s.errors.is_empty() || !s.ck.violations.is_empty(), "{f:?}");
    }
}

#[test]
fn a_32_manager_system_snoops_manager_31() {
    // `bit(m)` is one bit per manager of a u32 directory: all 32 managers must be snooped
    for seed in 1..=3u64 {
        let mut cfg = AceSysCfg::new(32, 0, 1, seed);
        cfg.issue_pct = 30;
        let mut s = AceSystem::new(cfg);
        s.run(1500, 100_000);
        assert!(s.errors.is_empty(), "{:?}", s.errors.iter().take(3).collect::<Vec<_>>());
        assert!(s.ck.violations.is_empty(), "{:?}", s.ck.violations.iter().take(3).map(|v| v.to_string()).collect::<Vec<_>>());
    }
}

#[test]
fn every_lost_cleanunique_is_retried_before_run_returns() {
    // module doc (`install`, H Table D4-14): a CleanUnique whose copy was invalidated while it waited is requested again (ReadUnique / MakeUnique);
    // `run` drains until no job and no retry is pending
    let mut lost_total = 0u64;
    for seed in 1..=200u64 {
        let mut cfg = AceSysCfg::new(2 + (seed % 3) as usize, (seed % 2) as usize, 1, seed);
        cfg.issue_pct = 50;
        let mut s = AceSystem::new(cfg);
        s.ck.tap = Some(Vec::new());
        s.run(40 + seed % 30, 100_000);
        assert!(s.errors.is_empty() && s.ck.violations.is_empty());
        let mut wait: Vec<Option<u64>> = vec![None; 8];
        let mut cu_id: Vec<Option<u32>> = vec![None; 8];
        let mut retried = 0u64;
        for (_, ev) in s.ck.tap.as_ref().unwrap() {
            match ev {
                Ev::Req(r) => {
                    if let Some(a) = wait[r.mgr].take() {
                        assert!(!r.write && (r.snoop == 7 || r.snoop == 12) && r.addr == a, "retry of a lost CleanUnique: {r:?}");
                        retried += 1;
                    }
                    cu_id[r.mgr] = (!r.write && r.snoop == 11).then_some(r.id);
                }
                Ev::R { mgr, id, last: true, .. } if cu_id[*mgr] == Some(*id) => wait[*mgr] = Some(BASE),
                Ev::Trans { mgr, why: Why::Read { kind: Kind::CleanUnique, .. }, .. } => wait[*mgr] = None,
                _ => {}
            }
        }
        assert!(wait.iter().all(|w| w.is_none()), "seed {seed}: a lost CleanUnique was never retried");
        assert_eq!(retried, s.stats.lost_cleanunique, "seed {seed}");
        lost_total += s.stats.lost_cleanunique;
    }
    assert!(lost_total > 0);
}

// ---- the monitor (ace.rs)

fn dvm_req(mgr: usize, id: u32, addr: u64, snoop: u8) -> Ev {
    Ev::Req(AReq { mgr, write: false, id, addr, len: 0, size: 4, burst: INCR, lock: false, cache: 0b0010, prot: 0, domain: 1, bar: 0, snoop, unique: false })
}

#[test]
fn the_first_dvm_message_may_be_a_sync_with_several_recipients() {
    // H D13.2.2 steps 5-7 (DVM-5): the recipients of a Sync each complete after their own AC handshake; the first DVM message of a run is a Sync here
    let mut ck = Checker::new(AceCfg::new(vec![Class::Ace; 3], 16, 64));
    ck.event(1, dvm_req(0, 1, 0x4000, 0b1111));
    ck.event(2, Ev::Ac { mgr: 1, addr: 0x4000, snoop: 0b1111 });
    ck.event(3, Ev::Cr { mgr: 1, resp: 0 });
    ck.event(4, Ev::Ac { mgr: 2, addr: 0x4000, snoop: 0b1111 });
    ck.event(5, Ev::Cr { mgr: 2, resp: 0 });
    ck.event(6, dvm_req(1, 1, 0, 0b1110));
    ck.event(7, dvm_req(2, 1, 0, 0b1110));
    assert!(!ck.fired(Rule::DvmSyncComplete), "{:?}", ck.violations.iter().map(|v| v.to_string()).collect::<Vec<_>>());
    // and a Complete of a recipient before its own AC handshake is still DVM-5
    let mut ck = Checker::new(AceCfg::new(vec![Class::Ace; 3], 16, 64));
    ck.event(1, dvm_req(0, 1, 0x4000, 0b1111));
    ck.event(2, Ev::Ac { mgr: 1, addr: 0x4000, snoop: 0b1111 });
    ck.event(3, Ev::Cr { mgr: 1, resp: 0 });
    ck.event(4, dvm_req(2, 1, 0, 0b1110));
    assert_eq!(ck.fired_count(Rule::DvmSyncComplete), 1);
}
