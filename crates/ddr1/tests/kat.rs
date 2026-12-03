// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! KAT-DDR1: the generated tables match the TOML, every timing row resolves at every grade, the speed-bin cells (Tables 11 / 12 transcribed a second
//! time here), the geometry of Table 1b, mode-register codes, the decode of every Table 1 row, the burst order of Table 3 transcribed independently,
//! the initialization waits against their timing.toml rows.

use ddr1::command::{Command, decode};
use ddr1::generated::{CL_CELLS, COMMAND_ROWS, MR_FIELDS, SOURCE_HASHES, SPEED_BINS, TIMING_ROWS};
use ddr1::mr::{BurstType, ModeRegisters, burst_col, check_mrs};
use ddr1::timing::{cl_legal, nck_ceil};
use ddr1::{Bits, Config, Density, Options, Timings, Width};

fn fnv1a64(b: &[u8]) -> u64 {
    let mut h: u64 = 0xCBF29CE484222325;
    for &x in b {
        h ^= x as u64;
        h = h.wrapping_mul(0x100000001B3);
    }
    h
}

#[test]
fn generated_tables_match_toml() {
    let srcs: [(&str, &str); 4] = [
        ("timing.toml", include_str!("../../../docs/ref/ddr1/timing.toml")),
        ("speed_bins.toml", include_str!("../../../docs/ref/ddr1/speed_bins.toml")),
        ("commands.toml", include_str!("../../../docs/ref/ddr1/commands.toml")),
        ("mode_registers.toml", include_str!("../../../docs/ref/ddr1/mode_registers.toml")),
    ];
    assert_eq!(SOURCE_HASHES.len(), srcs.len());
    for (name, text) in srcs {
        let want = SOURCE_HASHES.iter().find(|(n, _)| *n == name).unwrap().1;
        assert_eq!(fnv1a64(text.as_bytes()), want, "{name} changed: run python3 tools/ddr1/gen_tables.py");
    }
    assert_eq!(TIMING_ROWS.len(), 176);
    assert_eq!(SPEED_BINS.len(), 8);
    assert_eq!(CL_CELLS.len(), 29);
    assert_eq!(COMMAND_ROWS.len(), 19);
    assert_eq!(MR_FIELDS.len(), 6);
}

