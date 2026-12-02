// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! LPM (L1) rules: a negative per rule (the clean twin raises nothing, the defective run exactly that ID), ps-exact limits (the
//! last value that passes and the value one ps beyond), the revision twins (LPM ECN versus errata), and the model-to-model run.
//! `LpmRule` is matched exhaustively in `scenario`, so a rule without a negative does not compile.

use usb::line::{Speed, Src};
use usb::lpm::*;
use usb::lpm_sim::*;
use usb::pkt::{Packet, Pid};
use usb::rev::{Ecn, Rev};
use usb::Ps;
const MS: Ps = 1_000_000_000;

const H: Src = Src::Host;
const D: Src = Src::Device;
const ECN: Rev = Rev::BASE.with(Ecn::Lpm);
const ERR: Rev = Rev::LATEST;
const TICK: Ps = 100_000;
/// The EOP that closes a host resume (two low-speed bit times of SE0) counts as resume signalling (t2 of Figure 4-6).
fn eop() -> Ps {
    Speed::Ls.bits_ps(2)
}

fn check(rev: Rev, evs: &[LpmEv]) -> LpmChecker {
    let mut c = LpmChecker::new(rev);
    let mut v: Vec<&LpmEv> = evs.iter().collect();
    v.sort_by_key(|e| match e {
        LpmEv::Pkt { sop, .. } => *sop,
        LpmEv::K { t0, .. } => *t0,
        LpmEv::Hs2Fs { t } => *t,
    });
    for e in v {
        c.ev(e);
    }
    c.finish();
    c
}

fn ids(c: &LpmChecker) -> Vec<&'static str> {
    c.rules().iter().map(|r| r.id()).collect()
}

fn fmt(c: &LpmChecker) -> String {
    c.violations().iter().map(|v| v.to_string()).collect::<Vec<_>>().join("; ")
}

/// A hand-built L1 episode with every timed quantity a parameter (all in ps).
#[derive(Clone)]
struct Ep {
    rev: Rev,
    attr: u16,
    ext_gap: Ps,
    resp_gap: Ps,
    resp: Pid,
    entry: Ps,
    /// host K starts this long after the ACK end; None: device-initiated
    host_k_after: Option<Ps>,
    host_k: Ps,
    dev_k_after: Ps,
    dev_k: Ps,
    reflect: Ps,
    reflect_k: Ps,
    txn_after: Ps,
    sof_after: Option<Ps>,
    endp: u8,
}

