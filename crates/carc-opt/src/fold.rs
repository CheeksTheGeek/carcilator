// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Constant propagation / folding and bit-level simplification, as one forward walk over the
//! dominator-ordered CFG with a known-bits lattice (see [`crate::kb`]).
//!
//! **Folding equals the interpreter.** Every op whose operands are all constants is evaluated by
//! `carc_interp::pure::eval_pure_op`, the very function the interpreter uses for that op, and the
//! result is written back with the same type coercion the interpreter applies to `Const`.
//! There is no second implementation of any operator here.
//!
//! **Identities are X/Z-exact.** Verilator's `V3Const` (`visit(AstAnd*)`, `AstOr`, `AstAdd`,
//! `AstShiftL`, `AstSel`, `AstConcat` ... in `V3Const.cpp`, and the peephole list in
//! `V3DfgPeephole.cpp`) applies `x & ones -> x`, `x | 0 -> x`, `x + 0 -> x`, `x ^ x -> 0`,
//! `x == x -> 1` and friends unconditionally, because `V3Unknown` has already replaced X by
//! constants: its values are 2-state. Here `x & ones` is `x` only if `x` is binary (`z & 1` is `x`,
//! `x + 0` of an X is all-X), `x ^ x` is `0` only for binary `x`, and `Mux(c, a, a) -> a` needs a
//! binary `a` or `c`. Facts about which bits are binary come from the known-bits lattice, which
//! is seeded from types (two-state typed values are binary) and from constants.
//! Identities that hold for *any* four-state operand are used unguarded (`x & 0 -> 0`,
//! `x | ones -> ones`, `x === x -> 1`, shifting a constant amount >= width).
//!
//! Shape rewrites (`V3DfgPeephole`: `Concat` of adjacent `Sel`s, `Sel` of `Concat`/`Extend`/`Sel`,
//! `Concat` flattening, `Replicate` collapse, extension chains) are implemented for const
//! offsets. They are only applied when the result type is unchanged and no X/Z is turned into 0
//! by a two-state intermediate (see `lossless`).

use crate::cfg::Cfg;
use crate::kb::Kb;
use crate::util::{find_bits, resolve};
use crate::{Cx, Pass, Stats};
use carc_interp::{BitVec, Value, coerce, from_const};
use carc_ir::*;

/// The pass.
pub struct Fold;

struct St<'a> {
    types: &'a TypeTable,
    vals: Vec<Value>,
    isc: Vec<bool>,
    kb: Vec<Option<Kb>>,
    repl: Vec<Option<ValueId>>,
    stats: &'a mut Stats,
}

enum Simp {
    Keep,
    /// All uses of the op become `v`.
    Replace(ValueId),
    /// The op becomes this constant.
    Const(BitVec),
    /// The op is rewritten in place (same value id, same type).
    Rewrite(Op),
}

fn foldable(op: &Op) -> bool {
    matches!(
        op,
        Op::Un(..)
            | Op::Bin(..)
            | Op::Inside(..)
            | Op::Concat(_)
            | Op::Replicate(..)
            | Op::Extract { .. }
            | Op::ZExt(_)
            | Op::SExt(_)
            | Op::Trunc(_)
            | Op::Cast(_)
            | Op::Mux(..)
            | Op::RealBin(..)
            | Op::RealUn(..)
            | Op::IntToReal(_)
            | Op::RealToInt(_)
            | Op::BitsToReal(_)
            | Op::RealToBits(_)
            | Op::BitsToShort(_)
            | Op::ShortToBits(_)
            | Op::Str(..)
    )
}

impl<'a> St<'a> {
    fn ensure(&mut self, n: usize) {
        if self.vals.len() < n {
            self.vals.resize(n, Value::Void);
            self.isc.resize(n, false);
            self.kb.resize(n, None);
            self.repl.resize(n, None);
        }
    }

    fn bi(&self, body: &Body, v: ValueId) -> Option<BitsInfo> {
        self.types.bits_info(body.values[v].ty)
    }

