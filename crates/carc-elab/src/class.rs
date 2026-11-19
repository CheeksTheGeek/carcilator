// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Classes (LRM clause 8).
//!
//! Every non-generic class, and every specialization a variable, field or base clause names, becomes
//! one CIR [`Class`]. Phase 1 (serial) declares the classes and lays out their fields, static
//! properties and virtual tables; phase 2 lowers the methods, constructors and static initialisers
//! serially (like packages) and merges the result.
//!
//! Layout: `FieldId` is the index in the flattened field list, base-class fields first. Function 0
//! of every class is its constructor (a synthesised one when the source has none), so a derived
//! constructor can always call `Callee::Method(this, base, FuncId 0)`. A method gets a virtual
//! slot when it is `virtual` or overrides a virtual method of a base class (slang's
//! `subroutine_override`); a call through a handle then dispatches with `Callee::Virtual`.
//!
//! Departure from the LRM/Verilator: a `super.f()` call is recognised by slang resolving the name to
//! a base-class method while the current class has its own method of that name (slang gives no
//! flag). `super.f()` without an override in the current class dispatches virtually.

use crate::Msg;
use crate::defs::{DefInfo, InstTree, PkgTable};
use crate::expr::{Cx, Lower};
use crate::loc::Locs;
use crate::types::{Mode, lower_type};
use carc_ir::{
    ArgDir, BodyBuilder, Callee, Class, ClassId, Const, Design, FieldId, Func, FuncId, FuncKind,
    Idx, Lifetime, Op, Place, SrcLoc, Symbol, TypeId, TypeTable, WriteKind,
};
use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicBool, Ordering};
use sv_lang::{Expression, MethodFlags, Statement, Symbol as SSym, SymbolId, Type};
use sv_lang_kinds::{ExpressionKind as EK, StatementKind as SK, SymbolKind as YK};

/// How a method symbol is called.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Method {
    pub class: ClassId,
    pub func: FuncId,
    /// Virtual table slot.
    pub slot: Option<u32>,
    pub is_static: bool,
}

/// Class tables shared (read-only) with the workers.
#[derive(Default)]
pub(crate) struct ClassTable {
    /// Class symbol to its `Type::Class` id.
    pub ty: HashMap<SymbolId, TypeId>,
    pub id: HashMap<SymbolId, ClassId>,
    /// Base class by `ClassId`.
    pub base: Vec<Option<ClassId>>,
    /// Instance property to `(class, field, type)`.
    pub field: HashMap<SymbolId, (ClassId, FieldId, TypeId)>,
    /// Static property to `(class, index, type)`.
    pub stat: HashMap<SymbolId, (ClassId, u32, TypeId)>,
    pub method: HashMap<SymbolId, Method>,
    /// Own methods by name (to recognise `super.f()`).
    pub own: HashMap<(ClassId, String), SymbolId>,
    /// Built-in `std::mailbox` / `std::semaphore` specializations (see `stdclass.rs`).
    pub std: HashMap<ClassId, crate::stdclass::StdInfo>,
    /// The hidden `__Vm_rng` property (the per-object RNG state string, IEEE 1800-2023 18.14.3)
    /// of a base-most class; derived classes inherit it.
    pub rng: HashMap<ClassId, FieldId>,
    /// Some class of the design declares `rand`/`randc` properties, constraints or
    /// `pre_/post_randomize` (see `randomize.rs`): every base-most class then carries the hidden
    /// `__Vm_rc` (randc history), `__Vm_rm` (`rand_mode` bits) and `__Vm_cm` (`constraint_mode`
    /// bits) string properties and a virtual hidden `randomize` method.
    pub any_rand: bool,
    /// Identifiers in the argument lists of `randomize(...)` calls anywhere in the design
    /// (18.11: those members are random for that call even when not declared `rand`).
    pub inline_names: std::collections::HashSet<String>,
    pub rc: HashMap<ClassId, FieldId>,
    pub rm: HashMap<ClassId, FieldId>,
    pub cm: HashMap<ClassId, FieldId>,
    /// The hidden static `rand_mode` and `constraint_mode` bit strings of a base-most class,
    /// `(class, index into its statics)` each: a `static` random member or constraint block
    /// has one mode for all instances (18.8, 18.9).
    pub srm: HashMap<ClassId, (ClassId, u32)>,
    pub scm: HashMap<ClassId, (ClassId, u32)>,
    /// The virtual-table slot of the hidden `randomize` method of every class.
    pub rand_slot: HashMap<ClassId, u32>,
    /// The classes (not interface classes) that implement an interface class, directly or
    /// through a base class or another interface class (8.26.9: `randomize()` on a handle of
    /// the interface class dispatches over them).
    pub implementors: HashMap<ClassId, Vec<ClassId>>,
    /// Classes that declare something to randomize in their own body.
    pub own_rand: std::collections::HashSet<ClassId>,
    /// Embedded covergroup type to the synthesised `sample` method that evaluates its
    /// coverpoints with `this` (see `covergroup.rs`).
    pub cov: HashMap<SymbolId, (ClassId, FuncId)>,
    /// Embedded covergroup type to the synthesised hidden method that constructs it (`cg = new`
    /// of a base class dispatches to it virtually, 19.4.1).
    pub cov_new: HashMap<SymbolId, (ClassId, FuncId)>,
    /// Embedded covergroup type to the vtable slots of its `sample` and construct methods.
    pub cov_slots: HashMap<SymbolId, (u32, u32)>,
    /// Covergroup types that a derived class extends (`covergroup extends`, 19.4.1): their
    /// construction and sampling go through the vtable.
    pub cov_ext: std::collections::HashSet<SymbolId>,
    /// A class type was lowered for non-class code (class diagnostics count only then).
    pub used: AtomicBool,
    /// Automatic locals that are passed to a `ref` formal (LRM 13.5.2): each lives in a one-field
    /// box object so the callee can address it (`Place::ClassField` of the box handle). Local
    /// symbol to `(box class type, type of the value)`.
    pub boxed: HashMap<SymbolId, (TypeId, TypeId)>,
    /// Box class (type) per element value type, for the elements of queues, dynamic and associative
    /// arrays that are passed to a `ref` formal (`AggOp::BoxElem`).
    pub elem_boxes: HashMap<TypeId, TypeId>,
}

impl ClassTable {
    /// Does a class derived from `c` randomize anything of its own?
    pub(crate) fn has_rand_descendant(&self, c: ClassId) -> bool {
        self.own_rand.iter().any(|&d| {
            let mut cur = d;
            while let Some(b) = self.base[cur.index()] {
                if b == c {
                    return true;
                }
                cur = b;
            }
            false
        })
    }

    /// The CIR type of the class `t`.
    pub(crate) fn type_of(&self, t: &Type<'_>) -> Result<TypeId, String> {
        match self.ty.get(&t.as_symbol().id()) {
            Some(&ty) => {
                self.used.store(true, Ordering::Relaxed);
                Ok(ty)
            }
            None => Err(format!("class type '{}'", t.to_sv_string())),
        }
    }

    /// The hidden RNG property of the base-most class above `c`.
    pub(crate) fn rng_field(&self, mut c: ClassId) -> Option<FieldId> {
        while let Some(b) = self.base[c.index()] {
            c = b;
        }
        self.rng.get(&c).copied()
    }

    /// A hidden per-object property of the base-most class above `c`.
    pub(crate) fn root_field(
        &self,
        mut c: ClassId,
        m: &HashMap<ClassId, FieldId>,
    ) -> Option<FieldId> {
        while let Some(b) = self.base[c.index()] {
            c = b;
        }
        m.get(&c).copied()
    }

    /// A hidden static of the base-most class above `c`.
    pub(crate) fn root_static(
        &self,
        mut c: ClassId,
        m: &HashMap<ClassId, (ClassId, u32)>,
    ) -> Option<(ClassId, u32)> {
        while let Some(b) = self.base[c.index()] {
            c = b;
        }
        m.get(&c).copied()
    }

