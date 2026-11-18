// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Values wider than 128 bits in the typed fast emitter: `[u64; K]` (K = ceil(width / 64)), the
//! bits above the width kept zero like every other value of the emitter. Fields, locals of a
//! unit and array elements of that type exist only for variables the plan marked wide native
//! (`stat.rs`): static units are their only users, so no kernel interface (notification,
//! `BitVec` conversion) is needed.
//!
//! Operations are calls of the generic helpers of [`PRELUDE_WIDE`] (limb loops over fixed-size
//! arrays that rustc unrolls once the constant widths are inlined). Only the operations of the
//! designs measured in `docs/perf-dynamic.md` are expressed (selects, inserts, concatenations,
//! bitwise operations, reductions, equality, unsigned order, addition, subtraction, constant
//! and variable shifts of an unsigned value, multiplexers, resizing); any other operation
//! returns an `unsupported` error, which makes the unit dynamic. Verilator code read:
//! `V3Number.cpp` (`opSel`, `opConcat` and the word loops of the wide `opAnd`/`opShiftL`) and
//! `verilated.h` `VL_SEL_*` / `VL_ASSIGNSEL_*` (bit selects over `WData` words); the helpers
//! here work on limbs of 64 bits where Verilator's work on 32-bit `EData`.

use super::*;

