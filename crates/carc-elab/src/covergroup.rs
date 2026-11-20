// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Functional coverage: covergroups (IEEE 1800-2023 clause 19).
//!
//! A covergroup instance is an `int` handle into the runtime coverage database
//! (`carcilator_rt::cov`, one implementation shared by the interpreter and the native
//! generator). `new` lowers inline, at the construction site, to a sequence of `SysFn::Cov`
//! calls that declare the coverpoints, bins and crosses; `sample()` lowers inline at its call
//! site to the evaluation of every coverpoint expression and one `SAMPLE` call. Bin matching,
//! crosses and the coverage formulas all live in the runtime.
//!
//! Verilator (`V3Covergroup.cpp`) turns a covergroup into a class and emits one comparison tree
//! per bin; here the declaration is data and the runtime interprets it, which keeps the CIR small
//! and the two backends identical by construction.

use crate::expr::Lower;
use crate::types::svint_bits;
use carc_ir::{Arg, Const, ConstBits, Op, SysFn, TypeId, ValueId};
use carcilator_rt::cov::{self, op};
use sv_lang::nodes::{BinsSelectExpressionSyntax, BinsSelectionSyntax};
use sv_lang::{AstNode, CoverageBinKind, Expression, RepeatKind, SemNode, Symbol, Type};
use sv_lang_kinds::{ExpressionKind as EK, SymbolKind as YK};

/// A resolved `option.x` reference.
enum OptRef {
    /// Instance option: handle, `OPT` scope, key, is a string option.
    Inst(ValueId, u128, u128, bool),
    /// A type option that is fixed by the declaration: a string (`comment`).
    TypeStr(String),
    /// A type option that is fixed by the declaration: an integer (`strobe`).
    TypeConst(u128),
    /// Type option: type name, key, declared value.
    Type(String, u128, u128),
}

const SEP: &str = "\u{1f}";

/// Source texts of the design's syntax trees, to find the line and column of a symbol (slang's
/// symbol locations are not exposed by the bindings; the syntax node is).
pub(crate) struct Pos {
    trees: Vec<(sv_lang::SyntaxTree, String)>,
}

impl Pos {
    pub(crate) fn new(d: &sv_lang::Design) -> Self {
        Pos {
            trees: d
                .syntax_trees()
                .into_iter()
                .map(|t| {
                    let text = t.text();
                    (t, text)
                })
                .collect(),
        }
    }

    /// The syntax node of `sym`.
    fn node<'a>(&'a self, sym: Symbol<'_>) -> Option<sv_lang::Node<'a>> {
        self.trees.iter().find_map(|(t, _)| sym.syntax(t))
    }

    /// The number Verilator's parser gives the unnamed cross `sym` in `__cross<N>`
    /// (verilog.y `s_typeImpNum`): the 8 uses by its built-in packages, then one for each
    /// earlier anonymous `struct`/`union`/`enum` and unnamed `cross` of the sources.
    fn implicit_num(&self, sym: Symbol<'_>) -> usize {
        let mut n = 8;
        for (t, text) in &self.trees {
            let end = sym
                .syntax(t)
                .map(|nd| nd.byte_range().start.min(text.len()));
            n += count_implicit(&text[..end.unwrap_or(text.len())]);
            if end.is_some() {
                break;
            }
        }
        n
    }

    /// `(line, column)` of the `coverpoint` keyword of a coverpoint: slang's syntax node of the
    /// symbol is the bins block, or the item after the keyword.
    fn of_cp(&self, sym: Symbol<'_>) -> (u32, u32) {
        for (t, text) in &self.trees {
            let Some(n) = sym.syntax(t) else { continue };
            let r = n.byte_range();
            let start = r.start.min(text.len());
            let key = if text[start..].starts_with("coverpoint") {
                Some(start)
            } else {
                text[..start].rfind("coverpoint")
            };
            if let Some(off) = key {
                let before = &text.as_bytes()[..off];
                let line = before.iter().filter(|&&c| c == b'\n').count() as u32 + 1;
                let col = (off
                    - before
                        .iter()
                        .rposition(|&c| c == b'\n')
                        .map_or(0, |i| i + 1)) as u32
                    + 1;
                return (line, col);
            }
        }
        self.of(sym)
    }

    /// `(line, column)`, 1-based, of the first token of `sym`'s declaration.
    pub(crate) fn of(&self, sym: Symbol<'_>) -> (u32, u32) {
        for (t, text) in &self.trees {
            let Some(n) = sym.syntax(t) else { continue };
            let off = n.byte_range().start.min(text.len());
            let before = &text.as_bytes()[..off];
            let line = before.iter().filter(|&&c| c == b'\n').count() as u32 + 1;
            let col = (off
                - before
                    .iter()
                    .rposition(|&c| c == b'\n')
                    .map_or(0, |i| i + 1)) as u32
                + 1;
            return (line, col);
        }
        (0, 0)
    }
}

/// The value of a constant expression as a 128-bit value plane and unknown plane.
fn const_planes(e: Expression<'_>) -> Option<(u128, u128, u32)> {
    let cv = e.constant_value()?;
    let sv = cv.as_integer()?;
    let c = svint_bits(sv);
    let lim = |v: &[u64], i: usize| v.get(i).copied().unwrap_or(0);
    let val = u128::from(lim(&c.value, 0)) | (u128::from(lim(&c.value, 1)) << 64);
    let unk = u128::from(lim(&c.unknown, 0)) | (u128::from(lim(&c.unknown, 1)) << 64);
    Some((val, unk, c.width))
}

/// The value of an `option.x = v` setter: slang binds the whole assignment.
fn opt_rhs<'d>(o: sv_lang::CoverageOption<'d>) -> Option<Expression<'d>> {
    let e = o.expression()?;
    if e.kind() == EK::Assignment {
        e.right()
    } else {
        Some(e)
    }
}

/// A coverpoint whose expression has a type (an implicit coverpoint of a cross item that names
/// no variable has none: Verilator drops it).
/// A constant integer expression as a mathematical integer (sign-extended by its own type).
fn cov_const_int(e: Expression<'_>) -> Option<i128> {
    let e = cov_unconverted(e);
    let (v, unk, w) = const_planes(e)?;
    if unk != 0 {
        return None;
    }
    let signed = e.expr_type().is_some_and(|t| t.is_signed());
    Some(
        if signed && (1..128).contains(&w) && v >> (w - 1) & 1 == 1 {
            (v as i128) - (1i128 << w)
        } else {
            v as i128
        },
    )
}

/// The `item` iterator of a bin `with` expression.
fn cov_find_item<'d>(e: Expression<'d>) -> Option<Symbol<'d>> {
    if e.kind() == EK::NamedValue
        && let Some(s) = e.referenced_symbol()
        && s.kind() == YK::Iterator
    {
        return Some(s);
    }
    e.as_sem_node()
        .children()
        .into_iter()
        .filter_map(|c| c.as_expression())
        .find_map(cov_find_item)
}

/// Every `Iterator` symbol the expression names (the cross items of a `with` filter).
fn cov_find_iters<'d>(e: Expression<'d>, out: &mut Vec<Symbol<'d>>) {
    if e.kind() == EK::NamedValue
        && let Some(s) = e.referenced_symbol()
        && s.kind() == YK::Iterator
        && !out.iter().any(|o| o.id() == s.id())
    {
        out.push(s);
    }
    for c in e.as_sem_node().children() {
        if let Some(x) = c.as_expression() {
            cov_find_iters(x, out);
        }
    }
}

fn cov_cp_ok(cp: Symbol<'_>) -> bool {
    let Some(e) = cp.coverpoint_coverage_expr() else {
        return false;
    };
    // slang names the implicit coverpoint of a cross item that is no variable (`s.m_p`,
    // `a + b`) with a leading space; Verilator drops the cross with it (COVERIGN).
    let implicit_expr =
        cp.name().starts_with(' ') && !matches!(e.kind(), EK::NamedValue | EK::HierarchicalValue);
    !implicit_expr && e.expr_type().is_some_and(|t| !t.is_error())
}

/// Text of a parameter value in a type name (V3AstNodes.cpp `dtypeNameConst`): `width'h..` for
/// bit vectors and untyped parameters, decimal for the other predefined integer types.
fn cov_param_value(pos: &Pos, p: Symbol<'_>) -> String {
    let Some(cv) = p.constant_value() else {
        return "?".into();
    };
    if let Some(r) = cv.as_f64() {
        return format!("{r:?}");
    }
    if let Some(st) = cv.as_str() {
        // As V3OutFormatter::quoteNameControls writes a string.
        let mut q = String::from("\"");
        for c in st.chars() {
            match c {
                '"' => q.push_str("\\\""),
                '\\' => q.push_str("\\\\"),
                '\n' => q.push_str("\\n"),
                '\t' => q.push_str("\\t"),
                c => q.push(c),
            }
        }
        q.push('"');
        return q;
    }
    let Some(sv) = cv.as_integer() else {
        return "?".into();
    };
    let ty = p.declared_type();
    // An enum value is named by its item.
    if let Some(t) = ty.as_ref().filter(|t| t.canonical().is_enum()) {
        let c = svint_bits(sv);
        let v = u128::from(c.value.first().copied().unwrap_or(0));
        if let Some(m) = t.canonical().enum_members().find(|m| {
            m.enum_member_value()
                .and_then(|s| s.parse::<i128>().ok())
                .is_some_and(|x| (x as u128) & (u128::MAX >> (128 - c.width.min(128))) == v)
        }) {
            return vpi_name(m.name());
        }
    }
    // Values with X or Z in binary.
    if sv.has_unknown() {
        let c = svint_bits(sv);
        let bit = |i: u32| {
            let w = (i / 64) as usize;
            let (v, u) = (
                c.value.get(w).copied().unwrap_or(0) >> (i % 64) & 1,
                c.unknown.get(w).copied().unwrap_or(0) >> (i % 64) & 1,
            );
            match (u, v) {
                (0, 0) => '0',
                (0, 1) => '1',
                (_, 0) => 'x',
                _ => 'z',
            }
        };
        let digits: String = (0..c.width).rev().map(bit).collect();
        return format!("{}'b{digits}", c.width);
    }
    let untyped = pos.trees.iter().any(|(t, text)| {
        p.declared_type_syntax(t).is_some_and(|n| {
            n.kind() == sv_lang_kinds::SyntaxKind::ImplicitType
                && text
                    .get(n.byte_range())
                    .is_some_and(|s| s.trim().is_empty())
        })
    });
    let predefined = ty
        .as_ref()
        .is_some_and(|t| t.canonical().as_symbol().kind() == YK::PredefinedIntegerType);
    let signed = ty.as_ref().map_or(sv.is_signed(), |t| t.is_signed());
    let c = svint_bits(sv);
    let width = ty.as_ref().map_or(c.width, |t| t.bit_width() as u32).max(1);
    let limb = |i: usize| c.value.get(i).copied().unwrap_or(0);
    let u = u128::from(limb(0)) | (u128::from(limb(1)) << 64);
    let m = if width >= 128 {
        u128::MAX
    } else {
        (1u128 << width) - 1
    };
    let u = u & m;
    if !untyped && predefined && width <= 64 {
        let neg = signed && (u >> (width - 1)) & 1 == 1;
        return if neg {
            ((u | !m) as i128).to_string()
        } else {
            u.to_string()
        };
    }
    format!("{width}'{}h{u:x}", if signed { "s" } else { "" })
}

/// A generate block's own path component as a type name holds it (`gen[1]`, `\\a+b `), or
/// `None` for an unnamed block.
fn gen_block_comp(b: Symbol<'_>) -> Option<String> {
    let mut u = b.parent();
    while let Some(a) = u.filter(|a| a.kind() == YK::GenerateBlockArray) {
        u = a.parent();
    }
    let up = u.map(|u| u.hierarchical_path())?;
    let me = b.hierarchical_path();
    let comp = me.strip_prefix(&format!("{up}."))?.to_string();
    if comp.is_empty() {
        return None;
    }
    Some(match comp.rfind('[') {
        Some(i) if comp.ends_with(']') && !comp.starts_with('\\') => {
            format!("{}{}", vpi_name(&comp[..i]), &comp[i..])
        }
        _ if comp.starts_with('\\') => comp,
        _ => vpi_name(&comp),
    })
}

/// Anonymous `struct`/`union`/`enum` types and unnamed crosses in `text` (comments and strings
/// skipped).
fn count_implicit(text: &str) -> usize {
    let b = text.as_bytes();
    let (mut i, mut n) = (0, 0);
    let mut prev_colon = false;
    while i < b.len() {
        match b[i] {
            b'/' if b.get(i + 1) == Some(&b'/') => {
                while i < b.len() && b[i] != b'\n' {
                    i += 1;
                }
            }
            b'/' if b.get(i + 1) == Some(&b'*') => {
                i += 2;
                while i + 1 < b.len() && !(b[i] == b'*' && b[i + 1] == b'/') {
                    i += 1;
                }
                i += 2;
            }
            b'"' => {
                i += 1;
                while i < b.len() && b[i] != b'"' {
                    i += if b[i] == b'\\' { 2 } else { 1 };
                }
                i += 1;
                prev_colon = false;
            }
            c if c.is_ascii_alphabetic() || c == b'_' => {
                let st = i;
                while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_' || b[i] == b'$')
                {
                    i += 1;
                }
                match &text[st..i] {
                    "struct" | "union" | "enum" => n += 1,
                    "cross" if !prev_colon => n += 1,
                    _ => {}
                }
                prev_colon = false;
            }
            c if c.is_ascii_whitespace() => i += 1,
            c => {
                prev_colon = c == b':';
                i += 1;
            }
        }
    }
    n
}

