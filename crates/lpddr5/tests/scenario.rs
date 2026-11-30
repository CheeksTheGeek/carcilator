// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
#![allow(clippy::needless_range_loop, clippy::int_plus_one, clippy::manual_is_multiple_of, clippy::too_many_arguments, clippy::collapsible_if, clippy::identity_op, clippy::assign_op_pattern, clippy::unnecessary_cast)]
//! Pin-level scenarios: initialization, mode register programming, write / read round trips in every bank architecture.

mod common;
use common::*;
use lpddr5::command::Cmd;
use lpddr5::{Bits, Kind, Org, Width};

fn assert_clean(b: &Bench) {
    let v = b.dev.violations();
    assert!(v.is_empty(), "unexpected violations: {:#?}", v.iter().map(|v| v.to_string()).collect::<Vec<_>>());
}

#[test]
fn init_and_program_are_clean() {
    let b = Bench::new(Kind::L5, Width::X16, 1250, Org::Bg, 4);
    assert_clean(&b);
    assert_eq!(b.dev.pm(), lpddr5::Pm::Normal);
    assert_eq!(b.dev.latency().wl, 4.max(b.dev.latency().wl));
}

fn roundtrip(kind: Kind, width: Width, tck: u64, org: Org, ckr: u8) {
    let mut b = Bench::new(kind, width, tck, org, ckr);
    assert_clean(&b);
    b.act(1, 0x123);
    b.idle(b.dev.timings().nck("tRCD"));
    let d = pattern(7);
    b.write16(1, 5, &d);
    b.idle(b.wl + 12);
    // read back after tWTR
    b.idle(b.dev.timings().nck("tWTR_L").max(b.dev.timings().nck("tWTR")) + 4);
    let r = b.read16(1, 5);
    assert_clean(&b);
    let mask = if width == Width::X16 { 0xffff } else { 0xff };
    for k in 0..16 {
        assert_eq!(r[k], Bits::known((d[k] as u32) & mask), "UI {k} {kind:?} {org:?} {ckr}:1");
    }
}

#[test]
fn write_read_roundtrip_bg_4to1() {
    roundtrip(Kind::L5, Width::X16, 1250, Org::Bg, 4);
}

#[test]
fn write_read_roundtrip_16b_2to1() {
    roundtrip(Kind::L5, Width::X16, 1250, Org::B16, 2);
}

#[test]
fn write_read_roundtrip_16b_4to1_x8() {
    roundtrip(Kind::L5, Width::X8, 2500, Org::B16, 4);
}

#[test]
fn write_read_roundtrip_5x() {
    roundtrip(Kind::L5X, Width::X16, 938, Org::Bg, 4);
}

#[test]
fn mrr_returns_register() {
    let mut b = Bench::new(Kind::L5, Width::X16, 1250, Org::Bg, 4);
    b.cas(false, true, false);
    let gc = b.gc;
    b.cmd(Cmd::Mrr(8));
    b.idle(b.rl + 10);
    let n = 8;
    let base = (gc + b.rl) * n;
    let v = b.rlog.get(&base).expect("MRR data").0;
    assert_eq!(v.val & 0xff, b.dev.mode_registers().get(8) as u32);
    assert_clean(&b);
}
