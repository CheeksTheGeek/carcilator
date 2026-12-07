// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! TX rules (the cube's transaction layer behaviour): negative, at-limit and picosecond-exact tests. Targeted requests carry distinctive tags (1500 ..) so that the fault
//! hooks of the cube link hit exactly them.
mod common;
use common::*;
use hmc::chk::{C2H, H2C};
use hmc::cmd;
use hmc::link::Stage;
use hmc::mem::{REG_SCRATCH, mode_adrs};
use hmc::pkt::{Packet, Rev};

const RUN: u64 = 3000;

fn req(name: &str, tag: u16, adrs: u64, data: Option<Vec<u8>>) -> Packet {
    let mut p = Packet::new(Rev::V2_1, cmd::by_name(name).code);
    p.set_tag(tag);
    p.set_adrs(adrs);
    p.set_cub(1);
    if let Some(d) = data {
        p.data = d;
    }
    p
}

/// A hook on the cube link that applies `f` to the response with tag `tag`.
fn on_tag(tag: u16, mut f: impl FnMut(&mut Packet) + Send + 'static) -> hmc::link::PacketHook {
    Box::new(move |p, st| {
        if st == Stage::Pre && p.tag() == tag && cmd::by_code(p.cmd()).is_some_and(|c| c.kind == cmd::Kind::Response) && p.cmd() != cmd::ERROR {
            f(p);
        }
    })
}

fn tail_of(s: &Sim, tag: u16) -> u64 {
    s.packets(C2H).iter().find(|(_, _, p)| p.tag() == tag && p.cmd() != cmd::ERROR && p.cmd() != cmd::TRET && p.cmd() != cmd::PRET).unwrap().1
}

#[test]
fn tx1_negative_the_wrong_response_command() {
    let s = run_with(Rev::V2_1, 0, RUN, |s| {
        s.host.link.send(req("WR16", 1500, 0x400, Some(vec![1; 16])));
        s.cube.link.hook = Some(on_tag(1500, |p| p.set_cmd(cmd::MD_WR_RS)));
    });
    assert_eq!(s.ids(), ["HMC-TX1"], "{}", s.dump());
    assert_eq!(s.chk.violations[0].t, tail_of(&s, 1500));
}

#[test]
fn tx1_negative_the_wrong_response_length() {
    // a read of 32 bytes answered with a response of three FLITs but one data FLIT short is a structurally valid RD_RS of 2 FLITs
    let s = run_with(Rev::V2_1, 0, RUN, |s| {
        s.host.link.send(req("RD32", 1500, 0x400, None));
        s.cube.link.hook = Some(on_tag(1500, |p| {
            p.data.truncate(16);
            p.set_lng(2);
        }));
    });
    // the hook runs before the link computed its FRP from the old length: LK2 reports the pointer; the response length is the TX1 matter
    assert!(s.ids().contains(&"HMC-TX1"), "{}", s.dump());
}

#[test]
fn tx2_negative_a_request_is_never_answered() {
    let mut s = Sim::new(Rev::V2_1, 3, 0);
    s.train();
    s.cube.fault_drop = Some(0);
    s.host.link.send(req("RD16", 1500, 0x400, None));
    s.run(300);
    let t_req = s.packets(H2C).iter().find(|(_, _, p)| p.tag() == 1500).unwrap().1;
    // within the watchdog nothing is reported, after it the finish reports it
    s.chk.finish(t_req + s.chk.cfg.watchdog_ps);
    assert!(s.ids().is_empty(), "at the limit: {}", s.dump());
    s.chk.finish(t_req + s.chk.cfg.watchdog_ps + 1);
    assert_eq!(s.ids(), ["HMC-TX2"]);
    assert_eq!(s.chk.violations[0].t, t_req + s.chk.cfg.watchdog_ps + 1);
}

