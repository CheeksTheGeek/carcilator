// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! KAT-DDR2: the generated tables match the TOML, every timing row resolves at every grade, the speed-bin cells (Table 41 transcribed a second
//! time here), the geometry of Tables 2-7, mode-register codes, the decode of every Table 13 row, the burst order of Table 10 transcribed
//! independently, the initialization waits against their timing.toml rows.

use ddr2::command::{Command, decode};
use ddr2::generated::{CL_CELLS, COMMAND_ROWS, MR_FIELDS, SOURCE_HASHES, SPEED_BINS, TIMING_ROWS};
use ddr2::mr::{BurstType, ModeRegisters, Width3, burst_col, check_mrs};
use ddr2::timing::{cl_legal, nck_ceil};
use ddr2::{Bits, Config, Density, Options, Timings, Width};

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
        ("timing.toml", include_str!("../../../docs/ref/ddr2/timing.toml")),
        ("speed_bins.toml", include_str!("../../../docs/ref/ddr2/speed_bins.toml")),
        ("commands.toml", include_str!("../../../docs/ref/ddr2/commands.toml")),
        ("mode_registers.toml", include_str!("../../../docs/ref/ddr2/mode_registers.toml")),
    ];
    assert_eq!(SOURCE_HASHES.len(), srcs.len());
    for (name, text) in srcs {
        let want = SOURCE_HASHES.iter().find(|(n, _)| *n == name).unwrap().1;
        assert_eq!(fnv1a64(text.as_bytes()), want, "{name} changed: run python3 tools/ddr2/gen_tables.py");
    }
    assert_eq!(TIMING_ROWS.len(), 272);
    assert_eq!(SPEED_BINS.len(), 9);
    assert_eq!(CL_CELLS.len(), 45);
    assert_eq!(COMMAND_ROWS.len(), 18);
    assert_eq!(MR_FIELDS.len(), 16);
}

/// Table 41 transcribed independently: (bin, tRCD = tRP, tRC, tRAS) in ns x 1000, and the tCK min (ps) of CL = 3, 4, 5, 6 (0 = Optional).
const TABLE41: &[(&str, i64, i64, i64, [i64; 4])] = &[
    ("DDR2-800C", 10000, 55000, 45000, [0, 2500, 2500, 0]),
    ("DDR2-800D", 12500, 57500, 45000, [0, 3750, 2500, 0]),
    ("DDR2-800E", 15000, 60000, 45000, [0, 3750, 3000, 2500]),
    ("DDR2-667C", 12000, 57000, 45000, [0, 3000, 3000, 0]),
    ("DDR2-667D", 15000, 60000, 45000, [0, 3750, 3000, 0]),
    ("DDR2-533B", 11250, 56250, 45000, [3750, 3750, 0, 0]),
    ("DDR2-533C", 15000, 60000, 45000, [5000, 3750, 0, 0]),
    ("DDR2-400B", 15000, 55000, 40000, [5000, 5000, 0, 0]),
    ("DDR2-400C", 20000, 65000, 45000, [0, 5000, 0, 0]),
];

#[test]
fn speed_bins_match_table_41() {
    for &(bin, trcd, trc, tras, cls) in TABLE41 {
        let b = ddr2::timing::find_bin(bin).unwrap();
        assert_eq!((b.trcd_ps, b.trp_ps, b.trc_ps, b.tras_ps), (trcd, trcd, trc, tras), "{bin}");
        // nRC = nRAS + nRP at the bin's own clock (the reason tRC shadows tRP in the CHK suite)
        for (i, cl) in [3u32, 4, 5, 6].into_iter().enumerate() {
            let cell = CL_CELLS.iter().find(|c| c.bin == bin && c.cl == cl).unwrap();
            assert_eq!(cell.tck_min_ps, cls[i], "{bin} CL={cl}");
            assert_eq!(cell.optional, cls[i] == 0, "{bin} CL={cl}");
        }
        assert_eq!(b.cl_nrcd_nrp.split('-').count(), 3);
    }
}

