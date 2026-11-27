// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Write CRC (JESD79-4C §4.16): KATs against the printed equations, frame layouts, scenarios, error handling.
#![allow(clippy::needless_range_loop)]

mod common;
use common::feat::*;
use common::*;
use ddr4::features::crc::{POLY, crc8_d72, tree_input, write_frame};
use ddr4::{Bits, Rule, Width};

/// The eight XOR equations NewCRC[7:0] of §4.16.1 p.71 (txt 4689-4729), as tap sets of D[71:0].
const SPEC_TAPS: [&[u32]; 8] = [
    &[
        0, 6, 7, 8, 12, 14, 16, 18, 19, 21, 23, 28, 30, 31, 34, 35, 39, 40, 43, 45, 48, 49, 50, 52,
        53, 54, 56, 60, 63, 64, 66, 67, 68, 69,
    ],
    &[
        0, 1, 6, 9, 12, 13, 14, 15, 16, 17, 18, 20, 21, 22, 23, 24, 28, 29, 30, 32, 34, 36, 39, 41,
        43, 44, 45, 46, 48, 51, 52, 55, 56, 57, 60, 61, 63, 65, 66, 70,
    ],
    &[
        0, 1, 2, 6, 8, 10, 12, 13, 15, 17, 22, 24, 25, 28, 29, 33, 34, 37, 39, 42, 43, 44, 46, 47,
        48, 50, 54, 57, 58, 60, 61, 62, 63, 68, 69, 71,
    ],
    &[
        1, 2, 3, 7, 9, 11, 13, 14, 16, 18, 23, 25, 26, 29, 30, 34, 35, 38, 40, 43, 44, 45, 47, 48,
        49, 51, 55, 58, 59, 61, 62, 63, 64, 69, 70,
    ],
    &[
        2, 3, 4, 8, 10, 12, 14, 15, 17, 19, 24, 26, 27, 30, 31, 35, 36, 39, 41, 44, 45, 46, 48, 49,
        50, 52, 56, 59, 60, 62, 63, 64, 65, 70, 71,
    ],
    &[
        3, 4, 5, 9, 11, 13, 15, 16, 18, 20, 25, 27, 28, 31, 32, 36, 37, 40, 42, 45, 46, 47, 49, 50,
        51, 53, 57, 60, 61, 63, 64, 65, 66, 71,
    ],
    &[
        4, 5, 6, 10, 12, 14, 16, 17, 19, 21, 26, 28, 29, 32, 33, 37, 38, 41, 43, 46, 47, 48, 50,
        51, 52, 54, 58, 61, 62, 64, 65, 66, 67,
    ],
    &[
        5, 6, 7, 11, 13, 15, 17, 18, 20, 22, 27, 29, 30, 33, 34, 38, 39, 42, 44, 47, 48, 49, 51,
        52, 53, 55, 59, 62, 63, 65, 66, 67, 68,
    ],
];

/// CRC by the printed equations.
fn spec_crc(d: u128) -> u8 {
    let mut c = 0u8;
    for (k, taps) in SPEC_TAPS.iter().enumerate() {
        let b = taps.iter().fold(0u32, |a, &t| a ^ ((d >> t) as u32 & 1));
        c |= (b as u8) << k;
    }
    c
}

#[test]
fn crc_matches_the_spec_equations() {
    assert_eq!(POLY, 0x07, "x^8 + x^2 + x + 1");
    // Every single-bit input (the CRC is linear with a zero initial value): bit k of the result is set exactly for
    // the equations that contain D[n].
    for n in 0..72 {
        let got = crc8_d72(1u128 << n);
        for k in 0..8 {
            assert_eq!(
                got >> k & 1 == 1,
                SPEC_TAPS[k].contains(&n),
                "D[{n}] in CRC[{k}]"
            );
        }
    }
    // Hand-computed unit vectors: D[0] = x^8 mod p = x^2 + x + 1, then shifted left (x^(n+8) mod p).
    assert_eq!(crc8_d72(1), 0x07);
    assert_eq!(crc8_d72(1 << 1), 0x0e);
    assert_eq!(crc8_d72(1 << 2), 0x1c);
    assert_eq!(crc8_d72(1 << 5), 0xe0);
    assert_eq!(
        crc8_d72(1 << 6),
        0xc7,
        "x^14 mod p = x^7 + x^6 + x^2 + x + 1"
    );
    // Random vectors agree with the printed equations.
    let mut s = 0x1234_5678_9abc_def0u64;
    for _ in 0..2000 {
        s = s
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        let lo = s as u128;
        s = s
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        let d = (lo | (s as u128) << 64) & ((1u128 << 72) - 1);
        assert_eq!(crc8_d72(d), spec_crc(d), "{d:#x}");
    }
    assert_eq!(crc8_d72(0), 0);
}

