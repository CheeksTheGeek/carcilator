// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! eUSB2 native HS packets as waveforms: a negative per rule (`HswRule` is matched exhaustively), ps-exact limits of the analog ping and the SE0
//! drive, the decoder against encoded packets of every kind, the bench against the Rust twin and its defects.

use std::collections::HashMap;
use usb::Ps;
use usb::bench::{Args, TickBench, make, run_twin, twin};
use usb::eusb2::Sym;
use usb::eusb2_hsw::*;
use usb::eusb2_hsw_bench::HSW_TICK_PS;
use usb::pkt::{Packet, Pid};

fn ids(c: &HswChecker) -> Vec<&'static str> {
    let mut v: Vec<&'static str> = c.violations().iter().map(|x| x.rule.id()).chain(c.eusb().violations().iter().map(|x| x.rule.id())).collect();
    v.sort_unstable();
    v.dedup();
    v
}

fn fmt(c: &HswChecker) -> String {
    c.violations().iter().map(|v| v.to_string()).chain(c.eusb().violations().iter().map(|v| v.to_string())).collect::<Vec<_>>().join("; ")
}

/// The pin events of `syms` from `t0` (every UI at its exact ps), then the eSE0 drive of `se0` UI, then idle; returns the events and the time
/// the last symbol ends.
fn wave(t0: Ps, syms: &[Sym], se0: u64) -> (Vec<HsEv>, Ps) {
    let mut ev = Vec::new();
    for (i, s) in syms.iter().enumerate() {
        let lvl = if *s == Sym::J { HsLvl::J } else { HsLvl::K };
        ev.push(HsEv::Pin { t: t0 + ui(i as u64), lvl });
    }
    let end = t0 + ui(syms.len() as u64);
    if se0 > 0 {
        ev.push(HsEv::Pin { t: end, lvl: HsLvl::Se0Drv });
        ev.push(HsEv::Pin { t: end + ui(se0), lvl: HsLvl::Idle });
    } else {
        ev.push(HsEv::Pin { t: end, lvl: HsLvl::Idle });
    }
    (ev, end)
}

fn sof_bytes(n: u16) -> Vec<u8> {
    Packet::Sof { frame: n }.to_bytes()
}

/// A host micro-SOF (SYNC `sync`, EOP `eop`) and then `after`: (start offset from the end of the EOP, width in ps, the K of the ping, or None).
fn sof_run(sync: usize, eop: usize, ping: Option<(Ps, Ps)>, device: bool, declare: bool, next_packet: bool) -> HswChecker {
    let mut c = HswChecker::new();
    let t0 = 1_000_000;
    c.ev(&HsEv::Device { t: 0, present: device });
    c.ev(&HsEv::Tx { t: t0, host: true });
    let (ev, end) = wave(t0, &encode(&sof_bytes(7), sync, eop), 2);
    for e in &ev {
        c.ev(e);
    }
    let mut after = end;
    if let Some((off, w)) = ping {
        c.ev(&HsEv::Pin { t: end + off, lvl: HsLvl::K });
        c.ev(&HsEv::Pin { t: end + off + w, lvl: HsLvl::Idle });
        after = end + off + w;
    }
    if declare {
        c.ev(&HsEv::Declared { t: after + 100_000 });
    }
    if next_packet {
        c.ev(&HsEv::Tx { t: after + 200_000, host: true });
    }
    c.finish(after + 400_000);
    c
}

fn scenario(rule: HswRule) -> (HswChecker, HswChecker) {
    use HswRule::*;
    let ping = |off: Ps| Some((off, ui(8)));
    match rule {
        SyncPattern => (sof_run(32, 8, ping(30_000), true, false, false), sof_run(24, 8, ping(30_000), true, false, false)),
        PacketWire => (sof_run(32, 8, ping(30_000), true, false, false), sof_run(32, 7, ping(30_000), true, false, false)),
        AnalogPing => (sof_run(32, 8, ping(25_000), true, false, false), sof_run(32, 8, ping(24_999), true, false, false)),
        AnalogPingPresent => (sof_run(32, 8, ping(30_000), true, false, false), sof_run(32, 8, None, true, false, false)),
        HsDisconnectDeclare => (sof_run(32, 8, None, false, true, true), sof_run(32, 8, None, false, false, true)),
    }
}

