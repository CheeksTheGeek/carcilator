// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Four-state values in the typed emitter: the four-state body of a unit, function or dynamic process.
//!
//! A four-state value of 1..=[`QMAX`] bits is a `Qn<T, W>` (`carcilator_rt::native::qp`): two planes
//! of the storage type of its own width (`u8`..`u128`, or `L<K>` limbs above 128 bits), the width a
//! const generic. An operation is a method call whose operator and width are known when the model is
//! compiled, so it is the straight-line plane formula of the LRM tables (11.4.x) at the width of the
//! value: no run-time operator, no `u128` for a 1-bit value, no allocation. The semantics are those of
//! `carcilator_rt::native::ops` on `BitVec` bit for bit (`carcilator-rt/tests/qp_diff.rs`); the emission
//! mirrors the general emitter (`body.rs`) operation by operation. A two-state operand of such an operation
//! enters as a known `Qn` (`raw(x, 0)`); a two-state result is the value plane (`known_v`: X and Z read 0,
//! `ops::fit(.., four = false)`). A value wider than [`QMAX`] bits is still a `BitVec` (`ops::*` calls,
//! `emit_op_wq`).
//!
//! What it reads: native fields (two-plane variables through `from_packed`/`from_field`/`qsel`, without a
//! `BitVec`) and the kernel cells (`BitVec` fields of the instance, `w.i<inst>.s<var>`) of the process's own
//! instance, converted with `Qn::from_bv`. What it writes: two-plane variables whole or in parts, and four-state
//! locals; an operation not listed here makes the body fall back to the general emitter.

use super::qfield;
use super::*;
use carc_ir::XBranch;
use carc_opt::util::{op_places, place_locals};

/// Widest four-state value held as a typed `Qn` (limb planes above 128 bits); wider values are `BitVec`s.
pub(crate) const QMAX: u32 = 1024;

/// Widest four-state value held as a `Qn` in this generation: [`QMAX`], or `QMAX_WIDE` (2048: OpenTitan's 1600-bit keccak state
/// is a stack value, not a heap `BitVec` cloned per bit select) unless `CARC_NO_QBOX=1`.
pub(crate) const QMAX_WIDE: u32 = 2048;

/// See [`QMAX_WIDE`].
pub(crate) fn qmax() -> u32 {
    if std::env::var_os("CARC_NO_QBOX").is_some() {
        QMAX
    } else {
        QMAX_WIDE
    }
}

/// The storage type of one plane of a `w`-bit four-state value.
pub(crate) fn plane_ty(w: u32) -> String {
    if w <= 128 {
        ty(w).to_string()
    } else {
        format!("L<{}>", kw(w))
    }
}

/// Power and case ranges of the typed bodies: operands that are known at run time (the common case: a loop counter,
/// a decoder field) are computed in machine words, never through `BitVec` (`qp::Qn::bin_bv`, `case_range`).
/// `CARC_NO_QKNOWN=1` (generation time) emits the `BitVec` forms (`bin_bv_general`, `case_range_general`).
pub(crate) fn bin_bv_fn() -> &'static str {
    if std::env::var_os("CARC_NO_QKNOWN").is_some() {
        "bin_bv_general"
    } else {
        "bin_bv"
    }
}

/// See [`bin_bv_fn`].
pub(crate) fn case_range_fn() -> &'static str {
    if std::env::var_os("CARC_NO_QKNOWN").is_some() {
        "case_range_general"
    } else {
        "case_range"
    }
}

/// The type of a `w`-bit four-state value, `Qn<u8, 3>`.
pub(crate) fn qty(w: u32) -> String {
    format!("Qn<{}, {w}>", plane_ty(w))
}

/// The path of the type of a `w`-bit four-state value, `Qn::<u8, 3>` (a call of an associated function).
pub(crate) fn qpath(w: u32) -> String {
    format!("Qn::<{}, {w}>", plane_ty(w))
}

/// The generic arguments `::<u8, 3>` of a method that makes a `w`-bit value.
pub(crate) fn targs(w: u32) -> String {
    format!("::<{}, {w}>", plane_ty(w))
}

/// A `Qn` constant of `w` bits from the planes `v` and `u` (limbs, least significant first).
pub(crate) fn qlit(w: u32, v: &[u64], u: &[u64]) -> String {
    let k = kw(w).max(1) as usize;
    let top = |i: usize, x: u64| -> u64 {
        let lo = 64 * i as u32;
        if w >= lo + 64 {
            x
        } else if w <= lo {
            0
        } else {
            x & ((1u64 << (w - lo)) - 1)
        }
    };
    let limb = |p: &[u64], i: usize| top(i, p.get(i).copied().unwrap_or(0));
    if w > 128 {
        let l = |p: &[u64]| {
            (0..k)
                .map(|i| format!("{:#x}u64", limb(p, i)))
                .collect::<Vec<_>>()
                .join(", ")
        };
        format!("{}::raw(L([{}]), L([{}]))", qpath(w), l(v), l(u))
    } else {
        let n = |p: &[u64]| -> u128 { u128::from(limb(p, 0)) | (u128::from(limb(p, 1)) << 64) };
        format!(
            "{}::raw({:#x}{}, {:#x}{})",
            qpath(w),
            n(v),
            ty(w),
            n(u),
            ty(w)
        )
    }
}

/// What a store into a two-plane variable takes its bits from.
pub(crate) enum QSrc {
    /// An SSA value.
    Val(ValueId),
    /// A `Qn` expression (an output argument of a call, a select of a value).
    Q(String),
    /// A `BitVec` expression (a part of the value of an lvalue concatenation).
    Bv(String),
}

/// Where a non-native variable of the emitted instance lives: the `World` field of its kernel
/// cell, the bit range of that cell the variable names (a port that aliases part of a net), the
/// width of the cell and the width of the variable.
#[derive(Clone)]
pub(crate) struct CellInfo {
    pub field: String,
    pub view: Option<(u32, u32)>,
    pub w: u32,
    /// Width of the cell (the variable is `view` of it, or all of it).
    pub sw: u32,
}

