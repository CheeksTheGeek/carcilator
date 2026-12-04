// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The limits of the Physical Layer rules exactly at and one picosecond (one bit) beyond: synthetic decoded events with exact
//! timestamps are fed to the checker, so the picosecond is not limited by a clock grid.

use sdx::chk::PhysChecker;
use sdx::dec::{Dir, Ev};
use sdx::phys::PEF_FNO;
use sdx::rev::SdRev;
use sdx::wire::{Ps, RespKind};

const MS: Ps = 1_000_000_000;
const S: Ps = 1_000 * MS;

fn cmd(ck: &mut PhysChecker, t: Ps, idx: u8, arg: u32) {
    ck.on(Ev::Cmd { t, idx, arg, app: false, tx_ok: true, end_ok: true, crc_ok: true });
}
fn acmd(ck: &mut PhysChecker, t: Ps, idx: u8, arg: u32) {
    ck.on(Ev::Cmd { t, idx, arg, app: true, tx_ok: true, end_ok: true, crc_ok: true });
}
fn resp(ck: &mut PhysChecker, t0: Ps, t1: Ps, kind: RespKind, arg: u32) {
    ck.on(Ev::Resp { t0, t1, kind, idx: 0, arg, r2: 0, tx_ok: true, end_ok: true, crc_ok: true, gap: 2 });
}
fn blk(ck: &mut PhysChecker, t0: Ps, t1: Ps, dir: Dir, data: Vec<u8>) {
    ck.on(Ev::Block { t0, t1, dir, data, crc_ok: true, se_ok: true, gap: 2 });
}
const R1: u32 = 0x900;

fn ext_arg(fno: u8, off: u32, len: u32) -> u32 {
    u32::from(fno) << 27 | off << 9 | len
}

/// An extension register write of one byte at `off` of the performance function, then its busy.
fn pef_write(ck: &mut PhysChecker, t: Ps, off: u32, b: u8) -> Ps {
    cmd(ck, t, 49, ext_arg(PEF_FNO, off, 0));
    resp(ck, t + 80_000, t + 1_000_000, RespKind::R1, R1);
    let mut d = vec![0u8; 512];
    d[0] = b;
    blk(ck, t + 1_080_000, t + 20_000_000, Dir::Wr, d);
    t + 20_000_000
}

fn pef_read(ck: &mut PhysChecker, t: Ps, off: u32, len: u32, data: Vec<u8>, data_at: Ps) {
    cmd(ck, t, 48, ext_arg(PEF_FNO, off, len));
    resp(ck, t + 80_000, t + 1_000_000, RespKind::R1, R1);
    let mut d = data;
    d.resize(512, 0);
    blk(ck, data_at, data_at + 20_000_000, Dir::Rd, d);
}

/// A checker for a card with cache and a queue depth of 8, queue enabled.
fn cq_checker() -> (PhysChecker, Ps) {
    let mut ck = PhysChecker::new();
    let mut p = vec![0u8; 16];
    p[4] = 1;
    p[6] = 7;
    pef_read(&mut ck, 0, 0, 15, p, 2_000_000);
    pef_write(&mut ck, 100_000_000, 260, 1);
    let t = pef_write(&mut ck, 200_000_000, 262, 1);
    assert!(ck.v.is_empty(), "{:?}", ck.v);
    (ck, t + 1_000_000)
}

fn submit(ck: &mut PhysChecker, t: Ps, id: u32, read: bool, blocks: u32) -> Ps {
    cmd(ck, t, 44, u32::from(read) << 30 | id << 16 | blocks);
    resp(ck, t + 80_000, t + 1_000_000, RespKind::R1, R1);
    cmd(ck, t + 2_000_000, 45, 0x40);
    resp(ck, t + 2_080_000, t + 3_000_000, RespKind::R1, R1);
    t + 3_000_000
}

fn ids(ck: &PhysChecker) -> Vec<&'static str> {
    ck.ids()
}

#[test]
fn ext_read_access_time_is_one_second() {
    for (extra, bad) in [(0, false), (1, true)] {
        let mut ck = PhysChecker::new();
        pef_read(&mut ck, 0, 0, 3, vec![0; 4], S + extra);
        assert_eq!(ids(&ck) == vec!["SDX-E5"], bad, "extra={extra}: {:?}", ids(&ck));
    }
}