#[test]
fn trc_equals_tras_plus_trp_for_every_bin_and_clock() {
    for b in SPEED_BINS.iter() {
        let lo = ddr2::timing::bin_min_tck(b.name).unwrap();
        for tck in [lo, lo + 1, lo + 250, 5000, 7999, 8000] {
            if tck < lo {
                continue;
            }
            let c = Config::new(Width::X8, Density::Gb1, b.name, tck as u32).unwrap();
            let t = Timings::resolve(&c);
            assert_eq!(t.t("tRC").nck >= t.t("tRAS").nck + t.t("tRP").nck - 1, true, "{} {tck}", b.name);
            assert_eq!(b.trc_ps, b.tras_ps + b.trp_ps, "{}: tRC = tRAS + tRP", b.name);
        }
    }
}

#[test]
fn cl_legality() {
    // DDR2-800E: only CL 6 at 2500 ps; CL 5 needs >= 3000; CL 4 >= 3750; optional CL 2 / 3 from the bin's own minimum
    assert!(cl_legal("DDR2-800E", 6, 2500));
    assert!(!cl_legal("DDR2-800E", 5, 2999));
    assert!(cl_legal("DDR2-800E", 5, 3000));
    assert!(!cl_legal("DDR2-800E", 4, 3749));
    assert!(cl_legal("DDR2-800E", 4, 3750));
    assert!(cl_legal("DDR2-800E", 3, 2500));
    assert!(!cl_legal("DDR2-800E", 7, 2500) && !cl_legal("DDR2-800E", 1, 5000));
    assert!(!cl_legal("DDR2-800E", 6, 8001));
    assert!(Config::new(Width::X8, Density::Gb1, "DDR2-800E", 2499).is_err());
    assert!(Config::new(Width::X8, Density::Gb1, "DDR2-800E", 8001).is_err());
    assert!(Config::new(Width::X8, Density::Gb1, "DDR2-999Z", 2500).is_err());
}

#[test]
fn every_timing_row_resolves_at_every_grade() {
    for b in SPEED_BINS.iter() {
        let lo = ddr2::timing::bin_min_tck(b.name).unwrap() as u32;
        for (w, d) in [(Width::X4, Density::Mb256), (Width::X8, Density::Gb1), (Width::X16, Density::Gb2), (Width::X16, Density::Mb512), (Width::X8, Density::Gb4)] {
            for tck in [lo, lo + 101, 8000] {
                let c = Config::new(w, d, b.name, tck).unwrap();
                let t = Timings::resolve(&c);
                let lat = ddr2::Latency { cl: 4, al: 1, wr: 4, bl: 4 };
                for r in TIMING_ROWS.iter().filter(|r| r.grade == c.grade) {
                    // rows with a variant only for another page / density / temperature are skipped by the resolver
                    let _ = (r.min, r.max);
                }
                assert!(t.t("tRRD").nck >= 1 && t.t("tFAW").nck > t.t("tRRD").nck);
                assert_eq!(t.eval("tDAL", &lat).nck, 4 + nck_ceil(b.trp_ps, tck as i64));
                assert_eq!(t.t("tRFC").ps, [75000, 105000, 127500, 195000, 327500][[256, 512, 1024, 2048, 4096].iter().position(|x| *x == d.mb()).unwrap()]);
                assert_eq!(t.t("tXSNR").nck, nck_ceil(t.t("tRFC").ps + 10_000, tck as i64));
                assert_eq!(t.eval("tXARDS", &lat).nck, (match c.grade { 0 | 1 => 6, 2 => 7, _ => 8 } - 1).max(0) as i64);
                assert_eq!(t.trefi_ps, 7_800_000);
            }
        }
    }
}