    pub(crate) fn class_of(&self, t: &Type<'_>) -> Option<ClassId> {
        self.id.get(&t.canonical().as_symbol().id()).copied()
    }
}

/// What phase 2 needs to lower one class.
pub(crate) struct ClassInfo<'d> {
    pub id: ClassId,
    pub sym: SSym<'d>,
    pub ty: TypeId,
    /// Own instance properties.
    pub props: Vec<SSym<'d>>,
    /// Own static properties with their index.
    pub statics: Vec<(u32, SSym<'d>)>,
    /// Methods by `FuncId`; entry 0 is the constructor (`None`: synthesise one).
    pub methods: Vec<Option<SSym<'d>>>,
    /// Embedded covergroup types; each has a synthesised `sample` method after `methods`.
    pub covergroups: Vec<SSym<'d>>,
    /// The synthesised virtual `randomize` method (after the covergroup methods).
    pub rand_fn: Option<FuncId>,
}

/// Phase-1 state: the table and the per-class info.
#[derive(Default)]
pub(crate) struct ClassSet<'d> {
    pub table: ClassTable,
    pub infos: Vec<ClassInfo<'d>>,
    pending: Vec<(ClassId, SSym<'d>)>,
    /// Box class (and its type) per value type, see [`ClassTable::boxed`].
    box_class: HashMap<TypeId, TypeId>,
    /// Total flattened field count by class.
    nfields: Vec<u32>,
    pub msgs: Vec<Msg>,
}

/// The formal arguments of a method or a method prototype.
fn formals_of<'d>(m: SSym<'d>) -> Vec<SSym<'d>> {
    if m.kind() == YK::MethodPrototype {
        (0..m.method_prototype_argument_count())
            .filter_map(|i| m.method_prototype_argument(i))
            .collect()
    } else {
        m.subroutine_arguments().collect()
    }
}

/// A comparable form of a constant default argument value: its folded value, or a literal's.
fn default_key(e: Expression<'_>) -> Option<String> {
    if let Some(c) = e.constant() {
        return Some(c);
    }
    let mut x = e;
    while x.kind() == EK::Conversion {
        x = x.operands().first().copied().or_else(|| x.operand())?;
    }
    match x.kind() {
        EK::IntegerLiteral => x
            .integer_literal_value()
            .and_then(|c| c.as_i64())
            .map(|v| v.to_string()),
        EK::RealLiteral => x.real_literal_value().map(|v| v.to_string()),
        EK::StringLiteral => x.string_literal_value().map(|v| v.to_string()),
        _ => None,
    }
}

fn msg(text: String) -> Msg {
    Msg {
        file: String::new(),
        line: 0,
        col: 0,
        text,
        diag: None,
    }
}

impl<'d> ClassSet<'d> {
    /// Declare the class `sym` (and its base chain); `None` when it is not a class.
    pub(crate) fn declare(&mut self, out: &mut Design, sym: SSym<'d>) -> Option<ClassId> {
        if let Some(&c) = self.table.id.get(&sym.id()) {
            return Some(c);
        }
        let t = sym.as_type()?;
        if !t.is_class() {
            return None;
        }
        let base = t
            .class_base()
            .and_then(|bt| self.declare(out, bt.canonical().as_symbol()));
        // A recursive declaration of this very class (through its base) cannot happen.
        let cid = out.classes.push(Class::new(sym.name(), base));
        let ty = out.types.intern(carc_ir::Type::Class(cid));
        self.table.ty.insert(sym.id(), ty);
        self.table.id.insert(sym.id(), cid);
        self.table.base.push(base);
        self.nfields.push(0);
        self.pending.push((cid, sym));
        // The interface classes it implements (or, for an interface class, extends).
        for it in t.class_implemented_interfaces() {
            self.declare(out, it.canonical().as_symbol());
        }
        Some(cid)
    }

    /// The one-field box class of the value type `vty`.
    fn box_class_of(&mut self, out: &mut Design, vty: TypeId) -> TypeId {
        match self.box_class.get(&vty) {
            Some(&c) => c,
            None => {
                let mut c = Class::new("__Vbox", None);
                c.fields.push((carc_ir::Symbol::new("v"), vty));
                let cid = out.classes.push(c);
                let cty = out.types.intern(carc_ir::Type::Class(cid));
                self.table.base.push(None);
                self.nfields.push(1);
                self.box_class.insert(vty, cty);
                cty
            }
        }
    }

    /// Find the automatic locals below `n` that are passed to `ref` formals of module or package
    /// subroutines and give each a box class ([`ClassTable::boxed`]).
    pub(crate) fn scan_ref_locals(
        &mut self,
        out: &mut Design,
        four: bool,
        n: sv_lang::SemNode<'d>,
    ) {
        if let Some(e) = n.as_expression()
            && e.kind() == EK::Call
            && e.is_system_call() != Some(true)
            && let Some(sub) = e.call_subroutine()
            && !sub.subroutine_flags().contains(MethodFlags::BUILT_IN)
            && !sub.subroutine_flags().contains(MethodFlags::DPI_IMPORT)
            && (sub
                .parent()
                .is_some_and(|p| !matches!(p.kind(), YK::ClassType))
                // a class method is cloned into the calling definition (`Lower::call`)
                || std::env::var_os("CARC_NO_REF_METHOD_CLONES").is_none())
        {
            let formals: Vec<SSym<'d>> = sub.subroutine_arguments().collect();
            let mut actuals = e.operands();
            // a method call lists the receiver first
            if actuals.len() > formals.len() {
                actuals.remove(0);
            }
            for (f, a) in formals.iter().zip(actuals.iter()) {
                if f.formal_argument_direction() != sv_lang::ArgumentDirection::Ref {
                    continue;
                }
                // an element of a queue, dynamic array or associative array: its box class
                if crate::expr::is_dynamic_element(*a)
                    && let Some(t) = a.expr_type()
                {
                    self.declare_type(out, &t);
                    if let Ok(vty) = lower_type(&mut out.types, &t, four, &self.table) {
                        let cty = self.box_class_of(out, vty);
                        self.table.elem_boxes.insert(vty, cty);
                    }
                    continue;
                }
                let mut r = *a;
                loop {
                    match r.kind() {
                        EK::ElementSelect | EK::RangeSelect => match r.select_value() {
                            Some(b) => r = b,
                            None => break,
                        },
                        EK::MemberAccess => {
                            match r.operands().first().copied().or_else(|| r.operand()) {
                                Some(b) => r = b,
                                None => break,
                            }
                        }
                        _ => break,
                    }
                }
                if r.kind() != EK::NamedValue {
                    continue;
                }
                let Some(sym) = r.referenced_symbol() else {
                    continue;
                };
                if sym.kind() != YK::Variable
                    || sym.variable_lifetime() != sv_lang::VariableLifetime::Automatic
                    || !sym
                        .parent()
                        .is_some_and(|p| matches!(p.kind(), YK::StatementBlock | YK::Subroutine))
                    || self.table.boxed.contains_key(&sym.id())
                {
                    continue;
                }
                let Some(t) = sym.declared_type().or_else(|| sym.value_type()) else {
                    continue;
                };
                self.declare_type(out, &t);
                let Ok(vty) = lower_type(&mut out.types, &t, four, &self.table) else {
                    continue;
                };
                let cty = self.box_class_of(out, vty);
                self.table.boxed.insert(sym.id(), (cty, vty));
            }
        }
        for c in n.children() {
            self.scan_ref_locals(out, four, c);
        }
    }

