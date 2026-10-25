// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! `AstNode*::numberOperate` (V3AstNodeExpr.h): the V3Number operation each expression
//! class applies when all of its operands are constants.  Vendored copy of lane p4-const's
//! `v3_const/numop.rs` (commit e48f9b2), used by V3Simulate; to be deduplicated at integration.

use carc_ast::NodeKind;
use carc_ast::V3Number as Number;

/// Node-derived inputs of `numberOperate` that are not operand values.
#[derive(Default, Clone, Copy)]
pub struct NumAux {
    /// `lhsp()->widthMinV()` (ShiftRS, ExtendS).
    pub lhs_width_min_v: i32,
    /// `AstSel::widthConst()`.
    pub width_const: i32,
    /// `AstCompareNN::m_ignoreCase`.
    pub ignore_case: bool,
    /// `AstAtoN::m_fmtType`.
    pub ato_base: i32,
}

/// Run `kind::numberOperate(out, args...)`.  Returns `false` when the class has no
/// constant evaluation (`V3ERROR_NA` in C++; V3Const never reaches those because
/// `isPredictOptimizable` excludes them).
pub fn number_operate(kind: NodeKind, out: &mut Number, a: &[&Number], aux: &NumAux) -> bool {
    use NodeKind as K;
    match a.len() {
        1 => unary(kind, out, a[0], aux),
        2 => binary(kind, out, a[0], a[1], aux),
        3 => match kind {
            K::Cond => {
                out.op_assign(if a[0].is_neq_zero() { a[1] } else { a[2] });
                true
            }
            K::PutcN => {
                out.op_putc_n(a[0], a[1], a[2]);
                true
            }
            K::SubstrN => {
                out.op_substr_n(a[0], a[1], a[2]);
                true
            }
            _ => false,
        },
        4 => match kind {
            K::CountBits => {
                out.op_count_bits(a[0], a[1], a[2], a[3]);
                true
            }
            _ => false,
        },
        _ => false,
    }
}

fn unary(kind: NodeKind, out: &mut Number, l: &Number, aux: &NumAux) -> bool {
    use NodeKind as K;
    match kind {
        K::BitsToRealD => {
            out.op_bits_to_real_d(l);
        }
        K::CCast | K::CastWrap | K::Extend => {
            out.op_assign(l);
        }
        K::CLog2 => {
            out.op_clog2(l);
        }
        K::CountOnes => {
            out.op_count_ones(l);
        }
        K::CvtPackString => {
            out.op_cvt_pack_string(l);
        }
        K::ExtendS => {
            out.op_extend_s(l, aux.lhs_width_min_v as u32);
        }
        K::ISToRD => {
            out.op_is_to_rd(l);
        }
        K::IToRD => {
            out.op_i_to_rd(l, false);
        }
        K::IsUnbounded => {
            // Any constant isn't unbounded
            out.set_zero();
        }
        K::IsUnknown => {
            out.op_is_unknown(l);
        }
        K::LenN => {
            out.op_len_n(l);
        }
        K::LogNot => {
            out.op_log_not(l);
        }
        K::MostSetBitP1 => {
            out.op_most_set_bit_p1(l);
        }
        K::NToI => {
            out.op_n_to_i(l);
        }
        K::Negate => {
            out.op_negate(l);
        }
        K::NegateD => {
            out.op_negate_d(l);
        }
        K::Not => {
            out.op_not(l);
        }
        K::OneHot => {
            out.op_one_hot(l);
        }
        K::OneHot0 => {
            out.op_one_hot0(l);
        }
        K::RToIRoundS => {
            out.op_r_to_i_round_s(l);
        }
        K::RToIS => {
            out.op_r_to_is(l);
        }
        K::RealToBits => {
            out.op_real_to_bits(l);
        }
        K::RedAnd => {
            out.op_red_and(l);
        }
        K::RedOr => {
            out.op_red_or(l);
        }
        K::RedXor => {
            out.op_red_xor(l);
        }
        K::Signed | K::Unsigned => {
            out.op_assign(l);
            out.set_signed(false);
        }
        K::ToLowerN => {
            out.op_to_lower_n(l);
        }
        K::ToUpperN => {
            out.op_to_upper_n(l);
        }
        K::AtoN => {
            out.op_ato_n(l, aux.ato_base);
        }
        K::AcosD => dbl(out, l, f64::acos),
        K::AcoshD => dbl(out, l, f64::acosh),
        K::AsinD => dbl(out, l, f64::asin),
        K::AsinhD => dbl(out, l, f64::asinh),
        K::AtanD => dbl(out, l, f64::atan),
        K::AtanhD => dbl(out, l, f64::atanh),
        K::CeilD => dbl(out, l, f64::ceil),
        K::CosD => dbl(out, l, f64::cos),
        K::CoshD => dbl(out, l, f64::cosh),
        K::ExpD => dbl(out, l, f64::exp),
        K::FloorD => dbl(out, l, f64::floor),
        K::Log10D => dbl(out, l, f64::log10),
        K::LogD => dbl(out, l, f64::ln),
        K::SinD => dbl(out, l, f64::sin),
        K::SinhD => dbl(out, l, f64::sinh),
        K::SqrtD => dbl(out, l, f64::sqrt),
        K::TanD => dbl(out, l, f64::tan),
        K::TanhD => dbl(out, l, f64::tanh),
        _ => return false,
    }
    true
}

