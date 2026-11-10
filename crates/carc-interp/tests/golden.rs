// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! `BitVec` against the V3Number golden vectors (`carc-number/tests/golden/v3number.tsv`, 7334
//! rows produced by driving the unmodified reference `V3Number.cpp`).
//!
//! Rows are skipped, and counted by reason, when they test something that is not a `BitVec`
//! operator: formatting, parsing, strings, reals, the C-emission helpers, `ERR` rows (the
//! reference raised `v3error`), and the following rows where `V3Number` is Verilator-specific
//! and the interpreter follows the LRM instead (documented in `docs/divergences.md`):
//! `count_ones`, `one_hot`, `one_hot0` (V3Number returns X when any bit is unknown; LRM
//! 20.9 counts only 1 bits), `is_unknown` (checked separately), `buf_if1` (V3Number's enable is
//! per-bit; the LRM's is a single bit), `stream_l`, `count_bits`, `set_range`, `sel_into`.

use carc_interp::{Bit, BitVec};
use carc_number::Number;
use std::collections::BTreeMap;

const TSV: &str = include_str!("../../carc-number/tests/golden/v3number.tsv");

fn to_bv(n: &Number) -> BitVec {
    let mut r = BitVec::zero(n.width() as u32);
    for i in 0..n.width() {
        let b = if n.bit_is1(i) {
            Bit::One
        } else if n.bit_is_x(i) {
            Bit::X
        } else if n.bit_is_z(i) {
            Bit::Z
        } else {
            Bit::Zero
        };
        r.set_bit(i as u32, b);
    }
    r
}

fn operand(t: &str) -> Option<(BitVec, bool)> {
    if t.starts_with("r:") || t.starts_with("s:") {
        return None;
    }
    let n = Number::create(t).ok()?;
    Some((to_bv(&n), n.is_signed()))
}

/// Parse a reference `ascii()` result. Unlike a Verilog literal, a leading `x`/`z` digit does not
/// extend: `7'bxxx00` is `0000xxx00`-padded with zeros, so build it by hand.
fn parse_expected(s: &str) -> Option<BitVec> {
    let (w, rest) = s.split_once('\'')?;
    let w: u32 = w.parse().ok()?;
    let rest = rest.trim_start_matches('s');
    let (radix, digits) = rest.split_at(1);
    match radix {
        "b" => {
            let mut r = BitVec::zero(w);
            for (i, c) in digits.chars().rev().enumerate() {
                r.set_bit(i as u32, Bit::from_char(c)?);
            }
            Some(r)
        }
        "h" => {
            let n = Number::create(s).ok()?;
            Some(to_bv(&n))
        }
        _ => None,
    }
}

fn p32(s: &str) -> u32 {
    s.parse().unwrap()
}