#[test]
fn every_rule_has_a_clean_twin_and_a_negative() {
    for r in HswRule::ALL.iter().copied() {
        let (clean, bad) = scenario(r);
        assert!(ids(&clean).is_empty(), "{}: clean twin: {}", r.id(), fmt(&clean));
        assert!(ids(&bad).contains(&r.id()), "{}: defective twin raised {:?}: {}", r.id(), ids(&bad), fmt(&bad));
    }
}

#[test]
fn the_defective_twin_raises_only_its_rule() {
    for r in HswRule::ALL.iter().copied() {
        let (_, bad) = scenario(r);
        assert_eq!(ids(&bad), vec![r.id()], "{}: {}", r.id(), fmt(&bad));
    }
}

#[test]
fn the_analog_ping_window_is_exact_to_the_ps() {
    let run = |off: Ps, w: Ps| sof_run(32, 8, Some((off, w)), true, false, false);
    // TTURNAROUND 12 - 24 HS UI: 25 000 - 50 000 ps
    assert!(ids(&run(25_000, ui(8))).is_empty());
    assert_eq!(ids(&run(24_999, ui(8))), vec!["EUSB-47"]);
    assert!(ids(&run(50_000, ui(8))).is_empty());
    assert_eq!(ids(&run(50_001, ui(8))), vec!["EUSB-47"]);
    // TANALOGPING 8 UI (16 666.67 ps) within the 500 ppm data rate tolerance
    assert!(ids(&run(30_000, 16_667)).is_empty());
    assert!(ids(&run(30_000, 16_666)).is_empty());
    assert!(ids(&run(30_000, 16_659)).is_empty());
    assert!(ids(&run(30_000, 16_675)).is_empty());
    assert_eq!(ids(&run(30_000, 16_658)), vec!["EUSB-46"]);
    assert_eq!(ids(&run(30_000, 16_676)), vec!["EUSB-46"]);
    assert_eq!(ids(&run(30_000, ui(7))), vec!["EUSB-47"]);
    assert_eq!(ids(&run(30_000, ui(9))), vec!["EUSB-47"]);
}

#[test]
fn the_se0_drive_after_a_packet_is_judged_by_eusb_13() {
    let run = |se0: u64| {
        let mut c = HswChecker::new();
        c.ev(&HsEv::Tx { t: 0, host: true });
        let (ev, end) = wave(0, &encode(&sof_bytes(7), 32, 8), se0);
        for e in &ev {
            c.ev(e);
        }
        c.ev(&HsEv::Pin { t: end + 30_000, lvl: HsLvl::K });
        c.ev(&HsEv::Pin { t: end + 30_000 + ui(8), lvl: HsLvl::Idle });
        c.finish(end + 200_000);
        c
    };
    assert!(ids(&run(1)).is_empty(), "{}", fmt(&run(1)));
    assert!(ids(&run(4)).is_empty());
    assert_eq!(ids(&run(5)), vec!["EUSB-13"]);
}

#[test]
fn every_packet_kind_round_trips_through_the_wire() {
    let pkts = [
        Packet::Sof { frame: 0x7FF },
        Packet::token(Pid::Out, 0x7F, 0xF),
        Packet::token(Pid::In, 1, 0),
        Packet::token(Pid::Setup, 0, 0),
        Packet::Handshake(Pid::Ack),
        Packet::Handshake(Pid::Nak),
        Packet::data(Pid::Data0, &[]),
        Packet::data(Pid::Data1, &[0xFF; 10]),
        Packet::data(Pid::Data0, &(0..64u8).collect::<Vec<_>>()),
        Packet::data(Pid::Data1, &[0x00, 0xFF, 0x7E, 0x7F, 0x80]),
    ];
    for p in pkts {
        let mut c = HswChecker::new();
        c.ev(&HsEv::Tx { t: 0, host: false });
        let (ev, _) = wave(0, &encode(&p.to_bytes(), 32, 8), 2);
        for e in &ev {
            c.ev(e);
        }
        c.finish(1_000_000);
        assert!(ids(&c).is_empty(), "{p:?}: {}", fmt(&c));
        assert_eq!(c.parsed, vec![p.clone()], "{p:?}");
    }
}

