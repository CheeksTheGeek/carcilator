// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! KAT-LPDDR6: command truth table, data packet, DBI, link ECC, latency tables, and the catalogue gate (every timing.toml parameter classified,
//! every rule cited, named in a test and never built on a TBD value).
mod common;
use common::*;
use lpddr6::command::{decode, encode};
use lpddr6::config::{self, Variant};
use lpddr6::packet;
use lpddr6::rules::{classify_param, ParamUse};
use lpddr6::{link_ecc, Bits, Cmd, Rule};

fn all_cmds() -> Vec<Cmd> {
    let mut v = vec![Cmd::Nop, Cmd::Pde, Cmd::Srx, Cmd::Rfu];
    for pd in [false, true] {
        v.push(Cmd::Sre { pd });
    }
    for ab in [false, true] {
        for bank in [0u8, 5, 15] {
            for sc in [0u8, 1] {
                v.push(Cmd::Pre { ab, bank, sc });
                for rfm in [false, true] {
                    v.push(Cmd::Ref { ab, rfm, bank, other: ((bank >> 2) ^ 1) << 2 | (bank & 3), sc });
                }
            }
        }
    }
    for hi in [0u8, 1, 0x21, 0x3f] {
        v.push(Cmd::Act1 { row_hi: hi, bank: 9, sc: 1 });
    }
    for lo in [0u16, 1, 0x7ff, 0x555, 0x2aa] {
        v.push(Cmd::Act2 { row_lo: lo });
    }
    for long in [false, true] {
        for ws in [false, true] {
            for ap in [false, true] {
                for col in [0u8, 2, 63] {
                    v.push(Cmd::Wr { long, ws, ap, col, bank: 6, sc: 1, target: true });
                    v.push(Cmd::Wr { long, ws, ap, col, bank: 6, sc: 0, target: false });
                    v.push(Cmd::Rd { long, ws, ap, col, bank: 10, sc: 1 });
                }
            }
        }
    }
    for ws in [false, true] {
        for off in [false, true] {
            v.push(Cmd::Cas { ws, ws_off: off });
        }
        for ma in [0u8, 1, 0x7f, 0x80, 0xff] {
            v.push(Cmd::Mrr { ws, ma, sc: 1 });
        }
        v.push(Cmd::Wff { ws, target: true });
        v.push(Cmd::Rff { ws });
        v.push(Cmd::Rdc { ws });
    }
    for op in [0u8, 0x81, 0x90, 0xff] {
        v.push(Cmd::Mpc { op });
        v.push(Cmd::Mrw2 { op });
        v.push(Cmd::Mrw1 { ma: op, bc: true });
        v.push(Cmd::Mrw1 { ma: op, bc: false });
    }
    v
}

#[test]
fn command_encode_decode_roundtrip_and_uniqueness() {
    let cmds = all_cmds();
    for c in &cmds {
        let mut want = *c;
        // BL48 forms carry no C0 (it is fixed low)
        if let Cmd::Wr { long: true, ref mut col, .. } | Cmd::Rd { long: true, ref mut col, .. } = want {
            *col &= !1;
        }
        if let Cmd::Wr { target: false, .. } = want {}
        assert_eq!(decode(&encode(c), false).unwrap(), want, "{c:?}");
    }
    // distinct commands (different class / operand) never share a frame
    let mut seen = std::collections::HashMap::new();
    for c in &cmds {
        let f = encode(c);
        let key = (f.cs1, f.r1, f.f1, f.cs2, f.r2, f.f2);
        let mut norm = *c;
        if let Cmd::Wr { long: true, ref mut col, .. } | Cmd::Rd { long: true, ref mut col, .. } = norm {
            *col &= !1;
        }
        if let Some(prev) = seen.insert(format!("{key:?}"), norm) {
            assert_eq!(prev, norm, "two commands encode to one frame");
        }
    }
}

