// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Test modes and EHSET: the Test_Packet pattern against the 7.1.20 table, a negative per rule, ps-exact limits, the errata / ECN
//! twins, and the benches against the Rust twins of the RTL (the same scenarios the Carcilator runs execute). `TmRule` is matched
//! exhaustively in `scenario`.

use std::collections::HashMap;
use usb::Ps;
use usb::bench::{Args, TickBench, make, run_twin, twin};
use usb::line::{Speed, TxOpts, packet_bits};
use usb::lpm::pkt_end;
use usb::pkt::{Packet, Pid};
use usb::rev::{Ecn, Rev};
use usb::tm::*;

const LATEST: Rev = Rev::LATEST;

fn bit(n: f64) -> Ps {
    Speed::Hs.bits_f(n)
}

fn run(chk: &mut TmChecker, evs: &[TmEv]) {
    for e in evs {
        chk.ev(e);
    }
    chk.finish(1_000_000_000_000);
}

fn ids(c: &TmChecker) -> Vec<&'static str> {
    c.rules().iter().map(|r| r.id()).collect()
}

fn fmt(c: &TmChecker) -> String {
    c.violations().iter().map(|v| v.to_string()).collect::<Vec<_>>().join("; ")
}

fn req(t: Ps, sel: u8, accepted: bool) -> TmEv {
    TmEv::Request { t, selector: sel, bm_request_type: 0, w_index_lo: 0, recipient_ok: true, accepted, state: DevState::Configured }
}

fn pkt(t0: Ps, bytes: Vec<u8>, from_host: bool) -> TmEv {
    TmEv::Pkt { t0, t1: pkt_end(t0, &bytes), from_host, bytes }
}

fn token(addr: u8, ep: u8, crc_ok: bool) -> Vec<u8> {
    let mut b = Packet::token(Pid::In, addr, ep).to_bytes();
    if !crc_ok {
        b[2] ^= 0x10;
    }
    b
}

fn nak() -> Vec<u8> {
    Packet::Handshake(Pid::Nak).to_bytes()
}

#[test]
fn the_test_packet_is_the_table_of_7_1_20() {
    // the data: 9 x 00, 8 x AA, 8 x EE, FE, 11 x FF ... 53 bytes
    let d = test_packet_data();
    assert_eq!(d.len(), 53);
    assert_eq!(&d[..9], &[0u8; 9]);
    assert_eq!(&d[9..17], &[0xAA; 8]);
    assert_eq!(&d[17..25], &[0xEE; 8]);
    assert_eq!(d[25], 0xFE);
    assert_eq!(&d[26..37], &[0xFF; 11]);
    // the NRZI symbols of the table, SYNC to EOP, against the line coder (bit stuffing, NRZI, CRC16)
    let rep = |s: &str, n: usize| s.repeat(n);
    let want = [
        format!("{}KK", rep("KJ", 15)),
        "KKJKJKKK".to_string(),
        rep("JKJKJKJK", 9),
        rep("JJKKJJKK", 8),
        rep("JJJJKKKK", 8),
        rep("JJJJJJJKKKKKKK", 8),
        rep("JJJJJJJK", 8),
        format!("{}JK", rep("JKKKKKKK", 10)),
        "JJJKKKJJKKKKJKKK".to_string(), // CRC16
        "JJJJJJJJ".to_string(),
    ]
    .concat();
    let bits = packet_bits(Speed::Hs, &test_packet_bytes(), &TxOpts::default());
    let mut cur = 'J';
    let mut got = String::new();
    for b in bits {
        if !b {
            cur = if cur == 'J' { 'K' } else { 'J' };
        }
        got.push(cur);
    }
    got.push_str(&(if cur == 'J' { "K" } else { "J" }).repeat(8));
    assert_eq!(got, want);
}