    /// Declare every class a type names (a variable's type, an element type, a struct member).
    pub(crate) fn declare_type(&mut self, out: &mut Design, t: &Type<'d>) {
        let t = t.canonical();
        if t.is_class() {
            self.declare(out, t.as_symbol());
        } else if t.is_unpacked_array()
            && let Some(el) = t.element_type()
        {
            self.declare_type(out, &el);
        } else if t.is_unpacked_struct() || t.is_unpacked_union() {
            for f in t.fields() {
                if let Some(ft) = f.declared_type().or_else(|| f.value_type()) {
                    self.declare_type(out, &ft);
                }
            }
        }
    }

    /// Declare the class of every subroutine called below `n`: `Bar#(3)::f()` in a module-level
    /// expression names a specialization no scope member does.
    pub(crate) fn declare_calls(&mut self, out: &mut Design, n: sv_lang::SemNode<'d>) {
        if let Some(e) = n.as_expression()
            && e.kind() == EK::Call
            && e.is_system_call() != Some(true)
            && let Some(sub) = e.call_subroutine()
            && let Some(p) = sub.parent()
            && p.kind() == YK::ClassType
        {
            self.declare(out, p);
        }
        for c in n.children() {
            self.declare_calls(out, c);
        }
    }

    /// Declare every class named by a variable, argument or return type inside `scope`
    /// (a subroutine or statement block, recursively): a specialization such as `Bar#(Baz)`
    /// is not a member of any scope, so only its uses introduce it.
    pub(crate) fn declare_scope(&mut self, out: &mut Design, scope: SSym<'d>) {
        for m in scope.members() {
            match m.kind() {
                YK::Variable | YK::FormalArgument | YK::ClassProperty => {
                    if let Some(t) = m.declared_type().or_else(|| m.value_type()) {
                        self.declare_type(out, &t);
                    }
                }
                YK::Subroutine => {
                    if let Some(t) = m.declared_type() {
                        self.declare_type(out, &t);
                    }
                    self.declare_scope(out, m);
                }
                YK::StatementBlock | YK::GenerateBlock => self.declare_scope(out, m),
                // An `extern` method's locals live in the out-of-block definition.
                YK::MethodPrototype => {
                    if let Some(d) = m.method_prototype_subroutine() {
                        if let Some(t) = d.declared_type() {
                            self.declare_type(out, &t);
                        }
                        self.declare_scope(out, d);
                    }
                }
                _ => {}
            }
        }
    }

