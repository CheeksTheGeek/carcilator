// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! FC (flow control), IN (initialization) and PW (power state) rules: negative, at-limit and picosecond-exact tests.
mod common;
use common::*;
use hmc::chk::{C2H, ChkCfg, Checker, H2C, Pin};
use hmc::cmd;
use hmc::pkt::{Packet, Rev};
use hmc::timing_gen as tm;

fn chk() -> Checker {
    Checker::new(ChkCfg::new(Rev::V2_1))
}

fn tret(seq: u8, frp: u16, rtc: u8) -> Packet {
    let mut p = Packet::new(Rev::V2_1, cmd::TRET);
    p.set_seq(seq);
    p.set_frp(frp);
    p.set_rtc(rtc);
    p.seal();
    p
}

fn feed(c: &mut Checker, d: usize, mut t: u64, p: &Packet) -> u64 {
    for f in p.to_flits() {
        c.beat(t, d, 3, f);
        t += CLK;
    }
    t
}

/// Training of one direction on the beat grid: (PRBS) NULLs, TS1, then `n` NULL FLITs after TS1. Returns the next free time.
fn train_dir(c: &mut Checker, d: usize, n: u32) -> u64 {
    let mut t = 0;
    if d == C2H {
        for _ in 0..3 {
            c.beat(t, d, 1, 0);
            t += CLK;
        }
    }
    for _ in 0..3 {
        c.beat(t, d, 3, 0);
        t += CLK;
    }
    for _ in 0..3 {
        c.beat(t, d, 2, 0);
        t += CLK;
    }
    for _ in 0..n {
        c.beat(t, d, 3, 0);
        t += CLK;
    }
    t
}

// ---------------------------------------------------------------- FC1
#[test]
fn fc1_negative_more_flits_than_tokens() {
    // the cube announces 8 tokens, the host (its token counter forced) sends a 9-FLIT write
    let mut s = Sim::with_cfg(Rev::V2_1, 4, 400, |h, c| {
        h.sizes = vec![128];
        h.atomics = false;
        h.mode = false;
        c.link.rx_tokens = 8;
    });
    s.train();
    s.host.link.tokens += 10_000;
    s.run_to_violation(6000, 50);
    assert_eq!(s.ids(), ["HMC-FC1"], "{}", s.dump());
    let tails: Vec<u64> = s.packets(H2C).iter().map(|x| x.1).collect();
    assert!(tails.contains(&s.chk.violations[0].t), "reported at a tail beat");
}

#[test]
fn fc1_at_limit_the_smallest_input_buffer_for_a_256_byte_response_is_legal() {
    // a cube buffer of 17 FLITs holds exactly one 256-byte write; the host consumes exactly the tokens it was granted
    let mut s = Sim::with_cfg(Rev::V2_1, 4, 150, |h, c| {
        h.sizes = vec![256];
        c.link.rx_tokens = 17;
        h.window = 8;
    });
    s.train();
    s.run_until_done(200_000);
    assert!(s.ids().is_empty(), "{}", s.dump());
    assert!(s.host.done());
}

// ---------------------------------------------------------------- FC2
fn fc2_stream(third: u8) -> Checker {
    let mut c = chk();
    let t = train_dir(&mut c, C2H, 40);
    let t = feed(&mut c, C2H, t, &tret(1, 1, 7));
    let t = feed(&mut c, C2H, t, &tret(2, 2, 7));
    feed(&mut c, C2H, t, &tret(3, 3, third));
    c
}

#[test]
fn fc2_limit_tokens_returned_up_to_the_buffer_size_are_legal_one_more_is_not() {
    // the host's buffer is 128 FLITs: 64 + 64 = 128 is legal, one more token is FC2
    let ok = fc2_stream(0);
    assert!(ok.violations.is_empty(), "{:?}", ok.violations);
    let bad = fc2_stream(1);
    assert_eq!(bad.ids(), ["HMC-FC2"]);
    // the third TRET is the 40 + 3 + 3 + 3 beats + ... the report is at its beat
    let t3 = 3 * CLK * 3 + 40 * CLK + 2 * CLK;
    assert_eq!(bad.violations[0].t, t3);
}

