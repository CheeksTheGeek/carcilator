// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! KAT-GDDR4: every table of docs/ref/gddr4 is checked by a test (the generated tables against the TOML sources, timing resolution per speed
//! bin with section 6.6 rounding, mode register encode / decode, command decode from the truth table, geometry), and the catalogue gate: every
//! timing parameter is classified and every rule has a test.
use gddr4::command::{Cmd, decode};
use gddr4::generated::*;
use gddr4::mr::{self, CL_CODES, ModeRegisters, WR_CODES};
use gddr4::spec::fnv1a;
use gddr4::{Basis, Class, Config, Density, Geometry, Page, Rule, Timings, classify_param};

const SRC: [(&str, &str); 4] = [
    (
        "timing.toml",
        include_str!("../../../docs/ref/gddr4/timing.toml"),
    ),
    (
        "speed_bins.toml",
        include_str!("../../../docs/ref/gddr4/speed_bins.toml"),
    ),
    (
        "commands.toml",
        include_str!("../../../docs/ref/gddr4/commands.toml"),
    ),
    (
        "mode_registers.toml",
        include_str!("../../../docs/ref/gddr4/mode_registers.toml"),
    ),
];

#[test]
fn generated_matches_sources() {
    for (name, text) in SRC {
        let h = SOURCE_HASHES.iter().find(|(n, _)| *n == name).unwrap().1;
        assert_eq!(
            fnv1a(text.as_bytes()),
            h,
            "{name} changed without `python3 tools/gddr4/gen_tables.py`"
        );
    }
}

fn cfg_at(bin: &str, tck: u32) -> Config {
    Config::new(Density::Gb1, Page::Kb2, bin, tck).unwrap()
}

#[test]
fn timing_resolution_per_bin_matches_the_generated_rows() {
    let nck_field = |t: &Timings, id: &str| -> Option<u64> {
        Some(match id {
            "tRCDRD" => t.trcdrd,
            "tRCDWR" => t.trcdwr,
            "tRP" => t.trp,
            "tRAS" => t.tras,
            "tRC" => t.trc,
            "tRRD" => t.trrd,
            "tFAW" => t.tfaw,
            "tWR" => t.twr,
            "tRFC" => t.trfc,
            "tMRD" => t.tmrd,
            "tXSNR" => t.txsnr,
            "tXSRD" => t.txsrd,
            "tCKE" => t.tcke,
            "tPDIX" => t.tpdix,
            "tDL" => t.tdl,
            "tCCD" => t.tccd,
            "tRTP" => t.trtp,
            "tWTR" => t.twtr,
            "tPD" => t.tpd,
            _ => return None,
        } as u64)
    };
    let ps_field = |t: &Timings, id: &str| -> Option<u64> {
        Some(match id {
            "tIS" => t.tis,
            "tIH" => t.tih,
            "tIPW" => t.tipw,
            "tDS" => t.tds,
            "tDH" => t.tdh,
            "tATS" => t.tats,
            "tATH" => t.tath,
            "tCH" => t.tch_min,
            "tCL" => t.tcl_min,
            "tDQSH" => t.tdqsh_min,
            "tDQSL" => t.tdqsl_min,
            "tDSS" => t.tdss,
            "tDSH" => t.tdsh,
            "tSCK" => t.tsck,
            "tSES" => t.tses,
            "tSEH" => t.tseh,
            "tSCS" => t.tscs,
            "tSCH" => t.tsch,
            "tSDS" => t.tsds,
            "tSDH" => t.tsdh,
            _ => return None,
        })
    };
    let mut n = 0;
    for bin in BINS {
        let cfg = cfg_at(bin.name, bin.tck_min_ps);
        let t = Timings::resolve(&cfg, bin.tck_min_ps as u64);
        for r in RESOLVED.iter().filter(|r| r.bin == bin.name) {
            if let (Some(want), Some(got)) = (r.min_nck, nck_field(&t, r.id)) {
                assert_eq!(got as i64, want, "{} {} nCK", bin.name, r.id);
                n += 1;
            }
            if let (Some(want), Some(got)) = (r.min_ps, ps_field(&t, r.id)) {
                assert_eq!(got as i64, want, "{} {} ps", bin.name, r.id);
                n += 1;
            }
        }
        // rounding: ceil, with no correction term (s6.6): 12 ns at 625 ps is 19.2 -> 20, at 1000 ps 12
        assert_eq!(t.trp as u64, 12000u64.div_ceil(bin.tck_min_ps as u64));
        assert_eq!(t.tdqss, (250 * bin.tck_min_ps as u64).div_ceil(1000));
    }
    assert!(n > 150, "only {n} rows compared");
}