fn dbl(out: &mut Number, l: &Number, f: fn(f64) -> f64) {
    out.set_double(f(l.to_double()));
}

fn binary(kind: NodeKind, out: &mut Number, l: &Number, r: &Number, aux: &NumAux) -> bool {
    use NodeKind as K;
    match kind {
        K::BufIf1 => {
            out.op_buf_if1(l, r);
        }
        K::CompareNN => {
            out.op_compare_nn(l, r, aux.ignore_case);
        }
        K::Concat => {
            out.op_concat(l, r);
        }
        K::ConcatN => {
            out.op_concat_n(l, r);
        }
        K::Div => {
            out.op_div(l, r);
        }
        K::DivD => {
            out.op_div_d(l, r);
        }
        K::DivS => {
            out.op_div_s(l, r);
        }
        K::EqWild => {
            out.op_wild_eq(l, r);
        }
        K::NeqWild => {
            out.op_wild_neq(l, r);
        }
        K::GetcN => {
            out.op_getc_n(l, r);
        }
        K::Gt => {
            out.op_gt(l, r);
        }
        K::GtD => {
            out.op_gt_d(l, r);
        }
        K::GtN => {
            out.op_gt_n(l, r);
        }
        K::GtS => {
            out.op_gt_s(l, r);
        }
        K::Gte => {
            out.op_gte(l, r);
        }
        K::GteD => {
            out.op_gte_d(l, r);
        }
        K::GteN => {
            out.op_gte_n(l, r);
        }
        K::GteS => {
            out.op_gte_s(l, r);
        }
        K::LogAnd | K::SAnd | K::SIntersect | K::SThroughout | K::SWithin => {
            out.op_log_and(l, r);
        }
        K::LogIf => {
            out.op_log_if(l, r);
        }
        K::LogOr | K::SOr => {
            out.op_log_or(l, r);
        }
        K::LogEq => {
            out.op_log_eq(l, r);
        }
        K::Lt => {
            out.op_lt(l, r);
        }
        K::LtD => {
            out.op_lt_d(l, r);
        }
        K::LtN => {
            out.op_lt_n(l, r);
        }
        K::LtS => {
            out.op_lt_s(l, r);
        }
        K::Lte => {
            out.op_lte(l, r);
        }
        K::LteD => {
            out.op_lte_d(l, r);
        }
        K::LteN => {
            out.op_lte_n(l, r);
        }
        K::LteS => {
            out.op_lte_s(l, r);
        }
        K::ModDiv => {
            out.op_mod_div(l, r);
        }
        K::ModDivS => {
            out.op_mod_div_s(l, r);
        }
        K::Pow => {
            out.op_pow_uu(l, r);
        }
        K::PowD => {
            out.op_pow_d(l, r);
        }
        K::PowSS => {
            out.op_pow_ss(l, r);
        }
        K::PowSU => {
            out.op_pow_su(l, r);
        }
        K::PowUS => {
            out.op_pow_us(l, r);
        }
        K::Replicate => {
            out.op_repl_num(l, r);
        }
        K::ReplicateN => {
            out.op_repl_n_num(l, r);
        }
        K::Sel => {
            let bit = r.to_uint();
            out.op_sel(l, bit + aux.width_const as u32 - 1, bit);
        }
        K::ShiftL | K::ShiftLOvr => {
            out.op_shift_l(l, r);
        }
        K::ShiftR | K::ShiftROvr => {
            out.op_shift_r(l, r);
        }
        K::ShiftRS | K::ShiftRSOvr => {
            out.op_shift_rs(l, r, aux.lhs_width_min_v as u32);
        }
        K::Sub => {
            out.op_sub(l, r);
        }
        K::SubD => {
            out.op_sub_d(l, r);
        }
        K::Eq => {
            out.op_eq(l, r);
        }
        K::EqCase => {
            out.op_case_eq(l, r);
        }
        K::EqD => {
            out.op_eq_d(l, r);
        }
        K::EqN => {
            out.op_eq_n(l, r);
        }
        K::Neq => {
            out.op_neq(l, r);
        }
        K::NeqCase => {
            out.op_case_neq(l, r);
        }
        K::NeqD => {
            out.op_neq_d(l, r);
        }
        K::NeqN => {
            out.op_neq_n(l, r);
        }
        K::Add => {
            out.op_add(l, r);
        }
        K::AddD => {
            out.op_add_d(l, r);
        }
        K::And => {
            out.op_and(l, r);
        }
        K::Mul => {
            out.op_mul(l, r);
        }
        K::MulD => {
            out.op_mul_d(l, r);
        }
        K::MulS => {
            out.op_mul_s(l, r);
        }
        K::Or => {
            out.op_or(l, r);
        }
        K::Xor => {
            out.op_xor(l, r);
        }
        K::StreamL => {
            out.op_stream_l(l, r);
        }
        K::StreamR => {
            out.op_assign(l);
        }
        K::Atan2D => {
            out.set_double(l.to_double().atan2(r.to_double()));
        }
        K::HypotD => {
            out.set_double(l.to_double().hypot(r.to_double()));
        }
        _ => return false,
    }
    true
}
