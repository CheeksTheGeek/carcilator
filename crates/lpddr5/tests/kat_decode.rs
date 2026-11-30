// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! KAT-LPDDR5 command decode: every `[[command]]` row of docs/ref/lpddr5/commands.toml (Table 201) with every variable cell randomised, for every
//! bank architecture its F1 columns exist for, and every `[[cas_combo]]` row (Table 202).

#![allow(clippy::collapsible_if)]
use lpddr5::command::{Cmd, decode};
use lpddr5::timing::Org;

const TOML: &str = include_str!("../../../docs/ref/lpddr5/commands.toml");

struct Rng(u64);
impl Rng {
    fn bit(&mut self) -> bool {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 & 0x100 != 0
    }
}

#[derive(Default, Clone)]
struct Row {
    abbr: String,
    cs: String,
    r1: Vec<String>,
    f1: Vec<String>,
    f1_bg: Vec<String>,
    f1_b16: Vec<String>,
    f1_b8: Vec<String>,
}

fn list(v: &str) -> Vec<String> {
    v.trim().trim_start_matches('[').trim_end_matches(']').split(',').map(|x| x.trim().trim_matches('"').to_string()).collect()
}

fn rows() -> Vec<Row> {
    let mut out: Vec<Row> = vec![];
    let mut cur: Option<Row> = None;
    for l in TOML.lines() {
        if l.starts_with("[[command]]") {
            if let Some(r) = cur.take() {
                out.push(r);
            }
            cur = Some(Row::default());
        } else if l.starts_with("[[") {
            if let Some(r) = cur.take() {
                out.push(r);
            }
        } else if let Some(r) = cur.as_mut() {
            if let Some((k, v)) = l.split_once(" = ") {
                let s = v.trim().trim_matches('"').to_string();
                match k {
                    "abbr" => r.abbr = s,
                    "cs_r1" => r.cs = s,
                    "r1" => r.r1 = list(v),
                    "f1" => r.f1 = list(v),
                    "f1_BG" => r.f1_bg = list(v),
                    "f1_B16" => r.f1_b16 = list(v),
                    "f1_B8" => r.f1_b8 = list(v),
                    _ => {}
                }
            }
        }
    }
    if let Some(r) = cur {
        out.push(r);
    }
    out
}

fn cells(rng: &mut Rng, c: &[String]) -> u8 {
    let mut v = 0u8;
    for (i, x) in c.iter().enumerate() {
        let b = match x.as_str() {
            "H" => true,
            "L" => false,
            _ => rng.bit(),
        };
        v |= (b as u8) << i;
    }
    v
}

fn expect(abbr: &str) -> &str {
    match abbr {
        "PRE-nA" | "PRE-A" => "PRE",
        a => a,
    }
}

#[test]
fn every_table_201_row_decodes_to_its_abbreviation() {
    let mut rng = Rng(0x9e3779b97f4a7c15);
    let mut checked = 0;
    for r in rows() {
        if r.abbr.is_empty() || r.cs != "H" || r.abbr == "CAS" {
            continue;
        }
        let mut orgs: Vec<(Org, &Vec<String>)> = vec![];
        for (o, f) in [(Org::Bg, &r.f1_bg), (Org::B16, &r.f1_b16), (Org::B8, &r.f1_b8)] {
            if !f.is_empty() {
                orgs.push((o, f));
            }
        }
        if orgs.is_empty() {
            orgs = vec![(Org::Bg, &r.f1), (Org::B16, &r.f1)];
        }
        for (org, f1) in orgs {
            for _ in 0..40 {
                let r1 = cells(&mut rng, &r.r1);
                let f1v = cells(&mut rng, f1);
                match decode(true, r1, f1v, org) {
                    Ok(c) => assert_eq!(c.abbr(), expect(&r.abbr), "{} r1={r1:07b} f1={f1v:07b} {org:?}", r.abbr),
                    Err(e) => panic!("{} r1={r1:07b} f1={f1v:07b} {org:?}: {e:?}", r.abbr),
                }
                checked += 1;
            }
        }
    }
    println!("kat_decode: {checked} decodes");
    assert!(checked > 600);
}

