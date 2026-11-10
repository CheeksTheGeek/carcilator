// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Named events as objects (LRM 15.5.5).
//!
//! An event that is only triggered, waited for or tested with `.triggered` stays a plain
//! `Type::Event` variable (the static fast path). An event that the design also assigns
//! (`e1 = e2`, `e = null`), compares (`e == null`, `e1 == e2`), tests as a boolean (`if (e)`) or
//! aliases in a declaration (`event e2 = e1`) is an *object reference* of its definition:
//!
//! * the definition owns a pool `__Vevpool` of event objects: object 0 is the null event (never
//!   triggered), every dynamic event variable (and array element) owns one object of its own;
//! * the variable itself is a 32-bit handle `w`: `0` means "my own object", otherwise the object
//!   is `w - 1`, so `1` is `null`; this keeps the zero default of a variable meaningful;
//! * `obj(e)` is the object a variable refers to now; `e1 = e2` stores `obj(e2) + 1`, so the
//!   two names refer to one object from then on, and waiters of the old object stay on it
//!   (15.5.5.1); `-> e` triggers `pool[obj(e)]` unless that is null (15.5.5.2); `@e` and
//!   `e.triggered` use `pool[obj(e)]` sampled when evaluated; `e == null`, `e1 == e2` and
//!   `if (e)` compare the object numbers (15.5.5.3).
//!
//! Which events take the handle form is decided here, per definition, from the syntax tree.

use crate::defs::DefInfo;
use crate::expr::Lower;
use carc_ir::{BinOp, Const, Idx, Place, TypeId, ValueId};
use std::collections::HashSet;
use sv_lang::{Expression, SemNode, Symbol, SymbolId, Type};
use sv_lang_kinds::{ExpressionKind as EK, StatementKind as SK, SymbolKind as YK};

type SSym<'d> = Symbol<'d>;

/// The event type, or a one-dimensional unpacked array of it.
fn is_event_decl(t: &Type<'_>) -> bool {
    let c = t.canonical();
    if c.is_event() {
        return true;
    }
    if c.is_unpacked_array()
        && !c.is_dynamically_sized_array()
        && let Some(e) = c.element_type()
    {
        return e.canonical().is_event();
    }
    false
}

/// The event variable that `e` names (`ev`, `ev[i]`), if it is one of `evvars`.
fn event_ref<'d>(e: Expression<'d>, evvars: &HashSet<SymbolId>) -> Option<SymbolId> {
    match e.kind() {
        EK::NamedValue => {
            let s = e.referenced_symbol()?;
            evvars.contains(&s.id()).then(|| s.id())
        }
        EK::ElementSelect => event_ref(e.select_value()?, evvars),
        _ => None,
    }
}

/// Is a use of an event expression under `parent` one that works on the event itself (trigger,
/// wait, `.triggered`, argument passing), not on the object reference?
fn static_parent(parent: Option<SemNode<'_>>) -> bool {
    let Some(p) = parent else { return true };
    if p.as_timing_control().is_some() {
        return true;
    }
    if let Some(s) = p.as_statement() {
        return matches!(
            s.kind(),
            SK::EventTrigger | SK::WaitOrder | SK::VariableDeclaration
        );
    }
    if let Some(e) = p.as_expression() {
        return matches!(e.kind(), EK::Call);
    }
    true
}

/// The event variables of a definition (`members` of its representative body) that are used as
/// objects, by symbol.
pub(crate) fn dynamic_events<'d>(members: &[(SSym<'d>, String)]) -> HashSet<SymbolId> {
    let mut evvars: HashSet<SymbolId> = HashSet::new();
    for (m, _) in members {
        if m.kind() == YK::Variable
            && m.declared_type()
                .or_else(|| m.value_type())
                .is_some_and(|t| is_event_decl(&t))
        {
            evvars.insert(m.id());
        }
    }
    if evvars.is_empty() {
        return HashSet::new();
    }
    let mut dynamic: HashSet<SymbolId> = HashSet::new();
    let mut pairs: Vec<(SymbolId, SymbolId)> = Vec::new();
    let mut roots: Vec<SemNode<'d>> = Vec::new();
    for (m, _) in members {
        match m.kind() {
            YK::Variable | YK::Net => {
                if let Some(i) = m.initializer() {
                    if evvars.contains(&m.id()) {
                        // `event e2 = e1;` joins the two; `event e = null;` is an object use
                        let mut x = i;
                        while x.kind() == EK::Conversion {
                            match x.operands().first().copied().or_else(|| x.operand()) {
                                Some(y) => x = y,
                                None => break,
                            }
                        }
                        match event_ref(x, &evvars) {
                            Some(s) => pairs.push((m.id(), s)),
                            None => {
                                dynamic.insert(m.id());
                            }
                        }
                    } else {
                        roots.push(i.as_sem_node());
                    }
                }
            }
            YK::ContinuousAssign => {
                if let Some(a) = m.continuous_assign_assignment() {
                    roots.push(a.as_sem_node());
                }
            }
            YK::ProceduralBlock | YK::Subroutine => {
                if let Some(b) = m.body() {
                    roots.push(b.as_sem_node());
                }
            }
            _ => {}
        }
    }
    let mut stack: Vec<(SemNode<'d>, Option<SemNode<'d>>)> =
        roots.into_iter().map(|r| (r, None)).collect();
    while let Some((n, parent)) = stack.pop() {
        if let Some(e) = n.as_expression()
            && let Some(s) = event_ref(e, &evvars)
        {
            if !static_parent(parent) {
                dynamic.insert(s);
            }
            if e.kind() == EK::ElementSelect
                && let Some(sel) = e.selector()
            {
                stack.push((sel.as_sem_node(), Some(n)));
            }
            continue;
        }
        for c in n.children() {
            stack.push((c, Some(n)));
        }
    }
    // an alias pair is one group: both or neither are objects
    loop {
        let mut grew = false;
        for (a, b) in &pairs {
            if dynamic.contains(a) != dynamic.contains(b) {
                dynamic.insert(a.clone());
                dynamic.insert(b.clone());
                grew = true;
            }
        }
        if !grew {
            break;
        }
    }
    dynamic
}

