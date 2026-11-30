// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! KAT-HBM3: the tables in docs/ref/hbm3 against the model: timing.toml classification and generated rate rows, command truth tables
//! against the decoder, rounding rules, ECC severity, DBI, parity and the mode register accessors.
#![allow(clippy::field_reassign_with_default)]
use hbm3::command::*;
use hbm3::config::RfmLevel;
use hbm3::datapath::DataPath;
use hbm3::generated::{RATES, TRFCAB, TRFCPB};
use hbm3::memory::{Fault, Severity};
use hbm3::mr::ModeRegisters;
use hbm3::rules::{ParamUse, classify_param};
use hbm3::{Config, Rule};
use std::collections::BTreeMap;

const TIMING: &str = include_str!("../../../docs/ref/hbm3/timing.toml");
const COMMANDS: &str = include_str!("../../../docs/ref/hbm3/commands.toml");

/// Blocks of `[[name]]` with `key = value` lines (values kept as raw strings).
fn blocks<'a>(src: &'a str, name: &str) -> Vec<BTreeMap<&'a str, &'a str>> {
    let hdr = format!("[[{name}]]");
    let mut out = Vec::new();
    let mut cur: Option<BTreeMap<&str, &str>> = None;
    for l in src.lines() {
        let l = l.trim();
        if l.starts_with("[[") || l.starts_with('[') {
            if let Some(c) = cur.take() {
                out.push(c);
            }
            if l == hdr {
                cur = Some(BTreeMap::new());
            }
        } else if let Some(c) = cur.as_mut()
            && let Some((k, v)) = l.split_once(" = ")
        {
            c.insert(k.trim(), v.trim());
        }
    }
    if let Some(c) = cur {
        out.push(c);
    }
    out
}

fn unq(s: &str) -> &str {
    s.trim_matches('"')
}

#[test]
fn every_timing_parameter_is_classified_and_cited() {
    let ps = blocks(TIMING, "param");
    assert_eq!(ps.len(), 846, "timing.toml row count");
    let mut names = std::collections::BTreeSet::new();
    for p in &ps {
        let n = unq(p["name"]);
        assert!(classify_param(n).is_some(), "timing.toml parameter {n} is not classified by the model");
        assert!(p["src"].contains("JESD238B.01"), "{n} has no citation");
        names.insert(n.to_string());
    }
    // every classified rule name appears in the table
    for n in &names {
        if let Some(ParamUse::Rule(r)) = classify_param(n) {
            assert!(Rule::ALL.contains(&r));
        }
    }
    assert!(names.len() >= 70, "{} distinct parameters", names.len());
}

#[test]
fn rate_rows_match_timing_toml() {
    let ps = blocks(TIMING, "param");
    for r in RATES {
        let g = format!("{:.1}", r.gbps_x10 as f64 / 10.0);
        let get = |name: &str| ps.iter().find(|p| unq(p["name"]) == name && p["rate_gbps"] == g).unwrap_or_else(|| panic!("{name} @ {g}"));
        let fck = get("fCK");
        assert_eq!(fck["max"].parse::<u32>().unwrap(), r.fck_max_mhz, "fCK max @ {g}");
        let tck = get("tCK");
        assert_eq!(tck["min"].parse::<u32>().unwrap(), r.tck_min_ps, "tCK min @ {g}");
        assert_eq!(get("tIS")["min"].parse::<u32>().unwrap(), r.tis_ps, "tIS @ {g}");
        assert_eq!(get("tIH")["min"].parse::<u32>().unwrap(), r.tih_ps, "tIH @ {g}");
        assert_eq!(get("tCIPW")["min"].parse::<u32>().unwrap(), r.tcipw_ps, "tCIPW @ {g}");
    }
    assert_eq!(RATES.len(), 9);
}

#[test]
fn density_tables_match_timing_toml() {
    let ds = blocks(TIMING, "density_param");
    for d in &ds {
        let name = unq(d["name"]);
        let die: u32 = d.get("die_gb").and_then(|x| x.parse().ok()).unwrap_or(0);
        if name == "tRFCab" {
            let h: u32 = d["stack_high"].parse().unwrap();
            let e = TRFCAB.iter().find(|e| e.0 == die && e.1 == h).unwrap();
            assert_eq!(e.3.map(|x| x.to_string()), d.get("min").map(|x| x.to_string()), "tRFCab {die}Gb {h}-high");
        }
        if name == "tRFCpb" {
            let e = TRFCPB.iter().find(|e| e.0 == die).unwrap();
            assert_eq!(e.1.map(|x| x.to_string()), d.get("min").map(|x| x.to_string()), "tRFCpb {die}Gb");
        }
    }
}

