// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! KAT-GDDR7 (CA bus): every command of Table 75 against docs/ref/gddr7/commands.toml, CABI and CAPAR (§2.6-§2.8), the decoder.

#![allow(clippy::needless_range_loop, clippy::manual_strip)]
use gddr7::ca::*;
use gddr7::generated::COMMAND_ROWS;
use gddr7::Level;

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
}

fn lgl(frames: &[Frame]) -> Vec<[[bool; 5]; 4]> {
    frames.iter().map(|f| uninvert(f, true).unwrap().0).collect()
}

/// A representative command per symbol with all field bits zero.
fn row_zero(sym: &str) -> Option<RowCmd> {
    Some(match sym {
        "RNOP1" | "RNOP2" => RowCmd::Nop,
        "ACT" => RowCmd::Act { bank: 0, row: 0 },
        "MRS" => RowCmd::Mrs { mr: 0, op: 0 },
        "LDFF" => RowCmd::Ldff { b: 0, d: 0 },
        "PREpb" => RowCmd::Prepb { bank: 0, drfm: false },
        "PREab" => RowCmd::Preab,
        "REFpb" => RowCmd::Refpb { bank: 0 },
        "REFab" => RowCmd::Refab { tr: false },
        "RFMpb" => RowCmd::Rfmpb { bank: 0, drfm: false },
        "RFMab" => RowCmd::Rfmab,
        "PDE" => RowCmd::Pde,
        "SLE" => RowCmd::Sle,
        "SRE" => RowCmd::Sre { tr: false },
        "SRSE" => RowCmd::Srse,
        "PDX/SRX" => RowCmd::PdxSrx,
        "CATE" => RowCmd::Cate,
        _ => return None,
    })
}

fn col_zero(sym: &str) -> Option<ColCmd> {
    Some(match sym {
        "CNOP1" => ColCmd::Cnop { two: false },
        "CNOP2" => ColCmd::Cnop { two: true },
        "IRD" => ColCmd::Ird { ira: 0 },
        "RDTR" => ColCmd::Rdtr,
        "RDWTEC" => ColCmd::Rdwtec,
        "WRTR" => ColCmd::Wrtr,
        "RCKSTRT" => ColCmd::Rckstrt,
        "RCKSTOP" => ColCmd::Rckstop,
        "RD" => ColCmd::Rd { bank: 0, col: 0, ap: false },
        "RDA" => ColCmd::Rd { bank: 0, col: 0, ap: true },
        "WR" => ColCmd::Wr { bank: 0, col: 0, ap: false },
        "WRA" => ColCmd::Wr { bank: 0, col: 0, ap: true },
        _ => return None,
    })
}

/// Set one field bit named like the truth-table token (BA2, R13, M5, OP7, B3, D10, C5, DRFM, TR).
fn set_row(c: RowCmd, tok: &str) -> Option<RowCmd> {
    let (name, idx): (String, u32) = {
        let d: String = tok.chars().filter(|c| c.is_ascii_digit()).collect();
        (tok.trim_end_matches(|c: char| c.is_ascii_digit()).to_string(), d.parse().unwrap_or(0))
    };
    Some(match (c, name.as_str()) {
        (RowCmd::Act { bank, row }, "BA") => RowCmd::Act { bank: bank | 1 << idx, row },
        (RowCmd::Act { bank, row }, "R") => RowCmd::Act { bank, row: row | 1 << idx },
        (RowCmd::Mrs { mr, op }, "M") => RowCmd::Mrs { mr: mr | 1 << idx, op },
        (RowCmd::Mrs { mr, op }, "OP") => RowCmd::Mrs { mr, op: op | 1 << idx },
        (RowCmd::Ldff { b, d }, "B") => RowCmd::Ldff { b: b | 1 << idx, d },
        (RowCmd::Ldff { b, d }, "D") => RowCmd::Ldff { b, d: d | 1 << idx },
        (RowCmd::Prepb { bank, drfm }, "BA") => RowCmd::Prepb { bank: bank | 1 << idx, drfm },
        (RowCmd::Prepb { bank, .. }, "DRFM") => RowCmd::Prepb { bank, drfm: true },
        (RowCmd::Rfmpb { bank, drfm }, "BA") => RowCmd::Rfmpb { bank: bank | 1 << idx, drfm },
        (RowCmd::Rfmpb { bank, .. }, "DRFM") => RowCmd::Rfmpb { bank, drfm: true },
        (RowCmd::Refpb { bank }, "BA") => RowCmd::Refpb { bank: bank | 1 << idx },
        (RowCmd::Refab { .. }, "TR") => RowCmd::Refab { tr: true },
        (RowCmd::Sre { .. }, "TR") => RowCmd::Sre { tr: true },
        _ => return None,
    })
}