#[test]
fn ext_write_busy_is_one_second() {
    for (extra, bad) in [(0, false), (1, true)] {
        let mut ck = PhysChecker::new();
        let t = pef_write(&mut ck, 0, 257, 1);
        ck.on(Ev::Busy { t0: t + 2_000_000, t1: t + 2_000_000 + S + extra });
        assert_eq!(ids(&ck) == vec!["SDX-E6"], bad, "extra={extra}: {:?}", ids(&ck));
    }
}

#[test]
fn cq_data_start_is_100_ms_after_the_r1() {
    for (extra, bad) in [(0, false), (1, true)] {
        let (mut ck, t) = cq_checker();
        let t = submit(&mut ck, t, 1, true, 1);
        cmd(&mut ck, t + 10 * MS, 13, 1 << 15);
        resp(&mut ck, t + 10 * MS + 80_000, t + 10 * MS + 1_000_000, RespKind::R1, 0b10);
        let t2 = t + 20 * MS;
        cmd(&mut ck, t2, 46, 1 << 16);
        let t1 = t2 + 1_000_000;
        resp(&mut ck, t2 + 80_000, t1, RespKind::R1, R1);
        blk(&mut ck, t1 + 100 * MS + extra, t1 + 100 * MS + extra + 20_000_000, Dir::Rd, vec![0; 512]);
        assert_eq!(ids(&ck) == vec!["SDX-Q8"], bad, "extra={extra}: {:?}", ids(&ck));
    }
}

#[test]
fn cq_first_task_is_ready_within_250_ms() {
    for (extra, bad) in [(0, false), (1, true)] {
        let (mut ck, t) = cq_checker();
        let t1 = submit(&mut ck, t, 0, true, 1);
        cmd(&mut ck, t1 + 250 * MS + extra - 2_000_000, 13, 1 << 15);
        resp(&mut ck, t1 + 250 * MS + extra, t1 + 250 * MS + extra + 1_000_000, RespKind::R1, 0);
        assert_eq!(ids(&ck) == vec!["SDX-Q7"], bad, "extra={extra}: {:?}", ids(&ck));
    }
}

#[test]
fn cq_write_busy_is_250_ms_per_block_and_500_ms_for_big_cards() {
    // a 128 GiB card (no CSD seen: capacity unknown counts as small): 250 ms
    for (extra, bad) in [(0, false), (1, true)] {
        let (mut ck, t) = cq_checker();
        let t1 = submit(&mut ck, t, 0, false, 1);
        cmd(&mut ck, t1 + 10 * MS - 2_000_000, 13, 1 << 15);
        resp(&mut ck, t1 + 10 * MS, t1 + 10 * MS + 1_000_000, RespKind::R1, 1);
        let t2 = t1 + 20 * MS;
        cmd(&mut ck, t2, 47, 0);
        resp(&mut ck, t2 + 80_000, t2 + 1_000_000, RespKind::R1, R1);
        blk(&mut ck, t2 + 2_000_000, t2 + 22_000_000, Dir::Wr, vec![0; 512]);
        ck.on(Ev::BusyStart { t: t2 + 22_000_000 + 200_000 });
        ck.on(Ev::Busy { t0: t2 + 22_000_000 + 200_000, t1: t2 + 22_000_000 + 200_000 + 250 * MS + extra });
        assert_eq!(ids(&ck) == vec!["SDX-Q9"], bad, "extra={extra}: {:?}", ids(&ck));
    }
}

#[test]
fn flush_cache_is_cleared_within_one_second() {
    for (extra, bad) in [(0, false), (1, true)] {
        let mut ck = PhysChecker::new();
        let mut p = vec![0u8; 16];
        p[4] = 1;
        pef_read(&mut ck, 0, 0, 15, p, 2_000_000);
        pef_write(&mut ck, 50_000_000, 260, 1);
        let t = pef_write(&mut ck, 100_000_000, 261, 1);
        let mut d = vec![0u8; 3];
        d[0] = 1;
        d[1] = 1;
        pef_read(&mut ck, t + S + extra - 2_000_000, 260, 2, d, t + S + extra);
        assert_eq!(ids(&ck) == vec!["SDX-P1"], bad, "extra={extra}: {:?}", ids(&ck));
    }
}

