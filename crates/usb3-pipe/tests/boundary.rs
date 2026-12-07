// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The PIPE checker driven signal by signal: every limit (cycle counts, single-condition faults of an OR'ed rule) is pinned from both sides.
//! Written after a mutation run (tools/mutate, docs/ref/usb3/mutation-report.md) showed the model-driven tests left them free.

use usb3::checker::LineItem;
use usb3_pipe::checker::PipeChecker;
use usb3_pipe::pipe::*;

struct D {
    c: PipeChecker,
    m: MacSigs,
    p: PhySigs,
    li: LineItem,
    lo: LineItem,
    term: bool,
}

impl D {
    fn new() -> D {
        D { c: PipeChecker::default(), m: MacSigs::default(), p: PhySigs { rx_elec_idle: true, ..Default::default() }, li: LineItem::Idle, lo: LineItem::Idle, term: false }
    }
    fn step(&mut self) {
        self.c.cycle(&self.m, &self.p, self.li, self.lo, self.term);
    }
    fn run(&mut self, n: u64) {
        for _ in 0..n {
            self.step();
        }
    }
    /// A pulse of PhyStatus for one cycle.
    fn status(&mut self) {
        self.p.phy_status = true;
        self.step();
        self.p.phy_status = false;
    }
    /// Reset, Reset# deasserted, the PhyStatus pulse, then quiet in P2.
    fn up() -> D {
        let mut d = D::new();
        d.run(3);
        d.m.reset_n = true;
        d.step();
        d.status();
        d.run(2);
        assert!(d.c.rule_set().is_empty(), "bring-up: {:?}", d.c.rule_set());
        d
    }
    fn rules(&self) -> Vec<&'static str> {
        self.c.rule_set()
    }
}

const RST: &str = "U3-PIPE-6";
const MOVE: &str = "U3-PIPE-1";
const WAIT: &str = "U3-PIPE-2";
const IDLE: &str = "U3-PIPE-3";
const LOWP: &str = "U3-PIPE-4";
const DET: &str = "U3-PIPE-5";
const LFPS: &str = "U3-PIPE-7";
const DRES: &str = "U3-PIPE-8";
const RATE: &str = "U3-PIPE-10";
const RXB: &str = "U3-PIPE-11";

#[test]
fn each_reset_pin_is_checked_on_its_own() {
    for (what, f, bad) in [
        ("PowerDown", (|m: &mut MacSigs| m.power_down = pd::P0) as fn(&mut MacSigs), true),
        ("TxElecIdle", |m| m.tx_elec_idle = false, true),
        ("TxDetectRx", |m| m.tx_detect_rx = true, true),
        ("nothing", |_| (), false),
    ] {
        let mut d = D::new();
        f(&mut d.m);
        d.run(2);
        assert_eq!(d.rules(), if bad { vec![RST] } else { vec![] }, "{what} in reset");
    }
}

#[test]
fn operation_in_the_cycle_of_the_reset_phystatus_is_flagged_per_signal() {
    for (what, f, bad) in [
        ("PowerDown", (|m: &mut MacSigs| m.power_down = pd::P0) as fn(&mut MacSigs), true),
        ("TxDetectRx", |m| m.tx_detect_rx = true, true),
        ("TxElecIdle", |m| m.tx_elec_idle = false, true),
        ("nothing", |_| (), false),
    ] {
        let mut d = D::new();
        d.run(2);
        d.m.reset_n = true;
        d.step();
        f(&mut d.m);
        d.p.phy_status = true;
        d.step();
        let r = d.rules();
        assert!(r.contains(&RST) == bad, "{what}: {r:?}");
    }
    // the same moves one cycle after the PhyStatus pulse are normal operation
    let mut d = D::up();
    d.m.power_down = pd::P0;
    d.step();
    assert!(!d.rules().contains(&RST));
}

#[test]
fn txelecidle_is_asserted_when_power_down_leaves_p0_or_p1() {
    // (from, to, TxElecIdle held low in both cycles) -> flagged
    for (a, b, flagged) in [(pd::P0, pd::P2, true), (pd::P1, pd::P2, true), (pd::P0, pd::P1, true), (pd::P2, pd::P0, false), (pd::P3, pd::P0, false)] {
        let mut d = D::up();
        // get to `a` legally with TxElecIdle asserted, then deassert it and move
        d.m.power_down = a;
        d.step();
        d.status();
        d.run(1);
        d.p.rx_elec_idle = true;
        d.m.tx_elec_idle = false;
        d.run(1);
        let before = d.c.v.len();
        d.m.power_down = b;
        d.step();
        let n = d.c.v[before..].iter().filter(|v| v.rule.id() == IDLE).count();
        assert_eq!(n > 0, flagged, "P{a} -> P{b} with TxElecIdle low: {:?}", d.c.v[before..].iter().map(|v| v.msg.clone()).collect::<Vec<_>>());
    }
}