#[test]
fn tx3_negative_read_data_differs() {
    let s = run_with(Rev::V2_1, 0, RUN, |s| {
        s.host.link.send(req("WR32", 1499, 0x400, Some((0..32).collect())));
        s.host.link.send(req("RD32", 1500, 0x400, None));
        s.cube.link.hook = Some(on_tag(1500, |p| p.data[5] ^= 0x80));
    });
    assert_eq!(s.ids(), ["HMC-TX3"], "{}", s.dump());
    assert_eq!(s.chk.violations[0].t, tail_of(&s, 1500));
}

#[test]
fn tx3_at_limit_a_read_of_never_written_memory_is_zero_and_wraps_inside_the_block() {
    let s = run_with(Rev::V2_1, 0, RUN, |s| {
        // a 48 byte read starting at byte 32 of a 64 byte block wraps to byte 0 (the cube's default maximum block is 64 bytes)
        s.host.link.send(req("WR64", 1498, 0x1000, Some((0..64).collect())));
        s.host.link.send(req("RD48", 1499, 0x1000 + 32, None));
        s.host.link.send(req("RD32", 1500, 0x9000, None));
    });
    assert!(s.ids().is_empty(), "{}", s.dump());
    let r = s.packets(C2H).into_iter().find(|(_, _, p)| p.tag() == 1499 && p.cmd() == cmd::RD_RS).unwrap().2;
    assert_eq!(&r.data[32..48], &(0..16).collect::<Vec<u8>>()[..], "bytes 0..15 after the wrap");
    let z = s.packets(C2H).into_iter().find(|(_, _, p)| p.tag() == 1500 && p.cmd() == cmd::RD_RS).unwrap().2;
    assert!(z.data.iter().all(|b| *b == 0));
}

#[test]
fn tx4_negative_atomic_flag_and_data() {
    for (name, f) in [("flag", (|p: &mut Packet| p.set_af(!p.af())) as fn(&mut Packet)), ("data", |p| p.data[0] ^= 1)] {
        let s = run_with(Rev::V2_1, 0, RUN, move |s| {
            s.host.link.send(req("WR16", 1499, 0x400, Some(vec![0xFF; 16])));
            s.host.link.send(req("AND16", 1500, 0x400, Some(vec![0x0F; 16])));
            s.cube.link.hook = Some(on_tag(1500, f));
        });
        assert_eq!(s.ids(), ["HMC-TX4"], "{name}: {}", s.dump());
    }
}

#[test]
fn tx4_at_limit_every_atomic_matches_the_reference_over_a_long_run() {
    let mut s = Sim::new(Rev::V2_1, 11, 600);
    s.train();
    s.run_until_done(300_000);
    assert!(s.ids().is_empty(), "{}", s.dump());
    assert!(s.chk.stats.atomics > 100, "{:?}", s.chk.stats);
}

#[test]
fn tx5_negative_two_mode_requests_in_flight() {
    let s = run_with(Rev::V2_1, 0, RUN, |s| {
        s.host.link.send(req("MD_RD", 1500, mode_adrs(REG_SCRATCH, 0, 32), None));
        s.host.link.send(req("MD_RD", 1501, mode_adrs(REG_SCRATCH, 0, 32), None));
    });
    assert_eq!(s.ids(), ["HMC-TX5"], "{}", s.dump());
    let t = s.packets(H2C).iter().find(|(_, _, p)| p.tag() == 1501).unwrap().1;
    assert_eq!(s.chk.violations[0].t, t);
}

#[test]
fn tx5_negative_mode_read_data_is_wrong() {
    let s = run_with(Rev::V2_1, 0, RUN, |s| {
        let mut w = req("MD_WR", 1499, mode_adrs(REG_SCRATCH, 4, 8), None);
        w.data[..4].copy_from_slice(&0xA5u32.to_le_bytes());
        s.host.link.send(w);
        s.host.link.send(req("MD_RD", 1500, mode_adrs(REG_SCRATCH, 4, 8), None));
        s.cube.link.hook = Some(on_tag(1500, |p| p.data[0] ^= 4));
    });
    assert_eq!(s.ids(), ["HMC-TX5"], "{}", s.dump());
}

