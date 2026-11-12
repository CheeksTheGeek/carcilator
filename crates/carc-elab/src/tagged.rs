// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Tagged unions (IEEE 1800-2023 7.3.2, 11.9) and pattern matching (12.6).
//!
//! A tagged union (packed or not) is one bit vector: the tag, the index of the member in
//! declaration order in `ceil(log2(members))` bits, in the most significant bits, and below it
//! the member value right-justified, zero-filled up to the widest member (the layout 7.3.2
//! gives a packed tagged union). A member that is not a vector is stored as its bit stream: a
//! `real` as its 64 bits, an unpacked struct or array as the concatenation of its elements
//! (the bit-stream cast of 6.24.3). The tag and the member are read back with plain selects.
//!
//! slang's binding gives no accessor for the member a `tagged M v` expression or a `tagged M p`
//! pattern names, so it is read from the source text of the node (`tagged`, then the identifier).

use crate::expr::Lower;
use carc_ir::{BinOp, Op, Place, RealKind, Type as IrType, TypeId, TypeTable, ValueId, WriteKind};
use sv_lang::{Condition, ExprCondition, Expression, Pattern, SourceSpan, Statement, Symbol, Type};
use sv_lang_kinds::PatternKind as PK;

/// Width of the bit stream of a member of CIR type `ty`: a vector, a real, a struct or a fixed
/// array of those, or nothing (`void`). `None` for a type without a fixed bit stream.
pub(crate) fn stream_bits(types: &mut TypeTable, ty: TypeId) -> Option<u32> {
    match types.get(ty).clone() {
        IrType::Bits { width, .. } => Some(width),
        IrType::Real(RealKind::ShortReal) => Some(32),
        IrType::Real(_) => Some(64),
        IrType::Void => Some(0),
        IrType::Struct { fields } => {
            let mut sum = 0u32;
            for (_, f) in fields {
                sum = sum.checked_add(stream_bits(types, f)?)?;
            }
            Some(sum)
        }
        IrType::Unpacked { elem, range } => stream_bits(types, elem)?.checked_mul(range.len()),
        _ => None,
    }
}

/// Is any vector inside `ty` four-state?
fn four_state_inside(types: &mut TypeTable, ty: TypeId) -> bool {
    match types.get(ty).clone() {
        IrType::Bits { four_state, .. } => four_state,
        IrType::Struct { fields } => fields.iter().any(|(_, f)| four_state_inside(types, *f)),
        IrType::Unpacked { elem, .. } => four_state_inside(types, elem),
        _ => false,
    }
}

/// The layout of a tagged union (or, with `tagged` false, an untagged unpacked union whose members
/// are not all vectors) with members of CIR types `members`: the tag width, the payload width (the
/// widest member) and the CIR type of the whole value.
pub(crate) fn layout(
    types: &mut TypeTable,
    members: &[(TypeId, u32)],
    tagged: bool,
) -> Option<(u32, u32, TypeId)> {
    let n = members.len() as u32;
    let tag_w = if !tagged || n <= 1 {
        0
    } else {
        32 - (n - 1).leading_zeros()
    };
    let mut pay_w = 0;
    let mut fs = false;
    for &(m, w) in members {
        // a member without a fixed-size bit stream (string, dynamic array, handle) has no layout
        stream_bits(types, m)?;
        pay_w = pay_w.max(w);
        fs |= four_state_inside(types, m);
    }
    let total = (tag_w + pay_w).max(1);
    Some((tag_w, pay_w, types.bits(total, false, fs)))
}

/// Width of the bit stream of a member of slang type `t` and CIR type `cty` (a shortreal is 32
/// bits, though the CIR holds it in a double; every other width is that of the CIR type).
pub(crate) fn member_width(types: &mut TypeTable, t: &Type<'_>, cty: TypeId) -> u32 {
    let c = t.canonical();
    if c.is_void() {
        0
    } else if c.is_floating() {
        c.bit_width() as u32
    } else {
        stream_bits(types, cty).unwrap_or(0)
    }
}

