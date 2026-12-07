// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The application-interface rules (MIG-*): each is in docs/ref/mig_ddr4_ports.md, has a negative test here, and the legal
//! behaviour (including the limits: data two clocks after its command, data before it) passes.

use ddr4_mig::app::{APP_RULES, AppChecker, AppIn, AppOut};

fn out(rdy: bool, wdf_rdy: bool) -> AppOut {
    AppOut { calib_complete: true, rdy, wdf_rdy, ..AppOut::default() }
}

fn run(ecc: bool, seq: &[(AppIn, AppOut)]) -> Vec<&'static str> {
    let mut c = AppChecker::new(ecc);
    seq.iter().flat_map(|(a, o)| c.check(a, o)).map(|v| v.rule).collect()
}

fn cmd(c: u8, addr: u64) -> AppIn {
    AppIn { en: true, cmd: c, addr, ..AppIn::default() }
}

fn data(b: u8) -> AppIn {
    AppIn { wdf_wren: true, wdf_end: true, wdf_data: [b; 64], ..AppIn::default() }
}

#[test]
fn catalogue_ids_are_in_the_port_doc() {
    let md = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/ref/mig_ddr4_ports.md")).unwrap();
    for r in APP_RULES {
        assert!(md.contains(&format!("| {} |", r.id)), "{} missing from docs/ref/mig_ddr4_ports.md", r.id);
    }
}

#[test]
fn legal_traffic_is_clean() {
    let idle = AppIn::default();
    let r = out(true, true);
    // a request held while app_rdy is low, then accepted; data with the command, data one and two clocks after, data before
    assert!(run(false, &[(idle, r), (cmd(1, 8), out(false, true)), (cmd(1, 8), r), (idle, r)]).is_empty());
    assert!(run(false, &[(AppIn { en: true, cmd: 0, addr: 8, ..data(1) }, r), (idle, r), (idle, r)]).is_empty());
    assert!(run(false, &[(cmd(0, 8), r), (idle, r), (data(1), r), (idle, r)]).is_empty(), "data two clocks after the command");
    assert!(run(false, &[(data(1), r), (idle, r), (idle, r), (cmd(0, 8), r), (idle, r)]).is_empty(), "data before the command");
    // write data held while app_wdf_rdy is low
    assert!(run(false, &[(data(1), out(true, false)), (data(1), out(true, false)), (data(1), r), (idle, r)]).is_empty());
    // wr_bytes on an ECC channel
    assert!(run(true, &[(AppIn { en: true, cmd: 3, addr: 8, ..data(1) }, r), (idle, r)]).is_empty());
    // an unaligned address is not an error (the low column bits are the beat within the burst: PG150 Table 4-10)
    assert!(run(false, &[(cmd(1, 9), r), (idle, r)]).is_empty());
    // no need to wait for init_calib_complete (PG150 "init_calib_complete")
    assert!(run(false, &[(cmd(1, 8), AppOut { calib_complete: false, rdy: false, ..AppOut::default() }), (cmd(1, 8), r)]).is_empty());
}

#[test]
fn each_rule_is_reported_by_its_negative() {
    let idle = AppIn::default();
    let r = out(true, true);
    assert_eq!(run(false, &[(cmd(1, 8), out(false, true)), (idle, r)]), vec!["MIG-CMD-1"]);
    assert_eq!(run(false, &[(cmd(1, 8), out(false, true)), (cmd(1, 16), r)]), vec!["MIG-CMD-1"]);
    assert_eq!(run(false, &[(cmd(5, 8), r)]), vec!["MIG-CMD-2"]);
    // an ECC write with a non-zero mask must be wr_bytes: plain write -> MIG-WR-4, wr_bytes -> clean
    let masked = AppIn { wdf_mask: 0xff, ..data(1) };
    assert_eq!(run(true, &[(AppIn { en: true, cmd: 0, addr: 8, ..masked }, r), (idle, r)]), vec!["MIG-WR-4"]);
    assert!(run(true, &[(AppIn { en: true, cmd: 3, addr: 8, ..masked }, r), (idle, r)]).is_empty());
    assert!(run(false, &[(AppIn { en: true, cmd: 0, addr: 8, ..masked }, r), (idle, r)]).is_empty(), "masked plain write without ECC");
    assert_eq!(run(false, &[(AppIn { wdf_wren: true, wdf_end: false, ..idle }, r)]), vec!["MIG-WR-1"]);
    assert_eq!(run(false, &[(cmd(0, 8), r), (idle, r), (idle, r), (idle, r)]), vec!["MIG-WR-2"]);
    assert_eq!(run(false, &[(data(1), out(true, false)), (idle, r)]), vec!["MIG-WR-3"]);
    assert_eq!(run(false, &[(data(1), out(true, false)), (data(2), r), (idle, r)]), vec!["MIG-WR-3"]);
    assert_eq!(run(false, &[(AppIn { x_ctrl: true, ..cmd(1, 8) }, r), (idle, r)]), vec!["MIG-X-1"]);
    assert_eq!(run(false, &[(AppIn { x_axi: true, ..idle }, r), (idle, r)]), vec!["MIG-X-2"]);
    let got: std::collections::BTreeSet<&str> = APP_RULES.iter().map(|r| r.id).collect();
    for id in ["MIG-CMD-1", "MIG-CMD-2", "MIG-WR-1", "MIG-WR-2", "MIG-WR-3", "MIG-WR-4", "MIG-X-1", "MIG-X-2"] {
        assert!(got.contains(id), "{id} not registered");
    }
    assert_eq!(got.len(), 8);
}