#[test]
fn bc4_trees_match_the_printed_bc4_equations() {
    // §4.16.7 p.76: the x8 BC4 equations are the BL8 ones with every D[n] outside {8k+0..3, 64..67} forced to 1; with A2 = 1
    // the same positions carry the labels d4..d7 (tree input = transfers 0-3 in both cases).
    let data: Vec<u32> = (0..8)
        .flat_map(|k| (0..4).map(move |i| 8 * k + i))
        .chain(64..68)
        .collect();
    let ones = (1u128 << 72) - 1;
    let base = crc8_d72(ones & !data.iter().fold(0u128, |a, &p| a | 1 << p));
    for &p in &data {
        let d = ones & !data.iter().fold(0u128, |a, &q| a | 1 << q) | 1 << p;
        let diff = crc8_d72(d) ^ base;
        for k in 0..8 {
            assert_eq!(
                diff >> k & 1 == 1,
                SPEC_TAPS[k].contains(&p),
                "BC4 D[{p}] CRC[{k}]"
            );
        }
    }
    // tree_input puts the BC4 transfers at those positions and ones elsewhere.
    let d = tree_input(8, 4, true, |k, ui| (k + ui) % 2 == 0, |ui| ui % 2 == 1);
    for k in 0..8u32 {
        for ui in 0..8u32 {
            let want = if ui < 4 { (k + ui) % 2 == 0 } else { true };
            assert_eq!(d >> (8 * k + ui) & 1 == 1, want, "k {k} ui {ui}");
        }
    }
    for ui in 0..8u32 {
        assert_eq!(
            d >> (64 + ui) & 1 == 1,
            if ui < 4 { ui % 2 == 1 } else { true }
        );
    }
}

/// Expected CRC of a frame by the printed taps: D[8k+i] = DQk at UI i, D[64+i] = DM_n/DBI_n (1 unless used).
fn expect_crc(nbits: u32, ui_n: u32, dm_used: bool, dq: &[u32], dm: &[u32], lane: u32) -> u8 {
    let mut d: u128 = (1u128 << 72) - 1;
    for k in 0..nbits {
        for ui in 0..ui_n {
            let v = dq[ui as usize] >> (8 * lane + k) & 1;
            d = d & !(1u128 << (8 * k + ui)) | (v as u128) << (8 * k + ui);
        }
    }
    if dm_used {
        for ui in 0..ui_n {
            let v = dm[ui as usize] >> lane & 1;
            d = d & !(1u128 << (64 + ui)) | (v as u128) << (64 + ui);
        }
    }
    spec_crc(d)
}