fn set_col(c: ColCmd, tok: &str) -> Option<ColCmd> {
    let tok = tok.trim_start_matches("V(").trim_end_matches(')');
    let d: String = tok.chars().filter(|c| c.is_ascii_digit()).collect();
    let idx: u32 = d.parse().unwrap_or(0);
    let name = tok.trim_end_matches(|c: char| c.is_ascii_digit());
    Some(match (c, name) {
        (ColCmd::Rd { bank, col, ap }, "BA") => ColCmd::Rd { bank: bank | 1 << idx, col, ap },
        (ColCmd::Rd { bank, col, ap }, "C") => ColCmd::Rd { bank, col: col | 1 << idx, ap },
        (ColCmd::Wr { bank, col, ap }, "BA") => ColCmd::Wr { bank: bank | 1 << idx, col, ap },
        (ColCmd::Wr { bank, col, ap }, "C") => ColCmd::Wr { bank, col: col | 1 << idx, ap },
        (ColCmd::Ird { ira }, "OP") => ColCmd::Ird { ira: ira | 1 << idx },
        _ => return None,
    })
}

fn is_field(tok: &str) -> bool {
    !matches!(tok, "H" | "L" | "V" | "CABI" | "CAPAR")
}

/// Every command of Table 75: constants H / L match the encoder, every field token is the position of exactly that field bit.
#[test]
fn truth_table_matches_encoder() {
    let mut checked = 0;
    for row in COMMAND_ROWS {
        match row.bus {
            "row" => {
                let zero = row_zero(row.symbol).unwrap_or_else(|| panic!("no row command {}", row.symbol));
                let enc = encode_row(&zero);
                assert_eq!(enc.len(), row.cycles.len(), "{} cycles", row.symbol);
                for (cy, toks) in row.cycles.iter().enumerate() {
                    for (p, tok) in toks.iter().enumerate() {
                        match *tok {
                            "H" => assert!(enc[cy][p], "{} cycle {cy} CA{p}: H", row.symbol),
                            "L" => assert!(!enc[cy][p], "{} cycle {cy} CA{p}: L", row.symbol),
                            "V" | "CABI" | "V/R14" | "V/R15" | "V/R16" if !tok.starts_with("V/") => {}
                            _ => {}
                        }
                        if tok.starts_with("V/") {
                            // "V / (R16)": an address bit of the larger densities
                            let t = &tok[2..];
                            let c = set_row(zero, t).unwrap();
                            assert!(encode_row(&c)[cy][p], "{} {t}", row.symbol);
                            checked += 1;
                        } else if is_field(tok) {
                            let c = set_row(zero, tok).unwrap_or_else(|| panic!("{}: token {tok}", row.symbol));
                            let e1 = encode_row(&c);
                            assert!(e1[cy][p], "{} {tok} at cycle {cy} CA{p}", row.symbol);
                            // exactly that one position changed
                            let diff: usize = (0..e1.len()).map(|a| (0..3).filter(|&b| e1[a][b] != enc[a][b]).count()).sum();
                            assert_eq!(diff, 1, "{} {tok}: one field bit moves one pin", row.symbol);
                            checked += 1;
                        }
                    }
                }
            }
            "column" => {
                let zero = col_zero(row.symbol).unwrap_or_else(|| panic!("no column command {}", row.symbol));
                let enc = encode_col(&zero);
                assert_eq!(enc.len(), row.cycles.len(), "{} cycles", row.symbol);
                for (cy, toks) in row.cycles.iter().enumerate() {
                    for (p, tok) in toks.iter().enumerate() {
                        match *tok {
                            "H" => assert!(enc[cy][p], "{} cycle {cy} CA{}: H", row.symbol, p + 3),
                            "L" => assert!(!enc[cy][p], "{} cycle {cy} CA{}: L", row.symbol, p + 3),
                            _ => {}
                        }
                        if is_field(tok) {
                            let c = set_col(zero, tok).unwrap_or_else(|| panic!("{}: token {tok}", row.symbol));
                            let e1 = encode_col(&c);
                            assert!(e1[cy][p], "{} {tok}", row.symbol);
                            let diff: usize = (0..e1.len()).map(|a| (0..2).filter(|&b| e1[a][b] != enc[a][b]).count()).sum();
                            assert_eq!(diff, 1, "{} {tok}", row.symbol);
                            checked += 1;
                        }
                    }
                }
            }
            "all" => {} // CSP, CATX: handled by the device (all five pins)
            b => panic!("bus {b}"),
        }
    }
    assert!(checked > 100, "checked {checked} field positions");
    assert_eq!(COMMAND_ROWS.len(), 31);
}

