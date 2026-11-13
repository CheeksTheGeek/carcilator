// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Constrained randomization (IEEE 1800-2023 clause 18): `obj.randomize()`, `randomize() with
//! {...}`, `std::randomize`, `rand_mode()`, `constraint_mode()`.
//!
//! The solver lives in the run-time library (`carcilator_rt::solve`, which also describes the
//! method); this module turns slang's bound constraint trees into the solver's program text and
//! emits the glue as CIR, so the interpreter and the native generator run the same thing:
//!
//! * every random variable of a class (a scalar, or the elements of a fixed unpacked array)
//!   becomes one solver variable, numbered base class first in declaration order, so a base-class
//!   handle and the dynamic derived class agree on the numbers of the base's variables;
//! * a sub-expression of a constraint without a random variable (a constant, a state variable,
//!   a function call, `local::x`) is evaluated by CIR at the call and passed to the solver as a
//!   *state argument*; only what mentions a random variable is translated;
//! * every class that declares something to randomize (and every base-most class) gets a hidden
//!   virtual method, `__Vm_randomize(inline_program, inline_args)`: it calls `pre_randomize`,
//!   reads the variables, `rand_mode` and `constraint_mode` bits, runs the solver on the object's
//!   RNG (18.14), writes the solution back and calls `post_randomize`. `obj.randomize()` is a
//!   virtual call of it, so the constraints of the dynamic class apply;
//! * the inline `with {...}` constraints are translated at the call site into a second
//!   program that the solver adds to the class's.
//!
//! `CARC_NO_RANDOMIZE=1` restores the former "Unsupported" error.

use crate::class::ClassInfo;
use crate::expr::{Cx, Lower};
use carc_ir::{
    Arg, ArgDir, BodyBuilder, Callee, ClassId, Const, Func, FuncKind, Idx, Lifetime, LocalId, Op,
    Place, RandOut, SrcLoc, SysFn, TypeId, TypeTable, ValueId, WriteKind,
};
use carcilator_rt::solve::{Bin, Block, Con, DItem, Fun, Item, K, MAXW, Node, Prog, Un, VarDecl};
use std::collections::{HashMap, HashSet};
use sv_lang::{
    BinaryOp, Constraint, Expression, SemNode, SourceSpan, Symbol as SSym, SymbolId, UnaryOp,
};
use sv_lang_kinds::{ConstraintKind as CK, ExpressionKind as EK, SymbolKind as YK};

/// `CARC_NO_DYN_STREAM=1`: dynamically sized streaming stays unsupported (A/B switch).
pub(crate) fn dyn_stream_disabled() -> bool {
    std::env::var_os("CARC_NO_DYN_STREAM").is_some()
}

pub(crate) fn enabled() -> bool {
    std::env::var_os("CARC_NO_RANDOMIZE").is_none()
}

/// Does the class declare, in its own body, something `randomize()` acts on?
pub(crate) fn class_has_own_rand(sym: SSym<'_>) -> bool {
    sym.members().any(|m| match m.kind() {
        YK::ClassProperty => m.class_property_rand_mode() != sv_lang::RandMode::None,
        YK::ConstraintBlock => true,
        YK::Subroutine => {
            !m.subroutine_flags()
                .contains(sv_lang::MethodFlags::BUILT_IN)
                && matches!(m.name(), "pre_randomize" | "post_randomize")
        }
        _ => false,
    })
}

pub(crate) fn class_uses_rand(sym: SSym<'_>) -> bool {
    class_has_own_rand(sym)
}

/// The classes `sym` extends, base-most first, `sym` last.
fn chain<'d>(sym: SSym<'d>) -> Vec<SSym<'d>> {
    let mut v = vec![sym];
    let mut cur = sym;
    while let Some(b) = cur
        .as_type()
        .and_then(|t| t.class_base())
        .map(|bt| bt.canonical().as_symbol())
    {
        v.push(b);
        cur = b;
    }
    v.reverse();
    v
}

/// One solver variable.
pub(crate) struct RVar<'d> {
    /// The class property.
    pub prop: SSym<'d>,
    /// Index of the property in the property table (the `rand_mode` bit).
    pub pidx: usize,
    /// Source indices of the element within an array property (empty: a scalar).
    pub path: Vec<i32>,
    pub w: u32,
    pub signed: bool,
    pub randc: bool,
    /// The size variable of the dynamic array or queue with this number.
    pub size_of: Option<u32>,
    /// The `rand` handles leading from the randomized object to the object that owns the
    /// property (empty: the object itself), IEEE 1800-2023 18.5.8.
    pub via: Vec<SSym<'d>>,
    /// Positions of the struct members leading from the property to this variable (18.4: a
    /// `rand` unpacked structure is solved with its random members).
    pub fpath: Vec<u32>,
    /// The symbol whose enum type restricts the values (the property or the struct member).
    pub ekey: SymbolId,
}

/// A `rand` class-handle property whose object is solved together with its owner (18.5.8):
/// the constraints of both apply to one system.
pub(crate) struct Nested<'d> {
    /// The handle chain from the randomized object (the last is the handle itself).
    pub via: Vec<SSym<'d>>,
    /// The class the handle is declared with.
    pub class: SSym<'d>,
    /// `rand` handles of that class that are not solved with it (randomized after, separately).
    pub subs: Vec<SSym<'d>>,
}

/// A dynamic array or queue of random elements.
pub(crate) struct RArr<'d> {
    pub prop: SSym<'d>,
    pub pidx: usize,
    pub w: u32,
    pub signed: bool,
    /// Its size variable.
    pub size_var: u32,
    /// An associative array: its elements are solved in key order and its size is fixed (18.4:
    /// randomize never adds or removes an element of an associative array).
    pub assoc: bool,
    /// What the column of an array of structs or class handles reads from each element: the
    /// members, in order, that lead to the leaf (empty: the elements are the values).
    pub steps: Vec<Step<'d>>,
    /// A fixed-size array: its size is never random.
    pub fixed: bool,
    /// The symbol whose enum type restricts the values (the property or the member).
    pub ekey: SymbolId,
    /// The array property this column belongs to, in `VarTab::groups` (`usize::MAX`: none).
    pub group: usize,
    /// An associative array whose elements are arrays (`a[k1][k2]`): the solver array is the
    /// leaves in key order, outer key first.
    pub inner: Option<InnerKind>,
    /// The `rand` handles leading from the randomized object to the object that owns the array
    /// (empty: the object itself); a dynamic array or queue of a nested object (18.5.8).
    pub via: Vec<SSym<'d>>,
    /// A multi-dimensional dynamic array or queue (`int a[][]`) is two solver arrays.
    pub jag: Option<JagRole>,
    /// The members of an unpacked struct property that lead to the array (empty: the property
    /// itself is the array).
    pub fpath: Vec<u32>,
}

/// The role of a solver array that stands for (part of) a multi-dimensional array.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum JagRole {
    /// The length of each row: its size variable is the number of rows. `inner_fixed`: the rows
    /// have a fixed size (`int a[$][3]`), so the lengths are never random.
    Rows { inner_fixed: Option<u32> },
    /// The elements of all the rows in order; `rows` is the number of the row-length array.
    Elems { rows: u32 },
}

/// The arrays inside an associative array of arrays.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum InnerKind {
    /// Associative: its elements are in key order.
    Assoc,
    /// Fixed-size (zero based), dynamic or queue: elements by position.
    Index,
}

/// One step from an element of an array to a leaf random variable.
#[derive(Clone)]
pub(crate) enum Step<'d> {
    /// The member at this position of an unpacked struct.
    Field(u32),
    /// The property of the class object the element handle names.
    Prop(SSym<'d>),
}

/// An array of structs or class handles whose random leaves are solver arrays ("columns"),
/// one per leaf, all with the one size of the array.
pub(crate) struct RGroup<'d> {
    pub prop: SSym<'d>,
    /// The columns, in `VarTab::arrays`.
    pub cols: Vec<u32>,
    pub fixed: bool,
    pub queue: bool,
    /// An associative array: its elements are solved in key order and its size is fixed.
    pub assoc: bool,
    /// The element class when the elements are class handles: its constraints apply to every
    /// element (18.5.8).
    pub cls: Option<SSym<'d>>,
}

/// A random property.
pub(crate) struct RProp {
    /// The first variable (the size variable of a dynamic array).
    pub first: u32,
    /// The number of the dynamic array or queue, for one.
    pub dyn_arr: Option<u32>,
    /// The `(left, right)` range of each unpacked dimension.
    pub dims: Vec<(i32, i32)>,
    pub w: u32,
    pub signed: bool,
    /// A column of an array of structs or class handles: the property key is the array's key
    /// followed by the members that lead to the leaf; `dyn_arr` is the column's solver array.
    pub col: bool,
}

/// The random variables of a class.
#[derive(Default)]
pub(crate) struct VarTab<'d> {
    pub vars: Vec<RVar<'d>>,
    pub arrays: Vec<RArr<'d>>,
    pub props: HashMap<Vec<SymbolId>, RProp>,
    pub prop_syms: Vec<SSym<'d>>,
    /// Properties declared `rand` whose type the solver does not handle.
    pub unsupported: Vec<String>,
    /// `rand` class-handle properties: their objects are randomized after this one.
    pub subs: Vec<SSym<'d>>,
    /// The objects solved together with this one, owners before the objects they own.
    pub nested: Vec<Nested<'d>>,
    /// Handle chain (symbol ids) to its position in `nested`.
    pub handles: HashMap<Vec<SymbolId>, usize>,
    /// Keys of the `rand` unpacked structs (and struct members) whose members are variables.
    pub structs: std::collections::HashSet<Vec<SymbolId>>,
    /// The members of an enum-typed property (a random enum takes only these values).
    pub enums: HashMap<SymbolId, Vec<i128>>,
    /// Properties (by position in `prop_syms`) that are not declared `rand`, listed because an
    /// argument list of `randomize` names them (18.11): never random on their own.
    pub optional: std::collections::HashSet<usize>,
    /// The same for the properties of nested objects: the handle chain and the position of the
    /// property in the table of the class that owns it.
    pub optional_via: std::collections::HashSet<(Vec<SymbolId>, usize)>,
    /// The arrays of structs or class handles (their columns share a size).
    pub groups: Vec<RGroup<'d>>,
    /// The variables that are `real` (fixed-point, see `geom_or_real`).
    pub reals: std::collections::HashSet<usize>,
    /// Keys of the properties that are such arrays.
    pub elems: std::collections::HashSet<Vec<SymbolId>>,
}

/// Add the variables, constraints' owners and properties of the object the `rand` handle `m`
/// (of class `h`) names, whose table is `inner`.
fn merge_nested<'d>(tab: &mut VarTab<'d>, m: SSym<'d>, h: SSym<'d>, inner: VarTab<'d>) {
    let nidx = tab.nested.len();
    tab.nested.push(Nested {
        via: vec![m],
        class: h,
        subs: inner.subs.clone(),
    });
    tab.handles.insert(vec![m.id()], nidx);
    for (j, n) in inner.nested.iter().enumerate() {
        let mut via = vec![m];
        via.extend(n.via.iter().copied());
        let k = tab.nested.len();
        tab.nested.push(Nested {
            via,
            class: n.class,
            subs: n.subs.clone(),
        });
        let key: Vec<SymbolId> = inner
            .handles
            .iter()
            .find(|(_, i)| **i == j)
            .map(|(k, _)| k.clone())
            .unwrap_or_default();
        let mut full = vec![m.id()];
        full.extend(key);
        tab.handles.insert(full, k);
    }
    // the plain dynamic arrays and queues of the nested object join the solver with it; the
    // arrays of structs or handles and the associative arrays stay out
    let plain: Vec<bool> = inner
        .arrays
        .iter()
        .map(|a| {
            a.steps.is_empty()
                && a.group == usize::MAX
                && !a.assoc
                && a.inner.is_none()
                && a.jag.is_none()
                && a.fpath.is_empty()
        })
        .collect();
    let k0 = tab.arrays.len() as u32;
    let mut karr: Vec<Option<u32>> = Vec::new();
    let mut nk = k0;
    for &ok in &plain {
        karr.push(ok.then(|| {
            nk += 1;
            nk - 1
        }));
    }
    // variables
    let mut remap: Vec<Option<u32>> = Vec::new();
    for v in inner.vars {
        if let Some(k) = v.size_of {
            let Some(nk) = karr[k as usize] else {
                remap.push(None);
                continue;
            };
            remap.push(Some(tab.vars.len() as u32));
            let mut via = vec![m];
            via.extend(v.via.iter().copied());
            tab.vars.push(RVar {
                via,
                size_of: Some(nk),
                ..v
            });
            continue;
        }
        remap.push(Some(tab.vars.len() as u32));
        let mut via = vec![m];
        via.extend(v.via.iter().copied());
        tab.vars.push(RVar { via, ..v });
    }
    for (k, a) in inner.arrays.into_iter().enumerate() {
        if karr[k].is_none() {
            continue;
        }
        let Some(Some(size_var)) = remap.get(a.size_var as usize).copied() else {
            continue;
        };
        let mut via = vec![m];
        via.extend(a.via.iter().copied());
        tab.arrays.push(RArr { size_var, via, ..a });
    }
    for r in &inner.reals {
        if let Some(Some(n)) = remap.get(*r) {
            tab.reals.insert(*n as usize);
        }
    }
    for (k, p) in inner.props {
        let Some(Some(first)) = remap.get(p.first as usize).copied() else {
            continue;
        };
        let dyn_arr = match p.dyn_arr {
            Some(d) => match karr[d as usize] {
                Some(nd) => Some(nd),
                None => continue,
            },
            None => None,
        };
        let mut full = vec![m.id()];
        full.extend(k);
        tab.props.insert(
            full,
            RProp {
                first,
                dyn_arr,
                ..p
            },
        );
    }
    for pidx in &inner.optional {
        tab.optional_via.insert((vec![m.id()], *pidx));
    }
    for (via, pidx) in inner.optional_via {
        let mut full = vec![m.id()];
        full.extend(via);
        tab.optional_via.insert((full, pidx));
    }
    tab.enums.extend(inner.enums);
    tab.unsupported.extend(
        inner
            .unsupported
            .into_iter()
            .map(|u| format!("{}.{u}", m.name())),
    );
}

/// Does the unpacked struct type declare a `rand`/`randc` member (at any depth)?
fn struct_has_rand(st: &sv_lang::Type<'_>) -> bool {
    st.fields().any(|f| {
        f.field_rand_mode() != sv_lang::RandMode::None
            || f.declared_type()
                .or_else(|| f.value_type())
                .is_some_and(|t| {
                    let c = t.canonical();
                    c.is_unpacked_struct() && struct_has_rand(&c)
                })
    })
}

/// The values of the members of the enum type `el`.
fn enum_values(el: &sv_lang::Type<'_>) -> Vec<i128> {
    el.canonical()
        .enum_members()
        .filter_map(|em| em.constant_value())
        .filter_map(|cv| {
            let sv = cv.as_integer()?;
            if sv.has_unknown() {
                return None;
            }
            let c = crate::types::svint_bits(sv);
            if c.width > 126 {
                return None;
            }
            let mut v = u128::from(c.value[0]);
            if c.width > 64 {
                v |= u128::from(c.value.get(1).copied().unwrap_or(0)) << 64;
            }
            Some(carcilator_rt::solve::wrap(v as i128, c.width, c.signed))
        })
        .collect()
}

fn dim_len(r: (i32, i32)) -> u32 {
    (r.0 - r.1).unsigned_abs() + 1
}

fn dim_at(r: (i32, i32), p: u32) -> i32 {
    if r.0 >= r.1 {
        r.0 - p as i32
    } else {
        r.0 + p as i32
    }
}

fn fixed_dims<'d>(t: &sv_lang::Type<'d>) -> Option<(Vec<(i32, i32)>, sv_lang::Type<'d>)> {
    let mut dims = Vec::new();
    let mut cur = t.canonical();
    while cur.is_unpacked_array() {
        if cur.is_queue() || cur.is_dynamically_sized_array() || cur.is_associative_array() {
            return None;
        }
        let r = cur.fixed_unpacked_array_range();
        dims.push((r.left, r.right));
        cur = cur.element_type()?.canonical();
    }
    Some((dims, cur))
}

/// `(width, signed)` of an integral type.
fn geom(t: &sv_lang::Type<'_>) -> Option<(u32, bool)> {
    let c = t.canonical();
    (c.is_integral() && !c.is_floating()).then(|| (c.bit_width() as u32, c.is_signed()))
}

/// Is `t` the 64-bit `real` type?
fn is_real(t: &sv_lang::Type<'_>) -> bool {
    let c = t.canonical();
    c.is_floating() && c.to_sv_string() == "real"
}

/// `(width, signed)` of the solver variable for an integral type or `real`. A random real is a
/// fixed-point number: its value times [`REAL_SCALE`], in 64 bits (range about +-5e11, a
/// resolution of 6e-8), because the solver reasons about integers.
fn geom_or_real(t: &sv_lang::Type<'_>) -> Option<(u32, bool)> {
    if is_real(t) {
        Some((64, true))
    } else {
        geom(t)
    }
}

/// Fixed-point scale of a random real (see [`geom_or_real`]).
const REAL_SCALE: f64 = 16_777_216.0;

/// A select between a random property and the member `rand_mode` names (18.8).
enum Sel<'d> {
    Index(Expression<'d>),
    Field(SSym<'d>),
}

/// A random leaf of the elements of an array of structs or class handles.
struct Leaf<'d> {
    key: Vec<SymbolId>,
    steps: Vec<Step<'d>>,
    w: u32,
    signed: bool,
    ekey: SymbolId,
    enums: Option<Vec<i128>>,
}

/// One constraint block of a class chain.
pub(crate) struct BlockRef<'d> {
    pub sym: SSym<'d>,
    /// The `constraint_mode` bit (shared by overriding blocks of the same name).
    pub cm: usize,
}

impl<'x, 'a, 'd, 't> Lower<'x, 'a, 'd, 't> {
    /// The random variables of the class `sym` and its bases.
    pub(crate) fn var_table(&mut self, sym: SSym<'d>) -> VarTab<'d> {
        self.var_table_in(sym, &mut vec![sym.id()], None)
    }

    /// May the object a `rand` handle of class `h` names be solved together with its owner? Only
    /// when no class derived from `h` randomizes anything of its own (the dynamic class of the
    /// object is then known to have the constraints of `h`).
    fn can_flatten(&self, h: SSym<'d>, stack: &[SymbolId]) -> bool {
        if stack.len() > 3 || stack.contains(&h.id()) {
            return false;
        }
        let Some(&cid) = self.cx.classes.id.get(&h.id()) else {
            return false;
        };
        !self.cx.classes.has_rand_descendant(cid)
    }

    /// The non-random array properties the constraints of `sym` (and its bases) iterate with
    /// `foreach` or index inside a `foreach` body (18.5.8): they join the solver as inactive
    /// arrays, so a loop over them runs over their current contents and `q[i]` reads them.
    fn state_foreach_arrays(&self, sym: SSym<'d>) -> HashSet<SymbolId> {
        fn walk<'d>(n: SemNode<'d>, depth: u32, out: &mut HashSet<SymbolId>) {
            let mut depth = depth;
            if let Some(c) = n.as_constraint()
                && c.kind() == CK::Foreach
            {
                if let Some(a) = c.children().first().and_then(|k| k.as_expression())
                    && let Some(s) = match a.kind() {
                        EK::NamedValue => a.referenced_symbol(),
                        // `foreach (sub.arr[i])`: the array of a contained object
                        EK::MemberAccess => a.member_symbol(),
                        _ => None,
                    }
                    && s.kind() == YK::ClassProperty
                {
                    out.insert(s.id());
                }
                depth += 1;
            }
            if depth > 0
                && let Some(e) = n.as_expression()
                && e.kind() == EK::ElementSelect
                && let Some(b) = e.select_value()
                && let Some(s) = match b.kind() {
                    EK::NamedValue => b.referenced_symbol(),
                    EK::MemberAccess => b.member_symbol(),
                    _ => None,
                }
                && s.kind() == YK::ClassProperty
            {
                out.insert(s.id());
            }
            for c in n.children() {
                walk(c, depth, out);
            }
        }
        let mut out = HashSet::new();
        for c in chain(sym) {
            for m in c.members() {
                if m.kind() == YK::ConstraintBlock
                    && let Some(t) = m.constraint_block_constraints()
                {
                    walk(t, 0, &mut out);
                }
            }
        }
        out
    }

