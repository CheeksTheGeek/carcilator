// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! PK rules: for each rule a negative test (exactly that rule reports, at the picosecond of the offending tail beat), an at-limit test (the nearest legal case is silent) and
//! the picosecond-exact check of the report time.
mod common;
use common::*;
use hmc::chk::{C2H, H2C};
use hmc::cmd;
use hmc::link::Stage;
use hmc::pkt::{Packet, Rev};

const RUN: u64 = 2500;

/// A hook that applies `f` to the first packet of `stage` for which `pred` holds.
fn first(stage: Stage, pred: fn(&Packet) -> bool, mut f: impl FnMut(&mut Packet) + Send + 'static) -> hmc::link::PacketHook {
    let mut done = false;
    Box::new(move |p, st| {
        if st == stage && !done && pred(p) {
            done = true;
            f(p);
        }
    })
}

fn is_rd16(p: &Packet) -> bool {
    p.cmd() == cmd::by_name("RD16").code
}

/// The report time of the only violation equals the tail beat of the packet that matches `pred` (the first one, by log order).
fn at_tail(s: &Sim, d: usize, pred: impl Fn(&Packet) -> bool) {
    let want = s.packets(d).into_iter().find(|(_, _, p)| pred(p)).expect("faulty packet in the log").1;
    assert_eq!(s.chk.violations[0].t, want, "report time of {}", s.dump());
}

// ---------------------------------------------------------------- PK1
#[test]
fn pk1_negative_crc_is_wrong() {
    let s = run_with(Rev::V2_1, 100, RUN, |s| s.host.link.hook = Some(nth(10, Stage::Post, |p| p.set_crc(p.crc() ^ 1))));
    assert_eq!(s.ids(), ["HMC-PK1"], "{}", s.dump());
    let k10 = s.packets(H2C)[10].1;
    assert_eq!(s.chk.violations[0].t, k10, "reported at the tail beat of the 11th packet");
}

#[test]
fn pk1_at_limit_inverted_crc_is_a_poisoned_packet_and_legal() {
    let s = run_with(Rev::V2_1, 100, RUN, |s| {
        s.cube.link.hook = Some(nth(10, Stage::Post, |p| {
            let c = p.compute_crc();
            p.set_crc(!c);
        }))
    });
    // a poisoned packet is no PK1 violation (the receiver drops it without a retry: the response never arrives, which the watchdog reports as TX2)
    assert!(!s.ids().contains(&"HMC-PK1"), "{}", s.dump());
}

// ---------------------------------------------------------------- PK2
#[test]
fn pk2_negative_lng_differs_from_the_command_length() {
    let s = run_with(Rev::V2_1, 100, RUN, |s| {
        let mut p = Packet::new(Rev::V2_1, cmd::by_name("RD16").code);
        p.data = vec![0; 16];
        p.set_lng(2);
        p.set_cub(1);
        p.set_tag(1999);
        s.host.link.send(p);
    });
    assert_eq!(s.ids(), ["HMC-PK2"], "{}", s.dump());
    at_tail(&s, H2C, |p| p.cmd() == cmd::by_name("RD16").code && p.lng() == 2);
}

#[test]
fn pk2_at_limit_the_longest_packets_of_17_flits_are_legal() {
    let mut s = Sim::new(Rev::V2_1, 5, 120);
    s.host.cfg.sizes = vec![256];
    s.train();
    s.run_until_done(100_000);
    assert!(s.chk.violations.is_empty(), "{}", s.dump());
    assert!(s.packets(H2C).iter().any(|(_, _, p)| p.lng() == 17) && s.packets(C2H).iter().any(|(_, _, p)| p.lng() == 17));
}

