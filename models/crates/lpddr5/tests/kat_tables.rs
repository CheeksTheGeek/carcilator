// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! KAT-LPDDR5: generated tables vs. independent transcriptions, link ECC, burst length table and the parameter catalogue gate.

#![allow(clippy::collapsible_if)]
use lpddr5::ecc::{EccStatus, decode_data, decode_dmi, encode_data, encode_dmi};
use lpddr5::generated::{COMBO, MR1_WL, PARAM_NAMES};
use lpddr5::rules::{ParamUse, classify_param};
use lpddr5::timing::{Config, Kind, Org, Timings, Width, bl_n, Mode};

/// The catalogue gate: every timing.toml parameter name is classified; prints the count (a gate that matches nothing must not pass).
#[test]
fn catalogue_classifies_every_parameter() {
    let mut rules = 0;
    let mut other = 0;
    let mut bad = vec![];
    for (n, _) in PARAM_NAMES {
        match classify_param(n) {
            None => bad.push(*n),
            Some(ParamUse::Rule(_)) => rules += 1,
            Some(_) => other += 1,
        }
    }
    println!("catalogue: {} names, {rules} checked rules, {other} derived / output / statistic / not simulated", PARAM_NAMES.len());
    assert!(bad.is_empty(), "unclassified: {bad:?}");
    assert!(PARAM_NAMES.len() > 100 && rules > 40);
}

#[test]
fn link_ecc_roundtrip_single_double() {
    let mut beats = [0u8; 16];
    for (i, b) in beats.iter_mut().enumerate() {
        *b = (i as u8).wrapping_mul(37).wrapping_add(11);
    }
    let c = encode_data(&beats);
    let mut ok = beats;
    assert_eq!(decode_data(&mut ok, c).status, EccStatus::Ok);
    for b in 0..16 {
        for dq in 0..8 {
            let mut x = beats;
            x[b] ^= 1 << dq;
            let d = decode_data(&mut x, c);
            assert_eq!(d.status, EccStatus::Sbe(Some((b, dq))));
            assert_eq!(x, beats, "single error corrected");
        }
    }
    // check bit errors
    for k in 0..9 {
        let mut x = beats;
        assert_eq!(decode_data(&mut x, c ^ (1 << k)).status, EccStatus::Sbe(None));
    }
    // double errors are detected, never mis-corrected
    for (a, b) in [(0usize, 1usize), (5, 77), (100, 127), (8, 9)] {
        let mut x = beats;
        x[a / 8] ^= 1 << (a % 8);
        x[b / 8] ^= 1 << (b % 8);
        let d = decode_data(&mut x, c);
        assert_eq!(d.status, EccStatus::Dbe, "bits {a},{b}");
    }
    // DMI code
    let m: u16 = 0b1010_0110_0101_0011;
    let cd = encode_dmi(m);
    for b in 0..16 {
        let mut x = m ^ (1 << b);
        let (_, st) = decode_dmi(&mut x, cd);
        assert_eq!(st, EccStatus::Sbe(Some((b, 0))));
        assert_eq!(x, m);
    }
    let mut x = m ^ 0b11;
    assert_eq!(decode_dmi(&mut x, cd).1, EccStatus::Dbe);
}

#[test]
fn burst_length_table_339() {
    // (org, ckr, bl32, same_bg) -> (BL/n, min, max)
    assert_eq!(bl_n(Org::B16, 2, false, false), (4, 4, 4));
    assert_eq!(bl_n(Org::B16, 2, true, false), (8, 8, 8));
    assert_eq!(bl_n(Org::B16, 4, false, true), (2, 2, 2));
    assert_eq!(bl_n(Org::B16, 4, true, true), (4, 4, 4));
    assert_eq!(bl_n(Org::B8, 2, true, false), (8, 8, 8));
    assert_eq!(bl_n(Org::B8, 4, true, false), (4, 4, 4));
    assert_eq!(bl_n(Org::Bg, 4, false, true), (4, 2, 4));
    assert_eq!(bl_n(Org::Bg, 4, false, false), (2, 2, 4));
    assert_eq!(bl_n(Org::Bg, 4, true, true), (8, 6, 8));
    // different BG: BL/n = 2, min 6 / max 8 are the merged BL32 cells of Table 339
    assert_eq!(bl_n(Org::Bg, 4, true, false), (2, 6, 8));
}

#[test]
fn latency_tables_spot_checks() {
    // Table 63 first rows (WL in nCK of CK: 2 at 4:1, 4 at 2:1)
    assert!(MR1_WL.iter().any(|r| r.0 == 4 && r.1 == 0 && r.2 == 2));
    assert!(MR1_WL.iter().any(|r| r.0 == 2 && r.1 == 0 && r.2 == 4));
    // Tables 12 / 13: LPDDR5X 8B does not exist; L5-6400 BG 4:1 reaches 6400
    assert!(!COMBO.iter().any(|c| c.0.starts_with("L5X") && c.3 == "B8"));
    assert!(COMBO.iter().any(|c| c.0 == "L5-6400" && c.3 == "BG" && c.2 == 4 && c.4 == 6400));
}

#[test]
fn timings_resolve_for_every_core_configuration() {
    let mut n = 0;
    for kind in [Kind::L5, Kind::L5X] {
        for width in [Width::X16, Width::X8] {
            for org in [Org::Bg, Org::B16, Org::B8] {
                for dv in 0..3u8 {
                    for wecc in [false, true] {
                        let grade = if kind == Kind::L5 { 6400 } else { 8533 };
                        let cfg = Config::new(kind, width, 16, 1250, grade).unwrap();
                        let mode = Mode { org, ckr: 4, dvfsc: dv, wecc, recc: false };
                        if let Ok(t) = Timings::resolve(&cfg, &mode) {
                            assert!(t.pristine("tRCD") > 0 && t.pristine("tRAS") > 0 && t.pristine("tRPab") >= t.pristine("tRPpb"), "{}", t.cfg_key);
                            n += 1;
                        }
                    }
                }
            }
        }
    }
    println!("resolved {n} configurations");
    assert!(n >= 20);
}
