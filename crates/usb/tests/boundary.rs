// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Limit pairs for the USB 2.0 checker: every numeric limit is pinned from both sides (the last clean value and the first
//! defective one, 1 ps apart where the checker's arithmetic allows it). `negatives.rs` proves each rule fires; these tests prove the
//! limit it fires at is the specification's, which a mutation run (tools/mutate, docs/ref/usb2/mutation-report.md) showed it
//! did not: moving a limit by one unit went unnoticed.

use usb::checker::CheckerCfg;
use usb::desc::{Descriptors, EpDesc, EpType, Setup, dtype};
use usb::line::{self, Line, Speed, Src, TxOpts, encode};
use usb::pkt::{Packet, Pid};
use usb::wire::Wire;
use usb::{Ps, Rule};

const H: Src = Src::Host;
const D: Src = Src::Device;
const MS: Ps = 1_000_000_000;
const US: Ps = 1_000_000;
const ADDR: u8 = 5;

fn cfg(sp: Speed) -> CheckerCfg {
    let mut c = CheckerCfg::new(sp);
    c.dev_addr = ADDR;
    let iso_out = EpDesc { address: 0x03, ty: EpType::Isochronous, max_packet: 64, interval: 1 };
    let iso_in = EpDesc { address: 0x83, ty: EpType::Isochronous, max_packet: 64, interval: 1 };
    let bulk_out = EpDesc { address: 0x01, ty: EpType::Bulk, max_packet: if sp == Speed::Hs { 512 } else { 64 }, interval: 0 };
    let bulk_in = EpDesc { address: 0x81, ..bulk_out };
    c.eps = vec![iso_out, iso_in, bulk_out, bulk_in];
    c
}

fn wire(sp: Speed) -> Wire {
    Wire::new(cfg(sp))
}

/// The violations of a finished run: (rules, number of violations).
fn verdict(mut w: Wire) -> (Vec<Rule>, usize) {
    let t = w.t.max(w.last_end) + MS;
    w.chk.finish(t);
    (w.chk.rules(), w.chk.violations().len())
}

fn clean(w: Wire, what: &str) {
    let v = w.chk.violations().iter().map(|x| x.to_string()).collect::<Vec<_>>();
    let (r, n) = verdict(w);
    assert!(n == 0, "{what}: expected clean, got {r:?}: {v:?}");
}

fn only(w: Wire, rule: Rule, what: &str) {
    let (r, n) = verdict(w);
    assert!(r == vec![rule] && n == 1, "{what}: expected exactly one {}, got {r:?} x{n}", rule.id());
}

// ---- reset, chirp, resume ------------------------------------------------------------------------------------------------

/// A reset with a device chirp `dev = (start, len)` from the start of reset, then `n` host chirps of `width`, the first `delay`
/// after the device chirp ends and the last `before_end` before reset ends.
fn reset(w: &mut Wire, dev: (Ps, Ps), delay: Ps, width: Ps, n: u64, before_end: Ps) {
    let t0 = w.t;
    w.edge(H, Line::Se0);
    w.t = t0 + dev.0;
    w.edge(D, Line::K);
    w.t += dev.1;
    w.edge(H, Line::Se0);
    w.t += delay;
    let mut st = Line::K;
    for _ in 0..n {
        w.edge(H, st);
        w.t += width;
        st = if st == Line::K { Line::J } else { Line::K };
    }
    w.edge(H, Line::Se0);
    w.t += before_end;
    let idle = w.idle_state();
    w.edge(H, idle);
    w.last_end = w.t;
}

/// Chirp count that makes the whole reset at least 10 ms.
fn n_for(dev_end: Ps, delay: Ps, width: Ps, before_end: Ps) -> u64 {
    (10 * MS).saturating_sub(dev_end + delay + before_end).div_ceil(width) + 1
}

fn std_reset(dev: (Ps, Ps), delay: Ps, width: Ps, before_end: Ps) -> Wire {
    let mut w = wire(Speed::Fs);
    let n = n_for(dev.0 + dev.1, delay, width, before_end);
    reset(&mut w, dev, delay, width, n, before_end);
    w
}

const DEV: (Ps, Ps) = (120 * US, 1500 * US);

#[test]
fn host_chirp_width_is_40_to_60_us() {
    clean(std_reset(DEV, 50 * US, 40 * US, 250 * US), "40 us");
    clean(std_reset(DEV, 50 * US, 60 * US, 250 * US), "60 us");
    for (w, what) in [(std_reset(DEV, 50 * US, 40 * US - 1, 250 * US), "40 us - 1 ps"), (std_reset(DEV, 50 * US, 60 * US + 1, 250 * US), "60 us + 1 ps")] {
        // every chirp is too short / long: one violation each
        assert_eq!(verdict(w).0, vec![Rule::HostChirpWidth], "{what}");
    }
}

#[test]
fn host_chirp_starts_within_100_us() {
    clean(std_reset(DEV, 100 * US, 50 * US, 250 * US), "100 us");
    only(std_reset(DEV, 100 * US + 1, 50 * US, 250 * US), Rule::HostChirpStart, "100 us + 1 ps");
}