    fn kbv(&self, body: &Body, v: ValueId) -> Kb {
        if let Some(k) = &self.kb[v.index()] {
            return k.clone();
        }
        match self.bi(body, v) {
            Some(i) if !i.four_state => Kb::binary(i.width),
            Some(i) => Kb::unknown(i.width),
            None => Kb::unknown(1),
        }
    }

    fn cbits(&self, v: ValueId) -> Option<&BitVec> {
        match &self.vals[v.index()] {
            Value::Bits(b) if self.isc[v.index()] => Some(b),
            _ => None,
        }
    }

    /// A constant used as an index (`Extract` lsb): read with the signedness of its type exactly
    /// like `carc_interp::pure` does (`index_value`); negative or unknown indices are `None`.
    fn cidx(&self, v: ValueId, body: &Body) -> Option<u64> {
        let signed = self.types.bits_info(body.values[v].ty)?.signed;
        let n = self.cbits(v)?.to_i64(signed)?;
        u64::try_from(n).ok()
    }

    fn cu64(&self, v: ValueId) -> Option<u64> {
        self.cbits(v).and_then(|b| b.to_u64())
    }

    fn set_const(&mut self, v: ValueId, val: Value) {
        let i = v.index();
        if let Value::Bits(b) = &val {
            self.kb[i] = Some(Kb::from_bitvec(b));
        }
        self.vals[i] = val;
        self.isc[i] = true;
    }

    /// Append a new value before the current op.
    fn new_value(
        &mut self,
        body: &mut Body,
        out: &mut Vec<ValueId>,
        ty: TypeId,
        op: Op,
    ) -> ValueId {
        let loc = body
            .values
            .as_slice()
            .last()
            .map(|v| v.loc)
            .unwrap_or_default();
        let id = body.values.push(ValueDef { ty, op, loc });
        self.ensure(id.index() + 1);
        if let Op::Const(c) = &body.values[id].op {
            let v = coerce(self.types, ty, from_const(c));
            self.set_const(id, v);
        }
        out.push(id);
        id
    }

    fn mk_const_u(
        &mut self,
        body: &mut Body,
        out: &mut Vec<ValueId>,
        like: ValueId,
        v: u64,
    ) -> Option<ValueId> {
        let ty = body.values[like].ty;
        let i = self.types.bits_info(ty)?;
        if i.width < 64 && v >> i.width != 0 {
            return None;
        }
        Some(self.new_value(body, out, ty, Op::Const(Const::uint(i.width, v))))
    }

    /// Does `new` still have the result shape `ty`? The verifier recomputes the type of every
    /// bit-vector op from its operands, so a rewrite that swaps an operand for one with a
    /// different four-stateness (or width) must be rejected.
    fn shape_ok(&self, body: &Body, new: &Op, ty: TypeId) -> bool {
        let Some(want) = self.types.bits_info(ty) else {
            return false;
        };
        let bi = |v: ValueId| self.types.bits_info(body.values[v].ty);
        let got = match new {
            Op::Extract { value, width, .. } => bi(*value).map(|i| BitsInfo {
                width: *width,
                signed: false,
                four_state: i.four_state,
            }),
            Op::Concat(ps) => {
                let infos: Option<Vec<BitsInfo>> = ps.iter().map(|p| bi(*p)).collect();
                infos.map(|i| carc_ir::infer::concat_shape(&i))
            }
            Op::Replicate(x, n) => bi(*x).map(|i| BitsInfo {
                width: i.width * n,
                signed: false,
                four_state: i.four_state,
            }),
            Op::Trunc(x) => bi(*x).map(|i| BitsInfo {
                width: want.width,
                signed: i.signed,
                four_state: i.four_state,
            }),
            _ => return true,
        };
        got == Some(want)
    }

