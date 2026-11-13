// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Top level: design, definitions, instances, variables, processes, functions (spec section 2).

use crate::body::{Body, BodyId};
use crate::define_id;
use crate::index::Idx;
use crate::index::IndexVec;
use crate::ops::EventExpr;
use crate::place::HierPlace;
use crate::types::{
    ClassId, Const, SourceMap, SrcLoc, Symbol, TimeScale, TimeUnit, TypeId, TypeTable,
};

define_id!(
    /// Definition.
    DefId,
    "def"
);
define_id!(
    /// Package.
    PkgId,
    "pkg"
);
define_id!(
    /// Instance.
    InstId,
    "inst"
);
define_id!(
    /// Variable in a definition or package.
    VarId,
    "v"
);
define_id!(
    /// Process in a definition.
    ProcId,
    "p"
);
define_id!(
    /// Function/task in a definition or package.
    FuncId,
    "f"
);
define_id!(
    /// DPI import.
    ImportId,
    "imp"
);

/// The whole elaborated design.
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug)]
pub struct Design {
    /// Interned types.
    pub types: TypeTable,
    /// Unique elaborated bodies.
    pub defs: IndexVec<DefId, Definition>,
    /// Packages.
    pub packages: IndexVec<PkgId, Package>,
    /// Classes.
    pub classes: IndexVec<ClassId, Class>,
    /// DPI imports.
    pub imports: IndexVec<ImportId, DpiImport>,
    /// DPI exports (SV functions callable from C).
    pub exports: Vec<DpiExport>,
    /// The instance hierarchy.
    pub insts: IndexVec<InstId, Instance>,
    /// Roots of the hierarchy.
    pub tops: Vec<InstId>,
    /// Global timescale.
    pub timescale: TimeScale,
    /// File table.
    pub files: SourceMap,
    /// Modules Verilator keeps out of their parents: marked `/*verilator no_inline_module*/`, or
    /// holding a class (`V3Inline` "Contains class"). Each instance is a scope of its own instead
    /// of being flattened (see [`Design::vl_order`]); interfaces never inline either.
    #[serde(default)]
    pub no_inline: Vec<String>,
    /// Position of each instance in [`Design::vl_order`] (empty: not recorded, computed on demand).
    #[serde(default)]
    pub vl_rank: Vec<u32>,
    /// Inline C++ (`$c`) that calls out of the model: each text becomes a C function
    /// `carc_cpp_<n>` the host compiles next to the user's C++ (see [`InlineC`]); the design
    /// reaches it through the DPI import of the same name.
    #[serde(default)]
    pub inline_c: Vec<InlineC>,
    /// Call sites of user system tasks and functions (`--vpi`, IEEE 1800-2023 36.5): the
    /// placeholder `SysFn::Ignored("systf\u{1}<name>\u{1}<index>")` names its entry here.
    #[serde(default)]
    pub systf: Vec<SystfSite>,
    /// Four-state variables that nothing wrote start as X (`--four-state`, LRM 6.8) instead of 0
    /// (`--x-initial 0|fast`, and every two-state design, whose types hold no X anyway). Set by
    /// the driver after elaboration; every back end reads it, so they agree.
    #[serde(default)]
    pub x_initial: bool,
    /// Static RNG keys fixed before instances were merged (`flatten`): `(procs, inits)` as
    /// [`Design::static_rng_keys`] computes them, keyed by `(instance, index)` of this design.
    /// `None`: compute from the instance tree.
    #[serde(default)]
    pub static_rng: Option<StaticRng>,
    /// `%p` follows IEEE 1800-2023 21.2.1.6 (`ElabOptions::lrm_sysio`): the integral elements of an
    /// aggregate print as they would unformatted (decimal, `x`/`z` kept), not as Verilator's `'h`.
    #[serde(default)]
    pub lrm_pattern: bool,
    /// Some `$assertoff`/`$assertcontrol`/... carries a scope list (IEEE 1800-2023 20.11): assertion
    /// checks then ask for the state of their own instance and label. Set by elaboration
    /// ([`Design::scan_assert_scoped`]); without it every check reads the one global state.
    #[serde(default)]
    pub assert_scoped: bool,
    /// Static VPI objects the IR does not keep (`--vpi`, IEEE 1800-2023 clause 37): typespecs,
    /// typedefs, named events, tasks and functions, clocking blocks, ... See [`VpiMeta`].
    #[serde(default)]
    pub vpi: VpiMeta,
}

/// One static VPI object (clause 37): its class, name, integer and string properties, single
/// relations and iterations. Relations name other objects of [`VpiMeta::objs`] by index.
#[derive(serde::Serialize, serde::Deserialize, Clone, Default, PartialEq, Eq, Debug)]
pub struct VpiObj {
    /// `vpiType`.
    pub ty: i32,
    /// `vpiName`; `None` is NULL (clause 37.25 detail 1: built-in types have no name).
    pub name: Option<String>,
    /// Integer properties `(property, value)`.
    pub ints: Vec<(i32, i32)>,
    /// String properties other than the name `(property, value)`.
    pub strs: Vec<(i32, String)>,
    /// One-to-one relations `(vpi_handle type, target)`.
    pub rels: Vec<(i32, u32)>,
    /// One-to-many relations `(vpi_iterate type, targets)`.
    pub iters: Vec<(i32, Vec<u32>)>,
    /// Declared ranges `(left, right)`, leftmost first (`vpiRange` iteration); `(i32::MIN,
    /// i32::MIN)` is an empty range (a dynamic dimension, clause 37.22).
    pub ranges: Vec<(i32, i32)>,
}

/// An object listed in a scope: `vpi_iterate(iter, scope)` returns it.
#[derive(serde::Serialize, serde::Deserialize, Clone, Default, PartialEq, Eq, Debug)]
pub struct VpiItem {
    /// The definition that declares it.
    pub def: u32,
    /// Generate prefix of the declaring scope relative to the body (`""`, `"g[0]."`).
    pub scope: String,
    /// The `vpi_iterate` type it is returned for.
    pub iter: i32,
    /// Index into [`VpiMeta::objs`]; for `iter == -1` (a scope marker) the `vpiType` of the scope
    /// named by `scope` (a named block, task, function or clocking block, clause 37.12).
    pub obj: u32,
}