#[test]
fn host_chirps_end_100_to_500_us_before_reset_ends() {
    clean(std_reset(DEV, 50 * US, 50 * US, 100 * US), "100 us");
    clean(std_reset(DEV, 50 * US, 50 * US, 500 * US), "500 us");
    only(std_reset(DEV, 50 * US, 50 * US, 100 * US - 1), Rule::HostChirpEnd, "100 us - 1 ps");
    only(std_reset(DEV, 50 * US, 50 * US, 500 * US + 1), Rule::HostChirpEnd, "500 us + 1 ps");
}

#[test]
fn device_chirp_lasts_1_ms_and_ends_within_7_ms_of_reset_start() {
    clean(std_reset((120 * US, MS), 50 * US, 50 * US, 250 * US), "1 ms");
    only(std_reset((120 * US, MS - 1), 50 * US, 50 * US, 250 * US), Rule::DeviceChirp, "1 ms - 1 ps");
    clean(std_reset((120 * US, 7 * MS - 120 * US), 50 * US, 50 * US, 250 * US), "ends at 7 ms");
    only(std_reset((120 * US, 7 * MS - 120 * US + 1), 50 * US, 50 * US, 250 * US), Rule::DeviceChirp, "ends at 7 ms + 1 ps");
}

fn plain_reset(total: Ps) -> Wire {
    let mut w = wire(Speed::Fs);
    w.edge(H, Line::Se0);
    w.t += total;
    w.edge(H, Line::J);
    w.last_end = w.t;
    w
}

#[test]
fn reset_lasts_10_ms() {
    clean(plain_reset(10 * MS), "10 ms");
    only(plain_reset(10 * MS - 1), Rule::ResetLength, "10 ms - 1 ps");
}

/// Resume signalling of `dur` driven by `src`, started at `t0`.
fn resume(src: Src, t0: Ps, dur: Ps) -> Wire {
    let mut w = wire(Speed::Fs);
    w.t = t0;
    w.edge(src, Line::K);
    w.t += dur;
    if src == H {
        w.edge(src, Line::Se0);
        w.t += w.speed.bits_ps(2);
    }
    w.edge(src, Line::J);
    w.last_end = w.t;
    w
}

#[test]
fn host_resume_lasts_20_ms() {
    clean(resume(H, 6 * MS, 20 * MS), "20 ms");
    only(resume(H, 6 * MS, 20 * MS - 1), Rule::ResumeHost, "20 ms - 1 ps");
}

#[test]
fn a_k_state_of_20_us_is_resume_signalling_and_shorter_is_not() {
    // 7.1.7.7: the checker treats a K of at least 20 us as resume signalling (no packet has one that long); a 20 us host resume is far
    // too short (USB-L17), while 20 us - 1 ps is no resume at all
    only(resume(H, 6 * MS, 20 * US), Rule::ResumeHost, "20 us");
    let (r, _) = verdict(resume(H, 6 * MS, 20 * US - 1));
    assert!(!r.contains(&Rule::ResumeHost), "20 us - 1 ps is no resume signalling: {r:?}");
}

#[test]
fn device_resume_lasts_1_to_15_ms() {
    clean(resume(D, 6 * MS, MS), "1 ms");
    clean(resume(D, 6 * MS, 15 * MS), "15 ms");
    only(resume(D, 6 * MS, MS - 1), Rule::ResumeDevice, "1 ms - 1 ps");
    only(resume(D, 6 * MS, 15 * MS + 1), Rule::ResumeDevice, "15 ms + 1 ps");
}

#[test]
fn remote_wakeup_needs_5_ms_of_idle() {
    clean(resume(D, 5 * MS, 5 * MS), "5 ms idle");
    only(resume(D, 5 * MS - 1, 5 * MS), Rule::WakeIdle, "5 ms - 1 ps idle");
}

// ---- inter-packet timing -------------------------------------------------------------------------------------------------

/// `first` from `src1`, then `second` from `src2` placed `gap` ps after the first one's end.
fn pair(sp: Speed, first: (Src, &Packet), second: (Src, &Packet), gap: Ps) -> Wire {
    let mut w = wire(sp);
    w.send_at(first.0, first.1, 100 * US);
    let at = w.last_end + gap;
    w.send_at(second.0, second.1, at);
    w
}