#[test]
fn spec_printed_numbers() {
    let t = Timings::resolve(&cfg_at("GDDR4-3200", 625), 625);
    assert_eq!((t.tccd, t.trtp, t.twtr), (4, 4, 5)); // s6.7 / s6.9 / Figure 18 note 7
    assert_eq!(t.tck_on_max, 2000); // Table 21: tCK DLL on 2.0 ns
    assert_eq!((t.tck_off_min, t.tck_off_max), (6000, 20000)); // Table 21: DLL off 6.0 - 20.0 ns
    assert_eq!(t.tjit, 90); // note 32
    assert_eq!(
        (t.tsck, t.tses, t.tseh, t.tscs, t.tsch, t.tsds, t.tsdh),
        (40000, 20000, 20000, 14000, 14000, 10000, 10000)
    ); // Table 36
    assert_eq!((t.twl_small, t.twl_big), (2000, 5000)); // note 41
    // Table 4: tREFI per configuration
    for (d, p, trefi, rows) in [
        (Density::Mb256, Page::Kb2, 7_800_000u64, 4096u32),
        (Density::Mb512, Page::Kb4, 7_800_000, 4096),
        (Density::Mb512, Page::Kb2, 3_900_000, 8192),
        (Density::Gb1, Page::Kb4, 3_900_000, 8192),
        (Density::Gb1, Page::Kb2, 1_950_000, 16384),
    ] {
        let g = Geometry::of(d, p);
        assert_eq!((g.trefi_ps, g.refresh_rows), (trefi, rows));
        // 32 ms / rows is the average interval of Table 4 (rounded to the printed value)
        assert!(
            (32_000_000_000u64 / rows as u64).abs_diff(trefi) < 100_000,
            "{d:?} {p:?}"
        );
        let c = Config::new(d, p, "GDDR4-3200", 625).unwrap();
        assert_eq!(Timings::resolve(&c, 625).trefc, 9 * trefi);
    }
}

#[test]
fn geometry_sizes_match_table_4() {
    assert_eq!(Geometry::of(Density::Mb256, Page::Kb2).bits(), 1 << 28);
    assert_eq!(Geometry::of(Density::Mb256, Page::Kb2).banks, 4);
    for p in [Page::Kb2, Page::Kb4] {
        assert_eq!(Geometry::of(Density::Mb512, p).bits(), 1 << 29);
        assert_eq!(Geometry::of(Density::Gb1, p).bits(), 1 << 30);
        assert_eq!(Geometry::of(Density::Gb1, p).banks, 8);
    }
}

#[test]
fn bins_cl_and_wl_sets() {
    for bin in BINS {
        let tck = bin.tck_min_ps as u64;
        assert_eq!(
            bin.cl_min,
            gddr4::timing::cl_min(13000, tck),
            "{}",
            bin.name
        );
        assert_eq!(bin.tck_max_dll_on_ps, 2000);
        // WL legality by Table 21 note 41
        let legal: Vec<u8> = (1u8..=7)
            .filter(|w| {
                let ns = *w as u64 * tck;
                (*w > 2 || ns >= 2000) && (*w < 6 || ns >= 5000)
            })
            .collect();
        // the bin's wl_legal is the model's recommended set: WL 1 is excluded everywhere (too short for every bin of the table)
        let want: Vec<u8> = legal.into_iter().filter(|w| *w >= 2).collect();
        assert_eq!(bin.wl_legal.to_vec(), want, "{}", bin.name);
    }
}