impl Fast<'_> {
    /// Width and signedness of a two-state value of any width up to [`max_wide`].
    pub(super) fn vwd(&self, v: ValueId) -> Res<(u32, bool)> {
        let t = self.body.values[v].ty;
        match self.d.types.bits_info(t) {
            Some(i) if (!i.four_state || xfast()) && (1..=max_wide()).contains(&i.width) => {
                Ok((i.width, i.signed))
            }
            _ => self.vw(v),
        }
    }

    fn is_wide_val(&self, v: ValueId) -> bool {
        self.d
            .types
            .bits_info(self.body.values[v].ty)
            .is_some_and(|i| (!i.four_state || xfast()) && i.width > 128)
    }

    /// Does a place have a wide root or select?
    pub(super) fn place_wide(&mut self, p: &Place) -> bool {
        // a concatenation lvalue stores each part by the path of its own place: one wide part
        // (a narrow value split into the fields of a wide struct) takes the wide path
        if let Place::Concat(ps) = p {
            return ps.iter().any(|q| self.place_wide(q));
        }
        match self.resolve(p) {
            Ok(l) => l.root_w > 128 || l.w > 128,
            Err(_) => false,
        }
    }

    /// Is the operation one this module handles (a wide result, operand or place)?
    pub(super) fn wide_op(&mut self, vd: &ValueDef) -> bool {
        let res = self
            .d
            .types
            .bits_info(vd.ty)
            .is_some_and(|i| (!i.four_state || xfast()) && i.width > 128);
        match &vd.op {
            // the four-state body handles a two-plane variable itself (`quad.rs`)
            Op::Read(p) => {
                if self.quad
                    && !xfast()
                    && (self.qf_place(p) || self.wide_qf_place(p) || self.wide_ql_place(p))
                {
                    return false;
                }
                res || self.place_wide(p)
            }
            Op::Write { place, value, .. } => {
                if self.quad
                    && !xfast()
                    && (self.qf_place(place)
                        || self.wide_qf_place(place)
                        || self.wide_ql_place(place))
                {
                    return false;
                }
                self.is_wide_val(*value) || self.place_wide(place)
            }
            Op::Un(_, a)
            | Op::Replicate(a, _)
            | Op::ZExt(a)
            | Op::Trunc(a)
            | Op::Cast(a)
            | Op::SExt(a) => res || self.is_wide_val(*a),
            Op::Extract { value, .. } => res || self.is_wide_val(*value),
            Op::Bin(_, a, b) => res || self.is_wide_val(*a) || self.is_wide_val(*b),
            Op::Concat(vs) => res || vs.iter().any(|v| self.is_wide_val(*v)),
            Op::Mux(c, a, b) => {
                res || self.is_wide_val(*c) || self.is_wide_val(*a) || self.is_wide_val(*b)
            }
            Op::Const(Const::Bits(_)) => {
                res && self
                    .d
                    .types
                    .bits_info(vd.ty)
                    .is_some_and(|i| i.width <= max_wide())
            }
            Op::Inside(v, _) => self.is_wide_val(*v),
            Op::Call { args, .. } | Op::DpiCall { args, .. } => {
                res || args.iter().any(|a| match a {
                    Arg::Val(v) => self.is_wide_val(*v),
                    Arg::Place(p) => self.place_wide(p),
                })
            }
            _ => res,
        }
    }

    /// `e` (an expression of width `from`) as a `[u64; K(to)]` of width `to`, extended with the
    /// sign when `signed`.
    fn wext(&self, e: &str, from: u32, to: u32, signed: bool) -> String {
        if signed && to > from {
            let src = if from > 128 {
                e.to_string()
            } else {
                format!("w_from::<{}>(({e}) as u128)", kw(from))
            };
            format!("w_sext::<{}, {}>({src}, {from}, {to})", kw(from), kw(to))
        } else {
            conv(e, from, to)
        }
    }

    /// Truth of a value of width `w`.
    fn truth(x: &str, w: u32) -> String {
        if w > 128 {
            format!("w_nz(&{x})")
        } else {
            format!("({x} != 0)")
        }
    }

    pub(super) fn emit_wide(&mut self, vid: ValueId, vd: &ValueDef) -> Res<()> {
        if self.proc.is_some() {
            // a long string constant (file name of `$readmem`) is used by name
            if let Op::Const(Const::Bits(b)) = &vd.op
                && is_wide_const(self.d, vd)
            {
                let n = b.width as usize / 8;
                let bytes: Vec<u8> = (0..n)
                    .rev()
                    .map(|i| (b.value.get(i / 8).copied().unwrap_or(0) >> (8 * (i % 8))) as u8)
                    .skip_while(|c| *c == 0)
                    .collect();
                self.strs
                    .insert(vid, String::from_utf8_lossy(&bytes).into_owned());
                return Ok(());
            }
            return unsup("wide value in a dynamic process");
        }
        match &vd.op {
            Op::Const(Const::Bits(b)) => {
                let (w, _) = self.vwd(vid)?;
                if is_wide_const(self.d, vd) {
                    // also usable as a string (file names of `$readmem`)
                    let n = b.width as usize / 8;
                    let bytes: Vec<u8> = (0..n)
                        .rev()
                        .map(|i| (b.value.get(i / 8).copied().unwrap_or(0) >> (8 * (i % 8))) as u8)
                        .skip_while(|c| *c == 0)
                        .collect();
                    self.strs
                        .insert(vid, String::from_utf8_lossy(&bytes).into_owned());
                }
                let unk = |i: usize| b.unknown.get(i).copied().unwrap_or(0);
                if b.unknown.iter().any(|u| *u != 0) {
                    if !xfast() {
                        return unsup("constant with unknown bits");
                    }
                    xbirth(|| "constant with X or Z bits".into());
                }
                let n = kw(w) as usize;
                let mut words: Vec<String> = (0..n)
                    .map(|i| format!("{:#x}u64", b.value.get(i).copied().unwrap_or(0) & !unk(i)))
                    .collect();
                if w % 64 != 0
                    && let Some(l) = words.last_mut()
                {
                    let top = b.value.get(n - 1).copied().unwrap_or(0)
                        & !unk(n - 1)
                        & ((1u64 << (w % 64)) - 1);
                    *l = format!("{top:#x}u64");
                }
                self.set(vid, &format!("[{}]", words.join(", ")));
            }
            Op::Read(p) => {
                let (w, _) = self.vwd(vid)?;
                let e = self.read_place_w(p, w)?;
                // a read taken in place (`plan_alias`) has no local: its uses name the field
                self.note_select(vid, p, &e);
                if !self.alias.contains_key(&vid) {
                    match self.arr_row_alias(p, w) {
                        // a whole wide element of an array the body never writes (the Keccak
                        // state rows, 320..1600 bits): every use reads it in place, no copy (the
                        // copy of a row was a `memcpy` call)
                        Some(place) => {
                            self.alias.insert(vid, place);
                        }
                        None => self.set(vid, &e),
                    }
                }
            }
            Op::Write { place, value, kind } => {
                if matches!(kind, WriteKind::Force | WriteKind::Release)
                    && std::env::var_os("CARC_NO_FORCE_UNITS").is_none()
                {
                    return self.emit_force_static(place, *value, *kind, true);
                }
                let nba = match kind {
                    WriteKind::Blocking | WriteKind::ProcAssign => false,
                    WriteKind::NonBlocking { delay: None } => true,
                    _ => return unsup("delayed non-blocking write, force or deassign"),
                };
                let (vw, _) = self.vwd(*value)?;
                self.write_store_w(place, *value, vw, nba)?;
            }
            Op::Un(op, a) => {
                use carc_ir::UnOp as U;
                let (w, _) = self.vwd(vid)?;
                let (wa, _) = self.vwd(*a)?;
                let x = self.vn(*a);
                let (e, ew) = match op {
                    U::Not => (masked(&format!("w_not(&{x})"), wa), wa),
                    U::RedAnd => (format!("(w_all(&{x}, {wa}) as u8)"), 1),
                    U::RedOr => (format!("(w_nz(&{x}) as u8)"), 1),
                    U::RedXor => (format!("(w_par(&{x}) as u8)"), 1),
                    U::RedNand => (format!("(!w_all(&{x}, {wa}) as u8)"), 1),
                    U::RedNor | U::LogNot => (format!("(!w_nz(&{x}) as u8)"), 1),
                    U::RedXnor => (format!("(!w_par(&{x}) as u8)"), 1),
                    U::Neg => return unsup("negation of a wide value"),
                };
                self.set(vid, &conv(&e, ew, w));
            }
            Op::Bin(op, a, b) => self.emit_bin_w(vid, vd, *op, *a, *b)?,
            Op::Concat(vs) => {
                let (w, _) = self.vwd(vid)?;
                let mut ws = Vec::new();
                let mut tot = 0u32;
                for v in vs {
                    let (x, _) = self.vwd(*v)?;
                    ws.push(x);
                    tot += x;
                }
                if tot == 0 || tot > max_wide() {
                    return unsup("concatenation of unsupported width");
                }
                let mut s = format!("{{ let mut r = [0u64; {}]; ", kw(tot));
                let mut sh = tot;
                let limbs = std::env::var_os("CARC_NO_CATLIMB").is_none();
                for (v, x) in vs.iter().zip(&ws) {
                    sh -= x;
                    if *x == 0 {
                        continue;
                    }
                    if limbs && *x <= 128 {
                        // a piece of at most 128 bits goes into the (zeroed, disjoint) result by
                        // constant limb shifts: `w_ins` is a loop with a `min` call, and the
                        // chisel6 XiangShan concatenates hundreds of 1..8-bit pieces
                        cat_piece(&mut s, &self.vn(*v), *x, sh, kw(tot) as usize);
                        continue;
                    }
                    let arr = as_arr(&self.vn(*v), *x);
                    let _ = write!(s, "w_ins(&mut r, {tot}, {sh}, {x}, &{arr}); ");
                }
                s.push_str("r }");
                self.set(vid, &conv(&s, tot, w));
            }
            Op::Replicate(a, n) => {
                let (w, _) = self.vwd(vid)?;
                let (wa, _) = self.vwd(*a)?;
                let tot = wa * *n;
                if tot == 0 || tot > max_wide() {
                    return unsup("replication of unsupported width");
                }
                let arr = as_arr(&self.vn(*a), wa);
                let s = if wa == 1 {
                    // `{n{b}}` of one bit: all ones or all zeros, no per-copy insert
                    format!(
                        "{{ let a = {arr}; if a[0] & 1 != 0 {{ w_mask::<{k}>([!0u64; {k}], {tot}) }} else {{ [0u64; {k}] }} }}",
                        k = kw(tot)
                    )
                } else {
                    format!(
                        "{{ let a = {arr}; let mut r = [0u64; {}]; for i in 0..{n}u32 {{ w_ins(&mut r, {tot}, i64::from(i) * {wa}, {wa}, &a); }} r }}",
                        kw(tot)
                    )
                };
                self.set(vid, &conv(&s, tot, w));
            }
            Op::Extract { value, lsb, width } => {
                let (w, _) = self.vwd(vid)?;
                let (wv, _) = self.vwd(*value)?;
                let off = self.index_of(*lsb)?;
                let base = if wv > 128 {
                    self.vn(*value)
                } else {
                    conv(&self.vn(*value), wv, wv.max(129))
                };
                let rw = wv.max(129);
                let e = match self.fuse_select(vid, *value, &off, *width) {
                    Some(e) => e,
                    None => {
                        let e = sel_expr_w(&base, rw, &off, *width);
                        let stable = self.alias.contains_key(value);
                        self.note_extract(vid, &base, wv, &off, *width, &e, stable);
                        e
                    }
                };
                self.set(vid, &conv(&e, *width, w));
            }
            Op::ZExt(a) | Op::Trunc(a) | Op::Cast(a) => {
                let (w, _) = self.vwd(vid)?;
                let (wa, _) = self.vwd(*a)?;
                self.set(vid, &conv(&self.vn(*a), wa, w));
            }
            Op::SExt(a) => {
                let (w, _) = self.vwd(vid)?;
                let (wa, _) = self.vwd(*a)?;
                if w <= wa {
                    self.set(vid, &conv(&self.vn(*a), wa, w));
                } else {
                    self.set(vid, &self.wext(&self.vn(*a), wa, w, true));
                }
            }
            Op::Mux(c, a, b) => {
                let (w, _) = self.vwd(vid)?;
                let (wc, _) = self.vwd(*c)?;
                let (wa, _) = self.vwd(*a)?;
                let (wb, _) = self.vwd(*b)?;
                self.set(
                    vid,
                    &format!(
                        "(if {} {{ {} }} else {{ {} }})",
                        Self::truth(&self.vn(*c), wc),
                        conv(&self.vn(*a), wa, w),
                        conv(&self.vn(*b), wb, w)
                    ),
                );
            }
            Op::Inside(v, items) => {
                // `inside` over a wide value: the same conditions as a `case` (`case_cond`)
                let (w, _) = self.vwd(vid)?;
                let mut conds = Vec::new();
                for it in items {
                    let ci = match it {
                        carc_ir::InsideItem::Value(x) => CaseItem::Value(*x),
                        carc_ir::InsideItem::Range(a, b) => CaseItem::Range(*a, *b),
                    };
                    conds.push(self.case_cond(*v, &ci, CaseMode::Inside)?);
                }
                let e = if conds.is_empty() {
                    "false".to_string()
                } else {
                    conds.join(" || ")
                };
                self.set(vid, &conv(&format!("(({e}) as u8)"), 1, w));
            }
            Op::Call { callee, args } => self.emit_call(vid, vd, callee, args)?,
            other => return unsup(format!("wide operation {other:?} in the static path")),
        }
        Ok(())
    }

    fn emit_bin_w(
        &mut self,
        vid: ValueId,
        vd: &ValueDef,
        op: carc_ir::BinOp,
        a: ValueId,
        b: ValueId,
    ) -> Res<()> {
        use carc_ir::BinOp as B;
        let (w, _) = self.vwd(vid)?;
        let (wa, sa) = self.vwd(a)?;
        let (wb, sb) = self.vwd(b)?;
        let _ = vd;
        let (xa, xb) = (self.vn(a), self.vn(b));
        match op {
            B::LogAnd | B::LogOr | B::LogImpl | B::LogEquiv => {
                let (ta, tb) = (Self::truth(&xa, wa), Self::truth(&xb, wb));
                let e = match op {
                    B::LogAnd => format!("({ta} && {tb})"),
                    B::LogOr => format!("({ta} || {tb})"),
                    B::LogImpl => format!("(!{ta} || {tb})"),
                    _ => format!("({ta} == {tb})"),
                };
                self.set(vid, &conv(&format!("({e} as u8)"), 1, w));
                return Ok(());
            }
            B::Shl | B::Shr | B::AShr => {
                // a shift amount wider than 128 bits (`{248'h0, idx}`, Chisel's `x >> idx` on a
                // 256-bit bus) is its low 128 bits when the rest is zero and past any width
                // otherwise: `w_shamt`; `CARC_NO_WSHAMT=1` keeps the unit on the event kernel
                if wa <= 128 || (wb > 128 && std::env::var_os("CARC_NO_WSHAMT").is_some()) {
                    return unsup("shift of unsupported operands");
                }
                let amt = if wb > 128 {
                    format!("w_shamt(&{xb})")
                } else {
                    format!("({xb} as u128)")
                };
                let f = if matches!(op, B::Shl) {
                    "w_shl"
                } else if matches!(op, B::AShr) && sa {
                    "w_ashr"
                } else {
                    "w_shr"
                };
                self.set(vid, &conv(&format!("{f}(&{xa}, {amt}, {wa})"), wa, w));
                return Ok(());
            }
            _ => {}
        }
        let m = wa.max(wb);
        if m <= 128 || w > max_wide() {
            return unsup("binary operation on narrow operands with a wide result");
        }
        let both = sa && sb;
        let (ea, eb) = (self.wext(&xa, wa, m, both), self.wext(&xb, wb, m, both));
        let (e, ew) = match op {
            B::And => (format!("w_and(&{ea}, &{eb})"), m),
            B::Or => (format!("w_or(&{ea}, &{eb})"), m),
            B::Xor => (format!("w_xor(&{ea}, &{eb})"), m),
            B::Xnor => (masked(&format!("w_not(&w_xor(&{ea}, &{eb}))"), m), m),
            B::Add => (format!("w_add(&{ea}, &{eb}, {m})"), m),
            B::Sub => (format!("w_sub(&{ea}, &{eb}, {m})"), m),
            B::Eq | B::CaseEq | B::WildEq => (format!("(({ea} == {eb}) as u8)"), 1),
            B::Ne | B::CaseNe | B::WildNe => (format!("(({ea} != {eb}) as u8)"), 1),
            B::Lt | B::Le | B::Gt | B::Ge if !both => {
                let c = match op {
                    B::Lt => "Less",
                    B::Le => "LessEqual",
                    B::Gt => "Greater",
                    _ => "GreaterEqual",
                };
                let cmp = format!("w_cmp(&{ea}, &{eb})");
                let t = match c {
                    "LessEqual" => format!("({cmp} != std::cmp::Ordering::Greater)"),
                    "GreaterEqual" => format!("({cmp} != std::cmp::Ordering::Less)"),
                    c => format!("({cmp} == std::cmp::Ordering::{c})"),
                };
                (format!("({t} as u8)"), 1)
            }
            _ => return unsup(format!("binary op {op:?} on wide values")),
        };
        self.set(vid, &conv(&e, ew, w));
        Ok(())
    }

    /// Storage expression of a wide place root.
    fn root_expr_w(&self, r: &Root, shadow: bool, rw: u32) -> Res<String> {
        Ok(match r {
            Root::Field(..) => self.root_expr(r, shadow),
            Root::Arr(p, v, _, off) => match off {
                Off::Never => zero(rw),
                Off::Const(i) => format!("{p}.v{v}[{i}]"),
                Off::Dyn(e) => format!(
                    "(match {e} {{ Some(p) => {p}.v{v}[p as usize], None => {} }})",
                    zero(rw)
                ),
            },
            Root::LArr(name, off) => match off {
                Off::Never => zero(rw),
                Off::Const(i) => format!("{name}[{i}]"),
                Off::Dyn(e) => format!(
                    "(match {e} {{ Some(p) => {name}[p as usize], None => {} }})",
                    zero(rw)
                ),
            },
            Root::Local(n) => n.clone(),
            Root::PArr(decl, off) => match off {
                Off::Never => zero(rw),
                Off::Const(i) => format!("{{ {decl} A[{i}] }}"),
                Off::Dyn(e) => format!(
                    "(match {e} {{ Some(p) => {{ {decl} A[p as usize] }}, None => {} }})",
                    zero(rw)
                ),
            },
            _ => return unsup("wide parameter"),
        })
    }

    /// Remember a select of a wide SSA value `base` (`v<n>`) for `fuse_select`.
    #[allow(clippy::too_many_arguments)]
    fn note_extract(
        &mut self,
        vid: ValueId,
        base: &str,
        wv: u32,
        off: &Off,
        w: u32,
        e: &str,
        stable: bool,
    ) {
        let ssa = base.len() >= 2
            && base.starts_with('v')
            && base[1..].bytes().all(|b| b.is_ascii_digit());
        if wv <= 128 || !(ssa || stable) {
            return;
        }
        let Some(off) = Self::off_opt(off) else {
            return;
        };
        self.selinfo.insert(
            vid,
            SelInfo {
                base: base.to_string(),
                rw: wv,
                off,
                w,
                guard: "true".to_string(),
                unf: e.to_string(),
            },
        );
    }

    /// Remember a read of bits of a wide SSA local (`v<n>`) as a select, for `fuse_select`.
    fn note_select(&mut self, vid: ValueId, p: &Place, e: &str) {
        let Ok(l) = self.resolve(p) else { return };
        let Root::Local(name) = &l.root else { return };
        if l.root_w <= 128
            || name.len() < 2
            || !name.starts_with('v')
            || !name[1..].bytes().all(|b| b.is_ascii_digit())
        {
            return;
        }
        let Some(off) = Self::off_opt(&l.off) else {
            return;
        };
        self.selinfo.insert(
            vid,
            SelInfo {
                base: name.clone(),
                rw: l.root_w,
                off,
                w: l.w,
                guard: "true".to_string(),
                unf: e.to_string(),
            },
        );
    }

    /// The storage expression of a read of a whole wide array element at a constant position, when
    /// the body writes nothing of that array (`alias_written`, see `plan_alias`).
    fn arr_row_alias(&mut self, p: &Place, vw: u32) -> Option<String> {
        self.alias_written.as_ref()?;
        let l = self.resolve(p).ok()?;
        let written = self.alias_written.as_ref()?;
        match (&l.root, &l.off) {
            (Root::Arr(pre, v, o, Off::Const(i)), Off::Const(0))
                if quad_arr(self.d, *o, VarId::new(*v)).is_none()
                    && l.w == l.root_w
                    && l.root_w > 128
                    && l.w == vw
                    && !self.whole_array(&l)
                    && !written.contains(&(pre.clone(), *v)) =>
            {
                Some(format!("{pre}.v{v}[{i}]"))
            }
            _ => None,
        }
    }

    pub(super) fn read_place_w(&mut self, p: &Place, vw: u32) -> Res<String> {
        let l = self.resolve(p)?;
        if matches!(l.root, Root::QF(..)) {
            // a wide two-plane field: its value plane (the fast body)
            return self.read_place(p, vw);
        }
        if xfast()
            && let Root::Arr(_, v, o, _) = &l.root
            && quad_arr(self.d, *o, VarId::new(*v)).is_some()
        {
            // an element of an array of two-plane elements: its value limbs (the fast body)
            return self.read_place(p, vw);
        }
        if self.whole_array(&l) {
            return unsup("whole unpacked array read");
        }
        if let Root::Field(pre, v, o) | Root::Arr(pre, v, o, _) = &l.root {
            self.rd.push((pre.clone(), *v, *o));
        }
        let e = if l.root_w > 128 {
            let base = self.root_expr_w(&l.root, false, l.root_w)?;
            sel_expr_w(&base, l.root_w, &l.off, l.w)
        } else {
            let base = self.root_expr(&l.root, false);
            self.sel_expr(&base, l.root_w, &l.off, l.w)
        };
        Ok(conv(&e, l.w, vw))
    }

    /// `force place = value` / `release place` of a forced native variable at a constant offset,
    /// in static code (lane v8-cal5; `carc-interp` `force_loc`/`release_loc`, `body.rs emit_force`).
    /// A force sets the region's bits of `fe`, takes the value into `fv`, raises `fa`, then stores
    /// like a blocking write (whose `force_fix` puts the forced bits back); a release clears the
    /// region's bits of `fe` and keeps the value (LRM 10.6.2). Anything else is refused and the
    /// unit goes back to the event kernel.
    pub(super) fn emit_force_static(
        &mut self,
        place: &Place,
        value: ValueId,
        kind: WriteKind,
        wide: bool,
    ) -> Res<()> {
        if self.proc.is_some() || self.fsig.is_some() || matches!(place, Place::Concat(_)) {
            return unsup("force in a dynamic process or a called function");
        }
        let l = self.resolve(place)?;
        if matches!(l.root, Root::QF(..)) {
            return self.emit_force_static_q(&l, value, kind);
        }
        let Root::Field(pre, v, o) = &l.root else {
            return unsup("force of a variable that is not a native field");
        };
        if !is_forced_native(o.index(), *v) || self.sunk.contains(&(pre.clone(), *v)) {
            return unsup("force of a native variable");
        }
        let (pre, v, rw) = (pre.clone(), *v, l.root_w);
        let c = match l.off {
            Off::Never => return Ok(()),
            Off::Const(c) if c >= 0 && (c as u64) + u64::from(l.w) <= u64::from(rw) => c,
            _ => return unsup("force of a part select at a run-time offset"),
        };
        let release = kind == WriteKind::Release;
        let (vw, val) = if release {
            (l.w, String::new())
        } else if wide {
            (self.vwd(value)?.0, self.vn(value))
        } else {
            if self.is_q(value) {
                return unsup("force of a four-state value");
            }
            (self.vw(value)?.0, self.vn(value))
        };
        let mut out = String::new();
        if rw > 128 {
            let k = kw(rw);
            let m = format!(
                "let mut m = [0u64; {k}]; w_ins(&mut m, {rw}, {c}, {w}, &w_mask([!0u64; {kw}], {w}));",
                w = l.w,
                kw = kw(l.w)
            );
            if release {
                let _ = writeln!(
                    out,
                    "if {pre}.fa{v} {{ {m} let mut any = false; for i in 0..{k} {{ {pre}.fe{v}[i] &= !m[i]; any |= {pre}.fe{v}[i] != 0; }} {pre}.fa{v} = any; }}"
                );
            } else {
                let nv = conv(&val, vw, l.w);
                let _ = writeln!(
                    out,
                    "{{ {m} let mut x = [0u64; {k}]; w_ins(&mut x, {rw}, {c}, {w}, &{a}); for i in 0..{k} {{ {pre}.fe{v}[i] |= m[i]; {pre}.fv{v}[i] = ({pre}.fv{v}[i] & !m[i]) | (x[i] & m[i]); }} {pre}.fa{v} = true; }}",
                    w = l.w,
                    a = as_arr(&nv, l.w)
                );
            }
        } else {
            let t = ty(rw);
            let m = lit(mask_u128(!0, l.w) << c, rw);
            if release {
                let _ = writeln!(
                    out,
                    "if {pre}.fa{v} {{ {pre}.fe{v} &= !{m}; {pre}.fa{v} = {pre}.fe{v} != 0; }}"
                );
            } else {
                let nv = conv(&val, vw, l.w);
                let _ = writeln!(
                    out,
                    "{{ let x = (({nv} as {t}) << {c}) & {m}; {pre}.fe{v} |= {m}; {pre}.fv{v} = ({pre}.fv{v} & !{m}) | x; {pre}.fa{v} = true; }}"
                );
            }
        }
        if !release {
            let s = if rw > 128 {
                self.store_w(place, &val, vw, false)?
            } else {
                self.store(place, &val, vw, false)?
            };
            out.push_str(&s);
        }
        self.out.push_str(&out);
        Ok(())
    }

    /// [`Fast::write_store`] of a wide value or into a wide variable: the whole select when it lies inside its
    /// window, else one single-bit store per bit of the select that is inside (LRM 11.5.1).
    fn write_store_w(&mut self, place: &Place, value: ValueId, vw: u32, nba: bool) -> Res<()> {
        let Some(cl) = self.nested_clip(place)? else {
            let s = self.store_w(place, &self.vn(value), vw, nba)?;
            self.out.push_str(&s);
            return Ok(());
        };
        let (w, w0) = (cl.w, cl.w0);
        if w > 128 {
            return unsup(
                "part select of a select that may be partly outside the first, wider than 128 bits",
            );
        }
        let bit_off = match &cl.idx {
            Off::Never => return Ok(()),
            Off::Const(c) => Off::Dyn(format!(
                "(if {c}i64 + kk >= 0 && {c}i64 + kk < {w0}i64 {{ Some({c}i64 + kk) }} else {{ None }})"
            )),
            Off::Dyn(e) => Off::Dyn(format!(
                "(match {e} {{ Some(i) if i + kk >= 0 && i + kk < {w0}i64 => Some(i + kk), _ => None }})"
            )),
        };
        let mut bl = cl.base.clone();
        bl.off = bl.off.clone().add(bit_off);
        bl.w = 1;
        bl.pty = Pty::Raw;
        let vn = self.vn(value);
        let bit = if vw > 128 {
            format!("w_get(&{vn}, {vw}, kk, 1)")
        } else {
            format!("(((({vn}) as u128) >> kk) & 1)")
        };
        let stmt = if matches!(bl.root, Root::QF(..)) {
            self.store_loc(bl, &bit, 1, nba)?
        } else {
            self.store_w_loc(bl, &bit, 1, nba)?
        };
        let looped = format!("for kk in 0i64..{w}i64 {{\n{stmt}}}\n");
        match &cl.idx {
            Off::Dyn(e) => {
                let normal = self.store_w(place, &vn, vw, nba)?;
                let _ = write!(
                    self.out,
                    "if matches!({e}, Some(i) if i >= 0 && i + {w}i64 <= {w0}i64) {{\n{normal}}} else {{\n{looped}}}\n"
                );
            }
            _ => self.out.push_str(&looped),
        }
        Ok(())
    }

    pub(super) fn store_w(&mut self, p: &Place, val: &str, vw: u32, nba: bool) -> Res<String> {
        if let Place::Concat(ps) = p {
            // `{a, b} = v`: the first part takes the most significant bits; every part is cut
            // out of the value (as limbs) and stored by the path of its own width.
            let mut parts = Vec::new();
            for q in ps {
                let l = self.resolve(q)?;
                parts.push((q, l.w, l.root_w));
            }
            let tot: u32 = parts.iter().map(|x| x.1).sum();
            if tot == 0 || tot > max_wide() || parts.iter().any(|x| x.1 == 0) {
                return unsup("lvalue concatenation of unsupported width");
            }
            let k = kw(tot);
            let mut out = format!(
                "{{ let cv: [u64; {k}] = {};\n",
                as_arr(&conv(val, vw, tot), tot)
            );
            let mut sh = tot;
            for (q, w, root_w) in parts {
                sh -= w;
                // (a part as wide as the whole concatenation would select `cv` itself, an array)
                let part = if w <= 128 {
                    format!("(w_get(&cv, {tot}, {sh}, {w}) as {})", ty(w))
                } else {
                    sel_expr_w("cv", tot, &Off::Const(i64::from(sh)), w)
                };
                if root_w > 128 {
                    out.push_str(&self.store_w(q, &part, w, nba)?);
                } else {
                    out.push_str(&self.store(q, &part, w, nba)?);
                }
            }
            out.push_str("}\n");
            return Ok(out);
        }
        let l = self.resolve(p)?;
        if matches!(l.root, Root::QF(..)) {
            return self.store(p, val, vw, nba);
        }
        self.store_w_loc(l, val, vw, nba)
    }

    /// [`Fast::store_w`] into the resolved location `l`.
    pub(super) fn store_w_loc(&mut self, l: Loc, val: &str, vw: u32, nba: bool) -> Res<String> {
        if xfast()
            && let Root::Arr(_, v, o, _) = &l.root
            && quad_arr(self.d, *o, VarId::new(*v)).is_some()
        {
            // a two-plane array in a four-state fast body: its store sets the array's X-present bit (v8-xarr)
            return self.store_loc(l, val, vw, nba);
        }
        if matches!(l.root, Root::Const(_)) {
            return unsup("write to a wide parameter");
        }
        if nba && matches!(l.root, Root::Local(_) | Root::LArr(..)) {
            return unsup("non-blocking write to a local");
        }
        if nba && self.fsig.is_some() {
            return unsup("non-blocking write in a called function");
        }
        if self.whole_array(&l) {
            return unsup("whole unpacked array write");
        }
        let rw = l.root_w;
        if rw <= 128 {
            return unsup("narrow root written from a wide value");
        }
        let nv = conv(val, vw, l.w);
        if let Root::LArr(name, lin) = &l.root {
            return Ok(match lin {
                Off::Never => String::new(),
                Off::Const(i) => bits_stmt_w(&format!("{name}[{i}]"), &l.off, l.w, rw, &nv, false),
                Off::Dyn(e) => format!(
                    "if let Some(p) = {e} {{ let ex = &mut {name}[p as usize];\n{} }}\n",
                    bits_stmt_w("(*ex)", &l.off, l.w, rw, &nv, false)
                ),
            });
        }
        if let Root::Arr(pre, v, o, lin) = &l.root {
            if nba {
                // queued as (position, value, mask) limb arrays, applied by the commit pass
                self.wr.push((pre.clone(), *v, *o, true, false));
                let k = kw(rw);
                let (xv, mv) = match &l.off {
                    Off::Const(0) if l.w == rw => {
                        (nv.clone(), format!("w_mask([!0u64; {k}], {rw})"))
                    }
                    Off::Const(c) if *c >= 0 && (*c as u64) + u64::from(l.w) <= u64::from(rw) => (
                        format!(
                            "{{ let mut x = [0u64; {k}]; w_ins(&mut x, {rw}, {c}, {}, &{}); x }}",
                            l.w,
                            as_arr(&nv, l.w)
                        ),
                        format!(
                            "{{ let mut x = [0u64; {k}]; w_ins(&mut x, {rw}, {c}, {}, &w_mask([!0u64; {}], {})); x }}",
                            l.w,
                            kw(l.w),
                            l.w
                        ),
                    ),
                    Off::Never => (zero(rw), zero(rw)),
                    // The bit position is known at run time (`q[s][i*32 +: 32] <= ..`): the value
                    // and the mask are built where it is, `w_ins` clips what falls outside.
                    Off::Dyn(e) => {
                        let (e, kv) = (e.clone(), kw(l.w));
                        let ent = |p: &str| {
                            format!(
                                "{{ let mut xv = [0u64; {k}]; w_ins(&mut xv, {rw}, lb, {w}, &{nva}); let mut mv = [0u64; {k}]; w_ins(&mut mv, {rw}, lb, {w}, &w_mask([!0u64; {kv}], {w})); {qpe}{pre}.q{v}.push(({p}, xv, mv)); }}\n",
                                qpe = self.qpend(pre, *v),
                                w = l.w,
                                nva = as_arr(&nv, l.w)
                            )
                        };
                        let body = match lin {
                            Off::Never => String::new(),
                            Off::Const(p) => ent(&format!("{p}usize")),
                            Off::Dyn(le) => {
                                format!("if let Some(p) = {le} {{ {} }}\n", ent("p as usize"))
                            }
                        };
                        return Ok(format!("if let Some(lb) = {e} {{ {body} }}\n"));
                    }
                    _ => return unsup("non-blocking write to a dynamic part of an array element"),
                };
                let ent = |p: &str| {
                    format!(
                        "{}{pre}.q{v}.push(({p}, {xv}, {mv}));\n",
                        self.qpend(pre, *v)
                    )
                };
                return Ok(match lin {
                    Off::Never => String::new(),
                    Off::Const(p) => ent(&format!("{p}usize")),
                    Off::Dyn(e) => format!("if let Some(p) = {e} {{ {} }}\n", ent("p as usize")),
                });
            }
            self.wr.push((pre.clone(), *v, *o, false, false));
            return Ok(match lin {
                Off::Never => String::new(),
                Off::Const(i) => {
                    bits_stmt_w(&format!("{pre}.v{v}[{i}]"), &l.off, l.w, rw, &nv, false)
                }
                Off::Dyn(e) => format!(
                    "if let Some(p) = {e} {{ let ex = &mut {pre}.v{v}[p as usize];\n{} }}\n",
                    bits_stmt_w("(*ex)", &l.off, l.w, rw, &nv, false)
                ),
            });
        }
        let is_direct = nba
            && matches!(&l.root, Root::Field(pre, v, _)
                if self.direct.iter().any(|(p, i, _)| p == pre && i == v));
        let fix = match &l.root {
            Root::Field(pre, v, o) if is_forced_native(o.index(), *v) => {
                if self.sunk.contains(&(pre.clone(), *v)) {
                    return unsup("write of a forced variable held in a local");
                }
                if nba && std::env::var_os("CARC_NO_FORCE_NBA").is_some() {
                    return unsup("non-blocking write of a forced variable");
                }
                if nba && !is_direct {
                    String::new()
                } else {
                    force_fix(pre, *v, rw)
                }
            }
            _ => String::new(),
        };
        if let Root::Field(pre, v, o) = &l.root {
            self.wr.push((
                pre.clone(),
                *v,
                *o,
                nba && !is_direct,
                self.multi || l.w != l.root_w,
            ));
        }
        let x = match &l.root {
            Root::Field(pre, v, _) if is_direct && self.inplace.contains(&(pre.clone(), *v)) => {
                self.root_expr(&l.root, false)
            }
            Root::Field(pre, v, _) if is_direct => dname(pre, *v),
            r => self.root_expr(r, nba),
        };
        let sunk =
            matches!(&l.root, Root::Field(pre, v, _) if self.sunk.contains(&(pre.clone(), *v)));
        Ok(format!(
            "{}{fix}",
            bits_stmt_w(&x, &l.off, l.w, rw, &nv, sunk)
        ))
    }
}

