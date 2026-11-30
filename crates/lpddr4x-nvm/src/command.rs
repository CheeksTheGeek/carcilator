// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Command decode from the truth table (JESD326-4A §4.26.1 Table 96): a command is one or two CK rising edges of `CS` and `CA[5:0]`.
//! The first-cycle pattern selects the command (the fixed H / L tokens of the row); second commands (ACT-2, NVR-2, CAS-2, MRW-2) are
//! recognised by position only (notes 5-8 and 10), because the first-cycle CA bits of ACT-2 and NVR-2 carry row bits.

use crate::generated::CMD_ROWS;
use crate::spec::{CmdRow, Proto, Tok};

/// A sampled cycle: `[CS, CA0 .. CA5]`.
pub type Cycle = [bool; 7];

/// Build a cycle from CS and the CA5..CA0 value.
pub fn cycle(cs: bool, ca: u8) -> Cycle {
    let mut c = [false; 7];
    c[0] = cs;
    for (i, slot) in c.iter_mut().enumerate().skip(1) {
        *slot = (ca >> (i - 1)) & 1 == 1;
    }
    c
}

/// The operands extracted from the two cycles of a command.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Fields {
    pub row: u32,
    pub bank: u8,
    pub col: u32,
    /// MRW-2 / MPC / MRW-1 operand bits (`OPn` at bit n).
    pub op: u8,
    pub ma: u8,
}

/// What the first cycle of a command decodes to.
#[derive(Clone, Copy, Debug)]
pub enum First {
    /// CS low.
    Des,
    /// A command row of the protocol (or Common).
    Row(&'static CmdRow),
    /// CS high with a pattern in no row (RFU).
    Rfu,
}

fn matches_fixed(row: &CmdRow, c: &Cycle) -> bool {
    row.c1.iter().zip(c.iter()).all(|(t, &v)| match t {
        Tok::H => v,
        Tok::L => !v,
        _ => true,
    })
}

/// Whether a row of protocol `p` exists in the protocol set `set` (Common rows everywhere; Modified with PRE-ACTIVATE has the Modified rows too).
pub fn in_set(p: Proto, set: Proto) -> bool {
    p == Proto::Common || p == set || (set == Proto::ModifiedPre && p == Proto::Modified)
}

/// Rows that can start a command in `set` (the protocol's rows and the Common rows; second-only rows excluded).
pub fn first_rows(set: Proto) -> impl Iterator<Item = &'static CmdRow> {
    CMD_ROWS.iter().filter(move |r| in_set(r.proto, set) && r.second_of.is_empty() && r.abbr != "DES")
}

/// Decode a first cycle in protocol set `set`.
pub fn decode_first(set: Proto, c: &Cycle) -> First {
    if !c[0] {
        return First::Des;
    }
    // most specific (most fixed tokens) match wins
    let mut best: Option<(&'static CmdRow, usize)> = None;
    for r in first_rows(set) {
        if matches_fixed(r, c) {
            let fixed = r.c1.iter().filter(|t| matches!(t, Tok::H | Tok::L)).count();
            if best.is_none_or(|(_, f)| fixed > f) {
                best = Some((r, fixed));
            }
        }
    }
    match best {
        Some((r, _)) => First::Row(r),
        None => First::Rfu,
    }
}

/// The row that completes `first` (a `second_of` row of the same protocol set or Common whose name matches), if any.
pub fn second_row(set: Proto, first: &CmdRow) -> Vec<&'static CmdRow> {
    CMD_ROWS
        .iter()
        .filter(|r| in_set(r.proto, set) && r.second_of.contains(&first.abbr))
        .collect()
}

/// Whether the first cycle of `second` carries the fixed levels of `row` (CAS-2, MRW-2: must; ACT-2 / NVR-2: only CS).
pub fn second_matches(row: &CmdRow, c: &Cycle) -> bool {
    matches_fixed(row, c)
}

/// Pull the operands out of the two cycles of `row`.
pub fn extract(row: &CmdRow, c1: &Cycle, c2: &Cycle) -> Fields {
    let mut f = Fields::default();
    for (t, &v) in row.c1.iter().zip(c1.iter()).chain(row.c2.iter().zip(c2.iter())) {
        let b = v as u32;
        match t {
            Tok::R(n) => f.row |= b << n,
            Tok::Ba(n) => f.bank |= (b as u8) << n,
            Tok::C(n) => f.col |= b << n,
            Tok::Op(n) => f.op |= (b as u8) << n,
            Tok::Ma(n) => f.ma |= (b as u8) << n,
            _ => {}
        }
    }
    f
}

/// Which pin positions of `row`'s first / second cycle must be defined levels (anything but an `X` token).
pub fn needed(row: &CmdRow, second: bool) -> [bool; 7] {
    let toks = if second { &row.c2 } else { &row.c1 };
    let mut n = [false; 7];
    for (i, t) in toks.iter().enumerate() {
        n[i] = !matches!(t, Tok::X);
    }
    n
}