#[test]
fn inter_packet_delay_minimum_is_2_bit_times_at_fs_and_ls_8_at_hs() {
    let sof = Packet::Sof { frame: 3 };
    let ack = Packet::Handshake(Pid::Ack);
    // the checker allows 1 ps of rounding of the ps time base: the limit is gap + 1 >= bits_ps(n)
    for (sp, bits, src2) in [(Speed::Fs, 2, H), (Speed::Ls, 2, H), (Speed::Hs, 8, D)] {
        let min = sp.bits_ps(bits);
        let p2 = if src2 == H { Packet::Sof { frame: 4 } } else { ack.clone() };
        let p2 = if sp == Speed::Hs { p2 } else { Packet::token(Pid::Out, 9, 1) };
        let ok = pair(sp, (H, &sof), (src2, &p2), min - 1);
        let (r, _) = verdict(ok);
        assert!(!r.contains(&Rule::IpdMin), "{sp:?}: gap {} is within the limit: {r:?}", min - 1);
        let bad = pair(sp, (H, &sof), (src2, &p2), min - 2);
        let (r, _) = verdict(bad);
        assert!(r.contains(&Rule::IpdMin), "{sp:?}: gap {} is below the limit: {r:?}", min - 2);
    }
}

#[test]
fn inter_packet_delay_minimum_applies_after_a_pre_packet_at_full_speed() {
    // the PRE exemption is for the low-speed packet that follows it only (USB-P12 covers that gap)
    let pre = Packet::Handshake(Pid::Pre);
    let tok = Packet::token(Pid::Out, 9, 1);
    let w = pair(Speed::Fs, (H, &pre), (H, &tok), Speed::Fs.bits_ps(1));
    let (r, _) = verdict(w);
    assert!(r.contains(&Rule::IpdMin), "{r:?}");
}

#[test]
fn two_hs_host_packets_are_88_bit_times_apart() {
    let a = Packet::token(Pid::Out, 9, 1);
    let b = Packet::data(Pid::Data0, &[1]);
    let min = Speed::Hs.bits_ps(88);
    let ok = pair(Speed::Hs, (H, &a), (H, &b), min - 1);
    assert!(!verdict(ok).0.contains(&Rule::IpdHostPair));
    let bad = pair(Speed::Hs, (H, &a), (H, &b), min - 2);
    assert!(verdict(bad).0.contains(&Rule::IpdHostPair));
}

#[test]
fn hub_setup_interval_is_4_full_speed_bit_times() {
    let run = |gap: Ps| {
        let mut c = cfg(Speed::Fs);
        c.ls_via_hub = true;
        let mut w = Wire::new(c);
        w.send_at(H, &Packet::Handshake(Pid::Pre), 100 * US);
        let e = w.last_end;
        w.set_speed(Speed::Ls);
        w.send_at(H, &Packet::token(Pid::Out, ADDR, 1), e + gap);
        verdict(w).0
    };
    let min = Speed::Fs.bits_ps(4);
    assert!(!run(min).contains(&Rule::PreambleGap));
    assert!(run(min - 1).contains(&Rule::PreambleGap));
}

/// Token, then `data` from `src` at `gap` after the token's end (a device answer to an IN token, a host data packet after OUT).
fn response(sp: Speed, tok: Packet, ans: (Src, Packet), gap: Ps) -> Wire {
    let mut w = wire(sp);
    w.send_at(H, &tok, 100 * US);
    let at = w.last_end + gap;
    w.send_at(ans.0, &ans.1, at);
    w
}

#[test]
fn response_turnaround_limits_and_the_host_timeout_window() {
    // device handshake after OUT data: 6.5 bit times (FS), 192 (HS); host ACK after IN data: 7.5 bit times (FS), 192 (HS)
    // the response must also start before the host's timeout (18 / 816 bit times): at the timeout it is a missing response
    for sp in [Speed::Fs, Speed::Hs] {
        let hg = if sp == Speed::Hs { 100.0 } else { 4.0 };
        let out_data = |gap: Ps| {
            let mut w = wire(sp);
            w.send(H, &Packet::token(Pid::Out, ADDR, 1), 100.0);
            w.send(H, &Packet::data(Pid::Data0, &[1]), hg);
            let at = w.last_end + gap;
            w.send_at(D, &Packet::Handshake(Pid::Ack), at);
            verdict(w).0
        };
        let in_data = |gap: Ps| {
            let mut w = wire(sp);
            w.send(H, &Packet::token(Pid::In, ADDR, 1), 100.0);
            w.send(D, &Packet::data(Pid::Data0, &[1]), if sp == Speed::Hs { 24.0 } else { 4.0 });
            let at = w.last_end + gap;
            w.send_at(H, &Packet::Handshake(Pid::Ack), at);
            verdict(w).0
        };
        let (dev_max, host_max) = if sp == Speed::Hs { (sp.bits_ps(192), sp.bits_ps(192)) } else { (sp.bits_ps(13) / 2, sp.bits_ps(15) / 2) };
        let win = if sp == Speed::Hs { sp.bits_ps(816) } else { sp.bits_ps(18) };
        assert!(out_data(dev_max).is_empty(), "{sp:?} device at the limit");
        assert_eq!(out_data(dev_max + 1), vec![Rule::IpdResponse], "{sp:?} device 1 ps late");
        assert!(in_data(host_max).is_empty(), "{sp:?} host at the limit");
        assert_eq!(in_data(host_max + 1), vec![Rule::IpdResponse], "{sp:?} host 1 ps late");
        assert_eq!(out_data(win - 1), vec![Rule::IpdResponse], "{sp:?} just inside the timeout window");
        assert_eq!(out_data(win), vec![Rule::MissingHandshake], "{sp:?} at the timeout");
        assert_eq!(in_data(win), vec![Rule::HostNoAck], "{sp:?} at the host timeout");
    }
    // IN token answered by the device at the timeout
    let r = verdict(response(Speed::Fs, Packet::token(Pid::In, ADDR, 1), (D, Packet::data(Pid::Data0, &[1])), Speed::Fs.bits_ps(18)));
    assert!(r.0.contains(&Rule::MissingData) && !r.0.contains(&Rule::IpdResponse), "{:?}", r.0);
}