#[test]
fn fc2_negative_through_the_link_end() {
    let mut s = Sim::new(Rev::V2_1, 4, 60);
    s.train();
    s.host.link.release(500);
    s.run_to_violation(3000, 50);
    assert_eq!(s.ids(), ["HMC-FC2"], "{}", s.dump());
}

// ---------------------------------------------------------------- FC3
#[test]
fn fc3_negative_too_few_and_too_many_tokens() {
    for (tokens, name) in [(10u32, "below"), (1100, "above")] {
        let mut s = Sim::with_cfg(Rev::V2_1, 4, 60, move |h, _| h.link.rx_tokens = tokens);
        s.train();
        s.run_to_violation(3000, 50);
        assert_eq!(s.ids(), ["HMC-FC3"], "{name}: {}", s.dump());
    }
}

#[test]
fn fc3_one_token_beyond_each_limit_is_reported_14_and_1024() {
    // the lower limit is max response FLITs + 6 = 15 and the upper one 1023 (Initialization, FC3): one token outside each is reported
    for (tokens, name) in [(14u32, "one below"), (1024, "one above")] {
        let mut s = Sim::with_cfg(Rev::V2_1, 4, 60, move |h, _| h.link.rx_tokens = tokens);
        s.train();
        s.run_to_violation(3000, 50);
        assert_eq!(s.ids(), ["HMC-FC3"], "{name}: {}", s.dump());
    }
}

#[test]
fn fc3_at_limit_15_and_1023_tokens_are_legal() {
    for tokens in [15u32, 1023] {
        let mut s = Sim::with_cfg(Rev::V2_1, 4, 100, move |h, _| {
            h.link.rx_tokens = tokens;
            h.sizes = vec![16, 64, 128];
        });
        s.train();
        s.run_until_done(100_000);
        assert!(s.ids().is_empty(), "{tokens}: {}", s.dump());
    }
}

// ---------------------------------------------------------------- IN1 .. IN4
#[test]
fn in1_limit_and_negative_32_null_flits_before_the_first_packet() {
    for (n, ok) in [(32u32, true), (31, false), (40, true)] {
        let mut c = chk();
        let t = train_dir(&mut c, H2C, n);
        let end = feed(&mut c, H2C, t, &tret(1, 1, 0));
        // a second packet does not repeat the report
        feed(&mut c, H2C, end, &tret(2, 2, 0));
        if ok {
            assert!(c.violations.is_empty(), "n={n}: {:?}", c.violations);
        } else {
            assert_eq!(c.ids(), ["HMC-IN1"], "n={n}");
            assert_eq!(c.violations.len(), 1, "n={n}: {:?}", c.violations);
            assert_eq!(c.violations[0].t, end - CLK);
        }
    }
}

#[test]
fn in2_negative_the_first_packet_of_the_cube_is_not_a_tret() {
    let mut c = chk();
    let t = train_dir(&mut c, C2H, 40);
    let mut p = Packet::new(Rev::V2_1, cmd::WR_RS);
    p.set_cub(1);
    p.set_seq(1);
    p.set_frp(1);
    p.seal();
    feed(&mut c, C2H, t, &p);
    assert!(c.ids().contains(&"HMC-IN2"), "{:?}", c.violations);
    let mut c = chk();
    let t = train_dir(&mut c, C2H, 40);
    feed(&mut c, C2H, t, &tret(1, 1, 0));
    assert!(c.violations.is_empty());
}

