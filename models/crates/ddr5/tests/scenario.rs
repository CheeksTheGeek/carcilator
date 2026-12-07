// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
mod common;
use common::*;
use ddr5::Width;

fn pattern(n: usize, seed: u16, w: u32) -> Vec<u16> {
    let m = ((1u32 << w) - 1) as u16;
    (0..n).map(|i| (seed.wrapping_mul(31).wrapping_add(i as u16 * 77 + 5)) & m).collect()
}

fn roundtrip(w: Width, grade: u32, bin: char, one_n: bool) {
    let c = cfg(w, grade, bin);
    let mut b = ready_with(c, one_n, false);
    let wb = w.bits();
    let bk = bank(1, 1);
    b.act(bk, 0x123);
    let n = b.dev.nck("tRCD") + 2;
    b.idle(n);
    let d = pattern(16, 3, wb);
    b.wr(bk, 0x40, false, false, false, &d, None);
    b.idle(150);
    let rd_t = b.rd(bk, 0x40, false, false);
    b.idle(80);
    b.run_until(b.rise(b.cyc));
    let v = b.dev.take_violations();
    assert!(v.is_empty(), "{}", dump(&v));
    // collect the read data
    let rl = b.dev.rl();
    let start = rd_t + rl * b.tck;
    let ui = b.tck / 2;
    let mut got = vec![];
    for k in 0..16 {
        let t = start + (k / 2) * b.tck + (k % 2) * ui;
        let (_, o) = b.log.iter().find(|(tt, _)| (*tt - t).abs() <= 1).expect("no eval at the UI time");
        assert_eq!(o.dq_oe, (1u32 << wb) - 1, "DQ not driven at UI {k}");
        assert_eq!(o.dq.unk, 0, "UI {k} unknown");
        got.push(o.dq.val as u16);
    }
    assert_eq!(got, d, "{w:?} {grade}{bin} one_n={one_n}");
}

#[test]
fn write_read_roundtrip_x8_4800b_1n() {
    roundtrip(Width::X8, 4800, 'B', true);
}

#[test]
fn write_read_roundtrip_x8_2n() {
    roundtrip(Width::X8, 3200, 'B', false);
}

#[test]
fn write_read_roundtrip_x4_x16() {
    roundtrip(Width::X4, 5600, 'C', true);
    roundtrip(Width::X16, 6400, 'B', true);
}
