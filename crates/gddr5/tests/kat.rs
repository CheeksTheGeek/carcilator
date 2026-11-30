// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Known-answer tests of the data tables (gate KAT-GDDR5): the CRC against an independent polynomial division, the timing resolution
//! per speed bin and density, the parity of `docs/ref/gddr5/timing.toml` with the generated table, the rule classification of every
//! timing row, the command decode of Table 17 and the mode register field decode.

use gddr5::command::{Half, decode};
use gddr5::generated::{DENSITIES, GRADES, PARAMS};
use gddr5::rules::{Class, classify_param};
use gddr5::timing::EXACT;
use gddr5::{Cmd, Config, Density, Mask, ModeRegisters, Timings, Width};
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
    assert_eq!(gddr5::crc::crc8_72(0), 0);
    let mut x: u64 = 0x9E37_79B9_7F4A_7C15;
    for i in 0..4000u32 {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        let hi = (x.rotate_left(i % 61) & 0xFF) as u128;
        let d = ((hi << 64) | x as u128) & ((1u128 << 72) - 1);
        assert_eq!(gddr5::crc::crc8_72(d), crc_div(d), "vector {d:#x}");
    }
    for i in 0..72 {
        assert_eq!(gddr5::crc::crc8_72(1u128 << i), crc_div(1u128 << i), "single bit {i}");
        assert_eq!(gddr5::crc::COLS[i], crc_div(1u128 << i));
    }
    let (a, b) = (0x0001_2345_6789_ABCD_EF01_u128, 0x00FE_DCBA_9876_5432_10FE_u128);
    assert_eq!(gddr5::crc::crc8_72(a ^ b), gddr5::crc::crc8_72(a) ^ gddr5::crc::crc8_72(b));
    // lane_crc packs D[8 pin + u] and D[64 + u]
    let mut dq = [0u8; 8];
    dq[3] = 0x10;
    assert_eq!(gddr5::crc::lane_crc(&dq, 0), gddr5::crc::crc8_72(1u128 << (8 * 3 + 4)));
    assert_eq!(gddr5::crc::lane_crc(&[0; 8], 0x40), gddr5::crc::crc8_72(1u128 << 70));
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
            let refi = if d < 2 { 3_900_000 } else { 1_900_000 };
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
    let text = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/ref/gddr5/timing.toml")).expect("timing.toml");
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
    assert_eq!(names, gen_names, "timing.toml and generated.rs list different parameters (rerun tools/gddr5/gen_timing.py)");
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
    // Half: pin 0 A10, pin 6 A11, pin 7 A8
    let z = Half(0);
    let a8 = Half(1 << 7);
    let a10 = Half(1);
    let a11 = Half(1 << 6);
    let both = Half(1 | (1 << 6));
    assert_eq!(decode([true, false, false, false], z, z, false, false), Cmd::Des);
    assert_eq!(decode(pins(true, true, true), z, z, false, false), Cmd::Nop);
    assert!(matches!(decode(pins(false, false, false), z, z, false, false), Cmd::Mrs { .. }));
    assert!(matches!(decode(pins(false, true, true), z, z, false, false), Cmd::Act { .. }));
    assert!(matches!(decode(pins(true, false, true), z, z, false, false), Cmd::Rd { ap: false, .. }));
    assert!(matches!(decode(pins(true, false, true), a8, z, false, false), Cmd::Rd { ap: true, .. }));
    assert!(matches!(decode(pins(true, false, true), a11, z, false, false), Cmd::Ldff { .. }));
    assert_eq!(decode(pins(true, false, true), both, z, false, false), Cmd::Rdtr);
    assert_eq!(decode(pins(true, false, true), a10, z, false, false), Cmd::Reserved);
    assert!(matches!(decode(pins(true, false, false), z, z, false, false), Cmd::Wr { mask: Mask::None, ap: false, .. }));
    assert!(matches!(decode(pins(true, false, false), a10, z, false, false), Cmd::Wr { mask: Mask::Single, .. }));
    assert!(matches!(decode(pins(true, false, false), a11, z, false, false), Cmd::Wr { mask: Mask::Double, .. }));
    assert!(matches!(decode(pins(true, false, false), Half(a11.0 | a8.0), z, false, false), Cmd::Wr { mask: Mask::Double, ap: true, .. }));
    assert_eq!(decode(pins(true, false, false), both, z, false, false), Cmd::Wrtr);
    assert!(matches!(decode(pins(false, true, false), z, z, false, false), Cmd::Pre { .. }));
    assert_eq!(decode(pins(false, true, false), a8, z, false, false), Cmd::PreAll);
    assert_eq!(decode(pins(false, false, true), z, z, false, false), Cmd::Ref);
    assert!(matches!(decode(pins(false, false, true), z, z, true, false), Cmd::RefPb { .. }));
    assert_eq!(decode(pins(false, false, true), a8, z, true, false), Cmd::Ref);
    // address training: only the SDR command pins decide READ
    assert!(matches!(decode(pins(true, false, true), both, both, false, true), Cmd::Rd { .. }));
    let text = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/ref/gddr5/commands.toml")).expect("commands.toml");
    for s in [
        "DES", "NOP", "MRS", "ACT", "RD", "RDA", "LDFF", "RDTR", "WOM", "WOMA", "WSM", "WSMA", "WDM", "WDMA", "WRTR", "PRE", "PREALL", "REFPB", "REF", "PDE", "PDX",
        "SRE", "SRX",
    ] {
        assert!(text.contains(&format!("symbol = \"{s}\"")), "{s}");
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