#[test]
fn host_waits_at_least_the_response_timeout_before_it_sends_again() {
    // 7.1.19.1/.2: 18 bit times (FS), 736 (HS): the host's next packet before that is USB-L21; at the limit it is clean
    for sp in [Speed::Fs, Speed::Hs] {
        let min = if sp == Speed::Hs { sp.bits_ps(736) } else { sp.bits_ps(18) };
        let run = |gap: Ps| {
            let mut w = wire(sp);
            w.send(H, &Packet::token(Pid::In, ADDR, 1), 100.0);
            let at = w.last_end + gap;
            w.send_at(H, &Packet::Sof { frame: 1 }, at);
            verdict(w).0
        };
        assert_eq!(run(min - 1), vec![Rule::HostGaveUp], "{sp:?}");
        let ok = run(min);
        assert!(!ok.contains(&Rule::HostGaveUp), "{sp:?} at the limit: {ok:?}");
    }
}

#[test]
fn a_second_device_packet_inside_the_window_is_not_host_giving_up() {
    // after the device's data the host owes the ACK; a further packet from the *device* inside the window is not the host sending early
    let mut w = wire(Speed::Fs);
    w.send(H, &Packet::token(Pid::In, ADDR, 1), 100.0);
    w.send(D, &Packet::data(Pid::Data0, &[1]), 4.0);
    w.send(D, &Packet::data(Pid::Data0, &[1]), 4.0);
    w.send(H, &Packet::Handshake(Pid::Ack), 4.0);
    let (r, _) = verdict(w);
    assert!(!r.contains(&Rule::HostGaveUp), "{r:?}");
}

// ---- SOF -----------------------------------------------------------------------------------------------------------------

fn sofs(sp: Speed, f1: u16, f2: u16, dt: Ps) -> (Vec<Rule>, usize) {
    let mut w = wire(sp);
    let (s, _) = w.send_at(H, &Packet::Sof { frame: f1 }, 100 * US);
    w.send_at(H, &Packet::Sof { frame: f2 }, s + dt);
    verdict(w)
}

#[test]
fn sof_interval_tolerances_are_pinned_both_ways() {
    for (sp, nom, tol) in [(Speed::Fs, MS, 500_000), (Speed::Hs, 125 * US, 62_500)] {
        let f2 = if sp == Speed::Hs { 3 } else { 4 };
        assert_eq!(sofs(sp, 3, f2, nom + tol), (vec![], 0), "{sp:?} +tol");
        assert_eq!(sofs(sp, 3, f2, nom - tol), (vec![], 0), "{sp:?} -tol");
        assert_eq!(sofs(sp, 3, f2, nom + tol + 1), (vec![Rule::SofInterval], 1), "{sp:?} +tol+1");
        assert_eq!(sofs(sp, 3, f2, nom - tol - 1), (vec![Rule::SofInterval], 1), "{sp:?} -tol-1");
    }
}

#[test]
fn sof_after_a_gap_must_stay_on_the_frame_grid() {
    // 7.1.7.7 / Phase-locked SOFs ECN: a gap that is k intervals is allowed k times the tolerance
    for (sp, nom, tol) in [(Speed::Fs, MS, 500_000u64), (Speed::Hs, 125 * US, 62_500)] {
        let k = 3;
        let f = if sp == Speed::Hs { 3 } else { 3 + k as u16 };
        let ok = k * nom + k * tol;
        assert_eq!(sofs(sp, 3, f, ok).1, 0, "{sp:?} +k*tol");
        assert_eq!(sofs(sp, 3, f, k * nom - k * tol).1, 0, "{sp:?} -k*tol");
        assert_eq!(sofs(sp, 3, f, ok + 1), (vec![Rule::SofInterval], 1), "{sp:?} +k*tol+1");
        assert_eq!(sofs(sp, 3, f, k * nom - k * tol - 1), (vec![Rule::SofInterval], 1), "{sp:?} -k*tol-1");
    }
}

/// The gap is rounded to the nearest whole number of intervals, not the nearest one a third of an interval off: after a very long gap (k = 1001)
/// the allowed grid error k * tol exceeds 0.4 of an interval, so a gap of 1000.6 intervals is on the grid of 1001 (and off the grid of 1000).
#[test]
fn sof_gap_is_rounded_to_the_nearest_interval() {
    for (sp, nom) in [(Speed::Fs, MS), (Speed::Hs, 125 * US)] {
        assert_eq!(sofs(sp, 3, 9, 1000 * nom + nom * 6 / 10).1, 0, "{sp:?}");
        assert_eq!(sofs(sp, 3, 9, 1000 * nom + nom * 4 / 10).1, 0, "{sp:?} 1000.4 is on the grid of 1000");
    }
}

