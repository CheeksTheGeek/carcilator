// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Boundaries of the limits and branches the ECN rules introduce (found by the mutation run of the new rules, docs/ref/usb3/mutation-report.md): every limit is pinned at its own
//! place, the first stimulus the rule flags moves by one when the limit it pins moves by one, and every operand of a condition has a stimulus that only it decides.

mod common;
mod gen2neg;

use common::W;
use gen2neg::{tsx_stream, W2};
use usb3::hdr::*;
use usb3::rev::Rev;
use usb3::Rule;

fn t7(n_ts2_after: u32) -> bool {
    let mut w = W2::with_rev(Rev::LATEST);
    w.tx[0].odd_dc = true;
    tsx_stream(&mut w, 60, Some(n_ts2_after));
    w.end().contains(&Rule::TsxIgnore.id())
}

/// U3-T7: the first partner TS1 count (TS2 only after that many) that is flagged: the allowance is 8 + 16 TS1.
#[test]
fn t7_first_flagged_ts2_delay() {
    let first = (1..60).find(|&k| t7(k)).expect("some delay is flagged");
    eprintln!("t7 first flagged delay: {first}");
    assert_eq!(first, T7_FIRST);
    assert!(!t7(first - 1) && t7(first));
}

const T7_FIRST: u32 = 24;

/// U3-T7 counts the TS1 of a port only while the other port itself sends TS1: odd TS1 towards a port that sends none are not counted.
#[test]
fn t7_counts_only_while_the_partner_sends_ts1() {
    let mut w = W2::with_rev(Rev::LATEST);
    w.tx[0].odd_dc = true;
    w.tx[0].sync();
    for i in 0..60 {
        if i % 16 == 15 {
            w.tx[0].sync();
        }
        w.tx[0].ts(false, 0);
    }
    w.flush();
    assert!(!w.end().contains(&Rule::TsxIgnore.id()));
}

/// U3-G9 at R1.0: the missing SKP ordered set is found at the 129th TSEQ ordered set, not the 128th.
#[test]
fn g9_r1_0_first_missing_skp_is_at_the_129th_tseq() {
    let run = |n: u32| {
        let mut w = W2::with_rev(Rev::BASE);
        w.tx[0].sync();
        for _ in 0..n {
            w.tx[0].tseq();
        }
        w.flush();
        w.c.v.iter().filter(|x| x.rule == Rule::SkpRxEq).count()
    };
    assert_eq!([run(127), run(128), run(129), run(130)], [0, 0, 1, 1]);
}

// ---- the FWStatus control transfers (U3-X11): a control read the way cfg_read of negatives.rs does it, with any SETUP packet ----

fn dph1(ep: u8, seq: u8, len: u16) -> Dph {
    Dph { addr: 1, ep, seq, len, ..Default::default() }
}

fn ctl_read(w: &mut W, setup: [u8; 8], data: &[u8]) {
    let s = w.dp(0, Dph { setup: true, ..dph1(0, 0, 8) }, &setup);
    w.ack(0, s);
    let s = w.hp(1, Pkt::Tp(Tp { sub: SUB_ACK, addr: 1, ep: 0, seq: 1, ..Default::default() }));
    w.ack(1, s);
    let s = w.hp(0, Pkt::Tp(Tp { sub: SUB_ACK, addr: 1, ep: 0, seq: 0, nump: 1, ..Default::default() }));
    w.ack(0, s);
    let s = w.dp(1, dph1(0, 0, data.len() as u16), data);
    w.ack(1, s);
    let s = w.hp(0, Pkt::Tp(Tp { sub: SUB_ACK, addr: 1, ep: 0, seq: 1, ..Default::default() }));
    w.ack(0, s);
    let s = w.hp(0, Pkt::Tp(Tp { sub: SUB_STATUS, addr: 1, ep: 0, ..Default::default() }));
    w.ack(0, s);
    let s = w.hp(1, Pkt::Tp(Tp { sub: SUB_ACK, addr: 1, ep: 0, ..Default::default() }));
    w.ack(1, s);
    w.flush();
}