/// Deterministic fill of the symbolic bits.
fn fill(sym: &[&str], seed: u32) -> u16 {
    let mut v = 0u16;
    for (i, s) in sym.iter().enumerate() {
        let bit = match *s {
            "H" => true,
            "L" => false,
            _ => (seed.wrapping_mul(2654435761).rotate_left(i as u32 * 3 + 1) >> 7) & 1 == 1,
        };
        v |= (bit as u16) << i;
    }
    v
}

fn syms(raw: &str) -> Vec<&str> {
    raw.trim_matches(['[', ']']).split(',').map(|x| unq(x.trim())).collect()
}

#[test]
fn row_truth_table_decodes() {
    for c in blocks(COMMANDS, "row_command") {
        let abbr = unq(c["abbr"]);
        let note = unq(c["note"]);
        if note.contains("beat 2") || note.contains("beat 3") {
            continue;
        }
        let clock = unq(c["clock"]);
        let s = syms(c["r0_r9"]);
        for seed in 0..64u32 {
            let code = fill(&s, seed);
            for rising in [true, false] {
                if clock == "R" && !rising || clock == "F" && rising {
                    continue;
                }
                let got = decode_row(code, rising).unwrap_or_else(|_| panic!("{abbr} {code:#05x} not decoded"));
                let want = match abbr {
                    "PDX/SRX" => continue,
                    a => a,
                };
                assert_eq!(got.abbr(), want, "code {code:#05x} rising {rising}");
                assert_eq!(decode_row(encode_row(&got), rising).unwrap(), got);
            }
        }
    }
}

#[test]
fn reserved_row_encodings_are_rejected() {
    // every code that matches no table row is RFU (Table 30 note 4)
    let rows: Vec<Vec<&str>> = blocks(COMMANDS, "row_command").iter().filter(|c| !unq(c["note"]).contains("beat 2") && !unq(c["note"]).contains("beat 3")).map(|c| syms(c["r0_r9"])).collect();
    let mut rejected = 0;
    for code in 0..1024u16 {
        let listed = rows.iter().any(|s| s.iter().enumerate().take(4).all(|(i, x)| match *x {
            "H" => code >> i & 1 == 1,
            "L" => code >> i & 1 == 0,
            _ => true,
        }));
        if !listed {
            assert!(decode_row(code, true).is_err(), "{code:#05x} should be reserved");
            rejected += 1;
        }
    }
    assert!(rejected > 0);
}

#[test]
fn column_truth_table_decodes() {
    let cs = blocks(COMMANDS, "column_command");
    let mut i = 0;
    while i < cs.len() {
        let (r, f) = (&cs[i], &cs[i + 1]);
        i += 2;
        let abbr = unq(r["abbr"]);
        assert_eq!(unq(f["abbr"]), abbr);
        let (sr, sf) = (syms(r["c0_c7"]), syms(f["c0_c7"]));
        for seed in 0..64u32 {
            let (a, b) = (fill(&sr, seed), fill(&sf, seed ^ 0x55));
            let got = decode_col(a, b).unwrap_or_else(|_| panic!("{abbr} {a:#04x} {b:#04x}"));
            assert_eq!(got.abbr(), abbr, "{a:#04x} {b:#04x}");
            let (a2, b2) = encode_col(&got);
            assert_eq!(decode_col(a2, b2).unwrap(), got);
        }
    }
}

#[test]
fn column_address_fields_round_trip() {
    for pc in 0..2u8 {
        for sid in 0..4u8 {
            for ba in 0..16u8 {
                for col in [0u8, 1, 17, 31] {
                    for ap in [false, true] {
                        let c = ColCmd::Rd { bank: BankAddr { pc, sid, ba }, col, ap };
                        let (a, b) = encode_col(&c);
                        assert_eq!(decode_col(a, b).unwrap(), c);
                        let w = ColCmd::Wr { bank: BankAddr { pc, sid, ba }, col, ap };
                        let (a, b) = encode_col(&w);
                        assert_eq!(decode_col(a, b).unwrap(), w);
                    }
                }
            }
        }
    }
    for ma in 0..16u8 {
        for op in [0u8, 1, 0x55, 0xaa, 0xff] {
            let c = ColCmd::Mrs { ma, op };
            let (a, b) = encode_col(&c);
            assert_eq!(decode_col(a, b).unwrap(), c);
        }
    }
    // MA4 = 1 survives decode (the device reports it as a reserved code)
    let (a, b) = encode_col(&ColCmd::Mrs { ma: 16, op: 0 });
    assert_eq!(decode_col(a, b).unwrap(), ColCmd::Mrs { ma: 16, op: 0 });
}

#[test]
fn act_row_address_beats() {
    for row in [0u32, 1, 255, 256, 0x1234, 0x7fff] {
        let (b2, b3) = (act_beat2(row), act_beat3(row));
        let r = ((b2 >> 2) & 0x7f) as u32;
        let lo = ((b3 >> 2) & 0xff) as u32;
        assert_eq!(r << 8 | lo, row);
    }
}