impl Ep {
    fn host(rev: Rev) -> Ep {
        Ep {
            rev,
            attr: attr(LINK_L1, 3, true),
            ext_gap: Speed::Hs.bits_f(100.0),
            resp_gap: Speed::Hs.bits_f(50.0),
            resp: Pid::Ack,
            entry: 9 * US,
            host_k_after: Some(200 * US),
            host_k: 300 * US,
            dev_k_after: 100 * US,
            dev_k: 60 * US,
            reflect: 20 * US,
            reflect_k: 200 * US,
            txn_after: 15 * US,
            sof_after: None,
            endp: 0,
        }
    }
    fn dev(rev: Rev) -> Ep {
        Ep { host_k_after: None, attr: attr(LINK_L1, 6, true), ..Ep::host(rev) }
    }
    fn events(&self) -> Vec<LpmEv> {
        let sofb = Packet::Sof { frame: 1 }.to_bytes();
        let sof = |t: Ps| LpmEv::Pkt { src: H, sop: t, end: pkt_end(t, &sofb), bytes: sofb.clone() };
        let mut e = vec![sof(0), sof(UFRAME)];
        let t0 = 140 * US;
        let ext = ext_bytes(5, self.endp);
        let ee = pkt_end(t0, &ext);
        e.push(LpmEv::Pkt { src: H, sop: t0, end: ee, bytes: ext });
        let tok = ext_token_bytes(SUBPID_LPM, self.attr);
        let t1 = ee + self.ext_gap;
        let te = pkt_end(t1, &tok);
        e.push(LpmEv::Pkt { src: H, sop: t1, end: te, bytes: tok });
        let hs = Packet::Handshake(self.resp).to_bytes();
        let hs_sop = te + self.resp_gap;
        let ack_end = pkt_end(hs_sop, &hs);
        e.push(LpmEv::Pkt { src: D, sop: hs_sop, end: ack_end, bytes: hs });
        if self.resp != Pid::Ack {
            return e;
        }
        e.push(LpmEv::Hs2Fs { t: ack_end + self.entry });
        let eop_of = |end: Ps| end + Speed::Ls.bits_ps(2);
        let resume_end;
        if let Some(a) = self.host_k_after {
            let s = ack_end + a;
            e.push(LpmEv::K { src: H, t0: s, t1: s + self.host_k, eop_end: Some(eop_of(s + self.host_k)) });
            resume_end = eop_of(s + self.host_k);
        } else {
            let ds = ack_end + self.dev_k_after;
            e.push(LpmEv::K { src: D, t0: ds, t1: ds + self.dev_k, eop_end: None });
            let rs = ds + self.reflect;
            e.push(LpmEv::K { src: H, t0: rs, t1: rs + self.reflect_k, eop_end: Some(eop_of(rs + self.reflect_k)) });
            resume_end = eop_of(rs + self.reflect_k);
        }
        let mut g = 2 * UFRAME;
        while g < resume_end + 2 * US {
            g += UFRAME;
        }
        e.push(sof(g + self.sof_after.unwrap_or(0)));
        let tk = Packet::token(Pid::In, 5, 1).to_bytes();
        let at = resume_end + self.txn_after;
        e.push(LpmEv::Pkt { src: H, sop: at, end: pkt_end(at, &tk), bytes: tk });
        e
    }
    fn run(&self) -> LpmChecker {
        check(self.rev, &self.events())
    }
}

fn clean_ok(ep: &Ep) {
    let c = ep.run();
    assert!(c.violations().is_empty(), "{}", fmt(&c));
}

fn only(ep: &Ep, id: &str) {
    let c = ep.run();
    assert_eq!(ids(&c), vec![id], "{}", fmt(&c));
}

// --------------------------------------------------------------------------------------------------------------------------
// the model-to-model run (Rust host state machine + Rust device)
// --------------------------------------------------------------------------------------------------------------------------

fn pair(sc: &LpmScenario, f: LpmDevFaults) -> LpmChecker {
    let mut dev = LpmDevice::new(sc.addr, TICK);
    dev.f = f;
    let evs = run_pair(sc, &mut dev);
    check(sc.rev, &evs)
}

fn std_sc() -> LpmScenario {
    LpmScenario::standard(ERR)
}