    /// May a value of type `src` travel through an intermediate of type `via` and end up as `res`
    /// without X/Z being turned into 0 on the way (or vice versa)?
    fn lossless(&self, src: TypeId, via: TypeId, res: TypeId) -> bool {
        let f = |t| self.types.bits_info(t).map(|i| i.four_state);
        match (f(src), f(via), f(res)) {
            (Some(s), Some(v), Some(r)) => !(s && !v && r),
            _ => false,
        }
    }

    fn compute_kb(&self, body: &Body, v: ValueId) -> Kb {
        let vd = &body.values[v];
        let Some(ri) = self.types.bits_info(vd.ty) else {
            return Kb::unknown(1);
        };
        let w = ri.width;
        let dflt = if ri.four_state {
            Kb::unknown(w)
        } else {
            Kb::binary(w)
        };
        let k = |x: ValueId| self.kbv(body, x);
        let same_w = |x: ValueId| self.bi(body, x).is_some_and(|i| i.width == w);
        let r = match &vd.op {
            Op::Un(op, a) => {
                let ka = k(*a);
                match op {
                    UnOp::Not if same_w(*a) => ka.not(),
                    UnOp::Neg | UnOp::LogNot | UnOp::RedXor | UnOp::RedXnor if ka.all_bin() => {
                        Kb::binary(w)
                    }
                    UnOp::RedAnd | UnOp::RedNand => {
                        let any0 = ka.zero.iter().any(|x| *x != 0);
                        if any0 {
                            let mut r = Kb::unknown(1);
                            if *op == UnOp::RedAnd {
                                r.zero[0] = 1;
                            } else {
                                r.one[0] = 1;
                            }
                            r.normalize()
                        } else if ka.all_bin() {
                            Kb::binary(w)
                        } else {
                            dflt.clone()
                        }
                    }
                    UnOp::RedOr | UnOp::RedNor => {
                        let any1 = ka.one.iter().any(|x| *x != 0);
                        if any1 {
                            let mut r = Kb::unknown(1);
                            if *op == UnOp::RedOr {
                                r.one[0] = 1;
                            } else {
                                r.zero[0] = 1;
                            }
                            r.normalize()
                        } else if ka.all_bin() {
                            Kb::binary(w)
                        } else {
                            dflt.clone()
                        }
                    }
                    _ => dflt.clone(),
                }
            }
            Op::Bin(op, a, b) => {
                let (ka, kb) = (k(*a), k(*b));
                let eqw = ka.w == w && kb.w == w;
                match op {
                    BinOp::And if eqw => ka.and(&kb),
                    BinOp::Or if eqw => ka.or(&kb),
                    BinOp::Xor if eqw => ka.xor(&kb),
                    BinOp::Xnor if eqw => ka.xor(&kb).not(),
                    BinOp::Add | BinOp::Sub | BinOp::Mul if ka.all_bin() && kb.all_bin() => {
                        Kb::binary(w)
                    }
                    BinOp::Eq
                    | BinOp::Ne
                    | BinOp::Lt
                    | BinOp::Le
                    | BinOp::Gt
                    | BinOp::Ge
                    | BinOp::LogAnd
                    | BinOp::LogOr
                    | BinOp::LogImpl
                    | BinOp::LogEquiv
                        if ka.all_bin() && kb.all_bin() =>
                    {
                        Kb::binary(w)
                    }
                    BinOp::CaseEq | BinOp::CaseNe | BinOp::WildEq | BinOp::WildNe => {
                        if matches!(op, BinOp::CaseEq | BinOp::CaseNe)
                            || (ka.all_bin() && kb.all_bin())
                        {
                            Kb::binary(w)
                        } else {
                            dflt.clone()
                        }
                    }
                    BinOp::Shl | BinOp::Shr if ka.w == w => match self.cu64(*b) {
                        Some(n) if n < u64::from(u32::MAX) => {
                            if *op == BinOp::Shl {
                                ka.shl(n as u32)
                            } else {
                                ka.shr(n as u32)
                            }
                        }
                        _ if ka.all_bin() && kb.all_bin() => Kb::binary(w),
                        _ => dflt.clone(),
                    },
                    _ => dflt.clone(),
                }
            }
            Op::ZExt(a) if self.bi(body, *a).is_some_and(|i| i.width <= w) => k(*a).zext(w),
            Op::SExt(a) if self.bi(body, *a).is_some_and(|i| i.width <= w) => k(*a).sext(w),
            Op::Trunc(a) if self.bi(body, *a).is_some_and(|i| i.width >= w) => {
                k(*a).slice(0, w, false)
            }
            Op::Cast(a) if self.bi(body, *a).is_some_and(|i| i.width == w) => k(*a),
            Op::Concat(vs) => {
                let ks: Vec<Kb> = vs.iter().map(|x| k(*x)).collect();
                let refs: Vec<&Kb> = ks.iter().collect();
                if ks.iter().map(|x| x.w).sum::<u32>() == w {
                    Kb::concat(&refs)
                } else {
                    dflt.clone()
                }
            }
            Op::Replicate(a, n) => {
                let ka = k(*a);
                if ka.w * n == w {
                    let refs: Vec<&Kb> = (0..*n).map(|_| &ka).collect();
                    Kb::concat(&refs)
                } else {
                    dflt.clone()
                }
            }
            Op::Extract { value, lsb, width } if *width == w => match self.cidx(*lsb, body) {
                Some(l) if l < u64::from(u32::MAX) => k(*value).slice(l as u32, w, !ri.four_state),
                _ => dflt.clone(),
            },
            Op::Mux(c, a, b) if same_w(*a) && same_w(*b) => {
                let (kc, ka, kbb) = (k(*c), k(*a), k(*b));
                if kc.all_known() {
                    if kc.one.iter().any(|x| *x != 0) {
                        ka
                    } else {
                        kbb
                    }
                } else if kc.all_bin() {
                    ka.merge_bin(&kbb)
                } else {
                    ka.merge(&kbb)
                }
            }
            _ => dflt.clone(),
        };
        let r = if r.w == w { r } else { dflt };
        if ri.four_state { r } else { r.two_state() }
    }

