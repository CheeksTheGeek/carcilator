// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! KAT-GDDR7 (PAM3): the symbol codes of JESD239F §2.9 against the generated tables, the burst mapping of Figure 7, the CRC-9
//! of §7.1 and the scrambler of §2.10.

use gddr7::generated::{BURST_MAP, ENC11B7S, SOURCE_HASHES};
use gddr7::pam3::*;
use gddr7::Level;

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
        ("timing.toml", include_str!("../../../docs/ref/gddr7/timing.toml")),
        ("commands.toml", include_str!("../../../docs/ref/gddr7/commands.toml")),
        ("mode_registers.toml", include_str!("../../../docs/ref/gddr7/mode_registers.toml")),
        ("pam3.toml", include_str!("../../../docs/ref/gddr7/pam3.toml")),
    ];
    for (name, text) in srcs {
        let want = SOURCE_HASHES.iter().find(|(n, _)| *n == name).unwrap().1;
        assert_eq!(fnv1a64(text.as_bytes()), want, "{name} changed: run python3 tools/gddr7/gen_tables.py");
    }
}

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
}

#[test]
fn table4_levels() {
    assert_eq!(Level::M1.code2(), Some(0b00));
    assert_eq!(Level::Z0.code2(), Some(0b01));
    assert_eq!(Level::P1.code2(), Some(0b11));
    assert_eq!(Level::X.code2(), None);
    assert_eq!(Level::from_code2(0b10), Level::X, "the invalid code 10 is X");
    for l in [Level::M1, Level::Z0, Level::P1] {
        assert_eq!(Level::from_code2(l.code2().unwrap()), l);
        assert_eq!(Level::from_trit(l.trit().unwrap()), l);
    }
    // four-state planes: any unknown bit is X
    assert_eq!(Level::from_planes(0b11, 0b01), Level::X);
    assert_eq!(Level::from_planes(0b11, 0), Level::P1);
}

#[test]
fn table5_3b2s() {
    // Table 5 (p.14): (b2 b1 b0) -> (S1, S0)
    let t: [(u8, i8, i8); 8] = [(0, 0, -1), (1, -1, 1), (2, 1, -1), (3, 0, 1), (4, -1, -1), (5, -1, 0), (6, 1, 0), (7, 1, 1)];
    for (b, s1, s0) in t {
        let s = enc3b2s(b);
        assert_eq!((s[1].trit().unwrap(), s[0].trit().unwrap()), (s1, s0), "b = {b}");
        assert_eq!(dec3b2s(s), Some(b));
    }
    // internal binary words: b = 000 -> S1 = 0 (01), S0 = -1 (00) = 0100; b = 111 -> 1111
    assert_eq!(word3b2s(0), 0b0100);
    assert_eq!(word3b2s(7), 0b1111);
    assert_eq!(word3b2s(1), 0b0011);
    // the Invalid row of Table 5 (S1 = 0, S0 = 0) and unknown symbols do not decode
    assert_eq!(dec3b2s([Level::Z0, Level::Z0]), None);
    assert_eq!(dec3b2s([Level::X, Level::P1]), None);
}

#[test]
fn table6_7_severity_poison() {
    assert_eq!(enc2b1s(Md { sev: true, psn: false }), Level::M1);
    assert_eq!(enc2b1s(Md { sev: true, psn: true }), Level::M1, "severity prevails over poison");
    assert_eq!(enc2b1s(Md { sev: false, psn: true }), Level::Z0);
    assert_eq!(enc2b1s(Md::default()), Level::P1);
    assert_eq!(dec2b1s(Level::M1), Some(Md { sev: true, psn: false }));
    assert_eq!(dec2b1s(Level::Z0), Some(Md { sev: false, psn: true }));
    assert_eq!(dec2b1s(Level::X), None);
    // NRZ (Table 7): SEV -> S0 = L; PSN (no SEV) -> S0 = H, S1 = L; none -> H H
    assert_eq!(enc_nrz_md(Md { sev: true, psn: false }).0, false);
    assert_eq!(enc_nrz_md(Md { sev: false, psn: true }), (true, false));
    assert_eq!(enc_nrz_md(Md::default()), (true, true));
    for md in [Md::default(), Md { sev: true, psn: false }, Md { sev: false, psn: true }] {
        let (a, b) = enc_nrz_md(md);
        assert_eq!(dec_nrz_md(a, b), md);
    }
}