fn scenario(rule: TmRule) -> (TmChecker, TmChecker) {
    use TmRule::*;
    let new = |p: Port| TmChecker::new(LATEST, p, 5, 3);
    let (mut c0, mut c1) = (new(Port::Upstream), new(Port::Upstream));
    let ok = |c: &mut TmChecker, e: &[TmEv]| run(c, e);
    match rule {
        Se0NakIn => {
            let good = [req(0, 3, true), TmEv::Mode { t: MS, mode: TestMode::Se0Nak }, pkt(2 * MS, token(5, 1, true), true), pkt(2 * MS + 300_000, nak(), false)];
            let bad = [req(0, 3, true), TmEv::Mode { t: MS, mode: TestMode::Se0Nak }, pkt(2 * MS, token(5, 1, true), true)];
            ok(&mut c0, &good);
            run(&mut c1, &bad);
        }
        Selector => {
            ok(&mut c0, &[req(0, 1, true), req(MS, 9, false)]);
            run(&mut c1, &[req(0, 9, true)]);
        }
        ForceEnable => {
            let mut h = new(Port::HubDownstream);
            run(&mut h, &[req(0, 5, true)]);
            c0 = h;
            run(&mut c1, &[req(0, 5, true)]);
        }
        PacketGap => {
            let p = |t: Ps| pkt(t, test_packet_bytes(), false);
            let end = pkt_end(0, &test_packet_bytes());
            ok(&mut c0, &[req(0, 4, true), TmEv::Mode { t: MS, mode: TestMode::Packet }, p(2 * MS), p(2 * MS + end + 60 * US)]);
            run(&mut c1, &[req(0, 4, true), TmEv::Mode { t: MS, mode: TestMode::Packet }, p(2 * MS), p(2 * MS + end + 200 * US)]);
        }
        EntryTime => {
            ok(&mut c0, &[req(0, 1, true), TmEv::Mode { t: 3 * MS, mode: TestMode::J }]);
            run(&mut c1, &[req(0, 1, true), TmEv::Mode { t: 3 * MS + 1, mode: TestMode::J }]);
        }
        ExitAction => {
            ok(&mut c0, &[req(0, 1, true), TmEv::Mode { t: MS, mode: TestMode::J }, TmEv::Exit { t: 2 * MS, power_cycle: true }]);
            run(&mut c1, &[req(0, 1, true), TmEv::Mode { t: MS, mode: TestMode::J }, TmEv::Exit { t: 2 * MS, power_cycle: false }]);
        }
        PacketPattern => {
            let mut b = test_packet_bytes();
            ok(&mut c0, &[req(0, 4, true), TmEv::Mode { t: MS, mode: TestMode::Packet }, pkt(2 * MS, b.clone(), false)]);
            b[7] ^= 1;
            run(&mut c1, &[req(0, 4, true), TmEv::Mode { t: MS, mode: TestMode::Packet }, pkt(2 * MS, b, false)]);
        }
        JkState => {
            ok(&mut c0, &[req(0, 1, true), TmEv::Mode { t: MS, mode: TestMode::J }, TmEv::Line { t: MS, st: Hs::J }]);
            run(&mut c1, &[req(0, 1, true), TmEv::Mode { t: MS, mode: TestMode::J }, TmEv::Line { t: MS, st: Hs::K }]);
        }
        EhsetMap => {
            let mut h = new(Port::Host);
            run(&mut h, &[TmEv::Enumerated { t: 0, vid: EHSET_VID, pid: 0x0102 }, TmEv::Mode { t: MS, mode: TestMode::J }]);
            c0 = h;
            let mut h = new(Port::Host);
            run(&mut h, &[TmEv::Enumerated { t: 0, vid: EHSET_VID, pid: 0x0102 }, TmEv::Mode { t: MS, mode: TestMode::K }]);
            c1 = h;
        }
        EhsetDelay => {
            ok(&mut c0, &[TmEv::Enumerated { t: 0, vid: EHSET_VID, pid: 0x0107 }, TmEv::Step { t: SEC * 15 }]);
            run(&mut c1, &[TmEv::Enumerated { t: 0, vid: EHSET_VID, pid: 0x0107 }, TmEv::Step { t: SEC * 14 }]);
        }
        EhsetSuspend => {
            let sof = |t: Ps| pkt(t, Packet::Sof { frame: 1 }.to_bytes(), true);
            let end = pkt_end(0, &Packet::Sof { frame: 1 }.to_bytes());
            ok(&mut c0, &[sof(0), TmEv::TermOff { t: end + 3 * MS }]);
            run(&mut c1, &[sof(0), TmEv::TermOff { t: end + 3_250 * US }]);
        }
        EhsetResume => {
            let sof = |t: Ps| pkt(t, Packet::Sof { frame: 1 }.to_bytes(), true);
            ok(&mut c0, &[TmEv::ResumeKEnd { t: 0 }, sof(2 * MS)]);
            run(&mut c1, &[TmEv::ResumeKEnd { t: 0 }, sof(3 * MS)]);
        }
        EhsetGap => {
            let setup = Packet::token(Pid::Setup, 5, 0).to_bytes();
            let data = Packet::data(Pid::Data0, &[0x80, 6, 0, 1, 0, 0, 18, 0]).to_bytes();
            let t1 = pkt_end(0, &setup);
            let f = |gap: f64| [pkt(0, setup.clone(), true), pkt(t1 + bit(gap), data.clone(), true)];
            ok(&mut c0, &f(100.0));
            run(&mut c1, &f(200.0));
        }
    }
    (c0, c1)
}