#[test]
fn frame_layouts() {
    let dq8: Vec<u32> = (0..8).map(|i| 0x5a ^ (i * 37)).collect();
    // x8, no DM/DBI: DQk UI8 = CRC[k], UI9 = 1, DM_n 1 in UI8/9, D[71:64] = 1.
    let f = write_frame(Width::X8, false, false, &dq8, &[]);
    assert_eq!(f.len(), 10);
    let crc = expect_crc(8, 8, false, &dq8, &[], 0);
    assert_eq!(f[8].0, crc as u32);
    assert_eq!(f[9], (0xff, 1));
    assert_eq!(f[8].1, 1);
    for i in 0..8 {
        assert_eq!(f[i].0, dq8[i] & 0xff);
    }
    // x8 with DBI: DM_n carries d64..d71.
    let dm: Vec<u32> = (0..8).map(|i| (i as u32 * 5) & 1).collect();
    let f = write_frame(Width::X8, false, true, &dq8, &dm);
    assert_eq!(f[8].0, expect_crc(8, 8, true, &dq8, &dm, 0) as u32);
    assert_ne!(
        f[8].0,
        expect_crc(8, 8, false, &dq8, &[], 0) as u32,
        "D[71:64] feed the tree"
    );
    assert_eq!((f[8].1, f[9].1), (1, 1));
    // x4: 32-input tree, UI8 = CRC[3:0], UI9 = CRC[7:4].
    let dq4: Vec<u32> = (0..8).map(|i| (0xa ^ i) & 0xf).collect();
    let f = write_frame(Width::X4, false, false, &dq4, &[]);
    let crc = expect_crc(4, 8, false, &dq4, &[], 0) as u32;
    assert_eq!(f[8].0, crc & 0xf);
    assert_eq!(f[9].0, crc >> 4);
    // x16: two trees; lower DQ[7:0]/DML_n, upper DQ[15:8]/DMU_n.
    let dq16: Vec<u32> = (0..8).map(|i| 0x1234 + i * 0x0f1f).collect();
    let dm16: Vec<u32> = (0..8).map(|i| (i as u32 * 3) & 3).collect();
    let f = write_frame(Width::X16, false, true, &dq16, &dm16);
    let lo = expect_crc(8, 8, true, &dq16, &dm16, 0) as u32;
    let hi = expect_crc(8, 8, true, &dq16, &dm16, 1) as u32;
    assert_eq!(f[8].0, (hi << 8 | lo) & 0xffff);
    assert_eq!(f[9], (0xffff, 3));
    assert_eq!(f[8].1, 3);
    // BC4 (x8, DBI): UI4-7 = 1 on all pins, tree = transfers 0-3.
    let dq4b: Vec<u32> = (0..4).map(|i| 0x30 + i).collect();
    let dmb: Vec<u32> = vec![0, 1, 0, 1];
    let f = write_frame(Width::X8, true, true, &dq4b, &dmb);
    for ui in 4..8 {
        assert_eq!(f[ui], (0xff, 1));
    }
    assert_eq!(f[8].0, expect_crc(8, 4, true, &dq4b, &dmb, 0) as u32);
    assert_eq!(f[9].0, 0xff);
}

#[test]
fn write_with_crc_every_width_burst_and_option() {
    for width in [Width::X4, Width::X8, Width::X16] {
        for bc4 in [false, true] {
            for (dm, dbi) in [(false, false), (true, false), (false, true)] {
                if width == Width::X4 && (dm || dbi) {
                    continue;
                }
                let mut h = crc_h(width, dm, dbi, "DDR4-2400R");
                h.open(0, 0, 1);
                let n = if bc4 { 4 } else { 8 };
                let dq = data8(width, 1)[..n].to_vec();
                let dmv: Vec<u32> = (0..n)
                    .map(|i| if dm { 3 } else { (i as u32 * 5 + 1) & 3 })
                    .collect();
                let dmu = dm || dbi;
                crc_write(&mut h, bc4, dmu, &dq, &dmv, |_| {});
                h.des(40);
                h.assert_clean();
                assert!(
                    !h.dev.outputs().alert_oe,
                    "no ALERT_n for a good CRC ({width:?} bc4 {bc4})"
                );
                assert!(!h.fs().crc.error_status());
                // Read back.
                let got = read8(&mut h);
                assert_eq!(got.len(), 8);
                let m = (1u32 << width.dq_bits()) - 1;
                for i in 0..n {
                    let mut want = dq[i];
                    if dbi && width != Width::X4 {
                        // DBI_n low inverts the byte: the model stores the inverted data.
                        for l in 0..(width.dm_bits()) {
                            if dmv[i] >> l & 1 == 0 {
                                want ^= 0xff << (8 * l);
                            }
                        }
                    }
                    assert_eq!(
                        got[i],
                        Bits::known(want & m),
                        "{width:?} bc4 {bc4} dm {dm} dbi {dbi} beat {i}"
                    );
                }
                if bc4 {
                    for g in &got[4..] {
                        assert_eq!(g.unk, m, "beats of the other half are unwritten (X)");
                    }
                }
                h.assert_clean();
            }
        }
    }
}