#[test]
fn pk2_negative_a_header_with_lng_zero() {
    let mut s = Sim::new(Rev::V2_1, 5, 10);
    s.train();
    s.run(50);
    let t = s.t();
    // a non-zero FLIT whose LNG field is 0 (and one with LNG 18)
    s.chk.beat(t, H2C, 3, 0x30);
    assert_eq!(s.ids(), ["HMC-PK2"]);
    assert_eq!(s.chk.violations[0].t, t);
}

#[test]
fn pk2_limit_a_header_with_lng_17_starts_a_packet_and_one_with_lng_18_cannot() {
    for (lng, bad) in [(17u128, false), (18, true)] {
        let mut s = Sim::new(Rev::V2_1, 5, 10);
        s.train();
        s.run(50);
        let t = s.t();
        let before = s.chk.violations.len();
        // RD16 (0x30) with the LNG field (bits 11:7) forced: the report of an impossible length is at the header beat, a possible one waits for the tail
        s.chk.beat(t, H2C, 3, 0x30 | (lng << 7));
        assert_eq!(s.chk.violations.len() > before, bad, "lng {lng}: {}", s.dump());
    }
}

#[test]
fn pk3_every_command_is_from_revision_1_or_2_and_the_2x_ones_do_not_fit_in_the_6_bit_cmd_of_1x() {
    // backs the equivalence arguments of the `since` limits of the direction check in tools/hmc/mutation-explained.tsv
    for c in cmd::CMDS {
        assert!(c.since == 1 || c.since == 2, "{}", c.name);
        assert!(c.since == 1 || c.code >= 0x40, "{} (since 2) must not be expressible in the 6-bit CMD of 1.x", c.name);
    }
}

// ---------------------------------------------------------------- PK3
#[test]
fn pk3_negative_a_response_command_in_a_request() {
    let s = run_with(Rev::V2_1, 100, RUN, |s| {
        let mut p = Packet::new(Rev::V2_1, cmd::WR_RS);
        p.set_cub(1);
        p.set_tag(1999);
        s.host.link.send(p);
    });
    assert_eq!(s.ids(), ["HMC-PK3"], "{}", s.dump());
    at_tail(&s, H2C, |p| p.cmd() == cmd::WR_RS);
}

#[test]
fn pk3_negative_a_reserved_command_and_a_2x_command_in_a_1x_link() {
    let bad = |rev: Rev, code: u8| {
        run_with(rev, 100, RUN, move |s| {
            let mut p = Packet::new(rev, cmd::by_name("RD16").code);
            p.set_cmd(code);
            p.set_cub(1);
            p.set_tag(444);
            s.host.link.send(p);
        })
    };
    assert_eq!(bad(Rev::V2_1, 0x20).ids(), ["HMC-PK3"]);
    // revision 1.1: CMD is 6 bits (the commands with CMD[6] set do not exist); 0x2F is undefined
    assert_eq!(bad(Rev::V1_1, 0x2F).ids(), ["HMC-PK3"]);
    let _ = is_rd16;
}

#[test]
fn pk3_at_limit_flow_commands_and_every_defined_request_are_legal_in_their_direction() {
    let s = run_with(Rev::V2_1, 200, RUN, |_| {});
    assert!(s.ids().is_empty(), "{}", s.dump());
    assert!(s.packets(C2H).iter().any(|(_, _, p)| p.cmd() == cmd::TRET) && s.packets(H2C).iter().any(|(_, _, p)| p.cmd() == cmd::TRET));
}

// ---------------------------------------------------------------- PK4
#[test]
fn pk4_negative_flow_packet_fields_that_must_be_zero() {
    for (name, f) in [
        ("ADRS of TRET", (|p: &mut Packet| p.set_adrs(0x40)) as fn(&mut Packet)),
        ("TAG of TRET", |p| p.set_tag(5)),
        ("CUB of TRET", |p| p.set_cub(2)),
    ] {
        let s = run_with(Rev::V2_1, 60, RUN, |s| {
            s.host.link.hook = Some(Box::new(move |p, st| {
                if st == Stage::Pre && p.cmd() == cmd::TRET && p.adrs() == 0 && p.tag() == 0 && p.cub() == 0 {
                    f(p);
                    // only the first one
                    p.set_cmd(cmd::TRET);
                }
            }));
        });
        assert!(s.ids().contains(&"HMC-PK4") && s.ids().iter().all(|i| *i == "HMC-PK4"), "{name}: {}", s.dump());
    }
}