#[test]
fn table8_11b7s_exact() {
    // every one of the 2048 rows of Table 8, by the recommended implementation of Figure 8
    for x in 0..2048u16 {
        assert_eq!(enc11b7s_word(x), ENC11B7S[x as usize], "11b7S input {x:#05x}");
        let s = enc11b7s(x);
        assert!(s.iter().all(|l| l.is_known()), "a codeword never uses the invalid symbol");
        assert_eq!(dec11b7s(&s), Some(x));
    }
    // all codewords distinct
    let mut seen = std::collections::HashSet::new();
    for x in 0..2048u16 {
        assert!(seen.insert(ENC11B7S[x as usize]));
    }
    // the 3^7 = 2187 seven-symbol words: exactly 2048 decode
    let mut valid = 0;
    for v in 0..2187u32 {
        let mut s = [Level::X; 7];
        let mut t = v;
        for l in s.iter_mut() {
            *l = Level::from_trit((t % 3) as i8 - 1);
            t /= 3;
        }
        if dec11b7s(&s).is_some() {
            valid += 1;
        }
    }
    assert_eq!(valid, 2048);
    // an unknown symbol never decodes
    let mut s = enc11b7s(5);
    s[3] = Level::X;
    assert_eq!(dec11b7s(&s), None);
    // two printed rows: 0x000 -> 0x447, 0x7ff -> as the table
    assert_eq!(enc11b7s_word(0), 0x447);
    assert_eq!(enc11b7s_word(1), 0x444);
}

#[test]
fn figure7_layout_matches_generated_and_is_structural() {
    assert_eq!(BURST_MAP.len(), 24);
    for e in BURST_MAP {
        let id: u8 = if e.name == "R" { R } else { e.name[1..].parse().unwrap() };
        let bits = enc_bits(id);
        let want: Vec<(u8, u8)> = e.data_bits.to_vec();
        assert_eq!(bits, want, "{} data bits", e.name);
        let syms = enc_syms(id);
        let want: Vec<(u8, u8)> = e.symbols.iter().map(|&(p, u)| (if p == "DQE" { 10 } else { p[2..].parse::<u8>().unwrap() }, u)).collect();
        assert_eq!(syms, want, "{} symbol slots", e.name);
    }
    // coverage: 256 data bits once, 176 slots once
    let mut bits = std::collections::HashSet::new();
    for id in (1..=23u8).chain([R]) {
        for b in enc_bits(id) {
            assert!(bits.insert(b));
        }
    }
    assert_eq!(bits.len(), 256);
    let mut slots = std::collections::HashSet::new();
    for id in (1..=23u8).chain([R, MD, CRC]) {
        for s in enc_syms(id) {
            assert!(slots.insert(s), "slot {s:?} used twice");
        }
    }
    // E12 puts symbols on DQ3 (2), DQ8, DQ9 and DQE (3): 4 + 1 + 1 + 3 = 7 slots; total 23 x 7 + 2 + 1 + 12
    assert_eq!(slots.len(), 23 * 7 + 2 + 1 + 12);
    assert_eq!(slots.len(), 176);
}

#[test]
fn crc9_matches_figure124_columns() {
    // the contribution of input bit n to the CRC (the parallel XOR equations of Figure 124): known columns
    let cols: [(usize, u16); 10] = [(0, 0x97), (1, 0x12e), (7, 0x3d), (50, 0x18e), (100, 0xe9), (150, 0x73), (160, 0x16c), (161, 0x4f), (162, 0x9e), (163, 0x13c)];
    for (n, c) in cols {
        let mut v = [false; 164];
        v[n] = true;
        assert_eq!(crc9(&v), c, "input bit {n}");
    }
    assert_eq!(crc9(&[true; 164]), 0x28);
    assert_eq!(crc9(&[false; 164]), 0);
    // linear
    let mut r = Rng(0x1234_5678_9abc_def1);
    for _ in 0..50 {
        let (mut a, mut b, mut c) = ([false; 164], [false; 164], [false; 164]);
        for i in 0..164 {
            a[i] = r.next() & 1 != 0;
            b[i] = r.next() & 1 != 0;
            c[i] = a[i] ^ b[i];
        }
        assert_eq!(crc9(&a) ^ crc9(&b), crc9(&c));
    }
}