/// Append the statements that OR the canonical scalar `v` (`x <= 128` bits) into the zeroed limbs `r`
/// at bit `sh` (`n` limbs): constant limb and shift, at most three limb updates.
fn cat_piece(s: &mut String, v: &str, x: u32, sh: u32, n: usize) {
    let (q, b) = ((sh / 64) as usize, sh % 64);
    debug_assert!(q < n && sh + x <= n as u32 * 64);
    if x <= 64 {
        let e = format!("(({v}) as u64)");
        let lo = if b == 0 {
            e.clone()
        } else {
            format!("({e} << {b})")
        };
        let _ = write!(s, "r[{q}] |= {lo}; ");
        if b + x > 64 {
            let _ = write!(s, "r[{}] |= {e} >> {}; ", q + 1, 64 - b);
        }
    } else {
        let _ = write!(s, "{{ let t = ({v}) as u128; r[{q}] |= (t << {b}) as u64; ");
        let _ = write!(s, "r[{}] |= ((t << {b}) >> 64) as u64; ", q + 1);
        if b + x > 128 {
            let _ = write!(s, "r[{}] |= (t >> {}) as u64; ", q + 2, 128 - b);
        }
        s.push_str("} ");
    }
}

/// `v` (an expression of width `w`) as an array of words.
fn as_arr(v: &str, w: u32) -> String {
    if w > 128 {
        v.to_string()
    } else {
        format!("w_from::<{}>(({v}) as u128)", kw(w))
    }
}

