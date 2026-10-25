// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Expression emission.
//!
//! Port of the expression half of V3EmitCFunc.h (Verilator 5.053 rev 1838b6ed0): each
//! `visit(AstXxx*)` that prints a C++ expression becomes one arm of [`Gen::ex`]. Arithmetic is
//! performed in the node's *class* (`u32` for widths up to 32, `u64` up to 64, `[u32; N]` for
//! wider values); results are coerced to the destination type with Rust `as` casts, which
//! truncate exactly like the implicit C++ conversions.

use carc_ast::{NodeId, NodeKind as K, VBasicDTypeKwd, VTimescale};

use crate::types::{Ty, dtype_widths, ident, skip_refp, ty_of_dtype};
use crate::{Gen, LocalVar};

/// An emitted expression and its Rust type.
#[derive(Clone, Debug)]
pub(crate) struct E {
    pub s: String,
    pub t: Ty,
}

/// Ordering of types for "common type" selection.
fn rank(t: &Ty) -> usize {
    match t {
        Ty::Bool => 0,
        Ty::U8 => 1,
        Ty::U16 => 2,
        Ty::U32 => 3,
        Ty::U64 => 4,
        Ty::Wide(n) => 4 + n,
        _ => 0,
    }
}

/// Common computation class of two operand types (at least `u32`).
fn common(a: &Ty, b: &Ty) -> Ty {
    let r = if rank(a) >= rank(b) { a } else { b };
    match r {
        Ty::Bool | Ty::U8 | Ty::U16 => Ty::U32,
        t => t.clone(),
    }
}

/// Bits of a machine-integer class.
fn class_bits(t: &Ty) -> u32 {
    match t {
        Ty::U8 => 8,
        Ty::U16 => 16,
        Ty::U32 => 32,
        Ty::U64 => 64,
        _ => 0,
    }
}

/// `ops::` suffix of a narrow class.
fn sfx(t: &Ty) -> &'static str {
    if matches!(t, Ty::U64) { "q" } else { "i" }
}

/// `[0u32; N]` block calling a wide runtime function with `(out, args...)`.
fn wide_blk(n: usize, call: &str) -> String {
    format!("{{ let mut __o = [0u32; {n}]; {call}; __o }}")
}

/// `AstNode::prettyName` (V3Ast.cpp:227).
pub(crate) fn pretty_name(name: &str) -> String {
    let b = name.as_bytes();
    let mut out = String::new();
    let mut i = 0;
    while i < b.len() {
        let rest = &name[i..];
        if rest.starts_with("->") {
            out.push('.');
            i += 2;
            continue;
        }
        if rest.starts_with("__") {
            let mut hit = true;
            if rest.starts_with("__BRA__") {
                out.push('[');
                i += 7;
            } else if rest.starts_with("__KET__") {
                out.push(']');
                i += 7;
            } else if rest.starts_with("__DOT__") {
                out.push('.');
                i += 7;
            } else if rest.starts_with("__LIB__") {
                out.clear();
                i += 7;
            } else if rest.starts_with("__PVT__") {
                i += 7;
            } else if rest.starts_with("__Viftop") {
                i += 8;
            } else if rest.starts_with("__Vpkg") {
                i += 6;
            } else if b.len() >= i + 5
                && b[i + 2] == b'0'
                && b[i + 3].is_ascii_hexdigit()
                && b[i + 4].is_ascii_hexdigit()
            {
                let v = u8::from_str_radix(&name[i + 3..i + 5], 16).unwrap_or(0);
                out.push(v as char);
                i += 5;
            } else {
                hit = false;
            }
            if hit {
                continue;
            }
        }
        out.push(b[i] as char);
        i += 1;
    }
    if let Some(r) = out.strip_prefix("TOP.") {
        out = r.to_string();
    }
    out
}

/// Power of ten of a timescale (`VTimescale::powerOfTen`): `1s` = 0, `1ps` = -12.
pub(crate) fn pow10(ts: VTimescale) -> i32 {
    2 - ts.0 as i32
}