#[test]
fn sof_gap_threshold_is_one_and_a_half_intervals() {
    let n = MS;
    // 1.4 ms: a short frame (one violation, and the frame number is judged: 4 follows 3 so no USB-P13)
    assert_eq!(sofs(Speed::Fs, 3, 4, n + n * 2 / 5), (vec![Rule::SofInterval], 1));
    // exactly 1.5 intervals: a gap of two intervals off by half an interval, one violation (not also the short-frame check)
    assert_eq!(sofs(Speed::Fs, 3, 5, n + n / 2), (vec![Rule::SofInterval], 1));
    // 1.7 ms: also a gap off the grid; the frame number is not judged across a gap
    assert_eq!(sofs(Speed::Fs, 3, 9, n + n * 7 / 10), (vec![Rule::SofInterval], 1));
    // below 1.5 intervals the frame number is judged
    assert_eq!(sofs(Speed::Fs, 3, 9, n + n * 2 / 5).0, vec![Rule::SofNumber, Rule::SofInterval]);
}

// ---- handshake kinds, isochronous ----------------------------------------------------------------------------------------

#[test]
fn isochronous_in_data_is_data0_at_full_speed_only() {
    let inn = |sp: Speed, pid: Pid, ack: bool| {
        let (hg, rg) = if sp == Speed::Hs { (100.0, 24.0) } else { (4.0, 4.0) };
        let mut w = wire(sp);
        w.send(H, &Packet::token(Pid::In, ADDR, 3), 100.0);
        w.send(D, &Packet::data(pid, &[1]), rg);
        if ack {
            w.send(H, &Packet::Handshake(Pid::Ack), rg);
        }
        w.send(H, &Packet::Sof { frame: 1 }, 30.0 + hg);
        verdict(w).0
    };
    assert!(inn(Speed::Fs, Pid::Data0, false).is_empty());
    assert_eq!(inn(Speed::Fs, Pid::Data1, false), vec![Rule::IsoPid]);
    assert!(inn(Speed::Hs, Pid::Data1, false).is_empty(), "a high-speed isochronous endpoint may use DATA1");
    assert_eq!(inn(Speed::Fs, Pid::Data0, true), vec![Rule::IsoHandshake]);
}

#[test]
fn handshake_kinds_after_ping_and_after_in_data() {
    let ping = |h: Pid| {
        let mut w = wire(Speed::Hs);
        w.send(H, &Packet::token(Pid::Ping, ADDR, 1), 100.0);
        w.send(D, &Packet::Handshake(h), 24.0);
        verdict(w).0
    };
    for h in [Pid::Ack, Pid::Nak, Pid::Stall] {
        assert!(ping(h).is_empty(), "{h:?} after PING");
    }
    assert_eq!(ping(Pid::Nyet), vec![Rule::HandshakeKind]);
    let host_nak = {
        let mut w = wire(Speed::Fs);
        w.send(H, &Packet::token(Pid::In, ADDR, 1), 100.0);
        w.send(D, &Packet::data(Pid::Data0, &[1]), 4.0);
        w.send(H, &Packet::Handshake(Pid::Nak), 4.0);
        verdict(w).0
    };
    assert_eq!(host_nak, vec![Rule::HostNakStall, Rule::HandshakeKind]);
}

// ---- line-level time limits --------------------------------------------------------------------------------------------

/// A packet whose SE0 lasts exactly `se0` ps.
fn eop_run(sp: Speed, se0: Ps) -> Vec<Rule> {
    let mut w = wire(sp);
    let p = Packet::Sof { frame: 3 };
    let wave = encode(sp, 100 * US, &p.to_bytes(), true, &TxOpts::default());
    let n = wave.edges.len();
    for (i, (t, st)) in wave.edges.iter().enumerate() {
        let t = if i == n - 1 { wave.edges[n - 2].0 + se0 } else { *t };
        w.chk.line(t, *st, H);
    }
    verdict(w).0
}

#[test]
fn se0_of_the_eop_is_160_to_175_ns_at_fs_and_1_25_to_1_5_us_at_ls() {
    // the checker lets the SE0 be 1 ps short or long for the rounding of the ps time base
    for (sp, lo, hi) in [(Speed::Fs, 160_000, 175_000), (Speed::Ls, 1_250_000, 1_500_000)] {
        assert!(eop_run(sp, lo - 1).is_empty(), "{sp:?} lo - 1");
        assert!(eop_run(sp, hi + 1).is_empty(), "{sp:?} hi + 1");
        assert_eq!(eop_run(sp, lo - 2), vec![Rule::FsEop], "{sp:?} lo - 2");
        assert_eq!(eop_run(sp, hi + 2), vec![Rule::FsEop], "{sp:?} hi + 2");
    }
}