#[test]
fn p1_to_p0_and_p2_entry_conditions() {
    let go = |a: u8, b: u8, idle_at_move: bool, rx_idle: bool| {
        let mut d = D::up();
        d.m.power_down = a;
        d.step();
        d.status();
        d.run(1);
        let before = d.c.v.len();
        d.m.tx_elec_idle = idle_at_move;
        d.p.rx_elec_idle = rx_idle;
        d.m.power_down = b;
        d.step();
        d.c.v[before..].iter().filter(|v| v.rule.id() == IDLE).count()
    };
    // P1 -> P0 needs TxElecIdle asserted (the MAC asserts it before the transition)
    assert_eq!(go(pd::P1, pd::P0, true, true), 0);
    assert_eq!(go(pd::P1, pd::P0, false, true), 1);
    assert_eq!(go(pd::P2, pd::P0, false, true), 0, "from P2 the rule does not apply");
    // P2 is entered when the receiver is idle (except from P3)
    assert_eq!(go(pd::P0, pd::P2, true, true), 0);
    assert_eq!(go(pd::P0, pd::P2, true, false), 1);
    assert_eq!(go(pd::P3, pd::P2, true, false), 0);
    assert_eq!(go(pd::P0, pd::P1, true, false), 0, "only P2 needs the idle receiver");
}

#[test]
fn power_moves_and_the_wait_for_phystatus() {
    let mut d = D::up();
    d.m.power_down = pd::P1;
    d.step();
    assert!(d.rules().contains(&MOVE), "P2 -> P1 is not a legal move");
    let mut d = D::up();
    d.m.power_down = pd::P0;
    d.step();
    d.m.power_down = pd::P2;
    d.step();
    assert!(d.rules().contains(&WAIT), "a second PowerDown change before the PhyStatus of the first");
    let mut d = D::up();
    d.m.power_down = pd::P0;
    d.step();
    d.status();
    d.m.power_down = pd::P2;
    d.step();
    assert!(!d.rules().contains(&WAIT));
    // transmitting in P2 / P3
    let mut d = D::up();
    d.m.tx_elec_idle = false;
    d.step();
    assert_eq!(d.rules(), vec![LOWP]);
}

fn detect_in(pd_state: u8) -> D {
    let mut d = D::up();
    if pd_state != pd::P2 {
        d.m.power_down = pd_state;
        d.step();
        d.status();
        d.run(2);
    }
    d
}

#[test]
fn receiver_detect_conditions_and_result() {
    // detect in P2 answered with RxStatus 011 when terminated, 000 when not
    for (term, rxs_ok, bad) in [(true, rxs::DETECTED, false), (true, rxs::OK, true), (false, rxs::OK, false), (false, rxs::DETECTED, true)] {
        let mut d = detect_in(pd::P2);
        d.term = term;
        d.m.tx_detect_rx = true;
        d.step();
        d.p.rx_status = rxs_ok;
        d.status();
        assert_eq!(d.rules().contains(&DRES), bad, "far end terminated {term}, RxStatus {rxs_ok}");
    }
    // a detect request needs TxElecIdle, the P2 / P3 state and no power change in flight to count as a detect: otherwise the PhyStatus is not a detect result
    for (what, f) in [("TxElecIdle low", (|d: &mut D| d.m.tx_elec_idle = false) as fn(&mut D)), ("pending PowerDown", |d| d.m.power_down = pd::P0)] {
        let mut d = detect_in(pd::P2);
        d.term = true;
        f(&mut d);
        d.m.tx_detect_rx = true;
        d.step();
        d.p.rx_status = rxs::OK;
        d.status();
        assert!(!d.rules().contains(&DRES), "{what}: not a detect");
    }
    let mut d = detect_in(pd::P3);
    d.term = true;
    d.m.tx_detect_rx = true;
    d.step();
    d.p.rx_status = rxs::OK;
    d.status();
    assert!(d.rules().contains(&DRES), "detect in P3 is a detect");
    // a detect in P1 is not allowed, and neither is dropping TxDetectRx before PhyStatus
    let mut d = detect_in(pd::P2);
    d.m.power_down = pd::P1;
    d.step();
    d.status();
    d.m.tx_detect_rx = true;
    d.step();
    assert!(d.rules().contains(&DET), "TxDetectRx in P1");
    let mut d = detect_in(pd::P2);
    d.m.tx_detect_rx = true;
    d.step();
    d.m.tx_detect_rx = false;
    d.step();
    assert!(d.rules().contains(&DET), "dropped before PhyStatus");
}

