// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! KAT-DDR4 (tables): generated tables match the TOML, every timing.toml row resolves at every grade with §13.5 rounding,
//! speed-bin CL/CWL legality, and every mode-register field encode/decode.

use ddr4::generated::{MODE_REGISTER_ROWS, SOURCE_HASHES, SPEED_BINS, TIMING_ROWS};
use ddr4::mr::{self, ModeRegisters};
use ddr4::spec::{Lim, RfcOption, Variant};
use ddr4::timing::{Missing, Value, nck_13_5};
use ddr4::{Config, Density, Grade, Options, Timings, Width, speedbin};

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
        (
            "timing.toml",
            include_str!("../../../docs/ref/ddr4/timing.toml"),
        ),
        (
            "speed_bins.toml",
            include_str!("../../../docs/ref/ddr4/speed_bins.toml"),
        ),
        (
            "commands.toml",
            include_str!("../../../docs/ref/ddr4/commands.toml"),
        ),
        (
            "mode_registers.toml",
            include_str!("../../../docs/ref/ddr4/mode_registers.toml"),
        ),
    ];
    assert_eq!(SOURCE_HASHES.len(), srcs.len());
    for (name, text) in srcs {
        let want = SOURCE_HASHES.iter().find(|(n, _)| *n == name).unwrap().1;
        assert_eq!(
            fnv1a64(text.as_bytes()),
            want,
            "{name} changed: run python3 tools/ddr4/gen_tables.py"
        );
    }
    // Row counts as stated in docs/ref/ddr4/README.md.
    assert_eq!(TIMING_ROWS.len(), 1141);
    assert_eq!(SPEED_BINS.len(), 24);
    assert_eq!(ddr4::generated::COMMAND_ROWS.len(), 27);
    assert_eq!(ddr4::generated::CKE_ROWS.len(), 11);
    assert_eq!(MODE_REGISTER_ROWS.len(), 7);
}

/// The committed generated.rs body is exactly what the generator hashed (catches hand edits without Python).
#[test]
fn generated_body_is_unmodified() {
    let text = include_str!("../src/generated.rs");
    let marker = "// ---- BODY (hashed) ----\n";
    let at = text.find(marker).expect("BODY marker") + marker.len();
    assert_eq!(
        fnv1a64(&text.as_bytes()[at..]),
        ddr4::generated::BODY_HASH,
        "generated.rs edited by hand: regenerate it"
    );
}

/// `gen_tables.py --check` (skipped when python3 is unavailable): a generator change without regeneration fails.
#[test]
fn generator_check_passes() {
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");
    match std::process::Command::new("python3")
        .arg("tools/ddr4/gen_tables.py")
        .arg("--check")
        .current_dir(root)
        .output()
    {
        Ok(o) => assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr)),
        Err(e) => eprintln!("python3 unavailable ({e}): generator check skipped"),
    }
}

/// §13.5 worked examples (real and integer math, tAA = 15 ns).
#[test]
fn rounding_examples_13_5() {
    for (tck, nck) in [(750, 20), (833, 18), (937, 16), (1071, 14), (1250, 12)] {
        assert_eq!(nck_13_5(15_000, tck), nck, "tCK {tck}");
        let real = (15.0 / (tck as f64 / 1000.0) - 0.025).ceil() as i64;
        assert_eq!(real, nck);
    }
    // scaled_ratio column of the integer example: 15000*1000/tck truncated.
    for (tck, ratio) in [
        (750, 20000),
        (833, 18007),
        (937, 16008),
        (1071, 14005),
        (1250, 12000),
    ] {
        assert_eq!(15_000 * 1000 / tck, ratio);
    }
}

fn configs() -> Vec<Config> {
    let mut v = Vec::new();
    for g in Grade::ALL {
        let bin = SPEED_BINS.iter().find(|b| b.rate == g.rate()).unwrap();
        let tck = Config::bin_tck_ps(bin.name).unwrap();
        for w in Width::ALL {
            for d in Density::ALL {
                for hot in [false, true] {
                    let opts: Vec<RfcOption> = if d == Density::Gb16 {
                        vec![
                            RfcOption::Default,
                            RfcOption::Optional1,
                            RfcOption::Optional2,
                        ]
                    } else {
                        vec![RfcOption::Default]
                    };
                    for o in opts {
                        let options = Options {
                            hot,
                            trfc_option: o,
                            ..Options::default()
                        };
                        v.push(Config::with_options(w, d, bin.name, tck, options).unwrap());
                    }
                }
            }
        }
    }
    v
}

