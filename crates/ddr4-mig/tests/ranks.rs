// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Dual- and quad-rank operation of the controller under the Rust benches: CS_n and ODT per rank, per-rank mode registers (RTT_NOM /
//! RTT_WR / a different RTT_PARK per rank), refresh per rank, ZQCS to all ranks, rank-to-rank turnaround. The composed path (DfiPhy + one
//! device per rank and lane) is checked by the devices' own rules, the bus monitor of the bench (`RANK_BUS`) and the scoreboard;
//! the fast path (DfiMem) must agree.

mod common;
use common::*;

fn clean(tag: &str, o: &Out, ranks: usize) {
    report(tag, o);
    assert!(o.done, "{tag}: traffic did not finish");
    assert_eq!(o.errors, 0, "{tag}");
    assert!(o.log.dfi_violations.is_empty(), "{tag}: DFI violations");
    assert!(o.log.device_violations.is_empty(), "{tag}: device violations");
    assert!(o.log.bus_conflicts.is_empty(), "{tag}: bus conflicts {:?}", o.log.bus_conflicts.first());
    assert_eq!(o.app_viol, 0);
    assert!(o.reads > 100 && o.writes > 100);
    // every rank was refreshed (staggered) and ZQCS went out
    assert!(o.stats.refreshes >= ranks as u64 * 2, "{tag}: refreshes {}", o.stats.refreshes);
    assert!(o.stats.zqcs >= 1);
}

#[test]
fn dual_rank_composed_is_clean() {
    let o = composed(Opts { ranks: 2, ..Opts::new(1500, 41, 300_000) });
    clean("2 ranks composed", &o, 2);
    // RTT_PARK differs per rank (60 / 120 ohm): rank 1 shows 60 only as RTT_NOM (while rank 0 is accessed), rank 0 shows 120 only as RTT_WR
    assert!(o.log.rtt_nom_seen[1] > 0, "RTT_NOM seen {:?}", o.log.rtt_nom_seen);
    assert!(o.log.rtt_wr_seen[0] > 0, "RTT_WR seen {:?}", o.log.rtt_wr_seen);
}

#[test]
fn quad_rank_composed_is_clean() {
    let o = composed(Opts { ranks: 4, ..Opts::new(1500, 42, 400_000) });
    clean("4 ranks composed", &o, 4);
    assert!(o.log.rtt_nom_seen[1] > 0 && o.log.rtt_wr_seen[0] > 0);
}

#[test]
fn multi_rank_fast_path_passes() {
    for ranks in [2, 4] {
        let o = fast(Opts { ranks, ..Opts::new(3000, 43, 400_000) });
        report("fast", &o);
        assert!(o.done && o.errors == 0 && o.log.dfi_violations.is_empty() && o.app_viol == 0, "{ranks} ranks");
    }
}

/// One clock too little between the commands of two ranks: the bus monitor names the conflict (11 RD->RD, 12 WR->RD);
/// 14 leaves the other ranks unterminated. (WR->WR between ranks, 5 clocks, is not observable: nothing in the device model or the
/// monitor depends on it.)
#[test]
fn rank_turnaround_and_odt_negatives() {
    let mut misses = Vec::new();
    // WR->RD between ranks is WL - RL + 7 clocks (the write DQS of a trained lane is up to three quarter clocks late): only a grade with CL - CWL < 6 makes it
    // more than the one clock between two commands, and the overlap exists only on a board whose training moved the write DQS (the trained bench)
    for (neg, what, grade) in [(11u32, "RD->RD", ("DDR4-2666U", 750u32)), (12, "WR->RD", ("DDR4-1600K", 1250))] {
        let o = if neg == 12 {
            composed_trained(Opts { neg, ranks: 2, grade, ..Opts::new(1500, 44, 300_000) }, ddr4_dfi::tb::Board::flyby(8, 150, 6, 250, 12)).0
        } else {
            composed(Opts { neg, ranks: 2, grade, ..Opts::new(1500, 44, 300_000) })
        };
        let hit = !o.log.bus_conflicts.is_empty() || !o.log.device_violations.is_empty() || o.errors > 0;
        eprintln!("NEG {neg} {what}: bus conflicts {} device violations {} errors {}", o.log.bus_conflicts.len(), o.log.device_violations.len(), o.errors);
        misses.push((neg, hit));
    }
    for (neg, hit) in misses {
        assert!(hit, "NEG {neg} not detected");
    }
    let o = composed(Opts { neg: 14, ranks: 2, ..Opts::new(800, 45, 200_000) });
    assert!(o.done && o.errors == 0);
    assert_eq!(o.log.rtt_nom_seen[1], 0, "NEG 14: RTT_NOM on rank 1 although the ODT pins stayed low");
}