const US: Ps = 1_000_000;
const MS: Ps = 1_000_000_000;
const SEC: Ps = 1_000 * MS;

#[test]
fn every_rule_has_a_clean_twin_and_a_negative() {
    for &r in TmRule::ALL {
        let (clean, bad) = scenario(r);
        assert!(clean.violations().is_empty(), "{}: the clean twin raised {}", r.id(), fmt(&clean));
        assert_eq!(bad.rules(), vec![r], "{}: the defective twin raised {}", r.id(), fmt(&bad));
    }
}

#[test]
fn ps_exact_limits() {
    let sof = |t: Ps| pkt(t, Packet::Sof { frame: 1 }.to_bytes(), true);
    let sof_end = pkt_end(0, &Packet::Sof { frame: 1 }.to_bytes());
    // suspend: 3.0 - 3.125 ms from the end of the last SOF
    for (d, ok) in [(3 * MS - 1, false), (3 * MS, true), (3_125 * US, true), (3_125 * US + 1, false)] {
        let mut c = TmChecker::new(LATEST, Port::Host, 5, 3);
        run(&mut c, &[sof(0), TmEv::TermOff { t: sof_end + d }]);
        assert_eq!(c.violations().is_empty(), ok, "suspend {d}: {}", fmt(&c));
    }
    // resume: below 3 ms
    for (d, ok) in [(3 * MS - 1, true), (3 * MS, false)] {
        let mut c = TmChecker::new(LATEST, Port::Host, 5, 3);
        run(&mut c, &[TmEv::ResumeKEnd { t: 0 }, sof(d)]);
        assert_eq!(c.violations().is_empty(), ok, "resume {d}: {}", fmt(&c));
    }
    // entry: 3 ms
    for (d, ok) in [(3 * MS, true), (3 * MS + 1, false)] {
        let mut c = TmChecker::new(LATEST, Port::Upstream, 5, 3);
        run(&mut c, &[req(0, 2, true), TmEv::Mode { t: d, mode: TestMode::K }]);
        assert_eq!(c.violations().is_empty(), ok, "entry {d}");
    }
    // EHSET delay 15 s .. 20 s
    for (d, ok) in [(15 * SEC - 1, false), (15 * SEC, true), (20 * SEC, true), (20 * SEC + 1, false)] {
        let mut c = TmChecker::new(LATEST, Port::Host, 5, 3);
        run(&mut c, &[TmEv::Enumerated { t: 0, vid: EHSET_VID, pid: 0x0108 }, TmEv::Step { t: d }]);
        assert_eq!(c.violations().is_empty(), ok, "delay {d}");
    }
    // EL_23 / EL_22: 88 .. 192 bit times and 8 .. 192
    let setup = Packet::token(Pid::Setup, 5, 0).to_bytes();
    let data = Packet::data(Pid::Data0, &[0x80, 6, 0, 1, 0, 0, 18, 0]).to_bytes();
    let t1 = pkt_end(0, &setup);
    for (g, ok) in [(bit(88.0) - 1, false), (bit(88.0), true), (bit(192.0), true), (bit(192.0) + 1, false)] {
        let mut c = TmChecker::new(LATEST, Port::Host, 5, 3);
        run(&mut c, &[pkt(0, setup.clone(), true), pkt(t1 + g, data.clone(), true)]);
        assert_eq!(c.violations().is_empty(), ok, "setup->data {g}: {}", fmt(&c));
    }
    let dd = Packet::data(Pid::Data1, &[0u8; 18]).to_bytes();
    let d1 = pkt_end(0, &dd);
    let ack = Packet::Handshake(Pid::Ack).to_bytes();
    for (g, ok) in [(bit(8.0) - 1, false), (bit(8.0), true), (bit(192.0), true), (bit(192.0) + 1, false)] {
        let mut c = TmChecker::new(LATEST, Port::Host, 5, 3);
        run(&mut c, &[pkt(0, dd.clone(), false), pkt(d1 + g, ack.clone(), true)]);
        assert_eq!(c.violations().is_empty(), ok, "data->ack {g}: {}", fmt(&c));
    }
    // Test_Packet: the gap is the minimum IPG of the port up to 125 us
    let tp = test_packet_bytes();
    let te = pkt_end(0, &tp);
    for (port, g, ok) in [
        (Port::Host, bit(88.0) - 1, false),
        (Port::Host, bit(88.0), true),
        (Port::Upstream, bit(8.0) - 1, false),
        (Port::Upstream, bit(8.0), true),
        (Port::Upstream, 125 * US, true),
        (Port::Upstream, 125 * US + 1, false),
    ] {
        let mode = [req(0, 4, true), TmEv::Mode { t: MS, mode: TestMode::Packet }];
        let mut c = TmChecker::new(LATEST, port, 5, 3);
        run(&mut c, &[mode[0].clone(), mode[1].clone(), pkt(2 * MS, tp.clone(), false), pkt(2 * MS + te + g, tp.clone(), false)]);
        assert_eq!(c.violations().is_empty(), ok, "{port:?} test packet gap {g}: {}", fmt(&c));
    }
}

