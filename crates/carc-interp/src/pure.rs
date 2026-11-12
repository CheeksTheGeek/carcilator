// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Side-effect-free evaluation of value-producing ops, shared by the interpreter and by the
//! optimiser's constant folder so that folding has exactly the interpreter's semantics.

use crate::bitvec::{Bit, BitVec};
use crate::value::*;
use carc_ir::*;

type Res<T> = Result<T, String>;

/// Evaluate a pure op (everything except `Read`, `Triggered` and the effectful ops).
///
/// `vals[i]` is the runtime value of `ValueId(i)` of `body`; operands must already be computed.
pub fn eval_pure_op(types: &TypeTable, body: &Body, vals: &[Value], vd: &ValueDef) -> Res<Value> {
    let env = Env { types, body, vals };
    env.eval(vd)
}

struct Env<'a> {
    types: &'a TypeTable,
    body: &'a Body,
    vals: &'a [Value],
}

impl Env<'_> {
    fn vbits(&self, v: ValueId) -> Res<&BitVec> {
        self.vals[v.index()].bits()
    }

    fn index_value(&self, v: ValueId) -> Res<Option<i64>> {
        let signed = self
            .types
            .bits_info(self.body.values[v].ty)
            .is_some_and(|i| i.signed);
        Ok(self.vals[v.index()].bits()?.to_i64(signed))
    }

    fn vinfo(&self, v: ValueId) -> BitsInfo {
        self.types
            .bits_info(self.body.values[v].ty)
            .unwrap_or(BitsInfo {
                width: 1,
                signed: false,
                four_state: true,
            })
    }

    fn fit(&self, ty: TypeId, b: BitVec) -> Value {
        match self.types.bits_info(ty) {
            Some(i) => Value::Bits(coerce_bits(b, i.width, i.four_state)),
            None => Value::Bits(b),
        }
    }

    fn eval(&self, vd: &ValueDef) -> Res<Value> {
        let ty = vd.ty;
        Ok(match &vd.op {
            Op::Const(c) => coerce(self.types, ty, from_const(c)),
            Op::Un(op, a) => {
                let x = self.vbits(*a)?;
                let r = match op {
                    UnOp::Neg => x.neg(),
                    UnOp::Not => x.not(),
                    UnOp::RedAnd => x.red_and(),
                    UnOp::RedOr => x.red_or(),
                    UnOp::RedXor => x.red_xor(),
                    UnOp::RedNand => x.red_and().not(),
                    UnOp::RedNor => x.red_or().not(),
                    UnOp::RedXnor => x.red_xor().not(),
                    UnOp::LogNot => x.log_not(),
                };
                self.fit(ty, r)
            }
            Op::Bin(op, a, b) => {
                let (ia, ib) = (self.vinfo(*a), self.vinfo(*b));
                let signed = ia.signed && ib.signed;
                let (mut x, mut y) = (self.vbits(*a)?.clone(), self.vbits(*b)?.clone());
                if !op.is_shift_or_pow() && !op.is_logical() {
                    let w = x.width().max(y.width());
                    x = x.extend(w, ia.signed && signed);
                    y = y.extend(w, ib.signed && signed);
                }
                use BinOp::*;
                let r = match op {
                    Add => x.add(&y),
                    Sub => x.sub(&y),
                    Mul => x.mul(&y),
                    Div => x.div(&y, signed),
                    Mod => x.rem(&y, signed),
                    Pow => x.pow(&y, ia.signed, ib.signed),
                    And => x.and(&y),
                    Or => x.or(&y),
                    Xor => x.xor(&y),
                    Xnor => x.xnor(&y),
                    Shl => x.shl(&y),
                    Shr => x.shr(&y),
                    AShr => x.shrs(&y, ia.signed),
                    Eq => x.eq(&y),
                    Ne => x.neq(&y),
                    CaseEq => x.case_eq(&y),
                    CaseNe => x.case_neq(&y),
                    WildEq => x.wild_eq(&y),
                    WildNe => x.wild_neq(&y),
                    Lt => x.lt(&y, signed),
                    Le => x.le(&y, signed),
                    Gt => x.gt(&y, signed),
                    Ge => x.ge(&y, signed),
                    LogAnd => x.log_and(&y),
                    LogOr => x.log_or(&y),
                    LogImpl => x.log_if(&y),
                    LogEquiv => x.log_eq(&y),
                };
                self.fit(ty, r)
            }
            Op::Inside(v, items) => {
                let info = self.vinfo(*v);
                let x = self.vbits(*v)?;
                let mut any_x = false;
                let mut hit = false;
                for it in items {
                    let r = match it {
                        InsideItem::Value(y) => x.wild_eq(self.vbits(*y)?).bit(0),
                        InsideItem::Range(lo, hi) => {
                            let s = info.signed && self.vinfo(*lo).signed;
                            let a = x.ge(self.vbits(*lo)?, s);
                            let b = x.le(self.vbits(*hi)?, s);
                            a.and(&b).bit(0)
                        }
                    };
                    match r {
                        Bit::One => {
                            hit = true;
                            break;
                        }
                        Bit::Zero => {}
                        _ => any_x = true,
                    }
                }
                Value::bit(if hit {
                    Bit::One
                } else if any_x {
                    Bit::X
                } else {
                    Bit::Zero
                })
            }
            Op::Concat(vs) => {
                let parts: Vec<&BitVec> = vs.iter().map(|v| self.vbits(*v)).collect::<Res<_>>()?;
                self.fit(ty, BitVec::concat(&parts))
            }
            Op::Replicate(v, n) => self.fit(ty, self.vbits(*v)?.repl(*n)),
            Op::Extract { value, lsb, width } => {
                let b = self.vbits(*value)?;
                match self.index_value(*lsb)? {
                    Some(l) => self.fit(ty, b.sel(l, *width)),
                    None => self.fit(ty, BitVec::all_x(*width)),
                }
            }
            Op::ZExt(a) => self.fit(ty, self.vbits(*a)?.clone()),
            Op::SExt(a) => {
                let w = self.types.bits_info(ty).map_or(1, |i| i.width);
                self.fit(ty, self.vbits(*a)?.sext(w))
            }
            Op::Trunc(a) => self.fit(ty, self.vbits(*a)?.clone()),
            Op::Cast(a) => self.fit(ty, self.vbits(*a)?.clone()),
            Op::Mux(c, a, b) => {
                let (va, vb) = (&self.vals[a.index()], &self.vals[b.index()]);
                match self.vbits(*c)?.truth() {
                    Bit::One => va.clone(),
                    Bit::Zero => vb.clone(),
                    _ => match (va, vb) {
                        (Value::Bits(x), Value::Bits(y)) => {
                            let w = x.width().max(y.width());
                            let (x, y) = (x.resize(w), y.resize(w));
                            let mut r = x.clone();
                            for i in 0..w {
                                if x.bit(i) != y.bit(i) || x.bit(i).is_unknown() {
                                    r.set_bit(i, Bit::X);
                                }
                            }
                            self.fit(ty, r)
                        }
                        (x, y) if x == y => x.clone(),
                        (x, _) => x.clone(),
                    },
                }
            }
            Op::RealBin(op, a, b) => {
                let (x, y) = (self.vals[a.index()].real()?, self.vals[b.index()].real()?);
                use RealBinOp::*;
                let p = |c: bool| Value::bit(if c { Bit::One } else { Bit::Zero });
                match op {
                    Add => Value::Real(x + y),
                    Sub => Value::Real(x - y),
                    Mul => Value::Real(x * y),
                    Div => Value::Real(x / y),
                    Pow => Value::Real(x.powf(y)),
                    Atan2 => Value::Real(x.atan2(y)),
                    Hypot => Value::Real(x.hypot(y)),
                    Eq => p(x == y),
                    Ne => p(x != y),
                    Lt => p(x < y),
                    Le => p(x <= y),
                    Gt => p(x > y),
                    Ge => p(x >= y),
                    LogAnd => p(x != 0.0 && y != 0.0),
                    LogOr => p(x != 0.0 || y != 0.0),
                }
            }
            Op::RealUn(op, a) => {
                let x = self.vals[a.index()].real()?;
                use RealUnOp::*;
                Value::Real(match op {
                    Neg => -x,
                    LogNot => return Ok(Value::bit(if x == 0.0 { Bit::One } else { Bit::Zero })),
                    Sqrt => x.sqrt(),
                    Exp => x.exp(),
                    Ln => x.ln(),
                    Log10 => x.log10(),
                    Floor => x.floor(),
                    Ceil => x.ceil(),
                    Sin => x.sin(),
                    Cos => x.cos(),
                    Tan => x.tan(),
                    Asin => x.asin(),
                    Acos => x.acos(),
                    Atan => x.atan(),
                    Sinh => x.sinh(),
                    Cosh => x.cosh(),
                    Tanh => x.tanh(),
                    Asinh => x.asinh(),
                    Acosh => x.acosh(),
                    Atanh => x.atanh(),
                    ToShort => f64::from(x as f32),
                })
            }
            Op::IntToReal(a) => {
                let i = self.vinfo(*a);
                let b = self.vbits(*a)?;
                let b = BitVec::from_planes(
                    b.width(),
                    &b.val_plane()
                        .iter()
                        .zip(b.unk_plane())
                        .map(|(v, u)| v & !u)
                        .collect::<Vec<_>>(),
                    &vec![0; b.val_plane().len()],
                );
                let mut r = 0.0f64;
                let neg = i.signed && b.msb() == Bit::One;
                let mag = if neg { b.neg() } else { b };
                for l in mag.val_plane().iter().rev() {
                    r = r * 18446744073709551616.0 + *l as f64;
                }
                Value::Real(if neg { -r } else { r })
            }
            Op::RealToInt(a) => {
                let x = self.vals[a.index()].real()?;
                let w = self.types.bits_info(ty).map_or(32, |i| i.width);
                self.fit(ty, real_to_bits_round(x, w))
            }
            Op::BitsToReal(a) => Value::Real(f64::from_bits(self.vbits(*a)?.low_u64())),
            Op::RealToBits(a) => Value::u(64, self.vals[a.index()].real()?.to_bits()),
            Op::BitsToShort(a) => {
                Value::Real(f64::from(f32::from_bits(self.vbits(*a)?.low_u64() as u32)))
            }
            Op::ShortToBits(a) => Value::u(
                32,
                u64::from((self.vals[a.index()].real()? as f32).to_bits()),
            ),
            Op::Str(op, args) => self.eval_str(ty, *op, args)?,
            Op::HandleEq { a, b, ne } => {
                let same = self.vals[a.index()] == self.vals[b.index()];
                Value::Bits(BitVec::from_u64(1, u64::from(same != *ne)))
            }
            other => return Err(format!("not a pure op: {other:?}")),
        })
    }

    fn eval_str(&self, ty: TypeId, op: StrOp, args: &[ValueId]) -> Res<Value> {
        let s = |i: usize| self.vals[args[i].index()].string_bytes();
        let int = |i: usize| -> i64 {
            self.vals[args[i].index()]
                .bits()
                .ok()
                .and_then(|b| b.to_i64(true))
                .unwrap_or(0)
        };
        let bit = |c: bool| Value::bit(if c { Bit::One } else { Bit::Zero });
        let w = self.types.bits_info(ty).map_or(32, |i| i.width);
        let num = |v: i64| Value::Bits(BitVec::from_i64(w.max(1), v));
        Ok(match op {
            StrOp::Len => num(s(0).len() as i64),
            StrOp::Concat => Value::Str((0..args.len()).flat_map(s).collect()),
            StrOp::Replicate => Value::Str(s(0).repeat(int(1).max(0) as usize)),
            StrOp::Substr => {
                let x = s(0);
                let (lo, hi) = (int(1), int(2));
                if lo < 0 || hi < lo || hi as usize >= x.len() {
                    Value::Str(Vec::new())
                } else {
                    Value::Str(x[lo as usize..=hi as usize].to_vec())
                }
            }
            StrOp::Eq => bit(s(0) == s(1)),
            StrOp::Ne => bit(s(0) != s(1)),
            StrOp::Lt => bit(s(0) < s(1)),
            StrOp::Le => bit(s(0) <= s(1)),
            StrOp::Gt => bit(s(0) > s(1)),
            StrOp::Ge => bit(s(0) >= s(1)),
            StrOp::Compare => num(str_diff(&s(0), &s(1))),
            StrOp::ICompare => num(str_diff(
                &s(0).to_ascii_lowercase(),
                &s(1).to_ascii_lowercase(),
            )),
            StrOp::ToUpper => Value::Str(s(0).to_ascii_uppercase()),
            StrOp::ToLower => Value::Str(s(0).to_ascii_lowercase()),
            StrOp::Atoi | StrOp::Atohex | StrOp::Atooct | StrOp::Atobin => {
                let radix = match op {
                    StrOp::Atohex => 16,
                    StrOp::Atooct => 8,
                    StrOp::Atobin => 2,
                    _ => 10,
                };
                let text: String = String::from_utf8_lossy(&s(0)).replace('_', "");
                let t = text.trim();
                let (neg, t) = match t.strip_prefix('-') {
                    Some(r) => (true, r),
                    None => (false, t),
                };
                let digits: String = t.chars().take_while(|c| c.is_digit(radix)).collect();
                let v = i64::from_str_radix(&digits, radix).unwrap_or(0);
                num(if neg { -v } else { v })
            }
            StrOp::AtoLrm(radix) => {
                let v = carcilator_rt::native::strops::atoi_lrm(&s(0), u32::from(radix));
                num(v)
            }
            StrOp::Atoreal => Value::Real(
                String::from_utf8_lossy(&s(0))
                    .trim()
                    .parse::<f64>()
                    .unwrap_or(0.0),
            ),
            StrOp::Getc => {
                let x = s(0);
                let i = int(1);
                num(if i >= 0 && (i as usize) < x.len() {
                    i64::from(x[i as usize])
                } else {
                    0
                })
            }
            StrOp::Putc => {
                let mut x = s(0);
                let (i, c) = (int(1), int(2) as u8);
                if i >= 0 && (i as usize) < x.len() && c != 0 {
                    x[i as usize] = c;
                }
                Value::Str(x)
            }
            StrOp::Itoa => {
                let b = self.vbits(args[0])?;
                let signed = self.vinfo(args[0]).signed;
                Value::Str(match b.to_i64(signed) {
                    Some(v) => v.to_string().into_bytes(),
                    None => b"0".to_vec(),
                })
            }
            StrOp::Hextoa | StrOp::Octtoa | StrOp::Bintoa => {
                let b = self.vbits(args[0])?;
                let k = match op {
                    StrOp::Hextoa => 4,
                    StrOp::Octtoa => 3,
                    _ => 1,
                };
                let mut digits = Vec::new();
                let mut lsb = 0;
                while lsb < b.width() {
                    let d = b.sel(i64::from(lsb), k).low_u64();
                    digits.push(char::from_digit(d as u32, 16).unwrap_or('0') as u8);
                    lsb += k;
                }
                while digits.len() > 1 && digits.last() == Some(&b'0') {
                    digits.pop();
                }
                digits.reverse();
                Value::Str(digits)
            }
            StrOp::Realtoa => {
                // `%g` does not read any `$timeformat` state, so a fresh context is equivalent.
                let r = self.vals[args[0].index()].real()?;
                Value::Str(carcilator_rt::fmt::format(
                    &carcilator_rt::context::Context::new(),
                    &carcilator_rt::fmt::FmtSpec::new(b"%g"),
                    &[carcilator_rt::fmt::Arg::Real(r)],
                ))
            }
            StrOp::FromBits => Value::Str(bits_to_string(self.vbits(args[0])?)),
            StrOp::ToBits => {
                let x = s(0);
                let mut b = BitVec::zero(w);
                for (k, c) in x.iter().rev().enumerate() {
                    b.set_slice(k as i64 * 8, &BitVec::from_u64(8, u64::from(*c)));
                }
                Value::Bits(b)
            }
        })
    }
}

