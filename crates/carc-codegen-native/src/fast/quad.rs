// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Four-state values of at most 128 bits in the typed emitter of a dynamic process.
//!
//! A value of a four-state type is a `Q` (`carcilator_rt::native::quad`: value plane, unknown
//! plane, width) instead of an integer. The operations are the calls of `Q::un`, `Q::bin`,
//! `Q::mux`, ... that equal `carcilator_rt::native::ops` on `BitVec` bit for bit (differential
//! test `carcilator-rt/tests/quad_diff.rs`); the emission mirrors the general emitter
//! (`body.rs`) operation by operation, so the process computes what the `BitVec` code computed.
//! Two-state operands of such an operation enter as `Q::int(w, x)`; a two-state result is the
//! value plane (`Q::to_int`: the result of `ops::fit(.., four = false)`).
//!
//! What it reads: native two-state fields (as before) and the kernel cells (`BitVec` fields of
//! the instance, `w.i<inst>.s<var>`) of the process's own instance, converted with `Q::from_bv`.
//! What it writes: native two-state fields only (the value plane, as `ub(&ops::fit(v, w, false))`
//! does); a store to a cell, a resolved net or a four-state local makes the process fall back to
//! the general emitter, as does every operation not listed here (system tasks, calls, `inside`).
//! The mode is only tried for a process the plain typed emission refused, so processes that
//! already run typed keep their code.

use super::*;
use carc_ir::XBranch;

/// What a store into a two-plane variable takes its bits from.
pub(crate) enum QSrc {
    /// An SSA value.
    Val(ValueId),
    /// A `Q` expression (an output argument of a call).
    Q(String),
    /// A `BitVec` expression (a part of the value of an lvalue concatenation).
    Bv(String),
}

/// Where a non-native variable of the emitted instance lives: the `World` field of its kernel
/// cell, the bit range of that cell the variable names (a port that aliases part of a net) and
/// the width of the variable.
#[derive(Clone)]
pub(crate) struct CellInfo {
    pub field: String,
    pub view: Option<(u32, u32)>,
    pub w: u32,
}

