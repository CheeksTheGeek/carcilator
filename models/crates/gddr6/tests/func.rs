// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! KAT-GDDR6 and functional scenarios: CRC / EDC, DBI, write masks, x8 / clamshell straps, DRAM info readout, QDR WCK, CA training.
#[allow(dead_code)] // shared bench: each test binary uses a subset of its helpers
mod common;
use common::ctl::*;
use common::ctl2::*;
use common::*;
use gddr6::command::{Cmd, WKind};
use gddr6::{crc, Bits, Density};

fn show(v: &[gddr6::Violation]) -> Vec<String> {
    v.iter().map(|x| x.to_string()).collect()
}

/// Independent bit-serial CRC-8 (x^8 + x^2 + x + 1), D[71] first, seed 0.
fn crc_ref(d: u128) -> u8 {
    let mut r = 0u8;
    for i in (0..72).rev() {
        let fb = ((r >> 7) & 1) ^ ((d >> i) as u8 & 1);
        r <<= 1;
        if fb == 1 {
            r ^= 0x07;
        }
    }
    r
}

#[test]
fn kat_crc() {
    let mut x = 0x1234_5678_9abc_def0_u64;
    for _ in 0..200 {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        let d = ((x as u128) << 8) ^ (x >> 3) as u128;
        let d = d & ((1u128 << 72) - 1);
        assert_eq!(crc::crc72(d), crc_ref(d));
    }
    assert_eq!(crc::crc72(0), 0);
    // all-ones over 72 bits
    assert_eq!(crc::crc72((1u128 << 72) - 1), crc_ref((1u128 << 72) - 1));
    // the half-rate bit 7 differs from the full-rate bit 7 (README Resolved 5)
    let d = 0x1u128;
    assert_eq!(crc::crc72_half(d) & 0x7f, crc::crc72(d) & 0x7f);
}

#[test]
fn kat_timing_resolution() {
    let b = Bench::new(cfg("G16", Density::Gb16));
    let t = b.dev.timings();
    assert_eq!(t.nck("tRC"), (44_000u32).div_ceil(496));
    assert_eq!(t.nck("tRCDRD"), (14_000u32).div_ceil(496));
    assert_eq!(t.ps("tRC"), 44_000);
    let b = Bench::new(cfg("G20", Density::Gb16));
    assert_eq!(b.dev.timings().nck("tRC"), (44_000u32).div_ceil(400));
}

#[test]
fn kat_tables_decode() {
    use gddr6::gen_tables::COMMAND_ROWS;
    // every table row is a distinct named command and the rows cover NOP / MRS / ACT / RD / WR / PRE / REF / training
    let names: Vec<&str> = COMMAND_ROWS.iter().map(|r| r.symbol).collect();
    for s in ["NOP", "MRS", "ACT", "RD", "WOM", "PREpb", "REFab", "LDFF", "RDTR", "WRTR"] {
        assert!(names.iter().any(|n| n.starts_with(s)), "missing {s} in {names:?}");
    }
}

#[test]
fn write_read_edc_crc() {
    let mut b = Bench::new(cfg("G16", Density::Gb16));
    b.bring_up(false);
    b.violations();
    let tim = b.dev.timings().clone();
    let a = b.issue(0, Cmd::Act { bank: 2, row: 7 });
    let w = b.issue_at(0, Cmd::Wr { kind: WKind::Wom, bank: 2, col: 3, ap: false, ce: true }, a + 40 * b.tck);
    let data: [u16; 16] = std::array::from_fn(|k| (k as u16).wrapping_mul(0x2F3D) ^ 0xA5C3);
    b.write_data(0, w, WL, &data, &[[true; 16]; 2]);
    let r = w + (WL as u64 + 2 + 10 + tim.nck("tWTRL") as u64 + 2) * b.tck;
    let r = b.issue_at(0, Cmd::Rd { bank: 2, col: 3, ap: false, ce: true }, r);
    b.run_until(r + (RL as u64 + CRCRL as u64 + 8) * b.tck);
    let v = b.violations();
    assert!(v.is_empty(), "{:#?}", show(&v));
    // expected EDC bits per byte lane
    for lane in 0..2 {
        let dq: [u8; 16] = std::array::from_fn(|k| (data[k] >> (8 * lane)) as u8);
        let exp = crc::edc_bits(&dq, &[true; 16], false);
        let we = b.edc_burst(0, w, WL + CRCWL);
        let re = b.edc_burst(0, r, RL + CRCRL);
        for k in 0..16 {
            assert_eq!((we[k].1 >> lane) & 1 == 1, exp[k], "write EDC lane {lane} beat {k}");
            assert_eq!((re[k].1 >> lane) & 1 == 1, exp[k], "read EDC lane {lane} beat {k}");
            assert_eq!((we[k].0 >> lane) & 1, 1);
        }
    }
}