#[test]
fn commands_toml_lists_the_decoded_commands() {
    let t = include_str!("../../../docs/ref/lpddr6/commands.toml");
    let n = t.matches("[[command]]").count();
    assert_eq!(n, 23, "Table 254 has 23 commands");
    for name in ["NOP", "PDE", "SRE", "SRX", "PRE", "REF", "ACT-1", "ACT-2", "MPC", "CAS", "MRR", "WFF", "RFF", "RDC"] {
        assert!(t.contains(&format!("name = \"{name}")), "{name}");
    }
}

#[test]
fn des_and_x_decode() {
    let mut f = encode(&Cmd::Nop);
    f.cs1 = Bits::known(0);
    assert_eq!(decode(&f, false).unwrap(), Cmd::Des);
    let mut f = encode(&Cmd::Pde);
    f.f1 = Bits::new(0, 1);
    assert!(decode(&f, false).is_err());
}

#[test]
fn packet_slots_are_a_bijection() {
    let mut seen = [false; 256];
    let mut side = 0;
    for beat in 0..24 {
        for dq in 0..12 {
            match packet::payload_index(dq, beat) {
                Some(n) => {
                    assert!(!seen[n], "payload bit {n} mapped twice");
                    seen[n] = true;
                }
                None => {
                    assert!(packet::side_index(dq, beat).is_some());
                    side += 1;
                }
            }
        }
    }
    assert!(seen.iter().all(|b| *b));
    assert_eq!(side, 32, "32 non-payload bits per BL24 packet");
    let mut p = [0u8; 32];
    for (i, b) in p.iter_mut().enumerate() {
        *b = (i * 37 + 11) as u8;
    }
    let side = packet::Side { meta: Some(0xA5C3), tail: Some(0x1234) };
    let (q, m, t) = packet::unpack(&packet::pack(&p, side));
    assert_eq!((q, m, t), (p, 0xA5C3, 0x1234));
}

#[test]
fn dbi_rules() {
    let mut p = [0u8; 32];
    p[0] = 0xff;
    p[1] = 0x01; // 9 ones: inverted
    p[2] = 0x0f;
    p[3] = 0x0f; // 8 ones: not inverted
    let (w, i) = packet::read_dbi(&p);
    assert_eq!(i & 3, 1);
    assert_eq!((w[0], w[1]), (0x00, 0xfe));
    assert_eq!((w[2], w[3]), (0x0f, 0x0f));
    // enhanced write DBI with the default MR93 = 0x00 / MR94 = 0xff is conventional DBI
    assert_eq!(packet::write_dbi_decode(&w, i, 0x00, 0xff), p);
    // a custom XOR value
    let d = packet::write_dbi_decode(&[0x11; 32], 0, 0x0f, 0xff);
    assert_eq!(d[0], 0x1e);
}

#[test]
fn link_ecc_single_bit() {
    let mut p = [0u8; 32];
    for (i, b) in p.iter_mut().enumerate() {
        *b = (i as u8).wrapping_mul(91).wrapping_add(3);
    }
    let meta = 0xBEEF;
    let cb = link_ecc::check_bits(&p, meta);
    assert_eq!(link_ecc::decode(&p, meta, cb).1, link_ecc::Fix::Clean);
    for n in 0..256 {
        let mut q = p;
        q[n / 8] ^= 1 << (n % 8);
        let (_, fix) = link_ecc::decode(&q, meta, cb);
        assert_eq!(fix, link_ecc::Fix::Data(n));
        let mut m = meta;
        link_ecc::correct(&mut q, &mut m, fix);
        assert_eq!(q, p);
    }
    for k in 0..16 {
        assert_eq!(link_ecc::decode(&p, meta ^ (1 << k), cb).1, link_ecc::Fix::Meta(k));
        assert_eq!(link_ecc::decode(&p, meta, cb ^ (1 << k)).1, link_ecc::Fix::Check(k));
    }
    // every column is distinct and non-zero (a SEC code)
    let mut c = link_ecc::COLS.to_vec();
    assert!(c.iter().all(|x| *x != 0));
    c.sort();
    c.dedup();
    assert_eq!(c.len(), 272);
}