/// Static VPI objects of the design (`--vpi` only; empty otherwise).
#[derive(serde::Serialize, serde::Deserialize, Clone, Default, PartialEq, Eq, Debug)]
pub struct VpiMeta {
    /// The objects.
    pub objs: Vec<VpiObj>,
    /// Which scope lists which object.
    pub items: Vec<VpiItem>,
    /// Port connections that are a whole variable or net of the parent (`vpiHighConn`).
    pub conns: Vec<VpiConn>,
}

/// An instance port connected to a plain variable or net of the parent scope.
#[derive(serde::Serialize, serde::Deserialize, Clone, Default, PartialEq, Eq, Debug)]
pub struct VpiConn {
    /// The child instance.
    pub inst: u32,
    /// The port of the child.
    pub port: String,
    /// The variable, as the parent's table names it (`g[0].v` inside a generate block).
    pub var: String,
}

/// Seeds of the static processes and initializer objects of a design whose hierarchy was merged
/// into one instance; see [`Design::static_rng_keys`].
#[derive(serde::Serialize, serde::Deserialize, Clone, Default, PartialEq, Eq, Debug)]
pub struct StaticRng {
    /// `(instance, process index, key)`.
    pub procs: Vec<(u32, u32, u64)>,
    /// `(instance, variable index, key)`.
    pub inits: Vec<(u32, u32, u64)>,
}

/// One `$c("...")` / `$cN("...")` whose C++ text the host compiles: the text pieces and the
/// operand expressions interleave (`parts`: `Ok(text)` or `Err(operand index)`), as in
/// Verilator's `AstCExpr`/`AstCStmt` (`V3Width.cpp` visit `AstCExpr`).
#[derive(serde::Serialize, serde::Deserialize, Clone, PartialEq, Eq, Debug)]
pub struct InlineC {
    /// The C symbol, `carc_cpp_<n>`.
    pub name: Symbol,
    /// Text and operand pieces, in order.
    pub parts: Vec<InlinePart>,
    /// Number of operands.
    pub nargs: usize,
    /// Result width in bits (0: a statement, no value).
    pub ret_bits: u32,
    /// The text is Rust (`--inline-rust`), not C++: the function is `carc_inline_<n>` of the
    /// generated `inline_rust` module and its operands keep their natural types.
    #[serde(default)]
    pub rust: bool,
    /// `$cpure(...)`: an expression without side effects (no handle in the Rust form).
    #[serde(default)]
    pub pure_fn: bool,
    /// Source file and line of the first `$c` with this text (error mapping, doc comments).
    #[serde(default)]
    pub at: (String, u32),
}

/// One call of a user system task or function (`$name(args)` of a PLI library's
/// `vpi_register_systf`): the host function runs it through the VPI layer.
#[derive(serde::Serialize, serde::Deserialize, Clone, PartialEq, Eq, Debug)]
pub struct SystfSite {
    /// The name with its `$`.
    pub name: String,
    /// Source file and line.
    pub at: (String, u32),
    /// The arguments in order.
    pub args: Vec<SystfArg>,
}

/// One argument of a [`SystfSite`].
#[derive(serde::Serialize, serde::Deserialize, Clone, PartialEq, Eq, Debug)]
pub struct SystfArg {
    /// Width in bits (0: not a bit vector).
    pub width: u32,
    /// A constant expression.
    pub konst: bool,
    /// A `real` value (the host receives its IEEE bits, 64 wide).
    #[serde(default)]
    pub real: bool,
    /// A plain variable of the calling scope: its name, which a public variable carries in the
    /// VPI table (the argument handle then reads and writes the variable).
    pub var: Option<String>,
}

/// A piece of inline C++.
#[derive(serde::Serialize, serde::Deserialize, Clone, PartialEq, Eq, Debug)]
pub enum InlinePart {
    /// Verbatim text.
    Text(String),
    /// Operand `i`, an `int`/`long long` parameter of the C function.
    Arg(usize),
}

/// Who owns a subroutine (for [`Design::process_is_timed`]).
#[derive(Clone, Copy)]
enum FnOwner {
    Def(DefId),
    Pkg(PkgId),
    Class(ClassId),
}

/// A subroutine of a definition, package or class.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum FnKey {
    /// Function of a definition.
    Def(DefId, FuncId),
    /// Function of a package.
    Pkg(PkgId, FuncId),
    /// Method of a class.
    Class(ClassId, FuncId),
}

impl Default for Design {
    fn default() -> Self {
        Self::new()
    }
}

impl Design {
    /// Empty design.
    pub fn new() -> Self {
        Design {
            types: TypeTable::new(),
            defs: IndexVec::new(),
            packages: IndexVec::new(),
            classes: IndexVec::new(),
            imports: IndexVec::new(),
            exports: Vec::new(),
            insts: IndexVec::new(),
            tops: Vec::new(),
            timescale: TimeScale::default(),
            files: SourceMap::default(),
            no_inline: Vec::new(),
            vl_rank: Vec::new(),
            inline_c: Vec::new(),
            systf: Vec::new(),
            x_initial: false,
            static_rng: None,
            lrm_pattern: false,
            assert_scoped: false,
            vpi: VpiMeta::default(),
        }
    }

    /// Does Verilator keep instance `i` as a scope of its own?
    pub fn is_no_inline(&self, i: InstId) -> bool {
        let def = &self.defs[self.insts[i].def];
        def.kind == DefKind::Interface || self.no_inline.iter().any(|n| n == def.name.as_str())
    }