#[test]
fn tx5_at_limit_one_mode_request_at_a_time_and_a_missing_register_reads_zero() {
    let s = run_with(Rev::V2_1, 200, RUN, |s| {
        s.host.link.send(req("MD_RD", 1500, mode_adrs(0x3FFFF, 0, 32), None));
    });
    assert!(s.ids().is_empty(), "{}", s.dump());
    let r = s.packets(C2H).into_iter().find(|(_, _, p)| p.tag() == 1500 && p.cmd() == cmd::MD_RD_RS).unwrap().2;
    assert!(r.data.iter().all(|b| *b == 0) && !r.dinv());
}

#[test]
fn tx6_negative_errstat_where_none_is_defined() {
    let s = run_with(Rev::V2_1, 0, RUN, |s| {
        s.host.link.send(req("WR16", 1500, 0x400, Some(vec![1; 16])));
        s.cube.link.hook = Some(on_tag(1500, |p| p.set_errstat(0x7F)));
    });
    assert_eq!(s.ids(), ["HMC-TX6"], "{}", s.dump());
    assert_eq!(s.chk.violations[0].t, tail_of(&s, 1500));
}

#[test]
fn tx6_at_limit_the_defined_errors_for_invalid_requests_are_expected() {
    // the host stresses the cube with an invalid length, a reserved command and a wrong cube: each is answered with its ERRSTAT
    let mut s = Sim::new(Rev::V2_1, 3, 40);
    s.chk.cfg.stress_invalid = true;
    s.train();
    let mut bad_len = req("RD16", 1500, 0, None);
    bad_len.data = vec![0; 16];
    bad_len.set_lng(2);
    let mut bad_cmd = req("RD16", 1501, 0, None);
    bad_cmd.set_cmd(0x20);
    let mut bad_cub = req("RD16", 1502, 0, None);
    bad_cub.set_cub(6);
    for p in [bad_len, bad_cmd, bad_cub] {
        s.host.link.send(p);
    }
    s.run_until_done(100_000);
    assert!(s.ids().is_empty(), "{}", s.dump());
    let c = s.packets(C2H);
    let st = |t: u16| c.iter().find(|(_, _, p)| p.tag() == t && p.cmd() == cmd::WR_RS).map(|x| x.2.errstat());
    assert_eq!((st(1500), st(1501), st(1502)), (Some(0x31), Some(0x30), Some(0x32)));
}

#[test]
fn tx7_negative_and_limit_the_reported_vault_follows_the_address_map() {
    let mut s = Sim::new(Rev::V2_1, 3, 80);
    s.obs_xor = 1;
    s.train();
    s.run_to_violation(RUN, 50);
    assert_eq!(s.ids(), ["HMC-TX7"], "{}", s.dump());
    let mut s = Sim::new(Rev::V2_1, 3, 80);
    s.train();
    s.run_until_done(100_000);
    assert!(s.ids().is_empty());
}

#[test]
fn tx8_negative_a_tag_is_reused_while_outstanding() {
    let s = run_with(Rev::V2_1, 0, RUN, |s| {
        s.host.link.send(req("RD16", 1500, 0x400, None));
        s.host.link.send(req("RD16", 1500, 0x400, None));
    });
    assert_eq!(s.ids(), ["HMC-TX8"], "{}", s.dump());
    let t = s.packets(H2C).iter().filter(|(_, _, p)| p.tag() == 1500).nth(1).unwrap().1;
    assert_eq!(s.chk.violations[0].t, t);
}

#[test]
fn tx8_at_limit_the_tag_is_free_once_the_response_arrived() {
    let mut s = Sim::new(Rev::V2_1, 3, 0);
    s.train();
    s.host.link.send(req("RD16", 1500, 0x400, None));
    s.run(200);
    s.host.link.send(req("RD16", 1500, 0x400, None));
    s.run(300);
    assert!(s.ids().is_empty(), "{}", s.dump());
}
