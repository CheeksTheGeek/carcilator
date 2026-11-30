// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Known-answer tests of the data tables (gate KAT-GDDR5X): the CRC against an independent polynomial division, the timing resolution
//! per speed bin and density, the parity of `docs/ref/gddr5x/timing.toml` with the generated table, the rule classification of every
//! timing row, the command decode of Table 17 and the mode register field decode.

use gddr5x::command::{Half, decode};
use gddr5x::WHalf;
use gddr5x::generated::{DENSITIES, GRADES, PARAMS};
use gddr5x::rules::{Class, classify_param};
use gddr5x::timing::EXACT;
use gddr5x::{Cmd, Config, Density, Mask, ModeRegisters, Timings, Width};
use std::collections::BTreeSet;

/// The CRC of 72 bits by polynomial long division (x^8 + x^2 + x + 1, seed 0, D[71] first), written independently of `crc.rs`.
fn crc_div(d: u128) -> u8 {
    let mut rem: u16 = 0;
    for k in (0..72).rev() {
        rem = (rem << 1) | ((d >> k) & 1) as u16;
        if rem & 0x100 != 0 {
            rem ^= 0x107;
        }
    }
    // CRC = (D * x^8) mod G: eight more zero bits flush the message through the division
    for _ in 0..8 {
        rem <<= 1;
        if rem & 0x100 != 0 {
            rem ^= 0x107;
        }
    }
    rem as u8
}

#[test]
fn kat_crc_equals_the_polynomial_division() {
    assert_eq!(gddr5x::crc::crc8_72(0), 0);
    let mut x: u64 = 0x9E37_79B9_7F4A_7C15;
    for i in 0..4000u32 {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        let hi = (x.rotate_left(i % 61) & 0xFF) as u128;
        let d = ((hi << 64) | x as u128) & ((1u128 << 72) - 1);
        assert_eq!(gddr5x::crc::crc8_72(d), crc_div(d), "vector {d:#x}");
    }
    for i in 0..72 {
        assert_eq!(gddr5x::crc::crc8_72(1u128 << i), crc_div(1u128 << i), "single bit {i}");
        assert_eq!(gddr5x::crc::COLS[i], crc_div(1u128 << i));
    }
    let (a, b) = (0x0001_2345_6789_ABCD_EF01_u128, 0x00FE_DCBA_9876_5432_10FE_u128);
    assert_eq!(gddr5x::crc::crc8_72(a ^ b), gddr5x::crc::crc8_72(a) ^ gddr5x::crc::crc8_72(b));
    // lane_crc packs D[8 pin + u] and D[64 + u]
    let mut dq = [0u8; 8];
    dq[3] = 0x10;
    assert_eq!(gddr5x::crc::lane_crc(&dq, 0), gddr5x::crc::crc8_72(1u128 << (8 * 3 + 4)));
    assert_eq!(gddr5x::crc::lane_crc(&[0; 8], 0x40), gddr5x::crc::crc8_72(1u128 << 70));
}

#[test]
fn kat_timing_resolution_per_bin_and_density() {
    for (g, (gname, tck)) in GRADES.iter().enumerate() {
        for (d, dname) in DENSITIES.iter().enumerate() {
            let dens = Density::ALL[d];
            assert_eq!(dens.name(), *dname);
            let cfg = Config::new(Width::X32, false, dens, g);
            assert_eq!(cfg.tck_ps, *tck, "{gname}");
            let t = Timings::resolve(&cfg);
            assert_eq!(t.min_ps("tCK"), *tck, "{gname} {dname}: tCK is the bin");
            for p in PARAMS {
                let class = classify_param(p.rule);
                assert!(class.is_some(), "{} names an unknown rule {}", p.name, p.rule);
                let lim = t.get(p.name);
                if let (Some(Class::Rule(_)), Some(m)) = (class, lim.min)
                    && matches!(p.unit, "ns" | "us" | "ms")
                    && !EXACT.contains(&p.name)
                    && p.name != "tDAL"
                {
                    assert_eq!(m % tck, 0, "{gname} {dname} {}: {m} ps is not a whole number of clocks", p.name);
                }
            }
            // Table 7: tREFI 3.9 us (512 Mb, 1 Gb), 1.9 us (2 Gb and above); tPD max and tREFIPB follow
            let refi = 1_900_000; // Table 3: refresh period 1.9 us at every density
            assert_eq!(t.max_ps("tREFI"), refi, "{gname} {dname}");
            assert_eq!(t.max_ps("tPDmax"), 9 * refi);
            assert_eq!(t.max_ps("tREFIPB"), refi / 16);
            assert_eq!(t.min_ps("tDAL"), t.min_ps("tWR") + t.min_ps("tRP"));
            assert_eq!(t.min_ps("tXS"), (t.min_ps("tRFC") + 10_000 + tck - 1) / tck * tck);
        }
    }
}

#[test]
fn kat_timing_toml_matches_the_generated_table() {
    let text = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/ref/gddr5x/timing.toml")).expect("timing.toml");
    let mut names = BTreeSet::new();
    let mut rules = std::collections::BTreeMap::new();
    let mut cur = None;
    for l in text.lines() {
        if let Some(v) = l.strip_prefix("name = \"") {
            let n = v.trim_end_matches('"').to_string();
            names.insert(n.clone());
            cur = Some(n);
        } else if let Some(v) = l.strip_prefix("rule = \"") {
            rules.insert(cur.clone().expect("name before rule"), v.trim_end_matches('"').to_string());
        }
    }
    let gen_names: BTreeSet<String> = PARAMS.iter().map(|p| p.name.to_string()).collect();
    assert_eq!(names, gen_names, "timing.toml and generated.rs list different parameters (rerun tools/gddr5x/gen_timing.py)");
    for p in PARAMS {
        assert_eq!(rules[p.name], p.rule, "{}", p.name);
        assert!(!p.cite.is_empty(), "{} has no citation", p.name);
    }
}

