// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! EEE LPI (Clause 49 with Clause 78): the transmit checker at every limit of Table 49-2 (exact to the picosecond, with the state durations written as sample times), the
//! receive diagram at the limits of Table 49-3, and a negative for every `EeeRule` that reports exactly that rule.
#![allow(clippy::collapsible_if, clippy::needless_range_loop, clippy::type_complexity, clippy::too_many_arguments, clippy::manual_is_multiple_of, clippy::unnecessary_to_owned, clippy::manual_memcpy)]
use eth::eee::*;
use eth::pcs::{Block, Scrambler, encode};
use eth::rules::EeeRule;
use eth::xgmii::Col;
use periph::{MS, Ps, US};

struct Gen {
    scr: Scrambler,
}

impl Gen {
    fn new() -> Gen {
        Gen { scr: Scrambler::new(0x155_5555_5555_5555) }
    }
    fn lpi(&mut self) -> Block {
        scrambled(&mut self.scr, &lpi_block())
    }
    fn idle(&mut self) -> Block {
        scrambled(&mut self.scr, &encode(&Col::IDLE))
    }
}

type Seg = (TxState, Ps, bool, bool);

/// Judge a script of segments `(state, duration, lpi requested, blocks are LPI)`: two samples per segment, at its start and at its last block time.
fn judge(segs: &[Seg], tweak: impl Fn(usize, &mut TxSample)) -> LpiTxChecker {
    let mut c = LpiTxChecker::new();
    let mut g = Gen::new();
    let mut t = 100 * US;
    let mut n = 0;
    // some idle blocks first
    for _ in 0..6 {
        let s = TxSample { state: TxState::Active, mode: Mode::Data, lpi_req: false, block: Some(g.idle()) };
        c.sample(t, &s);
        t += 6400;
    }
    for &(st, dur, req, lpi) in segs {
        let mk = |g: &mut Gen| TxSample { state: st, mode: st.mode(), lpi_req: req, block: if matches!(st, TxState::Quiet | TxState::Alert) { None } else { Some(if lpi { g.lpi() } else { g.idle() }) } };
        let mut a = mk(&mut g);
        tweak(n, &mut a);
        c.sample(t, &a);
        n += 1;
        let mut b = mk(&mut g);
        tweak(n, &mut b);
        c.sample(t + dur.saturating_sub(6400).max(6400), &b);
        n += 1;
        t += dur;
    }
    // the sample that shows the state after the last segment
    let s = TxSample { state: TxState::Active, mode: Mode::Data, lpi_req: false, block: Some(g.idle()) };
    c.sample(t, &s);
    c
}

fn cycle(tsl: Ps, tql: Ps, t1u: Ps, twl: Ps) -> Vec<Seg> {
    use TxState::*;
    vec![(Sleep, tsl, true, true), (Quiet, tql, true, false), (Alert, t1u, true, false), (Wake, twl, true, true), (Sleep, tsl, true, true), (Quiet, 800 * US, false, false), (Alert, t1u, false, false), (Wake, twl, false, false)]
}

const NOM: [Ps; 4] = [5_000_000, 1_750 * US, 1_200_000, 11_000_000];

fn ids(c: &LpiTxChecker) -> Vec<&'static str> {
    c.log.ids()
}

#[test]
fn a_nominal_lpi_cycle_with_refresh_and_early_wake_is_clean() {
    let c = judge(&cycle(NOM[0], NOM[1], NOM[2], NOM[3]), |_, _| {});
    assert!(c.log.is_empty(), "{:?}", c.log.v);
    assert_eq!((c.sleeps, c.quiets, c.refreshes), (1, 2, 1));
    assert!(c.wakes >= 2 && c.lpi_blocks >= 4, "{} {}", c.wakes, c.lpi_blocks);
}

#[test]
fn every_limit_of_table_49_2_to_the_picosecond() {
    let lims: [(usize, (Ps, Ps), EeeRule); 4] = [(0, TSL, EeeRule::SleepTime), (1, TQL, EeeRule::QuietTime), (2, T1U, EeeRule::AlertTime), (3, TWL, EeeRule::WakeTime)];
    for (i, (lo, hi), rule) in lims {
        for (d, want) in [(lo, vec![]), (hi, vec![]), (lo - 1, vec![rule.id()]), (hi + 1, vec![rule.id()])] {
            let mut n = NOM;
            n[i] = d;
            let c = judge(&cycle(n[0], n[1], n[2], n[3]), |_, _| {});
            assert_eq!(ids(&c), want, "{rule:?} with {d} ps: {:?}", c.log.v);
        }
    }
}

#[test]
fn a_request_that_ends_early_leaves_sleep_and_quiet_at_any_time_up_to_the_limit() {
    use TxState::*;
    // sleep cut short by the end of the request: back to active
    let c = judge(&[(Sleep, 2_000_000, true, true), (Active, 50 * US, false, false)], |_, _| {});
    assert!(c.log.is_empty(), "{:?}", c.log.v);
    // quiet ended early by the request: alert, wake, active
    let c = judge(&[(Sleep, NOM[0], true, true), (Quiet, 300 * US, false, false), (Alert, NOM[2], false, false), (Wake, NOM[3], false, false)], |_, _| {});
    assert!(c.log.is_empty(), "{:?}", c.log.v);
    // quiet that ends after the maximum although the request ended
    let c = judge(&[(Sleep, NOM[0], true, true), (Quiet, TQL.1 + 1, false, false), (Alert, NOM[2], false, false), (Wake, NOM[3], false, false)], |_, _| {});
    assert_eq!(ids(&c), vec![EeeRule::QuietTime.id()]);
    let c = judge(&[(Sleep, NOM[0], true, true), (Quiet, TQL.1, false, false), (Alert, NOM[2], false, false), (Wake, NOM[3], false, false)], |_, _| {});
    assert!(c.log.is_empty());
}