impl Gen<'_> {
    /// `(width, widthMin)` of a node's dtype.
    pub(crate) fn widths(&self, id: NodeId) -> (i32, i32) {
        self.ast
            .dtype(id)
            .map(|d| dtype_widths(self.ast, d))
            .unwrap_or((0, 0))
    }

    /// Whether the node's dtype is a signed integral type.
    pub(crate) fn is_signed(&self, id: NodeId) -> bool {
        let Some(d) = self.ast.dtype(id) else {
            return false;
        };
        let d = skip_refp(self.ast, d);
        if self.ast.kind(d) == K::BasicDType {
            self.ast.basic_d_type_data(d).numeric.is_signed()
        } else {
            false
        }
    }

    /// Computation class of a node (its storage type widened to at least `u32`).
    pub(crate) fn class_of(&self, id: NodeId) -> Ty {
        match ty_of_dtype(self.ast, self.ast.dtype(id)) {
            Ty::Bool | Ty::U8 | Ty::U16 => Ty::U32,
            t => t,
        }
    }

    /// Type of a variable node.
    pub(crate) fn var_ty(&self, vp: NodeId) -> Ty {
        ty_of_dtype(self.ast, self.ast.dtype(vp))
    }

    /// The natural type of the expression `ex(id)` would produce (cheap, no text).
    pub(crate) fn nat_ty(&mut self, id: NodeId) -> Ty {
        match self.ast.kind(id) {
            K::Const | K::CCast => ty_of_dtype(self.ast, self.ast.dtype(id)),
            K::VarRef => {
                let d = self.ast.var_ref_data(id);
                if let Some(vp) = d.varp {
                    if let Some(l) = self.fx.locals.get(&vp) {
                        return l.ty.clone();
                    }
                    return self.var_ty(vp);
                }
                let name = d.name.clone();
                if let Some(vp) = self.fx.local_names.get(&name) {
                    return self.fx.locals[vp].ty.clone();
                }
                self.root_vars.get(&name).cloned().unwrap_or(Ty::U32)
            }
            K::ArraySel => match self.ast.op1p(id).map(|f| self.nat_ty(f)) {
                Some(Ty::Arr(e, _)) => *e,
                Some(Ty::Wide(_)) => Ty::U32,
                _ => Ty::U32,
            },
            K::WordSel => Ty::U32,
            K::Eq
            | K::Neq
            | K::Gt
            | K::Gte
            | K::Lt
            | K::Lte
            | K::GtS
            | K::GteS
            | K::LtS
            | K::LteS
            | K::LogAnd
            | K::LogOr
            | K::LogNot
            | K::RedXor
            | K::Triggered => Ty::Bool,
            K::Time => Ty::U64,
            K::CCall => {
                let fp = self.ast.c_call_data(id).funcp;
                fp.and_then(|f| self.sigs.get(&f))
                    .map(|s| s.ret.clone())
                    .unwrap_or(Ty::Void)
            }
            K::CMethodHard => match self.ast.c_method_hard_data(id).method.ascii() {
                "awaitingCurrentTime" | "awaitingZeroDelay" | "empty" => Ty::Bool,
                _ => Ty::Void,
            },
            _ => self.class_of(id),
        }
    }

    /// A placeholder for something the emitter cannot handle yet.
    pub(crate) fn unsup(&mut self, id: NodeId, why: &str) -> E {
        let what = format!("{} ({why})", self.ast.kind(id).name());
        self.unsupported(what);
        let t = self.class_of(id);
        E {
            s: "unimplemented!()".into(),
            t,
        }
    }

    /// Integer value of a constant node, if it is one.
    pub(crate) fn const_val(&self, id: NodeId) -> Option<u64> {
        if self.ast.kind(id) != K::Const {
            return None;
        }
        let n = &self.ast.const_data(id).num;
        if n.is_double() || n.is_string() || n.width() > 64 {
            return None;
        }
        Some(n.to_uquad())
    }

    /// Emit `id` coerced to `to`.
    pub(crate) fn exc(&mut self, id: NodeId, to: &Ty) -> String {
        if let Some(v) = self.const_val(id) {
            self.handled(K::Const);
            match to {
                Ty::Bool => {
                    return if v != 0 {
                        "true".into()
                    } else {
                        "false".into()
                    };
                }
                Ty::U8 => return format!("{}u8", v as u8),
                Ty::U16 => return format!("{}u16", v as u16),
                Ty::U32 => return format!("{}u32", v as u32),
                Ty::U64 => return format!("{v}u64"),
                _ => {}
            }
        }
        let e = self.ex(id);
        self.coerce(e, to)
    }

    /// Convert an emitted expression to another type.
    pub(crate) fn coerce(&mut self, e: E, to: &Ty) -> String {
        if &e.t == to {
            return e.s;
        }
        match (&e.t, to) {
            (Ty::Bool, t) if t.is_int() => format!("(({}) as {})", e.s, t.rust()),
            (t, Ty::Bool) if t.is_int() => format!("(({}) != 0)", e.s),
            (Ty::Wide(_), Ty::Bool) => format!("(ops::low_q(&({})) != 0)", e.s),
            (a, b) if a.is_int() && b.is_int() => format!("(({}) as {})", e.s, b.rust()),
            (Ty::Wide(_), t) if t.is_int() => format!("(ops::low_q(&({})) as {})", e.s, t.rust()),
            (Ty::Wide(a), Ty::Wide(b)) => {
                let n = (*a).min(*b);
                format!(
                    "{{ let __s = {}; let mut __o = [0u32; {b}]; __o[..{n}].copy_from_slice(&__s[..{n}]); __o }}",
                    e.s
                )
            }
            (a, Ty::Wide(b)) if a.is_int() || *a == Ty::Bool => {
                format!(
                    "{{ let mut __o = [0u32; {b}]; ops::set_wq(&mut __o, ({}) as u64); __o }}",
                    e.s
                )
            }
            (a, Ty::F64) if a.is_int() => format!("(({}) as f64)", e.s),
            (Ty::F64, t) if t.is_int() => format!("(({}) as {})", e.s, t.rust()),
            _ => e.s,
        }
    }

    /// `name` of a variable reference together with its type.
    fn varref(&mut self, id: NodeId) -> E {
        let d = self.ast.var_ref_data(id);
        let name = d.name.clone();
        let varp = d.varp;
        let local: Option<(LocalVar, String)> = match varp {
            Some(vp) => self
                .fx
                .locals
                .get(&vp)
                .map(|l| (l.clone(), self.ast.var_data(vp).name.clone())),
            None => self
                .fx
                .local_names
                .get(&name)
                .map(|vp| (self.fx.locals[vp].clone(), name.clone())),
        };
        if let Some((l, n)) = local {
            let id_s = ident(&n);
            let s = if l.by_ref { format!("(*{id_s})") } else { id_s };
            return E { s, t: l.ty };
        }
        let (n, ty) = match varp {
            Some(vp) => (self.ast.var_data(vp).name.clone(), self.var_ty(vp)),
            None => (
                name.clone(),
                self.root_vars.get(&name).cloned().unwrap_or(Ty::U32),
            ),
        };
        if self.fx.is_static {
            self.unsupported(format!(
                "static function {} references member {n}",
                self.fx.name
            ));
        }
        E {
            s: format!("root.{}", ident(&n)),
            t: ty,
        }
    }

    /// Wrap an expression of `ty` as a base for indexing.
    fn base(s: String) -> String {
        if s.starts_with('{') {
            format!("({s})")
        } else {
            s
        }
    }

    /// Emit an expression with its natural type.
    pub(crate) fn ex(&mut self, id: NodeId) -> E {
        let kind = self.ast.kind(id);
        self.handled(kind);
        let op1 = self.ast.op1p(id);
        let op2 = self.ast.op2p(id);
        match kind {
            K::Const => self.konst(id),
            K::VarRef => self.varref(id),
            K::ArraySel => {
                let (Some(a), Some(b)) = (op1, op2) else {
                    return self.unsup(id, "operands");
                };
                let f = self.ex(a);
                let i = self.exc(b, &Ty::U32);
                let t = match &f.t {
                    Ty::Arr(e, _) => (**e).clone(),
                    _ => Ty::U32,
                };
                E {
                    s: format!("{}[({i}) as usize]", Self::base(f.s)),
                    t,
                }
            }
            K::WordSel => {
                let (Some(a), Some(b)) = (op1, op2) else {
                    return self.unsup(id, "operands");
                };
                let f = self.ex(a);
                let i = self.exc(b, &Ty::U32);
                E {
                    s: format!("{}[({i}) as usize]", Self::base(f.s)),
                    t: Ty::U32,
                }
            }
            K::CCast => {
                let Some(a) = op1 else {
                    return self.unsup(id, "operand");
                };
                let t = ty_of_dtype(self.ast, self.ast.dtype(id));
                let s = self.exc(a, &t);
                E { s, t }
            }
            K::Add | K::Sub | K::Mul | K::And | K::Or | K::Xor => {
                let (Some(a), Some(b)) = (op1, op2) else {
                    return self.unsup(id, "operands");
                };
                let t = self.class_of(id);
                let (x, y) = (self.exc(a, &t), self.exc(b, &t));
                let s = match (&t, kind) {
                    (Ty::Wide(n), _) => {
                        let f = match kind {
                            K::Add => "add_w",
                            K::Sub => "sub_w",
                            K::Mul => "mul_w",
                            K::And => "and_w",
                            K::Or => "or_w",
                            _ => "xor_w",
                        };
                        wide_blk(*n, &format!("ops::{f}(&mut __o, &{x}, &{y})"))
                    }
                    (_, K::Add) => format!("({x}).wrapping_add({y})"),
                    (_, K::Sub) => format!("({x}).wrapping_sub({y})"),
                    (_, K::Mul) => format!("({x}).wrapping_mul({y})"),
                    (_, K::And) => format!("({x} & {y})"),
                    (_, K::Or) => format!("({x} | {y})"),
                    _ => format!("({x} ^ {y})"),
                };
                E { s, t }
            }
            K::Not | K::Negate => {
                let Some(a) = op1 else {
                    return self.unsup(id, "operand");
                };
                let t = self.class_of(id);
                let x = self.exc(a, &t);
                let s = match (&t, kind) {
                    (Ty::Wide(n), K::Not) => wide_blk(*n, &format!("ops::not_w(&mut __o, &{x})")),
                    (Ty::Wide(n), _) => wide_blk(*n, &format!("ops::negate_w(&mut __o, &{x})")),
                    (_, K::Not) => format!("(!{x})"),
                    _ => format!("({x}).wrapping_neg()"),
                };
                E { s, t }
            }
            K::Div | K::ModDiv | K::DivS | K::ModDivS | K::MulS => {
                let (Some(a), Some(b)) = (op1, op2) else {
                    return self.unsup(id, "operands");
                };
                let t = self.class_of(id);
                let lbits = self.widths(a).1;
                let (x, y) = (self.exc(a, &t), self.exc(b, &t));
                let base = match kind {
                    K::Div => "div",
                    K::ModDiv => "moddiv",
                    K::DivS => "divs",
                    K::ModDivS => "moddivs",
                    _ => "muls",
                };
                let signed = matches!(kind, K::DivS | K::ModDivS | K::MulS);
                let s = match &t {
                    Ty::Wide(n) => {
                        wide_blk(*n, &format!("ops::{base}_w({lbits}, &mut __o, &{x}, &{y})"))
                    }
                    t if signed => format!("ops::{base}_{}({lbits}, {x}, {y})", sfx(t)),
                    t => format!("ops::{base}_{}({x}, {y})", sfx(t)),
                };
                E { s, t }
            }
            K::ShiftL | K::ShiftR | K::ShiftRS => {
                let (Some(a), Some(b)) = (op1, op2) else {
                    return self.unsup(id, "operands");
                };
                self.shift(id, kind, a, b)
            }
            K::Eq
            | K::Neq
            | K::Gt
            | K::Gte
            | K::Lt
            | K::Lte
            | K::GtS
            | K::GteS
            | K::LtS
            | K::LteS => {
                let (Some(a), Some(b)) = (op1, op2) else {
                    return self.unsup(id, "operands");
                };
                self.compare(kind, a, b)
            }
            K::LogAnd | K::LogOr => {
                let (Some(a), Some(b)) = (op1, op2) else {
                    return self.unsup(id, "operands");
                };
                let (x, y) = (self.exc(a, &Ty::Bool), self.exc(b, &Ty::Bool));
                let op = if kind == K::LogAnd { "&&" } else { "||" };
                E {
                    s: format!("({x} {op} {y})"),
                    t: Ty::Bool,
                }
            }
            K::LogNot => {
                let Some(a) = op1 else {
                    return self.unsup(id, "operand");
                };
                let x = self.exc(a, &Ty::Bool);
                E {
                    s: format!("(!{x})"),
                    t: Ty::Bool,
                }
            }
            K::RedXor => {
                let Some(a) = op1 else {
                    return self.unsup(id, "operand");
                };
                let t = self.nat_ty(a);
                let e = self.ex(a);
                let s = if matches!(t, Ty::Wide(_)) {
                    format!("ops::redxor_w(&{})", e.s)
                } else {
                    let x = self.coerce(e, &Ty::U64);
                    format!("ops::redxor_q({x})")
                };
                E { s, t: Ty::Bool }
            }
            K::Cond => {
                let (Some(c), Some(a), Some(b)) = (op1, op2, self.ast.op3p(id)) else {
                    return self.unsup(id, "operands");
                };
                let t = self.class_of(id);
                let cs = self.exc(c, &Ty::Bool);
                let (x, y) = (self.exc(a, &t), self.exc(b, &t));
                E {
                    s: format!("(if {cs} {{ {x} }} else {{ {y} }})"),
                    t,
                }
            }
            K::Time => {
                let tu = self.ast.time_data(id).timeunit;
                let prec = self.ast.netlist_data(self.netlist).timeprecision;
                let scale = 10u64.pow((pow10(tu) - pow10(prec)).max(0) as u32);
                E {
                    s: format!("((ctx.time + {}u64) / {scale}u64)", scale / 2),
                    t: Ty::U64,
                }
            }
            K::CExpr => {
                // `AstCExpr` carries C++ text; only the known patterns are translatable.
                let text = match self.ast.op1p(id) {
                    Some(t) if self.ast.kind(t) == K::Text => self.ast.text_data(t).text.clone(),
                    _ => String::new(),
                };
                match text.as_str() {
                    "VL_LIKELY(!vlSymsp->_vm_contextp__->gotFinish())" => E {
                        s: "(!ctx.got_finish)".into(),
                        t: Ty::Bool,
                    },
                    "nullptr" => E {
                        s: "()".into(),
                        t: Ty::Void,
                    },
                    t if t.starts_with('"') => E {
                        s: t.to_string(),
                        t: Ty::Str,
                    },
                    t if t.parse::<u64>().is_ok() => E {
                        s: format!("{t}u64"),
                        t: Ty::U64,
                    },
                    other => self.unsup(id, &format!("CExpr `{other}`")),
                }
            }
            K::Triggered => self.triggered(id),
            K::CCall => self.call_expr(id),
            K::CMethodHard => self.method_expr(id),
            _ => self.unsup(id, "expression"),
        }
    }

    /// `AstConst` (`EmitCFunc::emitConstant`).
    fn konst(&mut self, id: NodeId) -> E {
        let n = &self.ast.const_data(id).num;
        if n.is_double() {
            return E {
                s: format!("f64::from_bits({:#x}u64)", n.to_double().to_bits()),
                t: Ty::F64,
            };
        }
        if n.is_string() {
            let s = String::from_utf8_lossy(&n.to_string_bytes()).into_owned();
            return E {
                s: format!("{s:?}"),
                t: Ty::Str,
            };
        }
        let t = ty_of_dtype(self.ast, self.ast.dtype(id));
        match &t {
            Ty::Wide(w) => {
                let words: Vec<String> = (0..*w)
                    .map(|i| format!("{:#x}u32", n.edata_word(i as i32)))
                    .collect();
                E {
                    s: format!("[{}]", words.join(", ")),
                    t,
                }
            }
            Ty::U64 => E {
                s: format!("{}u64", n.to_uquad()),
                t,
            },
            _ => {
                let v = n.to_uint();
                let v = match t {
                    Ty::U8 => v & 0xff,
                    Ty::U16 => v & 0xffff,
                    _ => v,
                };
                E {
                    s: format!("{v}{}", t.rust()),
                    t,
                }
            }
        }
    }

    /// Shifts (`VL_SHIFTL_*`, `VL_SHIFTR_*`, `VL_SHIFTRS_*`).
    fn shift(&mut self, id: NodeId, kind: K, a: NodeId, b: NodeId) -> E {
        let mut t = self.class_of(id);
        if !matches!(t, Ty::Wide(_)) && kind != K::ShiftRS {
            // C++ evaluates `lhs >> n` in the lhs's native type even when the node is narrower
            // (V3EmitCFunc emitOperator infix form), e.g. `(IData)(QData >> 32)`.
            let lt = self.nat_ty(a);
            if !matches!(lt, Ty::Wide(_)) {
                t = common(&t, &lt);
            }
        }
        let rt = self.nat_ty(b);
        let amount = if let Some(v) = self.const_val(b) {
            format!("{v}u64")
        } else if matches!(rt, Ty::Wide(_)) {
            let e = self.ex(b);
            format!("ops::shift_amount_w(&{})", e.s)
        } else {
            self.exc(b, &Ty::U64)
        };
        let obits = {
            let (w, wm) = self.widths(id);
            if let Ty::Wide(n) = &t {
                if (wm as usize).div_ceil(32) == *n {
                    wm
                } else {
                    w
                }
            } else {
                wm
            }
        };
        if kind == K::ShiftRS {
            let lbits = self.widths(a).1;
            let lt = common(&self.nat_ty(a), &Ty::U32);
            let x = self.exc(a, &lt);
            let s = match &lt {
                Ty::Wide(n) => {
                    let rs = wide_blk(
                        *n,
                        &format!("ops::shiftrs_w({obits}, {lbits}, &mut __o, &{x}, {amount})"),
                    );
                    return E { s: rs, t: lt };
                }
                l => format!("ops::shiftrs_{}({obits}, {lbits}, {x}, {amount})", sfx(l)),
            };
            return E { s, t: lt };
        }
        let x = self.exc(a, &t);
        let (f, op) = if kind == K::ShiftL {
            ("shiftl", "<<")
        } else {
            ("shiftr", ">>")
        };
        let s = match &t {
            Ty::Wide(n) => wide_blk(
                *n,
                &format!("ops::{f}_w({obits}, &mut __o, &{x}, {amount})"),
            ),
            t => {
                if let Some(v) = self.const_val(b) {
                    if v < u64::from(class_bits(t)) {
                        return E {
                            s: format!("({x} {op} {v}u32)"),
                            t: t.clone(),
                        };
                    }
                }
                format!("ops::{f}_{}({x}, {amount})", sfx(t))
            }
        };
        E { s, t }
    }

    /// Relational operators.
    fn compare(&mut self, kind: K, a: NodeId, b: NodeId) -> E {
        let (ta, tb) = (self.nat_ty(a), self.nat_ty(b));
        let t = common(&ta, &tb);
        let (x, y) = (self.exc(a, &t), self.exc(b, &t));
        let signed = matches!(kind, K::GtS | K::GteS | K::LtS | K::LteS);
        let s = if signed {
            let lbits = self.widths(a).1;
            let f = match kind {
                K::GtS => "gts",
                K::GteS => "gtes",
                K::LtS => "lts",
                _ => "ltes",
            };
            match &t {
                Ty::Wide(_) => format!("ops::{f}_w({lbits}, &{x}, &{y})"),
                t => format!("ops::{f}_{}({lbits}, {x}, {y})", sfx(t)),
            }
        } else if matches!(t, Ty::Wide(_)) {
            match kind {
                K::Eq => format!("ops::eq_w(&{x}, &{y})"),
                K::Neq => format!("(!ops::eq_w(&{x}, &{y}))"),
                K::Gt => format!("(ops::cmp_w(&{x}, &{y}) > 0)"),
                K::Gte => format!("(ops::cmp_w(&{x}, &{y}) >= 0)"),
                K::Lt => format!("(ops::cmp_w(&{x}, &{y}) < 0)"),
                _ => format!("(ops::cmp_w(&{x}, &{y}) <= 0)"),
            }
        } else {
            let op = match kind {
                K::Eq => "==",
                K::Neq => "!=",
                K::Gt => ">",
                K::Gte => ">=",
                K::Lt => "<",
                _ => "<=",
            };
            format!("({x} {op} {y})")
        };
        E { s, t: Ty::Bool }
    }

    /// `AstTriggered` (V3EmitCFunc.h): test of trigger bits in a `VlTriggerVec`.
    fn triggered(&mut self, id: NodeId) -> E {
        let Some(v) = self.ast.op1p(id) else {
            return self.unsup(id, "operand");
        };
        let vec = self.ex(v).s;
        let idx = self.ast.triggered_data(id).indices.clone();
        let mut words: std::collections::BTreeMap<u32, u64> = std::collections::BTreeMap::new();
        for i in idx {
            *words.entry(i / 64).or_insert(0) |= 1u64 << (i % 64);
        }
        let terms: Vec<String> = words
            .into_iter()
            .map(|(w, m)| {
                if m == u64::MAX {
                    format!("{vec}[{w}]")
                } else {
                    format!("({m:#x}u64 & {vec}[{w}])")
                }
            })
            .collect();
        let body = if terms.is_empty() {
            "0u64".to_string()
        } else {
            terms.join(" | ")
        };
        E {
            s: format!("(({body}) != 0)"),
            t: Ty::Bool,
        }
    }

    /// Format the argument list of a call; returns `(prelude, args)`.
    pub(crate) fn call_args(&mut self, call: NodeId, sig: &crate::Sig) -> (String, Vec<String>) {
        let args = self.ast.op_list(call, 2);
        let mut pre = String::new();
        let mut out = Vec::new();
        for (i, a) in args.iter().enumerate() {
            let Some((kind, pty)) = sig.params.get(i).cloned() else {
                self.unsupported(format!("call to {} with too many arguments", sig.name));
                break;
            };
            match kind {
                3 => {}
                1 => {
                    let e = self.ex(*a);
                    out.push(format!("&{}", e.s));
                }
                2 => {
                    let e = self.ex(*a);
                    out.push(format!("&mut {}", e.s));
                }
                _ => {
                    let s = self.exc(*a, &pty);
                    if sig.is_static || self.const_val(*a).is_some() {
                        out.push(s);
                    } else {
                        pre.push_str(&format!("let __a{i} = {s}; "));
                        out.push(format!("__a{i}"));
                    }
                }
            }
        }
        (pre, out)
    }

    /// `AstCCall` used as an expression.
    pub(crate) fn call_expr(&mut self, id: NodeId) -> E {
        let Some(fp) = self.ast.c_call_data(id).funcp else {
            return self.unsup(id, "unlinked call");
        };
        let Some(sig) = self.sigs.get(&fp).cloned() else {
            return self.unsup(id, "unknown callee");
        };
        if sig.is_async {
            return self.unsup(id, "coroutine called outside co_await / statement");
        }
        let (pre, mut args) = self.call_args(id, &sig);
        let name = ident(&sig.name);
        if !sig.is_static {
            args.insert(0, "ctx".into());
            args.insert(0, "root".into());
        }
        let call = format!("{name}({})", args.join(", "));
        let s = if pre.is_empty() {
            call
        } else {
            format!("{{ {pre}{call} }}")
        };
        E { s, t: sig.ret }
    }

    /// `AstCMethodHard` used as an expression.
    pub(crate) fn method_expr(&mut self, id: NodeId) -> E {
        let Some(from) = self.ast.op1p(id) else {
            return self.unsup(id, "fromp");
        };
        let method = self.ast.c_method_hard_data(id).method.ascii();
        let f = self.ex(from);
        let s = match (method, &f.t) {
            ("awaitingCurrentTime", Ty::Sched) => format!("{}.awaiting_current_time(&*ctx)", f.s),
            ("awaitingZeroDelay", Ty::Sched) => format!("{}.awaiting_zero_delay()", f.s),
            ("empty", Ty::Sched | Ty::TrigSched) => format!("{}.empty()", f.s),
            _ => return self.unsup(id, &format!("method {method} as expression")),
        };
        E { s, t: Ty::Bool }
    }

    /// A string literal's `VBasicDTypeKwd` check helper.
    pub(crate) fn is_double_dtype(&self, id: NodeId) -> bool {
        self.ast.dtype(id).is_some_and(|d| {
            let d = skip_refp(self.ast, d);
            self.ast.kind(d) == K::BasicDType
                && self.ast.basic_d_type_data(d).keyword == VBasicDTypeKwd::DOUBLE
        })
    }
}