    /// The order in which Verilator runs same-region processes of different instances (`initial`
    /// blocks at time 0 and the processes started with them; the order in which one trigger
    /// releases `always` blocks is not modelled by this). `V3Inline` flattens every
    /// instance into its parent, appending the child's logic after the parent's own, bottom up
    /// over the module graph sorted by `(rank, fanout)` (`V3Graph::order`); a parent's inlined
    /// children therefore follow its own logic from the largest sub-hierarchy (fanout: the
    /// instance count of every module reached below it, plus its own) to the smallest, and in
    /// reverse cell order among equals. Instances of `no_inline` modules are scopes of their own
    /// that follow the scope they sit in, in cell order. Every instance appears once. Found by
    /// running the reference on nested hierarchies (`t_x_rand_stability`,
    /// `t_assert_ctl_immediate`).
    ///
    /// [`Design::compute_vl_rank`] records the order; elaboration calls it before anything
    /// duplicates definitions, because the fanout counts instances per definition.
    pub fn vl_order(&self) -> Vec<InstId> {
        if self.vl_rank.len() == self.insts.len() {
            let mut v: Vec<InstId> = self.insts.indices().collect();
            v.sort_by_key(|i| self.vl_rank[i.index()]);
            return v;
        }
        self.vl_order_fresh()
    }

    /// Record [`Design::vl_order`] for the design as it is now.
    pub fn compute_vl_rank(&mut self) {
        let order = self.vl_order_fresh();
        let mut rank = vec![u32::MAX; self.insts.len()];
        for (r, i) in order.iter().enumerate() {
            rank[i.index()] = r as u32;
        }
        // an instance no top reaches keeps instance order after the rest
        for (next, r) in (order.len() as u32..).zip(rank.iter_mut().filter(|r| **r == u32::MAX)) {
            *r = next;
        }
        self.vl_rank = rank;
    }

    /// The RNG key of every process, `(instance, process index) -> key` (IEEE 1800-2023 18.14.1).
    /// See [`Design::static_rng_keys`].
    pub fn proc_rng_keys(&self) -> std::collections::HashMap<(usize, usize), u64> {
        self.static_rng_keys().0
    }

    /// The RNG key of every variable initializer that creates a class object, `(instance,
    /// variable index) -> key` (18.14.1: "static declaration initializer"). See
    /// [`Design::static_rng_keys`].
    pub fn var_init_rng_keys(&self) -> std::collections::HashMap<(usize, usize), u64> {
        self.static_rng_keys().1
    }

    /// Seeds of the static processes and static initializer objects (IEEE 1800-2023 18.14.1).
    /// Every instance owns an initialization RNG; the n-th static process (in declaration order)
    /// takes the n-th value of it, as does every class object created by a variable initializer,
    /// interleaved with the processes in declaration order. A "value" here is a key derived from
    /// the hierarchical path of the instance and the ordinal n, mixed with the default seed when
    /// the RNG is first used; the default seed is implementation-defined (18.14.1), and giving
    /// each instance its own path-derived stream keeps instances of one module from drawing
    /// identical numbers. The key does not depend on source positions, only on their order, so an
    /// edit that keeps the creation order (blank lines, comments), or adds a process or object at
    /// the end of a module, moves no earlier draw. Processes that are not procedural blocks
    /// (continuous assignments, sampling and clocking processes) count in an ordinal space of
    /// their own. A flattened (`inline`) design keeps its instances, so it numbers per instance.
    #[allow(clippy::type_complexity)]
    pub fn static_rng_keys(
        &self,
    ) -> (
        std::collections::HashMap<(usize, usize), u64>,
        std::collections::HashMap<(usize, usize), u64>,
    ) {
        if let Some(f) = &self.static_rng {
            let m = |v: &[(u32, u32, u64)]| {
                v.iter()
                    .map(|&(i, p, k)| ((i as usize, p as usize), k))
                    .collect()
            };
            return (m(&f.procs), m(&f.inits));
        }
        fn mix(h: u64, x: u64) -> u64 {
            let h = (h ^ x).wrapping_mul(0x0000_0100_0000_01b3);
            h ^ (h >> 29)
        }
        let mut procs = std::collections::HashMap::new();
        let mut inits = std::collections::HashMap::new();
        // the variable initializers of each definition that create an object
        let mut makes: std::collections::HashMap<DefId, Vec<(u32, u32, u32, usize)>> =
            std::collections::HashMap::new();
        for (iid, inst) in self.insts.iter_enumerated() {
            let mut names = Vec::new();
            let mut at = Some(iid);
            while let Some(i) = at {
                names.push(self.insts[i].name.to_string());
                at = self.insts[i].parent;
            }
            let mut base = 0xcbf2_9ce4_8422_2325u64;
            for n in names.iter().rev() {
                for b in n.bytes().chain(std::iter::once(b'.')) {
                    base = mix(base, u64::from(b));
                }
            }
            let def = &self.defs[inst.def];
            // (space, file, line, col, is-variable, index)
            let mut ents: Vec<(u8, u32, u32, u32, u8, usize)> = Vec::new();
            for (pid, p) in def.procs.iter_enumerated() {
                let space = match p.kind {
                    ProcKind::Initial
                    | ProcKind::Final
                    | ProcKind::Always
                    | ProcKind::AlwaysComb
                    | ProcKind::AlwaysLatch
                    | ProcKind::AlwaysFF => 0,
                    _ => 2,
                };
                ents.push((space, p.loc.file, p.loc.line, p.loc.col, 0, pid.index()));
            }
            let creators = makes.entry(inst.def).or_insert_with(|| {
                def.vars
                    .iter_enumerated()
                    .filter(|(_, v)| {
                        v.init.is_some_and(|b| {
                            def.bodies[b]
                                .values
                                .iter()
                                .any(|vd| matches!(vd.op, crate::ops::Op::New { .. }))
                        })
                    })
                    .map(|(vid, v)| (v.loc.file, v.loc.line, v.loc.col, vid.index()))
                    .collect()
            });
            for &(f, l, c, vi) in creators.iter() {
                ents.push((1, f, l, c, 1, vi));
            }
            ents.sort();
            let mut ord = [0u64; 3];
            for (space, _, _, _, is_var, idx) in ents {
                let n = ord[usize::from(space)];
                ord[usize::from(space)] += 1;
                let h = mix(mix(base, u64::from(space) + 1), n) & !(1 << 63);
                if is_var == 1 {
                    inits.insert((iid.index(), idx), h);
                } else {
                    procs.insert((iid.index(), idx), h);
                }
            }
        }
        (procs, inits)
    }

