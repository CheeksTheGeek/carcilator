// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Native (Rust-expression) translation of pure CIR ops.
//!
//! Scope: ops whose operands and result are all *two-state vectors of at most 64 bits* (the
//! `Type::Bits { four_state: false, width <= 64 }` types). Such a value is a Rust `u64` local,
//! masked to its width. Everything else (four-state types, wider vectors, reals, strings, places,
//! calls) is delegated to the interpreter's own implementation of the op, so the choice is made per
//! value from its CIR type and there is no global two-state switch.
//!
//! The semantics are `carc_interp::pure::eval` restricted to known operands: operands are extended
//! to the wider width (sign-extended only when *both* are signed), the operator is applied, and the
//! result is fitted to the result type (truncate or zero-extend). Division, modulus, power and
//! wildcard comparison are not translated (they need X handling or a division-by-zero rule) and are
//! delegated.

use carc_interp::{Value, coerce, from_const};
use carc_ir::{BinOp, Body, Design, Op, UnOp, ValueId};

/// Width and signedness of a natively representable value.
#[derive(Clone, Copy)]
pub struct NTy {
    pub w: u32,
    pub signed: bool,
}

pub fn nty(d: &Design, body: &Body, v: ValueId) -> Option<NTy> {
    let i = d.types.bits_info(body.values[v].ty)?;
    (!i.four_state && (1..=64).contains(&i.width)).then_some(NTy {
        w: i.width,
        signed: i.signed,
    })
}

fn m(w: u32) -> String {
    if w >= 64 {
        "0xffff_ffff_ffff_ffff_u64".into()
    } else {
        format!("{:#x}_u64", (1u64 << w) - 1)
    }
}

/// Name of the local holding value `v`.
pub fn name(v: ValueId) -> String {
    format!("v{}", carc_ir::Idx::index(v))
}

/// The constant's value when it is a natively representable bit vector.
fn const_value(d: &Design, body: &Body, v: ValueId) -> Option<u64> {
    let Op::Const(c) = &body.values[v].op else {
        return None;
    };
    nty(d, body, v)?;
    match coerce(&d.types, body.values[v].ty, from_const(c)) {
        Value::Bits(b) => Some(b.low_u64()),
        _ => None,
    }
}

/// Whether `v`'s op is translated natively.
pub fn is_native(d: &Design, body: &Body, v: ValueId) -> bool {
    expr(d, body, v).is_some()
}