    /// Lay out every declared class: fields, statics, methods and virtual tables.
    pub(crate) fn define(&mut self, out: &mut Design, four: bool, design: &sv_lang::Design) {
        // Discover every class first (laying one out may name more), so that the hidden
        // randomization members are decided for the whole design before any class is laid out.
        let mut all: Vec<(ClassId, SSym<'d>)> = Vec::new();
        while !self.pending.is_empty() {
            let batch = std::mem::take(&mut self.pending);
            for (cid, sym) in batch {
                self.declare_scope(out, sym);
                self.declare_members(out, sym);
                all.push((cid, sym));
            }
        }
        let names = crate::randomize::inline_arg_names(design);
        self.table.any_rand = crate::randomize::enabled()
            && all.iter().any(|(_, s)| {
                crate::randomize::class_uses_rand(*s)
                    || s.members()
                        .any(|m| m.kind() == YK::ClassProperty && names.contains(m.name()))
            });
        if self.table.any_rand {
            self.table.inline_names = names;
        }
        let mut i = 0;
        while i < all.len() {
            let (cid, sym) = all[i];
            self.define_one(out, four, cid, sym);
            i += 1;
            // laying a class out may have named new ones
            let batch = std::mem::take(&mut self.pending);
            all.extend(batch);
        }
        self.link_interfaces(out, &all);
    }

    /// Interface classes (8.26): a handle of an interface class type may hold an object of any
    /// class that implements it, and each such class has the method at a different vtable slot.
    /// Every method of an interface class therefore gets a slot of its own, numbered past the
    /// longest ordinary vtable, and each class that (directly, through a base class, or through
    /// an extended interface class) implements the interface fills that slot with the method it
    /// resolves by name (the nearest definition in the class or its bases), or with the
    /// interface's own pure-virtual stub when it has none (an abstract class).
    fn link_interfaces(&mut self, out: &mut Design, all: &[(ClassId, SSym<'d>)]) {
        let sym_of: HashMap<ClassId, SSym<'d>> = all.iter().copied().collect();
        let is_iface = |c: ClassId| {
            sym_of
                .get(&c)
                .and_then(|s| s.as_type())
                .is_some_and(|t| t.class_is_interface())
        };
        if !all.iter().any(|(c, _)| is_iface(*c)) {
            return;
        }
        // The closure of the interfaces a class lists, through the interface classes' own lists.
        let direct = |me: &Self, c: ClassId| -> Vec<ClassId> {
            sym_of
                .get(&c)
                .and_then(|s| s.as_type())
                .map(|t| {
                    t.class_implemented_interfaces()
                        .filter_map(|i| me.table.class_of(&i))
                        .collect()
                })
                .unwrap_or_default()
        };
        let mut closure: HashMap<ClassId, Vec<ClassId>> = HashMap::new();
        for &(c, _) in all {
            let mut seen: Vec<ClassId> = Vec::new();
            let mut stack: Vec<ClassId> = Vec::new();
            let mut k = Some(c);
            while let Some(x) = k {
                stack.extend(direct(self, x));
                k = self.table.base[x.index()];
            }
            while let Some(i) = stack.pop() {
                if !seen.contains(&i) {
                    seen.push(i);
                    stack.extend(direct(self, i));
                }
            }
            seen.sort_by_key(|i| i.index());
            closure.insert(c, seen);
        }
        for &(c, _) in all {
            if is_iface(c) {
                continue;
            }
            for &i in closure.get(&c).into_iter().flatten() {
                self.table.implementors.entry(i).or_default().push(c);
            }
        }
        // LRM 8.26.8: the default argument values of an interface class method shall be the same
        // for every class that implements it.
        for &(c, csym) in all {
            if is_iface(c) {
                continue;
            }
            for &i in closure.get(&c).into_iter().flatten() {
                let Some(isym) = sym_of.get(&i) else { continue };
                for im in isym
                    .members()
                    .filter(|m| matches!(m.kind(), YK::Subroutine | YK::MethodPrototype))
                {
                    let idefs: Vec<Option<String>> = formals_of(im)
                        .iter()
                        .map(|a| a.formal_argument_default_value().and_then(default_key))
                        .collect();
                    if idefs.iter().all(|d| d.is_none()) {
                        continue;
                    }
                    // the implementation: the nearest definition in the class or its bases
                    let mut k = Some(c);
                    let mut imp = None;
                    while let Some(x) = k {
                        if let Some(xs) = sym_of.get(&x)
                            && let Some(m) = xs.members().find(|m| {
                                matches!(m.kind(), YK::Subroutine | YK::MethodPrototype)
                                    && m.name() == im.name()
                            })
                        {
                            imp = Some(m);
                            break;
                        }
                        k = self.table.base[x.index()];
                    }
                    let Some(imp) = imp else { continue };
                    for (d, a) in idefs.iter().zip(formals_of(imp)) {
                        let ad = a.formal_argument_default_value().and_then(default_key);
                        if let (Some(d), Some(ad)) = (d, ad)
                            && *d != ad
                        {
                            self.msgs.push(msg(format!(
                                "The default value of argument '{}' of method '{}' differs between interface class '{}' and implementing class '{}' (IEEE 1800-2023 8.26.8)",
                                a.name(),
                                im.name(),
                                isym.name(),
                                csym.name()
                            )));
                        }
                    }
                }
            }
        }
        // One slot per instance method of an interface class.
        let n = all
            .iter()
            .filter(|(c, _)| !is_iface(*c))
            .map(|(c, _)| out.classes[*c].vtable.len())
            .max()
            .unwrap_or(0) as u32;
        let mut ms: Vec<(ClassId, String, FuncId)> = Vec::new();
        for ((c, name), id) in &self.table.own {
            if !is_iface(*c) {
                continue;
            }
            if let Some(m) = self.table.method.get(id)
                && !m.is_static
                && m.func.index() != 0
            {
                ms.push((*c, name.clone(), m.func));
            }
        }
        ms.sort_by(|a, b| (a.0.index(), &a.1).cmp(&(b.0.index(), &b.1)));
        ms.dedup_by(|a, b| a.0 == b.0 && a.1 == b.1);
        let slot_of: HashMap<(ClassId, usize), u32> = ms
            .iter()
            .enumerate()
            .map(|(k, (c, _, f))| ((*c, f.index()), n + k as u32))
            .collect();
        for m in self.table.method.values_mut() {
            if let Some(&s) = slot_of.get(&(m.class, m.func.index())) {
                m.slot = Some(s);
            }
        }
        let total = n as usize + ms.len();
        for &(c, _) in all {
            let ifs = closure.get(&c).cloned().unwrap_or_default();
            out.classes[c].ifaces = ifs.clone();
            if is_iface(c) {
                out.classes[c].vtable.clear();
            }
            if ifs.is_empty() && !is_iface(c) {
                continue;
            }
            let mut vt = std::mem::take(&mut out.classes[c].vtable);
            vt.resize(total, (c, carc_ir::id(0)));
            for (i, name, f) in &ms {
                if !ifs.contains(i) && *i != c {
                    continue;
                }
                let mut entry = (*i, *f);
                let mut k = Some(c);
                while let Some(x) = k {
                    if let Some(id) = self.table.own.get(&(x, name.clone()))
                        && let Some(m) = self.table.method.get(id)
                        && !m.is_static
                    {
                        entry = (m.class, m.func);
                        break;
                    }
                    k = self.table.base[x.index()];
                }
                vt[slot_of[&(*i, f.index())] as usize] = entry;
            }
            out.classes[c].vtable = vt;
        }
    }

    /// Declare the classes named by the members of `sym` (see `define_one`).
    fn declare_members(&mut self, out: &mut Design, sym: SSym<'d>) {
        if std::env::var_os("CARC_NO_CLASS_BODY_CALLS").is_none() {
            for m in sym.members() {
                match m.kind() {
                    YK::Subroutine | YK::MethodPrototype => {
                        let def = if m.kind() == YK::MethodPrototype {
                            m.method_prototype_subroutine()
                        } else {
                            Some(m)
                        };
                        if let Some(b) = def.and_then(|d| d.body()) {
                            self.declare_calls(out, b.as_sem_node());
                        }
                    }
                    YK::ClassProperty => {
                        if let Some(i) = m.initializer() {
                            self.declare_calls(out, i.as_sem_node());
                        }
                    }
                    _ => {}
                }
            }
        }
        for m in sym.members() {
            if m.kind() == YK::ClassProperty
                && let Some(pt) = m.declared_type().or_else(|| m.value_type())
            {
                self.declare_type(out, &pt);
            }
        }
    }

    /// Layout of a built-in `std::mailbox` / `std::semaphore` specialization.
    fn std_layout(
        &mut self,
        out: &mut Design,
        four: bool,
        _cid: ClassId,
        sym: SSym<'d>,
    ) -> Option<crate::stdclass::StdInfo> {
        use crate::stdclass::{StdInfo, StdKind};
        let parent = sym.parent()?;
        if parent.kind() != YK::Package || parent.name() != "std" {
            return None;
        }
        let kind = match sym.name() {
            "mailbox" => StdKind::Mailbox,
            "semaphore" => StdKind::Semaphore,
            "process" => StdKind::Process,
            "weak_reference" => StdKind::Weak,
            _ => return None,
        };
        let mut typeless = false;
        let elem = if kind == StdKind::Weak {
            // `weak_reference#(T)`: the referent type is the return type of `get`.
            let get = sym.members().find(|m| m.name() == "get")?;
            let t = get.value_type().or_else(|| get.declared_type())?;
            self.declare_type(out, &t);
            lower_type(&mut out.types, &t, four, &self.table).ok()
        } else if kind == StdKind::Mailbox {
            let put = sym.members().find(|m| m.name() == "put")?;
            let a = put.subroutine_arguments().next()?;
            let t = a.declared_type().or_else(|| a.value_type())?;
            if t.is_untyped_type() {
                // `mailbox` without a parameter: the type of `put`'s argument is `untyped`.
                typeless = true;
            } else {
                self.declare_type(out, &t);
            }
            if typeless {
                None
            } else {
                match lower_type(&mut out.types, &t, four, &self.table) {
                    Ok(t) => Some(t),
                    Err(_) => return None,
                }
            }
        } else {
            None
        };
        Some(StdInfo {
            kind,
            elem,
            typeless,
            four,
        })
    }

    /// The field of the covergroup handle `name` that a base class of `sym` declares.
    fn base_cov_field(&self, sym: SSym<'d>, name: &str) -> Option<(ClassId, FieldId, TypeId)> {
        let mut cur = sym.as_type().and_then(|t| t.class_base());
        while let Some(bt) = cur {
            let bs = bt.canonical().as_symbol();
            if let Some(p) = bs
                .members()
                .find(|x| x.kind() == YK::ClassProperty && x.name() == name)
                && let Some(e) = self.table.field.get(&p.id())
            {
                return Some(*e);
            }
            cur = bs.as_type().and_then(|t| t.class_base());
        }
        None
    }

    fn define_one(&mut self, out: &mut Design, four: bool, cid: ClassId, sym: SSym<'d>) {
        let base = self.table.base[cid.index()];
        let first_field = base.map_or(0, |b| self.nfields[b.index()]);
        let mut props = Vec::new();
        let mut statics = Vec::new();
        let mut methods: Vec<Option<SSym<'d>>> = vec![None];
        let mut fields = Vec::new();
        let mut stats = Vec::new();
        let mut next_field = first_field;
        self.declare_scope(out, sym);
        // A specialization named only inside a method body or a property initialiser
        // (`uvm_object_registry#(T)::get()`, `Cb#(A,B)::f()`) is introduced by its calls.
        if std::env::var_os("CARC_NO_CLASS_BODY_CALLS").is_none() {
            for m in sym.members() {
                match m.kind() {
                    YK::Subroutine | YK::MethodPrototype => {
                        // An `extern` method's body is the out-of-block definition.
                        let def = if m.kind() == YK::MethodPrototype {
                            m.method_prototype_subroutine()
                        } else {
                            Some(m)
                        };
                        if let Some(b) = def.and_then(|d| d.body()) {
                            self.declare_calls(out, b.as_sem_node());
                        }
                    }
                    YK::ClassProperty => {
                        if let Some(i) = m.initializer() {
                            self.declare_calls(out, i.as_sem_node());
                        }
                    }
                    _ => {}
                }
            }
        }
        for m in sym.members() {
            match m.kind() {
                YK::ClassProperty => {
                    let Some(pt) = m.declared_type().or_else(|| m.value_type()) else {
                        continue;
                    };
                    // `covergroup extends cg` (19.4.1): the property is the base class's field
                    if pt.canonical().covergroup_base_group().is_some()
                        && let Some(e) = self.base_cov_field(sym, m.name())
                    {
                        self.table.field.insert(m.id(), e);
                        continue;
                    }
                    self.declare_type(out, &pt);
                    let ty = match lower_type(&mut out.types, &pt, four, &self.table) {
                        Ok(t) => t,
                        Err(e) => {
                            self.msgs.push(msg(format!(
                                "Unsupported in carcilator: class property '{}': {e}",
                                m.name()
                            )));
                            continue;
                        }
                    };
                    if m.variable_lifetime() == sv_lang::VariableLifetime::Static {
                        let idx = stats.len() as u32;
                        stats.push((Symbol::new(m.name()), ty));
                        self.table.stat.insert(m.id(), (cid, idx, ty));
                        statics.push((idx, m));
                    } else {
                        let f = FieldId::new(next_field as usize);
                        next_field += 1;
                        fields.push((Symbol::new(m.name()), ty));
                        self.table.field.insert(m.id(), (cid, f, ty));
                        props.push(m);
                    }
                }
                // `pure virtual` (a stub) and `extern` (the body is the out-of-block definition,
                // `method_prototype_subroutine`) prototypes are methods of this class.
                YK::MethodPrototype => {
                    // `extern function new(...)`: the out-of-block definition is the constructor.
                    if m.method_prototype_flags()
                        .contains(MethodFlags::CONSTRUCTOR)
                        && std::env::var_os("CARC_NO_EXTERN_CTOR").is_none()
                    {
                        methods[0] = Some(m);
                    } else {
                        methods.push(Some(m));
                    }
                }
                YK::Subroutine => {
                    let flags = m.subroutine_flags();
                    if flags.contains(MethodFlags::BUILT_IN) {
                        continue;
                    }
                    if flags.contains(MethodFlags::CONSTRUCTOR) {
                        methods[0] = Some(m);
                    } else {
                        methods.push(Some(m));
                    }
                    // A `static` local of a method is shared by all objects: a class static
                    // that keeps its value between calls and takes its initialiser once.
                    for l in crate::defs::static_locals(m) {
                        let Some(lt) = l.declared_type().or_else(|| l.value_type()) else {
                            continue;
                        };
                        self.declare_type(out, &lt);
                        let Ok(ty) = lower_type(&mut out.types, &lt, four, &self.table) else {
                            continue;
                        };
                        let idx = stats.len() as u32;
                        stats.push((Symbol::new(&format!("{}.{}", m.name(), l.name())), ty));
                        self.table.stat.insert(l.id(), (cid, idx, ty));
                        statics.push((idx, l));
                    }
                }
                _ => {}
            }
        }
        if let Some(info) = self.std_layout(out, four, cid, sym) {
            for (n, t) in info.fields(&mut out.types) {
                fields.push((Symbol::new(n), t));
                next_field += 1;
            }
            self.table.std.insert(cid, info);
        }
        // The per-object RNG (`srandom`, `get_randstate`, `set_randstate`): one hidden string
        // property of every base-most class. `CARC_NO_CLASS_RNG=1` leaves it out.
        if base.is_none()
            && !self.table.std.contains_key(&cid)
            && std::env::var_os("CARC_NO_CLASS_RNG").is_none()
        {
            let f = FieldId::new(next_field as usize);
            next_field += 1;
            fields.push((Symbol::new("__Vm_rng"), out.types.string()));
            self.table.rng.insert(cid, f);
        }
        if base.is_none()
            && self.table.any_rand
            && !self.table.std.contains_key(&cid)
            && std::env::var_os("CARC_NO_CLASS_RNG").is_none()
        {
            for (name, map) in [
                ("__Vm_srm", &mut self.table.srm),
                ("__Vm_scm", &mut self.table.scm),
            ] {
                let idx = stats.len() as u32;
                stats.push((Symbol::new(name), out.types.string()));
                map.insert(cid, (cid, idx));
            }
            for (name, map) in [
                ("__Vm_rc", &mut self.table.rc),
                ("__Vm_rm", &mut self.table.rm),
                ("__Vm_cm", &mut self.table.cm),
            ] {
                let f = FieldId::new(next_field as usize);
                next_field += 1;
                fields.push((Symbol::new(name), out.types.string()));
                map.insert(cid, f);
            }
        }
        self.nfields[cid.index()] = next_field;
        let mut vtable = base.map_or_else(Vec::new, |b| out.classes[b].vtable.clone());
        for (i, ms) in methods.iter().enumerate() {
            let Some(m) = *ms else { continue };
            let func: FuncId = carc_ir::id(i);
            let is_ctor = i == 0;
            let proto = m.kind() == YK::MethodPrototype;
            let is_static = !is_ctor
                && if proto {
                    m.method_prototype_flags().contains(MethodFlags::STATIC)
                } else {
                    m.subroutine_this_var().is_none()
                };
            let mut slot = None;
            // The methods of an interface class get their slots in `link_interfaces`; a method
            // that implements one is not an override in the class's own table.
            let in_iface = sym.as_type().is_some_and(|t| t.class_is_interface());
            if !is_ctor && !is_static && !in_iface {
                let ov = if proto {
                    m.method_prototype_override()
                } else {
                    m.subroutine_override()
                }
                .filter(|o| {
                    !o.parent()
                        .and_then(|p| p.as_type())
                        .is_some_and(|t| t.class_is_interface())
                })
                .and_then(|o| self.table.method.get(&o.id()).and_then(|x| x.slot));
                if let Some(s) = ov {
                    vtable[s as usize] = (cid, func);
                    slot = Some(s);
                } else if proto && m.method_prototype_flags().contains(MethodFlags::VIRTUAL)
                    || !proto && m.subroutine_is_virtual()
                {
                    slot = Some(vtable.len() as u32);
                    vtable.push((cid, func));
                }
            }
            let meth = Method {
                class: cid,
                func,
                slot,
                is_static,
            };
            if proto && let Some(alias) = m.method_prototype_subroutine() {
                self.table.method.insert(alias.id(), meth);
            }
            self.table.method.insert(m.id(), meth);
            self.table.own.insert((cid, m.name().to_string()), m.id());
        }
        let in_iface_class = sym.as_type().is_some_and(|t| t.class_is_interface());
        let covergroups: Vec<SSym<'d>> = sym
            .members()
            .filter(|m| m.kind() == YK::CovergroupType)
            .collect();
        for (k, cg) in covergroups.iter().enumerate() {
            let func: FuncId = carc_ir::id(methods.len() + k);
            let nfunc: FuncId = carc_ir::id(methods.len() + covergroups.len() + k);
            self.table.cov.insert(cg.id(), (cid, func));
            self.table.cov_new.insert(cg.id(), (cid, nfunc));
            // Both are virtual: `covergroup extends` (19.4.1) of a derived class overrides them.
            let base_group = cg
                .as_type()
                .and_then(|t| t.covergroup_base_group())
                .map(|b| b.canonical().as_symbol().id());
            let inherited = base_group
                .as_ref()
                .and_then(|b| self.table.cov_slots.get(b).copied());
            let slots = if let Some((ss, ns)) = inherited {
                vtable[ss as usize] = (cid, func);
                vtable[ns as usize] = (cid, nfunc);
                if let Some(b) = base_group {
                    self.table.cov_ext.insert(b);
                }
                (ss, ns)
            } else {
                vtable.push((cid, func));
                vtable.push((cid, nfunc));
                ((vtable.len() - 2) as u32, (vtable.len() - 1) as u32)
            };
            self.table.cov_slots.insert(cg.id(), slots);
        }
        // The hidden virtual `randomize` of a class that randomizes something of its own (and of
        // every base-most class: the slot a derived class overrides).
        let mut rand_fn = None;
        if self.table.any_rand && !self.table.std.contains_key(&cid) && !in_iface_class {
            let own = crate::randomize::class_has_own_rand(sym);
            if own {
                self.table.own_rand.insert(cid);
            }
            if base.is_none() || own {
                let func: FuncId = carc_ir::id(methods.len() + 2 * covergroups.len());
                let slot = match base.and_then(|b| self.table.rand_slot.get(&b).copied()) {
                    Some(s) => {
                        vtable[s as usize] = (cid, func);
                        s
                    }
                    None => {
                        vtable.push((cid, func));
                        (vtable.len() - 1) as u32
                    }
                };
                self.table.rand_slot.insert(cid, slot);
                rand_fn = Some(func);
            } else if let Some(s) = base.and_then(|b| self.table.rand_slot.get(&b).copied()) {
                self.table.rand_slot.insert(cid, s);
            }
        }
        let c = &mut out.classes[cid];
        c.fields = fields;
        c.statics = stats;
        c.vtable = vtable;
        c.ctor = Some(carc_ir::id(0));
        let ty = self.table.ty[&sym.id()];
        self.infos.push(ClassInfo {
            id: cid,
            sym,
            ty,
            props,
            statics,
            methods,
            covergroups,
            rand_fn,
        });
    }
}

/// The class a method belongs to, while it is lowered.
pub(crate) struct MethodCx<'a, 'd> {
    pub info: &'a ClassInfo<'d>,
    pub is_ctor: bool,
}

/// Result of lowering one class.
pub(crate) struct ClassOut {
    pub class: Class,
    pub types: TypeTable,
    pub msgs: Vec<Msg>,
    pub names: BTreeMap<u32, String>,
    pub saw_z: bool,
}

/// Phase 2 for one class: methods, constructor and static initialisers.
#[allow(clippy::too_many_arguments)]
pub(crate) fn build_class<'d>(
    design: &'d sv_lang::Design,
    infos: &[DefInfo<'d>],
    tree: &InstTree,
    pkgs: &PkgTable,
    classes: &ClassTable,
    ci: &ClassInfo<'d>,
    mut class: Class,
    mut types: TypeTable,
    mode: Mode,
) -> ClassOut {
    let mut cx = Cx {
        design,
        all: infos,
        tree,
        pkgs,
        classes,
        class_infos: &[],
        me: 0,
        msgs: Vec::new(),
        locs: Locs::new(design),
        mode,
        saw_z: false,
        cov_refs: Default::default(),
        pkg_calls: Vec::new(),
        scope_ids: std::collections::HashMap::new(),
        ext_disabled: None,
        force_sites: Vec::new(),
        expr_events: Vec::new(),
        force_act: Default::default(),
        force_epoch: Default::default(),
        vif_pts: std::collections::HashMap::new(),
        waits: Vec::new(),
        eos: Vec::new(),
        vpi_trees: Vec::new(),
        cyc_drives: Vec::new(),
        dis_clears: Vec::new(),
        async_aborts: Vec::new(),
        hoisted: Vec::new(),
        sva_p2: Vec::new(),
        sva_pend: None,
        sva_phase2: None,
        blk_written: None,
        item_idx: 0,
        sva_cur_static: false,
        sva_cur_dis: None,
        sva_chains: Vec::new(),
        deferred: Vec::new(),
        deferred_labels: Default::default(),
        cyc_applied: Default::default(),
        cyc_seq: None,
        seq_events: Vec::new(),
        drv_redirect: None,
        seq_flags: Vec::new(),
        allow_clones: false,
        clone_reqs: Vec::new(),
        ext_disables: None,
        clone_ids: std::collections::HashMap::new(),
        samp: Default::default(),
        drive: None,
        in_class: true,
        item_z: false,
        proc_item: false,
        checker_reach: None,
        arm: None,
        arm_flush: None,
        checker_inst: None,
        defdis_cache: Default::default(),
        ptv: Vec::new(),
        cov: None,
    };
    for (fi, ms) in ci.methods.iter().enumerate() {
        if std::env::var_os("CARC_DBG_BODIES").is_some() {
            eprintln!(
                "BODY {} body{} = {}",
                ci.sym.name(),
                fi,
                ms.map_or("<ctor>".to_string(), |m| m.name().to_string())
            );
        }
        let mcx = MethodCx {
            info: ci,
            is_ctor: fi == 0,
        };
        let (mut func, body) = match *ms {
            Some(sym) if sym.kind() == YK::MethodPrototype => {
                match sym.method_prototype_subroutine() {
                    Some(imp) if !sym.method_prototype_flags().contains(MethodFlags::PURE) => {
                        crate::defs::lower_func(&mut cx, &mut types, imp, Some(&mcx))
                    }
                    _ => abstract_method(&mut cx, &mut types, ci, sym),
                }
            }
            Some(sym) => crate::defs::lower_func(&mut cx, &mut types, sym, Some(&mcx)),
            None => default_ctor(&mut cx, &mut types, ci),
        };
        func.body = class.bodies.push(body);
        class.funcs.push(func);
    }
    for cg in &ci.covergroups {
        let (mut func, body) = crate::covergroup::lower_class_sample(&mut cx, &mut types, ci, *cg);
        func.body = class.bodies.push(body);
        class.funcs.push(func);
    }
    for cg in &ci.covergroups {
        let (mut func, body) = crate::covergroup::lower_class_cov_new(&mut cx, &mut types, ci, *cg);
        func.body = class.bodies.push(body);
        class.funcs.push(func);
    }
    if ci.rand_fn.is_some() {
        let (mut func, body) = crate::randomize::rand_method(&mut cx, &mut types, ci);
        func.body = class.bodies.push(body);
        class.funcs.push(func);
    }
    for &(idx, ps) in &ci.statics {
        let Some(init) = ps.initializer() else {
            continue;
        };
        let ty = class.statics[idx as usize].1;
        let b = BodyBuilder::new(&mut types);
        let mut lw = Lower::new(&mut cx, b);
        lw.cur_class = Some(ci.id);
        lw.cur_class_sym = Some(ci.sym);
        let v = lw.expr(init);
        let v = lw.fit(v, ty);
        lw.b.ret(Some(v));
        let body = lw.b.finish();
        class.static_inits.push((idx, class.bodies.push(body)));
    }
    crate::defs::finish_waits(&mut cx, &mut types, &mut class.bodies, &mut []);
    ClassOut {
        class,
        types,
        names: std::mem::take(&mut cx.locs.names),
        saw_z: cx.saw_z,
        msgs: cx.msgs,
    }
}

/// A `pure virtual` method: a stub that returns a zero value (it is always overridden).
fn abstract_method<'d>(
    cx: &mut Cx<'_, 'd>,
    types: &mut TypeTable,
    ci: &ClassInfo<'d>,
    sym: SSym<'d>,
) -> (Func, carc_ir::Body) {
    let void = types.void();
    let ret_ty = match sym
        .method_prototype_return_type()
        .map(|t| lower_type(types, &t, cx.mode.four_state, cx.classes))
    {
        Some(Ok(t)) => t,
        _ => void,
    };
    let b = BodyBuilder::new(types);
    let mut lw = Lower::new(cx, b);
    if !sym.method_prototype_flags().contains(MethodFlags::STATIC) {
        lw.b.param("this", ci.ty, ArgDir::Input);
    }
    for i in 0..sym.method_prototype_argument_count() {
        let Some(a) = sym.method_prototype_argument(i) else {
            continue;
        };
        let Some(t) = a.declared_type().or_else(|| a.value_type()) else {
            continue;
        };
        if let Ok(ty) = lw.lty(&t) {
            lw.b.param(a.name(), ty, ArgDir::Input);
        }
    }
    if ret_ty == void {
        lw.b.ret(None);
    } else {
        let z = lw.poison(ret_ty);
        lw.b.ret(Some(z));
    }
    let body = lw.b.finish();
    (
        Func {
            name: Symbol::new(sym.name()),
            kind: FuncKind::Function,
            ret: ret_ty,
            lifetime: Lifetime::Automatic,
            body: carc_ir::id(0),
            loc: SrcLoc::NONE,
        },
        body,
    )
}

/// The constructor of a class that declares none: call the base constructor, run the property
/// initialisers.
fn default_ctor<'d>(
    cx: &mut Cx<'_, 'd>,
    types: &mut TypeTable,
    ci: &ClassInfo<'d>,
) -> (Func, carc_ir::Body) {
    let void = types.void();
    let b = BodyBuilder::new(types);
    let mut lw = Lower::new(cx, b);
    let this = lw.b.param("this", ci.ty, ArgDir::Input);
    lw.this = Some((this, ci.ty));
    lw.cur_class = Some(ci.id);
    lw.cur_class_sym = Some(ci.sym);
    lw.ctor_prologue(ci);
    lw.b.ret(None);
    let body = lw.b.finish();
    (
        Func {
            name: Symbol::new("new"),
            kind: FuncKind::Function,
            ret: void,
            lifetime: Lifetime::Automatic,
            body: carc_ir::id(0),
            loc: SrcLoc::NONE,
        },
        body,
    )
}

/// Does the constructor body start with `super.new(...)`?
pub(crate) fn starts_with_super_new(st: Statement<'_>) -> bool {
    match st.kind() {
        SK::List | SK::Block => st
            .statements()
            .into_iter()
            .find(|c| !matches!(c.kind(), SK::Empty | SK::VariableDeclaration))
            .is_some_and(starts_with_super_new),
        SK::ExpressionStatement => st.expr().is_some_and(|e| {
            e.kind() == EK::NewClass && e.new_class_is_super_class() == Some(true)
        }),
        _ => false,
    }
}

impl<'x, 'a, 'd, 't> Lower<'x, 'a, 'd, 't> {
    /// The current `this` handle.
    pub(crate) fn this_value(&mut self, span: sv_lang::SourceSpan) -> Option<carc_ir::ValueId> {
        if let Some(v) = self.this_override {
            return Some(v);
        }
        let Some((l, t)) = self.this else {
            self.unsup(span, "class member outside a method");
            return None;
        };
        Some(self.b.read(Place::Local(l), t))
    }