#[test]
fn in3_negative_training_order() {
    // TS1 before any NULL FLIT
    let mut c = chk();
    c.beat(0, C2H, 1, 0);
    c.beat(CLK, C2H, 2, 0);
    assert_eq!(c.ids(), ["HMC-IN3"]);
    assert_eq!(c.violations[0].t, CLK);
    // PRBS after NULL FLITs
    let mut c = chk();
    c.beat(0, C2H, 3, 0);
    c.beat(CLK, C2H, 1, 0);
    assert_eq!(c.ids(), ["HMC-IN3"]);
    // a packet before the training finished
    let mut c = chk();
    c.beat(0, H2C, 3, 0);
    feed(&mut c, H2C, CLK, &tret(1, 1, 0));
    assert!(c.ids().contains(&"HMC-IN3"), "{:?}", c.violations);
    // at limit: PRBS, NULL, TS1, NULL
    let mut c = chk();
    train_dir(&mut c, C2H, 40);
    assert!(c.violations.is_empty());
}

fn in4_run(host: (u64, u64, u64), cube: (u64, u64, u64)) -> Checker {
    // host: NULL @h0, TS1 @h1, NULL @h2 ; cube: NULL @c0 (after PRBS), TS1 @c1, NULL @c2
    let mut c = chk();
    c.beat(host.0, H2C, 3, 0);
    c.beat(cube.0 - 1, C2H, 1, 0);
    c.beat(cube.0, C2H, 3, 0);
    c.beat(host.1, H2C, 2, 0);
    c.beat(cube.1, C2H, 2, 0);
    c.beat(host.2, H2C, 3, 0);
    c.beat(cube.2, C2H, 3, 0);
    c
}

#[test]
fn in4_limits_and_picoseconds_of_tresp1_tresp2_tresp3() {
    let (t1, t2, t3) = (tm::TRESP1_MAX, tm::TRESP2_MAX, tm::TRESP3_MAX);
    let (h0, h1, h2) = (1_000, 2_000_000_000, 3_000_000_000);
    // tRESP1: the cube's NULL FLITs at most 1 ms after the host's
    assert!(in4_run((h0, h1, h2), (h0 + t1, h1 + 1000, h2 + 20_000)).violations.is_empty());
    let c = in4_run((h0, h1, h2), (h0 + t1 + 1, h1 + 1000, h2 + 20_000));
    assert_eq!(c.ids(), ["HMC-IN4"]);
    assert_eq!(c.violations[0].t, h0 + t1 + 1);
    // tRESP2: the cube's TS1 at most 4 us after the host's
    assert!(in4_run((h0, h1, h2), (h0 + 100, h1 + t2, h2 + 20_000)).violations.is_empty());
    let c = in4_run((h0, h1, h2), (h0 + 100, h1 + t2 + 1, h2 + 20_000));
    assert_eq!(c.ids(), ["HMC-IN4"]);
    assert_eq!(c.violations[0].t, h1 + t2 + 1);
    // tRESP3: the cube's NULL FLITs after TS1 between 10 ns and 200 ns after the host's
    for (lag, ok) in [(tm::TRESP3_MIN, true), (tm::TRESP3_MIN - 1, false), (t3, true), (t3 + 1, false)] {
        let c = in4_run((h0, h1, h2), (h0 + 100, h1 + 1000, h2 + lag));
        if ok {
            assert!(c.violations.is_empty(), "lag {lag}: {:?}", c.violations);
        } else {
            assert_eq!(c.ids(), ["HMC-IN4"], "lag {lag}");
            assert_eq!(c.violations[0].t, h2 + lag);
        }
    }
}