/// Rust expression (of type `u64`) computing `v`, or `None` if the op is delegated. Operand
/// locals are named by [`name`].
pub fn expr(d: &Design, body: &Body, v: ValueId) -> Option<String> {
    let r = nty(d, body, v)?;
    let t = |x: ValueId| nty(d, body, x);
    let n = name;
    let fit = |e: String| format!("({e}) & {}", m(r.w));
    Some(match &body.values[v].op {
        Op::Const(_) => format!("{:#x}_u64", const_value(d, body, v)?),
        Op::Un(op, a) => {
            let ta = t(*a)?;
            let a = n(*a);
            let mk = m(ta.w);
            match op {
                UnOp::Neg => fit(format!("{a}.wrapping_neg() & {mk}")),
                UnOp::Not => fit(format!("!{a} & {mk}")),
                UnOp::RedAnd => fit(format!("nat::b({a} == {mk})")),
                UnOp::RedOr => fit(format!("nat::b({a} != 0)")),
                UnOp::RedXor => fit(format!("nat::parity({a})")),
                UnOp::RedNand => fit(format!("nat::b({a} != {mk})")),
                UnOp::RedNor | UnOp::LogNot => fit(format!("nat::b({a} == 0)")),
                UnOp::RedXnor => fit(format!("nat::parity({a}) ^ 1")),
            }
        }
        Op::Bin(op, a, b) => {
            let (ta, tb) = (t(*a)?, t(*b)?);
            let (na, nb) = (n(*a), n(*b));
            let w = ta.w.max(tb.w);
            let signed = ta.signed && tb.signed;
            let mw = m(w);
            let ex = |x: &str, tx: NTy| {
                if signed && tx.w < w {
                    format!("nat::ext({x}, {}, {w}, true)", tx.w)
                } else {
                    x.to_string()
                }
            };
            let (ea, eb) = (ex(&na, ta), ex(&nb, tb));
            use BinOp::*;
            match op {
                Add => fit(format!("{ea}.wrapping_add({eb}) & {mw}")),
                Sub => fit(format!("{ea}.wrapping_sub({eb}) & {mw}")),
                Mul => fit(format!("{ea}.wrapping_mul({eb}) & {mw}")),
                And => fit(format!("{ea} & {eb}")),
                Or => fit(format!("{ea} | {eb}")),
                Xor => fit(format!("{ea} ^ {eb}")),
                Xnor => fit(format!("!({ea} ^ {eb}) & {mw}")),
                Shl => fit(format!("nat::shl({na}, {nb}, {})", ta.w)),
                Shr => fit(format!("nat::shr({na}, {nb})")),
                AShr if ta.signed => fit(format!("nat::ashr({na}, {nb}, {})", ta.w)),
                AShr => fit(format!("nat::shr({na}, {nb})")),
                Eq | CaseEq => fit(format!("nat::b({ea} == {eb})")),
                Ne | CaseNe => fit(format!("nat::b({ea} != {eb})")),
                Lt | Le | Gt | Ge => {
                    let c = match op {
                        Lt => "<",
                        Le => "<=",
                        Gt => ">",
                        _ => ">=",
                    };
                    if signed {
                        fit(format!(
                            "nat::b(nat::sx({na}, {}) {c} nat::sx({nb}, {}))",
                            ta.w, tb.w
                        ))
                    } else {
                        fit(format!("nat::b({na} {c} {nb})"))
                    }
                }
                LogAnd => fit(format!("nat::b({na} != 0 && {nb} != 0)")),
                LogOr => fit(format!("nat::b({na} != 0 || {nb} != 0)")),
                LogImpl => fit(format!("nat::b({na} == 0 || {nb} != 0)")),
                LogEquiv => fit(format!("nat::b(({na} != 0) == ({nb} != 0))")),
                Div | Mod | Pow | WildEq | WildNe => return None,
            }
        }
        Op::Concat(vs) => {
            let tys: Vec<NTy> = vs.iter().map(|x| t(*x)).collect::<Option<_>>()?;
            if tys.is_empty() || tys.iter().map(|t| t.w).sum::<u32>() > 64 {
                return None;
            }
            let mut at = 0;
            let mut parts = Vec::new();
            for (x, tx) in vs.iter().zip(&tys).rev() {
                parts.push(if at == 0 {
                    n(*x)
                } else {
                    format!("({} << {at})", n(*x))
                });
                at += tx.w;
            }
            fit(parts.join(" | "))
        }
        Op::Replicate(a, k) => {
            let ta = t(*a)?;
            if *k == 0 || u64::from(ta.w) * u64::from(*k) > 64 {
                return None;
            }
            let parts: Vec<String> = (0..*k)
                .map(|i| {
                    if i == 0 {
                        n(*a)
                    } else {
                        format!("({} << {})", n(*a), i * ta.w)
                    }
                })
                .collect();
            fit(parts.join(" | "))
        }
        Op::Extract { value, lsb, width } => {
            t(*value)?;
            let tl = t(*lsb)?;
            if *width == 0 || *width > 64 {
                return None;
            }
            fit(format!(
                "nat::extract({}, nat::index({}, {}, {}), {width})",
                n(*value),
                n(*lsb),
                tl.w,
                tl.signed
            ))
        }
        Op::ZExt(a) | Op::Trunc(a) | Op::Cast(a) => {
            t(*a)?;
            fit(n(*a))
        }
        Op::SExt(a) => {
            let ta = t(*a)?;
            fit(format!("nat::sx({}, {}) as u64", n(*a), ta.w))
        }
        Op::Mux(c, a, b) => {
            t(*c)?;
            let (ta, tb) = (t(*a)?, t(*b)?);
            if ta.w != r.w || tb.w != r.w {
                return None;
            }
            format!("if {} != 0 {{ {} }} else {{ {} }}", n(*c), n(*a), n(*b))
        }
        _ => return None,
    })
}