#[test]
fn mode_register_fields_decode_like_the_table() {
    let field = |reg: &str, name: &str| {
        MR_FIELDS
            .iter()
            .find(|f| f.reg == reg && f.name == name)
            .unwrap()
    };
    // WR and CL: every code
    for (code, val) in field("MR", "WR").enc {
        assert_eq!(WR_CODES[*code as usize] as i32, val.unwrap());
        let m = ModeRegisters {
            mr: *code as u16,
            ..Default::default()
        };
        assert_eq!(m.wr() as i32, val.unwrap());
    }
    for (code, val) in field("MR", "CL").enc {
        assert_eq!(CL_CODES[*code as usize] as i32, val.unwrap());
        let m = ModeRegisters {
            mr: (*code as u16) << 3,
            ..Default::default()
        };
        assert_eq!(m.cl() as i32, val.unwrap());
    }
    // every CL 7..22 exists exactly once
    let mut cls: Vec<u32> = CL_CODES.to_vec();
    cls.sort();
    assert_eq!(cls, (7..=22).collect::<Vec<u32>>());
    for (code, val) in field("MR", "WL").enc {
        let m = ModeRegisters {
            mr: (*code as u16) << 9,
            ..Default::default()
        };
        assert_eq!(m.wl().map(|w| w as i32), *val);
    }
    for (code, val) in field("EMR", "PREAMBLE").enc {
        let m = ModeRegisters {
            emr: (*code as u16) << 4,
            ..Default::default()
        };
        assert_eq!(m.preamble().map(|w| w as i32), *val);
    }
    for (code, val) in field("EMR2", "OCD_PD").enc {
        let m = ModeRegisters {
            emr2: *code as u16,
            ..Default::default()
        };
        assert_eq!(m.ocd_pd(), val.unwrap());
        let m = ModeRegisters {
            emr2: (*code as u16) << 3,
            ..Default::default()
        };
        assert_eq!(m.ocd_term(), val.unwrap());
    }
    // single-bit and small fields at their documented positions
    for f in MR_FIELDS {
        assert!(f.hi >= f.lo && f.hi <= 12, "{}.{}", f.reg, f.name);
    }
    let m = ModeRegisters {
        mr: 1 << 8 | 1 << 7,
        emr: 1 << 7 | 1 << 8 | 1 << 9 | 1 << 10 | 1 << 11 | 3 << 2,
        emr2: 63 << 6,
        emr3: 1 << 5 | 1 << 8 | 1 << 9 | 3 << 10 | 1 << 6,
    };
    assert!(m.dll_reset() && m.test_mode());
    assert!(!m.dll_enabled() && m.read_dbi() && m.write_dbi() && m.dbi_ac() && m.vendor_id());
    assert_eq!(m.dq_term(), 3);
    assert_eq!(m.ras(), 63);
    assert!(m.lpterm() && m.parity_reset() && m.parity_enable());
    assert_eq!((m.parity_mask(), m.info()), (3, 1));
    // the encode helpers round-trip every value
    for v in [16, 18, 20, 6, 8, 10, 12, 14] {
        let m = ModeRegisters {
            mr: mr::encode_value("MR", "WR", 0, v),
            ..Default::default()
        };
        assert_eq!(m.wr() as i32, v);
    }
    for v in 7..=22 {
        let m = ModeRegisters {
            mr: mr::encode_value("MR", "CL", 0, v),
            ..Default::default()
        };
        assert_eq!(m.cl() as i32, v);
    }
    for v in 1..=5 {
        let m = ModeRegisters {
            emr: mr::encode_value("EMR", "PREAMBLE", 0, v),
            ..Default::default()
        };
        assert_eq!(m.preamble(), Some(v as u32));
    }
    // register select codes
    for (ba, r) in [
        (0u8, mr::Reg::Mr),
        (1, mr::Reg::Emr),
        (2, mr::Reg::Emr2),
        (3, mr::Reg::Emr3),
    ] {
        assert_eq!(mr::Reg::from_ba(ba), Some(r));
        assert_eq!(r.ba(), ba);
    }
    for ba in 4..8 {
        assert_eq!(mr::Reg::from_ba(ba), None);
    }
}