/// Every row is selected by some configuration and every selected cell resolves (or is a classified non-value).
#[test]
fn every_timing_row_resolves_at_every_grade() {
    let mut used = vec![false; TIMING_ROWS.len()];
    let (mut times, mut fracs, mut formulas, mut missing, mut excl) = (0, 0, 0, 0, 0);
    for cfg in configs() {
        let t = Timings::resolve(&cfg);
        assert_eq!(t.column.rate(), cfg.bin.rate);
        for p in &t.params {
            let idx = TIMING_ROWS
                .iter()
                .position(|r| std::ptr::eq(r, p.row))
                .unwrap();
            used[idx] = true;
            for (lim, val) in [(p.row.min, p.min), (p.row.max, p.max)] {
                match val {
                    Value::Time(_) => times += 1,
                    Value::Frac { .. } => fracs += 1,
                    Value::Formula(_) => formulas += 1,
                    Value::Exclusive(_) => excl += 1,
                    Value::Missing(m) => {
                        missing += 1;
                        let ok = matches!(
                            (lim, m),
                            (Lim::Absent, Missing::NoLimit)
                                | (Lim::Na, Missing::Na)
                                | (Lim::Blank, Missing::Blank)
                                | (Lim::SeeNote(_), Missing::SeeNote(_))
                        );
                        assert!(ok, "{} {:?} did not resolve: {lim:?}", p.row.id, m);
                    }
                }
            }
        }
    }
    let unused: Vec<&str> = TIMING_ROWS
        .iter()
        .zip(&used)
        .filter(|(_, u)| !**u)
        .map(|(r, _)| r.id)
        .collect();
    assert!(unused.is_empty(), "rows never selected: {unused:?}");
    eprintln!(
        "cells: {times} time, {fracs} tCK-fraction, {formulas} MR-formula, {excl} exclusive, {missing} no-value"
    );
    assert!(times > 0 && fracs > 0 && formulas > 0);
}

/// Integer (§13.5 preferred) and real-math rounding agree for every max(nCK, ns) and ns cell at every grade.
#[test]
fn rounding_real_vs_integer_every_cell() {
    let mut n = 0;
    for g in Grade::ALL {
        let bin = SPEED_BINS.iter().find(|b| b.rate == g.rate()).unwrap();
        let tck = Config::bin_tck_ps(bin.name).unwrap() as i64;
        for r in TIMING_ROWS.iter().filter(|r| r.grade == Some(g.index())) {
            let ns_milli = match r.min {
                Lim::MaxNckNs { ns_milli, .. } => ns_milli,
                Lim::Value { milli, .. } if r.unit == ddr4::spec::Unit::Ns => milli,
                _ => continue,
            };
            let real = ((ns_milli as f64 / 1000.0) / (tck as f64 / 1000.0) - 0.025).ceil() as i64;
            assert_eq!(
                nck_13_5(ns_milli, tck),
                real.max(0),
                "{} at tCK {tck}",
                r.id
            );
            n += 1;
        }
    }
    assert!(n > 100, "{n}");
}

fn t(width: Width, density: Density, bin: &str) -> Timings {
    Timings::resolve(&Config::new(width, density, bin, Config::bin_tck_ps(bin).unwrap()).unwrap())
}

