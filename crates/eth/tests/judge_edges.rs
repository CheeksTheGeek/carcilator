// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The timer windows of the receive side judges at their limits to the picosecond: the PAM4 PMD control diagram (ETH-K16 max_wait_timer 3 s +- 2 %, K17 holdoff_timer 80 ms +- 2 %, K18
//! wait_timer 25 .. 125 us, K19 lost_training_lock 20 ms; 136.8.11.7.3), the 10GBASE-KR training diagram (ETH-R9, max_wait_timer 500 ms +- 1 %: 72.6.10.3.2) and the LPI receive diagram
//! (ETH-E7, TQR 2 to 3 ms, Table 49-3). A receiver may leave at the earliest value and follow up to the latest, not before and not after.
#![allow(clippy::collapsible_if, clippy::needless_range_loop, clippy::type_complexity, clippy::too_many_arguments)]
use eth::eee::{LpiRxJudge, RxInput};
use eth::rules::{Train136Rule, TrainRule};
use eth::train::{TrainJudge, TrainState};
use eth::train136::{PmdIn, PmdJudge, PmdObs, PmdState, TxMode, Variant};
use periph::{MS, Ps, US};

fn obs(state: PmdState) -> PmdObs {
    PmdObs {
        state,
        tx: match state {
            PmdState::Quiet => TxMode::Quiet,
            PmdState::SendData => TxMode::Data,
            _ => TxMode::Training,
        },
        tx_precode: false,
        rx_precode: false,
    }
}

fn base() -> PmdIn {
    PmdIn { enable: true, local_tf_lock: true, remote_tf_lock: true, local_trained: false, remote_not_pam2: true, remote_rx_ready: false, use_quiet: false, ..Default::default() }
}

/// A judge that has seen the PMD enter `state` at `t_enter` (the inputs say what keeps it there), ready for the evaluation of the tick at `ta` (the decision of that tick is judged by the
/// tick after it, which shows `shown`).
fn run(v: Variant, path: &[(Ps, PmdState, PmdIn)], ta: Ps, shown: PmdState, i: PmdIn) -> Vec<&'static str> {
    let mut j = PmdJudge::new(v);
    for (t, s, inp) in path {
        j.tick(*t, inp, &obs(*s));
    }
    let (t_last, s_last) = (path.last().unwrap().0, path.last().unwrap().1);
    assert!(ta > t_last);
    j.tick(ta, &i, &obs(s_last));
    j.tick(ta + 1, &i, &obs(shown));
    j.log.ids()
}

fn to_train_local() -> Vec<(Ps, PmdState, PmdIn)> {
    vec![(1, PmdState::Initialize, base()), (2, PmdState::SendTf, base()), (3, PmdState::TrainLocal, base())]
}

#[test]
fn k16_max_wait_timer_to_the_picosecond() {
    let (lo, hi) = (2_940 * MS, 3_060 * MS);
    // the tick at ta decides: TIMEOUT is allowed from the minimum, required from the maximum
    assert!(run(Variant::Cl136, &to_train_local(), 3 + lo, PmdState::Timeout, base()).is_empty());
    assert_eq!(run(Variant::Cl136, &to_train_local(), 3 + lo - 1, PmdState::Timeout, base()), vec![Train136Rule::MaxWait.id()]);
    assert!(run(Variant::Cl136, &to_train_local(), 3 + hi - 1, PmdState::TrainLocal, base()).is_empty());
    assert_eq!(run(Variant::Cl136, &to_train_local(), 3 + hi, PmdState::TrainLocal, base()), vec![Train136Rule::MaxWait.id()]);
    // Clause 162: 12 s
    let (lo, hi) = (11_760 * MS, 12_240 * MS);
    assert!(run(Variant::Cl162, &to_train_local(), 3 + lo, PmdState::Timeout, base()).is_empty());
    assert_eq!(run(Variant::Cl162, &to_train_local(), 3 + lo - 1, PmdState::Timeout, base()), vec![Train136Rule::MaxWait.id()]);
    assert_eq!(run(Variant::Cl162, &to_train_local(), 3 + hi, PmdState::TrainLocal, base()), vec![Train136Rule::MaxWait.id()]);
}

#[test]
fn k17_holdoff_timer_to_the_picosecond() {
    // the max wait expired in TRAIN_LOCAL (the tick at 3 + 3.06 s must leave), TIMEOUT is seen at t0 (use_quiet false: TRAINING_FAILED after the holdoff timer)
    let mut path = to_train_local();
    path.push((3 + 3_060 * MS, PmdState::TrainLocal, base()));
    let t0 = 3 + 3_060 * MS + 10;
    path.push((t0, PmdState::Timeout, base()));
    let (lo, hi) = (78_400 * US, 81_600 * US);
    assert!(run(Variant::Cl136, &path, t0 + lo, PmdState::TrainingFailed, base()).is_empty());
    assert_eq!(run(Variant::Cl136, &path, t0 + lo - 1, PmdState::TrainingFailed, base()), vec![Train136Rule::Holdoff.id()]);
    assert!(run(Variant::Cl136, &path, t0 + hi - 1, PmdState::Timeout, base()).is_empty());
    assert_eq!(run(Variant::Cl136, &path, t0 + hi, PmdState::Timeout, base()), vec![Train136Rule::Holdoff.id()]);
}