/// A burst of raw symbols from t = 0 (no stuffing, no EOP of its own), eSE0 drive after it.
fn raw(syms: &[Sym]) -> HswChecker {
    let mut c = HswChecker::new();
    c.ev(&HsEv::Tx { t: 0, host: false });
    let (ev, _) = wave(0, syms, 2);
    for e in &ev {
        c.ev(e);
    }
    c.finish(1_000_000);
    c
}

fn sync_syms() -> Vec<Sym> {
    let mut v: Vec<Sym> = (0..30).map(|i| if i % 2 == 0 { Sym::K } else { Sym::J }).collect();
    v.push(Sym::K);
    v.push(Sym::K);
    v
}

#[test]
fn every_check_of_the_decoder_names_its_own_violation() {
    // no K K at all: no end of SYNC
    let alt: Vec<Sym> = (0..20).map(|i| if i % 2 == 0 { Sym::K } else { Sym::J }).collect();
    assert!(fmt(&raw(&alt)).contains("no end of SYNC"), "{}", fmt(&raw(&alt)));
    // K K at the very end: the SYNC and nothing else is a packet without data, not a missing end of SYNC
    let c = raw(&sync_syms());
    assert!(!fmt(&c).contains("no end of SYNC"), "{}", fmt(&c));
    // the SYNC and an EOP only: no data bits
    let mut s = sync_syms();
    s.extend(std::iter::repeat_n(Sym::J, 8));
    let c = raw(&s);
    assert!(fmt(&c).contains("no whole bytes"), "{}", fmt(&c));
    // an EOP run longer than the SYNC allows leaves no data
    let mut s = sync_syms();
    s.extend(std::iter::repeat_n(Sym::K, 8));
    let c = raw(&s);
    assert!(fmt(&c).contains("without data"), "{}", fmt(&c));
    // eight 1 bits in a row (no stuffed 0): a seventh 1
    let mut s = sync_syms();
    s.extend(std::iter::repeat_n(Sym::K, 8));
    s.push(Sym::J);
    s.extend(std::iter::repeat_n(Sym::J, 7));
    let c = raw(&s);
    assert!(fmt(&c).contains("seventh 1"), "{}", fmt(&c));
    // twelve data bits: not whole bytes
    let mut s = sync_syms();
    let mut cur = Sym::K;
    for b in [true, false, true, true, false, true, false, false, true, true, false, true] {
        if !b {
            cur = if cur == Sym::K { Sym::J } else { Sym::K };
        }
        s.push(cur);
    }
    cur = if cur == Sym::K { Sym::J } else { Sym::K };
    s.extend(std::iter::repeat_n(cur, 8));
    let c = raw(&s);
    assert!(fmt(&c).contains("12 data bits"), "{}", fmt(&c));
}

#[test]
fn a_second_host_packet_without_the_declaration_is_judged_at_its_start() {
    // the device is gone, its ping missing, and eDSPn sends two more packets without declaring it disconnected
    let mut c = HswChecker::new();
    c.ev(&HsEv::Device { t: 0, present: false });
    for k in 0..3u64 {
        let t0 = 1_000_000 + k * 1_000_000;
        c.ev(&HsEv::Tx { t: t0, host: true });
        let (ev, _) = wave(t0, &encode(&sof_bytes(k as u16), 32, 8), 2);
        for e in &ev {
            c.ev(e);
        }
    }
    let n = c.violations().iter().filter(|v| v.to_string().contains("sent a packet without declaring")).count();
    assert!(n >= 1, "{}", fmt(&c));
}

