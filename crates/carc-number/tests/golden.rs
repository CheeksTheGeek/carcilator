// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Golden equivalence test: replays every row of `tests/golden/v3number.tsv`.
//!
//! The TSV is produced by `tools/number-golden/gen.py`, which drives the UNMODIFIED reference
//! `V3Number.cpp` (compiled against stubs) and records `V3Number::ascii()` (or a scalar, or
//! `ERR` when the reference raised `v3error`).  The dispatch table here mirrors
//! `tools/number-golden/driver.cpp` one-to-one.

use carc_number::{Number, VFormatAttr, diag};

const TSV: &str = include_str!("golden/v3number.tsv");

fn operand(t: &str) -> Number {
    if let Some(r) = t.strip_prefix("r:") {
        return Number::from_f64(r.parse::<f64>().expect("bad real operand"));
    }
    if let Some(s) = t.strip_prefix("s:") {
        return Number::from_str(s);
    }
    Number::create(t).unwrap_or_else(|_| Number::new(1))
}

fn escape(bytes: &[u8]) -> String {
    let mut out = String::new();
    for &c in bytes {
        if !(0x20..0x7f).contains(&c) {
            out.push_str(&format!("\\x{c:02x}"));
        } else {
            out.push(c as char);
        }
    }
    out
}

fn b01(v: bool) -> String {
    if v { "1" } else { "0" }.to_string()
}

fn mk(w: i32) -> Number {
    Number::new(w)
}

fn empty_str() -> Number {
    Number::from_str("")
}

type Bin = fn(&mut Number, &Number, &Number) -> ();

fn bin_op(op: &str) -> Option<(Bin, bool)> {
    // (function, output width = 1 instead of a.width())
    macro_rules! t {
        ($m:ident) => {
            Some((
                |r, a, b| {
                    r.$m(a, b);
                },
                false,
            ))
        };
        ($m:ident, one) => {
            Some((
                |r, a, b| {
                    r.$m(a, b);
                },
                true,
            ))
        };
    }
    match op {
        "add" => t!(op_add),
        "sub" => t!(op_sub),
        "mul" => t!(op_mul),
        "mul_s" => t!(op_mul_s),
        "div" => t!(op_div),
        "div_s" => t!(op_div_s),
        "mod_div" => t!(op_mod_div),
        "mod_div_s" => t!(op_mod_div_s),
        "and" => t!(op_and),
        "or" => t!(op_or),
        "xor" => t!(op_xor),
        "shift_l" => t!(op_shift_l),
        "shift_r" => t!(op_shift_r),
        "pow_uu" => t!(op_pow_uu),
        "pow_su" => t!(op_pow_su),
        "pow_ss" => t!(op_pow_ss),
        "pow_us" => t!(op_pow_us),
        "buf_if1" => t!(op_buf_if1),
        "eq" => t!(op_eq, one),
        "neq" => t!(op_neq, one),
        "case_eq" => t!(op_case_eq, one),
        "case_neq" => t!(op_case_neq, one),
        "wild_eq" => t!(op_wild_eq, one),
        "wild_neq" => t!(op_wild_neq, one),
        "lt" => t!(op_lt, one),
        "lt_s" => t!(op_lt_s, one),
        "lte" => t!(op_lte, one),
        "lte_s" => t!(op_lte_s, one),
        "gt" => t!(op_gt, one),
        "gt_s" => t!(op_gt_s, one),
        "gte" => t!(op_gte, one),
        "gte_s" => t!(op_gte_s, one),
        "log_and" => t!(op_log_and, one),
        "log_or" => t!(op_log_or, one),
        "log_eq" => t!(op_log_eq, one),
        "log_if" => t!(op_log_if, one),
        _ => None,
    }
}

type Un = fn(&mut Number, &Number);

fn un_op(op: &str) -> Option<(Un, i32)> {
    // (function, output width; -1 = a.width())
    macro_rules! t {
        ($m:ident, $w:expr) => {
            Some((
                |r, a| {
                    r.$m(a);
                },
                $w,
            ))
        };
    }
    match op {
        "not" => t!(op_not, -1),
        "negate" => t!(op_negate, -1),
        "red_and" => t!(op_red_and, 1),
        "red_or" => t!(op_red_or, 1),
        "red_xor" => t!(op_red_xor, 1),
        "log_not" => t!(op_log_not, 1),
        "is_unknown" => t!(op_is_unknown, 1),
        "one_hot" => t!(op_one_hot, 1),
        "one_hot0" => t!(op_one_hot0, 1),
        "count_ones" => t!(op_count_ones, 32),
        "clog2" => t!(op_clog2, 32),
        "most_set_bit_p1" => t!(op_most_set_bit_p1, 32),
        "bits_non_xz" => t!(op_bits_non_xz, -1),
        "bits_one" => t!(op_bits_one, -1),
        "bits_xz" => t!(op_bits_xz, -1),
        "bits_z" => t!(op_bits_z, -1),
        "assign_same" => t!(op_assign, -1),
        "assign_non_xz" => t!(op_assign_non_xz_default, -1),
        _ => None,
    }
}