/// A source name as the coverage database spells it: characters of an escaped identifier become
/// `__0xx` (hex code), as Verilator encodes names.
fn enc_name(n: &str) -> String {
    n.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '$' {
                c.to_string()
            } else {
                format!("__0{:02x}", c as u32)
            }
        })
        .collect()
}

/// A name as a hierarchical name holds it, escaped unless a simple identifier (`\a.b `).
fn vpi_name(n: &str) -> String {
    let simple = n
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && n.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '$' | '[' | ']'));
    if simple || n.starts_with('$') {
        n.to_string()
    } else {
        format!("\\{n} ")
    }
}

/// Width stand-in of a real coverpoint (`cov_cp_type`): its samples and bounds are the bits of
/// an `f64`, which the runtime orders as numbers.
const REAL_W: u32 = 0;

/// The constant real value `e` stands for before the implicit conversion to the coverpoint type
/// turned it into an integer, if it is real.
fn cov_real_const(mut e: Expression<'_>) -> Option<f64> {
    loop {
        if e.expr_type()?.canonical().is_floating() {
            let cv = e.constant_value()?;
            return cv.as_f64().or_else(|| cv.as_i64().map(|i| i as f64));
        }
        if e.kind() != EK::Conversion {
            return None;
        }
        e = e.operands().first().copied()?;
    }
}

/// A constant string expression: a string literal, possibly converted, or a string constant.
fn cov_const_str(mut e: Expression<'_>) -> Option<String> {
    loop {
        if e.kind() == EK::StringLiteral {
            return e.string_literal_value();
        }
        if let Some(s) = e
            .constant_value()
            .and_then(|c| c.as_str().map(str::to_string))
        {
            return Some(s);
        }
        if e.kind() != EK::Conversion {
            return None;
        }
        e = e.operands().first().copied()?;
    }
}

/// `e` without the implicit conversions to the coverpoint type around it.
fn cov_unconverted(mut e: Expression<'_>) -> Expression<'_> {
    // `'1` takes its width and signing from the context: keep the conversion.
    if e.kind() == EK::Conversion
        && e.operands()
            .first()
            .is_some_and(|o| o.kind() == EK::UnbasedUnsizedIntegerLiteral)
    {
        return e;
    }
    while e.kind() == EK::Conversion {
        match e.operands()[..] {
            [inner] if inner.expr_type().is_some_and(|t| t.is_integral()) => e = inner,
            _ => break,
        }
    }
    e
}

/// The members of a covergroup body, with the ones an extending covergroup inherits
/// (`TransparentMember` wrappers, 19.4.1) replaced by the base group's own symbols.
fn body_members<'d>(body: Symbol<'d>) -> Vec<Symbol<'d>> {
    body.members()
        .filter_map(|m| {
            if m.kind() == YK::TransparentMember {
                body.find(m.name())
            } else {
                Some(m)
            }
        })
        .collect()
}

/// The coverage body scope of a covergroup type.
fn body_of<'d>(cg: Symbol<'d>) -> Option<Symbol<'d>> {
    cg.members().find(|m| m.kind() == YK::CovergroupBody)
}