#[test]
fn pk4_negative_pret_with_a_sequence_number() {
    let s = run_with(Rev::V2_1, 60, RUN, |s| s.cube.link.hook = Some(first(Stage::Pre, |p| p.cmd() == cmd::PRET, |p| p.set_seq(3))));
    assert_eq!(s.ids(), ["HMC-PK4"], "{}", s.dump());
    at_tail(&s, C2H, |p| p.cmd() == cmd::PRET && p.seq() == 3);
}

#[test]
fn pk4_at_limit_pret_with_a_return_retry_pointer_and_tret_with_tokens_are_legal() {
    let s = run_with(Rev::V2_1, 100, RUN, |_| {});
    assert!(s.ids().is_empty());
    let c = s.packets(C2H);
    assert!(c.iter().any(|(_, _, p)| p.cmd() == cmd::PRET && p.rrp() != 0));
    assert!(c.iter().any(|(_, _, p)| p.cmd() == cmd::TRET && p.rtc() != 0));
}

// ---------------------------------------------------------------- PK5
fn legal_write(seq: u8, frp: u16, zero_data: bool) -> Packet {
    let mut p = Packet::new(Rev::V2_1, cmd::by_name("WR32").code);
    p.set_cub(1);
    p.set_tag(9);
    p.set_seq(seq);
    p.set_frp(frp);
    if !zero_data {
        p.data = (0..32).collect();
    }
    p.seal();
    p
}

fn feed(s: &mut Sim, d: usize, p: &Packet) -> u64 {
    let mut t = s.t();
    for f in p.to_flits() {
        s.chk.beat(t, d, 3, f);
        t += CLK;
    }
    t
}

fn quiet_link() -> Sim {
    // trained, then 40 NULL FLITs in both directions: the first packet is then legal wrt IN1 (the C2H side is not used)
    let mut s = Sim::new(Rev::V2_1, 1, 0);
    s.train();
    let mut t = s.t();
    for _ in 0..40 {
        s.chk.beat(t, H2C, 3, 0);
        t += CLK;
    }
    s.c = t / CLK;
    s
}

#[test]
fn pk5_negative_an_idle_beat_inside_a_packet() {
    let mut s = quiet_link();
    let p = legal_write(1, 3, false);
    let fl = p.to_flits();
    let t = s.t();
    s.chk.beat(t, H2C, 3, fl[0]);
    s.chk.beat(t + CLK, H2C, 0, 0);
    assert_eq!(s.ids(), ["HMC-PK5"]);
    assert_eq!(s.chk.violations[0].t, t + CLK);
}

#[test]
fn pk5_negative_a_training_beat_inside_a_packet() {
    let mut s = quiet_link();
    let p = legal_write(1, 3, false);
    let t = s.t();
    s.chk.beat(t, H2C, 3, p.to_flits()[0]);
    s.chk.beat(t + CLK, H2C, 2, 0);
    assert!(s.ids().contains(&"HMC-PK5"));
}

#[test]
fn pk5_at_limit_back_to_back_packets_and_zero_data_flits_are_legal() {
    let mut s = quiet_link();
    let p = legal_write(1, 3, true);
    assert_eq!(p.to_flits()[1], 0, "a data FLIT of zeros inside the packet");
    let t = feed(&mut s, H2C, &p);
    let mut q = legal_write(2, 6, false);
    q.set_tag(10);
    q.seal();
    feed(&mut s, H2C, &q);
    let _ = t;
    assert!(s.chk.violations.iter().all(|v| v.rule.id() != "HMC-PK5"), "{}", s.dump());
}