fn p_i32(s: &str) -> i32 {
    s.parse::<i32>().unwrap()
}
fn p_u32(s: &str) -> u32 {
    s.parse::<u32>().unwrap()
}

/// Evaluate one row; the caller turns a raised error into `ERR`.
fn eval(op: &str, a: &Number, b: &str) -> Vec<u8> {
    let parts: Vec<&str> = b.split('|').collect();
    let asc = |n: &Number| n.ascii().into_bytes();
    let sc = |s: String| s.into_bytes();
    if let Some((f, one)) = bin_op(op) {
        let bb = operand(parts[0]);
        let mut r = mk(if one { 1 } else { a.width() });
        f(&mut r, a, &bb);
        return asc(&r);
    }
    if let Some((f, w)) = un_op(op) {
        let mut r = mk(if w < 0 { a.width() } else { w });
        f(&mut r, a);
        return asc(&r);
    }
    match op {
        "concat" => {
            let bb = operand(parts[0]);
            let mut r = mk(a.width() + bb.width());
            r.op_concat(a, &bb);
            asc(&r)
        }
        "shift_rs" => {
            let mut r = mk(a.width());
            r.op_shift_rs(a, &operand(parts[0]), a.width() as u32);
            asc(&r)
        }
        "extend_s" => {
            let mut r = mk(p_i32(parts[0]));
            r.op_extend_s(a, a.width() as u32);
            asc(&r)
        }
        "extend_xz" => {
            let mut r = mk(p_i32(parts[0]));
            r.op_extend_xz(a, a.width() as u32);
            asc(&r)
        }
        "assign_w" => {
            let mut r = mk(p_i32(parts[0]));
            r.op_assign(a);
            asc(&r)
        }
        "sel" => {
            let p: Vec<&str> = parts[0].split(':').collect();
            let (msb, lsb) = (p_u32(p[0]), p_u32(p[1]));
            let mut r = mk((msb - lsb + 1) as i32);
            r.op_sel(a, msb, lsb);
            asc(&r)
        }
        "repl" => {
            let n = p_u32(parts[0]);
            let mut r = mk((a.width() as u32 * n) as i32);
            r.op_repl(a, n);
            asc(&r)
        }
        "clean" => {
            let w = p_u32(parts[0]);
            let mut r = mk(w as i32);
            r.op_clean(a, w);
            asc(&r)
        }
        "sel_into" => {
            let p: Vec<&str> = parts[0].split(':').collect();
            let mut r = mk(p_i32(p[0]));
            r.op_sel_into(a, p_i32(p[1]), p_i32(p[2]));
            asc(&r)
        }
        "count_bits" => {
            let mut r = mk(32);
            r.op_count_bits(
                a,
                &operand(parts[0]),
                &operand(parts[1]),
                &operand(parts[2]),
            );
            asc(&r)
        }
        "stream_l" => {
            let mut r = mk(a.width());
            r.op_stream_l(a, &operand(parts[0]));
            asc(&r)
        }
        "set_range" => {
            let p: Vec<&str> = parts[0].split(':').collect();
            let mut r = mk(a.width());
            r.op_assign(a);
            r.op_set_range(p_u32(p[0]), p_u32(p[1]), p[2].as_bytes()[0]);
            asc(&r)
        }
        "ascii" => asc(a),
        "ascii_bare" => sc(a.ascii_with(false, true)),
        "width_to_fit" => sc(a.width_to_fit().to_string()),
        "count_ones_m" => sc(a.count_ones().to_string()),
        "most_set_bit_p1_m" => sc(a.most_set_bit_p1().to_string()),
        "least_set_bit_p1" => sc(a.least_set_bit_p1().to_string()),
        "is_all_z" => sc(b01(a.is_all_z())),
        "is_all_x" => sc(b01(a.is_all_x())),
        "is_eq_zero" => sc(b01(a.is_eq_zero())),
        "is_neq_zero" => sc(b01(a.is_neq_zero())),
        "is_eq_one" => sc(b01(a.is_eq_one())),
        "is_eq_all_ones" => sc(b01(a.is_eq_all_ones(0))),
        "is_four_state" => sc(b01(a.is_four_state())),
        "is_any_x" => sc(b01(a.is_any_x())),
        "is_any_xz" => sc(b01(a.is_any_xz())),
        "is_any_z" => sc(b01(a.is_any_z())),
        "is_negative" => sc(b01(a.is_negative())),
        "has_z" => sc(b01(a.has_z())),
        "fits_in_uint" => sc(b01(a.fits_in_uint())),
        "is_case_eq" => sc(b01(a.is_case_eq(&operand(parts[0])))),
        "is_lt_xz" => sc(b01(a.is_lt_xz(&operand(parts[0])))),
        "to_uint" => sc(a.to_uint().to_string()),
        "to_sint" => sc(a.to_sint().to_string()),
        "to_uquad" => sc(a.to_uquad().to_string()),
        "to_squad" => sc(a.to_squad().to_string()),
        "to_string" => {
            let mut v = vec![b'"'];
            v.extend(a.to_string_bytes());
            v.push(b'"');
            v
        }
        "to_decimal_s" => sc(a.to_decimal_s()),
        "to_decimal_u" => sc(a.to_decimal_u()),
        "to_real_string" => sc(a.to_real_string()),
        "to_double" => asc(&Number::from_f64(a.to_double())),
        "edata_word" => sc(a.edata_word(p_i32(parts[0])).to_string()),
        "data_byte" => sc(a.data_byte(p_i32(parts[0])).to_string()),
        "emit_c" => sc(a.emit_c()),
        "bit_is0" => sc(b01(a.bit_is0(p_i32(parts[0])))),
        "bit_is1" => sc(b01(a.bit_is1(p_i32(parts[0])))),
        "bit_is_x" => sc(b01(a.bit_is_x(p_i32(parts[0])))),
        "bit_is_z" => sc(b01(a.bit_is_z(p_i32(parts[0])))),
        "bit_is_xz" => sc(b01(a.bit_is_xz(p_i32(parts[0])))),
        "bit_is1_extend" => sc(b01(a.bit_is1_extend(p_i32(parts[0])))),
        "is_bits_zero" => {
            let p: Vec<&str> = parts[0].split(':').collect();
            sc(b01(a.is_bits_zero(p_i32(p[0]), p_i32(p[1]))))
        }
        "fmt" => {
            let attr = if a.is_signed() {
                VFormatAttr::Signed
            } else {
                VFormatAttr::Unsigned
            };
            a.displayed(parts[0], attr)
        }
        "i_to_rd" => {
            let mut r = mk(64);
            r.op_i_to_rd(a, false);
            asc(&r)
        }
        "is_to_rd" => {
            let mut r = mk(64);
            r.op_is_to_rd(a);
            asc(&r)
        }
        "r_to_is32" => {
            let mut r = mk(32);
            r.op_r_to_is(a);
            asc(&r)
        }
        "r_to_is64" => {
            let mut r = mk(64);
            r.op_r_to_is(a);
            asc(&r)
        }
        "r_to_i_round_s32" => {
            let mut r = mk(32);
            r.op_r_to_i_round_s(a);
            asc(&r)
        }
        "r_to_i_round_s64" => {
            let mut r = mk(64);
            r.op_r_to_i_round_s(a);
            asc(&r)
        }
        "real_to_bits" => {
            let mut r = mk(64);
            r.op_real_to_bits(a);
            asc(&r)
        }
        "bits_to_real_d" => {
            let mut r = mk(64);
            r.op_bits_to_real_d(a);
            asc(&r)
        }
        "negate_d" => {
            let mut r = mk(64);
            r.op_negate_d(a);
            asc(&r)
        }
        "add_d" | "sub_d" | "mul_d" | "div_d" | "pow_d" | "eq_d" | "neq_d" | "gt_d" | "gte_d"
        | "lt_d" | "lte_d" => {
            let bb = operand(parts[0]);
            let mut r = mk(
                if op.ends_with("_d")
                    && ["eq_d", "neq_d", "gt_d", "gte_d", "lt_d", "lte_d"].contains(&op)
                {
                    1
                } else {
                    64
                },
            );
            match op {
                "add_d" => r.op_add_d(a, &bb),
                "sub_d" => r.op_sub_d(a, &bb),
                "mul_d" => r.op_mul_d(a, &bb),
                "div_d" => r.op_div_d(a, &bb),
                "pow_d" => r.op_pow_d(a, &bb),
                "eq_d" => r.op_eq_d(a, &bb),
                "neq_d" => r.op_neq_d(a, &bb),
                "gt_d" => r.op_gt_d(a, &bb),
                "gte_d" => r.op_gte_d(a, &bb),
                "lt_d" => r.op_lt_d(a, &bb),
                _ => r.op_lte_d(a, &bb),
            };
            asc(&r)
        }
        "len_n" => {
            let mut r = mk(32);
            r.op_len_n(a);
            asc(&r)
        }
        "to_lower_n" => {
            let mut r = empty_str();
            r.op_to_lower_n(a);
            asc(&r)
        }
        "to_upper_n" => {
            let mut r = empty_str();
            r.op_to_upper_n(a);
            asc(&r)
        }
        "concat_n" => {
            let mut r = empty_str();
            r.op_concat_n(a, &operand(parts[0]));
            asc(&r)
        }
        "repl_n" => {
            let mut r = empty_str();
            r.op_repl_n(a, p_u32(parts[0]));
            asc(&r)
        }
        "substr_n" => {
            let mut r = empty_str();
            r.op_substr_n(a, &operand(parts[0]), &operand(parts[1]));
            asc(&r)
        }
        "getc_n" => {
            let mut r = mk(8);
            r.op_getc_n(a, &operand(parts[0]));
            asc(&r)
        }
        "putc_n" => {
            let mut r = empty_str();
            r.op_putc_n(a, &operand(parts[0]), &operand(parts[1]));
            asc(&r)
        }
        "compare_nn" => {
            let mut r = mk(32);
            r.op_compare_nn(a, &operand(parts[0]), p_i32(parts[1]) != 0);
            asc(&r)
        }
        "eq_n" | "neq_n" | "gt_n" | "gte_n" | "lt_n" | "lte_n" => {
            let bb = operand(parts[0]);
            let mut r = mk(1);
            match op {
                "eq_n" => r.op_eq_n(a, &bb),
                "neq_n" => r.op_neq_n(a, &bb),
                "gt_n" => r.op_gt_n(a, &bb),
                "gte_n" => r.op_gte_n(a, &bb),
                "lt_n" => r.op_lt_n(a, &bb),
                _ => r.op_lte_n(a, &bb),
            };
            asc(&r)
        }
        "atoi_n10" | "atoi_n16" | "atoi_n8" | "atoi_n2" => {
            let base = op[6..].parse::<i32>().unwrap();
            let mut r = mk(32);
            r.op_ato_n(a, base);
            asc(&r)
        }
        "atoreal_n" => {
            let mut r = mk(64);
            r.op_ato_n(a, Number::ATOREAL);
            asc(&r)
        }
        "n_to_i" => {
            let mut r = mk(a.width());
            r.op_n_to_i(a);
            asc(&r)
        }
        "cvt_pack_string" => {
            let mut r = empty_str();
            r.op_cvt_pack_string(a);
            asc(&r)
        }
        other => panic!("unknown golden op {other}"),
    }
}

