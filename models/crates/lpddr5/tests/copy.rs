// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
#![allow(clippy::needless_range_loop, clippy::int_plus_one, clippy::manual_is_multiple_of, clippy::too_many_arguments, clippy::collapsible_if, clippy::identity_op, clippy::assign_op_pattern, clippy::unnecessary_cast)]
//! The data effect of write data copy (§7.7.2.1 Tables 308 / 309), write X (§7.7.3 Table 311) and read data copy (§7.7.2.2 / §7.7.2.3 Tables 308 / 310).

mod common;
use common::*;
use lpddr5::command::{CasOps, Cmd};
use lpddr5::{Bits, Kind, Org, Width};

fn bench(mr21: u8) -> Bench {
    let mut c = cfg_for(Kind::L5, Width::X16, 1250);
    c.options.optional_functions = 0x8f;
    let mut b = Bench::with_cfg(c, Org::Bg, 4);
    b.idle(10);
    b.mrw(21, mr21);
    b.act(1, 0x42);
    b.idle(b.dev.timings().nck("tRCD") + 2);
    b.clear();
    b
}

fn clean(b: &Bench) {
    let v = b.dev.violations();
    assert!(v.is_empty(), "unexpected violations: {:#?}", v.iter().map(|v| v.to_string()).collect::<Vec<_>>());
}

fn settle(b: &mut Bench) {
    b.idle(b.wl + 40);
}

/// CAS(WS_WR | operands) and a BL16 WR whose UI k carries `data[k]`.
fn write_with(b: &mut Bench, ops: CasOps, data: &[u16; 16]) {
    b.cmd(Cmd::Cas(ops));
    let gc = b.gc;
    b.cmd(Cmd::Wr { bank: 1, c: 4, ap: false, bl32: false });
    let base = (gc + b.wl) * 2 * b.ckr as u64;
    for (k, d) in data.iter().enumerate() {
        b.wdata.insert(base + k as u64, (*d, 0, 0, 0));
    }
}

fn ws_wr(dc: u8) -> CasOps {
    CasOps { ws_wr: true, ws_rd: false, ws_fs: false, dc, wrx: false, wxsa: false, wxsb_b3: false }
}

/// A hit group carries the reference byte on DQ0 / DQ8 only: DQ[7:1] and DQ[15:9] are noise, the die copies S_j to all eight DQs of UI j.
#[test]
fn write_data_copy_expands_the_reference_byte() {
    let mut b = bench(0x10);
    let (s0, s1) = (0b1011_0010u8, 0b0100_1101u8);
    let mut data = [0u16; 16];
    for j in 0..8 {
        let noise0 = ((j as u16 * 37 + 5) & 0x7f) << 1;
        let noise1 = ((j as u16 * 53 + 9) & 0x7f) << 9;
        data[j] = ((s0 >> j) & 1) as u16 | noise0 | (((s1 >> j) & 1) as u16) << 8 | noise1;
    }
    for j in 8..16 {
        data[j] = 0x4321 + j as u16 * 0x0101;
    }
    write_with(&mut b, ws_wr(0b0001), &data);
    settle(&mut b);
    let r = b.read_ex(1, 4, false);
    clean(&b);
    for j in 0..8 {
        let want = (if (s0 >> j) & 1 == 1 { 0x00ffu32 } else { 0 }) | (if (s1 >> j) & 1 == 1 { 0xff00 } else { 0 });
        assert_eq!(r[j].0, Bits::known(want), "UI {j} of the hit group");
    }
    for j in 8..16 {
        assert_eq!(r[j].0, Bits::known(data[j] as u32), "UI {j} of the miss group");
    }
    assert_eq!(b.dev.copy_stats().0, 1, "one hit group");
}

/// DC operands with no hit flag leave the write a plain one: nothing is copied.
#[test]
fn write_data_copy_miss_writes_the_bus_as_is() {
    let mut b = bench(0x10);
    let data: [u16; 16] = std::array::from_fn(|k| 0x1357 + k as u16 * 0x0101);
    write_with(&mut b, ws_wr(0b0010), &data);
    settle(&mut b);
    let r = b.read_ex(1, 4, false);
    clean(&b);
    for j in 0..16 {
        let want = if j < 8 { data[j] as u32 } else { (if data[j] & 1 == 1 { 0x00ff } else { 0 }) | (if data[j] & 0x100 != 0 { 0xff00 } else { 0 }) };
        assert_eq!(r[j].0, Bits::known(want), "UI {j}: DC1 hit on the second group only");
    }
}