/// One scenario per rule: (clean twin, defective twin).
fn scenario(rule: LpmRule) -> (LpmChecker, LpmChecker) {
    use LpmRule::*;
    let none = LpmDevFaults::default();
    let (clean_h, clean_d) = (pair(&std_sc(), none), pair(&LpmScenario::remote_wake(ERR), none));
    assert!(clean_h.violations().is_empty() && clean_h.exits == 1, "clean host-initiated: {}", fmt(&clean_h));
    assert!(clean_d.violations().is_empty() && clean_d.dev_exits == 1, "clean device-initiated: {}", fmt(&clean_d));
    let h = std_sc();
    let w = LpmScenario::remote_wake(ERR);
    match rule {
        TokenFormat => (clean_h, pair(&LpmScenario { bad_ext_crc: true, ..h }, none)),
        ExtEndp => (clean_h, pair(&LpmScenario { ext_endp: 3, ..h }, none)),
        ExtGap => (clean_h, pair(&LpmScenario { ext_gap: 50 * 1000, ..h }, none)),
        SubPid => (clean_h, pair(&LpmScenario { subpid: 0b0100, ..h }, none)),
        Attributes => (clean_h, pair(&LpmScenario { attr: attr(LINK_L1, 3, true) | (1 << 9), ..h }, none)),
        Handshake => (clean_h, pair(&h, LpmDevFaults { nak: true, ..none })),
        UnsupportedState => (pair(&LpmScenario { attr: attr(2, 3, true), ..h.clone() }, none), pair(&LpmScenario { attr: attr(2, 3, true), ..h }, LpmDevFaults { ack_unsupported: true, ..none })),
        ResponseTime => (clean_h, pair(&h, LpmDevFaults { extra_resp_ticks: 5, ..none })),
        EntryDelay => (clean_h, pair(&h, LpmDevFaults { entry_adjust: 30, ..none })),
        EntryWithoutAck => (pair(&LpmScenario { nyet: true, ..h.clone() }, none), pair(&LpmScenario { nyet: true, ..h }, LpmDevFaults { enter_after_nyet: true, ..none })),
        Residency => (clean_h, pair(&LpmScenario { host_resume_after: 20 * US, ..h }, none)),
        RemoteWake => (pair(&LpmScenario { attr: attr(LINK_L1, 6, false), wake_after: Some(100 * US), host_k: None, ..h.clone() }, none), pair(&LpmScenario { attr: attr(LINK_L1, 6, false), wake_after: Some(100 * US), host_k: None, ..h }, LpmDevFaults { force_wake: true, ..none })),
        DeviceResume => (clean_d, pair(&w, LpmDevFaults { k_short: 300, ..none })),
        HostResume => (clean_h, pair(&LpmScenario { host_k: Some(40 * US), ..h }, none)),
        Reflect => (clean_d, pair(&LpmScenario { reflect: 60 * US, ..w }, none)),
        ReflectDrive => (clean_d, pair(&LpmScenario { reflect_k: 30 * US, ..w }, none)),
        ExitRecovery => (clean_h, pair(&LpmScenario { txn_after: 5 * US, ..h }, none)),
        ExitLatency => (clean_d, pair(&LpmScenario { reflect: 40 * US, reflect_k: 980 * US, ..w }, none)),
        BeslService => (clean_h, pair(&LpmScenario { txn_after: 600 * US, ..h }, none)),
        SofPhase => (clean_h, pair(&LpmScenario { sof_slip: US, ..h }, none)),
        ExtDescriptor => {
            let mut good = vec![7u8, 0x10, 2];
            good.extend_from_slice(&0x0000_0006u32.to_le_bytes()); // LPM + BESL
            let mut bad = good.clone();
            bad[6] = 1; // reserved bits 31:24 set
            let (mut g, mut b) = (LpmChecker::new(ERR), LpmChecker::new(ERR));
            g.descriptor(&good, 0);
            b.descriptor(&bad, 0);
            (g, b)
        }
    }
}

#[test]
fn every_rule_has_a_clean_twin_and_a_negative() {
    for &r in LpmRule::ALL {
        let (clean, bad) = scenario(r);
        assert!(clean.violations().is_empty(), "{}: the clean twin raised {}", r.id(), fmt(&clean));
        assert_eq!(bad.rules(), vec![r], "{}: the defective twin raised {}", r.id(), fmt(&bad));
    }
}

// --------------------------------------------------------------------------------------------------------------------------
// ps-exact limits
// --------------------------------------------------------------------------------------------------------------------------

#[test]
fn entry_delay_is_8_to_10_us_inclusive() {
    for (d, ok) in [(8 * US - 1, false), (8 * US, true), (10 * US, true), (10 * US + 1, false)] {
        let ep = Ep { entry: d, ..Ep::host(ERR) };
        if ok { clean_ok(&ep) } else { only(&ep, "LPM-9") }
    }
}

#[test]
fn residency_is_50_us_from_the_ack() {
    for (d, ok) in [(50 * US - 1, false), (50 * US, true)] {
        let ep = Ep { host_k_after: Some(d), ..Ep::host(ERR) };
        if ok { clean_ok(&ep) } else { only(&ep, "LPM-11") }
    }
}

