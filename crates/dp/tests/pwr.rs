// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The power states and the wake from SLEEP (DP2 5.1.5, 5.2.5, 5.2.5.1.1, 3.6.10): clean sequences, the exact limits of the wake windows and the rule checker's unit behaviour.

mod pwr_neg;

use dp::Rule;
use dp::aux::{Rep, Req};
use dp::lttpr::*;
use dp::pwr::{PwrChk, dprx_code_for_us, dprx_timeout_ms};
use dp::sink::SinkFault;
use pwr_neg::*;
use std::collections::BTreeSet;

fn set(r: &[Rule]) -> BTreeSet<Rule> {
    r.iter().copied().collect()
}

fn wake_w() -> Req {
    Req::native_write(0x600, &[1])
}

/// The DPTX sleeps the DPRX and sends wake writes at the offsets (ps from the first one); the sink never answers.
fn attempts(s: &Sc, offsets: &[u64]) -> BTreeSet<Rule> {
    let mut l = up(s);
    sleep(&mut l, s);
    let t0 = l.now;
    for &o in offsets {
        l.run_to(t0 + o);
        l.aux(&wake_w());
    }
    l.finish();
    l.chk.rules()
}

/// The DPRX reports the request its `need_us` implies but never wakes.
fn never(s: Sc) -> Sc {
    Sc { sink_fault: SinkFault::WakeSlow, need_us: 1_000_000, req_code: Some(dprx_code_for_us(s.need_us)), ..s }
}

#[test]
fn clean_wakes_report_nothing() {
    for s in [
        Sc::default(),
        Sc { sleep: 5, ..Default::default() },
        // a DPRX that needs 15 ms and requests 20 ms, granted
        Sc { need_us: 15_000, read_req: true, grant_dprx: true, tries: 100, ..Default::default() },
        // two LTTPRs with one unit each (20 ms for the chain) and a DPRX with 15 ms, both granted
        Sc { lttprs: 2, lt_units: 1, need_us: 15_000, read_req: true, grant_dprx: true, grant_lt: true, spacing_us: 3300, ..Default::default() },
        // not granted: a DPRX that needs 15 ms wakes within 1 ms nevertheless
        Sc { need_us: 15_000, read_req: true, ..Default::default() },
        Sc { lttprs: 1, sleep: 5, ..Default::default() },
    ] {
        assert_eq!(run(&s), set(&[]));
    }
}

#[test]
fn the_dprx_wake_timeout_table_is_exact() {
    for (code, ms) in [(0u8, 1u64), (1, 20), (2, 40), (3, 60), (4, 80), (5, 100)] {
        assert_eq!(dprx_timeout_ms(code), Some(ms));
    }
    for code in 6..=255u8 {
        assert_eq!(dprx_timeout_ms(code), None);
    }
    for (us, code) in [(0u64, 0u8), (1000, 0), (1001, 1), (20_000, 1), (20_001, 2), (40_000, 2), (40_001, 3), (60_000, 3), (60_001, 4), (80_000, 4), (80_001, 5), (1_000_000, 5)] {
        assert_eq!(dprx_code_for_us(us), code, "{us} us");
    }
}

#[test]
fn the_unextended_window_is_one_millisecond() {
    // an attempt at t0 + 1 ms - 1 ps is early, at t0 + 1 ms it is late: a DPRX has to answer it (DP-W3)
    assert_eq!(attempts(&never(Sc::default()), &[0, MS - 1]), set(&[]));
    assert_eq!(attempts(&never(Sc::default()), &[0, MS]), set(&[Rule::WakeLatency]));
}

#[test]
fn a_granted_extended_timeout_widens_the_window_by_the_requested_time() {
    for (need_us, ms) in [(15_000u64, 20u64), (30_000, 40), (50_000, 60), (70_000, 80), (90_000, 100)] {
        let s = never(Sc { need_us, read_req: true, grant_dprx: true, ..Default::default() });
        assert_eq!(attempts(&s, &[0, ms * MS - 1]), set(&[]), "{ms} ms");
        assert_eq!(attempts(&s, &[0, ms * MS]), set(&[Rule::WakeLatency]), "{ms} ms");
    }
    // the request is not granted: 1 ms, whatever the DPRX asked for
    let s = never(Sc { need_us: 15_000, read_req: true, ..Default::default() });
    assert_eq!(attempts(&s, &[0, MS]), set(&[Rule::WakeLatency]));
}