#[test]
fn dbi_read_inversion_and_write_decode() {
    let mut b = Bench::new(cfg("G16", Density::Gb16));
    b.bring_up(true);
    b.violations();
    let tim = b.dev.timings().clone();
    let a = b.issue(0, Cmd::Act { bank: 1, row: 9 });
    let w = b.issue_at(0, Cmd::Wr { kind: WKind::Wom, bank: 1, col: 0, ap: false, ce: true }, a + 40 * b.tck);
    // array data: byte 0 mostly zero (inverted on the wire), byte 1 mostly one
    let array: [u16; 16] = std::array::from_fn(|k| 0xFF00 | if k % 2 == 0 { 0x01 } else { 0xFE });
    // wire: write DBI encodes the same way: zeros > 4 -> invert
    let mut wire = [0u16; 16];
    let mut dbi = [[true; 16]; 2];
    for k in 0..16 {
        for (lane, lane_dbi) in dbi.iter_mut().enumerate() {
            let v = (array[k] >> (8 * lane)) as u8;
            let (v, d) = if v.count_zeros() > 4 { (!v, false) } else { (v, true) };
            wire[k] |= (v as u16) << (8 * lane);
            lane_dbi[k] = d;
        }
    }
    b.write_data(0, w, WL, &wire, &dbi);
    let r = w + (WL as u64 + 2 + 10 + tim.nck("tWTRL") as u64 + 2) * b.tck;
    let r = b.issue_at(0, Cmd::Rd { bank: 1, col: 0, ap: false, ce: true }, r);
    b.run_until(r + (RL as u64 + 8) * b.tck);
    let v = b.violations();
    assert!(v.is_empty(), "{:#?}", show(&v));
    let rd = b.read_burst(0, r, RL);
    for k in 0..16 {
        assert_eq!((rd[k].0, rd[k].2), (wire[k], (dbi[0][k] as u8) | ((dbi[1][k] as u8) << 1)), "beat {k}");
    }
    // the array holds the decoded value
    let cell = b.dev.memory(0).read(gddr6::Addr { bank: 1, row: 9, col: 0 });
    assert_eq!(cell.val, array);
}

#[test]
fn write_data_mask_wdm() {
    let mut b = Bench::new(cfg("G16", Density::Gb16));
    b.bring_up(false);
    b.violations();
    let a = b.issue(0, Cmd::Act { bank: 3, row: 1 });
    let w1 = b.issue_at(0, Cmd::Wr { kind: WKind::Wom, bank: 3, col: 0, ap: false, ce: true }, a + 40 * b.tck);
    b.write_data(0, w1, WL, &[0x1111; 16], &[[true; 16]; 2]);
    let w2 = b.issue_at(0, Cmd::Wr { kind: WKind::Wdm, bank: 3, col: 0, ap: false, ce: true }, w1 + 12 * b.tck);
    // BST[7:0] on CA[7:0] at the rising edge, BST[15:8] at the falling edge: inhibit beats 0 and 9
    b.raw(0, 0x01, 0x02);
    b.write_data(0, w2, WL, &[0x2222; 16], &[[true; 16]; 2]);
    b.run_until(w2 + (WL as u64 + 8) * b.tck);
    let v = b.violations();
    assert!(v.is_empty(), "{:#?}", show(&v));
    let cell = b.dev.memory(0).read(gddr6::Addr { bank: 3, row: 1, col: 0 });
    for k in 0..16 {
        let want = if k == 0 || k == 9 { 0x1111 } else { 0x2222 };
        assert_eq!(cell.val[k], want, "beat {k}");
    }
}

#[test]
fn x8_straps_disable_lanes() {
    let mut b = Bench::new(cfg("G16", Density::Gb16));
    b.power_up_ex(&PowerOpts { edc: 0, ..Default::default() });
    assert!(b.dev.straps().x8);
    assert!(!b.dev.straps().pc_mode);
    let mut b = Bench::new(cfg("G16", Density::Gb16));
    b.power_up_ex(&PowerOpts { ca6: false, ..Default::default() });
    assert!(b.dev.straps().pc_mode);
}

#[test]
fn info_readout_temperature_and_ids() {
    let mut b = Bench::new(cfg("G16", Density::Gb16));
    b.bring_up(false);
    b.violations();
    b.mrs(0, 3, (0b10 << 10) | (0b10 << 6));
    b.drain();
    let o = b.out.ch[0];
    assert_eq!(o.dq_oe, 0xFFFF);
    assert_eq!(o.dq.val & 0xFF, (45 + 40) / 2);
    b.mrs(0, 3, (0b10 << 10) | (0b01 << 6));
    b.drain();
    let o = b.out.ch[0];
    assert_eq!((o.dq.val >> 8) & 7, 3, "16 Gb density code");
    b.mrs(0, 3, 0b10 << 10);
    b.drain();
    assert_eq!(b.out.ch[0].dq_oe, 0);
    assert!(b.rules().is_empty());
}