/// Positions of ALERT_n assertion and release in the trace, from the time of the first sample.
fn alert_window(tr: &[(u64, bool, ddr4::PinsOut)]) -> Option<(u64, u64)> {
    let a = tr.iter().find(|x| x.2.alert_oe)?.0;
    let r = tr.iter().find(|x| x.0 > a && !x.2.alert_oe)?.0;
    Some((a, r))
}

#[test]
fn crc_error_alert_pulse_status_and_clear() {
    for (width, bin) in [
        (Width::X8, "DDR4-2400R"),
        (Width::X8, "DDR4-1600J"),
        (Width::X8, "DDR4-3200AA"),
    ] {
        let mut h = crc_h(width, false, false, bin);
        h.open(0, 0, 1);
        let dq = data8(width, 2);
        trace_on();
        let c = crc_write(&mut h, false, false, &dq, &[], |f| f[8].0 ^= 1);
        let wl = h.dev.latency().wl() as u64;
        // End of UI9 = the CK edge first_cycle + 5 (Fig 51).
        let t_ref = h.rise_time(c + wl + 5);
        h.des_x(40);
        let tr = trace_take();
        let (a, r) = alert_window(&tr).unwrap_or_else(|| panic!("no ALERT_n pulse at {bin}"));
        let tm = h.dev.timings().clone();
        let lo = tm.t("tCRC_ALERT").ps as u64;
        let hi = ddr4::features::max_time(&tm, "tCRC_ALERT").unwrap().ps as u64;
        assert!(
            a >= t_ref + lo && a <= t_ref + hi,
            "{bin}: tCRC_ALERT {} ps",
            a - t_ref
        );
        // First crossing at or after t_ref + min.
        assert!(
            a - (t_ref + lo) < h.tck,
            "{bin}: asserted at the first crossing ({} ps late)",
            a - (t_ref + lo)
        );
        let nck = (r - a) as f64 / h.tck as f64;
        assert!((6.0..=10.0).contains(&nck), "{bin}: CRC_ALERT_PW {nck} nCK");
        assert_eq!(h.rules(), [Rule::crc_error].into(), "{}", h.fmt_viol());
        // MR5 A3 and MPR page 1 MPR3[7].
        assert!(h.fs().crc.error_status());
        assert_eq!(h.dev.mode_registers().op[5] >> 3 & 1, 1);
        // Clearing: MRS with A3 = 0.
        h.mrs_set(5, |op| op & !(1 << 3));
        assert!(!h.fs().crc.error_status());
        assert_eq!(h.dev.mode_registers().op[5] >> 3 & 1, 0);
        // A 1 cannot be written.
        h.mrs_set(5, |op| op | 1 << 3);
        assert_eq!(
            h.dev.mode_registers().op[5] >> 3 & 1,
            0,
            "the DRAM blocks setting MR5 A3"
        );
    }
}