#[test]
fn vendor_ids_table_28() {
    let id = |n: &str| VENDOR_IDS.iter().find(|(v, _)| *v == n).unwrap().1;
    assert_eq!(
        (
            id("Samsung"),
            id("Hynix"),
            id("Micron"),
            id("Elpida"),
            id("ESMT")
        ),
        (1, 6, 15, 3, 9)
    );
    assert_eq!(VENDOR_IDS.len(), 11);
}

#[test]
fn command_truth_table_decodes() {
    let lvl = |c: char| c == 'H';
    for r in COMMANDS {
        let b = r.csrcw.as_bytes();
        if b.len() != 4 || b.contains(&b'X') {
            continue; // rows with don't cares / alternatives are checked below
        }
        let c = decode(
            lvl(b[0] as char),
            lvl(b[1] as char),
            lvl(b[2] as char),
            lvl(b[3] as char),
        );
        assert_eq!(c.name(), r.abbr.replace("SRE", "AREF"), "{}", r.name);
    }
    // DESELECT: every CS# high pattern except the DTD encoding
    for rcw in 0..8u8 {
        let (ras, cas, we) = (rcw & 4 != 0, rcw & 2 != 0, rcw & 1 != 0);
        let c = decode(true, ras, cas, we);
        if ras && !cas && we {
            assert_eq!(c, Cmd::Dtd);
        } else {
            assert_eq!(c, Cmd::Des);
        }
    }
    // CS# low: the one encoding Table 5 does not list
    assert_eq!(decode(false, true, true, false), Cmd::Reserved);
    // pins() is the inverse of decode()
    for c in [
        Cmd::Des,
        Cmd::Nop,
        Cmd::Act,
        Cmd::Rd,
        Cmd::Wr,
        Cmd::Pre,
        Cmd::Aref,
        Cmd::Mrs,
        Cmd::Dtd,
        Cmd::Reserved,
    ] {
        let (a, b, d, e) = c.pins();
        assert_eq!(decode(a, b, d, e), c);
    }
    assert_eq!(COMMANDS.len(), 13);
    assert!(
        Cmd::Act.two_cycle()
            && Cmd::Mrs.two_cycle()
            && !Cmd::Dtd.two_cycle()
            && !Cmd::Nop.two_cycle()
    );
}

#[test]
fn address_multiplexing_table_3() {
    use gddr4::command::*;
    // every (BA, A12..A0) round-trips through the two cycles
    for ba in 0..8u8 {
        for a in [
            0u16, 0x1fff, 0x0aaa, 0x1555, 0x0100, 0x0400, 0x0200, 0x0800, 0x1000, 0x00ff,
        ] {
            let f = CaFrame::new(Cmd::Act, ba, a);
            let c1 = cycle1_from_pins(f.pins1());
            assert_eq!(c1.ba, ba);
            assert_eq!(opcode(c1, f.pins2()), a);
            assert_eq!(row(c1, f.pins2()), a as u32);
            assert_eq!(cycle1_to_pins(c1), f.pins1());
        }
    }
    // cycle 1 pins: A10 = pin 0, BA0 = 1, A12 = 2, A11 = 3, A8 = 4, BA1 = 5, BA2 = 6, A9 = 7 (Table 3 columns by pin name A0/A10 ... A7/A9)
    let c = cycle1_from_pins(0b0000_0010);
    assert_eq!((c.ba, c.a8, c.a9, c.a10), (1, false, false, false));
    let c = cycle1_from_pins(0b0001_0000);
    assert!(c.a8 && c.ba == 0);
    assert_eq!(
        column(cycle1_from_pins(0b1000_0001), 0x38),
        0x38 | 1 << 8 | 1 << 9
    ); // A9 (pin 7) -> bit 8, A10 (pin 0) -> bit 9
}