fn fw_hits(setup: [u8; 8], data: &[u8], rev: Rev) -> usize {
    let mut w = W::with_rev(rev);
    w.to_u0();
    ctl_read(&mut w, setup, data);
    w.c.finish(w.t + 1);
    w.c.v.iter().filter(|x| x.rule == Rule::FwStatus).count()
}

fn bos(cap: &[u8]) -> Vec<u8> {
    let total = 5 + cap.len();
    let mut v = vec![5, 0x0f, total as u8, 0, 1];
    v.extend_from_slice(cap);
    v
}

fn get_bos(len: u16) -> [u8; 8] {
    [0x80, 6, 0, 0x0f, 0, 0, len as u8, (len >> 8) as u8]
}

#[test]
fn the_fwstatus_capability_is_checked_field_by_field() {
    let good = [8u8, 0x10, 0x11, 1, 3, 0, 0, 0];
    let d = bos(&good);
    assert_eq!(fw_hits(get_bos(d.len() as u16), &d, Rev::LATEST), 0);
    // bcdDescriptorVersion, the reserved bits of bmAttributes (byte 1 .. 3 and the upper six bits of byte 0), the length: each alone
    for (name, cap) in [
        ("bcd 2", vec![8u8, 0x10, 0x11, 2, 3, 0, 0, 0]),
        ("bmAttributes bit 2", vec![8, 0x10, 0x11, 1, 7, 0, 0, 0]),
        ("bmAttributes bit 7", vec![8, 0x10, 0x11, 1, 0x83, 0, 0, 0]),
        ("bmAttributes byte 1", vec![8, 0x10, 0x11, 1, 3, 1, 0, 0]),
        ("bmAttributes byte 2", vec![8, 0x10, 0x11, 1, 3, 0, 1, 0]),
        ("bmAttributes byte 3", vec![8, 0x10, 0x11, 1, 3, 0, 0, 1]),
        ("bLength 9", vec![9, 0x10, 0x11, 1, 3, 0, 0, 0, 0]),
    ] {
        let d = bos(&cap);
        assert_eq!(fw_hits(get_bos(d.len() as u16), &d, Rev::LATEST), 1, "{name}");
    }
    // a capability that is not the FWStatus one is not judged as it: the SuperSpeed USB capability (type 03h, 10 bytes), a descriptor of another type with 11h at offset 2
    let ss = [10u8, 0x10, 0x03, 0, 0, 0, 0, 0, 0, 0];
    let d = bos(&ss);
    assert_eq!(fw_hits(get_bos(d.len() as u16), &d, Rev::LATEST), 0);
    let other = [8u8, 0x24, 0x11, 9, 9, 9, 9, 9];
    let d = bos(&other);
    assert_eq!(fw_hits(get_bos(d.len() as u16), &d, Rev::LATEST), 0);
    // at R1.0 the capability is reserved and wrong whatever its fields
    let d = bos(&good);
    assert_eq!(fw_hits(get_bos(d.len() as u16), &d, Rev::BASE), 1);
}

#[test]
fn a_device_that_answers_a_request_that_is_not_well_formed_is_flagged() {
    // GET_FW_STATUS with wValue 2 (reserved), wIndex 1, wLength 2 answered with data, not STALL
    for (name, setup, data) in [
        ("wValue 2", [0x80u8, 0x1a, 2, 0, 0, 0, 1, 0], vec![1u8]),
        ("wIndex 1", [0x80, 0x1a, 0, 0, 1, 0, 1, 0], vec![1]),
        ("wLength 2 for the state", [0x80, 0x1a, 0, 0, 0, 0, 2, 0], vec![1, 0]),
        ("wLength 31 for the hash", [0x80, 0x1a, 1, 0, 0, 0, 31, 0], vec![0; 31]),
    ] {
        assert_eq!(fw_hits(setup, &data, Rev::LATEST), 1, "{name}");
    }
    // well formed: the state in one byte, the hash in 32; a state of 02H and an answer of the wrong length
    assert_eq!(fw_hits([0x80, 0x1a, 0, 0, 0, 0, 1, 0], &[1], Rev::LATEST), 0);
    assert_eq!(fw_hits([0x80, 0x1a, 1, 0, 0, 0, 32, 0], &[7; 32], Rev::LATEST), 0);
    assert_eq!(fw_hits([0x80, 0x1a, 0, 0, 0, 0, 1, 0], &[2], Rev::LATEST), 1);
    assert_eq!(fw_hits([0x80, 0x1a, 1, 0, 0, 0, 32, 0], &[7; 31], Rev::LATEST), 1);
}