/// Expression (type for `w`) selecting bits of the wide value `base` (width `rw`); bits outside
/// read 0.
pub(super) fn sel_expr_w(base: &str, rw: u32, off: &Off, w: u32) -> String {
    let sel = |l: &str| {
        if w > 128 {
            format!("w_sel::<{}>(&{base}, {rw}, {l}, {w})", kw(w))
        } else {
            // at most three limbs, no intermediate array (`w_get`)
            format!("(w_get(&{base}, {rw}, {l}, {w}) as {})", ty(w))
        }
    };
    match off {
        Off::Never => zero(w),
        Off::Const(0) if w == rw => base.to_string(),
        Off::Const(l) => sel(&l.to_string()),
        Off::Dyn(e) => format!(
            "(match {e} {{ Some(lb) => {}, None => {} }})",
            sel("lb"),
            zero(w)
        ),
    }
}

/// Statement storing `nv` (width `w`) at bit offset `off` of the wide lvalue `x` (width `rw`).
fn bits_stmt_w(x: &str, off: &Off, w: u32, rw: u32, nv: &str, sunk: bool) -> String {
    match off {
        Off::Never => String::new(),
        Off::Const(_) if sunk => format!("let {x} = {nv};\n"),
        Off::Const(0) if w == rw => format!("{x} = {nv};\n"),
        // at most 128 bits: `w_put` writes up to three limbs directly
        Off::Const(o) if w <= 128 => format!("w_put(&mut {x}, {rw}, {o}, {w}, ({nv}) as u128);\n"),
        Off::Dyn(e) if w <= 128 => {
            format!("if let Some(lb) = {e} {{ w_put(&mut {x}, {rw}, lb, {w}, ({nv}) as u128); }}\n")
        }
        Off::Const(o) => format!("w_ins(&mut {x}, {rw}, {o}, {w}, &{});\n", as_arr(nv, w)),
        Off::Dyn(e) => format!(
            "if let Some(lb) = {e} {{ w_ins(&mut {x}, {rw}, lb, {w}, &{}); }}\n",
            as_arr(nv, w)
        ),
    }
}