    /// Implicit `super.new(...)` (or the base constructor's defaults) and the property
    /// initialisers, at the start of a constructor without an explicit `super.new`.
    /// The per-object RNG is seeded when the object is created, from the creating process's RNG
    /// (IEEE 1800-2023 18.14.3), so a later `randomize` call from another process does not move
    /// that process's stream. Only the base-most class owns the RNG property, and only designs
    /// that randomize anything pay for it.
    pub(crate) fn seed_object_rng(&mut self, cid: ClassId) {
        let Some(&f) = self.cx.classes.rng.get(&cid) else {
            return;
        };
        if !self.cx.classes.any_rand {
            return;
        }
        let st = self.b.types().string();
        let Some(this) = self.this_value(sv_lang::SourceSpan::default()) else {
            return;
        };
        let s = self.sys_emit(st, carc_ir::SysFn::RngEnsure, vec![]);
        self.b
            .write(Place::ClassField(this, f), s, WriteKind::Blocking);
    }

    pub(crate) fn ctor_prologue(&mut self, ci: &ClassInfo<'d>) {
        // A property initialiser names `this` through the class's own `this` variable (`Cls c =
        // new(this);`), not through the constructor's.
        if let Some(tv) = ci.sym.as_type().and_then(|t| t.class_this_var())
            && let Some(lt) = self.this
        {
            self.locals.insert(tv.id(), lt);
        }
        // `extends Base(5)` is a plain call to the base constructor (its operands are the
        // arguments); an explicit or implicit `super.new(...)` is a `NewClass`.
        let mut args = ci
            .sym
            .as_type()
            .and_then(|t| t.class_base_constructor_call())
            .map(|e| match e.kind() {
                EK::Call => e.operands(),
                _ => e
                    .new_class_constructor_call()
                    .map(|c| c.operands())
                    .unwrap_or_default(),
            })
            .unwrap_or_default();
        self.pad_extern_ctor_defaults(ci.sym, &mut args);
        let _ = self.base_ctor_call(ci.id, &args, sv_lang::SourceSpan::default());
        self.seed_object_rng(ci.id);
        self.emit_inits(&ci.props);
    }