// ---- U3-C7: a group of SKP ordered sets is at most four times the multiple (the transmitter buffers up to four, 6.4.3) ----

/// A Gen 1x2 run whose ports schedule a SKP ordered set every `interval` symbols (a shorter interval gives larger groups after a long packet): is U3-C7 reported?
fn c7_groups(interval: u32, sender_retimers: u8, checker_retimers: u8) -> bool {
    let t = usb3::mac::Timing { x2: true, rxdetect_quiet: 50, tseq_sets: 40, skp_interval: interval, retimers: sender_retimers, ..usb3::mac::Timing::default() };
    let mut b = usb3::bench::Bench::new(t.clone(), t);
    b.host.enumerate_and_loopback(&[1, 1024, 3000, 0], 5, 7);
    assert!(b.run_to_done(8_000_000), "host program did not finish at interval {interval}");
    let mut c = usb3::checker::Checker::new(usb3::checker::CheckCfg { tseq_sets: 40, retimers: [checker_retimers; 2], ..usb3::checker::CheckCfg::gen1x2() });
    c.feed_taps(&b.down, &b.up, b.t);
    c.v.iter().any(|x| x.rule == Rule::SkpCountX2)
}

#[test]
fn c7_group_size_limit_is_four_times_the_multiple() {
    // no re-timers: groups of up to four SKP ordered sets are right, five are not; the first interval (largest, scanning down) that makes a group of five
    for i in [354u32, 250, 160, 140] {
        assert!(!c7_groups(i, 0, 0), "interval {i}");
    }
    let first = (100u32..=140).rev().find(|&i| c7_groups(i, 0, 0));
    eprintln!("c7 first flagged interval: {first:?}");
    assert_eq!(first, Some(C7_FIRST_INTERVAL));
    // with one re-timer the multiple is two: sender and checker agree
    assert!(!c7_groups(354, 1, 1));
}

const C7_FIRST_INTERVAL: u32 = 131;

// ---- U3-P16: tDisabledCount and the 1 us the port has to leave eSS.Disabled ----

#[test]
fn ess_count_and_exit_table_boundaries() {
    use usb3::ess::{exits, Disabled, Ev, Exit, Kind};
    // a peripheral's bus reset exit needs tDisabledCount below 3
    for (c, ok) in [(0u8, true), (2, true), (3, false), (4, false)] {
        assert_eq!(exits(Kind::PeriphUfp, Rev::LATEST, Ev::Usb2BusReset, c), ok, "count {c}");
    }
    // the count of an entry: peripherals count entries (and saturate), other ports have none
    assert_eq!(Disabled::enter(Kind::PeriphUfp, Rev::LATEST, 0).count, 1);
    assert_eq!(Disabled::enter(Kind::PeriphUfp, Rev::LATEST, 1).count, 2);
    assert_eq!(Disabled::enter(Kind::PeriphUfp, Rev::LATEST, 255).count, 255);
    assert_eq!(Disabled::enter(Kind::HubUfp, Rev::LATEST, 5).count, 0);
    assert_eq!(Disabled::enter(Kind::Dfp, Rev::LATEST, 5).count, 0);
    // eSS.Disabled.Error from the third entry on, for a peripheral only
    assert!(!Disabled::enter(Kind::PeriphUfp, Rev::LATEST, 1).error());
    assert!(Disabled::enter(Kind::PeriphUfp, Rev::LATEST, 2).error());
    assert!(Disabled::enter(Kind::PeriphUfp, Rev::LATEST, 3).error());
    assert!(!Disabled { kind: Kind::HubUfp, rev: Rev::LATEST, count: 9 }.error());
    // in the Error state nothing takes the port out; a bus reset takes it out below
    let mut d = Disabled { kind: Kind::PeriphUfp, rev: Rev::LATEST, count: 3 };
    assert_eq!((d.event(Ev::Usb2BusReset), d.event(Ev::VbusValid), d.event(Ev::Directed)), (Exit::Stay, Exit::Stay, Exit::Stay));
    let mut d = Disabled { kind: Kind::PeriphUfp, rev: Rev::LATEST, count: 2 };
    assert_eq!(d.event(Ev::Usb2BusReset), Exit::RxDetect);
    // invalid VBUS and a successful configuration reset the count
    for ev in [Ev::VbusInvalid, Ev::ConfigDone] {
        let mut d = Disabled { kind: Kind::PeriphUfp, rev: Rev::LATEST, count: 3 };
        assert_eq!(d.event(ev), Exit::Stay);
        assert_eq!(d.count, 0, "{ev:?}");
        assert_eq!(d.event(Ev::Usb2BusReset), Exit::RxDetect);
    }
}