impl Fast<'_> {
    /// Is a local of type `t` held as a `Qn` (a four-state local of 1..=[`QMAX`] bits in the four-state body)?
    pub(super) fn qloc(&self, t: carc_ir::TypeId) -> bool {
        self.quad
            && !xfast()
            && self
                .d
                .types
                .bits_info(t)
                .is_some_and(|i| i.four_state && (1..=qmax()).contains(&i.width))
    }

    /// Is a local of type `t` held as a `BitVec` (a four-state local wider than [`QMAX`] bits in the four-state body)?
    pub(super) fn wqloc(&self, t: carc_ir::TypeId) -> bool {
        self.quad
            && !xfast()
            && std::env::var_os("CARC_NO_WQ_ARG").is_none()
            && self
                .d
                .types
                .bits_info(t)
                .is_some_and(|i| i.four_state && i.width > qmax() && i.width <= max_wide())
    }

    /// Is `v` held as a `Qn` (a four-state value of 1..=[`QMAX`] bits in quad mode)?
    pub(super) fn is_q(&self, v: ValueId) -> bool {
        self.quad
            && self
                .d
                .types
                .bits_info(self.body.values[v].ty)
                .is_some_and(|i| i.four_state && (1..=qmax()).contains(&i.width))
    }

    /// Is `v` a four-state value wider than [`QMAX`] bits in the four-state body? It is a `BitVec`
    /// (`ops::*` calls, as the event-driven code computes it), not a `Qn`.
    pub(super) fn is_wq(&self, v: ValueId) -> bool {
        self.quad
            && self
                .d
                .types
                .bits_info(self.body.values[v].ty)
                .is_some_and(|i| i.four_state && i.width > qmax() && i.width <= max_wide())
    }

    /// Does the value have more than [`QMAX`] bits (two- or four-state)?
    fn wider_than_q(&self, v: ValueId) -> bool {
        self.d
            .types
            .bits_info(self.body.values[v].ty)
            .is_some_and(|i| i.width > qmax())
    }

    /// Width, signedness and four-stateness of a bit-vector value of 1..=max_wide bits.
    pub(super) fn binfo(&self, v: ValueId) -> Res<(u32, bool, bool)> {
        match self.d.types.bits_info(self.body.values[v].ty) {
            Some(i) if (1..=max_wide()).contains(&i.width) => Ok((i.width, i.signed, i.four_state)),
            _ => unsup("value that is not a bit vector in a four-state body"),
        }
    }

    /// The value as a `BitVec` expression (`&` of it is a `&BitVec`): a `Qn` or a wide four-state
    /// value converted, a two-state value as a known one.
    pub(super) fn bvx(&self, v: ValueId) -> Res<String> {
        let (w, _, _) = self.binfo(v)?;
        const RT: &str = "carcilator_rt::native::quad";
        if self.is_wq(v) {
            return Ok(self.vn(v));
        }
        if self.is_q(v) {
            return Ok(format!("{}.to_bv()", self.vn(v)));
        }
        if let Some(a) = self.known_wide_src(v) {
            return Ok(format!("{RT}::bv_known({w}, &{})", self.vn(a)));
        }
        if w > 128 {
            Ok(format!("{RT}::bv_known({w}, &{})", self.vn(v)))
        } else {
            Ok(format!("{RT}::bv_int({w}, ({}) as u128)", self.vn(v)))
        }
    }

    /// The `Qn` of value `v` extended or cut to `w <= QMAX` bits (zero extension: `ops::fit` of a four-state type).
    pub(super) fn qx_fit(&self, v: ValueId, w: u32) -> Res<String> {
        if self.is_wq(v) {
            return Ok(format!(
                "{}::from_bv(&{}.resize({w}))",
                qpath(w),
                self.vn(v)
            ));
        }
        if self.wider_than_q(v) {
            return Ok(format!("{}::from_known(&{})", qpath(w), self.vn(v)));
        }
        self.qext(v, w, false)
    }

    /// Width, signedness and four-stateness of a bit-vector value of 1..=[`QMAX`] bits.
    pub(super) fn qinfo(&self, v: ValueId) -> Res<(u32, bool, bool)> {
        match self.d.types.bits_info(self.body.values[v].ty) {
            Some(i) if (1..=qmax()).contains(&i.width) => Ok((i.width, i.signed, i.four_state)),
            other => unsup(format!(
                "value that is not a bit vector of 1..={} bits in a four-state body ({:?}: {})",
                qmax(),
                other.map(|i| i.width),
                format!("{:?}", self.body.values[v].op)
                    .chars()
                    .take(60)
                    .collect::<String>()
            )),
        }
    }

    /// The value as a `Qn` expression of its own width.
    fn qx(&self, v: ValueId) -> Res<String> {
        let (w, _, _) = self.qinfo(v)?;
        if self.is_q(v) {
            Ok(self.vn(v))
        } else if w > 128 {
            // a two-state wide value is its limb array
            Ok(format!(
                "{}::raw(L({}), L([0u64; {}]))",
                qpath(w),
                self.vn(v),
                kw(w)
            ))
        } else {
            Ok(format!("{}::raw({} as {}, 0)", qpath(w), self.vn(v), ty(w)))
        }
    }

    /// The value as a `Qn` of `m >= its width` bits, zero extended or, when `signed`, sign extended (a value of
    /// `m` bits or fewer: cut).
    fn qext(&self, v: ValueId, m: u32, signed: bool) -> Res<String> {
        let (w, _, _) = self.qinfo(v)?;
        let e = self.qx(v)?;
        Ok(if w == m {
            e
        } else {
            format!(
                "{e}.{}{}()",
                if signed && m > w { "sext" } else { "ext" },
                targs(m)
            )
        })
    }

    /// The two-state wide value a four-state wide value `v` only re-types: `v` is a cast (or zero
    /// extension) of a two-state value of more than [`QMAX`] bits and at most `v`'s width, so no
    /// unknown bit exists. Such a value has no local; its parts are selected from the source.
    pub(super) fn known_wide_src(&self, v: ValueId) -> Option<ValueId> {
        if !self.quad || std::env::var_os("CARC_NO_WIDE_K4").is_some() {
            return None;
        }
        let vd = &self.body.values[v];
        let i = self.d.types.bits_info(vd.ty)?;
        if !i.four_state || i.width <= qmax() || i.width > max_wide() {
            return None;
        }
        let (Op::Cast(a) | Op::ZExt(a)) = &vd.op else {
            return None;
        };
        let ia = self.d.types.bits_info(self.body.values[*a].ty)?;
        (!ia.four_state && ia.width > qmax() && ia.width <= i.width).then_some(*a)
    }

    /// Does the operation take or give a `Qn`? (Reads and writes decide for themselves.)
    pub(super) fn q_involved(&self, vid: ValueId, vd: &ValueDef) -> bool {
        // (a display prints a `Qn` or `BitVec` operand as it is: `emit_sys`)
        if !self.quad
            || matches!(
                vd.op,
                Op::Read(_) | Op::Write { .. } | Op::SysCall(carc_ir::SysFn::Display { .. }, _)
            )
            // (a system function with a four-state result and known operands: `Fast::set`)
            || matches!(&vd.op, Op::SysCall(carc_ir::SysFn::Time, _))
        {
            return false;
        }
        let mut any = self.is_q(vid) || self.is_wq(vid);
        vd.op
            .operands(&mut |u| any |= self.is_q(u) || self.is_wq(u));
        any
    }

    /// Does the operation, which `q_involved`, need `BitVec` arithmetic: a four-state value wider
    /// than [`QMAX`] bits takes part, or a value wider than that meets a `Qn`?
    pub(super) fn wq_involved(&self, vid: ValueId, vd: &ValueDef) -> bool {
        let mut any = self.is_wq(vid) || self.wider_than_q(vid);
        vd.op
            .operands(&mut |u| any |= self.is_wq(u) || self.wider_than_q(u));
        any
    }

    /// Store the `Qn` expression `e` (of the type of `vid`) as the value of `vid` (a `Qn`, or the value
    /// plane of a two-state result: X and Z read 0).
    pub(super) fn setq(&mut self, vid: ValueId, e: &str) -> Res<()> {
        let (w, _, four) = self.qinfo(vid)?;
        if four {
            if self.multi {
                let _ = writeln!(self.out, "{} = {e};", self.vn(vid));
            } else {
                let _ = writeln!(self.out, "let {}: {} = {e};", self.vn(vid), qty(w));
            }
        } else {
            let plane = if w > 128 { ".0" } else { "" };
            self.set(vid, &format!("({e}).known_v(){plane}"));
        }
        Ok(())
    }

    /// The operations of a body with four-state values (see the module doc).
    pub(super) fn emit_op_q(&mut self, vid: ValueId, vd: &ValueDef) -> Res<()> {
        if let Op::Extract { value, lsb, width } = &vd.op
            && let Some(p) = self.qasel.get(value).cloned()
        {
            // the select of an element of a wide two-plane array: only the limbs it covers are read (lane v9-vx3)
            let mut l = self.resolve_rd(&p)?;
            let (w, _, four) = self.qinfo(vid)?;
            l.off = self.index_of(*lsb)?;
            l.w = *width;
            let e = self.place_q(&l, w, four)?;
            return self.setq(vid, &e);
        }
        if let Op::Extract { value, lsb, width } = &vd.op
            && (self.qsel.contains_key(value) || self.qsel1.contains_key(value))
        {
            return self.emit_qsel(vid, *value, *lsb, *width);
        }
        if let Op::Extract { value, lsb, width } = &vd.op
            && let Some((f, qw)) = self.lazy_wq.get(value).cloned()
        {
            let Ok(Off::Const(c)) = self.index_of(*lsb) else {
                return unsup("select of an unmaterialised wide read at a run-time index");
            };
            let (w, _, _) = self.qinfo(vid)?;
            let sel = format!(
                "carcilator_rt::native::qp::qsel{}(&{f}, {qw}, {c}i64)",
                targs(*width)
            );
            let e = if w == *width {
                sel
            } else {
                format!("{sel}.ext{}()", targs(w))
            };
            return self.setq(vid, &e);
        }
        if let Op::Extract { value, lsb, width } = &vd.op
            && self.wsel.contains_key(value)
            && self.is_q(vid)
            && *width <= qmax()
            && std::env::var_os("CARC_NO_WIDE_INPLACE").is_none()
            && let Some(e) = self.wsel_in_place(*value, *lsb, *width)?
        {
            // the select of a wide two-plane place, read here, of at most `QMAX` bits: a `Qn` taken from the limbs
            // in place (no `BitVec`: a heap allocation and a conversion of both planes)
            let (w, _, _) = self.qinfo(vid)?;
            let e = if w == *width {
                e
            } else {
                format!("{e}.ext{}()", targs(w))
            };
            return self.setq(vid, &e);
        }
        if self.wq_involved(vid, vd)
            && !matches!(&vd.op, Op::Extract { value, .. } if self.known_wide_src(*value).is_some())
        {
            return self.emit_op_wq(vid, vd);
        }
        let (w, _, four) = self.qinfo(vid)?;
        // the result type is `Qn<.., w>`; `ext` is the width part of `ops::fit` (the two-state reading is `setq`'s)
        let to_w = |e: String, from: u32| -> String {
            if from == w {
                e
            } else {
                format!("{e}.ext{}()", targs(w))
            }
        };
        match &vd.op {
            Op::Const(Const::Bits(b)) => {
                let u: &[u64] = if four { &b.unknown } else { &[] };
                let e = qlit(w, &b.value, u);
                self.setq(vid, &e)?;
            }
            Op::Un(op, a) => {
                let (wa, _, _) = self.qinfo(*a)?;
                let x = self.qx(*a)?;
                use carc_ir::UnOp::*;
                let one_bit = wa == 1 && q1_bitwise();
                let (e, from) = match op {
                    // `!a` of one bit is `~a` (LRM 11.4.7: the same table; a Z reads X in both): the plane-closed form
                    LogNot if one_bit => (format!("{x}.not()"), 1),
                    Neg => (format!("{x}.neg()"), wa),
                    Not => (format!("{x}.not()"), wa),
                    RedAnd => (format!("{x}.red_and()"), 1),
                    RedOr => (format!("{x}.red_or()"), 1),
                    RedXor => (format!("{x}.red_xor()"), 1),
                    RedNand => (format!("{x}.red_and().not()"), 1),
                    RedNor => (format!("{x}.red_or().not()"), 1),
                    RedXnor => (format!("{x}.red_xor().not()"), 1),
                    LogNot => (format!("{x}.log_not()"), 1),
                };
                self.setq(vid, &to_w(e, from))?;
            }
            Op::Bin(op, a, b) => {
                let (wa, sa, _) = self.qinfo(*a)?;
                let (wb, sb, _) = self.qinfo(*b)?;
                let signed = sa && sb;
                let name = format!("{op:?}");
                let m = wa.max(wb);
                let e = match name.as_str() {
                    // `a && b`, `a || b` of two one-bit operands are `a & b`, `a | b` (11.4.7, 11.4.8: operand truth is the bit,
                    // the tables agree for 0, 1, X and Z read as X); `a == b` / `a != b` of two bits are `~^` / `^` (11.4.5: X when
                    // either bit is unknown). The bitwise forms are the plane-closed ones: branch-free, no call.
                    "LogAnd" | "LogOr" | "Eq" | "Ne" if wa == 1 && wb == 1 && q1_bitwise() => {
                        let (x, y) = (self.qx(*a)?, self.qx(*b)?);
                        let f = match name.as_str() {
                            "LogAnd" => "and",
                            "LogOr" => "or",
                            "Eq" => "xnor",
                            _ => "xor",
                        };
                        to_w(format!("{x}.{f}({y})"), 1)
                    }
                    "Add" | "Sub" | "Mul" | "Div" | "Mod" | "And" | "Or" | "Xor" | "Xnor"
                    | "Eq" | "Ne" | "CaseEq" | "CaseNe" | "WildEq" | "WildNe" | "Lt" | "Le"
                    | "Gt" | "Ge" => {
                        let (x, y) = (self.qext(*a, m, signed)?, self.qext(*b, m, signed)?);
                        let (f, from) = match name.as_str() {
                            "Add" => ("add", m),
                            "Sub" => ("sub", m),
                            "Mul" => ("mul", m),
                            "Div" => ("div", m),
                            "Mod" => ("rem", m),
                            "And" => ("and", m),
                            "Or" => ("or", m),
                            "Xor" => ("xor", m),
                            "Xnor" => ("xnor", m),
                            "Eq" => ("eq", 1),
                            "Ne" => ("ne", 1),
                            "CaseEq" => ("case_eq", 1),
                            "CaseNe" => ("case_ne", 1),
                            "WildEq" => ("wild_eq", 1),
                            "WildNe" => ("wild_ne", 1),
                            "Lt" => (if signed { "lt_s" } else { "lt" }, 1),
                            "Le" => (if signed { "le_s" } else { "le" }, 1),
                            "Gt" => (if signed { "gt_s" } else { "gt" }, 1),
                            _ => (if signed { "ge_s" } else { "ge" }, 1),
                        };
                        // (division and modulus take the signedness of the operation)
                        let sg = if matches!(f, "div" | "rem") {
                            format!(", {signed}")
                        } else {
                            String::new()
                        };
                        to_w(format!("{x}.{f}({y}{sg})"), from)
                    }
                    "Shl" | "Shr" | "AShr" => {
                        let (x, y) = (self.qx(*a)?, self.qx(*b)?);
                        let f = match name.as_str() {
                            "Shl" => "shl",
                            "Shr" => "shr",
                            _ if sa => "shrs",
                            _ => "shr",
                        };
                        to_w(format!("{x}.{f}({y})"), wa)
                    }
                    "LogAnd" | "LogOr" | "LogImpl" | "LogEquiv" => {
                        let (x, y) = (self.qx(*a)?, self.qx(*b)?);
                        let f = match name.as_str() {
                            "LogAnd" => "log_and",
                            "LogOr" => "log_or",
                            "LogImpl" => "log_impl",
                            _ => "log_equiv",
                        };
                        to_w(format!("{x}.{f}({y})"), 1)
                    }
                    // power: no plane formula, `ops::bin` on the vectors
                    _ => format!(
                        "{}::{}::<{}, {wb}, {}, {w}>(Bop::{op:?}, {}, {sa}, {}, {sb}, {four})",
                        qpath(wa),
                        bin_bv_fn(),
                        plane_ty(wb),
                        plane_ty(w),
                        self.qx(*a)?,
                        self.qx(*b)?
                    ),
                };
                self.setq(vid, &e)?;
            }
            Op::Concat(vs) => {
                let mut tot = 0u32;
                for v in vs {
                    tot += self.qinfo(*v)?.0;
                }
                if tot == 0 || tot > qmax() {
                    return unsup("concatenation wider than the typed limit");
                }
                // the first part is the most significant
                let mut e = format!("{}::zero()", qpath(tot));
                let mut at = 0u32;
                for v in vs.iter().rev() {
                    e = format!("{e}.put({}, {at})", self.qx(*v)?);
                    at += self.qinfo(*v)?.0;
                }
                self.setq(vid, &to_w(e, tot))?;
            }
            Op::Replicate(a, n) => {
                let wa = self.qinfo(*a)?.0;
                if wa * *n > qmax() {
                    return unsup("replication wider than the typed limit");
                }
                let tot = wa * *n;
                let e = format!("{}::rep({}, {n})", qpath(tot), self.qx(*a)?);
                self.setq(vid, &to_w(e, tot))?;
            }
            Op::Extract { value, lsb, width } if self.known_wide_src(*value).is_some() => {
                // A bit or part of a wide four-state value that is a two-state wide value held as
                // four-state (`known_wide_src`): selected from the two-state limbs; a select not
                // inside the value reads X (the unknown plane all ones).
                let a = self.known_wide_src(*value).unwrap_or(*value);
                let (wv, _) = self.vwd(a)?;
                let wfull = self
                    .d
                    .types
                    .bits_info(self.body.values[*value].ty)
                    .map_or(wv, |i| i.width);
                if *width > 128 || w != *width {
                    return unsup("wide select of a wide four-state value");
                }
                let off = self.index_of(*lsb)?;
                let rw = wv.max(129);
                let xs = format!("{}::all_x()", qpath(w));
                let pick = |l: &str| {
                    format!(
                        "{}::known_from_u128(w_get(&{}, {rw}, {l}, {width}))",
                        qpath(w),
                        self.vn(a)
                    )
                };
                let e = match off {
                    Off::Const(l) if l >= 0 && l + i64::from(*width) <= i64::from(wfull) => {
                        pick(&format!("{l}i64"))
                    }
                    Off::Never | Off::Const(_) => xs,
                    Off::Dyn(x) => format!(
                        "(match {x} {{ Some(lb) if lb >= 0 && lb + {width}i64 <= {wfull}i64 => {}, _ => {xs} }})",
                        pick("lb")
                    ),
                };
                self.setq(vid, &e)?;
            }
            Op::Extract { value, lsb, width } => {
                let x = self.qx(*value)?;
                let e = match self.index_of(*lsb)? {
                    Off::Const(c) => format!("{x}.sel{}({c}i64)", targs(*width)),
                    Off::Never => format!("{}::all_x()", qpath(*width)),
                    Off::Dyn(i) => format!("{x}.extract{}({i})", targs(*width)),
                };
                self.setq(vid, &to_w(e, *width))?;
            }
            Op::ZExt(a) | Op::Trunc(a) | Op::Cast(a) => {
                let wa = self.qinfo(*a)?.0;
                let e = self.qx(*a)?;
                self.setq(vid, &to_w(e, wa))?;
            }
            Op::SExt(a) => {
                let e = format!("{}.sext{}()", self.qx(*a)?, targs(w));
                self.setq(vid, &e)?;
            }
            Op::Mux(c, a, b) => {
                let wc = self.qinfo(*c)?.0;
                let e = format!(
                    "{}::mux::<{}, {wc}>({}, {}, {})",
                    qpath(w),
                    plane_ty(wc),
                    self.qx(*c)?,
                    self.qext(*a, w, false)?,
                    self.qext(*b, w, false)?
                );
                self.setq(vid, &e)?;
            }
            Op::SysCall(
                f @ (carc_ir::SysFn::CountOnes
                | carc_ir::SysFn::OneHot
                | carc_ir::SysFn::OneHot0
                | carc_ir::SysFn::IsUnknown),
                args,
            ) if matches!(args.as_slice(), [carc_ir::Arg::Val(_)]) && !four => {
                // only the bits that are 1 count: X is (v0, u1) and Z is (v1, u1) (LRM 20.9)
                let carc_ir::Arg::Val(a) = &args[0] else {
                    return unsup("system function without a value argument");
                };
                let x = self.qx(*a)?;
                let e = match f {
                    carc_ir::SysFn::IsUnknown => format!("u128::from({x}.has_unknown())"),
                    carc_ir::SysFn::CountOnes => format!("u128::from({x}.ones())"),
                    carc_ir::SysFn::OneHot => format!("u128::from({x}.ones() == 1)"),
                    _ => format!("u128::from({x}.ones() <= 1)"),
                };
                self.setq(vid, &format!("{}::known({e} as {})", qpath(w), plane_ty(w)))?;
            }
            Op::Inside(a, items) if std::env::var_os("CARC_NO_QINSIDE").is_none() => {
                // `a inside {..}` is the four-state OR of `a ==? item` and, for a range, of `a >= lo && a <= hi`
                // (LRM 11.4.13): 1 when any item surely matches, else X when one is unknown, else 0
                let (wa, sa, _) = self.qinfo(*a)?;
                let mut acc: Option<String> = None;
                for it in items {
                    let term = match it {
                        carc_ir::InsideItem::Value(y) => {
                            let (wy, sy, _) = self.qinfo(*y)?;
                            let (signed, m) = (sa && sy, wa.max(wy));
                            format!(
                                "{}.wild_eq({})",
                                self.qext(*a, m, signed)?,
                                self.qext(*y, m, signed)?
                            )
                        }
                        carc_ir::InsideItem::Range(lo, hi) => {
                            let (wl, sl, _) = self.qinfo(*lo)?;
                            let (wh, sh, _) = self.qinfo(*hi)?;
                            let signed = sa && sl;
                            let (ml, mh) = (wa.max(wl), wa.max(wh));
                            let (ge, le) = if signed {
                                ("ge_s", "le_s")
                            } else {
                                ("ge", "le")
                            };
                            let _ = sh;
                            format!(
                                "{}.{ge}({}).log_and({}.{le}({}))",
                                self.qext(*a, ml, signed)?,
                                self.qext(*lo, ml, signed)?,
                                self.qext(*a, mh, signed)?,
                                self.qext(*hi, mh, signed)?
                            )
                        }
                    };
                    acc = Some(match acc {
                        None => term,
                        Some(p) => format!("{p}.log_or({term})"),
                    });
                }
                let e = acc.unwrap_or_else(|| format!("{}::known(0u8)", qpath(1)));
                self.setq(vid, &to_w(e, 1))?;
            }
            other => return unsup(format!("op {other:?} on four-state values")),
        }
        Ok(())
    }

    /// Store the `BitVec` expression `e` as the value of `vid`, in the representation of its type: a
    /// `BitVec` (wide four-state), a `Qn`, or the value plane of a two-state result.
    pub(super) fn setbv(&mut self, vid: ValueId, e: &str) -> Res<()> {
        let (w, _, four) = self.binfo(vid)?;
        if self.is_wq(vid) {
            if self.multi {
                let _ = writeln!(self.out, "{} = {e};", self.vn(vid));
            } else {
                let _ = writeln!(self.out, "let {} = {e};", self.vn(vid));
            }
            return Ok(());
        }
        if w > 128 && !four {
            let k = kw(w);
            self.set(
                vid,
                &format!("carcilator_rt::native::quad::bv_arr::<{k}>(&{e})"),
            );
            return Ok(());
        }
        self.setq(vid, &format!("{}::from_bv(&{e})", qpath(w)))
    }

    /// The operations of a body with a four-state value wider than [`QMAX`] bits (or a value wider than
    /// that next to a `Qn`): `BitVec` values and the `ops::*` calls the event-driven emitter uses (values wider than [`QMAX`]).
    pub(super) fn emit_op_wq(&mut self, vid: ValueId, vd: &ValueDef) -> Res<()> {
        let (w, _, four) = self.binfo(vid)?;
        match &vd.op {
            Op::Const(Const::Bits(b)) => {
                let k = kw(w) as usize;
                let limbs = |x: &[u64]| {
                    (0..k)
                        .map(|i| format!("{:#x}u64", x.get(i).copied().unwrap_or(0)))
                        .collect::<Vec<_>>()
                        .join(", ")
                };
                let unk = if four { limbs(&b.unknown) } else { limbs(&[]) };
                let e = format!("BitVec::from_planes({w}, &[{}], &[{unk}])", limbs(&b.value));
                self.setbv(vid, &e)?;
            }
            Op::Un(op, a) => {
                let e = format!("ops::un(Uop::{op:?}, &{}, {w}, {four})", self.bvx(*a)?);
                self.setbv(vid, &e)?;
            }
            Op::Bin(op, a, b) => {
                let (_, sa, _) = self.binfo(*a)?;
                let (_, sb, _) = self.binfo(*b)?;
                let e = format!(
                    "ops::bin(Bop::{op:?}, &{}, {sa}, &{}, {sb}, {w}, {four})",
                    self.bvx(*a)?,
                    self.bvx(*b)?
                );
                self.setbv(vid, &e)?;
            }
            Op::Concat(vs) => {
                let mut parts = Vec::new();
                for v in vs {
                    parts.push(format!("&{}", self.bvx(*v)?));
                }
                let e = format!("ops::concat(&[{}], {w}, {four})", parts.join(", "));
                self.setbv(vid, &e)?;
            }
            Op::Replicate(a, n) => {
                let e = format!("ops::replicate(&{}, {n}, {w}, {four})", self.bvx(*a)?);
                self.setbv(vid, &e)?;
            }
            Op::Extract { value, lsb, width } if self.wsel.contains_key(value) => {
                // the select of a wide two-plane place, read here: only the limbs it covers become a `BitVec`
                let p = self.wsel[value].clone();
                let mut l = self.resolve_rd(&p)?;
                let idx = if self.is_q(*lsb) {
                    let (_, sl, _) = self.qinfo(*lsb)?;
                    Off::Dyn(format!("{}.index({sl})", self.vn(*lsb)))
                } else {
                    self.index_of(*lsb)?
                };
                l.off = l.off.add(idx);
                l.w = *width;
                if self.is_q(vid)
                    && *width <= qmax()
                    && std::env::var_os("CARC_NO_QPLANES").is_none()
                {
                    // a Qn of at most 1024 bits: the limbs the select covers are read from the planes in place,
                    // no `BitVec` (a heap allocation and a conversion back)
                    let e = self.place_q(&l, w, four)?;
                    return self.setq(vid, &e);
                }
                let e = self.place_wbv(&l, w, four)?;
                self.setbv(vid, &e)?;
            }
            Op::Extract { value, lsb, width } => {
                let idx = if self.is_q(*lsb) {
                    let (_, sl, _) = self.qinfo(*lsb)?;
                    format!("{}.index({sl})", self.vn(*lsb))
                } else if self.is_wq(*lsb) || self.wider_than_q(*lsb) {
                    return unsup("select at an index wider than 128 bits");
                } else {
                    Self::off_opt(&self.index_of(*lsb)?).unwrap_or_else(|| "None".into())
                };
                let e = format!(
                    "ops::extract(&{}, {idx}, {width}, {w}, {four})",
                    self.bvx(*value)?
                );
                self.setbv(vid, &e)?;
            }
            Op::ZExt(a) | Op::Trunc(a) | Op::Cast(a) => {
                let e = format!("ops::fit({}.clone(), {w}, {four})", self.bvx(*a)?);
                self.setbv(vid, &e)?;
            }
            Op::SExt(a) => {
                let e = format!("ops::sext(&{}, {w}, {four})", self.bvx(*a)?);
                self.setbv(vid, &e)?;
            }
            Op::Mux(c, a, b) => {
                let e = format!(
                    "ops::mux(&{}, &{}, &{}, {w}, {four})",
                    self.bvx(*c)?,
                    self.bvx(*a)?,
                    self.bvx(*b)?
                );
                self.setbv(vid, &e)?;
            }
            other => return unsup(format!("op {other:?} on wide four-state values")),
        }
        Ok(())
    }

    /// The `Qn` expression of the `width` bits at `lsb` of the wide two-plane place `value` (a read recorded in
    /// `wsel`), read from the limbs in place; `None` when the place is not a variable of the top struct.
    fn wsel_in_place(&mut self, value: ValueId, lsb: ValueId, width: u32) -> Res<Option<String>> {
        let p = self.wsel[&value].clone();
        let mut l = self.resolve(&p)?;
        let Root::QF(pre, v, o) = &l.root else {
            return Ok(None);
        };
        let (pre, v, o) = (pre.clone(), *v, *o);
        if l.root_w <= MAX_QUAD {
            return Ok(None);
        }
        let idx = if self.is_q(lsb) {
            let (_, sl, _) = self.qinfo(lsb)?;
            Off::Dyn(format!("{}.index({sl})", self.vn(lsb)))
        } else {
            self.index_of(lsb)?
        };
        l.off = l.off.add(idx);
        l.w = width;
        self.rd.push((pre.clone(), v, o));
        // a wide variable of the top struct is two planes (`qv<N>`, `qx<N>`, lane v8-xslow): read them in place, as
        // `place_wbv` does; the packed name `{pre}.v{v}` would be rewritten into a packed copy of the whole variable
        // in front of the select (`CARC_NO_QPLANES=1` keeps that form)
        Ok(Some(if std::env::var_os("CARC_NO_QPLANES").is_none() {
            qfield::read_planes(&pre, v, l.root_w, &l.off, l.w)
        } else {
            qfield::read_limbs(&format!("{pre}.v{v}"), l.root_w, &l.off, l.w)
        }))
    }

    /// `BitVec` expression of the bits a place of a wide two-plane variable selects, fitted to
    /// `w`/`four` (an out-of-range select reads X of a four-state type, 0 of a two-state one).
    pub(super) fn place_wbv(&mut self, l: &Loc, w: u32, four: bool) -> Res<String> {
        if let Root::Arr(pre, v, o, lin) = &l.root {
            return self.place_wbv_arr(l, (pre, *v, *o, lin), w, four);
        }
        if let Root::WLocal(n) = &l.root {
            return Ok(self.wql_bv(l, n, w, four));
        }
        if let Root::QLElem(name, lin, qw) = &l.root {
            if *qw <= MAX_QUAD {
                return unsup("four-state element of a local array read as a wide value");
            }
            return Ok(self.wbv_elem(l, name, *qw, lin, w, four));
        }
        let Root::QF(pre, v, o) = &l.root else {
            return unsup("not a wide two-plane variable");
        };
        self.rd.push((pre.clone(), *v, *o));
        let (qw, k) = (l.root_w, kw(l.root_w));
        let unk = if four {
            format!("BitVec::all_x({})", l.w)
        } else {
            format!("BitVec::zero({})", l.w)
        };
        let f = format!("{pre}.v{v}");
        let planes = std::env::var_os("CARC_NO_QPLANES").is_none();
        let (pv, px) = (format!("{pre}.qv{v}"), format!("{pre}.qx{v}"));
        let whole = if planes {
            format!("carcilator_rt::native::quad::bvq_wide_pl({qw}, &{pv}, &{px})")
        } else {
            format!("carcilator_rt::native::quad::bvq_wide({qw}, &{f})")
        };
        let sel = |lb: &str| {
            if planes {
                format!(
                    "carcilator_rt::native::quad::qsel_wide_pl(&{pv}, &{px}, {qw}, {lb}, {})",
                    l.w
                )
            } else {
                format!(
                    "carcilator_rt::native::quad::qsel_wide(&{f}, {qw}, {lb}, {})",
                    l.w
                )
            }
        };
        let _ = k;
        let e = match &l.off {
            Off::Never => unk,
            Off::Const(0) if l.w == qw => whole,
            Off::Const(o) => sel(&format!("{o}i64")),
            Off::Dyn(e) => format!("(match {e} {{ Some(lb) => {}, None => {unk} }})", sel("lb")),
        };
        Ok(if l.w == w {
            e
        } else {
            format!("ops::fit({e}, {w}, {four})")
        })
    }

    /// [`Fast::place_wbv`] of an element of an array of wide two-plane elements (`[u64; 2K]`): an element position
    /// outside the array reads X (LRM 7.4.6), as a select outside the element does.
    fn place_wbv_arr(
        &mut self,
        l: &Loc,
        (pre, v, o, lin): (&str, usize, DefId, &Off),
        w: u32,
        four: bool,
    ) -> Res<String> {
        let Some(qw) = quad_arr(self.d, o, VarId::new(v)).filter(|qw| *qw > MAX_QUAD) else {
            return unsup("not an array of wide two-plane elements");
        };
        self.rd.push((pre.to_string(), v, o));
        Ok(self.wbv_elem(l, &format!("{pre}.v{v}"), qw, lin, w, four))
    }

    /// The `BitVec` of the bits `l.off`, `l.w` of the element at `lin` of the array of wide two-plane elements `arr`
    /// (`[u64; 2K]` each), fitted to `w`/`four`; a position outside the array reads X (LRM 7.4.6).
    fn wbv_elem(&self, l: &Loc, arr: &str, qw: u32, lin: &Off, w: u32, four: bool) -> String {
        let unk = if four {
            format!("BitVec::all_x({})", l.w)
        } else {
            format!("BitVec::zero({})", l.w)
        };
        let elem_unk = format!("BitVec::all_x({qw})");
        let at = |el: &str| -> String {
            let whole = format!("carcilator_rt::native::quad::bvq_wide({qw}, &{el})");
            let sel = |lb: &str| {
                format!(
                    "carcilator_rt::native::quad::qsel_wide(&{el}, {qw}, {lb}, {})",
                    l.w
                )
            };
            match &l.off {
                Off::Never => unk.clone(),
                Off::Const(0) if l.w == qw => whole,
                Off::Const(o) => sel(&format!("{o}i64")),
                Off::Dyn(e) => {
                    format!("(match {e} {{ Some(lb) => {}, None => {unk} }})", sel("lb"))
                }
            }
        };
        let e = match lin {
            Off::Never => {
                if l.w == qw && matches!(l.off, Off::Const(0)) {
                    elem_unk
                } else {
                    unk.clone()
                }
            }
            Off::Const(p) => at(&format!("{arr}[{p}usize]")),
            Off::Dyn(pe) => format!(
                "(match {pe} {{ Some(p) => {}, None => {} }})",
                at(&format!("{arr}[p as usize]")),
                // an element position outside the array: the select of X
                if matches!(l.off, Off::Const(0)) && l.w == qw {
                    elem_unk
                } else {
                    unk.clone()
                }
            ),
        };
        if l.w == w {
            e
        } else {
            format!("ops::fit({e}, {w}, {four})")
        }
    }

    /// A read of a value held as a `BitVec`, a `Qn` taken from a two-plane variable, or a two-state value
    /// wider than 128 bits taken from one.
    pub(super) fn read_wq(&mut self, vid: ValueId, p: &Place) -> Res<()> {
        let (w, _, four) = self.binfo(vid)?;
        let l = self.resolve_rd(p)?;
        let typed_root = match &l.root {
            Root::QF(..) => true,
            Root::Arr(_, v, o, _) => {
                quad_arr(self.d, *o, VarId::new(*v)).is_some_and(|qw| qw <= qmax())
            }
            Root::QLElem(_, _, qw) => *qw <= qmax(),
            _ => false,
        };
        if typed_root && w <= qmax() && l.w <= qmax() {
            // the planes are read from the field in place (`from_field`, `qsel`), no `BitVec`
            let e = self.place_q(&l, w, four)?;
            return self.setq(vid, &e);
        }
        if let Root::QF(pre, v, o) = &l.root
            && l.root_w > qmax()
            && matches!(l.off, Off::Const(0))
            && l.w == l.root_w
            && !xfast()
            && std::env::var_os("CARC_NO_LAZY_WQ").is_none()
            && self.lazy_consumers_ok(vid, *v, l.root_w)?
        {
            // every use selects a constant part of the field or copies it: no `BitVec` (a
            // heap allocation and a conversion of both planes per read)
            self.rd.push((pre.clone(), *v, *o));
            self.lazy_wq.insert(vid, (format!("{pre}.v{v}"), l.root_w));
            return Ok(());
        }
        let e = self.place_wbv(&l, w, four)?;
        self.setbv(vid, &e)
    }

    /// A select of a read that `plan_qsel` left unmaterialised: of the whole split variable (read from its planes
    /// in place), or of such a select (one nested select, `qsel2_pl`).
    fn emit_qsel(&mut self, vid: ValueId, value: ValueId, lsb: ValueId, width: u32) -> Res<()> {
        let (w, _, _) = self.qinfo(vid)?;
        let off = self.index_of(lsb)?;
        let to_w = |e: String| {
            if w == width {
                e
            } else {
                format!("{e}.ext{}()", targs(w))
            }
        };
        if let Some((pre, v, _, qw)) = self.qsel.get(&value).cloned() {
            if self.qsel_mid.contains(&vid) {
                self.qsel1.insert(vid, (pre, v, qw, width, off));
                return Ok(());
            }
            let e = qfield::read_planes(&pre, v, qw, &off, width);
            return self.setq(vid, &to_w(e));
        }
        let Some((pre, v, qw, w1, off1)) = self.qsel1.get(&value).cloned() else {
            return unsup("select of an unmaterialised read");
        };
        let (Some(o1), Some(o2)) = (Self::off_opt(&off1), Self::off_opt(&off)) else {
            return self.setq(vid, &to_w(format!("{}::all_x()", qpath(width))));
        };
        let e = format!(
            "(match ({o1}, {o2}) {{ (Some(a), Some(b)) => carcilator_rt::native::qp::qsel2_pl::<{}, {}, {w1}, {width}>(&{pre}.qv{v}, &{pre}.qx{v}, {qw}, a, b), _ => {}::all_x() }})",
            plane_ty(w1),
            plane_ty(width),
            qpath(width)
        );
        self.setq(vid, &to_w(e))
    }

    /// May the whole read `vid` of the wide two-plane variable `v` (width `qw`) stay unmaterialised?
    /// The unit must not write `v`, and every use must be a constant select of at most 128 bits
    /// with a four-state result, or a whole store into a two-plane variable of the same width.
    fn lazy_consumers_ok(&mut self, vid: ValueId, v: usize, qw: u32) -> Res<bool> {
        let body = self.body;
        let mut any_use = false;
        for (id, vd) in body.values.iter_enumerated() {
            if let Op::Write { place, .. } = &vd.op {
                let mut stack = vec![place];
                while let Some(p) = stack.pop() {
                    if let Place::Concat(ps) = p {
                        stack.extend(ps.iter());
                    } else if matches!(p.root(), Some(Place::Var(x)) if x.index() == v) {
                        return Ok(false);
                    }
                }
            }
            let mut uses = false;
            vd.op.operands(&mut |u| uses |= u == vid);
            if !uses {
                continue;
            }
            any_use = true;
            match &vd.op {
                Op::Extract { value, lsb, width } if *value == vid && *lsb != vid => {
                    if *width == 0 || *width > qmax() || !self.is_q(id) {
                        return Ok(false);
                    }
                    match self.index_of(*lsb) {
                        Ok(Off::Const(c)) if c >= 0 => {}
                        _ => return Ok(false),
                    }
                }
                Op::Write { place, value, kind }
                    if *value == vid
                        && !matches!(place, Place::Concat(_))
                        && matches!(
                            kind,
                            WriteKind::Blocking | WriteKind::NonBlocking { delay: None }
                        ) =>
                {
                    match self.resolve(place) {
                        Ok(l)
                            if matches!(l.root, Root::QF(..))
                                && l.root_w == qw
                                && matches!(l.off, Off::Const(0))
                                && l.w == qw => {}
                        _ => return Ok(false),
                    }
                }
                _ => return Ok(false),
            }
        }
        Ok(any_use)
    }

    /// Statement storing the whole wide two-plane field `src` (same width) into the two-plane
    /// variable `l`: both planes are copied limb for limb.
    pub(super) fn store_qf_copy(&mut self, l: &Loc, src: &str, nba: bool) -> Res<String> {
        let Root::QF(pre, v, o) = &l.root else {
            return unsup("not a two-plane variable");
        };
        if self.proc.is_some()
            || (nba && self.fsig.is_some())
            || self.direct.iter().any(|(p, i, _)| p == pre && i == v)
            || self.sunk.contains(&(pre.clone(), *v))
        {
            return unsup("four-state variable stored by a process, function or direct unit");
        }
        let nba = nba && !self.qin.contains(&(pre.clone(), *v));
        // (a target with a private shadow, `qloc`, is stored in place as far as the schedule is concerned)
        let wnba = nba && !self.qloc.contains(&(pre.clone(), *v));
        self.wr.push((pre.clone(), *v, *o, wnba, self.multi));
        if !nba {
            // the planes of the variable: the packed source is split
            let sync = crate::fast::xb_sync(pre, *v, l.root_w);
            return Ok(format!(
                "{{ let t = &{src}; carcilator_rt::native::quad::qunpack(t, &mut {pre}.qv{v}, &mut {pre}.qx{v}); {sync} }}\n"
            ));
        }
        let x = self.root_expr(&l.root, nba);
        Ok(format!("{x}.copy_from_slice(&{src});\n"))
    }

    /// `Qn` expression (of `w` bits) of the bits a location of typed root selects; an out-of-range select reads
    /// X (a two-state reading, `setq`, turns the X into 0).
    pub(super) fn cell_q(&self, l: &Loc, w: u32, _four: bool) -> Res<String> {
        let Root::Cell(c) = &l.root else {
            return unsup("not a cell");
        };
        let lw = l.w;
        let sel = match &l.off {
            Off::Never => format!("{}::all_x()", qpath(lw)),
            Off::Const(0) if lw == l.root_w => c.clone(),
            Off::Const(o) => format!("{c}.sel{}({o}i64)", targs(lw)),
            Off::Dyn(e) => format!("{c}.extract{}({e})", targs(lw)),
        };
        Ok(if lw == w {
            sel
        } else {
            format!("{sel}.ext{}()", targs(w))
        })
    }

    /// A read of a four-state value.
    pub(super) fn read_q(&mut self, vid: ValueId, p: &Place) -> Res<()> {
        let (w, _, four) = self.qinfo(vid)?;
        let l = self.resolve_rd(p)?;
        // a whole wide local that the body never writes: the value is the local itself, not a 400-byte copy of it (a keccak
        // state read once per bit select; `CARC_NO_QBOX=1` copies as before; lane v9-otfast)
        if four
            && w > 128
            && let Place::Local(id) = p
            && let Root::QL(n) = &l.root
            && matches!(l.off, Off::Const(0))
            && l.w == l.root_w
            && l.w == w
            && std::env::var_os("CARC_NO_QBOX").is_none()
            && !self.local_written(*id)
        {
            self.alias.insert(vid, n.clone());
            return Ok(());
        }
        let e = self.place_q(&l, w, four)?;
        self.setq(vid, &e)
    }

    /// Does any operation of the body write (or pass as an argument) the local `l`? Computed once for all locals.
    fn local_written(&mut self, l: carc_ir::LocalId) -> bool {
        if self.locals_written.is_none() {
            let mut set: std::collections::HashSet<carc_ir::LocalId> = Default::default();
            for vd in self.body.values.iter() {
                if matches!(vd.op, Op::Read(_)) {
                    continue;
                }
                op_places(&vd.op, &mut |p| {
                    place_locals(p, &mut |x| {
                        set.insert(x);
                    })
                });
            }
            self.locals_written = Some(set);
        }
        self.locals_written.as_ref().is_some_and(|s| s.contains(&l))
    }

    /// `Qn` expression of the `lw` bits `[off +: lw]` of the two-plane field `f` (a place expression: `s.v5`,
    /// `s.v5[p]`) of logical width `rw`, read from the limbs in place: no value of the whole field is made.
    fn field_sel(&self, f: &str, rw: u32, off: &Off, lw: u32) -> String {
        qfield::read_limbs(f, rw, off, lw)
    }

    /// The element of the two-plane array `arr` (a place expression of `[T; N]`: `s.v5`, `l3`) of logical element width
    /// `qw` at the linear position `lin`: for `qw <= MAX_QUAD` the `Qn` of the whole packed element (the caller selects
    /// the bits `l.off`, `l.w` with `cell_q`), else the `Qn` of just the selected bits read from the limbs in place.
    /// A position that is unknown or outside the array reads X (LRM 7.4.6).
    fn elem_q(&self, arr: &str, qw: u32, lin: &Off, l: &Loc, _w: u32) -> Res<String> {
        if qw <= MAX_QUAD {
            let elem = |p: &str| qfield::read_packed(&format!("{arr}[{p}]"), qw);
            return Ok(match lin {
                Off::Never => format!("{}::all_x()", qpath(qw)),
                Off::Const(p) => elem(&format!("{p}usize")),
                Off::Dyn(e) => format!(
                    "(match {e} {{ Some(p) => {}, None => {}::all_x() }})",
                    elem("p as usize"),
                    qpath(qw)
                ),
            });
        }
        // wide elements `[u64; 2K]`: the select reads the limbs of the element in place (an element wider than the
        // typed limit too; `CARC_NO_WIDE_ARR_SEL=1` refuses it as before)
        if qw > qmax() && std::env::var_os("CARC_NO_WIDE_ARR_SEL").is_some() {
            return unsup("element of an array wider than the typed limit");
        }
        Ok(match lin {
            Off::Never => format!("{}::all_x()", qpath(l.w)),
            Off::Const(p) => self.field_sel(&format!("{arr}[{p}usize]"), qw, &l.off, l.w),
            Off::Dyn(pe) => format!(
                "(match {pe} {{ Some(p) => {}, None => {}::all_x() }})",
                self.field_sel(&format!("{arr}[p as usize]"), qw, &l.off, l.w),
                qpath(l.w)
            ),
        })
    }

    /// `Qn` expression of the bits a place of a kernel cell, a four-state local or a native two-plane variable
    /// selects, of `w` bits (see [`Fast::cell_q`]; a variable read is recorded).
    pub(super) fn place_q(&mut self, l: &Loc, w: u32, four: bool) -> Res<String> {
        if l.w > qmax() || w > qmax() {
            return unsup("four-state read wider than the typed limit");
        }
        let rooted = |me: &Self, base: String, rw: u32| -> Res<String> {
            let cl = Loc {
                root: Root::Cell(base),
                root_w: rw,
                off: l.off.clone(),
                w: l.w,
                pty: l.pty,
            };
            me.cell_q(&cl, w, four)
        };
        let ext = |e: String| {
            if l.w == w {
                e
            } else {
                format!("{e}.ext{}()", targs(w))
            }
        };
        match &l.root {
            Root::Cell(_) => self.cell_q(l, w, four),
            Root::QL(n) => rooted(self, n.clone(), l.root_w),
            Root::QF(pre, v, o) => {
                self.rd.push((pre.clone(), *v, *o));
                if l.root_w <= MAX_QUAD {
                    // the planes are two fields (`qv<N>`, `qx<N>`): read in place, no packing
                    let base = qfield::read_split(pre, *v, l.root_w);
                    rooted(self, base, l.root_w)
                } else {
                    if std::env::var_os("CARC_NO_QPLANES").is_none() {
                        // a split wide variable: the select reads the limbs it covers from the planes in place
                        return Ok(ext(qfield::read_planes(pre, *v, l.root_w, &l.off, l.w)));
                    }
                    // a wide variable: the generic text packs the planes (`qsplit.rs`) for the limb selects
                    let f = format!("{pre}.v{v}");
                    Ok(ext(self.field_sel(&f, l.root_w, &l.off, l.w)))
                }
            }
            Root::Arr(pre, v, o, lin) if quad_arr(self.d, *o, VarId::new(*v)).is_some() => {
                // an element of a two-plane array: an unknown element position (or one outside
                // the array) reads X (LRM 7.4.6)
                self.rd.push((pre.clone(), *v, *o));
                let qw = quad_arr(self.d, *o, VarId::new(*v)).unwrap_or(1);
                let arr = format!("{pre}.v{v}");
                let e = self.elem_q(&arr, qw, lin, l, w)?;
                if qw <= MAX_QUAD {
                    rooted(self, e, qw)
                } else {
                    Ok(ext(e))
                }
            }
            Root::WLocal(n) => Ok(format!(
                "{}::from_bv(&{})",
                qpath(w),
                self.wql_bv(l, n, w, four)
            )),
            Root::QLElem(name, lin, qw) => {
                // an element of a four-state local array: the same planes, read in place
                let e = self.elem_q(name, *qw, lin, l, w)?;
                if *qw <= MAX_QUAD {
                    rooted(self, e, *qw)
                } else {
                    Ok(ext(e))
                }
            }
            _ => unsup(
                "four-state read of a place that is not a kernel cell or a two-plane variable",
            ),
        }
    }

    /// Statement storing `value` into a four-state local `l` (a `Qn`): the whole local, or bits of it (a select
    /// outside the local, or at an unknown index, drops the write, LRM 11.5.1).
    pub(super) fn store_ql_src(&mut self, l: &Loc, value: &QSrc) -> Res<String> {
        let Root::QL(n) = &l.root else {
            return unsup("not a four-state local");
        };
        let (w, lw) = (l.root_w, l.w);
        if matches!(l.off, Off::Const(0)) && lw == w {
            return Ok(format!("{n} = {};\n", self.sq(value, w)?));
        }
        let q = self.sq(value, lw)?;
        Ok(match &l.off {
            Off::Never => String::new(),
            // a wide local is written in place: `set_slice` by value copies both planes (lane v9-otfast)
            Off::Const(c) if w > 128 => format!("{n}.set_slice_in({c}i64, {q});\n"),
            Off::Dyn(e) if w > 128 => {
                format!("if let Some(lb) = {e} {{ {n}.set_slice_in(lb, {q}); }}\n")
            }
            Off::Const(c) => format!("{n} = {n}.set_slice({c}i64, {q});\n"),
            Off::Dyn(e) => format!("if let Some(lb) = {e} {{ {n} = {n}.set_slice(lb, {q}); }}\n"),
        })
    }

    /// Statement storing the `Qn` expression `t` into the place `p` (copy-out of an output argument of a call).
    pub(super) fn store_q_place(&mut self, p: &Place, t: &str, wide: bool) -> Res<String> {
        let l = self.resolve(p)?;
        let src = if wide {
            QSrc::Bv(t.to_string())
        } else {
            QSrc::Q(t.to_string())
        };
        match &l.root {
            Root::WLocal(_) => self.store_wql_src(&l, &src),
            Root::QL(_) => self.store_ql_src(&l, &src),
            Root::QF(..) => self.store_qf_src(&l, &src, false),
            Root::QLElem(..) => self.store_qla_src(&l, &src),
            _ => unsup(
                "four-state output argument stored to a place that is not a variable or a local",
            ),
        }
    }

    /// Statement storing the value `value` into the whole native two-plane variable `l` (a
    /// blocking store, or a non-blocking one into the shadow `n<var>`). A two-state value enters as
    /// a known `Qn`; a value of another width is resized as the assignment does. Partial stores,
    /// stores of a unit that keeps the variable in a local (`direct`, `sunk`) and stores of
    /// dynamic processes or functions are refused (the unit then stays event-driven).
    pub(super) fn store_qf(&mut self, l: &Loc, value: ValueId, nba: bool) -> Res<String> {
        self.store_qf_src(l, &QSrc::Val(value), nba)
    }

    /// The `Qn` of a store source fitted to `w <= QMAX` bits.
    pub(super) fn sq(&self, s: &QSrc, w: u32) -> Res<String> {
        match s {
            QSrc::Val(v) => self.qx_fit(*v, w),
            QSrc::Bv(e) => Ok(format!("{}::from_bv(&ops::fit({e}, {w}, true))", qpath(w))),
            QSrc::Q(e) => Ok(format!("({e}).ext{}()", targs(w))),
        }
    }

    /// The `BitVec` of a store source.
    fn sbv(&self, s: &QSrc) -> Res<String> {
        match s {
            QSrc::Val(v) => self.bvx(*v),
            QSrc::Bv(e) => Ok(e.clone()),
            QSrc::Q(e) => Ok(format!("({e}).to_bv()")),
        }
    }

    /// A store of `value` into the places of an lvalue concatenation `{a, b} = value` when one of
    /// them is a two-plane variable: every part takes its bits of the value (the first part the
    /// most significant ones).
    pub(super) fn store_concat_q(
        &mut self,
        parts: &[Place],
        value: ValueId,
        nba: bool,
    ) -> Res<String> {
        let mut ls = Vec::new();
        for q in parts {
            if matches!(q, Place::Concat(_)) {
                return unsup("nested lvalue concatenation of four-state variables");
            }
            ls.push(self.resolve(q)?);
        }
        let vq = if self.is_q(value) {
            Some(self.qx(value)?)
        } else {
            None
        };
        let mut sh: u32 = ls.iter().map(|l| l.w).sum();
        let mut out = String::new();
        for l in &ls {
            sh -= l.w;
            let quad_arr_part = matches!(&l.root, Root::Arr(_, v, o, _)
                if quad_arr(self.d, *o, VarId::new(*v)).is_some());
            if !(matches!(l.root, Root::QF(..) | Root::QL(..) | Root::QLElem(..)) || quad_arr_part)
            {
                return unsup("lvalue concatenation of a two-plane variable and another place");
            }
            if matches!(l.root, Root::QL(..) | Root::QLElem(..)) && nba {
                return unsup("non-blocking write to a local");
            }
            let piece = match &vq {
                Some(q) if l.w <= qmax() => QSrc::Q(format!("{q}.sel{}({sh}i64)", targs(l.w))),
                _ => QSrc::Bv(format!(
                    "ops::extract(&{}, Some({sh}i64), {lw}, {lw}, true)",
                    self.bvx(value)?,
                    lw = l.w
                )),
            };
            out.push_str(&if matches!(l.root, Root::QL(..)) {
                self.store_ql_src(l, &piece)?
            } else if matches!(l.root, Root::QLElem(..)) {
                self.store_qla_src(l, &piece)?
            } else if quad_arr_part {
                self.store_qa_src(l, &piece, nba)?
            } else {
                self.store_qf_src(l, &piece, nba)?
            });
        }
        Ok(out)
    }

    /// `force place = value` / `release place` of a forced two-plane variable at a constant offset, in a static unit
    /// (see [`Fast::emit_force_static`]): a force sets the bits of the mask `fe` (logical width, both planes), puts the
    /// forced four-state value into `fv` (the field's layout), raises `fa` and stores like a blocking write (whose
    /// force fix puts the forced bits back); a release clears the mask bits and keeps the value (LRM 10.6.2). The
    /// unit has no fast body: the forced bits may be unknown whatever the inputs are.
    pub(super) fn emit_force_static_q(
        &mut self,
        l: &Loc,
        value: ValueId,
        kind: WriteKind,
    ) -> Res<()> {
        let Root::QF(pre, v, o) = &l.root else {
            return unsup("force of a variable that is not a two-plane field");
        };
        let (pre, v, o) = (pre.clone(), *v, *o);
        if !is_forced_native(o.index(), v) || self.sunk.contains(&(pre.clone(), v)) {
            return unsup("force of a native variable");
        }
        if xfast() {
            xbirth(|| "forces a two-plane variable".into());
            return Ok(());
        }
        if self.proc.is_some() || self.fsig.is_some() {
            return unsup("force in a dynamic process or a called function");
        }
        let (qw, w) = (l.root_w, l.w);
        let c = match l.off {
            Off::Never => return Ok(()),
            Off::Const(c) if c >= 0 && (c as u64) + u64::from(w) <= u64::from(qw) => c,
            _ => return unsup("force of a part select at a run-time offset"),
        };
        if w > 128 {
            return unsup("force of more than 128 bits in a static unit");
        }
        let release = kind == WriteKind::Release;
        let mut out = String::new();
        // the mask update: `set` ORs the bits of the part in, else clears them
        let mask_stmt = |set: bool| -> String {
            if qw <= 128 {
                let m = lit(mask_u128(!0, w) << c, qw);
                if set {
                    format!("{pre}.fe{v} |= {m};")
                } else {
                    format!(
                        "{pre}.fe{v} &= !{m}; {pre}.fa{v} = {pre}.fe{v} != {};",
                        lit(0, qw)
                    )
                }
            } else {
                let k = kw(qw);
                let mk = format!(
                    "let mut m = [0u64; {k}]; w_ins(&mut m, {qw}, {c}, {w}, &w_mask([!0u64; {}], {w}));",
                    kw(w)
                );
                if set {
                    format!("{{ {mk} for i in 0..{k} {{ {pre}.fe{v}[i] |= m[i]; }} }}")
                } else {
                    format!(
                        "{{ {mk} let mut any = false; for i in 0..{k} {{ {pre}.fe{v}[i] &= !m[i]; any |= {pre}.fe{v}[i] != 0; }} {pre}.fa{v} = any; }}"
                    )
                }
            }
        };
        if release {
            let _ = writeln!(out, "if {pre}.fa{v} {{ {} }}", mask_stmt(false));
        } else {
            let q = self.sq(&QSrc::Val(value), w)?;
            let fvx = format!("{pre}.fv{v}");
            let put = if qw <= MAX_QUAD {
                qfield::write_packed_bits(&fvx, qw, &format!("{c}i64"), &q)
            } else {
                qfield::write_limbs_bits(&fvx, qw, &format!("{c}i64"), &q)
            };
            let _ = writeln!(out, "{{ {} {put} {pre}.fa{v} = true; }}", mask_stmt(true));
        }
        self.out.push_str(&out);
        if !release {
            let s = self.store_qf_src(l, &QSrc::Val(value), false)?;
            self.out.push_str(&s);
        }
        Ok(())
    }

    pub(super) fn store_qf_src(&mut self, l: &Loc, value: &QSrc, nba: bool) -> Res<String> {
        let mut st = self.store_qf_src_plain(l, value, nba)?;
        if let Root::QF(pre, v, o) = &l.root
            && !self.proc.as_ref().is_some_and(|c| c.split)
        {
            // a forced variable keeps its forced bits (`store_qf_proc` fixes inside its own statement)
            st.push_str(&self.qforce_fix(pre, *v, *o, l.root_w, nba)?);
        }
        Ok(st)
    }

    fn store_qf_src_plain(&mut self, l: &Loc, value: &QSrc, nba: bool) -> Res<String> {
        let Root::QF(pre, v, o) = &l.root else {
            return unsup("not a two-plane variable");
        };
        // a target stored in place (`Fast::plan_dq`): a blocking store of the planes
        let nba = nba && !self.qin.contains(&(pre.clone(), *v));
        let whole = matches!(l.off, Off::Const(0)) && l.w == l.root_w;
        if !whole && !crate::fast::xspec_on() {
            return unsup("partial write of a four-state variable");
        }
        if self.proc.as_ref().is_some_and(|c| c.split)
            && !self.direct.iter().any(|(p, i, _)| p == pre && i == v)
        {
            // the event-driven continuation of a split unit stores a two-plane variable itself
            return self.store_qf_proc(l, value, nba);
        }
        if self.proc.is_some()
            || (nba && self.fsig.is_some())
            || self.direct.iter().any(|(p, i, _)| p == pre && i == v)
            || self.sunk.contains(&(pre.clone(), *v))
        {
            return unsup("four-state variable stored by a process, function or direct unit");
        }
        let wnba = nba && !self.qloc.contains(&(pre.clone(), *v));
        self.wr
            .push((pre.clone(), *v, *o, wnba, self.multi || !whole));
        let w = l.root_w;
        // a blocking store writes the planes of the variable; the non-blocking shadow is one packed field
        let split = !nba;
        let x = self.root_expr(&l.root, nba);
        if w > MAX_QUAD {
            return self.store_qf_wide(&x, l, value, whole, split.then(|| (pre.clone(), *v)));
        }
        let q = self.sq(value, l.w)?;
        if whole {
            return Ok(if split {
                qfield::write_split(pre, *v, &q)
            } else {
                qfield::write_packed(&x, w, &q)
            });
        }
        // Bits of the variable: both planes of the selected bits are replaced; a select outside
        // the variable (or an unknown index) drops the write (LRM 11.5.1).
        let put = |lb: &str| {
            if split {
                qfield::write_split_bits(pre, *v, w, lb, &q)
            } else {
                qfield::write_packed_bits(&x, w, lb, &q)
            }
        };
        Ok(match &l.off {
            Off::Never => String::new(),
            Off::Const(c) => put(&format!("{c}i64")),
            Off::Dyn(e) => format!("if let Some(lb) = {e} {{ {} }}\n", put("lb")),
        })
    }

    /// The continuation of a split unit (a typed event-driven process) stores a narrow two-plane variable of the
    /// static state: the planes are written in place (a blocking store) or by a queued closure (non-blocking),
    /// and the waiters, the previous-value shadow and the dirty list are told, as the store of a two-state
    /// field does (`Fast::store`).
    fn store_qf_proc(&mut self, l: &Loc, value: &QSrc, nba: bool) -> Res<String> {
        let Root::QF(pre, v, o) = &l.root else {
            return unsup("not a two-plane variable");
        };
        let (pre, v, o) = (pre.clone(), *v, *o);
        let Some(cfg) = self.proc.clone() else {
            return unsup("not a process");
        };
        if pre != self.st {
            return unsup("child-instance write by a dynamic process");
        }
        let (w, lw) = (l.root_w, l.w);
        if w > MAX_QUAD {
            return unsup("wide four-state variable stored by a process");
        }
        let whole = matches!(l.off, Off::Const(0)) && lw == w;
        self.wr.push((pre.clone(), v, o, nba, self.multi || !whole));
        let t = ty(2 * w);
        let q = self.sq(value, lw)?;
        let x = self.root_expr(&l.root, false);
        let mut after = String::new();
        let _ = writeln!(
            after,
            "if k.watched({v}) {{ {} }}",
            qf_notify(v as u32, w, &x)
        );
        if np_synced(o.index(), v) {
            let _ = writeln!(after, "{pre}.np{v} = {pre}.v{v};");
        }
        if cfg.dirty.contains(&v) {
            let _ = writeln!(after, "k.dirty_in({v});");
        }
        // the new packed field from the `Qn` `qq` stored whole, or into bits at `lb`
        let put = |lb: Option<&str>| match lb {
            None => format!("{x} = (qq.v as {t}) | ((qq.u as {t}) << {w});"),
            Some(lb) => format!(
                "{{ let o = {}::from_packed({x}).set_slice({lb}, qq); {x} = (o.v as {t}) | ((o.u as {t}) << {w}); }}",
                qpath(w)
            ),
        };
        // a forced variable keeps its forced bits
        let fix = if is_forced_native(o.index(), v) {
            force_fix_q(&pre, 'v', v, w)
        } else {
            String::new()
        };
        let body = |lb: Option<&str>| format!("{}\n{fix}{after}", put(lb));
        let wrap = |inner: String| {
            if nba {
                format!(
                    "k.nba(Box::new(move |w: &mut World, k: &mut Kernel<World>| {{ {inner} }}));\n"
                )
            } else {
                inner
            }
        };
        // A clock generator's whole-variable queued write of a narrow value is a typed queue entry (`Kernel::nba_t`): a capture-free
        // function and the two planes packed into one `u128`, no allocation (a clock generator's `c <= !c` took a
        // `Box` per toggle). `CARC_NO_NBAQ_T=1` (generation time) keeps the boxed closure.
        let wrap_whole = |inner: String| {
            if nba && self.tick_gen && w <= 64 && std::env::var_os("CARC_NO_NBAQ_T").is_none() {
                format!(
                    "k.nba_t(|w: &mut World, k: &mut Kernel<World>, nvq: u128, _lb: i64| {{ let qq = {}::from_packed(nvq); {inner} }}, (qq.v as u128) | ((qq.u as u128) << {w}), 0i64);\n",
                    qpath(w)
                )
            } else {
                wrap(inner)
            }
        };
        let stmt = match &l.off {
            _ if whole => wrap_whole(body(None)),
            Off::Never => String::new(),
            Off::Const(c) => wrap(body(Some(&format!("{c}i64")))),
            Off::Dyn(e) => {
                // the offset is read now; the store (now or in the NBA region) uses it
                let inner = wrap(body(Some("lbq")));
                format!("if let Some(lbq) = {e} {{ {inner} }}\n")
            }
        };
        Ok(format!("{{ let qq = {q};\n{stmt} }}\n"))
    }

    /// [`Fast::store_qf`] of a wide two-plane field `x` (the `K` value limbs, then the `K` unknown
    /// limbs): the whole variable, or bits of it (a select outside the variable drops the write).
    fn store_qf_wide(
        &mut self,
        x: &str,
        l: &Loc,
        value: &QSrc,
        whole: bool,
        split: Option<(String, usize)>,
    ) -> Res<String> {
        let Some((pre, v)) = split else {
            return self.store_qf_wide_on(x, l, value, whole);
        };
        let (qw, lw) = (l.root_w, l.w);
        if lw <= qmax() && (qw <= qmax() || !whole) && std::env::var_os("CARC_NO_QPLANES").is_none()
        {
            // the planes are written in place (no packed copy of the variable, only the limbs the store covers)
            if whole {
                return Ok(qfield::write_planes(&pre, v, &self.sq(value, qw)?));
            }
            let q = self.sq(value, lw)?;
            let put = |lb: &str| qfield::write_planes_bits(&pre, v, qw, lb, &q);
            return Ok(match &l.off {
                Off::Never => String::new(),
                Off::Const(c) => put(&format!("{c}i64")),
                Off::Dyn(e) => format!("if let Some(lb) = {e} {{ {} }}\n", put("lb")),
            });
        }
        if std::env::var_os("CARC_NO_QPLANES").is_none() {
            // wider than the typed limit: the `BitVec` of the stored bits goes into the planes in place (no packed
            // copy of the variable, no `BitVec` of the whole of it for a part store)
            const RT: &str = "carcilator_rt::native::quad";
            let bv = format!("ops::fit({}.clone(), {lw}, true)", self.sbv(value)?);
            let fin = |call: String| match crate::fast::xbit(v) {
                None => format!("{{ let bvs = {bv}; {call}; }}\n"),
                Some(b) => format!(
                    "{{ let bvs = {bv}; let nz = {call}; {}; }}\n",
                    crate::fast::xb_put_txt(&pre, b, "nz")
                ),
            };
            if whole {
                return Ok(fin(format!(
                    "{RT}::stq_wide_pl(&mut {pre}.qv{v}, &mut {pre}.qx{v}, &bvs, {qw})"
                )));
            }
            let put = |lb: &str| {
                fin(format!(
                    "{RT}::qput_wide_pl(&mut {pre}.qv{v}, &mut {pre}.qx{v}, {qw}, {lb}, &bvs)"
                ))
            };
            return Ok(match &l.off {
                Off::Never => String::new(),
                Off::Const(c) => put(&format!("{c}i64")),
                Off::Dyn(e) => format!("if let Some(lb) = {e} {{ {} }}\n", put("lb")),
            });
        }
        // a split variable: the packed field is built, stored into, and split again
        let body = self.store_qf_wide_on("t", l, value, whole)?;
        Ok(qfield::with_packed_wide(&pre, v, l.root_w, !whole, &body))
    }

    /// [`Fast::store_qf_wide`] on the packed field place `x`.
    fn store_qf_wide_on(&mut self, x: &str, l: &Loc, value: &QSrc, whole: bool) -> Res<String> {
        const RT: &str = "carcilator_rt::native::quad";
        let (qw, lw) = (l.root_w, l.w);
        // a part of at most `QMAX` bits of a field of any width is written limb by limb (`qput`); only a store of the
        // whole field needs a value of its width (`CARC_NO_WIDE_INPLACE=1` keeps the `BitVec` route above `QMAX`)
        let in_place = lw <= qmax()
            && (qw <= qmax() || (!whole && std::env::var_os("CARC_NO_WIDE_INPLACE").is_none()));
        if in_place {
            // the planes are written into the field in place, no `BitVec`
            if whole {
                return Ok(qfield::write_limbs(x, &self.sq(value, qw)?));
            }
            let q = self.sq(value, lw)?;
            let put = |lb: &str| qfield::write_limbs_bits(x, qw, lb, &q);
            return Ok(match &l.off {
                Off::Never => String::new(),
                Off::Const(c) => put(&format!("{c}i64")),
                Off::Dyn(e) => format!("if let Some(lb) = {e} {{ {} }}\n", put("lb")),
            });
        }
        let bv = format!("ops::fit({}.clone(), {lw}, true)", self.sbv(value)?);
        if whole {
            return Ok(format!("{RT}::stq_wide(&mut {x}, &{bv}, {qw});\n"));
        }
        let put = |lb: &str| {
            format!(
                "{{ let mut o = {RT}::bvq_wide({qw}, &{x}); o.set_slice({lb}, &{bv}); {RT}::stq_wide(&mut {x}, &o, {qw}); }}\n"
            )
        };
        Ok(match &l.off {
            Off::Never => String::new(),
            Off::Const(c) => put(&format!("{c}i64")),
            Off::Dyn(e) => format!("if let Some(lb) = {e} {{ {} }}\n", put("lb")),
        })
    }

    /// Statement storing the four-state `value` into an element of a two-plane array (a blocking
    /// store, or a queued non-blocking one): the packed element goes through the plain array
    /// store. Bits of an element are refused (the unit then stays event-driven).
    pub(super) fn store_qa(&mut self, l: &Loc, value: ValueId, nba: bool) -> Res<String> {
        self.store_qa_src(l, &QSrc::Val(value), nba)
    }

    /// [`Fast::store_qa`] of any store source (a part of an lvalue concatenation stores a slice).
    pub(super) fn store_qa_src(&mut self, l: &Loc, value: &QSrc, nba: bool) -> Res<String> {
        let Root::Arr(pre, v, o, _) = &l.root else {
            return unsup("not a two-plane array");
        };
        let (pre, v) = (pre.clone(), *v);
        let Some(_) = quad_arr(self.d, *o, VarId::new(v)) else {
            return unsup("not a two-plane array");
        };
        if self.proc.is_some() || (nba && self.fsig.is_some()) {
            return unsup("four-state array stored by a process or function");
        }
        // The array's bit of the X-present bitmap is set when the stored value has an unknown bit (a blocking
        // store, or the entry queued by a non-blocking one: the bit is raised when the store is made, which is
        // before the commit and so on the safe side); a value held as a `BitVec` sets it unconditionally.
        let set = crate::fast::xarr_set_all(&pre, v);
        if set.is_empty() {
            return self.store_qa_inner(l, value, nba);
        }
        if l.w <= qmax() && !matches!(value, QSrc::Bv(_)) {
            let q = self.sq(value, l.w)?;
            let st = self.store_qa_inner(l, &QSrc::Q("xq".to_string()), nba)?;
            return Ok(format!(
                "{{ let xq = {q}; {st} if xq.has_unknown() {{ {set} }} }}\n"
            ));
        }
        let st = self.store_qa_inner(l, value, nba)?;
        Ok(format!("{st}{set}"))
    }

    fn store_qa_inner(&mut self, l: &Loc, value: &QSrc, nba: bool) -> Res<String> {
        let Root::Arr(_, v, o, _) = &l.root else {
            return unsup("not a two-plane array");
        };
        let Some(qw) = quad_arr(self.d, *o, VarId::new(*v)) else {
            return unsup("not a two-plane array");
        };
        if qw > MAX_QUAD {
            return self.store_qa_wide(l, value, nba, qw);
        }
        if !matches!(l.off, Off::Const(0)) || l.w != qw || l.root_w != qw {
            return self.store_qa_bits(l, value, nba, qw);
        }
        let q = self.sq(value, qw)?;
        let packed = qfield::pack(&q, qw);
        let (pre, v, o, lin) = match &l.root {
            Root::Arr(p, v, o, lin) => (p.clone(), *v, *o, lin.clone()),
            _ => return unsup("not a two-plane array"),
        };
        let mut pl = l.clone();
        pl.root_w = 2 * qw;
        pl.w = 2 * qw;
        self.store_arr((&pre, v, o, &lin), &pl, &packed, 2 * qw, nba)
    }

    /// Store into an element, or bits of one, of an array of wide two-plane elements (`[u64; 2K]`, `qw` bits per
    /// plane): in place (`to_field`, `qput` on the element), or queued as (position, element, mask) over both
    /// planes for a non-blocking store. A select outside the element, or a position outside the array, drops
    /// the write.
    fn store_qa_wide(&mut self, l: &Loc, value: &QSrc, nba: bool, qw: u32) -> Res<String> {
        const RT: &str = "carcilator_rt::native::quad";
        const QP: &str = "carcilator_rt::native::qp";
        let Root::Arr(pre, v, o, lin) = &l.root else {
            return unsup("not a two-plane array");
        };
        let (pre, v, o) = (pre.clone(), *v, *o);
        self.wr.push((pre.clone(), v, o, nba, false));
        // the pending bit of the queue (`fast::qpend`): the commit tests it, not the queue's header
        let qpe = self.qpend(&pre, v);
        let (w, n) = (l.w, 2 * kw(qw) as usize);
        let whole = matches!(l.off, Off::Const(0)) && w == qw;
        let typed = qw <= qmax() && w <= qmax();
        // the value: a `Qn` of `w` bits, or (an element wider than the typed limit) a `BitVec`
        let val = if typed {
            self.sq(value, w)?
        } else {
            format!("ops::fit({}.clone(), {w}, true)", self.sbv(value)?)
        };
        // the statement for the element at position `p` and the bit offset `lb`
        let one = |p: &str, lb: &str| {
            if nba && typed {
                format!(
                    "{{ let lb: i64 = {lb}; {qpe}{pre}.q{v}.push(({p}, {QP}::qa_put_q::<{n}, {}, {w}>({qw}, lb, {val}), {QP}::qa_mask_w::<{n}>({qw}, lb, {w}))); }}\n",
                    plane_ty(w)
                )
            } else if nba {
                format!(
                    "{{ let lb: i64 = {lb}; {qpe}{pre}.q{v}.push(({p}, {RT}::qa_put::<{n}>({qw}, lb, &{val}), {RT}::qa_mask::<{n}>({qw}, lb, {w}))); }}\n"
                )
            } else if typed && whole {
                qfield::write_limbs(&format!("{pre}.v{v}[{p}]"), &val)
            } else if typed {
                qfield::write_limbs_bits(&format!("{pre}.v{v}[{p}]"), qw, lb, &val)
            } else if whole {
                format!("{RT}::stq_wide(&mut {pre}.v{v}[{p}], &{val}, {qw});\n")
            } else {
                format!(
                    "{{ let lb: i64 = {lb}; let mut o = {RT}::bvq_wide({qw}, &{pre}.v{v}[{p}]); o.set_slice(lb, &{val}); {RT}::stq_wide(&mut {pre}.v{v}[{p}], &o, {qw}); }}\n"
                )
            }
        };
        let at = |lb: &str| match lin {
            Off::Never => String::new(),
            Off::Const(p) => one(&format!("{p}usize"), lb),
            Off::Dyn(le) => format!("if let Some(p) = {le} {{ {} }}\n", one("p as usize", lb)),
        };
        Ok(match &l.off {
            Off::Never => String::new(),
            Off::Const(c) => at(&format!("{c}i64")),
            Off::Dyn(e) => format!("if let Some(lbo) = {e} {{ {} }}\n", at("lbo")),
        })
    }

    /// Bits of an element of a two-plane array: both planes of the selected bits are replaced in
    /// the packed element, in place (blocking) or queued with a mask over both planes (non-blocking).
    /// A select outside the element, or an element position outside the array, drops the write.
    fn store_qa_bits(&mut self, l: &Loc, value: &QSrc, nba: bool, qw: u32) -> Res<String> {
        let Root::Arr(pre, v, o, lin) = &l.root else {
            return unsup("not a two-plane array");
        };
        let (pre, v, o) = (pre.clone(), *v, *o);
        self.wr.push((pre.clone(), v, o, nba, false));
        let qpe = self.qpend(&pre, v);
        let (w, t) = (l.w, ty(2 * qw));
        let q = self.sq(value, w)?;
        let ones = mask_u128(!0, w);
        let one = |p: &str, lb: &str| {
            let apply = if nba {
                format!("{qpe}{pre}.q{v}.push(({p}, nv, mk));")
            } else {
                format!("let ex = &mut {pre}.v{v}[{p}]; *ex = (*ex & !mk) | nv;")
            };
            format!(
                "{{ let q = {q}; let lb: i64 = {lb}; if lb >= 0 && lb + {w}i64 <= {qw}i64 {{ let mk: {t} = (({ones}u128 as {t}) << lb) | (({ones}u128 as {t}) << (lb + {qw})); let nv: {t} = ((q.v as {t}) << lb) | ((q.u as {t}) << (lb + {qw})); {apply} }} else {{ let mk1 = setb(0, {qw}, lb, {w}, {ones}u128) as {t}; let mk: {t} = mk1 | (mk1 << {qw}); let nv: {t} = (setb(0, {qw}, lb, {w}, q.v as u128) as {t}) | ((setb(0, {qw}, lb, {w}, q.u as u128) as {t}) << {qw}); {apply} }} }}\n"
            )
        };
        let at = |lb: &str| match lin {
            Off::Never => String::new(),
            Off::Const(p) => one(&format!("{p}usize"), lb),
            Off::Dyn(le) => format!("if let Some(p) = {le} {{ {} }}\n", one("p as usize", lb)),
        };
        Ok(match &l.off {
            Off::Never => String::new(),
            Off::Const(c) => at(&format!("{c}i64")),
            Off::Dyn(e) => format!("if let Some(lbo) = {e} {{ {} }}\n", at("lbo")),
        })
    }

    /// The `BitVec` of the bits `l.off`, `l.w` of the four-state wide local `n` (a `BitVec`), fitted to `w`; a select
    /// outside the local reads X (LRM 11.5.1).
    fn wql_bv(&self, l: &Loc, n: &str, w: u32, four: bool) -> String {
        let e = match &l.off {
            Off::Never => format!("BitVec::all_x({})", l.w),
            Off::Const(0) if l.w == l.root_w => format!("{n}.clone()"),
            Off::Const(c) => format!("ops::extract(&{n}, Some({c}i64), {}, {}, true)", l.w, l.w),
            Off::Dyn(e) => format!("ops::extract(&{n}, {e}, {}, {}, true)", l.w, l.w),
        };
        if l.w == w && four {
            e
        } else {
            format!("ops::fit({e}, {w}, {four})")
        }
    }

    /// Statement storing `value` into the four-state wide local `l` (a `BitVec`), whole or by part (a select outside the
    /// local drops the write, LRM 11.5.1; blocking only).
    pub(super) fn store_wql_src(&mut self, l: &Loc, value: &QSrc) -> Res<String> {
        let Root::WLocal(n) = &l.root else {
            return unsup("not a wide four-state local");
        };
        let bv = format!("ops::fit({}.clone(), {}, true)", self.sbv(value)?, l.w);
        Ok(match &l.off {
            Off::Never => String::new(),
            Off::Const(0) if l.w == l.root_w => format!("{n} = {bv};\n"),
            Off::Const(c) => format!("{n}.set_slice({c}i64, &{bv});\n"),
            Off::Dyn(e) => format!("if let Some(lb) = {e} {{ {n}.set_slice(lb, &{bv}); }}\n"),
        })
    }

    /// Statement storing `value` into an element, or bits of one, of a local array of four-state elements (blocking,
    /// in place; the elements are packed integers up to [`MAX_QUAD`] bits, else `[u64; 2K]` limbs, as the elements
    /// of a two-plane array). A select outside the element, or a position that is unknown or outside the array,
    /// drops the write (LRM 7.4.6, 11.5.1).
    pub(super) fn store_qla_src(&mut self, l: &Loc, value: &QSrc) -> Res<String> {
        const RT: &str = "carcilator_rt::native::quad";
        let Root::QLElem(name, lin, qw) = &l.root else {
            return unsup("not a four-state local array element");
        };
        let (name, qw, w) = (name.clone(), *qw, l.w);
        let whole = matches!(l.off, Off::Const(0)) && w == qw;
        let typed = qw <= qmax() && w <= qmax();
        // the value: a `Qn` of `w` bits, or (an element wider than the typed limit) a `BitVec`
        let val = if typed {
            self.sq(value, w)?
        } else {
            format!("ops::fit({}.clone(), {w}, true)", self.sbv(value)?)
        };
        let one = |x: &str, lb: &str| -> String {
            if qw <= MAX_QUAD {
                if whole {
                    qfield::write_packed(x, qw, &val)
                } else {
                    qfield::write_packed_bits(x, qw, lb, &val)
                }
            } else if typed && whole {
                qfield::write_limbs(x, &val)
            } else if typed {
                qfield::write_limbs_bits(x, qw, lb, &val)
            } else if whole {
                format!("{RT}::stq_wide(&mut {x}, &{val}, {qw});\n")
            } else {
                format!(
                    "{{ let lb: i64 = {lb}; let mut o = {RT}::bvq_wide({qw}, &{x}); o.set_slice(lb, &{val}); {RT}::stq_wide(&mut {x}, &o, {qw}); }}\n"
                )
            }
        };
        let at = |lb: &str| match lin {
            Off::Never => String::new(),
            Off::Const(p) => one(&format!("{name}[{p}usize]"), lb),
            Off::Dyn(le) => format!(
                "if let Some(p) = {le} {{ {} }}\n",
                one(&format!("{name}[p as usize]"), lb)
            ),
        };
        Ok(match &l.off {
            Off::Never => String::new(),
            Off::Const(c) => at(&format!("{c}i64")),
            Off::Dyn(e) => format!("if let Some(lbo) = {e} {{ {} }}\n", at("lbo")),
        })
    }

    /// The storage of a variable of the emitted instance that is not a native field, when the
    /// process may read it as a cell.
    pub(super) fn cell_loc(&self, v: VarId) -> Option<Loc> {
        let ci = self.cells.get(&v.index())?;
        let var = &self.d.defs[self.def].vars[v];
        let base = format!("{}::from_bv(&{})", qpath(ci.sw), ci.field);
        let root = match ci.view {
            Some((l, w)) => format!("{base}.sel{}({l}i64)", targs(w)),
            None => base,
        };
        Some(Loc {
            root: Root::Cell(root),
            root_w: ci.w,
            off: Off::Const(0),
            w: ci.w,
            pty: Pty::T(var.ty),
        })
    }

    /// Condition of one case item over four-state values: `case_match` (mode 0 case, 1 casez,
    /// 2 casex, 3 inside) or `case_range`, as the general emitter writes them.
    pub(super) fn case_cond_q(&self, value: ValueId, it: &CaseItem, mode: CaseMode) -> Res<String> {
        let m = match mode {
            CaseMode::Case => 0u8,
            CaseMode::CaseZ => 1,
            CaseMode::CaseX => 2,
            CaseMode::Inside => 3,
        };
        let (wv, signed, _) = self.qinfo(value)?;
        Ok(match it {
            CaseItem::Value(i) => {
                let wi = self.qinfo(*i)?.0;
                let w = wv.max(wi);
                format!(
                    "{}.case_match::<{m}>({})",
                    self.qext(value, w, false)?,
                    self.qext(*i, w, false)?
                )
            }
            CaseItem::Range(lo, hi) => {
                let (wl, wh) = (self.qinfo(*lo)?.0, self.qinfo(*hi)?.0);
                format!(
                    "{}.{}::<{}, {wl}, {}, {wh}>({}, {}, {signed})",
                    self.qx(value)?,
                    case_range_fn(),
                    plane_ty(wl),
                    plane_ty(wh),
                    self.qx(*lo)?,
                    self.qx(*hi)?
                )
            }
        })
    }

    /// Does a `Switch` need the four-state form?
    pub(super) fn switch_q(&self, value: ValueId, cases: &[(carc_ir::CaseLabel, BlockId)]) -> bool {
        self.is_q(value)
            || cases.iter().any(|(label, _)| {
                label.items.iter().any(|it| match it {
                    CaseItem::Value(i) => self.is_q(*i),
                    CaseItem::Range(lo, hi) => self.is_q(*lo) || self.is_q(*hi),
                })
            })
    }

    /// The branch of a four-state condition: one takes `then_`, zero `else_`, X/Z the `x_is` side.
    pub(super) fn branch_q(
        &self,
        cond: ValueId,
        then_: BlockId,
        else_: BlockId,
        x_is: &XBranch,
    ) -> String {
        let x = match x_is {
            XBranch::Else => else_,
            XBranch::Then => then_,
        };
        // an X or Z condition goes to one of the two sides: one test of the value, not the three-way `truth()` (lane v9-sbody)
        if q1_bitwise() {
            return self.jstmt(&match x_is {
                XBranch::Else => format!(
                    "if {}.is_one() {{ {} }} else {{ {} }}",
                    self.vn(cond),
                    self.jleaf(then_),
                    self.jleaf(else_)
                ),
                XBranch::Then => format!(
                    "if {}.is_zero_known() {{ {} }} else {{ {} }}",
                    self.vn(cond),
                    self.jleaf(else_),
                    self.jleaf(then_)
                ),
            });
        }
        self.jstmt(&format!(
            "match {}.truth() {{ Bit::One => {}, Bit::Zero => {}, _ => {} }}",
            self.vn(cond),
            self.jleaf(then_),
            self.jleaf(else_),
            self.jleaf(x)
        ))
    }
}