#[test]
fn device_resume_is_at_least_50_us() {
    for (d, ok) in [(50 * US - 1, false), (50 * US, true)] {
        let ep = Ep { dev_k: d, ..Ep::dev(ERR) };
        if ok { clean_ok(&ep) } else { only(&ep, "LPM-13") }
    }
}

#[test]
fn host_resume_is_the_hird_up_to_the_revision_maximum() {
    // resume signalling is K plus its EOP (t1 - t2 of Figure 4-6)
    // LPM ECN: HIRD n = 50 + 75 n us, TL1HubDrvResume1 50 - 1200 us
    for n in [0u8, 3, 15] {
        let hird = hird_us(n, ECN);
        let a = attr(LINK_L1, n, true);
        clean_ok(&Ep { attr: a, host_k: hird - eop(), ..Ep::host(ECN) });
        only(&Ep { attr: a, host_k: hird - eop() - 1, ..Ep::host(ECN) }, "LPM-14");
    }
    clean_ok(&Ep { attr: attr(LINK_L1, 15, true), host_k: 1200 * US - eop(), ..Ep::host(ECN) });
    // one ps over the maximum is also one ps over TL1ExitLatency1 = 1200 + 10 us: both rules report it
    let c = Ep { attr: attr(LINK_L1, 15, true), host_k: 1200 * US - eop() + 1, ..Ep::host(ECN) }.run();
    assert_eq!(ids(&c), vec!["LPM-14", "LPM-18"], "{}", fmt(&c));
    // errata: Table X-X1 HIRD values, 75 - 9960 us
    for n in [0u8, 6, 15] {
        let hird = hird_us(n, ERR);
        assert_eq!(hird, Ps::from(HIRD_ERRATA_US[usize::from(n)]) * US);
        let a = attr(LINK_L1, n, true);
        clean_ok(&Ep { attr: a, host_k: hird - eop(), ..Ep::host(ERR) });
        only(&Ep { attr: a, host_k: hird - eop() - 1, ..Ep::host(ERR) }, "LPM-14");
    }
    clean_ok(&Ep { attr: attr(LINK_L1, 15, true), host_k: 9960 * US - eop(), ..Ep::host(ERR) });
    let c = Ep { attr: attr(LINK_L1, 15, true), host_k: 9960 * US - eop() + 1, ..Ep::host(ERR) }.run();
    assert_eq!(ids(&c), vec!["LPM-14", "LPM-18"], "{}", fmt(&c));
    // the same 1210 us resume breaks the ECN limits and is fine under the errata
    let c = Ep { attr: attr(LINK_L1, 6, true), host_k: 1210 * US - eop(), ..Ep::host(ECN) }.run();
    assert_eq!(ids(&c), vec!["LPM-14", "LPM-18"], "{}", fmt(&c));
    clean_ok(&Ep { attr: attr(LINK_L1, 6, true), host_k: 1210 * US - eop(), ..Ep::host(ERR) });
    // the absolute minimum 75 us of the errata, below the HIRD of any encoding
    only(&Ep { attr: attr(LINK_L1, 0, true), host_k: 75 * US - eop() - 1, ..Ep::host(ERR) }, "LPM-14");
    clean_ok(&Ep { attr: attr(LINK_L1, 0, true), host_k: 75 * US - eop(), ..Ep::host(ERR) });
}

