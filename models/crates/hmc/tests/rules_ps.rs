// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! PS (link power state sequencing) rules and the Table 101 flow command codes: negative, at-limit and picosecond-exact tests.
//!
//! PS1 quiesce before sleep (HMC 2.1 Power State Management: "all link traffic must be quiesced such that all requests have received a response or tQUIESCE has passed
//! since the last request"; tQUIESCE is named and not valued: defined here, 10 us), PS2 no request packet while LxRXPS is low (Figure 11 note 4), PS3 down mode at
//! initialization (a link whose LxRXPS is LOW when P_RST_N rises transmits nothing until LxRXPS rises, Table 8).
mod common;
use common::*;
use hmc::chk::{C2H, ChkCfg, Checker, H2C, Pin, TQUIESCE_PS};
use hmc::cmd;
use hmc::pkt::{Packet, Rev};
use hmc::timing_gen as tm;

fn tret(seq: u8, frp: u16, rtc: u8) -> Packet {
    let mut p = Packet::new(Rev::V2_1, cmd::TRET);
    p.set_seq(seq);
    p.set_frp(frp);
    p.set_rtc(rtc);
    p.seal();
    p
}

fn request(name: &str, seq: u8, frp: u16, tag: u16) -> Packet {
    let mut p = Packet::new(Rev::V2_1, cmd::by_name(name).code);
    p.set_cub(1);
    p.set_tag(tag);
    p.set_seq(seq);
    p.set_frp(frp);
    p.seal();
    p
}