/// Helpers of wide values, included in every generated crate beside `PRELUDE_PURE`.
pub(crate) const PRELUDE_WIDE: &str = r#"
#[inline(always)]
pub fn w_from<const N: usize>(x: u128) -> [u64; N] {
    let mut r = [0u64; N];
    if N > 0 { r[0] = x as u64; }
    if N > 1 { r[1] = (x >> 64) as u64; }
    r
}
/// A shift amount held in more than 128 bits: its low 128 bits, or all ones when a higher bit is set.
#[inline(always)]
pub fn w_shamt(a: &[u64]) -> u128 {
    let mut i = 2;
    while i < a.len() {
        if a[i] != 0 { return u128::MAX; }
        i += 1;
    }
    w_lo(a)
}
#[inline(always)]
pub fn w_lo(a: &[u64]) -> u128 {
    u128::from(a.first().copied().unwrap_or(0)) | (u128::from(a.get(1).copied().unwrap_or(0)) << 64)
}
#[inline(always)]
pub fn w_mask<const N: usize>(mut a: [u64; N], w: u32) -> [u64; N] {
    let k = (w / 64) as usize;
    let b = w % 64;
    if b != 0 {
        if k < N { a[k] &= (1u64 << b) - 1; }
        for x in a.iter_mut().skip(k + 1) { *x = 0; }
    } else {
        for x in a.iter_mut().skip(k) { *x = 0; }
    }
    a
}
#[inline(always)]
pub fn w_resize<const F: usize, const T: usize>(a: [u64; F], w: u32) -> [u64; T] {
    let mut r = [0u64; T];
    let n = if F < T { F } else { T };
    r[..n].copy_from_slice(&a[..n]);
    w_mask(r, w)
}
#[inline(always)]
pub fn w_sext<const F: usize, const T: usize>(a: [u64; F], wf: u32, wt: u32) -> [u64; T] {
    let neg = wf > 0 && (a[((wf - 1) / 64) as usize] >> ((wf - 1) % 64)) & 1 == 1;
    let mut r = [0u64; T];
    let n = if F < T { F } else { T };
    r[..n].copy_from_slice(&a[..n]);
    if neg {
        let mut i = wf;
        while i < wt {
            if let Some(x) = r.get_mut((i / 64) as usize) { *x |= 1u64 << (i % 64); }
            i += 1;
        }
    }
    w_mask(r, wt)
}
#[inline(always)]
pub fn w_and<const N: usize>(a: &[u64; N], b: &[u64; N]) -> [u64; N] {
    let mut r = [0u64; N];
    for i in 0..N { r[i] = a[i] & b[i]; }
    r
}
#[inline(always)]
pub fn w_or<const N: usize>(a: &[u64; N], b: &[u64; N]) -> [u64; N] {
    let mut r = [0u64; N];
    for i in 0..N { r[i] = a[i] | b[i]; }
    r
}
#[inline(always)]
pub fn w_xor<const N: usize>(a: &[u64; N], b: &[u64; N]) -> [u64; N] {
    let mut r = [0u64; N];
    for i in 0..N { r[i] = a[i] ^ b[i]; }
    r
}
#[inline(always)]
pub fn w_not<const N: usize>(a: &[u64; N]) -> [u64; N] {
    let mut r = [0u64; N];
    for i in 0..N { r[i] = !a[i]; }
    r
}
#[inline(always)]
pub fn w_nz<const N: usize>(a: &[u64; N]) -> bool {
    let mut o = 0u64;
    for x in a { o |= *x; }
    o != 0
}
#[inline(always)]
pub fn w_all<const N: usize>(a: &[u64; N], w: u32) -> bool {
    let full = w_mask([!0u64; N], w);
    *a == full
}
#[inline(always)]
pub fn w_par<const N: usize>(a: &[u64; N]) -> bool {
    let mut p = 0u32;
    for x in a { p += x.count_ones(); }
    p & 1 == 1
}
#[inline(always)]
pub fn w_cmp<const N: usize>(a: &[u64; N], b: &[u64; N]) -> std::cmp::Ordering {
    let mut i = N;
    while i > 0 {
        i -= 1;
        if a[i] != b[i] { return a[i].cmp(&b[i]); }
    }
    std::cmp::Ordering::Equal
}
#[inline(always)]
pub fn w_add<const N: usize>(a: &[u64; N], b: &[u64; N], w: u32) -> [u64; N] {
    let mut r = [0u64; N];
    let mut c = false;
    for i in 0..N {
        let (s1, c1) = a[i].overflowing_add(b[i]);
        let (s2, c2) = s1.overflowing_add(u64::from(c));
        r[i] = s2;
        c = c1 | c2;
    }
    w_mask(r, w)
}
#[inline(always)]
pub fn w_sub<const N: usize>(a: &[u64; N], b: &[u64; N], w: u32) -> [u64; N] {
    let mut r = [0u64; N];
    let mut c = false;
    for i in 0..N {
        let (s1, c1) = a[i].overflowing_sub(b[i]);
        let (s2, c2) = s1.overflowing_sub(u64::from(c));
        r[i] = s2;
        c = c1 | c2;
    }
    w_mask(r, w)
}
/// 64 bits of `a` (a canonical `wv`-bit value) starting at bit `s`; bits outside read 0.
#[inline(always)]
pub fn w_limb(a: &[u64], wv: u32, s: i64) -> u64 {
    if s >= i64::from(wv) || s <= -64 { return 0; }
    if s >= 0 {
        let q = (s / 64) as usize;
        let b = (s % 64) as u32;
        let lo = a[q] >> b;
        let hi = if b != 0 && q + 1 < a.len() { a[q + 1] << (64 - b) } else { 0 };
        lo | hi
    } else {
        a[0] << ((-s) as u32)
    }
}
/// Bits `[l +: w]` of a canonical `wv`-bit value, `w <= 128`; bits outside read 0 (`w_lo(&w_sel(..))`
/// without the array: a select inside the vector reads at most three limbs).
#[inline(always)]
pub fn w_get(a: &[u64], wv: u32, l: i64, w: u32) -> u128 {
    if l >= 0 && l + i64::from(w) <= i64::from(wv) {
        let q = (l >> 6) as usize;
        let b = (l & 63) as u32;
        let l0 = u128::from(a[q]);
        let l1 = if q + 1 < a.len() { u128::from(a[q + 1]) } else { 0 };
        let mut r = (l0 | (l1 << 64)) >> b;
        if b != 0 && w + b > 128 && q + 2 < a.len() { r |= u128::from(a[q + 2]) << (128 - b); }
        if w < 128 { r &= (1u128 << w) - 1; }
        r
    } else {
        w_lo(&w_sel::<2>(a, wv, l, w))
    }
}
#[inline(always)]
pub fn w_sel<const N: usize>(a: &[u64], wv: u32, l: i64, w: u32) -> [u64; N] {
    let mut r = [0u64; N];
    for i in 0..N { r[i] = w_limb(a, wv, l.saturating_add(64 * i as i64)); }
    w_mask(r, w)
}
/// `w_ins` of the low `w <= 128` bits of `v`: a write inside the vector touches at most three limbs
/// directly; bits outside the vector are ignored (the general path).
#[inline(always)]
pub fn w_put(dst: &mut [u64], wv: u32, l: i64, w: u32, v: u128) {
    if w == 1 && l >= 0 && l < i64::from(wv) {
        // one bit (a shift register / array of bits written bit by bit): one limb read-modify-write, no 128-bit window
        let (q, b) = ((l >> 6) as usize, (l & 63) as u32);
        dst[q] = (dst[q] & !(1u64 << b)) | (((v as u64) & 1) << b);
    } else if l >= 0 && l + i64::from(w) <= i64::from(wv) {
        let q = (l >> 6) as usize;
        let b = (l & 63) as u32;
        let m: u128 = if w >= 128 { !0 } else { (1u128 << w) - 1 };
        let v = v & m;
        let win = m << b;
        let cur = u128::from(dst[q]) | if q + 1 < dst.len() { u128::from(dst[q + 1]) << 64 } else { 0 };
        let nw = (cur & !win) | ((v << b) & win);
        dst[q] = nw as u64;
        if q + 1 < dst.len() { dst[q + 1] = (nw >> 64) as u64; }
        if b != 0 && w + b > 128 {
            let (m3, v3) = ((m >> (128 - b)) as u64, (v >> (128 - b)) as u64);
            dst[q + 2] = (dst[q + 2] & !m3) | (v3 & m3);
        }
    } else {
        w_ins(dst, wv, l, w, &w_from::<2>(v));
    }
}
/// `w_put` that says whether a stored limb differs from the one it replaced (write-time change
/// detection of a cluster output, `widechg.rs`).
#[inline(always)]
pub fn w_put_c(dst: &mut [u64], wv: u32, l: i64, w: u32, v: u128) -> bool {
    if l >= 0 && l + i64::from(w) <= i64::from(wv) {
        let q = (l >> 6) as usize;
        let b = (l & 63) as u32;
        let m: u128 = if w >= 128 { !0 } else { (1u128 << w) - 1 };
        let v = v & m;
        let win = m << b;
        let cur = u128::from(dst[q]) | if q + 1 < dst.len() { u128::from(dst[q + 1]) << 64 } else { 0 };
        let nw = (cur & !win) | ((v << b) & win);
        let mut ch = nw != cur;
        dst[q] = nw as u64;
        if q + 1 < dst.len() { dst[q + 1] = (nw >> 64) as u64; }
        if b != 0 && w + b > 128 {
            let (m3, v3) = ((m >> (128 - b)) as u64, (v >> (128 - b)) as u64);
            let o3 = dst[q + 2];
            let n3 = (o3 & !m3) | (v3 & m3);
            ch |= n3 != o3;
            dst[q + 2] = n3;
        }
        ch
    } else {
        w_ins_c(dst, wv, l, w, &w_from::<2>(v))
    }
}
/// `w_ins` that says whether a stored limb differs from the one it replaced.
#[inline(always)]
pub fn w_ins_c(dst: &mut [u64], wv: u32, l: i64, w: u32, src: &[u64]) -> bool {
    // whole limbs from a limb boundary inside the vector: a limb loop (no per-limb shifts and masks)
    if l >= 0 && (l & 63) == 0 && l + i64::from(w) <= i64::from(wv) {
        let (q, n, r) = ((l >> 6) as usize, (w >> 6) as usize, w & 63);
        let mut ch = false;
        for i in 0..n { let o = dst[q + i]; let x = src[i]; ch |= o != x; dst[q + i] = x; }
        if r != 0 {
            let m = (1u64 << r) - 1;
            let o = dst[q + n];
            let x = (o & !m) | (src[n] & m);
            ch |= o != x;
            dst[q + n] = x;
        }
        return ch;
    }
    let lo = if l < 0 { 0 } else { l };
    let hi = { let e = l.saturating_add(i64::from(w)); if e < i64::from(wv) { e } else { i64::from(wv) } };
    let mut p = lo;
    let mut ch = false;
    while p < hi {
        let q = (p / 64) as usize;
        let b = (p % 64) as u32;
        let n = { let (x, y) = (i64::from(64 - b), hi - p); if x < y { x } else { y } } as u32;
        let v = w_limb(src, w, p - l);
        let m = if n == 64 { !0u64 } else { (1u64 << n) - 1 };
        let o = dst[q];
        let nd = (o & !(m << b)) | ((v & m) << b);
        ch |= nd != o;
        dst[q] = nd;
        p += i64::from(n);
    }
    ch
}
/// Replace bits `[l +: w]` of `dst` (a `wv`-bit value) by the low `w` bits of `src`; bits outside the
/// vector are ignored.
#[inline(always)]
pub fn w_ins(dst: &mut [u64], wv: u32, l: i64, w: u32, src: &[u64]) {
    // whole limbs from a limb boundary inside the vector (struct fields of a wide bundle, constant
    // tie-offs): a limb copy loop (LLVM makes it a memcpy / memset; no `copy_from_slice`, a generic call at low opt-levels)
    if l >= 0 && (l & 63) == 0 && l + i64::from(w) <= i64::from(wv) {
        let (q, n, r) = ((l >> 6) as usize, (w >> 6) as usize, w & 63);
        for i in 0..n { dst[q + i] = src[i]; }
        if r != 0 {
            let m = (1u64 << r) - 1;
            dst[q + n] = (dst[q + n] & !m) | (src[n] & m);
        }
        return;
    }
    let lo = if l < 0 { 0 } else { l };
    // no `Ord::min`: a generic std call that stays out of line at opt-level 1
    let hi = { let e = l.saturating_add(i64::from(w)); if e < i64::from(wv) { e } else { i64::from(wv) } };
    let mut p = lo;
    while p < hi {
        let q = (p / 64) as usize;
        let b = (p % 64) as u32;
        let n = { let (x, y) = (i64::from(64 - b), hi - p); if x < y { x } else { y } } as u32;
        let v = w_limb(src, w, p - l);
        let m = if n == 64 { !0u64 } else { (1u64 << n) - 1 };
        dst[q] = (dst[q] & !(m << b)) | ((v & m) << b);
        p += i64::from(n);
    }
}
/// `>>>` of a signed value: ones shift in when the top bit (bit `w - 1`) is set.
#[inline(always)]
pub fn w_ashr<const N: usize>(a: &[u64; N], amt: u128, w: u32) -> [u64; N] {
    let neg = (a[((w - 1) >> 6) as usize] >> ((w - 1) & 63)) & 1 != 0;
    if !neg { return w_shr(a, amt, w); }
    w_mask(w_not(&w_shr(&w_mask(w_not(a), w), amt, w)), w)
}
#[inline(always)]
pub fn w_shl<const N: usize>(a: &[u64; N], amt: u128, w: u32) -> [u64; N] {
    if amt >= u128::from(w) { return [0u64; N]; }
    let (q, b) = ((amt >> 6) as usize, (amt & 63) as u32);
    let mut r = [0u64; N];
    for i in q..N {
        let lo = if b != 0 && i > q { a[i - q - 1] >> (64 - b) } else { 0 };
        r[i] = (a[i - q] << b) | lo;
    }
    w_mask(r, w)
}
#[inline(always)]
pub fn w_shr<const N: usize>(a: &[u64; N], amt: u128, w: u32) -> [u64; N] {
    if amt >= u128::from(w) { return [0u64; N]; }
    let (q, b) = ((amt >> 6) as usize, (amt & 63) as u32);
    let mut r = [0u64; N];
    for i in 0..N - q {
        let hi = if b != 0 && i + q + 1 < N { a[i + q + 1] << (64 - b) } else { 0 };
        r[i] = (a[i + q] >> b) | hi;
    }
    r
}
"#;