fn pins(ras: bool, cas: bool, we: bool) -> [bool; 4] {
    [false, ras, cas, we]
}

#[test]
fn kat_command_truth_table() {
    // Half: pin 0 A10, pin 6 A11, pin 9 A8 (ten pins, Table 2); there is no CS_n: NOP = H H H
    let z = Half(0);
    let a8 = Half(1 << 9);
    let a10 = Half(1);
    let a11 = Half(1 << 6);
    let both = Half(1 | (1 << 6));
    let d = |p: [bool; 4], f: Half, s: Half| decode(p, f, s, false);
    assert_eq!(d(pins(true, true, true), z, z), Cmd::Nop);
    assert!(matches!(d(pins(false, false, false), z, z), Cmd::Mrs { .. }));
    assert!(matches!(d(pins(false, true, true), z, z), Cmd::Act { .. }));
    assert!(matches!(d(pins(true, false, true), z, z), Cmd::Rd { ap: false, .. }));
    assert!(matches!(d(pins(true, false, true), a8, z), Cmd::Rd { ap: true, .. }));
    assert!(matches!(d(pins(true, false, true), a11, z), Cmd::Ldff { .. }));
    assert_eq!(d(pins(true, false, true), both, z), Cmd::Rdtr);
    assert_eq!(d(pins(true, false, true), a10, z), Cmd::Reserved);
    assert!(matches!(d(pins(true, false, false), z, z), Cmd::Wr { mask: Mask::None, ap: false, half: WHalf::Both, .. }));
    assert!(matches!(d(pins(true, false, false), a10, z), Cmd::Wr { mask: Mask::Single, .. }));
    assert!(matches!(d(pins(true, false, false), a11, z), Cmd::Wr { mask: Mask::Double, .. }));
    assert_eq!(d(pins(true, false, false), both, z), Cmd::Wrtr);
    // WOML / WOMU: RAS_n H, CAS_n H, WE_n L, A10 selects the upper bytes
    assert!(matches!(d(pins(true, true, false), z, z), Cmd::Wr { half: WHalf::Lower, ap: false, .. }));
    assert!(matches!(d(pins(true, true, false), Half(a10.0 | a8.0), z), Cmd::Wr { half: WHalf::Upper, ap: true, .. }));
    assert_eq!(d(pins(true, true, false), a11, z), Cmd::Reserved);
    assert!(matches!(d(pins(false, true, false), z, z), Cmd::Pre { .. }));
    assert_eq!(d(pins(false, true, false), a8, z), Cmd::PreAll);
    assert!(matches!(d(pins(false, false, true), z, z), Cmd::RefPb { .. }));
    assert_eq!(d(pins(false, false, true), a8, z), Cmd::Ref);
    // address training: only the SDR command pins decide READ
    assert!(matches!(decode(pins(true, false, true), both, both, true), Cmd::Rd { .. }));
    // field extraction: ACT row A0..A15, the two column addresses
    let f = Half(1 << 9 | 1 << 7 | 1 << 8);
    let s = Half(1 << 9 | 1 << 8 | 0x41);
    assert_eq!(gddr5x::command::row(f, s), 0x41 | 0x80 | 0x100 | 0x1000 | 0x4000 | 0x8000);
    let c = gddr5x::command::column(Half(1 << 1 | 1 << 8), Half(1 << 9 | 1 << 7 | 0x45));
    assert_eq!(c & 0x7F, 0x45);
    assert_eq!(c >> 7, 0b01_1011);
    let text = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/ref/gddr5x/commands.toml")).expect("commands.toml");
    for sym in [
        "NOP", "MRS", "ACT", "RD", "RDA", "LDFF", "RDTR", "WOM", "WOMA", "WSM", "WSMA", "WDM", "WDMA", "WRTR", "WOML", "WOMLA", "WOMU", "WOMUA", "PRE", "PREALL",
        "REFPB", "REF", "PDE", "PDX", "SRE", "SRX",
    ] {
        assert!(text.contains(&format!("symbol = \"{sym}\"")), "{sym}");
    }
}

#[test]
fn kat_mode_register_fields() {
    let mut m = ModeRegisters::default();
    assert_eq!(m.reg[4] & 0xF, 0xF, "MR4 A3:A0 reset to 1111");
    // MR0: WLmrs A2:A0, CLmrs = 5 + A6:A3 (+16 with MR8 A0), WR = 4 + A11:A8 (+16 with MR8 A1)
    m.reg[0] = 0b1001_0010_1011;
    assert_eq!(m.wlmrs(), 3);
    assert_eq!(m.clmrs(), 5 + 0b0101);
    assert_eq!(m.wr(), 4 + 0b1001);
    m.reg[8] = 0b11;
    assert_eq!(m.clmrs(), 5 + 0b0101 + 16);
    assert_eq!(m.wr(), 4 + 0b1001 + 16);
    // MR1: RDBI / WDBI / ABI are active low
    m.reg[1] = 0;
    assert!(m.rdbi() && m.wdbi() && m.abi());
    m.reg[1] = 0b111 << 8;
    assert!(!m.rdbi() && !m.wdbi() && !m.abi());
    m.reg[1] = 0b1000;
    assert_eq!(m.data_term(), 120);
    m.reg[1] = 0b0100 | 0b0001_0000;
    assert_eq!(m.data_term(), 60);
    assert_eq!(m.cmd_term(0), 60);
    m.reg[3] = 0b11 << 6;
    assert_eq!(m.info(), 3);
}