    /// Fix the static RNG keys now (see [`Design::static_rng_keys`]): later passes that renumber
    /// or drop processes keep them with [`Design::remap_static_rng`], so a process draws the
    /// same numbers whatever the optimiser removed before it.
    pub fn compute_static_rng(&mut self) {
        self.static_rng = None;
        let (p, i) = self.static_rng_keys();
        let flat = |m: std::collections::HashMap<(usize, usize), u64>| {
            let mut v: Vec<(u32, u32, u64)> = m
                .into_iter()
                .map(|((a, b), k)| (a as u32, b as u32, k))
                .collect();
            v.sort_unstable();
            v
        };
        self.static_rng = Some(StaticRng {
            procs: flat(p),
            inits: flat(i),
        });
    }

    /// The processes of definition `def` were replaced by the ones listed: `new_to_old[i]` is
    /// the old index of the new process `i`. Carry the keys of the instances of `def` over.
    pub fn remap_static_rng(&mut self, def: DefId, new_to_old: &[usize]) {
        let Some(sr) = self.static_rng.take() else {
            return;
        };
        let insts: std::collections::HashSet<u32> = self
            .insts
            .iter_enumerated()
            .filter(|(_, i)| i.def == def)
            .map(|(id, _)| id.index() as u32)
            .collect();
        let mut old: std::collections::HashMap<(u32, u32), u64> = std::collections::HashMap::new();
        let mut procs: Vec<(u32, u32, u64)> = Vec::new();
        for (i, p, k) in sr.procs {
            if insts.contains(&i) {
                old.insert((i, p), k);
            } else {
                procs.push((i, p, k));
            }
        }
        for &i in &insts {
            for (new, &o) in new_to_old.iter().enumerate() {
                if let Some(&k) = old.get(&(i, o as u32)) {
                    procs.push((i, new as u32, k));
                }
            }
        }
        procs.sort_unstable();
        self.static_rng = Some(StaticRng {
            procs,
            inits: sr.inits,
        });
    }

    /// Where each `initial` block is started: slot (the process the walk over instances in index
    /// order reaches n-th) to the process that takes the slot. Verilator runs every untimed
    /// `initial` (`_eval_initial`) before any timed one (the coroutines `Vtiming__<n>` that
    /// `_eval_initial` starts last), each group in [`Design::vl_order`]; the n-th block in that
    /// sequence takes the n-th slot, and every other process keeps its position. Empty when the
    /// two sequences disagree on the count.
    pub fn vl_initial_slots(&self) -> std::collections::HashMap<(InstId, usize), (InstId, usize)> {
        let initials = |iid: InstId| {
            self.defs[self.insts[iid].def]
                .procs
                .iter_enumerated()
                .filter(|(_, p)| p.kind == ProcKind::Initial)
                .map(|(pid, _)| (iid, pid.index()))
                .collect::<Vec<_>>()
        };
        let slots: Vec<_> = self.insts.indices().flat_map(initials).collect();
        let mut order: Vec<_> = self.vl_order().into_iter().flat_map(initials).collect();
        if slots.len() != order.len() {
            return Default::default();
        }
        let mut memo = std::collections::HashMap::new();
        let timed: std::collections::HashMap<(InstId, usize), bool> = order
            .iter()
            .map(|&(i, p)| ((i, p), self.process_is_timed(i, ProcId::new(p), &mut memo)))
            .collect();
        order.sort_by_key(|k| timed[k]); // stable: false (untimed) first
        slots.into_iter().zip(order).collect()
    }

    /// Does process `p` of instance `inst` contain timing control, directly or through a task it
    /// calls (Verilator turns such a process into a coroutine, `V3Timing`)?
    pub fn process_is_timed(
        &self,
        inst: InstId,
        p: ProcId,
        memo: &mut std::collections::HashMap<FnKey, bool>,
    ) -> bool {
        let def = self.insts[inst].def;
        self.body_is_timed(
            FnOwner::Def(def),
            Some(inst),
            &self.defs[def].bodies[self.defs[def].procs[p].body],
            memo,
        )
    }

    fn body_is_timed(
        &self,
        owner: FnOwner,
        at: Option<InstId>,
        body: &Body,
        memo: &mut std::collections::HashMap<FnKey, bool>,
    ) -> bool {
        if body.may_suspend() {
            return true;
        }
        body.values.iter().any(|v| {
            let crate::ops::Op::Call { callee, .. } = &v.op else {
                return false;
            };
            let key = match callee {
                crate::ops::Callee::Func(f) => match owner {
                    FnOwner::Def(d) => FnKey::Def(d, *f),
                    FnOwner::Pkg(p) => FnKey::Pkg(p, *f),
                    FnOwner::Class(c) => FnKey::Class(c, *f),
                },
                crate::ops::Callee::Pkg(p, f) => FnKey::Pkg(*p, *f),
                crate::ops::Callee::Method(_, c, f) | crate::ops::Callee::Static(c, f) => {
                    FnKey::Class(*c, *f)
                }
                crate::ops::Callee::Hier(path, f) => {
                    match at.and_then(|a| self.resolve_hier(a, path)) {
                        Some(t) => FnKey::Def(self.insts[t].def, *f),
                        None => return false,
                    }
                }
                crate::ops::Callee::Virtual(_, slot) => {
                    // any implementation of the slot may wait
                    return self.classes.iter().any(|c| {
                        c.vtable
                            .get(*slot as usize)
                            .is_some_and(|&(cls, f)| self.func_is_timed(FnKey::Class(cls, f), memo))
                    });
                }
            };
            self.func_is_timed(key, memo)
        })
    }

    fn func_is_timed(&self, key: FnKey, memo: &mut std::collections::HashMap<FnKey, bool>) -> bool {
        if let Some(&r) = memo.get(&key) {
            return r;
        }
        // recursion: assume it does not wait while it is being decided
        memo.insert(key, false);
        let (owner, body) = match key {
            FnKey::Def(d, f) => {
                let df = &self.defs[d];
                (FnOwner::Def(d), df.funcs.get(f).map(|x| &df.bodies[x.body]))
            }
            FnKey::Pkg(p, f) => {
                let pk = &self.packages[p];
                (FnOwner::Pkg(p), pk.funcs.get(f).map(|x| &pk.bodies[x.body]))
            }
            FnKey::Class(c, f) => {
                let cl = &self.classes[c];
                (
                    FnOwner::Class(c),
                    cl.funcs.get(f).map(|x| &cl.bodies[x.body]),
                )
            }
        };
        let r = body.is_some_and(|b| self.body_is_timed(owner, None, b, memo));
        memo.insert(key, r);
        r
    }