// ---- requests and descriptors ------------------------------------------------------------------------------------------

struct T {
    w: Wire,
    hs: bool,
}

impl T {
    fn new(sp: Speed) -> T {
        T { w: wire(sp), hs: sp == Speed::Hs }
    }
    fn hg(&self) -> f64 {
        if self.hs { 100.0 } else { 4.0 }
    }
    fn rg(&self) -> f64 {
        if self.hs { 24.0 } else { 4.0 }
    }
    fn setup(&mut self, s: Setup, h: Pid) {
        self.w.send(H, &Packet::token(Pid::Setup, ADDR, 0), self.hg());
        self.w.send(H, &Packet::data(Pid::Data0, &s.bytes()), self.hg());
        self.w.send(D, &Packet::Handshake(h), self.rg());
    }
    fn ctl_read(&mut self, s: Setup, resp: &[u8], mps: usize) {
        self.setup(s, Pid::Ack);
        let mut bit = true;
        let mut chunks: Vec<&[u8]> = resp.chunks(mps).collect();
        if resp.len().is_multiple_of(mps) {
            chunks.push(&[]);
        }
        for c in chunks {
            self.w.send(H, &Packet::token(Pid::In, ADDR, 0), self.hg());
            self.w.send(D, &Packet::data(if bit { Pid::Data1 } else { Pid::Data0 }, c), self.rg());
            self.w.send(H, &Packet::Handshake(Pid::Ack), self.rg());
            bit = !bit;
        }
        self.w.send(H, &Packet::token(Pid::Out, ADDR, 0), self.hg());
        self.w.send(H, &Packet::data(Pid::Data1, &[]), self.hg());
        self.w.send(D, &Packet::Handshake(Pid::Ack), self.rg());
    }
}

#[test]
fn set_address_value_is_at_most_127() {
    let run = |v: u16, idx: u16, len: u16| {
        let mut t = T::new(Speed::Fs);
        t.setup(Setup::new(0, 5, v, idx, len), Pid::Ack);
        verdict(t.w).0
    };
    assert!(run(127, 0, 0).is_empty());
    assert_eq!(run(128, 0, 0), vec![Rule::SetAddressStatus]);
    assert_eq!(run(7, 1, 0), vec![Rule::SetAddressStatus], "wIndex");
    // (with a data stage the missing status stage is not under test: only the rule)
    assert!(run(7, 0, 1).contains(&Rule::SetAddressStatus), "wLength");
}

fn dev_read(sp: Speed, edit: impl Fn(&mut Vec<u8>), wlen: u16, hs_desc: bool) -> Vec<Rule> {
    let mut d = Descriptors::bulk_loopback(64, hs_desc).device();
    edit(&mut d);
    let n = d.len().min(usize::from(wlen));
    let mut t = T::new(sp);
    t.ctl_read(Setup::get_descriptor(dtype::DEVICE, 0, wlen), &d[..n], 8);
    verdict(t.w).0
}

#[test]
fn device_descriptor_limits() {
    let bad = vec![Rule::DeviceDescriptor];
    for mps in [8, 16, 32, 64] {
        assert!(dev_read(Speed::Fs, |d| d[7] = mps, 18, false).is_empty(), "bMaxPacketSize0 {mps}");
    }
    for mps in [0, 7, 9, 15, 17, 31, 33, 63, 65] {
        assert_eq!(dev_read(Speed::Fs, |d| d[7] = mps, 18, false), bad, "bMaxPacketSize0 {mps}");
    }
    assert_eq!(dev_read(Speed::Hs, |d| d[7] = 8, 18, true), bad, "high speed needs 64");
    assert!(dev_read(Speed::Hs, |d| d[7] = 64, 18, true).is_empty());
    // judged from the first eight bytes; seven bytes are too few to judge (and must not be indexed)
    assert_eq!(dev_read(Speed::Fs, |d| d[7] = 9, 8, false), bad);
    assert!(dev_read(Speed::Fs, |d| d[7] = 9, 7, false).is_empty());
    assert_eq!(dev_read(Speed::Fs, |d| d[0] = 17, 18, false), bad, "bLength");
    assert_eq!(dev_read(Speed::Fs, |d| d[1] = 2, 18, false), bad, "bDescriptorType");
    // a read of up to 64 bytes returns more than the 18 bytes of the descriptor
    assert_eq!(dev_read(Speed::Fs, |d| d.push(0), 19, false), bad, "19 bytes");
    assert!(dev_read(Speed::Fs, |_| (), 17, false).is_empty(), "a short read of the descriptor");
}

fn cfg_read(edit: impl Fn(&mut Vec<u8>), wlen: u16, sp: Speed) -> Vec<Rule> {
    let mut c = Descriptors::bulk_loopback(if sp == Speed::Hs { 512 } else { 64 }, sp == Speed::Hs).configuration();
    edit(&mut c);
    let n = c.len().min(usize::from(wlen));
    let mut t = T::new(sp);
    t.ctl_read(Setup::get_descriptor(dtype::CONFIGURATION, 0, wlen), &c[..n], 8);
    verdict(t.w).0
}