#[test]
fn a_detect_with_no_phystatus_is_reported_after_max_wait_cycles() {
    for (extra, flagged) in [(0u64, false), (1, true)] {
        let mut d = detect_in(pd::P2);
        d.m.tx_detect_rx = true;
        d.step(); // the cycle of the rising edge: cyc - start = 0
        let w = d.c.max_wait;
        d.run(w + extra);
        assert_eq!(d.rules().contains(&DRES), flagged, "{extra} cycles beyond max_wait");
    }
}

#[test]
fn an_lfps_request_while_a_detect_is_open_is_flagged() {
    // P2 detect open, PowerDown moves to P0 (PowerWait), the PhyStatus completes the move, TxDetectRx still high with TxElecIdle: an LFPS request
    // in P0 while the detect never completed
    let mut d = detect_in(pd::P2);
    d.m.tx_detect_rx = true;
    d.step();
    d.m.power_down = pd::P0;
    d.step();
    d.status();
    d.run(2);
    assert!(d.rules().contains(&DET), "{:?}", d.rules());
    let hits = d.c.v.iter().filter(|v| v.msg.contains("LFPS requested before")).count();
    assert!(hits > 0, "{:?}", d.c.v.iter().map(|v| v.msg.clone()).collect::<Vec<_>>());
}

#[test]
fn rx_lfps_is_reflected_within_60_cycles_and_10_us_in_p3() {
    for (pdn, lim) in [(pd::P2, 60u64), (pd::P3, 5000)] {
        for (extra, flagged) in [(0u64, false), (1, true)] {
            let mut d = detect_in(pdn);
            d.li = LineItem::Lfps;
            d.run(1 + lim + extra); // the first cycle starts the count; the check is `cycles since start > lim`
            assert_eq!(d.rules().contains(&LFPS), flagged, "P{pdn}: {extra} cycles beyond {lim}");
        }
    }
}

#[test]
fn tx_lfps_must_appear_within_50_cycles_of_the_request() {
    // the request of P0: TxElecIdle with TxDetectRx; of P1: TxElecIdle low
    for kind in ["P0", "P1"] {
        for (extra, flagged) in [(0u64, false), (1, true)] {
            let mut d = D::up();
            d.m.power_down = pd::P0;
            d.step();
            d.status();
            d.run(1);
            if kind == "P0" {
                d.m.tx_detect_rx = true;
            } else {
                d.m.power_down = pd::P1;
                d.step();
                d.status();
                d.m.tx_elec_idle = false;
            }
            d.step(); // start cycle
            d.run(50 + extra);
            let n = d.c.v.iter().filter(|v| v.rule.id() == LFPS).count();
            assert_eq!(n > 0, flagged, "{kind}: {extra} cycles beyond 50");
        }
    }
    // LFPS on the line in time clears the request
    let mut d = D::up();
    d.m.power_down = pd::P0;
    d.step();
    d.status();
    d.m.tx_detect_rx = true;
    d.step();
    d.run(10);
    d.lo = LineItem::Lfps;
    d.run(100);
    assert!(!d.rules().contains(&LFPS));
}