#[test]
fn ca_training_reflects_ca_on_dq() {
    let mut b = Bench::new(cfg("G16", Density::Gb16));
    b.bring_up(false);
    b.violations();
    // MR15 OP[3:2] = 01: CA[9:0] at the rising edge
    b.mrs(0, 15, 0b01 << 2);
    b.drain();
    let pat: u16 = 0b10_1100_1011;
    b.q[0].push_back((Slot::Raw(pat, 0), true));
    b.q[0].push_back((Slot::Nop, false));
    b.nops(0, 4);
    b.run_cycles(6);
    let o = b.out.ch[0];
    assert_eq!((o.dq.val & 0xFF) as u16, pat & 0xFF);
    assert_eq!(o.dbi_n.val & 1, ((pat >> 8) & 1) as u32);
    assert_eq!(o.edc.val & 1, ((pat >> 9) & 1) as u32);
    // exit: two CKE_n HIGH cycles, the second with MR15 OP[3:2] = 00
    let (r, f) = gddr6::command::encode(&Cmd::Mrs { mr: 15, op: 0 });
    b.q[0].push_back((Slot::Raw(0, 0), true));
    b.q[0].push_back((Slot::Raw(r, f), true));
    b.nops(0, 20);
    b.drain();
    assert_eq!(b.out.ch[0].dq_oe, 0);
    let rules: Vec<_> = b.rules().iter().map(|r| r.name()).collect();
    assert!(rules.is_empty(), "{rules:?}");
}

#[test]
fn qdr_wck_write_read() {
    let mut b = Bench::new(cfg("G16", Density::Gb16));
    b.qdr = true;
    b.power_up();
    b.init_modes(false);
    b.wck2ck_train();
    b.violations();
    let tim = b.dev.timings().clone();
    let a = b.issue(0, Cmd::Act { bank: 1, row: 5 });
    let w = b.issue_at(0, Cmd::Wr { kind: WKind::Wom, bank: 1, col: 5, ap: false, ce: true }, a + 40 * b.tck);
    let data: [u16; 16] = std::array::from_fn(|k| 0x4000 + k as u16 * 0x0111);
    b.write_data(0, w, WL, &data, &[[true; 16]; 2]);
    let r = w + (WL as u64 + 2 + 10 + tim.nck("tWTRL") as u64 + 2) * b.tck;
    let r = b.issue_at(0, Cmd::Rd { bank: 1, col: 5, ap: false, ce: true }, r);
    b.run_until(r + (RL as u64 + 8) * b.tck);
    let v = b.violations();
    assert!(v.is_empty(), "{:#?}", show(&v));
    let rd = b.read_burst(0, r, RL);
    for k in 0..16 {
        assert_eq!(rd[k].0, data[k], "beat {k}");
    }
}

#[test]
fn read_training_ldff_rdtr_and_write_training() {
    let mut b = Bench::new(cfg("G16", Density::Gb16));
    b.bring_up(false);
    b.violations();
    let a = b.issue(0, Cmd::Act { bank: 0, row: 2 });
    let mut t = a + 60 * b.tck;
    let pat: Vec<u16> = (0..16u16).map(|k| (k * 37 + 5) & 0x3FF).collect();
    for k in 0..16u8 {
        b.issue_at(0, Cmd::Ldff { burst: k, d: pat[k as usize] }, t);
        t += 4 * b.tck;
    }
    let r = b.issue_at(0, Cmd::Rdtr { ce: true }, t + 4 * b.tck);
    b.run_until(r + (RL as u64 + CRCRL as u64 + 8) * b.tck);
    let v = b.violations();
    assert!(v.is_empty(), "{:#?}", show(&v));
    let rd = b.read_burst(0, r, RL);
    for k in 0..16 {
        assert_eq!(rd[k].0 & 0xFF, pat[k] & 0xFF, "beat {k} lane 0");
        assert_eq!((rd[k].0 >> 8) & 0xFF, pat[k] & 0xFF, "beat {k} lane 1 (replicated)");
    }
    // write training: WRTR then RDTR gives the written data back
    let w = b.next_free(0) + 2 * b.tck;
    let w = b.issue_at(0, Cmd::Wrtr { ce: true }, w);
    let data: [u16; 16] = std::array::from_fn(|k| 0x0300 + k as u16 * 0x0101);
    b.write_data(0, w, WL, &data, &[[true; 16]; 2]);
    let r2 = b.issue_at(0, Cmd::Rdtr { ce: true }, w + 30 * b.tck);
    b.run_until(r2 + (RL as u64 + 8) * b.tck);
    let v = b.violations();
    assert!(v.is_empty(), "{:#?}", show(&v));
    let rd = b.read_burst(0, r2, RL);
    for k in 0..16 {
        assert_eq!(rd[k].0, data[k], "write-training beat {k}");
    }
    let _ = Bits::known(0);
}