#[test]
fn configuration_descriptor_limits() {
    let bad = vec![Rule::ConfigTotalLength];
    // bLength / bDescriptorType are judged from nine bytes; an eight byte read is too short
    assert_eq!(cfg_read(|c| c[0] = 8, 9, Speed::Fs), bad);
    assert!(cfg_read(|c| c[0] = 8, 8, Speed::Fs).is_empty());
    assert_eq!(cfg_read(|c| c[1] = 3, 9, Speed::Fs), bad);
    assert_eq!(cfg_read(|c| c[0] = 8, 255, Speed::Fs), bad);
    // bmAttributes: D7 set, D4..0 clear
    for a in [0x80, 0xA0, 0xC0, 0xE0] {
        assert!(cfg_read(|c| c[7] = a, 255, Speed::Fs).is_empty(), "bmAttributes {a:#x}");
    }
    for a in [0x00, 0x01, 0x40, 0x81, 0x90, 0xC1, 0xFF] {
        assert_eq!(cfg_read(|c| c[7] = a, 255, Speed::Fs), bad, "bmAttributes {a:#x}");
    }
    // wTotalLength and the descriptor walk
    assert_eq!(cfg_read(|c| c[2] += 1, 255, Speed::Fs), bad, "wTotalLength too long");
    assert_eq!(cfg_read(|c| c[9] = 1, 255, Speed::Fs), bad, "a descriptor of length 1");
    assert_eq!(cfg_read(|c| c[9] = 0, 255, Speed::Fs), bad, "a descriptor of length 0");
    assert!(cfg_read(|_| (), 255, Speed::Fs).is_empty());
    // a short read: wLength 12 of a longer set is fine when it carries wLength bytes
    assert!(cfg_read(|_| (), 12, Speed::Fs).is_empty());
}

/// A configuration with one endpoint descriptor `(attr, mps, interval)` in alternate setting `alt` read at `sp`.
fn ep_read(sp: Speed, ep: (u8, u16, u8), alt: u8) -> Vec<Rule> {
    let mut c = Descriptors::bulk_loopback(64, false).configuration();
    // interface descriptor at 9, first endpoint descriptor at 18
    c[9 + 3] = alt;
    c[18 + 3] = ep.0;
    c[18 + 4] = ep.1 as u8;
    c[18 + 5] = (ep.1 >> 8) as u8;
    c[18 + 6] = ep.2;
    let mut t = T::new(sp);
    t.ctl_read(Setup::get_descriptor(dtype::CONFIGURATION, 0, 255), &c, 8);
    verdict(t.w).0
}

const BULK: u8 = 2;
const ISO: u8 = 1;
const INT: u8 = 3;

