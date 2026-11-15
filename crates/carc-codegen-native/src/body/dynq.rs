// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Typed four-state values in the dynamic process bodies (lane v8-xdyn).
//!
//! The event-driven emitter (`body.rs`) types a two-state value of 1..=128 bits as an integer (`tv`)
//! and everything else as a `BitVec`. In a four-state design that left every `reg [31:0]` read, every
//! operator and every branch of a testbench process on heap-capable vectors. A four-state value of
//! 1..=[`QMAX`] bits is now one `Qn<T, W>` local (`carcilator_rt::native::qp`; both planes in the
//! width's own integer type), the operators are its methods (the formulas of the static four-state
//! bodies, `fast/quad.rs`, checked against `ops` by `tests/qp_diff.rs`), a branch on it follows
//! LRM 12.4 (`truth()`: an X or Z condition takes the `x_is` side), and a read or store of a native
//! two-plane field goes through `fast/qfield.rs` without a `BitVec`.
//!
//! Everything this module does not handle keeps the old route: [`Em::vn`] converts a `Qn` to the
//! `BitVec` the other emitters expect (`to_bv`), [`Em::assign`] converts a `BitVec` result back
//! (`from_bv`). `CARC_NO_DYNQ=1` (generation time) turns the typing off.

use super::*;
use crate::fast::quad::{plane_ty, qlit, qmax, qpath, targs};
use crate::fast::{MAX_QUAD, Off, qfield, ty as tyn};

/// `CARC_NO_DYNQ=1`: four-state dynamic values stay `BitVec`s.
fn no_dynq() -> bool {
    static OFF: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *OFF.get_or_init(|| std::env::var_os("CARC_NO_DYNQ").is_some())
}

/// `CARC_DYNQ_OFF=store,ops,...`: switch single parts off (bisecting a miscompile).
fn off(part: &str) -> bool {
    static OFF: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    OFF.get_or_init(|| std::env::var("CARC_DYNQ_OFF").unwrap_or_default())
        .split(',')
        .any(|p| p == part)
}

/// The bit offset of an `Option<i64>` expression the resolver wrote.
fn off_of(idx: &str) -> Off {
    if idx == "None" {
        return Off::Never;
    }
    match idx
        .strip_prefix("Some(")
        .and_then(|r| r.strip_suffix("i64)"))
        .and_then(|r| r.parse::<i64>().ok())
    {
        Some(c) => Off::Const(c),
        None => Off::Dyn(idx.to_string()),
    }
}

impl<'a, 'b> Em<'a, 'b> {
    /// `Some((width, signed))` when SSA value `v` is held as a `Qn`: a four-state bit vector of
    /// 1..=[`QMAX`] bits.
    pub(crate) fn tq(&self, v: ValueId) -> Option<(u32, bool)> {
        if !self.cx.typed || no_dynq() || matches!(self.body.values[v].op, Op::Write { .. }) {
            return None;
        }
        match self.rtv(self.body.values[v].ty) {
            Ok(Rt::Bits {
                w,
                signed,
                four: true,
            }) if (1..=qmax()).contains(&w) => Some((w, signed)),
            _ => None,
        }
    }

    /// Width and signedness of a value held as a `Qn` or as an integer.
    fn qw(&self, v: ValueId) -> Option<(u32, bool)> {
        self.tq(v).or_else(|| self.tv(v))
    }

    /// The value as a `Qn` of its own width (an integer is a known `Qn`).
    fn qxo(&self, v: ValueId) -> Option<String> {
        if self.tq(v).is_some() {
            return Some(self.fld(v));
        }
        let (w, _) = self.tv(v)?;
        Some(format!(
            "{}::raw({} as {}, 0)",
            qpath(w),
            self.fld(v),
            tyn(w)
        ))
    }