/// Hand-computed anchors (values from Table 169/170 and §10, rounding by hand).
#[test]
fn timing_anchors() {
    let a = t(Width::X8, Density::Gb8, "DDR4-2400R"); // tCK 833
    assert_eq!(a.core.trcd.nck, 16); // 13.32 / 0.833 = 15.99
    assert_eq!(a.core.trp.nck, 16);
    assert_eq!(a.core.tras.nck, 39); // 32 / 0.833 = 38.42
    assert_eq!(a.core.trc.nck, 55); // 45.32 / 0.833 = 54.41
    assert_eq!(a.t("tFAW").nck, 26); // max(20, 21 ns = 25.2)
    assert_eq!(a.t("tRRD_S").nck, 4); // max(4, 3.3 ns = 3.96)
    assert_eq!(a.t("tRRD_L").nck, 6); // max(4, 4.9 ns = 5.88)
    assert_eq!(a.t("tCCD_L").nck, 6); // max(5, 5 ns = 6.002)
    assert_eq!(a.t("tCCD_S").nck, 4);
    assert_eq!(a.t("tWTR_S").nck, 3); // max(2, 2.5 ns = 3.0012)
    assert_eq!(a.t("tWTR_L").nck, 9); // max(4, 7.5 ns = 9.0036)
    assert_eq!(a.t("tRTP").nck, 9);
    assert_eq!(a.t("tWR").nck, 18); // 15 ns = 18.007
    assert_eq!(a.t("tMOD").nck, 24); // max(24, 15 ns)
    assert_eq!(a.t("tMRD").nck, 8);
    assert_eq!(a.t("tCKE").nck, 6); // max(3, 5 ns = 6.0024)
    assert_eq!(a.t("tXP").nck, 8); // max(4, 6 ns = 7.2)
    assert_eq!(a.t("tRFC1(min)").nck, 421); // 350 ns = 420.17
    assert_eq!(a.t("tXS").nck, 433); // 360 ns = 432.17
    assert_eq!(a.t("tXPR").nck, 433);
    assert_eq!(a.t("tXS_FAST(min)").ps, 170_000); // tRFC4 160 + 10
    assert_eq!(a.t("tXSDLL").nck, 768);
    assert_eq!(a.t("tCKESR").nck, 7);
    assert_eq!(a.t("tCKSRE").nck, 12); // max(5, 10 ns = 12.0048 -> ceil(11.98))
    assert_eq!(a.t("tZQinit").nck, 1024);
    assert_eq!(a.t("tREFI1").ps, 7_800_000);
    assert_eq!(a.t("tREFI2").ps, 3_900_000);
    assert_eq!(a.t("tREFI4").ps, 1_950_000);
    assert_eq!(a.t("tPD").nck, 6);
    assert_eq!(
        a.param("tPD").unwrap().max.time().unwrap().ps,
        9 * 7_800_000
    );
    assert_eq!(a.frac("tDQSS"), (Some(-270_000), Some(270_000)));
    assert_eq!(a.frac("tDSS").0, Some(180_000));
    assert_eq!(a.frac("tDQSQ").1, Some(85_000)); // 0.17 tCK/2
    assert_eq!(a.t("tIS(Vref)").ps, 162);
    let x16 = t(Width::X16, Density::Gb16, "DDR4-3200AA"); // tCK 625
    assert_eq!(x16.core.trcd.nck, 22);
    assert_eq!(x16.t("tRRD_L").nck, 11); // max(4, 6.4 ns = 10.24)
    assert_eq!(x16.t("tFAW").nck, 48); // max(32, 30 ns = 48)
    assert_eq!(x16.t("tWR").nck, 24);
    assert_eq!(x16.t("tRFC1(min)").nck, 880); // 550 ns
    let s = t(Width::X4, Density::Gb2, "DDR4-1600K"); // tCK 1250
    assert_eq!(s.core.trcd.nck, 11);
    assert_eq!(s.t("tFAW").nck, 16); // x4 1600: max(16, 20 ns = 16)
    assert_eq!(s.t("tRFC1(min)").nck, 128);
    // MR-dependent formulas.
    let lat = ddr4::Latency {
        cl: 16,
        cwl: 12,
        al: 0,
        pl: 0,
        wr: 18,
        rtp: 9,
        rpre: 1,
        wpre: 1,
        tdbi: 0,
    };
    assert_eq!(a.t_lat("tDAL(min)", &lat).nck, 18 + 16);
    assert_eq!(a.t_lat("tWRPDEN", &lat).nck, 12 + 4 + 18);
    assert_eq!(a.t_lat("tWRAPDEN", &lat).nck, 12 + 4 + 18 + 1);
    assert_eq!(a.t_lat("tRDPDEN", &lat).nck, 16 + 5);
    assert_eq!(a.t_lat("tWR_MPR", &lat).nck, 24);
    assert_eq!(
        a.t_lat("tCKESR_PAR", &ddr4::Latency { pl: 5, ..lat }).nck,
        6 + 1 + 5
    );
}

/// The minimum legal CL at the bin's own clock is the printed CL-nRCD-nRP, and nRCD/nRP round to it (§10, §13.5).
#[test]
fn speed_bin_cl_nrcd_nrp() {
    for b in SPEED_BINS {
        let tck = Config::bin_tck_ps(b.name).unwrap();
        let cfg = Config::new(Width::X8, Density::Gb8, b.name, tck).unwrap();
        let tm = Timings::resolve(&cfg);
        let want: Vec<i64> = b
            .cl_nrcd_nrp
            .split('-')
            .map(|x| x.parse().unwrap())
            .collect();
        let cls = speedbin::legal_cls(&cfg);
        assert_eq!(
            *cls.first().unwrap() as i64,
            want[0],
            "{}: legal {cls:?}",
            b.name
        );
        assert_eq!(tm.core.trcd.nck, want[1], "{} nRCD", b.name);
        assert_eq!(tm.core.trp.nck, want[2], "{} nRP", b.name);
        // tAA: CL * tCK >= tAA(min) for every legal CL (rounding per note 2).
        for cl in cls {
            assert!(
                cl as i64 >= tm.core.taa.nck,
                "{} CL{cl} < nAA {}",
                b.name,
                tm.core.taa.nck
            );
            // DBI adder by family (§10 read_dbi rule): 2 (1600/1866), 3 (2133-2666), 4 (2933/3200) at the bin clock.
            assert_eq!(
                speedbin::tdbi(&cfg, cl),
                Some(b.dbi_add),
                "{} CL{cl}",
                b.name
            );
        }
    }
}