#[test]
fn errata_and_ecn_versions() {
    // Test_SE0_NAK: the base text NAKs every IN token with a good CRC, the errata only those to the device
    let other = [req(0, 3, true), TmEv::Mode { t: MS, mode: TestMode::Se0Nak }, pkt(2 * MS, token(9, 1, true), true)];
    let mut c = TmChecker::new(Rev::BASE, Port::Upstream, 5, 3);
    run(&mut c, &other);
    assert_eq!(ids(&c), vec!["TM-1"], "{}", fmt(&c));
    let mut c = TmChecker::new(LATEST, Port::Upstream, 5, 3);
    run(&mut c, &other);
    assert!(c.violations().is_empty());
    // ... and the errata do not let a port answer a token with a bad CRC, nor the endpoint it does not have
    for t in [token(5, 1, false), token(5, 7, true)] {
        let mut c = TmChecker::new(LATEST, Port::Upstream, 5, 3);
        run(&mut c, &[req(0, 3, true), TmEv::Mode { t: MS, mode: TestMode::Se0Nak }, pkt(2 * MS, t.clone(), true), pkt(2 * MS + 300_000, nak(), false)]);
        assert_eq!(ids(&c), vec!["TM-1"], "{t:02x?}: {}", fmt(&c));
    }
    // selectors 06H / 07H exist from the TEST_MODE selector ECN on, and only a device with the OTG test functions accepts them
    for sel in [6u8, 7] {
        let mut c = TmChecker::new(Rev::LATEST, Port::Upstream, 5, 3).with_otg_functions();
        run(&mut c, &[req(0, sel, true)]);
        assert!(c.violations().is_empty(), "{}", fmt(&c));
        let mut c = TmChecker::new(Rev::LATEST, Port::Upstream, 5, 3);
        run(&mut c, &[req(0, sel, true)]);
        assert_eq!(ids(&c), vec!["TM-2"]);
        let mut c = TmChecker::new(Rev::LATEST.without(Ecn::TestModeSelectors), Port::Upstream, 5, 3).with_otg_functions();
        run(&mut c, &[req(0, sel, true)]);
        assert_eq!(ids(&c), vec!["TM-2"], "before the ECN 06H / 07H are reserved");
    }
    // a request with a bad bmRequestType / wIndex / recipient must be refused
    let mut c = TmChecker::new(LATEST, Port::Upstream, 5, 3);
    run(&mut c, &[TmEv::Request { t: 0, selector: 1, bm_request_type: 0x02, w_index_lo: 1, recipient_ok: false, accepted: true, state: DevState::Address }]);
    assert_eq!(ids(&c), vec!["TM-2"]);
    // Test_Packet gap of an upstream port: 8 bit times from the errata, 88 before
    let tp = test_packet_bytes();
    let te = pkt_end(0, &tp);
    for (rev, ok) in [(Rev::BASE, false), (Rev::BASE.with(Ecn::Errata2000), true)] {
        let mut c = TmChecker::new(rev, Port::Upstream, 5, 3);
        run(&mut c, &[req(0, 4, true), TmEv::Mode { t: MS, mode: TestMode::Packet }, pkt(2 * MS, tp.clone(), false), pkt(2 * MS + te + bit(8.0), tp.clone(), false)]);
        assert_eq!(c.violations().is_empty(), ok, "{rev:?}");
    }
}