    /// The implicit `super.new()` of a class without a constructor lists no arguments when the
    /// base constructor is `extern` (slang binds the call before the out-of-block definition
    /// supplies the formals): append the declared default of each missing formal.
    fn pad_extern_ctor_defaults(&self, class: SSym<'d>, args: &mut Vec<Expression<'d>>) {
        if std::env::var_os("CARC_NO_EXTERN_CTOR").is_some() {
            return;
        }
        let Some(base) = class
            .as_type()
            .and_then(|t| t.class_base())
            .map(|b| b.canonical().as_symbol())
        else {
            return;
        };
        // A plain constructor: the call lists the arguments written; the defaulted formals
        // are appended (LRM 8.15: the implicit `super.new()` uses the defaults).
        if let Some(ctor) = class
            .as_type()
            .and_then(|t| t.class_base())
            .and_then(|b| b.canonical().class_constructor())
        {
            for a in ctor.subroutine_arguments().skip(args.len()) {
                let Some(d) = a.formal_argument_default_value() else {
                    return;
                };
                args.push(d);
            }
            return;
        }
        let Some(proto) = base.members().find(|m| {
            m.kind() == YK::MethodPrototype
                && m.method_prototype_flags()
                    .contains(MethodFlags::CONSTRUCTOR)
        }) else {
            return;
        };
        let n = proto.method_prototype_argument_count() as usize;
        for i in args.len()..n {
            let Some(d) = proto
                .method_prototype_argument(i as u32)
                .and_then(|a| a.formal_argument_default_value())
            else {
                return;
            };
            args.push(d);
        }
    }