// ---------------------------------------------------------------- PW
#[test]
fn pw1_limit_and_picosecond_txps_follows_rxps_within_tpst() {
    for (lag, ok) in [(tm::TPST_MAX, true), (tm::TPST_MAX + 1, false), (0, true)] {
        let mut c = chk();
        c.pin(1_000_000, Pin::Rxps, false);
        c.pin(1_000_000 + lag, Pin::Txps, false);
        if ok {
            assert!(c.violations.is_empty(), "lag {lag}: {:?}", c.violations);
        } else {
            assert_eq!(c.ids(), ["HMC-PW1"]);
            assert_eq!(c.violations[0].t, 1_000_000 + lag);
        }
    }
    // never following: reported at the next event after the deadline
    let mut c = chk();
    c.pin(1_000_000, Pin::Rxps, false);
    c.finish(1_000_000 + tm::TPST_MAX + 5);
    assert_eq!(c.ids(), ["HMC-PW1"]);
}

#[test]
fn pw2_limit_and_picosecond_the_reset_pulse() {
    for (w, ok) in [(tm::TRST_MIN, true), (tm::TRST_MIN - 1, false)] {
        let mut c = chk();
        c.pin(5_000_000, Pin::Rst, false);
        c.pin(5_000_000 + w, Pin::Rst, true);
        if ok {
            assert!(c.violations.is_empty());
        } else {
            assert_eq!(c.ids(), ["HMC-PW2"]);
            assert_eq!(c.violations[0].t, 5_000_000 + w);
        }
    }
}

#[test]
fn pw3_limit_and_picosecond_rxps_setup_before_the_reset_rises() {
    for (d, ok) in [(tm::TIS_MIN, true), (tm::TIS_MIN - 1, false)] {
        let mut c = chk();
        c.pin(1_000_000, Pin::Rst, false);
        c.pin(2_000_000, Pin::Rxps, false);
        c.pin(2_000_000 + 5, Pin::Rxps, true);
        c.pin(2_000_000 + 5 + d, Pin::Rst, true);
        let ids = c.ids();
        // the short LxRXPS pulse (5 ps) is a PW4 matter of its own: judge only PW3
        let pw3 = c.violations.iter().filter(|v| v.rule.id() == "HMC-PW3").count();
        assert_eq!(pw3, if ok { 0 } else { 1 }, "{ids:?}");
        if !ok {
            let v = c.violations.iter().find(|v| v.rule.id() == "HMC-PW3").unwrap();
            assert_eq!(v.t, 2_000_000 + 5 + d);
        }
    }
}

#[test]
fn pw4_pw5_the_rxps_low_pulse_classes() {
    // (width, expected ids): below tLRP min is no pulse, 100 ns .. 250 ns is a retraining pulse, longer is sleep and needs tSREF
    for (w, want) in [
        (tm::TLRP_MIN - 1, vec!["HMC-PW4"]),
        (tm::TLRP_MIN, vec![]),
        (tm::TLRP_MAX, vec![]),
        (tm::TLRP_MAX + 1, vec!["HMC-PW5"]),
        (tm::TSREF_MIN - 1, vec!["HMC-PW5"]),
        (tm::TSREF_MIN, vec![]),
    ] {
        let mut c = chk();
        c.pin(10_000_000, Pin::Rxps, false);
        c.pin(10_000_000 + 1, Pin::Txps, false);
        c.pin(10_000_000 + w, Pin::Rxps, true);
        c.pin(10_000_000 + w + 1, Pin::Txps, true);
        // the cube's PRBS after wake (PW8) and nothing else
        c.beat(10_000_000 + w + 1000, C2H, 1, 0);
        assert_eq!(c.ids(), want, "width {w}");
        if let Some(v) = c.violations.first() {
            assert_eq!(v.t, 10_000_000 + w, "reported at the rising edge");
        }
    }
}

#[test]
fn pw6_limit_and_picosecond_the_cube_stops_within_tsme() {
    for (lag, ok) in [(tm::TSME_MAX, true), (tm::TSME_MAX + 1, false)] {
        let mut c = chk();
        c.pin(1_000_000, Pin::Txps, false);
        c.beat(1_000_000 + lag, C2H, 3, 0);
        if ok {
            assert!(c.violations.iter().all(|v| v.rule.id() != "HMC-PW6"));
        } else {
            assert!(c.violations.iter().any(|v| v.rule.id() == "HMC-PW6" && v.t == 1_000_000 + lag), "{:?}", c.violations);
        }
    }
    // an idle (pulled) beat after tSME is fine
    let mut c = chk();
    c.pin(1_000_000, Pin::Txps, false);
    c.beat(1_000_000 + tm::TSME_MAX + 1000, C2H, 0, 0);
    assert!(c.violations.iter().all(|v| v.rule.id() != "HMC-PW6"));
}