#[test]
fn csp_and_catx_rows() {
    let csp = COMMAND_ROWS.iter().find(|r| r.symbol == "CSP").unwrap();
    // CA1 and CA3 low in cycle 0, everything else high
    assert_eq!(csp.cycles[0], &["H", "L", "H", "L", "H"]);
    assert!(csp.cycles[1..].iter().all(|c| c.iter().all(|&t| t == "H")));
    assert!(COMMAND_ROWS.iter().any(|r| r.symbol == "CATX"));
}

#[test]
fn roundtrip_all_commands() {
    let mut r = Rng(0xabcdef12345);
    for _ in 0..2000 {
        let rv = r.next();
        let row = match rv % 16 {
            0 => RowCmd::Nop,
            1 => RowCmd::Act { bank: (rv >> 8) as u8 & 15, row: (rv >> 16) as u32 & 0x1ffff },
            2 => RowCmd::Mrs { mr: (rv >> 8) as u8 & 63, op: (rv >> 16) as u16 & 0xfff },
            3 => RowCmd::Ldff { b: (rv >> 8) as u8 & 31, d: (rv >> 16) as u16 & 0x7ff },
            4 => RowCmd::Prepb { bank: (rv >> 8) as u8 & 15, drfm: rv >> 20 & 1 != 0 },
            5 => RowCmd::Preab,
            6 => RowCmd::Refpb { bank: (rv >> 8) as u8 & 15 },
            7 => RowCmd::Refab { tr: rv >> 20 & 1 != 0 },
            8 => RowCmd::Rfmpb { bank: (rv >> 8) as u8 & 15, drfm: rv >> 20 & 1 != 0 },
            9 => RowCmd::Rfmab,
            10 => RowCmd::Pde,
            11 => RowCmd::Sle,
            12 => RowCmd::Sre { tr: rv >> 20 & 1 != 0 },
            13 => RowCmd::Srse,
            14 => RowCmd::PdxSrx,
            _ => RowCmd::Cate,
        };
        let cv = r.next();
        let col = match cv % 9 {
            0 => ColCmd::Cnop { two: false },
            1 => ColCmd::Ird { ira: (cv >> 8) as u8 & 127 },
            2 => ColCmd::Rdtr,
            3 => ColCmd::Rdwtec,
            4 => ColCmd::Wrtr,
            5 => ColCmd::Rckstrt,
            6 => ColCmd::Rckstop,
            7 => ColCmd::Rd { bank: (cv >> 8) as u8 & 15, col: (cv >> 16) as u8 & 0x7f, ap: cv >> 30 & 1 != 0 },
            _ => ColCmd::Wr { bank: (cv >> 8) as u8 & 15, col: (cv >> 16) as u8 & 0x7f, ap: cv >> 30 & 1 != 0 },
        };
        for (cabi, par) in [(false, false), (true, true), (true, false), (false, true)] {
            let frames = compose_pair(&row, &col, cabi, par);
            let mut d = CaDecoder::new();
            let mut got = (Slot::First, Slot::First);
            for f in &frames {
                let (l, _) = uninvert(f, cabi).unwrap();
                if par {
                    assert!(parity_ok(&frame_bits(f).unwrap()), "even parity of the composed frame");
                }
                got = d.frame(&l);
            }
            // a 4-cycle command paired with an 8-cycle one completes at the first frame: look at both frames' results
            let mut d = CaDecoder::new();
            let (mut rs, mut cs) = (None, None);
            for f in &frames {
                let (l, _) = uninvert(f, cabi).unwrap();
                let (a, b) = d.frame(&l);
                if let (Slot::Cmd(x), None) = (a, rs) {
                    rs = Some(x);
                }
                if let (Slot::Cmd(x), None) = (b, cs) {
                    cs = Some(x);
                }
            }
            let _ = got;
            assert_eq!(rs, Some(row), "row {row:?} cabi {cabi} par {par}");
            // the column result: Cnop of either flavour compares equal in kind
            match (cs, col) {
                (Some(ColCmd::Cnop { .. }), ColCmd::Cnop { .. }) => {}
                (c, w) => assert_eq!(c, Some(w), "column {w:?}"),
            }
        }
    }
}