impl<'d> Lower<'_, '_, 'd, '_> {
    fn cov_u128(&mut self) -> TypeId {
        self.b.types().bits(128, false, false)
    }

    fn cov_konst(&mut self, v: u128) -> ValueId {
        let ty = self.cov_u128();
        let mut c = ConstBits::zero(128);
        c.value[0] = v as u64;
        c.value[1] = (v >> 64) as u64;
        self.b.konst(ty, Const::Bits(c))
    }

    /// A bin bound as a mathematical integer: the implicit conversion to the coverpoint type is
    /// dropped (`[-1:3]` of an unsigned coverpoint holds only 0..3, IEEE 1800-2023 19.5.7) and
    /// the value extends by its own signedness.
    fn cov_math_expr(&mut self, e: Expression<'d>) -> ValueId {
        self.cov_arg_expr(cov_unconverted(e))
    }

    /// An expression as a 128-bit argument (zero- or sign-extended by its own signedness).
    fn cov_arg_expr(&mut self, e: Expression<'d>) -> ValueId {
        let v = self.expr(e);
        if e.expr_type().is_some_and(|t| t.canonical().is_floating()) {
            let u64t = self.b.types().bits(64, false, false);
            let bits = self.b.emit(u64t, Op::RealToBits(v));
            return self.cov_u128_of(bits);
        }
        let ty = self.cov_u128();
        self.fit(v, ty)
    }

    /// One `SysFn::Cov` call.
    pub(crate) fn cov_call_op(
        &mut self,
        opc: u16,
        text: &str,
        args: &[ValueId],
        ret: TypeId,
    ) -> ValueId {
        let a = args.iter().map(|v| Arg::Val(*v)).collect();
        self.b.emit(
            ret,
            Op::SysCall(
                SysFn::Cov {
                    op: opc,
                    text: text.to_string(),
                },
                a,
            ),
        )
    }

    fn cov_loc(&self, sp: sv_lang::SourceSpan) -> (String, u32, u32) {
        match self.cx.design.session().resolve_location(sp.start) {
            Some(l) => (
                carc_front::compile::display_name(&l.file),
                l.line as u32,
                l.column as u32,
            ),
            None => (String::new(), 0, 0),
        }
    }

    /// Width and signedness of a coverpoint expression.
    fn cov_cp_type(&self, cp: Symbol<'d>) -> (u32, bool) {
        match cp.coverpoint_coverage_expr().and_then(|e| e.expr_type()) {
            Some(t) if t.canonical().is_floating() => (REAL_W, false),
            Some(t) => (t.bit_width() as u32, t.is_signed()),
            None => (1, false),
        }
    }

    /// The name Verilator keys the coverage database with (`$typename`, IEEE 1800-2023 20.6.1):
    /// `sub_a.cg` for a module, `$unit::C::cg` / `pkg::C::cg` for an embedded covergroup.
    fn cov_type_name(&self, cg: Symbol<'d>) -> String {
        let mut p = cg.parent();
        while let Some(s) = p {
            match s.kind() {
                YK::ClassType => {
                    let prop = s
                        .members()
                        .find(|m| {
                            m.kind() == YK::ClassProperty
                                && m.value_type()
                                    .is_some_and(|t| t.canonical().as_symbol().id() == cg.id())
                        })
                        .map(|m| m.name().to_string())
                        .unwrap_or_default();
                    return format!("{}::{}", self.cov_class_name(s), vpi_name(&prop));
                }
                YK::CompilationUnit | YK::Package => {
                    return format!("{}{}", self.cov_scope_prefix(cg), vpi_name(cg.name()));
                }
                YK::InstanceBody => {
                    let full = cg.hierarchical_path();
                    let base = s.hierarchical_path();
                    let inst = s.instance_body_parent_instance();
                    let def = inst
                        .and_then(|i| i.instance_definition())
                        .map(|d| d.name().to_string());
                    // A specialization is a module of its own: its parameter values are part
                    // of the name (V3AstNodes.cpp `dtypeNameInnerScope`, `dtypeNameParams`).
                    let params = inst.map(|i| self.cov_param_suffix(i)).unwrap_or_default();
                    return match (def, full.strip_prefix(&base)) {
                        (Some(d), Some(_)) if !d.is_empty() => {
                            // Names of the generate blocks between the body and the group.
                            let mut parts = vec![vpi_name(cg.name())];
                            let mut q = cg.parent();
                            while let Some(b) = q.filter(|b| b.id() != s.id()) {
                                if b.kind() == YK::GenerateBlock
                                    && let Some(c) = gen_block_comp(b)
                                {
                                    parts.push(c);
                                }
                                q = b.parent();
                            }
                            parts.reverse();
                            format!("{}{params}.{}", vpi_name(&d), parts.join("."))
                        }
                        _ => full,
                    };
                }
                _ => p = s.parent(),
            }
        }
        cg.hierarchical_path()
    }

    /// `$typename` of a class or covergroup type (IEEE 1800-2023 20.6.1, as Verilator names it),
    /// or `None` for any other type.
    pub(crate) fn cov_typename(&self, t: &Type<'d>) -> Option<String> {
        let c = t.canonical();
        if c.is_covergroup() {
            let cg = c.as_symbol();
            return Some(format!("class {}", self.cov_type_name(cg)));
        }
        if !c.is_class() {
            return None;
        }
        let mut name = format!("class {}", self.cov_class_name(c.as_symbol()));
        if let Some(b) = c.class_base() {
            name.push_str(&format!(
                " extends class {}",
                self.cov_class_name(b.canonical().as_symbol())
            ));
        }
        Some(name)
    }

    /// Name of a class as `$typename` prints it, without the keyword (V3AstNodes.cpp
    /// `AstClass::dtypeNameCalc`): `$unit::Foo#(1)`, `pkg::Po::Pi`, `t.Mcls`.
    fn cov_class_name(&self, cls: Symbol<'d>) -> String {
        let pos = Pos::new(self.cx.design);
        format!(
            "{}{}{}",
            self.cov_scope_prefix(cls),
            vpi_name(cls.name()),
            self.cov_params(&pos, cls.members())
        )
    }

    /// Prefix of the names of the types declared in the scope above `sym`.
    fn cov_scope_prefix(&self, sym: Symbol<'d>) -> String {
        let mut p = sym.parent();
        let mut blocks: Vec<String> = Vec::new();
        let tail = |blocks: &[String]| -> String {
            blocks.iter().rev().map(|b| format!("{b}.")).collect()
        };
        while let Some(s) = p {
            match s.kind() {
                YK::CompilationUnit => return format!("$unit::{}", tail(&blocks)),
                YK::Package => return format!("{}::{}", vpi_name(s.name()), tail(&blocks)),
                YK::ClassType => return format!("{}::", self.cov_class_name(s)),
                YK::InstanceBody => {
                    let inst = s.instance_body_parent_instance();
                    let def = inst
                        .and_then(|i| i.instance_definition())
                        .map_or_else(|| s.name().to_string(), |d| d.name().to_string());
                    let params = inst.map(|i| self.cov_param_suffix(i)).unwrap_or_default();
                    return format!("{}{params}.{}", vpi_name(&def), tail(&blocks));
                }
                YK::GenerateBlock => {
                    blocks.extend(gen_block_comp(s));
                    p = s.parent();
                }
                _ => p = s.parent(),
            }
        }
        String::new()
    }

    /// `#(v1,v2)` of a list of parameter symbols, or "".
    fn cov_params(&self, pos: &Pos, params: impl Iterator<Item = Symbol<'d>>) -> String {
        let mut out = String::new();
        for p in params {
            let v = match p.kind() {
                YK::TypeParameter if !p.parameter_is_local_param() => p
                    .declared_type()
                    .map(|t| self.cov_type_text(&t))
                    .unwrap_or_else(|| "?".into()),
                YK::Parameter if !p.parameter_is_local_param() => cov_param_value(pos, p),
                _ => continue,
            };
            out.push_str(if out.is_empty() { "#(" } else { "," });
            out.push_str(&v);
        }
        if !out.is_empty() {
            out.push(')');
        }
        out
    }

    /// A type parameter's value as `prettyDTypeName` prints it (V3AstNodes.cpp): arrays as
    /// `elem$[dims]`, named enums and structs with their keyword and scope.
    fn cov_type_text(&self, t: &Type<'d>) -> String {
        let c = t.canonical();
        if c.is_class() {
            return format!("class {}", self.cov_class_name(c.as_symbol()));
        }
        let named = |kw: &str| {
            let a = t.as_symbol();
            if a.kind() == YK::TypeAlias {
                format!("{kw} {}{}", self.cov_scope_prefix(a), vpi_name(a.name()))
            } else {
                kw.to_string()
            }
        };
        if c.is_enum() {
            return named("enum");
        }
        if c.is_struct() {
            return named("struct");
        }
        if c.is_union() {
            return named("union");
        }
        c.to_sv_string()
    }

    /// `#(v1,v2)` of the parameters of a module instance (`dtypeNameParams`), or "".
    fn cov_param_suffix(&self, inst: Symbol<'d>) -> String {
        let pos = Pos::new(self.cx.design);
        self.cov_params(&pos, inst.parameters())
    }

    /// `new` of a covergroup: declare the instance in the runtime database; its handle.
    pub(crate) fn cov_new(&mut self, e: Expression<'d>, ty: TypeId) -> ValueId {
        let sp = e.source_range();
        let Some(t) = e.expr_type() else {
            return self.poison(ty);
        };
        let cg = t.canonical().as_symbol();
        let actuals = e.new_covergroup_arguments();
        // A covergroup that a derived class extends (19.4.1): the object's own class constructs it,
        // through the hidden virtual method, which takes the constructor arguments (integral values
        // of up to 64 bits, passed by value).
        if !actuals.is_empty()
            && self.cx.classes.cov_ext.contains(&cg.id())
            && let Some(&(_, ns)) = self.cx.classes.cov_slots.get(&cg.id())
            && let Some(this) = self.this_value(sp)
        {
            let formals = root_formals(cg);
            if formals.len() == actuals.len() && formals.iter().all(|f| by_value_formal(*f)) {
                let mut args = Vec::new();
                for (f, a) in formals.iter().zip(actuals.iter()) {
                    let Some(ft) = f.declared_type().or_else(|| f.value_type()) else {
                        return self.poison(ty);
                    };
                    let Ok(lty) = self.lty(&ft) else {
                        return self.poison(ty);
                    };
                    let v = self.expr(*a);
                    args.push(carc_ir::Arg::Val(self.fit(v, lty)));
                }
                let i32t = self.b.types().bits(32, false, false);
                self.set_loc(sp);
                return self.b.emit(
                    i32t,
                    Op::Call {
                        callee: carc_ir::Callee::Virtual(this, ns),
                        args,
                    },
                );
            }
            self.unsup(
                sp,
                "construction of a covergroup with ref or wide arguments that a derived class extends (19.4.1)",
            );
            return self.poison(ty);
        }
        if actuals.is_empty()
            && self.cx.classes.cov_ext.contains(&cg.id())
            && let Some(&(_, ns)) = self.cx.classes.cov_slots.get(&cg.id())
            && let Some(this) = self.this_value(sp)
        {
            let i32t = self.b.types().bits(32, false, false);
            self.set_loc(sp);
            return self.b.emit(
                i32t,
                Op::Call {
                    callee: carc_ir::Callee::Virtual(this, ns),
                    args: vec![],
                },
            );
        }
        self.cov_new_core(cg, &t, sp, &actuals, &[], ty)
    }

    /// Declare an instance of covergroup `cg` (type `t`) in the runtime database; its handle.
    pub(crate) fn cov_new_core(
        &mut self,
        cg: Symbol<'d>,
        t: &Type<'d>,
        sp: sv_lang::SourceSpan,
        actuals: &[Expression<'d>],
        bound: &[(Symbol<'d>, carc_ir::LocalId, TypeId)],
        ty: TypeId,
    ) -> ValueId {
        let Some(body) = body_of(cg) else {
            self.unsup(sp, "covergroup without a body");
            return self.poison(ty);
        };
        // Constructor arguments are locals of this body, visible to the bins' expressions.
        let formals: Vec<Symbol<'d>> = t.canonical().covergroup_arguments().collect();
        for (f, a) in formals.iter().zip(actuals.iter()) {
            let Some(ft) = f.declared_type().or_else(|| f.value_type()) else {
                continue;
            };
            let Ok(lty) = self.lty(&ft) else { continue };
            let v = self.expr(*a);
            let v = self.fit(v, lty);
            let l = self.b.local(f.name(), lty);
            self.b
                .write(carc_ir::Place::Local(l), v, carc_ir::WriteKind::Blocking);
            self.locals.insert(f.id(), (l, lty));
        }
        let (file, _, _) = self.cov_loc(sp);
        let tyname = self.cov_type_name(cg);
        let (merge, tweight) = self.cov_type_options(body);
        let i32t = self.b.types().bits(32, false, false);
        let c_merge = self.cov_konst(merge);
        let c_tw = self.cov_konst(tweight);
        let c_wr = self.cov_konst(u128::from(self.cx.mode.coverage));
        let owner = self.cov_owner_token(cg, &tyname, t);
        let c_max = self.cov_konst(u128::from(self.cx.mode.cov_max_bins));
        let void_ty = self.b.types().void();
        let h = self.cov_call_op(
            op::NEW,
            &format!("{tyname}{SEP}{file}"),
            &[c_merge, c_tw, c_wr, owner, c_max],
            i32t,
        );
        let hv = self.cov_u128_of(h);
        // Keep the constructor arguments the coverpoint expressions read when sampling (`ref`
        // formals are read through their actual, see `cov_bind_ctor_args`).
        for (f, a) in formals.iter().zip(actuals.iter()) {
            let stored = f
                .declared_type()
                .or_else(|| f.value_type())
                .is_some_and(|t| t.is_integral() && t.bit_width() <= 64);
            if f.formal_argument_direction() == sv_lang::ArgumentDirection::Ref || !stored {
                self.cx.cov_refs.insert((cg.id(), f.name().to_string()), *a);
                continue;
            }
            let Some(&(l, lty)) = self.locals.get(&f.id()) else {
                continue;
            };
            let u128t = self.cov_u128();
            let v = self.b.read(carc_ir::Place::Local(l), lty);
            let v = self.fit(v, u128t);
            self.cov_call_op(op::ARGSET, f.name(), &[hv, v], void_ty);
        }
        // The arguments the hidden constructor method of a class received (already locals).
        for (f, l, lty) in bound {
            let u128t = self.cov_u128();
            let v = self.b.read(carc_ir::Place::Local(*l), *lty);
            let v = self.fit(v, u128t);
            self.cov_call_op(op::ARGSET, f.name(), &[hv, v], void_ty);
        }
        // Group options.
        for o in body.covergroup_options() {
            self.cov_option(hv, cov::SCOPE_GROUP, o);
        }
        let pos = Pos::new(self.cx.design);
        let mut cp_idx = 0u128;
        let mut cross_idx = 0u128;
        let mut cp_index_of: std::collections::HashMap<sv_lang::SymbolId, u128> =
            Default::default();
        for m in body_members(body) {
            match m.kind() {
                YK::Coverpoint if cov_cp_ok(m) => {
                    cp_index_of.insert(m.id(), cp_idx);
                    self.cov_decl_coverpoint(hv, cp_idx, m, &file, &pos);
                    cp_idx += 1;
                }
                YK::CoverCross
                    if self.cov_decl_cross(hv, cross_idx, m, &cp_index_of, &file, &pos) =>
                {
                    cross_idx += 1;
                }
                _ => {}
            }
        }
        let void = self.b.types().void();
        self.cov_call_op(op::FINISH, "", &[hv], void);
        h
    }

    /// The owner token passed to `NEW`: for a clocked covergroup built in a module, the module
    /// instance's token (the sampling process of the type looks instances up by it), else 0.
    fn cov_owner_token(&mut self, cg: Symbol<'d>, tyname: &str, t: &Type<'d>) -> ValueId {
        let zero = self.cov_konst(0);
        if self.cx.samp.enabled {
            let Some(tc) = t
                .canonical()
                .covergroup_coverage_event()
                .and_then(|n| n.as_timing_control())
            else {
                return zero;
            };
            let var = self.cov_owner_var();
            // A block event (`@@(begin f)`, 19.8) has no clocking process: the subroutine's
            // own lowering samples the instances (`cov_block_events`).
            if tc.kind() != sv_lang_kinds::TimingControlKind::BlockEventList
                && !self.cx.samp.cov_clocks.iter().any(|c| c.0.id() == cg.id())
            {
                self.cx.samp.cov_clocks.push((cg, tyname.to_string(), tc));
            }
            let i32t = self.b.types().bits(32, false, false);
            let cur = self.b.read(carc_ir::Place::Var(var), i32t);
            let cur = self.cov_u128_of(cur);
            let tok = self.cov_call_op(op::OWNER, "", &[cur], i32t);
            self.b
                .write(carc_ir::Place::Var(var), tok, carc_ir::WriteKind::Blocking);
            return self.cov_u128_of(tok);
        }
        zero
    }

    /// The variable holding the token of the covergroup instances this module instance built.
    fn cov_owner_var(&mut self) -> carc_ir::VarId {
        match self.cx.samp.cov_owner {
            Some(v) => v,
            None => {
                let ty = self.b.types().bits(32, false, false);
                let v = self.cx.samp.alloc("__Vcovowner".to_string(), ty, None);
                self.cx.samp.cov_owner = Some(v);
                v
            }
        }
    }

    /// Sample every instance of covergroup type `cg` this module instance built, here.
    fn cov_sample_instances(&mut self, cg: Symbol<'d>, tyname: &str) {
        let var = self.cov_owner_var();
        let i32t = self.b.types().bits(32, false, false);
        let tok = self.b.read(carc_ir::Place::Var(var), i32t);
        let tok = self.cov_u128_of(tok);
        let hl = self.b.local("__Vcovh", i32t);
        let zero = self.cov_konst(0);
        let h0 = self.cov_call_op(op::NEXT, tyname, &[tok, zero], i32t);
        self.b
            .write(carc_ir::Place::Local(hl), h0, carc_ir::WriteKind::Blocking);
        let (head, body, done) = (self.b.new_block(), self.b.new_block(), self.b.new_block());
        self.b.jump(head);
        self.b.switch_to(head);
        let h = self.b.read(carc_ir::Place::Local(hl), i32t);
        let z32 = self.b.uint(32, 0);
        let none = self.b.bin(carc_ir::BinOp::Eq, h, z32);
        self.b.branch(none, done, body);
        self.b.switch_to(body);
        let hv = self.cov_u128_of(h);
        self.cov_sample_emit(cg, hv);
        let tok = self.b.read(carc_ir::Place::Var(var), i32t);
        let tok = self.cov_u128_of(tok);
        let hn = self.cov_u128_of(h);
        let nx = self.cov_call_op(op::NEXT, tyname, &[tok, hn], i32t);
        self.b
            .write(carc_ir::Place::Local(hl), nx, carc_ir::WriteKind::Blocking);
        self.b.jump(head);
        self.b.switch_to(done);
    }

    /// The samples a covergroup block event asks for (IEEE 1800-2023 19.8: `@@(begin f)` samples
    /// before the body of `f`, `@@(end f)` after it): called at the entry (`begin`) and at the
    /// exit of the lowering of subroutine `sub`.
    pub(crate) fn cov_block_events(&mut self, sub: Symbol<'d>, begin: bool) {
        if !self.cx.samp.enabled {
            return;
        }
        let cgs: Vec<Symbol<'d>> = self
            .cx
            .info()
            .func_syms
            .iter()
            .copied()
            .filter(|f| f.kind() == YK::CovergroupType)
            .collect();
        for cg in cgs {
            let Some(tc) = cg
                .as_type()
                .and_then(|t| t.covergroup_coverage_event())
                .and_then(|n| n.as_timing_control())
            else {
                continue;
            };
            if tc.kind() != sv_lang_kinds::TimingControlKind::BlockEventList {
                continue;
            }
            let hit = tc.block_events().iter().any(|be| {
                be.is_begin == begin
                    && be
                        .target
                        .referenced_symbol()
                        .is_some_and(|s| s.id() == sub.id())
            });
            if hit {
                let tyname = self.cov_type_name(cg);
                self.cov_sample_instances(cg, &tyname);
            }
        }
    }

    /// The process of a clocked covergroup type built in a module: on the clocking event, sample
    /// every instance of the type this module instance constructed.
    pub(crate) fn cov_clock_process(
        &mut self,
        cg: Symbol<'d>,
        tyname: &str,
        tc: sv_lang::TimingControl<'d>,
    ) -> Option<carc_ir::EventExpr> {
        let sp = sv_lang::SourceSpan::default();
        let ev = self.event_expr(tc, sp)?;
        // An event that names a constructor argument or a class member lives outside the
        // module's storage: not sampled here.
        let mut nested = false;
        for t in &ev.terms {
            let mut root = &t.place;
            while let carc_ir::Place::Index(p, _)
            | carc_ir::Place::Slice(p, ..)
            | carc_ir::Place::Field(p, _) = root
            {
                root = p;
            }
            nested |= matches!(
                root,
                carc_ir::Place::Local(_) | carc_ir::Place::ClassField(..)
            );
            t.place.values(&mut |_| nested = true);
        }
        if nested {
            return None;
        }
        self.cx.samp.cov_owner?;
        self.cov_sample_instances(cg, tyname);
        self.b.ret(None);
        Some(ev)
    }

    fn cov_u128_of(&mut self, v: ValueId) -> ValueId {
        let ty = self.cov_u128();
        self.fit(v, ty)
    }

    /// `(merge_instances, type_option.weight)` of a covergroup.
    fn cov_type_options(&mut self, body: Symbol<'d>) -> (u128, u128) {
        let (mut merge, mut weight) = (u128::from(self.cx.mode.cov_merge), 1u128);
        for o in body.covergroup_options() {
            if !o.is_type_option() {
                continue;
            }
            let Some(e) = opt_rhs(o) else { continue };
            let Some((v, _, _)) = const_planes(e) else {
                continue;
            };
            match o.name() {
                "merge_instances" => merge = v,
                "weight" => weight = v,
                _ => {}
            }
        }
        (merge, weight)
    }

    fn cov_option(&mut self, hv: ValueId, scope: u128, o: sv_lang::CoverageOption<'d>) {
        if o.is_type_option() {
            // Only the weight of an item matters per instance (merged coverage).
            if o.name() != "weight" || scope == cov::SCOPE_GROUP {
                return;
            }
            let Some(e) = opt_rhs(o) else { return };
            if e.expr_type().is_none_or(|t| t.is_error()) {
                return;
            }
            let v = self.cov_arg_expr(e);
            let s = self.cov_konst(scope);
            let k = self.cov_konst(cov::OPT_TYPE_WEIGHT);
            let void = self.b.types().void();
            self.cov_call_op(op::OPT, "", &[hv, s, k, v], void);
            return;
        }
        let key = match o.name() {
            "get_inst_coverage" => cov::OPT_GET_INST,
            "weight" => cov::OPT_WEIGHT,
            "goal" => cov::OPT_GOAL,
            "at_least" => cov::OPT_AT_LEAST,
            "auto_bin_max" => cov::OPT_AUTO_BIN_MAX,
            "per_instance" => cov::OPT_PER_INSTANCE,
            "cross_retain_auto_bins" => cov::OPT_CROSS_RETAIN,
            "name" | "comment" => {
                // A string option of the covergroup (a coverpoint's or cross's own comment is
                // not kept).
                if scope != cov::SCOPE_GROUP {
                    return;
                }
                let Some(e) = opt_rhs(o) else { return };
                let Some(text) = cov_const_str(e) else {
                    self.unsup(e.source_range(), "non-constant covergroup string option");
                    return;
                };
                let s = self.cov_konst(scope);
                let k = self.cov_konst(if o.name() == "name" {
                    cov::OPT_NAME
                } else {
                    cov::OPT_COMMENT
                });
                let void = self.b.types().void();
                self.cov_call_op(op::OPT_STR, &text, &[hv, s, k], void);
                return;
            }
            _ => return,
        };
        let Some(e) = opt_rhs(o) else { return };
        if e.expr_type().is_none_or(|t| t.is_error()) {
            return;
        }
        let v = self.cov_arg_expr(e);
        let s = self.cov_konst(scope);
        let k = self.cov_konst(key);
        let void = self.b.types().void();
        self.cov_call_op(op::OPT, "", &[hv, s, k, v], void);
    }

    fn cov_decl_coverpoint(
        &mut self,
        hv: ValueId,
        idx: u128,
        cp: Symbol<'d>,
        file: &str,
        pos: &Pos,
    ) {
        let (line, col) = pos.of_cp(cp);
        let (w, signed) = self.cov_cp_type(cp);
        let name = if cp.name().is_empty() {
            format!("__Vcoverpoint{idx}")
        } else {
            cp.name().to_string()
        };
        let void = self.b.types().void();
        let cpi = self.cov_konst(idx);
        let wv = self.cov_konst(u128::from(if w == REAL_W { 64 } else { w }));
        let sv = self.cov_konst(if w == REAL_W { 2 } else { u128::from(signed) });
        self.cov_call_op(
            op::CP,
            &format!("{name}{SEP}{file}{SEP}{line}{SEP}{col}"),
            &[hv, wv, sv],
            void,
        );
        for o in cp.cover_cross_options() {
            self.cov_option(hv, idx, o);
        }
        let mut any_bins = false;
        for b in cp.members().filter(|m| m.kind() == YK::CoverageBin) {
            if b.coverage_bin_kind() == CoverageBinKind::Bins {
                any_bins = true;
            }
            self.cov_decl_bin(hv, cpi, b, w, signed, file, pos);
        }
        if !any_bins {
            // Automatic bins.
            let t = cp
                .coverpoint_coverage_expr()
                .and_then(|e| cov_unconverted(e).expr_type());
            if let Some(t) = t.filter(|t| t.canonical().is_enum()) {
                self.cov_enum_bins(hv, cpi, &t, w);
            } else {
                let z = self.cov_konst(0);
                self.cov_call_op(
                    op::BIN,
                    &format!("auto{SEP}n{SEP}n{SEP}{file}{SEP}{line}{SEP}{col}"),
                    &[hv, cpi, z, z],
                    void,
                );
            }
        }
    }

    fn cov_enum_bins(&mut self, hv: ValueId, cpi: ValueId, t: &Type<'d>, w: u32) {
        let void = self.b.types().void();
        let _ = w;
        for m in t.canonical().enum_members() {
            let Some(v) = m
                .constant_value()
                .and_then(|c| c.as_integer().map(svint_bits))
                .map(|c| {
                    let l = |i: usize| c.value.get(i).copied().unwrap_or(0);
                    let v = u128::from(l(0)) | (u128::from(l(1)) << 64);
                    // A signed enum's negative value extends to the 128 bits.
                    if t.canonical().is_signed() && c.width < 128 && (v >> (c.width - 1)) & 1 == 1 {
                        v | (u128::MAX << c.width)
                    } else {
                        v
                    }
                })
            else {
                continue;
            };
            let vv = self.cov_konst(v);
            self.cov_call_op(op::ENUMBIN, m.name(), &[hv, cpi, vv], void);
        }
    }

    /// `$` bounds: the domain extremes of the coverpoint.
    fn cov_bound(&mut self, e: Expression<'d>, lo_side: bool, w: u32, signed: bool) -> ValueId {
        let e = cov_unconverted(e);
        if e.kind() == EK::UnboundedLiteral
            || matches!(e.constant_value(), Some(sv_lang::ConstantValue::Unbounded))
        {
            let w = w.clamp(1, 127);
            let v: i128 = match (signed, lo_side) {
                (true, true) => -(1i128 << (w - 1)),
                (true, false) => (1i128 << (w - 1)) - 1,
                (false, true) => 0,
                (false, false) => (1i128 << w) - 1,
            };
            return self.cov_konst(v as u128);
        }
        self.cov_math_expr(e)
    }

    #[allow(clippy::too_many_arguments)]
    fn cov_decl_bin(
        &mut self,
        hv: ValueId,
        cpi: ValueId,
        b: Symbol<'d>,
        w: u32,
        signed: bool,
        file: &str,
        pos: &Pos,
    ) {
        let void = self.b.types().void();
        let (bline, bcol) = pos.of(b);
        let kind = match b.coverage_bin_kind() {
            CoverageBinKind::Bins => "n",
            CoverageBinKind::IgnoreBins => "i",
            CoverageBinKind::IllegalBins => "x",
        };
        let is_array = b.coverage_bin_is_array();
        let mut flags = 0u128;
        if b.coverage_bin_is_wildcard() {
            flags |= cov::BIN_WILDCARD;
        }
        if b.coverage_bin_is_default() {
            flags |= cov::BIN_DEFAULT;
        }
        if b.coverage_bin_iff_expr().is_some() {
            flags |= cov::BIN_IFF;
        }
        let ntrans = b.coverage_bin_trans_sets().count();
        if ntrans == 0 && b.coverage_bin_values().next().is_none() && !b.coverage_bin_is_default() {
            flags |= cov::BIN_NOSET;
        }
        if ntrans > 0 {
            flags |= cov::BIN_TRANS;
        }
        let count = match (is_array, b.coverage_bin_number_of_bins_expr()) {
            (true, Some(e)) => self.cov_arg_expr(e),
            _ => self.cov_konst(0),
        };
        let fl = self.cov_konst(flags);
        let shape = if is_array { "a" } else { "s" };
        self.cov_call_op(
            op::BIN,
            &format!(
                "{}{SEP}{kind}{SEP}{shape}{SEP}{file}{SEP}{bline}{SEP}{bcol}",
                b.name()
            ),
            &[hv, cpi, count, fl],
            void,
        );
        let wild = flags & cov::BIN_WILDCARD != 0;
        if let Some(we) = b.coverage_bin_with_expr() {
            self.cov_with_values(hv, cpi, b, we, w, signed, wild);
        } else if let Some(se) = b.coverage_bin_set_coverage_expr().filter(|se| {
            se.expr_type()
                .is_some_and(|t| !t.is_error() && !t.is_integral())
        }) {
            self.cov_set_values(hv, cpi, se);
        } else {
            for v in b.coverage_bin_values() {
                self.cov_bin_value(hv, cpi, v, w, signed, wild);
            }
        }
        for set in b.coverage_bin_trans_sets() {
            self.cov_call_op(op::TSEQ, "", &[hv, cpi], void);
            for r in set.ranges() {
                let rk = match r.repeat_kind() {
                    RepeatKind::None => 0,
                    RepeatKind::Consecutive => 1,
                    RepeatKind::Nonconsecutive => 2,
                    RepeatKind::GoTo => 3,
                };
                let from = r
                    .repeat_from()
                    .and_then(const_planes)
                    .map_or(1, |(v, _, _)| v);
                let to = r
                    .repeat_to()
                    .and_then(const_planes)
                    .map_or(from, |(v, _, _)| v);
                let rkv = self.cov_konst(rk);
                let fv = self.cov_konst(from);
                let tv = self.cov_konst(to);
                self.cov_call_op(op::TITEM, "", &[hv, cpi, rkv, fv, tv], void);
                for it in r.items() {
                    if wild {
                        self.cov_wild_item(hv, cpi, it, w, signed);
                    } else {
                        self.cov_bin_value(hv, cpi, it, w, signed, false);
                    }
                }
            }
        }
    }

    /// `bins b[] = arr;` (19.5.1.2): the elements of the array expression, read when the
    /// covergroup instance is constructed, are the values of the bin.
    fn cov_set_values(&mut self, hv: ValueId, cpi: ValueId, se: Expression<'d>) {
        use carc_ir::{BinOp, Type as T, WriteKind};
        let void = self.b.types().void();
        let u128t = self.cov_u128();
        let sp = se.source_range();
        let Some((base, aty)) = self.place(se) else {
            self.unsup(sp, "covergroup bin set expression that is not a variable");
            return;
        };
        let (elem, range) = match self.b.types().get(aty).clone() {
            T::Unpacked { elem, range } => (elem, Some(range)),
            T::Dynamic { elem } | T::Queue { elem, .. } => (elem, None),
            _ => {
                self.unsup(sp, "covergroup bin set expression of this type");
                return;
            }
        };
        let int = self.b.types().bits(32, true, false);
        let var = carc_ir::Place::Local(self.b.local("__Vcovi", int));
        let (cond, body, step, exit) = (
            self.b.new_block(),
            self.b.new_block(),
            self.b.new_block(),
            self.b.new_block(),
        );
        let start = match &range {
            Some(r) => self.b.sint(32, i64::from(r.left)),
            None => self.b.sint(32, 0),
        };
        self.b.write(var.clone(), start, WriteKind::Blocking);
        self.b.jump(cond);
        self.b.switch_to(cond);
        let cur = self.b.read(var.clone(), int);
        let c = match &range {
            Some(r) => {
                let rt = self.b.sint(32, i64::from(r.right));
                let op = if r.left >= r.right {
                    BinOp::Ge
                } else {
                    BinOp::Le
                };
                self.b.bin(op, cur, rt)
            }
            None => {
                let size = self.b.emit(
                    int,
                    Op::Agg {
                        op: carc_ir::AggOp::Size,
                        target: base.clone(),
                        args: vec![],
                        with: None,
                    },
                );
                self.b.bin(BinOp::Lt, cur, size)
            }
        };
        self.b.branch(c, body, exit);
        self.b.switch_to(body);
        let at = self.b.read(var.clone(), int);
        let ev = self
            .b
            .read(carc_ir::BodyBuilder::index(base.clone(), at), elem);
        let v = self.fit(ev, u128t);
        self.cov_call_op(op::RANGE, "", &[hv, cpi, v, v], void);
        self.b.jump(step);
        self.b.switch_to(step);
        let cur = self.b.read(var.clone(), int);
        let d = match &range {
            Some(r) if r.left >= r.right => -1,
            _ => 1,
        };
        let one = self.b.sint(32, d);
        let n = self.b.bin(BinOp::Add, cur, one);
        let n = self.fit(n, int);
        self.b.write(var, n, WriteKind::Blocking);
        self.b.jump(cond);
        self.b.switch_to(exit);
    }

    /// The values of a bin with a `with (expr)` clause: every candidate value of the bin's
    /// set (constant bounds) for which `expr` holds, with `item` bound to the candidate
    /// (IEEE 1800-2023 19.5.1.1). The filter is lowered once per candidate, so it may read
    /// covergroup arguments; each candidate is a `WRANGE` taken only when its filter is true.
    #[allow(clippy::too_many_arguments)]
    fn cov_with_values(
        &mut self,
        hv: ValueId,
        cpi: ValueId,
        b: Symbol<'d>,
        we: Expression<'d>,
        w: u32,
        signed: bool,
        wild: bool,
    ) {
        const MAX_CANDIDATES: i128 = 1 << 16;
        let void = self.b.types().void();
        let u128t = self.cov_u128();
        let span = we.source_range();
        // The filter may not mention `item` (`b[] = cp with (f++ >= 0)`): it is still evaluated once
        // per candidate.
        let item_place = match cov_find_item(we) {
            Some(item) => match self.sym_place(item, span) {
                Some(p) => Some(p),
                None => return,
            },
            None => None,
        };
        let mut cands: Vec<i128> = vec![];
        let mut vals: Vec<Expression<'d>> = b.coverage_bin_values().collect();
        if vals.is_empty() && b.coverage_bin_is_array() {
            // `bins b[N] with (...)`: the values of the coverpoint itself.
            if w >= 17 {
                self.unsup(span, "covergroup bin with clause over a wide coverpoint");
                return;
            }
            let (lo, hi) = if signed {
                (-(1i128 << (w - 1)), (1i128 << (w - 1)) - 1)
            } else {
                (0, (1i128 << w) - 1)
            };
            cands.extend(lo..=hi);
            vals.clear();
        }
        for v in vals {
            if wild
                && v.kind() != EK::ValueRange
                && w < 64
                && let Some((val, unk, _)) = const_planes(cov_unconverted(v))
                && unk != 0
            {
                // A wildcard pattern: every value it matches is a candidate.
                let full = (1u128 << w) - 1;
                let free = unk & full;
                if free.count_ones() > 16 {
                    self.unsup(
                        v.source_range(),
                        "wildcard bin with clause over more than 16 wildcard bits",
                    );
                    return;
                }
                let mut sub = free;
                loop {
                    cands.push(((val & full & !free) | sub) as i128);
                    if sub == 0 {
                        break;
                    }
                    sub = (sub - 1) & free;
                }
                continue;
            }
            let (lo, hi) = if v.kind() == EK::ValueRange {
                let ops = v.operands();
                let [l, r] = ops[..] else { continue };
                (cov_const_int(l), cov_const_int(r))
            } else {
                let c = cov_const_int(v);
                (c, c)
            };
            let (Some(lo), Some(hi)) = (lo, hi) else {
                self.unsup(
                    v.source_range(),
                    "covergroup bin with clause over non-constant values",
                );
                return;
            };
            if hi < lo {
                continue;
            }
            if hi - lo >= MAX_CANDIDATES || cands.len() as i128 + (hi - lo) >= MAX_CANDIDATES {
                self.unsup(
                    v.source_range(),
                    "covergroup bin with clause over more than 65536 candidate values",
                );
                return;
            }
            cands.extend(lo..=hi);
        }
        for c in cands {
            let k = self.cov_konst(c as u128);
            if let Some((place, ity)) = &item_place {
                let kv = self.fit(k, *ity);
                self.b
                    .write(place.clone(), kv, carc_ir::WriteKind::Blocking);
            }
            let cond = self.expr(we);
            let cond = self.fit(cond, u128t);
            self.cov_call_op(op::WRANGE, "", &[hv, cpi, k, k, cond], void);
        }
    }

    /// An item of a wildcard transition (`2'b0x => 2'b1x`): X, Z and ? bits match both values
    /// (IEEE 1800-2023 19.5.4), so the item stands for every value the pattern covers.
    fn cov_wild_item(
        &mut self,
        hv: ValueId,
        cpi: ValueId,
        v: Expression<'d>,
        w: u32,
        signed: bool,
    ) {
        let void = self.b.types().void();
        let Some((val, unk, _)) = const_planes(cov_unconverted(v)) else {
            self.cov_bin_value(hv, cpi, v, w, signed, false);
            return;
        };
        if v.kind() == EK::ValueRange || w >= 128 {
            self.cov_bin_value(hv, cpi, v, w, signed, false);
            return;
        }
        let full = (1u128 << w) - 1;
        let free = unk & full;
        if free.count_ones() > 12 {
            self.unsup(
                v.source_range(),
                "wildcard transition item with more than 12 wildcard bits",
            );
            return;
        }
        let base = val & full & !free;
        let mut sub = free;
        loop {
            let raw = base | sub;
            let x = if signed && raw >> (w - 1) & 1 == 1 {
                (raw as i128 - (1i128 << w)) as u128
            } else {
                raw
            };
            let k = self.cov_konst(x);
            self.cov_call_op(op::RANGE, "", &[hv, cpi, k, k], void);
            if sub == 0 {
                break;
            }
            sub = (sub - 1) & free;
        }
    }

    /// One value or `[lo:hi]` range of a bin.
    fn cov_bin_value(
        &mut self,
        hv: ValueId,
        cpi: ValueId,
        v: Expression<'d>,
        w: u32,
        signed: bool,
        wild: bool,
    ) {
        let void = self.b.types().void();
        if v.expr_type().is_none_or(|t| t.is_error()) {
            return;
        }
        if w == REAL_W || self.cov_has_real_bound(v) {
            self.cov_real_bin_value(hv, cpi, v, w == REAL_W);
            return;
        }
        if v.kind() == EK::ValueRange {
            let ops = v.operands();
            let [l, r] = ops[..] else {
                self.unsup(v.source_range(), "covergroup range form");
                return;
            };
            let lo = self.cov_bound(l, true, w, signed);
            let hi = self.cov_bound(r, false, w, signed);
            self.cov_call_op(op::RANGE, "", &[hv, cpi, lo, hi], void);
            return;
        }
        if wild && let Some((val, unk, pw)) = const_planes(cov_unconverted(v)) {
            let mask = if w >= 128 {
                u128::MAX
            } else {
                (1u128 << w) - 1
            } & !unk;
            let a = self.cov_konst(val & mask);
            let m = self.cov_konst(mask);
            self.cov_call_op(op::WILD, "", &[hv, cpi, a, m], void);
            {
                let pw = pw.min(128);
                let pmask = if pw >= 128 {
                    u128::MAX
                } else {
                    (1u128 << pw) - 1
                } & !unk;
                let signed_pat = cov_unconverted(v)
                    .expr_type()
                    .is_some_and(|t| t.is_signed());
                let (a, m) = (self.cov_konst(val & pmask), self.cov_konst(pmask));
                let (pwv, sv) = (
                    self.cov_konst(u128::from(pw)),
                    self.cov_konst(u128::from(signed_pat)),
                );
                self.cov_call_op(op::WILDX, "", &[hv, cpi, a, m, pwv, sv], void);
            }
            return;
        }
        // A value with X or Z bits takes part in no bin (IEEE 1800-2023 19.5.7).
        if const_planes(cov_unconverted(v)).is_some_and(|(_, unk, _)| unk != 0) {
            return;
        }
        // An unsigned value that fills the coverpoint's width but not its positive range
        // reads as the signed value of those bits.
        if signed
            && w < 128
            && let Some((val, 0, _)) = const_planes(cov_unconverted(v))
            && !cov_unconverted(v)
                .expr_type()
                .is_some_and(|t| t.is_signed())
            && val >= 1u128 << (w - 1)
            && val < 1u128 << w
        {
            let neg = (val as i128) - (1i128 << w);
            let x = self.cov_konst(neg as u128);
            self.cov_call_op(op::RANGE, "", &[hv, cpi, x, x], void);
            return;
        }
        let x = self.cov_math_expr(v);
        self.cov_call_op(op::RANGE, "", &[hv, cpi, x, x], void);
    }

    fn cov_has_real_bound(&self, v: Expression<'d>) -> bool {
        if v.kind() == EK::ValueRange {
            v.operands().iter().any(|o| cov_real_const(*o).is_some())
        } else {
            cov_real_const(v).is_some()
        }
    }

    /// A bin value that is real: the value or range itself for a real coverpoint, the integers
    /// it contains for an integral one (IEEE 1800-2023 19.5.7).
    fn cov_real_bin_value(&mut self, hv: ValueId, cpi: ValueId, v: Expression<'d>, real_cp: bool) {
        let void = self.b.types().void();
        let (lo, hi) = if v.kind() == EK::ValueRange {
            let ops = v.operands();
            let [l, r] = ops[..] else { return };
            (cov_real_const(l), cov_real_const(r))
        } else {
            (cov_real_const(v), cov_real_const(v))
        };
        let (Some(lo), Some(hi)) = (lo, hi) else {
            self.unsup(v.source_range(), "covergroup bound of this form");
            return;
        };
        if real_cp {
            let a = self.cov_konst(u128::from(lo.to_bits()));
            let b = self.cov_konst(u128::from(hi.to_bits()));
            self.cov_call_op(op::RANGE, "", &[hv, cpi, a, b], void);
            return;
        }
        let single = v.kind() != EK::ValueRange;
        let (ilo, ihi) = (lo.ceil(), hi.floor());
        if (single && lo.fract() != 0.0) || ilo > ihi || !ilo.is_finite() || !ihi.is_finite() {
            return;
        }
        let a = self.cov_konst(ilo as i128 as u128);
        let b = self.cov_konst(ihi as i128 as u128);
        self.cov_call_op(op::RANGE, "", &[hv, cpi, a, b], void);
    }

    fn cov_decl_cross(
        &mut self,
        hv: ValueId,
        idx: u128,
        x: Symbol<'d>,
        cps: &std::collections::HashMap<sv_lang::SymbolId, u128>,
        file: &str,
        pos: &Pos,
    ) -> bool {
        let void = self.b.types().void();
        let all: Vec<_> = x.cover_cross_targets().collect();
        let targets: Vec<u128> = all
            .iter()
            .filter_map(|t| cps.get(&t.id()).copied())
            .collect();
        // A cross item that is no declared coverpoint (an implicit one) drops the whole cross.
        if targets.len() != all.len() || targets.is_empty() {
            return false;
        }
        let mut args = vec![hv];
        args.push(self.cov_konst(targets.len() as u128));
        for t in &targets {
            args.push(self.cov_konst(*t));
        }
        let (line, col) = pos.of(x);
        let xname = if x.name().is_empty() {
            format!("__cross{}", pos.implicit_num(x))
        } else {
            enc_name(x.name())
        };
        self.cov_call_op(
            op::CROSS,
            &format!("{xname}{SEP}{file}{SEP}{line}{SEP}{col}"),
            &args,
            void,
        );
        for o in x.cover_cross_options() {
            self.cov_option(hv, cov::SCOPE_CROSS + idx, o);
        }
        if x.cover_cross_iff_expr().is_some() {
            let hx = self.cov_konst(idx);
            self.cov_call_op(op::XIFF, "", &[args[0], hx], void);
        }
        // The cross's own `bins` / `ignore_bins` / `illegal_bins` selections.
        let dims: Vec<(String, u32, bool)> = all
            .iter()
            .map(|t| {
                let (w, sg) = self.cov_cp_type(*t);
                (t.name().to_string(), w, sg)
            })
            .collect();
        if let Some(cb) = x.members().find(|m| m.kind() == YK::CoverCrossBody) {
            for b in cb.members().filter(|m| m.kind() == YK::CoverageBin) {
                let (bl, bc) = pos.of(b);
                let kind = match b.coverage_bin_kind() {
                    CoverageBinKind::Bins => "n",
                    CoverageBinKind::IgnoreBins => "i",
                    CoverageBinKind::IllegalBins => "x",
                };
                let hx = self.cov_konst(idx);
                let has_guard = self.cov_konst(u128::from(b.coverage_bin_iff_expr().is_some()));
                self.cov_call_op(
                    op::XBIN,
                    &format!("{}{SEP}{kind}{SEP}{file}{SEP}{bl}{SEP}{bc}", b.name()),
                    &[args[0], hx, has_guard],
                    void,
                );
                let sem = b.coverage_bin_cross_select_expr();
                if let Some(bs) = pos.node(b).and_then(BinsSelectionSyntax::cast) {
                    self.cov_emit_sel(args[0], hx, bs.expr(), sem, &dims, x.name());
                }
            }
        }
        true
    }

    /// Emit the postfix selection of a cross bin: syntax gives the structure and the names, the
    /// bound tree the `intersect` values.
    fn cov_emit_sel(
        &mut self,
        hv: ValueId,
        hx: ValueId,
        e: BinsSelectExpressionSyntax<'_>,
        sem: Option<SemNode<'d>>,
        dims: &[(String, u32, bool)],
        xn: &str,
    ) {
        let void = self.b.types().void();
        let kids = sem.map(|n| n.children()).unwrap_or_default();
        match e {
            BinsSelectExpressionSyntax::BinsSelectConditionExpr(c) => {
                let text: String = c.name().syntax().text().split_whitespace().collect();
                // The cross's own name selects every tuple.
                if text.strip_prefix('\\').unwrap_or(&text) == xn {
                    let dv = self.cov_konst(u128::MAX - 1);
                    self.cov_call_op(op::XLEAF, "", &[hv, hx, dv], void);
                    return;
                }
                let (cpn, bin) = text.split_once('.').unwrap_or((text.as_str(), ""));
                let dim = dims.iter().position(|d| d.0 == cpn).unwrap_or(usize::MAX);
                let dv = self.cov_konst(dim as u128);
                self.cov_call_op(op::XLEAF, bin, &[hv, hx, dv], void);
                let (w, sg) = dims.get(dim).map_or((32, false), |d| (d.1, d.2));
                if c.intersects().is_some() {
                    for k in kids {
                        let Some(v) = k.as_expression() else { continue };
                        if v.kind() == EK::ValueRange {
                            let ops = v.operands();
                            if let [l, r] = ops[..] {
                                let lo = self.cov_bound(l, true, w, sg);
                                let hi = self.cov_bound(r, false, w, sg);
                                self.cov_call_op(op::XRANGE, "", &[hv, hx, lo, hi], void);
                            }
                        } else {
                            let x = self.cov_math_expr(v);
                            self.cov_call_op(op::XRANGE, "", &[hv, hx, x, x], void);
                        }
                    }
                }
            }
            BinsSelectExpressionSyntax::UnaryBinsSelectExpr(u) => {
                self.cov_emit_sel(
                    hv,
                    hx,
                    BinsSelectExpressionSyntax::BinsSelectConditionExpr(u.expr()),
                    kids.first().copied(),
                    dims,
                    xn,
                );
                self.cov_call_op(op::XNOT, "", &[hv, hx], void);
            }
            BinsSelectExpressionSyntax::BinaryBinsSelectExpr(b) => {
                self.cov_emit_sel(hv, hx, b.left(), kids.first().copied(), dims, xn);
                self.cov_emit_sel(hv, hx, b.right(), kids.get(1).copied(), dims, xn);
                let is_and = b.op().is_some_and(|t| t.text() == "&&");
                self.cov_call_op(if is_and { op::XAND } else { op::XOR }, "", &[hv, hx], void);
            }
            BinsSelectExpressionSyntax::ParenthesizedBinsSelectExpr(p) => {
                self.cov_emit_sel(hv, hx, p.expr(), sem, dims, xn);
            }
            BinsSelectExpressionSyntax::BinSelectWithFilterExpr(w) => {
                self.cov_emit_sel(hv, hx, w.expr(), kids.first().copied(), dims, xn);
                let filter = kids.get(1).and_then(|k| k.as_expression());
                let matches = if let Some(m) = w.matches_clause() {
                    let text: String = m.syntax().text().split_whitespace().collect();
                    if text.ends_with('$') {
                        Some(u128::MAX)
                    } else {
                        kids.get(2)
                            .and_then(|k| k.as_expression())
                            .and_then(cov_const_int)
                            .map(|v| v.max(1) as u128)
                    }
                } else {
                    Some(0)
                };
                let (Some(filter), Some(matches)) = (filter, matches) else {
                    self.unsup(
                        sv_lang::SourceSpan::default(),
                        "cross bin select `with` expression of this form",
                    );
                    return;
                };
                self.cov_emit_with(hv, hx, filter, matches, dims);
            }
            BinsSelectExpressionSyntax::SimpleBinsSelectExpr(sm)
                if {
                    let t: String = sm.expr().syntax().text().split_whitespace().collect();
                    t.strip_prefix('\\').unwrap_or(&t) == xn
                } =>
            {
                // The cross's own name selects every tuple.
                let dv = self.cov_konst(u128::MAX - 1);
                self.cov_call_op(op::XLEAF, "", &[hv, hx, dv], void);
            }
            _ => {
                // A set expression: selects nothing here.
                let dv = self.cov_konst(u128::MAX);
                self.cov_call_op(op::XLEAF, "\u{1}", &[hv, hx, dv], void);
            }
        }
    }

    /// The `with (expr)` filter of a cross select expression (19.6.1.2): the cross items the
    /// filter names are iterators; the filter is lowered once per value tuple of those items, and
    /// each tuple that satisfies it is handed to the run time (`XWTUP`).
    fn cov_emit_with(
        &mut self,
        hv: ValueId,
        hx: ValueId,
        filter: Expression<'d>,
        matches: u128,
        dims: &[(String, u32, bool)],
    ) {
        const MAX_TUPLES: i128 = 1 << 12;
        let void = self.b.types().void();
        let span = filter.source_range();
        let mut iters: Vec<Symbol<'d>> = Vec::new();
        cov_find_iters(filter, &mut iters);
        // the cross items the filter names, in cross order
        let mut used: Vec<(usize, Symbol<'d>)> = Vec::new();
        for it in iters {
            if let Some(d) = dims.iter().position(|x| x.0 == it.name())
                && !used.iter().any(|(k, _)| *k == d)
            {
                used.push((d, it));
            }
        }
        used.sort_by_key(|(d, _)| *d);
        let mut domains: Vec<Vec<i128>> = Vec::new();
        let mut total: i128 = 1;
        for (d, _) in &used {
            let (_, w, sg) = &dims[*d];
            if *w > 12 {
                self.unsup(
                    span,
                    "cross bin select `with` over a coverpoint of more than 12 bits",
                );
                return;
            }
            let (lo, hi) = if *sg {
                (-(1i128 << (w - 1)), (1i128 << (w - 1)) - 1)
            } else {
                (0, (1i128 << w) - 1)
            };
            total *= hi - lo + 1;
            if total > MAX_TUPLES {
                self.unsup(
                    span,
                    "cross bin select `with` over more than 4096 value tuples",
                );
                return;
            }
            domains.push((lo..=hi).collect());
        }
        let mut args = vec![
            hv,
            hx,
            self.cov_konst(matches),
            self.cov_konst(used.len() as u128),
        ];
        for (d, _) in &used {
            args.push(self.cov_konst(*d as u128));
        }
        self.cov_call_op(op::XWBEGIN, "", &args, void);
        let u128t = self.cov_u128();
        let mut places = Vec::new();
        for (_, it) in &used {
            match self.sym_place(*it, span) {
                Some(p) => places.push(p),
                None => return,
            }
        }
        let mut pos = vec![0usize; used.len()];
        loop {
            let mut targs = vec![hv, hx];
            let mut vals = Vec::new();
            for (k, (place, ity)) in places.iter().enumerate() {
                let v = domains[k][pos[k]];
                let kv = self.cov_konst(v as u128);
                let kv = self.fit(kv, *ity);
                self.b
                    .write(place.clone(), kv, carc_ir::WriteKind::Blocking);
                vals.push(self.cov_konst(v as u128));
            }
            let cond = self.expr(filter);
            let cond = self.fit(cond, u128t);
            targs.push(cond);
            targs.extend(vals);
            self.cov_call_op(op::XWTUP, "", &targs, void);
            let mut k = pos.len();
            loop {
                if k == 0 {
                    return;
                }
                k -= 1;
                pos[k] += 1;
                if pos[k] < domains[k].len() {
                    break;
                }
                pos[k] = 0;
            }
        }
    }

    /// `X.option.field` / `X.type_option.field` / `cg::type_option.field`.
    fn cov_option_ref(&mut self, e: Expression<'d>) -> Option<OptRef> {
        if e.kind() != EK::MemberAccess {
            return None;
        }
        let f = e.member_symbol()?;
        let inner = e.operands().first().copied()?;
        let o = match inner.kind() {
            EK::MemberAccess => inner.member_symbol()?,
            // `cg::type_option.weight`: the property is named through the type's scope.
            _ => inner.referenced_symbol()?,
        };
        if o.kind() != YK::ClassProperty || !matches!(o.name(), "option" | "type_option") {
            return None;
        }
        // The property belongs to the covergroup, or to one of its coverpoints or crosses.
        let owner = o.parent()?;
        let item = matches!(owner.kind(), YK::Coverpoint | YK::CoverCross).then_some(owner);
        let body = if item.is_some() {
            owner.parent()?
        } else {
            owner
        };
        let body = Some(body).filter(|b| b.kind() == YK::CovergroupBody)?;
        let cg = body.parent().filter(|c| c.kind() == YK::CovergroupType)?;
        if o.name() == "type_option" {
            // Type options belong to the type: no instance needed.
            let name = f.name().to_string();
            let key = match name.as_str() {
                "weight" => cov::OPT_WEIGHT,
                "goal" => cov::OPT_GOAL,
                "merge_instances" => cov::OPT_MERGE,
                "comment" => {
                    let text = body
                        .covergroup_options()
                        .filter(|op| op.is_type_option() && op.name() == "comment")
                        .find_map(opt_rhs)
                        .and_then(cov_const_str)
                        .unwrap_or_default();
                    return Some(OptRef::TypeStr(text));
                }
                "strobe" => {
                    let v = body
                        .covergroup_options()
                        .filter(|op| op.is_type_option() && op.name() == "strobe")
                        .find_map(opt_rhs)
                        .and_then(const_planes)
                        .map_or(0, |(v, _, _)| v);
                    return Some(OptRef::TypeConst(v));
                }
                _ => return None,
            };
            let declared = body
                .covergroup_options()
                .filter(|op| op.is_type_option() && op.name() == name)
                .find_map(opt_rhs)
                .and_then(const_planes)
                .map_or(
                    match name.as_str() {
                        "weight" => 1,
                        "goal" => 100,
                        "merge_instances" => u128::from(self.cx.mode.cov_merge),
                        _ => 0,
                    },
                    |(v, _, _)| v,
                );
            return Some(OptRef::Type(self.cov_type_name(cg), key, declared));
        }
        let recv = inner.operands().first().copied()?;
        let (inst_recv, scope) = match item {
            // `cg_inst.cp.option.weight`: the receiver is the item of an instance.
            Some(it) => {
                let base = (recv.kind() == EK::MemberAccess)
                    .then(|| recv.operands().first().copied())
                    .flatten()?;
                (base, self.cov_item_scope(body, it)?)
            }
            None => (recv, cov::SCOPE_GROUP),
        };
        if !inst_recv.expr_type()?.canonical().is_covergroup() {
            return None;
        }
        let (key, is_str) = match f.name() {
            "weight" => (cov::OPT_WEIGHT, false),
            "goal" => (cov::OPT_GOAL, false),
            "at_least" => (cov::OPT_AT_LEAST, false),
            "auto_bin_max" => (cov::OPT_AUTO_BIN_MAX, false),
            "per_instance" => (cov::OPT_PER_INSTANCE, false),
            "get_inst_coverage" => (cov::OPT_GET_INST, false),
            "name" => (cov::OPT_NAME, true),
            "comment" => (cov::OPT_COMMENT, true),
            _ => return None,
        };
        let h = self.expr(inst_recv);
        let hv = self.cov_u128_of(h);
        Some(OptRef::Inst(hv, scope, key, is_str))
    }

    /// Read of an option.
    pub(crate) fn cov_option_read(&mut self, e: Expression<'d>, ty: TypeId) -> Option<ValueId> {
        let r = self.cov_option_ref(e)?;
        let i32t = self.b.types().bits(32, true, false);
        Some(match r {
            OptRef::Type(tn, key, declared) => {
                let k = self.cov_konst(key);
                let d = self.cov_konst(declared);
                let v = self.cov_call_op(op::TOPT_GET, &tn, &[k, d], i32t);
                self.fit(v, ty)
            }
            OptRef::TypeStr(text) => {
                let st = self.b.types().string();
                self.b.konst(st, Const::Str(text))
            }
            OptRef::TypeConst(v) => {
                let k = self.cov_konst(v);
                self.fit(k, ty)
            }
            OptRef::Inst(hv, scope, key, is_str) => {
                let s = self.cov_konst(scope);
                let k = self.cov_konst(key);
                if is_str {
                    let st = self.b.types().string();
                    self.cov_call_op(op::OPT_GETS, "", &[hv, s, k], st)
                } else {
                    let r = self.cov_call_op(op::OPT_GET, "", &[hv, s, k], i32t);
                    self.fit(r, ty)
                }
            }
        })
    }

    /// Write of an option: `cg.option.weight = 2;`, `cg::type_option.weight = 2;`.
    pub(crate) fn cov_option_assign(
        &mut self,
        lhs: Expression<'d>,
        rhs: Expression<'d>,
        ty: TypeId,
    ) -> Option<ValueId> {
        let r = self.cov_option_ref(lhs)?;
        let void = self.b.types().void();
        match r {
            OptRef::Type(tn, key, _) => {
                let k = self.cov_konst(key);
                let v = self.cov_arg_expr(rhs);
                self.cov_call_op(op::TOPT_SET, &tn, &[k, v], void);
            }
            OptRef::TypeStr(_) | OptRef::TypeConst(_) => {
                self.unsup(
                    lhs.source_range(),
                    "assignment to this covergroup type option",
                );
            }
            OptRef::Inst(hv, scope, key, is_str) => {
                let s = self.cov_konst(scope);
                let k = self.cov_konst(key);
                if is_str {
                    let Some(text) = cov_const_str(rhs) else {
                        self.unsup(rhs.source_range(), "non-constant covergroup string option");
                        return Some(self.poison(ty));
                    };
                    self.cov_call_op(op::OPT_STR, &text, &[hv, s, k], void);
                } else {
                    let v = self.cov_arg_expr(rhs);
                    self.cov_call_op(op::OPT, "", &[hv, s, k, v], void);
                }
            }
        }
        Some(self.poison(ty))
    }

    /// A call of a built-in covergroup method: `sample`, `get_inst_coverage`, ...
    pub(crate) fn cov_method(
        &mut self,
        e: Expression<'d>,
        sub: Symbol<'d>,
        ty: TypeId,
    ) -> Option<ValueId> {
        let parent = sub.parent()?;
        if matches!(parent.kind(), YK::Coverpoint | YK::CoverCross) {
            return self.cov_item_method(e, sub, parent, ty);
        }
        if parent.kind() != YK::CovergroupBody {
            return None;
        }
        let sp = e.source_range();
        let recv = e.call_this_class();
        let (cg, h) = match recv {
            Some(recv) => {
                let cg = recv.expr_type()?.canonical().as_symbol();
                (cg, self.expr(recv))
            }
            None => {
                // `cg::get_coverage()`: the type's own method.
                let cg = parent.parent().filter(|c| c.kind() == YK::CovergroupType)?;
                (cg, self.cov_konst(0))
            }
        };
        let hv = self.cov_u128_of(h);
        let void = self.b.types().void();
        self.set_loc(sp);
        let name = sub.name();
        Some(match name {
            "sample" => {
                if let (Some(recv), Some(&(cid, fid))) = (recv, self.cx.classes.cov.get(&cg.id())) {
                    // a covergroup a derived class extends samples through the vtable (19.4.1)
                    let slot = self
                        .cx
                        .classes
                        .cov_ext
                        .contains(&cg.id())
                        .then(|| self.cx.classes.cov_slots.get(&cg.id()).map(|s| s.0))
                        .flatten();
                    // An embedded covergroup: call the class's synthesised sample method on the
                    // object that owns the handle.
                    let obj = match recv.kind() {
                        EK::MemberAccess => match recv.operands().first().copied() {
                            Some(base) => self.expr(base),
                            None => return Some(self.poison(ty)),
                        },
                        _ => match self.this_value(sp) {
                            Some(t) => t,
                            None => return Some(self.poison(ty)),
                        },
                    };
                    let mut args = vec![Arg::Val(h)];
                    let mut actuals = e.operands();
                    let nformals = sub.subroutine_arguments().count();
                    if actuals.len() > nformals {
                        actuals.remove(0);
                    }
                    for a in actuals {
                        let v = self.expr(a);
                        args.push(Arg::Val(v));
                    }
                    self.set_loc(sp);
                    let callee = match slot {
                        Some(s) => carc_ir::Callee::Virtual(obj, s),
                        None => carc_ir::Callee::Method(obj, cid, fid),
                    };
                    self.b.emit(void, Op::Call { callee, args })
                } else if let Some(callee) = self.cov_sampler_callee(cg) {
                    // A covergroup of another instance: its own sampling function evaluates
                    // the coverpoints there.
                    let mut args = vec![Arg::Val(h)];
                    let formals: Vec<Symbol<'d>> = sub.subroutine_arguments().collect();
                    let mut actuals = e.operands();
                    if actuals.len() > formals.len() {
                        actuals.remove(0);
                    }
                    for (f, a) in formals.iter().zip(actuals.iter()) {
                        let v = self.expr(*a);
                        let v = match f.declared_type().or_else(|| f.value_type()) {
                            Some(ft) => match self.lty(&ft) {
                                Ok(lty) => self.fit(v, lty),
                                Err(_) => v,
                            },
                            None => v,
                        };
                        args.push(Arg::Val(v));
                    }
                    self.set_loc(sp);
                    self.b.emit(void, Op::Call { callee, args })
                } else {
                    self.cov_sample(cg, hv, e);
                    self.cov_call_op(op::NOP, "", &[], void)
                }
            }
            "get_inst_coverage" => {
                let real = self.b.types().real();
                let r = self.cov_call_op(op::INST_COV, "", &[hv], real);
                let sc = self.cov_konst(cov::SCOPE_GROUP);
                self.cov_store_counts(e, |s, which| {
                    let wv = s.cov_konst(which);
                    let i32t = s.b.types().bits(32, false, false);
                    s.cov_call_op(op::COUNTS, "", &[hv, sc, wv], i32t)
                });
                self.convert(r, ty)
            }
            "get_coverage" => {
                let real = self.b.types().real();
                let (merge, tw) = self.cov_type_options(body_of(cg)?);
                let m = self.cov_konst(merge);
                let w = self.cov_konst(tw);
                let tn = self.cov_type_name(cg);
                let r = self.cov_call_op(op::TYPE_COV, &tn, &[m, w], real);
                let sc = self.cov_konst(cov::SCOPE_GROUP);
                self.cov_store_counts(e, |s, which| {
                    let wv = s.cov_konst(which);
                    let i32t = s.b.types().bits(32, false, false);
                    s.cov_call_op(op::TCOUNTS, &tn, &[m, sc, wv], i32t)
                });
                self.convert(r, ty)
            }
            "start" | "stop" => {
                let opc = if name == "start" { op::START } else { op::STOP };
                self.cov_call_op(opc, "", &[hv], void)
            }
            "set_inst_name" => {
                let Some(nm) = e.operands().last().copied().and_then(cov_const_str) else {
                    self.unsup(sp, "set_inst_name with a non-constant name");
                    return Some(self.poison(ty));
                };
                self.cov_call_op(op::SETNAME, &nm, &[hv], void)
            }
            _ => {
                self.unsup(sp, &format!("covergroup method '{name}'"));
                self.poison(ty)
            }
        })
    }

    /// The `(ref int covered, ref int total)` arguments of `get_coverage` / `get_inst_coverage`
    /// (IEEE 1800-2023 19.9): when the call has them, `counts(0)` and `counts(1)` are stored.
    fn cov_store_counts(
        &mut self,
        e: Expression<'d>,
        mut counts: impl FnMut(&mut Self, u128) -> ValueId,
    ) {
        let ops = e.operands();
        if ops.len() < 2 {
            return;
        }
        for (k, a) in ops[ops.len() - 2..].iter().enumerate() {
            let a = crate::defs::lvalue_of(*a);
            // An omitted argument is filled with its (constant) default.
            if a.kind() == EK::IntegerLiteral {
                continue;
            }
            let Some((pl, pty)) = self.place(a) else {
                continue;
            };
            let v = counts(self, k as u128);
            let v = self.fit(v, pty);
            self.b.write(pl, v, carc_ir::WriteKind::Blocking);
        }
    }

    /// The `OPT` scope of a coverpoint or cross of a covergroup body (its index among the
    /// items `cov_decl_*` declare), or `None` for one that is not declared.
    fn cov_item_scope(&self, body: Symbol<'d>, item: Symbol<'d>) -> Option<u128> {
        let (mut cps, mut crosses) = (0u128, 0u128);
        let mut idx: std::collections::HashSet<sv_lang::SymbolId> = Default::default();
        for m in body_members(body) {
            match m.kind() {
                YK::Coverpoint if cov_cp_ok(m) => {
                    if m.id() == item.id() {
                        return Some(cps);
                    }
                    idx.insert(m.id());
                    cps += 1;
                }
                YK::CoverCross => {
                    let all: Vec<_> = m.cover_cross_targets().collect();
                    if all.is_empty() || !all.iter().all(|t| idx.contains(&t.id())) {
                        continue;
                    }
                    if m.id() == item.id() {
                        return Some(cov::SCOPE_CROSS + crosses);
                    }
                    crosses += 1;
                }
                _ => {}
            }
        }
        None
    }

    /// `cg_inst.cp.get_coverage()` / `.get_inst_coverage()` (with the optional count arguments)
    /// on a coverpoint or cross.
    fn cov_item_method(
        &mut self,
        e: Expression<'d>,
        sub: Symbol<'d>,
        item: Symbol<'d>,
        ty: TypeId,
    ) -> Option<ValueId> {
        let body = item.parent().filter(|b| b.kind() == YK::CovergroupBody)?;
        let cg = body.parent().filter(|c| c.kind() == YK::CovergroupType)?;
        let sp = e.source_range();
        let scope = self.cov_item_scope(body, item)?;
        let real = self.b.types().real();
        let i32t = self.b.types().bits(32, false, false);
        let sc = self.cov_konst(scope);
        let name = sub.name();
        match name {
            "get_inst_coverage" => {
                let recv = e.call_this_class()?;
                let base = (recv.kind() == EK::MemberAccess)
                    .then(|| recv.operands().first().copied())
                    .flatten()?;
                let h = self.expr(base);
                let hv = self.cov_u128_of(h);
                self.set_loc(sp);
                let r = self.cov_call_op(op::ITEM_COV, "", &[hv, sc], real);
                self.cov_store_counts(e, |s, which| {
                    let wv = s.cov_konst(which);
                    s.cov_call_op(op::COUNTS, "", &[hv, sc, wv], i32t)
                });
                Some(self.convert(r, ty))
            }
            "get_coverage" => {
                let (merge, _) = self.cov_type_options(body);
                let m = self.cov_konst(merge);
                let tn = self.cov_type_name(cg);
                self.set_loc(sp);
                let r = self.cov_call_op(op::TITEM_COV, &tn, &[m, sc], real);
                self.cov_store_counts(e, |s, which| {
                    let wv = s.cov_konst(which);
                    s.cov_call_op(op::TCOUNTS, &tn, &[m, sc, wv], i32t)
                });
                Some(self.convert(r, ty))
            }
            _ => None,
        }
    }

    /// `cg.sample(args)` outside a class: evaluate the coverpoints here and hand the values to the
    /// runtime.
    fn cov_sample(&mut self, cg: Symbol<'d>, hv: ValueId, e: Expression<'d>) {
        let Some(body) = body_of(cg) else { return };
        // Sample arguments (`with function sample(int x)`) are locals of the coverpoint
        // expressions.
        if let Some(sample) = body.members().find(|m| m.name() == "sample") {
            let formals: Vec<Symbol<'d>> = sample.subroutine_arguments().collect();
            let mut actuals = e.operands();
            if actuals.len() > formals.len() {
                actuals.remove(0);
            }
            let mut pairs = Vec::new();
            for (f, a) in formals.iter().zip(actuals.iter()) {
                let Some(ft) = f.declared_type().or_else(|| f.value_type()) else {
                    continue;
                };
                let Ok(lty) = self.lty(&ft) else { continue };
                let v = self.expr(*a);
                let v = self.fit(v, lty);
                pairs.push((*f, v, lty));
            }
            for (f, v, lty) in pairs {
                let l = self.b.local(f.name(), lty);
                self.b
                    .write(carc_ir::Place::Local(l), v, carc_ir::WriteKind::Blocking);
                self.cov_bind_sample_arg(cg, f, l, lty);
            }
        }
        self.cov_sample_emit(cg, hv);
    }

    /// Bind the constructor arguments of the covergroup that its sampling expressions (coverpoint
    /// expressions, `iff` guards) read: a value argument is loaded from the instance (`ARGGET`),
    /// a `ref` argument is read through the actual the constructor was given.
    fn cov_bind_ctor_args(
        &mut self,
        cg: Symbol<'d>,
        body: Symbol<'d>,
        hv: ValueId,
    ) -> Vec<sv_lang::SymbolId> {
        let mut bound = Vec::new();
        let mut sampled: Vec<Expression<'d>> = vec![];
        for m in body_members(body) {
            match m.kind() {
                YK::Coverpoint => {
                    sampled.extend(m.coverpoint_coverage_expr());
                    sampled.extend(m.coverpoint_iff_expr());
                    for b in m.members().filter(|b| b.kind() == YK::CoverageBin) {
                        sampled.extend(b.coverage_bin_iff_expr());
                    }
                }
                YK::CoverCross => sampled.extend(m.cover_cross_iff_expr()),
                _ => {}
            }
        }
        let mut used: std::collections::HashSet<String> = Default::default();
        fn names<'d>(e: Expression<'d>, out: &mut std::collections::HashSet<String>) {
            if e.kind() == EK::NamedValue
                && let Some(s) = e.referenced_symbol()
                && s.kind() == YK::FormalArgument
            {
                out.insert(s.name().to_string());
            }
            for c in e.as_sem_node().children() {
                if let Some(x) = c.as_expression() {
                    names(x, out);
                }
            }
        }
        for e in sampled {
            names(e, &mut used);
        }
        if used.is_empty() {
            return bound;
        }
        let mut seen = std::collections::HashSet::new();
        let formals: Vec<Symbol<'d>> = cg
            .members()
            .chain(body.members())
            .filter(|m| m.kind() == YK::FormalArgument)
            .collect();
        for g in &formals {
            let name = g.name().to_string();
            if !used.contains(&name)
                || self.locals.contains_key(&g.id())
                || !seen.insert(name.clone())
            {
                continue;
            }
            let ids: Vec<_> = formals
                .iter()
                .filter(|x| x.name() == name)
                .map(|x| x.id())
                .collect();
            if g.formal_argument_direction() == sv_lang::ArgumentDirection::Ref {
                let Some(actual) = self.cx.cov_refs.get(&(cg.id(), name.clone())).copied() else {
                    self.unsup(
                        sv_lang::SourceSpan::default(),
                        &format!("covergroup ref argument '{name}' sampled before its constructor"),
                    );
                    continue;
                };
                if let Some((pl, pty)) = self.place(actual) {
                    for id in ids {
                        self.ref_alias.insert(id.clone(), (pl.clone(), pty));
                        bound.push(id);
                    }
                }
                continue;
            }
            let Some(ft) = g.declared_type().or_else(|| g.value_type()) else {
                continue;
            };
            let Ok(lty) = self.lty(&ft) else { continue };
            // `cov_new` stores (ARGSET) only an integral of at most 64 bits. A handle (class,
            // virtual interface) or a wider value is not a 64-bit number, so it is read through the
            // actual the constructor was given, evaluated here (see `cov_refs`).
            if !(ft.is_integral() && ft.bit_width() <= 64) {
                let Some(actual) = self.cx.cov_refs.get(&(cg.id(), name.clone())).copied() else {
                    self.unsup(
                        sv_lang::SourceSpan::default(),
                        &format!("covergroup argument '{name}' sampled before its constructor"),
                    );
                    continue;
                };
                let v = self.expr(actual);
                let v = self.fit(v, lty);
                let l = self.b.local(&name, lty);
                self.b
                    .write(carc_ir::Place::Local(l), v, carc_ir::WriteKind::Blocking);
                for id in ids {
                    self.locals.insert(id.clone(), (l, lty));
                    bound.push(id);
                }
                continue;
            }
            let u64t = self.b.types().bits(64, false, false);
            let r = self.cov_call_op(op::ARGGET, &name, &[hv], u64t);
            let v = self.fit(r, lty);
            let l = self.b.local(&name, lty);
            self.b
                .write(carc_ir::Place::Local(l), v, carc_ir::WriteKind::Blocking);
            for id in ids {
                self.locals.insert(id.clone(), (l, lty));
                bound.push(id);
            }
        }
        bound
    }

    /// Make the sample argument `f` visible to the coverpoint expressions, which refer to the
    /// covergroup's own copy of the symbol.
    fn cov_bind_sample_arg(
        &mut self,
        cg: Symbol<'d>,
        f: Symbol<'d>,
        l: carc_ir::LocalId,
        lty: TypeId,
    ) {
        self.locals.insert(f.id(), (l, lty));
        for g in cg.members().filter(|m| m.kind() == YK::FormalArgument) {
            if g.name() == f.name() {
                self.locals.insert(g.id(), (l, lty));
            }
        }
    }

    /// Evaluate every coverpoint and call `SAMPLE` on the handle `hv`. A coverpoint whose `iff`
    /// guard is false is not evaluated (IEEE 1800-2023 19.5); the guards of bins and crosses
    /// follow the coverpoint pairs, in declaration order.
    fn cov_sample_emit(&mut self, cg: Symbol<'d>, hv: ValueId) {
        let Some(body) = body_of(cg) else { return };
        let bound = self.cov_bind_ctor_args(cg, body, hv);
        let mut pairs = vec![];
        let mut guards = vec![];
        let mut declared = std::collections::HashSet::new();
        for m in body_members(body) {
            match m.kind() {
                YK::Coverpoint if cov_cp_ok(m) => {
                    declared.insert(m.id());
                    let pair = self.cov_sample_point(m);
                    pairs.push(pair);
                    for b in m.members().filter(|b| b.kind() == YK::CoverageBin) {
                        if let Some(g) = b.coverage_bin_iff_expr() {
                            guards.push(self.cov_guard(cg, b, g));
                        }
                    }
                }
                YK::CoverCross => {
                    let all: Vec<_> = m.cover_cross_targets().collect();
                    if !all.is_empty() && all.iter().all(|t| declared.contains(&t.id())) {
                        if let Some(g) = m.cover_cross_iff_expr() {
                            guards.push(self.cov_guard(cg, m, g));
                        }
                        if let Some(cb) = m.members().find(|c| c.kind() == YK::CoverCrossBody) {
                            for b in cb.members().filter(|b| b.kind() == YK::CoverageBin) {
                                if let Some(g) = b.coverage_bin_iff_expr() {
                                    guards.push(self.cov_guard(cg, b, g));
                                }
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        let mut args = vec![hv];
        for (v, en) in pairs {
            args.push(v);
            args.push(en);
        }
        args.extend(guards);
        let i32t = self.b.types().bits(32, false, false);
        let illegal = self.cov_call_op(op::SAMPLE, "", &args, i32t);
        self.cov_report_illegal(cg, hv, illegal);
        // The bindings belong to this handle only.
        for id in bound {
            self.locals.remove(&id);
            self.ref_alias.remove(&id);
        }
    }

    /// Report the illegal bins the sample hit, each as a failed assertion followed by `$stop`
    /// at the line of the bin.
    fn cov_report_illegal(&mut self, cg: Symbol<'d>, hv: ValueId, count: ValueId) {
        let sp = sv_lang::SourceSpan::default();
        let zero = self.b.uint(32, 0);
        let any = self.b.bin(carc_ir::BinOp::Ne, count, zero);
        let (head, body, done) = (self.b.new_block(), self.b.new_block(), self.b.new_block());
        self.b.branch(any, head, done);
        self.b.switch_to(head);
        let i32t = self.b.types().bits(32, false, false);
        let line = self.cov_call_op(op::ILLLINE, "", &[hv], i32t);
        let z = self.b.uint(32, 0);
        let none = self.b.bin(carc_ir::BinOp::Eq, line, z);
        self.b.branch(none, done, body);
        self.b.switch_to(body);
        let st = self.b.types().string();
        let scope = format!("{}{}", self.cx.mode.model_prefix, cg.hierarchical_path());
        let msg = self.cov_call_op(op::ILLMSG, &scope, &[hv], st);
        let t64 = self.b.types().bits(64, false, false);
        let void = self.b.types().void();
        self.set_loc(sp);
        let now = self.sys_emit(t64, SysFn::Time, vec![]);
        self.sys_emit(
            void,
            SysFn::Display {
                kind: carc_ir::DisplayKind::Write,
                fmt: "[%0t] %%Error: %s\n".to_string(),
                fd: false,
            },
            vec![Arg::Val(now), Arg::Val(msg)],
        );
        // `$stop` at the line of the bin that was hit.
        let pos = Pos::new(self.cx.design);
        let mut spans: Vec<(u32, sv_lang::SourceSpan)> = Vec::new();
        if let Some(bd) = body_of(cg) {
            for m in body_members(bd) {
                if m.kind() != YK::Coverpoint {
                    continue;
                }
                for b in m
                    .members()
                    .filter(|b| b.kind() == YK::CoverageBin)
                    .filter(|b| b.coverage_bin_kind() == CoverageBinKind::IllegalBins)
                {
                    let l = pos.of(b).0;
                    let span = b
                        .coverage_bin_values()
                        .next()
                        .map(|v| v.source_range())
                        .or_else(|| b.coverage_bin_iff_expr().map(|v| v.source_range()));
                    if let Some(span) = span
                        && !spans.iter().any(|s| s.0 == l)
                    {
                        spans.push((l, span));
                    }
                }
            }
        }
        let all = self.b.new_block();
        for (l, span) in spans {
            let lv = self.b.uint(32, u64::from(l));
            let eq = self.b.bin(carc_ir::BinOp::Eq, line, lv);
            let (hit, next) = (self.b.new_block(), self.b.new_block());
            self.b.branch(eq, hit, next);
            self.b.switch_to(hit);
            self.stop_maybe(span);
            self.b.jump(all);
            self.b.switch_to(next);
        }
        self.b.jump(all);
        self.b.switch_to(all);
        self.b.jump(head);
        self.b.switch_to(done);
    }

    /// The `iff` guard of the bin or cross `owner` as 0/1. slang cannot bind `this.member`
    /// inside a covergroup (an invalid expression); that spelling is read from the source and
    /// resolved against the enclosing class.
    fn cov_guard(&mut self, cg: Symbol<'d>, owner: Symbol<'d>, g: Expression<'d>) -> ValueId {
        if g.expr_type().is_some_and(|t| !t.is_error()) {
            let v = self.expr(g);
            let c = self.cond_bit(v);
            return self.cov_u128_of(c);
        }
        let pos = Pos::new(self.cx.design);
        let name = pos.node(owner).and_then(|n| {
            let text = pos.trees.iter().find_map(|(_, t)| t.get(n.byte_range()))?;
            let i = text.find("iff")?;
            let rest = text[i + 3..].trim_start().strip_prefix('(')?.trim_start();
            let rest = rest
                .strip_prefix("this")?
                .trim_start()
                .strip_prefix('.')?
                .trim_start();
            let end = rest
                .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                .unwrap_or(rest.len());
            let (id, tail) = rest.split_at(end);
            tail.trim_start().starts_with(')').then(|| id.to_string())
        });
        let prop = name.and_then(|nm| {
            cg.parent()?
                .members()
                .find(|m| m.kind() == YK::ClassProperty && m.name() == nm)
        });
        if let Some(prop) = prop
            && let Some(this) = self.this_value(g.source_range())
            && let Some((pl, ty)) = self.property_place(Some(this), prop.id())
        {
            let v = self.b.read(pl, ty);
            let c = self.cond_bit(v);
            return self.cov_u128_of(c);
        }
        self.unsup(g.source_range(), "covergroup iff guard of this form");
        self.cov_konst(1)
    }

    /// `(value, enable)` of a coverpoint; the value expression runs only when enabled.
    fn cov_sample_point(&mut self, m: Symbol<'d>) -> (ValueId, ValueId) {
        let Some(ce) = m.coverpoint_coverage_expr() else {
            return (self.cov_konst(0), self.cov_konst(0));
        };
        let Some(iff) = m.coverpoint_iff_expr() else {
            return (self.cov_arg_expr(ce), self.cov_konst(1));
        };
        let u128t = self.cov_u128();
        let lv = self.b.local("__Vcovv", u128t);
        let le = self.b.local("__Vcove", u128t);
        let zero = self.cov_konst(0);
        let one = self.cov_konst(1);
        self.b.write(
            carc_ir::Place::Local(lv),
            zero,
            carc_ir::WriteKind::Blocking,
        );
        self.b.write(
            carc_ir::Place::Local(le),
            zero,
            carc_ir::WriteKind::Blocking,
        );
        let c = self.expr(iff);
        let c = self.cond_bit(c);
        let (yes, join) = (self.b.new_block(), self.b.new_block());
        self.b.branch(c, yes, join);
        self.b.switch_to(yes);
        let v = self.cov_arg_expr(ce);
        self.b
            .write(carc_ir::Place::Local(lv), v, carc_ir::WriteKind::Blocking);
        self.b
            .write(carc_ir::Place::Local(le), one, carc_ir::WriteKind::Blocking);
        self.b.jump(join);
        self.b.switch_to(join);
        (
            self.b.read(carc_ir::Place::Local(lv), u128t),
            self.b.read(carc_ir::Place::Local(le), u128t),
        )
    }
}

/// The synthesised `sample` method of an embedded covergroup: `(this, handle, sample args..)`.
/// It runs with `this` so the coverpoint expressions can read the class properties.
pub(crate) fn lower_class_sample<'d>(
    cx: &mut crate::expr::Cx<'_, 'd>,
    types: &mut carc_ir::TypeTable,
    ci: &crate::class::ClassInfo<'d>,
    cg: Symbol<'d>,
) -> (carc_ir::Func, carc_ir::Body) {
    let void = types.void();
    let b = carc_ir::BodyBuilder::new(types);
    let mut lw = Lower::new(cx, b);
    let this = lw.b.param("this", ci.ty, carc_ir::ArgDir::Input);
    lw.this = Some((this, ci.ty));
    lw.cur_class = Some(ci.id);
    lw.cur_class_sym = Some(ci.sym);
    let i32t = lw.b.types().bits(32, false, false);
    let h = lw.b.param("h", i32t, carc_ir::ArgDir::Input);
    if let Some(body) = body_of(cg)
        && let Some(sample) = body.members().find(|m| m.name() == "sample")
    {
        for f in sample.subroutine_arguments() {
            let Some(ft) = f.declared_type().or_else(|| f.value_type()) else {
                continue;
            };
            let Ok(lty) = lw.lty(&ft) else { continue };
            let l = lw.b.param(f.name(), lty, carc_ir::ArgDir::Input);
            lw.cov_bind_sample_arg(cg, f, l, lty);
        }
    }
    let hr = lw.b.read(carc_ir::Place::Local(h), i32t);
    let hv = lw.cov_u128_of(hr);
    lw.cov_sample_emit(cg, hv);
    lw.b.ret(None);
    let body = lw.b.finish();
    (
        carc_ir::Func {
            name: carc_ir::Symbol::new("sample"),
            kind: carc_ir::FuncKind::Function,
            ret: void,
            lifetime: carc_ir::Lifetime::Automatic,
            body: carc_ir::id(0),
            loc: carc_ir::SrcLoc::NONE,
        },
        body,
    )
}

/// The constructor arguments of the covergroup that `cg` extends, at the root of the chain of
/// `covergroup extends` (19.4.1): an extending covergroup takes the arguments of its base.
fn root_formals<'d>(cg: Symbol<'d>) -> Vec<Symbol<'d>> {
    let mut cur = cg;
    while let Some(b) = cur
        .as_type()
        .and_then(|t| t.covergroup_base_group())
        .map(|b| b.canonical().as_symbol())
    {
        cur = b;
    }
    cur.as_type()
        .map(|t| t.canonical().covergroup_arguments().collect())
        .unwrap_or_default()
}

/// Is the covergroup formal passed by value to the hidden constructor method (an integral value of
/// up to 64 bits, not `ref`)?
fn by_value_formal(f: Symbol<'_>) -> bool {
    f.formal_argument_direction() != sv_lang::ArgumentDirection::Ref
        && f.declared_type()
            .or_else(|| f.value_type())
            .is_some_and(|t| t.is_integral() && t.bit_width() <= 64)
}

/// The hidden method that constructs the embedded covergroup `cg` of a class: `(this, args) -> handle`.
/// `cg = new` of a base class calls it through the vtable, so an object of a derived class that
/// extends the covergroup (19.4.1) builds the extending one.
pub(crate) fn lower_class_cov_new<'d>(
    cx: &mut crate::expr::Cx<'_, 'd>,
    types: &mut carc_ir::TypeTable,
    ci: &crate::class::ClassInfo<'d>,
    cg: Symbol<'d>,
) -> (carc_ir::Func, carc_ir::Body) {
    let b = carc_ir::BodyBuilder::new(types);
    let mut lw = Lower::new(cx, b);
    let this = lw.b.param("this", ci.ty, carc_ir::ArgDir::Input);
    lw.this = Some((this, ci.ty));
    lw.cur_class = Some(ci.id);
    lw.cur_class_sym = Some(ci.sym);
    let i32t = lw.b.types().bits(32, false, false);
    // the constructor arguments of the root covergroup are parameters (see `cov_new`)
    let mut bound = Vec::new();
    let formals = root_formals(cg);
    if formals.iter().all(|f| by_value_formal(*f)) {
        for f in formals {
            let Some(ft) = f.declared_type().or_else(|| f.value_type()) else {
                continue;
            };
            let Ok(lty) = lw.lty(&ft) else { continue };
            let l = lw.b.param(f.name(), lty, carc_ir::ArgDir::Input);
            lw.locals.insert(f.id(), (l, lty));
            bound.push((f, l, lty));
        }
    }
    let h = match cg.as_type() {
        Some(t) => lw.cov_new_core(cg, &t, sv_lang::SourceSpan::default(), &[], &bound, i32t),
        None => lw.poison(i32t),
    };
    lw.b.ret(Some(h));
    let body = lw.b.finish();
    (
        carc_ir::Func {
            name: carc_ir::Symbol::new(&format!("__Vcovnew_{}", cg.name())),
            kind: carc_ir::FuncKind::Function,
            ret: i32t,
            lifetime: carc_ir::Lifetime::Automatic,
            body: carc_ir::id(0),
            loc: carc_ir::SrcLoc::NONE,
        },
        body,
    )
}

/// Whether covergroup type `cg` gets a sampling function in the instance that declares it: a
/// covergroup of a module, interface or program (not of a class, package or checker).
pub(crate) fn inst_sampler(cg: Symbol<'_>) -> bool {
    if cg.kind() != YK::CovergroupType || body_of(cg).is_none() {
        return false;
    }
    // A constructor argument read through the actual the constructor was given (a `ref` formal, a
    // handle or a wide value, see `cov_bind_ctor_args`) is only known where `new` is lowered:
    // such a covergroup is sampled in place.
    if let Some(t) = cg.as_type() {
        for f in t.covergroup_arguments() {
            let stored = f
                .declared_type()
                .or_else(|| f.value_type())
                .is_some_and(|t| t.is_integral() && t.bit_width() <= 64);
            if f.formal_argument_direction() == sv_lang::ArgumentDirection::Ref || !stored {
                return false;
            }
        }
    }
    let mut cur = cg.parent();
    while let Some(s) = cur {
        match s.kind() {
            YK::InstanceBody => return true,
            YK::GenerateBlock => cur = s.parent(),
            _ => return false,
        }
    }
    false
}

/// The sampling function of an instance's covergroup: `(handle, sample args..)`. It runs in the
/// declaring instance, so the coverpoint expressions read that instance's variables however
/// `sample()` was reached (`u.c.sample()` from outside, 19.3).
pub(crate) fn lower_inst_sample<'d>(
    cx: &mut crate::expr::Cx<'_, 'd>,
    types: &mut carc_ir::TypeTable,
    cg: Symbol<'d>,
) -> (carc_ir::Func, carc_ir::Body) {
    let void = types.void();
    let b = carc_ir::BodyBuilder::new(types);
    let mut lw = Lower::new(cx, b);
    let i32t = lw.b.types().bits(32, false, false);
    let h = lw.b.param("h", i32t, carc_ir::ArgDir::Input);
    if let Some(body) = body_of(cg)
        && let Some(sample) = body.members().find(|m| m.name() == "sample")
    {
        for f in sample.subroutine_arguments() {
            let Some(ft) = f.declared_type().or_else(|| f.value_type()) else {
                continue;
            };
            let Ok(lty) = lw.lty(&ft) else { continue };
            let l = lw.b.param(f.name(), lty, carc_ir::ArgDir::Input);
            lw.cov_bind_sample_arg(cg, f, l, lty);
        }
    }
    let hr = lw.b.read(carc_ir::Place::Local(h), i32t);
    let hv = lw.cov_u128_of(hr);
    lw.cov_sample_emit(cg, hv);
    lw.b.ret(None);
    let body = lw.b.finish();
    (
        carc_ir::Func {
            name: carc_ir::Symbol::new(&format!("__Vcovsample_{}", cg.name())),
            kind: carc_ir::FuncKind::Function,
            ret: void,
            lifetime: carc_ir::Lifetime::Automatic,
            body: carc_ir::id(0),
            loc: carc_ir::SrcLoc::NONE,
        },
        body,
    )
}