impl Fast<'_> {
    /// The `Q` function for operation `base`. `CARC_Q_OUTLINE=1` (generation time) makes a static
    /// unit's four-state body call the shared out-of-line `<base>_c`: 6 % less rustc CPU on VeeR-EL2
    /// but twice the instructions in the bodies that run (measured), so off by default.
    fn q_call(&self, base: &str) -> String {
        if self.proc.is_none() && std::env::var_os("CARC_Q_OUTLINE").is_some() {
            format!("{base}_c")
        } else {
            base.to_string()
        }
    }

    /// Is a local of type `t` held as a `Q` (a four-state local of 1..=128 bits in the four-state body)?
    pub(super) fn qloc(&self, t: carc_ir::TypeId) -> bool {
        self.quad
            && !xfast()
            && self
                .d
                .types
                .bits_info(t)
                .is_some_and(|i| i.four_state && (1..=128).contains(&i.width))
    }

    /// Is `v` held as a `Q` (a four-state value of 1..=128 bits in quad mode)?
    pub(super) fn is_q(&self, v: ValueId) -> bool {
        self.quad
            && self
                .d
                .types
                .bits_info(self.body.values[v].ty)
                .is_some_and(|i| i.four_state && (1..=128).contains(&i.width))
    }

    /// Is `v` a four-state value wider than 128 bits in the four-state body? It is a `BitVec`
    /// (`ops::*` calls, as the event-driven code computes it), not a `Q`.
    pub(super) fn is_wq(&self, v: ValueId) -> bool {
        self.quad
            && self
                .d
                .types
                .bits_info(self.body.values[v].ty)
                .is_some_and(|i| i.four_state && i.width > 128 && i.width <= max_wide())
    }

    /// Does the value have more than 128 bits (two- or four-state)?
    fn wider_than_q(&self, v: ValueId) -> bool {
        self.d
            .types
            .bits_info(self.body.values[v].ty)
            .is_some_and(|i| i.width > 128)
    }

    /// Width, signedness and four-stateness of a bit-vector value of 1..=max_wide bits.
    pub(super) fn binfo(&self, v: ValueId) -> Res<(u32, bool, bool)> {
        match self.d.types.bits_info(self.body.values[v].ty) {
            Some(i) if (1..=max_wide()).contains(&i.width) => Ok((i.width, i.signed, i.four_state)),
            _ => unsup("value that is not a bit vector in a four-state body"),
        }
    }

    /// The value as a `BitVec` expression (`&` of it is a `&BitVec`): a `Q` or a wide four-state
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

    /// The `Q` of value `v` fitted to `w <= 128` bits.
    pub(super) fn qx_fit(&self, v: ValueId, w: u32) -> Res<String> {
        if self.is_wq(v) {
            return Ok(format!("Q::from_bv(&{}.resize({w}))", self.vn(v)));
        }
        if self.wider_than_q(v) {
            return Ok(format!("Q::int({w}, w_lo(&{}))", self.vn(v)));
        }
        Ok(format!("{}.fit({w}, true)", self.qx(v)?))
    }

    /// Width, signedness and four-stateness of a bit-vector value of 1..=128 bits.
    pub(super) fn qinfo(&self, v: ValueId) -> Res<(u32, bool, bool)> {
        match self.d.types.bits_info(self.body.values[v].ty) {
            Some(i) if (1..=128).contains(&i.width) => Ok((i.width, i.signed, i.four_state)),
            other => unsup(format!(
                "value that is not a bit vector of 1..=128 bits in a four-state body ({:?}: {})",
                other.map(|i| i.width),
                format!("{:?}", self.body.values[v].op)
                    .chars()
                    .take(60)
                    .collect::<String>()
            )),
        }
    }

    /// The value as a `Q` expression.
    fn qx(&self, v: ValueId) -> Res<String> {
        let (w, _, _) = self.qinfo(v)?;
        if self.is_q(v) {
            Ok(self.vn(v))
        } else {
            Ok(format!("Q::int({w}, {} as u128)", self.vn(v)))
        }
    }

    /// The two-state wide value a four-state wide value `v` only re-types: `v` is a cast (or zero
    /// extension) of a two-state value of more than 128 bits and at most `v`'s width, so no
    /// unknown bit exists. Such a value has no local; its parts are selected from the source.
    pub(super) fn known_wide_src(&self, v: ValueId) -> Option<ValueId> {
        if !self.quad || std::env::var_os("CARC_NO_WIDE_K4").is_some() {
            return None;
        }
        let vd = &self.body.values[v];
        let i = self.d.types.bits_info(vd.ty)?;
        if !i.four_state || i.width <= 128 || i.width > max_wide() {
            return None;
        }
        let (Op::Cast(a) | Op::ZExt(a)) = &vd.op else {
            return None;
        };
        let ia = self.d.types.bits_info(self.body.values[*a].ty)?;
        (!ia.four_state && ia.width > 128 && ia.width <= i.width).then_some(*a)
    }

    /// Does the operation take or give a `Q`? (Reads and writes decide for themselves.)
    pub(super) fn q_involved(&self, vid: ValueId, vd: &ValueDef) -> bool {
        // (a display prints a `Q` or `BitVec` operand as it is: `emit_sys`)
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
    /// than 128 bits takes part, or a value wider than 128 bits meets a `Q`?
    pub(super) fn wq_involved(&self, vid: ValueId, vd: &ValueDef) -> bool {
        let mut any = self.is_wq(vid) || self.wider_than_q(vid);
        vd.op
            .operands(&mut |u| any |= self.is_wq(u) || self.wider_than_q(u));
        any
    }

    /// Store the `Q` expression `e` as the value of `vid` (a `Q`, or the value plane of a
    /// two-state result).
    pub(super) fn setq(&mut self, vid: ValueId, e: &str) -> Res<()> {
        let (w, _, four) = self.qinfo(vid)?;
        if four {
            if self.multi {
                let _ = writeln!(self.out, "{} = {e};", self.vn(vid));
            } else {
                let _ = writeln!(self.out, "let {}: Q = {e};", self.vn(vid));
            }
        } else {
            self.set(vid, &format!("(({e}).to_int({w}) as {})", ty(w)));
        }
        Ok(())
    }

    /// The operations of a body with four-state values (see the module doc).
    pub(super) fn emit_op_q(&mut self, vid: ValueId, vd: &ValueDef) -> Res<()> {
        if let Op::Extract { value, lsb, width } = &vd.op
            && let Some((f, qw)) = self.lazy_wq.get(value).cloned()
        {
            let Ok(Off::Const(c)) = self.index_of(*lsb) else {
                return unsup("select of an unmaterialised wide read at a run-time index");
            };
            let (w, _, four) = self.qinfo(vid)?;
            let sel = format!("carcilator_rt::native::quad::qsel_q(&{f}, {qw}, {c}i64, {width})");
            let e = if w == *width {
                sel
            } else {
                format!("{sel}.fit({w}, {four})")
            };
            return self.setq(vid, &e);
        }
        if self.wq_involved(vid, vd)
            && !matches!(&vd.op, Op::Extract { value, .. } if self.known_wide_src(*value).is_some())
        {
            return self.emit_op_wq(vid, vd);
        }
        let (w, _, four) = self.qinfo(vid)?;
        match &vd.op {
            Op::Const(Const::Bits(b)) => {
                let (v, u) = (
                    mask_u128(const_u128(&b.value), w),
                    mask_u128(const_u128(&b.unknown), w),
                );
                let u = if four { u } else { 0 };
                self.setq(vid, &format!("Q::new({w}, {v:#x}u128, {u:#x}u128)"))?;
            }
            Op::Un(op, a) => {
                let f = self.q_call("un");
                let e = format!("Q::{f}(Uop::{op:?}, {}, {w}, {four})", self.qx(*a)?);
                self.setq(vid, &e)?;
            }
            Op::Bin(op, a, b) => {
                let (_, sa, _) = self.qinfo(*a)?;
                let (_, sb, _) = self.qinfo(*b)?;
                let f = self.q_call("bin");
                let e = format!(
                    "Q::{f}(Bop::{op:?}, {}, {sa}, {}, {sb}, {w}, {four})",
                    self.qx(*a)?,
                    self.qx(*b)?
                );
                self.setq(vid, &e)?;
            }
            Op::Concat(vs) => {
                let mut parts = Vec::new();
                let mut tot = 0u32;
                for v in vs {
                    parts.push(self.qx(*v)?);
                    tot += self.qinfo(*v)?.0;
                }
                if tot == 0 || tot > 128 {
                    return unsup("concatenation wider than 128 bits");
                }
                let e = format!("Q::concat(&[{}], {w}, {four})", parts.join(", "));
                self.setq(vid, &e)?;
            }
            Op::Replicate(a, n) => {
                if self.qinfo(*a)?.0 * *n > 128 {
                    return unsup("replication wider than 128 bits");
                }
                let e = format!("{}.replicate({n}, {w}, {four})", self.qx(*a)?);
                self.setq(vid, &e)?;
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
                let xs = format!("Q::new({w}, 0u128, {:#x}u128)", mask_u128(!0u128, w));
                let pick = |l: &str| {
                    format!(
                        "Q::new({w}, w_get(&{}, {rw}, {l}, {width}), 0u128)",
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
                let (_, sl, _) = self.qinfo(*lsb)?;
                let e = format!(
                    "{}.extract({}.index({sl}), {width}, {w}, {four})",
                    self.qx(*value)?,
                    self.qx(*lsb)?
                );
                self.setq(vid, &e)?;
            }
            Op::ZExt(a) | Op::Trunc(a) | Op::Cast(a) => {
                let e = format!("{}.fit({w}, {four})", self.qx(*a)?);
                self.setq(vid, &e)?;
            }
            Op::SExt(a) => {
                let e = format!("{}.sext_fit({w}, {four})", self.qx(*a)?);
                self.setq(vid, &e)?;
            }
            Op::Mux(c, a, b) => {
                let e = format!(
                    "Q::mux({}, {}, {}, {w}, {four})",
                    self.qx(*c)?,
                    self.qx(*a)?,
                    self.qx(*b)?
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
                let ones = format!("{{ let q = {}; (q.v & !q.u).count_ones() }}", self.qx(*a)?);
                let e = match f {
                    carc_ir::SysFn::IsUnknown => {
                        format!("u128::from({}.u != 0)", self.qx(*a)?)
                    }
                    carc_ir::SysFn::CountOnes => format!("u128::from({ones})"),
                    carc_ir::SysFn::OneHot => format!("u128::from({ones} == 1)"),
                    _ => format!("u128::from({ones} <= 1)"),
                };
                self.setq(vid, &format!("Q::int({w}, {e})"))?;
            }
            other => return unsup(format!("op {other:?} on four-state values")),
        }
        Ok(())
    }

    /// Store the `BitVec` expression `e` as the value of `vid`, in the representation of its type: a
    /// `BitVec` (wide four-state), a `Q`, or the value plane of a two-state result.
    fn setbv(&mut self, vid: ValueId, e: &str) -> Res<()> {
        let (w, _, four) = self.binfo(vid)?;
        if self.is_wq(vid) {
            if self.multi {
                let _ = writeln!(self.out, "{} = {e};", self.vn(vid));
            } else {
                let _ = writeln!(self.out, "let {} = {e};", self.vn(vid));
            }
            return Ok(());
        }
        if w > 128 {
            let k = kw(w);
            self.set(
                vid,
                &format!("carcilator_rt::native::quad::bv_arr::<{k}>(&{e})"),
            );
            return Ok(());
        }
        if four {
            return self.setq(vid, &format!("Q::from_bv(&{e})"));
        }
        self.set(vid, &format!("(Q::from_bv(&{e}).to_int({w}) as {})", ty(w)));
        Ok(())
    }

    /// The operations of a body with a four-state value wider than 128 bits (or a value wider than
    /// 128 bits next to a `Q`): `BitVec` values and the `ops::*` calls the event-driven emitter uses.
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
                let mut l = self.resolve(&p)?;
                let idx = if self.is_q(*lsb) {
                    let (_, sl, _) = self.qinfo(*lsb)?;
                    Off::Dyn(format!("{}.index({sl})", self.vn(*lsb)))
                } else {
                    self.index_of(*lsb)?
                };
                l.off = l.off.add(idx);
                l.w = *width;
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

    /// `BitVec` expression of the bits a place of a wide two-plane variable selects, fitted to
    /// `w`/`four` (an out-of-range select reads X of a four-state type, 0 of a two-state one).
    pub(super) fn place_wbv(&mut self, l: &Loc, w: u32, four: bool) -> Res<String> {
        if let Root::Arr(pre, v, o, lin) = &l.root {
            return self.place_wbv_arr(l, (pre, *v, *o, lin), w, four);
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
        let whole = format!("carcilator_rt::native::quad::bvq_wide({qw}, &{f})");
        let sel = |lb: &str| {
            format!(
                "carcilator_rt::native::quad::qsel_wide(&{f}, {qw}, {lb}, {})",
                l.w
            )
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
            Off::Const(p) => at(&format!("{pre}.v{v}[{p}usize]")),
            Off::Dyn(pe) => format!(
                "(match {pe} {{ Some(p) => {}, None => {} }})",
                at(&format!("{pre}.v{v}[p as usize]")),
                // an element position outside the array: the select of X
                if matches!(l.off, Off::Const(0)) && l.w == qw {
                    elem_unk
                } else {
                    unk.clone()
                }
            ),
        };
        Ok(if l.w == w {
            e
        } else {
            format!("ops::fit({e}, {w}, {four})")
        })
    }

    /// A read of a value held as a `BitVec`, a `Q` taken from a wide two-plane variable, or a
    /// two-state value wider than 128 bits taken from one.
    pub(super) fn read_wq(&mut self, vid: ValueId, p: &Place) -> Res<()> {
        let (w, _, four) = self.binfo(vid)?;
        let l = self.resolve(p)?;
        if let Root::QF(pre, v, o) = &l.root
            && l.root_w > 128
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
        if self.is_q(vid)
            && let Root::QF(pre, v, o) = &l.root
            && l.root_w > MAX_QUAD
            && l.w <= 128
            && !xfast()
            && std::env::var_os("CARC_NO_LAZY_WQ").is_none()
        {
            // a part of at most 128 bits of a wide field is a `Q` read straight from the limbs
            // (no `BitVec` made and converted back)
            self.rd.push((pre.clone(), *v, *o));
            let (qw, lw) = (l.root_w, l.w);
            let f = format!("{pre}.v{v}");
            let sel =
                |lb: &str| format!("carcilator_rt::native::quad::qsel_q(&{f}, {qw}, {lb}, {lw})");
            let e = match &l.off {
                Off::Never => format!("Q::all_x({lw})"),
                Off::Const(c) => sel(&format!("{c}i64")),
                Off::Dyn(x) => format!(
                    "(match {x} {{ Some(lb) => {}, None => Q::all_x({lw}) }})",
                    sel("lb")
                ),
            };
            let e = if lw == w {
                e
            } else {
                format!("{e}.fit({w}, {four})")
            };
            return self.setq(vid, &e);
        }
        let e = self.place_wbv(&l, w, four)?;
        self.setbv(vid, &e)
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
                    if *width == 0 || *width > 128 || !self.is_q(id) {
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
        self.wr.push((pre.clone(), *v, *o, nba, self.multi));
        let x = self.root_expr(&l.root, nba);
        Ok(format!("{x}.copy_from_slice(&{src});\n"))
    }

    /// `Q` expression of the bits a cell location selects; `w`/`four` are those of the value that
    /// reads them (an out-of-range select reads X of a four-state type, 0 of a two-state one).
    pub(super) fn cell_q(&self, l: &Loc, w: u32, four: bool) -> Res<String> {
        let Root::Cell(c) = &l.root else {
            return unsup("not a cell");
        };
        let unk = if four {
            format!("Q::all_x({w})")
        } else {
            format!("Q::int({w}, 0)")
        };
        let e = match &l.off {
            Off::Never => unk,
            Off::Const(0) if l.w == l.root_w => c.clone(),
            Off::Const(o) => format!("{c}.sel({o}, {})", l.w),
            Off::Dyn(e) => {
                format!(
                    "(match {e} {{ Some(lb) => {c}.sel(lb, {}), None => {unk} }})",
                    l.w
                )
            }
        };
        Ok(if l.w == w {
            e
        } else {
            format!("{e}.fit({w}, {four})")
        })
    }

    /// A read of a four-state value.
    pub(super) fn read_q(&mut self, vid: ValueId, p: &Place) -> Res<()> {
        let (w, _, four) = self.qinfo(vid)?;
        let l = self.resolve(p)?;
        let e = self.place_q(&l, w, four)?;
        self.setq(vid, &e)
    }

    /// `Q` expression of the bits a place of a kernel cell or a native two-plane variable selects
    /// (see [`Fast::cell_q`]; a variable read is recorded).
    pub(super) fn place_q(&mut self, l: &Loc, w: u32, four: bool) -> Res<String> {
        match &l.root {
            Root::Cell(_) => self.cell_q(l, w, four),
            Root::QL(n) => {
                let cl = Loc {
                    root: Root::Cell(n.clone()),
                    root_w: l.root_w,
                    off: l.off.clone(),
                    w: l.w,
                    pty: l.pty,
                };
                self.cell_q(&cl, w, four)
            }
            Root::QF(pre, v, o) => {
                self.rd.push((pre.clone(), *v, *o));
                let base = format!(
                    "Q::new({}, {pre}.v{v} as u128, ({pre}.v{v} >> {}) as u128)",
                    l.root_w, l.root_w
                );
                let cl = Loc {
                    root: Root::Cell(base),
                    root_w: l.root_w,
                    off: l.off.clone(),
                    w: l.w,
                    pty: l.pty,
                };
                self.cell_q(&cl, w, four)
            }
            Root::Arr(pre, v, o, lin) if quad_arr(self.d, *o, VarId::new(*v)).is_some() => {
                // an element of a two-plane array: an unknown element position (or one outside
                // the array) reads X (LRM 7.4.6)
                self.rd.push((pre.clone(), *v, *o));
                let qw = quad_arr(self.d, *o, VarId::new(*v)).unwrap_or(1);
                let elem = |p: &str| {
                    if qw > MAX_QUAD {
                        // `[u64; 2K]`: value limbs, then unknown limbs
                        format!("carcilator_rt::native::quad::q_wide({qw}, &{pre}.v{v}[{p}])")
                    } else {
                        format!(
                            "{{ let e = {pre}.v{v}[{p}]; Q::new({qw}, e as u128, (e >> {qw}) as u128) }}"
                        )
                    }
                };
                let base = match lin {
                    Off::Never => format!("Q::all_x({qw})"),
                    Off::Const(p) => elem(&format!("{p}usize")),
                    Off::Dyn(e) => format!(
                        "(match {e} {{ Some(p) => {}, None => Q::all_x({qw}) }})",
                        elem("p as usize")
                    ),
                };
                let cl = Loc {
                    root: Root::Cell(base),
                    root_w: qw,
                    off: l.off.clone(),
                    w: l.w,
                    pty: l.pty,
                };
                self.cell_q(&cl, w, four)
            }
            _ => unsup(
                "four-state read of a place that is not a kernel cell or a two-plane variable",
            ),
        }
    }

    /// Statement storing `value` into a four-state local `l` (a `Q`): the whole local, or bits of it (a select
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
            Off::Const(c) => format!("{n} = {n}.set_slice({c}i64, {q});\n"),
            Off::Dyn(e) => format!("if let Some(lb) = {e} {{ {n} = {n}.set_slice(lb, {q}); }}\n"),
        })
    }

    /// Statement storing the `Q` expression `t` into the place `p` (copy-out of an output argument of a call).
    pub(super) fn store_q_place(&mut self, p: &Place, t: &str) -> Res<String> {
        let l = self.resolve(p)?;
        let src = QSrc::Q(t.to_string());
        match &l.root {
            Root::QL(_) => self.store_ql_src(&l, &src),
            Root::QF(..) => self.store_qf_src(&l, &src, false),
            _ => unsup(
                "four-state output argument stored to a place that is not a variable or a local",
            ),
        }
    }

    /// Statement storing the value `value` into the whole native two-plane variable `l` (a
    /// blocking store, or a non-blocking one into the shadow `n<var>`). A two-state value enters as
    /// `Q::int`; a value of another width is resized as the assignment does. Partial stores,
    /// stores of a unit that keeps the variable in a local (`direct`, `sunk`) and stores of
    /// dynamic processes or functions are refused (the unit then stays event-driven).
    pub(super) fn store_qf(&mut self, l: &Loc, value: ValueId, nba: bool) -> Res<String> {
        self.store_qf_src(l, &QSrc::Val(value), nba)
    }

    /// The `Q` of a store source fitted to `w <= 128` bits.
    fn sq(&self, s: &QSrc, w: u32) -> Res<String> {
        match s {
            QSrc::Val(v) => self.qx_fit(*v, w),
            QSrc::Bv(e) => Ok(format!("Q::from_bv(&ops::fit({e}, {w}, true))")),
            QSrc::Q(e) => Ok(format!("({e}).fit({w}, true)")),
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
        let vbv = self.bvx(value)?;
        let mut sh: u32 = ls.iter().map(|l| l.w).sum();
        let mut out = String::new();
        for l in &ls {
            sh -= l.w;
            if !matches!(l.root, Root::QF(..)) {
                return unsup("lvalue concatenation of a two-plane variable and another place");
            }
            let piece = format!("ops::extract(&{vbv}, Some({sh}i64), {0}, {0}, true)", l.w);
            out.push_str(&self.store_qf_src(l, &QSrc::Bv(piece), nba)?);
        }
        Ok(out)
    }

    fn store_qf_src(&mut self, l: &Loc, value: &QSrc, nba: bool) -> Res<String> {
        let Root::QF(pre, v, o) = &l.root else {
            return unsup("not a two-plane variable");
        };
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
        self.wr
            .push((pre.clone(), *v, *o, nba, self.multi || !whole));
        let w = l.root_w;
        let x = self.root_expr(&l.root, nba);
        if w > MAX_QUAD {
            return self.store_qf_wide(&x, l, value, whole);
        }
        let t = ty(2 * w);
        let q = self.sq(value, l.w)?;
        if whole {
            return Ok(format!(
                "{{ let q = ({q}).fit({w}, true); {x} = (q.v as {t}) | ((q.u as {t}) << {w}); }}\n"
            ));
        }
        // Bits of the variable: both planes of the selected bits are replaced; a select outside
        // the variable (or an unknown index) drops the write (LRM 11.5.1).
        let lw = l.w;
        let put = |lb: &str| {
            format!(
                "{{ let q = ({q}).fit({lw}, true); let o = Q::new({w}, {x} as u128, ({x} >> {w}) as u128).set_slice({lb}, q); {x} = (o.v as {t}) | ((o.u as {t}) << {w}); }}\n"
            )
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
            "if k.watched({v}) {{ k.notify({v}, &{}); }}",
            qf_bv(w, &x)
        );
        if np_synced(o.index(), v) {
            let _ = writeln!(after, "{pre}.np{v} = {pre}.v{v};");
        }
        if cfg.dirty.contains(&v) {
            let _ = writeln!(after, "k.dirty_in({v});");
        }
        // the new packed field from the Q `qq` stored whole, or into bits at `lb`
        let put = |lb: Option<&str>| match lb {
            None => format!(
                "{{ let q = qq.fit({w}, true); {x} = (q.v as {t}) | ((q.u as {t}) << {w}); }}"
            ),
            Some(lb) => format!(
                "{{ let q = qq.fit({lw}, true); let o = Q::new({w}, {x} as u128, ({x} >> {w}) as u128).set_slice({lb}, q); {x} = (o.v as {t}) | ((o.u as {t}) << {w}); }}"
            ),
        };
        let body = |lb: Option<&str>| format!("{}\n{after}", put(lb));
        let wrap = |inner: String| {
            if nba {
                format!(
                    "k.nba(Box::new(move |w: &mut World, k: &mut Kernel<World>| {{ {inner} }}));\n"
                )
            } else {
                inner
            }
        };
        let stmt = match &l.off {
            _ if whole => wrap(body(None)),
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
    fn store_qf_wide(&mut self, x: &str, l: &Loc, value: &QSrc, whole: bool) -> Res<String> {
        const RT: &str = "carcilator_rt::native::quad";
        let (qw, lw) = (l.root_w, l.w);
        if qw <= 128 {
            if whole {
                return Ok(format!("{RT}::stq_q(&mut {x}, {});\n", self.sq(value, qw)?));
            }
            let q = self.sq(value, lw)?;
            let put = |lb: &str| {
                format!(
                    "{{ let o = {RT}::q_wide({qw}, &{x}).set_slice({lb}, {q}); {RT}::stq_q(&mut {x}, o); }}\n"
                )
            };
            return Ok(match &l.off {
                Off::Never => String::new(),
                Off::Const(c) => put(&format!("{c}i64")),
                Off::Dyn(e) => format!("if let Some(lb) = {e} {{ {} }}\n", put("lb")),
            });
        }
        if !whole && lw <= 128 && std::env::var_os("CARC_NO_LAZY_WQ").is_none() {
            // bits of a wide field from a `Q`: replaced in place, limb by limb
            let q = format!("({}).fit({lw}, true)", self.sq(value, lw)?);
            let put = |lb: &str| format!("{RT}::qput_q(&mut {x}, {qw}, {lb}, {q});\n");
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
        let Root::Arr(_, v, o, _) = &l.root else {
            return unsup("not a two-plane array");
        };
        let Some(qw) = quad_arr(self.d, *o, VarId::new(*v)) else {
            return unsup("not a two-plane array");
        };
        if self.proc.is_some() || (nba && self.fsig.is_some()) {
            return unsup("four-state array stored by a process or function");
        }
        if qw > MAX_QUAD {
            return self.store_qa_wide(l, value, nba, qw);
        }
        if !matches!(l.off, Off::Const(0)) || l.w != qw || l.root_w != qw {
            return self.store_qa_bits(l, value, nba, qw);
        }
        let t = ty(2 * qw);
        let q = self.qx(value)?;
        let packed =
            format!("{{ let q = ({q}).fit({qw}, true); (q.v as {t}) | ((q.u as {t}) << {qw}) }}");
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
    /// plane): in place (`stq_wide` on the element), or queued as (position, element, mask) over both planes
    /// for a non-blocking store. A select outside the element, or a position outside the array, drops the write.
    fn store_qa_wide(&mut self, l: &Loc, value: ValueId, nba: bool, qw: u32) -> Res<String> {
        const RT: &str = "carcilator_rt::native::quad";
        let Root::Arr(pre, v, o, lin) = &l.root else {
            return unsup("not a two-plane array");
        };
        let (pre, v, o) = (pre.clone(), *v, *o);
        self.wr.push((pre.clone(), v, o, nba, false));
        let (w, n) = (l.w, 2 * kw(qw) as usize);
        let bv = format!("ops::fit({}.clone(), {w}, true)", self.bvx(value)?);
        let whole = matches!(l.off, Off::Const(0)) && w == qw;
        // the statement for the element at position `p` and the bit offset `lb`
        let one = |p: &str, lb: &str| {
            if nba {
                format!(
                    "{{ let lb: i64 = {lb}; if lb >= 0 && lb + {w}i64 <= {qw}i64 {{ {pre}.q{v}.push(({p}, {RT}::qa_put::<{n}>({qw}, lb, &{bv}), {RT}::qa_mask::<{n}>({qw}, lb, {w}))); }} }}\n"
                )
            } else if whole {
                format!("{RT}::stq_wide(&mut {pre}.v{v}[{p}], &{bv}, {qw});\n")
            } else {
                format!(
                    "{{ let lb: i64 = {lb}; if lb >= 0 && lb + {w}i64 <= {qw}i64 {{ let mut o = {RT}::bvq_wide({qw}, &{pre}.v{v}[{p}]); o.set_slice(lb, &{bv}); {RT}::stq_wide(&mut {pre}.v{v}[{p}], &o, {qw}); }} }}\n"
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
    fn store_qa_bits(&mut self, l: &Loc, value: ValueId, nba: bool, qw: u32) -> Res<String> {
        let Root::Arr(pre, v, o, lin) = &l.root else {
            return unsup("not a two-plane array");
        };
        let (pre, v, o) = (pre.clone(), *v, *o);
        self.wr.push((pre.clone(), v, o, nba, false));
        let (w, t) = (l.w, ty(2 * qw));
        let q = self.qx(value)?;
        let ones = mask_u128(!0, w);
        let one = |p: &str, lb: &str| {
            let apply = if nba {
                format!("{pre}.q{v}.push(({p}, nv, mk));")
            } else {
                format!("let ex = &mut {pre}.v{v}[{p}]; *ex = (*ex & !mk) | nv;")
            };
            format!(
                "{{ let q = ({q}).fit({w}, true); let lb: i64 = {lb}; if lb >= 0 && lb + {w}i64 <= {qw}i64 {{ let mk: {t} = (({ones}u128 as {t}) << lb) | (({ones}u128 as {t}) << (lb + {qw})); let nv: {t} = ((q.v as {t}) << lb) | ((q.u as {t}) << (lb + {qw})); {apply} }} }}\n"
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

    /// The storage of a variable of the emitted instance that is not a native field, when the
    /// process may read it as a cell.
    pub(super) fn cell_loc(&self, v: VarId) -> Option<Loc> {
        let ci = self.cells.get(&v.index())?;
        let var = &self.d.defs[self.def].vars[v];
        let base = format!("Q::from_bv(&{})", ci.field);
        let root = match ci.view {
            Some((l, w)) => format!("{base}.sel({l}, {w})"),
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

    /// Condition of one case item over four-state values: `Q::case_match` (mode 0 case, 1 casez,
    /// 2 casex, 3 inside) or `Q::case_range`, as the general emitter writes them.
    pub(super) fn case_cond_q(&self, value: ValueId, it: &CaseItem, mode: CaseMode) -> Res<String> {
        let m = match mode {
            CaseMode::Case => 0,
            CaseMode::CaseZ => 1,
            CaseMode::CaseX => 2,
            CaseMode::Inside => 3,
        };
        let (_, signed, _) = self.qinfo(value)?;
        let v = self.qx(value)?;
        Ok(match it {
            CaseItem::Value(i) => format!("Q::case_match({m}, {v}, {})", self.qx(*i)?),
            CaseItem::Range(lo, hi) => format!(
                "Q::case_range({v}, {}, {}, {signed})",
                self.qx(*lo)?,
                self.qx(*hi)?
            ),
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
            },
        );
    }
    m
}

/// `CARC_NO_QUAD` is set.
pub(crate) fn no_quad() -> bool {
    std::env::var_os("CARC_NO_QUAD").is_some()
}