/// The old shifts of [`PRELUDE_WIDE`]: one `w_sel` window gather per limb, a compare ladder per limb
/// on a run-time amount (`CARC_OLD_WSHIFT=1` at generation time, for an A/B run).
const OLD_SHIFTS: &str = r#"#[inline(always)]
pub fn w_shl<const N: usize>(a: &[u64; N], amt: u128, w: u32) -> [u64; N] {
    if amt >= u128::from(w) { return [0u64; N]; }
    w_sel::<N>(a, w, -(amt as i64), w)
}
#[inline(always)]
pub fn w_shr<const N: usize>(a: &[u64; N], amt: u128, w: u32) -> [u64; N] {
    if amt >= u128::from(w) { return [0u64; N]; }
    w_sel::<N>(a, w, amt as i64, w)
}
"#;

/// The wide helpers as emitted (honours `CARC_OLD_WSHIFT`).
pub(crate) fn prelude_wide() -> String {
    if std::env::var_os("CARC_OLD_WSHIFT").is_none() {
        return PRELUDE_WIDE.to_string();
    }
    let at = PRELUDE_WIDE
        .find("#[inline(always)]\npub fn w_shl<")
        .expect("w_shl in the prelude");
    format!("{}{}", &PRELUDE_WIDE[..at], OLD_SHIFTS)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shifts_move_limbs_instead_of_gathering_windows() {
        let at = PRELUDE_WIDE.find("pub fn w_shl<").unwrap();
        assert!(
            !PRELUDE_WIDE[at..].contains("w_sel"),
            "w_shl/w_shr still use w_sel"
        );
    }

    #[test]
    fn the_old_shifts_are_kept_for_the_ab_switch() {
        // (the env var is process-wide: only read here, never set)
        let old = format!(
            "{}{}",
            &PRELUDE_WIDE[..PRELUDE_WIDE
                .find("#[inline(always)]\npub fn w_shl<")
                .unwrap()],
            OLD_SHIFTS
        );
        assert!(old.contains("w_sel::<N>(a, w, -(amt as i64), w)"));
        assert!(old.ends_with("}\n"));
    }
}