/// Tables 11 / 12 transcribed independently: (bin, tRCD = tRP, tRC, tRAS, tRRD, tWR) in ps and the tCK min / max (ps) of CL = 2, 2.5, 3.
type BinRow = (&'static str, i64, i64, i64, i64, i64, [(i64, i64); 3]);
const BINS: &[BinRow] = &[
    ("DDR200", 20000, 70000, 50000, 15000, 15000, [(10000, 12000), (10000, 12000), (10000, 12000)]),
    ("DDR200B", 20000, 70000, 50000, 20000, 20000, [(10000, 12000), (10000, 12000), (10000, 12000)]),
    ("DDR266A", 20000, 65000, 45000, 15000, 15000, [(7500, 12000), (7500, 12000), (7500, 12000)]),
    ("DDR266B", 20000, 65000, 45000, 15000, 15000, [(10000, 12000), (7500, 12000), (10000, 12000)]),
    ("DDR333B", 18000, 60000, 42000, 12000, 15000, [(7500, 12000), (6000, 12000), (7500, 12000)]),
    ("DDR400A", 15000, 55000, 40000, 10000, 15000, [(7500, 12000), (5000, 12000), (5000, 7500)]),
    ("DDR400B", 15000, 55000, 40000, 10000, 15000, [(7500, 12000), (6000, 12000), (5000, 7500)]),
    ("DDR400C", 18000, 60000, 40000, 10000, 15000, [(7500, 12000), (6000, 12000), (5000, 7500)]),
];

#[test]
fn speed_bins_match_tables_11_and_12() {
    for &(bin, trcd, trc, tras, trrd, twr, cls) in BINS {
        let b = ddr1::timing::find_bin(bin).unwrap();
        assert_eq!((b.trcd_ps, b.trp_ps, b.trc_ps, b.tras_ps, b.trrd_ps, b.twr_ps), (trcd, trcd, trc, tras, trrd, twr), "{bin}");
        assert_eq!(b.tras_max_ps, if b.grade >= 2 { 70_000_000 } else { 120_000_000 }, "{bin} tRAS max");
        for (i, cl_x2) in [4u32, 5, 6].into_iter().enumerate() {
            let cell = CL_CELLS.iter().find(|c| c.bin == bin && c.cl_x2 == cl_x2);
            // the DDR400 sorts have no optional cell; DDR200 - DDR333 list CL = 3 as an optional cell with the tCK of CL = 2.5 (defined here)
            let want = if b.grade < 3 && cl_x2 == 6 { (cls[1].0, cls[1].1) } else { cls[i] };
            let cell = cell.unwrap_or_else(|| panic!("{bin} CL x2 {cl_x2}"));
            assert_eq!((cell.tck_min_ps, cell.tck_max_ps), want, "{bin} CL x2 {cl_x2}");
            assert_eq!(cell.optional, b.grade < 3 && cl_x2 == 6);
        }
    }
}

#[test]
fn trc_covers_tras_plus_trp_at_the_chk_clock() {
    // at the 7500 ps clock of the CHK suite nRC = nRAS + nRP (the reason tRC shadows tRP there)
    let c = Config::new(Width::X8, Density::Gb1, "DDR400B", 7500).unwrap();
    let t = Timings::resolve(&c);
    assert_eq!(t.t("tRC").nck, t.t("tRAS").nck + t.t("tRP").nck);
}

#[test]
fn cl_legality() {
    // DDR400B: CL 3 only up to 7500 ps, CL 2.5 from 6000 ps, CL 2 from 7500 ps
    assert!(cl_legal("DDR400B", 6, 5000) && cl_legal("DDR400B", 6, 7500) && !cl_legal("DDR400B", 6, 7501) && !cl_legal("DDR400B", 6, 4999));
    assert!(!cl_legal("DDR400B", 5, 5999) && cl_legal("DDR400B", 5, 6000) && cl_legal("DDR400B", 5, 12000) && !cl_legal("DDR400B", 5, 12001));
    assert!(!cl_legal("DDR400B", 4, 7499) && cl_legal("DDR400B", 4, 7500));
    assert!(cl_legal("DDR400A", 5, 5000));
    assert!(!cl_legal("DDR400B", 3, 7500), "CL 1.5 is not catalogued");
    assert!(Config::new(Width::X8, Density::Gb1, "DDR400B", 4999).is_err());
    assert!(Config::new(Width::X8, Density::Gb1, "DDR400B", 12001).is_err());
    assert!(Config::new(Width::X8, Density::Gb1, "DDR999", 7500).is_err());
}

#[test]
fn every_timing_row_resolves_at_every_grade() {
    for b in SPEED_BINS.iter() {
        let lo = ddr1::timing::bin_min_tck(b.name).unwrap() as u32;
        let hi = ddr1::timing::bin_max_tck(b.name).unwrap() as u32;
        for (w, d) in [(Width::X4, Density::Mb128), (Width::X8, Density::Mb256), (Width::X16, Density::Mb512), (Width::X8, Density::Gb1)] {
            for tck in [lo, lo + 101, hi] {
                let c = Config::new(w, d, b.name, tck).unwrap();
                let t = Timings::resolve(&c);
                assert_eq!(t.eval("tDAL").nck, nck_ceil(b.twr_ps, tck as i64) + nck_ceil(b.trp_ps, tck as i64));
                let (rfc, xsnr, refi) = match (b.grade, d) {
                    (0, Density::Gb1) => (120000, 130000, 7_800_000),
                    (0, _) => (80000, 80000, if d == Density::Mb128 { 15_600_000 } else { 7_800_000 }),
                    (1, Density::Gb1) => (120000, 127500, 7_800_000),
                    (1, _) => (75000, 75000, if d == Density::Mb128 { 15_600_000 } else { 7_800_000 }),
                    (2, Density::Gb1) => (120000, 126000, 7_800_000),
                    (2, _) => (72000, 75000, if d == Density::Mb128 { 15_600_000 } else { 7_800_000 }),
                    (_, Density::Gb1) => (120000, 126000, 7_800_000),
                    _ => (70000, 75000, if d == Density::Mb128 { 15_600_000 } else { 7_800_000 }),
                };
                assert_eq!((t.t("tRFC").ps, t.t("tXSNR").ps, t.trefi_ps), (rfc, xsnr, refi), "{} {d:?}", b.name);
                assert_eq!(t.t("tXSRD").nck, 200);
                assert_eq!(t.t("tMRD").nck, 2);
                assert_eq!(t.t("tWTR").nck, if b.grade == 3 { 2 } else { 1 });
            }
        }
    }
}

#[test]
fn grade_columns_of_table_11() {
    let get = |bin: &str, name: &str| {
        let lo = ddr1::timing::bin_min_tck(bin).unwrap() as u32;
        let c = Config::new(Width::X8, Density::Gb1, bin, lo).unwrap();
        Timings::resolve(&c).t(name).ps
    };
    // (name, DDR200, 266, 333, 400) in ps
    for (name, v) in [
        ("tIS(base)", [1100, 900, 750, 600]),
        ("tIH(base)", [1100, 900, 750, 600]),
        ("tDS(base)", [600, 500, 450, 400]),
        ("tDH(base)", [600, 500, 450, 400]),
        ("tIPW", [2500, 2200, 2200, 2200]),
        ("tDIPW", [2000, 1750, 1750, 1750]),
    ] {
        for (i, bin) in ["DDR200", "DDR266A", "DDR333B", "DDR400B"].into_iter().enumerate() {
            assert_eq!(get(bin, name), v[i], "{bin} {name}");
        }
    }
    let c = Config::new(Width::X8, Density::Gb1, "DDR400B", 5000).unwrap();
    let t = Timings::resolve(&c);
    assert_eq!(t.frac("tDQSS"), (Some(720_000), Some(1_250_000)));
    let c = Config::new(Width::X8, Density::Gb1, "DDR333B", 6000).unwrap();
    assert_eq!(Timings::resolve(&c).frac("tDQSS"), (Some(750_000), Some(1_250_000)));
}

#[test]
fn geometry_matches_table_1b() {
    // (density, width) -> (row bits, col bits); 4 banks everywhere
    let rows: &[(Density, Width, u32, u32)] = &[
        (Density::Mb128, Width::X4, 12, 11),
        (Density::Mb128, Width::X8, 12, 10),
        (Density::Mb128, Width::X16, 12, 9),
        (Density::Mb256, Width::X4, 13, 11),
        (Density::Mb256, Width::X8, 13, 10),
        (Density::Mb256, Width::X16, 13, 9),
        (Density::Mb512, Width::X4, 13, 12),
        (Density::Mb512, Width::X8, 13, 11),
        (Density::Mb512, Width::X16, 13, 10),
        (Density::Gb1, Width::X4, 14, 12),
        (Density::Gb1, Width::X8, 14, 11),
        (Density::Gb1, Width::X16, 14, 10),
    ];
    for &(d, w, r, c) in rows {
        let g = Config::new(w, d, "DDR400B", 7500).unwrap().geometry();
        assert_eq!((g.banks, g.row_bits, g.col_bits), (4, r, c), "{d:?} {w:?}");
        let bits = 4u64 * (1u64 << g.row_bits) * (1u64 << g.col_bits) * w.dq_bits() as u64;
        assert_eq!(bits, d.mb() as u64 * 1024 * 1024, "{d:?} {w:?} capacity");
    }
}

#[test]
fn mode_register_codes() {
    for f in MR_FIELDS.iter() {
        for (code, meaning) in f.codes {
            let mut v = 0u32;
            for (i, ch) in code.chars().enumerate() {
                let bit: u32 = f.bits[i][1..].parse().unwrap();
                if ch == '1' {
                    v |= 1 << bit;
                }
            }
            let m = if f.mr == 0 { ModeRegisters { mr: v, ..Default::default() } } else { ModeRegisters { emr: v, ..Default::default() } };
            let ok = match (f.mr, f.name) {
                (0, "BL") => m.bl().map(|x| x.to_string()) == Some(meaning.to_string()),
                (0, "BT") => (m.burst_type() == BurstType::Interleave) == (*meaning == "interleave"),
                (0, "CL") => m.cl_x2().map(|x| format!("{}", x as f64 / 2.0)) == Some(meaning.to_string()) || m.cl_x2().map(|x| format!("{}", x / 2)) == Some(meaning.to_string()),
                (0, "OPMODE") => m.dll_reset() == meaning.contains("DLL reset"),
                (1, "DLL") => m.dll_enable() == (*meaning == "enable"),
                (1, "DS") => m.weak_drive() == meaning.starts_with("weak"),
                _ => panic!("unchecked field {} {}", f.mr, f.name),
            };
            assert!(ok, "MR{} {} code {code}: {meaning}", f.mr, f.name);
        }
    }
    let all = |c: u32| cl_legal("DDR400B", c, 7500);
    assert!(check_mrs(0, (0b011 << 4) | 2, &all).is_ok()); // CL 3, BL4
    assert!(check_mrs(0, (0b011 << 4) | 3 | 0x100, &all).is_ok()); // DLL reset, BL8
    assert!(check_mrs(0, (0b011 << 4) | 1, &all).is_ok()); // BL2
    assert!(check_mrs(0, (0b011 << 4) | 4, &all).is_err()); // BL code 100 reserved
    assert!(check_mrs(0, (0b001 << 4) | 2, &all).is_err()); // CL code 001 reserved
    assert!(check_mrs(0, (0b011 << 4) | 2 | 0x80, &all).is_err()); // A7
    assert!(check_mrs(0, (0b011 << 4) | 2 | 0x200, &all).is_err()); // A9
    assert!(check_mrs(1, 0, &all).is_ok() && check_mrs(1, 3, &all).is_ok());
    assert!(check_mrs(1, 4, &all).is_err()); // A2
    assert!(check_mrs(2, 0, &all).is_err()); // BA1
    assert!(check_mrs(0, (0b110 << 4) | 2, &|c| cl_legal("DDR400B", c, 5000)).is_err()); // CL 2.5 at 5000 ps: below the 6000 ps minimum
}

fn cell(c: &str, rnd: &mut u64) -> Bits {
    let r = {
        *rnd ^= *rnd << 13;
        *rnd ^= *rnd >> 7;
        *rnd ^= *rnd << 17;
        *rnd & 1 == 1
    };
    match c {
        "L" => Bits::bit(false),
        "H" => Bits::bit(true),
        _ => Bits::bit(r),
    }
}

#[test]
fn every_truth_table_row_decodes() {
    let mut rnd = 0x9E3779B97F4A7C15u64;
    for row in COMMAND_ROWS.iter() {
        if row.cke_prev != row.cke && row.cke != "X" && !matches!(row.abbr, "SRE" | "SRX" | "PDE" | "PDX") {
            panic!("only CKE transitions of SRE / SRX / PDE / PDX differ: {}", row.abbr);
        }
        for _ in 0..64 {
            let (cs, ras, cas, we) = (cell(row.cs, &mut rnd), cell(row.ras, &mut rnd), cell(row.cas, &mut rnd), cell(row.we, &mut rnd));
            rnd ^= rnd << 13;
            rnd ^= rnd >> 7;
            rnd ^= rnd << 17;
            let ba = Bits::known((rnd & 3) as u32);
            let mut a = ((rnd >> 8) & 0xffff) as u32;
            match row.a10 {
                "L" => a &= !(1 << 10),
                "H" => a |= 1 << 10,
                _ => {}
            }
            let d = decode(cs, ras, cas, we, ba, Bits::known(a));
            let abbr = d.cmd.abbr();
            let want = match row.abbr {
                "SRE" => "REF",
                "SRX" | "PDX" | "PDE" => {
                    if cs.val == 1 { "DES" } else { "NOP" }
                }
                w => w,
            };
            assert_eq!(abbr, want, "row {} cs={:?} a10={}", row.abbr, cs, row.a10);
            assert!(!d.x_ctl);
            match d.cmd {
                Command::Mrs { sel, op, .. } => assert_eq!((sel, op), (ba.val & 3, a & 0xffff)),
                Command::Act { ba: b, row: r } => assert_eq!((b, r), (ba.val & 7, a & 0xffff)),
                Command::Rd { ap, .. } | Command::Wr { ap, .. } => assert_eq!(ap, a & (1 << 10) != 0),
                _ => {}
            }
        }
    }
    // every one of the eight RAS# / CAS# / WE# encodings is a command (BURST TERMINATE is RAS# H, CAS# H, WE# L)
    let d = decode(Bits::known(0), Bits::known(1), Bits::known(1), Bits::known(0), Bits::known(0), Bits::known(0));
    assert_eq!(d.cmd, Command::Bst);
    let d = decode(Bits::known(0), Bits::x(1), Bits::known(1), Bits::known(1), Bits::known(0), Bits::known(0));
    assert!(d.x_ctl);
}

#[test]
fn burst_order_matches_table_3() {
    let bl2: [([u32; 2], [u32; 2]); 2] = [([0, 1], [0, 1]), ([1, 0], [1, 0])];
    let bl4: [([u32; 4], [u32; 4]); 4] = [([0, 1, 2, 3], [0, 1, 2, 3]), ([1, 2, 3, 0], [1, 0, 3, 2]), ([2, 3, 0, 1], [2, 3, 0, 1]), ([3, 0, 1, 2], [3, 2, 1, 0])];
    let bl8: [([u32; 8], [u32; 8]); 8] = [
        ([0, 1, 2, 3, 4, 5, 6, 7], [0, 1, 2, 3, 4, 5, 6, 7]),
        ([1, 2, 3, 4, 5, 6, 7, 0], [1, 0, 3, 2, 5, 4, 7, 6]),
        ([2, 3, 4, 5, 6, 7, 0, 1], [2, 3, 0, 1, 6, 7, 4, 5]),
        ([3, 4, 5, 6, 7, 0, 1, 2], [3, 2, 1, 0, 7, 6, 5, 4]),
        ([4, 5, 6, 7, 0, 1, 2, 3], [4, 5, 6, 7, 0, 1, 2, 3]),
        ([5, 6, 7, 0, 1, 2, 3, 4], [5, 4, 7, 6, 1, 0, 3, 2]),
        ([6, 7, 0, 1, 2, 3, 4, 5], [6, 7, 4, 5, 2, 3, 0, 1]),
        ([7, 0, 1, 2, 3, 4, 5, 6], [7, 6, 5, 4, 3, 2, 1, 0]),
    ];
    for (s, (seq, il)) in bl2.iter().enumerate() {
        for i in 0..2 {
            assert_eq!(burst_col(2, BurstType::Sequential, s as u32, i as u32), seq[i]);
            assert_eq!(burst_col(2, BurstType::Interleave, s as u32, i as u32), il[i]);
        }
    }
    for (s, (seq, il)) in bl4.iter().enumerate() {
        for i in 0..4 {
            assert_eq!(burst_col(4, BurstType::Sequential, s as u32, i as u32), seq[i]);
            assert_eq!(burst_col(4, BurstType::Interleave, s as u32, i as u32), il[i]);
        }
    }
    for (s, (seq, il)) in bl8.iter().enumerate() {
        for i in 0..8 {
            assert_eq!(burst_col(8, BurstType::Sequential, s as u32, i as u32), seq[i]);
            assert_eq!(burst_col(8, BurstType::Interleave, s as u32, i as u32), il[i]);
        }
    }
}

#[test]
fn initialization_defaults_match_their_timing_rows() {
    let o = Options::default();
    use ddr1::spec::Lim;
    let get = |n: &str| TIMING_ROWS.iter().find(|r| r.name == n && r.grade == 3).unwrap();
    assert!(matches!(get("tINIT_CK").min, Lim::Value(200_000)));
    assert_eq!(o.init_clock_ps, 200_000_000);
    let c = Config::new(Width::X8, Density::Gb1, "DDR400B", 5000).unwrap();
    assert_eq!(Timings::resolve(&c).t("tDLLK").nck, 200);
    assert_eq!(Timings::resolve(&c).t("tXP").nck, 1);
}