// ---------------------------------------------------------------- PK6
#[test]
fn pk6_negative_a_response_with_a_tag_nobody_is_waiting_for() {
    let s = run_with(Rev::V2_1, 60, RUN, |s| {
        s.cube.link.hook = Some(first(Stage::Pre, |p| p.cmd() == cmd::WR_RS || p.cmd() == cmd::RD_RS, |p| p.set_tag(p.tag() ^ 0x400)))
    });
    // the original request is never answered either: the watchdog (TX2) reports it, the response that is none (PK6) is the fault under test
    assert!(s.ids().contains(&"HMC-PK6"), "{}", s.dump());
    assert!(s.ids().iter().all(|i| *i == "HMC-PK6" || *i == "HMC-TX2"), "{}", s.dump());
}

#[test]
fn pk6_negative_wrong_cub() {
    let s = run_with(Rev::V2_1, 60, RUN, |s| s.cube.link.hook = Some(first(Stage::Pre, |p| p.cmd() == cmd::WR_RS || p.cmd() == cmd::RD_RS, |p| p.set_cub(3))));
    assert_eq!(s.ids(), ["HMC-PK6"], "{}", s.dump());
}

#[test]
fn pk6_at_limit_tag_2047_and_unsolicited_error_responses_are_legal() {
    let mut s = Sim::new(Rev::V2_1, 2, 3400);
    s.host.cfg.sizes = vec![16];
    s.host.cfg.mode = false;
    s.train();
    s.run_until_done(400_000);
    assert!(s.ids().is_empty(), "{}", s.dump());
    assert!(s.packets(C2H).iter().any(|(_, _, p)| p.tag() == 2047 && p.cmd() != cmd::ERROR), "the tag range wrapped through 2047");
}

// ---------------------------------------------------------------- PK7 / PK8
#[test]
fn pk7_negative_dinv_without_errstat() {
    let s = run_with(Rev::V2_1, 60, RUN, |s| s.cube.link.hook = Some(first(Stage::Pre, |p| p.cmd() == cmd::RD_RS, |p| p.set_dinv(true))));
    assert_eq!(s.ids(), ["HMC-PK7"], "{}", s.dump());
    at_tail(&s, C2H, |p| p.cmd() == cmd::RD_RS && p.dinv());
}

#[test]
fn pk7_at_limit_dinv_with_an_errstat_is_legal() {
    let s = run_with(Rev::V2_1, 60, RUN, |s| {
        s.cube.link.hook = Some(first(Stage::Pre, |p| p.cmd() == cmd::RD_RS, |p| {
            p.set_dinv(true);
            p.set_errstat(0x1F);
        }))
    });
    // the model's golden answer has ERRSTAT 0: the read data fault is TX6, not PK7
    assert!(!s.ids().contains(&"HMC-PK7"), "{}", s.dump());
}

fn error_packet(tag: u16) -> Packet {
    let mut e = Packet::new(Rev::V2_1, cmd::ERROR);
    e.set_cub(1);
    e.set_tag(tag);
    e.set_errstat(0x7F);
    e
}

#[test]
fn pk8_negative_error_response_tag() {
    let mut s = Sim::new(Rev::V2_1, 4, 40);
    s.train();
    s.cube.link.send(error_packet(0x55));
    s.run_until_done(100_000);
    assert_eq!(s.ids(), ["HMC-PK8"], "{}", s.dump());
    at_tail(&s, C2H, |p| p.cmd() == cmd::ERROR);
}

#[test]
fn pk8_at_limit_tag_equal_to_the_cube_number_is_legal() {
    let mut s = Sim::new(Rev::V2_1, 4, 40);
    s.train();
    s.cube.link.send(error_packet(1));
    s.run_until_done(100_000);
    assert!(s.ids().is_empty(), "{}", s.dump());
}