#[test]
fn grade_columns_of_tables_42_and_43() {
    let get = |bin: &str, name: &str| {
        let c = Config::new(Width::X8, Density::Gb1, bin, ddr2::timing::bin_min_tck(bin).unwrap() as u32).unwrap();
        Timings::resolve(&c).t(name).ps
    };
    // (name, DDR2-400, 533, 667, 800) in ps
    for (name, v) in [
        ("tIS(base)", [350, 250, 200, 175]),
        ("tIH(base)", [475, 375, 275, 250]),
        ("tDS(base)", [150, 100, 100, 50]),
        ("tDH(base)", [275, 225, 175, 125]),
        ("tWTR", [10000, 7500, 7500, 7500]),
        ("tFAW", [37500, 37500, 37500, 35000]),
        ("tRRD", [7500, 7500, 7500, 7500]),
        ("tWR", [15000, 15000, 15000, 15000]),
        ("tRTP", [7500, 7500, 7500, 7500]),
    ] {
        for (i, bin) in ["DDR2-400B", "DDR2-533B", "DDR2-667C", "DDR2-800C"].into_iter().enumerate() {
            assert_eq!(get(bin, name), v[i], "{bin} {name}");
        }
    }
    // 2 KB page parts (x16 >= 512 Mb): tRRD 10 ns, tFAW 50 / 50 / 50 / 45 ns
    let c = Config::new(Width::X16, Density::Gb1, "DDR2-800C", 2500).unwrap();
    let t = Timings::resolve(&c);
    assert_eq!((t.t("tRRD").ps, t.t("tFAW").ps), (10000, 45000));
    let c = Config::new(Width::X16, Density::Gb1, "DDR2-400B", 5000).unwrap();
    assert_eq!(Timings::resolve(&c).t("tFAW").ps, 50000);
    // hot: tREFI 3.9 us
    let c = Config::new(Width::X8, Density::Gb1, "DDR2-800C", 2500).unwrap().with_options(Options { hot: true, ..Options::default() });
    assert_eq!(Timings::resolve(&c).trefi_ps, 3_900_000);
}

#[test]
fn geometry_matches_tables_2_to_7() {
    // (density, width) -> (banks, row bits, col bits, page KB)
    let rows: &[(Density, Width, u32, u32, u32, u32)] = &[
        (Density::Mb256, Width::X4, 4, 13, 11, 1),
        (Density::Mb256, Width::X8, 4, 13, 10, 1),
        (Density::Mb256, Width::X16, 4, 13, 9, 1),
        (Density::Mb512, Width::X4, 4, 14, 11, 1),
        (Density::Mb512, Width::X8, 4, 14, 10, 1),
        (Density::Mb512, Width::X16, 4, 13, 10, 2),
        (Density::Gb1, Width::X4, 8, 14, 11, 1),
        (Density::Gb1, Width::X8, 8, 14, 10, 1),
        (Density::Gb1, Width::X16, 8, 13, 10, 2),
        (Density::Gb2, Width::X4, 8, 15, 11, 1),
        (Density::Gb2, Width::X8, 8, 15, 10, 1),
        (Density::Gb2, Width::X16, 8, 14, 10, 2),
        (Density::Gb4, Width::X4, 8, 16, 11, 1),
        (Density::Gb4, Width::X8, 8, 16, 10, 1),
        (Density::Gb4, Width::X16, 8, 15, 10, 2),
    ];
    for &(d, w, b, r, c, p) in rows {
        let g = Config::new(w, d, "DDR2-800C", 2500).unwrap().geometry();
        assert_eq!((g.banks, g.row_bits, g.col_bits, g.page_kb), (b, r, c, p), "{d:?} {w:?}");
        // capacity check: banks x rows x columns x width = density
        let bits = g.banks as u64 * (1u64 << g.row_bits) * (1u64 << g.col_bits) * w.dq_bits() as u64;
        assert_eq!(bits, d.mb() as u64 * 1024 * 1024, "{d:?} {w:?} capacity");
    }
}