    fn resolve_hier(&self, at: InstId, p: &crate::place::HierPath) -> Option<InstId> {
        use crate::place::HierRoot;
        let mut cur = match p.root {
            HierRoot::Up(n) => {
                let mut c = at;
                for _ in 0..n {
                    c = self.insts[c].parent?;
                }
                c
            }
            HierRoot::Top(k) => *self.tops.get(k as usize)?,
        };
        for &s in &p.steps {
            cur = *self.insts[cur].children.get(s as usize)?;
        }
        Some(cur)
    }

    fn vl_order_fresh(&self) -> Vec<InstId> {
        // `count`: the cells that instantiate each definition (the in-edges of its module vertex
        // in `V3Inline`'s graph), one per child of a definition's first instance. Elaborated
        // instances would count a cell of a module that is itself instantiated n times n times.
        let mut count: std::collections::HashMap<DefId, u64> = std::collections::HashMap::new();
        let mut rep: std::collections::HashMap<DefId, InstId> = std::collections::HashMap::new();
        for (i, inst) in self.insts.iter_enumerated() {
            rep.entry(inst.def).or_insert(i);
        }
        for &r in rep.values() {
            for &c in &self.insts[r].children {
                *count.entry(self.insts[c].def).or_default() += 1;
            }
        }
        let mut memo = std::collections::HashMap::new();
        let mut fan = |d: &Design, def: DefId| d.vl_fanout(def, &count, &rep, &mut memo);
        let mut cell_fanout: Vec<u64> = vec![0; self.insts.len()];
        for (i, inst) in self.insts.iter_enumerated() {
            cell_fanout[i.index()] = fan(self, inst.def) + 1;
        }
        let mut out = Vec::with_capacity(self.insts.len());
        for &t in &self.tops {
            self.vl_scope(t, &cell_fanout, &mut out);
        }
        out
    }

    /// `V3Graph::orderDFSIterate` for a module vertex: the fanout of the cells in its body plus
    /// the number of cells that instantiate it.
    fn vl_fanout(
        &self,
        def: DefId,
        count: &std::collections::HashMap<DefId, u64>,
        rep: &std::collections::HashMap<DefId, InstId>,
        memo: &mut std::collections::HashMap<DefId, u64>,
    ) -> u64 {
        if let Some(&f) = memo.get(&def) {
            return f;
        }
        let mut f = count.get(&def).copied().unwrap_or(0);
        if let Some(&r) = rep.get(&def) {
            for &c in &self.insts[r].children {
                f += self.vl_fanout(self.insts[c].def, count, rep, memo) + 1;
            }
        }
        memo.insert(def, f);
        f
    }

    fn vl_scope(&self, b: InstId, fanout: &[u64], out: &mut Vec<InstId>) {
        self.vl_flat(b, fanout, out);
        let mut nested = Vec::new();
        self.vl_nested(b, &mut nested);
        for n in nested {
            self.vl_scope(n, fanout, out);
        }
    }

    fn vl_flat(&self, x: InstId, fanout: &[u64], out: &mut Vec<InstId>) {
        out.push(x);
        let mut kids: Vec<InstId> = self.insts[x]
            .children
            .iter()
            .copied()
            .filter(|&c| !self.is_no_inline(c))
            .collect();
        // ascending (fanout, cell order), appended last-first
        kids.sort_by_key(|c| fanout[c.index()]);
        for &c in kids.iter().rev() {
            self.vl_flat(c, fanout, out);
        }
    }

    fn vl_nested(&self, x: InstId, out: &mut Vec<InstId>) {
        for &c in &self.insts[x].children {
            if self.is_no_inline(c) {
                out.push(c);
            } else {
                self.vl_nested(c, out);
            }
        }
    }
}

/// How a value crosses the DPI-C boundary (`svdpi.h`, LRM H.7), decided by the SystemVerilog type
/// as written (`int unsigned` and `bit [31:0]` are the same CIR type but different C types).
#[derive(
    serde::Serialize, serde::Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default, Hash,
)]
pub enum DpiC {
    /// Not classified (hand-built imports, or a type that cannot cross yet): inferred from the CIR
    /// type.
    #[default]
    Other,
    /// `void` return.
    Void,
    /// `byte`, `shortint`, `int`, `longint` ([`DpiC::Int::bits`] 8, 16, 32 or 64) and unsigned forms.
    Int {
        /// 8, 16, 32 or 64.
        bits: u8,
        /// Declared `unsigned`.
        unsigned: bool,
    },
    /// Scalar `bit` (`svBit`).
    Bit,
    /// Scalar `logic`/`reg` (`svLogic`).
    Logic,
    /// Packed two-state vector (`svBitVecVal[]`).
    BitVec,
    /// Packed four-state vector, `integer`, `time` (`svLogicVecVal[]`).
    LogicVec,
    /// `real`.
    Real,
    /// `shortreal`.
    ShortReal,
    /// `string`.
    Str,
    /// `chandle`.
    Chandle,
    /// An open array (`input int a []`, LRM H.12): passed as an `svOpenArrayHandle`. The CIR
    /// type of the formal is a `Dynamic` per open dimension around the element type; the
    /// bounds and element size come from the actual argument at the call.
    Open,
}

/// A DPI-C import declaration.
#[derive(serde::Serialize, serde::Deserialize, Clone, PartialEq, Debug)]
pub struct DpiImport {
    /// C name.
    pub name: Symbol,
    /// Argument types.
    pub args: Vec<TypeId>,
    /// Return type.
    pub ret: TypeId,
    /// Direction of each argument (`Input` when empty). `Output`/`Inout` arguments are passed to C
    /// by pointer and copied back (spec section 9, "DPI").
    pub dirs: Vec<crate::body::ArgDir>,
    /// `pure`: no side effects, so calls may be removed or merged.
    pub pure_fn: bool,
    /// `context`: the C code may call exports or query the scope.
    pub context: bool,
    /// Declared as a `task` (it may call exported tasks and consume time).
    pub is_task: bool,
    /// C class of each argument (empty: infer from `args`).
    #[serde(default)]
    pub arg_c: Vec<DpiC>,
    /// C class of the return value.
    #[serde(default)]
    pub ret_c: DpiC,
    /// Formal argument names (for the generated `<prefix>__Dpi.h`; may be empty).
    #[serde(default)]
    pub arg_names: Vec<Symbol>,
    /// The import is a `$c` with Rust text (`--inline-rust`, [`InlineC::rust`]): the callee takes
    /// the scoped model handle first (not for `$cpure`) and reaches the whole model, so a call
    /// keeps its unit on the event kernel.
    #[serde(default)]
    pub inline_rust: bool,
}