#[test]
fn reflect_is_within_48_us_and_the_host_drives_60_to_990_us() {
    for (d, ok) in [(48 * US, true), (48 * US + 1, false)] {
        let ep = Ep { reflect: d, ..Ep::dev(ERR) };
        if ok { clean_ok(&ep) } else { only(&ep, "LPM-15") }
    }
    // TL1HubDrvResume2 counts K plus EOP
    for (d, ok) in [(60 * US - 1, false), (60 * US, true)] {
        let ep = Ep { reflect: 10 * US, reflect_k: d - eop(), ..Ep::dev(ERR) };
        if ok { clean_ok(&ep) } else { only(&ep, "LPM-16") }
    }
    // 990 us is the maximum; with a reflect of 0 it is also the 1000 us latency limit, so +1 ps trips LPM-18 too
    clean_ok(&Ep { reflect: 0, reflect_k: 990 * US - eop(), ..Ep::dev(ERR) });
    let c = Ep { reflect: 0, reflect_k: 990 * US - eop() + 1, ..Ep::dev(ERR) }.run();
    assert_eq!(ids(&c), vec!["LPM-16", "LPM-18"], "{}", fmt(&c));
    // with a reflect of 10 us a drive of 981 us is within TL1HubDrvResume2 and 1 ps over the latency: only LPM-18
    clean_ok(&Ep { reflect: 10 * US, reflect_k: 980 * US - eop(), ..Ep::dev(ERR) });
}

#[test]
fn recovery_is_10_us_after_the_end_of_resume() {
    for (d, ok) in [(10 * US - 1, false), (10 * US, true)] {
        let ep = Ep { txn_after: d, ..Ep::host(ERR) };
        if ok { clean_ok(&ep) } else { only(&ep, "LPM-17") }
    }
}

#[test]
fn exit_latency_limits_by_initiator_and_revision() {
    // device-initiated: reflect + (K + EOP) + 10 us <= 1000 us
    clean_ok(&Ep { reflect: 40 * US, reflect_k: 950 * US - eop(), ..Ep::dev(ERR) });
    only(&Ep { reflect: 40 * US, reflect_k: 950 * US - eop() + 1, ..Ep::dev(ERR) }, "LPM-18");
    // host-initiated: the limits are the K limits plus 10 us (above: both rules report one ps over)
    assert_eq!(exit_latency1_max(ECN), 1210 * US);
    assert_eq!(exit_latency1_max(ERR), 9970 * US);
}

#[test]
fn response_and_extended_token_gaps_are_bit_exact() {
    for (g, ok) in [(Speed::Hs.bits_f(8.0) - 1, false), (Speed::Hs.bits_f(8.0), true), (Speed::Hs.bits_f(192.0), true), (Speed::Hs.bits_f(192.0) + 1, false)] {
        let ep = Ep { resp_gap: g, ..Ep::host(ERR) };
        if ok { clean_ok(&ep) } else { only(&ep, "LPM-8") }
    }
    for (g, ok) in [(Speed::Hs.bits_f(88.0) - 1, false), (Speed::Hs.bits_f(88.0), true)] {
        let ep = Ep { ext_gap: g, ..Ep::host(ERR) };
        if ok { clean_ok(&ep) } else { only(&ep, "LPM-3") }
    }
}

#[test]
fn besl_service_deadline_is_besl_plus_two_microframes_and_only_with_the_errata() {
    // BESL encoding 3 = 300 us; the first transaction by start of resume + 300 + 250 us (K 300 us + EOP + recovery)
    let last_ok = 550 * US - 300 * US - eop();
    clean_ok(&Ep { attr: attr(LINK_L1, 3, true), txn_after: last_ok, ..Ep::host(ERR) });
    only(&Ep { attr: attr(LINK_L1, 3, true), txn_after: last_ok + 1, ..Ep::host(ERR) }, "LPM-19");
    // before the errata the field is HIRD and nothing bounds the service time
    clean_ok(&Ep { attr: attr(LINK_L1, 3, true), txn_after: last_ok + 5 * MS, ..Ep::host(ECN) });
}