fn response(seq: u8, frp: u16, tag: u16) -> Packet {
    let mut p = Packet::new(Rev::V2_1, cmd::WR_RS);
    p.set_cub(1);
    p.set_tag(tag);
    p.set_seq(seq);
    p.set_frp(frp);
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

/// A trained link with 40 NULL FLITs each way and the cube's first TRET (64 tokens); returns the checker and the next free times of the host and cube directions.
fn active() -> (Checker, u64, u64) {
    let mut s = Sim::new(Rev::V2_1, 1, 0);
    s.train();
    let mut t = s.t();
    for _ in 0..40 {
        s.chk.beat(t, H2C, 3, 0);
        s.chk.beat(t, C2H, 3, 0);
        t += CLK;
    }
    let tc = feed(&mut s.chk, C2H, t, &tret(1, 1, 7));
    // the host grants the cube's input buffer before its first request (FC3)
    let th = feed(&mut s.chk, H2C, tc + 2 * CLK, &tret(1, 1, 7));
    (s.chk, th, tc)
}

/// Sleep of width `w` starting at `tf` with the pins the cube follows (LxTXPS 1 ns behind LxRXPS) and the cube's PRBS after wake (PW8 satisfied).
fn sleep(c: &mut Checker, tf: u64, w: u64) {
    c.pin(tf, Pin::Rxps, false);
    c.pin(tf + 1000, Pin::Txps, false);
    c.beat(tf + 2000, C2H, 0, 0);
    c.pin(tf + w, Pin::Rxps, true);
    c.pin(tf + w + 1000, Pin::Txps, true);
    c.beat(tf + w + 2000, C2H, 1, 0);
}

const W_SLEEP: u64 = tm::TSREF_MIN;

#[test]
fn flow_command_codes_are_table_101_not_the_old_000011_000101_000111() {
    // HMC 2.1 Table 101 (CMD[5:0]): NULL 000000, PRET 000001, TRET 000010, IRTRY 000011; openHMC rx_crc_compare.v / rx_link.v / tx_link.v use the same codes
    assert_eq!((cmd::NULL, cmd::PRET, cmd::TRET, cmd::IRTRY), (0, 1, 2, 3));
    for (name, code) in [("NULL", 0u8), ("PRET", 1), ("TRET", 2), ("IRTRY", 3)] {
        assert_eq!(cmd::by_name(name).code, code);
        let p = Packet::new(Rev::V1_1, code);
        assert_eq!(p.to_flits()[0] as u64 & 0x3F, u64::from(code), "{name} on the wire, revision 1.1");
        let p = Packet::new(Rev::V2_1, code);
        assert_eq!(p.to_flits()[0] as u64 & 0x7F, u64::from(code), "{name} on the wire, revision 2.1");
    }
}

#[test]
fn ps1_negative_sleep_with_a_request_outstanding_is_caught_at_the_rising_edge() {
    let (mut c, th, tc) = active();
    let th = th.max(tc) + 4 * CLK;
    let tr = th + 10 * CLK;
    feed(&mut c, H2C, th, &request("WR16", 2, 3, 5));
    let _ = tr;
    let tf = th + 100 * CLK;
    sleep(&mut c, tf, W_SLEEP);
    assert_eq!(c.ids(), vec!["HMC-PS1"], "{:?}", c.violations);
    assert_eq!(c.violations[0].t, tf + W_SLEEP, "reported when the pulse proves to be a sleep");
}

#[test]
fn ps1_at_limit_a_quiet_time_of_tquiesce_makes_the_entry_legal_one_ps_less_does_not() {
    for (gap, ok) in [(TQUIESCE_PS, true), (TQUIESCE_PS - 1, false), (TQUIESCE_PS + 1, true)] {
        let (mut c, th, tc) = active();
    let th = th.max(tc) + 4 * CLK;
        let t_last = th + 100 * CLK;
        let te = feed(&mut c, H2C, t_last, &request("WR16", 2, 3, 5));
        // the request's last FLIT is at te - CLK: the checker's "last request" time
        let last = te - CLK;
        sleep(&mut c, last + gap, W_SLEEP);
        let want: Vec<&str> = if ok { vec![] } else { vec!["HMC-PS1"] };
        assert_eq!(c.ids(), want, "gap {gap}: {:?}", c.violations);
    }
}

#[test]
fn ps1_a_response_before_the_fall_quiesces_the_link() {
    let (mut c, th, tc) = active();
    let th = th.max(tc) + 4 * CLK;
    let te = feed(&mut c, H2C, th, &request("WR16", 2, 3, 5));
    let tr = feed(&mut c, C2H, tc.max(te), &response(2, 2, 5));
    sleep(&mut c, tr + 100 * CLK, W_SLEEP);
    assert!(c.violations.iter().all(|v| v.rule.id() != "HMC-PS1"), "{:?}", c.violations);
}

#[test]
fn ps1_a_retraining_pulse_is_not_a_sleep() {
    // the same busy link, but a pulse of exactly tLRP max is a retraining (Table 8), which PS1 does not judge
    let (mut c, th, tc) = active();
    let th = th.max(tc) + 4 * CLK;
    feed(&mut c, H2C, th, &request("WR16", 2, 3, 5));
    let tf = th + 100 * CLK;
    c.pin(tf, Pin::Rxps, false);
    c.pin(tf + 1000, Pin::Txps, false);
    c.pin(tf + tm::TLRP_MAX, Pin::Rxps, true);
    c.pin(tf + tm::TLRP_MAX + 1000, Pin::Txps, true);
    assert!(c.violations.iter().all(|v| v.rule.id() != "HMC-PS1"), "{:?}", c.violations);
}

#[test]
fn ps1_the_tquiesce_is_the_documented_defined_here_value() {
    assert_eq!(TQUIESCE_PS, 10_000_000);
}

#[test]
fn ps2_negative_a_request_while_rxps_is_low_is_caught_at_its_last_flit() {
    let (mut c, th, tc) = active();
    let th = th.max(tc) + 4 * CLK;
    let tf = th + 10 * CLK;
    c.pin(tf, Pin::Rxps, false);
    c.pin(tf + 1000, Pin::Txps, false);
    let tp = tf + 5 * CLK;
    let te = feed(&mut c, H2C, tp, &request("RD16", 2, 2, 7));
    assert_eq!(c.ids(), vec!["HMC-PS2"], "{:?}", c.violations);
    assert_eq!(c.violations[0].t, te - CLK, "reported at the last FLIT of the packet");
}

#[test]
fn ps2_at_limit_nulls_flow_packets_and_a_request_after_the_rise_are_legal() {
    let (mut c, th, tc) = active();
    let th = th.max(tc) + 4 * CLK;
    let tf = th + 10 * CLK;
    c.pin(tf, Pin::Rxps, false);
    c.pin(tf + 1000, Pin::Txps, false);
    // NULL FLITs while low (Figure 11 note 4) and a PRET flow packet
    let mut t = tf + 3 * CLK;
    for _ in 0..5 {
        c.beat(t, H2C, 3, 0);
        t += CLK;
    }
    let mut p = Packet::new(Rev::V2_1, cmd::PRET);
    p.set_seq(1);
    p.set_frp(1);
    p.seal();
    feed(&mut c, H2C, t, &p);
    assert!(c.violations.iter().all(|v| v.rule.id() != "HMC-PS2"), "{:?}", c.violations);
    // the pin is high again: a request is not PS2 (the pulse width is judged by PW4, the data path by IN)
    let mut c2 = active().0;
    let t0 = th;
    c2.pin(t0, Pin::Rxps, false);
    c2.pin(t0 + 1000, Pin::Txps, false);
    c2.pin(t0 + tm::TLRP_MIN, Pin::Rxps, true);
    feed(&mut c2, H2C, t0 + tm::TLRP_MIN, &request("RD16", 2, 2, 7));
    assert!(c2.violations.iter().all(|v| v.rule.id() != "HMC-PS2"), "{:?}", c2.violations);
}

/// P_RST_N rises at 200 ns with LxRXPS low since time 0 (LxTXPS follows after 1 ns): down mode at initialization.
fn down_init() -> Checker {
    let mut c = Checker::new(ChkCfg::new(Rev::V2_1));
    c.pin(0, Pin::Rxps, false);
    c.pin(1000, Pin::Txps, false);
    c.pin(100_000, Pin::Rst, false);
    c.pin(200_000, Pin::Rst, true);
    c
}

#[test]
fn ps3_negative_a_cube_that_transmits_in_down_mode_is_caught_once_at_the_first_beat() {
    let mut c = down_init();
    c.beat(300_000, C2H, 1, 0);
    c.beat(300_640, C2H, 1, 0);
    assert_eq!(c.ids(), vec!["HMC-PS3"], "{:?}", c.violations);
    assert_eq!(c.violations.len(), 1, "reported once per down period");
    assert_eq!(c.violations[0].t, 300_000);
}

#[test]
fn ps3_at_limit_idle_beats_in_down_mode_and_the_first_beat_after_the_rise_are_legal() {
    let mut c = down_init();
    for i in 0..10 {
        c.beat(300_000 + i * CLK, C2H, 0, 0);
    }
    // LxRXPS rises after the sleep time of Table 8; the cube's PRBS may start (PW8: within tTXD of LxTXPS rising)
    let tr = 300_000 + W_SLEEP;
    c.pin(tr, Pin::Rxps, true);
    c.pin(tr + 1000, Pin::Txps, true);
    c.beat(tr + 2000, C2H, 1, 0);
    assert!(c.violations.is_empty(), "{:?}", c.violations);
}

#[test]
fn ps3_picosecond_exact_the_rise_of_rxps_ends_the_down_period() {
    let tr = 300_000 + W_SLEEP;
    // a beat 1 ps before the rise is still in down mode
    let mut c = down_init();
    c.beat(tr - 1, C2H, 1, 0);
    c.pin(tr, Pin::Rxps, true);
    assert_eq!(c.violations.iter().filter(|v| v.rule.id() == "HMC-PS3").count(), 1);
    // a beat at the rise instant is not
    let mut c = down_init();
    c.pin(tr, Pin::Rxps, true);
    c.pin(tr + 1000, Pin::Txps, true);
    c.beat(tr, C2H, 1, 0);
    assert_eq!(c.violations.iter().filter(|v| v.rule.id() == "HMC-PS3").count(), 0);
}

#[test]
fn ps3_a_link_with_rxps_high_at_reset_is_not_in_down_mode() {
    let mut c = Checker::new(ChkCfg::new(Rev::V2_1));
    c.pin(100_000, Pin::Rst, false);
    c.pin(200_000, Pin::Rst, true);
    c.beat(300_000, C2H, 1, 0);
    assert!(c.violations.iter().all(|v| v.rule.id() != "HMC-PS3"), "{:?}", c.violations);
}
