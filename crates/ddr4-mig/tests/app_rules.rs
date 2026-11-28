// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The application-interface rules (MIG-*): each is in docs/ref/mig_ddr4_ports.md, has a negative test here, and the legal
//! behaviour passes.

use ddr4_mig::app::{APP_RULES, AppChecker, AppIn, AppOut};

fn out(calib: bool, rdy: bool) -> AppOut {
    AppOut { calib_complete: calib, rdy, wdf_rdy: true, ..AppOut::default() }
}

fn run(seq: &[(AppIn, AppOut)]) -> Vec<&'static str> {
    let mut c = AppChecker::default();
    seq.iter().flat_map(|(a, o)| c.check(a, o)).map(|v| v.rule).collect()
}

fn cmd(addr: u64) -> AppIn {
    AppIn { en: true, cmd: 1, addr, ..AppIn::default() }
}

#[test]
fn catalogue_ids_are_in_the_port_doc() {
    let md = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/ref/mig_ddr4_ports.md")).unwrap();
    for r in APP_RULES {
        assert!(md.contains(&format!("| {} |", r.id)), "{} missing from docs/ref/mig_ddr4_ports.md", r.id);
    }
}

#[test]
fn each_rule_is_reported_by_its_negative_and_legal_traffic_is_clean() {
    let idle = AppIn::default();
    let mut ok = vec![(idle, out(true, true)), (cmd(8), out(true, false)), (cmd(8), out(true, true)), (idle, out(true, true))];
    ok.push((AppIn { wdf_wren: true, wdf_end: true, ..idle }, out(true, true)));
    assert_eq!(run(&ok), Vec::<&str>::new());
    assert_eq!(run(&[(cmd(8), out(false, true))]), vec!["MIG-CAL-1"]);
    assert_eq!(run(&[(cmd(8), out(true, false)), (idle, out(true, true))]), vec!["MIG-CMD-1"]);
    assert_eq!(run(&[(cmd(8), out(true, false)), (cmd(16), out(true, true))]), vec!["MIG-CMD-1"]);
    assert_eq!(run(&[(AppIn { cmd: 5, ..cmd(8) }, out(true, true))]), vec!["MIG-CMD-2"]);
    assert_eq!(run(&[(cmd(9), out(true, true))]), vec!["MIG-CMD-4"]);
    assert_eq!(run(&[(AppIn { wdf_wren: true, wdf_end: false, ..idle }, out(true, true))]), vec!["MIG-WR-1"]);
    for r in APP_RULES {
        assert!(["MIG-CAL-1", "MIG-CMD-1", "MIG-CMD-2", "MIG-CMD-4", "MIG-WR-1"].contains(&r.id));
    }
}
