// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The controller under the Rust benches: random traffic on the native interface, scoreboard, DFI checker, and (composed path)
//! the DDR4 devices' timing checker. Composed (DfiPhy + devices) and fast (DfiMem) must both pass.

mod common;
use common::*;
use ddr4_dfi::tb::Board;

#[test]
fn fast_path_passes() {
    let o = fast(Opts::new(3000, 5, 400_000));
    report("fast", &o);
    assert!(o.done, "traffic did not finish");
    assert_eq!(o.errors, 0);
    assert!(o.log.dfi_violations.is_empty());
    assert_eq!(o.app_viol, 0);
    assert!(o.reads > 500 && o.writes > 500);
    assert!(o.stats.refreshes > 3 && o.stats.zqcs >= 1);
}

#[test]
fn composed_path_passes_with_zero_device_violations() {
    let o = composed(Opts::new(1500, 9, 300_000));
    report("composed", &o);
    assert!(o.done, "traffic did not finish");
    assert_eq!(o.errors, 0);
    assert!(o.log.dfi_violations.is_empty());
    assert!(o.log.device_violations.is_empty(), "device checker reported violations");
    assert_eq!(o.app_viol, 0);
    assert!(o.reads > 200 && o.writes > 200);
}

/// A deliberate one-clock timing bug in the controller must be reported by the device checker under its own rule name.
#[test]
fn injected_timing_bugs_are_caught_by_their_rule() {
    let rules = ["tRCD", "tRP", "tRAS", "tRRD_L", "tCCD_L", "tWTR_L", "tRFC", "tFAW", "tWR", "tRTP"];
    let mut bad = Vec::new();
    for (i, rule) in rules.iter().enumerate() {
        let o = composed(Opts { neg: i as u32 + 1, ..Opts::new(1200, 21 + i as u64, 150_000) });
        let hits: std::collections::BTreeSet<String> = o
            .log
            .device_violations
            .iter()
            .filter_map(|v| v.split("DDR4 ").nth(1).and_then(|r| r.split(" violated").next()).map(|s| s.to_string()))
            .collect();
        eprintln!("NEG {} ({rule}): device reported {hits:?}", i + 1);
        if !hits.iter().any(|h| h.starts_with(rule)) {
            bad.push(*rule);
        }
    }
    assert!(bad.is_empty(), "rules not caught: {bad:?}");
}

#[test]
fn ecc_channel_clean_and_with_injected_errors() {
    // x72 composed path: nine devices, the check byte rides lane 8
    let o = composed(Opts { ecc: true, ..Opts::new(800, 31, 200_000) });
    report("ecc composed", &o);
    assert!(o.done && o.errors == 0 && o.log.dfi_violations.is_empty() && o.log.device_violations.is_empty());
    assert_eq!(o.stats.ecc_corrected + o.stats.ecc_uncorrectable, 0);
    // one flipped bit in every stored beat: every read is corrected, the user sees clean data
    let o = fast(Opts { ecc: true, corrupt_at: Some((3500, 2, 0x10)), ..Opts::new(1500, 33, 300_000) });
    report("ecc single-bit", &o);
    assert!(o.done && o.errors == 0, "single-bit errors must be corrected");
    assert!(o.stats.ecc_corrected > 0 && o.stats.ecc_uncorrectable == 0);
    // two flipped bits in a beat: detected, not corrected
    let o = fast(Opts { ecc: true, corrupt_at: Some((3500, 2, 0x11)), ..Opts::new(1500, 33, 300_000) });
    report("ecc double-bit", &o);
    assert!(o.stats.ecc_uncorrectable > 0 && o.errors > 0, "double-bit errors must be flagged");
}

/// PG150 (Read-Modify-Write Flow): an RMW ties up a group machine, not the whole interface; `app_rdy` is not held low for it.
#[test]
fn wr_bytes_read_modify_writes_overlap() {
    for path in ["composed", "fast"] {
        let o = Opts { ecc: true, ..Opts::new(1500, 33, 250_000) };
        let r = if path == "composed" { composed(o) } else { fast(o) };
        report(path, &r);
        assert!(r.done && r.errors == 0 && r.log.dfi_violations.is_empty() && r.log.device_violations.is_empty(), "{path}");
        assert!(r.stats.max_rmw >= 2, "{path}: RMWs never overlapped (max {})", r.stats.max_rmw);
    }
}

/// The PHY trains before `init_calib_complete`: write leveling and read centring against the devices on a board with fly-by clock skew
/// and read flight times, then the random traffic passes with zero device violations. Without training the same board fails.
#[test]
fn trained_board_traffic_passes() {
    let o = Opts::new(1500, 51, 300_000);
    let (r, wr, rd, fail) = composed_trained(o, Board::flyby(8, 150, 6, 250, 12));
    report("trained", &r);
    eprintln!("write delays {wr:?} read shifts {rd:?}");
    assert!(fail.is_none(), "{fail:?}");
    assert!(r.done && r.errors == 0 && r.log.dfi_violations.is_empty() && r.log.device_violations.is_empty(), "traffic on the trained board");
    // the clock reaches the components 150..192 ps late: DQS is placed one quarter clock after the PHY's nominal position (4 -> 5)
    assert!(wr.iter().take(8).all(|&n| n == 5), "{wr:?}");
    assert!(rd.iter().take(8).any(|&n| n >= 1));
}

/// An untrainable board: calibration fails by a named reason and `init_calib_complete` never rises (no application traffic is accepted).
#[test]
fn untrainable_board_fails_calibration_by_name() {
    let mut b = Board::flyby(8, 150, 6, 250, 12);
    b.rd_sk[5] = 1600;
    let (r, _, _, fail) = composed_trained(Opts::new(300, 52, 40_000), b);
    let f = fail.expect("calibration must fail");
    eprintln!("{f}");
    assert!(f.starts_with("RD-GATE lane 5"), "{f}");
    assert_eq!(r.reads + r.writes, 0, "no traffic before calibration");
}

/// The same board without training is not usable: the untrained PHY writes with DQS at the clock edge of the PHY and captures at the nominal
/// points, so the devices report violations and the data comes back wrong. (That is what the calibration is for.)
#[test]
fn board_needs_training() {
    let r = composed_untrained(Opts::new(400, 53, 60_000), Board::flyby(8, 150, 6, 250, 12));
    report("untrained", &r);
    assert!(r.errors > 0 || !r.log.device_violations.is_empty(), "an untrained PHY must not pass on this board");
}
