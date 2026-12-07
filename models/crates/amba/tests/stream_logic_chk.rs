// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Directed tests of the AXI4-Stream monitor (`amba::stream::StreamChecker`): the reset handling, the handshake statistics, the numbering of reports
//! and the state it keeps between samples. Oracle: IHI0051 (S) as cited in the monitor's rule table.

use amba::stream::*;

const X: XStream = XStream { tvalid: false, tready: false, ctl: false, data: false };

fn tx(valid: bool, last: bool, id: u32) -> StreamTx {
    StreamTx { tvalid: valid, beat: Beat { data: vec![0; 4], strb: 0xf, keep: 0xf, last, id, ..Default::default() }, twakeup: false }
}

fn smp(c: &mut StreamChecker, t: &StreamTx, ready: bool) {
    c.sample(true, t, ready, &X);
}

fn rst(c: &mut StreamChecker, n: usize) {
    for _ in 0..n {
        c.sample(false, &tx(false, false, 0), false, &X);
    }
}

fn count(c: &StreamChecker, r: StreamRule) -> usize {
    c.violations.iter().filter(|v| v.rule == r).count()
}

fn names(c: &StreamChecker) -> Vec<String> {
    c.violations.iter().map(|v| v.to_string()).collect()
}

fn cont() -> StreamCfg {
    let mut k = StreamCfg::new(4);
    k.has_strb = false;
    k.continuous = true;
    k
}

#[test]
fn a_fresh_monitor_has_no_reset_behind_it_and_numbers_reports_from_one() {
    let mut c = StreamChecker::new(StreamCfg::new(4));
    smp(&mut c, &tx(true, true, 0), true);
    assert!(c.violations.is_empty(), "{:?}", names(&c));
    let mut c = StreamChecker::new(StreamCfg::new(4));
    c.sample(true, &tx(false, false, 0), false, &XStream { tvalid: true, ..X });
    smp(&mut c, &tx(false, false, 0), false);
    c.sample(true, &tx(false, false, 0), false, &XStream { tvalid: true, ..X });
    assert_eq!(c.violations.iter().map(|v| v.cycle).collect::<Vec<_>>(), vec![1, 3]);
    // the first reset sample is cycle 1 as well
    let mut c = StreamChecker::new(StreamCfg::new(4));
    c.sample(false, &tx(true, false, 0), false, &X);
    assert_eq!(c.violations.iter().map(|v| v.cycle).collect::<Vec<_>>(), vec![1]);
}

#[test]
fn reset_arms_the_first_edge_check_and_forgets_the_previous_sample_and_the_open_packet() {
    // TVALID at the first edge after a reset; and again after a second reset
    for periods in [1usize, 2] {
        let mut c = StreamChecker::new(StreamCfg::new(4));
        for _ in 0..periods {
            rst(&mut c, 2);
            smp(&mut c, &tx(false, false, 0), true);
        }
        rst(&mut c, 2);
        smp(&mut c, &tx(true, true, 0), true);
        assert_eq!(count(&c, StreamRule::TvalidAfterResetEdge), 1, "after {} earlier reset period(s): {:?}", periods, names(&c));
    }
    // a TVALID that was waiting before the reset is not "dropped" by the idle cycle after it
    let mut c = StreamChecker::new(StreamCfg::new(4));
    rst(&mut c, 2);
    smp(&mut c, &tx(false, false, 0), true);
    smp(&mut c, &tx(true, false, 1), false);
    rst(&mut c, 2);
    smp(&mut c, &tx(false, false, 0), true);
    assert_eq!(count(&c, StreamRule::TvalidDrop), 0, "{:?}", names(&c));
    // a packet open at the reset: the next packet may be of another stream
    let mut c = StreamChecker::new(cont());
    rst(&mut c, 2);
    smp(&mut c, &tx(false, false, 0), true);
    smp(&mut c, &tx(true, false, 1), true);
    rst(&mut c, 2);
    smp(&mut c, &tx(false, false, 0), true);
    smp(&mut c, &tx(true, true, 2), true);
    assert_eq!(count(&c, StreamRule::ContinuousInterleave), 0, "{:?}", names(&c));
    // without the reset the interleave is reported (control)
    let mut c = StreamChecker::new(cont());
    rst(&mut c, 2);
    smp(&mut c, &tx(false, false, 0), true);
    smp(&mut c, &tx(true, false, 1), true);
    smp(&mut c, &tx(true, true, 2), true);
    assert_eq!(count(&c, StreamRule::ContinuousInterleave), 1);
}

#[test]
fn handshake_statistics_are_exact() {
    let mut c = StreamChecker::new(StreamCfg::new(4));
    rst(&mut c, 2);
    smp(&mut c, &tx(false, false, 0), true);
    let s0 = c.stats.clone();
    assert_eq!((s0.transfers, s0.packets, s0.stalls, s0.ready_idle, s0.idle), (0, 0, 0, 1, 1));
    // VALID and READY: a transfer; the last one of a packet counts a packet
    smp(&mut c, &tx(true, false, 1), true);
    smp(&mut c, &tx(true, true, 1), true);
    smp(&mut c, &tx(true, false, 2), false);
    smp(&mut c, &tx(true, false, 2), false);
    smp(&mut c, &tx(true, false, 2), true);
    smp(&mut c, &tx(false, false, 0), true);
    smp(&mut c, &tx(false, false, 0), false);
    smp(&mut c, &tx(false, true, 0), false);
    let s = &c.stats;
    assert_eq!((s.transfers, s.packets, s.stalls, s.ready_idle, s.idle), (3, 1, 2, 2, 4));
    // a beat that waits is not a transfer yet and does not become the last handshake
    let mut c = StreamChecker::new(cont());
    rst(&mut c, 2);
    smp(&mut c, &tx(false, false, 0), true);
    smp(&mut c, &tx(true, false, 1), true);
    smp(&mut c, &tx(true, false, 2), false);
    smp(&mut c, &tx(true, false, 1), true);
    assert_eq!(count(&c, StreamRule::ContinuousInterleave), 0, "the waiting beat of stream 2 was not a handshake: {:?}", names(&c));
    // READY without VALID is not a handshake either
    let mut c = StreamChecker::new(cont());
    rst(&mut c, 2);
    smp(&mut c, &tx(false, false, 0), true);
    smp(&mut c, &tx(true, true, 1), true);
    smp(&mut c, &tx(false, false, 9), true);
    smp(&mut c, &tx(true, false, 1), true);
    smp(&mut c, &tx(true, true, 1), true);
    assert_eq!(c.stats.transfers, 3);
    assert_eq!(count(&c, StreamRule::ContinuousInterleave), 0, "{:?}", names(&c));
}