#[test]
fn latency_tables_spot_checks() {
    // Table 49 (no read DBI, normal mode, not DVFSL, no link protection): band 0 RL 7 / WL A 4; band 13 RL 56 / WL A 26 / nWTP 32
    let v = Variant::default();
    let l0 = config::latency(v, 0).unwrap();
    assert_eq!((l0.rl, l0.wl, l0.nwtp, l0.nacu), (7, 4, 6, 6));
    let l13 = config::latency(v, 13).unwrap();
    assert_eq!((l13.rl, l13.wl, l13.nwtp, l13.nrtp24, l13.nrtp48, l13.nacu), (56, 26, 32, 14, 26, 59));
    assert!(config::latency(v, 14).is_none(), "bands above 10667 Mbps are TBD");
    // WL set B
    let b = config::latency(Variant { wls_b: true, ..v }, 13).unwrap();
    assert_eq!(b.wl, 54);
    // read DBI adds latency
    assert!(config::latency(Variant { rdbi: true, ..v }, 13).unwrap().rl > l13.rl);
    // band selection by clock period
    assert_eq!(config::band_of_tck(2500), Some(1));
    assert_eq!(config::band_of_tck(628), Some(9));
    // tCCD (Table 382 / 381): 6 / 12 up to 6400 Mbps
    assert_eq!(config::bl_n(1, false).0, 6);
    assert_eq!(config::bl_n(1, true).0, 12);
}

// ------------------------------------------------------------------------------------------------ catalogue gate
/// Every `name = "..."` of the `[[param]]` rows of timing.toml with the value kinds of its min/max.
fn timing_params() -> Vec<(String, bool)> {
    let t = include_str!("../../../docs/ref/lpddr6/timing.toml");
    let mut out = Vec::new();
    for blk in t.split("[[param]]").skip(1).filter(|b| b.starts_with('\n')) {
        let blk = blk.split("\n[[").next().unwrap();
        let name = blk.lines().find_map(|l| l.strip_prefix("name = \"")).map(|s| s.trim_end_matches('"').to_string()).unwrap();
        let mn = blk.lines().find(|l| l.starts_with("min = ")).unwrap_or("");
        let mx = blk.lines().find(|l| l.starts_with("max = ")).unwrap_or("");
        let tbd = (mn.contains("tbd") && !mn.is_empty()) && (mx.is_empty() || mx.contains("tbd"));
        out.push((name, tbd));
    }
    out
}

#[test]
fn every_timing_parameter_is_classified_and_tbd_is_never_checked() {
    let params = timing_params();
    assert!(params.len() > 200, "{}", params.len());
    let mut unclassified = std::collections::BTreeSet::new();
    for (n, tbd) in &params {
        match classify_param(n) {
            None => {
                unclassified.insert(n.clone());
            }
            Some(ParamUse::Checked(r)) => assert!(!tbd, "{n} is TBD in the specification but classified as the checked rule {r:?}"),
            _ => {}
        }
    }
    assert!(unclassified.is_empty(), "unclassified timing.toml parameters: {unclassified:?}");
}

#[test]
fn every_rule_is_cited_and_named_in_a_test() {
    let srcs = [include_str!("rules_core.rs"), include_str!("rules_state.rs"), include_str!("features.rs"), include_str!("clockstop.rs"), include_str!("vref.rs"), include_str!("train.rs"), include_str!("train2.rs")].join("\n");
    let mut missing = Vec::new();
    for r in Rule::ALL {
        assert!(r.src().starts_with("JESD209-6"), "{r:?} has no citation");
        if !srcs.contains(&format!("Rule::{r:?}")) {
            missing.push(r.name());
        }
    }
    assert!(missing.is_empty(), "rules with no test: {missing:?}");
    let mut names: Vec<_> = Rule::ALL.iter().map(|r| r.name()).collect();
    names.sort();
    names.dedup();
    assert_eq!(names.len(), Rule::ALL.len(), "rule names are unique");
}

#[test]
fn rate_set_covers_three_latency_regimes() {
    let bands: Vec<_> = RATES.iter().map(|r| config::band_of_tck(r.0)).collect();
    assert_eq!(bands, [Some(1), Some(4), Some(9)]);
}