fn rand_data(r: &mut Rng) -> [u32; 8] {
    let mut d = [0u32; 8];
    for x in d.iter_mut() {
        *x = r.next() as u32;
    }
    d
}

#[test]
fn pam3_burst_roundtrip_and_crc() {
    let mut r = Rng(0xdead_beef_0123_4567);
    for i in 0..300 {
        let d = rand_data(&mut r);
        let md = match i % 3 {
            0 => Md::default(),
            1 => Md { sev: false, psn: true },
            _ => Md { sev: true, psn: false },
        };
        for crc_en in [false, true] {
            let w = encode_pam3(&d, md, crc_en);
            // every slot is a known PAM3 level
            assert!(w.iter().all(|p| p.iter().all(|l| l.is_known())));
            let rx = decode_pam3(&w);
            assert!(rx.data_ok);
            assert_eq!(rx.data, d);
            assert_eq!(rx.md, Some(md));
            if crc_en {
                assert!(rx.crc_ok(), "a clean burst passes the CRC");
            } else {
                // CRC disabled: the field is all +1 (decodes to CRC 0x1ff-class value) and need not match
                assert!(w[PIN_DQE][4..].iter().all(|&l| l == Level::P1));
            }
        }
    }
}

#[test]
fn pam3_single_symbol_error_is_caught_by_crc() {
    let mut r = Rng(0x0f0f_1234_5555_aaaa);
    let d = rand_data(&mut r);
    let base = encode_pam3(&d, Md::default(), true);
    let mut caught = 0;
    let mut total = 0;
    for p in 0..11 {
        for u in 0..16 {
            if p == PIN_DQE && u >= 4 {
                continue; // CRC symbols themselves: a corrupted CRC field also mismatches, tested below
            }
            for l in [Level::M1, Level::Z0, Level::P1] {
                if l == base[p][u] {
                    continue;
                }
                let mut w = base;
                w[p][u] = l;
                total += 1;
                let rx = decode_pam3(&w);
                if !rx.crc_ok() || !rx.data_ok {
                    caught += 1;
                }
            }
        }
    }
    assert_eq!(caught, total, "every single-symbol error is detected (the code words are corrupted or the CRC differs)");
    // a corrupted CRC symbol
    let mut w = base;
    w[PIN_DQE][5] = if w[PIN_DQE][5] == Level::M1 { Level::P1 } else { Level::M1 };
    assert!(!decode_pam3(&w).crc_ok());
    // an unknown symbol anywhere is an error, never silently zero
    let mut w = base;
    w[3][9] = Level::X;
    let rx = decode_pam3(&w);
    assert!(!rx.data_ok || !rx.crc_ok());
    assert_eq!(rx.crc_calc, None);
}

#[test]
fn nrz_burst_roundtrip_and_crc() {
    let mut r = Rng(0x7777_1111_2222_3333);
    for i in 0..200 {
        let d = rand_data(&mut r);
        let md = if i % 2 == 0 { Md::default() } else { Md { sev: false, psn: true } };
        let w = encode_nrz(&d, md, true);
        let rx = decode_nrz(&w);
        assert!(rx.data_ok);
        assert_eq!(rx.data, d);
        assert_eq!(rx.md, Some(md));
        assert!(rx.crc_ok());
        let mut bad = w.clone();
        bad.dq[(i % 8) as usize][(i % 32) as usize] = if bad.dq[(i % 8) as usize][(i % 32) as usize] == Level::P1 { Level::M1 } else { Level::P1 };
        assert!(!decode_nrz(&bad).crc_ok(), "NRZ single bit error");
    }
    // CRC disabled in NRZ: the field is all ones (H)
    let w = encode_nrz(&[0; 8], Md::default(), false);
    assert!(w.dqe[8..].iter().all(|&l| l == Level::P1));
}

#[test]
fn scrambler_is_an_involution() {
    let mut r = Rng(99);
    let d = rand_data(&mut r);
    let mut s = d;
    scramble(&mut s, 0xa5c3_0f1e);
    assert_ne!(s, d);
    assert!(s.iter().zip(d.iter()).all(|(a, b)| a ^ b == 0xa5c3_0f1e));
    scramble(&mut s, 0xa5c3_0f1e);
    assert_eq!(s, d);
    let mut z = d;
    scramble(&mut z, 0);
    assert_eq!(z, d, "the default code 0 does not scramble");
}