/// Write X: the die writes 0x00 / 0xFF (steered per byte) itself, with no data and no WCK2CK sync; reads see it.
#[test]
fn write_x_writes_the_constant_without_data_or_sync() {
    let mut b = bench(0x40);
    let d0: [u16; 16] = std::array::from_fn(|k| 0x7000 + k as u16);
    write_with(&mut b, ws_wr(0), &d0);
    settle(&mut b);
    // CAS(WRX, WXSA = 1, WXSB = 0), standalone (no CAS(WS_WR): the die is not synchronized any more) then WR with no data on DQ
    b.cmd(Cmd::Cas(CasOps { ws_wr: false, ws_rd: false, ws_fs: false, dc: 0, wrx: true, wxsa: true, wxsb_b3: false }));
    b.cmd(Cmd::Wr { bank: 1, c: 4, ap: false, bl32: false });
    settle(&mut b);
    let r = b.read_ex(1, 4, false);
    clean(&b);
    for j in 0..16 {
        assert_eq!(r[j].0, Bits::known(0x00ff), "UI {j}");
    }
    assert_eq!(b.dev.copy_stats().1, 1);
}

/// Read data copy: a hit group returns S on DQ0 / DQ8, DQ[7:1] low and a DMI flag at its first UI; a miss group is the stored data.
#[test]
fn read_data_copy_hit_and_miss() {
    let mut b = bench(0x20);
    b.rl = b.dev.latency().rl as u64;
    let mut data = [0u16; 16];
    // group 0: lower byte hit (S = 0b1001_0110), upper byte miss; group 1: lower byte miss, upper byte hit with S = 0
    let s0 = 0b1001_0110u8;
    for j in 0..8 {
        data[j] = (if (s0 >> j) & 1 == 1 { 0x00ffu16 } else { 0 }) | (0xa500 + j as u16 * 3) & 0xff00;
        data[8 + j] = 0x0044 + j as u16 * 5;
    }
    // writes are not affected by MR21 OP[5]
    write_with(&mut b, ws_wr(0), &data);
    settle(&mut b);
    b.rl = b.dev.latency().rl as u64;
    let r = b.read_ex(1, 4, false);
    clean(&b);
    for j in 0..8 {
        assert_eq!(r[j].0.val & 0xff, ((s0 >> j) & 1) as u32, "lower byte S bit {j}, DQ[7:1] low");
        assert_eq!(r[j].0.val >> 8, data[j] as u32 >> 8, "upper byte of the miss group");
        assert_eq!(r[j].1.val & 1, (j == 0) as u32, "DMI0 flag at the first UI of the hit group");
        assert_eq!(r[j].1.val >> 1 & 1, 0, "DMI1 flag low in the miss group");
        assert_eq!(r[8 + j].0.val & 0xff, data[8 + j] as u32 & 0xff, "lower byte of the miss group");
        assert_eq!(r[8 + j].0.val >> 8, 0, "upper byte S = 0, DQ[15:9] low");
        assert_eq!(r[8 + j].1.val >> 1 & 1, (j == 0) as u32, "DMI1 flag at the first UI of the hit group");
    }
    assert_eq!(b.dev.copy_stats().2, 2);
}

/// With read DBI on the DMI bit of a hit group's first UI is the copy flag: DQ[7:1] carry more than four ones there; the other UIs of the group have DQ[7:1] low.
#[test]
fn read_data_copy_shares_dmi_with_read_dbi() {
    let mut b = bench(0x20);
    b.mrw(3, 0b0000_0110 | 0x40);
    b.clear();
    b.rl = b.dev.latency().rl as u64;
    let mut data = [0u16; 16];
    for j in 0..8 {
        data[j] = if j % 2 == 0 { 0x00ff } else { 0 };
        data[8 + j] = 0x00f7 + j as u16;
    }
    write_with(&mut b, ws_wr(0), &data);
    settle(&mut b);
    b.rl = b.dev.latency().rl as u64;
    let r = b.read_ex(1, 4, false);
    clean(&b);
    assert_eq!(r[0].0.val & 0xff, 0xff, "S0 = 1 with DQ[7:1] all ones");
    assert_eq!(r[0].1.val & 1, 1, "copy flag");
    for j in 1..8 {
        assert_eq!(r[j].0.val & 0xff, if j % 2 == 0 { 1 } else { 0 }, "UI {j}: S bit, DQ[7:1] low");
        assert_eq!(r[j].1.val & 1, 0);
    }
    for j in 8..16 {
        let raw = data[j] as u32 & 0xff;
        let inv = raw.count_ones() > 4;
        assert_eq!(r[j].1.val & 1, inv as u32, "UI {j}: DBI bit of the miss group");
        assert_eq!(r[j].0.val & 0xff, if inv { !raw & 0xff } else { raw });
    }
}