impl DpiImport {
    /// An all-input, non-pure, non-context function import.
    pub fn new(name: Symbol, args: Vec<TypeId>, ret: TypeId) -> DpiImport {
        DpiImport {
            name,
            args,
            ret,
            dirs: Vec::new(),
            pure_fn: false,
            context: false,
            is_task: false,
            arg_c: Vec::new(),
            ret_c: DpiC::Other,
            arg_names: Vec::new(),
            inline_rust: false,
        }
    }
}

/// A `DPI-C` export: SV function `func` is callable from C as `c_name`.
#[derive(serde::Serialize, serde::Deserialize, Clone, PartialEq, Debug)]
pub struct DpiExport {
    /// C name.
    pub c_name: Symbol,
    /// The package the function lives in, or `None` for the definition `def`.
    pub pkg: Option<PkgId>,
    /// The definition holding the function when `pkg` is `None`.
    pub def: Option<DefId>,
    /// The function.
    pub func: FuncId,
    /// C class of each argument (empty: not recorded).
    #[serde(default)]
    pub arg_c: Vec<DpiC>,
    /// C class of the return value.
    #[serde(default)]
    pub ret_c: DpiC,
    /// Formal argument names.
    #[serde(default)]
    pub arg_names: Vec<Symbol>,
    /// Direction of each argument.
    #[serde(default)]
    pub dirs: Vec<crate::body::ArgDir>,
    /// Bit width of each argument (the vector length a C caller passes).
    #[serde(default)]
    pub arg_w: Vec<u32>,
}

/// A class (spec section 9, "Classes"). Parameterized classes are elaborated specializations: each
/// specialization is its own `Class`.
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug)]
pub struct Class {
    /// Name.
    pub name: Symbol,
    /// Base class.
    pub base: Option<ClassId>,
    /// Own instance fields. A field's `FieldId` is its index in the flattened layout: the base
    /// class's fields first (recursively), then these.
    pub fields: Vec<(Symbol, TypeId)>,
    /// Static properties, addressed by `Place::ClassStatic(class, index)`.
    pub statics: Vec<(Symbol, TypeId)>,
    /// Static property initialisers `(index into statics, body returning the value)`, run once
    /// before time 0 in this order.
    pub static_inits: Vec<(u32, BodyId)>,
    /// Constructor (`new`). Called by `Op::New` with `this` followed by the arguments. Elaboration
    /// synthesises one for every class, including the implicit `super.new()` call and the property
    /// initialisers. A hand-built class without one gets all-default fields, and inherits the
    /// nearest base constructor that takes no arguments.
    pub ctor: Option<FuncId>,
    /// Virtual table: slot number to implementing `(class, function)`. A derived class's table
    /// starts with its base's slots (same numbers); an override replaces the entry, a new virtual
    /// method appends a slot.
    pub vtable: Vec<(ClassId, FuncId)>,
    /// Interface classes this class implements or extends, directly or through a base class or
    /// another interface class (IEEE 1800-2023 8.26). A handle of an interface class type may
    /// hold an object of any class that lists it. The interface class's own methods have
    /// vtable slots in every such class (see `elab::class::link_interfaces`).
    #[serde(default)]
    pub ifaces: Vec<ClassId>,
    /// Methods. A non-static method's body has `this` as `params[0]` (type `Class(self)`); the
    /// remaining parameters are the declared arguments.
    pub funcs: IndexVec<FuncId, Func>,
    /// Method bodies.
    pub bodies: IndexVec<BodyId, Body>,
}

impl Class {
    /// A class with no members.
    pub fn new(name: &str, base: Option<ClassId>) -> Self {
        Class {
            name: Symbol::new(name),
            base,
            fields: Vec::new(),
            statics: Vec::new(),
            static_inits: Vec::new(),
            ctor: None,
            vtable: Vec::new(),
            ifaces: Vec::new(),
            funcs: IndexVec::new(),
            bodies: IndexVec::new(),
        }
    }
}

impl Design {
    /// True when a control call of any body names scopes or assertions (more than the control type
    /// and the assertion-type mask among its operands).
    pub fn scan_assert_scoped(&self) -> bool {
        let scoped = |b: &crate::Body| {
            b.values.iter().any(|vd| {
                matches!(&vd.op, crate::Op::SysCall(crate::SysFn::AssertCtl { .. }, a) if a.len() > 2)
            })
        };
        self.defs.iter().any(|d| d.bodies.iter().any(scoped))
            || self.packages.iter().any(|p| p.bodies.iter().any(scoped))
            || self.classes.iter().any(|c| c.bodies.iter().any(scoped))
    }

    /// The flattened instance-field layout of `c`: base-class fields first.
    pub fn class_fields(&self, c: ClassId) -> Vec<(Symbol, TypeId)> {
        let mut chain = vec![c];
        while let Some(b) = self.classes[*chain.last().expect("non-empty")].base {
            if chain.contains(&b) {
                break;
            }
            chain.push(b);
        }
        chain
            .iter()
            .rev()
            .flat_map(|k| self.classes[*k].fields.iter().cloned())
            .collect()
    }

    /// True if `c` is `base` or derives from it.
    pub fn class_derives(&self, c: ClassId, base: ClassId) -> bool {
        let mut cur = Some(c);
        let mut steps = 0;
        while let Some(k) = cur {
            if k == base || self.classes[k].ifaces.contains(&base) {
                return true;
            }
            steps += 1;
            if steps > self.classes.len() {
                return false;
            }
            cur = self.classes[k].base;
        }
        false
    }
}