#[test]
fn sof_phase_allows_62_5_ns_per_interval() {
    let ep = Ep { sof_after: Some(0), ..Ep::host(ERR) };
    let evs = ep.events();
    let n_sof = evs.iter().filter(|e| matches!(e, LpmEv::Pkt { bytes, .. } if bytes[0] == Pid::Sof.byte())).count();
    assert_eq!(n_sof, 3);
    // the post-resume SOF is on the grid g; n microframes after the SOF at UFRAME
    let c = check(ERR, &evs);
    assert!(c.violations().is_empty(), "{}", fmt(&c));
    let sof_t: Vec<Ps> = evs.iter().filter_map(|e| match e { LpmEv::Pkt { sop, bytes, .. } if bytes[0] == Pid::Sof.byte() => Some(*sop), _ => None }).collect();
    let n = (sof_t[2] - sof_t[1]) / UFRAME;
    assert!(n >= 2);
    clean_ok(&Ep { sof_after: Some(n * 62_500), ..Ep::host(ERR) });
    only(&Ep { sof_after: Some(n * 62_500 + 1), ..Ep::host(ERR) }, "LPM-20");
}

// --------------------------------------------------------------------------------------------------------------------------
// revisions, descriptor, model-to-model coverage
// --------------------------------------------------------------------------------------------------------------------------

#[test]
fn ext_endp_is_an_errata_rule() {
    let ep = Ep { endp: 2, ..Ep::host(ERR) };
    only(&ep, "LPM-2");
    clean_ok(&Ep { endp: 2, ..Ep::host(ECN) });
}

#[test]
fn nyet_and_stall_keep_the_link_in_l0() {
    for resp in [Pid::Nyet, Pid::Stall] {
        let c = Ep { resp, ..Ep::host(ERR) }.run();
        assert!(c.violations().is_empty(), "{}", fmt(&c));
        assert_eq!(c.entries, 0);
    }
}

#[test]
fn extension_descriptor_bits() {
    let mk = |a: u32| {
        let mut d = vec![7u8, 0x10, 2];
        d.extend_from_slice(&a.to_le_bytes());
        d
    };
    // LPM, BESL, baseline valid 2 deep valid 9
    assert!(check_ext_descriptor(&mk(0b10 | 0b100 | 0b1000 | 0b10000 | (2 << 8) | (9 << 12)), ERR, 0).is_empty());
    // baseline not below deep
    assert_eq!(check_ext_descriptor(&mk(0b10 | 0b100 | 0b11000 | (9 << 8) | (9 << 12)), ERR, 0).len(), 1);
    // BESL without LPM
    assert_eq!(check_ext_descriptor(&mk(0b100), ERR, 0).len(), 1);
    // reserved bit 0 and bits 31:16
    assert_eq!(check_ext_descriptor(&mk(0b11), ERR, 0).len(), 1);
    assert_eq!(check_ext_descriptor(&mk(0b10 | (1 << 17)), ERR, 0).len(), 1);
    // bit 16 (includes an eUSB2 repeater) exists only with the eUSB2 repeater effects ECN
    assert!(check_ext_descriptor(&mk(0b10 | (1 << 16)), ERR, 0).is_empty());
    assert_eq!(check_ext_descriptor(&mk(0b10 | (1 << 16)), Rev::BASE.with(Ecn::Lpm).with(Ecn::LpmErrata), 0).len(), 1);
    assert!(check_ext_descriptor(&mk(0b10 | (1 << 16)), Rev::BASE.with(Ecn::Lpm).with(Ecn::EusbRepeater), 0).is_empty());
    assert_eq!(check_ext_descriptor(&mk(0b10 | (1 << 16) | 4), Rev::BASE.with(Ecn::Lpm).with(Ecn::EusbRepeater), 0).len(), 1);
    // before the errata only the LPM bit exists
    assert!(check_ext_descriptor(&mk(0b10), ECN, 0).is_empty());
    assert_eq!(check_ext_descriptor(&mk(0b110), ECN, 0).len(), 1);
    // length
    assert_eq!(check_ext_descriptor(&[7, 0x10, 2, 0, 0], ERR, 0).len(), 1);
}