    /// The value as a `Qn` of `m` bits: cut, or zero extended (sign extended when `signed`).
    fn qexto(&self, v: ValueId, m: u32, signed: bool) -> Option<String> {
        let (w, _) = self.qw(v)?;
        let e = self.qxo(v)?;
        Some(if w == m {
            e
        } else {
            format!(
                "{e}.{}{}()",
                if signed && m > w { "sext" } else { "ext" },
                targs(m)
            )
        })
    }

    /// `Qn` conversions of a `Qn` expression `e` of `from` bits to `w` bits.
    fn to_w(e: String, from: u32, w: u32) -> String {
        if from == w {
            e
        } else {
            format!("{e}.ext{}()", targs(w))
        }
    }

    /// Emit `vid` over typed four-state values. The result is a `Qn` (`tq`), or an integer when the
    /// result type is two-state and an operand is a `Qn` (the value plane: X and Z read 0, as
    /// `ops::fit(.., four = false)`). `false`: not handled, the `BitVec` path emits it.
    pub(crate) fn emit_typed_q(&mut self, vid: ValueId, vd: &ValueDef) -> Res<bool> {
        if off("ops") {
            return Ok(false);
        }
        let (w, four) = match (self.tq(vid), self.tv(vid)) {
            (Some((w, _)), _) => (w, true),
            (None, Some((w, _))) => {
                let mut any = false;
                vd.op.operands(&mut |u| any |= self.tq(u).is_some());
                if !any || matches!(vd.op, Op::Read(_) | Op::Const(_)) {
                    return Ok(false);
                }
                (w, false)
            }
            _ => return Ok(false),
        };
        // a window on a lazily read value has no local to read from
        let lazy = |v: &ValueId| {
            self.lazy_expr.contains_key(v)
                || self.lazy_wide.contains_key(v)
                || self.lazy_win.contains_key(v)
                || self.qwin.contains_key(v)
        };
        let e: String = match &vd.op {
            Op::Const(Const::Bits(b)) => qlit(w, &b.value, &b.unknown),
            Op::Read(p) => match self.read_typed_q(p, w)? {
                Some(e) => e,
                None => return Ok(false),
            },
            Op::Un(op, a) => {
                let (Some((wa, _)), Some(x)) = (self.qw(*a), self.qxo(*a)) else {
                    return Ok(false);
                };
                use carc_ir::UnOp::*;
                let (e, from) = match op {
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
                Self::to_w(e, from, w)
            }
            Op::Bin(op, a, b) => {
                let (Some((wa, sa)), Some((wb, sb))) = (self.qw(*a), self.qw(*b)) else {
                    return Ok(false);
                };
                let signed = sa && sb;
                let name = format!("{op:?}");
                let m = wa.max(wb);
                match name.as_str() {
                    "Add" | "Sub" | "Mul" | "Div" | "Mod" | "And" | "Or" | "Xor" | "Xnor"
                    | "Eq" | "Ne" | "CaseEq" | "CaseNe" | "WildEq" | "WildNe" | "Lt" | "Le"
                    | "Gt" | "Ge" => {
                        let (Some(x), Some(y)) =
                            (self.qexto(*a, m, signed), self.qexto(*b, m, signed))
                        else {
                            return Ok(false);
                        };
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
                        let sg = if matches!(f, "div" | "rem") {
                            format!(", {signed}")
                        } else {
                            String::new()
                        };
                        Self::to_w(format!("{x}.{f}({y}{sg})"), from, w)
                    }
                    "Shl" | "Shr" | "AShr" => {
                        let (Some(x), Some(y)) = (self.qxo(*a), self.qxo(*b)) else {
                            return Ok(false);
                        };
                        let f = match name.as_str() {
                            "Shl" => "shl",
                            "Shr" => "shr",
                            _ if sa => "shrs",
                            _ => "shr",
                        };
                        Self::to_w(format!("{x}.{f}({y})"), wa, w)
                    }
                    "LogAnd" | "LogOr" | "LogImpl" | "LogEquiv" => {
                        let (Some(x), Some(y)) = (self.qxo(*a), self.qxo(*b)) else {
                            return Ok(false);
                        };
                        let f = match name.as_str() {
                            "LogAnd" => "log_and",
                            "LogOr" => "log_or",
                            "LogImpl" => "log_impl",
                            _ => "log_equiv",
                        };
                        Self::to_w(format!("{x}.{f}({y})"), 1, w)
                    }
                    // power: no plane formula, `ops::bin` on the vectors
                    _ => {
                        let (Some(x), Some(y)) = (self.qxo(*a), self.qxo(*b)) else {
                            return Ok(false);
                        };
                        format!(
                            "{}::{}::<{}, {wb}, {}, {w}>(Bop::{op:?}, {x}, {sa}, {y}, {sb}, {four})",
                            qpath(wa),
                            crate::fast::quad::bin_bv_fn(),
                            plane_ty(wb),
                            plane_ty(w),
                        )
                    }
                }
            }
            Op::Concat(vs) => {
                let mut tot = 0u32;
                for v in vs {
                    let Some((x, _)) = self.qw(*v) else {
                        return Ok(false);
                    };
                    tot += x;
                }
                if tot == 0 || tot > qmax() {
                    return Ok(false);
                }
                // the first part is the most significant
                let mut e = format!("{}::zero()", qpath(tot));
                let mut at = 0u32;
                for v in vs.iter().rev() {
                    let (Some((x, _)), Some(q)) = (self.qw(*v), self.qxo(*v)) else {
                        return Ok(false);
                    };
                    e = format!("{e}.put({q}, {at})");
                    at += x;
                }
                Self::to_w(e, tot, w)
            }
            Op::Replicate(a, n) => {
                let (Some((wa, _)), Some(x)) = (self.qw(*a), self.qxo(*a)) else {
                    return Ok(false);
                };
                let tot = wa * *n;
                if tot == 0 || tot > qmax() {
                    return Ok(false);
                }
                Self::to_w(format!("{}::rep({x}, {n})", qpath(tot)), tot, w)
            }
            Op::Extract { value, lsb, width } => {
                if lazy(value) {
                    return Ok(false);
                }
                let (Some(_), Some(x)) = (self.qw(*value), self.qxo(*value)) else {
                    return Ok(false);
                };
                let e = match off_of(&self.idx_expr(*lsb)) {
                    Off::Const(c) => format!("{x}.sel{}({c}i64)", targs(*width)),
                    Off::Never => format!("{}::all_x()", qpath(*width)),
                    Off::Dyn(i) => format!("{x}.extract{}({i})", targs(*width)),
                };
                Self::to_w(e, *width, w)
            }
            Op::ZExt(a) | Op::Trunc(a) | Op::Cast(a) => {
                let (Some((wa, _)), Some(x)) = (self.qw(*a), self.qxo(*a)) else {
                    return Ok(false);
                };
                Self::to_w(x, wa, w)
            }
            Op::SExt(a) => {
                let Some(x) = self.qxo(*a) else {
                    return Ok(false);
                };
                format!("{x}.sext{}()", targs(w))
            }
            Op::Mux(c, a, b) => {
                let (Some((wc, _)), Some(cx)) = (self.qw(*c), self.qxo(*c)) else {
                    return Ok(false);
                };
                let (Some(x), Some(y)) = (self.qexto(*a, w, false), self.qexto(*b, w, false))
                else {
                    return Ok(false);
                };
                format!(
                    "{}::mux::<{}, {wc}>({cx}, {x}, {y})",
                    qpath(w),
                    plane_ty(wc)
                )
            }
            _ => return Ok(false),
        };
        let n = self.fld(vid);
        if four {
            let _ = writeln!(self.out, "{n} = {e};");
        } else {
            let _ = writeln!(self.out, "{n} = ({e}).known_v();");
        }
        Ok(true)
    }

    /// A `Qn` read of a native two-plane variable (whole or bit-selected), `None` for any other place
    /// (a kernel cell is read as a `BitVec` and converted by `assign`).
    fn read_typed_q(&mut self, p: &Place, w: u32) -> Res<Option<String>> {
        if matches!(p, Place::Concat(_)) || self.scalar_of(p).is_some() || off("read") {
            return Ok(None);
        }
        let pr = self.resolve(p)?;
        let Some((i, _)) = pr.native else {
            return Ok(None);
        };
        let Some(qw) = self.nq(i) else {
            return Ok(None);
        };
        if pr.val
            || (!pr.elems.is_empty() && !pr.narr)
            || !pr.dsteps.is_empty()
            || !pr.pre.is_empty()
            || pr.net.is_some()
        {
            return Ok(None);
        }
        if pr.narr && pr.elems.len() != 1 {
            return unsup(format!("NATARR:{i}"));
        }
        let cell = if pr.narr {
            format!("w.sd.v{i}[e0]")
        } else {
            format!("w.sd.v{i}")
        };
        let packed = qw <= MAX_QUAD;
        let lw = if pr.lsb.is_some() { pr.width } else { qw };
        // a scalar of the top struct the plan splits is two fields (`qv<N>`, `qx<N>`, lane v8-xsplit): read in place
        let split = !pr.narr && crate::fast::qsplit_w(i).is_some();
        let e = match &pr.lsb {
            None if split && packed => qfield::read_split("w.sd", i, qw),
            None if split => qfield::read_planes("w.sd", i, qw, &Off::Const(0), qw),
            None if packed => qfield::read_packed(&cell, qw),
            None => qfield::read_limbs(&cell, qw, &Off::Const(0), qw),
            Some(l) => {
                let off = off_of(l);
                if split && !packed {
                    qfield::read_planes("w.sd", i, qw, &off, lw)
                } else if packed {
                    let b = if split {
                        qfield::read_split("w.sd", i, qw)
                    } else {
                        qfield::read_packed(&cell, qw)
                    };
                    match off {
                        Off::Const(c) => format!("{b}.sel{}({c}i64)", targs(lw)),
                        Off::Never => format!("{}::all_x()", qpath(lw)),
                        Off::Dyn(x) => format!("{b}.extract{}({x})", targs(lw)),
                    }
                } else {
                    qfield::read_limbs(&cell, qw, &off, lw)
                }
            }
        };
        let e = Self::to_w(e, lw, w);
        if !pr.narr {
            return Ok(Some(e));
        }
        // an element out of range (or an unknown index) reads X (LRM 7.4.6)
        let l = format!("p{}", self.next_label());
        let lines = pr.resolve_lines(&l);
        let oob = format!("{}::all_x()", qpath(w));
        let lines = lines.replace(&format!("break '{l} }}"), &format!("break '{l} {oob} }}"));
        Ok(Some(format!("'{l}: {{ {lines} {e} }}")))
    }

    /// A store of a typed value into a native two-plane variable (whole or bit-selected, blocking or
    /// non-blocking): both planes are written in place, no `BitVec`. `false`: not this shape, the
    /// generic store takes it.
    pub(crate) fn emit_store_typed_q(
        &mut self,
        place: &Place,
        value: ValueId,
        kind: WriteKind,
    ) -> Res<bool> {
        if no_dynq() || off("store") || !self.cx.typed || self.qw(value).is_none() {
            return Ok(false);
        }
        let nba = match kind {
            WriteKind::Blocking | WriteKind::ProcAssign => false,
            WriteKind::NonBlocking { delay: None } => true,
            _ => return Ok(false),
        };
        if matches!(place, Place::Concat(_)) {
            return Ok(false);
        }
        let pr = self.resolve(place)?;
        if pr.val
            || (!pr.elems.is_empty() && !pr.narr)
            || !pr.dsteps.is_empty()
            || !pr.pre.is_empty()
            || pr.net.is_some()
            || pr.plain_local
            || pr.nonbit
        {
            return Ok(false);
        }
        let Some((i, _)) = pr.native else {
            return Ok(false);
        };
        let Some(qw) = self.nq(i) else {
            return Ok(false);
        };
        let def = self.cx.d.insts[carc_ir::InstId::new(self.cx.cur)]
            .def
            .index();
        // one element of an array: a blocking store may select bits of it (the testbench loader `mem[i][7:0] = x`, lane
        // v9-c906: the element is read, merged and written back as two planes in place, no `BitVec`); a bit of an element
        // queued for the NBA region takes the generic store (`CARC_NO_DYNQ_ELEMBITS=1`: the generic store for both)
        if pr.narr
            && (pr.elems.len() != 1
                || (pr.lsb.is_some()
                    && (nba || std::env::var_os("CARC_NO_DYNQ_ELEMBITS").is_some())))
        {
            return Ok(false);
        }
        // a forced variable takes the generic store, which puts the forced bits back; a variable the
        // static side shadows (`np`) is brought up to date there too
        if crate::fast::is_forced_native(def, i) || (!pr.narr && crate::fast::np_synced(def, i)) {
            return Ok(false);
        }
        let Some(c) = pr.notify else {
            return Ok(false);
        };
        let sw = if pr.lsb.is_some() { pr.width } else { qw };
        if sw == 0 || sw > qw {
            return Ok(false);
        }
        let Some(q) = self.qexto(value, sw, false) else {
            return Ok(false);
        };
        let packed = qw <= MAX_QUAD;
        let l = format!("p{}", self.next_label());
        let lines = pr.resolve_lines(&l);
        let cell = if pr.narr {
            format!("w.sd.v{i}[e0]")
        } else {
            format!("w.sd.v{i}")
        };
        // a scalar of the top struct the plan splits is two fields (`qv<N>`, `qx<N>`, lane v8-xsplit): both planes are
        // written in place and the X-present bitmap follows
        let split = !pr.narr && crate::fast::qsplit_w(i).is_some();
        // reducer instrument (`tests/xspec.rs`): the selected bits land at bit 0 whatever the select says
        let lbn = if pr.narr && std::env::var_os("CARC_DYNQ_ELEMBITS_UNSAFE").is_some() {
            "0i64"
        } else {
            "lb"
        };
        let store = match (&pr.lsb, packed) {
            (None, true) if split => qfield::write_split("w.sd", i, "q"),
            (None, false) if split => qfield::write_planes("w.sd", i, "q"),
            (Some(_), true) if split => qfield::write_split_bits("w.sd", i, qw, "lb", "q"),
            (Some(_), false) if split => qfield::write_planes_bits("w.sd", i, qw, "lb", "q"),
            (None, true) => qfield::write_packed(&cell, qw, "q"),
            (None, false) => qfield::write_limbs(&cell, "q"),
            (Some(_), true) => qfield::write_packed_bits(&cell, qw, lbn, "q"),
            (Some(_), false) => qfield::write_limbs_bits(&cell, qw, lbn, "q"),
        };
        let dirty = if self.cx.dirty.contains(&(c as usize)) {
            format!(" k.dirty_in({c});")
        } else {
            String::new()
        };
        let sync = if pr.narr && crate::fast::arr_synced(def, i) {
            format!(
                " {}",
                crate::fast::arr_sync_call(def, i, "w.sd", Some("e0 as usize"))
            )
        } else {
            String::new()
        };
        // A store of the value the variable already holds is not a change: the waiters are told nothing and the notification
        // (a `BitVec` built from the planes, a walk over the waiters) is not made. The old value is read only while something
        // waits. `CARC_NO_NOTIFY_SKIP=1` (generation time) notifies every store.
        let skip = std::env::var_os("CARC_NO_NOTIFY_SKIP").is_none();
        let mut pre_old = String::new();
        let tail = if pr.narr {
            // the element may hold X now (the array's bit of the X-present bitmap)
            let xa = crate::fast::xarr_set_elem_ev("w.sd", i, "e0 as usize");
            format!("{xa}{dirty}{sync}")
        } else {
            let back = if split && packed {
                qfield::read_split("w.sd", i, qw)
            } else if split {
                qfield::read_planes("w.sd", i, qw, &Off::Const(0), qw)
            } else if packed {
                qfield::read_packed(&cell, qw)
            } else {
                qfield::read_limbs(&cell, qw, &Off::Const(0), qw)
            };
            // a narrow variable is told from its planes, no `BitVec` built (`CARC_NO_TBQ=1` builds it)
            let tell = |nb: &str| {
                if crate::fast::tbq_on() && qw <= crate::fast::MAX_QUAD {
                    format!(
                        "k.notify_q({c}, {qw}, (({nb}).v as u128) | ((({nb}).u as u128) << {qw}));"
                    )
                } else {
                    format!("k.notify({c}, &({nb}).to_bv());")
                }
            };
            if skip {
                pre_old =
                    format!("let ob = if k.watched({c}) {{ Some({back}) }} else {{ None }}; ");
                format!(
                    "if let Some(ob) = ob {{ let nb = {back}; if ob != nb {{ {} }} }}{dirty}",
                    tell("nb")
                )
            } else {
                format!(
                    "if k.watched({c}) {{ let nb = {back}; {} }}{dirty}",
                    tell("nb")
                )
            }
        };
        if !nba {
            let _ = writeln!(
                self.out,
                "'{l}: {{ {lines} let q = {q}; {pre_old}{store} {tail} }}"
            );
        } else if packed && !pr.narr {
            // a typed queue entry (no box): the planes packed into one `u128`
            let t = tyn(2 * sw);
            let _ = t;
            let lbv = if pr.lsb.is_some() { "lb" } else { "0i64" };
            let _ = writeln!(
                self.out,
                "'{l}: {{ {lines} let q = {q}; k.nba_t(|w: &mut World, k: &mut Kernel<World>, nv: u128, lb: i64| {{ let q = {}::from_packed(nv); {pre_old}{store} {tail} }}, (q.v as u128) | ((q.u as u128) << {sw}), {lbv}); }}",
                qpath(sw)
            );
        } else {
            let _ = writeln!(
                self.out,
                "'{l}: {{ {lines} let q = {q}; k.nba(Box::new(move |w: &mut World, k: &mut Kernel<World>| {{ {pre_old}{store} {tail} }})); }}"
            );
        }
        Ok(true)
    }

    /// The `Qn` conditions of a `case` over typed values (`None`: the generic `BitVec` code).
    pub(crate) fn switch_typed_q(
        &self,
        value: ValueId,
        cases: &[(carc_ir::CaseLabel, carc_ir::BlockId)],
        cm: CaseMode,
    ) -> Option<Vec<Vec<String>>> {
        let (wv, _) = self.qw(value)?;
        if off("switch") {
            return None;
        }
        if self.tq(value).is_none()
            && !cases.iter().any(|(l, _)| {
                l.items
                    .iter()
                    .any(|it| matches!(it, CaseItem::Value(i) if self.tq(*i).is_some()))
            })
        {
            // all integers: the integer code compares them
            return None;
        }
        let m = match cm {
            CaseMode::Case => 0u8,
            CaseMode::CaseZ => 1,
            CaseMode::CaseX => 2,
            CaseMode::Inside => 3,
        };
        let mut out = Vec::new();
        for (label, _) in cases {
            let mut cs = Vec::new();
            for it in &label.items {
                let CaseItem::Value(i) = it else {
                    return None;
                };
                let (wi, _) = self.qw(*i)?;
                let mw = wv.max(wi);
                cs.push(format!(
                    "{}.case_match::<{m}>({})",
                    self.qexto(value, mw, false)?,
                    self.qexto(*i, mw, false)?
                ));
            }
            out.push(cs);
        }
        Some(out)
    }
}