#[test]
fn cwl_legality() {
    let c = |bin: &str, tck: u32| Config::new(Width::X8, Density::Gb8, bin, tck).unwrap();
    assert_eq!(
        speedbin::legal_cwls(&c("DDR4-2400R", 833), false),
        vec![12, 16]
    );
    assert_eq!(
        speedbin::legal_cwls(&c("DDR4-2400R", 833), true),
        vec![14, 16]
    );
    assert_eq!(
        speedbin::legal_cwls(&c("DDR4-1600K", 1250), false),
        vec![9, 11]
    );
    assert!(speedbin::legal_cwls(&c("DDR4-1600K", 1250), true).is_empty());
    assert_eq!(
        speedbin::legal_cwls(&c("DDR4-3200AA", 625), false),
        vec![16, 20]
    );
    assert_eq!(
        speedbin::legal_cwls(&c("DDR4-3200AA", 625), true),
        vec![18, 20]
    );
    assert_eq!(
        speedbin::legal_cwls(&c("DDR4-2666V", 750), true),
        vec![16, 18]
    );
    // A 2400 part at 1600 speed: the 1600 band.
    assert_eq!(
        speedbin::legal_cwls(&c("DDR4-2400R", 1250), false),
        vec![9, 11]
    );
    assert_eq!(
        Config::new(Width::X8, Density::Gb8, "DDR4-1600K", 833)
            .unwrap_err()
            .to_string(),
        "tCK 833 ps is not an operating point of DDR4-1600K"
    );
}

/// Every field of every MR: every listed code encodes and decodes to its printed meaning; reserved codes are flagged.
#[test]
fn mode_register_fields_encode_decode() {
    let mut n = 0;
    for (i, row) in MODE_REGISTER_ROWS.iter().enumerate() {
        assert_eq!(row.index as usize, i);
        for f in row.fields {
            if f.bits.iter().any(|b| mr::pin_bit(b).is_none()) {
                continue;
            }
            for (code, meaning) in f.encoding {
                if code.contains('-') {
                    // VrefDQ "110011-111111" range row: covered by reserved_fields (value > 50).
                    continue;
                }
                let v = u32::from_str_radix(code, 2).unwrap();
                let op = mr::encode_field(f, 0, v);
                assert_eq!(mr::field_value(f, op), v);
                assert_eq!(&mr::code_string(f, v), code);
                assert_eq!(mr::meaning(f, op), Some(*meaning), "MR{i} {}", f.name);
                let mut m = ModeRegisters::default();
                m.op[i] = op;
                let decoded = m.decode(i);
                assert!(
                    decoded
                        .iter()
                        .any(|(name, c, mm)| *name == f.name && c == code && *mm == Some(*meaning))
                );
                let flagged = m.reserved_fields(i).iter().any(|(name, _)| *name == f.name);
                let l = meaning.to_ascii_lowercase();
                let is_res =
                    l.starts_with("reserved") || l.starts_with("rfu") || l.contains("reserved for");
                if !f.name.starts_with("VrefDQ") {
                    assert_eq!(flagged, is_res, "MR{i} {} {code} {meaning}", f.name);
                }
                n += 1;
            }
        }
    }
    assert!(n > 150, "{n}");
}