#[test]
fn cabi_limits_low_pins_and_parity_is_even() {
    let mut r = Rng(7);
    for _ in 0..2000 {
        let mut l = [[false; 5]; 4];
        for c in 0..4 {
            for p in 0..5 {
                l[c][p] = r.next() & 1 != 0;
            }
        }
        let f = compose(&l, true, true);
        let bits = frame_bits(&f).unwrap();
        assert!(parity_ok(&bits), "even parity over 20 bits");
        let lows = bits.iter().filter(|&&b| !b).count();
        assert!(lows <= 10, "CABI limits the number of low bits to 10, got {lows}");
        let (back, inv) = uninvert(&f, true).unwrap();
        // the logical image has CABI = 1 at its position and the original bits elsewhere
        for c in 0..4 {
            for p in 0..5 {
                if (c, p) != (0, 1) && (c, p) != (3, 4) {
                    assert_eq!(back[c][p], l[c][p]);
                }
            }
        }
        assert!(back[0][1], "logical CABI is high");
        assert_eq!(inv, !bits[1]);
        // an inverted frame is sent exactly when more than 10 of the logical bits were low (CABI counted high)
        let mut lg = [false; 20];
        for c in 0..4 {
            for p in 0..5 {
                lg[5 * c + p] = back[c][p];
            }
        }
        let lows_logical = lg.iter().filter(|&&b| !b).count();
        assert_eq!(inv, lows_logical > 10);
    }
    // all-H (RNOP2 / CNOP2) has even parity by definition and never needs inversion
    let f = compose(&[[true; 5]; 4], true, true);
    assert!(f.iter().all(|c| c.iter().all(|&l| l == Level::P1)));
    // Table 3: 000 0000 0000 1111 1111 -> CAPAR low; one more one -> CAPAR high (nine-bit patterns of §2.7)
    let mut bits = [false; 20];
    for b in bits.iter_mut().skip(11).take(8) {
        *b = true;
    }
    assert!(parity_ok(&bits));
    bits[10] = true;
    assert!(!parity_ok(&bits));
}

#[test]
fn single_bit_error_breaks_parity() {
    let f = compose(&[[true, true, false, true, true]; 4], true, true);
    for c in 0..4 {
        for p in 0..5 {
            let mut g = f;
            g[c][p] = if g[c][p] == Level::P1 { Level::M1 } else { Level::P1 };
            assert!(!parity_ok(&frame_bits(&g).unwrap()), "bit {c},{p}");
        }
    }
    let mut g = f;
    g[1][1] = Level::X;
    assert_eq!(frame_bits(&g), None, "an unknown CA pin is not a defined frame");
    let _ = lgl(&[f]);
}
