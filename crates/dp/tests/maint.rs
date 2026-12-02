// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Link maintenance after an IRQ_HPD (CTS-LL 4.3.2.1 .. 4.3.2.4): the re-training after a lost lock, none when every lock is set, and the exact limits.

mod maint_neg;

use dp::Rule;
use maint_neg::*;
use std::collections::BTreeSet;

fn set(r: &[Rule]) -> BTreeSet<Rule> {
    r.iter().copied().collect()
}

#[test]
fn every_lost_lock_is_answered_with_a_new_training() {
    for lost in [1u8, 2, 3] {
        let (r, l) = run(lost, 5 * MS, &retrain, 5 * MS);
        assert_eq!(r, set(&[]), "lost {lost}");
        assert!(l.chk.trainings_ok >= 2);
        // not answered
        assert_eq!(run(lost, 5 * MS, &|_| {}, 150 * MS).0, set(&[Rule::LinkMaintenance]), "lost {lost}");
    }
}

#[test]
fn locks_that_are_set_need_no_training_and_a_training_inside_ten_milliseconds_is_reported() {
    assert_eq!(run(0, 5 * MS, &|_| {}, 150 * MS).0, set(&[]));
    assert_eq!(run(0, 5 * MS, &retrain, 5 * MS).0, set(&[Rule::LinkMaintenance]));
    // after the 10 ms the DPTX may train again: the first write of a pattern is 10 ms after the status read
    let late = |l: &mut dp::link::Link| {
        l.run_to(l.now + 10 * MS);
        retrain(l);
    };
    assert_eq!(run(0, 5 * MS, &late, 5 * MS).0, set(&[]));
    let early = |l: &mut dp::link::Link| {
        l.run_to(l.now + 9 * MS);
        retrain(l);
    };
    assert_eq!(run(0, 5 * MS, &early, 5 * MS).0, set(&[Rule::LinkMaintenance]));
}

#[test]
fn the_status_read_is_due_within_one_hundred_milliseconds() {
    assert_eq!(run(0, 99 * MS, &|_| {}, 20 * MS).0, set(&[]));
    assert_eq!(run(0, 101 * MS, &|_| {}, 20 * MS).0, set(&[Rule::StatusReadTime]));
    // the limit is on the read start: 100 ms is still in time
    assert_eq!(run(0, 100 * MS - 200 * US, &|_| {}, 20 * MS).0, set(&[]));
}

#[test]
fn the_retraining_deadline_is_one_hundred_milliseconds_after_the_status_read() {
    let wait = |ms: u64| move |l: &mut dp::link::Link| {
        l.run_to(l.now + ms * MS - 2 * MS);
        retrain(l);
    };
    assert_eq!(run(1, 5 * MS, &wait(98), 5 * MS).0, set(&[]));
    assert_eq!(run(1, 5 * MS, &wait(105), 5 * MS).0, set(&[Rule::LinkMaintenance]));
}

#[test]
fn the_retraining_deadline_is_exact_to_a_millisecond() {
    let after = |us: u64| move |l: &mut dp::link::Link| {
        l.run_to(l.now + us * US);
        retrain(l);
    };
    // the first TRAINING_PATTERN_SET write of the training follows about 1.2 ms after the start: 98 ms is in time, 99.5 ms is not
    assert_eq!(run(1, 5 * MS, &after(98_000), 5 * MS).0, set(&[]));
    assert_eq!(run(1, 5 * MS, &after(99_500), 5 * MS).0, set(&[Rule::LinkMaintenance]));
}
