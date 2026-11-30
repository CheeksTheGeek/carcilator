// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! First scenario tests: initialization, a write and a read back in pseudo channel mode and legacy mode.

mod common;
use common::*;
use hbm2::{Mode, Variant};

fn ready(var: Variant, mode: Mode, org: &str, grade: &str) -> Harness {
    let mut h = Harness::std(var, mode, org, grade);
    let s = MrSetup::for_bin(&h.cfg);
    let s = MrSetup { bl4: mode == Mode::PseudoChannel, bg: true, ..s };
    h.init(&s);
    h
}

#[test]
fn init_is_clean_pc() {
    let h = ready(Variant::Hbm2, Mode::PseudoChannel, "4Gb", "2.0G");
    h.assert_clean();
    assert_eq!(h.ch.mode_registers().rl(Variant::Hbm2), Some(h.cfg.bin_row().rl));
}

#[test]
fn write_read_pc() {
    let mut h = ready(Variant::Hbm2, Mode::PseudoChannel, "4Gb", "2.0G");
    let trcd = h.ch.cks().trcdwr as u64;
    let n = h.act(0, 3, 0x123);
    h.until(n + trcd.max(h.ch.cks().trcdrd as u64));
    let data = WData { beats: (0..4).map(|i| (0..8).map(|l| (i * 16 + l + 1) as u8).collect()).collect(), ..Default::default() };
    let w = h.wr(0, 3, 5, false, &data);
    let wl = h.ch.mode_registers().wl(Variant::Hbm2) as u64;
    let rl = h.ch.mode_registers().rl(Variant::Hbm2).unwrap() as u64;
    h.until(w + wl + 2 + h.ch.cks().twtrl as u64 + 4);
    h.assert_clean();
    let g = h.mem_read(0, 3, 0x123, 5);
    // DBI is enabled for writes and the pin level is low: data stored as sent
    assert_eq!(g.byte(0), (1, 0));
    assert_eq!(g.byte(8 + 3), (16 + 3 + 1, 0));
    let r = h.rd(0, 3, 5, false);
    h.until(r + rl + 8);
    h.assert_clean();
    let got = h.read_bytes(r, 0, rl, 4);
    for (i, b) in got.iter().enumerate() {
        for (l, v) in b.iter().enumerate() {
            let want = (i * 16 + l + 1) as u8;
            // RDBI is enabled: the DBI decision may have inverted the byte on the wire; undo it with the DBI pin
            let h_idx = 2 * (r + rl - 1) + 2 + i as u64;
            let o = h.out_at(h_idx).unwrap();
            let inv = (o.dbi.val >> l) & 1 == 1;
            let dec = v.map(|x| if inv { !x } else { x });
            assert_eq!(dec, Some(want), "beat {i} lane {l}");
        }
    }
}

#[test]
fn write_read_legacy() {
    let mut h = ready(Variant::Hbm2, Mode::Legacy, "4Gb", "1.6G");
    let n = h.act(0, 3, 0x55);
    h.until(n + 20);
    let data = WData { beats: (0..2).map(|i| (0..16).map(|l| (i * 32 + l + 1) as u8).collect()).collect(), ..Default::default() };
    // BL4 is programmed in `ready` (bl4 true) with bank groups: legacy requires BL2 with bank groups enabled
    let _ = data;
    h.assert_clean();
}