/// The kernel cells of instance `inst` a four-state process may read: the bit-vector variables of
/// at most 128 bits that are not parameters, with the cell they live in (a port names the storage
/// of what it aliases, or a bit range of it). Variables whose storage does not match their
/// declared width are left out (the process then falls back to the general emitter).
///
/// The map depends on the instance only, and a flat design has one instance holding every variable
/// (flat OpenTitan: 58 000 four-state processes each building the map of 400 000 variables), so
/// it is built once per instance and shared.
pub(crate) fn quad_cells(
    cx: &crate::body::Cx<'_>,
    inst: usize,
) -> std::rc::Rc<HashMap<usize, CellInfo>> {
    if let Some(m) = cx.quad_memo.borrow().get(&inst) {
        return m.clone();
    }
    let m = std::rc::Rc::new(quad_cells_build(cx, inst));
    cx.quad_memo.borrow_mut().insert(inst, m.clone());
    m
}

fn quad_cells_build(cx: &crate::body::Cx<'_>, inst: usize) -> HashMap<usize, CellInfo> {
    let d = cx.d;
    let mut m = HashMap::new();
    // `CARC_NO_QUAD=1` turns the four-state typed processes (and the persistent waiters that go
    // with them) off, for an A/B run of one binary.
    if cx.has_force || no_quad() {
        return m;
    }
    let def = &d.defs[d.insts[carc_ir::InstId::new(inst)].def];
    for (vid, var) in def.vars.iter_enumerated() {
        let v = vid.index();
        if matches!(var.kind, VarKind::Param { .. }) {
            continue;
        }
        let Some(di) = d.types.bits_info(var.ty) else {
            continue;
        };
        if !(1..=128).contains(&di.width) {
            continue;
        }
        let loc = cx.var_loc(inst, v);
        if !loc.bits {
            continue;
        }
        let sdef = &d.defs[d.insts[carc_ir::InstId::new(loc.inst)].def];
        let Some(si) = d
            .types
            .bits_info(sdef.vars[VarId::new(loc.var)].ty)
            .filter(|i| (1..=128).contains(&i.width))
        else {
            continue;
        };
        let view = cx
            .hier
            .as_ref()
            .and_then(|h| h.view.get(&(inst, v)).copied());
        match view {
            Some((_, w)) if w != di.width => continue,
            None if si.width != di.width => continue,
            _ => {}
        }
        m.insert(
            v,
            CellInfo {
                field: format!("w.{}", loc.field),
                view,
                w: di.width,
                sw: si.width,
            },
        );
    }
    m
}

/// `CARC_NO_QUAD` is set.
pub(crate) fn no_quad() -> bool {
    std::env::var_os("CARC_NO_QUAD").is_some()
}

/// Are `&&`, `||`, `!`, `==` and `!=` of one-bit four-state operands emitted as the bitwise plane forms (lane v9-sbody)?
/// `CARC_NO_Q1BIT=1` (generation time) keeps the logical methods.
pub(crate) fn q1_bitwise() -> bool {
    std::env::var_os("CARC_NO_Q1BIT").is_none()
}