#[test]
fn pw7_limit_and_picosecond_rxps_stays_high_for_top() {
    for (h, ok) in [(tm::TOP_MIN, true), (tm::TOP_MIN - 1, false)] {
        let mut c = chk();
        let a = 10_000_000;
        c.pin(a, Pin::Rxps, false);
        c.pin(a + tm::TLRP_MIN, Pin::Rxps, true);
        c.pin(a + tm::TLRP_MIN + h, Pin::Rxps, false);
        let n = c.violations.iter().filter(|v| v.rule.id() == "HMC-PW7").count();
        assert_eq!(n, if ok { 0 } else { 1 });
        if !ok {
            assert_eq!(c.violations.iter().find(|v| v.rule.id() == "HMC-PW7").unwrap().t, a + tm::TLRP_MIN + h);
        }
    }
}

#[test]
fn pw8_limit_and_picosecond_prbs_within_ttxd_after_txps_rises() {
    for (lag, ok) in [(tm::TTXD_MAX, true), (tm::TTXD_MAX + 1, false)] {
        let mut c = chk();
        c.pin(1_000_000, Pin::Txps, false);
        c.pin(2_000_000, Pin::Txps, true);
        c.beat(2_000_000 + lag, C2H, 1, 0);
        let n = c.violations.iter().filter(|v| v.rule.id() == "HMC-PW8").count();
        assert_eq!(n, if ok { 0 } else { 1 }, "lag {lag}: {:?}", c.violations);
        if !ok {
            assert_eq!(c.violations[0].t, 2_000_000 + lag);
        }
    }
}

// ---------------------------------------------------------------- flow control at the beat grid (mutation triage, hmc5): open loop, first request, upper credit limit
/// A trained link (the Sim's training sequence) with NULL FLITs in both directions and the cube's first packet, a TRET with `cube_rtc` tokens. Returns the checker and the
/// next free time of the host direction and of the cube direction.
fn both(open_loop: bool, rx_cap: [u32; 2], cube_rtc: u8) -> (Checker, u64, u64) {
    let mut s = Sim::new(Rev::V2_1, 1, 0);
    s.train();
    s.chk.cfg.open_loop = open_loop;
    s.chk.cfg.rx_cap = rx_cap;
    let mut t = s.t();
    for _ in 0..40 {
        s.chk.beat(t, H2C, 3, 0);
        s.chk.beat(t, C2H, 3, 0);
        t += CLK;
    }
    let tc = feed(&mut s.chk, C2H, t, &tret(1, 1, cube_rtc));
    (s.chk, t, tc)
}

fn rd16(seq: u8, frp: u16) -> Packet {
    let mut p = Packet::new(Rev::V2_1, cmd::by_name("RD16").code);
    p.set_cub(1);
    p.set_tag(seq as u16);
    p.set_seq(seq);
    p.set_frp(frp);
    p.seal();
    p
}

fn error_response(seq: u8, frp: u16, cub: u8) -> Packet {
    let mut p = Packet::new(Rev::V2_1, cmd::ERROR);
    p.set_cub(cub);
    p.set_tag(1);
    p.set_seq(seq);
    p.set_frp(frp);
    p.seal();
    p
}