/// A tagged union member as the lowering sees it.
pub(crate) struct Member<'d> {
    pub name: String,
    pub sty: Type<'d>,
    pub cty: TypeId,
    pub width: u32,
}

pub(crate) struct Tagged<'d> {
    pub tag_w: u32,
    pub pay_w: u32,
    pub members: Vec<Member<'d>>,
}

/// The member names of the structure pattern in `text` (`'{reg2: .r2, reg1: .r1}`) in the order
/// written, or `None` when the pattern is positional (`'{.r1, .r2}`).
fn struct_pattern_names(text: &str) -> Option<Vec<String>> {
    let body = &text[text.find("'{")? + 2..];
    let (mut depth, mut in_str) = (0i32, false);
    let (mut items, mut cur) = (Vec::new(), String::new());
    for ch in body.chars() {
        if in_str {
            cur.push(ch);
            in_str = ch != '"';
            continue;
        }
        match ch {
            '"' => {
                in_str = true;
                cur.push(ch);
            }
            '(' | '[' | '{' => {
                depth += 1;
                cur.push(ch);
            }
            ')' | ']' => {
                depth -= 1;
                cur.push(ch);
            }
            '}' if depth == 0 => {
                items.push(std::mem::take(&mut cur));
                break;
            }
            '}' => {
                depth -= 1;
                cur.push(ch);
            }
            ',' if depth == 0 => items.push(std::mem::take(&mut cur)),
            _ => cur.push(ch),
        }
    }
    let mut names = Vec::new();
    for it in &items {
        let t = it.trim_start();
        let id: String = t
            .chars()
            .take_while(|c| c.is_alphanumeric() || *c == '_')
            .collect();
        let rest = t[id.len()..].trim_start();
        if id.is_empty() || !rest.starts_with(':') || rest.starts_with("::") {
            return None;
        }
        names.push(id);
    }
    Some(names)
}

/// `s` without the leading `tagged` keyword and white space, up to the end of the identifier
/// after it.
fn member_name_in(text: &str) -> Option<String> {
    // slang hands a parenthesised operand the syntax of its parentheses: `(tagged M v)`
    let mut t = text.trim_start();
    while let Some(r) = t.strip_prefix('(') {
        t = r.trim_start();
    }
    let t = t.strip_prefix("tagged")?.trim_start();
    // `tagged` may be preceded by parentheses of a pattern: callers pass the node's own text
    let name: String = t
        .chars()
        .take_while(|c| c.is_alphanumeric() || *c == '_' || *c == '$')
        .collect();
    (!name.is_empty()).then_some(name)
}