    fn simplify(&mut self, body: &mut Body, out: &mut Vec<ValueId>, v: ValueId) -> Simp {
        let vd = body.values[v].clone();
        let ty = vd.ty;
        let Some(ri) = self.types.bits_info(ty) else {
            return Simp::Keep;
        };
        let w = ri.width;
        let zero = || BitVec::zero(w);
        let ones = || BitVec::ones(w);
        let is_bin = |s: &Self, x: ValueId| s.kbv(body, x).all_bin();
        let same_ty = |x: ValueId| body.values[x].ty == ty;
        match &vd.op {
            Op::Un(UnOp::Not, a) => {
                if let Op::Un(UnOp::Not, x) = &body.values[*a].op
                    && same_ty(*x)
                    && is_bin(self, *x)
                {
                    return Simp::Replace(*x);
                }
            }
            Op::Bin(op, a, b) => {
                let (a, b, op) = (*a, *b, *op);
                let (ka, kbb) = (self.kbv(body, a), self.kbv(body, b));
                if a == b {
                    match op {
                        BinOp::CaseEq => {
                            return Simp::Const(BitVec::ones(1));
                        }
                        BinOp::CaseNe => return Simp::Const(BitVec::zero(1)),
                        BinOp::Eq | BinOp::Le | BinOp::Ge if ka.all_bin() => {
                            return Simp::Const(BitVec::ones(1));
                        }
                        BinOp::Ne | BinOp::Lt | BinOp::Gt if ka.all_bin() => {
                            return Simp::Const(BitVec::zero(1));
                        }
                        BinOp::Xor | BinOp::Sub if ka.all_bin() => return Simp::Const(zero()),
                        BinOp::And | BinOp::Or if ka.all_bin() && same_ty(a) => {
                            return Simp::Replace(a);
                        }
                        _ => {}
                    }
                }
                // `x === c` where `c` has an X/Z bit and `x` is known to have none (two-state
                // storage widened to four-state, a binary expression): the bits differ, so the
                // comparison is 0 (`!==`: 1). Verilator folds it the same way on its two-state
                // values (`assign q = (d === 1'bx) ? 0 : d` of the testbench RAM models).
                if matches!(op, BinOp::CaseEq | BinOp::CaseNe) {
                    let has_xz = |c: Option<&BitVec>| c.is_some_and(BitVec::has_unknown);
                    if (has_xz(self.cbits(b)) && ka.all_bin())
                        || (has_xz(self.cbits(a)) && kbb.all_bin())
                    {
                        return Simp::Const(if op == BinOp::CaseEq {
                            BitVec::zero(1)
                        } else {
                            BitVec::ones(1)
                        });
                    }
                }
                // Constant (known) operands.
                let (a0, a1) = (ka.is_zero(), ka.is_ones());
                let (b0, b1) = (kbb.is_zero(), kbb.is_ones());
                let ok_a = same_ty(a) && ka.all_bin();
                let ok_b = same_ty(b) && kbb.all_bin();
                let is_one = |k: &Kb| k.all_known() && k.to_bitvec().to_u64() == Some(1);
                match op {
                    BinOp::And => {
                        if (a0 || b0) && ka.w == w && kbb.w == w {
                            return Simp::Const(zero());
                        }
                        if b1 && ok_a {
                            return Simp::Replace(a);
                        }
                        if a1 && ok_b {
                            return Simp::Replace(b);
                        }
                    }
                    BinOp::Or => {
                        if (a1 || b1) && ka.w == w && kbb.w == w {
                            return Simp::Const(ones());
                        }
                        if b0 && ok_a {
                            return Simp::Replace(a);
                        }
                        if a0 && ok_b {
                            return Simp::Replace(b);
                        }
                    }
                    BinOp::Xor => {
                        if b0 && ok_a {
                            return Simp::Replace(a);
                        }
                        if a0 && ok_b {
                            return Simp::Replace(b);
                        }
                    }
                    BinOp::Add => {
                        if b0 && ok_a {
                            return Simp::Replace(a);
                        }
                        if a0 && ok_b {
                            return Simp::Replace(b);
                        }
                    }
                    BinOp::Sub => {
                        if b0 && ok_a {
                            return Simp::Replace(a);
                        }
                    }
                    BinOp::Mul => {
                        if is_one(&kbb) && ok_a {
                            return Simp::Replace(a);
                        }
                        if is_one(&ka) && ok_b {
                            return Simp::Replace(b);
                        }
                        if (a0 && kbb.all_bin()) || (b0 && ka.all_bin()) {
                            return Simp::Const(zero());
                        }
                    }
                    BinOp::Div if is_one(&kbb) && ok_a => return Simp::Replace(a),
                    BinOp::Shl | BinOp::Shr | BinOp::AShr => {
                        if let Some(n) = self.cu64(b) {
                            let signed_neg = self
                                .bi(body, b)
                                .is_some_and(|i| i.signed && (n >> (i.width.min(64) - 1)) & 1 == 1);
                            if !signed_neg {
                                if n == 0 && ok_a {
                                    return Simp::Replace(a);
                                }
                                if n >= u64::from(w) && op != BinOp::AShr {
                                    return Simp::Const(zero());
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
            Op::Mux(c, a, b) => {
                let (c, a, b) = (*c, *a, *b);
                if let Some(cb) = self.cbits(c) {
                    use carc_interp::Bit;
                    let pick = match cb.truth() {
                        Bit::One => Some(a),
                        Bit::Zero => Some(b),
                        _ => None,
                    };
                    if let Some(p) = pick
                        && same_ty(p)
                    {
                        return Simp::Replace(p);
                    }
                }
                if a == b && same_ty(a) && (is_bin(self, a) || is_bin(self, c)) {
                    return Simp::Replace(a);
                }
            }
            Op::ZExt(a) | Op::SExt(a) | Op::Trunc(a) | Op::Cast(a) => {
                let a = *a;
                if same_ty(a) {
                    return Simp::Replace(a);
                }
                match (&vd.op, &body.values[a].op) {
                    (Op::ZExt(_), Op::ZExt(x))
                    | (Op::SExt(_), Op::SExt(x))
                    | (Op::Trunc(_), Op::Trunc(x))
                        if self.lossless(body.values[*x].ty, body.values[a].ty, ty) =>
                    {
                        let rebuilt = match &vd.op {
                            Op::ZExt(_) => Op::ZExt(*x),
                            Op::SExt(_) => Op::SExt(*x),
                            _ => Op::Trunc(*x),
                        };
                        return Simp::Rewrite(rebuilt);
                    }
                    (Op::Trunc(_), Op::ZExt(x) | Op::SExt(x)) => {
                        if let (Some(xi), true) = (
                            self.bi(body, *x),
                            self.lossless(body.values[*x].ty, body.values[a].ty, ty),
                        ) && xi.width >= w
                        {
                            return if xi.width == w && same_ty(*x) {
                                Simp::Replace(*x)
                            } else {
                                Simp::Rewrite(Op::Trunc(*x))
                            };
                        }
                    }
                    _ => {}
                }
            }
            Op::Replicate(a, n) => {
                if *n == 1 && same_ty(*a) {
                    return Simp::Replace(*a);
                }
                if let Op::Replicate(x, m) = &body.values[*a].op
                    && self.lossless(body.values[*x].ty, body.values[*a].ty, ty)
                {
                    return Simp::Rewrite(Op::Replicate(*x, m * n));
                }
            }
            Op::Concat(parts) => {
                if parts.len() == 1 && same_ty(parts[0]) {
                    return Simp::Replace(parts[0]);
                }
                // Flatten nested concats (V3DfgPeephole: "concat of concat").
                if parts.iter().any(|p| {
                    matches!(&body.values[*p].op, Op::Concat(_))
                        && self.concat_flat_ok(body, *p, ty)
                }) {
                    let mut flat = Vec::new();
                    for p in parts {
                        match &body.values[*p].op {
                            Op::Concat(inner) if self.concat_flat_ok(body, *p, ty) => {
                                flat.extend(inner.iter().copied())
                            }
                            _ => flat.push(*p),
                        }
                    }
                    return Simp::Rewrite(Op::Concat(flat));
                }
                // Merge adjacent selects of the same value (V3DfgPeephole: "concat of adjacent sels").
                let mut merged: Vec<ValueId> = Vec::new();
                let mut did = false;
                for &p in parts {
                    if let Some(&prev) = merged.last()
                        && let Some(m) = self.try_merge_sel(body, out, prev, p)
                    {
                        *merged.last_mut().expect("nonempty") = m;
                        did = true;
                        continue;
                    }
                    merged.push(p);
                }
                if did {
                    return Simp::Rewrite(Op::Concat(merged));
                }
            }
            Op::Extract { value, lsb, width } => {
                let (value, lsb, width) = (*value, *lsb, *width);
                if let Some(l) = self.cidx(lsb, body)
                    && l < u64::from(u32::MAX)
                {
                    let l = l as u32;
                    let vw = self.bi(body, value).map(|i| i.width).unwrap_or(0);
                    if l == 0 && width == vw && same_ty(value) {
                        return Simp::Replace(value);
                    }
                    let vty = body.values[value].ty;
                    let vop = body.values[value].op.clone();
                    match &vop {
                        Op::Concat(parts) => {
                            let mut off = 0u32;
                            for &p in parts.iter().rev() {
                                let pw = self.bi(body, p).map(|i| i.width).unwrap_or(0);
                                if l >= off
                                    && l + width <= off + pw
                                    && self.lossless(body.values[p].ty, vty, ty)
                                {
                                    if l - off == 0 && pw == width && same_ty(p) {
                                        return Simp::Replace(p);
                                    }
                                    if let Some(c) =
                                        self.mk_const_u(body, out, lsb, u64::from(l - off))
                                    {
                                        return Simp::Rewrite(Op::Extract {
                                            value: p,
                                            lsb: c,
                                            width,
                                        });
                                    }
                                    break;
                                }
                                off += pw;
                            }
                        }
                        Op::ZExt(x) => {
                            let xw = self.bi(body, *x).map(|i| i.width).unwrap_or(0);
                            if l + width <= xw && self.lossless(body.values[*x].ty, vty, ty) {
                                return Simp::Rewrite(Op::Extract {
                                    value: *x,
                                    lsb,
                                    width,
                                });
                            }
                            if l >= xw && l + width <= vw {
                                return Simp::Const(zero());
                            }
                        }
                        Op::Trunc(x) | Op::Cast(x) | Op::SExt(x)
                            if l + width <= vw
                                && self.bi(body, *x).is_some_and(|i| l + width <= i.width)
                                && !matches!(&body.values[value].op, Op::Cast(_))
                                && !matches!(&body.values[value].op, Op::SExt(_))
                                && self.lossless(body.values[*x].ty, vty, ty) =>
                        {
                            return Simp::Rewrite(Op::Extract {
                                value: *x,
                                lsb,
                                width,
                            });
                        }
                        Op::Extract {
                            value: y,
                            lsb: l2,
                            width: w2,
                        } => {
                            if let Some(l2c) = self.cidx(*l2, body)
                                && l + width <= *w2
                                && l2c + u64::from(*w2) <= u64::from(u32::MAX)
                                && self.lossless(body.values[*y].ty, vty, ty)
                                && let Some(c) = self.mk_const_u(body, out, lsb, l2c + u64::from(l))
                            {
                                return Simp::Rewrite(Op::Extract {
                                    value: *y,
                                    lsb: c,
                                    width,
                                });
                            }
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
        Simp::Keep
    }

    fn concat_flat_ok(&self, body: &Body, inner: ValueId, outer_ty: TypeId) -> bool {
        let Op::Concat(ps) = &body.values[inner].op else {
            return false;
        };
        ps.iter()
            .all(|p| self.lossless(body.values[*p].ty, body.values[inner].ty, outer_ty))
    }

    /// `{hi, lo}` where both are selects of the same value at adjacent constant offsets.
    fn try_merge_sel(
        &mut self,
        body: &mut Body,
        out: &mut Vec<ValueId>,
        hi: ValueId,
        lo: ValueId,
    ) -> Option<ValueId> {
        let (
            Op::Extract {
                value: v1,
                lsb: l1,
                width: w1,
            },
            Op::Extract {
                value: v2,
                lsb: l2,
                width: w2,
            },
        ) = (body.values[hi].op.clone(), body.values[lo].op.clone())
        else {
            return None;
        };
        if v1 != v2 {
            return None;
        }
        let (a, b) = (self.cidx(l1, body)?, self.cidx(l2, body)?);
        if a != b + u64::from(w2) {
            return None;
        }
        let (ti, tj) = (
            self.types.bits_info(body.values[hi].ty)?,
            self.types.bits_info(body.values[lo].ty)?,
        );
        if ti.four_state != tj.four_state {
            return None;
        }
        let ty = find_bits(self.types, w1 + w2, false, ti.four_state)?;
        Some(self.new_value(
            body,
            out,
            ty,
            Op::Extract {
                value: v1,
                lsb: l2,
                width: w1 + w2,
            },
        ))
    }
}

impl Pass for Fold {
    fn name(&self) -> &'static str {
        "fold"
    }

    fn run(&self, body: &mut Body, cx: &Cx, stats: &mut Stats) -> bool {
        let cfg = Cfg::new(body);
        let n = body.values.len();
        let mut st = St {
            types: cx.types,
            vals: vec![Value::Void; n],
            isc: vec![false; n],
            kb: vec![None; n],
            repl: vec![None; n],
            stats,
        };
        let mut changed = false;
        for &b in &cfg.rpo {
            let ops = std::mem::take(&mut body.blocks[b].ops);
            let mut out: Vec<ValueId> = Vec::with_capacity(ops.len());
            for v in ops {
                let repl = &st.repl;
                body.values[v]
                    .op
                    .operands_mut(&mut |o| *o = resolve(repl, *o));
                let before = out.len();
                let r = visit(&mut st, body, &mut out, v);
                changed |= out.len() != before || r;
                if st.repl[v.index()].is_none() {
                    out.push(v);
                } else {
                    changed = true;
                }
            }
            body.blocks[b].ops = out;
            let repl = &st.repl;
            body.blocks[b]
                .term
                .operands_mut(&mut |o| *o = resolve(repl, *o));
        }
        // Operands of blocks visited out of dominance order (cannot happen in valid IR) and of
        // orphaned values are not touched; the final pass makes the rewrite total.
        let repl = std::mem::take(&mut st.repl);
        crate::util::replace_uses(body, &repl);
        changed
    }
}

/// Process one op; returns true if it was rewritten in place.
fn visit(st: &mut St, body: &mut Body, out: &mut Vec<ValueId>, v: ValueId) -> bool {
    let i = v.index();
    st.ensure(body.values.len());
    let ty = body.values[v].ty;
    if let Op::Const(c) = &body.values[v].op {
        let val = coerce(st.types, ty, from_const(c));
        if !matches!(val, Value::Void) {
            st.set_const(v, val);
        }
        return false;
    }
    let op = &body.values[v].op;
    if foldable(op) {
        let mut all = true;
        op.operands(&mut |o| all &= st.isc[o.index()]);
        if all {
            let res = carc_interp::pure::eval_pure_op(st.types, body, &st.vals, &body.values[v]);
            if let Ok(val) = res
                && let Some(c) = const_of(st.types, ty, &val)
            {
                body.values[v].op = Op::Const(c);
                st.set_const(v, val);
                st.stats.folded += 1;
                return true;
            }
        }
        match st.simplify(body, out, v) {
            Simp::Keep => {}
            Simp::Replace(x) => {
                st.repl[i] = Some(x);
                st.kb[i] = st.kb[x.index()].clone();
                st.stats.simplified += 1;
                return true;
            }
            Simp::Const(bv) => {
                let val = coerce(st.types, ty, Value::Bits(bv));
                if let Some(c) = const_of(st.types, ty, &val) {
                    body.values[v].op = Op::Const(c);
                    st.set_const(v, val);
                    st.stats.simplified += 1;
                    return true;
                }
            }
            Simp::Rewrite(new) if st.shape_ok(body, &new, ty) => {
                body.values[v].op = new;
                st.stats.simplified += 1;
                // Re-run on the rewritten op: chains of identities collapse in one visit.
                visit(st, body, out, v);
                return true;
            }
            Simp::Rewrite(_) => {}
        }
    }
    // Known bits; a fully known result of a pure op becomes a constant.
    let k = st.compute_kb(body, v);
    let four = st.types.bits_info(ty).is_some_and(|i| i.four_state);
    if k.all_known()
        && foldable(&body.values[v].op)
        && st.types.bits_info(ty).is_some_and(|i| i.width == k.w)
        && (!four || k.all_bin())
    {
        let bv = k.to_bitvec();
        let val = coerce(st.types, ty, Value::Bits(bv));
        if let Some(c) = const_of(st.types, ty, &val) {
            body.values[v].op = Op::Const(c);
            st.set_const(v, val);
            st.stats.simplified += 1;
            return true;
        }
    }
    st.kb[i] = Some(k);
    false
}

fn const_of(types: &TypeTable, ty: TypeId, val: &Value) -> Option<Const> {
    match val {
        Value::Bits(b) => {
            let i = types.bits_info(ty)?;
            if b.width() != i.width {
                return None;
            }
            Some(Const::Bits(b.to_const(i.signed)))
        }
        Value::Real(r) => matches!(types.get(ty), Type::Real(_)).then_some(Const::Real(*r)),
        _ => None,
    }
}