#[test]
fn endpoint_descriptor_limits() {
    let bad = vec![Rule::EndpointDescriptor];
    let fs = Speed::Fs;
    let hs = Speed::Hs;
    // reserved attribute bits
    assert!(ep_read(fs, (BULK, 64, 0), 0).is_empty());
    for a in [BULK | 0x04, BULK | 0x08, BULK | 0x10, BULK | 0x20, BULK | 0x40, BULK | 0x80, INT | 0x04, INT | 0x20] {
        assert_eq!(ep_read(fs, (a, 64, 1), 0), bad, "bmAttributes {a:#x}");
    }
    // isochronous: usage type 11 reserved, synchronisation / usage bits otherwise allowed; bits 7..6 reserved
    assert!(ep_read(fs, (ISO | 0x04, 0, 1), 0).is_empty());
    assert!(ep_read(fs, (ISO | 0x20, 0, 1), 0).is_empty());
    assert!(ep_read(fs, (ISO | 0x0C, 0, 1), 0).is_empty());
    assert_eq!(ep_read(fs, (ISO | 0x30, 0, 1), 0), bad);
    assert_eq!(ep_read(fs, (ISO | 0x40, 0, 1), 0), bad);
    assert_eq!(ep_read(fs, (ISO | 0x80, 0, 1), 0), bad);
    // wMaxPacketSize: reserved bits 15..13
    assert_eq!(ep_read(fs, (BULK, 0x2040, 0), 0), bad);
    assert_eq!(ep_read(fs, (BULK, 0x4040, 0), 0), bad);
    assert_eq!(ep_read(fs, (BULK, 0x8040, 0), 0), bad);
    // additional transactions (Table 9-14): high-speed isochronous / interrupt only, 513..=1024 for one, 683..=1024 for two
    let m1 = |s: u16| (1 << 11) | (s & 0x7FF);
    let m2 = |s: u16| (2 << 11) | (s & 0x7FF);
    assert!(ep_read(hs, (INT, m1(513), 4), 0).is_empty());
    assert!(ep_read(hs, (INT, m1(1024), 4), 0).is_empty());
    assert!(ep_read(hs, (ISO, m1(1024), 4), 1).is_empty());
    assert_eq!(ep_read(hs, (INT, m1(512), 4), 0), bad);
    assert_eq!(ep_read(hs, (INT, m1(1025), 4), 0), bad, "1025 does not fit the 11-bit size field's range for a high-bandwidth endpoint");
    assert!(ep_read(hs, (INT, m2(683), 4), 0).is_empty());
    assert!(ep_read(hs, (INT, m2(1024), 4), 0).is_empty());
    assert_eq!(ep_read(hs, (INT, m2(682), 4), 0), bad);
    assert_eq!(ep_read(hs, (INT, m2(1025), 4), 0), bad, "two additional transactions end at 1024");
    assert_eq!(ep_read(hs, (INT, (3 << 11) | 1024, 4), 0), bad, "multiplier 3 is reserved");
    assert_eq!(ep_read(fs, (INT, m1(600), 4), 0), bad, "additional transactions at full speed");
    assert_eq!(ep_read(hs, (BULK, m1(600), 0), 0), bad, "additional transactions on a bulk endpoint");
    // bInterval
    assert_eq!(ep_read(hs, (ISO, 0, 0), 0), bad);
    assert!(ep_read(hs, (ISO, 0, 1), 0).is_empty());
    assert!(ep_read(hs, (ISO, 0, 16), 0).is_empty());
    assert_eq!(ep_read(hs, (ISO, 0, 17), 0), bad);
    assert_eq!(ep_read(fs, (ISO, 0, 0), 0), bad);
    assert!(ep_read(fs, (ISO, 0, 16), 0).is_empty());
    assert_eq!(ep_read(fs, (ISO, 0, 17), 0), bad);
    assert_eq!(ep_read(hs, (INT, 8, 0), 0), bad);
    assert!(ep_read(hs, (INT, 8, 1), 0).is_empty());
    assert!(ep_read(hs, (INT, 8, 16), 0).is_empty());
    assert_eq!(ep_read(hs, (INT, 8, 17), 0), bad);
    assert_eq!(ep_read(fs, (INT, 8, 0), 0), bad);
    assert!(ep_read(fs, (INT, 8, 1), 0).is_empty());
    assert!(ep_read(fs, (INT, 8, 255), 0).is_empty());
    // 5.6.3: no isochronous bandwidth in the default alternate setting
    assert_eq!(ep_read(fs, (ISO, 8, 1), 0), bad);
    assert!(ep_read(fs, (ISO, 8, 1), 1).is_empty());
    assert!(ep_read(fs, (ISO, 0, 1), 0).is_empty());
}

/// 7.1.11: the data rate tolerance is inclusive: a bit time exactly `tol` ppm off is clean, anything beyond is a DataRate violation.
#[test]
fn data_rate_tolerance_is_inclusive() {
    for sp in [Speed::Ls, Speed::Fs, Speed::Hs] {
        let bytes = Packet::Sof { frame: 3 }.to_bytes();
        let e = encode(sp, 0, &bytes, true, &TxOpts { rate_ppm: 400, ..Default::default() });
        let m = line::decode(sp, H, &e.edges, None).measured_bit_ps.unwrap();
        let ppm = (m / sp.bits_ps(1) as f64 - 1.0).abs() * 1e6;
        let run = |tol: f64| {
            let mut c = cfg(sp);
            c.rate_tol_ppm = Some(tol);
            let mut w = Wire::new(c);
            w.send_opts(H, &Packet::Sof { frame: 3 }, 100.0, &TxOpts { rate_ppm: 400, ..Default::default() });
            verdict(w).0
        };
        assert!(run(ppm).is_empty(), "{sp:?}: exactly at the tolerance ({ppm} ppm)");
        assert_eq!(run(ppm - 1.0), vec![Rule::DataRate], "{sp:?}: 1 ppm beyond the tolerance");
    }
}

/// A configuration set longer than 255 bytes: wTotalLength uses both bytes, and the descriptor walk covers the whole set.
#[test]
fn configuration_longer_than_255_bytes_is_judged_whole() {
    let grow = |breakage: bool| {
        move |c: &mut Vec<u8>| {
            // vendor-specific descriptors (type 0x24) of 100 bytes each, three of them: 300 bytes of padding, 336 in all
            let at = c.len();
            for i in 0..3 {
                let mut d = vec![0u8; 100];
                d[0] = 100;
                d[1] = 0x24;
                c.extend(d);
                if breakage && i == 1 {
                    let n = c.len() - 100;
                    c[n] = 1; // bLength 1: the chain cannot be walked
                }
            }
            let _ = at;
            let total = c.len() as u16;
            c[2] = total as u8;
            c[3] = (total >> 8) as u8;
        }
    };
    assert!(cfg_read(grow(false), 400, Speed::Fs).is_empty());
    assert_eq!(cfg_read(grow(true), 400, Speed::Fs), vec![Rule::ConfigTotalLength]);
    // read in two steps of the first 256 bytes only: wLength bounds the data stage, the set is not walked
    assert!(cfg_read(grow(false), 256, Speed::Fs).is_empty());
}