    /// `inherited`: the state arrays the constraints above this class iterate (a class solved
    /// with its owner, 18.5.8); `None` for the class being randomized and for the element class
    /// of an array of handles (whose arrays stay out of the solver unless it is the top).
    fn var_table_in(
        &mut self,
        sym: SSym<'d>,
        stack: &mut Vec<SymbolId>,
        inherited: Option<&HashSet<SymbolId>>,
    ) -> VarTab<'d> {
        let mut tab = VarTab::default();
        let state_arrays = match inherited {
            Some(inh) => {
                let mut own = self.state_foreach_arrays(sym);
                own.extend(inh.iter().cloned());
                own
            }
            None if stack.len() <= 1 => self.state_foreach_arrays(sym),
            None => HashSet::new(),
        };
        for c in chain(sym) {
            for m in c.members() {
                if m.kind() != YK::ClassProperty {
                    continue;
                }
                let mut rm = m.class_property_rand_mode();
                let mut optional = false;
                if rm == sv_lang::RandMode::None {
                    // 18.11: `randomize(x)` makes a non-random member random. Such a member is a
                    // variable that stays fixed unless an argument list names it.
                    let named = self.cx.classes.inline_names.contains(m.name());
                    // an array a `foreach` constraint iterates: inactive state in the solver
                    let state_arr = state_arrays.contains(&m.id())
                        && m.variable_lifetime() != sv_lang::VariableLifetime::Static
                        && m.declared_type()
                            .or_else(|| m.value_type())
                            .is_some_and(|t| {
                                let tc = t.canonical();
                                if tc.is_associative_array() {
                                    false
                                } else if tc.is_queue() || tc.is_dynamically_sized_array() {
                                    tc.element_type()
                                        .is_some_and(|el| geom(&el).is_some_and(|(w, _)| w <= MAXW))
                                } else {
                                    fixed_dims(&t).is_some_and(|(d, el)| {
                                        !d.is_empty()
                                            && geom(&el).is_some()
                                            && d.iter()
                                                .map(|x| u64::from(dim_len(*x)))
                                                .product::<u64>()
                                                <= 4096
                                    })
                                }
                            });
                    if state_arr {
                        rm = sv_lang::RandMode::Rand;
                        optional = true;
                    }
                    let simple = m
                        .declared_type()
                        .or_else(|| m.value_type())
                        .is_some_and(|t| {
                            let tc = t.canonical();
                            !tc.is_class()
                                && !tc.is_unpacked_struct()
                                && !tc.is_queue()
                                && !tc.is_dynamically_sized_array()
                                && !tc.is_associative_array()
                        });
                    if !state_arr {
                        if !named
                            || !simple
                            || m.variable_lifetime() == sv_lang::VariableLifetime::Static
                        {
                            continue;
                        }
                        rm = sv_lang::RandMode::Rand;
                        optional = true;
                    }
                }
                let randc = rm == sv_lang::RandMode::RandC;
                let Some(t) = m.declared_type().or_else(|| m.value_type()) else {
                    continue;
                };
                if optional {
                    tab.optional.insert(tab.prop_syms.len());
                }
                if m.variable_lifetime() == sv_lang::VariableLifetime::Static {
                    // a `static rand` scalar or fixed array is one variable shared by every object
                    let tc = t.canonical();
                    if tc.is_class()
                        || tc.is_unpacked_struct()
                        || tc.is_queue()
                        || tc.is_dynamically_sized_array()
                        || tc.is_associative_array()
                    {
                        tab.unsupported.push(format!("{} (static)", m.name()));
                        continue;
                    }
                }
                let pidx = tab.prop_syms.len();
                if t.canonical().is_class() {
                    tab.prop_syms.push(m);
                    let h = t.canonical().as_symbol();
                    if self.can_flatten(h, stack) {
                        stack.push(h.id());
                        let inner = self.var_table_in(h, stack, Some(&state_arrays));
                        stack.pop();
                        merge_nested(&mut tab, m, h, inner);
                    } else {
                        tab.subs.push(m);
                    }
                    continue;
                }
                let tc = t.canonical();
                if tc.is_unpacked_array()
                    && self.add_jagged(
                        &mut tab,
                        m,
                        pidx,
                        &tc,
                        randc,
                        vec![m.id()],
                        Vec::new(),
                        m.id(),
                    )
                {
                    continue;
                }
                if tc.is_unpacked_array() && self.add_elem_array(&mut tab, m, pidx, &t, stack) {
                    continue;
                }
                // an associative array whose elements are arrays: the solver sees its leaves
                let nested = if tc.is_associative_array() {
                    Self::nested_assoc(&tc)
                } else {
                    None
                };
                if (tc.is_queue() || tc.is_dynamically_sized_array() || tc.is_associative_array())
                    && let Some(el) = nested.as_ref().map(|n| n.0).or_else(|| tc.element_type())
                    && let Some((w, signed)) = geom(&el)
                    && w <= MAXW
                {
                    tab.prop_syms.push(m);
                    let k = tab.arrays.len() as u32;
                    let size_var = tab.vars.len() as u32;
                    if el.canonical().is_enum() {
                        let vals = enum_values(&el);
                        tab.enums.insert(m.id(), vals);
                    }
                    tab.vars.push(RVar {
                        prop: m,
                        pidx,
                        path: Vec::new(),
                        w: 32,
                        signed: false,
                        randc: false,
                        size_of: Some(k),
                        via: Vec::new(),
                        fpath: Vec::new(),
                        ekey: m.id(),
                    });
                    tab.arrays.push(RArr {
                        prop: m,
                        pidx,
                        w,
                        signed,
                        size_var,
                        assoc: tc.is_associative_array(),
                        steps: Vec::new(),
                        fixed: false,
                        ekey: m.id(),
                        group: usize::MAX,
                        inner: nested.map(|n| n.1),
                        via: Vec::new(),
                        jag: None,
                        fpath: Vec::new(),
                    });
                    tab.props.insert(
                        vec![m.id()],
                        RProp {
                            col: false,
                            first: size_var,
                            dyn_arr: Some(k),
                            dims: Vec::new(),
                            w,
                            signed,
                        },
                    );
                    continue;
                }
                if tc.is_unpacked_struct() {
                    tab.prop_syms.push(m);
                    self.add_struct(&mut tab, m, pidx, &tc, vec![m.id()], Vec::new());
                    continue;
                }
                let Some((dims, el)) = fixed_dims(&t) else {
                    tab.prop_syms.push(m);
                    tab.unsupported
                        .push(format!("{} ({})", m.name(), t.to_sv_string()));
                    continue;
                };
                let total: u64 = dims.iter().map(|d| u64::from(dim_len(*d))).product();
                let Some((w, signed)) = geom_or_real(&el) else {
                    tab.prop_syms.push(m);
                    tab.unsupported
                        .push(format!("{} ({})", m.name(), t.to_sv_string()));
                    continue;
                };
                if total > 4096 {
                    tab.prop_syms.push(m);
                    tab.unsupported.push(format!("{} (large array)", m.name()));
                    continue;
                }
                tab.prop_syms.push(m);
                if el.canonical().is_enum() {
                    let vals = enum_values(&el);
                    tab.enums.insert(m.id(), vals);
                }
                let first = tab.vars.len() as u32;
                if is_real(&el) {
                    for j in 0..total {
                        tab.reals.insert((first as u64 + j) as usize);
                    }
                }
                for flat in 0..total {
                    let mut path = Vec::new();
                    let mut rest = flat;
                    for d in dims.iter().rev() {
                        let n = u64::from(dim_len(*d));
                        path.push(dim_at(*d, (rest % n) as u32));
                        rest /= n;
                    }
                    path.reverse();
                    tab.vars.push(RVar {
                        prop: m,
                        pidx,
                        path,
                        w,
                        signed,
                        randc,
                        size_of: None,
                        via: Vec::new(),
                        fpath: Vec::new(),
                        ekey: m.id(),
                    });
                }
                tab.props.insert(
                    vec![m.id()],
                    RProp {
                        col: false,
                        first,
                        dyn_arr: None,
                        dims,
                        w,
                        signed,
                    },
                );
            }
        }
        tab
    }

    /// The leaf element type and kind of the arrays inside the associative array type `tc`
    /// (`int a[string][int]`, `int a[string][2]`, `int a[int][$]`), when its elements are
    /// one-dimensional arrays of integral values.
    fn nested_assoc(tc: &sv_lang::Type<'d>) -> Option<(sv_lang::Type<'d>, InnerKind)> {
        let inner = tc.element_type()?.canonical();
        if !inner.is_unpacked_array() {
            return None;
        }
        if inner.is_associative_array() {
            let leaf = inner.element_type()?;
            return geom(&leaf).map(|_| (leaf, InnerKind::Assoc));
        }
        if inner.is_queue() || inner.is_dynamically_sized_array() {
            let leaf = inner.element_type()?;
            return geom(&leaf).map(|_| (leaf, InnerKind::Index));
        }
        let (dims, leaf) = fixed_dims(&inner)?;
        (dims.len() == 1 && dims[0].0 == 0 && dims[0].1 >= 0 && geom(&leaf).is_some())
            .then_some((leaf, InnerKind::Index))
    }

    /// The random leaves of the elements of an array of unpacked structs (`all`: every member is
    /// random, the struct type declares none itself).
    #[allow(clippy::too_many_arguments)]
    fn struct_leaves(
        &mut self,
        tab: &mut VarTab<'d>,
        mname: &str,
        st: &sv_lang::Type<'d>,
        all: bool,
        key: Vec<SymbolId>,
        steps: Vec<Step<'d>>,
        out: &mut Vec<Leaf<'d>>,
    ) {
        tab.structs.insert(key.clone());
        for (i, f) in st.fields().enumerate() {
            let Some(ft) = f.declared_type().or_else(|| f.value_type()) else {
                continue;
            };
            if f.field_rand_mode() == sv_lang::RandMode::None && !all {
                continue;
            }
            let mut k = key.clone();
            k.push(f.id());
            let mut sp = steps.clone();
            sp.push(Step::Field(i as u32));
            let fc = ft.canonical();
            if fc.is_unpacked_struct() {
                let nested_all = !struct_has_rand(&fc);
                self.struct_leaves(tab, mname, &fc, nested_all, k, sp, out);
                continue;
            }
            let leaf =
                match fixed_dims(&ft) {
                    Some((dims, el)) if dims.is_empty() => geom(&el)
                        .filter(|(w, _)| *w <= MAXW)
                        .map(|(w, signed)| Leaf {
                            key: k,
                            steps: sp,
                            w,
                            signed,
                            ekey: f.id(),
                            enums: el.canonical().is_enum().then(|| enum_values(&el)),
                        }),
                    _ => None,
                };
            match leaf {
                Some(l) => out.push(l),
                None => {
                    tab.unsupported
                        .push(format!("{mname}[].{} ({})", f.name(), ft.to_sv_string()))
                }
            }
        }
    }

    /// A two-dimensional array with a dynamic or queue dimension (`int a[][]`, `int a[$][$]`,
    /// `int a[$][3]`, `int a[3][$]`) of integral elements: two solver arrays, the row lengths
    /// and the elements of all the rows in order. Returns false for any other type.
    #[allow(clippy::too_many_arguments)]
    fn add_jagged(
        &mut self,
        tab: &mut VarTab<'d>,
        m: SSym<'d>,
        pidx: usize,
        tc: &sv_lang::Type<'d>,
        randc: bool,
        key: Vec<SymbolId>,
        fpath: Vec<u32>,
        ekey: SymbolId,
    ) -> bool {
        if tc.is_associative_array() || randc {
            return false;
        }
        let outer_dyn = tc.is_queue() || tc.is_dynamically_sized_array();
        let Some(el) = tc.element_type().map(|e| e.canonical()) else {
            return false;
        };
        if !el.is_unpacked_array() || el.is_associative_array() {
            return false;
        }
        let inner_dyn = el.is_queue() || el.is_dynamically_sized_array();
        if !outer_dyn && !inner_dyn {
            return false;
        }
        // a fixed dimension must be zero based and ascending (`[n]`): its positions are indices
        let el_range = |t: &sv_lang::Type<'d>| {
            let r = t.fixed_unpacked_array_range();
            (r.left, r.right)
        };
        let zero_based = |t: &sv_lang::Type<'d>| {
            let r = t.fixed_unpacked_array_range();
            r.left == 0 && r.right >= 0 && (r.right as u32) < 4096
        };
        if (!outer_dyn && !zero_based(tc)) || (!inner_dyn && !zero_based(&el)) {
            return false;
        }
        let Some(leaf) = el.element_type() else {
            return false;
        };
        let Some((w, signed)) = geom(&leaf) else {
            return false;
        };
        if w > MAXW || leaf.canonical().is_unpacked_array() {
            return false;
        }
        tab.prop_syms.push(m);
        if leaf.canonical().is_enum() {
            tab.enums.insert(ekey.clone(), enum_values(&leaf));
        }
        let k_rows = tab.arrays.len() as u32;
        let size_var = tab.vars.len() as u32;
        let size2 = size_var + 1;
        for (k, _) in [(k_rows, ()), (k_rows + 1, ())] {
            tab.vars.push(RVar {
                prop: m,
                pidx,
                path: Vec::new(),
                w: 32,
                signed: false,
                randc: false,
                size_of: Some(k),
                via: Vec::new(),
                fpath: fpath.clone(),
                ekey: ekey.clone(),
            });
        }
        tab.arrays.push(RArr {
            prop: m,
            pidx,
            w: 32,
            signed: false,
            size_var,
            assoc: false,
            steps: Vec::new(),
            fixed: !outer_dyn,
            ekey: ekey.clone(),
            group: usize::MAX,
            inner: None,
            via: Vec::new(),
            jag: Some(JagRole::Rows {
                inner_fixed: (!inner_dyn).then(|| dim_len(el_range(&el))),
            }),
            fpath: fpath.clone(),
        });
        tab.arrays.push(RArr {
            prop: m,
            pidx,
            w,
            signed,
            size_var: size2,
            assoc: false,
            steps: Vec::new(),
            fixed: true,
            ekey: ekey.clone(),
            group: usize::MAX,
            inner: None,
            via: Vec::new(),
            jag: Some(JagRole::Elems { rows: k_rows }),
            fpath: fpath.clone(),
        });
        tab.props.insert(
            key,
            RProp {
                col: false,
                first: size_var,
                dyn_arr: Some(k_rows),
                dims: Vec::new(),
                w,
                signed,
            },
        );
        true
    }

    /// An array (fixed-size, dynamic or queue) of unpacked structs or class handles: every random
    /// leaf of the elements is a solver array of its own (a "column"), all with the size of the
    /// array, so `a[i].f` is `Elem(column, i)`. Returns false when the element type is neither.
    fn add_elem_array(
        &mut self,
        tab: &mut VarTab<'d>,
        m: SSym<'d>,
        pidx: usize,
        t: &sv_lang::Type<'d>,
        stack: &mut Vec<SymbolId>,
    ) -> bool {
        let tc = t.canonical();
        let assoc = tc.is_associative_array();
        let queue = tc.is_queue();
        let (el, fixed) = if queue || tc.is_dynamically_sized_array() || assoc {
            let Some(el) = tc.element_type() else {
                return false;
            };
            // an associative array keeps its keys: its size is never random
            (el.canonical(), assoc)
        } else {
            match fixed_dims(t) {
                Some((dims, el)) if dims.len() == 1 => {
                    if dim_len(dims[0]) > 4096 {
                        return false;
                    }
                    (el.canonical(), true)
                }
                _ => return false,
            }
        };
        let is_class = el.is_class();
        if !is_class && !el.is_unpacked_struct() {
            return false;
        }
        tab.prop_syms.push(m);
        let mname = m.name().to_string();
        let mut leaves: Vec<Leaf<'d>> = Vec::new();
        let mut cls = None;
        if is_class {
            let h = el.as_symbol();
            if !self.can_flatten(h, stack) {
                tab.unsupported.push(format!(
                    "{mname} (array of handles of a class that is derived from)"
                ));
                return true;
            }
            stack.push(h.id());
            let inner = self.var_table_in(h, stack, None);
            stack.pop();
            cls = Some(h);
            for (i, v) in inner.vars.iter().enumerate() {
                if v.size_of.is_some() || !v.path.is_empty() || inner.reals.contains(&i) {
                    continue;
                }
                let Some(ik) = inner
                    .props
                    .iter()
                    .filter(|(_, p)| {
                        p.first == i as u32 && p.dyn_arr.is_none() && p.dims.is_empty()
                    })
                    .map(|(k, _)| k)
                    .next()
                else {
                    continue;
                };
                let mut key = vec![m.id()];
                key.extend(ik.iter().cloned());
                // a member of an object the element holds by a `rand` handle: through the handles
                let mut steps: Vec<Step<'d>> = v.via.iter().map(|h| Step::Prop(*h)).collect();
                steps.push(Step::Prop(v.prop));
                steps.extend(v.fpath.iter().map(|f| Step::Field(*f)));
                leaves.push(Leaf {
                    key,
                    steps,
                    w: v.w,
                    signed: v.signed,
                    ekey: v.ekey.clone(),
                    enums: inner.enums.get(&v.ekey).cloned(),
                });
            }
            for k in inner.structs.iter().chain(inner.handles.keys()) {
                let mut full = vec![m.id()];
                full.extend(k.iter().cloned());
                tab.structs.insert(full);
            }
            // the constraints of an object the element holds by a handle are not applied
            let nested_constrained = inner
                .nested
                .iter()
                .any(|n| !self.class_blocks(n.class).0.is_empty());
            if !inner.arrays.is_empty()
                || nested_constrained
                || !inner.subs.is_empty()
                || !inner.unsupported.is_empty()
            {
                tab.unsupported.push(format!(
                    "{mname}[] (members of the element class that are arrays or handles)"
                ));
            }
        } else {
            let all = !struct_has_rand(&el);
            self.struct_leaves(tab, &mname, &el, all, vec![m.id()], Vec::new(), &mut leaves);
        }
        if leaves.is_empty() {
            return true;
        }
        let gidx = tab.groups.len();
        let size_var = tab.vars.len() as u32;
        let k0 = tab.arrays.len() as u32;
        tab.vars.push(RVar {
            prop: m,
            pidx,
            path: Vec::new(),
            w: 32,
            signed: false,
            randc: false,
            size_of: Some(k0),
            via: Vec::new(),
            fpath: Vec::new(),
            ekey: m.id(),
        });
        let mut cols = Vec::new();
        for (j, leaf) in leaves.iter().enumerate() {
            let k = k0 + j as u32;
            cols.push(k);
            if let Some(v) = &leaf.enums {
                tab.enums.insert(leaf.ekey.clone(), v.clone());
            }
            tab.arrays.push(RArr {
                prop: m,
                pidx,
                w: leaf.w,
                signed: leaf.signed,
                size_var,
                assoc,
                steps: leaf.steps.clone(),
                fixed,
                ekey: leaf.ekey.clone(),
                group: gidx,
                inner: None,
                via: Vec::new(),
                jag: None,
                fpath: Vec::new(),
            });
            tab.props.insert(
                leaf.key.clone(),
                RProp {
                    col: true,
                    first: size_var,
                    dyn_arr: Some(k),
                    dims: Vec::new(),
                    w: leaf.w,
                    signed: leaf.signed,
                },
            );
        }
        tab.props.insert(
            vec![m.id()],
            RProp {
                col: false,
                first: size_var,
                dyn_arr: Some(k0),
                dims: Vec::new(),
                w: leaves[0].w,
                signed: leaves[0].signed,
            },
        );
        tab.elems.insert(vec![m.id()]);
        tab.groups.push(RGroup {
            prop: m,
            cols,
            fixed,
            queue,
            assoc,
            cls,
        });
        true
    }

    /// A member `f` of an unpacked struct property that is a dynamic array, queue or associative
    /// array of integral values (or a two-dimensional one, see [`Self::add_jagged`]): solver
    /// arrays like those of a property, reached through the members `fpath`.
    #[allow(clippy::too_many_arguments)]
    fn add_member_array(
        &mut self,
        tab: &mut VarTab<'d>,
        m: SSym<'d>,
        pidx: usize,
        f: SSym<'d>,
        fc: &sv_lang::Type<'d>,
        randc: bool,
        key: Vec<SymbolId>,
        fpath: Vec<u32>,
    ) -> bool {
        if self.add_jagged(tab, m, pidx, fc, randc, key.clone(), fpath.clone(), f.id()) {
            return true;
        }
        let Some(el) = fc.element_type() else {
            return false;
        };
        let Some((w, signed)) = geom(&el) else {
            return false;
        };
        if w > MAXW || randc || el.canonical().is_unpacked_array() {
            return false;
        }
        if !(fc.is_queue() || fc.is_dynamically_sized_array() || fc.is_associative_array()) {
            return false;
        }
        if el.canonical().is_enum() {
            tab.enums.insert(f.id(), enum_values(&el));
        }
        let k = tab.arrays.len() as u32;
        let size_var = tab.vars.len() as u32;
        tab.vars.push(RVar {
            prop: m,
            pidx,
            path: Vec::new(),
            w: 32,
            signed: false,
            randc: false,
            size_of: Some(k),
            via: Vec::new(),
            fpath: fpath.clone(),
            ekey: f.id(),
        });
        tab.arrays.push(RArr {
            prop: m,
            pidx,
            w,
            signed,
            size_var,
            assoc: fc.is_associative_array(),
            steps: Vec::new(),
            fixed: false,
            ekey: f.id(),
            group: usize::MAX,
            inner: None,
            via: Vec::new(),
            jag: None,
            fpath,
        });
        tab.props.insert(
            key,
            RProp {
                col: false,
                first: size_var,
                dyn_arr: Some(k),
                dims: Vec::new(),
                w,
                signed,
            },
        );
        true
    }

    /// The random members of the unpacked struct `st` (the value of property `m`, reached by the
    /// members `fpath`) as variables. A member is random only when it is declared `rand`/`randc`
    /// (18.4: "all of that structure's random members are solved concurrently"); a `rand`
    /// structure none of whose members is declared random is left untouched.
    fn add_struct(
        &mut self,
        tab: &mut VarTab<'d>,
        m: SSym<'d>,
        pidx: usize,
        st: &sv_lang::Type<'d>,
        key: Vec<SymbolId>,
        fpath: Vec<u32>,
    ) {
        tab.structs.insert(key.clone());
        for (i, f) in st.fields().enumerate() {
            let rm = f.field_rand_mode();
            let Some(ft) = f.declared_type().or_else(|| f.value_type()) else {
                continue;
            };
            // a member without `rand` is random only through a structure type that declares a
            // random member itself (18.4: "by having a rand or randc modifier in the declaration
            // of its type")
            if rm == sv_lang::RandMode::None {
                let c = ft.canonical();
                if !(c.is_unpacked_struct() && struct_has_rand(&c)) {
                    continue;
                }
            }
            let randc = rm == sv_lang::RandMode::RandC;
            let mut k = key.clone();
            k.push(f.id());
            let mut fp = fpath.clone();
            fp.push(i as u32);
            let fc = ft.canonical();
            if fc.is_unpacked_struct() {
                self.add_struct(tab, m, pidx, &fc, k, fp);
                continue;
            }
            let Some((dims, el)) = fixed_dims(&ft) else {
                // a dynamic array, queue or associative array member
                if fc.is_unpacked_array()
                    && self.add_member_array(tab, m, pidx, f, &fc, randc, k.clone(), fp.clone())
                {
                    continue;
                }
                tab.unsupported
                    .push(format!("{}.{} ({})", m.name(), f.name(), ft.to_sv_string()));
                continue;
            };
            let total: u64 = dims.iter().map(|d| u64::from(dim_len(*d))).product();
            let Some((w, signed)) = geom(&el) else {
                tab.unsupported
                    .push(format!("{}.{} ({})", m.name(), f.name(), ft.to_sv_string()));
                continue;
            };
            if total > 4096 {
                tab.unsupported
                    .push(format!("{}.{} (large)", m.name(), f.name()));
                continue;
            }
            if el.canonical().is_enum() {
                tab.enums.insert(f.id(), enum_values(&el));
            }
            let first = tab.vars.len() as u32;
            for flat in 0..total {
                let mut path = Vec::new();
                let mut rest = flat;
                for d in dims.iter().rev() {
                    let n = u64::from(dim_len(*d));
                    path.push(dim_at(*d, (rest % n) as u32));
                    rest /= n;
                }
                path.reverse();
                tab.vars.push(RVar {
                    prop: m,
                    pidx,
                    path,
                    w,
                    signed,
                    randc,
                    size_of: None,
                    via: Vec::new(),
                    fpath: fp.clone(),
                    ekey: f.id(),
                });
            }
            tab.props.insert(
                k,
                RProp {
                    col: false,
                    first,
                    dyn_arr: None,
                    dims,
                    w,
                    signed,
                },
            );
        }
    }

    /// The constraint blocks of the class `sym`, base first; a derived block of the same name
    /// replaces the base's (18.5.2).
    pub(crate) fn class_blocks(&self, sym: SSym<'d>) -> (Vec<BlockRef<'d>>, Vec<String>) {
        let mut out: Vec<Option<BlockRef<'d>>> = Vec::new();
        let mut names: Vec<String> = Vec::new();
        for c in chain(sym) {
            for m in c.members() {
                if m.kind() != YK::ConstraintBlock {
                    continue;
                }
                if m.constraint_block_flags()
                    .contains(sv_lang::ConstraintBlockFlags::PURE)
                {
                    continue;
                }
                let name = m.name().to_string();
                let cm = match names.iter().position(|n| *n == name) {
                    Some(i) => {
                        for o in out.iter_mut() {
                            if o.as_ref().is_some_and(|b| b.cm == i) {
                                *o = None;
                            }
                        }
                        i
                    }
                    None => {
                        names.push(name);
                        names.len() - 1
                    }
                };
                out.push(Some(BlockRef { sym: m, cm }));
            }
        }
        (out.into_iter().flatten().collect(), names)
    }

    /// `file:line: Unsatisfied constraint: 'text'` for a constraint block symbol.
    fn block_label(&self, blk: SSym<'d>, tree: Option<SemNode<'d>>) -> Option<String> {
        let text = self
            .cx
            .design
            .syntax_trees()
            .iter()
            .find_map(|t| blk.syntax(t).map(|n| n.text()))?;
        let text = collapse_ws(&strip_comments(&text));
        // the line of the first constraint expression stands for the block's line
        fn first_expr<'d>(n: SemNode<'d>) -> Option<Expression<'d>> {
            if let Some(e) = n.as_expression() {
                return Some(e);
            }
            n.children().into_iter().find_map(first_expr)
        }
        let sp = first_expr(tree?)?.source_range();
        let l = self.cx.design.session().resolve_location(sp.start)?;
        Some(format!(
            "{}:{}: Unsatisfied constraint: '{}'",
            carc_front::compile::display_name(&l.file),
            l.line,
            text
        ))
    }

    /// The label of an inline `with {...}` block: the source line of the call.
    fn line_label(&self, sp: SourceSpan) -> Option<String> {
        let l = self.cx.design.session().resolve_location(sp.start)?;
        let src = std::fs::read_to_string(&l.file).ok()?;
        let line = src.lines().nth(l.line.checked_sub(1)?)?;
        Some(format!(
            "{}:{}: Unsatisfied constraint: '{}'",
            carc_front::compile::display_name(&l.file),
            l.line,
            collapse_ws(line)
        ))
    }

    fn con_text(&self, c: Constraint<'d>) -> String {
        self.cx
            .design
            .syntax_trees()
            .iter()
            .find_map(|t| c.syntax(t).map(|n| n.text()))
            .map(|t| strip_comments(&t))
            .unwrap_or_default()
    }
}

/// The identifiers in the argument lists of every `randomize(...)` call of the design (a
/// superset: also `std::randomize` and calls in comments are harmless extras).
pub(crate) fn inline_arg_names(design: &sv_lang::Design) -> HashSet<String> {
    let mut out = HashSet::new();
    for t in design.syntax_trees() {
        let text = strip_comments(&t.text());
        let b = text.as_bytes();
        let mut from = 0;
        while let Some(i) = text[from..].find("randomize") {
            let mut k = from + i + "randomize".len();
            from = k;
            while k < b.len() && b[k].is_ascii_whitespace() {
                k += 1;
            }
            if k >= b.len() || b[k] != b'(' {
                continue;
            }
            let (mut depth, mut j) = (0i32, k);
            while j < b.len() {
                match b[j] {
                    b'(' => depth += 1,
                    b')' => {
                        depth -= 1;
                        if depth == 0 {
                            break;
                        }
                    }
                    _ => {}
                }
                j += 1;
            }
            for w in text[k + 1..j.min(b.len())]
                .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                .filter(|w| !w.is_empty() && !w.as_bytes()[0].is_ascii_digit())
            {
                if w != "null" {
                    out.insert(w.to_string());
                }
            }
        }
    }
    out
}