#[test]
fn rate_changes_only_in_p0_or_p2_with_txelecidle_and_data_waits_for_phystatus() {
    let go = |idle: bool, pdn: u8| {
        let mut d = D::up();
        d.m.power_down = pdn;
        d.step();
        d.status();
        d.m.tx_elec_idle = idle;
        d.step();
        d.m.rate = 1;
        d.step();
        d
    };
    assert!(!go(true, pd::P0).rules().contains(&RATE));
    assert!(!go(true, pd::P2).rules().contains(&RATE));
    assert!(go(false, pd::P0).rules().contains(&RATE));
    assert!(go(false, pd::P2).rules().contains(&RATE));
    // PIPE 8.4.2: not in P1 (the PCIe flow of 8.4.1 allowed it) and not in P3
    assert!(go(true, pd::P1).rules().contains(&RATE));
    assert!(go(true, pd::P3).rules().contains(&RATE));
    // data before the PhyStatus of the rate change
    let mut d = go(true, pd::P0);
    d.m.tx_elec_idle = false;
    d.step();
    assert!(d.c.v.iter().any(|v| v.msg.contains("before the PhyStatus of the rate change")));
    // RxValid without RxDataValid at 10 GT/s (after the rate change completed)
    let mut d = go(true, pd::P0);
    d.status();
    d.p.rx_valid = true;
    d.p.rx_data_valid = false;
    d.step();
    assert!(d.rules().contains(&RXB));
    let mut d = go(true, pd::P0);
    d.status();
    d.p.rx_valid = true;
    d.p.rx_data_valid = true;
    d.p.rx_start_block = true;
    d.p.rx_sync_header = 0b0011;
    d.step();
    assert!(!d.rules().contains(&RXB));
}

type Tweak = Box<dyn Fn(&mut D)>;

const HDR: &str = "U3-PIPE-13";
const POL: &str = "U3-PIPE-12";

/// Section 8.3.2: every ordered pair of PowerDown values, reached through legal moves only, is flagged exactly when it is not in the legal set.
#[test]
fn every_power_down_pair_is_classified() {
    let legal = [(0, 1), (0, 2), (0, 3), (1, 0), (1, 2), (2, 0), (2, 3), (3, 0), (3, 2)];
    for a in 0..4u8 {
        for b in 0..4u8 {
            if a == b {
                continue;
            }
            let mut d = D::up();
            // P2 -> a through legal moves
            let path: &[u8] = match a {
                0 => &[pd::P0],
                1 => &[pd::P0, pd::P1],
                2 => &[],
                _ => &[pd::P3],
            };
            for &s in path {
                d.m.power_down = s;
                d.step();
                d.status();
            }
            assert!(!d.rules().contains(&MOVE), "path to P{a}");
            d.m.power_down = b;
            d.step();
            assert_eq!(d.rules().contains(&MOVE), !legal.contains(&(a, b)), "P{a} -> P{b}");
        }
    }
}

/// 10 GT/s, P0, transmitting, with a data block sent last.
fn gen2_data() -> D {
    let mut d = D::up();
    d.m.power_down = pd::P0;
    d.step();
    d.status();
    d.m.rate = 1;
    d.step();
    d.status();
    d.m.tx_elec_idle = false;
    d.m.tx_data_valid = true;
    d.m.tx_sync_header = 0b0011;
    d.m.tx_start_block = true;
    d.step();
    d.m.tx_start_block = false;
    d
}

/// An uncorrectable header (two bits away from both) received.
fn bad_header(d: &mut D) {
    d.p.rx_valid = true;
    d.p.rx_start_block = true;
    d.p.rx_data_valid = true;
    d.p.rx_sync_header = 0b0110;
    d.step();
    d.p.rx_valid = false;
    d.p.rx_start_block = false;
}

/// One cycle that is a transmitted TS1 start (control block, data 1Eh) except for what `tweak` spoils, then back to plain data cycles.
fn ts1_cycle(d: &mut D, tweak: &dyn Fn(&mut D)) {
    d.m.tx_start_block = true;
    d.m.tx_sync_header = 0b1100;
    d.m.tx_data = 0x1e;
    tweak(d);
    d.step();
    d.m.tx_start_block = false;
    d.m.tx_sync_header = 0b0011;
    d.m.tx_data = 0;
    d.m.tx_elec_idle = false;
    d.m.tx_detect_rx = false;
    d.m.tx_data_valid = true;
    d.m.power_down = pd::P0;
}