#[test]
fn cas_operand_table_202() {
    let mut n = 0;
    let mut name = String::new();
    for l in TOML.lines() {
        if let Some(v) = l.strip_prefix("operands = ") {
            let ops: Vec<char> = v.trim_matches('"').chars().filter(|c| !c.is_whitespace()).collect();
            // WS_WR WS_RD WS_FS DC0..3 WRX WXSA WXSB (V = either)
            assert_eq!(ops.len(), 10, "{name}");
            let nv = ops.iter().filter(|c| **c == 'V').count();
            for combo in 0..(1u32 << nv) {
                let mut vi = 0;
                let b: Vec<bool> = ops
                    .iter()
                    .map(|c| match c {
                        'H' => true,
                        'L' => false,
                        _ => {
                            vi += 1;
                            combo >> (vi - 1) & 1 == 1
                        }
                    })
                    .collect();
                // R1: CA0 L, CA1 L, CA2 H, CA3 H, CA4..6 = WS_WR, WS_RD, WS_FS
                let r1 = 0b0001100u8 | (b[0] as u8) << 4 | (b[1] as u8) << 5 | (b[2] as u8) << 6;
                let f1 = (b[3] as u8) | (b[4] as u8) << 1 | (b[5] as u8) << 2 | (b[6] as u8) << 3 | (b[7] as u8) << 4 | (b[8] as u8) << 5 | (b[9] as u8) << 6;
                let c = decode(true, r1, f1, Org::Bg).unwrap_or_else(|e| panic!("{name}: {ops:?} {e:?}"));
                assert!(matches!(c, Cmd::Cas(_)));
                n += 1;
            }
        } else if let Some(v) = l.strip_prefix("name = ") {
            name = v.to_string();
        }
    }
    for (wr, rd, fs, dc, wrx) in [(1u8, 1u8, 0u8, 0u8, 0u8), (0, 1, 1, 0, 0), (1, 0, 0, 1, 1), (0, 1, 0, 1, 0)] {
        let r1 = 0b1100u8 | (wr << 4) | (rd << 5) | (fs << 6);
        let f1 = dc | (wrx << 4);
        assert!(decode(true, r1, f1, Org::Bg).is_err(), "{wr}{rd}{fs} dc{dc} wrx{wrx} must be rejected");
    }
    println!("kat_decode: {n} CAS operand combinations");
    assert!(n >= 11);
}

#[test]
fn encode_is_the_inverse_of_decode() {
    use lpddr5::encode::encode;
    let mut n = 0;
    for org in [Org::Bg, Org::B16, Org::B8] {
        let cmds = [
            Cmd::Pde,
            Cmd::Act1 { bank: 5, row_hi: 0x5a },
            Cmd::Act2 { row_lo: 0x6a5 },
            Cmd::Pre { bank: Some(3) },
            Cmd::Pre { bank: None },
            Cmd::Ref { bank: Some(6) },
            Cmd::Ref { bank: None },
            Cmd::Rfm { bank: Some(2), sb0: true },
            Cmd::Mwr { bank: 3, c: 0x2d, ap: true },
            Cmd::Wr { bank: 3, c: 0x2d, ap: false, bl32: false },
            Cmd::Rd { bank: 4, c: 0x15, ap: true, bl32: false, b4: false },
            Cmd::Mpc(0x86),
            Cmd::Sre { pd: false, dsm: true },
            Cmd::Srx,
            Cmd::Mrw1(0x45),
            Cmd::Mrw2(0xa7),
            Cmd::Mrr(0x21),
            Cmd::Wff,
            Cmd::Rff,
            Cmd::Rdc,
        ];
        for c in cmds {
            let (r1, f1) = encode(&c, org);
            let d = decode(true, r1, f1, org).unwrap();
            assert_eq!(d, c, "{org:?}");
            n += 1;
        }
    }
    println!("encode round trips: {n}");
}