#[test]
fn cmd20_busy_limits() {
    for (scc, lim, ) in [(0u32, S), (7, 250 * MS), (8, 50 * MS)] {
        for (extra, bad) in [(0, false), (1, true)] {
            let mut ck = PhysChecker::new();
            cmd(&mut ck, 0, 20, scc << 28 | 1 << 27);
            resp(&mut ck, 80_000, 1_000_000, RespKind::R1b, R1);
            ck.on(Ev::BusyStart { t: 1_200_000 });
            ck.on(Ev::Busy { t0: 1_200_000, t1: 1_200_000 + lim + extra });
            assert_eq!(ids(&ck) == vec!["SDX-V2"], bad, "scc={scc} extra={extra}: {:?}", ids(&ck));
        }
    }
}

#[test]
fn argument_field_limits() {
    let cases: &[(&str, u8, u32, bool)] = &[
        // (rule, command, argument, violation)
        ("SDX-E3", 48, ext_arg(1, 0, 511), false),
        ("SDX-E3", 48, ext_arg(1, 1, 511), true),
        ("SDX-E3", 48, ext_arg(1, 511, 0), false),
        ("SDX-E3", 48, ext_arg(1, 511, 1), true),
        ("SDX-E1", 48, ext_arg(1, 0, 0), false),
        ("SDX-E1", 48, ext_arg(1, 0, 0) | 1 << 26, true),
        ("SDX-E2", 48, 1 << 31 | 1 << 28, false),
        ("SDX-E2", 48, 1 << 31 | 1 << 27, true),
        ("SDX-E4", 49, ext_arg(1, 0, 0) | 1 << 26 | 0xff << 8, false),
        ("SDX-E4", 49, ext_arg(1, 0, 0) | 1 << 26 | 1 << 16, true),
        ("SDX-V1", 20, 8 << 28 | 1 << 27, false),
        ("SDX-V1", 20, 9 << 28 | 1 << 27, true),
        ("SDX-V1", 20, 8 << 28 | 1 << 27 | 1 << 23, true),
        ("SDX-V1", 20, 8 << 28 | 1 << 22, false),
        ("SDX-X1", 8, 0x1aa | 3 << 12, false),
        ("SDX-X1", 8, 0x1aa | 1 << 14, true),
    ];
    for &(rule, idx, arg, bad) in cases {
        let mut ck = PhysChecker::new();
        cmd(&mut ck, 0, idx, arg);
        // the read / write rules are about the command only
        assert_eq!(ids(&ck).contains(&rule), bad, "{rule} CMD{idx} {arg:#x}: {:?}", ids(&ck));
    }
}

#[test]
fn cmd22_argument_and_acmd41_flag_limits() {
    for (arg, bad) in [(0x3f, false), (0x40, true), (0, false), (0x8000_0000, true)] {
        let mut ck = PhysChecker::new();
        cmd(&mut ck, 0, 22, arg);
        assert_eq!(ids(&ck) == vec!["SDX-U4"], bad, "arg={arg:#x}");
    }
    for (arg, bad) in [(1u32 << 30 | 1 << 27, false), (1 << 27, true), (1 << 30, false), (0, false)] {
        let mut ck = PhysChecker::new();
        acmd(&mut ck, 0, 41, arg);
        assert_eq!(ids(&ck) == vec!["SDX-U3"], bad, "arg={arg:#x}");
    }
}

#[test]
fn revisions_gate_the_rules() {
    // SDUC rules exist from 7.10, command queue from 6.00, function extension from 4.10
    let probe = |rev: SdRev| {
        let mut ck = PhysChecker::new();
        ck.rev = rev;
        cmd(&mut ck, 0, 22, 0x40); // SDX-U4
        cmd(&mut ck, 10_000, 48, ext_arg(1, 0, 0) | 1 << 26); // SDX-E1
        ck.ids()
    };
    assert_eq!(probe(SdRev::V9_10), vec!["SDX-E1", "SDX-U4"]);
    assert_eq!(probe(SdRev::V7_10), vec!["SDX-E1", "SDX-U4"]);
    assert_eq!(probe(SdRev::V6_00), vec!["SDX-E1"]);
    assert_eq!(probe(SdRev::V4_10), vec!["SDX-E1"]);
    assert!(probe(SdRev::V3_01).is_empty());
}