#[test]
fn the_ess_checker_counts_entries_and_holds_the_one_microsecond() {
    use usb3::ess::{EssChecker, Ev, Kind, EXIT_PS};
    // the one microsecond: on the instant right, 1 ps later wrong (a late Rx.Detect; a port still in eSS.Disabled at advance)
    for (dt, bad) in [(EXIT_PS, false), (EXIT_PS + 1, true)] {
        let mut c = EssChecker::new(Kind::HubUfp, Rev::LATEST);
        c.enter(0);
        c.ev(100, Ev::Directed);
        c.rx_detect(100 + dt);
        assert_eq!(!c.v.is_empty(), bad, "rx_detect {dt}");
        let mut c = EssChecker::new(Kind::HubUfp, Rev::LATEST);
        c.enter(0);
        c.ev(100, Ev::Directed);
        c.advance(100 + dt);
        assert_eq!(!c.v.is_empty(), bad, "advance {dt}");
    }
    // the messages carry the time in ns
    let mut c = EssChecker::new(Kind::HubUfp, Rev::LATEST);
    c.enter(0);
    c.ev(0, Ev::Directed);
    c.rx_detect(3_000_000);
    assert!(c.v[0].msg.contains("3000 ns"), "{}", c.v[0].msg);
    let mut c = EssChecker::new(Kind::HubUfp, Rev::LATEST);
    c.enter(0);
    c.ev(0, Ev::Directed);
    c.advance(4_000_000);
    assert!(c.v[0].msg.contains("4000 ns"), "{}", c.v[0].msg);
    // tDisabledCount of the checker: the first and second entry accept a bus reset, the third is eSS.Disabled.Error; invalid VBUS / a configuration start over
    let leave = |c: &mut EssChecker, t: u64, ev: Ev| {
        c.enter(t);
        c.ev(t + 1, ev);
        c.rx_detect(t + 2);
    };
    let mut c = EssChecker::new(Kind::PeriphUfp, Rev::LATEST);
    leave(&mut c, 0, Ev::Usb2BusReset);
    leave(&mut c, 10, Ev::Usb2BusReset);
    assert!(c.v.is_empty(), "two entries");
    leave(&mut c, 20, Ev::Usb2BusReset);
    assert_eq!(c.v.len(), 1, "the third entry is the Error state: a bus reset does not take it out");
    for reset in [Ev::VbusInvalid, Ev::ConfigDone] {
        let mut c = EssChecker::new(Kind::PeriphUfp, Rev::LATEST);
        leave(&mut c, 0, Ev::Usb2BusReset);
        leave(&mut c, 10, Ev::Usb2BusReset);
        c.ev(15, reset);
        leave(&mut c, 20, Ev::Usb2BusReset);
        assert!(c.v.is_empty(), "{reset:?} resets the count");
    }
}