/// The handle type of a dynamic event variable of CIR type `ty` (an `event`, or an array of it)
/// and the number of objects it owns.
pub(crate) fn handle_type(types: &mut carc_ir::TypeTable, ty: TypeId) -> Option<(TypeId, u32)> {
    // (nothing is interned unless `ty` is an event type: type numbers of other designs stay)
    match types.get(ty).clone() {
        carc_ir::Type::Event => Some((types.bits(32, false, false), 1)),
        carc_ir::Type::Unpacked { elem, range }
            if matches!(types.get(elem), carc_ir::Type::Event) =>
        {
            let h = types.bits(32, false, false);
            Some((types.unpacked(h, range), range.len()))
        }
        _ => None,
    }
}

impl<'d> Lower<'_, '_, 'd, '_> {
    /// The object a handle place refers to now, as a 32-bit value (0 is `null`). `None` when
    /// `p` is not the place of a dynamic event of this definition.
    pub(crate) fn ev_obj_index(&mut self, p: &Place) -> Option<ValueId> {
        let info: &DefInfo<'d> = self.cx.info();
        let (v, idx) = match p {
            Place::Var(v) => (*v, None),
            Place::Index(b, i) => match &**b {
                Place::Var(v) => (*v, Some(*i)),
                _ => return None,
            },
            _ => return None,
        };
        let base = *info.ev_base.get(&v)?;
        let lo = match self.b.types().get(info.var_ty[v.index()]) {
            carc_ir::Type::Unpacked { range, .. } => i64::from(range.left.min(range.right)),
            _ => 0,
        };
        let ht = self.b.types().bits(32, false, false);
        let own = match idx {
            None => self.b.konst(ht, Const::uint(32, u64::from(base))),
            Some(i) => {
                let it = self.b.types().bits(32, true, false);
                let iv = self.convert(i, it);
                let off = self.b.sint(32, i64::from(base) - lo);
                let s = self.b.bin(BinOp::Add, iv, off);
                self.convert(s, ht)
            }
        };
        let w = self.b.read(p.clone(), ht);
        let zero = self.b.konst(ht, Const::uint(32, 0));
        let one = self.b.konst(ht, Const::uint(32, 1));
        let own_form = self.b.bin(BinOp::Eq, w, zero);
        let ptr = self.b.bin(BinOp::Sub, w, one);
        let ptr = self.convert(ptr, ht);
        Some(self.b.mux(own_form, own, ptr))
    }

    /// The place of the event object `e` refers to, its type, and (for a handle) the object
    /// number. A static event is its own object.
    pub(crate) fn ev_object(
        &mut self,
        e: Expression<'d>,
    ) -> Option<(Place, TypeId, Option<ValueId>)> {
        let (p, ty) = self.place(e)?;
        // (a `ref`/event formal bound to a handle variable has the formal's type, `event`)
        let obj = self.ev_obj_index(&p);
        if obj.is_none() && matches!(self.b.types().get(ty), carc_ir::Type::Event) {
            return Some((p, ty, None));
        }
        let Some(obj) = obj else {
            self.unsup(
                e.source_range(),
                "event used as an object through a hierarchical or class reference",
            );
            return None;
        };
        let pool = self.cx.info().ev_pool?;
        let ety = self.b.types().event();
        Some((
            carc_ir::BodyBuilder::index(Place::Var(pool), obj),
            ety,
            Some(obj),
        ))
    }

    /// The value of an event-typed expression used as a value: the object number for a handle
    /// variable, the event itself for a static one, 0 for `null`; `None` for other expressions.
    pub(crate) fn ev_value(&mut self, e: Expression<'d>) -> Option<ValueId> {
        let ht = self.b.types().bits(32, false, false);
        match e.kind() {
            EK::NullLiteral => Some(self.b.konst(ht, Const::uint(32, 0))),
            EK::ConditionalOp => {
                let conds = e.conditions();
                let (Some(a), Some(b)) = (e.true_value(), e.false_value()) else {
                    return None;
                };
                if conds.len() != 1 {
                    return None;
                }
                let c = self.expr(conds[0].expr());
                let c = self.cond_bit(c);
                let a = self.ev_value(a)?;
                let b = self.ev_value(b)?;
                // static events (`Type::Event` values) take the generic aggregate path
                let (at, bt) = (self.b.ty(a), self.b.ty(b));
                if !self.is_bits(at) || !self.is_bits(bt) {
                    return None;
                }
                Some(self.b.mux(c, a, b))
            }
            EK::Conversion => {
                let x = e.operands().first().copied().or_else(|| e.operand())?;
                if x.expr_type().is_some_and(|t| t.canonical().is_null()) {
                    return Some(self.b.konst(ht, Const::uint(32, 0)));
                }
                self.ev_value(x)
            }
            EK::NamedValue | EK::ElementSelect | EK::HierarchicalValue => {
                let Some((p, ty)) = self.place(e) else {
                    return Some(self.poison(ht));
                };
                match self.ev_obj_index(&p) {
                    Some(v) => Some(v),
                    None if matches!(self.b.types().get(ty), carc_ir::Type::Event) => {
                        Some(self.b.read(p, ty))
                    }
                    None => {
                        self.unsup(
                            e.source_range(),
                            "event used as an object through a hierarchical or class reference",
                        );
                        Some(self.poison(ht))
                    }
                }
            }
            _ => None,
        }
    }
}