impl<'x, 'a, 'd, 't> Lower<'x, 'a, 'd, 't> {
    /// The layout of the tagged union type `ut`, `None` (after reporting) if a member has no
    /// bit stream (a string, a dynamic array, a class handle).
    pub(crate) fn tagged_of(&mut self, ut: &Type<'d>, sp: SourceSpan) -> Option<Tagged<'d>> {
        let mut members = Vec::new();
        for f in ut.canonical().fields() {
            let st = f.declared_type().or_else(|| f.value_type())?;
            let cty = self.lty(&st).ok()?;
            if stream_bits(self.b.types(), cty).is_none() {
                self.unsup(sp, "tagged union member without a fixed-size bit stream");
                return None;
            }
            let width = member_width(self.b.types(), &st, cty);
            members.push(Member {
                name: f.name().to_string(),
                sty: st,
                cty,
                width,
            });
        }
        let cts: Vec<(TypeId, u32)> = members.iter().map(|m| (m.cty, m.width)).collect();
        let (tag_w, pay_w, _) = layout(self.b.types(), &cts, ut.canonical().is_tagged_union())?;
        Some(Tagged {
            tag_w,
            pay_w,
            members,
        })
    }

    /// The text of the syntax node `n` came from (without comments), if it has syntax.
    fn node_text(&self, f: impl Fn(&sv_lang::SyntaxTree) -> Option<String>) -> Option<String> {
        self.cx.design.syntax_trees().iter().find_map(f)
    }

    /// `v` (of the member's CIR type `cty`) as `width` bits of payload.
    fn payload_of(
        &mut self,
        v: ValueId,
        sty: &Type<'d>,
        cty: TypeId,
        sp: SourceSpan,
    ) -> Option<ValueId> {
        match self.b.types().get(cty).clone() {
            IrType::Bits { .. } => Some(self.fit(v, cty)),
            IrType::Real(_) => {
                self.set_loc(sp);
                let (w, op) = if sty.canonical().bit_width() == 32 {
                    (32, Op::ShortToBits(v))
                } else {
                    (64, Op::RealToBits(v))
                };
                let bt = self.b.types().bits(w, false, false);
                Some(self.b.emit(bt, op))
            }
            IrType::Struct { .. } | IrType::Unpacked { .. } => {
                let w = stream_bits(self.b.types(), cty)?;
                let bt = self.b.types().bits(w.max(1), false, false);
                self.bitstream_cast(v, bt, sp)
            }
            _ => None,
        }
    }

    /// The member value of CIR type `cty` held in the low bits of `payload`.
    fn value_of_payload(
        &mut self,
        payload: ValueId,
        sty: &Type<'d>,
        cty: TypeId,
        sp: SourceSpan,
    ) -> Option<ValueId> {
        self.set_loc(sp);
        match self.b.types().get(cty).clone() {
            IrType::Bits { .. } => Some(self.fit(payload, cty)),
            IrType::Real(_) => {
                let i = self.b.info(payload);
                let two = if i.four_state {
                    self.b.cast(payload, false, false)
                } else {
                    payload
                };
                let op = if sty.canonical().bit_width() == 32 {
                    Op::BitsToShort(two)
                } else {
                    Op::BitsToReal(two)
                };
                Some(self.b.emit(cty, op))
            }
            IrType::Struct { .. } | IrType::Unpacked { .. } => {
                self.bitstream_cast(payload, cty, sp)
            }
            _ => None,
        }
    }

    /// `tagged M [v]` (11.9).
    pub(crate) fn tagged_union_expr(&mut self, e: Expression<'d>, ty: TypeId) -> ValueId {
        let sp = e.source_range();
        let Some(ut) = e.expr_type() else {
            return self.poison(ty);
        };
        let Some(info) = self.tagged_of(&ut, sp) else {
            return self.poison(ty);
        };
        let name = self.node_text(|t| {
            e.syntax(t)
                .and_then(|n| member_name_in(&crate::expr::strip_comments(&n.text())))
        });
        let Some(idx) = name
            .as_ref()
            .and_then(|nm| info.members.iter().position(|m| &m.name == nm))
        else {
            self.unsup(
                sp,
                "tagged union expression whose member could not be determined",
            );
            return self.poison(ty);
        };
        let m = &info.members[idx];
        let (mcty, mw, msty) = (m.cty, m.width, m.sty);
        let mut parts = Vec::new();
        if info.tag_w > 0 {
            parts.push(self.b.uint(info.tag_w, idx as u64));
        }
        if info.pay_w > mw {
            let z = self.b.uint(info.pay_w - mw, 0);
            parts.push(z);
        }
        if mw > 0 {
            let Some(val) = e.tagged_union_value() else {
                self.unsup(sp, "tagged union expression without a value");
                return self.poison(ty);
            };
            let v = self.expr(val);
            let Some(p) = self.payload_of(v, &msty, mcty, sp) else {
                self.unsup(sp, "tagged union member value of this type");
                return self.poison(ty);
            };
            parts.push(p);
        }
        self.set_loc(sp);
        let all = if parts.len() == 1 {
            parts[0]
        } else {
            self.b.concat(&parts)
        };
        self.fit(all, ty)
    }

    /// The index of member `f` of the tagged union `ut`.
    fn tagged_member_index(info: &Tagged<'d>, name: &str) -> Option<usize> {
        info.members.iter().position(|m| m.name == name)
    }

    /// Run-time check of a member access: the tag of `v` must be member `idx` (7.3.2: a read
    /// or write that disagrees with the tag is a run-time error).
    fn tag_check(&mut self, v: ValueId, info: &Tagged<'d>, idx: usize, sp: SourceSpan) {
        if info.tag_w == 0 {
            return;
        }
        self.set_loc(sp);
        let lsb = self.b.sint(32, i64::from(info.pay_w));
        let tag = self.b.extract(v, lsb, info.tag_w);
        let want = self.b.uint(info.tag_w, idx as u64);
        let bad = self.b.bin(BinOp::CaseNe, tag, want);
        let (err, ok) = (self.b.new_block(), self.b.new_block());
        self.b.branch(bad, err, ok);
        self.b.switch_to(err);
        let void = self.b.types().void();
        self.sys_emit(
            void,
            carc_ir::SysFn::Severity {
                sev: carc_ir::Severity::Fatal,
                fmt: format!(
                    "tagged union: member '{}' accessed while the tag selects another member",
                    info.members[idx].name
                ),
            },
            vec![],
        );
        self.b.jump(ok);
        self.b.switch_to(ok);
    }

    /// `u.M` of a tagged union `u` (7.3.2, 11.9).
    pub(crate) fn tagged_member_read(
        &mut self,
        e: Expression<'d>,
        base: Expression<'d>,
        member: Symbol<'d>,
        ty: TypeId,
    ) -> ValueId {
        let sp = e.source_range();
        let Some(ut) = base.expr_type() else {
            return self.poison(ty);
        };
        let Some(info) = self.tagged_of(&ut, sp) else {
            return self.poison(ty);
        };
        let Some(idx) = Self::tagged_member_index(&info, member.name()) else {
            return self.poison(ty);
        };
        let v = self.expr(base);
        self.tag_check(v, &info, idx, sp);
        let (w, cty) = (info.members[idx].width, info.members[idx].cty);
        let sty = info.members[idx].sty;
        if w == 0 {
            return self.poison(ty);
        }
        self.set_loc(sp);
        let z = self.b.sint(32, 0);
        let payload = self.b.extract(v, z, w);
        match self.value_of_payload(payload, &sty, cty, sp) {
            Some(m) => self.fit_any(m, ty),
            None => self.poison(ty),
        }
    }

    /// `v` as the value of type `ty` (a vector fits, anything else is already of that type).
    fn fit_any(&mut self, v: ValueId, ty: TypeId) -> ValueId {
        if self.is_bits(ty) && self.bi(v).is_some() {
            self.fit(v, ty)
        } else {
            v
        }
    }

    /// The place of the vector member `u.M` of a tagged union at `bp`: its low bits.
    pub(crate) fn tagged_member_place(
        &mut self,
        e: Expression<'d>,
        base: Expression<'d>,
        member: Symbol<'d>,
    ) -> Option<(Place, TypeId)> {
        let sp = e.source_range();
        let ut = base.expr_type()?;
        let info = self.tagged_of(&ut, sp)?;
        let idx = Self::tagged_member_index(&info, member.name())?;
        let (w, cty) = (info.members[idx].width, info.members[idx].cty);
        let fs = match self.b.types().get(cty) {
            IrType::Bits { four_state, .. } => *four_state,
            _ => {
                // not a vector: only a read can reach here (`lvalue_in_tagged_payload` refuses
                // an assignment); a select of it addresses a temporary holding the member
                let v = self.tagged_member_read(e, base, member, cty);
                return Some((self.spill(v, cty), cty));
            }
        };
        let (bp, _) = self.place(base)?;
        let lsb = self.b.sint(32, 0);
        let ty = self.b.types().bits(w, false, fs);
        Some((
            carc_ir::BodyBuilder::slice(bp, lsb, w, carc_ir::SliceDir::Fixed),
            ty,
        ))
    }

    /// Is `t` an untagged unpacked union kept as one bit vector because a member is not a vector
    /// (a `real`, a struct, an array)? Its members are read and written as in a tagged union,
    /// without a tag.
    pub(crate) fn is_payload_union(&mut self, t: &Type<'d>) -> bool {
        let c = t.canonical();
        if !c.is_unpacked_union() || c.is_tagged_union() {
            return false;
        }
        matches!(
            self.lty(t).map(|ty| self.b.types().get(ty).clone()),
            Ok(IrType::Bits { view: None, .. })
        )
    }

    /// `u.M = v` where `M` is a member that is not a vector of a tagged or payload union: the
    /// value is packed into the payload bits (a tagged union also checks the tag).
    pub(crate) fn payload_member_assign(
        &mut self,
        lhs: Expression<'d>,
        rhs: Expression<'d>,
        ty: TypeId,
    ) -> Option<ValueId> {
        use sv_lang_kinds::ExpressionKind as EK;
        if lhs.kind() != EK::MemberAccess {
            return None;
        }
        let base = lhs.operands().first().copied().or_else(|| lhs.operand())?;
        let bt = base.expr_type()?;
        if !(bt.canonical().is_tagged_union() || self.is_payload_union(&bt)) {
            return None;
        }
        if lhs.expr_type().is_some_and(|t| t.canonical().is_integral()) {
            return None;
        }
        let sp = lhs.source_range();
        let member = lhs.member_symbol()?;
        let info = self.tagged_of(&bt, sp)?;
        let idx = Self::tagged_member_index(&info, member.name())?;
        let (w, cty) = (info.members[idx].width, info.members[idx].cty);
        let sty = info.members[idx].sty;
        let v = self.expr(rhs);
        let pb = self.payload_of(v, &sty, cty, sp)?;
        let (bp, bty) = self.place(base)?;
        if info.tag_w > 0 {
            let cur = self.b.read(bp.clone(), bty);
            self.tag_check(cur, &info, idx, sp);
        }
        if w > 0 {
            self.set_loc(sp);
            let lsb = self.b.sint(32, 0);
            let pt = self.b.types().bits(w, false, false);
            let pv = self.fit(pb, pt);
            self.b.write(
                carc_ir::BodyBuilder::slice(bp, lsb, w, carc_ir::SliceDir::Fixed),
                pv,
                WriteKind::Blocking,
            );
        }
        let _ = ty;
        Some(v)
    }

    /// Does the assignment target `e` write into the payload of a tagged union member that is
    /// not a vector (a real, a struct, an array)? Those have no addressable storage here.
    pub(crate) fn lvalue_in_tagged_payload(&self, mut e: Expression<'d>) -> bool {
        use sv_lang_kinds::ExpressionKind as EK;
        loop {
            match e.kind() {
                EK::MemberAccess => {
                    let Some(base) = e.operands().first().copied().or_else(|| e.operand()) else {
                        return false;
                    };
                    if base.expr_type().is_some_and(|t| {
                        let c = t.canonical();
                        c.is_tagged_union() || (c.is_unpacked_union() && !c.is_integral())
                    }) {
                        return !e.expr_type().is_some_and(|t| t.canonical().is_integral());
                    }
                    e = base;
                }
                EK::ElementSelect | EK::RangeSelect => match e.select_value() {
                    Some(b) => e = b,
                    None => return false,
                },
                _ => return false,
            }
        }
    }

    // ---- patterns -----------------------------------------------------------------------------

    /// The 1-bit result of matching the value `v` (of slang type `vt`) against `p` (12.6), and
    /// the pattern variables with the values they bind when the match succeeds. All of it is
    /// straight-line: the bindings are selects of `v`, applied by the caller only on a match.
    pub(crate) fn match_pattern(
        &mut self,
        v: ValueId,
        vt: &Type<'d>,
        p: Pattern<'d>,
        binds: &mut Vec<(Symbol<'d>, ValueId)>,
        sp: SourceSpan,
    ) -> Option<ValueId> {
        let bit = self.b.types().bits(1, false, false);
        match p.kind() {
            PK::Wildcard => Some(self.b.uint(1, 1)),
            PK::Variable => {
                binds.push((p.variable()?, v));
                Some(self.b.uint(1, 1))
            }
            PK::Constant => {
                let c = self.expr(p.value_expr()?);
                let vi = self.bi(v)?;
                let ci = self.bi(c)?;
                let w = vi.width.max(ci.width);
                let ct =
                    self.b
                        .types()
                        .bits(w, vi.signed && ci.signed, vi.four_state || ci.four_state);
                let (a, b) = (self.convert(v, ct), self.convert(c, ct));
                self.set_loc(sp);
                // `casez`/`casex` (... matches): the x/z bits of the constant are wildcards
                let op = if self.pattern_wild {
                    BinOp::WildEq
                } else {
                    BinOp::CaseEq
                };
                Some(self.b.bin(op, a, b))
            }
            PK::Tagged => {
                let info = self.tagged_of(vt, sp)?;
                let name = self.node_text(|t| {
                    p.syntax(t)
                        .and_then(|n| member_name_in(&crate::expr::strip_comments(&n.text())))
                });
                let idx = name
                    .as_ref()
                    .and_then(|nm| Self::tagged_member_index(&info, nm))?;
                self.set_loc(sp);
                let lsb = self.b.sint(32, i64::from(info.pay_w));
                let tag = if info.tag_w > 0 {
                    let t = self.b.extract(v, lsb, info.tag_w);
                    let want = self.b.uint(info.tag_w, idx as u64);
                    self.b.bin(BinOp::CaseEq, t, want)
                } else {
                    self.b.uint(1, 1)
                };
                let mut m = tag;
                let sub = p.children().into_iter().find_map(|c| c.as_pattern());
                if let Some(sp_) = sub {
                    let (w, cty) = (info.members[idx].width, info.members[idx].cty);
                    let sty = info.members[idx].sty;
                    if w > 0 {
                        let z = self.b.sint(32, 0);
                        let payload = self.b.extract(v, z, w);
                        let mv = self.value_of_payload(payload, &sty, cty, sp)?;
                        let sm = self.match_pattern(mv, &sty, sp_, binds, sp)?;
                        m = self.b.bin(BinOp::LogAnd, m, sm);
                    } else {
                        // a void member: only a wildcard-like sub-pattern is meaningful
                        let sm = self.match_pattern(tag, &sty, sp_, binds, sp)?;
                        m = self.b.bin(BinOp::LogAnd, m, sm);
                    }
                }
                Some(m)
            }
            PK::Structure => {
                let fields: Vec<Symbol<'d>> = vt.canonical().fields().collect();
                let subs: Vec<Pattern<'d>> = p
                    .children()
                    .into_iter()
                    .filter_map(|c| c.as_pattern())
                    .collect();
                // `'{a: p, b: q}` names its members and may list them in any order or leave
                // some out (12.6); `'{p, q}` lists every member in declaration order. slang gives
                // the sub-patterns in the order written, so the names come from the pattern's text.
                let text =
                    self.node_text(|t| p.syntax(t).map(|n| crate::expr::strip_comments(&n.text())));
                let pairs: Vec<(usize, Pattern<'d>)> = match text
                    .as_deref()
                    .and_then(struct_pattern_names)
                    .filter(|n| n.len() == subs.len())
                {
                    Some(names) => {
                        let mut out = Vec::new();
                        for (nm, sub) in names.iter().zip(subs) {
                            let Some(i) = fields.iter().position(|f| f.name() == nm) else {
                                self.unsup(
                                    sp,
                                    "structure pattern member that is not in the struct",
                                );
                                return None;
                            };
                            out.push((i, sub));
                        }
                        out
                    }
                    None if subs.len() == fields.len() => subs.into_iter().enumerate().collect(),
                    None => {
                        self.unsup(sp, "structure pattern that does not list every member");
                        return None;
                    }
                };
                let vty = self.b.ty(v);
                // a packed struct is a vector (select by offset); an unpacked one is spilled
                let place = if self.bi(v).is_some() {
                    None
                } else {
                    Some(self.spill(v, vty))
                };
                let mut all = self.b.uint(1, 1);
                for (k, sub) in pairs {
                    let f = &fields[k];
                    let fty = f.declared_type().or_else(|| f.value_type())?;
                    let fc = self.lty(&fty).ok()?;
                    let fv = match &place {
                        None => {
                            let w = fty.canonical().bit_width() as u32;
                            let lsb = self.b.sint(32, f.field_bit_offset() as i64);
                            self.set_loc(sp);
                            let x = self.b.extract(v, lsb, w);
                            self.fit(x, fc)
                        }
                        Some(pl) => {
                            self.set_loc(sp);
                            self.b
                                .read(Place::Field(Box::new(pl.clone()), k as u32), fc)
                        }
                    };
                    let sm = self.match_pattern(fv, &fty, sub, binds, sp)?;
                    all = self.b.bin(BinOp::LogAnd, all, sm);
                }
                let _ = bit;
                Some(all)
            }
            _ => {
                self.unsup(sp, "pattern of this kind");
                None
            }
        }
    }

    /// Bind the pattern variables of a successful match: each gets a local of its own type.
    pub(crate) fn bind_pattern_vars(&mut self, binds: &[(Symbol<'d>, ValueId)], sp: SourceSpan) {
        for (sym, v) in binds {
            let Some(st) = sym.declared_type().or_else(|| sym.value_type()) else {
                continue;
            };
            let Ok(cty) = self.lty(&st) else {
                continue;
            };
            let l = match self.locals.get(&sym.id()) {
                Some(&(l, _)) => l,
                None => {
                    let l = self.b.local(sym.name(), cty);
                    self.locals.insert(sym.id(), (l, cty));
                    l
                }
            };
            self.set_loc(sp);
            let x = self.fit_any(*v, cty);
            self.b.write(Place::Local(l), x, WriteKind::Blocking);
        }
    }

    /// The conditions `conds` of an `if` or `?:` (`c1 &&& c2 ...`, each an expression or
    /// `expr matches pattern`) in order: control reaches `ok` when all hold, `bad` as soon as one
    /// fails. A pattern binds its variables before the next condition runs.
    pub(crate) fn condition_chain(
        &mut self,
        conds: &[(Expression<'d>, Option<Pattern<'d>>)],
        ok: carc_ir::BlockId,
        bad: carc_ir::BlockId,
        sp: SourceSpan,
    ) -> bool {
        for (e, pat) in conds {
            let next = self.b.new_block();
            let c = match pat {
                Some(p) => {
                    let v = self.expr(*e);
                    let Some(vt) = e.expr_type() else {
                        return false;
                    };
                    let mut binds = Vec::new();
                    let Some(m) = self.match_pattern(v, &vt, *p, &mut binds, sp) else {
                        return false;
                    };
                    self.set_loc(sp);
                    self.b.branch(m, next, bad);
                    self.b.switch_to(next);
                    self.bind_pattern_vars(&binds, sp);
                    continue;
                }
                None => {
                    let v = self.expr(*e);
                    self.cond_bit(v)
                }
            };
            self.set_loc(sp);
            self.b.branch(c, next, bad);
            self.b.switch_to(next);
        }
        self.b.jump(ok);
        true
    }

    /// `if (e matches p &&& ...) then else else` (12.6.2).
    pub(crate) fn pattern_if(&mut self, s: Statement<'d>, conds: &[Condition<'d>]) {
        let sp = s.source_range();
        let list = Self::stmt_conditions(conds);
        let (tb, join) = (self.b.new_block(), self.b.new_block());
        let eb = if s.else_branch().is_some() {
            self.b.new_block()
        } else {
            join
        };
        if !self.condition_chain(&list, tb, eb, sp) {
            return;
        }
        self.b.switch_to(tb);
        if let Some(t) = s.then_branch() {
            self.stmt(t);
        }
        self.b.jump(join);
        if eb != join {
            self.b.switch_to(eb);
            if let Some(e) = s.else_branch() {
                self.stmt(e);
            }
            self.b.jump(join);
        }
        self.b.switch_to(join);
    }

    /// `case (e) matches` (12.6.1): the items in order; the first whose pattern matches and
    /// whose `&&&` filter holds runs.
    pub(crate) fn pattern_case(&mut self, s: Statement<'d>) {
        let sp = s.source_range();
        // (`Statement::expr` has no answer for a `PatternCase`: the subject is its first
        // expression child.)
        let Some(subj) = s
            .as_sem_node()
            .children()
            .into_iter()
            .find_map(|n| n.as_expression())
        else {
            self.unsup(sp, "pattern-matching case without a subject");
            return;
        };
        let Some(svt) = subj.expr_type() else { return };
        let sv = self.expr(subj);
        let sty = self.b.ty(sv);
        let place = self.spill(sv, sty);
        let join = self.b.new_block();
        // (the x/z of the subject stay exact: only the constant patterns' x/z bits are wildcards)
        self.pattern_wild = matches!(
            s.pattern_case_condition(),
            Some(sv_lang::CaseStatementCondition::WildcardXOrZ)
                | Some(sv_lang::CaseStatementCondition::WildcardJustZ)
        );
        for it in s.pattern_case_items() {
            let (bind, hit, miss) = (self.b.new_block(), self.b.new_block(), self.b.new_block());
            let v = self.b.read(place.clone(), sty);
            let mut binds = Vec::new();
            let Some(m) = self.match_pattern(v, &svt, it.pattern(), &mut binds, sp) else {
                return;
            };
            self.set_loc(sp);
            self.b.branch(m, bind, miss);
            self.b.switch_to(bind);
            self.bind_pattern_vars(&binds, sp);
            match it.filter() {
                Some(f) => {
                    let fv = self.expr(f);
                    let fv = self.cond_bit(fv);
                    self.b.branch(fv, hit, miss);
                }
                None => self.b.jump(hit),
            }
            self.b.switch_to(hit);
            self.stmt(it.stmt());
            self.b.jump(join);
            self.b.switch_to(miss);
        }
        self.pattern_wild = false;
        if let Some(d) = s.pattern_case_default() {
            self.stmt(d);
        }
        self.b.jump(join);
        self.b.switch_to(join);
    }

    /// `(e matches p &&& ...) ? a : b` (12.6.3).
    pub(crate) fn pattern_cond_expr(
        &mut self,
        e: Expression<'d>,
        conds: &[ExprCondition<'d>],
        ty: TypeId,
    ) -> ValueId {
        let sp = e.source_range();
        let (Some(a), Some(b)) = (e.true_value(), e.false_value()) else {
            return self.poison(ty);
        };
        let list: Vec<_> = conds.iter().map(|c| (c.expr(), c.pattern())).collect();
        let res = self.b.local("$mcond", ty);
        let (tb, eb, join) = (self.b.new_block(), self.b.new_block(), self.b.new_block());
        if !self.condition_chain(&list, tb, eb, sp) {
            return self.poison(ty);
        }
        for (blk, arm) in [(tb, a), (eb, b)] {
            self.b.switch_to(blk);
            let v = self.expr(arm);
            let v = self.fit_any(v, ty);
            self.b.write(Place::Local(res), v, WriteKind::Blocking);
            self.b.jump(join);
        }
        self.b.switch_to(join);
        self.set_loc(sp);
        self.b.read(Place::Local(res), ty)
    }

    /// `(Expression, Option<Pattern>)` pairs of an `if` statement's conditions.
    pub(crate) fn stmt_conditions(
        conds: &[Condition<'d>],
    ) -> Vec<(Expression<'d>, Option<Pattern<'d>>)> {
        conds.iter().map(|c| (c.expr(), c.pattern())).collect()
    }
}