/// Typed accessors agree with the table (independent expectations for the latency fields).
#[test]
fn mode_register_typed_accessors() {
    let mut m = ModeRegisters::default();
    let set = |m: &mut ModeRegisters, i: usize, name: &str, v: u32| {
        m.op[i] = mr::encode_field(mr::field(i, name), m.op[i], v);
    };
    let cl_codes = [
        9, 10, 11, 12, 13, 14, 15, 16, 18, 20, 22, 24, 23, 17, 19, 21, 25, 26, 27, 28, 0, 30, 0,
        32, 0,
    ];
    for (code, &cl) in cl_codes.iter().enumerate() {
        set(&mut m, 0, "CAS Latency", code as u32);
        assert_eq!(
            m.cl(),
            if cl == 0 { None } else { Some(cl) },
            "CL code {code:05b}"
        );
    }
    let wr = [
        (10, 5),
        (12, 6),
        (14, 7),
        (16, 8),
        (18, 9),
        (20, 10),
        (24, 12),
        (22, 11),
        (26, 13),
    ];
    for (code, &p) in wr.iter().enumerate() {
        set(&mut m, 0, "WR and RTP", code as u32);
        assert_eq!(m.wr_rtp(), Some(p));
    }
    set(&mut m, 0, "WR and RTP", 9);
    assert_eq!(m.wr_rtp(), None);
    for (code, cwl) in [9, 10, 11, 12, 14, 16, 18, 20].iter().enumerate() {
        set(&mut m, 2, "CAS Write Latency", code as u32);
        assert_eq!(m.cwl(), Some(*cwl));
    }
    for (code, pl) in [
        Some(0),
        Some(4),
        Some(5),
        Some(6),
        Some(8),
        None,
        None,
        None,
    ]
    .iter()
    .enumerate()
    {
        set(&mut m, 5, "C/A Parity Latency", code as u32);
        assert_eq!(m.pl(), *pl);
    }
    for (code, c) in [
        Some(4),
        Some(5),
        Some(6),
        Some(7),
        Some(8),
        None,
        None,
        None,
    ]
    .iter()
    .enumerate()
    {
        set(&mut m, 6, "tCCD_L", code as u32);
        assert_eq!(m.tccd_l(), *c);
    }
    for (code, cal) in [
        Some(0),
        Some(3),
        Some(4),
        Some(5),
        Some(6),
        Some(8),
        None,
        None,
    ]
    .iter()
    .enumerate()
    {
        set(&mut m, 4, "CS to CMD", code as u32);
        assert_eq!(m.cal(), *cal, "CAL code {code}");
    }
    set(&mut m, 0, "CAS Latency", 7); // CL16
    set(&mut m, 1, "Additive Latency", 1);
    assert_eq!(m.al_nck(), Some(15));
    set(&mut m, 1, "Additive Latency", 2);
    assert_eq!(m.al_nck(), Some(14));
    set(&mut m, 1, "Additive Latency", 3);
    assert_eq!(m.al_nck(), None);
    use ddr4::mr::{BurstMode, Fgr};
    for (code, b) in [
        BurstMode::Bl8Fixed,
        BurstMode::Otf,
        BurstMode::Bc4Fixed,
        BurstMode::Reserved,
    ]
    .iter()
    .enumerate()
    {
        set(&mut m, 0, "Burst Length", code as u32);
        assert_eq!(m.burst_mode(), *b);
    }
    let f = [
        Fgr::Fixed1x,
        Fgr::Fixed2x,
        Fgr::Fixed4x,
        Fgr::Reserved,
        Fgr::Reserved,
        Fgr::Otf2x,
        Fgr::Otf4x,
        Fgr::Reserved,
    ];
    for (code, g) in f.iter().enumerate() {
        set(&mut m, 3, "Fine Granularity", code as u32);
        assert_eq!(m.fgr(), *g);
    }
    // Bit positions (independent of the table): MR4 A12 write preamble, A11 read preamble; MR5 A12 read DBI.
    m.op[4] = 1 << 12;
    assert_eq!((m.write_preamble(), m.read_preamble()), (2, 1));
    m.op[5] = 1 << 12 | 1 << 10;
    assert!(m.read_dbi() && m.dm() && !m.write_dbi());
    // RFU bits: MR2 A13 and A17 set -> flagged.
    m.op[2] = 1 << 13 | 1 << 17;
    let r: Vec<&str> = m.reserved_fields(2).iter().map(|x| x.0).collect();
    assert_eq!(r, vec!["RFU", "RFU"]);
}

#[test]
fn variant_selection() {
    let a = t(Width::X16, Density::Gb8, "DDR4-2400R");
    let row = a.param("tRRD_S").unwrap().row;
    assert_eq!(row.variant, Variant::Page(ddr4::spec::PageSize::K2));
    let hot = Timings::resolve(
        &Config::with_options(
            Width::X8,
            Density::Gb8,
            "DDR4-2400R",
            833,
            Options {
                hot: true,
                ..Options::default()
            },
        )
        .unwrap(),
    );
    assert_eq!(hot.t("tREFI1").ps, 3_900_000);
    assert_eq!(hot.core.tras_max.ps, 9 * 3_900_000);
}