#[test]
fn only_a_complete_transmitted_ts1_start_counts_as_recovery() {
    // each variant defeats one condition of "a TS1 block start was transmitted": none of them may end the 1024-byte wait
    let variants: Vec<(&str, Tweak)> = vec![
        ("TxElecIdle", Box::new(|d: &mut D| d.m.tx_elec_idle = true)),
        ("TxDataValid low", Box::new(|d: &mut D| d.m.tx_data_valid = false)),
        ("no TxStartBlock", Box::new(|d: &mut D| d.m.tx_start_block = false)),
        ("data block header", Box::new(|d: &mut D| d.m.tx_sync_header = 0b0011)),
        ("header 1101", Box::new(|d: &mut D| d.m.tx_sync_header = 0b1101)),
        ("other control byte", Box::new(|d: &mut D| d.m.tx_data = 0x2d)),
    ];
    for (what, tw) in &variants {
        let mut d = gen2_data();
        bad_header(&mut d);
        ts1_cycle(&mut d, tw.as_ref());
        d.run(1100);
        assert!(d.rules().contains(&HDR), "{what}: not a TS1 start, the wait must run out");
    }
    // a TS1 start after a one-bit (corrected) header error is itself a violation: visible at once, so every spoiled variant can be told apart
    let mut all: Vec<(&str, Tweak)> = variants;
    all.push(("TxDetectRx", Box::new(|d: &mut D| d.m.tx_detect_rx = true)));
    all.push(("genuine", Box::new(|_: &mut D| {})));
    for (what, tw) in &all {
        let mut d = gen2_data();
        d.p.rx_valid = true;
        d.p.rx_start_block = true;
        d.p.rx_data_valid = true;
        d.p.rx_sync_header = 0b0111;
        d.step();
        d.p.rx_valid = false;
        d.p.rx_start_block = false;
        ts1_cycle(&mut d, tw.as_ref());
        assert_eq!(d.rules().contains(&HDR), *what == "genuine", "{what}");
    }
    // control: the genuine TS1 start (any control block with data 1Eh) ends the wait
    let mut d = gen2_data();
    bad_header(&mut d);
    ts1_cycle(&mut d, &|_| {});
    d.run(1100);
    assert!(!d.rules().contains(&HDR), "{:?}", d.rules());
}

#[test]
fn block_header_errors_are_not_judged_at_8b10b_or_during_a_rate_change() {
    // Gen 1: a data block start, a bad header, 1100 bytes without TS1: no HeaderError
    let mut d = D::up();
    d.m.power_down = pd::P0;
    d.step();
    d.status();
    d.m.tx_elec_idle = false;
    d.m.tx_start_block = true;
    d.m.tx_sync_header = 0b0011;
    d.step();
    d.m.tx_start_block = false;
    bad_header(&mut d);
    d.run(1100);
    assert!(!d.rules().contains(&HDR), "{:?}", d.rules());
    // 10 GT/s with a rate change open: a header received in the window is not looked at
    let mut d = gen2_data();
    d.m.tx_elec_idle = true;
    d.step();
    d.m.rate = 0;
    d.step();
    d.status();
    d.m.rate = 1;
    d.step();
    bad_header(&mut d);
    d.status();
    d.m.tx_elec_idle = false;
    d.run(1100);
    assert!(!d.rules().contains(&HDR), "{:?}", d.rules());
}

#[test]
fn leaving_p0_after_an_uncorrectable_header_is_flagged_from_64_bytes() {
    for (n, flagged) in [(62u32, false), (63, false), (64, true), (65, true)] {
        let mut d = gen2_data();
        bad_header(&mut d);
        d.run(u64::from(n));
        d.m.tx_elec_idle = true;
        d.m.power_down = pd::P1;
        d.step();
        assert_eq!(d.rules().contains(&HDR), flagged, "left after {n} bytes");
    }
    // a one-bit header error (corrected) is never an error when the link leaves
    let mut d = gen2_data();
    d.p.rx_valid = true;
    d.p.rx_start_block = true;
    d.p.rx_data_valid = true;
    d.p.rx_sync_header = 0b0111;
    d.step();
    d.p.rx_valid = false;
    d.p.rx_start_block = false;
    d.run(200);
    d.m.tx_elec_idle = true;
    d.m.power_down = pd::P1;
    d.step();
    assert!(!d.rules().contains(&HDR));
}

#[test]
fn polarity_is_flagged_once_at_the_65th_inverted_symbol() {
    for (n, flagged) in [(63u32, false), (64, false), (65, true), (66, true)] {
        let mut d = D::up();
        d.p.rx_elec_idle = false;
        d.p.rx_valid = true;
        d.p.rx_inverted = true;
        d.run(u64::from(n));
        assert_eq!(d.rules().contains(&POL), flagged, "{n} inverted symbols");
    }
    let mut d = D::up();
    d.p.rx_elec_idle = false;
    d.p.rx_valid = true;
    d.p.rx_inverted = true;
    d.run(200);
    assert_eq!(d.c.v.iter().filter(|v| v.rule.id() == POL).count(), 1);
}