fn collapse_ws(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// `src` without comments, trimmed.
fn strip_comments(src: &str) -> String {
    let mut out = String::new();
    let mut rest = src;
    while !rest.is_empty() {
        if let Some(r) = rest.strip_prefix("//") {
            rest = r.find('\n').map_or("", |i| &r[i..]);
        } else if let Some(r) = rest.strip_prefix("/*") {
            rest = r.find("*/").map_or("", |i| &r[i + 2..]);
        } else {
            let c = rest.chars().next().unwrap_or_default();
            out.push(c);
            rest = &rest[c.len_utf8()..];
        }
    }
    out.trim().to_string()
}

/// The program being built, with the CIR values of its state arguments.
pub(crate) struct Pb<'d> {
    pub prog: Prog,
    pub args: Vec<ValueId>,
    pub tab: VarTab<'d>,
    /// Constant values of `foreach` loop variables being expanded.
    pub loops: HashMap<SymbolId, i128>,
    /// The program has an untranslatable construct (already reported).
    pub bad: bool,
    /// The solver variables of a `std::randomize` call: variable symbol to solver variable.
    pub locals: HashMap<Vec<SymbolId>, (u32, u32, bool)>,
    /// A construct the solver cannot take drops its block (with a run-time warning) instead of
    /// failing the build: used for the constraints of a class, which nothing may call.
    pub degrade: bool,
    pub msgs: Vec<String>,
    /// Loop variables of `foreach` over dynamic arrays: symbol to solver slot.
    pub loop_slots: HashMap<SymbolId, u32>,
    pub next_slot: u32,
    /// Loop variables of `foreach` over an associative array: they are keys, which the solver
    /// does not model (only `a[i]` is supported).
    pub assoc_syms: HashSet<SymbolId>,
    /// The solver array a key loop variable iterates (see `assoc_syms`), and the arrays made
    /// for the keys of an associative array (array number to key array number).
    pub assoc_arr: HashMap<SymbolId, u32>,
    pub key_arrs: HashMap<u32, u32>,
    /// The iterator variable of an array reduction `with (...)`: symbol to (array, slot).
    pub items: HashMap<SymbolId, (u32, u32)>,
    /// The iterator of a reduction over a fixed-size array being unrolled: symbol to
    /// (the element's variable, its position).
    pub fitems: HashMap<SymbolId, (u32, i128)>,
    /// The variable the receiver of `recv.randomize() with {...}` names: slang binds `this.x`
    /// in the block as `recv.x`.
    pub recv_sym: Option<SymbolId>,
    /// The receiver when it is a member select (`a.b.randomize() with { a.b.x < 3 }`).
    pub recv_expr: Option<Expression<'d>>,
    /// The handle chain of the nested object whose constraints are being translated.
    pub prefix: Vec<SymbolId>,
    /// `std::randomize` arguments that are expressions (`obj.x`, `a[i]`): the expression and
    /// the variable it stands for.
    pub exprs: Vec<(Expression<'d>, (u32, u32, bool))>,
    /// Calls of user functions with a random argument may be deferred (18.5.12): see `calls`.
    pub defer_ok: bool,
    /// The deferred calls: the call expression and the argument slot that holds its value in
    /// the second solve.
    pub calls: Vec<(Expression<'d>, u32, Option<usize>)>,
    /// The nested object (index into the program's nested objects) whose constraints are being
    /// translated: a deferred call in them runs with that object as `this`.
    pub cur_nested: Option<usize>,
    /// The variables named in the arguments of a deferred call: they are solved first.
    pub frozen: Vec<u32>,
    /// The argument that is 0 in the first solve and 1 in the second.
    pub phase_arg: Option<u32>,
    /// The loop slot of the element whose class's constraints are being translated (an array of
    /// class handles): a member of the element is the column's value at that position.
    pub cur_elem: Option<u32>,
}

impl<'d> Pb<'d> {
    pub(crate) fn new(tab: VarTab<'d>) -> Self {
        Pb {
            prog: Prog::default(),
            args: Vec::new(),
            tab,
            loops: HashMap::new(),
            bad: false,
            locals: HashMap::new(),
            degrade: false,
            msgs: Vec::new(),
            loop_slots: HashMap::new(),
            next_slot: 0,
            assoc_syms: HashSet::new(),
            assoc_arr: HashMap::new(),
            key_arrs: HashMap::new(),
            items: HashMap::new(),
            fitems: HashMap::new(),
            recv_sym: None,
            recv_expr: None,
            prefix: Vec::new(),
            exprs: Vec::new(),
            defer_ok: false,
            calls: Vec::new(),
            cur_nested: None,
            frozen: Vec::new(),
            phase_arg: None,
            cur_elem: None,
        }
    }
}

/// Do two expressions denote the same object (same members, same indices)?
fn expr_same(a: Expression<'_>, b: Expression<'_>) -> bool {
    if a.kind() != b.kind() {
        return false;
    }
    match a.kind() {
        EK::NamedValue => {
            a.referenced_symbol().map(|s| s.id()) == b.referenced_symbol().map(|s| s.id())
        }
        EK::MemberAccess => {
            let ba = a.operands().first().copied().or_else(|| a.operand());
            let bb = b.operands().first().copied().or_else(|| b.operand());
            a.member_symbol().map(|s| s.id()) == b.member_symbol().map(|s| s.id())
                && matches!((ba, bb), (Some(x), Some(y)) if expr_same(x, y))
        }
        EK::ElementSelect => {
            matches!((a.select_value(), b.select_value()), (Some(x), Some(y)) if expr_same(x, y))
                && matches!((a.selector(), b.selector()), (Some(x), Some(y)) if expr_same(x, y))
        }
        EK::Conversion => matches!(
            (a.conversion_operand(), b.conversion_operand()),
            (Some(x), Some(y)) if expr_same(x, y)
        ),
        _ => match (const_of(a), const_of(b)) {
            (Some(x), Some(y)) => x == y,
            _ => false,
        },
    }
}

/// The solver variables a node reads.
fn node_vars(n: &Node, out: &mut Vec<u32>) {
    match &n.k {
        K::Var(v) => out.push(*v),
        K::Un(_, a) | K::Cast(a) | K::Fun(_, a) => node_vars(a, out),
        K::Bin(_, a, b) | K::Sel(a, b) => {
            node_vars(a, out);
            node_vars(b, out);
        }
        K::Cond(c, a, b) => {
            node_vars(c, out);
            node_vars(a, out);
            node_vars(b, out);
        }
        K::Cat(v) => v.iter().for_each(|x| node_vars(x, out)),
        K::Rep(_, a) => node_vars(a, out),
        K::Elem(_, i) => node_vars(i, out),
        _ => {}
    }
}

fn const_of(e: Expression<'_>) -> Option<i128> {
    let cv = e.constant_value()?;
    let sv = cv.as_integer()?;
    if sv.has_unknown() {
        return None;
    }
    let c = crate::types::svint_bits(sv);
    if c.width > 126 {
        return None;
    }
    let mut v = u128::from(c.value[0]);
    if c.width > 64 {
        v |= u128::from(c.value.get(1).copied().unwrap_or(0)) << 64;
    }
    Some(carcilator_rt::solve::wrap(v as i128, c.width, c.signed))
}

impl<'x, 'a, 'd, 't> Lower<'x, 'a, 'd, 't> {
    fn rbad(&mut self, pb: &mut Pb<'d>, sp: SourceSpan, what: &str) -> Option<Node> {
        pb.bad = true;
        if pb.degrade {
            pb.msgs.push(what.to_string());
        } else {
            self.unsup(sp, &format!("randomize: {what}"));
        }
        None
    }

    /// Report a construct the solver cannot take (see [`Pb::degrade`]).
    fn rnote(&mut self, pb: &mut Pb<'d>, sp: SourceSpan, what: &str) {
        pb.bad = true;
        if pb.degrade {
            pb.msgs.push(what.to_string());
        } else {
            self.unsup(sp, &format!("randomize: {what}"));
        }
    }

    /// A state value (no random variable in it) as a solver argument.
    fn state_arg(&mut self, pb: &mut Pb<'d>, v: ValueId, w: u32, s: bool) -> Node {
        let t = self.b.types().bits(w, s, false);
        let v = self.convert(v, t);
        pb.prog.args.push((w, s));
        pb.args.push(v);
        Node::new(w, s, K::Arg((pb.args.len() - 1) as u32))
    }

    /// Is `e` (or anything below it) a random variable of the program?
    fn mentions_rand(&self, pb: &Pb<'d>, e: Expression<'d>) -> bool {
        if self.rand_ref(pb, e).is_some() || self.expr_target(pb, e).is_some() {
            return true;
        }
        if e.kind() == EK::NamedValue
            && let Some(s) = e.referenced_symbol()
            && pb.loops.contains_key(&s.id())
        {
            return false;
        }
        if e.kind() == EK::Call
            && e.call_subroutine_name().as_deref() == Some("index")
            && let Some(b) = e.operands().first().copied()
            && b.kind() == EK::NamedValue
            && let Some(s) = b.referenced_symbol()
            && (pb.items.contains_key(&s.id()) || pb.fitems.contains_key(&s.id()))
        {
            return true;
        }
        if e.kind() == EK::NamedValue
            && let Some(s) = e.referenced_symbol()
            && (pb.loop_slots.contains_key(&s.id())
                || pb.items.contains_key(&s.id())
                || pb.fitems.contains_key(&s.id()))
        {
            return true;
        }
        e.as_sem_node()
            .children()
            .into_iter()
            .filter_map(|c| c.as_expression())
            .any(|c| self.mentions_rand(pb, c))
    }

    /// The variable of a `std::randomize` argument expression that `e` repeats.
    fn expr_target(&self, pb: &Pb<'d>, e: Expression<'d>) -> Option<(u32, u32, bool)> {
        if pb.exprs.is_empty() || !matches!(e.kind(), EK::MemberAccess | EK::ElementSelect) {
            return None;
        }
        pb.exprs
            .iter()
            .find(|(x, _)| expr_same(*x, e))
            .map(|(_, v)| *v)
    }

    /// Does `e` name a loop variable of a `foreach` being unrolled (its value is known here, but
    /// CIR cannot evaluate it)?
    fn mentions_loop(&self, pb: &Pb<'d>, e: Expression<'d>) -> bool {
        if pb.loops.is_empty() {
            return false;
        }
        if e.kind() == EK::NamedValue
            && let Some(s) = e.referenced_symbol()
        {
            return pb.loops.contains_key(&s.id());
        }
        e.as_sem_node()
            .children()
            .into_iter()
            .filter_map(|c| c.as_expression())
            .any(|c| self.mentions_loop(pb, c))
    }

    /// `Some((property id or local id, element position))` when `e` names a random variable.
    fn rand_ref(&self, pb: &Pb<'d>, e: Expression<'d>) -> Option<Vec<SymbolId>> {
        match e.kind() {
            EK::NamedValue => {
                let s = e.referenced_symbol()?;
                if pb.locals.contains_key(&vec![s.id()]) {
                    return Some(vec![s.id()]);
                }
                // `local::name` of an inline constraint is the caller's, never a random member; and
                // no bare name of a `with ()` block is the object's
                if self.rand_recv.is_some()
                    && (self.rand_empty_with || self.span_is_local_qualified(e.source_range()))
                {
                    return None;
                }
                let mut k = pb.prefix.clone();
                k.push(s.id());
                pb.tab.props.contains_key(&k).then_some(k)
            }
            EK::MemberAccess => {
                let base = e.operands().first().copied().or_else(|| e.operand())?;
                let f = e.member_symbol()?;
                let is_this = (base.kind() == EK::NamedValue
                    && base.referenced_symbol().is_some_and(|s| {
                        s.name() == "this" || pb.recv_sym.as_ref().is_some_and(|r| *r == s.id())
                    }))
                    || pb.recv_expr.is_some_and(|r| expr_same(r, base));
                let mut k = if is_this {
                    pb.prefix.clone()
                } else {
                    // a member of an object reached through `rand` handles (18.5.8)
                    self.handle_key(pb, base)?
                };
                k.push(f.id());
                pb.tab.props.contains_key(&k).then_some(k)
            }
            _ => None,
        }
    }

    /// The key of the `rand` class handle (solved with this object) that `e` names.
    fn handle_key(&self, pb: &Pb<'d>, e: Expression<'d>) -> Option<Vec<SymbolId>> {
        let mut e = e;
        while e.kind() == EK::Conversion {
            e = e.conversion_operand()?;
        }
        let mut k = match e.kind() {
            // `items[i]`: an element of an array of structs or handles
            EK::ElementSelect => {
                let k = self.rand_ref(pb, e.select_value()?)?;
                return pb.tab.elems.contains(&k).then_some(k);
            }
            EK::NamedValue => {
                let s = e.referenced_symbol()?;
                let mut k = pb.prefix.clone();
                k.push(s.id());
                k
            }
            EK::MemberAccess => {
                let base = e.operands().first().copied().or_else(|| e.operand())?;
                let f = e.member_symbol()?;
                let is_this = (base.kind() == EK::NamedValue
                    && base.referenced_symbol().is_some_and(|s| {
                        s.name() == "this" || pb.recv_sym.as_ref().is_some_and(|r| *r == s.id())
                    }))
                    || pb.recv_expr.is_some_and(|r| expr_same(r, base));
                let mut k = if is_this {
                    pb.prefix.clone()
                } else {
                    self.handle_key(pb, base)?
                };
                k.push(f.id());
                k
            }
            _ => return None,
        };
        (pb.tab.handles.contains_key(&k) || pb.tab.structs.contains(&k))
            .then(|| std::mem::take(&mut k))
    }

    /// The solver variable an expression denotes (a scalar, or an element with constant or
    /// loop-variable indices).
    fn var_of_expr(&mut self, pb: &mut Pb<'d>, e: Expression<'d>) -> Option<(u32, u32, bool)> {
        if let Some(t) = self.expr_target(pb, e) {
            return Some(t);
        }
        if let Some(id) = self.rand_ref(pb, e) {
            if let Some(&(v, w, s)) = pb.locals.get(&id) {
                return Some((v, w, s));
            }
            let p = &pb.tab.props[&id];
            if p.dims.is_empty() && p.dyn_arr.is_none() {
                return Some((p.first, p.w, p.signed));
            }
            return None;
        }
        if e.kind() == EK::ElementSelect {
            // arr[i][j] with constant (or loop-variable) indices
            let mut idx: Vec<Expression<'d>> = Vec::new();
            let mut cur = e;
            while cur.kind() == EK::ElementSelect {
                idx.push(cur.selector()?);
                cur = cur.select_value()?;
            }
            idx.reverse();
            let id = self.rand_ref(pb, cur)?;
            let (first, dims, w, s) = {
                let p = pb.tab.props.get(&id)?;
                (p.first, p.dims.clone(), p.w, p.signed)
            };
            if idx.len() != dims.len() {
                return None;
            }
            let mut flat = 0u64;
            for (i, d) in idx.iter().zip(&dims) {
                let v = self.index_const(pb, *i)?;
                let (lo, hi) = (d.0.min(d.1), d.0.max(d.1));
                if v < i128::from(lo) || v > i128::from(hi) {
                    return None;
                }
                let p = (i128::from(d.0) - v).unsigned_abs() as u64;
                let p = if d.0 >= d.1 {
                    p
                } else {
                    (v - i128::from(d.0)) as u64
                };
                flat = flat * u64::from(dim_len(*d)) + p;
            }
            return Some((first + flat as u32, w, s));
        }
        None
    }

    fn index_const(&self, pb: &Pb<'d>, e: Expression<'d>) -> Option<i128> {
        if let Some(v) = const_of(e) {
            return Some(v);
        }
        let mut cur = e;
        while cur.kind() == EK::Conversion {
            cur = cur.conversion_operand()?;
        }
        if cur.kind() == EK::NamedValue
            && let Some(s) = cur.referenced_symbol()
        {
            return pb.loops.get(&s.id()).copied();
        }
        None
    }

    /// Translate `e` into a solver expression.
    pub(crate) fn rtr(&mut self, pb: &mut Pb<'d>, e: Expression<'d>) -> Option<Node> {
        let sp = e.source_range();
        let t = e.expr_type()?;
        if is_real(&t) {
            return self.rtr_real(pb, e);
        }
        let Some((w, s)) = geom(&t) else {
            return self.rbad(pb, sp, "operand of a non-integral type");
        };
        // a foreach loop variable
        if e.kind() == EK::NamedValue
            && let Some(sym) = e.referenced_symbol()
            && let Some(&v) = pb.loops.get(&sym.id())
        {
            return Some(Node::konst(w, s, v));
        }
        if e.kind() == EK::NamedValue
            && let Some(sym) = e.referenced_symbol()
        {
            if pb.assoc_syms.contains(&sym.id()) {
                // the key as a value: the keys of the array in key order, as a constant array
                let (Some(&k), Some(&slot)) =
                    (pb.assoc_arr.get(&sym.id()), pb.loop_slots.get(&sym.id()))
                else {
                    return self.rbad(pb, sp, "key of an associative array used as a value");
                };
                let kk = self.key_array(pb, k)?;
                let (kw, ks) = {
                    let a = &pb.tab.arrays[kk as usize];
                    (a.w, a.signed)
                };
                let elem = Node::new(
                    kw,
                    ks,
                    K::Elem(kk, Box::new(Node::new(32, true, K::Loop(slot)))),
                );
                if (kw, ks) == (w, s) {
                    return Some(elem);
                }
                return Some(Node::new(w, s, K::Cast(Box::new(elem))));
            }
            if let Some(&slot) = pb.loop_slots.get(&sym.id()) {
                return Some(Node::new(w, s, K::Loop(slot)));
            }
            if let Some(&(v, _)) = pb.fitems.get(&sym.id()) {
                return Some(Node::new(w, s, K::Var(v)));
            }
            if let Some(&(arr, slot)) = pb.items.get(&sym.id()) {
                let idx = Node::new(32, true, K::Loop(slot));
                return Some(Node::new(w, s, K::Elem(arr, Box::new(idx))));
            }
        }
        if !self.mentions_rand(pb, e) && !self.mentions_loop(pb, e) {
            if pb.cur_elem.is_some() && Self::names_member(e) {
                // a state member of the element object differs from element to element
                return self.rbad(pb, sp, "state member of an element object");
            }
            // (a constant wider than the solver's integers goes through an argument, which the
            // run-time resolves into a limb constant)
            if w <= MAXW
                && let Some(c) = const_of(e)
            {
                return Some(Node::konst(w, s, c));
            }
            let v = self.expr(e);
            return Some(self.state_arg(pb, v, w, s));
        }
        if let Some(n) = self.elem_node(pb, e) {
            return Some(n);
        }
        if let Some((v, vw, vs)) = self.var_of_expr(pb, e) {
            return Some(Node::new(vw, vs, K::Var(v)));
        }
        match e.kind() {
            EK::Conversion => {
                let op = e.conversion_operand()?;
                let inner = self.rtr(pb, op)?;
                if inner.w == w && inner.s == s {
                    return Some(inner);
                }
                Some(Node::new(w, s, K::Cast(Box::new(inner))))
            }
            EK::UnaryOp => {
                let a = self.rtr(pb, e.operand()?)?;
                let op = match e.unary_op()? {
                    UnaryOp::Plus => return Some(a),
                    UnaryOp::Minus => Un::Neg,
                    UnaryOp::BitwiseNot => Un::BNot,
                    UnaryOp::LogicalNot => Un::LNot,
                    UnaryOp::BitwiseAnd => Un::RAnd,
                    UnaryOp::BitwiseOr => Un::ROr,
                    UnaryOp::BitwiseXor => Un::RXor,
                    UnaryOp::BitwiseNand => Un::RNand,
                    UnaryOp::BitwiseNor => Un::RNor,
                    UnaryOp::BitwiseXnor => Un::RXnor,
                    _ => return self.rbad(pb, sp, "operator on a random variable"),
                };
                Some(Node::new(w, s, K::Un(op, Box::new(a))))
            }
            EK::BinaryOp => {
                let (l, r) = (e.left()?, e.right()?);
                let a = self.rtr(pb, l)?;
                let b = self.rtr(pb, r)?;
                let op = match e.binary_op()? {
                    BinaryOp::Add => Bin::Add,
                    BinaryOp::Subtract => Bin::Sub,
                    BinaryOp::Multiply => Bin::Mul,
                    BinaryOp::Divide => Bin::Div,
                    BinaryOp::Mod => Bin::Mod,
                    BinaryOp::BinaryAnd => Bin::And,
                    BinaryOp::BinaryOr => Bin::Or,
                    BinaryOp::BinaryXor => Bin::Xor,
                    BinaryOp::BinaryXnor => Bin::Xnor,
                    BinaryOp::Equality | BinaryOp::CaseEquality | BinaryOp::WildcardEquality => {
                        Bin::Eq
                    }
                    BinaryOp::Inequality
                    | BinaryOp::CaseInequality
                    | BinaryOp::WildcardInequality => Bin::Ne,
                    BinaryOp::LessThan => Bin::Lt,
                    BinaryOp::LessThanEqual => Bin::Le,
                    BinaryOp::GreaterThan => Bin::Gt,
                    BinaryOp::GreaterThanEqual => Bin::Ge,
                    BinaryOp::LogicalAnd => Bin::LAnd,
                    BinaryOp::LogicalOr => Bin::LOr,
                    BinaryOp::LogicalImplication => Bin::Impl,
                    BinaryOp::LogicalEquivalence => Bin::Equiv,
                    BinaryOp::LogicalShiftLeft | BinaryOp::ArithmeticShiftLeft => Bin::Shl,
                    BinaryOp::LogicalShiftRight => Bin::Shr,
                    BinaryOp::ArithmeticShiftRight => Bin::AShr,
                    BinaryOp::Power => Bin::Pow,
                };
                Some(Node::bin(op, w, s, a, b))
            }
            EK::ConditionalOp => {
                let conds = e.conditions();
                if conds.len() != 1 {
                    return self.rbad(pb, sp, "pattern ?:");
                }
                let c = self.rtr(pb, conds[0].expr())?;
                let a = self.rtr(pb, e.true_value()?)?;
                let b = self.rtr(pb, e.false_value()?)?;
                Some(Node::new(
                    w,
                    s,
                    K::Cond(Box::new(c), Box::new(a), Box::new(b)),
                ))
            }
            EK::Inside => {
                let l = self.rtr(pb, e.inside_left()?)?;
                let mut items = Vec::new();
                for it in e.inside_range_list() {
                    items.push(self.inside_item(pb, it, l.w, l.s)?);
                }
                Some(Node::new(1, false, K::Inside(Box::new(l), items)))
            }
            EK::Concatenation => {
                let mut parts = Vec::new();
                for o in e.operands() {
                    parts.push(self.rtr(pb, o)?);
                }
                Some(Node::new(w, s, K::Cat(parts)))
            }
            EK::Replication => {
                let cnt = const_of(e.replication_count()?)?;
                let inner = self.rtr(pb, e.replication_concat()?)?;
                Some(Node::new(w, s, K::Rep(cnt as u32, Box::new(inner))))
            }
            EK::ElementSelect => {
                let base = e.select_value()?;
                let bt = base.expr_type()?;
                if bt.canonical().is_unpacked_array() {
                    return self.array_mux(pb, e);
                }
                let (lo, _) = self.select_lo(pb, e, &bt)?;
                let b = self.rtr(pb, base)?;
                Some(Node::new(w, false, K::Sel(Box::new(b), Box::new(lo))))
            }
            EK::RangeSelect => {
                let base = e.select_value()?;
                let bt = base.expr_type()?;
                let (lo, _) = self.select_lo(pb, e, &bt)?;
                let b = self.rtr(pb, base)?;
                Some(Node::new(w, false, K::Sel(Box::new(b), Box::new(lo))))
            }
            EK::MemberAccess => {
                // a member of a packed struct or union is a part select of it
                let base = e.operands().first().copied().or_else(|| e.operand())?;
                let f = e.member_symbol()?;
                if !base.expr_type()?.canonical().is_integral() {
                    return self.rbad(pb, sp, "MemberAccess over a random variable");
                }
                let off = f.field_bit_offset();
                let b = self.rtr(pb, base)?;
                let lo = Node::konst(32, false, i128::from(off));
                Some(Node::new(w, s, K::Sel(Box::new(b), Box::new(lo))))
            }
            EK::Call => self.rtr_call(pb, e, w, s),
            _ => self.rbad(pb, sp, &format!("{:?} over a random variable", e.kind())),
        }
    }

    /// A `real` value as a fixed-point integer (the value times [`REAL_SCALE`]).
    fn real_to_fixed(&mut self, v: ValueId) -> ValueId {
        let real = self.b.types().real();
        let it = self.b.types().bits(64, true, false);
        let sc = self.b.konst(real, Const::Real(REAL_SCALE));
        let m = self
            .b
            .emit(real, Op::RealBin(carc_ir::RealBinOp::Mul, v, sc));
        self.b.emit(it, Op::RealToInt(m))
    }

    /// A fixed-point integer back to a value of the real type `ty`.
    fn fixed_to_real(&mut self, v: ValueId, ty: TypeId) -> ValueId {
        let real = self.b.types().real();
        let r = self.b.emit(real, Op::IntToReal(v));
        let sc = self.b.konst(real, Const::Real(REAL_SCALE));
        let d = self
            .b
            .emit(real, Op::RealBin(carc_ir::RealBinOp::Div, r, sc));
        self.convert(d, ty)
    }

    /// A `real` expression as a fixed-point solver node: a constant or state value is converted
    /// when the call starts, a random real is its variable, and sums, differences, negation and
    /// conversions of integral values are translated.
    fn rtr_real(&mut self, pb: &mut Pb<'d>, e: Expression<'d>) -> Option<Node> {
        let sp = e.source_range();
        if !self.mentions_rand(pb, e) && !self.mentions_loop(pb, e) {
            let v = self.expr(e);
            let f = self.real_to_fixed(v);
            return Some(self.state_arg(pb, f, 64, true));
        }
        if let Some((v, vw, vs)) = self.var_of_expr(pb, e) {
            return Some(Node::new(vw, vs, K::Var(v)));
        }
        match e.kind() {
            EK::Conversion => {
                let op = e.conversion_operand()?;
                let ot = op.expr_type()?;
                if is_real(&ot) {
                    return self.rtr_real(pb, op);
                }
                if geom(&ot).is_some() {
                    let inner = self.rtr(pb, op)?;
                    let wide = Node::new(64, true, K::Cast(Box::new(inner)));
                    let k = Node::konst(64, true, REAL_SCALE as i128);
                    return Some(Node::bin(Bin::Mul, 64, true, wide, k));
                }
                self.rbad(pb, sp, "conversion to real")
            }
            EK::UnaryOp if e.unary_op() == Some(UnaryOp::Minus) => {
                let a = self.rtr_real(pb, e.operand()?)?;
                Some(Node::new(64, true, K::Un(Un::Neg, Box::new(a))))
            }
            EK::UnaryOp if e.unary_op() == Some(UnaryOp::Plus) => self.rtr_real(pb, e.operand()?),
            EK::BinaryOp if matches!(e.binary_op(), Some(BinaryOp::Add | BinaryOp::Subtract)) => {
                let a = self.rtr_real(pb, e.left()?)?;
                let b = self.rtr_real(pb, e.right()?)?;
                let op = if e.binary_op() == Some(BinaryOp::Add) {
                    Bin::Add
                } else {
                    Bin::Sub
                };
                Some(Node::bin(op, 64, true, a, b))
            }
            _ => self.rbad(pb, sp, "operator on a random real"),
        }
    }

    /// Does `e` name a non-static class property?
    fn names_member(e: Expression<'d>) -> bool {
        if e.kind() == EK::NamedValue
            && let Some(s) = e.referenced_symbol()
            && s.kind() == YK::ClassProperty
            && s.variable_lifetime() != sv_lang::VariableLifetime::Static
        {
            return true;
        }
        e.as_sem_node()
            .children()
            .into_iter()
            .filter_map(|c| c.as_expression())
            .any(Self::names_member)
    }

    /// `a[i].f`: the leaf `f` of element `i` of an array of structs or class handles (a member
    /// of the element inside the element class's own constraints), as the value of the column
    /// at that position.
    fn elem_node(&mut self, pb: &mut Pb<'d>, e: Expression<'d>) -> Option<Node> {
        let id = self.rand_ref(pb, e)?;
        let (k, w, s) = {
            let p = pb.tab.props.get(&id)?;
            if !p.col {
                return None;
            }
            (p.dyn_arr?, p.w, p.signed)
        };
        // the selector of the element select the member chain starts at
        let mut cur = e;
        let sel = loop {
            match cur.kind() {
                EK::MemberAccess => {
                    cur = cur.operands().first().copied().or_else(|| cur.operand())?;
                }
                EK::Conversion => cur = cur.conversion_operand()?,
                EK::ElementSelect => break Some((cur.selector()?, cur.select_value()?)),
                _ => break None,
            }
        };
        let idx = match sel {
            // an associative array: the position of the key in key order
            Some((sel, base)) if pb.tab.arrays[k as usize].assoc => {
                self.assoc_position(pb, base, sel)?
            }
            Some((sel, _)) => self.rtr(pb, sel)?,
            None => Node::new(32, true, K::Loop(pb.cur_elem?)),
        };
        Some(Node::new(w, s, K::Elem(k, Box::new(idx))))
    }

    fn inside_item(
        &mut self,
        pb: &mut Pb<'d>,
        it: Expression<'d>,
        w: u32,
        s: bool,
    ) -> Option<Item> {
        if it.kind() == EK::ValueRange {
            let ops = it.operands();
            if ops.len() != 2 {
                return self
                    .rbad(pb, it.source_range(), "inside range")
                    .map(|_| unreachable!());
            }
            let open = |e: Expression<'d>| crate::expr::is_unbounded(e);
            let (lo_b, hi_b) = carcilator_rt::solve::bounds(w, s);
            let lo = if open(ops[0]) {
                Node::konst(w, s, lo_b)
            } else {
                self.rtr(pb, ops[0])?
            };
            let hi = if open(ops[1]) {
                Node::konst(w, s, hi_b)
            } else {
                self.rtr(pb, ops[1])?
            };
            Some(Item::Range(lo, hi))
        } else if it
            .expr_type()
            .is_some_and(|t| t.canonical().is_unpacked_array() || t.canonical().is_queue())
        {
            // `inside {arr}`: the elements of an array that holds no random variable
            let sp = it.source_range();
            let el = it.expr_type()?.canonical().element_type()?;
            let Some((ew, es)) = geom(&el) else {
                return self
                    .rbad(pb, sp, "inside item of this type")
                    .map(|_| unreachable!());
            };
            if self.mentions_rand(pb, it) || ew > MAXW {
                return self
                    .rbad(pb, sp, "inside over an array of random variables")
                    .map(|_| unreachable!());
            }
            let v = self.expr(it);
            pb.prog
                .args
                .push((ew | carcilator_rt::solve::ARG_ARRAY, es));
            pb.args.push(v);
            Some(Item::Arr((pb.args.len() - 1) as u32))
        } else {
            Some(Item::Val(self.rtr(pb, it)?))
        }
    }

    /// The lowest bit selected by an element or range select of a packed value.
    fn select_lo(
        &mut self,
        pb: &mut Pb<'d>,
        e: Expression<'d>,
        bt: &sv_lang::Type<'d>,
    ) -> Option<(Node, u32)> {
        let sp = e.source_range();
        let canon = bt.canonical();
        let (mut left, mut right, mut ew) = (canon.bit_width() as i32 - 1, 0i32, 1u32);
        if canon.is_packed_array() {
            let (l, r, w) = Self::packed_dim(&canon);
            (left, right, ew) = (l, r, w);
        }
        let _ = left;
        let u32t = |v: i128| Node::konst(32, false, v);
        let lsb_const = |idx: i128| -> i128 {
            let pos = if left >= right {
                idx - i128::from(right)
            } else {
                i128::from(right) - idx
            };
            pos * i128::from(ew)
        };
        if e.kind() == EK::ElementSelect {
            let sel = e.selector()?;
            if let Some(c) = self.index_const(pb, sel) {
                return Some((u32t(lsb_const(c)), ew));
            }
            let idx = self.rtr(pb, sel)?;
            let adj = if left >= right {
                Node::bin(
                    Bin::Sub,
                    64,
                    true,
                    Node::new(64, true, K::Cast(Box::new(idx))),
                    Node::konst(64, true, i128::from(right)),
                )
            } else {
                return self
                    .rbad(pb, sp, "ascending packed select")
                    .map(|_| unreachable!());
            };
            let scaled = Node::bin(
                Bin::Mul,
                64,
                true,
                adj,
                Node::konst(64, true, i128::from(ew)),
            );
            return Some((scaled, ew));
        }
        // range select
        let (l, r) = (e.range_left()?, e.range_right()?);
        match e.range_selection_kind() {
            Some(0) | None => {
                let (Some(lc), Some(rc)) = (const_of(l), const_of(r)) else {
                    return self.rbad(pb, sp, "range select").map(|_| unreachable!());
                };
                let lo = lc.min(rc);
                Some((u32t(lsb_const(lo)), ew))
            }
            Some(kind) => {
                // `[base +: w]` / `[base -: w]`
                let wv = const_of(r)?;
                let base = match self.index_const(pb, l) {
                    Some(c) => Node::konst(64, true, c),
                    None => {
                        let n = self.rtr(pb, l)?;
                        Node::new(64, true, K::Cast(Box::new(n)))
                    }
                };
                let lo = if kind == 1 {
                    base
                } else {
                    Node::bin(Bin::Sub, 64, true, base, Node::konst(64, true, wv - 1))
                };
                let lo = Node::bin(
                    Bin::Sub,
                    64,
                    true,
                    lo,
                    Node::konst(64, true, i128::from(right)),
                );
                Some((lo, ew))
            }
        }
    }

    /// `arr[i]` with a random index: a conditional chain over the elements.
    fn array_mux(&mut self, pb: &mut Pb<'d>, e: Expression<'d>) -> Option<Node> {
        let sp = e.source_range();
        let (w, s) = geom(&e.expr_type()?)?;
        if e.select_value()?.kind() == EK::ElementSelect {
            return match self.assoc2_node(pb, e, w, s) {
                Some(n) => Some(n),
                None => self.rbad(pb, sp, "nested array select"),
            };
        }
        let sel = e.selector()?;
        let base = e.select_value()?;
        let id = self.rand_ref(pb, base)?;
        if let Some(k) = pb.tab.props.get(&id).and_then(|p| p.dyn_arr) {
            if matches!(pb.tab.arrays[k as usize].jag, Some(JagRole::Rows { .. })) {
                return self.rbad(pb, sp, "a row of a multi-dimensional array");
            }
            if pb.tab.arrays[k as usize].assoc {
                let idx = self.assoc_position(pb, base, sel)?;
                return Some(Node::new(w, s, K::Elem(k, Box::new(idx))));
            }
            let idx = self.rtr(pb, sel)?;
            return Some(Node::new(w, s, K::Elem(k, Box::new(idx))));
        }
        let (first, dims) = {
            let p = pb.tab.props.get(&id)?;
            (p.first, p.dims.clone())
        };
        if dims.len() != 1 {
            return self
                .rbad(pb, sp, "multi-dimensional random array select")
                .map(|_| unreachable!());
        }
        let idx = self.rtr(pb, sel)?;
        let d = dims[0];
        let mut acc = Node::konst(w, s, 0);
        for p in (0..dim_len(d)).rev() {
            let at = i128::from(dim_at(d, p));
            let cond = Node::bin(
                Bin::Eq,
                1,
                false,
                idx.clone(),
                Node::konst(idx.w, idx.s, at),
            );
            acc = Node::new(
                w,
                s,
                K::Cond(
                    Box::new(cond),
                    Box::new(Node::new(w, s, K::Var(first + p))),
                    Box::new(acc),
                ),
            );
        }
        Some(acc)
    }

    /// Emit a loop over the keys of the associative array at `arr`, in key order (`first`, then
    /// `next`): `body(key, position)` is emitted once, inside the loop.
    fn assoc_each(
        &mut self,
        arr: &Place,
        key_ty: TypeId,
        mut body: impl FnMut(&mut Self, carc_ir::ValueId, carc_ir::ValueId),
    ) {
        use carc_ir::{AggOp, BinOp};
        let int_t = self.b.types().bits(32, true, false);
        let n = self.b.emit(
            int_t,
            Op::Agg {
                op: AggOp::Size,
                target: arr.clone(),
                args: Vec::new(),
                with: None,
            },
        );
        let kl = self.b.local("$ak", key_ty);
        let il = self.b.local("$ai", int_t);
        let zero = self.b.sint(32, 0);
        self.b.write(Place::Local(il), zero, WriteKind::Blocking);
        let k0 = self.b.read(Place::Local(kl), key_ty);
        let first = self.b.emit(
            key_ty,
            Op::Agg {
                op: AggOp::FirstKey,
                target: arr.clone(),
                args: vec![k0],
                with: None,
            },
        );
        self.b.write(Place::Local(kl), first, WriteKind::Blocking);
        let (head, bodyb, exit) = (self.b.new_block(), self.b.new_block(), self.b.new_block());
        self.b.jump(head);
        self.b.switch_to(head);
        let i = self.b.read(Place::Local(il), int_t);
        let c = self.b.bin(BinOp::Lt, i, n);
        self.b.branch(c, bodyb, exit);
        self.b.switch_to(bodyb);
        let k = self.b.read(Place::Local(kl), key_ty);
        let i = self.b.read(Place::Local(il), int_t);
        body(self, k, i);
        let next = self.b.emit(
            key_ty,
            Op::Agg {
                op: AggOp::NextKey,
                target: arr.clone(),
                args: vec![k],
                with: None,
            },
        );
        self.b.write(Place::Local(kl), next, WriteKind::Blocking);
        let one = self.b.sint(32, 1);
        let i1 = self.b.bin(BinOp::Add, i, one);
        self.b.write(Place::Local(il), i1, WriteKind::Blocking);
        self.b.jump(head);
        self.b.switch_to(exit);
    }

    /// The element and key types of the associative array type `aty`, and the queue type of its
    /// elements.
    fn assoc_types(&mut self, aty: TypeId) -> Option<(TypeId, TypeId, TypeId)> {
        let (elem, key) = match self.b.types().get(aty) {
            carc_ir::Type::Assoc {
                elem,
                key: Some(key),
            } => (*elem, *key),
            _ => return None,
        };
        let q = self
            .b
            .types()
            .intern(carc_ir::Type::Queue { elem, bound: None });
        Some((elem, key, q))
    }

    /// The values of the associative array at `arr` as a queue, in key order (the solver sees an
    /// associative array as an array of its elements).
    fn assoc_gather(&mut self, arr: &Place, aty: TypeId) -> carc_ir::ValueId {
        let Some((elem, key, qt)) = self.assoc_types(aty) else {
            return self.b.konst(aty, Const::Null);
        };
        let void = self.b.types().void();
        let q = self.b.local("$aq", qt);
        let arr2 = arr.clone();
        self.assoc_each(arr, key, |lw, k, _| {
            let v = lw.b.read(BodyBuilder::index(arr2.clone(), k), elem);
            lw.b.emit(
                void,
                Op::Agg {
                    op: carc_ir::AggOp::PushBack,
                    target: Place::Local(q),
                    args: vec![v],
                    with: None,
                },
            );
        });
        self.b.read(Place::Local(q), qt)
    }

    /// Write the solved elements of array `k` back into the associative array at `arr`, in key
    /// order. The keys, and so the size, are unchanged.
    fn assoc_scatter(&mut self, arr: &Place, aty: TypeId, k: u32, w: u32, res: carc_ir::ValueId) {
        let Some((elem, key, qt)) = self.assoc_types(aty) else {
            return;
        };
        let sq = self.b.local("$sq", qt);
        let v = self.sys_emit(
            qt,
            SysFn::RandOut(RandOut::Arr { idx: k, w }),
            vec![Arg::Val(res)],
        );
        self.b.write(Place::Local(sq), v, WriteKind::Blocking);
        let arr2 = arr.clone();
        self.assoc_each(arr, key, |lw, kv, i| {
            let e = lw.b.read(BodyBuilder::index(Place::Local(sq), i), elem);
            lw.b.write(BodyBuilder::index(arr2.clone(), kv), e, WriteKind::Blocking);
        });
    }

    /// The element type of an array type (fixed-size, dynamic or queue).
    fn arr_elem(&mut self, aty: TypeId) -> Option<TypeId> {
        match self.b.types().get(aty) {
            carc_ir::Type::Unpacked { elem, .. }
            | carc_ir::Type::Dynamic { elem }
            | carc_ir::Type::Assoc { elem, .. }
            | carc_ir::Type::Queue { elem, .. } => Some(*elem),
            _ => None,
        }
    }

    /// Emit a loop over the elements of the array at `arr` (type `aty`): `body(index or key,
    /// position)`; an associative array is walked in key order.
    fn each_elem(
        &mut self,
        arr: &Place,
        aty: TypeId,
        assoc: bool,
        mut body: impl FnMut(&mut Self, ValueId, ValueId),
    ) {
        if assoc {
            if let Some((_, key, _)) = self.assoc_types(aty) {
                self.assoc_each(arr, key, body);
            }
            return;
        }
        let int_t = self.b.types().bits(32, true, false);
        let n = self.b.emit(
            int_t,
            Op::Agg {
                op: carc_ir::AggOp::Size,
                target: arr.clone(),
                args: Vec::new(),
                with: None,
            },
        );
        self.for_n(n, |lw, i| body(lw, i, i));
    }

    /// The type of the leaf the `steps` reach from a value of type `ty`.
    fn steps_type(&mut self, mut ty: TypeId, steps: &[Step<'d>]) -> Option<TypeId> {
        for st in steps {
            ty = match st {
                Step::Field(i) => match self.b.types().get(ty).clone() {
                    carc_ir::Type::Struct { fields } => fields.get(*i as usize)?.1,
                    _ => return None,
                },
                Step::Prop(p) => self.cx.classes.field.get(&p.id())?.2,
            };
        }
        Some(ty)
    }

    /// Emit `for i in 0..n { body(i) }` (`n` is an `int`).
    fn for_n(&mut self, n: ValueId, mut body: impl FnMut(&mut Self, ValueId)) {
        use carc_ir::BinOp;
        let int_t = self.b.types().bits(32, true, false);
        let il = self.b.local("$fi", int_t);
        let zero = self.b.sint(32, 0);
        self.b.write(Place::Local(il), zero, WriteKind::Blocking);
        let (head, bodyb, exit) = (self.b.new_block(), self.b.new_block(), self.b.new_block());
        self.b.jump(head);
        self.b.switch_to(head);
        let i = self.b.read(Place::Local(il), int_t);
        let c = self.b.bin(BinOp::Lt, i, n);
        self.b.branch(c, bodyb, exit);
        self.b.switch_to(bodyb);
        let i = self.b.read(Place::Local(il), int_t);
        body(self, i);
        let i = self.b.read(Place::Local(il), int_t);
        let one = self.b.sint(32, 1);
        let i1 = self.b.bin(BinOp::Add, i, one);
        self.b.write(Place::Local(il), i1, WriteKind::Blocking);
        self.b.jump(head);
        self.b.switch_to(exit);
    }

    /// Walk `steps` from the element place `p` (of type `ty`) and call `then(place, leaf type)`
    /// there; the walk stops, and `then` is not emitted, when a class handle on the way is null.
    fn at_leaf(
        &mut self,
        p: Place,
        ty: TypeId,
        steps: &[Step<'d>],
        then: impl FnOnce(&mut Self, Place, TypeId),
    ) {
        let bt = self.b.types().bits(1, false, false);
        let skip = self.b.new_block();
        let (mut place, mut ty) = (p, ty);
        for st in steps {
            match st {
                Step::Field(i) => {
                    if let carc_ir::Type::Struct { fields } = self.b.types().get(ty).clone() {
                        ty = fields[*i as usize].1;
                    }
                    place = Place::Field(Box::new(place), *i);
                }
                Step::Prop(prop) => {
                    let Some(&(_, fid, fty)) = self.cx.classes.field.get(&prop.id()) else {
                        self.b.jump(skip);
                        self.b.switch_to(skip);
                        return;
                    };
                    let h = self.b.read(place, ty);
                    let null = self.b.konst(ty, Const::Null);
                    let isnull = self.handle_compare(h, null, false, bt);
                    let cont = self.b.new_block();
                    self.b.branch(isnull, skip, cont);
                    self.b.switch_to(cont);
                    place = Place::ClassField(h, fid);
                    ty = fty;
                }
            }
        }
        then(self, place, ty);
        self.b.jump(skip);
        self.b.switch_to(skip);
    }

    /// The values of the column that `steps` select from the array at `arr` (of type `aty`) as a
    /// queue, one per element (0 where a handle on the way is null).
    fn col_gather(
        &mut self,
        arr: &Place,
        aty: TypeId,
        steps: &[Step<'d>],
        w: u32,
        assoc: bool,
    ) -> ValueId {
        let Some(elem) = self.arr_elem(aty) else {
            return self.b.konst(aty, Const::Null);
        };
        let Some(leaf) = self.steps_type(elem, steps) else {
            return self.b.konst(aty, Const::Null);
        };
        let qt = self.b.types().intern(carc_ir::Type::Queue {
            elem: leaf,
            bound: None,
        });
        let void = self.b.types().void();
        let int_t = self.b.types().bits(32, true, false);
        let q = self.b.local("$cq", qt);
        let gv = self.b.local("$gv", leaf);
        let _ = int_t;
        let arr2 = arr.clone();
        let steps2 = steps.to_vec();
        self.each_elem(arr, aty, assoc, |lw, i, _| {
            let z = lw.b.uint(w.max(1), 0);
            let z = lw.convert(z, leaf);
            lw.b.write(Place::Local(gv), z, WriteKind::Blocking);
            let ep = BodyBuilder::index(arr2.clone(), i);
            lw.at_leaf(ep, elem, &steps2, |lw, place, ty| {
                let v = lw.b.read(place, ty);
                lw.b.write(Place::Local(gv), v, WriteKind::Blocking);
            });
            let v = lw.b.read(Place::Local(gv), leaf);
            lw.b.emit(
                void,
                Op::Agg {
                    op: carc_ir::AggOp::PushBack,
                    target: Place::Local(q),
                    args: vec![v],
                    with: None,
                },
            );
        });
        self.b.read(Place::Local(q), qt)
    }

    /// Resize the array at `p` to `n` elements as `randomize` does (18.4): a dynamic array is
    /// copied into a new one, a queue loses or gains elements at the back (new ones take the
    /// default value, a null handle for handles).
    fn resize_arr(&mut self, p: &Place, aty: TypeId, n: ValueId, queue: bool) {
        use carc_ir::BinOp;
        let int_t = self.b.types().bits(32, true, false);
        let size = |lw: &mut Self| {
            lw.b.emit(
                int_t,
                Op::Agg {
                    op: carc_ir::AggOp::Size,
                    target: p.clone(),
                    args: Vec::new(),
                    with: None,
                },
            )
        };
        if !queue {
            let old = self.b.read(p.clone(), aty);
            let nv = self.b.emit(
                aty,
                Op::New {
                    ty: aty,
                    args: vec![n, old],
                },
            );
            self.b.write(p.clone(), nv, WriteKind::Blocking);
            return;
        }
        let Some(elem) = self.arr_elem(aty) else {
            return;
        };
        let void = self.b.types().void();
        // shrink
        let (h1, b1, e1) = (self.b.new_block(), self.b.new_block(), self.b.new_block());
        self.b.jump(h1);
        self.b.switch_to(h1);
        let cur = size(self);
        let c = self.b.bin(BinOp::Gt, cur, n);
        self.b.branch(c, b1, e1);
        self.b.switch_to(b1);
        self.b.emit(
            elem,
            Op::Agg {
                op: carc_ir::AggOp::PopBack,
                target: p.clone(),
                args: Vec::new(),
                with: None,
            },
        );
        self.b.jump(h1);
        self.b.switch_to(e1);
        // grow
        let def = self.b.local("$rz_def", elem);
        let (h2, b2, e2) = (self.b.new_block(), self.b.new_block(), self.b.new_block());
        self.b.jump(h2);
        self.b.switch_to(h2);
        let cur = size(self);
        let c = self.b.bin(BinOp::Lt, cur, n);
        self.b.branch(c, b2, e2);
        self.b.switch_to(b2);
        let dv = self.b.read(Place::Local(def), elem);
        self.b.emit(
            void,
            Op::Agg {
                op: carc_ir::AggOp::PushBack,
                target: p.clone(),
                args: vec![dv],
                with: None,
            },
        );
        self.b.jump(h2);
        self.b.switch_to(e2);
    }

    /// Write the solved columns of the array group `g` back into the array at `p` (of type
    /// `aty`): resize it to the solved size, then store each leaf.
    fn group_scatter(&mut self, pb: &Pb<'d>, g: usize, p: &Place, aty: TypeId, res: ValueId) {
        let int_t = self.b.types().bits(32, true, false);
        let Some(elem) = self.arr_elem(aty) else {
            return;
        };
        let cols = pb.tab.groups[g].cols.clone();
        let (fixed, queue, assoc) = (
            pb.tab.groups[g].fixed,
            pb.tab.groups[g].queue,
            pb.tab.groups[g].assoc,
        );
        let mut qs = Vec::new();
        for &k in &cols {
            let (steps, w) = {
                let a = &pb.tab.arrays[k as usize];
                (a.steps.clone(), a.w)
            };
            let Some(leaf) = self.steps_type(elem, &steps) else {
                return;
            };
            let qt = self.b.types().intern(carc_ir::Type::Queue {
                elem: leaf,
                bound: None,
            });
            let sq = self.b.local("$cs", qt);
            let v = self.sys_emit(
                qt,
                SysFn::RandOut(RandOut::Arr { idx: k, w }),
                vec![Arg::Val(res)],
            );
            self.b.write(Place::Local(sq), v, WriteKind::Blocking);
            qs.push((sq, qt, leaf, steps));
        }
        let Some(&(sq0, ..)) = qs.first() else {
            return;
        };
        let n = self.b.emit(
            int_t,
            Op::Agg {
                op: carc_ir::AggOp::Size,
                target: Place::Local(sq0),
                args: Vec::new(),
                with: None,
            },
        );
        if !fixed {
            let cur = self.b.emit(
                int_t,
                Op::Agg {
                    op: carc_ir::AggOp::Size,
                    target: p.clone(),
                    args: Vec::new(),
                    with: None,
                },
            );
            let ne = self.b.bin(carc_ir::BinOp::Ne, cur, n);
            let (rz, after) = (self.b.new_block(), self.b.new_block());
            self.b.branch(ne, rz, after);
            self.b.switch_to(rz);
            self.resize_arr(p, aty, n, queue);
            self.b.jump(after);
            self.b.switch_to(after);
        }
        for (sq, _, leaf, steps) in qs {
            let p2 = p.clone();
            self.each_elem(p, aty, assoc, |lw, k, i| {
                let e = lw.b.read(BodyBuilder::index(Place::Local(sq), i), leaf);
                let ep = BodyBuilder::index(p2.clone(), k);
                lw.at_leaf(ep, elem, &steps, |lw, place, _| {
                    lw.b.write(place, e, WriteKind::Blocking);
                });
            });
        }
    }

    /// The length of each row of the two-dimensional array at `arr` as a queue of `int`s.
    fn jag_rows_gather(&mut self, arr: &Place, _aty: TypeId) -> ValueId {
        let int_t = self.b.types().bits(32, true, false);
        let qt = self.b.types().intern(carc_ir::Type::Queue {
            elem: int_t,
            bound: None,
        });
        let void = self.b.types().void();
        let q = self.b.local("$jr", qt);
        let n = self.b.emit(
            int_t,
            Op::Agg {
                op: carc_ir::AggOp::Size,
                target: arr.clone(),
                args: Vec::new(),
                with: None,
            },
        );
        let arr2 = arr.clone();
        self.for_n(n, |lw, i| {
            let rp = BodyBuilder::index(arr2.clone(), i);
            let sz = lw.b.emit(
                int_t,
                Op::Agg {
                    op: carc_ir::AggOp::Size,
                    target: rp,
                    args: Vec::new(),
                    with: None,
                },
            );
            lw.b.emit(
                void,
                Op::Agg {
                    op: carc_ir::AggOp::PushBack,
                    target: Place::Local(q),
                    args: vec![sz],
                    with: None,
                },
            );
        });
        self.b.read(Place::Local(q), qt)
    }

    /// The elements of all the rows of the two-dimensional array at `arr` as a queue, row by row.
    fn jag_elems_gather(&mut self, arr: &Place, aty: TypeId) -> ValueId {
        let int_t = self.b.types().bits(32, true, false);
        let Some(leaf) = self.arr_elem(aty).and_then(|i| self.arr_elem(i)) else {
            return self.b.konst(aty, Const::Null);
        };
        let qt = self.b.types().intern(carc_ir::Type::Queue {
            elem: leaf,
            bound: None,
        });
        let void = self.b.types().void();
        let q = self.b.local("$je", qt);
        let n = self.b.emit(
            int_t,
            Op::Agg {
                op: carc_ir::AggOp::Size,
                target: arr.clone(),
                args: Vec::new(),
                with: None,
            },
        );
        let arr2 = arr.clone();
        self.for_n(n, |lw, i| {
            let rp = BodyBuilder::index(arr2.clone(), i);
            let m = lw.b.emit(
                int_t,
                Op::Agg {
                    op: carc_ir::AggOp::Size,
                    target: rp.clone(),
                    args: Vec::new(),
                    with: None,
                },
            );
            lw.for_n(m, |lw, j| {
                let v = lw.b.read(BodyBuilder::index(rp.clone(), j), leaf);
                lw.b.emit(
                    void,
                    Op::Agg {
                        op: carc_ir::AggOp::PushBack,
                        target: Place::Local(q),
                        args: vec![v],
                        with: None,
                    },
                );
            });
        });
        self.b.read(Place::Local(q), qt)
    }

    /// Write the solved row lengths (array `k`) and elements (array `k + 1`, `w` bits) back into
    /// the two-dimensional array at `arr` (type `aty`): resize the outer array and every row
    /// whose length changed, then store the elements row by row.
    fn jag_scatter(&mut self, arr: &Place, aty: TypeId, k: u32, w: u32, res: ValueId) {
        let int_t = self.b.types().bits(32, true, false);
        let Some(inner) = self.arr_elem(aty) else {
            return;
        };
        let Some(leaf) = self.arr_elem(inner) else {
            return;
        };
        let kind = |lw: &mut Self, t: TypeId| match lw.b.types().get(t) {
            carc_ir::Type::Unpacked { .. } => (true, false),
            carc_ir::Type::Queue { .. } => (false, true),
            _ => (false, false),
        };
        let (outer_fixed, outer_queue) = kind(self, aty);
        let (inner_fixed, inner_queue) = kind(self, inner);
        let rqt = self.b.types().intern(carc_ir::Type::Queue {
            elem: int_t,
            bound: None,
        });
        let eqt = self.b.types().intern(carc_ir::Type::Queue {
            elem: leaf,
            bound: None,
        });
        let rq = self.b.local("$jrq", rqt);
        let v = self.sys_emit(
            rqt,
            SysFn::RandOut(RandOut::Arr { idx: k, w: 32 }),
            vec![Arg::Val(res)],
        );
        self.b.write(Place::Local(rq), v, WriteKind::Blocking);
        let eq = self.b.local("$jeq", eqt);
        let v = self.sys_emit(
            eqt,
            SysFn::RandOut(RandOut::Arr { idx: k + 1, w }),
            vec![Arg::Val(res)],
        );
        self.b.write(Place::Local(eq), v, WriteKind::Blocking);
        let size_of = |lw: &mut Self, p: &Place| {
            lw.b.emit(
                int_t,
                Op::Agg {
                    op: carc_ir::AggOp::Size,
                    target: p.clone(),
                    args: Vec::new(),
                    with: None,
                },
            )
        };
        let n = size_of(self, &Place::Local(rq));
        if !outer_fixed {
            let cur = size_of(self, arr);
            let ne = self.b.bin(carc_ir::BinOp::Ne, cur, n);
            let (rz, after) = (self.b.new_block(), self.b.new_block());
            self.b.branch(ne, rz, after);
            self.b.switch_to(rz);
            self.resize_arr(arr, aty, n, outer_queue);
            self.b.jump(after);
            self.b.switch_to(after);
        }
        let cnt = self.b.local("$jc", int_t);
        let zero = self.b.sint(32, 0);
        self.b.write(Place::Local(cnt), zero, WriteKind::Blocking);
        let arr2 = arr.clone();
        self.for_n(n, |lw, i| {
            let rp = BodyBuilder::index(arr2.clone(), i);
            let rl = lw.b.read(BodyBuilder::index(Place::Local(rq), i), int_t);
            if !inner_fixed {
                let cur = size_of(lw, &rp);
                let ne = lw.b.bin(carc_ir::BinOp::Ne, cur, rl);
                let (rz, after) = (lw.b.new_block(), lw.b.new_block());
                lw.b.branch(ne, rz, after);
                lw.b.switch_to(rz);
                lw.resize_arr(&rp, inner, rl, inner_queue);
                lw.b.jump(after);
                lw.b.switch_to(after);
            }
            lw.for_n(rl, |lw, j| {
                let c = lw.b.read(Place::Local(cnt), int_t);
                let e = lw.b.read(BodyBuilder::index(Place::Local(eq), c), leaf);
                lw.b.write(BodyBuilder::index(rp.clone(), j), e, WriteKind::Blocking);
                let one = lw.b.sint(32, 1);
                let c1 = lw.b.bin(carc_ir::BinOp::Add, c, one);
                lw.b.write(Place::Local(cnt), c1, WriteKind::Blocking);
            });
        });
    }

    /// The solver array holding the keys of the associative array `k` in key order, as constants
    /// (an inactive array): made when a constraint uses a key as a value. Only the program of the
    /// class declares arrays, so this is only possible while it is being built.
    fn key_array(&mut self, pb: &mut Pb<'d>, k: u32) -> Option<u32> {
        if let Some(&kk) = pb.key_arrs.get(&k) {
            return Some(kk);
        }
        let sp = self.last_span.unwrap_or_default();
        let (prop, pidx, size_var) = {
            let a = &pb.tab.arrays[k as usize];
            (a.prop, a.pidx, a.size_var)
        };
        let aty_sym = prop
            .declared_type()
            .or_else(|| prop.value_type())?
            .canonical();
        let key_t = aty_sym.associative_index_type();
        let Some((kw, ks)) = key_t.as_ref().and_then(geom).filter(|(w, _)| *w <= MAXW) else {
            return self
                .rbad(pb, sp, "key of an associative array that is not an integer")
                .map(|_| unreachable!());
        };
        if !pb.degrade || pb.tab.arrays.len() != pb.prog.arrays.len() {
            return self
                .rbad(
                    pb,
                    sp,
                    "key of an associative array used as a value in an inline constraint",
                )
                .map(|_| unreachable!());
        }
        let &(_, fid, fty) = self.cx.classes.field.get(&prop.id())?;
        let this = self.this_value(sp)?;
        let place = Place::ClassField(this, fid);
        let (_, key, qt) = self.assoc_types(fty)?;
        let kq_t = self.b.types().intern(carc_ir::Type::Queue {
            elem: key,
            bound: None,
        });
        let _ = qt;
        let void = self.b.types().void();
        let q = self.b.local("$kq", kq_t);
        self.assoc_each(&place, key, |lw, kv, _| {
            lw.b.emit(
                void,
                Op::Agg {
                    op: carc_ir::AggOp::PushBack,
                    target: Place::Local(q),
                    args: vec![kv],
                    with: None,
                },
            );
        });
        let qv = self.b.read(Place::Local(q), kq_t);
        pb.prog
            .args
            .push((kw | carcilator_rt::solve::ARG_ARRAY, ks));
        pb.args.push(qv);
        let cur = (pb.args.len() - 1) as u32;
        let off = self.b.uint(1, 0);
        let off = match self.state_arg(pb, off, 1, false).k {
            K::Arg(i) => i,
            _ => 0,
        };
        let kk = pb.tab.arrays.len() as u32;
        pb.prog.arrays.push(carcilator_rt::solve::ArrDecl {
            w: kw,
            s: ks,
            size_var,
            cur,
            mode: Some(off),
            rows: None,
            is_rows: false,
            fixed_row: None,
        });
        pb.tab.arrays.push(RArr {
            prop,
            pidx,
            w: kw,
            signed: ks,
            size_var,
            assoc: true,
            steps: Vec::new(),
            fixed: true,
            ekey: prop.id(),
            group: usize::MAX,
            inner: None,
            via: Vec::new(),
            jag: None,
            fpath: Vec::new(),
        });
        pb.key_arrs.insert(k, kk);
        Some(kk)
    }

    /// The key type of an associative array of arrays, the key type of the inner associative
    /// array (None: the inner array is indexed by position), and the leaf type.
    fn inner_ctx(&mut self, aty: TypeId) -> Option<(TypeId, Option<TypeId>, TypeId)> {
        let (inner, k1) = match self.b.types().get(aty) {
            carc_ir::Type::Assoc {
                elem,
                key: Some(key),
            } => (*elem, *key),
            _ => return None,
        };
        match self.b.types().get(inner).clone() {
            carc_ir::Type::Assoc {
                elem,
                key: Some(k2),
            } => Some((k1, Some(k2), elem)),
            carc_ir::Type::Unpacked { elem, .. }
            | carc_ir::Type::Dynamic { elem }
            | carc_ir::Type::Queue { elem, .. } => Some((k1, None, elem)),
            _ => None,
        }
    }

    /// Emit a loop over the elements of the inner array at `ip` (keys in order for an
    /// associative one, else positions): `body(key or position, position)`.
    fn each_inner(
        &mut self,
        ip: &Place,
        key2: Option<TypeId>,
        mut body: impl FnMut(&mut Self, ValueId, ValueId),
    ) {
        match key2 {
            Some(k) => self.assoc_each(ip, k, body),
            None => {
                let int_t = self.b.types().bits(32, true, false);
                let n = self.b.emit(
                    int_t,
                    Op::Agg {
                        op: carc_ir::AggOp::Size,
                        target: ip.clone(),
                        args: Vec::new(),
                        with: None,
                    },
                );
                self.for_n(n, |lw, i| body(lw, i, i));
            }
        }
    }

    /// The leaves of the associative array of arrays at `arr` as a queue, outer key first.
    fn assoc2_gather(&mut self, arr: &Place, aty: TypeId) -> ValueId {
        let Some((k1, k2, leaf)) = self.inner_ctx(aty) else {
            return self.b.konst(aty, Const::Null);
        };
        let qt = self.b.types().intern(carc_ir::Type::Queue {
            elem: leaf,
            bound: None,
        });
        let void = self.b.types().void();
        let q = self.b.local("$aq2", qt);
        let arr2 = arr.clone();
        self.assoc_each(arr, k1, |lw, key1, _| {
            let ip = BodyBuilder::index(arr2.clone(), key1);
            let ip2 = ip.clone();
            lw.each_inner(&ip, k2, |lw, key2, _| {
                let v = lw.b.read(BodyBuilder::index(ip2.clone(), key2), leaf);
                lw.b.emit(
                    void,
                    Op::Agg {
                        op: carc_ir::AggOp::PushBack,
                        target: Place::Local(q),
                        args: vec![v],
                        with: None,
                    },
                );
            });
        });
        self.b.read(Place::Local(q), qt)
    }

    /// Write the solved leaves (array `k`) back into the associative array of arrays at `arr`.
    fn assoc2_scatter(&mut self, arr: &Place, aty: TypeId, k: u32, w: u32, res: ValueId) {
        let Some((k1, k2, leaf)) = self.inner_ctx(aty) else {
            return;
        };
        let int_t = self.b.types().bits(32, true, false);
        let qt = self.b.types().intern(carc_ir::Type::Queue {
            elem: leaf,
            bound: None,
        });
        let sq = self.b.local("$sq2", qt);
        let v = self.sys_emit(
            qt,
            SysFn::RandOut(RandOut::Arr { idx: k, w }),
            vec![Arg::Val(res)],
        );
        self.b.write(Place::Local(sq), v, WriteKind::Blocking);
        let cnt = self.b.local("$sc2", int_t);
        let zero = self.b.sint(32, 0);
        self.b.write(Place::Local(cnt), zero, WriteKind::Blocking);
        let arr2 = arr.clone();
        self.assoc_each(arr, k1, |lw, key1, _| {
            let ip = BodyBuilder::index(arr2.clone(), key1);
            let ip2 = ip.clone();
            lw.each_inner(&ip, k2, |lw, key2, _| {
                let c = lw.b.read(Place::Local(cnt), int_t);
                let e = lw.b.read(BodyBuilder::index(Place::Local(sq), c), leaf);
                lw.b.write(
                    BodyBuilder::index(ip2.clone(), key2),
                    e,
                    WriteKind::Blocking,
                );
                let one = lw.b.sint(32, 1);
                let c1 = lw.b.bin(carc_ir::BinOp::Add, c, one);
                lw.b.write(Place::Local(cnt), c1, WriteKind::Blocking);
            });
        });
    }

    /// `key == sel` for the key of an associative array (strings compare as strings).
    fn key_eq(&mut self, key: ValueId, sel: ValueId, key_ty: TypeId) -> ValueId {
        let bit1 = self.b.types().bits(1, false, false);
        if matches!(self.b.types().get(key_ty), carc_ir::Type::String) {
            self.b
                .emit(bit1, Op::Str(carc_ir::StrOp::Eq, vec![key, sel]))
        } else {
            self.b.bin(carc_ir::BinOp::Eq, key, sel)
        }
    }

    /// The position, among the leaves of the associative array of arrays `base` in order, of
    /// `base[sel1][sel2]` where both selectors hold no random variable: found by a scan when the
    /// call starts.
    fn assoc2_position(
        &mut self,
        pb: &mut Pb<'d>,
        base: Expression<'d>,
        sel1: Expression<'d>,
        sel2: Expression<'d>,
    ) -> Option<Node> {
        let sp = sel1.source_range();
        for sel in [sel1, sel2] {
            if self.mentions_rand(pb, sel) || self.mentions_loop(pb, sel) {
                return self
                    .rbad(pb, sp, "key of an associative array that is not a constant")
                    .map(|_| unreachable!());
            }
        }
        let Some((place, aty)) = self.place(base) else {
            return self
                .rbad(pb, sp, "associative array operand")
                .map(|_| unreachable!());
        };
        let (k1, k2, _) = self.inner_ctx(aty)?;
        let int_t = self.b.types().bits(32, true, false);
        let kt2 = k2.unwrap_or(int_t);
        let v1 = self.expr(sel1);
        let v1 = if matches!(self.b.types().get(k1), carc_ir::Type::String) {
            v1
        } else {
            self.convert(v1, k1)
        };
        let v2 = self.expr(sel2);
        let v2 = if matches!(self.b.types().get(kt2), carc_ir::Type::String) {
            v2
        } else {
            self.convert(v2, kt2)
        };
        let pos = self.b.local("$apos2", int_t);
        let m1 = self.b.sint(32, -1);
        self.b.write(Place::Local(pos), m1, WriteKind::Blocking);
        let cnt = self.b.local("$acnt2", int_t);
        let zero = self.b.sint(32, 0);
        self.b.write(Place::Local(cnt), zero, WriteKind::Blocking);
        let place2 = place.clone();
        self.assoc_each(&place, k1, |lw, key1, _| {
            let eq1 = lw.key_eq(key1, v1, k1);
            let ip = BodyBuilder::index(place2.clone(), key1);
            lw.each_inner(&ip, k2, |lw, key2, _| {
                let eq2 = lw.key_eq(key2, v2, kt2);
                let both = lw.b.bin(carc_ir::BinOp::LogAnd, eq1, eq2);
                let (set, cont) = (lw.b.new_block(), lw.b.new_block());
                lw.b.branch(both, set, cont);
                lw.b.switch_to(set);
                let c = lw.b.read(Place::Local(cnt), int_t);
                lw.b.write(Place::Local(pos), c, WriteKind::Blocking);
                lw.b.jump(cont);
                lw.b.switch_to(cont);
                let c = lw.b.read(Place::Local(cnt), int_t);
                let one = lw.b.sint(32, 1);
                let c1 = lw.b.bin(carc_ir::BinOp::Add, c, one);
                lw.b.write(Place::Local(cnt), c1, WriteKind::Blocking);
            });
        });
        let pv = self.b.read(Place::Local(pos), int_t);
        Some(self.state_arg(pb, pv, 32, true))
    }

    /// `a[k1][k2]` of an associative array of arrays of random elements.
    fn assoc2_node(&mut self, pb: &mut Pb<'d>, e: Expression<'d>, w: u32, s: bool) -> Option<Node> {
        let outer = e.select_value()?;
        if outer.kind() != EK::ElementSelect {
            return None;
        }
        let (base, sel1, sel2) = (outer.select_value()?, outer.selector()?, e.selector()?);
        let id = self.rand_ref(pb, base)?;
        let k = pb.tab.props.get(&id).and_then(|p| p.dyn_arr)?;
        if matches!(pb.tab.arrays[k as usize].jag, Some(JagRole::Rows { .. })) {
            let i = self.rtr(pb, sel1)?;
            let j = self.rtr(pb, sel2)?;
            return Some(Node::new(w, s, K::Elem2(k + 1, Box::new(i), Box::new(j))));
        }
        pb.tab.arrays[k as usize].inner?;
        let idx = self.assoc2_position(pb, base, sel1, sel2)?;
        Some(Node::new(w, s, K::Elem(k, Box::new(idx))))
    }

    /// The position (among the elements in key order) of the element `base[sel]` of an
    /// associative array of random elements: the loop variable of a `foreach` over it, or a key
    /// that holds no random variable, whose position is found when the call starts.
    fn assoc_position(
        &mut self,
        pb: &mut Pb<'d>,
        base: Expression<'d>,
        sel: Expression<'d>,
    ) -> Option<Node> {
        let sp = sel.source_range();
        let mut c = sel;
        while c.kind() == EK::Conversion {
            c = c.conversion_operand()?;
        }
        if c.kind() == EK::NamedValue
            && let Some(sym) = c.referenced_symbol()
            && pb.assoc_syms.contains(&sym.id())
            && let Some(&slot) = pb.loop_slots.get(&sym.id())
        {
            return Some(Node::new(32, true, K::Loop(slot)));
        }
        if self.mentions_rand(pb, sel) || self.mentions_loop(pb, sel) {
            return self
                .rbad(pb, sp, "key of an associative array that is not a constant")
                .map(|_| unreachable!());
        }
        let Some((place, aty)) = self.place(base) else {
            return self
                .rbad(pb, sp, "associative array operand")
                .map(|_| unreachable!());
        };
        let (_, key, _) = self.assoc_types(aty)?;
        let kv = self.expr(sel);
        let is_str = matches!(self.b.types().get(key), carc_ir::Type::String);
        let kv = if is_str { kv } else { self.convert(kv, key) };
        let bit1 = self.b.types().bits(1, false, false);
        let int_t = self.b.types().bits(32, true, false);
        let pos = self.b.local("$apos", int_t);
        let m1 = self.b.sint(32, -1);
        self.b.write(Place::Local(pos), m1, WriteKind::Blocking);
        self.assoc_each(&place, key, |lw, k, i| {
            let eq = if is_str {
                lw.b.emit(bit1, Op::Str(carc_ir::StrOp::Eq, vec![k, kv]))
            } else {
                lw.b.bin(carc_ir::BinOp::Eq, k, kv)
            };
            let (set, cont) = (lw.b.new_block(), lw.b.new_block());
            lw.b.branch(eq, set, cont);
            lw.b.switch_to(set);
            lw.b.write(Place::Local(pos), i, WriteKind::Blocking);
            lw.b.jump(cont);
            lw.b.switch_to(cont);
        });
        let pv = self.b.read(Place::Local(pos), int_t);
        Some(self.state_arg(pb, pv, 32, true))
    }

    fn rtr_call(&mut self, pb: &mut Pb<'d>, e: Expression<'d>, w: u32, s: bool) -> Option<Node> {
        let sp = e.source_range();
        let name = e.call_subroutine_name().unwrap_or_default();
        let args = e.operands();
        // `item.index` of an array reduction's iterator (7.12.3): the loop position
        if name == "index"
            && let Some(base) = args.first().copied()
            && base.kind() == EK::NamedValue
            && let Some(sym) = base.referenced_symbol()
        {
            if let Some(&(_, slot)) = pb.items.get(&sym.id()) {
                let l = Node::new(32, true, K::Loop(slot));
                return Some(if w == 32 && s {
                    l
                } else {
                    Node::new(w, s, K::Cast(Box::new(l)))
                });
            }
            if let Some(&(_, pos)) = pb.fitems.get(&sym.id()) {
                return Some(Node::konst(w, s, pos));
            }
        }
        // methods of a dynamic array or queue of random elements (`arr.sum() with (...)` lists the
        // `with` expression first and the array last)
        let recv = if e.iterator_var().is_some() {
            args.last()
        } else {
            args.first()
        };
        // `a[i].size()` of a multi-dimensional array: the length of a row
        if name == "size"
            && let Some(mut row) = recv.copied()
        {
            while row.kind() == EK::Conversion {
                row = row.conversion_operand()?;
            }
            if row.kind() == EK::ElementSelect
                && let Some(base) = row.select_value()
                && let Some(id) = self.rand_ref(pb, base)
                && let Some(k) = pb.tab.props.get(&id).and_then(|p| p.dyn_arr)
                && matches!(pb.tab.arrays[k as usize].jag, Some(JagRole::Rows { .. }))
            {
                let idx = self.rtr(pb, row.selector()?)?;
                let len = Node::new(32, false, K::Elem(k, Box::new(idx)));
                return Some(Node::new(w, s, K::Cast(Box::new(len))));
            }
        }
        if let Some(base) = recv.copied()
            && let Some(id) = self.rand_ref(pb, base)
            && let Some((k, aw, asg)) = pb
                .tab
                .props
                .get(&id)
                .and_then(|p| p.dyn_arr.map(|k| (k, p.w, p.signed)))
        {
            let _ = (aw, asg);
            match name.as_str() {
                "size" => {
                    let sv = pb.tab.arrays[k as usize].size_var;
                    return Some(Node::new(
                        w,
                        s,
                        K::Cast(Box::new(Node::new(32, false, K::Var(sv)))),
                    ));
                }
                "sum" | "product" | "and" | "or" | "xor" => {
                    let op = match name.as_str() {
                        "sum" => carcilator_rt::solve::Red::Sum,
                        "product" => carcilator_rt::solve::Red::Prod,
                        "and" => carcilator_rt::solve::Red::And,
                        "or" => carcilator_rt::solve::Red::Or,
                        _ => carcilator_rt::solve::Red::Xor,
                    };
                    let with = match (e.iterator_var(), e.iterator_expr()) {
                        (Some(item), Some(we)) => {
                            let slot = pb.next_slot;
                            pb.next_slot += 1;
                            pb.items.insert(item.id(), (k, slot));
                            let n = self.rtr(pb, we);
                            pb.items.remove(&item.id());
                            Some((slot, Box::new(n?)))
                        }
                        _ => None,
                    };
                    return Some(Node::new(w, s, K::Red(op, k, with)));
                }
                _ => {}
            }
        }
        // a reduction over a fixed-size array is unrolled over its element variables
        if let Some(base) = recv.copied()
            && matches!(name.as_str(), "sum" | "product" | "and" | "or" | "xor")
            && let Some(id) = self.rand_ref(pb, base)
            && pb.tab.props.get(&id).is_some_and(|p| p.dyn_arr.is_none())
        {
            let (first, dims, ew, es) = {
                let p = pb.tab.props.get(&id)?;
                (p.first, p.dims.clone(), p.w, p.signed)
            };
            if dims.len() != 1 {
                return self.rbad(pb, sp, "reduction over a multi-dimensional random array");
            }
            let (op, ident): (Bin, i128) = match name.as_str() {
                "sum" => (Bin::Add, 0),
                "product" => (Bin::Mul, 1),
                "and" => (Bin::And, -1),
                "or" => (Bin::Or, 0),
                _ => (Bin::Xor, 0),
            };
            let mut acc = Node::konst(w, s, ident);
            for p in 0..dim_len(dims[0]) {
                let elem = Node::new(ew, es, K::Var(first + p));
                let term = match (e.iterator_var(), e.iterator_expr()) {
                    (Some(item), Some(we)) => {
                        pb.fitems.insert(item.id(), (first + p, p as i128));
                        let t = self.rtr(pb, we);
                        pb.fitems.remove(&item.id());
                        t?
                    }
                    _ => elem,
                };
                let term = Node::new(w, s, K::Cast(Box::new(term)));
                acc = Node::bin(op, w, s, acc, term);
            }
            return Some(acc);
        }
        let f = match name.as_str() {
            "$countones" => Some(Fun::CountOnes),
            "$onehot" => Some(Fun::OneHot),
            "$onehot0" => Some(Fun::OneHot0),
            "$clog2" => Some(Fun::Clog2),
            "$signed" | "$unsigned" => {
                let a = self.rtr(pb, *args.first()?)?;
                return Some(Node::new(w, s, K::Cast(Box::new(a))));
            }
            // 20.9: the number of bits equal to one of the control bits; a random value has no
            // x or z bit, so only the controls 0 and 1 count
            "$countbits" if args.len() > 1 => {
                let a = self.rtr(pb, *args.first()?)?;
                let (mut c1, mut c0) = (false, false);
                for c in &args[1..] {
                    match const_of(*c) {
                        Some(v) if v & 1 == 1 => c1 = true,
                        Some(_) => c0 = true,
                        None => {}
                    }
                }
                let aw = a.w;
                let ones = Node::new(w, s, K::Fun(Fun::CountOnes, Box::new(a)));
                let zeros = Node::bin(
                    Bin::Sub,
                    w,
                    s,
                    Node::konst(w, s, i128::from(aw)),
                    ones.clone(),
                );
                return Some(match (c1, c0) {
                    (true, true) => Node::konst(w, s, i128::from(aw)),
                    (true, false) => ones,
                    (false, true) => zeros,
                    (false, false) => Node::konst(w, s, 0),
                });
            }
            _ => None,
        };
        match (f, args.first()) {
            (Some(f), Some(a)) => {
                let a = self.rtr(pb, *a)?;
                Some(Node::new(w, s, K::Fun(f, Box::new(a))))
            }
            _ if pb.defer_ok
                && !name.starts_with('$')
                && pb.loops.is_empty()
                && pb.loop_slots.is_empty()
                && pb.items.is_empty()
                && pb.locals.is_empty() =>
            {
                // 18.5.12: the random arguments of a function call are solved before the call;
                // its value is a state value of a second solve
                let mut vars = Vec::new();
                for a in &args {
                    if self.mentions_rand(pb, *a) {
                        let n = self.rtr(pb, *a)?;
                        node_vars(&n, &mut vars);
                    }
                }
                if vars.is_empty() {
                    return self.rbad(pb, sp, &format!("call of '{name}' with a random argument"));
                }
                for v in vars {
                    if !pb.frozen.contains(&v) {
                        pb.frozen.push(v);
                    }
                }
                let zero = self.b.sint(32, 0);
                let n = self.state_arg(pb, zero, w, s);
                let K::Arg(idx) = n.k else { unreachable!() };
                pb.calls.push((e, idx, pb.cur_nested));
                Some(n)
            }
            _ => self.rbad(pb, sp, &format!("call of '{name}' with a random argument")),
        }
    }

    /// `n` as a boolean (`!= 0` unless it already is one).
    fn boolify(n: Node) -> Node {
        match &n.k {
            K::Bin(
                Bin::Eq
                | Bin::Ne
                | Bin::Lt
                | Bin::Le
                | Bin::Gt
                | Bin::Ge
                | Bin::LAnd
                | Bin::LOr
                | Bin::Impl
                | Bin::Equiv,
                ..,
            ) => n,
            K::Un(Un::LNot, _) | K::Inside(..) => n,
            _ => {
                let z = Node::konst(n.w, n.s, 0);
                Node::bin(Bin::Ne, 1, false, n, z)
            }
        }
    }

    fn guarded(guard: &Option<Node>, n: Node) -> Node {
        match guard {
            Some(g) => Node::bin(Bin::Impl, 1, false, g.clone(), n),
            None => n,
        }
    }

    fn and_guard(guard: &Option<Node>, g: Node) -> Option<Node> {
        Some(match guard {
            Some(o) => Node::bin(Bin::LAnd, 1, false, o.clone(), g),
            None => g,
        })
    }

    /// Translate the constraint `c` (a tree of `SemNode`) under `guard` into `out`.
    pub(crate) fn rcon(
        &mut self,
        pb: &mut Pb<'d>,
        c: SemNode<'d>,
        guard: &Option<Node>,
        out: &mut Vec<Con>,
    ) {
        let Some(con) = c.as_constraint() else {
            return;
        };
        match con.kind() {
            CK::List => {
                for ch in con.children() {
                    self.rcon(pb, ch, guard, out);
                }
            }
            CK::Expression => {
                let Some(e) = con.expr() else { return };
                let text = self.con_text(con);
                let soft = text.starts_with("soft");
                let (calls0, len0) = (pb.calls.len(), out.len());
                self.rexpr_con(pb, e, soft, guard, out);
                if pb.calls.len() > calls0 {
                    // a constraint on the value of a function call holds in the second solve
                    let ph = self.phase_node(pb);
                    for c in &mut out[len0..] {
                        if let Con::Hard(n) = c {
                            let inner = std::mem::replace(n, Node::konst(1, false, 1));
                            *n = Node::bin(Bin::Impl, 1, false, ph.clone(), inner);
                        }
                    }
                }
            }
            CK::Implication => {
                let Some(p) = con.predicate() else { return };
                let Some(pn) = self.rtr(pb, p) else { return };
                let g = Self::and_guard(guard, Self::boolify(pn));
                if let Some(body) = con
                    .children()
                    .into_iter()
                    .rfind(|c| c.as_constraint().is_some())
                {
                    self.rcon(pb, body, &g, out);
                }
            }
            CK::Conditional => {
                let Some(p) = con.predicate() else { return };
                let Some(pn) = self.rtr(pb, p) else { return };
                let pn = Self::boolify(pn);
                let bodies: Vec<SemNode<'d>> = con
                    .children()
                    .into_iter()
                    .filter(|c| c.as_constraint().is_some())
                    .collect();
                if let Some(b) = bodies.first() {
                    let g = Self::and_guard(guard, pn.clone());
                    self.rcon(pb, *b, &g, out);
                }
                if let Some(b) = bodies.get(1) {
                    let g = Self::and_guard(guard, Node::lnot(pn));
                    self.rcon(pb, *b, &g, out);
                }
            }
            CK::Uniqueness => {
                let kids: Vec<Expression<'d>> = con
                    .children()
                    .into_iter()
                    .filter_map(|c| c.as_expression())
                    .collect();
                if let [one] = kids[..]
                    && let Some(id) = self.rand_ref(pb, one)
                    && let Some(k) = pb.tab.props.get(&id).and_then(|p| p.dyn_arr)
                {
                    if guard.is_some() {
                        self.rnote(pb, one.source_range(), "unique under a condition");
                    } else {
                        out.push(Con::UniqueArr(k));
                    }
                    return;
                }
                let mut items = Vec::new();
                for ch in con.children() {
                    if let Some(e) = ch.as_expression() {
                        let before = items.len();
                        self.unique_items(pb, e, &mut items);
                        if items.len() == before {
                            return;
                        }
                    }
                }
                for i in 0..items.len() {
                    for j in i + 1..items.len() {
                        let ne = Node::bin(Bin::Ne, 1, false, items[i].clone(), items[j].clone());
                        out.push(Con::Hard(Self::guarded(guard, ne)));
                    }
                }
            }
            CK::DisableSoft => {
                if let Some(e) = con.children().into_iter().find_map(|c| c.as_expression())
                    && let Some((v, ..)) = self.var_of_expr(pb, e)
                {
                    out.push(Con::DisableSoft(v, guard.clone()));
                }
            }
            CK::SolveBefore => {
                let text = self.con_text(con);
                let exprs: Vec<Expression<'d>> = con
                    .children()
                    .into_iter()
                    .filter_map(|c| c.as_expression())
                    .collect();
                // the number of items before `before`, by commas at depth zero
                let body = text.trim_start_matches("solve").trim();
                let head = body.split("before").next().unwrap_or("");
                let mut depth = 0i32;
                let mut n_solve = 1usize;
                for ch in head.chars() {
                    match ch {
                        '[' | '(' | '{' => depth += 1,
                        ']' | ')' | '}' => depth -= 1,
                        ',' if depth == 0 => n_solve += 1,
                        _ => {}
                    }
                }
                let n_solve = n_solve.min(exprs.len());
                let mut a = Vec::new();
                let mut b = Vec::new();
                for (i, e) in exprs.iter().enumerate() {
                    let mut vs = Vec::new();
                    if let Some(id) = self.base_rand_ref(pb, *e)
                        && let Some(p) = pb.tab.props.get(&id)
                    {
                        let n: u32 = p.dims.iter().map(|d| dim_len(*d)).product();
                        vs.extend(p.first..p.first + n.max(1));
                    } else if let Some((v, ..)) = self.var_of_expr(pb, *e) {
                        vs.push(v);
                    }
                    if i < n_solve {
                        a.extend(vs);
                    } else {
                        b.extend(vs);
                    }
                }
                out.push(Con::Order(a, b));
            }
            CK::Foreach => self.rforeach(pb, con, guard, out),
            _ => {
                if let Some(sp) = self.last_span {
                    self.rnote(pb, sp, "constraint of this kind");
                }
            }
        }
    }

    /// The 1-bit state argument that is 1 in the second solve of a call-ordered randomization.
    fn phase_node(&mut self, pb: &mut Pb<'d>) -> Node {
        if let Some(i) = pb.phase_arg {
            return Node::new(1, false, K::Arg(i));
        }
        let z = self.b.uint(1, 0);
        let n = self.state_arg(pb, z, 1, false);
        let K::Arg(i) = n.k else { unreachable!() };
        pb.phase_arg = Some(i);
        n
    }

    /// The random property `e` names as a whole (a scalar or an array).
    fn base_rand_ref(&self, pb: &Pb<'d>, e: Expression<'d>) -> Option<Vec<SymbolId>> {
        self.rand_ref(pb, e)
    }

    fn unique_items(&mut self, pb: &mut Pb<'d>, e: Expression<'d>, items: &mut Vec<Node>) {
        // a whole array contributes its elements
        if let Some(id) = self.rand_ref(pb, e)
            && let Some(p) = pb.tab.props.get(&id)
            && !p.dims.is_empty()
        {
            let n: u32 = p.dims.iter().map(|d| dim_len(*d)).product();
            let (first, w, s) = (p.first, p.w, p.signed);
            for k in 0..n {
                items.push(Node::new(w, s, K::Var(first + k)));
            }
            return;
        }
        if let Some(n) = self.rtr(pb, e) {
            items.push(n);
        }
    }

    fn rexpr_con(
        &mut self,
        pb: &mut Pb<'d>,
        e: Expression<'d>,
        soft: bool,
        guard: &Option<Node>,
        out: &mut Vec<Con>,
    ) {
        if e.kind() == EK::Dist {
            let Some(l) = e.dist_left() else { return };
            let Some(x) = self.rtr(pb, l) else { return };
            let mut items = Vec::new();
            for it in e.dist_items() {
                let v = it.value();
                let (lo, hi) = if v.kind() == EK::ValueRange {
                    let ops = v.operands();
                    if ops.len() != 2 {
                        continue;
                    }
                    let (Some(a), Some(b)) = (self.rtr(pb, ops[0]), self.rtr(pb, ops[1])) else {
                        return;
                    };
                    (a, Some(b))
                } else {
                    let Some(a) = self.rtr(pb, v) else { return };
                    (a, None)
                };
                let (wn, per_range) = match it.weight() {
                    Some(w) => {
                        let n = self.rtr(pb, w.expr);
                        let Some(n) = n else { return };
                        (n, w.kind == sv_lang::DistWeightKind::PerRange)
                    }
                    None => (Node::konst(32, false, 1), false),
                };
                items.push(DItem {
                    lo,
                    hi,
                    weight: wn,
                    per_range,
                });
            }
            if let Some(dw) = e.dist_default_weight() {
                let _ = dw;
            }
            out.push(Con::Dist {
                guard: guard.clone(),
                x,
                items,
            });
            return;
        }
        let Some(n) = self.rtr(pb, e) else { return };
        let n = Self::guarded(guard, Self::boolify(n));
        out.push(if soft { Con::Soft(n) } else { Con::Hard(n) });
    }

    /// `foreach (a[i, j])`, `foreach (a[i])` or (`row` is `a[row]`'s selector) `foreach (a[row][j])`
    /// over a multi-dimensional dynamic array whose row-length array is `k`.
    #[allow(clippy::too_many_arguments)]
    fn rforeach_jag(
        &mut self,
        pb: &mut Pb<'d>,
        k: u32,
        row: Option<Expression<'d>>,
        names: &[String],
        body: SemNode<'d>,
        guard: &Option<Node>,
        out: &mut Vec<Con>,
    ) {
        let mut syms: HashMap<String, SymbolId> = HashMap::new();
        collect_named(body, &mut syms);
        let sym_of = |n: Option<&String>| {
            n.filter(|n| !n.is_empty())
                .and_then(|n| syms.get(n).cloned())
        };
        // the loop over the rows (when the row is not selected) and over the row's elements
        let (row_var, col_var, has_col) = match row {
            None => (
                sym_of(names.first()),
                sym_of(names.get(1)),
                names.len() >= 2,
            ),
            Some(_) => (None, sym_of(names.first()), !names.is_empty()),
        };
        let row_slot = pb.next_slot;
        pb.next_slot += 1;
        let col_slot = pb.next_slot;
        pb.next_slot += 1;
        let row_node = match row {
            Some(sel) => match self.rtr(pb, sel) {
                Some(n) => n,
                None => return,
            },
            None => Node::new(32, true, K::Loop(row_slot)),
        };
        if let Some(v) = &row_var {
            pb.loop_slots.insert(v.clone(), row_slot);
        }
        if let Some(v) = &col_var {
            pb.loop_slots.insert(v.clone(), col_slot);
        }
        let mut inner = Vec::new();
        self.rcon(pb, body, guard, &mut inner);
        if let Some(v) = &row_var {
            pb.loop_slots.remove(v);
        }
        if let Some(v) = &col_var {
            pb.loop_slots.remove(v);
        }
        let per_row = if has_col {
            vec![Con::ForeachRow {
                arr: k + 1,
                row: row_node.clone(),
                slot: col_slot,
                body: inner,
            }]
        } else {
            inner
        };
        if row.is_some() {
            out.extend(per_row);
        } else {
            out.push(Con::Foreach {
                arr: k,
                slot: row_slot,
                body: per_row,
            });
        }
    }

    fn rforeach(
        &mut self,
        pb: &mut Pb<'d>,
        con: Constraint<'d>,
        guard: &Option<Node>,
        out: &mut Vec<Con>,
    ) {
        let kids = con.children();
        let Some(arr) = kids.first().and_then(|c| c.as_expression()) else {
            return;
        };
        let Some(body) = kids.iter().rfind(|c| c.as_constraint().is_some()).copied() else {
            return;
        };
        let text = self.con_text(con);
        // `foreach ( a [ i , j ] )`: the loop variable names (empty: not iterated)
        // (`foreach (m[i][j])` selects the sub-array `m[i]` and iterates it: the last bracket
        // group holds the loop variables)
        let names: Vec<String> = {
            let mut groups: Vec<Vec<String>> = Vec::new();
            if let Some(start) = text.find('[') {
                let mut depth = 0i32;
                let mut cur = String::new();
                let mut names = Vec::new();
                for ch in text[start..].chars() {
                    match ch {
                        '[' => {
                            depth += 1;
                            if depth > 1 {
                                cur.push(ch);
                            }
                        }
                        ']' => {
                            depth -= 1;
                            if depth == 0 {
                                names.push(std::mem::take(&mut cur).trim().to_string());
                                groups.push(std::mem::take(&mut names));
                                continue;
                            }
                            cur.push(ch);
                        }
                        ',' if depth == 1 => {
                            names.push(std::mem::take(&mut cur).trim().to_string())
                        }
                        // the group list ends at the `)` that closes `foreach (`
                        ')' if depth == 0 => break,
                        _ if depth > 0 => cur.push(ch),
                        _ => {}
                    }
                }
            }
            groups.pop().unwrap_or_default()
        };
        // the array, or a sub-array `m[i]` of a multi-dimensional fixed array (the dimensions
        // already selected are skipped)
        let (id, skip) =
            match self.rand_ref(pb, arr) {
                Some(id) => (id, 0usize),
                None => {
                    let mut cur = arr;
                    let mut depth = 0usize;
                    while cur.kind() == EK::ElementSelect
                        && let Some(b) = cur.select_value()
                    {
                        cur = b;
                        depth += 1;
                    }
                    match self.rand_ref(pb, cur) {
                        // `foreach (m[i][j])` of a multi-dimensional dynamic array
                        Some(id)
                            if depth == 1
                                && let Some(k) = pb.tab.props.get(&id).and_then(|p| p.dyn_arr)
                                && matches!(
                                    pb.tab.arrays[k as usize].jag,
                                    Some(JagRole::Rows { .. })
                                ) =>
                        {
                            if let Some(sel) = arr.selector() {
                                self.rforeach_jag(pb, k, Some(sel), &names, body, guard, out);
                            }
                            return;
                        }
                        Some(id)
                            if depth > 0
                                && pb.tab.props.get(&id).is_some_and(|p| {
                                    p.dyn_arr.is_none() && p.dims.len() > depth
                                }) =>
                        {
                            (id, depth)
                        }
                        _ => {
                            self.rnote(pb, arr.source_range(), "foreach over this array");
                            return;
                        }
                    }
                }
            };
        if let Some(k) = pb.tab.props.get(&id).and_then(|p| p.dyn_arr)
            && matches!(pb.tab.arrays[k as usize].jag, Some(JagRole::Rows { .. }))
        {
            if skip == 0 {
                self.rforeach_jag(pb, k, None, &names, body, guard, out);
            } else {
                self.rnote(pb, arr.source_range(), "foreach over this array");
            }
            return;
        }
        if let Some(k) = pb.tab.props.get(&id).and_then(|p| p.dyn_arr) {
            // a dynamic array: the loop is unrolled when the size is known
            let mut syms: HashMap<String, SymbolId> = HashMap::new();
            collect_named(body, &mut syms);
            let slot = pb.next_slot;
            pb.next_slot += 1;
            let var = names
                .first()
                .filter(|n| !n.is_empty())
                .and_then(|n| syms.get(n).cloned());
            let assoc = pb.tab.arrays[k as usize].assoc;
            if let Some(v) = &var {
                pb.loop_slots.insert(v.clone(), slot);
                if assoc {
                    pb.assoc_syms.insert(v.clone());
                    pb.assoc_arr.insert(v.clone(), k);
                }
            }
            let mut inner = Vec::new();
            self.rcon(pb, body, guard, &mut inner);
            if let Some(v) = &var {
                pb.loop_slots.remove(v);
                pb.assoc_syms.remove(v);
                pb.assoc_arr.remove(v);
            }
            out.push(Con::Foreach {
                arr: k,
                slot,
                body: inner,
            });
            return;
        }
        let dims = pb
            .tab
            .props
            .get(&id)
            .map(|p| p.dims[skip.min(p.dims.len())..].to_vec())
            .unwrap_or_default();
        // find the loop variable symbols by name in the body
        let mut syms: HashMap<String, SymbolId> = HashMap::new();
        collect_named(body, &mut syms);
        let vars: Vec<Option<SymbolId>> = names
            .iter()
            .map(|n| {
                if n.is_empty() {
                    None
                } else {
                    syms.get(n).cloned()
                }
            })
            .collect();
        let counts: Vec<u32> = dims.iter().map(|d| dim_len(*d)).collect();
        let mut pos = vec![0u32; counts.len().min(vars.len())];
        if counts.is_empty() || pos.is_empty() {
            return;
        }
        loop {
            for (k, v) in vars.iter().enumerate().take(pos.len()) {
                if let Some(s) = v {
                    pb.loops
                        .insert(s.clone(), i128::from(dim_at(dims[k], pos[k])));
                }
            }
            self.rcon(pb, body, guard, out);
            // next position
            let mut k = pos.len();
            loop {
                if k == 0 {
                    for v in vars.iter().flatten() {
                        pb.loops.remove(v);
                    }
                    return;
                }
                k -= 1;
                pos[k] += 1;
                if pos[k] < counts[k] {
                    break;
                }
                pos[k] = 0;
            }
        }
    }
}

/// The named values below `n` by name (to find a `foreach` loop variable's symbol).
fn collect_named<'d>(n: SemNode<'d>, out: &mut HashMap<String, SymbolId>) {
    if let Some(e) = n.as_expression()
        && e.kind() == EK::NamedValue
        && let Some(s) = e.referenced_symbol()
    {
        out.entry(s.name().to_string()).or_insert_with(|| s.id());
    }
    for c in n.children() {
        collect_named(c, out);
    }
}

// ---------------------------------------------------------------------------------------------
// Glue.
// ---------------------------------------------------------------------------------------------

impl<'x, 'a, 'd, 't> Lower<'x, 'a, 'd, 't> {
    fn str_ty(&mut self) -> TypeId {
        self.b.types().string()
    }

    fn pack(&mut self, vals: &[ValueId]) -> ValueId {
        let st = self.str_ty();
        let args = vals.iter().map(|v| Arg::Val(*v)).collect();
        self.sys_emit(st, SysFn::RandPack, args)
    }

    /// The field of the base-most class above `c` holding a hidden string property.
    fn hidden_field(&self, c: ClassId, which: u8) -> Option<carc_ir::FieldId> {
        let m = match which {
            0 => &self.cx.classes.rc,
            1 => &self.cx.classes.rm,
            _ => &self.cx.classes.cm,
        };
        self.cx.classes.root_field(c, m)
    }

    /// The string of mode bits (`vars`: `rand_mode`, else `constraint_mode`) of `obj`, or the one
    /// all instances share for a `static` member (18.8, 18.9).
    fn mode_str_place(&self, obj: ValueId, c: ClassId, vars: bool, stat: bool) -> Option<Place> {
        if stat {
            let m = if vars {
                &self.cx.classes.srm
            } else {
                &self.cx.classes.scm
            };
            let (cc, i) = self.cx.classes.root_static(c, m)?;
            Some(Place::ClassStatic(cc, i))
        } else {
            let f = self.hidden_field(c, if vars { 1 } else { 2 })?;
            Some(Place::ClassField(obj, f))
        }
    }

    /// The mode bit at `idx` as a 1-bit value (1 when the design keeps no mode bits).
    fn mode_bit_of(
        &mut self,
        obj: ValueId,
        c: ClassId,
        vars: bool,
        stat: bool,
        idx: u64,
    ) -> ValueId {
        let Some(place) = self.mode_str_place(obj, c, vars, stat) else {
            return self.b.uint(1, 1);
        };
        let st = self.str_ty();
        let sv = self.b.read(place, st);
        let idx = self.b.uint(32, idx);
        let bt = self.b.types().bits(1, false, false);
        self.sys_emit(
            bt,
            SysFn::RandMode { set: false },
            vec![Arg::Val(sv), Arg::Val(idx)],
        )
    }

    /// The user-defined (or inherited) `pre_randomize`/`post_randomize` of class `c`, as a call.
    fn rand_hook(&mut self, c: ClassId, name: &str, this: ValueId) {
        let mut cur = Some(c);
        while let Some(k) = cur {
            if let Some(id) = self.cx.classes.own.get(&(k, name.to_string())).cloned()
                && let Some(m) = self.cx.classes.method.get(&id).copied()
            {
                let void = self.b.types().void();
                let callee = match m.slot {
                    Some(s) => Callee::Virtual(this, s),
                    None => Callee::Method(this, m.class, m.func),
                };
                self.b.emit(
                    void,
                    Op::Call {
                        callee,
                        args: vec![],
                    },
                );
                return;
            }
            cur = self.cx.classes.base[k.index()];
        }
    }

    /// Does the class `c` (or a base) define the user hook `name`?
    fn has_hook(&self, c: ClassId, name: &str) -> bool {
        let mut cur = Some(c);
        while let Some(k) = cur {
            if self.cx.classes.own.contains_key(&(k, name.to_string())) {
                return true;
            }
            cur = self.cx.classes.base[k.index()];
        }
        false
    }

    /// Call the hook `name` of the class of every non-null element of the array of handles at
    /// `arr` (type `aty`).
    fn elem_hooks(&mut self, arr: &Place, aty: TypeId, cls: ClassId, name: &str, assoc: bool) {
        let Some(elem) = self.arr_elem(aty) else {
            return;
        };
        let bt = self.b.types().bits(1, false, false);
        let arr2 = arr.clone();
        self.each_elem(arr, aty, assoc, |lw, i, _| {
            let h = lw.b.read(BodyBuilder::index(arr2.clone(), i), elem);
            let null = lw.b.konst(elem, Const::Null);
            let isnull = lw.handle_compare(h, null, false, bt);
            let (call, skip) = (lw.b.new_block(), lw.b.new_block());
            lw.b.branch(isnull, skip, call);
            lw.b.switch_to(call);
            lw.rand_hook(cls, name, h);
            lw.b.jump(skip);
            lw.b.switch_to(skip);
        });
    }

    /// Resolve the nested object reached from `this` through the handles `via`: the handle is
    /// left in a local, with a flag that says whether every handle on the way was non-null.
    fn nested_handle(&mut self, this: ValueId, via: &[SSym<'d>]) -> NestedH {
        let bt = self.b.types().bits(1, false, false);
        let last = *via.last().expect("a handle chain");
        let (cid, _, hty) = self.cx.classes.field[&last.id()];
        let _ = cid;
        let cls = match self.b.types().get(hty) {
            carc_ir::Type::Class(c) => *c,
            _ => unreachable!("a rand handle has a class type"),
        };
        let hl = self.b.local("$nh", hty);
        let pres = self.b.local("$np", bt);
        let zero = self.b.uint(1, 0);
        self.b.write(Place::Local(pres), zero, WriteKind::Blocking);
        let done = self.b.new_block();
        let mut cur = this;
        for h in via {
            let (_, fid, fty) = self.cx.classes.field[&h.id()];
            let hv = self.this_read(cur, fid, fty);
            let null = self.b.konst(fty, Const::Null);
            let isnull = self.handle_compare(hv, null, false, bt);
            let cont = self.b.new_block();
            self.b.branch(isnull, done, cont);
            self.b.switch_to(cont);
            cur = hv;
        }
        self.b.write(Place::Local(hl), cur, WriteKind::Blocking);
        let one = self.b.uint(1, 1);
        self.b.write(Place::Local(pres), one, WriteKind::Blocking);
        self.b.jump(done);
        self.b.switch_to(done);
        NestedH { hl, pres, hty, cls }
    }

    /// Run `f` only when the nested object is present; a value of `w` bits (0 when absent).
    fn when_present(
        &mut self,
        nh: &NestedH,
        w: u32,
        sg: bool,
        f: impl FnOnce(&mut Self, ValueId) -> ValueId,
    ) -> ValueId {
        let t = self.b.types().bits(w, sg, false);
        let tmp = self.b.local("$nv", t);
        let z = self.b.uint(w.max(1), 0);
        let z = self.convert(z, t);
        self.b.write(Place::Local(tmp), z, WriteKind::Blocking);
        let (thenb, joinb) = (self.b.new_block(), self.b.new_block());
        let bt1 = self.b.types().bits(1, false, false);
        let p = self.b.read(Place::Local(nh.pres), bt1);
        self.b.branch(p, thenb, joinb);
        self.b.switch_to(thenb);
        let h = self.b.read(Place::Local(nh.hl), nh.hty);
        let v = f(self, h);
        let v = self.convert(v, t);
        self.b.write(Place::Local(tmp), v, WriteKind::Blocking);
        self.b.jump(joinb);
        self.b.switch_to(joinb);
        self.b.read(Place::Local(tmp), t)
    }

    /// Read the field `fid` of `this`.
    fn this_read(&mut self, this: ValueId, fid: carc_ir::FieldId, ty: TypeId) -> ValueId {
        self.b.read(Place::ClassField(this, fid), ty)
    }

    /// The place of one element of a random property of `this`.
    fn elem_place(&mut self, this: ValueId, fid: Fld, fpath: &[u32], path: &[i32]) -> Place {
        let mut p = fid.place(this);
        for &f in fpath {
            p = Place::Field(Box::new(p), f);
        }
        for &i in path {
            let iv = self.b.sint(32, i64::from(i));
            p = BodyBuilder::index(p, iv);
        }
        p
    }
}

/// Where a random property lives: a field of the object, or a `static` of its class.
#[derive(Clone, Copy)]
enum Fld {
    Inst(carc_ir::FieldId),
    Stat(ClassId, u32),
}

impl Fld {
    fn place(self, this: ValueId) -> Place {
        match self {
            Fld::Inst(f) => Place::ClassField(this, f),
            Fld::Stat(c, i) => Place::ClassStatic(c, i),
        }
    }
}

/// A nested object (see `Nested`) resolved at run time.
#[derive(Clone, Copy)]
struct NestedH {
    hl: LocalId,
    pres: LocalId,
    hty: TypeId,
    cls: ClassId,
}

/// The hidden virtual `randomize` method of a class.
pub(crate) fn rand_method<'d>(
    cx: &mut Cx<'_, 'd>,
    types: &mut TypeTable,
    ci: &ClassInfo<'d>,
) -> (Func, carc_ir::Body) {
    let b = BodyBuilder::new(types);
    let mut lw = Lower::new(cx, b);
    let this_l = lw.b.param("this", ci.ty, ArgDir::Input);
    let st = lw.b.types().string();
    let inl_l = lw.b.param("inl", st, ArgDir::Input);
    let iargs_l = lw.b.param("iargs", st, ArgDir::Input);
    lw.this = Some((this_l, ci.ty));
    lw.cur_class = Some(ci.id);
    lw.cur_class_sym = Some(ci.sym);
    let int_t = lw.b.types().bits(32, true, false);
    let this = lw.b.read(Place::Local(this_l), ci.ty);
    lw.rand_hook(ci.id, "pre_randomize", this);

    let tab = lw.var_table(ci.sym);
    let (blocks, _names) = lw.class_blocks(ci.sym);
    // an explicit `this` in a constraint names the object being randomized
    for blk in &blocks {
        if let Some(tv) = blk.sym.constraint_block_this_var() {
            lw.locals.insert(tv.id(), (this_l, ci.ty));
        }
    }
    // the objects solved together with this one (18.5.8): resolved once, with their hooks
    let nested_info: Vec<(Vec<SSym<'d>>, SSym<'d>)> = tab
        .nested
        .iter()
        .map(|n| (n.via.clone(), n.class))
        .collect();
    let nested_ids: Vec<Vec<SymbolId>> = nested_info
        .iter()
        .map(|(v, _)| v.iter().map(|h| h.id()).collect())
        .collect();
    let mut nhs: Vec<NestedH> = Vec::new();
    for (via, _) in &nested_info {
        let nh = lw.nested_handle(this, via);
        nhs.push(nh);
    }
    for nh in &nhs {
        lw.when_present(nh, 1, false, |lw, h| {
            lw.rand_hook(nh.cls, "pre_randomize", h);
            lw.b.uint(1, 0)
        });
    }
    // the objects in arrays of handles are randomized with this one (18.4): their hooks run too
    let elem_hook_arrays: Vec<(carc_ir::FieldId, TypeId, ClassId, bool)> = tab
        .groups
        .iter()
        .filter_map(|g| {
            let cls = g.cls?;
            let cid = *lw.cx.classes.id.get(&cls.id())?;
            let &(_, fid, fty) = lw.cx.classes.field.get(&g.prop.id())?;
            Some((fid, fty, cid, g.assoc))
        })
        .collect();
    for &(fid, fty, cid, assoc) in &elem_hook_arrays {
        if lw.has_hook(cid, "pre_randomize") {
            lw.elem_hooks(
                &Place::ClassField(this, fid),
                fty,
                cid,
                "pre_randomize",
                assoc,
            );
        }
    }
    let mut pb = Pb::new(tab);
    pb.degrade = true;
    pb.defer_ok = true;
    // variables and their state arguments
    let nvars = pb.tab.vars.len();
    let mut cur_args: Vec<u32> = Vec::new();
    let mut prop_mode: HashMap<(usize, usize), u32> = HashMap::new();
    let cm_f = lw.hidden_field(ci.id, 2);
    let rc_f = lw.hidden_field(ci.id, 0);
    let field_of =
        |lw: &Lower<'_, '_, 'd, '_>, prop: SSym<'d>| lw.cx.classes.field.get(&prop.id()).copied();
    let fld_of = |lw: &Lower<'_, '_, 'd, '_>, prop: SSym<'d>| {
        lw.cx
            .classes
            .field
            .get(&prop.id())
            .map(|&(_, f, t)| (Fld::Inst(f), t))
            .or_else(|| {
                lw.cx
                    .classes
                    .stat
                    .get(&prop.id())
                    .map(|&(c, i, t)| (Fld::Stat(c, i), t))
            })
    };
    let mut var_fields: Vec<Option<(Fld, TypeId)>> = Vec::new();
    for i in 0..nvars {
        let (prop, pidx, path, w, s, randc, size_of, ni, fpath) = {
            let v = &pb.tab.vars[i];
            let ids: Vec<SymbolId> = v.via.iter().map(|h| h.id()).collect();
            (
                v.prop,
                v.pidx,
                v.path.clone(),
                v.w,
                v.signed,
                v.randc,
                v.size_of,
                nested_ids
                    .iter()
                    .position(|n| *n == ids)
                    .filter(|_| !v.via.is_empty()),
                v.fpath.clone(),
            )
        };
        let Some((fid, fty)) = fld_of(&lw, prop) else {
            var_fields.push(None);
            continue;
        };
        let fty = leaf_type(&mut lw, fty, &fpath);
        var_fields.push(Some((fid, fty)));
        // current value
        let ety = elem_type(&mut lw, fty, path.len());
        let cur = if let Some(ni) = ni {
            lw.when_present(&nhs[ni], w, s, |lw, h| {
                let place = lw.elem_place(h, fid, &fpath, &path);
                if size_of.is_some() {
                    // the size variable of a dynamic array of the nested object
                    return lw.b.emit(
                        int_t,
                        Op::Agg {
                            op: carc_ir::AggOp::Size,
                            target: place,
                            args: Vec::new(),
                            with: None,
                        },
                    );
                }
                lw.b.read(place, ety)
            })
        } else if size_of.is_some() {
            let place = lw.elem_place(this, fid, &fpath, &path);
            // the size variable of a dynamic array: its current length
            lw.b.emit(
                int_t,
                Op::Agg {
                    op: carc_ir::AggOp::Size,
                    target: place,
                    args: Vec::new(),
                    with: None,
                },
            )
        } else {
            let place = lw.elem_place(this, fid, &fpath, &path);
            lw.b.read(place, ety)
        };
        let cur = if pb.tab.reals.contains(&i) {
            lw.real_to_fixed(cur)
        } else {
            cur
        };
        let curn = lw.state_arg(&mut pb, cur, w, s);
        let K::Arg(cur_idx) = curn.k else {
            unreachable!()
        };
        cur_args.push(cur_idx);
        // rand_mode bit of the property
        let mode_idx = *prop_mode
            .entry((ni.unwrap_or(usize::MAX), pidx))
            .or_insert_with(|| {
                let pstat = prop.variable_lifetime() == sv_lang::VariableLifetime::Static;
                let bit = match ni {
                    Some(ni) => {
                        let nh = nhs[ni];
                        lw.when_present(&nh, 1, false, |lw, h| {
                            lw.mode_bit_of(h, nh.cls, true, pstat, (pidx * 2) as u64)
                        })
                    }
                    None => lw.mode_bit_of(this, ci.id, true, pstat, (pidx * 2) as u64),
                };
                let inactive = match ni {
                    None => pb.tab.optional.contains(&pidx),
                    Some(_) => pb
                        .tab
                        .optional_via
                        .contains(&(pb.tab.vars[i].via.iter().map(|h| h.id()).collect(), pidx)),
                };
                let bit = if inactive { lw.b.uint(1, 0) } else { bit };
                let n = lw.state_arg(&mut pb, bit, 1, false);
                match n.k {
                    K::Arg(i) => i,
                    _ => 0,
                }
            });
        // an element of a fixed array and a member of a struct have a mode bit of their own
        // (18.8: `a[i].rand_mode(v)`)
        let elem_mode = ni.is_none()
            && size_of.is_none()
            && (!fpath.is_empty() || !path.is_empty())
            && !pb.tab.optional.contains(&pidx)
            && prop.variable_lifetime() != sv_lang::VariableLifetime::Static;
        let mode_idx = if elem_mode {
            let bit = lw.mode_bit_of(this, ci.id, true, false, 1 + 2 * i as u64);
            match lw.state_arg(&mut pb, bit, 1, false).k {
                K::Arg(a) => a,
                _ => mode_idx,
            }
        } else {
            mode_idx
        };
        // the size of an associative array stays what it is: no element is added or removed
        let mode_final = if size_of
            .is_some_and(|k| pb.tab.arrays[k as usize].assoc || pb.tab.arrays[k as usize].fixed)
        {
            let z = lw.b.uint(1, 0);
            match lw.state_arg(&mut pb, z, 1, false).k {
                K::Arg(i) => i,
                _ => mode_idx,
            }
        } else {
            mode_idx
        };
        pb.prog.vars.push(VarDecl {
            w,
            s,
            randc,
            cur: cur_idx,
            mode: Some(mode_final),
            size_of,
        });
    }
    // dynamic arrays and queues: their elements are solver variables created at run time
    let narr = pb.tab.arrays.len();
    for k in 0..narr {
        let (prop, pidx, w, sg, size_var) = {
            let a = &pb.tab.arrays[k];
            (a.prop, a.pidx, a.w, a.signed, a.size_var)
        };
        let Some((_, fid, fty)) = field_of(&lw, prop) else {
            continue;
        };
        let fp = pb.tab.arrays[k].fpath.clone();
        let (aplace, fty) = if fp.is_empty() {
            (Place::ClassField(this, fid), fty)
        } else {
            let pl = lw.elem_place(this, Fld::Inst(fid), &fp, &[]);
            (pl, leaf_type(&mut lw, fty, &fp))
        };
        let ani = {
            let ids: Vec<SymbolId> = pb.tab.arrays[k].via.iter().map(|h| h.id()).collect();
            nested_ids
                .iter()
                .position(|n| *n == ids)
                .filter(|_| !ids.is_empty())
        };
        let arr_v = if let Some(ni) = ani {
            // a dynamic array of a nested object: empty while the object is absent
            let nh = nhs[ni];
            let tmp = lw.b.local("$na", fty);
            let (thenb, joinb) = (lw.b.new_block(), lw.b.new_block());
            let bt1 = lw.b.types().bits(1, false, false);
            let p = lw.b.read(Place::Local(nh.pres), bt1);
            lw.b.branch(p, thenb, joinb);
            lw.b.switch_to(thenb);
            let h = lw.b.read(Place::Local(nh.hl), nh.hty);
            let v = lw.this_read(h, fid, fty);
            lw.b.write(Place::Local(tmp), v, WriteKind::Blocking);
            lw.b.jump(joinb);
            lw.b.switch_to(joinb);
            lw.b.read(Place::Local(tmp), fty)
        } else if let Some(role) = pb.tab.arrays[k].jag {
            match role {
                JagRole::Rows { .. } => lw.jag_rows_gather(&aplace, fty),
                JagRole::Elems { .. } => lw.jag_elems_gather(&aplace, fty),
            }
        } else if pb.tab.arrays[k].inner.is_some() {
            lw.assoc2_gather(&aplace, fty)
        } else if !pb.tab.arrays[k].steps.is_empty() {
            let steps = pb.tab.arrays[k].steps.clone();
            let assoc = pb.tab.arrays[k].assoc;
            lw.col_gather(&aplace, fty, &steps, w, assoc)
        } else if pb.tab.arrays[k].assoc {
            lw.assoc_gather(&aplace, fty)
        } else if !fp.is_empty() {
            lw.b.read(aplace.clone(), fty)
        } else {
            lw.this_read(this, fid, fty)
        };
        let (w, sg) = match pb.tab.arrays[k].jag {
            // the row lengths are `int`s
            Some(JagRole::Rows { .. }) => (32, false),
            _ => (w, sg),
        };
        pb.prog.args.push((w | carcilator_rt::solve::ARG_ARRAY, sg));
        pb.args.push(arr_v);
        let cur = (pb.args.len() - 1) as u32;
        let mut mode = prop_mode.get(&(ani.unwrap_or(usize::MAX), pidx)).copied();
        let (rows, is_rows, fixed_row) = match pb.tab.arrays[k].jag {
            Some(JagRole::Rows { inner_fixed }) => {
                if inner_fixed.is_some() {
                    // fixed-size rows: the lengths never change
                    let z = lw.b.uint(1, 0);
                    if let K::Arg(i) = lw.state_arg(&mut pb, z, 1, false).k {
                        mode = Some(i);
                    }
                }
                (None, true, inner_fixed)
            }
            Some(JagRole::Elems { rows }) => (Some(rows), false, None),
            None => (None, false, None),
        };
        pb.prog.arrays.push(carcilator_rt::solve::ArrDecl {
            w,
            s: sg,
            size_var,
            cur,
            mode,
            rows,
            is_rows,
            fixed_row,
        });
    }
    // a random enum takes only its members
    {
        let mut cons = Vec::new();
        for i in 0..nvars {
            let (pid, w, sg, is_size) = {
                let v = &pb.tab.vars[i];
                (v.ekey.clone(), v.w, v.signed, v.size_of.is_some())
            };
            if is_size {
                continue;
            }
            let Some(vals) = pb.tab.enums.get(&pid) else {
                continue;
            };
            let Some(mode) = pb.prog.vars.get(i).and_then(|d| d.mode) else {
                continue;
            };
            let items = vals
                .iter()
                .map(|v| Item::Val(Node::konst(w, sg, *v)))
                .collect();
            let member = Node::new(
                1,
                false,
                K::Inside(Box::new(Node::new(w, sg, K::Var(i as u32))), items),
            );
            let on = Node::new(1, false, K::Arg(mode));
            cons.push(Con::Hard(Node::bin(Bin::Impl, 1, false, on, member)));
        }
        // the elements of an enum array too
        for k in 0..narr {
            let (pid, w, sg, pidx) = {
                let a = &pb.tab.arrays[k];
                (a.ekey.clone(), a.w, a.signed, a.pidx)
            };
            let Some(vals) = pb.tab.enums.get(&pid).cloned() else {
                continue;
            };
            if matches!(pb.tab.arrays[k].jag, Some(JagRole::Rows { .. })) {
                continue;
            }
            let ids: Vec<SymbolId> = pb.tab.arrays[k].via.iter().map(|h| h.id()).collect();
            let ani = nested_ids
                .iter()
                .position(|n| *n == ids)
                .filter(|_| !ids.is_empty());
            let Some(mode) = prop_mode.get(&(ani.unwrap_or(usize::MAX), pidx)).copied() else {
                continue;
            };
            let slot = pb.next_slot;
            pb.next_slot += 1;
            let elem = Node::new(
                w,
                sg,
                K::Elem(k as u32, Box::new(Node::new(32, true, K::Loop(slot)))),
            );
            let items = vals
                .iter()
                .map(|v| Item::Val(Node::konst(w, sg, *v)))
                .collect();
            let member = Node::new(1, false, K::Inside(Box::new(elem), items));
            let on = Node::new(1, false, K::Arg(mode));
            cons.push(Con::Foreach {
                arr: k as u32,
                slot,
                body: vec![Con::Hard(Node::bin(Bin::Impl, 1, false, on, member))],
            });
        }
        if !cons.is_empty() {
            pb.prog.blocks.push(Block {
                en: None,
                cons,
                label: None,
            });
        }
    }
    // constraint blocks
    let mut warn_msgs: Vec<String> = Vec::new();
    for blk in &blocks {
        let en = if cm_f.is_some() {
            let bstat = blk
                .sym
                .constraint_block_flags()
                .contains(sv_lang::ConstraintBlockFlags::STATIC);
            let bit = lw.mode_bit_of(this, ci.id, false, bstat, (blk.cm * 2) as u64);
            Some(lw.state_arg(&mut pb, bit, 1, false))
        } else {
            None
        };
        let Some(tree) = blk.sym.constraint_block_constraints() else {
            continue;
        };
        let mut cons = Vec::new();
        lw.rcon(&mut pb, tree, &None, &mut cons);
        if pb.bad {
            // the block cannot be solved: leave it out and say so when the class is randomized
            pb.bad = false;
            let why = pb.msgs.drain(..).collect::<Vec<_>>().join("; ");
            warn_msgs.push(format!(
                "randomize(): constraint '{}' ignored: unsupported {why}",
                blk.sym.name()
            ));
            continue;
        }
        let label = lw.block_label(blk.sym, Some(tree));
        pb.prog.blocks.push(Block { en, cons, label });
    }
    // the constraints of the class of the elements of an array of handles apply to every element
    // (18.5.8): the members they name are the columns at the loop position
    for g in 0..pb.tab.groups.len() {
        let (Some(cls), m, col0) = (
            pb.tab.groups[g].cls,
            pb.tab.groups[g].prop,
            pb.tab.groups[g].cols[0],
        ) else {
            continue;
        };
        let (eblocks, _) = lw.class_blocks(cls);
        for blk in &eblocks {
            let Some(tree) = blk.sym.constraint_block_constraints() else {
                continue;
            };
            let slot = pb.next_slot;
            pb.next_slot += 1;
            pb.prefix = vec![m.id()];
            pb.cur_elem = Some(slot);
            let mut cons = Vec::new();
            lw.rcon(&mut pb, tree, &None, &mut cons);
            pb.prefix.clear();
            pb.cur_elem = None;
            if pb.bad {
                pb.bad = false;
                let why = pb.msgs.drain(..).collect::<Vec<_>>().join("; ");
                warn_msgs.push(format!(
                    "randomize(): constraint '{}' ignored: unsupported {why}",
                    blk.sym.name()
                ));
                continue;
            }
            let label = lw.block_label(blk.sym, Some(tree));
            pb.prog.blocks.push(Block {
                en: None,
                cons: vec![Con::Foreach {
                    arr: col0,
                    slot,
                    body: cons,
                }],
                label,
            });
        }
    }
    // the constraints of the nested objects (18.5.8) join the same system
    let main_blocks = pb.prog.blocks.len();
    let mut nested_ranges: Vec<(usize, usize)> = Vec::with_capacity(nested_info.len());
    for (ni, (via, cls)) in nested_info.iter().enumerate() {
        let nh = nhs[ni];
        let (nblocks, _) = lw.class_blocks(*cls);
        let ncm_f = lw.hidden_field(nh.cls, 2);
        let a0 = pb.args.len();
        let (thenb, joinb) = (lw.b.new_block(), lw.b.new_block());
        let bt1 = lw.b.types().bits(1, false, false);
        let pr = lw.b.read(Place::Local(nh.pres), bt1);
        lw.b.branch(pr, thenb, joinb);
        lw.b.switch_to(thenb);
        let h = lw.b.read(Place::Local(nh.hl), nh.hty);
        let hloc = lw.b.local("$nthis", nh.hty);
        lw.b.write(Place::Local(hloc), h, WriteKind::Blocking);
        let saved = (lw.this, lw.cur_class, lw.cur_class_sym);
        lw.this = Some((hloc, nh.hty));
        lw.cur_class = Some(nh.cls);
        lw.cur_class_sym = Some(*cls);
        pb.prefix = via.iter().map(|v| v.id()).collect();
        pb.cur_nested = Some(ni);
        let mut staged: Vec<Block> = Vec::new();
        for blk in &nblocks {
            if let Some(tv) = blk.sym.constraint_block_this_var() {
                lw.locals.insert(tv.id(), (hloc, nh.hty));
            }
            let en = ncm_f.map(|_| {
                let bstat = blk
                    .sym
                    .constraint_block_flags()
                    .contains(sv_lang::ConstraintBlockFlags::STATIC);
                let bit = lw.mode_bit_of(h, nh.cls, false, bstat, (blk.cm * 2) as u64);
                lw.state_arg(&mut pb, bit, 1, false)
            });
            let Some(tree) = blk.sym.constraint_block_constraints() else {
                continue;
            };
            let mut cons = Vec::new();
            lw.rcon(&mut pb, tree, &None, &mut cons);
            if pb.bad {
                pb.bad = false;
                let why = pb.msgs.drain(..).collect::<Vec<_>>().join("; ");
                warn_msgs.push(format!(
                    "randomize(): constraint '{}' ignored: unsupported {why}",
                    blk.sym.name()
                ));
                continue;
            }
            let label = lw.block_label(blk.sym, Some(tree));
            staged.push(Block { en, cons, label });
        }
        pb.prefix.clear();
        pb.cur_nested = None;
        (lw.this, lw.cur_class, lw.cur_class_sym) = saved;
        // values made inside the branch are spilled to locals for the code after the join
        let mut spills = Vec::new();
        for i in a0..pb.args.len() {
            let v = pb.args[i];
            let t = lw.b.ty(v);
            let l = lw.b.local("$ns", t);
            lw.b.write(Place::Local(l), v, WriteKind::Blocking);
            spills.push((i, l, t));
        }
        lw.b.jump(joinb);
        lw.b.switch_to(joinb);
        for (i, l, t) in spills {
            pb.args[i] = lw.b.read(Place::Local(l), t);
        }
        let s0 = pb.prog.blocks.len();
        pb.prog.blocks.extend(staged);
        nested_ranges.push((s0, pb.prog.blocks.len()));
    }
    // 18.5.13.1: the constraints of a contained object rank below all those of its container,
    // and below those of the objects whose handles are declared earlier... (the later handle
    // wins), so the blocks run lowest priority first: a post-order walk of the handle tree
    // (the nested objects come in declaration order, parents first), then the container's own
    if !nested_ranges.is_empty() {
        let tail: Vec<Block> = pb.prog.blocks.split_off(main_blocks);
        let mut order: Vec<usize> = Vec::new();
        let mut open: Vec<usize> = Vec::new();
        let is_prefix = |p: &[SSym<'d>], q: &[SSym<'d>]| {
            p.len() < q.len() && p.iter().zip(q).all(|(a, b)| a.id() == b.id())
        };
        for ni in 0..nested_info.len() {
            while let Some(&top) = open.last() {
                if is_prefix(&nested_info[top].0, &nested_info[ni].0) {
                    break;
                }
                order.push(top);
                open.pop();
            }
            open.push(ni);
        }
        while let Some(top) = open.pop() {
            order.push(top);
        }
        let mut reordered: Vec<Block> = Vec::with_capacity(tail.len());
        for ni in order {
            let (a, b) = nested_ranges[ni];
            reordered.extend(tail[a - main_blocks..b - main_blocks].iter().cloned());
        }
        let head: Vec<Block> = std::mem::take(&mut pb.prog.blocks);
        pb.prog.blocks = reordered;
        pb.prog.blocks.extend(head);
    }
    // a constraint the solver cannot take is a build error: randomize() must never succeed with
    // a constraint ignored
    for m in &warn_msgs {
        let sp = lw.last_span.unwrap_or_default();
        lw.unsup(sp, m);
    }
    // 18.5.12: constraints on the value of a function call with random arguments are solved in a
    // second pass, with the arguments fixed to the values of the first
    let two_phase = !pb.calls.is_empty();
    let mut args_b: Vec<ValueId> = Vec::new();
    if two_phase {
        let frozen: Vec<u32> = pb
            .frozen
            .iter()
            .copied()
            .filter(|v| (*v as usize) < nvars)
            .collect();
        for &v in &frozen {
            let old = pb.prog.vars[v as usize].mode;
            let init = match old {
                Some(i) => pb.args[i as usize],
                None => lw.b.uint(1, 1),
            };
            pb.prog.args.push((1, false));
            pb.args.push(init);
            pb.prog.vars[v as usize].mode = Some((pb.args.len() - 1) as u32);
        }
        args_b = pb.args.clone();
        let zero = lw.b.uint(1, 0);
        let one = lw.b.uint(1, 1);
        for &v in &frozen {
            if let Some(m) = pb.prog.vars[v as usize].mode {
                args_b[m as usize] = zero;
            }
        }
        if let Some(ph) = pb.phase_arg {
            args_b[ph as usize] = one;
        }
    }
    let text = pb.prog.to_text();
    for phase in 0..(if two_phase { 2 } else { 1 }) {
        if phase == 1 {
            // the frozen variables hold the first solution now; evaluate the calls on it
            let frozen: Vec<u32> = pb
                .frozen
                .iter()
                .copied()
                .filter(|v| (*v as usize) < nvars)
                .collect();
            for v in frozen {
                let Some((fid, fty)) = var_fields[v as usize] else {
                    continue;
                };
                let (w, sg, path, ni, fpath) = {
                    let rv = &pb.tab.vars[v as usize];
                    let ids: Vec<SymbolId> = rv.via.iter().map(|h| h.id()).collect();
                    (
                        rv.w,
                        rv.signed,
                        rv.path.clone(),
                        nested_ids
                            .iter()
                            .position(|n| *n == ids)
                            .filter(|_| !rv.via.is_empty()),
                        rv.fpath.clone(),
                    )
                };
                let ety = elem_type(&mut lw, fty, path.len());
                let bt = lw.b.types().bits(w, sg, false);
                let cur = match ni {
                    Some(ni) => lw.when_present(&nhs[ni], w, sg, |lw, h| {
                        let place = lw.elem_place(h, fid, &fpath, &path);
                        lw.b.read(place, ety)
                    }),
                    None => {
                        let place = lw.elem_place(this, fid, &fpath, &path);
                        let cur = lw.b.read(place, ety);
                        lw.convert(cur, bt)
                    }
                };
                args_b[cur_args[v as usize] as usize] = cur;
            }
            let calls = pb.calls.clone();
            for (ce, idx, cn) in calls {
                let (w, sg) = pb.prog.args[idx as usize];
                let bt = lw.b.types().bits(w, sg, false);
                args_b[idx as usize] = match cn {
                    None => {
                        let val = lw.expr(ce);
                        lw.convert(val, bt)
                    }
                    Some(ni) => {
                        // a call in the constraints of a nested object runs on that object
                        let (nh, ncls) = (nhs[ni], nested_info[ni].1);
                        lw.when_present(&nh, w, sg, |lw, h| {
                            let hloc = lw.b.local("$nthis", nh.hty);
                            lw.b.write(Place::Local(hloc), h, WriteKind::Blocking);
                            let saved = (lw.this, lw.cur_class, lw.cur_class_sym);
                            lw.this = Some((hloc, nh.hty));
                            lw.cur_class = Some(nh.cls);
                            lw.cur_class_sym = Some(ncls);
                            let val = lw.expr(ce);
                            (lw.this, lw.cur_class, lw.cur_class_sym) = saved;
                            lw.convert(val, bt)
                        })
                    }
                };
            }
        }
        let args = lw.pack(if phase == 0 { &pb.args } else { &args_b });
        // run
        let rng_f = lw.cx.classes.rng_field(ci.id);
        let rng_cur = match rng_f {
            Some(f) => {
                let cur = lw.this_read(this, f, st);
                let r = lw.sys_emit(st, SysFn::RngEnsure, vec![Arg::Val(cur)]);
                lw.b.write(Place::ClassField(this, f), r, WriteKind::Blocking);
                r
            }
            None => lw.b.konst(st, Const::Str(String::new())),
        };
        let rc_cur = match rc_f {
            Some(f) => lw.this_read(this, f, st),
            None => lw.b.konst(st, Const::Str(String::new())),
        };
        let inl = lw.b.read(Place::Local(inl_l), st);
        let iargs = lw.b.read(Place::Local(iargs_l), st);
        let res = lw.sys_emit(
            st,
            SysFn::RandSolve {
                class: text.clone(),
            },
            vec![
                Arg::Val(rng_cur),
                Arg::Val(rc_cur),
                Arg::Val(args),
                Arg::Val(inl),
                Arg::Val(iargs),
            ],
        );
        let bt = lw.b.types().bits(1, false, false);
        let ok = lw.sys_emit(bt, SysFn::RandOut(RandOut::Ok), vec![Arg::Val(res)]);
        if let Some(f) = rng_f {
            let n = lw.sys_emit(st, SysFn::RandOut(RandOut::State(0)), vec![Arg::Val(res)]);
            lw.b.write(Place::ClassField(this, f), n, WriteKind::Blocking);
        }
        let (okb, failb) = (lw.b.new_block(), lw.b.new_block());
        lw.b.branch(ok, okb, failb);
        lw.b.switch_to(failb);
        let zero = lw.b.sint(32, 0);
        lw.b.ret(Some(zero));
        lw.b.switch_to(okb);
        if let Some(f) = rc_f {
            let n = lw.sys_emit(st, SysFn::RandOut(RandOut::State(1)), vec![Arg::Val(res)]);
            lw.b.write(Place::ClassField(this, f), n, WriteKind::Blocking);
        }
        let mut off = 0u32;
        for (i, vf) in var_fields.iter().enumerate() {
            let (w, path, is_size, ni, fpath) = {
                let v = &pb.tab.vars[i];
                let ids: Vec<SymbolId> = v.via.iter().map(|h| h.id()).collect();
                (
                    v.w,
                    v.path.clone(),
                    v.size_of.is_some(),
                    nested_ids
                        .iter()
                        .position(|n| *n == ids)
                        .filter(|_| !v.via.is_empty()),
                    v.fpath.clone(),
                )
            };
            let Some((fid, fty)) = *vf else {
                continue;
            };
            if is_size {
                // written back with the whole array
                off += w.div_ceil(8).max(1);
                continue;
            }
            let vt = lw.b.types().bits(w, false, false);
            let v = lw.sys_emit(
                vt,
                SysFn::RandOut(RandOut::Val { off, w }),
                vec![Arg::Val(res)],
            );
            off += w.div_ceil(8).max(1);
            let ety = elem_type(&mut lw, fty, path.len());
            let v = if pb.tab.reals.contains(&i) {
                let it = lw.b.types().bits(64, true, false);
                let sv = lw.convert(v, it);
                lw.fixed_to_real(sv, ety)
            } else {
                lw.convert(v, ety)
            };
            match ni {
                Some(ni) => {
                    lw.when_present(&nhs[ni], 1, false, |lw, h| {
                        let place = lw.elem_place(h, fid, &fpath, &path);
                        lw.b.write(place, v, WriteKind::Blocking);
                        lw.b.uint(1, 0)
                    });
                }
                None => {
                    let place = lw.elem_place(this, fid, &fpath, &path);
                    lw.b.write(place, v, WriteKind::Blocking);
                }
            }
        }
        // dynamic arrays and queues come back whole
        let mut scattered: Vec<usize> = Vec::new();
        for k in 0..narr {
            let (prop, w, group) = {
                let a = &pb.tab.arrays[k];
                (a.prop, a.w, a.group)
            };
            let Some((_, fid, fty)) = field_of(&lw, prop) else {
                continue;
            };
            let fp = pb.tab.arrays[k].fpath.clone();
            let (aplace, fty) = if fp.is_empty() {
                (Place::ClassField(this, fid), fty)
            } else {
                let pl = lw.elem_place(this, Fld::Inst(fid), &fp, &[]);
                (pl, leaf_type(&mut lw, fty, &fp))
            };
            if group != usize::MAX {
                // the columns of an array of structs or handles are stored together
                if !scattered.contains(&group) {
                    scattered.push(group);
                    lw.group_scatter(&pb, group, &Place::ClassField(this, fid), fty, res);
                }
                continue;
            }
            match pb.tab.arrays[k].jag {
                Some(JagRole::Rows { .. }) => {
                    let wl = pb.tab.arrays[k + 1].w;
                    lw.jag_scatter(&aplace, fty, k as u32, wl, res);
                    continue;
                }
                Some(JagRole::Elems { .. }) => continue,
                None => {}
            }
            if pb.tab.arrays[k].inner.is_some() {
                lw.assoc2_scatter(&aplace, fty, k as u32, w, res);
                continue;
            }
            if pb.tab.arrays[k].assoc {
                lw.assoc_scatter(&aplace, fty, k as u32, w, res);
                continue;
            }
            let v = lw.sys_emit(
                fty,
                SysFn::RandOut(RandOut::Arr { idx: k as u32, w }),
                vec![Arg::Val(res)],
            );
            let ids: Vec<SymbolId> = pb.tab.arrays[k].via.iter().map(|h| h.id()).collect();
            match nested_ids
                .iter()
                .position(|n| *n == ids)
                .filter(|_| !ids.is_empty())
            {
                Some(ni) => {
                    lw.when_present(&nhs[ni], 1, false, |lw, h| {
                        lw.b.write(Place::ClassField(h, fid), v, WriteKind::Blocking);
                        lw.b.uint(1, 0)
                    });
                }
                None => {
                    lw.b.write(aplace.clone(), v, WriteKind::Blocking);
                }
            }
        }
    }
    // the `rand` objects below this one are randomized with it
    let okl = lw.b.local("$ok", int_t);
    let one = lw.b.sint(32, 1);
    lw.b.write(Place::Local(okl), one, WriteKind::Blocking);
    let subs: Vec<SSym<'d>> = pb.tab.subs.clone();
    for sub in subs {
        let Some((_, fid, fty)) = lw.cx.classes.field.get(&sub.id()).copied() else {
            continue;
        };
        let Some(scid) = (match lw.b.types().get(fty) {
            carc_ir::Type::Class(c) => Some(*c),
            _ => None,
        }) else {
            continue;
        };
        let Some(slot) = lw.cx.classes.rand_slot.get(&scid).copied() else {
            continue;
        };
        let h = lw.this_read(this, fid, fty);
        let null = lw.b.konst(fty, Const::Null);
        let bt1 = lw.b.types().bits(1, false, false);
        let isnull = lw.handle_compare(h, null, false, bt1);
        let (callb, nextb) = (lw.b.new_block(), lw.b.new_block());
        lw.b.branch(isnull, nextb, callb);
        lw.b.switch_to(callb);
        let empty = lw.b.konst(st, Const::Str(String::new()));
        let r = lw.b.emit(
            int_t,
            Op::Call {
                callee: Callee::Virtual(h, slot),
                args: vec![Arg::Val(empty), Arg::Val(empty)],
            },
        );
        let cur = lw.b.read(Place::Local(okl), int_t);
        let nz = lw.b.bin(carc_ir::BinOp::LogAnd, cur, r);
        let nz = lw.convert(nz, int_t);
        lw.b.write(Place::Local(okl), nz, WriteKind::Blocking);
        lw.b.jump(nextb);
        lw.b.switch_to(nextb);
    }
    for nh in &nhs {
        lw.when_present(nh, 1, false, |lw, h| {
            lw.rand_hook(nh.cls, "post_randomize", h);
            lw.b.uint(1, 0)
        });
    }
    for &(fid, fty, cid, assoc) in &elem_hook_arrays {
        if lw.has_hook(cid, "post_randomize") {
            lw.elem_hooks(
                &Place::ClassField(this, fid),
                fty,
                cid,
                "post_randomize",
                assoc,
            );
        }
    }
    lw.rand_hook(ci.id, "post_randomize", this);
    let okv = lw.b.read(Place::Local(okl), int_t);
    lw.b.ret(Some(okv));
    let _ = int_t;
    let body = lw.b.finish();
    (
        Func {
            name: carc_ir::Symbol::new("__Vm_randomize"),
            kind: FuncKind::Function,
            ret: int_t,
            lifetime: Lifetime::Automatic,
            body: carc_ir::id(0),
            loc: SrcLoc::NONE,
        },
        body,
    )
}

/// The type of the struct member reached from `ty` by the member positions `fpath`.
fn leaf_type(lw: &mut Lower<'_, '_, '_, '_>, mut ty: TypeId, fpath: &[u32]) -> TypeId {
    for &i in fpath {
        if let carc_ir::Type::Struct { fields } = lw.b.types().get(ty).clone() {
            ty = fields[i as usize].1;
        }
    }
    ty
}

/// The element type after `depth` unpacked-array dimensions of `ty`.
fn elem_type(lw: &mut Lower<'_, '_, '_, '_>, mut ty: TypeId, depth: usize) -> TypeId {
    for _ in 0..depth {
        if let carc_ir::Type::Unpacked { elem, .. } = lw.b.types().get(ty).clone() {
            ty = elem;
        }
    }
    ty
}

// ---------------------------------------------------------------------------------------------
// Call sites.
// ---------------------------------------------------------------------------------------------

/// The `rand_mode`/`constraint_mode` bit index meaning "every one".
const ALL_BITS: u64 = 0xFFFF_FFFE;

impl<'x, 'a, 'd, 't> Lower<'x, 'a, 'd, 't> {
    /// `randomize`, `rand_mode`, `constraint_mode`, `pre_randomize`, `post_randomize` (a call of
    /// the built-in method or system function of that name).
    pub(crate) fn rand_builtin(&mut self, e: Expression<'d>, name: &str, ty: TypeId) -> ValueId {
        match name {
            "randomize" => self.randomize_call(e, ty),
            "rand_mode" => self.mode_call(e, true, ty),
            "constraint_mode" => self.mode_call(e, false, ty),
            // the built-in hooks do nothing
            _ => self.b.uint(1, 0),
        }
    }

    fn class_sym_of(&self, e: Expression<'d>) -> Option<SSym<'d>> {
        let t = e.expr_type()?.canonical();
        t.is_class().then(|| t.as_symbol())
    }

    pub(crate) fn randomize_call(&mut self, e: Expression<'d>, ty: TypeId) -> ValueId {
        let sp = e.source_range();
        self.set_loc(sp);
        let ops = e.operands();
        let first_class = ops
            .first()
            .and_then(|o| o.expr_type())
            .is_some_and(|t| t.canonical().is_class());
        let any_assign = ops.iter().any(|o| o.kind() == EK::Assignment);
        let method_form = first_class || (self.this.is_some() && !any_assign);
        if !method_form {
            return self.std_randomize(e, &ops, ty);
        }
        let (recv, rest): (Option<Expression<'d>>, &[Expression<'d>]) = if first_class {
            (ops.first().copied(), &ops[1..])
        } else {
            (None, &ops[..])
        };
        let h = match recv {
            Some(r) => self.expr(r),
            None => match self.this_value(sp) {
                Some(h) => h,
                None => return self.poison(ty),
            },
        };
        let Some(sym) = recv
            .and_then(|r| self.class_sym_of(r))
            .or(self.cur_class_sym)
        else {
            self.unsup(sp, "randomize: receiver class");
            return self.poison(ty);
        };
        let hty = self.b.ty(h);
        let cid = match self.b.types().get(hty) {
            carc_ir::Type::Class(c) => *c,
            _ => {
                self.unsup(sp, "randomize: receiver is not a class handle");
                return self.poison(ty);
            }
        };
        if sym.as_type().is_some_and(|t| t.class_is_interface()) {
            return self.randomize_iface(e, h, cid, ty);
        }
        let tab = self.var_table(sym);
        if !tab.unsupported.is_empty() {
            let what = tab.unsupported.join(", ");
            let st = self.str_ty();
            let text = self.b.konst(
                st,
                Const::Str(format!(
                    "%Warning: randomize(): rand member(s) {what} are not randomized (unsupported type)\n"
                )),
            );
            let void = self.b.types().void();
            self.sys_emit(
                void,
                SysFn::Display {
                    kind: carc_ir::DisplayKind::Write,
                    fmt: "%s".into(),
                    fd: false,
                },
                vec![Arg::Val(text)],
            );
        }
        let mut pb = Pb::new(tab);
        pb.recv_expr = recv.filter(|r| r.kind() == EK::MemberAccess);
        pb.recv_sym = recv
            .filter(|r| r.kind() == EK::NamedValue)
            .and_then(|r| r.referenced_symbol())
            .map(|s| s.id());
        // `randomize(a, b)`: only these are random; `randomize(null)`: none (a check)
        if !rest.is_empty() {
            let mut only: Vec<u32> = Vec::new();
            for a in rest {
                if a.kind() == EK::NullLiteral
                    || a.expr_type().is_some_and(|t| t.canonical().is_null())
                {
                    continue;
                }
                if let Some(id) = self.rand_ref_any(&pb, *a)
                    && let Some(p) = pb.tab.props.get(&id)
                {
                    let n: u32 = p.dims.iter().map(|d| dim_len(*d)).product();
                    only.extend(p.first..p.first + n.max(1));
                } else if let Some((v, ..)) = self.var_of_expr(&mut pb, *a) {
                    only.push(v);
                } else {
                    self.unsup(
                        a.source_range(),
                        "randomize: argument is not a random member",
                    );
                    return self.poison(ty);
                }
            }
            pb.prog.only = Some(only);
        }
        let mut cons = Vec::new();
        if let Some(inline) = e.randomize_inline_constraints() {
            let chain_ids: HashSet<SymbolId> = chain(sym).iter().map(|c| c.id()).collect();
            let saved = self.rand_recv.replace((h, chain_ids));
            let empty = self.with_list_is_empty(sp);
            let saved_empty = std::mem::replace(&mut self.rand_empty_with, empty);
            self.rcon(&mut pb, inline, &None, &mut cons);
            self.rand_empty_with = saved_empty;
            self.rand_recv = saved;
        }
        if pb.bad {
            return self.poison(ty);
        }
        let label = e
            .randomize_inline_constraints()
            .and_then(|_| self.line_label(sp));
        pb.prog.blocks.push(Block {
            en: None,
            cons,
            label,
        });
        let has_inline =
            pb.prog.only.is_some() || pb.prog.blocks.iter().any(|b| !b.cons.is_empty());
        let st = self.str_ty();
        let (inl, iargs) = if has_inline {
            let text = pb.prog.to_text();
            let args = std::mem::take(&mut pb.args);
            (self.b.konst(st, Const::Str(text)), self.pack(&args))
        } else {
            (
                self.b.konst(st, Const::Str(String::new())),
                self.b.konst(st, Const::Str(String::new())),
            )
        };
        self.set_loc(sp);
        let int_t = self.b.types().bits(32, true, false);
        // `null.randomize()` fails (returns 0) instead of dereferencing
        let (res_l, join) = (self.b.local("$rand_ok", int_t), self.b.new_block());
        let call_blk = self.b.new_block();
        if recv.is_some() && !matches!(self.b.types().get(hty), carc_ir::Type::Null) {
            let null = self.b.konst(hty, Const::Null);
            let bt1 = self.b.types().bits(1, false, false);
            let isnull = self.handle_compare(h, null, false, bt1);
            let nullb = self.b.new_block();
            self.b.branch(isnull, nullb, call_blk);
            self.b.switch_to(nullb);
            let zero = self.b.sint(32, 0);
            self.b.write(Place::Local(res_l), zero, WriteKind::Blocking);
            self.b.jump(join);
        } else {
            self.b.jump(call_blk);
        }
        self.b.switch_to(call_blk);
        let r = match self.cx.classes.rand_slot.get(&cid).copied() {
            Some(slot) => self.b.emit(
                int_t,
                Op::Call {
                    callee: Callee::Virtual(h, slot),
                    args: vec![Arg::Val(inl), Arg::Val(iargs)],
                },
            ),
            None => {
                // no randomization machinery in this design: only the inline constraints
                let empty = self.b.konst(st, Const::Str(String::new()));
                let res = self.sys_emit(
                    st,
                    SysFn::RandSolve {
                        class: String::new(),
                    },
                    vec![
                        Arg::Val(empty),
                        Arg::Val(empty),
                        Arg::Val(empty),
                        Arg::Val(inl),
                        Arg::Val(iargs),
                    ],
                );
                let bt = self.b.types().bits(1, false, false);
                let ok = self.sys_emit(bt, SysFn::RandOut(RandOut::Ok), vec![Arg::Val(res)]);
                self.convert(ok, int_t)
            }
        };
        self.b.write(Place::Local(res_l), r, WriteKind::Blocking);
        self.b.jump(join);
        self.b.switch_to(join);
        let r = self.b.read(Place::Local(res_l), int_t);
        self.fit(r, ty)
    }

    /// `h.randomize()` on a handle of an interface class (IEEE 1800-2023 8.26.9): the object it
    /// refers to is randomized by its own class, so call the hidden randomize method of the first
    /// implementing class the object is an instance of. The interface class has no random
    /// variable, so there are no inline constraints on it to translate.
    fn randomize_iface(
        &mut self,
        e: Expression<'d>,
        h: ValueId,
        cid: ClassId,
        ty: TypeId,
    ) -> ValueId {
        let sp = e.source_range();
        if e.randomize_inline_constraints().is_some() || e.operands().len() > 1 {
            self.unsup(
                sp,
                "randomize() with arguments or inline constraints on an interface class handle",
            );
            return self.poison(ty);
        }
        let int_t = self.b.types().bits(32, true, false);
        let st = self.str_ty();
        let bit = self.b.types().bits(1, false, false);
        let res_l = self.b.local("$rand_ok", int_t);
        let zero = self.b.sint(32, 0);
        self.b.write(Place::Local(res_l), zero, WriteKind::Blocking);
        let join = self.b.new_block();
        let impls = self
            .cx
            .classes
            .implementors
            .get(&cid)
            .cloned()
            .unwrap_or_default();
        for c in impls {
            let Some(slot) = self.cx.classes.rand_slot.get(&c).copied() else {
                continue;
            };
            let hit = self.b.emit(bit, Op::InstanceOf(h, c));
            let (then_blk, else_blk) = (self.b.new_block(), self.b.new_block());
            self.b.branch(hit, then_blk, else_blk);
            self.b.switch_to(then_blk);
            let empty = self.b.konst(st, Const::Str(String::new()));
            let cty = self.b.types().intern(carc_ir::Type::Class(c));
            let hc = self.b.emit(cty, Op::DownCast(h, c));
            let r = self.b.emit(
                int_t,
                Op::Call {
                    callee: Callee::Virtual(hc, slot),
                    args: vec![Arg::Val(empty), Arg::Val(empty)],
                },
            );
            self.b.write(Place::Local(res_l), r, WriteKind::Blocking);
            self.b.jump(join);
            self.b.switch_to(else_blk);
        }
        // no implementing class randomizes anything (or a null handle): nothing to randomize,
        // which succeeds for an object (a null handle fails)
        let null = self.b.konst(self.b.ty(h), Const::Null);
        let isnull = self.handle_compare(h, null, false, bit);
        let (nb, ob) = (self.b.new_block(), self.b.new_block());
        self.b.branch(isnull, nb, ob);
        self.b.switch_to(ob);
        let one = self.b.sint(32, 1);
        self.b.write(Place::Local(res_l), one, WriteKind::Blocking);
        self.b.jump(join);
        self.b.switch_to(nb);
        self.b.jump(join);
        self.b.switch_to(join);
        let r = self.b.read(Place::Local(res_l), int_t);
        self.fit(r, ty)
    }

    /// The property `e` names as a whole, whether or not it is declared `rand`.
    fn rand_ref_any(&self, pb: &Pb<'d>, e: Expression<'d>) -> Option<Vec<SymbolId>> {
        self.rand_ref(pb, e).or_else(|| match e.kind() {
            EK::MemberAccess => {
                let f = e.member_symbol()?;
                pb.tab
                    .props
                    .contains_key(&vec![f.id()])
                    .then(|| vec![f.id()])
            }
            _ => None,
        })
    }

    /// `std::randomize(v, ...) [with {...}]` and the unqualified form outside a class.
    fn std_randomize(&mut self, e: Expression<'d>, ops: &[Expression<'d>], ty: TypeId) -> ValueId {
        let sp = e.source_range();
        let mut pb = Pb::new(VarTab::default());
        // what to write back, in the order of the result: a scalar, the size variable of an
        // array (skipped: the array comes back whole) or an array
        enum T {
            Scalar(Place, TypeId, u32),
            Size,
            Array(Place, TypeId, u32, u32),
        }
        let mut targets: Vec<T> = Vec::new();
        let mut assoc_targets: Vec<(Place, TypeId, u32)> = Vec::new();
        for a in ops {
            let target = if a.kind() == EK::Assignment {
                a.left().unwrap_or(*a)
            } else {
                *a
            };
            let Some(tt) = target.expr_type() else {
                continue;
            };
            // a queue or dynamic array of integral elements
            let tc = tt.canonical();
            if (tc.is_queue() || tc.is_dynamically_sized_array())
                && !tc.is_associative_array()
                && let Some(el) = tc.element_type()
                && let Some((aw, asg)) = geom(&el)
                && aw <= MAXW
                && let Some(sym) = target.referenced_symbol()
                && target.kind() == EK::NamedValue
                && let Some((place, pty)) = self.place(target)
            {
                let cur = self.b.read(place.clone(), pty);
                pb.prog
                    .args
                    .push((aw | carcilator_rt::solve::ARG_ARRAY, asg));
                pb.args.push(cur);
                let arr_arg = (pb.args.len() - 1) as u32;
                let int_ty = self.b.types().bits(32, true, false);
                let size = self.b.emit(
                    int_ty,
                    Op::Agg {
                        op: carc_ir::AggOp::Size,
                        target: place.clone(),
                        args: Vec::new(),
                        with: None,
                    },
                );
                let size_arg = self.state_arg(&mut pb, size, 32, false);
                let K::Arg(size_cur) = size_arg.k else {
                    unreachable!()
                };
                let kvar = pb.prog.vars.len() as u32;
                let karr = pb.tab.arrays.len() as u32;
                pb.prog.vars.push(VarDecl {
                    w: 32,
                    s: false,
                    randc: false,
                    cur: size_cur,
                    mode: None,
                    size_of: Some(karr),
                });
                pb.prog.arrays.push(carcilator_rt::solve::ArrDecl {
                    w: aw,
                    s: asg,
                    size_var: kvar,
                    cur: arr_arg,
                    mode: None,
                    rows: None,
                    is_rows: false,
                    fixed_row: None,
                });
                pb.tab.arrays.push(RArr {
                    prop: sym,
                    pidx: 0,
                    w: aw,
                    signed: asg,
                    size_var: kvar,
                    assoc: false,
                    steps: Vec::new(),
                    fixed: false,
                    ekey: sym.id(),
                    group: usize::MAX,
                    inner: None,
                    via: Vec::new(),
                    jag: None,
                    fpath: Vec::new(),
                });
                pb.tab.props.insert(
                    vec![sym.id()],
                    RProp {
                        col: false,
                        first: kvar,
                        dyn_arr: Some(karr),
                        dims: Vec::new(),
                        w: aw,
                        signed: asg,
                    },
                );
                targets.push(T::Size);
                targets.push(T::Array(place, pty, karr, aw));
                continue;
            }
            // a fixed-size unpacked array of integral elements: one variable per element
            if let Some((dims, el)) = fixed_dims(&tt)
                && !dims.is_empty()
                && let Some((w, sg)) = geom(&el)
                && w <= MAXW
                && target.kind() == EK::NamedValue
                && let Some(sym) = target.referenced_symbol()
                && let Some((place, pty)) = self.place(target)
                && dims.iter().map(|d| u64::from(dim_len(*d))).product::<u64>() <= 4096
            {
                let total: u64 = dims.iter().map(|d| u64::from(dim_len(*d))).product();
                let first = pb.prog.vars.len() as u32;
                for flat in 0..total {
                    let mut path = Vec::new();
                    let mut rest = flat;
                    for d in dims.iter().rev() {
                        let n = u64::from(dim_len(*d));
                        path.push(dim_at(*d, (rest % n) as u32));
                        rest /= n;
                    }
                    path.reverse();
                    let mut ep = place.clone();
                    for &i in &path {
                        let iv = self.b.sint(32, i64::from(i));
                        ep = BodyBuilder::index(ep, iv);
                    }
                    let ety = elem_type(self, pty, path.len());
                    let cur = self.b.read(ep.clone(), ety);
                    let curn = self.state_arg(&mut pb, cur, w, sg);
                    let K::Arg(cur_idx) = curn.k else {
                        unreachable!()
                    };
                    pb.prog.vars.push(VarDecl {
                        w,
                        s: sg,
                        randc: false,
                        cur: cur_idx,
                        mode: None,
                        size_of: None,
                    });
                    targets.push(T::Scalar(ep, ety, w));
                }
                pb.tab.props.insert(
                    vec![sym.id()],
                    RProp {
                        col: false,
                        first,
                        dyn_arr: None,
                        dims,
                        w,
                        signed: sg,
                    },
                );
                continue;
            }
            // an associative array of integral elements, with no inline constraints: every
            // existing element gets a new random value, the keys stay (18.12)
            if tt.canonical().is_associative_array()
                && e.randomize_inline_constraints().is_none()
                && let Some(el) = tt.canonical().element_type()
                && let Some((aw, _)) = geom(&el)
                && aw <= MAXW
                && let Some((place, pty)) = self.place(target)
                && self.assoc_types(pty).is_some()
            {
                assoc_targets.push((place, pty, aw));
                continue;
            }
            let Some((w, s)) = geom(&tt) else {
                self.unsup(
                    target.source_range(),
                    "std::randomize of a non-integral variable",
                );
                return self.poison(ty);
            };
            if w > MAXW {
                self.unsup(
                    target.source_range(),
                    "std::randomize of a variable wider than 120 bits",
                );
                return self.poison(ty);
            }
            let Some((place, pty)) = self.place(target) else {
                return self.poison(ty);
            };
            let cur = self.b.read(place.clone(), pty);
            let curn = self.state_arg(&mut pb, cur, w, s);
            let K::Arg(cur_idx) = curn.k else {
                unreachable!()
            };
            let k = pb.prog.vars.len() as u32;
            pb.prog.vars.push(VarDecl {
                w,
                s,
                randc: false,
                cur: cur_idx,
                mode: None,
                size_of: None,
            });
            if target.kind() == EK::NamedValue
                && let Some(sym) = target.referenced_symbol()
            {
                pb.locals.insert(vec![sym.id()], (k, w, s));
            } else {
                pb.exprs.push((target, (k, w, s)));
            }
            targets.push(T::Scalar(place, pty, w));
        }
        let mut cons = Vec::new();
        if let Some(inline) = e.randomize_inline_constraints() {
            self.rcon(&mut pb, inline, &None, &mut cons);
        }
        if pb.bad {
            return self.poison(ty);
        }
        let label = e
            .randomize_inline_constraints()
            .and_then(|_| self.line_label(sp));
        pb.prog.blocks.push(Block {
            en: None,
            cons,
            label,
        });
        let text = pb.prog.to_text();
        let st = self.str_ty();
        let args = std::mem::take(&mut pb.args);
        let iargs = self.pack(&args);
        let inl = self.b.konst(st, Const::Str(text));
        let empty = self.b.konst(st, Const::Str(String::new()));
        self.set_loc(sp);
        let res = self.sys_emit(
            st,
            SysFn::RandSolve {
                class: String::new(),
            },
            vec![
                Arg::Val(empty),
                Arg::Val(empty),
                Arg::Val(empty),
                Arg::Val(inl),
                Arg::Val(iargs),
            ],
        );
        let bt = self.b.types().bits(1, false, false);
        let ok = self.sys_emit(bt, SysFn::RandOut(RandOut::Ok), vec![Arg::Val(res)]);
        let (okb, done) = (self.b.new_block(), self.b.new_block());
        self.b.branch(ok, okb, done);
        self.b.switch_to(okb);
        let mut off = 0u32;
        for t in targets {
            match t {
                T::Scalar(place, pty, w) => {
                    let vt = self.b.types().bits(w, false, false);
                    let v = self.sys_emit(
                        vt,
                        SysFn::RandOut(RandOut::Val { off, w }),
                        vec![Arg::Val(res)],
                    );
                    off += w.div_ceil(8).max(1);
                    let v = self.convert(v, pty);
                    self.b.write(place, v, WriteKind::Blocking);
                }
                T::Size => off += 4,
                T::Array(place, pty, idx, w) => {
                    let v = self.sys_emit(
                        pty,
                        SysFn::RandOut(RandOut::Arr { idx, w }),
                        vec![Arg::Val(res)],
                    );
                    self.b.write(place, v, WriteKind::Blocking);
                }
            }
        }
        for (place, pty, aw) in assoc_targets {
            let Some((elem, key, _)) = self.assoc_types(pty) else {
                continue;
            };
            self.assoc_each(&place, key, |s, k, _| {
                let ep = BodyBuilder::index(place.clone(), k);
                let vt = s.b.types().bits(aw, false, false);
                let ut = s.b.types().bits(32, false, false);
                let mut acc = s.b.uint(aw, 0);
                for chunk in 0..aw.div_ceil(32) {
                    let r = s.sys_emit(ut, SysFn::Urandom, vec![]);
                    let r = s.convert(r, vt);
                    let sh = s.b.uint(32, u64::from(32 * chunk));
                    let r = s.b.bin(carc_ir::BinOp::Shl, r, sh);
                    acc = s.b.bin(carc_ir::BinOp::Or, acc, r);
                }
                let v = s.convert(acc, elem);
                s.b.write(ep, v, WriteKind::Blocking);
            });
        }
        self.b.jump(done);
        self.b.switch_to(done);
        let int_t = self.b.types().bits(32, true, false);
        let r = self.convert(ok, int_t);
        self.fit(r, ty)
    }

    /// `obj.rand_mode(x)`, `obj.v.rand_mode([x])`, `obj.constraint_mode(x)`,
    /// `obj.c.constraint_mode([x])`.
    /// The mode-bit index (`1 + 2 * variable number`, a value) of the element or member of the
    /// random property `t` that `sels` select; the indices of an array are constants or, for a
    /// one-dimensional array, any expression.
    fn mode_elem_var(
        &mut self,
        tab: &VarTab<'d>,
        t: SSym<'d>,
        sels: &[Sel<'d>],
    ) -> Option<ValueId> {
        let mut key = vec![t.id()];
        let mut idx: Vec<Expression<'d>> = Vec::new();
        for s in sels {
            match s {
                Sel::Field(f) => key.push(f.id()),
                Sel::Index(i) => idx.push(*i),
            }
        }
        let p = tab.props.get(&key)?;
        if p.dyn_arr.is_some() || p.dims.len() != idx.len() {
            return None;
        }
        let int_t = self.b.types().bits(32, true, false);
        let mut flat: Option<ValueId> = None;
        for (d, e) in p.dims.iter().zip(&idx) {
            let (left, right) = *d;
            let v = self.expr(*e);
            let v = self.convert(v, int_t);
            let l = self.b.sint(32, i64::from(left));
            let pos = if left >= right {
                self.b.bin(carc_ir::BinOp::Sub, l, v)
            } else {
                self.b.bin(carc_ir::BinOp::Sub, v, l)
            };
            let n = self.b.sint(32, i64::from(dim_len(*d)));
            flat = Some(match flat {
                None => pos,
                Some(f) => {
                    let m = self.b.bin(carc_ir::BinOp::Mul, f, n);
                    self.b.bin(carc_ir::BinOp::Add, m, pos)
                }
            });
        }
        let first = self.b.sint(32, i64::from(p.first));
        let var = match flat {
            Some(f) => self.b.bin(carc_ir::BinOp::Add, first, f),
            None => first,
        };
        let two = self.b.sint(32, 2);
        let one = self.b.sint(32, 1);
        let d = self.b.bin(carc_ir::BinOp::Mul, var, two);
        let r = self.b.bin(carc_ir::BinOp::Add, d, one);
        let ut = self.b.types().bits(32, false, false);
        Some(self.convert(r, ut))
    }

    fn mode_call(&mut self, e: Expression<'d>, vars: bool, ty: TypeId) -> ValueId {
        let sp = e.source_range();
        self.set_loc(sp);
        let ops = e.operands();
        let Some(&first) = ops.first() else {
            self.unsup(sp, "rand_mode without a receiver");
            return self.poison(ty);
        };
        // `obj.a[i].rand_mode(v)`, `obj.s.f.rand_mode(v)` (18.8): a member of an array or struct
        // random variable; `first` is then the property with the selects and members stripped
        let mut sels: Vec<Sel<'d>> = Vec::new();
        let mut first = first;
        if vars {
            let mut cur = first;
            loop {
                match cur.kind() {
                    EK::ElementSelect => {
                        let (Some(sel), Some(v)) = (cur.selector(), cur.select_value()) else {
                            break;
                        };
                        sels.push(Sel::Index(sel));
                        cur = v;
                    }
                    EK::MemberAccess
                        if cur.member_symbol().is_some_and(|f| f.kind() == YK::Field) =>
                    {
                        let (Some(f), Some(b)) = (
                            cur.member_symbol(),
                            cur.operands().first().copied().or_else(|| cur.operand()),
                        ) else {
                            break;
                        };
                        sels.push(Sel::Field(f));
                        cur = b;
                    }
                    _ => break,
                }
            }
            if !sels.is_empty() {
                sels.reverse();
                first = cur;
            }
        }
        // the object, and the property / constraint it names (None: the whole object)
        let sym_target = |me: &Self, f: Expression<'d>| -> Option<SSym<'d>> {
            let _ = me;
            match f.kind() {
                EK::ArbitrarySymbol => f.arbitrary_symbol(),
                EK::NamedValue => f.referenced_symbol(),
                EK::MemberAccess => f.member_symbol(),
                _ => None,
            }
            .filter(|s| matches!(s.kind(), YK::ClassProperty | YK::ConstraintBlock))
        };
        let (obj_e, target, val): (
            Option<Expression<'d>>,
            Option<SSym<'d>>,
            Option<Expression<'d>>,
        ) = if first.expr_type().is_some_and(|t| t.canonical().is_class()) {
            (Some(first), None, ops.get(1).copied())
        } else if let Some(t) = sym_target(self, first) {
            let base = if first.kind() == EK::MemberAccess {
                first
                    .operands()
                    .first()
                    .copied()
                    .or_else(|| first.operand())
            } else {
                None
            };
            (base, Some(t), ops.get(1).copied())
        } else if ops.len() == 1 {
            // `rand_mode(1)` inside a class: no receiver, the argument alone
            (None, None, Some(first))
        } else {
            self.unsup(sp, &format!("rand_mode: receiver form {:?}", first.kind()));
            return self.poison(ty);
        };
        let formals_given = val.is_some();
        let h = match obj_e {
            Some(o) => self.expr(o),
            None => match self.this_value(sp) {
                Some(h) => h,
                None => return self.poison(ty),
            },
        };
        let hty = self.b.ty(h);
        let cid = match self.b.types().get(hty) {
            carc_ir::Type::Class(c) => *c,
            _ => {
                self.unsup(sp, "rand_mode: receiver is not a class handle");
                return self.poison(ty);
            }
        };
        let Some(sym) = obj_e
            .and_then(|r| self.class_sym_of(r))
            .or(self.cur_class_sym)
        else {
            self.unsup(sp, "rand_mode: receiver class");
            return self.poison(ty);
        };
        let stat = target.is_some_and(|t| match t.kind() {
            YK::ClassProperty => t.variable_lifetime() == sv_lang::VariableLifetime::Static,
            _ => t
                .constraint_block_flags()
                .contains(sv_lang::ConstraintBlockFlags::STATIC),
        });
        let Some(mplace) = self.mode_str_place(h, cid, vars, stat) else {
            // no randomization state in this design
            return if formals_given {
                self.b.uint(1, 0)
            } else {
                self.b.uint(32, 1)
            };
        };
        // the mode bits a call on the property as a whole sets besides the property's own: one
        // per element or member (an element's own bit is 1 + 2 * its variable number)
        let mut also: Vec<u64> = Vec::new();
        let mut elem_idx: Option<ValueId> = None;
        let idx = match target {
            None => ALL_BITS,
            Some(t) => {
                let pos = if vars {
                    let tab = self.var_table(sym);
                    let pos = tab.prop_syms.iter().position(|p| p.id() == t.id());
                    if sels.is_empty() {
                        for (i, v) in tab.vars.iter().enumerate() {
                            if Some(v.pidx) == pos
                                && v.size_of.is_none()
                                && (!v.fpath.is_empty() || !v.path.is_empty())
                            {
                                also.push(1 + 2 * i as u64);
                            }
                        }
                    } else {
                        let Some(v) = self.mode_elem_var(&tab, t, &sels) else {
                            self.unsup(sp, "rand_mode: element that is not a random variable");
                            return self.poison(ty);
                        };
                        elem_idx = Some(v);
                    }
                    pos
                } else {
                    let (_, names) = self.class_blocks(sym);
                    names.iter().position(|n| n == t.name())
                };
                match pos {
                    Some(p) => (p * 2) as u64,
                    None => {
                        self.unsup(sp, "rand_mode: target is not a random member");
                        return self.poison(ty);
                    }
                }
            }
        };
        let st = self.str_ty();
        let idx_v = match elem_idx {
            Some(v) => v,
            None => self.b.uint(32, idx),
        };
        let cur = self.b.read(mplace.clone(), st);
        if formals_given {
            let Some(val) = val else {
                return self.poison(ty);
            };
            let v = self.expr(val);
            let mut new = self.sys_emit(
                st,
                SysFn::RandMode { set: true },
                vec![Arg::Val(cur), Arg::Val(idx_v), Arg::Val(v)],
            );
            for b in also {
                let bi = self.b.uint(32, b);
                new = self.sys_emit(
                    st,
                    SysFn::RandMode { set: true },
                    vec![Arg::Val(new), Arg::Val(bi), Arg::Val(v)],
                );
            }
            self.b.write(mplace, new, WriteKind::Blocking);
            // `obj.rand_mode(v)` also sets the modes the objects of the class share (`static`)
            if target.is_none()
                && let Some(sp) = self.mode_str_place(h, cid, vars, true)
            {
                let scur = self.b.read(sp.clone(), st);
                let snew = self.sys_emit(
                    st,
                    SysFn::RandMode { set: true },
                    vec![Arg::Val(scur), Arg::Val(idx_v), Arg::Val(v)],
                );
                self.b.write(sp, snew, WriteKind::Blocking);
            }
            self.b.uint(1, 0)
        } else {
            let bt = self.b.types().bits(1, false, false);
            let bit = self.sys_emit(
                bt,
                SysFn::RandMode { set: false },
                vec![Arg::Val(cur), Arg::Val(idx_v)],
            );
            let it = self.b.types().bits(32, true, false);
            let r = self.convert(bit, it);
            self.fit(r, ty)
        }
    }
}
