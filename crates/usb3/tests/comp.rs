// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Compliance Mode (CP0..CP8, Ping.LFPS sequencing) and the Polling.LFPS timeout: the healthy stream is clean, the checker sees all nine patterns.

mod compneg;

#[test]
fn a_healthy_compliance_run_reports_nothing_and_shows_all_nine_patterns() {
    let mut g = compneg::Gen::new(true);
    g.healthy();
    let comp_seen = g.c.comp_patterns();
    let ids = g.end();
    for v in &g.c.v {
        eprintln!("  {} {}", v.rule.id(), v.msg);
    }
    assert_eq!(ids, Vec::<&str>::new());
    assert_eq!(comp_seen, 9);
}

#[test]
fn a_polling_run_that_ends_in_time_reports_nothing() {
    let mut g = compneg::Gen::new(false);
    g.polling_until(compneg::TO + 200);
    assert_eq!(g.end(), Vec::<&str>::new());
}

#[test]
fn a_ts1_train_that_ends_in_a_ts2_in_time_reports_nothing() {
    assert_eq!(compneg::active_in_time(), Vec::<&str>::new());
}