#[test]
fn the_ess_constants_and_checker_resets_are_pinned() {
    use usb3::ess::{EssChecker, Ev, Kind, EXIT_PS};
    assert_eq!(EXIT_PS, 1_000_000, "the 1 us of rule U3-P16 (defined here)");
    // after a reset of tDisabledCount two entries are accepted, the third is the Error state
    let leave = |c: &mut EssChecker, t: u64| {
        c.enter(t);
        c.ev(t + 1, Ev::Usb2BusReset);
        c.rx_detect(t + 2);
    };
    let mut c = EssChecker::new(Kind::PeriphUfp, Rev::LATEST);
    leave(&mut c, 0);
    c.ev(5, Ev::VbusInvalid);
    leave(&mut c, 10);
    leave(&mut c, 20);
    assert!(c.v.is_empty(), "two entries after the reset");
    leave(&mut c, 30);
    assert_eq!(c.v.len(), 1, "the third");
}

// ---- U3-R1: the re-timer's SCD2 window and the 1 us of slack ----

#[test]
fn the_retimer_scd2_window_and_slack_are_pinned() {
    use usb3::retimer::{RetimerChecker, SpeedDetect, SLACK_PS, T_SCD_LFPS_PS};
    assert_eq!((SLACK_PS, T_SCD_LFPS_PS), (1_000_000, 60_000_000), "tPollingSCDLFPSTimeout 60 us, the 1 us of slack (defined here)");
    let us = |n: u64| n * 1_000_000;
    // the SCD2 handshake disables the timer of its port only when it is seen between the start of the timer and its expiry (both ends included)
    let log = |scd2: u64| SpeedDetect { hs: [Some(us(10)), Some(us(30))], scd2: [Some(scd2), None], bursts: [Some(us(1)); 2] };
    for (s, disabled) in [(us(10) - 1, false), (us(10), true), (us(40), true), (us(70), true), (us(70) + 1, false)] {
        // port 0's timer runs us(10) .. us(70); port 1's expires at us(90): the exit is due at us(70) with port 0's timer, at us(90) without it
        let due = log(s).due(Rev::LATEST);
        assert_eq!(due, Some(if disabled { us(90) } else { us(70) }), "SCD2 at {s} ps");
    }
    // the timer of one port alone: an SCD2 handshake of the other port does not disable it
    let l = SpeedDetect { hs: [Some(us(10)), Some(us(30))], scd2: [None, Some(us(40))], bursts: [Some(us(1)); 2] };
    assert_eq!(l.due(Rev::LATEST), Some(us(70)));
    // the observation: on the due instant and within the slack right, one ps outside wrong, with the time in the message
    let l = SpeedDetect { hs: [Some(0), Some(0)], scd2: [None; 2], bursts: [Some(0); 2] };
    let due = l.due(Rev::LATEST).unwrap();
    let hits = |rx: Option<u64>, end: u64| {
        let mut c = RetimerChecker::new(Rev::LATEST);
        c.observe(&l, rx, end);
        c.v.iter().map(|x| x.msg.clone()).collect::<Vec<_>>()
    };
    assert!(hits(Some(due - SLACK_PS), due).is_empty());
    assert!(hits(Some(due + SLACK_PS), due).is_empty());
    assert!(hits(None, due + SLACK_PS).is_empty());
    let early = hits(Some(due - SLACK_PS - 1), due);
    assert_eq!(early.len(), 1);
    assert!(early[0].starts_with("Polling.RxEQ 1000 ns before"), "{early:?}");
    assert!(early[0].ends_with("holds (60000 ns)"), "{early:?}");
    let late = hits(Some(due + SLACK_PS + 1), due);
    assert_eq!(late.len(), 1);
    assert!(late[0].contains("1000 ns after"), "{late:?}");
    let never = hits(None, due + SLACK_PS + 1);
    assert_eq!(never.len(), 1);
    assert!(never[0].contains("1000 ns after"), "{never:?}");
    // the times in the messages, in ns
    assert!(hits(Some(due - 3 * SLACK_PS), due)[0].contains("3000 ns before"));
    assert!(hits(Some(due + 3 * SLACK_PS), due)[0].contains("3000 ns after"));
    assert!(hits(None, due + 4 * SLACK_PS)[0].contains("4000 ns after"));
}