#[test]
fn crc_error_dm_blocks_and_without_dm_stores_x() {
    // With DM and CRC the DRAM blocks the write (§4.16.8): the old data stays.
    let mut h = crc_h(Width::X8, true, false, "DDR4-2400R");
    h.open(0, 0, 1);
    let good = data8(Width::X8, 3);
    let dm = vec![0xffu32; 8];
    crc_write(&mut h, false, true, &good, &dm, |_| {});
    h.des(40);
    let bad = data8(Width::X8, 4);
    crc_write(&mut h, false, true, &bad, &dm, |f| f[8].0 ^= 0x10);
    h.des(40);
    assert_eq!(h.rules(), [Rule::crc_error].into());
    h.clear();
    let got = read8(&mut h);
    for i in 0..8 {
        assert_eq!(got[i], Bits::known(good[i]), "write blocked, beat {i}");
    }
    // Without DM the data may or may not have been written (§4.16.5): X.
    let mut h = crc_h(Width::X8, false, false, "DDR4-2400R");
    h.open(0, 0, 1);
    crc_write(&mut h, false, false, &good, &[], |_| {});
    h.des(40);
    crc_write(&mut h, false, false, &bad, &[], |f| f[8].0 ^= 0x10);
    h.des(40);
    assert_eq!(h.rules(), [Rule::crc_error].into());
    h.clear();
    let got = read8(&mut h);
    assert!(got.iter().all(|g| g.unk == 0xff), "{got:?}");
    // x16: only the failing byte lane's tree (lower) is affected; `mask_all_lanes` widens it.
    for mask_all in [false, true] {
        let mut h = crc_h(Width::X16, false, false, "DDR4-2400R");
        h.fs_mut().crc.mask_all_lanes = mask_all;
        h.open(0, 0, 1);
        let d = data8(Width::X16, 5);
        crc_write(&mut h, false, false, &d, &[], |f| f[8].0 ^= 0x0001);
        h.des(40);
        assert_eq!(h.rules(), [Rule::crc_error].into());
        h.clear();
        let got = read8(&mut h);
        for (i, g) in got.iter().enumerate() {
            assert_eq!(g.unk & 0x00ff, 0x00ff, "lower byte is X");
            if mask_all {
                assert_eq!(g.unk, 0xffff);
            } else {
                assert_eq!(*g, Bits::new(d[i] & 0xff00, 0x00ff), "upper byte written");
            }
        }
    }
}

#[test]
fn crc_check_precedes_dbi_inversion_and_x_crc_is_an_error() {
    // CRC covers the data as received (before DBI inversion): inverting a byte and DBI_n together keeps the CRC the
    // controller computed over the *received* bits, which is what write_frame uses.
    let mut h = crc_h(Width::X8, false, true, "DDR4-2400R");
    h.open(0, 0, 1);
    let dq = data8(Width::X8, 6);
    let dm = vec![0u32; 8]; // DBI_n low everywhere: the DRAM inverts every byte when storing.
    crc_write(&mut h, false, true, &dq, &dm, |_| {});
    h.des(40);
    h.assert_clean();
    let got = read8(&mut h);
    for i in 0..8 {
        assert_eq!(got[i], Bits::known(!dq[i] & 0xff));
    }
    // DM_n/DBI_n are not part of the tree when both are disabled: a wrong DBI_n level there does not change the CRC.
    let mut h = crc_h(Width::X8, false, false, "DDR4-2400R");
    h.open(0, 0, 1);
    let f = write_frame(Width::X8, false, false, &dq, &[]);
    let beats: Vec<u32> = f.iter().map(|x| x.0).collect();
    h.write(
        wr(false),
        &beats,
        &WriteOpts {
            dm_n: Some(vec![0; 10]),
            ..WriteOpts::default()
        },
    );
    h.des(40);
    h.assert_clean();
}

#[test]
fn crc_burst_is_five_clocks_on_the_bus() {
    // Two 10 UI bursts cannot overlap: tCCD = 4 is reported (together with the strobe errors the overlap causes),
    // tCCD = 5 is clean.
    for gap in [4u64, 5] {
        let mut h = crc_h(Width::X8, false, false, "DDR4-2400R");
        h.open(0, 0, 1);
        h.open(1, 0, 1);
        let dq = data8(Width::X8, 1);
        let f = write_frame(Width::X8, false, false, &dq, &[]);
        let beats: Vec<u32> = f.iter().map(|x| x.0).collect();
        let c = h.write(wr(false), &beats, &WriteOpts::default());
        h.until(c + gap);
        h.write(
            Cmd::Wr {
                bg: 1,
                ba: 0,
                col: 0,
                ap: false,
                bc4: Some(false),
            },
            &beats,
            &WriteOpts::default(),
        );
        h.des(40);
        if gap == 5 {
            h.assert_clean();
        } else {
            assert!(h.rules().contains(&Rule::tCCD_S), "{}", h.fmt_viol());
        }
    }
}