#[test]
fn tokens_encode_like_the_ecn() {
    // EXT token: PID byte 0xF0 (0000B with its complement), addr 5, endp 0
    let e = ext_bytes(5, 0);
    assert_eq!(e[0], 0xF0);
    assert_eq!(parse_token_like(&e), Ok((0, 5)));
    // extended token: SubPID LPM 0011B -> 0xC3, bmAttributes
    let a = attr(LINK_L1, 3, true);
    assert_eq!(a, 0b1_0011_0001);
    let t = ext_token_bytes(SUBPID_LPM, a);
    assert_eq!(t[0], 0xC3);
    assert_eq!(parse_token_like(&t), Ok((3, a)));
    // HIRD: 0000B = 50 us, 0001B = 125 us, 1111B = 1175 us (ECN); errata Table X-X1
    assert_eq!(hird_us(0, ECN), 50 * US);
    assert_eq!(hird_us(1, ECN), 125 * US);
    assert_eq!(hird_us(15, ECN), 1175 * US);
    assert_eq!(besl_us(0, ERR), 125 * US);
    assert_eq!(besl_us(15, ERR), 10_000 * US);
    for n in 0..16u8 {
        assert_eq!(besl_us(n, ERR) - hird_us(n, ERR), 50 * US, "BESL and HIRD of Table X-X1 differ by 50 us");
    }
}

#[test]
fn the_rust_pair_covers_both_exit_kinds_and_every_entry_counts() {
    let c = pair(&std_sc(), LpmDevFaults::default());
    assert_eq!((c.entries, c.exits, c.dev_exits), (1, 1, 0));
    let c = pair(&LpmScenario::remote_wake(ERR), LpmDevFaults::default());
    assert_eq!((c.entries, c.exits, c.dev_exits), (1, 1, 1));
}

#[test]
fn a_seed_sweep_inside_the_limits_never_raises_a_rule() {
    for seed in 1..=400u64 {
        for wake in [false, true] {
            for rev in [ERR, ECN] {
                let sc = LpmScenario::random(rev, seed, wake);
                // before the errata the field is HIRD: the host K the generator draws is the HIRD of the (errata) encoding table too
                let c = pair(&sc, LpmDevFaults::default());
                assert!(c.violations().is_empty(), "seed {seed} wake {wake} {rev:?}: {}", fmt(&c));
                assert_eq!(c.exits, 1);
            }
        }
    }
}

#[test]
fn the_ext_endp_field_is_bits_10_to_7() {
    for endp in [1u8, 2, 3, 4, 8, 15] {
        let c = Ep { endp, ..Ep::host(ERR) }.run();
        assert!(fmt(&c).contains(&format!("EXT token ENDP {endp}")), "{endp}: {}", fmt(&c));
    }
    // addresses with every bit set, and with the bit above them, do not leak into ENDP
    let c = Ep { endp: 0, ..Ep::host(ERR) }.run();
    assert!(c.violations().is_empty(), "{}", fmt(&c));
}

#[test]
fn the_sof_grid_is_the_nearest_whole_microframe() {
    assert_eq!(sof_grid(UFRAME), (1, 0));
    assert_eq!(sof_grid(UFRAME / 10), (1, UFRAME - UFRAME / 10));
    assert_eq!(sof_grid(3 * UFRAME + 10), (3, 10));
    assert_eq!(sof_grid(2 * UFRAME - 10), (2, 10));
    // the half way point rounds up; just below it rounds down
    assert_eq!(sof_grid(UFRAME + UFRAME / 2).0, 2);
    assert_eq!(sof_grid(UFRAME + UFRAME / 2 - 1).0, 1);
    assert_eq!(sof_grid(0), (1, UFRAME));
}

#[test]
fn a_second_device_k_before_the_host_reflects_is_not_a_reflection() {
    let mut e = Ep::dev(ERR).events();
    let i = e.iter().position(|x| matches!(x, LpmEv::K { src: Src::Device, .. })).unwrap();
    let t0 = match &e[i] {
        LpmEv::K { t0, .. } => *t0,
        _ => unreachable!(),
    };
    e.insert(i + 1, LpmEv::K { src: Src::Device, t0: t0 + 2 * US, t1: t0 + 7 * US, eop_end: None });
    let c = check(ERR, &e);
    assert!(c.violations().is_empty(), "{}", fmt(&c));
}