    /// Call the base class constructor on `this`.
    pub(crate) fn base_ctor_call(
        &mut self,
        cid: ClassId,
        args: &[Expression<'d>],
        span: sv_lang::SourceSpan,
    ) -> Option<carc_ir::ValueId> {
        let base = self.cx.classes.base[cid.index()]?;
        let this = self.this_value(span)?;
        if self.cx.classes.std.contains_key(&base) {
            // A class derived from `semaphore`/`mailbox`: the built-in constructor is inline.
            self.set_loc(span);
            let bty = self.b.types().intern(carc_ir::Type::Class(base));
            self.std_ctor(this, bty, args);
            return Some(self.b.uint(1, 0));
        }
        let mut vals = Vec::new();
        for a in args {
            let v = self.expr(*a);
            vals.push(carc_ir::Arg::Val(v));
        }
        self.set_loc(span);
        let void = self.b.types().void();
        Some(self.b.emit(
            void,
            Op::Call {
                callee: Callee::Method(this, base, carc_ir::id(0)),
                args: vals,
            },
        ))
    }

    /// Run the declaration initialisers of `props` on `this`.
    pub(crate) fn emit_inits(&mut self, props: &[SSym<'d>]) {
        for p in props {
            let Some(init) = p.initializer() else {
                continue;
            };
            let Some(&(_, f, ty)) = self.cx.classes.field.get(&p.id()) else {
                continue;
            };
            let v = self.expr(init);
            let v = self.fit(v, ty);
            let Some(this) = self.this_value(init.source_range()) else {
                continue;
            };
            self.b
                .write(Place::ClassField(this, f), v, WriteKind::Blocking);
        }
    }

    /// `super.new(args)` inside a constructor: the base constructor call, then the property
    /// initialisers of this class.
    pub(crate) fn super_new(&mut self, e: Expression<'d>) -> carc_ir::ValueId {
        let sp = e.source_range();
        let void = self.b.types().void();
        let Some(cid) = self.cur_class else {
            self.unsup(sp, "super.new outside a class");
            return self.poison(void);
        };
        let args = e
            .new_class_constructor_call()
            .map(|c| c.operands())
            .unwrap_or_default();
        let call = self.base_ctor_call(cid, &args, sp);
        if let Some(props) = self.pending_inits.take() {
            self.emit_inits(&props);
        }
        match call {
            Some(v) => v,
            None => self.poison(void),
        }
    }

    /// `new(args)`: construct an object.
    pub(crate) fn new_object(&mut self, e: Expression<'d>, ty: TypeId) -> carc_ir::ValueId {
        let args = e
            .new_class_constructor_call()
            .map(|c| c.operands())
            .unwrap_or_default();
        if let carc_ir::Type::Class(c) = self.b.types().get(ty).clone()
            && self.cx.classes.std.contains_key(&c)
        {
            self.set_loc(e.source_range());
            let obj = self.b.emit(
                ty,
                Op::New {
                    ty,
                    args: Vec::new(),
                },
            );
            self.std_ctor(obj, ty, &args);
            return obj;
        }
        let mut vals = Vec::new();
        for a in args {
            vals.push(self.expr(a));
        }
        self.set_loc(e.source_range());
        self.b.emit(ty, Op::New { ty, args: vals })
    }

    /// The place of the class property `f` of the object `h` (`None`: not a property).
    /// `srandom(seed)`, `get_randstate()` and `set_randstate(s)` of a class object (IEEE 1800-2023
    /// 18.13.3-18.13.5): they act on the hidden RNG property of the object's base-most class.
    pub(crate) fn rng_method(
        &mut self,
        e: Expression<'d>,
        sub: SSym<'d>,
        ty: TypeId,
    ) -> Option<carc_ir::ValueId> {
        use carc_ir::{Arg, SysFn, WriteKind};
        let name = sub.name();
        if !matches!(name, "srandom" | "get_randstate" | "set_randstate") {
            return None;
        }
        let sp = e.source_range();
        let formals = sub.subroutine_arguments().count();
        let mut args = e.operands();
        let recv = match e.call_this_class() {
            Some(te) => {
                if args.len() > formals {
                    args.remove(0);
                }
                self.expr(te)
            }
            None => self.this_value(sp)?,
        };
        let rty = self.b.ty(recv);
        let cid = match self.b.types().get(rty) {
            carc_ir::Type::Class(c) => *c,
            _ => return None,
        };
        let fid = self.cx.classes.rng_field(cid)?;
        let st = self.b.types().string();
        let place = Place::ClassField(recv, fid);
        self.set_loc(sp);
        let v = match name {
            "get_randstate" => {
                let cur = self.b.read(place.clone(), st);
                let s = self.sys_emit(st, SysFn::RngEnsure, vec![Arg::Val(cur)]);
                self.b.write(place, s, WriteKind::Blocking);
                s
            }
            "set_randstate" => {
                let cur = self.b.read(place.clone(), st);
                let new = self.expr(*args.first()?);
                let s = self.sys_emit(st, SysFn::RngSet, vec![Arg::Val(cur), Arg::Val(new)]);
                self.b.write(place, s, WriteKind::Blocking);
                return Some(self.b.uint(1, 0));
            }
            _ => {
                let seed = self.expr(*args.first()?);
                let s = self.sys_emit(st, SysFn::RngSeed, vec![Arg::Val(seed)]);
                self.b.write(place, s, WriteKind::Blocking);
                return Some(self.b.uint(1, 0));
            }
        };
        let _ = ty;
        Some(v)
    }

    pub(crate) fn property_place(
        &mut self,
        h: Option<carc_ir::ValueId>,
        f: SymbolId,
    ) -> Option<(Place, TypeId)> {
        if let Some(&(_, fid, ty)) = self.cx.classes.field.get(&f) {
            return Some((Place::ClassField(h?, fid), ty));
        }
        if let Some(&(c, idx, ty)) = self.cx.classes.stat.get(&f) {
            return Some((Place::ClassStatic(c, idx), ty));
        }
        None
    }

    /// `$cast(dst, src)` between class handles: assigns on success and returns 1, else 0.
    pub(crate) fn dollar_cast(&mut self, e: Expression<'d>, ty: TypeId) -> carc_ir::ValueId {
        let sp = e.source_range();
        let args = e.operands();
        let (Some(&dst_e), Some(&src_e)) = (args.first(), args.get(1)) else {
            self.unsup(sp, "$cast arguments");
            return self.poison(ty);
        };
        let is_class = |x: Expression<'d>| x.expr_type().is_some_and(|t| t.canonical().is_class());
        if dst_e.expr_type().is_some_and(|t| t.canonical().is_enum()) && !is_class(src_e) {
            return self.enum_cast(dst_e, src_e, ty);
        }
        if !is_class(dst_e) || !is_class(src_e) {
            self.unsup(sp, "$cast between non-class types");
            return self.poison(ty);
        }
        let Some(cid) = dst_e.expr_type().and_then(|t| self.cx.classes.class_of(&t)) else {
            self.unsup(sp, "$cast to this class");
            return self.poison(ty);
        };
        let Some((place, pty)) = self.place(dst_e) else {
            return self.poison(ty);
        };
        let s = self.expr(src_e);
        self.set_loc(sp);
        let r = self.b.emit(pty, Op::DownCast(s, cid));
        let bit = self.b.types().bits(1, false, false);
        let null_r = self.b.konst(pty, Const::Null);
        let r_ok = self.b.emit(
            bit,
            Op::HandleEq {
                a: r,
                b: null_r,
                ne: true,
            },
        );
        let st = self.b.ty(s);
        let null_s = self.b.konst(st, Const::Null);
        let s_null = self.b.emit(
            bit,
            Op::HandleEq {
                a: s,
                b: null_s,
                ne: false,
            },
        );
        let ok = self.b.bin(carc_ir::BinOp::Or, r_ok, s_null);
        let wr = self.b.new_block();
        let join = self.b.new_block();
        self.b.branch(ok, wr, join);
        self.b.switch_to(wr);
        self.b.write(place, r, WriteKind::Blocking);
        self.b.jump(join);
        self.b.switch_to(join);
        self.convert(ok, ty)
    }

    /// `$cast(dst, src)` to an enum (IEEE 1800-2023 6.24.2): `src` is assigned and 1 returned
    /// when its value is a member of the enum, else `dst` is unchanged and 0 is returned.
    fn enum_cast(
        &mut self,
        dst_e: Expression<'d>,
        src_e: Expression<'d>,
        ty: TypeId,
    ) -> carc_ir::ValueId {
        let sp = dst_e.source_range();
        let Some(rt) = dst_e.expr_type() else {
            return self.poison(ty);
        };
        let Some((ety, members)) = self.enum_members(&rt) else {
            self.unsup(sp, "$cast to this enum");
            return self.poison(ty);
        };
        let Some((place, _)) = self.place(dst_e) else {
            return self.poison(ty);
        };
        let s = self.expr(src_e);
        let s = self.fit(s, ety);
        self.set_loc(sp);
        let mut ok = self.b.uint(1, 0);
        for (_, c) in &members {
            let k = self.b.konst(ety, c.clone());
            let eq = self.b.bin(carc_ir::BinOp::Eq, s, k);
            ok = self.b.bin(carc_ir::BinOp::Or, ok, eq);
        }
        let wr = self.b.new_block();
        let join = self.b.new_block();
        self.b.branch(ok, wr, join);
        self.b.switch_to(wr);
        self.b.write(place, s, WriteKind::Blocking);
        self.b.jump(join);
        self.b.switch_to(join);
        self.convert(ok, ty)
    }

    /// `a == b` / `a != b` on class handles (`null` is a handle).
    pub(crate) fn handle_compare(
        &mut self,
        a: carc_ir::ValueId,
        b: carc_ir::ValueId,
        ne: bool,
        ty: TypeId,
    ) -> carc_ir::ValueId {
        // A `null` literal takes the type of the other operand.
        let (ta, tb) = (self.b.ty(a), self.b.ty(b));
        let null = self.b.types().intern(carc_ir::Type::Null);
        let (a, b) = if ta == null && tb != null {
            (self.b.konst(tb, Const::Null), b)
        } else if tb == null && ta != null {
            (a, self.b.konst(ta, Const::Null))
        } else {
            (a, b)
        };
        self.b.emit(ty, Op::HandleEq { a, b, ne })
    }
}