/// A package: variables and subroutines.
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug)]
pub struct Package {
    /// Name.
    pub name: Symbol,
    /// Variables.
    pub vars: IndexVec<VarId, Var>,
    /// Functions and tasks.
    pub funcs: IndexVec<FuncId, Func>,
    /// Bodies.
    pub bodies: IndexVec<BodyId, Body>,
    /// Location.
    pub loc: SrcLoc,
}

/// Kinds of definition.
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum DefKind {
    Module,
    Interface,
    /// Program blocks run their processes in the reactive region.
    Program,
}

/// A unique elaborated body.
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug)]
pub struct Definition {
    /// Name.
    pub name: Symbol,
    /// Kind.
    pub kind: DefKind,
    /// `timeunit`.
    pub time_unit: TimeUnit,
    /// `timeprecision`.
    pub time_precision: TimeUnit,
    /// Ports, nets, variables, parameters.
    pub vars: IndexVec<VarId, Var>,
    /// Processes.
    pub procs: IndexVec<ProcId, Process>,
    /// Functions and tasks.
    pub funcs: IndexVec<FuncId, Func>,
    /// All bodies.
    pub bodies: IndexVec<BodyId, Body>,
    /// Modports (interfaces only).
    pub modports: Vec<Modport>,
    /// Drive strengths of continuous assignments and gate outputs (LRM 28.11); a `ContAssign`
    /// process not listed drives `strong0`/`strong1`. `pullup`/`pulldown` are a `ContAssign` of
    /// a constant with `pull` strength.
    pub drives: Vec<(ProcId, DriveStrength)>,
    /// Value domain chosen when this definition was elaborated (design-v2 section 3.2).
    /// `true` is LRM four-state: types keep the `logic`/`reg`/net four-state of the source.
    /// `false` is Verilator's two-state model: variables, expression results and constants were
    /// lowered to two-state types (unknown bits already mapped to 0 or 1 by `--x-assign`), and
    /// only the nets of a design that resolves tri-state drivers keep four-state types. Every
    /// consumer of the IR reads the domain from the types; the flag records the choice.
    pub four_state: bool,
    /// Location.
    pub loc: SrcLoc,
}

/// A drive strength level (LRM 28.11), weakest first. `trireg` capacitor strengths are not modelled.
#[derive(
    serde::Serialize, serde::Deserialize, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug,
)]
pub enum Strength {
    /// `highz`: the driver contributes nothing for that value.
    HighZ,
    Weak,
    Pull,
    Strong,
    Supply,
}

/// `(strength0, strength1)` of a driver.
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct DriveStrength {
    /// Strength when driving 0.
    pub zero: Strength,
    /// Strength when driving 1.
    pub one: Strength,
}

impl DriveStrength {
    /// The default, `(strong0, strong1)`.
    pub const STRONG: DriveStrength = DriveStrength {
        zero: Strength::Strong,
        one: Strength::Strong,
    };
}

impl Definition {
    /// Empty definition.
    pub fn new(name: &str, kind: DefKind) -> Self {
        Definition {
            name: Symbol::new(name),
            kind,
            time_unit: TimeUnit::PS,
            time_precision: TimeUnit::PS,
            vars: IndexVec::new(),
            procs: IndexVec::new(),
            funcs: IndexVec::new(),
            bodies: IndexVec::new(),
            modports: Vec::new(),
            drives: Vec::new(),
            four_state: true,
            loc: SrcLoc::NONE,
        }
    }
}

/// A modport: named subset of an interface's variables with directions.
#[derive(serde::Serialize, serde::Deserialize, Clone, PartialEq, Debug)]
pub struct Modport {
    /// Name.
    pub name: Symbol,
    /// Members.
    pub members: Vec<(VarId, PortDir)>,
}

/// Port direction.
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum PortDir {
    Input,
    Output,
    Inout,
    Ref,
}

/// Variable lifetime.
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Lifetime {
    Static,
    Automatic,
}

/// Net types.
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum NetKind {
    Wire,
    Tri,
    Wand,
    Wor,
    Triand,
    Trior,
    Tri0,
    Tri1,
    Supply0,
    Supply1,
    Trireg,
    Uwire,
    /// User-defined nettype.
    User,
}

/// How multiple drivers of a net combine.
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Resolution {
    /// `wire`/`tri`/`uwire`: conflicting drivers give X.
    Wire,
    /// `wand`/`triand`: 0 dominates.
    Wand,
    /// `wor`/`trior`: 1 dominates.
    Wor,
    /// Undriven nets read 0.
    Tri0,
    /// Undriven nets read 1.
    Tri1,
    /// Undriven nets keep their last value.
    Trireg,
    /// A user resolution function (LRM 6.6.7): a function of the net's defining definition (or
    /// package) whose one parameter is the dynamic array of driver values and whose result is the
    /// net value. The net may have any data type. It runs once at time zero on an empty array and
    /// again whenever a driver changes.
    User(FuncId),
}

/// What kind of storage a `Var` is.
#[derive(serde::Serialize, serde::Deserialize, Clone, PartialEq, Debug)]
pub enum VarKind {
    /// A port (the storage is a variable; resolution happens on the net it connects to).
    Port { dir: PortDir },
    /// A net with driver resolution.
    Net {
        kind: NetKind,
        resolution: Resolution,
    },
    /// A variable.
    Variable { lifetime: Lifetime },
    /// A parameter, as a constant.
    Param { value: Const },
}

