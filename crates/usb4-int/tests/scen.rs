// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The scenarios of `usb4_int::scen` that need long simulated times: Host Router Reset (tHRReset 500 ms) and a 10 s Time Posting, both over a real Logical Layer Link.
use usb4_int::env::Opts;
use usb4_int::scen::{self, Outcome};

fn show(o: &Outcome) {
    eprintln!("{:?}\n{}", o.fail, o.counters);
    for v in &o.violations {
        eprintln!("{v}");
    }
}

#[test]
fn time_posting_10_s_ahead_over_a_sleeping_link() {
    let o = scen::run(5, &Opts::default(), 1);
    show(&o);
    assert!(o.fail.is_none() && o.rules.is_empty(), "{:?}", o.rules);
}

#[test]
fn a_router_that_never_applies_the_post_time_is_late() {
    let o = scen::run(5, &Opts { rfault: 1, ..Opts::default() }, 1);
    show(&o);
    assert_eq!(o.rules, ["U4-T10"]);
}

#[test]
fn host_router_reset_ends_within_500_ms_and_the_domain_is_enumerated_again() {
    let o = scen::run(4, &Opts::default(), 1);
    show(&o);
    assert!(o.fail.is_none() && o.rules.is_empty(), "{:?}", o.rules);
}

#[test]
fn a_host_router_reset_that_never_ends_is_caught_at_500_ms() {
    let o = scen::run(4, &Opts { nfault: 7, ..Opts::default() }, 1);
    show(&o);
    assert_eq!(o.rules, ["U4-I10"]);
}

#[test]
fn inter_domain_handshake_of_two_host_routers_over_one_link() {
    let o = scen::run(3, &Opts::default(), 0);
    show(&o);
    assert!(o.fail.is_none() && o.rules.is_empty(), "{:?} {:?}", o.fail, o.rules);
    assert!(o.counters.contains("inter_domain_exchanges=4"));
}

#[test]
fn an_inter_domain_response_with_the_wrong_sequence_number_is_caught() {
    let o = scen::run(3, &Opts { rfault: 2, ..Opts::default() }, 0);
    show(&o);
    assert_eq!(o.rules, ["U4-S2"]);
}
