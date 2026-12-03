// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Credit Grants and low power (USB4 5.3.2.1.2, Table 5-11): the tCredits interval counts while the Link is Active; a Credit Grant for a Path that was torn down starts no obligation.
//! These tests kill the mutants of the low power handling of the rule checker (`Checker::low_power`, the grant interval, `Checker::record`).

mod common;

use common::W;
use usb4::Rule;
use usb4::net::Dir;
use usb4::router::{MS, Ps, US};
use usb4::tlp::{self, GrantRec};

fn rules(w: &W) -> Vec<Rule> {
    w.c.rules().into_iter().collect()
}

fn grant(w: &mut W, t: Ps) {
    w.t = t;
    w.c.pkt(t, 0, Dir::Up, &tlp::credit_grant(&[GrantRec::path(9, 4)]).to_dws());
}

fn sleep(w: &mut W, t: Ps, on: bool) {
    w.c.low_power(t, 0, Dir::Up, on);
    w.c.low_power(t, 0, Dir::Down, on);
}

#[test]
fn credit_grant_silence_in_a_low_power_state_is_not_judged() {
    let mut w = W::new();
    grant(&mut w, 10 * MS);
    sleep(&mut w, 10 * MS + 100 * US, true);
    w.c.advance(10 * MS + 900 * US);
    assert!(rules(&w).is_empty(), "{:?}", rules(&w));
}

#[test]
fn one_direction_in_low_power_is_enough_not_to_judge() {
    let mut w = W::new();
    grant(&mut w, 10 * MS);
    w.c.low_power(10 * MS + 100 * US, 0, Dir::Down, true);
    w.c.advance(10 * MS + 900 * US);
    assert!(rules(&w).is_empty(), "{:?}", rules(&w));
}

#[test]
fn credit_grant_interval_starts_again_when_the_link_is_back_in_the_active_state() {
    for (after, bad) in [(250 * US, false), (250 * US + 1, true)] {
        let mut w = W::new();
        grant(&mut w, 10 * MS);
        sleep(&mut w, 10 * MS + 100 * US, true);
        sleep(&mut w, 11 * MS, false);
        w.c.advance(11 * MS + after);
        assert_eq!(rules(&w) == vec![Rule::GrantInterval], bad, "after {after}: {:?}", rules(&w));
    }
}

#[test]
fn a_credit_grant_for_a_path_that_was_torn_down_starts_no_obligation() {
    // a late grant (a dequeue before the teardown, the grant delayed by a sleeping Link) advertises more credits than packets were received: the egress Adapter drops it (5.3.2.1.3)
    for removed in [false, true] {
        let mut w = W::new();
        w.c.declare_path(0, Dir::Down, 9, usb4::chk::Proto::Pcie);
        grant(&mut w, 10 * MS);
        if removed {
            w.c.path_removed(0, Dir::Down, 9);
        }
        // two late grants: the first one would be a "first grant" of a fresh Path, the second advertises a credit that no received packet pays for
        for (i, credits) in [5u8, 6].into_iter().enumerate() {
            w.t = 10 * MS + 50 * US + i as u64 * US;
            w.c.pkt(w.t, 0, Dir::Up, &tlp::credit_grant(&[GrantRec::path(9, credits)]).to_dws());
        }
        assert_eq!(rules(&w) == vec![Rule::GrantAhead], !removed, "removed {removed}: {:?}", rules(&w));
    }
}