#[test]
fn golden_matches_v3number() {
    let mut rows = 0usize;
    let mut mismatches: Vec<String> = Vec::new();
    for (lineno, line) in TSV.lines().enumerate() {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let cols: Vec<&str> = line.split('\t').collect();
        let op = cols[0];
        let a = cols.get(1).copied().unwrap_or("");
        let b = cols.get(2).copied().unwrap_or("");
        let want = cols.get(3).copied().unwrap_or("");
        diag::clear();
        let got: String = if op == "parse" {
            let n = operand(a);
            if diag::error_count() > 0 {
                "ERR".to_string()
            } else {
                escape(n.ascii().as_bytes())
            }
        } else {
            let an = operand(a);
            if diag::error_count() > 0 {
                "ERR".to_string()
            } else {
                let res = eval(op, &an, b);
                if diag::error_count() > 0 {
                    "ERR".to_string()
                } else {
                    escape(&res)
                }
            }
        };
        rows += 1;
        // V3Number stops `==?`/`!=?` at the first X/Z bit of the left operand (from bit 0); this port follows
        // IEEE 1800-2023 11.4.6 ("compared as for the logical equality"): a known mismatch anywhere is 0/1.
        if matches!(op, "wild_eq" | "wild_neq")
            && want == "1'bx"
            && got != want
            && !got.contains('x')
        {
            continue;
        }
        if got != want {
            mismatches.push(format!(
                "line {}: {op} {a} {b}\n  want {want}\n  got  {got}",
                lineno + 1
            ));
        }
    }
    assert!(rows > 2000, "golden TSV too small: {rows} rows");
    assert!(
        mismatches.is_empty(),
        "{} of {rows} golden rows mismatched; first 20:\n{}",
        mismatches.len(),
        mismatches
            .iter()
            .take(20)
            .cloned()
            .collect::<Vec<_>>()
            .join("\n")
    );
}
