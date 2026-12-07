// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Rule forms that need a link state of their own (the catalogue-wide one-negative-per-rule test is `negatives.rs`): Warm Reset out of a low power state, where the upstream
//! port first answers the LFPS as an exit handshake (USB3 6.9.2 note) and only later declares the detection of the Warm Reset (6.9.3, Figure 6-34).

mod common;

use common::*;
use usb3::hdr::*;

fn dev_lgo_u1(w: &mut W) {
    w.lc(1, Lc::GoU1);
    w.flush();
    w.lc(0, Lc::Lau);
    w.flush();
    w.fill = [false; 2];
    w.lc(1, Lc::Lpma);
    w.flush();
}

/// SET_FEATURE(U1_ENABLE) (device recipient, selector 48) from the host.
fn enable_u1(w: &mut W) {
    let s = w.dp(0, Dph { setup: true, addr: 1, ep: 0, seq: 0, len: 8, ..Default::default() }, &[0x00, 3, 48, 0, 0, 0, 0, 0]);
    w.ack(0, s);
    w.flush();
}

/// Scaled limits (defined here, as in `negatives.rs`): Warm Reset class 100,000 ticks, tReset 200,000..300,000, tResetDelay 110,000..130,000; the handshake answer lasts 40,000 ticks (the 80 us minimum of an exit burst).
fn warm_in_ux(go: Lc, answer_at: u64, echo_at: Option<u64>, reset_len: u64) -> W {
    let mut w = W::new();
    w.c.cfg.warm_class = 100_000;
    w.c.cfg.treset = (200_000, 300_000);
    w.c.cfg.treset_delay = (110_000, 130_000);
    w.to_u0();
    w.lc(0, go);
    w.flush();
    w.lc(1, Lc::Lau);
    w.flush();
    w.fill = [false; 2];
    w.lc(0, Lc::Lpma);
    w.flush();
    w.run(3000);
    w.force_lfps[0] = true;
    for i in 0..reset_len {
        if i == answer_at || Some(i) == echo_at {
            w.force_lfps[1] = true;
        }
        if i == answer_at + 40_000 {
            w.force_lfps[1] = false;
        }
        w.run(1);
    }
    w.force_lfps[0] = false;
    w.run(2);
    w.force_lfps[1] = false;
    w.run(10);
    w
}

fn ids(mut w: W) -> Vec<&'static str> {
    let r = w.end();
    if !r.is_empty() {
        w.show();
    }
    r
}

#[test]
fn warm_reset_out_of_u1_is_clean_when_the_handshake_response_precedes_the_echo() {
    assert_eq!(ids(warm_in_ux(Lc::GoU1, 100, Some(120_000), 250_000)), Vec::<&str>::new());
}

#[test]
fn warm_reset_out_of_u3_is_clean_when_the_handshake_response_precedes_the_echo() {
    assert_eq!(ids(warm_in_ux(Lc::GoU3, 100, Some(120_000), 250_000)), Vec::<&str>::new());
}

#[test]
fn warm_reset_out_of_u3_without_the_echo_is_p11_only() {
    // the handshake response is not the declaration of the Warm Reset detection
    assert_eq!(ids(warm_in_ux(Lc::GoU3, 100, None, 250_000)), vec!["U3-P11"]);
}

#[test]
fn warm_reset_out_of_u1_with_a_late_echo_is_p11_only() {
    assert_eq!(ids(warm_in_ux(Lc::GoU1, 100, Some(170_000), 250_000)), vec!["U3-P11"]);
}

#[test]
fn device_lgo_u1_after_u1_enable_is_clean() {
    let mut w = W::new();
    w.to_u0();
    enable_u1(&mut w);
    dev_lgo_u1(&mut w);
    assert_eq!(ids(w), Vec::<&str>::new());
}

#[test]
fn device_lgo_u1_after_u1_enable_and_a_reset_is_p12_only() {
    // the enable is lost over a reset (here: the link trains again from Polling): "since the last reset" of the rule text
    let mut w = W::new();
    w.to_u0();
    enable_u1(&mut w);
    w.fill = [false; 2];
    w.flush();
    w.run(100);
    w.to_u0();
    dev_lgo_u1(&mut w);
    assert_eq!(ids(w), vec!["U3-P12"]);
}

#[test]
fn device_lgo_u2_with_only_u1_enabled_is_p12_only() {
    let mut w = W::new();
    w.to_u0();
    enable_u1(&mut w);
    w.lc(1, Lc::GoU2);
    w.flush();
    w.lc(0, Lc::Lau);
    w.flush();
    w.fill = [false; 2];
    w.lc(1, Lc::Lpma);
    w.flush();
    assert_eq!(ids(w), vec!["U3-P12"]);
}

#[test]
fn a_warm_reset_in_the_first_microseconds_of_u1_does_not_trip_the_minimum_residency() {
    // the upstream port's handshake response to a Warm Reset begins less than 3 us after the LPMA: an answer, not an exit initiation (6.9.3)
    let mut w = W::new();
    w.c.cfg.warm_class = 100_000;
    w.c.cfg.treset = (200_000, 300_000);
    w.c.cfg.treset_delay = (110_000, 130_000);
    w.to_u0();
    dev_lgo_u1_host(&mut w);
    w.run(100);
    w.force_lfps[0] = true;
    for i in 0..250_000u64 {
        if i == 100 || i == 120_000 {
            w.force_lfps[1] = true;
        }
        if i == 100 + 40_000 {
            w.force_lfps[1] = false;
        }
        w.run(1);
    }
    w.force_lfps[0] = false;
    w.run(2);
    w.force_lfps[1] = false;
    w.run(10);
    assert_eq!(ids(w), Vec::<&str>::new());
}

fn dev_lgo_u1_host(w: &mut W) {
    w.lc(0, Lc::GoU1);
    w.flush();
    w.lc(1, Lc::Lau);
    w.flush();
    w.fill = [false; 2];
    w.lc(0, Lc::Lpma);
    w.flush();
}