#[test]
fn k18_wait_timer_to_the_picosecond() {
    let tr = PmdIn { local_trained: true, ..base() };
    let ready = PmdIn { remote_rx_ready: true, ..tr };
    let path = vec![(1, PmdState::Initialize, base()), (2, PmdState::SendTf, base()), (3, PmdState::TrainLocal, tr), (4, PmdState::TrainRemote, ready), (5, PmdState::LinkReady, ready)];
    let t0 = 5;
    assert!(run(Variant::Cl136, &path, t0 + 25 * US, PmdState::SendData, ready).is_empty());
    assert_eq!(run(Variant::Cl136, &path, t0 + 25 * US - 1, PmdState::SendData, ready), vec![Train136Rule::WaitTimer.id()]);
    assert!(run(Variant::Cl136, &path, t0 + 125 * US - 1, PmdState::LinkReady, ready).is_empty());
    assert_eq!(run(Variant::Cl136, &path, t0 + 125 * US, PmdState::LinkReady, ready), vec![Train136Rule::WaitTimer.id()]);
}

#[test]
fn k19_lost_training_lock_to_the_picosecond() {
    // use_quiet_in_training: the lock is lost at 10 (the first tick without it), QUIET after 20 ms without it
    let q = PmdIn { use_quiet: true, ..base() };
    let nolock = PmdIn { local_tf_lock: false, ..q };
    let mut path: Vec<(Ps, PmdState, PmdIn)> = vec![(1, PmdState::Initialize, q), (2, PmdState::SendTf, q), (3, PmdState::TrainLocal, q), (10, PmdState::TrainLocal, nolock)];
    path.push((11, PmdState::TrainLocal, nolock));
    assert!(run(Variant::Cl162, &path, 10 + 20 * MS, PmdState::Quiet, nolock).is_empty());
    assert_eq!(run(Variant::Cl162, &path, 10 + 20 * MS - 1, PmdState::Quiet, nolock), vec![Train136Rule::LostLock.id()]);
    assert_eq!(run(Variant::Cl162, &path, 10 + 20 * MS, PmdState::TrainLocal, nolock), vec![Train136Rule::LostLock.id()]);
    // without use_quiet_in_training the lock loss changes nothing
    let nq = PmdIn { local_tf_lock: false, ..base() };
    let mut path2 = path.clone();
    path2[3].2 = nq;
    path2[4].2 = nq;
    assert!(run(Variant::Cl136, &path2, 10 + 20 * MS, PmdState::TrainLocal, nq).is_empty());
}

#[test]
fn r9_max_wait_timer_of_the_ten_gigabit_training() {
    let judge = || {
        let mut j = TrainJudge::new(100);
        j.step(0, true, false, false, false, true, TrainState::SendTraining);
        j.step(1, true, true, false, false, true, TrainState::TrainLocal);
        assert!(j.log.is_empty());
        j
    };
    let (lo, hi) = (495 * MS, 505 * MS);
    let id = TrainRule::Training.id();
    let mut j = judge();
    j.step(lo - 1, true, true, false, false, true, TrainState::Failure);
    assert_eq!(j.log.ids(), vec![id], "before 495 ms");
    let mut j = judge();
    j.step(lo, true, true, false, false, true, TrainState::Failure);
    assert!(j.log.is_empty(), "at 495 ms");
    let mut j = judge();
    j.step(hi - 1, true, true, false, false, true, TrainState::TrainLocal);
    assert!(j.log.is_empty(), "a PMD may wait until 505 ms");
    j.step(hi, true, true, false, false, true, TrainState::TrainLocal);
    assert_eq!(j.log.ids(), vec![id], "505 ms");
}

fn rx(energy: bool, lock: bool, li: bool, other: bool) -> RxInput {
    RxInput { energy, block_lock: lock, li, other }
}

#[test]
fn e7_tqr_window_two_to_three_ms() {
    let id = eth::rules::EeeRule::RxLpi.id();
    // SLEEP at t = 0 (LPI blocks), QUIET at 1 (the signal goes away), then no energy: LINK_FAIL after TQR
    let judge = || {
        let mut j = LpiRxJudge::new();
        j.sample(0, &rx(true, true, true, false), true, false, true);
        j.sample(1, &rx(false, false, false, false), true, true, true);
        assert!(j.log.is_empty());
        j
    };
    let quiet = rx(false, false, false, false);
    // the receiver fails the link at 2 ms (the model's minimum), within the window, at 3 ms itself
    for d in [2 * MS, 2_500 * US, 3 * MS - 1] {
        let mut j = judge();
        j.sample(1 + d, &quiet, true, false, false);
        assert!(j.log.is_empty(), "link fail after {d}");
    }
    let mut j = judge();
    j.sample(1 + 2 * MS - 1, &quiet, true, false, false);
    assert_eq!(j.log.ids(), vec![id], "before TQR");
    let mut j = judge();
    j.sample(1 + 3 * MS - 1, &quiet, true, true, true);
    assert!(j.log.is_empty(), "a receiver may wait until 3 ms");
    j.sample(1 + 3 * MS, &quiet, true, true, true);
    assert_eq!(j.log.ids(), vec![id], "after TQR");
}