#[test]
fn the_lttpr_window_is_ten_milliseconds_per_unit_and_adds_to_the_dprx_window() {
    for units in [1u8, 2, 5] {
        let s = never(Sc { lttprs: 1, lt_units: units, read_req: true, grant_lt: true, ..Default::default() });
        let w = MS + u64::from(units) * 10 * MS;
        assert_eq!(attempts(&s, &[0, w - 1]), set(&[]), "{units} units");
        assert_eq!(attempts(&s, &[0, w]), set(&[Rule::WakeLatency]), "{units} units");
    }
    // the cumulative request of two LTTPRs and the DPRX's 20 ms together
    let s = never(Sc { lttprs: 2, lt_units: 1, need_us: 15_000, read_req: true, grant_dprx: true, grant_lt: true, ..Default::default() });
    let w = 20 * MS + 20 * MS;
    assert_eq!(attempts(&s, &[0, w - 1]), set(&[]));
    assert_eq!(attempts(&s, &[0, w]), set(&[Rule::WakeLatency]));
    // the LTTPR grant alone leaves the DPRX at 1 ms
    let s = never(Sc { lttprs: 1, lt_units: 3, read_req: true, grant_lt: true, ..Default::default() });
    assert_eq!(attempts(&s, &[0, 31 * MS - 1]), set(&[]));
}

#[test]
fn an_lttpr_that_is_not_granted_wakes_at_once() {
    // 101b keeps the AUX block powered: the first transaction is answered, in the DPRX and in the LTTPR (window 0)
    let s = Sc { lttprs: 1, sleep: 5, lt_fault: LttprFault::LoseWake, ..Default::default() };
    assert_eq!(attempts(&s, &[0]), set(&[Rule::WakeLatency]));
    let s = Sc { lttprs: 1, sleep: 5, ..Default::default() };
    assert_eq!(attempts(&s, &[0]), set(&[]));
}

#[test]
fn the_wake_retry_may_not_turn_to_another_transaction_inside_the_window() {
    let mut c = PwrChk::new();
    c.reply(&Req::native_write(0x600, &[2]), &Rep::ack(&[]));
    let t0 = 5 * MS;
    c.request(&wake_w(), t0);
    c.request(&Req::native_read(0, 16), t0 + MS - 1);
    c.end();
    assert_eq!(c.viol.iter().map(|v| v.0).collect::<Vec<_>>(), vec![Rule::WakeRetry]);
    let mut c = PwrChk::new();
    c.reply(&Req::native_write(0x600, &[2]), &Rep::ack(&[]));
    c.request(&wake_w(), t0);
    c.request(&Req::native_read(0, 16), t0 + MS);
    c.end();
    // after the window the first wake write is the last one in the window: it was not answered at or after t0 + window, so there is no W3 either (the window ended with it)
    assert_eq!(c.viol.iter().map(|v| v.0).collect::<Vec<_>>(), Vec::<Rule>::new());
}

#[test]
fn the_grant_follows_a_non_zero_request() {
    for (read, ok) in [(None, false), (Some(0u8), false), (Some(1), true), (Some(5), true)] {
        let mut c = PwrChk::new();
        if let Some(v) = read {
            c.reply(&Req::native_read(0x2211, 1), &Rep::ack(&[v]));
        }
        c.request(&Req::native_write(0x119, &[1]), MS);
        assert_eq!(c.viol.is_empty(), ok, "{read:?}");
        // clearing the grant is always fine
        let mut c = PwrChk::new();
        c.request(&Req::native_write(0x119, &[0]), MS);
        assert!(c.viol.is_empty());
    }
    for (read, ok) in [(None, false), (Some(0u8), false), (Some(0x80), false), (Some(1), true), (Some(0x85), true)] {
        let mut c = PwrChk::new();
        c.set_lttprs(1);
        if let Some(v) = read {
            c.reply(&Req::native_read(CAP + 5, 1), &Rep::ack(&[v]));
        }
        c.request(&Req::native_write(CAP + 5, &[0x80]), MS);
        assert_eq!(c.viol.is_empty(), ok, "{read:?}");
    }
}