#[test]
fn rounding_rules_per_data_rate() {
    // vendor profile defaults (DEFINED HERE): tRRDL 4 ns, tRRDS 2 ns, tFAW 16 ns, tRAS 33 ns, tRP 14 ns, tRC 47 ns
    for r in RATES {
        let tck = r.tck_min_ps.div_ceil(4) * 4;
        let c = Config::new(r.gbps_x10, tck, 16, 8).unwrap();
        let ch = hbm3::Channel::new(c);
        let t = tck as u64;
        let ceil = |ps: u64| ps.div_ceil(t);
        assert_eq!(ch.limit_hc(Rule::tRRDL).unwrap(), 2 * ceil(4000));
        assert_eq!(ch.limit_hc(Rule::tRRDS).unwrap(), 2 * ceil(2000));
        assert_eq!(ch.limit_hc(Rule::tFAW).unwrap(), 2 * ceil(16000));
        assert_eq!(ch.limit_hc(Rule::tRC).unwrap(), 2 * ceil(48000));
        // tRAS / tRP: N = 0.5 x RU(2 t / tCK) in half cycles
        assert_eq!(ch.limit_hc(Rule::tRAS).unwrap(), (2 * 30000u64).div_ceil(t));
        assert_eq!(ch.limit_hc(Rule::tRP).unwrap(), (2 * 14000u64).div_ceil(t));
        assert_eq!(ch.limit_hc(Rule::tCCDS).unwrap(), 4);
        assert_eq!(ch.limit_hc(Rule::tCCDL).unwrap(), 2 * 4u64.max(ceil(2500)));
        assert_eq!(ch.limit_hc(Rule::tRREFD).unwrap(), 2 * 3u64.max(ceil(8000)));
        assert_eq!(ch.limit_hc(Rule::tXP).unwrap(), (2 * 7500u64.max(10 * t)).div_ceil(t));
        assert_eq!(ch.limit_hc(Rule::tPPD).unwrap(), 4);
        assert_eq!(ch.limit_hc(Rule::tRFCab).unwrap(), 2 * ceil(350_000));
    }
}

#[test]
fn rtw_follows_table93_note18() {
    // (RL + BL/4 - WL + 0.5) x tCK + tWDQS2DQ_O(max) - tWDQS2DQ_I(min), rounded up: RL 18, WL 6 at tCK 628 with 2.5 ns and 150 ps
    let mut c = Config::default_6400();
    c.vendor = Default::default();
    let mut b = hbm3::Channel::new(c);
    b.set_mode_register(1, 6);
    b.set_mode_register(2, 18);
    let ps = (18 + 2 - 6) * 628 + 314 + 2500 - 150;
    assert_eq!(b.limit_hc(Rule::tRTW).unwrap(), 2 * (ps as u64).div_ceil(628));
}

#[test]
fn stack_geometry_per_density() {
    for (die, high, banks, gb) in [(8u32, 4u32, 16u32, 2u32), (8, 8, 32, 4), (16, 8, 32, 8), (16, 12, 48, 12), (24, 16, 64, 24), (32, 16, 64, 32)] {
        let c = Config::new(64, 628, die, high).unwrap();
        assert_eq!(c.banks_per_pc(), banks);
        assert_eq!(c.ch_gb(), gb);
        // 1 KB page: rows x banks x 1 KB = half the channel
        assert_eq!(c.rows() as u64 * banks as u64 * 1024 * 8, gb as u64 * (1 << 30) / 2);
    }
}

#[test]
fn rfm_threshold_decoding() {
    let l = RfmLevel::from_codes(0, 0, 0);
    assert_eq!((l.raaimt, l.raammt), (32, 96));
    let l = RfmLevel::from_codes(6, 3, 1);
    assert_eq!((l.raaimt, l.raammt, l.decrement_per_ref()), (80, 480, 40));
}

#[test]
fn dbi_table29() {
    // more than four transitions invert; exactly four invert only after DBI was HIGH; fewer never
    assert_eq!(DataPath::dbi_byte(0x00, false, 0x1f), (0xe0, true));
    assert_eq!(DataPath::dbi_byte(0x00, false, 0x0f), (0x0f, false));
    assert_eq!(DataPath::dbi_byte(0x00, true, 0x0f), (0xf0, true));
    assert_eq!(DataPath::dbi_byte(0xff, true, 0xff), (0xff, false));
    for prev in 0..=255u8 {
        for byte in [0u8, 0x0f, 0xaa, 0xff, 0x81] {
            for pd in [false, true] {
                let (tx, inv) = DataPath::dbi_byte(prev, pd, byte);
                assert_eq!(tx, if inv { !byte } else { byte });
                assert!((prev ^ tx).count_ones() <= 4, "inverted byte transitions at most 4");
            }
        }
    }
}