#[test]
fn the_ehset_pid_map_and_the_reserved_pid() {
    for (pid, mode, ok) in [(0x0101u16, TestMode::Se0Nak, true), (0x0102, TestMode::J, true), (0x0103, TestMode::K, true), (0x0104, TestMode::Packet, true), (0x0104, TestMode::J, false), (0x0105, TestMode::J, false)] {
        let mut c = TmChecker::new(LATEST, Port::Host, 5, 3);
        run(&mut c, &[TmEv::Enumerated { t: 0, vid: EHSET_VID, pid }, TmEv::Mode { t: MS, mode }]);
        assert_eq!(c.violations().is_empty(), ok, "pid {pid:#06x} mode {mode:?}");
    }
    // a host that enters nothing for a test-mode PID is judged at the end; another VID is not the fixture
    let mut c = TmChecker::new(LATEST, Port::Host, 5, 3);
    run(&mut c, &[TmEv::Enumerated { t: 0, vid: EHSET_VID, pid: 0x0103 }]);
    assert_eq!(ids(&c), vec!["TM-9"]);
    let mut c = TmChecker::new(LATEST, Port::Host, 5, 3);
    run(&mut c, &[TmEv::Enumerated { t: 0, vid: 0x1234, pid: 0x0103 }]);
    assert!(c.violations().is_empty());
    assert_eq!(ehset_mode(0x0105), None);
    assert_eq!(ehset_mode(0x0106), Some(EhsetMode::SuspendResume));
}

// --------------------------------------------------------------------------------------------------------------------------
// the benches against the Rust twins
// --------------------------------------------------------------------------------------------------------------------------

struct A(HashMap<String, u64>);

impl Args for A {
    fn num(&self, n: &str) -> Option<u64> {
        self.0.get(n).copied()
    }
    fn flag(&self, n: &str) -> bool {
        self.0.contains_key(n)
    }
}

fn args(s: &str) -> A {
    A(s.split_whitespace().map(|kv| match kv.split_once('=') {
        Some((k, v)) => (k.trim_start_matches('+').to_string(), v.parse().unwrap()),
        None => (kv.trim_start_matches('+').to_string(), 1),
    }).collect())
}

fn bench_run(mode: u64, tick: Ps, plus: &str) -> (Vec<&'static str>, Result<String, String>) {
    let a = args(plus);
    let mut b: Box<dyn TickBench + Send> = make(mode, tick, &a).unwrap();
    let mut dev = twin(mode, tick, &a).unwrap();
    let (v, out) = run_twin(b.as_mut(), &mut *dev, tick, 3_000_000);
    if std::env::var_os("TM_DEBUG").is_some() {
        for x in &v {
            eprintln!("{plus}: {} t={} {}", x.id, x.t, x.msg);
        }
    }
    let mut ids: Vec<&'static str> = v.iter().map(|x| x.id).collect();
    ids.sort_unstable();
    ids.dedup();
    (ids, out)
}