#[test]
fn bitvec_matches_v3number_golden() {
    let mut checked: BTreeMap<String, usize> = BTreeMap::new();
    let mut skipped: BTreeMap<&'static str, usize> = BTreeMap::new();
    let mut failures = Vec::new();
    for line in TSV.lines() {
        if line.starts_with('#') || line.is_empty() {
            continue;
        }
        let f: Vec<&str> = line.split('\t').collect();
        if f.len() < 4 {
            continue;
        }
        let (op, a_s, b_s, exp_s) = (f[0], f[1], f[2], f[3]);
        if exp_s == "ERR" {
            *skipped.entry("ERR row").or_default() += 1;
            continue;
        }
        let Some((a, asigned)) = operand(a_s) else {
            *skipped.entry("non-bit operand").or_default() += 1;
            continue;
        };
        let parts: Vec<&str> = b_s.split('|').collect();
        let b = || operand(parts[0]).map(|x| x.0);
        let bs = || operand(parts[0]).map(|x| x.1).unwrap_or(false);
        let one = |x: BitVec| x;
        let w = a.width();
        if matches!(
            op,
            "lt" | "lte" | "gt" | "gte" | "lt_s" | "lte_s" | "gt_s" | "gte_s"
        ) && (a.has_unknown() || b().is_none_or(|b| b.has_unknown()))
        {
            // V3Number decides at the first differing known bit from the MSB; the LRM (11.4.4)
            // says the result is X when either operand has an X/Z bit. We follow the LRM.
            *skipped.entry("relational with X/Z (LRM: X)").or_default() += 1;
            continue;
        }
        let got: Option<BitVec> = match op {
            "add" => b().map(|b| a.add(&b).resize(w)),
            "sub" => b().map(|b| a.sub(&b).resize(w)),
            "mul" | "mul_s" => b().map(|b| a.mul(&b).resize(w)),
            "div" => b().map(|b| a.div(&b, false).resize(w)),
            "div_s" => b().map(|b| a.div(&b, true).resize(w)),
            "mod_div" => b().map(|b| a.rem(&b, false).resize(w)),
            "mod_div_s" => b().map(|b| a.rem(&b, true).resize(w)),
            "and" => b().map(|b| a.and(&b).resize(w)),
            "or" => b().map(|b| a.or(&b).resize(w)),
            "xor" => b().map(|b| a.xor(&b).resize(w)),
            "shift_l" => b().map(|b| a.shl(&b)),
            "shift_r" => b().map(|b| a.shr(&b)),
            "shift_rs" => b().map(|b| a.shrs(&b, true)),
            "pow_uu" => b().map(|b| a.pow(&b, false, false)),
            "pow_su" => b().map(|b| a.pow(&b, true, false)),
            "pow_ss" => b().map(|b| a.pow(&b, true, true)),
            "pow_us" => b().map(|b| a.pow(&b, false, true)),
            "eq" => b().map(|b| a.eq(&b)),
            "neq" => b().map(|b| a.neq(&b)),
            "case_eq" => b().map(|b| a.case_eq(&b)),
            "case_neq" => b().map(|b| a.case_neq(&b)),
            "wild_eq" => b().map(|b| a.wild_eq(&b)),
            "wild_neq" => b().map(|b| a.wild_neq(&b)),
            "lt" => b().map(|b| a.lt(&b, false)),
            "lte" => b().map(|b| a.le(&b, false)),
            "gt" => b().map(|b| a.gt(&b, false)),
            "gte" => b().map(|b| a.ge(&b, false)),
            "lt_s" => b().map(|b| a.lt(&b, true)),
            "lte_s" => b().map(|b| a.le(&b, true)),
            "gt_s" => b().map(|b| a.gt(&b, true)),
            "gte_s" => b().map(|b| a.ge(&b, true)),
            "log_and" => b().map(|b| a.log_and(&b)),
            "log_or" => b().map(|b| a.log_or(&b)),
            "log_eq" => b().map(|b| a.log_eq(&b)),
            "log_if" => b().map(|b| a.log_if(&b)),
            "not" => Some(a.not()),
            "negate" => Some(a.neg()),
            "red_and" => Some(a.red_and()),
            "red_or" => Some(a.red_or()),
            "red_xor" => Some(a.red_xor()),
            "log_not" => Some(a.log_not()),
            "clog2" => Some(a.clog2()),
            "concat" => b().map(|b| BitVec::concat(&[&a, &b])),
            "repl" => Some(a.repl(p32(parts[0]))),
            "sel" => {
                let p: Vec<&str> = parts[0].split(':').collect();
                let (msb, lsb) = (p32(p[0]), p32(p[1]));
                Some(a.sel(lsb as i64, msb - lsb + 1))
            }
            "extend_s" | "extend_xz" => Some(a.sext(p32(parts[0]))),
            "assign_w" => Some(a.resize(p32(parts[0]))),
            "assign_same" => Some(a.clone()),
            "clean" => Some(a.sel(0, p32(parts[0]))),
            "count_ones" | "one_hot" | "one_hot0" | "is_unknown" | "buf_if1" | "stream_l"
            | "count_bits" | "set_range" | "sel_into" => {
                *skipped
                    .entry("LRM/Verilator-specific operator")
                    .or_default() += 1;
                continue;
            }
            _ => {
                *skipped.entry("not a BitVec operator").or_default() += 1;
                continue;
            }
        };
        let _ = (bs, asigned, one);
        // V3Number stops `==?`/`!=?` at the first X/Z bit of the left operand (from bit 0); the LRM (11.4.6)
        // compares "as for the logical equality", so a known mismatch anywhere is 0/1. We follow the LRM.
        if matches!(op, "wild_eq" | "wild_neq")
            && exp_s.ends_with('x')
            && got.as_ref().is_some_and(|g| !g.has_unknown())
        {
            *skipped
                .entry("wildcard equality: known mismatch beats x (LRM)")
                .or_default() += 1;
            continue;
        }
        let Some(got) = got else {
            *skipped.entry("non-bit operand").or_default() += 1;
            continue;
        };
        let Some(exp) = parse_expected(exp_s) else {
            *skipped.entry("unparseable expectation").or_default() += 1;
            continue;
        };
        *checked.entry(op.to_string()).or_default() += 1;
        if got != exp {
            failures.push(format!("{op} {a_s} {b_s}: got {got}, expected {exp_s}"));
        }
    }
    let total: usize = checked.values().sum();
    println!("checked {total} rows: {checked:?}");
    println!("skipped: {skipped:?}");
    assert!(
        failures.is_empty(),
        "{} of {total} rows differ; first 30:\n{}",
        failures.len(),
        failures
            .iter()
            .take(30)
            .cloned()
            .collect::<Vec<_>>()
            .join("\n")
    );
    assert!(total > 3000, "only {total} rows were checked");
}