#[test]
fn the_declaration_is_owed_at_the_next_marked_packet_even_before_its_waveform() {
    let mut c = HswChecker::new();
    c.ev(&HsEv::Device { t: 0, present: false });
    c.ev(&HsEv::Tx { t: 1_000_000, host: true });
    let (ev, end) = wave(1_000_000, &encode(&sof_bytes(1), 32, 8), 2);
    for e in &ev {
        c.ev(e);
    }
    c.ev(&HsEv::Tx { t: end + 1_000_000, host: true });
    c.ev(&HsEv::Tx { t: end + 2_000_000, host: true });
    assert_eq!(ids(&c), vec!["EUSB-49"], "{}", fmt(&c));
    assert_eq!(c.violations().len(), 1, "{}", fmt(&c));
}

#[test]
fn a_bad_packet_is_a_packet_wire_violation() {
    use usb::pkt::Fault;
    // a PID check nibble that is wrong, a CRC that is wrong, a truncated packet
    let bad = |bytes: Vec<u8>| {
        let mut c = HswChecker::new();
        c.ev(&HsEv::Tx { t: 0, host: false });
        let (ev, _) = wave(0, &encode(&bytes, 32, 8), 2);
        for e in &ev {
            c.ev(e);
        }
        c.finish(1_000_000);
        c
    };
    let mut b = Packet::Handshake(Pid::Ack).to_bytes();
    b[0] ^= 0x10;
    assert_eq!(ids(&bad(b)), vec!["EUSB-46"]);
    let d = Packet::data(Pid::Data0, &[1, 2, 3]).to_bytes_with(Fault::BadCrc);
    assert_eq!(ids(&bad(d)), vec!["EUSB-46"]);
}

// ------------------------------------------------------------------------------------------------------------------------------
// the bench against the twin
// ------------------------------------------------------------------------------------------------------------------------------

struct A(HashMap<String, u64>);

impl Args for A {
    fn num(&self, n: &str) -> Option<u64> {
        self.0.get(n).copied()
    }
    fn flag(&self, n: &str) -> bool {
        self.0.contains_key(n)
    }
}

fn bench_run(plus: &str) -> (Vec<&'static str>, Result<String, String>) {
    let a = A(plus
        .split_whitespace()
        .map(|kv| match kv.split_once('=') {
            Some((k, v)) => (k.trim_start_matches('+').to_string(), v.parse().unwrap()),
            None => (kv.trim_start_matches('+').to_string(), 1),
        })
        .collect());
    let mut b: Box<dyn TickBench + Send> = make(11, HSW_TICK_PS, &a).unwrap();
    let mut dev = twin(11, HSW_TICK_PS, &a).unwrap();
    let (v, out) = run_twin(b.as_mut(), &mut *dev, HSW_TICK_PS, 100_000);
    if std::env::var_os("HSW_DEBUG").is_some() {
        for x in v.iter().take(20) {
            eprintln!("{plus}: {} t={} {}", x.id, x.t, x.msg);
        }
    }
    let mut ids: Vec<&'static str> = v.iter().map(|x| x.id).collect();
    ids.sort_unstable();
    ids.dedup();
    (ids, out)
}

#[test]
fn the_scenario_against_the_twin_is_clean() {
    let (ids, out) = bench_run("");
    assert!(ids.is_empty(), "{ids:?} {out:?}");
    let out = out.unwrap();
    assert!(out.contains("pings=3") && out.contains("acks=1") && out.contains("declares=2"), "{out}");
}

#[test]
fn the_faults_are_caught_by_their_rule() {
    for (p, want) in [
        ("+FAULT=1", "EUSB-45"),
        ("+FAULT=2", "EUSB-46"),
        ("+FAULT=3", "EUSB-46"),
        ("+FAULT=4", "EUSB-47"),
        ("+FAULT=5", "EUSB-47"),
        ("+FAULT=6", "EUSB-47"),
        ("+FAULT=7", "EUSB-48"),
        ("+FAULT=8", "EUSB-13"),
        ("+HFAULT=1", "EUSB-15"),
        ("+HFAULT=2", "EUSB-46"),
        ("+HFAULT=3", "EUSB-49"),
    ] {
        let (ids, out) = bench_run(p);
        assert_eq!(ids, vec![want], "{p}: {out:?}");
    }
}