/// `std::string::compare`, which Verilator's `compare` returns: the difference of the first
/// differing bytes, else the length difference (the LRM only requires the sign).
fn str_diff(a: &[u8], b: &[u8]) -> i64 {
    for (x, y) in a.iter().zip(b) {
        if x != y {
            return i64::from(*x) - i64::from(*y);
        }
    }
    a.len() as i64 - b.len() as i64
}

/// `VL_RTOIROUND_{Q,W}_D` (`verilated_funcs.h:3392`): `x` rounded half away from zero, as the
/// exact integer modulo 2^`w` (no saturation); zero for NaN, infinity and magnitudes whose
/// lowest set bit lies at or above bit `w.max(64)`.
fn real_to_bits_round(x: f64, w: u32) -> BitVec {
    let r = x.round();
    if r == 0.0 || !r.is_finite() {
        return BitVec::zero(w);
    }
    let q = r.to_bits();
    let lsb = ((q >> 52) & 0x7ff) as i64 - 1023 - 52;
    let mant = (q & ((1u64 << 52) - 1)) | (1u64 << 52);
    let ww = w.max(64);
    let mut out = if lsb < 0 {
        BitVec::from_u64(ww, mant.checked_shr((-lsb) as u32).unwrap_or(0))
    } else if lsb < i64::from(ww) {
        BitVec::from_u64(ww, mant).shl(&BitVec::from_u64(32, lsb as u64))
    } else {
        BitVec::zero(ww)
    };
    if r < 0.0 {
        out = out.neg();
    }
    out.resize(w)
}