#[test]
fn every_transmit_rule_has_a_negative() {
    use TxState::*;
    for &rule in EeeRule::ALL {
        match rule {
            EeeRule::SleepTime | EeeRule::QuietTime | EeeRule::AlertTime | EeeRule::WakeTime => {} // every_limit_of_table_49_2_to_the_picosecond
            EeeRule::TxSequence => {
                // quiet straight into wake
                let c = judge(&[(Sleep, NOM[0], true, true), (Quiet, NOM[1], true, false), (Wake, NOM[3], true, true)], |_, _| {});
                assert_eq!(ids(&c), vec![rule.id()], "{:?}", c.log.v);
                // tx_mode does not match the state
                let c = judge(&cycle(NOM[0], NOM[1], NOM[2], NOM[3]), |n, s| if n == 5 { s.mode = Mode::Data });
                assert_eq!(ids(&c), vec![rule.id()], "{:?}", c.log.v);
                // sleep without a request
                let c = judge(&[(Sleep, 1_000_000, false, false), (Active, 20 * US, false, false)], |_, _| {});
                assert!(ids(&c).contains(&rule.id()));
            }
            EeeRule::LpiCoding => {
                // an LPI block while LPI is not requested
                let c = judge(&[(Active, 20 * US, false, true)], |_, _| {});
                assert_eq!(ids(&c), vec![rule.id()], "{:?}", c.log.v);
                // idle blocks in TX_SLEEP although requested
                let c = judge(&[(Sleep, 2_000_000, true, false), (Active, 20 * US, false, false)], |_, _| {});
                assert_eq!(ids(&c), vec![rule.id()], "{:?}", c.log.v);
            }
            EeeRule::RxLpi => {} // receive_diagram_*
        }
    }
}

fn run_rx(j: &mut LpiRxJudge, t0: Ps, steps: &[(Ps, RxInput)], report: impl Fn(&LpiRx) -> (bool, bool, bool)) {
    for (dt, i) in steps {
        let t = t0 + dt;
        // the reported status is the model's own unless the test overrides it
        let mut m = j.model.clone();
        m.step(t, i);
        let (a, q, b) = report(&m);
        j.sample(t, i, a, q, b);
    }
}

fn inp(energy: bool, lock: bool, li: bool, other: bool) -> RxInput {
    RxInput { energy, block_lock: lock, li, other }
}

#[test]
fn receive_diagram_at_the_limits_of_table_49_3() {
    let rep = |m: &LpiRx| (m.rx_lpi_active(), m.rx_mode_quiet(), m.block_lock);
    // sleep on an LPI block, quiet when the lock is lost, wake on energy, active on data
    let mut j = LpiRxJudge::new();
    run_rx(&mut j, 0, &[(0, inp(true, true, false, true)), (10, inp(true, true, true, false)), (20, inp(false, false, false, false)), (30, inp(true, false, false, false)), (40, inp(true, true, false, true))], rep);
    assert!(j.log.is_empty(), "{:?}", j.log.v);
    assert_eq!(j.model.state, RxState::Active);
    // TQR: no energy for 2 ms in quiet is a link failure, 1 ps less is not
    for (d, fail) in [(TQR.0 - 1, false), (TQR.0, true)] {
        let mut m = LpiRx::new();
        m.step(0, &inp(true, true, true, false));
        m.step(10, &inp(false, false, false, false));
        assert_eq!(m.state, RxState::Quiet);
        m.step(10 + d, &inp(false, false, false, false));
        assert_eq!(m.state == RxState::LinkFail, fail, "TQR with {d} ps");
    }
    // TWR: no lock for 11.5 us in wake is a wake time fault
    for (d, fault) in [(TWR_MAX - 1, false), (TWR_MAX, true)] {
        let mut m = LpiRx::new();
        m.step(0, &inp(true, true, true, false));
        m.step(10, &inp(false, false, false, false));
        m.step(20, &inp(true, false, false, false));
        assert_eq!(m.state, RxState::Wake);
        m.step(20 + d, &inp(true, false, false, false));
        assert_eq!(m.state == RxState::Wtf, fault, "TWR with {d} ps");
        assert_eq!(m.wake_errors, u64::from(fault));
    }
    // TWTF: 10 ms in the wake time fault state without recovery is a link failure
    for (d, fail) in [(TWTF_MAX - 1, false), (TWTF_MAX, true)] {
        let mut m = LpiRx::new();
        m.step(0, &inp(true, true, true, false));
        m.step(10, &inp(false, false, false, false));
        m.step(20, &inp(true, false, false, false));
        m.step(20 + TWR_MAX, &inp(true, false, false, false));
        assert_eq!(m.state, RxState::Wtf);
        m.step(20 + TWR_MAX + d, &inp(true, false, false, false));
        assert_eq!(m.state == RxState::LinkFail, fail, "TWTF with {d} ps");
    }
    let _ = MS;
}

#[test]
fn receive_judge_negative() {
    // a receiver that stays active after an LPI block
    let mut j = LpiRxJudge::new();
    j.sample(0, &inp(true, true, false, true), false, false, true);
    j.sample(10, &inp(true, true, true, false), false, false, true);
    assert_eq!(j.log.ids(), vec![EeeRule::RxLpi.id()]);
    // a receiver that reports quiet one block early
    let mut j = LpiRxJudge::new();
    j.sample(0, &inp(true, true, true, false), true, false, true);
    j.sample(10, &inp(false, false, false, false), true, false, false);
    assert_eq!(j.log.ids(), vec![EeeRule::RxLpi.id()]);
}