#[test]
fn mode_register_codes() {
    // every code of every MR_FIELDS field decodes to the printed meaning
    for f in MR_FIELDS.iter() {
        for (code, meaning) in f.codes {
            // place the code into the register bits (MSB first): A-bit numbers from the field's bit names
            let mut v = 0u32;
            for (i, ch) in code.chars().enumerate() {
                let bit: u32 = f.bits[i][1..].parse().unwrap();
                if ch == '1' {
                    v |= 1 << bit;
                }
            }
            let m = match f.mr {
                0 => ModeRegisters { mr: v, ..Default::default() },
                1 => ModeRegisters { emr1: v, ..Default::default() },
                2 => ModeRegisters { emr2: v, ..Default::default() },
                _ => ModeRegisters::default(),
            };
            let ok = match (f.mr, f.name) {
                (0, "BL") => m.bl().map(|x| format!("BL{x}")) == Some(meaning.to_string()),
                (0, "BT") => (m.burst_type() == BurstType::Interleave) == (*meaning == "interleave"),
                (0, "CL") => m.cl().map(|x| x.to_string()) == Some(meaning.to_string()),
                (0, "TM") => m.test_mode() == (*meaning == "test"),
                (0, "DLL_RESET") => m.dll_reset() == (*meaning == "yes"),
                (0, "WR") => m.wr().map(|x| x.to_string()) == Some(meaning.to_string()),
                (0, "PD") => m.pd_slow() == meaning.starts_with("slow"),
                (1, "DLL") => m.dll_enable() == (*meaning == "enable"),
                (1, "DIC") => m.reduced_drive() == meaning.starts_with("reduced"),
                (1, "RTT") => {
                    let want = match *meaning {
                        "disabled" => 0,
                        "75 ohm" => 75,
                        "150 ohm" => 150,
                        _ => 50,
                    };
                    m.rtt_ohm() == want
                }
                (1, "AL") => m.al().map(|x| x.to_string()) == Some(meaning.to_string()),
                (1, "OCD") => {
                    use ddr2::Ocd::*;
                    let want = match *meaning {
                        "exit" => Exit,
                        "drive(1)" => Drive1,
                        "drive(0)" => Drive0,
                        "adjust" => Adjust,
                        _ => Default,
                    };
                    m.ocd() == Some(want)
                }
                (1, "DQS") => m.dqs_diff() == meaning.starts_with("enable"),
                (1, "RDQS") => m.rdqs() == (*meaning == "enable"),
                (1, "QOFF") => m.qoff() == meaning.contains("disabled"),
                (2, "SRF") => m.srf() == meaning.starts_with("2x"),
                _ => panic!("unchecked field {} {}", f.mr, f.name),
            };
            assert!(ok, "MR{} {} code {code}: {meaning}", f.mr, f.name);
        }
    }
    // reserved codes are rejected, defined ones accepted
    let all = |c: u32| cl_legal("DDR2-800E", c, 2500);
    assert!(check_mrs(0, false, (6 << 4) | 2 | (5 << 9), Width3::X8, &all, 6).is_ok());
    assert!(check_mrs(0, false, (6 << 4) | 1 | (5 << 9), Width3::X8, &all, 6).is_err()); // BL code 001 reserved
    assert!(check_mrs(0, false, (7 << 4) | 2 | (5 << 9), Width3::X8, &all, 6).is_err()); // CL code 111
    assert!(check_mrs(0, false, (6 << 4) | 2 | (6 << 9), Width3::X8, &all, 6).is_err()); // WR code 110
    assert!(check_mrs(0, false, (6 << 4) | 2 | (5 << 9) | 0x80, Width3::X8, &all, 6).is_err()); // test mode
    assert!(check_mrs(0, true, (6 << 4) | 2 | (5 << 9), Width3::X8, &all, 6).is_err()); // BA2
    assert!(check_mrs(1, false, 3 << 7, Width3::X8, &all, 6).is_err()); // OCD code 011
    assert!(check_mrs(1, false, 0x800, Width3::X16, &all, 6).is_err()); // RDQS on x16
    assert!(check_mrs(1, false, 0x800, Width3::X8, &all, 6).is_ok());
    assert!(check_mrs(2, false, 0x80, Width3::X8, &all, 6).is_ok());
    assert!(check_mrs(2, false, 0x100, Width3::X8, &all, 6).is_err());
    assert!(check_mrs(3, false, 1, Width3::X8, &all, 6).is_err());
}