// ---------------------------------------------------------------------------------------------------------------------------------
// the catalogue gate
// ---------------------------------------------------------------------------------------------------------------------------------
const TESTS: [&str; 6] = [
    include_str!("chk.rs"),
    include_str!("chk_data.rs"),
    include_str!("chk_power.rs"),
    include_str!("scan.rs"),
    include_str!("exact.rs"),
    include_str!("scenario.rs"),
];

#[test]
fn every_timing_parameter_is_classified() {
    let mut checked = 0;
    let mut produced = 0;
    let mut notes = 0;
    for p in PARAMS {
        match classify_param(p.id) {
            Class::Checked(rules) => {
                checked += 1;
                assert!(!rules.is_empty());
                if !p.id.starts_with("tREFI") {
                    let want = match p.kind {
                        gddr4::spec::Kind::Spec => Basis::Spec,
                        gddr4::spec::Kind::Formula => Basis::Formula,
                        gddr4::spec::Kind::Defined => Basis::Defined,
                        k => panic!("{}: a checked parameter of kind {k:?}", p.id),
                    };
                    assert_eq!(
                        rules[0].basis(),
                        want,
                        "{}: the rule's basis must match the parameter's kind",
                        p.id
                    );
                }
            }
            Class::Produced => {
                produced += 1;
                assert!(
                    matches!(
                        p.kind,
                        gddr4::spec::Kind::Produced
                            | gddr4::spec::Kind::Spec
                            | gddr4::spec::Kind::Defined
                    ),
                    "{}",
                    p.id
                );
            }
            Class::Note(why) => {
                notes += 1;
                assert!(why.len() > 10, "{}", p.id);
            }
        }
    }
    println!(
        "timing parameters: {} ({checked} checked, {produced} produced, {notes} notes)",
        PARAMS.len()
    );
}

#[test]
fn every_rule_has_a_test_and_a_citation() {
    for r in Rule::ALL {
        assert!(!r.src().is_empty(), "{r:?}");
        let needle = format!("Rule::{r:?}");
        let n: usize = TESTS.iter().map(|t| t.matches(&needle).count()).sum();
        assert!(n >= 1, "rule {r:?} has no test");
        // a negative case: the rule appears where a test asserts it is reported (the boundary helpers or an `only` / `has` check)
        let neg: usize = TESTS
            .iter()
            .flat_map(|t| t.lines())
            .filter(|l| l.contains(&needle))
            .filter(|l| ["bnd", ".only(", ".has(", "assert", "Rule::tS"].iter().any(|k| l.contains(k)))
            .count();
        assert!(neg >= 1, "rule {r:?} has no negative case");
    }
    let (mut spec, mut formula, mut defined) = (0, 0, 0);
    for r in Rule::ALL {
        match r.basis() {
            Basis::Spec => spec += 1,
            Basis::Formula => formula += 1,
            Basis::Defined => defined += 1,
        }
    }
    println!(
        "rules: {} ({spec} spec, {formula} formula, {defined} defined here)",
        Rule::ALL.len()
    );
}

#[test]
fn rule_names_are_unique() {
    let mut names: Vec<&str> = Rule::ALL.iter().map(|r| r.name()).collect();
    names.sort();
    let n = names.len();
    names.dedup();
    assert_eq!(n, names.len());
    for r in Rule::ALL {
        assert_eq!(Rule::by_name(r.name()), Some(*r));
    }
}