#[test]
fn fc2_open_loop_exempts_only_the_hosts_token_returns() {
    // the host returns 64 + 64 + 1 tokens (RTC codes 7, 7, 1, Table 16) for the cube's responses against a buffer of 128 FLITs
    for (open, d, want) in [(false, H2C, true), (true, H2C, false), (true, C2H, true)] {
        let (mut c, mut th, mut tc) = both(open, [128, 128], 0);
        for (i, r) in [7u8, 7, 1].into_iter().enumerate() {
            if d == H2C {
                th = feed(&mut c, H2C, th, &tret(i as u8 + 1, i as u16 + 1, r));
            } else {
                tc = feed(&mut c, C2H, tc, &tret(i as u8 + 2, i as u16 + 2, r));
            }
        }
        assert_eq!(c.ids() == ["HMC-FC2"], want, "open_loop {open} direction {d}: {:?}", c.violations);
        assert!(want || c.violations.is_empty(), "{:?}", c.violations);
    }
}

#[test]
fn fc3_the_first_request_is_judged_once_at_its_own_beat() {
    // the host has returned 14 tokens (one below the 9 + 6 = 15 needed) when its first request arrives; a second request is not judged again
    for (codes, bad) in [(&[4u8, 3, 2][..], true), (&[4, 3, 2, 1][..], false)] {
        let rtc = codes.len();
        let (mut c, mut th, _) = both(false, [128, 128], 100);
        for (i, code) in codes.iter().enumerate() {
            th = feed(&mut c, H2C, th, &tret(i as u8 + 1, i as u16 + 1, *code));
        }
        let t1 = th;
        th = feed(&mut c, H2C, th, &rd16(rtc as u8 + 1, rtc as u16 + 1));
        feed(&mut c, H2C, th, &rd16(rtc as u8 + 2, rtc as u16 + 2));
        let fc3: Vec<u64> = c.violations.iter().filter(|v| v.rule.id() == "HMC-FC3").map(|v| v.t).collect();
        assert_eq!(fc3, if bad { vec![t1] } else { vec![] }, "rtc {rtc}: {:?}", c.violations);
    }
}

#[test]
fn fc3_upper_limit_1023_tokens_is_judged_on_the_hosts_packets_to_the_beat() {
    // 15 x 64 = 960 tokens returned (legal), the 16th TRET makes 1024 > 1023; the cube's buffer is large so FC2 stays silent
    let (mut c, mut th, _) = both(false, [128, 4000], 0);
    let mut at = vec![];
    for i in 0..16u8 {
        at.push(th);
        th = feed(&mut c, H2C, th, &tret((i + 1) & 7, i as u16 + 1, 7));
    }
    let fc3: Vec<u64> = c.violations.iter().filter(|v| v.rule.id() == "HMC-FC3").map(|v| v.t).collect();
    assert_eq!(fc3, vec![at[15]], "{:?}", c.violations);
    assert_eq!(c.ids(), ["HMC-FC3"]);
}

#[test]
fn fc1_open_loop_exempts_only_the_cubes_responses() {
    // the cube sends an unsolicited ERROR response the host never granted tokens for
    for open in [false, true] {
        let (mut c, _, tc) = both(open, [128, 128], 0);
        feed(&mut c, C2H, tc, &error_response(2, 2, 1));
        if open {
            assert!(c.violations.is_empty(), "{:?}", c.violations);
        } else {
            assert_eq!(c.ids(), ["HMC-FC1"], "{:?}", c.violations);
        }
    }
    // the host's requests are never exempt: a request without any token is FC1 in an open loop link too
    let (mut c, th, _) = both(true, [128, 128], 0);
    feed(&mut c, H2C, th, &rd16(1, 1));
    assert!(c.ids().contains(&"HMC-FC1"), "{:?}", c.violations);
}

#[test]
fn pk6_an_error_response_of_another_cube_is_reported() {
    let (mut c, _, tc) = both(true, [128, 128], 0);
    feed(&mut c, C2H, tc, &error_response(2, 2, 2));
    assert_eq!(c.ids(), ["HMC-PK6"], "{:?}", c.violations);
}