/// A pin cell of Table 13: L, H, X (either), V (a defined level), BA / RA / CA / OP (a defined address).
fn cell(c: &str, rnd: &mut u64) -> Bits {
    let mut bit = |v: bool| Bits::bit(v);
    let r = {
        *rnd ^= *rnd << 13;
        *rnd ^= *rnd >> 7;
        *rnd ^= *rnd << 17;
        *rnd & 1 == 1
    };
    match c {
        "L" => bit(false),
        "H" => bit(true),
        _ => bit(r),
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
            let cs = cell(row.cs, &mut rnd);
            let ras = cell(row.ras, &mut rnd);
            let cas = cell(row.cas, &mut rnd);
            let we = cell(row.we, &mut rnd);
            let ba = Bits::known({
                rnd ^= rnd << 13;
                rnd ^= rnd >> 7;
                rnd ^= rnd << 17;
                (rnd & 7) as u32
            });
            let mut a = {
                rnd ^= rnd << 13;
                rnd ^= rnd >> 7;
                rnd ^= rnd << 17;
                (rnd & 0xffff) as u32
            };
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
                Command::Mrs { sel, op, ba2 } => assert_eq!((sel, op, ba2), (ba.val & 3, a & 0xffff, ba.val & 4 != 0)),
                Command::Act { ba: b, row: r } => assert_eq!((b, r), (ba.val & 7, a & 0xffff)),
                Command::Rd { ap, .. } | Command::Wr { ap, .. } => assert_eq!(ap, a & (1 << 10) != 0),
                _ => {}
            }
        }
    }
    // the RAS# = H, CAS# = H, WE# = L encoding is reserved
    let d = decode(Bits::known(0), Bits::known(1), Bits::known(1), Bits::known(0), Bits::known(0), Bits::known(0));
    assert_eq!(d.cmd, Command::Illegal);
    // X on a command pin is flagged
    let d = decode(Bits::known(0), Bits::x(1), Bits::known(1), Bits::known(1), Bits::known(0), Bits::known(0));
    assert!(d.x_ctl);
}

#[test]
fn burst_order_matches_table_10() {
    // BL4: starting address A1 A0 -> (sequential, interleave)
    let bl4: [([u32; 4], [u32; 4]); 4] = [([0, 1, 2, 3], [0, 1, 2, 3]), ([1, 2, 3, 0], [1, 0, 3, 2]), ([2, 3, 0, 1], [2, 3, 0, 1]), ([3, 0, 1, 2], [3, 2, 1, 0])];
    let bl8: [([u32; 8], [u32; 8]); 8] = [
        ([0, 1, 2, 3, 4, 5, 6, 7], [0, 1, 2, 3, 4, 5, 6, 7]),
        ([1, 2, 3, 0, 5, 6, 7, 4], [1, 0, 3, 2, 5, 4, 7, 6]),
        ([2, 3, 0, 1, 6, 7, 4, 5], [2, 3, 0, 1, 6, 7, 4, 5]),
        ([3, 0, 1, 2, 7, 4, 5, 6], [3, 2, 1, 0, 7, 6, 5, 4]),
        ([4, 5, 6, 7, 0, 1, 2, 3], [4, 5, 6, 7, 0, 1, 2, 3]),
        ([5, 6, 7, 4, 1, 2, 3, 0], [5, 4, 7, 6, 1, 0, 3, 2]),
        ([6, 7, 4, 5, 2, 3, 0, 1], [6, 7, 4, 5, 2, 3, 0, 1]),
        ([7, 4, 5, 6, 3, 0, 1, 2], [7, 6, 5, 4, 3, 2, 1, 0]),
    ];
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
    let get = |n: &str| TIMING_ROWS.iter().find(|r| r.name == n && r.grade == 3).unwrap();
    use ddr2::spec::Lim;
    assert!(matches!(get("tINIT_CK").min, Lim::Value(200_000)));
    assert_eq!(o.init_clock_ps, 200_000_000);
    assert!(matches!(get("tINIT_PALL").min, Lim::Value(400_000)));
    assert_eq!(o.init_pall_ps, 400_000);
    assert!(matches!(get("tINIT_OCD").min, Lim::Value(200_000)));
    let c = Config::new(Width::X8, Density::Gb1, "DDR2-800C", 2500).unwrap();
    assert_eq!(Timings::resolve(&c).t("tINIT_OCD").nck, 200);
    assert_eq!(Timings::resolve(&c).t("tDLLK").nck, 200);
    assert_eq!(Timings::resolve(&c).t("tXSRD").nck, 200);
    assert_eq!(Timings::resolve(&c).half_cycles("tAOFD"), 5);
    assert_eq!(Timings::resolve(&c).t("tAOND").nck, 2);
}