/// Attributes from metacomments / `.vlt`.
#[derive(serde::Serialize, serde::Deserialize, Clone, Default, PartialEq, Eq, Debug)]
pub struct VarAttrs {
    /// `public`.
    pub public: bool,
    /// Excluded from tracing.
    pub no_trace: bool,
    /// `split_var`.
    pub split_var: bool,
    /// `isolate_assignments`.
    pub isolate: bool,
    /// A variable or port that procedural blocks drive with Z (V3Tristate): every process that
    /// writes it is a separate driver of a resolved net, like a continuous assign. Without this
    /// flag a procedural write overwrites the value.
    pub proc_tri: bool,
    /// Declared with the `bit` keyword (VPI reports `vpiBitVar`; every other integral type is
    /// `vpiReg`, as `VLVF_BITVAR` in `V3EmitCSyms.cpp:327`).
    pub bit_var: bool,
    /// The declared type's VPI object class (clause 37.17): 0 `reg`/`logic`, 1 `bit`, 2 `int`,
    /// 3 `integer`, 4 `byte`, 5 `shortint`, 6 `longint`, 7 `time`, 8 enum, 10 packed struct, 11 packed
    /// union, 12 packed array of packed structs, 13 packed array of packed unions.
    pub vpi_kind: u8,
    /// The packed dimensions `[left:right]`, outermost first, of a packed array of structs or
    /// unions (`vpi_kind` 12/13): the IR type keeps only the width.
    #[serde(default)]
    pub vpi_packed: Vec<(i32, i32)>,
    /// A `localparam` (`vpiLocalParam`, clause 37.28; `--vpi` only).
    #[serde(default)]
    pub vpi_local: bool,
    /// The variable's typespec (`--vpi`): index into [`VpiMeta::objs`].
    #[serde(default)]
    pub vpi_ts: Option<u32>,
    /// Declared `time` (1) or `realtime` (2): the VCD `var_type` keyword of clause 21.7.2.1 (the
    /// IR types of `time` and `realtime` are the same as `logic [63:0]` and `real`).
    pub vcd_kw: u8,
    /// The declared `[msb:lsb]` of a one-dimensional packed vector, as the VCD `$var` reference
    /// prints it (the IR type keeps only the width): `reg [0:7]`, `reg [0:0]`.
    pub vcd_range: Option<(i32, i32)>,
    /// `public_flat_rd` (and `--public-flat-r`): VPI may read but not write it.
    pub public_rd: bool,
    /// `/*verilator forceable*/` or `.vlt` `forceable`: the `<name>__VforceEn` / `<name>__VforceVal`
    /// controls force the variable from outside the model (V3Force).
    pub forceable: bool,
}

/// A variable.
#[derive(serde::Serialize, serde::Deserialize, Clone, PartialEq, Debug)]
pub struct Var {
    /// Name.
    pub name: Symbol,
    /// Type.
    pub ty: TypeId,
    /// Kind.
    pub kind: VarKind,
    /// Declaration initializer: a body returning the initial value (time-0 semantics).
    pub init: Option<BodyId>,
    /// Attributes.
    pub attrs: VarAttrs,
    /// Location.
    pub loc: SrcLoc,
}

/// Process kinds.
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum ProcKind {
    ContAssign,
    Initial,
    Final,
    Always,
    AlwaysComb,
    AlwaysLatch,
    AlwaysFF,
    /// Sampling process (LRM 4.4.2.1 Preponed region): runs once before the first event of every
    /// time step, including time 0 before any `initial` block. The body is non-suspending and its
    /// blocking writes fill the shadow variables that `$sampled`, `$past` and clocking-block input
    /// skews read. The sensitivity is `Sensitivity::None`. The interpreter and the native event-kernel
    /// emitter run it; the static-schedule emitter reports it as unsupported.
    Preponed,
    /// Runs when its event expression fires, in the Observed region (after Active and NBA are
    /// empty, before Reactive): `#0` clocking-block input samples and the clocking event.
    /// Carried by the interpreter and the native event-kernel emitter.
    Observed,
    /// Runs when its event expression fires, in the Reactive region: clocking-block output
    /// drives. Carried by the interpreter and the native event-kernel emitter.
    Reactive,
    /// Runs once at the end of every time step (Postponed region), after `$strobe`; its body is
    /// non-suspending and may schedule delayed writes. The sensitivity is `Sensitivity::None`.
    /// Carried by the interpreter and the native event-kernel emitter.
    Postponed,
}

/// When a process runs.
#[derive(serde::Serialize, serde::Deserialize, Clone, PartialEq, Eq, Debug)]
pub enum Sensitivity {
    /// The body runs each time the explicit event expression fires (after first waiting for it).
    Explicit(EventExpr),
    /// The body runs when anything it reads changes; the read set is computed from the body
    /// (functions included; for `AlwaysComb` variables written in the block are excluded).
    Implicit,
    /// No implicit waiting: `Initial`/`Final` run once; `Always` restarts when the body ends.
    None,
}

/// A process.
#[derive(serde::Serialize, serde::Deserialize, Clone, PartialEq, Debug)]
pub struct Process {
    /// Kind.
    pub kind: ProcKind,
    /// Sensitivity.
    pub sens: Sensitivity,
    /// The body.
    pub body: BodyId,
    /// Location.
    pub loc: SrcLoc,
}

/// Function or task.
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum FuncKind {
    Function,
    /// May contain suspension terminators.
    Task,
}

/// Function or task.
#[derive(serde::Serialize, serde::Deserialize, Clone, PartialEq, Debug)]
pub struct Func {
    /// Name.
    pub name: Symbol,
    /// Function or task.
    pub kind: FuncKind,
    /// Return type (`Void` for tasks / void functions).
    pub ret: TypeId,
    /// Lifetime.
    pub lifetime: Lifetime,
    /// Body; `Body::params` lists the argument locals.
    pub body: BodyId,
    /// Location.
    pub loc: SrcLoc,
}

/// An elaborated instance.
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug)]
pub struct Instance {
    /// Instance name.
    pub name: Symbol,
    /// Definition.
    pub def: DefId,
    /// Parent.
    pub parent: Option<InstId>,
    /// Children in declaration order.
    pub children: Vec<InstId>,
    /// One per port of the definition, in port order.
    pub ports: Vec<PortBinding>,
    /// Location.
    pub loc: SrcLoc,
}

/// How a port connects.
#[derive(serde::Serialize, serde::Deserialize, Clone, PartialEq, Debug)]
pub enum PortBinding {
    /// Input or output: a continuous connection. `conn` is a body of the *parent's* definition,
    /// run as an implicitly-sensitive continuous-assign process in the parent instance; it reads
    /// and writes the child port through `Place::Hier(HierPath::child(i), port)`.
    Connect { port: VarId, conn: BodyId },
    /// inout / ref / interface: the child port aliases parent storage.
    Alias { port: VarId, target: HierPlace },
    /// Not connected.
    Unconnected { port: VarId },
}