#[test]
fn ecc_severity_classes_table59() {
    let mut f = Fault::default();
    assert_eq!(f.classify(), Severity::Ne);
    f.d[0] = 1;
    assert_eq!(f.classify(), Severity::Ces);
    f.d[0] = 0b101; // two bits, one 16-bit symbol
    assert_eq!(f.classify(), Severity::Cem);
    f.d[0] = 1 | 1 << 16; // two symbols
    assert_eq!(f.classify(), Severity::Ue);
    let f = Fault { d: [0; 4], m: 1 };
    assert_eq!(f.classify(), Severity::Ces);
    assert_eq!(Severity::Ne.sev_bits(), 0b00);
    assert_eq!(Severity::Ces.sev_bits(), 0b01);
    assert_eq!(Severity::Cem.sev_bits(), 0b11);
    assert_eq!(Severity::Ue.sev_bits(), 0b10);
}

#[test]
fn ca_parity_is_even_over_all_pins() {
    for r in [0u16, 0b1111, 0x3ff, 0x155] {
        for c in [0u16, 0b111, 0xff, 0x5a] {
            for arfu in [false, true] {
                let apar = apar_for(r, c, arfu);
                assert_eq!((r.count_ones() + c.count_ones() + arfu as u32 + apar as u32) % 2, 0);
            }
        }
    }
}

#[test]
fn mode_register_fields() {
    let mut m = ModeRegisters::reset();
    assert!(m.tcsr(), "MR0 OP2 TCSR is the documented default");
    m.r[0] = 0b1111_0011;
    assert!(m.tm() && m.capar() && m.wpar() && m.rpar() && m.wdbi() && m.rdbi());
    m.r[1] = (3 << 5) | 9;
    assert_eq!((m.pl(), m.wl()), (3, 9));
    m.r[2] = 22;
    m.r[3] = 33;
    m.r[4] = 44;
    m.r[5] = 0xf5;
    assert_eq!((m.rl(), m.wr(), m.ras(), m.rtp()), (22, 33, 44, 5));
    m.r[8] = 0b0011_1111;
    assert_eq!(m.rfml(), 3);
    assert!(m.wdqs2ck() && m.ecslog_auto_reset() && m.dcm() && m.da_lockout());
    m.r[9] = 0xff;
    assert!(m.ecsres() && m.ecscem() && m.ecssrf() && m.ecsref() && m.eccvec() && m.ecctm() && m.sevr() && m.md());
    m.r[11] = 0xa5;
    assert_eq!((m.dca(0), m.dca(1)), (5, 10));
    assert!(hbm3::mr::reserved_problems(1, 3, 0).iter().any(|p| p.contains("WL")));
    assert!(hbm3::mr::reserved_problems(1, 6, 0).is_empty());
    assert!(!hbm3::mr::reserved_problems(16, 0, 0).is_empty());
}

#[test]
fn lattice_equivalent_limits_are_even_at_every_rate() {
    // docs/ref/hbm3/mutation-report.md: a limit of 2k half cycles measured between two RISING-edge commands cannot be undershot by one half
    // cycle (the gap is always even), so the -1 mutant of these limits is equivalent. This pins the premise at every data rate and several MR sets.
    let even = [
        Rule::tCCDL, Rule::tCCDR, Rule::tCCDS, Rule::tDAL, Rule::tFAW, Rule::tMOD, Rule::tMRD, Rule::tMRSPDE, Rule::tRC, Rule::tRCDRD, Rule::tRCDWR,
        Rule::tRDMRS, Rule::tRDPDE, Rule::tRDSRE, Rule::tREFPBPDE, Rule::tREFPDE, Rule::tRFCab, Rule::tRFCpb, Rule::tRRDL, Rule::tRRDS, Rule::tRREFD,
        Rule::tRTW, Rule::tWRAPDE, Rule::tWRMRS, Rule::tWRPDE, Rule::tWTRL, Rule::tWTRS, Rule::tACTPDE, Rule::tPRPDER,
    ];
    for r in RATES {
        let tck = r.tck_min_ps.div_ceil(4) * 4;
        for (wl, rl, pl) in [(6u8, 18u8, 0u8), (4, 10, 2), (9, 30, 4)] {
            let mut ch = hbm3::Channel::new(Config::new(r.gbps_x10, tck, 16, 8).unwrap());
            ch.set_mode_register(1, pl << 5 | wl);
            ch.set_mode_register(2, rl);
            ch.set_mode_register(3, 24);
            for x in even {
                assert_eq!(ch.limit_hc(x).unwrap() % 2, 0, "{} at {} Gb/s", x.name(), r.gbps_x10);
            }
        }
    }
}