#[test]
fn only_d0_d3_and_d3_with_aux_are_written_to_set_power_state() {
    for v in 0..=255u8 {
        let mut c = PwrChk::new();
        c.request(&Req::native_write(0x600, &[v]), MS);
        let ok = matches!(v & 7, 1 | 2 | 5) && v & 0x18 == 0;
        assert_eq!(c.viol.is_empty(), ok, "{v:02x}");
        // a write of several bytes that includes 00600h is judged too
        let mut c = PwrChk::new();
        c.request(&Req::native_write(0x5ff, &[0, v]), MS);
        assert_eq!(c.viol.is_empty(), ok, "{v:02x}");
    }
}

#[test]
fn the_cumulative_lttpr_request_is_at_most_five_units_per_repeater() {
    for n in 1..=8usize {
        for extra in [0u8, 1] {
            let mut c = PwrChk::new();
            c.set_lttprs(n);
            let v = 5 * n as u8 + extra;
            c.reply(&Req::native_read(CAP + 5, 1), &Rep::ack(&[v]));
            assert_eq!(c.viol.is_empty(), extra == 0, "{n} repeaters value {v}");
        }
    }
    // the bit 7 (grant) is not part of the request
    let mut c = PwrChk::new();
    c.set_lttprs(1);
    c.reply(&Req::native_read(CAP + 5, 1), &Rep::ack(&[0x85]));
    assert!(c.viol.is_empty());
    // no LTTPR, no request
    let mut c = PwrChk::new();
    c.reply(&Req::native_read(CAP + 5, 1), &Rep::ack(&[1]));
    assert_eq!(c.viol.len(), 1);
}

#[test]
fn the_idle_pattern_after_the_wake_is_tolerated_for_63_symbol_cycles() {
    let mut c = PwrChk::new();
    c.awaiting_train = true;
    for _ in 0..63 {
        c.link_cycle(true, false);
    }
    assert!(c.viol.is_empty());
    c.link_cycle(true, false);
    assert_eq!(c.viol.len(), 1);
    // a training pattern restarts the count, a completed training ends the check
    let mut c = PwrChk::new();
    c.awaiting_train = true;
    for _ in 0..63 {
        c.link_cycle(true, false);
    }
    c.link_cycle(false, false);
    for _ in 0..63 {
        c.link_cycle(true, false);
    }
    assert!(c.viol.is_empty());
    c.link_cycle(true, true);
    assert!(!c.awaiting_train);
    c.link_cycle(true, false);
    assert!(c.viol.is_empty());
}

#[test]
fn the_sink_wakes_in_the_time_it_needs_and_never_later_than_a_millisecond_unextended() {
    use dp::sink::{Sink, SinkCfg};
    let mut s = Sink::new(SinkCfg::default());
    s.wake_need_ps = 900 * US;
    s.init_caps();
    assert_eq!(s.reg(0x2211), 0);
    s.now = MS;
    assert!(s.aux(&Req::native_write(0x600, &[2]), false).is_some());
    s.now = 2 * MS;
    assert!(s.aux(&wake_w(), false).is_none());
    s.now = 2 * MS + 899 * US;
    assert!(s.aux(&wake_w(), false).is_none());
    s.now = 2 * MS + 900 * US;
    assert!(s.aux(&wake_w(), false).is_some());
    assert_eq!(s.wakes, 1);
    // a slow DPRX is still awake after 1 ms unless granted
    let mut s = Sink::new(SinkCfg::default());
    s.wake_need_ps = 15 * MS;
    s.init_caps();
    assert_eq!(s.reg(0x2211), 1);
    s.now = MS;
    s.aux(&Req::native_write(0x600, &[2]), false);
    s.now = 2 * MS;
    assert!(s.aux(&wake_w(), false).is_none());
    s.now = 3 * MS - 1;
    assert!(s.aux(&wake_w(), false).is_none());
    s.now = 3 * MS;
    assert!(s.aux(&wake_w(), false).is_some());
    let mut s = Sink::new(SinkCfg::default());
    s.wake_need_ps = 15 * MS;
    s.init_caps();
    s.now = MS;
    s.aux(&Req::native_write(0x119, &[1]), false);
    s.aux(&Req::native_write(0x600, &[2]), false);
    s.now = 2 * MS;
    assert!(s.aux(&wake_w(), false).is_none());
    s.now = 17 * MS - 1;
    assert!(s.aux(&wake_w(), false).is_none());
    s.now = 17 * MS;
    assert!(s.aux(&wake_w(), false).is_some());
}