#[test]
fn the_tm_bench_against_the_rust_twin_passes_every_mode_and_each_fault_is_caught_by_its_rule() {
    for sel in 1..=4 {
        let (ids, out) = bench_run(2, 100_000, &format!("+TM_SEL={sel}"));
        assert!(ids.is_empty(), "sel {sel}: {ids:?}");
        assert!(out.is_ok());
    }
    let runs: [(&str, &str); 10] = [
        ("TM_SEL=1 FAULT=1", "TM-5"),
        ("TM_SEL=3 FAULT=2", "TM-1"),
        ("TM_SEL=3 FAULT=3", "TM-1"),
        ("TM_SEL=4 FAULT=4", "TM-4"),
        ("TM_SEL=9 FAULT=5", "TM-2"),
        ("TM_SEL=7 FAULT=7 +TM_SEL=4", "TM-7"),
        ("TM_SEL=1 FAULT=8", "TM-8"),
        ("TM_SEL=5 FAULT=9", "TM-3"),
        ("TM_SEL=1 FAULT=10", "TM-2"),
        ("TM_EHSET HFAULT=6", "TM-13"),
    ];
    for (p, want) in runs {
        let plus: String = p.split_whitespace().map(|x| if x.starts_with('+') { x.to_string() } else { format!("+{x}") }).collect::<Vec<_>>().join(" ");
        let (ids, out) = bench_run(2, 100_000, &plus);
        assert_eq!(ids, vec![want], "{plus}: {out:?}");
    }
}

#[test]
fn the_ehset_bench_against_the_rust_twin() {
    for pid in [0x0101u64, 0x0102, 0x0103, 0x0104, 0x0105, 0x0107, 0x0108] {
        let (ids, out) = bench_run(7, 125_000_000, &format!("+EH_PID={pid}"));
        assert!(ids.is_empty(), "pid {pid:#06x}: {ids:?} {out:?}");
    }
    let (ids, out) = bench_run(7, 125_000_000, "+EH_PID=262");
    assert!(ids.is_empty(), "{ids:?} {out:?}");
    for (p, want) in [("+EH_PID=258 +FAULT=1", "TM-9"), ("+EH_PID=263 +FAULT=2", "TM-10"), ("+EH_PID=262 +FAULT=3", "TM-11"), ("+EH_PID=262 +FAULT=4", "TM-12")] {
        let (ids, out) = bench_run(7, 125_000_000, p);
        assert_eq!(ids, vec![want], "{p}: {out:?}");
    }
}

#[test]
fn a_seed_sweep_never_raises_a_rule() {
    for seed in 1..=60u64 {
        let (ids, out) = bench_run(2, 100_000, &format!("+SEED={seed}"));
        assert!(ids.is_empty(), "tm seed {seed}: {ids:?} {out:?}");
        let (ids, out) = bench_run(7, 125_000_000, &format!("+SEED={seed}"));
        assert!(ids.is_empty(), "ehset seed {seed}: {ids:?} {out:?}");
    }
}

#[test]
fn se0_nak_answer_window_and_wrong_answers() {
    let tok = token(5, 1, true);
    let tok_end = 2 * MS + pkt_end(0, &tok);
    let mk = |t0: Ps, ans: Vec<u8>| {
        let mut c = TmChecker::new(LATEST, Port::Upstream, 5, 3);
        run(&mut c, &[req(0, 3, true), TmEv::Mode { t: MS, mode: TestMode::Se0Nak }, pkt(2 * MS, tok.clone(), true), pkt(t0, ans, false)]);
        c
    };
    for (g, ok) in [(bit(8.0), true), (bit(8.0) - 1, false), (bit(192.0), true), (bit(192.0) + 1, false)] {
        let c = mk(tok_end + g, nak());
        assert_eq!(c.violations().is_empty(), ok, "NAK {g} ps after the token: {}", fmt(&c));
        if !ok {
            assert!(fmt(&c).contains("after the IN token (NAK 8 - 192 bit times)"));
        }
    }
    // an ACK is the wrong answer
    let c = mk(tok_end + bit(50.0), Packet::Handshake(Pid::Ack).to_bytes());
    assert!(fmt(&c).contains("after the IN token (NAK 8 - 192 bit times)"), "{}", fmt(&c));
    // an answer to a token nobody asked to answer (a bad CRC)
    let mut c = TmChecker::new(LATEST, Port::Upstream, 5, 3);
    let bad = token(5, 1, false);
    let bad_end = 2 * MS + pkt_end(0, &bad);
    run(&mut c, &[req(0, 3, true), TmEv::Mode { t: MS, mode: TestMode::Se0Nak }, pkt(2 * MS, bad, true), pkt(bad_end + bit(50.0), nak(), false)]);
    assert!(fmt(&c).contains("must not answer"), "{}", fmt(&c));
}
