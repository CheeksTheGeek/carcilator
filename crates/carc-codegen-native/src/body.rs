// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Body emission: CIR ops and terminators to Rust statements.
//!
//! The semantics mirror `carc-interp` (`pure.rs`, `interp.rs::resolve`, `sched.rs::exec`,
//! `sys.rs`) operation by operation; where a construct is not emitted yet the generator returns
//! `Unsupported` instead of approximating it.

use crate::GenError;
use crate::ty::{Res, Rt, bits_expr, dflt, is_val, rt, storage, unsup};
use carc_ir::{
    AggOp, Arg, ArgDir, BitsInfo, Block, Body, Callee, CaseItem, CaseMode, Const, Design, DumpOp,
    Edge, EventExpr, FinishKind, Idx, InsideItem, Lifetime, Op, PackedView, Place, RealBinOp,
    RealUnOp, Severity, SysFn, Terminator, Type, TypeId, ValueDef, ValueId, WriteKind, XBranch,
};
use std::collections::{BTreeSet, HashMap};
use std::fmt::Write as _;

mod dynq;

/// Function ids of different instances share the `need`/`seen`/`statics` sets as
/// `instance * FUNC_STRIDE + function`.
pub(crate) const FUNC_STRIDE: usize = 1 << 24;

/// Who owns a function: a Definition (an instance), a package or a class
/// (`carc-interp`'s `Owner`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Own {
    /// The Definition of an instance.
    Def,
    /// A package.
    Pkg(usize),
    /// A class.
    Class(usize),
}

const EXT: usize = 1 << 62;

/// Key of function `fi` of `own` called from instance `inst`: `inst * FUNC_STRIDE + fi` for a
/// Definition's own function (`inst` is the instance holding it), a tagged bit field for package
/// and class functions (`inst` is the caller: statics and `%m` are per calling instance, as
/// `do_call` keys them `(inst, owner, fid)`).
pub(crate) fn fkey(inst: usize, own: Own, fi: usize) -> usize {
    match own {
        Own::Def => inst * FUNC_STRIDE + fi,
        Own::Pkg(p) => EXT | inst << 41 | p << 21 | fi,
        Own::Class(c) => EXT | 1 << 61 | inst << 41 | c << 21 | fi,
    }
}

/// Inverse of [`fkey`].
pub(crate) fn funref(key: usize) -> (usize, Own, usize) {
    if key & EXT == 0 {
        return (key / FUNC_STRIDE, Own::Def, key % FUNC_STRIDE);
    }
    let class = key & (1 << 61) != 0;
    let inst = (key >> 41) & 0xf_ffff;
    let o = (key >> 21) & 0xf_ffff;
    let fi = key & 0x1f_ffff;
    (inst, if class { Own::Class(o) } else { Own::Pkg(o) }, fi)
}

/// Identifier infix of a function key in the hierarchical emitter (`f<tag>`, `L<tag>`, `st<tag>`).
pub(crate) fn key_tag(key: usize) -> String {
    let (i, own, fi) = funref(key);
    match own {
        Own::Def => format!("i{i}_{fi}"),
        Own::Pkg(p) => format!("i{i}p{p}_{fi}"),
        Own::Class(c) => format!("i{i}c{c}_{fi}"),
    }
}

/// State shared by every function of the generated crate.
pub(crate) struct Cx<'a> {
    pub d: &'a Design,
    /// Dotted instance path printed by `%m`.
    pub scope: String,
    /// Time unit of the Definition as a power of ten (`$display` `%t`).
    pub unit: i32,
    /// Ticks per time unit of the Definition (`tfactor`).
    pub tf: u64,
    /// Constant table: Rust expressions of `World::k`.
    pub consts: Vec<String>,
    const_ix: HashMap<String, usize>,
    /// Number of functions emitted.
    pub functions: usize,
    /// Functions requested by call sites, not yet emitted.
    pub need: Vec<usize>,
    /// Every function requested so far.
    pub seen: std::collections::BTreeSet<usize>,
    /// Static-lifetime functions (their locals live in the world).
    pub statics: std::collections::BTreeSet<usize>,
    /// Variables the static partition reads: a dynamic store to one sets `k.static_dirty`.
    pub dirty: std::rc::Rc<std::collections::BTreeSet<usize>>,
    /// Top variables stored as native fields of `w.sd` (index to width): reached through
    /// `bv`/`ub` conversions by this BitVec emitter.
    pub native: HashMap<usize, u32>,
    /// Top unpacked arrays stored as native `Vec` fields: this emitter cannot reach them.
    pub native_arr: std::collections::BTreeSet<usize>,
    /// Hierarchical emitter beside a static plan of one flattened instance: generated items keep
    /// the plain single-instance names (`p<n>`, `f<n>`), and processes may take the fast path.
    pub flat_names: bool,
    /// Waveform format (`Vcd`, `Fst`, `Saif`) of a model built with `--trace*`: what `$dumpvars`
    /// opens. `None` without tracing.
    pub trace_fmt: Option<&'static str>,
    /// DPI imports the emitted code calls (wrappers `dpiw<i>` are generated for them).
    pub imports: std::collections::BTreeSet<usize>,
    /// Instance being emitted (`InstId` index). Always the top in the planned emitter.
    pub cur: usize,
    /// Per-instance storage (the hierarchical emitter); `None` for the single-instance emitters.
    pub hier: Option<Hier>,
    /// Variables per `World` field group of the single-instance emitter (0: flat fields). See
    /// [`wfield`].
    pub wgroup: usize,
    /// Owner of the function being emitted (`Own::Def` for process bodies and initialisers).
    pub own: Own,
    /// Helper functions generated while emitting a body (`wait(cond)` condition functions); the
    /// driver appends them to the crate.
    pub extra_funcs: String,
    /// Number of `wait(cond)` condition functions emitted.
    pub wait_conds: usize,
    /// The design has `force`/`release`: every store to a variable cell checks the kernel's
    /// force state.
    pub has_force: bool,
    /// Memo of `fast::quad_cells` (instance to the kernel cells a four-state process may read).
    pub quad_memo:
        std::cell::RefCell<HashMap<usize, std::rc::Rc<HashMap<usize, crate::fast::CellInfo>>>>,
    /// Memo of [`Cx::func_async`] (function key to "is generated as an async machine").
    pub async_memo: HashMap<usize, bool>,
    /// Some event control watches a class field: stores to the heap notify (`Kernel::notify_heap`).
    pub heap_terms: bool,
    /// Some event control has an `iff` guard: a store is followed by `Kernel::flush_guards`, which
    /// evaluates the guards the store made due with the caller's own `&mut World`.
    pub has_guards: bool,
    /// The design disables named blocks or tasks: async machines track their scopes
    /// (`Kernel::scope_enter`) and check for a redirect after every suspension.
    pub unwinds: bool,
    /// Tasks (definition index, function index) some `disable <task>` names.
    pub disabled_funcs: std::collections::BTreeSet<(usize, usize)>,
    /// Two-state SSA values of at most 128 bits are held as fixed-width integers (`uN`), not
    /// `BitVec` (lane v8-typed). Off for the hierarchical emitter (no `bv`/`ub` helpers there) and
    /// with `CARC_TYPED=0`.
    pub typed: bool,
    /// Functions of the module `pf` (`fast::pure_function`): state-free functions an event-driven
    /// body calls as typed Rust (`CARC_NO_PUREFN=1` keeps the `BitVec` code).
    pub pure_fns: crate::fast::Funcs,
}

/// Does the design have scoped blocks or `disable` of a block or task? Also the tasks that
/// `disable` names (`Target::Func`).
pub(crate) fn scan_disables(d: &Design) -> (bool, std::collections::BTreeSet<(usize, usize)>) {
    let mut any = false;
    let mut funcs = std::collections::BTreeSet::new();
    let mut scan = |b: &Body, def: Option<usize>| {
        for blk in b.blocks.iter() {
            any |= matches!(blk.term, Terminator::ScopeEnter { .. });
        }
        for vd in b.values.iter() {
            match &vd.op {
                Op::Disable(carc_ir::Target::Scope(_)) => any = true,
                Op::Disable(carc_ir::Target::Func(f)) => {
                    any = true;
                    if let Some(def) = def {
                        funcs.insert((def, f.index()));
                    }
                }
                _ => {}
            }
        }
    };
    for (i, df) in d.defs.iter_enumerated() {
        df.bodies.iter().for_each(|b| scan(b, Some(i.index())));
    }
    d.packages
        .iter()
        .for_each(|p| p.bodies.iter().for_each(|b| scan(b, None)));
    d.classes
        .iter()
        .for_each(|c| c.bodies.iter().for_each(|b| scan(b, None)));
    (any, funcs)
}

thread_local! {
    /// `--vpi`: a client may `vpi_put_value(vpiForceFlag)` any public variable (clause 38.34), so
    /// the design is built with the force state on every store (like a `force` statement).
    static VPI_FORCE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Set for the emission that follows: see `VPI_FORCE`.
pub(crate) fn set_vpi_force(on: bool) {
    VPI_FORCE.with(|c| c.set(on));
}

/// Does any body of the design `force` or `release`?
pub(crate) fn design_has_force(d: &Design) -> bool {
    if VPI_FORCE.with(std::cell::Cell::get)
        && d.defs
            .iter()
            .any(|df| df.vars.iter().any(|v| v.attrs.public))
    {
        return true;
    }
    let force = |b: &Body| {
        b.values.iter().any(|vd| {
            matches!(
                vd.op,
                Op::Write {
                    kind: WriteKind::Force | WriteKind::Release,
                    ..
                }
            )
        })
    };
    // A `forceable` variable is forced from outside through the kernel's force state too.
    d.defs
        .iter()
        .any(|df| df.vars.iter().any(|v| v.attrs.forceable))
        || d.defs.iter().any(|df| df.bodies.iter().any(force))
        || d.packages.iter().any(|p| p.bodies.iter().any(force))
        || d.classes.iter().any(|c| c.bodies.iter().any(force))
}

/// The variables of the single instance of `d` that a `force`/`release` names (their root
/// variable: `force v[3:0]` names `v`), as `(Definition, variable)`. `None` when the design is not
/// one instance, a `force` names something that is no variable of it (a package variable, a class
/// field, a concatenation of those), or a variable is `forceable` (the VPI/`--public-flat-rw`
/// force controls reach it from outside). Such a variable lives in a kernel cell, never in a
/// native field of the static partition: every unit that touches it runs on the event kernel,
/// whose stores consult the force state.
pub(crate) fn forced_vars(d: &Design) -> Option<std::collections::HashSet<(usize, usize)>> {
    if d.insts.len() != 1 || d.tops.len() != 1 {
        return None;
    }
    let def = d.insts[d.tops[0]].def;
    let df = &d.defs[def];
    if df.vars.iter().any(|v| v.attrs.forceable) {
        return None;
    }
    // Package and class bodies may force a variable of the instance through a hierarchical path.
    let other = d.packages.iter().any(|p| {
        p.bodies.iter().any(|b| {
            b.values.iter().any(|vd| {
                matches!(
                    vd.op,
                    Op::Write {
                        kind: WriteKind::Force | WriteKind::Release,
                        ..
                    }
                )
            })
        })
    }) || d.classes.iter().any(|c| {
        c.bodies.iter().any(|b| {
            b.values.iter().any(|vd| {
                matches!(
                    vd.op,
                    Op::Write {
                        kind: WriteKind::Force | WriteKind::Release,
                        ..
                    }
                )
            })
        })
    });
    if other {
        return None;
    }
    fn roots(p: &Place, def: usize, out: &mut std::collections::HashSet<(usize, usize)>) -> bool {
        match p {
            Place::Var(v) | Place::Hier(_, v) => {
                out.insert((def, v.index()));
                true
            }
            // a local: forcing it is an ordinary store
            Place::Local(_) => true,
            Place::Index(b, _) | Place::Slice(b, ..) | Place::Field(b, _) => roots(b, def, out),
            Place::Concat(ps) => ps.iter().all(|q| roots(q, def, out)),
            Place::Pkg(..) | Place::ClassField(..) | Place::ClassStatic(..) => false,
        }
    }
    let mut out = std::collections::HashSet::new();
    for b in df.bodies.iter() {
        for vd in b.values.iter() {
            if let Op::Write {
                place,
                kind: WriteKind::Force | WriteKind::Release,
                ..
            } = &vd.op
                && !roots(place, def.index(), &mut out)
            {
                return None;
            }
        }
    }
    Some(out)
}

/// Where a variable lives in the hierarchical emitter, after following port aliases.
pub(crate) struct VarLoc {
    /// Instance owning the storage.
    pub inst: usize,
    /// Variable of that instance's Definition.
    pub var: usize,
    /// Field of `World`.
    pub field: String,
    /// Kernel cell id.
    pub cell: u32,
    /// The storage is bit-typed.
    pub bits: bool,
    /// Net resolution kind (`carcilator_rt::native::net`) when the storage is driven by drivers.
    pub net: Option<u8>,
    /// Procedural blocks drive the variable (`VarAttrs::proc_tri`): the process driver ids count.
    pub proc_tri: bool,
}

/// The `World` field of variable `i` in the single-instance emitter: `s<i>`, or `g<j>.s<i>` when
/// the variables are grouped `group` to a sub-struct. The drop glue of a struct is one function
/// with a call per field, and LLVM needs minutes on 140,000 of them in a single codegen unit
/// (`t_clang_constructor_limit`); one glue function per group keeps each small.
pub(crate) fn wfield(i: usize, group: usize) -> String {
    match i.checked_div(group) {
        None => format!("s{i}"),
        Some(g) => format!("g{g}.s{i}"),
    }
}

impl VarLoc {
    /// The `World` field holding the per-driver values of a resolved net (`i<inst>.d<var>`).
    pub fn net_field(&self) -> String {
        format!("i{}.d{}", self.inst, self.var)
    }
}

/// Per-instance state of the hierarchical emitter.
pub(crate) struct Hier {
    /// First kernel cell id of each instance.
    pub cellbase: Vec<usize>,
    /// Port aliases, resolved eagerly in instance order exactly as the interpreter builds
    /// `inst_cells` (`interp.rs` `build_cells`): (instance, port) to its storage.
    pub alias: HashMap<(usize, usize), (usize, usize)>,
    /// Ports that name a bit range `(lsb, width)` of the storage they alias (`HierPlace::sel`).
    pub view: HashMap<(usize, usize), (u32, u32)>,
    /// First kernel cell id of each package's variables.
    pub pkgbase: Vec<usize>,
    /// First kernel cell id of each class's statics.
    pub clsbase: Vec<usize>,
    /// Variables per group of an instance's storage struct (`i<k>.g<j>.s<v>`), 0 = one flat struct.
    /// rustc looks a field up by name in the struct's field list, so a 177 000-field `WI0` (the
    /// flat OpenTitan) cost 265 s of type checking in one crate; see [`WI_GROUP`].
    pub wi_group: usize,
}

/// Fields per group of a big per-instance storage struct, and the instance size (in variables, four
/// groups' worth) above which it is grouped. `CARC_NO_WI_GROUP=1` keeps one struct.
pub(crate) const WI_GROUP: usize = 1000;

/// The group size for an instance of `nvars` variables, 0 when it stays one struct.
pub(crate) fn wi_group_for(group: usize, nvars: usize) -> usize {
    if group > 0 && nvars > 4 * group {
        group
    } else {
        0
    }
}

impl<'a> Cx<'a> {
    /// `assoc_ptrs(w)`: sets the pointers of the static state to the kernel cells of the associative
    /// arrays it reaches (`fast::AssocMode::Static`); empty without any.
    pub(crate) fn assoc_ptrs_fn(&self, p: &crate::stat::Plan) -> String {
        if p.assoc_vars.is_empty() {
            return String::new();
        }
        let mut out = String::from("#[inline(never)]\npub fn assoc_ptrs(w: &mut World) {\n");
        for (path, inst, v) in &p.assoc_vars {
            let f = self.var_loc(*inst, *v).field;
            let sp = path.strip_prefix('s').unwrap_or(path);
            let _ = writeln!(out, "    w.sd{sp}.am{v} = std::ptr::addr_of_mut!(w.{f});");
        }
        out.push_str("}\n\n");
        out
    }

    pub fn new(d: &'a Design, scope: String, unit: i32, tf: u64) -> Self {
        let (unwinds, disabled_funcs) = scan_disables(d);
        Cx {
            unwinds,
            disabled_funcs,
            d,
            scope,
            unit,
            tf,
            consts: Vec::new(),
            const_ix: HashMap::new(),
            functions: 0,
            need: Vec::new(),
            seen: std::collections::BTreeSet::new(),
            statics: std::collections::BTreeSet::new(),
            dirty: Default::default(),
            native: HashMap::new(),
            native_arr: std::collections::BTreeSet::new(),
            flat_names: false,
            trace_fmt: None,
            imports: std::collections::BTreeSet::new(),
            cur: d.tops[0].index(),
            hier: None,
            wgroup: 0,
            own: Own::Def,
            extra_funcs: String::new(),
            wait_conds: 0,
            has_force: design_has_force(d),
            quad_memo: Default::default(),
            async_memo: HashMap::new(),
            heap_terms: crate::asyn::watches_heap(d),
            has_guards: crate::asyn::has_iff_guards(d),
            typed: false,
            pure_fns: Default::default(),
        }
    }

    pub fn def(&self) -> &'a carc_ir::Definition {
        &self.d.defs[self.d.insts[carc_ir::InstId::new(self.cur)].def]
    }

    /// Identifier infix of the current instance's generated items (empty in single-instance
    /// emission, where the names are the plain ones).
    pub fn tag(&self) -> String {
        if self.hier.is_some() && !self.flat_names {
            format!("i{}_", self.cur)
        } else {
            String::new()
        }
    }

    /// Emit for instance `i` from now on: its `%m` name, time unit and tick factor.
    pub fn enter(&mut self, i: usize) {
        self.cur = i;
        let inst = carc_ir::InstId::new(i);
        let def = &self.d.defs[self.d.insts[inst].def];
        self.unit = i32::from(def.time_unit.0);
        let e = self.unit - i32::from(self.d.timescale.precision.0);
        self.tf = if e > 0 {
            10u64.saturating_pow(e as u32)
        } else {
            1
        };
        if self.hier.is_some() {
            let mut parts = Vec::new();
            let mut c = Some(inst);
            while let Some(x) = c {
                parts.push(self.d.insts[x].name.as_str().to_string());
                c = self.d.insts[x].parent;
            }
            parts.reverse();
            self.scope = parts.join(".");
        }
    }

    /// Follow a hierarchical path from instance `from` (`carc-interp` `walk`).
    pub fn walk(&self, from: usize, path: &carc_ir::HierPath) -> Option<usize> {
        let mut cur = match path.root {
            carc_ir::HierRoot::Up(n) => {
                let mut c = carc_ir::InstId::new(from);
                for _ in 0..n {
                    c = self.d.insts[c].parent?;
                }
                c
            }
            carc_ir::HierRoot::Top(n) => *self.d.tops.get(n as usize)?,
        };
        for s in &path.steps {
            cur = *self.d.insts[cur].children.get(*s as usize)?;
        }
        Some(cur.index())
    }

    /// The storage of variable `v` of instance `inst`.
    pub fn var_loc(&self, inst: usize, v: usize) -> VarLoc {
        let (ti, tv) = match &self.hier {
            Some(h) => h.alias.get(&(inst, v)).copied().unwrap_or((inst, v)),
            None => (inst, v),
        };
        let def = &self.d.defs[self.d.insts[carc_ir::InstId::new(ti)].def];
        let var = &def.vars[carc_ir::VarId::new(tv)];
        let bits = self.d.types.bits_info(var.ty).is_some();
        let net = match &var.kind {
            carc_ir::VarKind::Net {
                resolution: carc_ir::Resolution::User(_),
                ..
            } => None,
            _ if !bits || self.hier.is_none() => None,
            carc_ir::VarKind::Net { resolution, .. } => Some(match resolution {
                carc_ir::Resolution::Wand => 1,
                carc_ir::Resolution::Wor => 2,
                carc_ir::Resolution::Tri0 => 3,
                carc_ir::Resolution::Tri1 => 4,
                carc_ir::Resolution::Trireg => 5,
                _ => 0,
            }),
            carc_ir::VarKind::Port { .. } => Some(0),
            _ => None,
        };
        // Verilator's two-state domain resolves disagreeing drivers to their OR, not to X
        // (`carcilator_rt::native::net::TWO_STATE`, `carc-interp` `NetInfo::two_state`).
        let net = net.map(|k| if def.four_state { k } else { k | 0x80 });
        let (field, cell) = match &self.hier {
            Some(h) => {
                let g = wi_group_for(h.wi_group, def.vars.len());
                let f = match tv.checked_div(g) {
                    Some(j) => format!("i{ti}.g{j}.s{tv}"),
                    None => format!("i{ti}.s{tv}"),
                };
                (f, (h.cellbase[ti] + tv) as u32)
            }
            None => (wfield(tv, self.wgroup), tv as u32),
        };
        VarLoc {
            inst: ti,
            var: tv,
            field,
            cell,
            bits,
            net,
            proc_tri: var.attrs.proc_tri,
        }
    }

    /// Index of a constant `BitVec` expression in the table.
    pub fn konst(&mut self, expr: String) -> usize {
        if let Some(i) = self.const_ix.get(&expr) {
            return *i;
        }
        let i = self.consts.len();
        self.const_ix.insert(expr.clone(), i);
        self.consts.push(expr);
        i
    }
}

/// The type of a place's current location (`PTy` of the interpreter).
#[derive(Clone, Copy)]
enum Pty {
    T(carc_ir::TypeId),
    Raw(u32, bool),
}

/// A resolved place: root storage, array element positions, one merged bit selection.
struct PRes {
    /// Rust path of the root (`w.s3`, `l4`, `w.f2.l4`).
    root: String,
    /// Variable cell for change notification (only for bit-typed variables).
    notify: Option<u32>,
    /// The notified variable is not a bit vector: waiters compare its whole [`Value`].
    nonbit: bool,
    /// Native top variable (index, width): the root is a `bv(..)` temporary.
    native: Option<(usize, u32)>,
    /// With `native`: the variable is a native unpacked array (`w.sd.v<i>: Vec<uN>`) and the
    /// stored element is `w.sd.v<i>[e0]` (`elems` holds the position).
    narr: bool,
    /// Net storage: (driver-list field, resolution kind, width, four-state).
    net: Option<(String, u8, u32, bool)>,
    /// With `net`: the variable is driven by processes too (`VarLoc::proc_tri`).
    net_proc: bool,
    /// Is the root a local of a body that is not a frame?
    plain_local: bool,
    /// `Option<usize>` expressions, outermost array first.
    elems: Vec<String>,
    /// `Option<i64>` expression of the merged bit offset.
    lsb: Option<String>,
    /// Width of the bit selection.
    width: u32,
    pty: Pty,
    /// The root (with `elems`) is a `Value`: composite steps go through `dsteps`.
    val: bool,
    /// `Option<Step>` expressions of the composite steps, outermost first (`val` only).
    dsteps: Vec<String>,
    /// Statements run before the address is computed; `@L` is the block label (`break '@L }`).
    pre: String,
}

/// `Some(<n>i64)` (the index text of a constant): `n`.
fn some_const(e: &str) -> Option<i64> {
    e.strip_prefix("Some(")
        .and_then(|r| r.strip_suffix(')'))
        .map(|r| r.trim_end_matches("i64"))
        .and_then(|r| r.parse::<i64>().ok())
}

impl PRes {
    /// The condition under which the process's store is a driver of the net: a continuous
    /// driver always, a procedural one only for a variable procedural blocks drive.
    fn is_driver(&self) -> String {
        if self.net_proc {
            "dr != 0".to_string()
        } else {
            format!("(dr != 0 && dr < {}usize)", crate::hier::PROC_DRIVER)
        }
    }

    fn base(&self) -> String {
        let mut s = self.root.clone();
        for i in 0..self.elems.len() {
            let _ = write!(s, "[e{i}]");
        }
        s
    }

    /// The window `[lsb +: w]` of the current one. LRM 11.5.1: the bits of a select of a select that lie outside the
    /// first window are not written and read X; they are not bits of the variable beyond it. A window inside the first
    /// is the sum of the offsets; a select that is wholly outside, or (a bit select, or a part select not provably
    /// inside) not wholly inside, has no offset: `None`, which drops a write and reads X. A part select partly outside
    /// the first window is dropped whole here (the static path clips it, `Fast::nest_window`).
    fn push_bits(&mut self, lsb: String, w: u32) {
        let (w0, c) = (self.width, some_const(&lsb));
        self.lsb = Some(match self.lsb.take() {
            Some(o) => match c {
                Some(c) if c >= 0 && c + i64::from(w) <= i64::from(w0) => {
                    format!("ops::addo({o}, {lsb})")
                }
                Some(_) => "None".to_string(),
                None => format!(
                    "ops::addo({o}, match {lsb} {{ Some(i) if i >= 0 && i + {w}i64 <= {w0}i64 => Some(i), _ => None }})"
                ),
            },
            None => lsb,
        });
        self.width = w;
    }

    /// `let Some(..) = .. else { break 'label };` for every dynamic part.
    fn resolve_lines(&self, label: &str) -> String {
        let mut s = self.pre.replace("@L", label);
        for (i, e) in self.elems.iter().enumerate() {
            let _ = writeln!(s, "let Some(e{i}) = {e} else {{ break '{label} }};");
        }
        for (i, e) in self.dsteps.iter().enumerate() {
            let _ = writeln!(s, "let Some(d{i}) = {e} else {{ break '{label} }};");
        }
        if let Some(l) = &self.lsb {
            let _ = writeln!(s, "let Some(lb) = {l} else {{ break '{label} }};");
        }
        s
    }

    /// `[Step, ..]` slice expression of the composite steps and the bit selection (`val` only).
    fn steps(&self) -> String {
        let mut v: Vec<String> = (0..self.dsteps.len())
            .map(|i| format!("d{i}.clone()"))
            .collect();
        if self.lsb.is_some() {
            v.push(format!("Step::Bits(lb, {})", self.width));
        }
        format!("&[{}]", v.join(", "))
    }
}

/// How [`Em::store_core_in`] treats the store.
#[derive(Clone, Copy, PartialEq, Eq)]
enum CoreMode {
    Plain,
    /// Put the bits in `fheld` (a partly forced variable) back before notifying.
    Held,
    /// A `force`: set the value directly and record the forced bits.
    Force,
}

/// Block-state offset of a `wait (cond)` terminator entered without its block's ops.
const WAIT_TERM: usize = 1 << 24;

/// What kind of function is being emitted.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Mode {
    /// A process body: one iteration, ends by falling out of the block loop.
    Process,
    /// A value-returning body (a variable initialiser).
    Value,
}

pub(crate) struct Em<'a, 'b> {
    pub cx: &'b mut Cx<'a>,
    pub body: &'a Body,
    /// `Some(process index)` when values live in `w.f<pid>` (a body that suspends).
    pub frame: Option<usize>,
    /// Prefix of local-variable names when they live in a struct (`w.f3.` or `lc.`).
    lpre: Option<String>,
    pub out: String,
    label: usize,
    /// The kind of function being emitted (set by `emit_blocks`).
    mode: Mode,
    /// Index of the block whose terminator is being emitted.
    cur_block: usize,
    /// The block being emitted can reach itself (a `$finish` there ends a process at once).
    on_cycle: bool,
    /// The block being emitted is inside a fork branch (before the join block): a `$finish` there
    /// ends the branch without its `done()` (Verilator `AstFinishFork`).
    in_fork: bool,
    /// The body is generated as an async machine (`asyn.rs`): SSA values live in `vs`, the
    /// locals behind `lcr`, suspension is `await`.
    pub asyn: bool,
    /// Identifier of the machine being emitted (`m<mid>`, `V<mid>`, `L<mid>`).
    pub mid: String,
    /// The terms are built by a term-init function (`fn t..(w, k) -> Result<Terms, Terms>`): a
    /// null class handle returns `Err(terms that wake on a change of the variables read)`
    /// instead of failing (`carc-interp` `arm_explicit`).
    pub term_init: bool,
    /// The function being emitted has static lifetime: `st<tag>` names its locals in the world.
    pub func_static: Option<String>,
    /// Locals held as plain integers (`scalar_locals`), computed on first use.
    scalar: std::cell::OnceCell<std::collections::BTreeMap<usize, u32>>,
    /// Whole-variable reads that are only ever the operand of an `Extract` in a body that cannot
    /// observe a change of the variable between the two (computed on first use).
    lazy: std::cell::OnceCell<std::collections::BTreeSet<ValueId>>,
    /// The read expression of a lazy read, used in place of its value by the `Extract`.
    lazy_expr: std::collections::BTreeMap<ValueId, String>,
    /// A lazy read of a wide native field (`bvw(W, &place)`): value -> (width, place). A constant
    /// or dynamic select of at most 128 bits reads the words in place (`w_get`) instead of building
    /// a `BitVec` of the whole field (`CARC_NO_LAZY_WIDE=1` = off).
    lazy_wide: std::collections::BTreeMap<ValueId, (u32, String)>,
    /// A select inside a lazy wide read that is itself only selected from: value -> window. Never
    /// built as a value (`CARC_NO_LAZY_CHAIN=1` = off).
    lazy_win: std::collections::BTreeMap<ValueId, LazyWin>,
    /// Block-local lazy reads of a split wide four-state variable (`qlazy_reads`, lane v9-calperf): the read, and the
    /// selects of it that are only selected from in turn, are windows on the planes; nothing is built for them.
    qlazy: std::cell::OnceCell<(
        std::collections::BTreeSet<ValueId>,
        std::collections::BTreeSet<ValueId>,
    )>,
    qwin: std::collections::BTreeMap<ValueId, QWin>,
    /// The part select being stored one bit at a time (address of its `Place`): the loop variable `kk` is the bit
    /// (`Em::emit_write`, LRM 11.5.1 for a select partly outside its window).
    clip_at: Option<usize>,
}

/// A select of a lazy wide read that is only selected from, kept as text (see `Em::lazy_win`).
#[derive(Clone)]
struct LazyWin {
    /// Width of the native field and its place.
    wd: u32,
    place: String,
    /// `Option<i64>` expression: the first bit of the window in the field, `None` when the select
    /// that made the window is not entirely inside its parent (then `mat` has the exact value).
    base: String,
    /// Width of the window.
    win: u32,
    /// The window as a built `BitVec`, exactly as the select would have computed it.
    mat: String,
}

/// A window on the planes of a split wide four-state variable (`Em::qwin`, lane v9-calperf).
#[derive(Clone)]
struct QWin {
    /// The variable (`w.sd.qv<var>`, `w.sd.qx<var>`) and its logical width.
    var: usize,
    qw: u32,
    /// `Option<i64>` expression: the first bit of the window in the variable, `None` when the select that made the
    /// window is not entirely inside its parent (then `mat` has the exact value).
    base: String,
    /// Width of the window.
    win: u32,
    /// The window as a built `BitVec`, exactly as the selects would have computed it.
    mat: String,
}

fn rust_str(s: &str) -> String {
    format!("{s:?}")
}

/// `1ns` style text of a time exponent (`carc-interp` `scale_str`).
fn scale_str(e: i32) -> String {
    // 1, 10 or 100 of the engineering unit at or above 10^e (`VerilatedContext::timeprecisionString`).
    let k = e.div_euclid(3).clamp(-5, 0);
    let mag = 10i64.pow((e - 3 * k).clamp(0, 2) as u32);
    let u = ["fs", "ps", "ns", "us", "ms", "s"][(k + 5) as usize];
    format!("{mag}{u}")
}

fn sys_name_unsup(f: &SysFn) -> String {
    format!("system task {f:?}")
}

impl<'a, 'b> Em<'a, 'b> {
    pub fn new(cx: &'b mut Cx<'a>, body: &'a Body, frame: Option<usize>) -> Self {
        let lpre = frame.map(|p| format!("w.f{}{p}.", cx.tag()));
        Em {
            cx,
            body,
            frame,
            lpre,
            out: String::new(),
            label: 0,
            mode: Mode::Process,
            cur_block: 0,
            on_cycle: false,
            in_fork: false,
            asyn: false,
            mid: String::new(),
            term_init: false,
            func_static: None,
            scalar: std::cell::OnceCell::new(),
            lazy: std::cell::OnceCell::new(),
            lazy_expr: std::collections::BTreeMap::new(),
            lazy_wide: std::collections::BTreeMap::new(),
            lazy_win: std::collections::BTreeMap::new(),
            qlazy: std::cell::OnceCell::new(),
            qwin: std::collections::BTreeMap::new(),
            clip_at: None,
        }
    }

    /// Reads of a whole variable whose value is only extracted from: the extract reads the variable
    /// in place instead of a clone of it (a 13 KB copy of a 107 520-bit bus per activation of a lane
    /// assign, HammerBlade 16x8). Only in a body that does not suspend, calls nothing and writes no
    /// variable it reads, so the variable cannot change between the read and the extract.
    /// `CARC_NO_LAZY_READ=1` keeps the copy.
    fn lazy_reads(&self) -> &std::collections::BTreeSet<ValueId> {
        self.lazy.get_or_init(|| {
            use std::collections::{BTreeMap, BTreeSet};
            let mut out = BTreeSet::new();
            let body = self.body;
            if std::env::var_os("CARC_NO_LAZY_READ").is_some()
                || self.frame.is_some()
                || self.asyn
                || body.may_suspend()
                || body.values.iter().any(|vd| match &vd.op {
                    Op::Call { .. } | Op::DpiCall { .. } | Op::Dpi(..) => true,
                    // an output task, a `$finish` and the assertion-control query read their
                    // arguments and change no variable (an `output`/`ref` argument would)
                    Op::SysCall(f, args) => {
                        !(matches!(
                            f,
                            SysFn::Display { .. }
                                | SysFn::Severity { .. }
                                | SysFn::Finish { .. }
                                | SysFn::FinishLevel(_)
                                | SysFn::Stop { .. }
                                | SysFn::StopIgnored
                                | SysFn::AssertCtlGet { .. }
                                | SysFn::Time
                                | SysFn::STime
                                | SysFn::RealTime
                        ) && args.iter().all(|a| matches!(a, Arg::Val(_))))
                    }
                    _ => false,
                })
            {
                return out;
            }
            let mut written: BTreeSet<usize> = BTreeSet::new();
            for vd in body.values.iter() {
                if let Op::Write { place, .. } | Op::Agg { target: place, .. } = &vd.op {
                    match place.root() {
                        Some(Place::Var(v)) => {
                            written.insert(v.index());
                        }
                        // a body-local (a loop counter) is no variable a read can alias
                        Some(Place::Local(_))
                            if std::env::var_os("CARC_NO_LAZY_LOCALS").is_none() => {}
                        _ => return out,
                    }
                }
            }
            let mut uses: BTreeMap<ValueId, bool> = BTreeMap::new();
            for vd in body.values.iter() {
                match &vd.op {
                    Op::Extract { value, lsb, .. } => {
                        uses.entry(*value).or_insert(true);
                        uses.insert(*lsb, false);
                    }
                    op => op.operands(&mut |x| {
                        uses.insert(x, false);
                    }),
                }
            }
            for b in body.blocks.iter() {
                b.term.operands(&mut |x| {
                    uses.insert(x, false);
                });
            }
            for (id, vd) in body.values.iter_enumerated() {
                if let Op::Read(Place::Var(v)) = &vd.op
                    && !written.contains(&v.index())
                    && uses.get(&id) == Some(&true)
                {
                    out.insert(id);
                }
            }
            // A select of a lazy read that is itself only the operand of selects (`kv.e[s].data[w]`)
            // is a window on the same field: no value is built for it.
            if std::env::var_os("CARC_NO_LAZY_CHAIN").is_none() {
                for (id, vd) in body.values.iter_enumerated() {
                    if let Op::Extract { value, .. } = &vd.op
                        && out.contains(value)
                        && uses.get(&id) == Some(&true)
                    {
                        out.insert(id);
                    }
                }
            }
            out
        })
    }

    /// Reads of a whole split wide four-state variable that only selects of the same block use, with no write, call or
    /// suspension between the read and the last select (lane v9-calperf). Returns (reads, windows): the reads, and the
    /// selects of them (or of such selects) that only selects of the same block use in turn. A testbench assertion of
    /// Caliptra reads a 12 818-bit bus into a `BitVec` (two copies), selects 12 288 bits of it into a second `BitVec` and
    /// 512 bits of that at a variable offset, per clock edge per assertion: 35 % of the instructions of the design.
    /// `CARC_NO_LAZY_QWIN=1` keeps the copies.
    fn qlazy_reads(
        &self,
    ) -> &(
        std::collections::BTreeSet<ValueId>,
        std::collections::BTreeSet<ValueId>,
    ) {
        self.qlazy.get_or_init(|| {
            use std::collections::{BTreeMap, BTreeSet};
            let (mut reads, mut wins) = (BTreeSet::new(), BTreeSet::new());
            if std::env::var_os("CARC_NO_LAZY_QWIN").is_some() || self.frame.is_some() || self.asyn
            {
                return (reads, wins);
            }
            let body = self.body;
            // value -> the selects that take it as their operand; values used in any other way
            let mut ext: BTreeMap<ValueId, Vec<ValueId>> = BTreeMap::new();
            let mut other: BTreeSet<ValueId> = BTreeSet::new();
            for (id, vd) in body.values.iter_enumerated() {
                match &vd.op {
                    Op::Extract { value, lsb, .. } => {
                        ext.entry(*value).or_default().push(id);
                        other.insert(*lsb);
                    }
                    op => op.operands(&mut |x| {
                        other.insert(x);
                    }),
                }
            }
            for b in body.blocks.iter() {
                b.term.operands(&mut |x| {
                    other.insert(x);
                });
            }
            // position of every op in its block; the positions of the ops that may change a variable
            let mut pos: BTreeMap<ValueId, (usize, usize)> = BTreeMap::new();
            let mut barrier: Vec<Vec<usize>> = Vec::new();
            for (bi, b) in body.blocks.iter().enumerate() {
                let mut bar = Vec::new();
                for (k, v) in b.ops.iter().enumerate() {
                    pos.insert(*v, (bi, k));
                    if !matches!(
                        body.values[*v].op,
                        Op::Read(_)
                            | Op::Const(_)
                            | Op::Un(..)
                            | Op::Bin(..)
                            | Op::Inside(..)
                            | Op::Concat(_)
                            | Op::Replicate(..)
                            | Op::Extract { .. }
                            | Op::ZExt(_)
                            | Op::SExt(_)
                            | Op::Trunc(_)
                            | Op::Cast(_)
                            | Op::Mux(..)
                    ) {
                        bar.push(k);
                    }
                }
                barrier.push(bar);
            }
            for (id, vd) in body.values.iter_enumerated() {
                if !matches!(vd.op, Op::Read(Place::Var(_)))
                    || other.contains(&id)
                    || !ext.contains_key(&id)
                {
                    continue;
                }
                let Some(&(bi, p0)) = pos.get(&id) else {
                    continue;
                };
                let (mut last, mut ok) = (p0, true);
                let mut win_nodes = Vec::new();
                let mut stack = vec![id];
                while let Some(x) = stack.pop() {
                    for e in ext.get(&x).map(Vec::as_slice).unwrap_or(&[]) {
                        match pos.get(e) {
                            Some(&(b2, p2)) if b2 == bi && p2 > pos[&x].1 => {
                                last = last.max(p2);
                                // a select only selects of the block use is a window, not a value
                                if !other.contains(e) && ext.contains_key(e) {
                                    win_nodes.push(*e);
                                    stack.push(*e);
                                }
                            }
                            _ => ok = false,
                        }
                    }
                }
                if ok && !barrier[bi].iter().any(|k| *k > p0 && *k < last) {
                    reads.insert(id);
                    wins.extend(win_nodes);
                }
            }
            (reads, wins)
        })
    }

    /// The locals of this body that are plain integers (`uN`, N <= 64) instead of a `BitVec`:
    /// two-state bit vectors of a body that is one run-to-completion function (no frame, no async
    /// machine, no `lc.` struct) and whose every mention is a whole-variable read or a blocking
    /// whole-variable write. Any other mention (a bit select, a reference argument, an event term,
    /// a non-blocking write that must outlive the call) keeps the `BitVec` form. A DRAM model's
    /// `for (int i = 0; i < 16; i++)` ran 55% of its time in `BitVec` clones and masks for `i`.
    fn scalar_locals(&self) -> &std::collections::BTreeMap<usize, u32> {
        self.scalar.get_or_init(|| {
            let mut m = std::collections::BTreeMap::new();
            if !self.cx.typed
                || self.lpre.is_some()
                || self.frame.is_some()
                || self.asyn
                || std::env::var_os("CARC_NO_SCALAR_LOCALS").is_some()
            {
                return m;
            }
            let body = self.body;
            let mut ok: Vec<(usize, u32)> = Vec::new();
            for (id, l) in body.locals.iter_enumerated() {
                if body.params.contains(&id) {
                    continue;
                }
                if let Ok(Rt::Bits { w, four: false, .. }) = self.rtv(l.ty)
                    && (1..=64).contains(&w)
                {
                    ok.push((id.index(), w));
                }
            }
            if ok.is_empty() {
                return m;
            }
            let text = format!("{:?}{:?}", body.values, body.blocks);
            let mut allowed: std::collections::BTreeMap<usize, usize> = Default::default();
            for vd in body.values.iter() {
                match &vd.op {
                    Op::Read(Place::Local(l)) => *allowed.entry(l.index()).or_default() += 1,
                    Op::Write {
                        place: Place::Local(l),
                        kind: WriteKind::Blocking,
                        ..
                    } => *allowed.entry(l.index()).or_default() += 1,
                    _ => {}
                }
            }
            for (i, w) in ok {
                let total = text.matches(&format!("Local(loc{i})")).count();
                if total == allowed.get(&i).copied().unwrap_or(0) {
                    m.insert(i, w);
                }
            }
            m
        })
    }

    /// `(local index, width)` when `p` is a whole scalar local (`scalar_locals`).
    fn scalar_of(&self, p: &Place) -> Option<(usize, u32)> {
        let Place::Local(l) = p else { return None };
        self.scalar_locals()
            .get(&l.index())
            .map(|w| (l.index(), *w))
    }

    /// Time unit exponent of the body being emitted (`Body::time_unit` of a flattened instance
    /// under another `timescale`, else the instance's).
    pub fn unit(&self) -> i32 {
        self.body.time_unit.map_or(self.cx.unit, |u| i32::from(u.0))
    }

    /// Ticks per time unit of the body being emitted.
    pub fn tf(&self) -> u64 {
        match self.body.time_unit {
            Some(u) => carc_ir::ticks_per_unit(u, self.cx.d.timescale.precision),
            None => self.cx.tf,
        }
    }

    /// An emitter for an async machine `id` (`asyn.rs`): locals in `lc`, values in `vs`.
    pub fn for_async(cx: &'b mut Cx<'a>, body: &'a Body, id: &str) -> Self {
        let mut e = Self::new(cx, body, None);
        e.lpre = Some("lc.".into());
        e.asyn = true;
        e.mid = id.to_string();
        e
    }

    /// An emitter for a function body: locals live in `lc: &mut L<f>`.
    pub fn for_func(cx: &'b mut Cx<'a>, body: &'a Body) -> Self {
        let mut e = Self::new(cx, body, None);
        e.lpre = Some("lc.".into());
        e
    }

    // ---------------------------------------------------------------------------------
    // Names and types
    // ---------------------------------------------------------------------------------

    /// `Some((width, signed))` when SSA value `v` is held as a fixed-width integer (`uN`, bits
    /// above the width zero): a two-state bit vector of 1..=128 bits (`Cx::typed`).
    pub(crate) fn tv(&self, v: ValueId) -> Option<(u32, bool)> {
        if !self.cx.typed || matches!(self.body.values[v].op, Op::Write { .. }) {
            return None;
        }
        match self.rtv(self.body.values[v].ty) {
            Ok(Rt::Bits {
                w,
                signed,
                four: false,
            }) if (1..=128).contains(&w) => Some((w, signed)),
            _ => None,
        }
    }

    /// The expression of `v` as a `BitVec` (a temporary for an integer value).
    pub fn vn(&self, v: ValueId) -> String {
        match (self.tv(v), self.tq(v)) {
            (Some((w, _)), _) => format!("bv({w}, {} as u128)", self.fld(v)),
            (None, Some(_)) => format!("{}.to_bv()", self.fld(v)),
            _ => self.fld(v),
        }
    }

    /// The storage name of SSA value `v` (a field of the frame, a local or `vs.v<n>`).
    pub fn fld(&self, v: ValueId) -> String {
        if self.asyn {
            return format!("vs.v{}", v.index());
        }
        match self.frame {
            Some(p) => format!("w.f{}{p}.v{}", self.cx.tag(), v.index()),
            None => format!("v{}", v.index()),
        }
    }

    fn ln(&self, l: usize) -> String {
        match &self.lpre {
            Some(p) => format!("{p}l{l}"),
            None => format!("l{l}"),
        }
    }

    fn types(&self) -> &'a carc_ir::TypeTable {
        &self.cx.d.types
    }

    fn vinfo(&self, v: ValueId) -> BitsInfo {
        self.types()
            .bits_info(self.body.values[v].ty)
            .unwrap_or(BitsInfo {
                width: 1,
                signed: false,
                four_state: true,
            })
    }

    fn rtv(&self, ty: carc_ir::TypeId) -> Res<Rt> {
        rt(self.types(), ty)
    }

    fn next_label(&mut self) -> usize {
        self.label += 1;
        self.label
    }

    /// Statement ending the running function after a runtime error (`k.fail`): a process stops,
    /// a value function returns a placeholder (the kernel stops before it is used). The
    /// interpreter's `Err` return unwinds the same way.
    /// After a suspension or a call, or a `disable`: if the thread was redirected to a scope of
    /// this activation, continue at its exit; if to an enclosing one, leave this activation
    /// (the caller makes the same check). Empty when the design disables nothing.
    fn unwind_check(&self) -> String {
        if !self.cx.unwinds {
            return String::new();
        }
        format!(
            "if k.unwinding(tc.tid) {{ match k.take_unwind(tc.tid, fid) {{ Some(b) if b != carcilator_rt::native::coro::RETURN => {{ blk = b as usize; continue 'run; }} _ => {{ {} }} }} }}\n",
            self.bail()
        )
    }

    fn bail(&self) -> &'static str {
        match self.mode {
            Mode::Process => "break 'run;",
            Mode::Value => "return dynv::Ph::ph();",
        }
    }

    /// `e` (an owned value of type `ty`) fitted to the declared type, as `coerce` does.
    pub(crate) fn coerce_to(&self, ty: carc_ir::TypeId, e: String) -> String {
        match self.types().bits_info(ty) {
            Some(i) => match self.rtv(ty) {
                Ok(Rt::Dyn) => format!("dynv::fit_val({e}, {}, {})", i.width, i.four_state),
                _ => format!("ops::fit({e}, {}, {})", i.width, i.four_state),
            },
            None => match self.types().get(ty) {
                Type::Queue { bound: Some(b), .. } => format!("dynv::bound_queue({e}, {b})"),
                _ => e,
            },
        }
    }

    /// Expression of type `rt` from the `Value` expression `e`.
    fn from_value(rt: Rt, e: &str) -> String {
        match rt {
            Rt::Bits { w, four, .. } => format!("{e}.to_bits({w}, {four})"),
            Rt::Real => format!("{e}.to_real()"),
            Rt::Str => format!("{e}.to_str()"),
            _ => e.to_string(),
        }
    }

    fn fileline(&self, loc: carc_ir::SrcLoc) -> (String, i32) {
        (self.cx.d.files.file_name(loc).to_string(), loc.line as i32)
    }

    /// `(name, rust type, initial expression)` of every value and local the body needs.
    pub fn slots(&self) -> Res<Vec<(String, String, String)>> {
        let mut v = Vec::new();
        for (id, vd) in self.body.values.iter_enumerated() {
            if matches!(vd.op, Op::Write { .. }) {
                continue;
            }
            if let Some((w, _)) = self.tv(id) {
                v.push((
                    format!("v{}", id.index()),
                    crate::fast::ty(w).into(),
                    "0".into(),
                ));
                continue;
            }
            if let Some((w, _)) = self.tq(id) {
                v.push((
                    format!("v{}", id.index()),
                    crate::fast::quad::qty(w),
                    format!("{}::zero()", crate::fast::quad::qpath(w)),
                ));
                continue;
            }
            let (ty, init) = match self.rtv(vd.ty) {
                Ok(Rt::Bits { .. }) => ("BitVec", "BitVec::placeholder()"),
                Ok(Rt::Real) => ("f64", "0.0f64"),
                Ok(Rt::Str) => ("Vec<u8>", "Vec::new()"),
                Ok(Rt::Dyn) => ("Value", "Value::Void"),
                _ => continue,
            };
            v.push((format!("v{}", id.index()), ty.into(), init.into()));
        }
        if self.lpre.is_some() && self.frame.is_none() {
            return Ok(v);
        }
        for (id, l) in self.body.locals.iter_enumerated() {
            if let Some(w) = self.scalar_locals().get(&id.index()) {
                v.push((
                    format!("l{}", id.index()),
                    crate::fast::ty(*w).into(),
                    "0".into(),
                ));
                continue;
            }
            let (ty, init) = storage(self.types(), l.ty)?;
            v.push((format!("l{}", id.index()), ty, init));
        }
        Ok(v)
    }

    // ---------------------------------------------------------------------------------
    // Places
    // ---------------------------------------------------------------------------------

    /// The `Option<i64>` expression of an index operand.
    fn idx_expr(&self, v: ValueId) -> String {
        if let Some((w, signed)) = self.tv(v) {
            if let Op::Const(Const::Bits(b)) = &self.body.values[v].op {
                let c = crate::fast::mask_u128(crate::fast::const_u128(&b.value), w);
                let x = if signed {
                    let s = 128 - w;
                    Some((((c << s) as i128) >> s) as i64)
                } else {
                    i64::try_from(c).ok()
                };
                if b.unknown.iter().all(|u| *u == 0) {
                    return match x {
                        Some(x) => format!("Some({x}i64)"),
                        None => "None".to_string(),
                    };
                }
            }
            let n = self.fld(v);
            return if signed {
                if w <= 64 {
                    format!("Some({} as i64)", crate::fast::sx(&n, w, 64))
                } else {
                    format!("i64::try_from({}).ok()", crate::fast::sx(&n, w, 128))
                }
            } else if w <= 63 {
                format!("Some({n} as i64)")
            } else {
                format!("i64::try_from({n}).ok()")
            };
        }
        if self.tq(v).is_some() {
            return format!("{}.index({})", self.fld(v), self.vinfo(v).signed);
        }
        format!("ops::index(&{}, {})", self.vn(v), self.vinfo(v).signed)
    }

    fn pty_bits(&self, p: Pty) -> Option<BitsInfo> {
        match p {
            Pty::T(t) => self.types().bits_info(t),
            Pty::Raw(w, f) => Some(BitsInfo {
                width: w,
                signed: false,
                four_state: f,
            }),
        }
    }

    fn blank(&self, root: String, ty: carc_ir::TypeId, plain_local: bool) -> PRes {
        PRes {
            native: None,
            narr: false,
            net: None,
            net_proc: false,
            root,
            notify: None,
            nonbit: false,
            plain_local,
            elems: vec![],
            lsb: None,
            width: 0,
            pty: Pty::T(ty),
            val: is_val(self.types(), ty),
            dsteps: vec![],
            pre: String::new(),
        }
    }

    /// Expression of the `Value` form of SSA value `v` (`Value::Bits(..)`, `Value::Real(..)`, ..).
    pub(crate) fn val_of(&self, v: ValueId) -> Res<String> {
        let n = self.vn(v);
        Ok(match self.rtv(self.body.values[v].ty)? {
            Rt::Bits { .. } | Rt::Str => format!("{}({n}.clone())", self.wrap(v)?),
            Rt::Real => format!("Value::Real({n})"),
            Rt::Dyn => format!("{n}.clone()"),
            Rt::Void => return unsup("void value used as an operand"),
        })
    }

    fn wrap(&self, v: ValueId) -> Res<&'static str> {
        Ok(match self.rtv(self.body.values[v].ty)? {
            Rt::Str => "Value::Str",
            _ => "Value::Bits",
        })
    }

    fn resolve(&mut self, p: &Place) -> Res<PRes> {
        let types = self.types();
        if self.cx.hier.is_none()
            && matches!(
                p,
                Place::Pkg(..) | Place::ClassStatic(..) | Place::ClassField(..)
            )
        {
            return unsup("package or class place in a single-instance design");
        }
        Ok(match p {
            Place::Var(v) => {
                if self.cx.native_arr.contains(&v.index()) {
                    return unsup(format!(
                        "event kernel access to a native unpacked array (NATARR:{})",
                        v.index()
                    ));
                }
                match self.cx.own {
                    Own::Pkg(pk) => self.pkg_res(pk, v.index()),
                    _ => self.var_res(self.cx.cur, v.index()),
                }
            }
            Place::Pkg(pk, v) => self.pkg_res(pk.index(), v.index()),
            Place::ClassStatic(c, i) => {
                let ty = self.cx.d.classes[*c].statics[*i as usize].1;
                let mut r = self.blank(format!("w.cs{}_{}", c.index(), i), ty, false);
                if let Some(h) = &self.cx.hier {
                    r.notify = Some((h.clsbase[c.index()] + *i as usize) as u32);
                    r.nonbit = self.types().bits_info(ty).is_none();
                }
                r
            }
            Place::ClassField(h, f) => {
                let Type::Class(c) = types.get(self.body.values[*h].ty) else {
                    return unsup("class field of a non-class value");
                };
                let Some(&(_, ty)) = self.cx.d.class_fields(*c).get(f.index()) else {
                    return unsup("class field out of range");
                };
                let mut r = self.blank("hroot".into(), ty, false);
                r.val = true;
                r.dsteps.push(format!("Some(Step::Elem({}))", f.index()));
                let on_null = if self.term_init {
                    format!("return Err({});", self.handle_wait_terms()?)
                } else {
                    format!(
                        "k.fail(\"null object dereference\".to_string()); {}",
                        self.bail()
                    )
                };
                r.pre = format!(
                    "let mut hroot = {}.clone(); if matches!(hroot, Value::Handle(None)) {{ {on_null} }}\n",
                    self.vn(*h),
                );
                r
            }
            Place::Hier(path, v) => {
                let Some(i) = self.cx.walk(self.cx.cur, path) else {
                    return unsup(format!("unresolvable hierarchical path {path:?}"));
                };
                if self.cx.hier.is_none() && i != self.cx.cur {
                    return unsup("place Hier");
                }
                self.var_res(i, v.index())
            }
            Place::Local(l) => self.blank(self.ln(l.index()), self.body.locals[*l].ty, true),
            Place::Index(b, i) => {
                let mut r = match &**b {
                    Place::Var(v) if self.cx.native_arr.contains(&v.index()) => {
                        self.native_elem(v.index())?
                    }
                    Place::Hier(path, v)
                        if self.cx.native_arr.contains(&v.index())
                            && self.cx.walk(self.cx.cur, path) == Some(self.cx.cur) =>
                    {
                        self.native_elem(v.index())?
                    }
                    b => self.resolve(b)?,
                };
                if let Pty::T(t) = r.pty
                    && let Type::Assoc { elem, key } = types.get(t)
                {
                    let kv = self.val_of(*i)?;
                    let kw = match key.and_then(|k| types.bits_info(k)) {
                        Some(i) => format!("Some(({}, {}))", i.width, i.four_state),
                        None => "None".to_string(),
                    };
                    let signed = key
                        .and_then(|k| types.bits_info(k))
                        .is_some_and(|i| i.signed);
                    let default = dflt(types, *elem, crate::ty::x_init());
                    r.dsteps
                        .push(format!("dynv::key_step({kv}, {kw}, {signed}, {default})"));
                    r.pty = Pty::T(*elem);
                    return Ok(r);
                }
                let idx = self.idx_expr(*i);
                match r.pty {
                    Pty::Raw(_, f) => {
                        r.push_bits(idx, 1);
                        r.pty = Pty::Raw(1, f);
                    }
                    Pty::T(t) => match types.get(t) {
                        Type::Queue { elem, .. } | Type::Dynamic { elem } => {
                            let q = matches!(types.get(t), Type::Queue { .. });
                            r.dsteps.push(format!("dynv::elem_step({idx}, {q})"));
                            r.pty = Pty::T(*elem);
                        }
                        Type::Unpacked { elem, range } => {
                            let pos = format!("ops::upos({idx}, {}, {})", range.left, range.right);
                            if r.narr && !r.elems.is_empty() {
                                // the next dimension of a multi-dimensional native array: the
                                // storage is flat, the position is `outer * len + inner`
                                let outer = r.elems.pop().unwrap_or_default();
                                r.elems.push(format!(
                                    "{outer}.zip({pos}).map(|(a, b)| a * {} + b)",
                                    range.len()
                                ));
                                r.pty = Pty::T(*elem);
                                return Ok(r);
                            }
                            if r.val {
                                r.dsteps.push(format!("{pos}.map(Step::Elem)"));
                            } else {
                                r.elems.push(pos);
                                r.val = is_val(types, *elem);
                            }
                            r.pty = Pty::T(*elem);
                        }
                        Type::Bits {
                            view: Some(PackedView::Array { range, elem }),
                            ..
                        } => {
                            let ew = types.bits_info(*elem).map_or(1, |i| i.width);
                            r.push_bits(
                                format!("ops::poff({idx}, {}, {}, {ew})", range.left, range.right),
                                ew,
                            );
                            r.pty = Pty::T(*elem);
                        }
                        Type::Bits { four_state, .. } => {
                            r.push_bits(idx, 1);
                            r.pty = Pty::Raw(1, *four_state);
                        }
                        Type::Enum { base, .. } => {
                            let f = types.bits_info(*base).is_some_and(|i| i.four_state);
                            r.push_bits(idx, 1);
                            r.pty = Pty::Raw(1, f);
                        }
                        other => return unsup(format!("index into {other:?}")),
                    },
                }
                r
            }
            Place::Slice(b, i, w, _) => {
                let mut r = self.resolve(b)?;
                let f = self.pty_bits(r.pty).is_some_and(|i| i.four_state);
                let idx = self.idx_expr(*i);
                if self.clip_at == Some(p as *const Place as usize) {
                    // bit `kk` of the select: a bit select of the window
                    let bit = format!("(match {idx} {{ Some(i) => Some(i + kk), None => None }})");
                    r.push_bits(bit, 1);
                    r.pty = Pty::Raw(1, f);
                    return Ok(r);
                }
                r.push_bits(idx, *w);
                r.pty = Pty::Raw(*w, f);
                r
            }
            Place::Field(b, k) => {
                let mut r = self.resolve(b)?;
                let Pty::T(t) = r.pty else {
                    return unsup("field of an untyped place");
                };
                match types.get(t) {
                    Type::Struct { fields } => {
                        r.dsteps.push(format!("Some(Step::Elem({k}))"));
                        r.pty = Pty::T(fields[*k as usize].1);
                    }
                    Type::Bits {
                        view: Some(PackedView::Struct(fs) | PackedView::Union(fs)),
                        ..
                    } => {
                        let f = &fs[*k as usize];
                        let w = types.bits_info(f.ty).map_or(1, |i| i.width);
                        r.push_bits(format!("Some({})", f.lsb), w);
                        r.pty = Pty::T(f.ty);
                    }
                    other => return unsup(format!("field of {other:?}")),
                }
                r
            }
            Place::Concat(_) => return unsup("concatenation place used as one location"),
        })
    }

    /// The place `p` as a whole one-dimensional native unpacked array of the current instance:
    /// (variable, element width, number of elements, kernel cell). Event-driven code reads such
    /// an array as a `Value::Array` of `BitVec` elements and stores one back element by element
    /// (`natv` / `nats` of the top crate), then tells the static side (`dirty_in`) and the
    /// waiters (`arr_sync`) as a store of one element does.
    fn whole_native(&self, p: &Place) -> Option<(usize, u32, usize, u32)> {
        let v = match p {
            Place::Var(v) if !matches!(self.cx.own, Own::Pkg(_)) => v.index(),
            Place::Hier(path, v) if self.cx.walk(self.cx.cur, path) == Some(self.cx.cur) => {
                v.index()
            }
            _ => return None,
        };
        if !self.cx.native_arr.contains(&v) || !self.cx.typed {
            return None;
        }
        let types = self.types();
        let decl = &self.cx.d.defs[self.cx.d.insts[carc_ir::InstId::new(self.cx.cur)].def].vars
            [carc_ir::VarId::new(v)];
        let Type::Unpacked { elem, range } = types.get(decl.ty) else {
            return None;
        };
        let ew = types.bits_info(*elem)?.width;
        let loc = self.cx.var_loc(self.cx.cur, v);
        (loc.net.is_none() && (1..=crate::fast::max_wide()).contains(&ew)).then_some((
            v,
            ew,
            range.len() as usize,
            loc.cell,
        ))
    }

    /// The place of a native unpacked array `v` (`w.sd.v<v>`) before its element is selected. The
    /// elements are two-state integers of at most 128 bits; anything else keeps the failure that
    /// replans the array out of the native fields.
    /// The variable of `p` when it is a native unpacked array of the current instance.
    fn native_arr_var(&self, p: &Place) -> Option<usize> {
        let v = match p {
            Place::Var(v) if !matches!(self.cx.own, Own::Pkg(_)) => v.index(),
            Place::Hier(path, v) if self.cx.walk(self.cx.cur, path) == Some(self.cx.cur) => {
                v.index()
            }
            _ => return None,
        };
        self.cx.native_arr.contains(&v).then_some(v)
    }

    fn native_elem(&self, v: usize) -> Res<PRes> {
        let types = self.types();
        let decl = &self.cx.d.defs[self.cx.d.insts[carc_ir::InstId::new(self.cx.cur)].def].vars
            [carc_ir::VarId::new(v)];
        // the element under every unpacked dimension (the storage is flat)
        let ew = match types.get(decl.ty) {
            Type::Unpacked { elem, .. } => {
                let mut leaf = *elem;
                while let Type::Unpacked { elem, .. } = types.get(leaf) {
                    leaf = *elem;
                }
                types.bits_info(leaf).map(|i| i.width)
            }
            _ => None,
        };
        let loc = self.cx.var_loc(self.cx.cur, v);
        let (Some(ew), true) = (
            ew.filter(|w| (1..=crate::fast::max_wide()).contains(w)),
            self.cx.typed && loc.net.is_none(),
        ) else {
            return unsup(format!(
                "event kernel access to a native unpacked array element of unsupported shape (width {ew:?}, net {}) (NATARR:{v})",
                loc.net.is_some()
            ));
        };
        let mut pr = self.blank(format!("w.sd.v{v}"), decl.ty, false);
        pr.val = false;
        pr.native = Some((v, ew));
        pr.narr = true;
        pr.notify = Some(loc.cell);
        Ok(pr)
    }

    /// Package variable `v` of package `pk`.
    fn pkg_res(&self, pk: usize, v: usize) -> PRes {
        let ty = self.cx.d.packages[carc_ir::PkgId::new(pk)].vars[carc_ir::VarId::new(v)].ty;
        let mut r = self.blank(format!("w.pk{pk}v{v}"), ty, false);
        if let Some(h) = &self.cx.hier {
            r.notify = Some((h.pkgbase[pk] + v) as u32);
            r.nonbit = self.types().bits_info(ty).is_none();
        }
        r
    }

    /// The logical width of native variable `i` of the current instance when it is a two-plane
    /// field (value plane below, unknown plane above: `fast::nat_width` is twice this).
    fn nq(&self, i: usize) -> Option<u32> {
        let def = self.cx.d.insts[carc_ir::InstId::new(self.cx.cur)].def;
        crate::fast::quad_w(self.cx.d, def, carc_ir::VarId::new(i)).or_else(|| {
            // a two-plane array: the logical element width (elements are packed fields)
            crate::fast::quad_arr(self.cx.d, def, carc_ir::VarId::new(i))
        })
    }

    /// `BitVec` expression of the native field `place` (variable `i`, physical width `w`).
    fn nat_bv(&self, i: usize, w: u32, place: &str) -> String {
        match self.nq(i) {
            Some(qw) => crate::fast::qf_bv(qw, place),
            None => crate::fast::bv_of(w, place),
        }
    }

    /// The native field value of the `BitVec` expression `b` (a reference) for variable `i`.
    fn nat_ub(&self, i: usize, w: u32, b: &str) -> String {
        match self.nq(i) {
            Some(qw) => crate::fast::qf_ub(qw, b),
            None => crate::fast::ub_to(w, b),
        }
    }

    /// The place of variable `v` of instance `inst` (the declared type of `inst`'s own
    /// variable; the storage of whatever its port aliases).
    fn var_res(&self, inst: usize, v: usize) -> PRes {
        let types = self.types();
        let decl = &self.cx.d.defs[self.cx.d.insts[carc_ir::InstId::new(inst)].def].vars
            [carc_ir::VarId::new(v)];
        let bits = types.bits_info(decl.ty).is_some();
        let native = if inst == self.cx.cur {
            self.cx.native.get(&v).map(|w| (v, *w))
        } else {
            None
        };
        let loc = self.cx.var_loc(inst, v);
        // the shared cell's width and state count (the port may name only some of its bits)
        let sdecl = &self.cx.d.defs[self.cx.d.insts[carc_ir::InstId::new(loc.inst)].def].vars
            [carc_ir::VarId::new(loc.var)];
        let net = loc.net.filter(|_| native.is_none()).map(|r| {
            let i = types.bits_info(sdecl.ty).unwrap_or(BitsInfo {
                width: 1,
                signed: false,
                four_state: true,
            });
            (loc.net_field(), r, i.width, i.four_state)
        });
        let view = self
            .cx
            .hier
            .as_ref()
            .and_then(|h| h.view.get(&(inst, v)).copied());
        let mut pr = PRes {
            root: match native {
                Some((i, w)) => self.nat_bv(i, w, &format!("w.sd.v{i}")),
                None => format!("w.{}", loc.field),
            },
            native,
            narr: false,
            net,
            net_proc: loc.proc_tri,
            notify: Some(loc.cell),
            nonbit: !bits,
            plain_local: false,
            elems: vec![],
            lsb: None,
            width: 0,
            pty: Pty::T(decl.ty),
            val: is_val(types, decl.ty),
            dsteps: vec![],
            pre: String::new(),
        };
        if let Some((l, w)) = view {
            pr.push_bits(format!("Some({l}i64)"), w);
        }
        pr
    }

    fn read_expr(&mut self, p: &Place, ty: carc_ir::TypeId) -> Res<String> {
        if let Some((i, w)) = self.scalar_of(p) {
            return Ok(format!("bv({w}, l{i} as u128)"));
        }
        if let Some((v, ew, _, _)) = self.whole_native(p) {
            // a whole native array as a value
            let el = match self.nq(v) {
                Some(qw) => crate::fast::qf_bv(qw, "*x"),
                None if ew > 128 => format!("bvw({ew}, x)"),
                None => format!("bv({ew}, *x as u128)"),
            };
            return Ok(format!("natv(&w.sd.v{v}, |x| {el})"));
        }
        let pr = self.resolve(p)?;
        let r = self.rtv(ty)?;
        if pr.narr {
            // An element of a native array: the `BitVec` of `w.sd.v<i>[e0]`. Out of range (or an
            // unknown index) reads the element type's default (LRM 7.4.6): zero for a two-state
            // array, all X for a two-plane (four-state) one.
            let (Some((i, ew)), Rt::Bits { .. }) = (pr.native, r) else {
                return unsup(format!("NATARR:{}", pr.native.map_or(0, |n| n.0)));
            };
            if pr.elems.len() != 1 {
                return unsup(format!("NATARR:{i}"));
            }
            let l = format!("p{}", self.next_label());
            let lines = pr.resolve_lines(&l);
            let oob = match self.nq(i) {
                Some(qw) => format!(
                    "ops::unknown({}, true)",
                    if pr.lsb.is_some() { pr.width } else { qw }
                ),
                None => format!("bv({}, 0)", pr.width.max(ew)),
            };
            let lines = lines.replace(&format!("break '{l} }}"), &format!("break '{l} {oob} }}"));
            let el = self.nat_bv(i, ew, &format!("w.sd.v{i}[e0]"));
            let fin = if pr.lsb.is_some() {
                format!("{el}.sel(lb, {})", pr.width)
            } else {
                el
            };
            return Ok(format!("'{l}: {{ {lines} {fin} }}"));
        }
        let (unk, copy) = match r {
            Rt::Bits { w, four, .. } => (format!("ops::unknown({w}, {four})"), false),
            Rt::Real => ("0.0f64".to_string(), true),
            Rt::Str => ("Vec::new()".to_string(), false),
            Rt::Dyn => (dflt(self.types(), ty, true), false),
            Rt::Void => return unsup("read of a void place"),
        };
        if pr.val {
            let l = format!("p{}", self.next_label());
            let lines = pr.resolve_lines(&l);
            let lines = lines.replace(&format!("break '{l} }}"), &format!("break '{l} {unk} }}"));
            let got = format!("dynv::get_steps(&{}, {})", pr.base(), pr.steps());
            let conv = match r {
                Rt::Bits { w, four, .. } => {
                    format!("{got}.map_or({unk}, |v| v.to_bits({w}, {four}))")
                }
                Rt::Real => format!("{got}.map_or({unk}, |v| v.to_real())"),
                Rt::Str => format!("{got}.map_or({unk}, |v| v.to_str())"),
                _ => format!("match {got} {{ Some(v) if !v.is_void() => v, _ => {unk} }}"),
            };
            return Ok(format!("'{l}: {{ {lines} {conv} }}"));
        }
        if r == Rt::Dyn {
            // A whole unpacked array of typed storage.
            let l = format!("p{}", self.next_label());
            let lines = pr.resolve_lines(&l);
            let lines = lines.replace(&format!("break '{l} }}"), &format!("break '{l} {unk} }}"));
            return Ok(format!(
                "'{l}: {{ {lines} dynv::ToVal::to_val(&{}) }}",
                pr.base()
            ));
        }
        if pr.elems.is_empty() && pr.lsb.is_none() {
            return Ok(if copy {
                pr.root
            } else {
                format!("{}.clone()", pr.root)
            });
        }
        let l = format!("p{}", self.next_label());
        let base = pr.base();
        let fin = if pr.lsb.is_some() {
            format!("{base}.sel(lb, {})", pr.width)
        } else if copy {
            base
        } else {
            format!("{base}.clone()")
        };
        let lines = pr.resolve_lines(&l);
        // The label is a loop-free block: `break 'l value`.
        let lines = lines.replace(&format!("break '{l} }}"), &format!("break '{l} {unk} }}"));
        Ok(format!("'{l}: {{ {lines} {fin} }}"))
    }

    fn coerce_expr(&self, pr: &PRes, val: &str) -> String {
        if pr.val {
            return match pr.pty {
                Pty::Raw(w, f) => format!("Value::Bits(ops::fit({val}.clone(), {w}, {f}))"),
                Pty::T(t) => match self.rtv(t) {
                    Ok(Rt::Bits { w, four, .. }) => {
                        format!("Value::Bits(ops::fit({val}.clone(), {w}, {four}))")
                    }
                    Ok(Rt::Real) => format!("Value::Real({val})"),
                    Ok(Rt::Str) => format!("Value::Str({val}.clone())"),
                    _ => self.coerce_to(t, format!("{val}.clone()")),
                },
            };
        }
        match self.pty_bits(pr.pty) {
            Some(i) => format!("ops::fit({val}.clone(), {}, {})", i.width, i.four_state),
            None => format!("{val}.clone()"),
        }
    }

    /// The store of `nv` into the resolved place, with change notification. Under `force` the
    /// kernel's force state is consulted (`carc-interp` `store_cell`): a wholly forced cell
    /// discards the write (a net driver's value is still kept, so a release re-resolves to the
    /// current drivers), a partly forced one gets the forced bits put back.
    fn store_core(&self, pr: &PRes, nv: &str) -> String {
        let mut s = self.store_core_raw(pr, nv);
        s.push_str(self.gflush());
        s
    }

    /// The statements after a store that run the `iff` guards the store made due (nothing in a
    /// design without guards).
    fn gflush(&self) -> &'static str {
        if self.cx.has_guards {
            "if k.gpend() { k.flush_guards(w); }\n"
        } else {
            ""
        }
    }

    fn store_core_raw(&self, pr: &PRes, nv: &str) -> String {
        let can_part = !pr.val
            && !pr.nonbit
            && pr.elems.is_empty()
            && !matches!(pr.pty, Pty::T(t) if matches!(self.rtv(t), Ok(Rt::Dyn)));
        let Some(c) = pr
            .notify
            .filter(|_| self.cx.has_force && pr.native.is_none())
        else {
            // A plain bit-vector cell (no force, net, element or dirty marking): one call that
            // assigns and notifies only when the value changed.
            if let Some(c) = pr.notify
                && can_part
                && pr.native.is_none()
                && pr.net.is_none()
                && pr.dsteps.is_empty()
                && !self.cx.dirty.contains(&(c as usize))
                && nv.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
            {
                return match &pr.lsb {
                    None => format!("k.store_c({c}, &mut {}, {nv});\n", pr.root),
                    Some(_) => format!("k.store_cs({c}, &mut {}, lb, &{nv});\n", pr.root),
                };
            }
            return self.store_core_in(pr, nv, CoreMode::Plain);
        };
        let drv_only = match &pr.net {
            Some((df, _, wd, _)) => {
                let lbo = if pr.lsb.is_some() { "Some(lb)" } else { "None" };
                format!(
                    "if {} {{ net::drive_only(&mut w.{df}, dr, {wd}, {lbo}, &{nv}); }}",
                    pr.is_driver()
                )
            }
            // A whole store to a `forceable` cell the force discarded: keep it for the release.
            None if can_part && pr.lsb.is_none() => {
                format!("k.force_shadow_put({c}, {nv}.clone());")
            }
            None => String::new(),
        };
        // The common shape (a plain bit-vector variable, whole or a bit select, no net) is one
        // runtime call instead of five lines: Caliptra's force-aware stores were 110 MB of Rust.
        if can_part
            && pr.net.is_none()
            && pr.elems.is_empty()
            && pr.dsteps.is_empty()
            && !self.cx.dirty.contains(&(c as usize))
            && nv.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
        {
            return match &pr.lsb {
                None => format!("k.store_f({c}, &mut {}, {nv});\n", pr.root),
                Some(_) => format!("k.store_fs({c}, &mut {}, lb, &{nv});\n", pr.root),
            };
        }
        if can_part
            && let Some((df, res, wd, four)) = &pr.net
            && pr.elems.is_empty()
            && pr.dsteps.is_empty()
            && !self.cx.dirty.contains(&(c as usize))
            && nv.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
        {
            let lbo = if pr.lsb.is_some() { "Some(lb)" } else { "None" };
            return format!(
                "{{ let df_ = std::ptr::addr_of_mut!(w.{df}); let b_ = std::ptr::addr_of_mut!({}); unsafe {{ k.store_net_f({c}, {}, &mut *df_, dr, {wd}, {lbo}, {nv}, {res}, &w.strn, &mut *b_, {four}); }} }}\n",
                pr.root,
                pr.is_driver()
            );
        }
        let landed = if can_part {
            let held = self.store_core_in(pr, nv, CoreMode::Held);
            format!(
                "let fheld: Option<(BitVec, BitVec)> = k.force_part({c}).map(|m| ({}.clone(), m)); {held}",
                pr.root
            )
        } else {
            self.store_core_in(pr, nv, CoreMode::Plain)
        };
        format!("if k.force_whole({c}) {{ {drv_only} }} else {{ {landed} }}")
    }

    fn store_core_in(&self, pr: &PRes, nv: &str, mode: CoreMode) -> String {
        let slow = self.store_core_gen(pr, nv, mode);
        // A slice of at most 128 bits stored into a wide native field: put the
        // bits into the words in place, no `BitVec` of the whole field (built, merged and
        // converted back per store: 150 stores per activation of a Caliptra comb unit).
        // `CARC_NO_WIDE_PUT=1` = old.
        if mode == CoreMode::Plain
            && let Some((i, w)) = pr.native
            && w > 128
            // (a wide two-plane field is `[u64; 2K]` with an unknown plane: the generic store)
            && self.nq(i).is_none()
            && !pr.narr
            && pr.net.is_none()
            && !pr.val
            && !pr.nonbit
            && pr.elems.is_empty()
            && pr.dsteps.is_empty()
            && pr.lsb.is_some()
            && (1..=128).contains(&pr.width)
            && nv == "nv"
            && let Some(c) = pr.notify
            && !crate::fast::is_forced_native(
                self.cx.d.insts[carc_ir::InstId::new(self.cx.cur)]
                    .def
                    .index(),
                i,
            )
            && std::env::var_os("CARC_NO_WIDE_PUT").is_none()
        {
            let mut fast = format!("w_put(&mut w.sd.v{i}, {w}, lb, {}, ub(&nv));\n", pr.width);
            // the waiters of a watched field get the new value (one `BitVec` of it, built after
            // the put), then the same bookkeeping as `notify_code`
            let _ = writeln!(
                fast,
                "if k.watched({c}) {{ k.notify_words({c}, {w}, &w.sd.v{i}); }}"
            );
            if crate::fast::np_synced(
                self.cx.d.insts[carc_ir::InstId::new(self.cx.cur)]
                    .def
                    .index(),
                i,
            ) {
                let _ = writeln!(fast, "w.sd.np{i} = w.sd.v{i};");
            }
            if self.cx.dirty.contains(&(c as usize)) {
                let _ = writeln!(fast, "k.dirty_in({c});");
            }
            fast.push_str(self.gflush());
            return format!("{{ {fast} }}\n");
        }
        // A slice stored into a split wide four-state field (Caliptra's key-vault and register-file buses written
        // member by member): put the bits into the two planes in place (`qput_wide_pl`). The generic store
        // built the `BitVec` of the whole field, merged the slice, converted it back and copied it again for
        // the `np` shadow. `CARC_NO_WQPUT=1` = old.
        if mode == CoreMode::Plain
            && let Some((i, _)) = pr.native
            && let Some(qw) = self.nq(i)
            && qw > crate::fast::MAX_QUAD
            && crate::fast::qsplit_w(i) == Some(qw)
            && !pr.narr
            && pr.net.is_none()
            && !pr.val
            && !pr.nonbit
            && pr.elems.is_empty()
            && pr.dsteps.is_empty()
            && pr.lsb.is_some()
            && nv == "nv"
            && let Some(c) = pr.notify
            && !crate::fast::is_forced_native(
                self.cx.d.insts[carc_ir::InstId::new(self.cx.cur)]
                    .def
                    .index(),
                i,
            )
            && std::env::var_os("CARC_NO_WQPUT").is_none()
        {
            let mut fast = format!(
                "let nzq = carcilator_rt::native::quad::qput_wide_pl(&mut w.sd.qv{i}, &mut w.sd.qx{i}, {qw}, lb, &nv);\n"
            );
            if let Some(b) = crate::fast::xbit(i) {
                let _ = writeln!(fast, "{};", crate::fast::xb_put_txt("w.sd", b, "nzq"));
            }
            let _ = writeln!(
                fast,
                "if k.watched({c}) {{ k.notify({c}, &{}); }}",
                crate::fast::qf_bv(qw, &format!("w.sd.v{i}"))
            );
            if crate::fast::np_synced(
                self.cx.d.insts[carc_ir::InstId::new(self.cx.cur)]
                    .def
                    .index(),
                i,
            ) {
                let _ = writeln!(fast, "w.sd.np{i} = w.sd.v{i};");
            }
            if self.cx.dirty.contains(&(c as usize)) {
                let _ = writeln!(fast, "k.dirty_in({c});");
            }
            fast.push_str(self.gflush());
            return format!("{{ {fast} }}\n");
        }
        slow
    }

    fn store_core_gen(&self, pr: &PRes, nv: &str, mode: CoreMode) -> String {
        let base = if pr.native.is_some() {
            "cur".to_string()
        } else {
            pr.base()
        };
        let mut s = String::new();
        let nat = |i: usize| {
            if pr.narr {
                format!("w.sd.v{i}[e0]")
            } else {
                format!("w.sd.v{i}")
            }
        };
        if let Some((i, w)) = pr.native {
            let _ = writeln!(s, "let mut cur = {};", self.nat_bv(i, w, &nat(i)));
        }
        let flat_dyn = !pr.val && matches!(pr.pty, Pty::T(t) if matches!(self.rtv(t), Ok(Rt::Dyn)));
        let direct = if pr.val {
            format!("dynv::set_steps(&mut {base}, {}, {nv});\n", pr.steps())
        } else if flat_dyn {
            format!("dynv::SetVal::set_val(&mut {base}, &{nv});\n")
        } else if pr.lsb.is_some() {
            format!("{base}.set_slice(lb, &{nv});\n")
        } else {
            format!("{base} = {nv};\n")
        };
        match &pr.net {
            // A driver's store: keep its per-driver value and re-resolve the net
            // (`carc-interp` `store_cell`; `dr` is the process's driver, 0 for a plain process).
            // A `force` sets the value directly.
            Some((df, res, wd, four)) if mode != CoreMode::Force => {
                let lbo = if pr.lsb.is_some() { "Some(lb)" } else { "None" };
                let _ = writeln!(
                    s,
                    "if {} {{ let df_ = std::ptr::addr_of_mut!(w.{df}); let b_ = std::ptr::addr_of_mut!({base}); unsafe {{ net::drive(&mut *df_, dr, {wd}, {lbo}, &{nv}, {res}, &w.strn, &mut *b_, {four}); }} }} else {{ {direct} }}",
                    pr.is_driver()
                );
            }
            _ => s.push_str(&direct),
        }
        match mode {
            CoreMode::Held => {
                let _ = writeln!(
                    s,
                    "if let Some((h, m)) = &fheld {{ {base} = {base}.merge_masked(h, m); }}"
                );
            }
            CoreMode::Force if pr.native.is_some() => {
                // a forced native variable: the mask and the forced values live beside the field
                // (`fast::force_fix`); `cur` already holds the forced bits
                let (i, w) = pr.native.unwrap_or((0, 0));
                // a two-plane variable: the mask has the logical width, the forced value the field's layout
                let (ew, fvb, fvu) = match self.nq(i) {
                    Some(qw) => (qw, crate::fast::qf_bv(qw, &format!("w.sd.fv{i}")), Some(qw)),
                    None => (w, crate::fast::bv_of(w, &format!("w.sd.fv{i}")), None),
                };
                let fvmerged = format!("&{fvb}.merge_masked(&cur, &m)");
                let _ = writeln!(
                    s,
                    "{{ let m = {}; let en = {}.or_mask(&m); w.sd.fe{i} = {}; w.sd.fv{i} = {}; w.sd.fa{i} = true; }}",
                    self.native_force_region(pr, ew),
                    crate::fast::bv_of(ew, &format!("w.sd.fe{i}")),
                    crate::fast::ub_to(ew, "&en"),
                    match fvu {
                        Some(qw) => crate::fast::qf_ub(qw, &fvmerged),
                        None => crate::fast::ub_to(w, &fvmerged),
                    },
                );
            }
            CoreMode::Force => {
                let region = self.force_region(pr);
                let c = pr.notify.unwrap_or(0);
                let _ = writeln!(s, "k.force_mark({c}, {region});");
            }
            CoreMode::Plain => {}
        }
        // a store to a forced native variable: the forced bits stay (`carc-interp` `store_cell`)
        if let Some((i, w)) = pr.native
            && mode != CoreMode::Force
            && crate::fast::is_forced_native(
                self.cx.d.insts[carc_ir::InstId::new(self.cx.cur)]
                    .def
                    .index(),
                i,
            )
        {
            let (ew, fv) = match self.nq(i) {
                Some(qw) => (qw, crate::fast::qf_bv(qw, &format!("w.sd.fv{i}"))),
                None => (w, crate::fast::bv_of(w, &format!("w.sd.fv{i}"))),
            };
            let _ = writeln!(
                s,
                "if w.sd.fa{i} {{ let en = {}; let fv = {fv}; cur = cur.merge_masked(&fv, &en); }}",
                crate::fast::bv_of(ew, &format!("w.sd.fe{i}")),
            );
        }
        let cell = if let Some((i, w)) = pr.native {
            let _ = writeln!(s, "{} = {};", nat(i), self.nat_ub(i, w, "&cur"));
            // a two-plane array: the element may hold X now (the array's bit of the X-present bitmap)
            if pr.narr && self.nq(i).is_some() {
                s.push_str(&crate::fast::xarr_set_elem_ev("w.sd", i, "e0 as usize"));
            }
            "cur".to_string()
        } else {
            pr.root.clone()
        };
        s.push_str(&self.notify_code(pr, &cell));
        s
    }

    fn notify_code(&self, pr: &PRes, cell: &str) -> String {
        let mut s = String::new();
        if pr.notify.is_none() && pr.native.is_none() && pr.net.is_none() && self.cx.heap_terms {
            s.push_str("k.notify_heap();\n");
        }
        if let Some(c) = pr.notify {
            if pr.narr {
                // the waiters of a waited-on array are told which element changed
                if let Some((i, _)) = pr.native
                    && crate::fast::arr_synced(
                        self.cx.d.insts[carc_ir::InstId::new(self.cx.cur)]
                            .def
                            .index(),
                        i,
                    )
                {
                    let def = self.cx.d.insts[carc_ir::InstId::new(self.cx.cur)]
                        .def
                        .index();
                    let _ = writeln!(
                        s,
                        "{}",
                        crate::fast::arr_sync_call(def, i, "w.sd", Some("e0 as usize"))
                    );
                }
            } else if pr.nonbit && pr.elems.len() == 1 && !pr.val && pr.dsteps.is_empty() {
                // one element of a dynamically held array: the waiters are told that element
                // (a whole-array notification cloned the array per store)
                let _ = writeln!(
                    s,
                    "if k.watched({c}) {{ dynv::ToVal::notify_elem(&{cell}, k, {c}, e0 as usize); }}"
                );
            } else if pr.nonbit {
                let _ = writeln!(
                    s,
                    "if k.watched({c}) {{ k.notify_val({c}, &dynv::ToVal::to_val(&{cell})); }}"
                );
            } else {
                let _ = writeln!(s, "if k.watched({c}) {{ k.notify({c}, &{cell}); }}");
            }
            if let Some((i, _)) = pr.native
                && !pr.narr
                && crate::fast::np_synced(
                    self.cx.d.insts[carc_ir::InstId::new(self.cx.cur)]
                        .def
                        .index(),
                    i,
                )
            {
                let _ = writeln!(s, "w.sd.np{i} = w.sd.v{i};");
            }
            if self.cx.dirty.contains(&(c as usize)) {
                let _ = writeln!(s, "k.dirty_in({c});");
            }
        }
        s.push_str(self.gflush());
        s
    }

    /// `BitVec` (width `w`) of the bits a `force`/`release` of the native variable selects: a
    /// select of the bit vector, else all of it.
    fn native_force_region(&self, pr: &PRes, w: u32) -> String {
        if !pr.val && !pr.nonbit && pr.elems.is_empty() && pr.dsteps.is_empty() && pr.lsb.is_some()
        {
            format!(
                "{{ let mut m = BitVec::zero({w}); m.set_slice(lb, &BitVec::ones({})); m }}",
                pr.width
            )
        } else {
            format!("BitVec::ones({w})")
        }
    }

    /// `Option<BitVec>` expression of the bits a `force`/`release` of the place selects: a
    /// select of a bit-vector variable. Anything else forces the whole cell
    /// (`carc-interp` `step_mask`).
    fn force_region(&self, pr: &PRes) -> String {
        if !pr.val && !pr.nonbit && pr.elems.is_empty() && pr.dsteps.is_empty() && pr.lsb.is_some()
        {
            format!(
                "{{ let mut m = BitVec::zero({}.width()); m.set_slice(lb, &BitVec::ones({})); Some(m) }}",
                pr.root, pr.width
            )
        } else {
            "None".to_string()
        }
    }

    fn ticks_expr(&self, v: ValueId) -> Res<String> {
        let tf = self.tf();
        Ok(match self.rtv(self.body.values[v].ty)? {
            Rt::Bits { .. } => format!(
                "{}.to_u64().unwrap_or(0).saturating_mul({tf}u64)",
                self.vn(v)
            ),
            Rt::Real => format!("({} * {tf}u64 as f64).round().max(0.0) as u64", self.vn(v)),
            _ => return unsup("delay of a non-numeric value"),
        })
    }

    // ---------------------------------------------------------------------------------
    // Event terms
    // ---------------------------------------------------------------------------------

    /// The term of a watched part of a composite variable (`arr[i]`) or of a class field, as
    /// `carc-interp`'s `event_terms` watches the resolved location: a statement pushing a
    /// `term_loc` (nothing is pushed when an index is out of range). `None` for the places the
    /// plain terms cover.
    fn loc_term(&mut self, pr: &PRes, edge: &str, place: &Place) -> Res<Option<String>> {
        if pr.narr {
            // One element of a waited-on array (`arr_sync`, `stat.rs`): the index is read now,
            // the term follows that element; out of range, nothing is watched.
            if let (Some((i, ew)), Some(c)) = (pr.native, pr.notify)
                && crate::fast::arr_synced(
                    self.cx.d.insts[carc_ir::InstId::new(self.cx.cur)]
                        .def
                        .index(),
                    i,
                )
                && pr.elems.len() == 1
                && pr.lsb.is_none()
                && pr.dsteps.is_empty()
                && pr.pre.is_empty()
            {
                let l = format!("p{}", self.next_label());
                let lines = pr.resolve_lines(&l);
                let term = if let Some(qw) = self.nq(i) {
                    format!(
                        "term_nelem_big({c}, {edge}, e0 as u32, {})",
                        crate::fast::qf_bv(qw, &format!("w.sd.v{i}[e0]"))
                    )
                } else if ew > 128 {
                    format!("term_nelem_big({c}, {edge}, e0 as u32, bvw({ew}, &w.sd.v{i}[e0]))")
                } else {
                    format!("term_nelem({c}, {edge}, e0 as u32, {ew}, w.sd.v{i}[e0] as u128)")
                };
                return Ok(Some(format!("'{l}: {{ {lines} terms.push({term}); }}\n")));
            }
            return unsup(format!(
                "event control on a native array element (NATARR:{})",
                pr.native.map_or(0, |n| n.0)
            ));
        }
        let heap = matches!(place.root(), Some(Place::ClassField(..)));
        // A local variable of an async machine is watched like a heap location: every store to
        // a local notifies the heap cell, and the getter reads the shared locals (`Lc`) later.
        let local = matches!(place.root(), Some(Place::Local(..)));
        if local && !self.asyn {
            return unsup("event control on a local of a state-machine process");
        }
        // An element or key-selected member of a variable in a cell. A bit-vector member
        // (`posedge s.clk`) is watched through `term_member`; any other value (a named event
        // in an associative or dynamic array) is watched as a location.
        let cell_elems = pr.notify.is_some()
            && (!pr.elems.is_empty()
                || (!pr.dsteps.is_empty() && pr.lsb.is_none() && self.pty_bits(pr.pty).is_none()));
        if !heap && !local && !cell_elems {
            return Ok(None);
        }
        let l = format!("p{}", self.next_label());
        let lines = pr.resolve_lines(&l);
        let mut st: Vec<String> = (0..pr.elems.len())
            .map(|i| format!("Step::Elem(e{i})"))
            .collect();
        st.extend((0..pr.dsteps.len()).map(|i| format!("d{i}.clone()")));
        if pr.lsb.is_some() {
            st.push(format!("Step::Bits(lb, {})", pr.width));
        }
        let st = st.join(", ");
        let ed = edge;
        Ok(Some(if local {
            format!(
                "'{l}: {{ {lines} let st: Vec<Step> = vec![{st}]; let base = dynv::ToVal::to_val(&{}); let now = dynv::get_steps(&base, &st).unwrap_or(Value::Void); let lcc = lcr.clone(); terms.push(term_loc(k.heap_cell(), {ed}, now, Getter::new(move |_| {{ let lc = lcc.get(); let base = dynv::ToVal::to_val(&{}); dynv::get_steps(&base, &st).unwrap_or(Value::Void) }}))); }}\n",
                pr.root, pr.root
            )
        } else if heap {
            format!(
                "'{l}: {{ {lines} let st: Vec<Step> = vec![{st}]; let base = hroot.clone(); let now = dynv::get_steps(&base, &st).unwrap_or(Value::Void); terms.push(term_loc(k.heap_cell(), {ed}, now, Getter::new(move |_| dynv::get_steps(&base, &st).unwrap_or(Value::Void)))); }}\n"
            )
        } else {
            let c = pr.notify.unwrap_or(0);
            format!(
                "'{l}: {{ {lines} let st: Vec<Step> = vec![{st}]; let base = dynv::ToVal::to_val(&{}); let now = dynv::get_steps(&base, &st).unwrap_or(Value::Void); terms.push(term_loc({c}, {ed}, now, Getter::new(move |v| dynv::get_steps(v.unwrap_or(&Value::Void), &st).unwrap_or(Value::Void)))); }}\n",
                pr.root
            )
        }))
    }

    /// Statements building `terms: Vec<Term>` for an event expression; with `guards`, an `iff` term gets the generated guard function that the
    /// kernel evaluates when the term's event occurs (LRM 9.4.2.3).
    pub fn terms_code_g(&mut self, ev: &EventExpr, guards: bool) -> Res<String> {
        let mut s = String::from("let mut terms = Terms::new();\n");
        for t in &ev.terms {
            let guard = match t.iff {
                None => None,
                Some(_) if !guards => return unsup("event control with an iff guard"),
                Some(b) => Some(self.emit_guard_fn(b)?),
            };
            if guard.is_some() {
                s.push_str("let gt0 = terms.len();\n");
            }
            s.push_str(&self.term_code(t)?);
            if let Some(g) = guard {
                let _ = writeln!(
                    s,
                    "for gt in terms[gt0..].iter_mut() {{ gt.guard = Some({g} as fn(&mut World, &mut Kernel<World>) -> BitVec as *const ()); }}"
                );
            }
        }
        Ok(s)
    }

    /// The generated function of an `iff` guard body, evaluated against the model state when the
    /// guarded term's event occurs; its name.
    fn emit_guard_fn(&mut self, guard: carc_ir::BodyId) -> Res<String> {
        let d = self.cx.d;
        let cb = match self.cx.own {
            Own::Def => &self.cx.def().bodies[guard],
            Own::Pkg(pk) => &d.packages[carc_ir::PkgId::new(pk)].bodies[guard],
            Own::Class(c) => &d.classes[carc_ir::ClassId::new(c)].bodies[guard],
        };
        let tg = self.cx.tag();
        let n = self.cx.wait_conds;
        self.cx.wait_conds += 1;
        let name = format!("gd{tg}{n}");
        let mut f = format!("fn {name}(w: &mut World, k: &mut Kernel<World>) -> BitVec {{\n");
        let mut em = Em::new(&mut *self.cx, cb, None);
        for (sn, t, init) in em.slots()? {
            let _ = writeln!(f, "let mut {sn}: {t} = {init};");
        }
        let start = format!("let mut blk: usize = {};", cb.entry.index());
        em.emit_blocks(Mode::Value, &start)?;
        f.push_str(&em.out);
        f.push_str("}\n\n");
        self.cx.extra_funcs.push_str(&f);
        self.cx.functions += 1;
        Ok(name)
    }

    /// The statements pushing the terms of one event term onto `terms`.
    fn term_code(&mut self, t: &carc_ir::EventTerm) -> Res<String> {
        let mut s = String::new();
        let edge = match t.edge {
            Edge::Change => "KEdge::Change",
            Edge::Pos => "KEdge::Pos",
            Edge::Neg => "KEdge::Neg",
            // A named event is a `Value::Event` cell: its count changes on a trigger, so it fires
            // like a change of a non-bit variable (`carc-interp` `check_waiter`).
            Edge::Event => "KEdge::Change",
        };
        let pr = self.resolve(&t.place)?;
        if let Some(code) = self.loc_term(&pr, edge, &t.place)? {
            s.push_str(&code);
            return Ok(s);
        }
        let (Some(c), true) = (pr.notify, pr.elems.is_empty()) else {
            return unsup(format!(
                "event control on a non-bit variable, array element or local {:?} elems={}",
                t.place,
                pr.elems.len()
            ));
        };
        if pr.nonbit {
            // A bit-vector member of a composite (`posedge s.clk`): watched through its steps.
            if pr.lsb.is_none()
                && !pr.dsteps.is_empty()
                && self.pty_bits(pr.pty).is_some()
                && !matches!(t.edge, Edge::Event)
            {
                let st = pr.dsteps.join(", ");
                let _ = writeln!(
                    s,
                    "if let Some(sp) = [{st}].into_iter().collect::<Option<Vec<Step>>>() {{ terms.push(term_member({c}, {edge}, &dynv::ToVal::to_val(&{}), sp)); }}",
                    pr.root
                );
                return Ok(s);
            }
            if !matches!(t.edge, Edge::Change | Edge::Event)
                || pr.lsb.is_some()
                || !pr.dsteps.is_empty()
            {
                return unsup("edge or part select on a non-bit variable");
            }
            let ctor = if matches!(t.edge, Edge::Event) {
                "term_event"
            } else {
                "term_val"
            };
            let _ = writeln!(
                s,
                "terms.push({ctor}({c}, dynv::ToVal::to_val(&{})));",
                pr.root
            );
            return Ok(s);
        }
        match &pr.lsb {
            None => {
                // a two-state native field of at most 128 bits: the plain `u128` term, no `BitVec`
                // built (or cloned) at every re-arm of the thread
                if let Some(v) = native_term_value(&pr.root) {
                    let _ = writeln!(s, "terms.push(term_nu({c}, {edge}, {v} as u128));");
                } else if let Some((w, p)) = packed_q_root(&pr.root) {
                    let _ = writeln!(s, "terms.push(term_q({c}, {edge}, {w}, {p}));");
                } else {
                    let _ = writeln!(s, "terms.push(term_cell({c}, {edge}, &{}));", pr.root);
                }
            }
            Some(l) => {
                let _ = writeln!(
                    s,
                    "if let Some(lb) = {l} {{ terms.push(term_bits({c}, {edge}, &{}, lb, {})); }}",
                    pr.root, pr.width
                );
            }
        }
        Ok(s)
    }

    // ---------------------------------------------------------------------------------
    // Ops
    // ---------------------------------------------------------------------------------

    /// `v = rhs` where `rhs` is a `BitVec` expression (or the value's own Rust type).
    fn assign(&mut self, v: ValueId, rhs: &str) {
        let n = self.fld(v);
        if self.tv(v).is_some() {
            let _ = writeln!(self.out, "{n} = {};", self.int_of(v, rhs));
        } else if let Some((w, _)) = self.tq(v) {
            let _ = writeln!(
                self.out,
                "{n} = {}::from_bv(&{rhs});",
                crate::fast::quad::qpath(w)
            );
        } else {
            let _ = writeln!(self.out, "{n} = {rhs};");
        }
    }

    /// Integer expression of the `BitVec` expression `rhs` for the integer value `v`.
    fn int_of(&self, v: ValueId, rhs: &str) -> String {
        let (w, _) = self.tv(v).unwrap_or((1, false));
        format!("(ub(&{rhs}) as {})", crate::fast::ty(w))
    }

    /// `v = e` where `e` is an expression of the integer type of `v`.
    fn assign_t(&mut self, v: ValueId, e: &str) {
        let n = self.fld(v);
        let _ = writeln!(self.out, "{n} = {e};");
    }

    fn fmt_args(&self, vals: &[ValueId]) -> Res<String> {
        let mut parts = Vec::new();
        for v in vals {
            let n = self.vn(*v);
            let signed = self.vinfo(*v).signed;
            parts.push(match self.rtv(self.body.values[*v].ty)? {
                Rt::Bits { .. } => {
                    let packed = matches!(
                        self.types().get(self.body.values[*v].ty),
                        carc_ir::Type::Bits {
                            view: Some(carc_ir::PackedView::Struct(_)),
                            ..
                        }
                    );
                    match pattern_shape(
                        self.types(),
                        self.body.values[*v].ty,
                        self.cx.d.lrm_pattern,
                    )
                    .filter(|_| packed && self.cx.d.lrm_pattern)
                    {
                        Some(sh) => format!(
                            "FmtArg {{ value: FmtVal::PBits(&{n}, {sh:?}), signed: {signed} }}"
                        ),
                        None => format!("FmtArg {{ value: FmtVal::Bits(&{n}), signed: {signed} }}"),
                    }
                }
                Rt::Real => format!("FmtArg {{ value: FmtVal::Real({n}), signed: false }}"),
                Rt::Str => format!("FmtArg {{ value: FmtVal::Str(&{n}), signed: false }}"),
                Rt::Dyn => match pattern_shape(
                    self.types(),
                    self.body.values[*v].ty,
                    self.cx.d.lrm_pattern,
                ) {
                    Some(sh) => {
                        format!("FmtArg {{ value: FmtVal::Pat(&{n}, {sh:?}), signed: false }}")
                    }
                    None => "FmtArg { value: FmtVal::Complex, signed: false }".to_string(),
                },
                Rt::Void => return unsup("format argument without a value"),
            });
        }
        Ok(format!("[{}]", parts.join(", ")))
    }

    /// The bytes of a string-or-integral argument as an owned `Vec<u8>` expression.
    fn str_bytes(&self, a: ValueId) -> Res<String> {
        let n = self.vn(a);
        match self.rtv(self.body.values[a].ty)? {
            Rt::Str => Ok(format!("{n}.clone()")),
            Rt::Bits { .. } => Ok(format!(
                "carcilator_rt::native::strops::bits_to_string(&{n})"
            )),
            _ => unsup("string argument of a non-string value"),
        }
    }

    fn val_args(args: &[Arg]) -> Res<Vec<ValueId>> {
        args.iter()
            .map(|a| match a {
                Arg::Val(v) => Ok(*v),
                Arg::Place(_) => unsup("place argument of a system task"),
            })
            .collect()
    }

    /// `$strobe` / `$monitor`: a closure run in the Postponed region that re-evaluates the
    /// argument expressions against the end-of-time-step state. As `carc-interp`'s `refresh`, it
    /// re-runs the pure ops of the call's block that the arguments depend on; everything else
    /// (earlier blocks, call results, reads of locals) keeps the value it had at the call.
    /// Deviation: the interpreter shares a process's locals with the snapshot, so a local
    /// modified after the call is seen at its end-of-step value there; here it is the value at
    /// the call (a variable is read fresh).
    fn emit_postponed_display(
        &mut self,
        vid: ValueId,
        kind: carc_ir::DisplayKind,
        fmt: &str,
        fdx: &str,
        rest: &[ValueId],
    ) -> Res<()> {
        if !matches!(self.mode, Mode::Process) {
            return unsup("$strobe/$monitor in a function");
        }
        let body = self.body;
        let Some(blk) = body.blocks.iter().find(|b| b.ops.contains(&vid)) else {
            return unsup("$strobe/$monitor outside a block");
        };
        let pos = blk.ops.iter().position(|v| *v == vid).unwrap_or(0);
        let prefix = &blk.ops[..pos];
        let recomputable = |vd: &ValueDef| match &vd.op {
            Op::Read(p) => !matches!(p.root(), Some(Place::Local(_)) | None),
            Op::SysCall(SysFn::Time | SysFn::STime | SysFn::RealTime, _) => true,
            Op::Write { .. }
            | Op::Call { .. }
            | Op::SysCall(..)
            | Op::Agg { .. }
            | Op::New { .. }
            | Op::Dpi(..)
            | Op::DpiCall { .. }
            | Op::Trigger(_)
            | Op::NbTrigger(_)
            | Op::Disable(_)
            | Op::ScopeLeave(_)
            | Op::Triggered(_) => false,
            _ => true,
        };
        // The dependency closure of the arguments inside the block prefix.
        let mut need: BTreeSet<usize> = BTreeSet::new();
        let mut work: Vec<ValueId> = rest.to_vec();
        let mut caps: BTreeSet<usize> = BTreeSet::new();
        while let Some(v) = work.pop() {
            if need.contains(&v.index()) || caps.contains(&v.index()) {
                continue;
            }
            if prefix.contains(&v) && recomputable(&body.values[v]) {
                need.insert(v.index());
                body.values[v].op.operands(&mut |o| work.push(o));
            } else {
                caps.insert(v.index());
            }
        }
        // `$time` & co. among the arguments are re-read for each line but never trigger it (21.2.3)
        let uses_time = rest.iter().any(|v| {
            matches!(
                body.values[*v].op,
                Op::SysCall(SysFn::Time | SysFn::STime | SysFn::RealTime, _)
            )
        });
        let slots = self.slots()?;
        let slot_of = |i: usize| {
            let n = format!("v{i}");
            slots.iter().find(|(name, ..)| *name == n).cloned()
        };
        let mut pre = String::new();
        let mut decls = String::new();
        for i in &caps {
            if slot_of(*i).is_none() {
                return unsup("$strobe/$monitor argument without a value slot");
            }
            let o = self.fld(ValueId::new(*i));
            let _ = writeln!(pre, "let v{i} = {o}.clone();");
        }
        for i in &need {
            let Some((n, t, init)) = slot_of(*i) else {
                return unsup("$strobe/$monitor argument without a value slot");
            };
            let _ = writeln!(decls, "let mut {n}: {t} = {init};");
        }
        // The re-evaluation, emitted as a body of its own (values are plain locals).
        let saved_out = std::mem::take(&mut self.out);
        let saved_frame = self.frame.take();
        let mut res = Ok(());
        for v in prefix {
            if need.contains(&v.index()) {
                let vd = &body.values[*v];
                res = self.emit_op(*v, vd);
                if res.is_err() {
                    break;
                }
            }
        }
        let ops = std::mem::replace(&mut self.out, saved_out);
        let a = if res.is_ok() {
            self.fmt_args(rest)
        } else {
            Ok(String::new())
        };
        self.frame = saved_frame;
        res?;
        let a = a?;
        let unit = self.unit();
        let scope = rust_str(&self.cx.scope);
        let render = format!(
            "render(&k.ctx, {}, &{a}, {unit}, \"\", {scope})",
            rust_str(fmt)
        );
        let _ = write!(self.out, "{{ let fdv: Option<u64> = {fdx};\n{pre}");
        if kind == carc_ir::DisplayKind::Strobe {
            let _ = writeln!(
                self.out,
                "k.strobe(Box::new(move |w, k| {{ {decls}'run: loop {{ {ops} let mut s = {render}; s.push(b'\\n'); k.emit(fdv, &s); break 'run; }} }})); }}"
            );
        } else {
            let _ = writeln!(
                self.out,
                "k.monitor(Box::new(move |w, k| -> Vec<u8> {{ {decls}'run: loop {{ {ops} return {render}; }} return Vec::new(); }}), fdv, {uses_time}); }}"
            );
        }
        Ok(())
    }

    /// Emit `vid` as an integer computation when it and its operands are integer values. `false`:
    /// not handled, the `BitVec` path emits it.
    fn emit_typed(&mut self, vid: ValueId, vd: &ValueDef) -> Res<bool> {
        use crate::fast::{bin_expr, conv, lit, mask_u128, masked, sx, ty as tyn, un_expr};
        if self.emit_typed_q(vid, vd)? {
            return Ok(true);
        }
        let Some((w, _)) = self.tv(vid) else {
            return Ok(false);
        };
        let e = match &vd.op {
            Op::Const(Const::Bits(b)) => {
                let unk = crate::fast::const_u128(&b.unknown);
                let val = crate::fast::const_u128(&b.value) & !unk;
                lit(mask_u128(val, w), w)
            }
            Op::Read(p) => match self.read_typed(p, w)? {
                Some(e) => e,
                None => return Ok(false),
            },
            Op::Un(op, a) => {
                let Some((wa, _)) = self.tv(*a) else {
                    return Ok(false);
                };
                un_expr(*op, &self.fld(*a), wa, w)
            }
            Op::Bin(op, a, b) => {
                let (Some((wa, sa)), Some((wb, sb))) = (self.tv(*a), self.tv(*b)) else {
                    return Ok(false);
                };
                match bin_expr(*op, &self.fld(*a), wa, sa, &self.fld(*b), wb, sb, w) {
                    Ok(e) => e,
                    Err(_) => return Ok(false),
                }
            }
            Op::Concat(vs) => {
                let mut ws = Vec::new();
                for v in vs {
                    let Some((x, _)) = self.tv(*v) else {
                        return Ok(false);
                    };
                    ws.push(x);
                }
                let tot: u32 = ws.iter().sum();
                if tot == 0 || tot > 128 {
                    return Ok(false);
                }
                let mut sh = tot;
                let mut parts = Vec::new();
                for (v, x) in vs.iter().zip(&ws) {
                    sh -= x;
                    parts.push(format!("(({} as {}) << {sh})", self.fld(*v), tyn(tot)));
                }
                conv(&format!("({})", parts.join(" | ")), tot, w)
            }
            Op::Replicate(a, n) => {
                let Some((wa, _)) = self.tv(*a) else {
                    return Ok(false);
                };
                let tot = wa * *n;
                if tot == 0 || tot > 128 {
                    return Ok(false);
                }
                conv(&crate::fast::rep_expr(&self.fld(*a), wa, *n), tot, w)
            }
            Op::Extract { value, lsb, width } => {
                let (Some((wv, _)), Some(_)) = (self.tv(*value), self.tv(*lsb)) else {
                    return Ok(false);
                };
                let sel = Self::sel_typed(&self.fld(*value), wv, &self.idx_expr(*lsb), *width);
                conv(&sel, *width, w)
            }
            Op::ZExt(a) | Op::Trunc(a) | Op::Cast(a) => {
                let Some((wa, _)) = self.tv(*a) else {
                    return Ok(false);
                };
                conv(&self.fld(*a), wa, w)
            }
            Op::SExt(a) => {
                let Some((wa, _)) = self.tv(*a) else {
                    return Ok(false);
                };
                if w <= wa {
                    conv(&self.fld(*a), wa, w)
                } else {
                    masked(&format!("({} as {})", sx(&self.fld(*a), wa, w), tyn(w)), w)
                }
            }
            Op::Mux(c, a, b) => {
                let (Some(_), Some((wa, _)), Some((wb, _))) =
                    (self.tv(*c), self.tv(*a), self.tv(*b))
                else {
                    return Ok(false);
                };
                format!(
                    "(if {} != 0 {{ {} }} else {{ {} }})",
                    self.fld(*c),
                    conv(&self.fld(*a), wa, w),
                    conv(&self.fld(*b), wb, w)
                )
            }
            _ => return Ok(false),
        };
        self.assign_t(vid, &e);
        Ok(true)
    }

    /// Bits `[idx +: width]` of the `wv`-bit integer `base` (`idx` an `Option<i64>` expression);
    /// bits outside read 0.
    fn sel_typed(base: &str, wv: u32, idx: &str, width: u32) -> String {
        let t = crate::fast::ty(width);
        if let Some(l) = idx
            .strip_prefix("Some(")
            .and_then(|r| r.strip_suffix("i64)"))
            .and_then(|r| r.parse::<i64>().ok())
        {
            if l >= 0 && (l as u64) + u64::from(width) <= u64::from(wv) {
                if l == 0 && width == wv {
                    return base.to_string();
                }
                let sh = if l == 0 {
                    base.to_string()
                } else {
                    format!("(({base}) >> {l})")
                };
                return crate::fast::conv(&sh, wv, width);
            }
            if crate::fast::narrow_idx(wv, width) {
                return format!("(selb64({base} as u64, {wv}, {l}, {width}) as {t})");
            }
            return format!("(selb({base} as u128, {wv}, {l}, {width}) as {t})");
        }
        if idx == "None" {
            return format!("0{t}");
        }
        if crate::fast::narrow_idx(wv, width) {
            return format!(
                "(match {idx} {{ Some(lb) => selb64({base} as u64, {wv}, lb, {width}) as {t}, None => 0 }})"
            );
        }
        format!(
            "(match {idx} {{ Some(lb) => selb({base} as u128, {wv}, lb, {width}) as {t}, None => 0 }})"
        )
    }

    /// An integer read of a place of type width `w`: only a whole or bit-selected native
    /// variable, otherwise `None` (the `BitVec` read is converted).
    fn read_typed(&mut self, p: &Place, w: u32) -> Res<Option<String>> {
        if let Some((i, lw)) = self.scalar_of(p) {
            return Ok(Some(crate::fast::conv(&format!("l{i}"), lw, w)));
        }
        let pr = self.resolve(p)?;
        let Some((i, vw)) = pr.native else {
            return Ok(None);
        };
        // a two-plane field is read as a `BitVec` (`bvq`), not as an integer
        if self.nq(i).is_some() {
            return Ok(None);
        }
        // a wide native field is read as a `BitVec` (`bvw`), not as an integer
        if vw > 128 {
            return Ok(None);
        }
        if pr.val
            || (!pr.elems.is_empty() && !pr.narr)
            || !pr.dsteps.is_empty()
            || !pr.pre.is_empty()
        {
            return Ok(None);
        }
        if pr.narr {
            if pr.elems.len() != 1 {
                return unsup(format!("NATARR:{i}"));
            }
            let l = format!("p{}", self.next_label());
            let lines = pr.resolve_lines(&l);
            let lines = lines.replace(&format!("break '{l} }}"), &format!("break '{l} 0 }}"));
            let base = format!("w.sd.v{i}[e0]");
            let e = match &pr.lsb {
                None => crate::fast::conv(&base, vw, w),
                Some(lsb) => {
                    let sel = Self::sel_typed(&base, vw, lsb, pr.width);
                    crate::fast::conv(&sel, pr.width, w)
                }
            };
            return Ok(Some(format!("'{l}: {{ {lines} {e} }}")));
        }
        let base = format!("w.sd.v{i}");
        let e = match &pr.lsb {
            None => crate::fast::conv(&base, vw, w),
            Some(l) => {
                let sel = Self::sel_typed(&base, vw, l, pr.width);
                crate::fast::conv(&sel, pr.width, w)
            }
        };
        Ok(Some(e))
    }

    fn emit_op(&mut self, vid: ValueId, vd: &ValueDef) -> Res<()> {
        if self.emit_typed(vid, vd)? {
            return Ok(());
        }
        let ty = vd.ty;
        match &vd.op {
            Op::Read(p) => {
                let e = self.read_expr(p, ty)?;
                // a whole split wide four-state variable that only selects of this block use: a window on its planes
                if self.qlazy_reads().0.contains(&vid)
                    && self.tv(vid).is_none()
                    && self.tq(vid).is_none()
                    && let Some(bare) = e.strip_suffix(".clone()")
                    && let Some(inner) = bare
                        .strip_prefix("carcilator_rt::native::quad::bvq_wide(")
                        .and_then(|b| b.strip_suffix(')'))
                    && let Some((qw, place)) = inner.split_once(", &w.sd.v")
                    && let Ok(qw) = qw.parse::<u32>()
                    && let Ok(var) = place.parse::<usize>()
                    && qw > crate::fast::MAX_QUAD
                    && crate::fast::qsplit_w(var) == Some(qw)
                {
                    self.qwin.insert(
                        vid,
                        QWin {
                            var,
                            qw,
                            base: "Some(0i64)".to_string(),
                            win: qw,
                            mat: bare.to_string(),
                        },
                    );
                    return Ok(());
                }
                // an integer-typed read (`tv`) is the operand of a typed extract (`(v2 >> 1) & 1`)
                // that names its local: the read has to assign it
                if self.lazy_reads().contains(&vid)
                    && self.tv(vid).is_none()
                    && let Some(bare) = e.strip_suffix(".clone()")
                    && bare.starts_with("w.")
                {
                    self.lazy_expr.insert(vid, bare.to_string());
                } else if self.lazy_reads().contains(&vid)
                    && self.tv(vid).is_none()
                    && std::env::var_os("CARC_NO_LAZY_WIDE").is_none()
                    && let Some(inner) = e
                        .strip_suffix(".clone()")
                        .and_then(|b| b.strip_prefix("bvw("))
                        .and_then(|b| b.strip_suffix(')'))
                    && let Some((wd, place)) = inner.split_once(", &")
                    && let Ok(wd) = wd.parse::<u32>()
                    && place.starts_with("w.")
                {
                    self.lazy_wide.insert(vid, (wd, place.to_string()));
                } else {
                    self.assign(vid, &e);
                }
            }
            Op::Write { place, value, kind } => self.emit_write(place, *value, *kind)?,
            Op::Const(c) => {
                let e = match (c, self.rtv(ty)?) {
                    (Const::Bits(b), Rt::Bits { w, four, .. }) => {
                        let k = self
                            .cx
                            .konst(format!("ops::fit({}, {w}, {four})", bits_expr(b)));
                        format!("w.k[{k}].clone()")
                    }
                    (Const::Real(r), Rt::Real) => format!("f64::from_bits({:#x}u64)", r.to_bits()),
                    (Const::Str(t), Rt::Str) => format!("{t:?}.as_bytes().to_vec()"),
                    (c, Rt::Dyn) => const_val(c),
                    (c, r) => return unsup(format!("constant {c:?} of type {r:?}")),
                };
                self.assign(vid, &e);
            }
            Op::Un(op, a) => {
                let Rt::Bits { w, four, .. } = self.rtv(ty)? else {
                    return unsup("unary op on a non-bit result");
                };
                let e = format!("ops::un(Uop::{op:?}, &{}, {w}, {four})", self.vn(*a));
                self.assign(vid, &e);
            }
            Op::Bin(op, a, b) => {
                let Rt::Bits { w, four, .. } = self.rtv(ty)? else {
                    return unsup("binary op on a non-bit result");
                };
                let (ia, ib) = (self.vinfo(*a), self.vinfo(*b));
                let e = format!(
                    "ops::bin(Bop::{op:?}, &{}, {}, &{}, {}, {w}, {four})",
                    self.vn(*a),
                    ia.signed,
                    self.vn(*b),
                    ib.signed
                );
                self.assign(vid, &e);
            }
            Op::Inside(v, items) => {
                let info = self.vinfo(*v);
                let mut parts = Vec::new();
                for it in items {
                    parts.push(match it {
                        InsideItem::Value(y) => format!("InsideItem::Value(&{})", self.vn(*y)),
                        InsideItem::Range(lo, hi) => format!(
                            "InsideItem::Range(&{}, &{}, {})",
                            self.vn(*lo),
                            self.vn(*hi),
                            info.signed && self.vinfo(*lo).signed
                        ),
                    });
                }
                let e = format!("ops::inside(&{}, &[{}])", self.vn(*v), parts.join(", "));
                self.assign(vid, &e);
            }
            Op::Concat(vs) => {
                let Rt::Bits { w, four, .. } = self.rtv(ty)? else {
                    return unsup("concat of a non-bit result");
                };
                let parts: Vec<String> = vs.iter().map(|v| format!("&{}", self.vn(*v))).collect();
                let e = format!("ops::concat(&[{}], {w}, {four})", parts.join(", "));
                self.assign(vid, &e);
            }
            Op::Replicate(a, n) => {
                let Rt::Bits { w, four, .. } = self.rtv(ty)? else {
                    return unsup("replicate of a non-bit result");
                };
                let e = format!("ops::replicate(&{}, {n}, {w}, {four})", self.vn(*a));
                self.assign(vid, &e);
            }
            Op::Extract { value, lsb, width } => {
                let Rt::Bits { w, four, .. } = self.rtv(ty)? else {
                    return unsup("extract of a non-bit result");
                };
                if let Some(qwn) = self.qwin.get(value).cloned() {
                    let lo = self.idx_expr(*lsb);
                    let mat = format!("ops::extract(&{}, {lo}, {width}, {w}, {four})", qwn.mat);
                    if self.qlazy_reads().1.contains(&vid) {
                        // only selected from in turn: a window on the same variable, nothing is built
                        let konst = lo
                            .strip_prefix("Some(")
                            .and_then(|o| o.strip_suffix("i64)"))
                            .and_then(|o| o.parse::<i64>().ok());
                        let base = match (
                            konst,
                            qwn.base
                                .strip_prefix("Some(")
                                .and_then(|b| b.strip_suffix("i64)"))
                                .and_then(|b| b.parse::<i64>().ok()),
                        ) {
                            (Some(a), Some(b))
                                if a >= 0 && a + i64::from(*width) <= i64::from(qwn.win) =>
                            {
                                format!("Some({}i64)", b + a)
                            }
                            _ => format!(
                                "match ({}, {lo}) {{ (Some(b), Some(l)) if l >= 0 && l + {width}i64 <= {}i64 => Some(b + l), _ => None }}",
                                qwn.base, qwn.win
                            ),
                        };
                        self.qwin.insert(
                            vid,
                            QWin {
                                base,
                                win: *width,
                                mat,
                                ..qwn
                            },
                        );
                        return Ok(());
                    }
                    let QWin {
                        var, qw, base, win, ..
                    } = &qwn;
                    let fast = format!(
                        "ops::fit(carcilator_rt::native::quad::qsel_wide_pl(&w.sd.qv{var}, &w.sd.qx{var}, {qw}, b + l, {width}), {w}, {four})"
                    );
                    let e = format!(
                        "{{ let lo = {lo}; match ({base}, lo) {{ (Some(b), Some(l)) if l >= 0 && l + {width}i64 <= {win}i64 => {fast}, _ => {mat} }} }}"
                    );
                    self.assign(vid, &e);
                    return Ok(());
                }
                // a window on a lazy wide read (`kv.e[slot].data[dw]` selects twice from the field)
                let window = self
                    .lazy_wide
                    .get(value)
                    .map(|(wd, p)| LazyWin {
                        wd: *wd,
                        place: p.clone(),
                        base: "Some(0i64)".to_string(),
                        win: *wd,
                        mat: format!("bvw({wd}, &{p})"),
                    })
                    .or_else(|| self.lazy_win.get(value).cloned());
                if let Some(ws) = window {
                    let lo = self.idx_expr(*lsb);
                    if self.lazy_reads().contains(&vid) {
                        // this select is only selected from: a window, nothing is built
                        let konst = lo
                            .strip_prefix("Some(")
                            .and_then(|o| o.strip_suffix("i64)"))
                            .and_then(|o| o.parse::<i64>().ok());
                        let base = match (
                            konst,
                            ws.base
                                .strip_prefix("Some(")
                                .and_then(|b| b.strip_suffix("i64)"))
                                .and_then(|b| b.parse::<i64>().ok()),
                        ) {
                            (Some(a), Some(b))
                                if a >= 0 && a + i64::from(*width) <= i64::from(ws.win) =>
                            {
                                format!("Some({}i64)", b + a)
                            }
                            _ => format!(
                                "match ({}, {lo}) {{ (Some(b), Some(l)) if l >= 0 && l + {width}i64 <= {}i64 => Some(b + l), _ => None }}",
                                ws.base, ws.win
                            ),
                        };
                        let mat = format!("ops::extract(&{}, {lo}, {width}, {w}, {four})", ws.mat);
                        self.lazy_win.insert(
                            vid,
                            LazyWin {
                                wd: ws.wd,
                                place: ws.place,
                                base,
                                win: *width,
                                mat,
                            },
                        );
                        return Ok(());
                    }
                    if self.lazy_win.contains_key(value) {
                        let LazyWin {
                            wd,
                            place,
                            base,
                            win,
                            mat,
                            ..
                        } = &ws;
                        let typed = self
                            .tv(vid)
                            .filter(|(tw, _)| *tw == *width && *width <= 128);
                        if let Some((tw, _)) = typed {
                            // an integer result: the words are read straight into it
                            let t = crate::fast::ty(tw);
                            let e = format!(
                                "{{ let lo = {lo}; match ({base}, lo) {{ (Some(b), Some(l)) if l >= 0 && l + {width}i64 <= {win}i64 => w_get(&{place}, {wd}, b + l, {width}) as {t}, _ => ub(&ops::extract(&{mat}, lo, {width}, {w}, {four})) as {t} }} }}"
                            );
                            self.assign_t(vid, &e);
                            return Ok(());
                        }
                        let fast = if *width > 128 {
                            format!(
                                "ops::extract_words(&{place}, {wd}, Some(b + l), {width}, {w}, {four})"
                            )
                        } else {
                            format!(
                                "ops::fit(bv({width}, w_get(&{place}, {wd}, b + l, {width})), {w}, {four})"
                            )
                        };
                        let e = format!(
                            "{{ let lo = {lo}; match ({base}, lo) {{ (Some(b), Some(l)) if l >= 0 && l + {width}i64 <= {win}i64 => {fast}, _ => ops::extract(&{mat}, lo, {width}, {w}, {four}) }} }}"
                        );
                        self.assign(vid, &e);
                        return Ok(());
                    }
                }
                if let Some((wd, place)) = self.lazy_wide.get(value).cloned()
                    && *width > 128
                {
                    let e = format!(
                        "ops::extract_words(&{place}, {wd}, {}, {width}, {w}, {four})",
                        self.idx_expr(*lsb)
                    );
                    self.assign(vid, &e);
                    return Ok(());
                } else if let Some((wd, place)) = self.lazy_wide.get(value).cloned()
                    && *width <= 128
                {
                    let idx = self.idx_expr(*lsb);
                    if let Some((tw, _)) = self.tv(vid).filter(|(tw, _)| *tw == *width) {
                        let t = crate::fast::ty(tw);
                        let e = format!(
                            "{{ let lo = {idx}; match lo {{ Some(l) if l >= 0 && l + {width}i64 <= {wd}i64 => w_get(&{place}, {wd}, l, {width}) as {t}, _ => ub(&ops::extract(&bvw({wd}, &{place}), lo, {width}, {w}, {four})) as {t} }} }}"
                        );
                        self.assign_t(vid, &e);
                        return Ok(());
                    }
                    let e = format!(
                        "{{ let lo = {idx}; match lo {{ Some(l) if l >= 0 && l + {width}i64 <= {wd}i64 => ops::fit(bv({width}, w_get(&{place}, {wd}, l, {width})), {w}, {four}), _ => ops::extract(&bvw({wd}, &{place}), lo, {width}, {w}, {four}) }} }}"
                    );
                    self.assign(vid, &e);
                    return Ok(());
                }
                let src = match (self.lazy_expr.get(value), self.lazy_wide.get(value)) {
                    (Some(e), _) => e.clone(),
                    // a select wider than 128 bits: build the `BitVec` of the field here
                    (None, Some((wd, place))) => format!("bvw({wd}, &{place})"),
                    (None, None) => self.vn(*value),
                };
                let e = format!(
                    "ops::extract(&{src}, {}, {width}, {w}, {four})",
                    self.idx_expr(*lsb)
                );
                self.assign(vid, &e);
            }
            Op::ZExt(a) | Op::Trunc(a) | Op::Cast(a) => {
                let Rt::Bits { w, four, .. } = self.rtv(ty)? else {
                    return unsup("cast to a non-bit type");
                };
                let e = format!("ops::fit({}.clone(), {w}, {four})", self.vn(*a));
                self.assign(vid, &e);
            }
            Op::SExt(a) => {
                let Rt::Bits { w, four, .. } = self.rtv(ty)? else {
                    return unsup("sext to a non-bit type");
                };
                let e = format!("ops::sext(&{}, {w}, {four})", self.vn(*a));
                self.assign(vid, &e);
            }
            Op::Mux(c, a, b) => {
                let e = match self.rtv(ty)? {
                    Rt::Bits { w, four, .. } => format!(
                        "ops::mux(&{}, &{}, &{}, {w}, {four})",
                        self.vn(*c),
                        self.vn(*a),
                        self.vn(*b)
                    ),
                    Rt::Real => format!(
                        "if {}.truth() == Bit::Zero {{ {} }} else {{ {} }}",
                        self.vn(*c),
                        self.vn(*b),
                        self.vn(*a)
                    ),
                    Rt::Dyn => format!(
                        "dynv::mux(&{}, &{}, &{})",
                        self.vn(*c),
                        self.vn(*a),
                        self.vn(*b)
                    ),
                    Rt::Str => format!(
                        "if {}.truth() == Bit::Zero {{ {}.clone() }} else {{ {}.clone() }}",
                        self.vn(*c),
                        self.vn(*b),
                        self.vn(*a)
                    ),
                    Rt::Void => return unsup("mux of void"),
                };
                self.assign(vid, &e);
            }
            Op::RealBin(op, a, b) => {
                let (x, y) = (self.vn(*a), self.vn(*b));
                let e = if op.is_predicate() {
                    format!("ops::real_cmp(Rbop::{op:?}, {x}, {y})")
                } else {
                    let _ = RealBinOp::Add;
                    format!("ops::real_bin(Rbop::{op:?}, {x}, {y})")
                };
                self.assign(vid, &e);
            }
            Op::RealUn(op, a) => {
                let x = self.vn(*a);
                use RealUnOp::*;
                let e = match op {
                    Neg => format!("-{x}"),
                    LogNot => format!("ops::flag({x} == 0.0)"),
                    Sqrt => format!("{x}.sqrt()"),
                    Exp => format!("{x}.exp()"),
                    Ln => format!("{x}.ln()"),
                    Log10 => format!("{x}.log10()"),
                    Floor => format!("{x}.floor()"),
                    Ceil => format!("{x}.ceil()"),
                    Sin => format!("{x}.sin()"),
                    Cos => format!("{x}.cos()"),
                    Tan => format!("{x}.tan()"),
                    Asin => format!("{x}.asin()"),
                    Acos => format!("{x}.acos()"),
                    Atan => format!("{x}.atan()"),
                    Sinh => format!("{x}.sinh()"),
                    Cosh => format!("{x}.cosh()"),
                    Tanh => format!("{x}.tanh()"),
                    Asinh => format!("{x}.asinh()"),
                    Acosh => format!("{x}.acosh()"),
                    Atanh => format!("{x}.atanh()"),
                    ToShort => format!("(({x}) as f32 as f64)"),
                };
                self.assign(vid, &e);
            }
            Op::IntToReal(a) => {
                let e = format!(
                    "ops::int_to_real(&{}, {})",
                    self.vn(*a),
                    self.vinfo(*a).signed
                );
                self.assign(vid, &e);
            }
            Op::RealToInt(a) => {
                let Rt::Bits { w, four, .. } = self.rtv(ty)? else {
                    return unsup("real-to-int to a non-bit type");
                };
                let e = format!("ops::real_to_int({}, {w}, {four})", self.vn(*a));
                self.assign(vid, &e);
            }
            Op::BitsToReal(a) => {
                let e = format!("ops::bits_to_real(&{})", self.vn(*a));
                self.assign(vid, &e);
            }
            Op::RealToBits(a) => {
                let e = format!("ops::real_to_bits({})", self.vn(*a));
                self.assign(vid, &e);
            }
            Op::BitsToShort(a) => {
                let e = format!("ops::bits_to_short(&{})", self.vn(*a));
                self.assign(vid, &e);
            }
            Op::ShortToBits(a) => {
                let e = format!("ops::short_to_bits({})", self.vn(*a));
                self.assign(vid, &e);
            }
            Op::SysCall(f, args) => self.emit_sys(vid, vd, f, args)?,
            Op::Call { callee, args } => self.emit_call(vid, vd, callee, args)?,
            Op::DpiCall { import, args } => self.emit_dpi(vid, vd, import.index(), args)?,
            Op::Build(items) => {
                let Some(ety) = elem_of(self.types(), ty) else {
                    return unsup("queue literal of a non-queue type");
                };
                let mut parts = Vec::new();
                for (v, spread) in items {
                    parts.push(format!("({}, {spread})", self.val_of(*v)?));
                }
                let ce = self.coerce_to_val(ety, "v".into());
                let arr = format!(
                    "Value::Array(dynv::build(vec![{}]).into_iter().map(|v| {ce}).collect())",
                    parts.join(", ")
                );
                let e = self.coerce_to(ty, arr);
                self.assign(vid, &e);
            }
            Op::New { ty: nty, args } => match self.types().get(*nty) {
                Type::Class(c) => self.emit_new_object(vid, c.index(), args)?,
                Type::Dynamic { elem } => {
                    let n = args
                        .first()
                        .map_or("None".to_string(), |a| format!("Some(&{})", self.vn(*a)));
                    let src = match args.get(1) {
                        Some(a) => format!("Some(&{})", self.val_of(*a)?),
                        None => "None".to_string(),
                    };
                    let e = format!(
                        "dynv::new_dynamic({n}, {src}, {})",
                        dflt(self.types(), *elem, crate::ty::x_init())
                    );
                    self.assign(vid, &e);
                }
                other => return unsup(format!("`new` of {other:?}")),
            },
            Op::HandleEq { a, b, ne } => {
                let e = format!(
                    "dynv::handle_eq(&{}, &{}, {ne})",
                    self.val_of(*a)?,
                    self.val_of(*b)?
                );
                self.assign(vid, &e);
            }
            Op::InstanceOf(a, c) => {
                let e = format!(
                    "dynv::instance_of(&{}, &{})",
                    self.val_of(*a)?,
                    self.subclasses(*c)
                );
                self.assign(vid, &e);
            }
            Op::DownCast(a, c) => {
                let e = format!(
                    "dynv::down_cast(&{}, &{})",
                    self.val_of(*a)?,
                    self.subclasses(*c)
                );
                self.assign(vid, &e);
            }
            Op::Disable(carc_ir::Target::ForkChildren) if self.asyn => {
                self.out.push_str("k.disable_children(tc.tid);\n");
            }
            Op::Disable(t @ (carc_ir::Target::Scope(_) | carc_ir::Target::Func(_)))
                if self.asyn =>
            {
                let scope = match t {
                    carc_ir::Target::Scope(sc) => format!("{sc}u32"),
                    carc_ir::Target::Func(f) => {
                        format!(
                            "(carcilator_rt::native::coro::FUNC_SCOPE | {}u32)",
                            f.index()
                        )
                    }
                    _ => unreachable!(),
                };
                let inst = self.cx.cur;
                // Threads forked from inside end, threads inside move to the exit; this thread
                // may be one of them (or may have ended itself).
                let _ = writeln!(
                    self.out,
                    "k.disable_scope(tc.tid, {scope}, {inst}u32); if !k.th[tc.tid as usize].alive {{ {} }}\n{}",
                    self.bail(),
                    self.unwind_check()
                );
            }
            Op::ScopeLeave(sc) if self.asyn => {
                let _ = writeln!(
                    self.out,
                    "k.scope_leave(tc.tid, {sc}u32, {}u32, fid);",
                    self.cx.cur
                );
            }
            Op::Trigger(p) | Op::NbTrigger(p) => {
                let pr = self.resolve(p)?;
                let Pty::T(pt) = pr.pty else {
                    return unsup("trigger of an untyped place");
                };
                let cur = self.read_expr(p, pt)?;
                let e = format!("dynv::trigger(&{cur}, k.ctx.time)");
                let kind = if matches!(vd.op, Op::Trigger(_)) {
                    WriteKind::Blocking
                } else {
                    WriteKind::NonBlocking { delay: None }
                };
                self.emit_store(p, &e, kind)?;
            }
            Op::Triggered(p) => {
                let pr = self.resolve(p)?;
                let Pty::T(pt) = pr.pty else {
                    return unsup("triggered of an untyped place");
                };
                let cur = self.read_expr(p, pt)?;
                let e = format!("dynv::triggered(&{cur}, k.ctx.time)");
                self.assign(vid, &e);
            }
            Op::Agg {
                op,
                target,
                args,
                with,
            } => self.emit_agg(vid, vd, *op, target, args, *with)?,
            Op::Str(sop, args) => {
                let e = self.str_expr(vd.ty, *sop, args)?;
                self.assign(vid, &e);
            }
            other => return unsup(format!("op {other:?}")),
        }
        Ok(())
    }

    /// A string operation (`carc-interp` `eval_str`; the helpers are `carcilator_rt::native::strops`).
    fn str_expr(&self, ty: carc_ir::TypeId, op: carc_ir::StrOp, args: &[ValueId]) -> Res<String> {
        use carc_ir::StrOp as S;
        const H: &str = "carcilator_rt::native::strops";
        let sarg = |i: usize| -> Res<String> {
            let a = *args.get(i).ok_or_else(|| {
                GenError::Unsupported("string operation with a missing argument".into())
            })?;
            let n = self.vn(a);
            match self.rtv(self.body.values[a].ty)? {
                Rt::Str => Ok(format!("{n}.clone()")),
                Rt::Bits { .. } => Ok(format!("{H}::bits_to_string(&{n})")),
                other => unsup(format!(
                    "string operation {op:?} on a non-string argument ({other:?} of {:?})",
                    self.body.values[a].ty
                )),
            }
        };
        let iarg = |i: usize| -> Res<String> {
            let a = *args.get(i).ok_or_else(|| {
                GenError::Unsupported("string operation with a missing argument".into())
            })?;
            let n = self.vn(a);
            Ok(match self.rtv(self.body.values[a].ty)? {
                Rt::Bits { .. } => format!("{n}.to_i64(true).unwrap_or(0)"),
                _ => "0i64".to_string(),
            })
        };
        let barg = |i: usize| -> String {
            args.get(i)
                .map_or_else(|| "BitVec::zero(1)".to_string(), |a| self.vn(*a))
        };
        let (w, four) = match self.rtv(ty)? {
            Rt::Bits { w, four, .. } => (w, four),
            _ => (32, false),
        };
        let num = |x: String| format!("ops::fit(BitVec::from_i64({}, {x}), {w}, {four})", w.max(1));
        let flag =
            |x: String| format!("ops::fit(BitVec::from_u64(1, u64::from({x})), {w}, {four})");
        Ok(match op {
            S::Len => num(format!("({}).len() as i64", sarg(0)?)),
            S::Concat => {
                let mut v = String::from("{ let mut r: Vec<u8> = Vec::new(); ");
                for i in 0..args.len() {
                    let _ = write!(v, "r.extend_from_slice(&{}); ", sarg(i)?);
                }
                v.push_str("r }");
                v
            }
            S::Replicate => format!("{H}::replicate(&{}, {})", sarg(0)?, iarg(1)?),
            S::Substr => format!("{H}::substr(&{}, {}, {})", sarg(0)?, iarg(1)?, iarg(2)?),
            S::Eq => flag(format!("{} == {}", sarg(0)?, sarg(1)?)),
            S::Ne => flag(format!("{} != {}", sarg(0)?, sarg(1)?)),
            S::Lt => flag(format!("{} < {}", sarg(0)?, sarg(1)?)),
            S::Le => flag(format!("{} <= {}", sarg(0)?, sarg(1)?)),
            S::Gt => flag(format!("{} > {}", sarg(0)?, sarg(1)?)),
            S::Ge => flag(format!("{} >= {}", sarg(0)?, sarg(1)?)),
            S::Compare => num(format!("{H}::str_diff(&{}, &{})", sarg(0)?, sarg(1)?)),
            S::ICompare => num(format!("{H}::icompare(&{}, &{})", sarg(0)?, sarg(1)?)),
            S::ToUpper => format!("{}.to_ascii_uppercase()", sarg(0)?),
            S::ToLower => format!("{}.to_ascii_lowercase()", sarg(0)?),
            S::Atoi => num(format!("{H}::atoi(&{}, 10)", sarg(0)?)),
            S::Atohex => num(format!("{H}::atoi(&{}, 16)", sarg(0)?)),
            S::Atooct => num(format!("{H}::atoi(&{}, 8)", sarg(0)?)),
            S::Atobin => num(format!("{H}::atoi(&{}, 2)", sarg(0)?)),
            S::AtoLrm(r) => num(format!("{H}::atoi_lrm(&{}, {r})", sarg(0)?)),
            S::Atoreal => format!("{H}::atoreal(&{})", sarg(0)?),
            S::Getc => num(format!("{H}::getc(&{}, {})", sarg(0)?, iarg(1)?)),
            S::Putc => format!("{H}::putc({}, {}, {})", sarg(0)?, iarg(1)?, iarg(2)?),
            S::Itoa => {
                let signed = self.vinfo(args[0]).signed;
                format!("{H}::itoa(&{}, {signed})", barg(0))
            }
            S::Hextoa => format!("{H}::radix_a(&{}, 4)", barg(0)),
            S::Octtoa => format!("{H}::radix_a(&{}, 3)", barg(0)),
            S::Bintoa => format!("{H}::radix_a(&{}, 1)", barg(0)),
            S::Realtoa => format!("{H}::realtoa({})", barg(0)),
            S::FromBits => format!("{H}::bits_to_string(&{})", barg(0)),
            S::ToBits => format!("{H}::to_bits(&{}, {w})", sarg(0)?),
        })
    }

    /// `[c0, c1, ..]`: the class ids that are `c` or derive from it.
    fn subclasses(&self, c: carc_ir::ClassId) -> String {
        let v: Vec<String> = self
            .cx
            .d
            .classes
            .iter_enumerated()
            .filter(|(k, _)| self.cx.d.class_derives(*k, c))
            .map(|(k, _)| k.index().to_string())
            .collect();
        format!("[{}]", v.join(", "))
    }

    /// Like [`Self::coerce_to`] for a `Value` expression `e`.
    fn coerce_to_val(&self, ty: carc_ir::TypeId, e: String) -> String {
        match self.types().bits_info(ty) {
            Some(i) => format!("dynv::fit_val({e}, {}, {})", i.width, i.four_state),
            None => self.coerce_to(ty, e),
        }
    }

    /// `Op::New` of a class: allocate, then run the nearest constructor (`new_object`).
    fn emit_new_object(&mut self, vid: ValueId, c: usize, args: &[ValueId]) -> Res<()> {
        if self.cx.hier.is_none() {
            return unsup("class object in a single-instance design");
        }
        let d = self.cx.d;
        let cid = carc_ir::ClassId::new(c);
        let fields: Vec<String> = d
            .class_fields(cid)
            .iter()
            .map(|(_, t)| dflt(&d.types, *t, crate::ty::x_init()))
            .collect();
        let n = self.vn(vid);
        let _ = writeln!(
            self.out,
            "{n} = dynv::new_object({c}, vec![{}]);",
            fields.join(", ")
        );
        let mut k = Some(cid);
        let mut found = None;
        while let Some(cc) = k {
            if let Some(f) = d.classes[cc].ctor {
                found = Some((cc, f));
                break;
            }
            k = d.classes[cc].base;
        }
        let Some((cc, f)) = found else {
            return if args.is_empty() {
                Ok(())
            } else {
                unsup("constructor arguments for a class without a constructor")
            };
        };
        let (_, fb, _) = self.owner_func(self.cx.cur, Own::Class(cc.index()), f.index())?;
        if fb.params.len() != args.len() + 1 {
            return unsup("constructor argument count mismatch");
        }
        let cargs: Vec<Arg> = args.iter().map(|a| Arg::Val(*a)).collect();
        // The constructor has no result: call it for its effects.
        self.call_one(
            vid,
            None,
            self.cx.cur,
            Own::Class(cc.index()),
            f.index(),
            Some(&n),
            &cargs,
        )?;
        self.after_call()
    }

    /// `AggOp::BoxElem` / `UnboxElem` (`carc-interp` `box_elem`, `unbox_elem`): a `ref` formal's
    /// reference to a queue, dynamic-array or associative-array element.
    fn emit_elem_box(
        &mut self,
        vid: ValueId,
        vd: &ValueDef,
        op: AggOp,
        target: &Place,
        args: &[ValueId],
    ) -> Res<()> {
        let pr = self.resolve(target)?;
        if !pr.val && !(op == AggOp::UnboxElem && pr.dsteps.is_empty()) {
            return unsup("a reference to an element of a container held natively");
        }
        let l = format!("p{}", self.next_label());
        let lines = pr.resolve_lines(&l);
        match op {
            AggOp::BoxElem => {
                let Type::Class(c) = self.types().get(vd.ty) else {
                    return unsup("element box of a non-class type");
                };
                let cls = c.index();
                let Type::Class(_) = self.types().get(vd.ty) else {
                    unreachable!()
                };
                let Pty::T(ety) = pr.pty else {
                    return unsup("element reference of an untyped place");
                };
                let d = dflt(self.types(), ety, true);
                let lines = lines.replace(
                    &format!("break '{l} }}"),
                    &format!("break '{l} dynv::new_box({cls}, {d}) }}"),
                );
                let code = format!(
                    "'{l}: {{ {lines} dynv::box_elem(&mut {}, {}, {cls}, {d}) }}",
                    pr.base(),
                    pr.steps()
                );
                self.assign(vid, &code);
            }
            _ => {
                let b = self.val_of(args[0])?;
                let _ = writeln!(
                    self.out,
                    "'{l}: {{ {lines} dynv::unbox_elem(&mut {}, {}, &{b}); }}",
                    pr.base(),
                    pr.steps()
                );
            }
        }
        Ok(())
    }

    /// `Op::Agg` without a `with` clause (`carc-interp` `exec_agg`, via the `dynv` helpers).
    fn emit_agg(
        &mut self,
        vid: ValueId,
        vd: &ValueDef,
        op: AggOp,
        target: &Place,
        args: &[ValueId],
        with: Option<carc_ir::BodyId>,
    ) -> Res<()> {
        if with.is_some() {
            return unsup("array method with clause");
        }
        if matches!(op, AggOp::BoxElem | AggOp::UnboxElem) {
            return self.emit_elem_box(vid, vd, op, target, args);
        }
        let types = self.types();
        let pr = self.resolve(target)?;
        let Pty::T(cty) = pr.pty else {
            return unsup("aggregate method on an untyped place");
        };
        let (ety, is_assoc, ckey, range) = match types.get(cty) {
            Type::Queue { elem, .. } | Type::Dynamic { elem } => (*elem, false, None, None),
            Type::Assoc { elem, key } => (*elem, true, *key, None),
            Type::Unpacked { elem, range } => (*elem, false, None, Some((range.left, range.right))),
            _ => return unsup("aggregate method on a non-array place"),
        };
        let key_signed = ckey
            .and_then(|k| types.bits_info(k))
            .is_some_and(|i| i.signed);
        let rrt = self.rtv(vd.ty)?;
        let unk = match rrt {
            Rt::Bits { w, four, .. } => format!("ops::unknown({w}, {four})"),
            Rt::Real => "0.0f64".into(),
            Rt::Str => "Vec::new()".into(),
            Rt::Dyn => dflt(types, vd.ty, true),
            Rt::Void => "()".into(),
        };
        let l = format!("p{}", self.next_label());
        let lines = pr.resolve_lines(&l);
        let lines = lines.replace(&format!("break '{l} }}"), &format!("break '{l} {unk} }}"));
        let get = if pr.val {
            format!(
                "match dynv::get_steps(&{}, {}) {{ Some(v) if !v.is_void() => v, _ => {} }}",
                pr.base(),
                pr.steps(),
                dflt(types, cty, true)
            )
        } else {
            format!("dynv::ToVal::to_val(&{})", pr.base())
        };
        let store = |this: &Self, e: &str| -> String {
            format!(
                "{{ let nv = {}; {} }}",
                this.coerce_to(cty, e.to_string()),
                this.store_core(&pr, "nv")
            )
        };
        let arg = |this: &Self, k: usize| -> Res<String> { this.val_of(args[k]) };
        let signed = |this: &Self, k: usize| this.vinfo(args[k]).signed;
        let key_arg = |this: &Self, k: usize| -> Res<String> {
            let v = this.val_of(args[k])?;
            Ok(
                match (
                    ckey.and_then(|c| types.bits_info(c)),
                    this.rtv(this.body.values[args[k]].ty)?,
                ) {
                    (Some(i), Rt::Bits { .. }) => {
                        format!("dynv::fit_val({v}, {}, {})", i.width, i.four_state)
                    }
                    _ => v,
                },
            )
        };
        let conv_bits = |e: String| -> Res<String> {
            match rrt {
                Rt::Bits { w, four, .. } => Ok(format!("ops::fit({e}, {w}, {four})")),
                _ => unsup("aggregate method result representation"),
            }
        };
        let mut body = String::new();
        let res: Option<String> = match op {
            AggOp::Size => Some(conv_bits("dynv::agg_size(&cur)".into())?),
            AggOp::PushBack | AggOp::PushFront => {
                let e = self.coerce_to_val(ety, arg(self, 0)?);
                let _ = write!(
                    body,
                    "let nc = dynv::agg_push(cur, {e}, {}); {}",
                    op == AggOp::PushBack,
                    store(self, "nc")
                );
                None
            }
            AggOp::PopBack | AggOp::PopFront => {
                let _ = write!(
                    body,
                    "let (chg, e) = dynv::agg_pop(cur, {}, {}); if let Some(nc) = chg {} ",
                    op == AggOp::PopBack,
                    dflt(types, ety, true),
                    store(self, "nc")
                );
                Some(Self::from_value(rrt, "e"))
            }
            AggOp::Insert => {
                let e = self.coerce_to_val(ety, arg(self, 1)?);
                let _ = write!(
                    body,
                    "if let Some(nc) = dynv::agg_insert(cur, &{}, {}, {e}) {} ",
                    self.vn(args[0]),
                    signed(self, 0),
                    store(self, "nc")
                );
                None
            }
            AggOp::SetDefault => {
                let e = self.coerce_to_val(ety, arg(self, 0)?);
                let _ = write!(
                    body,
                    "let nc = dynv::agg_set_default(cur, {e}); {}",
                    store(self, "nc")
                );
                None
            }
            AggOp::DeleteAll => {
                let _ = write!(
                    body,
                    "{}",
                    store(self, &format!("dynv::agg_delete_all({is_assoc})"))
                );
                None
            }
            AggOp::Delete => {
                let a = if is_assoc {
                    key_arg(self, 0)?
                } else {
                    arg(self, 0)?
                };
                let _ = write!(
                    body,
                    "if let Some(nc) = dynv::agg_delete(cur, &{a}, {}, {key_signed}) {} ",
                    signed(self, 0),
                    store(self, "nc")
                );
                None
            }
            AggOp::Exists => {
                let a = if is_assoc {
                    key_arg(self, 0)?
                } else {
                    arg(self, 0)?
                };
                Some(conv_bits(format!(
                    "dynv::agg_exists(&cur, &{a}, {}, {key_signed})",
                    signed(self, 0)
                ))?)
            }
            AggOp::FirstKey | AggOp::LastKey | AggOp::NextKey | AggOp::PrevKey => {
                if !is_assoc {
                    return unsup("key traversal of a non-associative array");
                }
                let ko = match op {
                    AggOp::FirstKey => "First",
                    AggOp::LastKey => "Last",
                    AggOp::NextKey => "Next",
                    _ => "Prev",
                };
                let a = key_arg(self, 0)?;
                Some(Self::from_value(
                    rrt,
                    &format!("dynv::agg_key(&cur, KeyOp::{ko}, &{a}, {key_signed})"),
                ))
            }
            AggOp::Slice => {
                let e = format!(
                    "dynv::agg_slice(&cur, &{}, {}, &{}, {})",
                    self.vn(args[0]),
                    signed(self, 0),
                    self.vn(args[1]),
                    signed(self, 1)
                );
                Some(self.coerce_to(vd.ty, e))
            }
            AggOp::Reverse => {
                let _ = write!(body, "{}", store(self, "dynv::agg_reverse(cur)"));
                None
            }
            AggOp::Shuffle => {
                let _ = write!(
                    body,
                    "{}",
                    store(
                        self,
                        "dynv::agg_shuffle(cur, &mut |hi, lo| k.ctx.urandom_range_i(hi, lo))"
                    )
                );
                None
            }
            other => {
                let wop = match other {
                    AggOp::Find => "Find",
                    AggOp::FindIndex => "FindIndex",
                    AggOp::FindFirst => "FindFirst",
                    AggOp::FindFirstIndex => "FindFirstIndex",
                    AggOp::FindLast => "FindLast",
                    AggOp::FindLastIndex => "FindLastIndex",
                    AggOp::Min => "Min",
                    AggOp::Max => "Max",
                    AggOp::Unique => "Unique",
                    AggOp::UniqueIndex => "UniqueIndex",
                    AggOp::Sum => "Sum",
                    AggOp::Product => "Product",
                    AggOp::And => "And",
                    AggOp::Or => "Or",
                    AggOp::Xor => "Xor",
                    AggOp::Sort => "Sort",
                    AggOp::Rsort => "Rsort",
                    AggOp::Map => "Map",
                    _ => return unsup(format!("aggregate method {other:?}")),
                };
                let es = types.bits_info(ety).is_some_and(|i| i.signed);
                let w = types.bits_info(vd.ty).map_or(32, |i| i.width);
                let rng = range.map_or("None".to_string(), |(a, b)| format!("Some(({a}, {b}))"));
                let _ = write!(
                    body,
                    "let items = dynv::agg_items(&cur, {rng}); let keys: Vec<Value> = items.iter().map(|(_, e)| e.clone()).collect(); let (chg, res) = dynv::agg_with(WOp::{wop}, &cur, {is_assoc}, &items, keys, {es}, {w}); if let Some(nc) = chg {} ",
                    store(self, "nc")
                );
                if rrt == Rt::Void {
                    None
                } else {
                    Some(Self::from_value(
                        rrt,
                        &self.coerce_to_val(vd.ty, "res".into()),
                    ))
                }
            }
        };
        let tail = res.clone().unwrap_or_else(|| "()".into());
        // A read-only method (`exists`, `size`, the key walks) looks at the stored value in place:
        // `get_steps` with no steps would copy the whole array for every call.
        let in_place = pr.val
            && body.is_empty()
            && matches!(
                op,
                AggOp::Size
                    | AggOp::Exists
                    | AggOp::FirstKey
                    | AggOp::LastKey
                    | AggOp::NextKey
                    | AggOp::PrevKey
            )
            && std::env::var_os("CARC_NO_AGG_PEEK").is_none();
        // While an element is held by a `ref` formal its box sits in the container: the methods that
        // reorder or resize the container keep the boxes, the others see the values.
        let unbox_cur = !matches!(
            op,
            AggOp::PushBack
                | AggOp::PushFront
                | AggOp::PopBack
                | AggOp::PopFront
                | AggOp::Insert
                | AggOp::Delete
                | AggOp::DeleteAll
                | AggOp::Reverse
                | AggOp::Shuffle
                | AggOp::Size
                | AggOp::Exists
                | AggOp::FirstKey
                | AggOp::LastKey
                | AggOp::NextKey
                | AggOp::PrevKey
        );
        let code = if in_place {
            format!(
                "'{l}: {{ {lines} match dynv::peek_steps(&{}, {}, |cur: &Value| if cur.is_void() {{ None }} else {{ Some({tail}) }}).flatten() {{ Some(r) => r, None => {{ let cur: Value = {}; {tail} }} }} }}",
                pr.base(),
                pr.steps(),
                dflt(types, cty, true)
            )
        } else {
            let un = if unbox_cur {
                "let cur = dynv::unbox_for_read(cur); "
            } else {
                ""
            };
            format!("'{l}: {{ {lines} let cur: Value = {get}; {un}{body} {tail} }}")
        };
        if rrt == Rt::Void {
            let _ = writeln!(self.out, "{code};");
        } else {
            self.assign(vid, &code);
        }
        Ok(())
    }

    /// A store of an integer value to a native variable (whole or bit-selected): direct integer
    /// code, and for a non-blocking write a typed queue entry (`Kernel::nba_t`) instead of a boxed
    /// closure. `false`: not this shape.
    fn emit_store_typed(&mut self, place: &Place, value: ValueId, kind: WriteKind) -> Res<bool> {
        use crate::fast::{conv, ty as tyn};
        let Some((vw, _)) = self.tv(value) else {
            return Ok(false);
        };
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
        if pr.narr && (pr.elems.len() != 1 || (nba && pr.lsb.is_some())) {
            // the generic store handles a bit of an element queued for the NBA region
            return Ok(false);
        }
        // a forced native variable takes the generic store, which puts the forced bits back
        if let Some((i, _)) = pr.native
            && crate::fast::is_forced_native(
                self.cx.d.insts[carc_ir::InstId::new(self.cx.cur)]
                    .def
                    .index(),
                i,
            )
        {
            return Ok(false);
        }
        if let Some((i, _)) = pr.native
            && self.nq(i).is_some()
        {
            return Ok(false);
        }
        let Some((i, nw)) = pr.native else {
            // A plain bit-vector cell: the generic store of a `BitVec` built from the integer.
            let Some(bi) = self.pty_bits(pr.pty) else {
                return Ok(false);
            };
            let sw = if pr.lsb.is_some() { pr.width } else { bi.width };
            if sw == 0 || sw > 128 || pr.notify.is_none() {
                return Ok(false);
            }
            let nvt = crate::fast::conv(&self.fld(value), vw, sw);
            let l = format!("p{}", self.next_label());
            let lines = pr.resolve_lines(&l);
            let core = self.store_core(&pr, "nv");
            let lbv = if pr.lsb.is_some() { "lb" } else { "0i64" };
            if nba {
                let _ = writeln!(
                    self.out,
                    "'{l}: {{ {lines} k.nba_t(|w: &mut World, k: &mut Kernel<World>, nv: u128, lb: i64| {{ let nv = bv({sw}, nv); {core} }}, {nvt} as u128, {lbv}); }}"
                );
            } else {
                let _ = writeln!(
                    self.out,
                    "'{l}: {{ {lines} let nv = bv({sw}, {nvt} as u128); {core} }}"
                );
            }
            return Ok(true);
        };
        let Some(c) = pr.notify else {
            return Ok(false);
        };
        // a wide native field is stored through the generic `BitVec` path
        if nw > 128 {
            return Ok(false);
        }
        let sw = if pr.lsb.is_some() { pr.width } else { nw };
        if sw == 0 || sw > 128 {
            return Ok(false);
        }
        let tn = tyn(nw);
        let nvt = conv(&self.fld(value), vw, sw);
        let l = format!("p{}", self.next_label());
        let lines = pr.resolve_lines(&l);
        let dirty = if self.cx.dirty.contains(&(c as usize)) {
            format!(" k.dirty_in({c});")
        } else {
            String::new()
        };
        // the stored cell: `w.sd.v<i>`, or the array element `w.sd.v<i>[e0]`
        let cellx = if pr.narr {
            format!("w.sd.v{i}[e0]")
        } else {
            format!("w.sd.v{i}")
        };
        // the waiters of a waited-on array are told which element changed (`arr_sync`)
        let sync_for = |el: &str| {
            let def = self.cx.d.insts[carc_ir::InstId::new(self.cx.cur)]
                .def
                .index();
            if pr.narr && crate::fast::arr_synced(def, i) {
                format!(" {}", crate::fast::arr_sync_call(def, i, "w.sd", Some(el)))
            } else {
                String::new()
            }
        };
        let sync = sync_for("e0 as usize");
        let tail = if pr.narr {
            format!("{cellx} = cur;{dirty}{sync}")
        } else {
            format!(
                "{cellx} = cur; if k.watched({c}) {{ k.notify({c}, &bv({nw}, cur as u128)); }}{dirty}"
            )
        };
        if nba && pr.narr {
            let sync = sync_for("ix as usize");
            let tail = format!("w.sd.v{i}[ix as usize] = cur;{dirty}{sync}");
            let _ = writeln!(
                self.out,
                "'{l}: {{ {lines} k.nba_t(|w: &mut World, k: &mut Kernel<World>, nv: u128, ix: i64| {{ let cur: {tn} = nv as {tn}; {tail} }}, {nvt} as u128, e0 as i64); }}"
            );
        } else if nba {
            let merge = if pr.lsb.is_some() {
                format!("setb(w.sd.v{i} as u128, {nw}, lb, {sw}, nv) as {tn}")
            } else {
                format!("nv as {tn}")
            };
            let lbv = if pr.lsb.is_some() { "lb" } else { "0i64" };
            let _ = writeln!(
                self.out,
                "'{l}: {{ {lines} k.nba_t(|w: &mut World, k: &mut Kernel<World>, nv: u128, lb: i64| {{ let cur: {tn} = {merge}; {tail} }}, {nvt} as u128, {lbv}); }}"
            );
        } else {
            let merge = if pr.lsb.is_some() {
                format!("setb({cellx} as u128, {nw}, lb, {sw}, {nvt} as u128) as {tn}")
            } else {
                nvt
            };
            let _ = writeln!(
                self.out,
                "'{l}: {{ {lines} let cur: {tn} = {merge}; {tail} }}"
            );
        }
        Ok(true)
    }

    fn emit_write(&mut self, place: &Place, value: ValueId, kind: WriteKind) -> Res<()> {
        if let Place::Slice(b, i, w, _) = place
            && *w > 1
            && !matches!(**b, Place::Var(_) | Place::Local(_))
            && let Ok(base) = self.resolve(b)
            && base.lsb.is_some()
        {
            // A part select of a part of a variable (an element of a packed array, a member of a packed struct): the
            // bits of the select outside that window are not written, the ones inside are (LRM 11.5.1), one bit at a
            // time unless the whole select lies inside the window.
            let (w, w0) = (*w, base.width);
            let idx = self.idx_expr(*i);
            let konst = some_const(&idx);
            if konst.is_some_and(|c| c >= 0 && c + i64::from(w) <= i64::from(w0)) {
                // a constant select inside its window: the whole select is one store
                return self.emit_write_plain(place, value, kind);
            }
            let inside =
                |e: &str| format!("matches!({e}, Some(i) if i >= 0 && i + {w}i64 <= {w0}i64)");
            let v = self.vn(value);
            let was = self.clip_at.replace(place as *const Place as usize);
            let saved = std::mem::take(&mut self.out);
            let r = self.emit_store(place, &format!("{v}.sel(kk, 1)"), kind);
            let looped = std::mem::replace(&mut self.out, saved);
            self.clip_at = was;
            r?;
            let normal = {
                let saved = std::mem::take(&mut self.out);
                let r = self.emit_write_plain(place, value, kind);
                let n = std::mem::replace(&mut self.out, saved);
                r?;
                n
            };
            if konst.is_some() {
                let _ = write!(self.out, "for kk in 0i64..{w}i64 {{\n{looped}}}\n");
                return Ok(());
            }
            let _ = write!(
                self.out,
                "if {} {{\n{normal}}} else {{ for kk in 0i64..{w}i64 {{\n{looped}}} }}\n",
                inside(&idx)
            );
            return Ok(());
        }
        self.emit_write_plain(place, value, kind)
    }

    fn emit_write_plain(&mut self, place: &Place, value: ValueId, kind: WriteKind) -> Res<()> {
        if let Some((i, lw)) = self.scalar_of(place) {
            let e = match self.tv(value) {
                Some((vw, _)) => crate::fast::conv(&self.fld(value), vw, lw),
                None => format!(
                    "(ub(&ops::fit({}.clone(), {lw}, false)) as {})",
                    self.vn(value),
                    crate::fast::ty(lw)
                ),
            };
            let _ = writeln!(self.out, "l{i} = {e};");
            return Ok(());
        }
        if self.emit_store_typed(place, value, kind)?
            || self.emit_store_typed_q(place, value, kind)?
        {
            return Ok(());
        }
        let v = self.vn(value);
        self.emit_store(place, &v, kind)
    }

    /// `{a, b} = v`: the value is split with the first part most significant
    /// (`carc-interp` `exec_write`). A part whose address cannot be resolved takes no bits and
    /// does not shift the others, like the interpreter.
    fn emit_concat_store(&mut self, parts: &[Place], valexpr: &str, kind: WriteKind) -> Res<()> {
        let n = self.next_label();
        let mut info = Vec::new();
        for p in parts {
            if matches!(p, Place::Concat(_)) {
                return unsup("nested concatenation as an assignment target");
            }
            let pr = self.resolve(p)?;
            let Some(bi) = self.pty_bits(pr.pty) else {
                return unsup("concatenation target of a non-bit value");
            };
            info.push((pr, bi.width));
        }
        let mut s = format!("{{ let cat{n}: BitVec = {valexpr}.clone(); let mut at{n}: i64 = 0;\n");
        for (i, (pr, w)) in info.iter().enumerate() {
            let l = format!("c{n}_{i}");
            let lines = pr.resolve_lines(&l);
            let _ = writeln!(
                s,
                "let mut ok{n}_{i} = false; '{l}: {{ {lines} ok{n}_{i} = true; }} if ok{n}_{i} {{ at{n} += {w}; }}"
            );
        }
        self.out.push_str(&s);
        for (i, (_, w)) in info.iter().enumerate() {
            let _ = writeln!(self.out, "if ok{n}_{i} {{ at{n} -= {w};");
            let expr = format!("cat{n}.sel(at{n}, {w})");
            self.emit_store(&parts[i], &expr, kind)?;
            self.out.push_str("}\n");
        }
        self.out.push_str("}\n");
        Ok(())
    }

    fn emit_store(&mut self, place: &Place, valexpr: &str, kind: WriteKind) -> Res<()> {
        match kind {
            WriteKind::Blocking | WriteKind::ProcAssign | WriteKind::NonBlocking { .. } => {}
            // `deassign` has no effect: `assign` is an ordinary store (`carc-interp`
            // `apply_write`).
            WriteKind::ProcDeassign => return Ok(()),
            WriteKind::Force | WriteKind::Release => {}
        }
        if let Place::Concat(parts) = place {
            return self.emit_concat_store(parts, valexpr, kind);
        }
        if let Some((v, ew, _, cell)) = self.whole_native(place)
            && matches!(
                kind,
                WriteKind::Blocking
                    | WriteKind::ProcAssign
                    | WriteKind::NonBlocking { delay: None }
            )
        {
            // a whole native array stored element by element
            let set = self.nat_ub(v, ew, "b");
            let dirty = if self.cx.dirty.contains(&(cell as usize)) {
                format!(" k.dirty_in({cell});")
            } else {
                String::new()
            };
            let sync = if crate::fast::arr_synced(
                self.cx.d.insts[carc_ir::InstId::new(self.cx.cur)]
                    .def
                    .index(),
                v,
            ) {
                format!(" arr_sync{v}(&mut w.sd, k);")
            } else {
                String::new()
            };
            let xa = if self.nq(v).is_some() {
                crate::fast::xarr_set_all_ev("w.sd", v)
            } else {
                String::new()
            };
            let core = format!("nats(&mut w.sd.v{v}, &nv, |b| {set});{xa}{dirty}{sync}");
            if matches!(kind, WriteKind::NonBlocking { .. }) {
                let _ = writeln!(
                    self.out,
                    "{{ let nv = {valexpr}.clone(); k.nba(Box::new(move |w: &mut World, k: &mut Kernel<World>| {{ {core} }})); }}"
                );
            } else {
                let _ = writeln!(self.out, "{{ let nv = {valexpr}.clone(); {core} }}");
            }
            return Ok(());
        }
        let mut pr = self.resolve(place)?;
        let l = format!("p{}", self.next_label());
        let lines = pr.resolve_lines(&l);
        if matches!(kind, WriteKind::Force | WriteKind::Release) {
            return self.emit_force(&pr, &l, &lines, valexpr, kind);
        }
        let nv = self.coerce_expr(&pr, valexpr);
        match kind {
            WriteKind::NonBlocking { delay } => {
                // The write lands in the NBA region, after the code that queued it has returned:
                // a local must still exist then.
                let mut cap = "";
                let mut inl = "";
                if pr.plain_local {
                    if self.asyn {
                        // The locals of a machine are shared storage the closure keeps alive.
                        cap = "let lcc = lcr.clone(); ";
                        inl = "let lc = lcc.get(); ";
                    } else if self.frame.is_some() {
                        // Frame fields live in the world.
                    } else if self.lpre.as_deref() == Some("lc.") {
                        match &self.func_static {
                            // A static function's locals persist in the world between calls.
                            Some(tg) => {
                                pr.root = pr.root.replacen("lc.", &format!("w.st{tg}."), 1);
                            }
                            // An automatic local of a function that never suspends is gone
                            // when the write lands, and nothing can read it before.
                            None => return Ok(()),
                        }
                    } else {
                        // A local of a process that never suspends.
                        return Ok(());
                    }
                }
                let core = self.store_core(&pr, "nv");
                let core = format!("{inl}{core}");
                let queue = match delay {
                    None => format!(
                        "k.nba(Box::new(move |w: &mut World, k: &mut Kernel<World>| {{ {core} }}));"
                    ),
                    // A delayed continuous assignment (it has a driver id) is inertial.
                    Some(d) if pr.net.is_some() => {
                        let t = self.ticks_expr(d)?;
                        let n = l.trim_start_matches('p');
                        format!(
                            "if dr != 0 && dr < {}usize {{ k.nba_after_inertial(((dr as u64) << 32) | {n}, {t}, Box::new(move |w: &mut World, k: &mut Kernel<World>| {{ {core} }})); }} else {{ k.nba_after({t}, Box::new(move |w: &mut World, k: &mut Kernel<World>| {{ {core} }})); }}",
                            crate::hier::PROC_DRIVER
                        )
                    }
                    Some(d) => format!(
                        "k.nba_after({}, Box::new(move |w: &mut World, k: &mut Kernel<World>| {{ {core} }}));",
                        self.ticks_expr(d)?
                    ),
                };
                let dr = if pr.net.is_some() {
                    "let dr = w.drv; "
                } else {
                    ""
                };
                let _ = writeln!(
                    self.out,
                    "'{l}: {{ {lines} let nv = {nv}; {dr}{cap}{queue} }}"
                );
            }
            _ => {
                let core = self.store_core(&pr, "nv");
                let dr = if pr.net.is_some() {
                    "let dr = w.drv; "
                } else {
                    ""
                };
                let _ = writeln!(self.out, "'{l}: {{ {lines} let nv = {nv}; {dr}{core} }}");
            }
        }
        Ok(())
    }

    /// `force place = v` / `release place` (`carc-interp` `force_loc`/`release_loc`).
    fn emit_force(
        &mut self,
        pr: &PRes,
        l: &str,
        lines: &str,
        valexpr: &str,
        kind: WriteKind,
    ) -> Res<()> {
        let Some(c) = pr.notify else {
            // A local: forcing it is an ordinary store, releasing it nothing.
            if kind == WriteKind::Release {
                return Ok(());
            }
            let nv = self.coerce_expr(pr, valexpr);
            let core = self.store_core_in(pr, "nv", CoreMode::Plain);
            let _ = writeln!(self.out, "'{l}: {{ {lines} let nv = {nv}; {core} }}");
            return Ok(());
        };
        if let Some((i, w)) = pr.native {
            let d = self.cx.d.insts[carc_ir::InstId::new(self.cx.cur)]
                .def
                .index();
            if !crate::fast::is_forced_native(d, i) {
                return unsup("force of a native variable");
            }
            if kind == WriteKind::Force {
                let nv = self.coerce_expr(pr, valexpr);
                let core = self.store_core_in(pr, "nv", CoreMode::Force);
                let _ = writeln!(self.out, "'{l}: {{ {lines} let nv = {nv}; {core} }}");
            } else {
                // `release`: the bits stop being forced and keep their value (LRM 10.6.2)
                // (a two-plane variable's mask has the logical width)
                let ew = self.nq(i).unwrap_or(w);
                let _ = writeln!(
                    self.out,
                    "'{l}: {{ {lines} if !w.sd.fa{i} {{ break '{l}; }} let m = {}; let en = {}.and_not_mask(&m); w.sd.fa{i} = !en.is_zero(); w.sd.rl{i} = true; w.sd.fe{i} = {}; }}",
                    self.native_force_region(pr, ew),
                    crate::fast::bv_of(ew, &format!("w.sd.fe{i}")),
                    crate::fast::ub_to(ew, "&en"),
                );
            }
            return Ok(());
        }
        if kind == WriteKind::Force {
            let nv = self.coerce_expr(pr, valexpr);
            let core = self.store_core_in(pr, "nv", CoreMode::Force);
            let _ = writeln!(self.out, "'{l}: {{ {lines} let nv = {nv}; {core} }}");
            return Ok(());
        }
        let region = self.force_region(pr);
        let base = pr.base();
        let resolve = match &pr.net {
            Some((df, res, wd, four)) => format!(
                "if !w.{df}.is_empty() {{ let held = {base}.clone(); {base} = ops::fit(net::resolve_net({res}, &w.{df}, &w.strn, &{base}), {wd}, {four}); if let Some(rs) = &rest {{ {base} = {base}.merge_masked(&held, rs); }} }}"
            ),
            None => String::new(),
        };
        let notify = self.notify_code(pr, &pr.root);
        let _ = writeln!(
            self.out,
            "'{l}: {{ {lines} if !k.any_forced {{ break '{l}; }} let region: Option<BitVec> = {region}; let Some(rest) = k.force_release({c}, region) else {{ break '{l}; }}; {resolve} {notify} }}"
        );
        Ok(())
    }

    /// The function `fi` of `own` for the instance `inst`: its definition and body table.
    fn owner_func(
        &self,
        inst: usize,
        own: Own,
        fi: usize,
    ) -> Res<(
        &'a carc_ir::Func,
        &'a carc_ir::Body,
        &'a carc_ir::IndexVec<carc_ir::BodyId, carc_ir::Body>,
    )> {
        let d = self.cx.d;
        let fid = carc_ir::FuncId::new(fi);
        let (funcs, bodies) = match own {
            Own::Def => {
                let def = &d.defs[d.insts[carc_ir::InstId::new(inst)].def];
                (&def.funcs, &def.bodies)
            }
            Own::Pkg(p) => {
                let pk = &d.packages[carc_ir::PkgId::new(p)];
                (&pk.funcs, &pk.bodies)
            }
            Own::Class(c) => {
                let cl = &d.classes[carc_ir::ClassId::new(c)];
                (&cl.funcs, &cl.bodies)
            }
        };
        let Some(func) = funcs.get(fid) else {
            return unsup("call of a function that does not exist");
        };
        Ok((func, &bodies[func.body], bodies))
    }

    fn emit_call(&mut self, vid: ValueId, vd: &ValueDef, callee: &Callee, args: &[Arg]) -> Res<()> {
        let hier = self.cx.hier.is_some();
        let cur = self.cx.cur;
        let types = self.types();
        // Targets as (class id guard, holder instance, owner, function); `this` for methods.
        let mut targets: Vec<(Option<usize>, usize, Own, usize)> = Vec::new();
        let mut this: Option<ValueId> = None;
        let mut virt = false;
        match callee {
            Callee::Func(f) => targets.push((None, cur, self.cx.own, f.index())),
            _ if !hier => return unsup(format!("call target {callee:?}")),
            Callee::Pkg(p, f) => targets.push((None, cur, Own::Pkg(p.index()), f.index())),
            Callee::Hier(path, f) => {
                let Some(t) = self.cx.walk(cur, path) else {
                    return unsup(format!("unresolvable hierarchical call {path:?}"));
                };
                targets.push((None, t, Own::Def, f.index()));
            }
            Callee::Static(c, f) => targets.push((None, cur, Own::Class(c.index()), f.index())),
            Callee::Method(h, c, f) => {
                this = Some(*h);
                targets.push((None, cur, Own::Class(c.index()), f.index()));
            }
            Callee::Virtual(h, slot) => {
                let Type::Class(c0) = types.get(self.body.values[*h].ty) else {
                    return unsup("virtual call on a non-class value");
                };
                this = Some(*h);
                virt = true;
                for (cc, _) in self.cx.d.classes.iter_enumerated() {
                    if !self.cx.d.class_derives(cc, *c0) {
                        continue;
                    }
                    let Some(&(oc, of)) = self.cx.d.classes[cc].vtable.get(*slot as usize) else {
                        return unsup("virtual slot out of range");
                    };
                    targets.push((Some(cc.index()), cur, Own::Class(oc.index()), of.index()));
                }
            }
        }
        if let Some(h) = this {
            let hv = self.vn(h);
            let fail = format!(
                "k.fail(\"null object dereference\".to_string()); {}",
                self.bail()
            );
            if virt {
                let mut s = format!("match dynv::class_of(&{hv}) {{\n");
                self.out.push_str(&s);
                for (g, inst, own, fi) in targets.clone() {
                    let _ = writeln!(self.out, "Some({}) => {{", g.unwrap_or(0));
                    self.call_one(vid, Some(vd), inst, own, fi, Some(&hv), args)?;
                    self.out.push_str("}\n");
                }
                s = format!("_ => {{ {fail} }}\n}}\n");
                self.out.push_str(&s);
                return self.after_call();
            }
            let _ = writeln!(self.out, "if dynv::class_of(&{hv}).is_none() {{ {fail} }}");
        }
        let (_, inst, own, fi) = targets[0];
        self.call_one(
            vid,
            Some(vd),
            inst,
            own,
            fi,
            this.map(|h| self.vn(h)).as_deref(),
            args,
        )?;
        self.after_call()
    }

    /// A call of a function that names no module variable and no system task, with input
    /// arguments only, as a call of the typed function the static emitter generates for it
    /// (`fast::pure_function`): the arguments become `uN` / `[u64; K]` values once, the body runs
    /// on them and the result comes back as one value, where the `BitVec` function code works on
    /// heap values bit by bit (the 1,600-bit Keccak round of OpenTitan took 5 ms per call). The
    /// function is generated exactly as for a static unit, so its result is the static path's.
    /// `false`: not applicable, the caller emits the general call.
    fn try_pure_call(
        &mut self,
        vid: ValueId,
        vd: Option<&ValueDef>,
        inst: usize,
        own: Own,
        fi: usize,
        args: &[Arg],
    ) -> Res<bool> {
        use crate::fast::{conv, kw, ty as tyn};
        if !self.cx.typed || std::env::var_os("CARC_NO_PUREFN").is_some() {
            return Ok(false);
        }
        let d = self.cx.d;
        let (def, pkg) = match own {
            Own::Def => (d.insts[carc_ir::InstId::new(inst)].def, None),
            Own::Pkg(p) => (d.insts[d.tops[0]].def, Some(carc_ir::PkgId::new(p))),
            Own::Class(_) => return Ok(false),
        };
        if args.iter().any(|a| !matches!(a, Arg::Val(_))) {
            return Ok(false);
        }
        let sink = self.cx.pure_fns.clone();
        let pf = match crate::fast::pure_function(
            d,
            def,
            pkg,
            carc_ir::FuncId::new(fi),
            args.len(),
            &sink,
        ) {
            Ok(pf) => pf,
            Err(e) => {
                if std::env::var_os("CARC_NATIVE_LOG").is_some() {
                    eprintln!(
                        "carc-native: function f{fi} of {own:?} (instance {inst}) is not called typed from event-driven code: {e}"
                    );
                }
                return Ok(false);
            }
        };
        let wide = |w: u32| w > 128;
        let mut call = Vec::new();
        for (a, (_, dir, pw)) in args.iter().zip(&pf.params) {
            let (Arg::Val(v), ArgDir::Input) = (a, dir) else {
                return Ok(false);
            };
            let pw = *pw;
            let e = match self.tv(*v) {
                Some((wv, _)) => conv(&self.fld(*v), wv, pw),
                None => {
                    if !matches!(self.rtv(self.body.values[*v].ty)?, Rt::Bits { .. }) {
                        return Ok(false);
                    }
                    let fitted = format!("ops::fit({}.clone(), {pw}, false)", self.vn(*v));
                    if wide(pw) {
                        format!(
                            "{{ let t = {fitted}; let mut a = [0u64; {}]; a.copy_from_slice(t.val_plane()); a }}",
                            kw(pw)
                        )
                    } else {
                        format!("(ub(&{fitted}) as {})", tyn(pw))
                    }
                }
            };
            call.push(e);
        }
        let name = &pf.name;
        let argl = if call.is_empty() {
            String::new()
        } else {
            format!(", {}", call.join(", "))
        };
        let (Some(vd), Some(rw)) = (vd, pf.ret) else {
            let _ = writeln!(self.out, "pf::{name}(&mut (){argl});");
            return Ok(true);
        };
        let rbits = if wide(rw) {
            format!("BitVec::from_planes({rw}, &r, &[0u64; {}])", kw(rw))
        } else {
            format!("bv({rw}, r as u128)")
        };
        let _ = writeln!(self.out, "{{ let r = pf::{name}(&mut (){argl});");
        match (self.rtv(vd.ty)?, self.tv(vid)) {
            (Rt::Bits { .. }, Some((vw, _))) => {
                let e = conv("r", rw, vw);
                self.assign_t(vid, &e);
            }
            (Rt::Bits { w, four, .. }, None) => {
                self.assign(vid, &format!("ops::fit({rbits}, {w}, {four})"));
            }
            _ => return unsup("result of a typed function used as another representation"),
        }
        self.out.push_str("}\n");
        Ok(true)
    }

    /// After a call: stop the running function when the callee ended the run with an error
    /// (the interpreter propagates the `Err`).
    fn after_call(&mut self) -> Res<()> {
        if !self.cx.d.classes.is_empty() {
            let b = self.bail();
            let _ = writeln!(self.out, "if k.errored() {{ {b} }}");
        }
        Ok(())
    }

    /// One call of function `fi` of `own` (`inst` holds a Definition's function; the caller
    /// otherwise): arguments in, the call, copy-out, the result into `vid`.
    #[allow(clippy::too_many_arguments)]
    fn call_one(
        &mut self,
        vid: ValueId,
        vd: Option<&ValueDef>,
        inst: usize,
        own: Own,
        fi: usize,
        this: Option<&str>,
        args: &[Arg],
    ) -> Res<()> {
        let hier = self.cx.hier.is_some();
        let (func, fb, _) = self.owner_func(inst, own, fi)?;
        let key = fkey(inst, own, fi);
        let is_async = self.cx.func_async(key);
        if is_async && !self.asyn {
            return unsup(format!("task `{}` that suspends", func.name.as_str()));
        }
        if !is_async && this.is_none() && self.try_pure_call(vid, vd, inst, own, fi, args)? {
            return Ok(());
        }
        if self.cx.seen.insert(key) {
            self.cx.need.push(key);
        }
        let fi_s = if hier { key_tag(key) } else { fi.to_string() };
        let st = func.lifetime == Lifetime::Static;
        let mut s = String::from("{ ");
        if is_async {
            // The callee's locals are shared storage (`Lc`): a static task keeps one for the
            // whole run, so concurrent activations see the same variables (LRM 13.3.1).
            if st {
                self.cx.statics.insert(key);
                let _ = write!(s, "let lcr2 = w.st{fi_s}.clone(); ");
            } else {
                let _ = write!(s, "let lcr2 = Lc::new(L{fi_s}::new()); ");
            }
            s.push_str("let clc = lcr2.get(); ");
        } else if st {
            self.cx.statics.insert(key);
            let _ = write!(
                s,
                "let mut clc = std::mem::replace(&mut w.st{fi_s}, L{fi_s}::new()); "
            );
        } else {
            let _ = write!(s, "let mut clc = L{fi_s}::new(); ");
        }
        let mut off = 0;
        if let Some(h) = this {
            let Some(&p0) = fb.params.first() else {
                return unsup("method without a `this` parameter");
            };
            let _ = write!(s, "clc.l{} = {h}.clone(); ", p0.index());
            off = 1;
        }
        let mut copyout: Vec<(&Place, usize)> = Vec::new();
        for (k, a) in args.iter().enumerate() {
            let Some(&param) = fb.params.get(k + off) else {
                return unsup("call passes too many arguments");
            };
            let pty = fb.locals[param].ty;
            let prt = rt(self.types(), pty)?;
            match a {
                Arg::Val(v) => {
                    if !same_kind(prt, self.rtv(self.body.values[*v].ty)?) {
                        return unsup("argument of a different representation than its parameter");
                    }
                    let e = self.coerce_to(pty, format!("{}.clone()", self.vn(*v)));
                    if prt == Rt::Dyn && !is_val(self.types(), pty) {
                        // A whole unpacked array of typed storage (`Vec<BitVec>`...).
                        let _ = write!(
                            s,
                            "{{ let nv = {e}; dynv::SetVal::set_val(&mut clc.l{}, &nv); }} ",
                            param.index()
                        );
                    } else {
                        let _ = write!(s, "clc.l{} = {e}; ", param.index());
                    }
                }
                Arg::Place(p) => {
                    if fb.locals[param].dir != Some(ArgDir::Output) {
                        let r = self.read_expr(p, pty)?;
                        let e = self.coerce_to(pty, r);
                        if prt == Rt::Dyn && !is_val(self.types(), pty) {
                            let _ = write!(
                                s,
                                "{{ let nv = {e}; dynv::SetVal::set_val(&mut clc.l{}, &nv); }} ",
                                param.index()
                            );
                        } else {
                            let _ = write!(s, "clc.l{} = {e}; ", param.index());
                        }
                    }
                    copyout.push((p, param.index()));
                }
            }
        }
        if is_async {
            let entry = self.owner_func(inst, own, fi)?.1.entry.index();
            let _ = write!(
                s,
                "let r = m{fi_s}(tc, V{fi_s}::new(), lcr2.clone(), {entry}, usize::MAX).await; if k.th[tc.tid as usize].alive == false {{ {} }} {}let clc = lcr2.get();",
                self.bail(),
                self.unwind_check()
            );
        } else {
            let _ = write!(s, "let r = f{fi_s}(w, k, &mut clc);");
        }
        self.out.push_str(&s);
        self.out.push('\n');
        for (p, li) in copyout {
            let lty = fb.locals[carc_ir::LocalId::new(li)].ty;
            let e = if rt(self.types(), lty)? == Rt::Dyn && !is_val(self.types(), lty) {
                format!("dynv::ToVal::to_val(&clc.l{li})")
            } else {
                format!("clc.l{li}.clone()")
            };
            let e = self.sext_to_place(p, lty, e)?;
            self.emit_store(p, &e, WriteKind::Blocking)?;
        }
        if st && !is_async {
            let _ = writeln!(self.out, "w.st{fi_s} = clc;");
        }
        if let Some(vd) = vd {
            match (self.rtv(vd.ty)?, self.rtv(func.ret)?) {
                (Rt::Bits { w, four, .. }, Rt::Bits { .. }) => {
                    self.assign(vid, &format!("ops::fit(r, {w}, {four})"));
                }
                (Rt::Real, Rt::Real) | (Rt::Dyn, Rt::Dyn) | (Rt::Str, Rt::Str) => {
                    let n = self.vn(vid);
                    let e = if self.rtv(vd.ty)? == Rt::Dyn {
                        self.coerce_to(vd.ty, "r".into())
                    } else {
                        "r".to_string()
                    };
                    let _ = writeln!(self.out, "{n} = {e};");
                }
                (Rt::Void, _) => {}
                (a, b) => return unsup(format!("call result {b:?} used as {a:?}")),
            }
        }
        self.out.push_str("}\n");
        Ok(())
    }

    /// The `OpenSpec` literal for an array of type `ty` bound to an open array formal: its
    /// unpacked bounds, outermost first, and the element width.
    fn open_spec(&self, mut ty: carc_ir::TypeId, len_var: &str) -> Res<String> {
        let mut dims = String::new();
        loop {
            match self.types().get(ty) {
                Type::Unpacked { elem, range } => {
                    let _ = write!(dims, "({}, {}), ", range.left, range.right);
                    ty = *elem;
                }
                // a dynamic array or queue: indices `0 .. size - 1`, the size read at the call
                Type::Dynamic { elem } | Type::Queue { elem, .. } => {
                    let _ = write!(dims, "(0, {len_var} - 1), ");
                    ty = *elem;
                }
                Type::Real(_) => {
                    return Ok(format!(
                        "carcilator_dpi::native::OpenSpec {{ dims: &[{dims}], ent_bits: 64, real: true }}"
                    ));
                }
                _ => break,
            }
        }
        let Some(i) = self.types().bits_info(ty) else {
            return unsup("open array of a non-integral element type");
        };
        Ok(format!(
            "carcilator_dpi::native::OpenSpec {{ dims: &[{dims}], ent_bits: {}, real: false }}",
            i.width
        ))
    }

    /// `e`, a value of the formal argument type `src` that is copied out into `place`: it
    /// extends by the signedness of the formal (the source of the assignment, LRM 11.8.2), not of
    /// the place.
    fn sext_to_place(&mut self, place: &Place, src: carc_ir::TypeId, e: String) -> Res<String> {
        let Some(si) = self.types().bits_info(src).filter(|b| b.signed) else {
            return Ok(e);
        };
        if matches!(place, Place::Concat(_)) {
            return Ok(e);
        }
        let pr = self.resolve(place)?;
        Ok(match self.pty_bits(pr.pty) {
            Some(pi) if pi.width > si.width => {
                format!("ops::sext(&{e}, {}, {})", pi.width, si.four_state)
            }
            _ => e,
        })
    }

    /// A DPI import call: the argument values go to the generated wrapper `dpiw<i>`
    /// (`dpi.rs`) as references; output and inout arguments come back through `&mut` temporaries
    /// that are then stored to their places (V3Task.cpp `makeDpiImportWrapper`).
    fn emit_dpi(&mut self, vid: ValueId, vd: &ValueDef, ix: usize, args: &[Arg]) -> Res<()> {
        let d = self.cx.d;
        let imp = &d.imports[carc_ir::ImportId::new(ix)];
        self.cx.imports.insert(ix);
        let (file, line) = self.fileline(vd.loc);
        let mut s = String::from("{ ");
        let mut call = Vec::new();
        let mut back: Vec<(&Place, usize, Option<String>)> = Vec::new();
        for (k, a) in args.iter().enumerate() {
            let Some(&aty) = imp.args.get(k) else {
                return unsup("DPI call passes too many arguments");
            };
            let dir = crate::dpi::norm_dir(imp.dirs.get(k).copied().unwrap_or(ArgDir::Input));
            let aggr = match crate::dpi::aggr_spec(
                self.types(),
                aty,
                imp.arg_c.get(k).copied().unwrap_or_default(),
            ) {
                Some(r) => Some(format!("{:?}", r?)),
                None => None,
            };
            if imp.arg_c.get(k) == Some(&carc_ir::DpiC::Open) || aggr.is_some() {
                // An open array: the actual array as a `Value` plus its bounds. An unpacked
                // structure or fixed-size array (LRM H.7.8): the value plus its C layout.
                match (dir, a) {
                    (ArgDir::Input, Arg::Val(v)) => {
                        let vty = self.body.values[*v].ty;
                        let spec = match &aggr {
                            Some(sp) => sp.clone(),
                            None => self.open_spec(vty, &format!("nlen{k}"))?,
                        };
                        if spec.contains(&format!("nlen{k}")) {
                            let _ = write!(
                                s,
                                "let nlen{k}: i32 = match &{} {{ Value::Array(a) => a.len() as i32, _ => 0 }}; ",
                                self.vn(*v)
                            );
                        }
                        // A packed vector bound to a packed open array is one element.
                        let val = if self.types().bits_info(vty).is_some() {
                            format!("Value::Bits({}.clone())", self.vn(*v))
                        } else {
                            format!("{}.clone()", self.vn(*v))
                        };
                        call.push(format!("&mut {val}, {spec}"));
                    }
                    (_, Arg::Place(p)) => {
                        let pr = self.resolve(p)?;
                        let Pty::T(pt) = pr.pty else {
                            return unsup("open array argument bound to a raw place");
                        };
                        let spec = match &aggr {
                            Some(sp) => sp.clone(),
                            None => self.open_spec(pt, &format!("nlen{k}"))?,
                        };
                        let cur = self.read_expr(p, pt)?;
                        let packed = self.types().bits_info(pt);
                        let back_e =
                            packed.map(|i| format!("t{k}.to_bits({}, {})", i.width, i.four_state));
                        if packed.is_some() {
                            let _ = write!(s, "let mut t{k} = Value::Bits({cur}); ");
                        } else {
                            let _ = write!(s, "let mut t{k} = {cur}; ");
                        }
                        if spec.contains(&format!("nlen{k}")) {
                            let _ = write!(
                                s,
                                "let nlen{k}: i32 = match &t{k} {{ Value::Array(a) => a.len() as i32, _ => 0 }}; "
                            );
                        }
                        call.push(format!("&mut t{k}, {spec}"));
                        if dir != ArgDir::Input {
                            back.push((p, k, back_e));
                        }
                    }
                    _ => return unsup(format!("open array argument {k} direction {dir:?}")),
                }
                continue;
            }
            let art = self.rtv(aty)?;
            let coerce = |e: String| match art {
                Rt::Bits { w, four, .. } => format!("ops::fit({e}, {w}, {four})"),
                _ => e,
            };
            match (dir, a) {
                (ArgDir::Input, Arg::Val(v)) => {
                    let n = self.vn(*v);
                    call.push(match art {
                        Rt::Bits { .. } => format!("&{}", coerce(format!("{n}.clone()"))),
                        Rt::Real => n,
                        Rt::Str => {
                            // Bound first: `n` may be a variable read, which borrows `w`.
                            let _ = write!(s, "let a{k} = {n}.clone(); ");
                            format!("&a{k}")
                        }
                        Rt::Dyn => return unsup("DPI argument of a composite type"),
                        Rt::Void => return unsup("void DPI argument"),
                    });
                }
                (ArgDir::Input, Arg::Place(p)) => {
                    let r = self.read_expr(p, aty)?;
                    let e = coerce(r);
                    // Bound first: the place read may borrow `w`, which the call takes `&mut`.
                    let _ = write!(s, "let a{k} = ({e}).clone(); ");
                    call.push(match art {
                        Rt::Real => format!("a{k}"),
                        _ => format!("&a{k}"),
                    });
                }
                (ArgDir::Output | ArgDir::Inout, Arg::Place(p)) => {
                    let init = if dir == ArgDir::Inout {
                        coerce(self.read_expr(p, aty)?)
                    } else {
                        match art {
                            Rt::Bits { w, four, .. } => format!("ops::unknown({w}, {four})"),
                            Rt::Real => "0.0f64".into(),
                            _ => "Vec::new()".into(),
                        }
                    };
                    let _ = write!(s, "let mut t{k} = {init}; ");
                    call.push(format!("&mut t{k}"));
                    back.push((p, k, None));
                }
                _ => return unsup(format!("DPI argument {k} direction {dir:?}")),
            }
        }
        let rret = self.rtv(imp.ret)?;
        let inst = if self.cx.hier.is_some() {
            format!(", {}", self.cx.cur)
        } else {
            String::new()
        };
        let callexpr = format!(
            "dpiw{ix}(w, k, c{file:?}, {line}{inst}{}{})",
            if call.is_empty() { "" } else { ", " },
            call.join(", ")
        );
        if matches!(rret, Rt::Void) {
            let _ = write!(s, "{callexpr}; ");
        } else {
            let _ = write!(s, "let r = {callexpr}; ");
        }
        self.out.push_str(&s);
        self.out.push('\n');
        for (p, k, be) in back {
            let e = be.unwrap_or_else(|| format!("t{k}.clone()"));
            let e = self.sext_to_place(p, imp.args[k], e)?;
            self.emit_store(p, &e, WriteKind::Blocking)?;
        }
        match (self.rtv(vd.ty)?, rret) {
            (Rt::Bits { w, four, .. }, Rt::Bits { .. }) => {
                self.assign(vid, &format!("ops::fit(r, {w}, {four})"));
            }
            (Rt::Real, Rt::Real) | (Rt::Str, Rt::Str) => {
                let n = self.vn(vid);
                let _ = writeln!(self.out, "{n} = r;");
            }
            (_, Rt::Void) => {}
            (a, b) => return unsup(format!("DPI result {b:?} used as {a:?}")),
        }
        self.out.push_str("}\n");
        Ok(())
    }

    /// `SysFn::NetStrength`: the strength of every bit of a net from its driver table.
    fn emit_net_strength(&mut self, vid: ValueId, args: &[Arg], charge: u8) -> Res<()> {
        let Some(Arg::Place(p)) = args.first() else {
            return unsup("net strength without a place");
        };
        let pr = self.resolve(p)?;
        if pr.lsb.is_some() || pr.val {
            return unsup("net strength of a select or a composite");
        }
        let mut base = pr.base().to_string();
        // a third argument is the value a `trireg` holds (a switch network's)
        let base_owned;
        if let Some(Arg::Val(h)) = args.get(2) {
            base_owned = format!("{}.clone()", self.vn(*h));
            base = base_owned;
        }
        let e = match &pr.net {
            Some((df, res, _, _)) => {
                format!("net::net_strength_bits({res}, &w.{df}, &w.strn, &{base}, {charge})")
            }
            None => format!("net::net_strength_bits(0, &[], &w.strn, &{base}, {charge})"),
        };
        self.assign(vid, &e);
        Ok(())
    }

    /// `$value$plusargs(fmt, place)`: the matching argument's text is scanned into the place
    /// (`carc-interp`: `scan_value`); the result is whether one matched.
    fn emit_value_plusargs(&mut self, vid: ValueId, fmt: &str, args: &[Arg]) -> Res<()> {
        let Some(Arg::Place(p)) = args.first() else {
            return unsup("$value$plusargs without a destination");
        };
        if matches!(p, Place::Concat(_)) {
            return unsup("$value$plusargs into a concatenation");
        }
        let pr = self.resolve(p)?;
        let conv = match (pr.pty, pr.val) {
            (Pty::T(t), _) if matches!(self.types().get(t), Type::String) => "text.clone()".into(),
            (_, true) => return unsup("$value$plusargs into a composite value"),
            (pty, false) => match self.pty_bits(pty) {
                Some(i) => format!(
                    "carcilator_rt::native::scanio::bits_from_text({}, conv, &text)",
                    i.width
                ),
                None => return unsup("$value$plusargs into a non-vector"),
            },
        };
        let n = self.fld(vid);
        let (yes, no) = if self.tv(vid).is_some() {
            (
                self.int_of(vid, "ops::flag(true)"),
                self.int_of(vid, "ops::flag(false)"),
            )
        } else if let Some((w, _)) = self.tq(vid) {
            let q = crate::fast::quad::qpath(w);
            (
                format!("{q}::from_bv(&ops::flag(true))"),
                format!("{q}::from_bv(&ops::flag(false))"),
            )
        } else {
            (
                "ops::flag(true)".to_string(),
                "ops::flag(false)".to_string(),
            )
        };
        let _ = writeln!(
            self.out,
            "match carcilator_rt::native::scanio::value_plusargs(k, {}) {{ Some((text, conv)) => {{ let _ = conv; let sv = {conv};",
            rust_str(fmt)
        );
        self.emit_store(p, "sv", WriteKind::Blocking)?;
        let _ = writeln!(self.out, "{n} = {yes}; }} None => {{ {n} = {no}; }} }}");
        Ok(())
    }

    /// The expression of a scanned token (conversion byte `conv`, bytes `text`) as the value
    /// of place `p` (`carc-interp`: `scan_value`).
    fn scan_value_expr(&mut self, p: &Place, what: &str, conv: &str, text: &str) -> Res<String> {
        if matches!(p, Place::Concat(_)) {
            return unsup(format!("{what} into a concatenation"));
        }
        let pr = self.resolve(p)?;
        match (pr.pty, pr.val) {
            (Pty::T(t), _) if matches!(self.types().get(t), Type::String) => {
                Ok(format!("{text}.to_vec()"))
            }
            (Pty::T(t), _) if matches!(self.types().get(t), Type::Real(_)) => Ok(format!(
                "carcilator_rt::native::scanio::real_from_text({conv}, {text})"
            )),
            (pty, _) => match self.pty_bits(pty) {
                Some(i) => Ok(format!(
                    "carcilator_rt::native::scanio::bits_from_text({}, {conv}, {text})",
                    i.width
                )),
                None => unsup(format!("{what} into a non-vector")),
            },
        }
    }

    /// Set the call's result from an `i64` expression.
    fn assign_i64(&mut self, vid: ValueId, x: &str) {
        let ty = self.body.values[vid].ty;
        let w = self.types().bits_info(ty).map_or(32, |i| i.width).max(1);
        let four = self
            .rtv(ty)
            .is_ok_and(|r| matches!(r, Rt::Bits { four: true, .. }));
        self.assign(
            vid,
            &format!("ops::fit(BitVec::from_i64({w}, {x}), {w}, {four})"),
        );
    }

    /// `$fgets(str, fd)`: the next line (with its newline) stored in the place; the result is
    /// the number of characters read (`carc-interp`: `Fgets`).
    fn emit_fgets(&mut self, vid: ValueId, args: &[Arg]) -> Res<()> {
        let (Some(Arg::Place(p)), Some(Arg::Val(fd))) = (args.first(), args.get(1)) else {
            return unsup("$fgets without a destination and a file");
        };
        let e = self.scan_value_expr(p, "$fgets", "b's'", "&line")?;
        let fd = format!("({}.to_u64().unwrap_or(0) as u32)", self.vn(*fd));
        let r = format!("fg{}", vid.index());
        let _ = writeln!(
            self.out,
            "let {r} = {{ let line = k.ctx.nfiles.fgets({fd}); let sv = {e};"
        );
        self.emit_store(p, "sv", WriteKind::Blocking)?;
        self.out.push_str("line.len() as i64 };\n");
        self.assign_i64(vid, &r);
        Ok(())
    }

    /// `$fread(var, fd)` into a scalar: `ceil(width / 8)` bytes, first byte most significant; a
    /// short read stores what came and fills the rest with zeros (`carc-interp`: `fread`). An
    /// unpacked-array destination (`$fread(mem, fd, start, count)`) is not generated natively.
    fn emit_fread(&mut self, vid: ValueId, args: &[Arg]) -> Res<()> {
        let (Some(Arg::Place(p)), Some(Arg::Val(fd))) = (args.first(), args.get(1)) else {
            return unsup("$fread without a destination and a file");
        };
        let pr = self.resolve(p)?;
        let Some(info) = (match pr.pty {
            Pty::T(t) if !pr.val => self.types().bits_info(t),
            _ => None,
        }) else {
            return self.emit_fread_mem(vid, p, fd, args);
        };
        if args.len() > 2 {
            return unsup("$fread of a vector with a start or count");
        }
        let nb = info.width.div_ceil(8) as usize;
        let e = self.scan_value_expr(p, "$fread", "b's'", "&bytes")?;
        let fd = format!("({}.to_u64().unwrap_or(0) as u32)", self.vn(*fd));
        let r = format!("fr{}", vid.index());
        let _ = writeln!(
            self.out,
            "let {r} = {{ let mut bytes = k.ctx.nfiles.read_bytes({fd}, {nb}); let n = bytes.len() as i64; if n > 0 {{ bytes.resize({nb}, 0); let sv = {e};"
        );
        self.emit_store(p, "sv", WriteKind::Blocking)?;
        self.out.push_str(" } n };\n");
        self.assign_i64(vid, &r);
        Ok(())
    }

    /// `$fread(mem, fd[, start[, count]])` into an unpacked array of vectors (21.3.4.4): the runtime
    /// reads the elements (`Files::fread_mem`), each is stored through the array place.
    fn emit_fread_mem(&mut self, vid: ValueId, p: &Place, fd: &ValueId, args: &[Arg]) -> Res<()> {
        let opt = |i: usize| match args.get(i) {
            Some(Arg::Val(v)) => format!("{}.to_i64(true)", self.vn(*v)),
            _ => "None".to_string(),
        };
        let (start, count) = (opt(2), opt(3));
        let nat = self.native_arr_var(p);
        let mut pr = match nat {
            Some(v) => self.native_elem(v)?,
            None => self.resolve(p)?,
        };
        let types = self.types();
        let Pty::T(t) = pr.pty else {
            return unsup("$fread into a non-array");
        };
        let (elem, (left, right)) = match types.get(t) {
            Type::Unpacked { elem, range } if !pr.val => (*elem, (range.left, range.right)),
            _ => return unsup("$fread into a memory or a non-vector"),
        };
        let Some(ei) = types.bits_info(elem) else {
            return unsup("$fread into an array of non-vectors");
        };
        let fdx = format!("({}.to_u64().unwrap_or(0) as u32)", self.vn(*fd));
        let n = self.next_label();
        let _ = writeln!(
            self.out,
            "let (fa{n}, ftotal{n}) = k.ctx.nfiles.fread_mem({fdx}, {}, {left}, {right}, {start}, {count});
for (ma{n}, mv{n}) in fa{n} {{",
            ei.width
        );
        pr.elems
            .push(format!("ops::upos(Some(ma{n}), {left}, {right})"));
        pr.pty = Pty::T(elem);
        let l = format!("p{}", self.next_label());
        let lines = pr.resolve_lines(&l);
        let nv = if pr.val {
            format!("Value::Bits(mv{n})")
        } else {
            format!("mv{n}")
        };
        let core = self.store_core(&pr, "nv");
        let dr = if pr.net.is_some() {
            "let dr = w.drv; "
        } else {
            ""
        };
        let _ = writeln!(
            self.out,
            "'{l}: {{ {lines} let nv = {nv}; {dr}{core} }}\n}}"
        );
        self.assign_i64(vid, &format!("ftotal{n} as i64"));
        Ok(())
    }

    /// `$fscanf(fd, fmt, places...)` and `$sscanf(str, fmt, places...)`: one scan of the input,
    /// each converted item stored into its place; the result counts the assignments, -1 when
    /// none was made and only blanks remain (`carc-interp`: `Fscanf`/`Sscanf`).
    fn emit_scanf(&mut self, vid: ValueId, fmt: &str, from_file: bool, args: &[Arg]) -> Res<()> {
        let Some(Arg::Val(src)) = args.first() else {
            return unsup("$fscanf/$sscanf without a source");
        };
        let places: Vec<&Place> = args
            .iter()
            .filter_map(|a| match a {
                Arg::Place(p) => Some(p),
                Arg::Val(_) => None,
            })
            .collect();
        let head = if from_file {
            let fd = format!("({}.to_u64().unwrap_or(0) as u32)", self.vn(*src));
            format!("let fd = {fd}; let (inp, at) = k.ctx.nfiles.rest(fd);")
        } else {
            format!("let inp = {};", self.str_bytes(*src)?)
        };
        let tail = if from_file {
            "k.ctx.nfiles.resume(fd, at + used as u64, used >= inp.len());"
        } else {
            ""
        };
        let r = format!("sc{}", vid.index());
        // the destination widths: `%u` and `%z` read as many bytes as the destination holds
        let mut widths = Vec::new();
        for p in &places {
            let w = match self.resolve(p) {
                Ok(pr) => self.pty_bits(pr.pty).map_or(0, |i| i.width),
                Err(_) => 0,
            };
            widths.push(w.to_string());
        }
        let widths = widths.join(", ");
        let _ = writeln!(
            self.out,
            "let {r} = {{ {head} let (items, used) = carcilator_rt::native::scanio::scan_w({fmt:?}.as_bytes(), &inp, &[{widths}]); {tail} let mut got = 0i64;"
        );
        for (j, p) in places.iter().enumerate() {
            let e = self.scan_value_expr(p, "$fscanf/$sscanf", "it.conv", "&it.text")?;
            let _ = writeln!(
                self.out,
                "if let Some(it) = items.get({j}) {{ let sv = {e};"
            );
            self.emit_store(p, "sv", WriteKind::Blocking)?;
            self.out.push_str(" got += 1; }\n");
        }
        self.out
            .push_str("carcilator_rt::native::scanio::scanf_result(got, &inp[used..]) };\n");
        self.assign_i64(vid, &r);
        Ok(())
    }

    /// `$readmemh`/`$readmemb(file, mem[, start[, finish]])` into an unpacked array of vectors:
    /// the runtime scans the file (`memio::readmem`, the interpreter's `read_mem`), then each
    /// element is stored through the array place with the generated model's ordinary store.
    fn emit_readmem(&mut self, hex: bool, lrm: bool, args: &[Arg]) -> Res<()> {
        let (Some(Arg::Val(file)), Some(Arg::Place(p))) = (args.first(), args.get(1)) else {
            return unsup("$readmem without a file and a memory");
        };
        let addr = |i: usize| match args.get(i) {
            Some(Arg::Val(v)) => format!("{}.to_i64(true)", self.vn(*v)),
            _ => "None".to_string(),
        };
        let (start, finish) = (addr(2), addr(3));
        let nat = self.native_arr_var(p);
        let mut pr = match nat {
            Some(v) => self.native_elem(v)?,
            None => self.resolve(p)?,
        };
        let types = self.types();
        let Pty::T(t) = pr.pty else {
            return unsup("$readmem target that is not an unpacked or associative array");
        };
        let (elem, assoc, (left, right)) = match types.get(t) {
            Type::Unpacked { elem, range } if !pr.val => (*elem, None, (range.left, range.right)),
            Type::Assoc { elem, key } => (*elem, Some(*key), (0, -1)),
            _ => return unsup("$readmem target that is not an unpacked or associative array"),
        };
        // Nested unpacked dimensions (`logic [7:0] ram [DEPTH][BYTES]`) are one flat memory in
        // row-major order, addressed from the outermost lowest index (`VL_READMEM_N` over
        // `arrayUnpackedElements`, the interpreter's `mem_leaves`).
        let mut dims: Vec<(i32, i32, TypeId)> = Vec::new();
        let mut leaf = elem;
        if assoc.is_none() {
            dims.push((left, right, elem));
            while let Type::Unpacked { elem: e, range } = types.get(leaf) {
                dims.push((range.left, range.right, *e));
                leaf = *e;
            }
        }
        let nested = dims.len() > 1;
        if nested && let Some(v) = nat {
            return unsup(format!(
                "$readmem into a multi-dimensional native array (NATARR:{v})"
            ));
        }
        let Some(ei) = types.bits_info(if nested { leaf } else { elem }) else {
            return unsup("$readmem target that is not an array of vectors");
        };
        let name = self.str_bytes(*file)?;
        let n = self.next_label();
        let lens: Vec<i64> = dims
            .iter()
            .map(|(l, r, _)| i64::from((l - r).unsigned_abs()) + 1)
            .collect();
        let (rd_left, rd_right) = if nested {
            let lo = left.min(right);
            let total: i64 = lens.iter().product();
            (lo, lo + i32::try_from(total - 1).unwrap_or(i32::MAX))
        } else {
            (left, right)
        };
        let _ = writeln!(
            self.out,
            "for (ma{n}, mv{n}) in carcilator_rt::native::memio::readmem(k, &{name}, {hex}, {start}, {finish}, {rd_left}, {rd_right}, {}, {}, {lrm}) {{",
            ei.width,
            assoc.is_some()
        );
        if nested {
            let lo = i64::from(left.min(right));
            // declared index of each dimension from the flat position, rightmost fastest
            let mut stride = 1i64;
            let mut idxs: Vec<String> = Vec::new();
            for ((l, r, _), len) in dims.iter().zip(&lens).rev() {
                let dlo = if lens.len() == idxs.len() + 1 {
                    // outermost: addresses start at its lowest index
                    lo
                } else {
                    i64::from((*l).min(*r))
                };
                idxs.push(format!(
                    "ops::upos(Some({dlo}i64 + (ma{n} - {lo}i64) / {stride}i64 % {len}i64), {l}, {r})"
                ));
                stride *= len;
            }
            idxs.reverse();
            for ((_, _, e), pos) in dims.iter().zip(idxs) {
                if pr.val {
                    pr.dsteps.push(format!("{pos}.map(Step::Elem)"));
                } else {
                    pr.elems.push(pos);
                    pr.val = is_val(types, *e);
                }
            }
        }
        match assoc {
            None if nested => {}
            None => pr
                .elems
                .push(format!("ops::upos(Some(ma{n}), {left}, {right})")),
            Some(key) => {
                let ki = key.and_then(|k| types.bits_info(k));
                let kw = match ki {
                    Some(i) => format!("Some(({}, {}))", i.width, i.four_state),
                    None => "None".to_string(),
                };
                let signed = ki.is_some_and(|i| i.signed);
                let kbits = ki.map_or(32, |i| i.width);
                let default = dflt(types, elem, crate::ty::x_init());
                pr.dsteps.push(format!(
                    "dynv::key_step(Value::Bits(BitVec::from_i64({kbits}, ma{n})), {kw}, {signed}, {default})"
                ));
            }
        }
        pr.pty = Pty::T(if nested { leaf } else { elem });
        let l = format!("p{}", self.next_label());
        let lines = pr.resolve_lines(&l);
        // Stored as scanned, not `fit` to the element's state count: the interpreter stores the
        // file's `x`/`z` digits even into a two-state element (`read_mem`).
        let nv = if pr.val {
            format!("Value::Bits(mv{n})")
        } else {
            format!("mv{n}")
        };
        let core = self.store_core(&pr, "nv");
        let dr = if pr.net.is_some() {
            "let dr = w.drv; "
        } else {
            ""
        };
        let _ = writeln!(
            self.out,
            "'{l}: {{ {lines} let nv = {nv}; {dr}{core} }}\n}}"
        );
        // A fatal `$readmem` error (`VL_FATAL_MT`) ends the process at once, as the interpreter does.
        let bail = self.bail();
        let _ = writeln!(self.out, "if k.stopped() {{ {bail} }}");
        Ok(())
    }

    /// `$writememh`/`$writememb(file, mem[, start[, finish]])` of an unpacked or associative
    /// array of vectors: the array is read as one value and the runtime writes the file
    /// (`memio::writemem`, the interpreter's `write_mem`).
    fn emit_writemem(&mut self, hex: bool, args: &[Arg]) -> Res<()> {
        let (Some(Arg::Val(file)), Some(Arg::Place(p))) = (args.first(), args.get(1)) else {
            return unsup("$writemem without a file and a memory");
        };
        let addr = |i: usize| match args.get(i) {
            Some(Arg::Val(v)) => format!("{}.to_i64(true)", self.vn(*v)),
            _ => "None".to_string(),
        };
        let (start, finish) = (addr(2), addr(3));
        let nat = self.native_arr_var(p);
        let pr = match nat {
            Some(v) => self.native_elem(v)?,
            None => self.resolve(p)?,
        };
        let types = self.types();
        let Pty::T(t) = pr.pty else {
            return unsup("$writemem source that is not an unpacked or associative array");
        };
        let (elem, (left, right)) = match types.get(t) {
            Type::Unpacked { elem, range } if !pr.val => (*elem, (range.left, range.right)),
            Type::Assoc { elem, .. } => (*elem, (0, -1)),
            _ => return unsup("$writemem source that is not an unpacked or associative array"),
        };
        if types.bits_info(elem).is_none() {
            if let Some(v) = nat {
                return unsup(format!(
                    "$writemem of a multi-dimensional native array (NATARR:{v})"
                ));
            }
            return unsup("$writemem source that is not an array of vectors");
        }
        let name = self.str_bytes(*file)?;
        if let Some(v) = nat {
            let Some((_, ew)) = pr.native else {
                return unsup(format!("$writemem of a native array (NATARR:{v})"));
            };
            let get = self.nat_bv(v, ew, &format!("w.sd.v{v}[d]"));
            let _ = writeln!(
                self.out,
                "{{ let get = |d: usize| w.sd.v{v}.get(d).map(|_| {get}); carcilator_rt::native::memio::writemem_native(k, &{name}, {hex}, {start}, {finish}, {left}, {right}, &get); }}"
            );
            return Ok(());
        }
        let mem = self.read_expr(p, t)?;
        let _ = writeln!(
            self.out,
            "{{ let mv = {mem}; carcilator_rt::native::memio::writemem(k, &{name}, {hex}, {start}, {finish}, {left}, {right}, &mv); }}"
        );
        Ok(())
    }

    fn emit_sys(&mut self, vid: ValueId, vd: &ValueDef, f: &SysFn, args: &[Arg]) -> Res<()> {
        let (file, line) = self.fileline(vd.loc);
        let out_w = self.types().bits_info(vd.ty).map_or(32, |i| i.width);
        if let SysFn::ReadMem { hex, lrm } = f {
            return self.emit_readmem(*hex, *lrm, args);
        }
        if let SysFn::WriteMem { hex } = f {
            return self.emit_writemem(*hex, args);
        }
        if let SysFn::ValuePlusargs { fmt } = f {
            return self.emit_value_plusargs(vid, fmt, args);
        }
        if let SysFn::SwitchSolve { n, member, edges } = f {
            let vals = Self::val_args(args)?;
            let list: Vec<String> = vals.iter().map(|v| format!("&{}", self.vn(*v))).collect();
            let es: Vec<String> = edges
                .iter()
                .map(|e| {
                    format!(
                        "({}u8, {}u8, {}u8, {}, {}u8, {})",
                        e.0, e.1, e.2, e.3, e.4, e.5
                    )
                })
                .collect();
            let e = format!(
                "net::switch_solve_bits({n}, {member}, &[{}], &[{}])",
                es.join(", "),
                list.join(", ")
            );
            self.assign(vid, &e);
            return Ok(());
        }
        if let SysFn::StrValue = f {
            let vals = Self::val_args(args)?;
            let Some(v) = vals.first() else {
                return unsup("strength value without an argument");
            };
            let e = format!("net::str_value_bits(&{})", self.vn(*v));
            self.assign(vid, &e);
            return Ok(());
        }
        if let SysFn::NetStrength { charge } = f {
            return self.emit_net_strength(vid, args, *charge);
        }
        match f {
            SysFn::Fgets => return self.emit_fgets(vid, args),
            SysFn::Fread => return self.emit_fread(vid, args),
            SysFn::Fscanf { fmt } => return self.emit_scanf(vid, fmt, true, args),
            SysFn::Sscanf { fmt } => return self.emit_scanf(vid, fmt, false, args),
            _ => {}
        }
        let vals = Self::val_args(args)?;
        let unit = self.unit();
        let scope = rust_str(&self.cx.scope);
        match f {
            SysFn::Display { kind, fmt, fd } => {
                let (fdx, rest) = if *fd {
                    let Some(first) = vals.first() else {
                        return unsup("file display without a descriptor");
                    };
                    (format!("{}.to_u64()", self.vn(*first)), &vals[1..])
                } else {
                    ("None".to_string(), &vals[..])
                };
                if matches!(
                    kind,
                    carc_ir::DisplayKind::Strobe | carc_ir::DisplayKind::Monitor
                ) {
                    return self.emit_postponed_display(vid, *kind, fmt, &fdx, rest);
                }
                let a = self.fmt_args(rest)?;
                let nl = if *kind == carc_ir::DisplayKind::Display {
                    "s.push(b'\\n');"
                } else {
                    ""
                };
                // the plain `$display`/`$write` keeps its direct form (descriptor-free designs generate what
                // they always did); a descriptor goes through `Kernel::emit` (21.3.1)
                let sink = if fdx == "None" {
                    "match None { None | Some(1) => k.ctx.print(&s), Some(2) => { let _ = std::io::Write::write_all(&mut std::io::stderr(), &s); } Some(n) => k.ctx.nfiles.write(n as u32, &s) }".to_string()
                } else {
                    format!("k.emit({fdx}, &s);")
                };
                let _ = writeln!(
                    self.out,
                    "{{ let mut s = render(&k.ctx, {}, &{a}, {unit}, \"\", {scope}); {nl} {sink} }}",
                    rust_str(fmt)
                );
            }
            SysFn::MonitorOn => self.out.push_str("k.monitor_on();\n"),
            SysFn::MonitorOff => self.out.push_str("k.monitor_off();\n"),
            SysFn::Time | SysFn::STime => {
                let tf = self.tf().max(1);
                let e = format!("BitVec::from_u64({out_w}, (k.ctx.time + {tf}u64 / 2) / {tf}u64)");
                self.assign(vid, &e);
            }
            SysFn::RealTime => {
                let tf = self.tf().max(1);
                let e = format!("k.ctx.time as f64 / {tf}u64 as f64");
                self.assign(vid, &e);
            }
            SysFn::Urandom if !vals.is_empty() => {
                let e = format!(
                    "BitVec::from_u64({out_w}, u64::from(k.ctx.urandom_seeded_ii({}.to_u64().unwrap_or(0) as u32)))",
                    self.vn(vals[0])
                );
                self.assign(vid, &e);
            }
            SysFn::Random | SysFn::Urandom => {
                let e = format!("BitVec::from_u64({out_w}, u64::from(k.ctx.random_i()))");
                self.assign(vid, &e);
            }
            SysFn::RngEnsure => {
                let Some(a) = vals.first() else {
                    // no operand: the RNG of an object being constructed (18.14.3)
                    self.assign(vid, "k.ctx.rng_new()");
                    return Ok(());
                };
                let a = self.str_bytes(*a)?;
                self.assign(vid, &format!("k.ctx.rng_ensure(&{a})"));
            }
            SysFn::RngSet => {
                let (Some(a), Some(b)) = (vals.first(), vals.get(1)) else {
                    return unsup("rng_set without states");
                };
                let (a, b) = (self.str_bytes(*a)?, self.str_bytes(*b)?);
                self.assign(vid, &format!("k.ctx.rng_set(&{a}, &{b})"));
            }
            SysFn::StreamPack { slice } => {
                let mut e = String::from("{ let mut o = carcilator_rt::stream::new(); ");
                for v in vals {
                    let n = self.vn(v);
                    match self.rtv(self.body.values[v].ty)? {
                        Rt::Bits { .. } => e.push_str(&format!(
                            "carcilator_rt::stream::push_native(&mut o, &{n}); "
                        )),
                        Rt::Str => e.push_str(&format!(
                            "carcilator_rt::stream::push_bytes(&mut o, &{n}); "
                        )),
                        Rt::Dyn => e.push_str(&format!(
                            "carcilator_rt::stream::flatten_native(&{n}, &mut o); "
                        )),
                        _ => return unsup("streaming of this operand type"),
                    }
                }
                e.push_str(&format!(
                    "carcilator_rt::stream::reorder(&o, {slice}u32) }}"
                ));
                self.assign(vid, &e);
            }
            SysFn::StreamReorder { slice } => {
                let Some(a) = vals.first() else {
                    return unsup("stream_reorder operand");
                };
                let a = self.str_bytes(*a)?;
                self.assign(
                    vid,
                    &format!("carcilator_rt::stream::reorder(&{a}, {slice}u32)"),
                );
            }
            SysFn::StreamTake { off, w } => {
                let Some(a) = vals.first() else {
                    return unsup("stream_take operand");
                };
                let a = self.str_bytes(*a)?;
                self.assign(
                    vid,
                    &format!(
                        "BitVec::from_planes({w}, &carcilator_rt::stream::take(&{a}, {off}u64, {w}u32), &[])"
                    ),
                );
            }
            SysFn::StreamArr { off, w, dims } => {
                let Some(a) = vals.first() else {
                    return unsup("stream_arr operand");
                };
                let a = self.str_bytes(*a)?;
                self.assign(
                    vid,
                    &format!(
                        "carcilator_rt::stream::array_native(&{a}, {off}u64, {w}u32, &{dims:?})"
                    ),
                );
            }
            SysFn::StreamArrN { off, w } => {
                let (Some(a), Some(n)) = (vals.first(), vals.get(1)) else {
                    return unsup("stream_arr_n operands");
                };
                let a = self.str_bytes(*a)?;
                let n = self.vn(*n);
                self.assign(
                    vid,
                    &format!(
                        "carcilator_rt::stream::array_n_native(&{a}, {off}u64, {w}u32, {n}.low_u64())"
                    ),
                );
            }
            SysFn::StreamSkip { off } => {
                let (Some(a), Some(n)) = (vals.first(), vals.get(1)) else {
                    return unsup("stream_skip operands");
                };
                let a = self.str_bytes(*a)?;
                let n = self.vn(*n);
                self.assign(
                    vid,
                    &format!("carcilator_rt::stream::skip(&{a}, {off}u64 + {n}.low_u64())"),
                );
            }
            SysFn::ObjCopy => {
                let Some(a) = vals.first() else {
                    return unsup("obj_copy operand");
                };
                let n = self.vn(vid);
                let src = self.vn(*a);
                let bail = self.bail();
                let _ = writeln!(
                    self.out,
                    "{n} = match dynv::copy_object(&{src}) {{ Ok(c) => c, Err(m) => {{ k.fail(m.to_string()); {bail} }} }};"
                );
            }
            SysFn::ObjId => {
                let Some(a) = vals.first() else {
                    return unsup("obj_id operand");
                };
                let e = format!(
                    "BitVec::from_u64({out_w}, match &{} {{ Value::Handle(Some(o)) => std::rc::Rc::as_ptr(o) as usize as u64, _ => 0 }})",
                    self.vn(*a)
                );
                self.assign(vid, &e);
            }
            SysFn::ArrEq => {
                let (Some(a), Some(b)) = (vals.first(), vals.get(1)) else {
                    return unsup("arr_eq operands");
                };
                let e = format!(
                    "BitVec::from_u64({out_w}, u64::from({} == {}))",
                    self.vn(*a),
                    self.vn(*b)
                );
                self.assign(vid, &e);
            }
            SysFn::StreamStr => {
                let Some(a) = vals.first() else {
                    return unsup("stream_str operand");
                };
                let a = self.str_bytes(*a)?;
                self.assign(vid, &format!("carcilator_rt::stream::to_bytes(&{a})"));
            }
            SysFn::RandPack => {
                let mut e = String::from("{ let mut o: Vec<u8> = Vec::new(); ");
                for v in vals {
                    let n = self.vn(v);
                    match self.rtv(self.body.values[v].ty)? {
                        Rt::Dyn => e.push_str(&format!(
                            "carcilator_rt::randomize::rand_pack_native_arr(&mut o, &{n}); "
                        )),
                        _ => e.push_str(&format!(
                            "carcilator_rt::randomize::rand_pack_into(&mut o, {n}.val_plane(), {n}.width()); "
                        )),
                    }
                }
                e.push_str("o }");
                self.assign(vid, &e);
            }
            SysFn::RandSolve { class } => {
                if vals.len() < 5 {
                    return unsup("rand_solve operands");
                }
                let s = |i: usize, me: &Self| me.str_bytes(vals[i]);
                let (rng, rc, args, inl, iargs) = (
                    s(0, self)?,
                    s(1, self)?,
                    s(2, self)?,
                    s(3, self)?,
                    s(4, self)?,
                );
                let e = format!(
                    "{{ let inl = String::from_utf8_lossy(&{inl}).into_owned(); k.ctx.rand_solve({class:?}, &inl, &{rng}, &{rc}, &{args}, &{iargs}) }}"
                );
                self.assign(vid, &e);
            }
            SysFn::RandOut(k) => {
                let Some(a) = vals.first() else {
                    return unsup("rand_out without a result");
                };
                let a = self.str_bytes(*a)?;
                let e = match k {
                    carc_ir::RandOut::Ok => {
                        format!(
                            "BitVec::from_u64({out_w}, u64::from(carcilator_rt::randomize::rand_out_ok(&{a})))"
                        )
                    }
                    carc_ir::RandOut::State(w) => {
                        format!("carcilator_rt::randomize::rand_out_state(&{a}, {w}u8)")
                    }
                    carc_ir::RandOut::Arr { idx, w } => format!(
                        "carcilator_rt::randomize::rand_out_arr_native(&{a}, {idx}usize, {w}u32)"
                    ),
                    carc_ir::RandOut::Val { off, w } => format!(
                        "BitVec::from_planes({w}, &carcilator_rt::randomize::rand_out_val(&{a}, {off}usize, {w}u32), &[])"
                    ),
                };
                self.assign(vid, &e);
            }
            SysFn::RandMode { set } => {
                let (Some(st), Some(idx)) = (vals.first(), vals.get(1)) else {
                    return unsup("rand_mode operands");
                };
                let st = self.str_bytes(*st)?;
                let idx = format!("({}.to_u64().unwrap_or(0) as usize)", self.vn(*idx));
                let e = if *set {
                    let Some(on) = vals.get(2) else {
                        return unsup("rand_mode value");
                    };
                    format!(
                        "carcilator_rt::randomize::rand_mode_set(&{st}, {idx}, {}.to_u64().unwrap_or(0) != 0)",
                        self.vn(*on)
                    )
                } else {
                    format!(
                        "BitVec::from_u64({out_w}, u64::from(carcilator_rt::randomize::rand_mode_get(&{st}, {idx})))"
                    )
                };
                self.assign(vid, &e);
            }
            SysFn::ProcRandstate => self.assign(vid, "k.ctx.proc_randstate()"),
            SysFn::ProcSetRandstate => {
                let Some(a) = vals.get(1) else {
                    return unsup("set_randstate without a state");
                };
                let a = self.str_bytes(*a)?;
                let _ = writeln!(self.out, "k.ctx.proc_set_randstate(&{a});");
            }
            SysFn::ProcSrandom => {
                let Some(a) = vals.get(1) else {
                    return unsup("srandom without a seed");
                };
                let _ = writeln!(
                    self.out,
                    "k.ctx.proc_srandom({}.to_u64().unwrap_or(0) as u32 as i32);",
                    self.vn(*a)
                );
            }
            SysFn::RngSeed => {
                let Some(a) = vals.first() else {
                    return unsup("rng_seed without a seed");
                };
                let e = format!(
                    "carcilator_rt::Context::rng_seed({}.to_u64().unwrap_or(0) as u32 as i32)",
                    self.vn(*a)
                );
                self.assign(vid, &e);
            }
            SysFn::RandReset {
                scope,
                salt,
                assign,
            } => {
                let e = format!(
                    "{{ let w = k.ctx.scoped_rand_bits({out_w}, carcilator_rt::rand::murmur64_hash({scope:?}), {salt}u64, {assign}); BitVec::from_planes({out_w}, &w, &[]) }}"
                );
                self.assign(vid, &e);
            }
            SysFn::UrandomRange => {
                let arg = |i: usize| {
                    vals.get(i).map_or("0u32".to_string(), |v| {
                        format!("({}.to_u64().unwrap_or(0) as u32)", self.vn(*v))
                    })
                };
                let e = format!(
                    "BitVec::from_u64({out_w}, u64::from(k.ctx.urandom_range_i({}, {})))",
                    arg(0),
                    arg(1)
                );
                self.assign(vid, &e);
            }
            SysFn::Dist(kind) => {
                let arg = |i: usize| {
                    vals.get(i).map_or("0u32".to_string(), |v| {
                        format!("({}.to_u64().unwrap_or(0) as u32)", self.vn(*v))
                    })
                };
                let e = format!(
                    "BitVec::from_u64({out_w}, carcilator_rt::probdist::dist_packed({}u8, {}, {}, {}))",
                    kind.code(),
                    arg(0),
                    arg(1),
                    arg(2)
                );
                self.assign(vid, &e);
            }
            SysFn::FinishLevel(l) => self
                .out
                .push_str(&format!("k.ctx.set_finish_level({l});\n")),
            SysFn::Finish { .. } | SysFn::Stop { .. } => {
                let stop = matches!(f, SysFn::Stop { .. });
                // In a loop Verilator leaves the loop (it tests `gotFinish`), so the process
                // ends at once; elsewhere the straight-line code after `$finish` still runs.
                if self.asyn
                    && self.in_fork
                    && !stop
                    && matches!(self.mode, Mode::Process)
                    && std::env::var_os("CARC_NO_FORK_FINISH").is_none()
                {
                    // the branch ends here and does not count for its `join`
                    let _ = writeln!(
                        self.out,
                        "k.finish({}, {line}, false); k.finish_in_fork(tc.tid); k.end(tc.tid); {}",
                        rust_str(&file),
                        self.bail()
                    );
                } else if self.on_cycle && matches!(self.mode, Mode::Process) {
                    let _ = writeln!(
                        self.out,
                        "if k.finish({}, {line}, {stop}) {{ k.end(tc.tid); return; }}",
                        rust_str(&file)
                    );
                } else {
                    let _ = writeln!(self.out, "k.finish({}, {line}, {stop});", rust_str(&file));
                }
            }
            SysFn::AssertCtl { directives } => {
                let arg = |i: usize| {
                    vals.get(i).map_or("0u32".to_string(), |v| {
                        format!("({}.low_u64() as u32)", self.vn(*v))
                    })
                };
                if vals.len() > 2 {
                    // a scope list (20.11): the levels, then the targets' hierarchical paths
                    let targets: Vec<String> = vals[3..]
                        .iter()
                        .map(|v| format!("String::from_utf8_lossy(&{}).into_owned()", self.vn(*v)))
                        .collect();
                    let _ = writeln!(
                        self.out,
                        "k.ctx.assert_ctl_scoped({}, {}, {directives}, {}, vec![{}]);",
                        arg(0),
                        arg(1),
                        arg(2),
                        targets.join(", ")
                    );
                } else {
                    let _ = writeln!(
                        self.out,
                        "k.ctx.assert_ctl({}, {}, {directives});",
                        arg(0),
                        arg(1)
                    );
                }
            }
            SysFn::AssertCtlGet {
                query,
                types,
                directives,
                label,
            } => {
                // a design with a scoped control asks for the state of its own instance and label
                let get = if self.cx.d.assert_scoped {
                    format!(
                        "k.ctx.assert_ctl_get_at(carcilator_rt::assertctl::AssertQuery::{query:?}, {types}, {directives}, {}, {label:?})",
                        rust_str(&self.cx.scope)
                    )
                } else {
                    format!(
                        "k.ctx.assert_ctl_get(carcilator_rt::assertctl::AssertQuery::{query:?}, {types}, {directives})"
                    )
                };
                if let Some((w, _)) = self.tv(vid) {
                    // an integer result: no `BitVec` to build and drop per query
                    let e = format!("(u64::from({get}) as {})", crate::fast::ty(w));
                    self.assign_t(vid, &e);
                } else {
                    let e = format!("BitVec::from_u64({out_w}, u64::from({get}))");
                    self.assign(vid, &e);
                }
            }
            SysFn::StopIgnored => {
                let e = format!(
                    "ops::flag(k.ctx.stop_ignored(FileLine::new({}, {line})))",
                    rust_str(&file)
                );
                self.assign(vid, &e);
            }
            SysFn::Severity { sev, fmt } => {
                let a = self.fmt_args(&vals)?;
                let msg = format!(
                    "String::from_utf8_lossy(&render(&k.ctx, {}, &{a}, {unit}, \"\", {scope})).into_owned()",
                    rust_str(fmt)
                );
                let fl = format!("FileLine::new({}, {line})", rust_str(&file));
                let act = match sev {
                    Severity::Fatal => format!("k.stop_run({}, {line}, &msg);", rust_str(&file)),
                    Severity::Error => format!("k.ctx.print_warn_error(\"%Error\", {fl}, &msg);"),
                    Severity::Warning => {
                        format!("k.ctx.print_warn_error(\"%Warning\", {fl}, &msg);")
                    }
                    Severity::Info => format!("k.ctx.print_warn_error(\"-Info\", {fl}, &msg);"),
                };
                let _ = writeln!(self.out, "{{ let msg = {msg}; {act} }}");
            }
            SysFn::Clog2 => {
                let e = match vals.first() {
                    Some(v) => format!("{}.clog2().resize({out_w})", self.vn(*v)),
                    None => format!("BitVec::from_u64({out_w}, 0)"),
                };
                self.assign(vid, &e);
            }
            SysFn::CountBits { set } => {
                let Some(v) = vals.first() else {
                    return unsup("$countbits without an argument");
                };
                let e = format!(
                    "BitVec::from_u64({out_w}, u64::from({}.count_bits({set}u8)))",
                    self.vn(*v)
                );
                self.assign(vid, &e);
            }
            SysFn::CountOnes | SysFn::OneHot | SysFn::OneHot0 | SysFn::IsUnknown => {
                let Some(v) = vals.first() else {
                    return unsup("system function without an argument");
                };
                let a = self.vn(*v);
                let e = match f {
                    SysFn::CountOnes => {
                        format!("BitVec::from_u64({out_w}, u64::from({a}.count_ones()))")
                    }
                    SysFn::OneHot => format!("ops::flag({a}.onehot())"),
                    SysFn::OneHot0 => format!("ops::flag({a}.onehot0())"),
                    _ => format!("ops::flag({a}.has_unknown())"),
                };
                self.assign(vid, &e);
            }
            SysFn::SFormatF { fmt } => {
                let a = self.fmt_args(&vals)?;
                let e = format!(
                    "render(&k.ctx, {}, &{a}, {unit}, \"\", {scope})",
                    rust_str(fmt)
                );
                self.assign(vid, &e);
            }
            SysFn::TestPlusargs => {
                let Some(s) = vals.first() else {
                    return unsup("$test$plusargs without an argument");
                };
                let s = self.str_bytes(*s)?;
                let e = format!("ops::flag(carcilator_rt::native::scanio::test_plusargs(k, &{s}))");
                self.assign(vid, &e);
            }
            SysFn::Fopen => {
                let Some(name) = vals.first() else {
                    return unsup("$fopen without a name");
                };
                let name = self.str_bytes(*name)?;
                let mode = match vals.get(1) {
                    Some(m) => format!(
                        "String::from_utf8_lossy(&{}).into_owned()",
                        self.str_bytes(*m)?
                    ),
                    None => String::new(),
                };
                let open = if mode.is_empty() {
                    format!("k.ctx.nfiles.open_mcd(&String::from_utf8_lossy(&{name}))")
                } else {
                    format!("k.ctx.nfiles.open(&String::from_utf8_lossy(&{name}), &{mode})")
                };
                let e = format!(
                    "ops::fit(BitVec::from_u64({w}, u64::from({open})), {w}, {four})",
                    w = out_w.max(1),
                    four = self
                        .rtv(vd.ty)
                        .is_ok_and(|r| matches!(r, Rt::Bits { four: true, .. })),
                );
                self.assign(vid, &e);
            }
            SysFn::Ferror => {
                let e = format!(
                    "ops::fit(BitVec::from_i64({}, i64::from(k.ctx.nfiles.last_errno)), {}, false)",
                    out_w.max(1),
                    out_w.max(1)
                );
                self.assign(vid, &e);
            }
            SysFn::FerrorMsg => {
                self.assign(
                    vid,
                    "if k.ctx.nfiles.last_errno == 0 { Vec::new() } else { carcilator_rt::native::fileio::strerror(k.ctx.nfiles.last_errno).into_bytes() }",
                );
            }
            SysFn::Fclose | SysFn::Fflush => {
                if let Some(fd) = vals.first() {
                    let m = if matches!(f, SysFn::Fclose) {
                        "close"
                    } else {
                        "fflush"
                    };
                    let a = self.vn(*fd);
                    let _ = writeln!(
                        self.out,
                        "if let Some(n) = {a}.to_u64() {{ k.ctx.nfiles.{m}(n as u32); }}"
                    );
                }
            }
            SysFn::Feof
            | SysFn::Fgetc
            | SysFn::Ftell
            | SysFn::Ungetc
            | SysFn::Fseek
            | SysFn::Rewind => {
                let ia = |i: usize| {
                    vals.get(i).map_or("0u32".to_string(), |v| {
                        format!("({}.to_u64().unwrap_or(0) as u32)", self.vn(*v))
                    })
                };
                let x = match f {
                    SysFn::Feof => format!("i64::from(k.ctx.nfiles.feof({}))", ia(0)),
                    SysFn::Fgetc => format!("k.ctx.nfiles.fgetc({})", ia(0)),
                    SysFn::Ftell => format!("k.ctx.nfiles.ftell({})", ia(0)),
                    SysFn::Ungetc => format!("k.ctx.nfiles.ungetc({}, {})", ia(1), ia(0)),
                    SysFn::Rewind => format!("k.ctx.nfiles.fseek({}, 0, Some(0))", ia(0)),
                    _ => {
                        let off = vals.get(1).map_or("0i64".to_string(), |v| {
                            format!("{}.to_i64(true).unwrap_or(0)", self.vn(*v))
                        });
                        let org = vals
                            .get(2)
                            .map_or("None".to_string(), |v| format!("{}.to_u64()", self.vn(*v)));
                        format!("k.ctx.nfiles.fseek({}, {off}, {org})", ia(0))
                    }
                };
                let four = self
                    .rtv(vd.ty)
                    .is_ok_and(|r| matches!(r, Rt::Bits { four: true, .. }));
                let w = out_w.max(1);
                let e = format!("ops::fit(BitVec::from_i64({w}, {x}), {w}, {four})");
                self.assign(vid, &e);
            }
            SysFn::Timeformat => {
                let n = |i: usize| {
                    vals.get(i).map_or("None".to_string(), |v| {
                        format!("{}.to_u64().map(|x| x as i32)", self.vn(*v))
                    })
                };
                let units = vals.first().map_or("None".to_string(), |v| {
                    format!("{}.to_i64(true).map(|x| x as i32)", self.vn(*v))
                });
                let suffix = match vals.get(2) {
                    Some(v) => format!(
                        "Some(String::from_utf8_lossy(&{}).into_owned())",
                        self.str_bytes(*v)?
                    ),
                    None => "None".to_string(),
                };
                let _ = writeln!(
                    self.out,
                    "k.ctx.timeformat({units}, {}, {suffix}.as_deref(), {});",
                    n(1),
                    n(3)
                );
            }
            SysFn::PrintTimescale(paren) => {
                let name = self.cx.def().name.as_str();
                let name = if *paren {
                    format!("({name})")
                } else {
                    name.to_string()
                };
                let text = format!(
                    "Time scale of {} is {} / {}\n",
                    // the module's own name (V3LinkParse.cpp:1049: `nodep->name(m_modp->name())`)
                    name,
                    scale_str(unit),
                    scale_str(i32::from(if *paren {
                        self.cx.def().time_precision.0
                    } else {
                        self.cx.d.timescale.precision.0
                    })),
                );
                let _ = writeln!(self.out, "k.ctx.print({}.as_bytes());", rust_str(&text));
            }
            SysFn::Ignored(n) if n.starts_with("systf\u{1}") => {
                // A user system task/function (`--vpi`): the VPI layer runs its `calltf` with
                // the argument values; the function value is its `vpi_put_value` on the call.
                let site = n.rsplit('\u{1}').next().unwrap_or("0");
                let a: Vec<String> = vals
                    .iter()
                    .map(|v| format!("{}.clone()", self.vn(*v)))
                    .collect();
                let e = format!(
                    "ops::fit(carcilator_rt::native::vpi::systf_call({site}, {scope}, &[{}]), {w}, {four})",
                    a.join(", "),
                    w = out_w.max(1),
                    four = self
                        .rtv(vd.ty)
                        .is_ok_and(|r| matches!(r, Rt::Bits { four: true, .. })),
                );
                self.assign(vid, &e);
            }
            SysFn::Ignored(n) if n.starts_with("vpiassert\u{1}") => {
                // An assertion event or control query of the VPI layer (`--vpi`, 39.4/39.5).
                let mut it = n.split('\u{1}').skip(1);
                let obj = it.next().unwrap_or("0");
                let what = it.next().unwrap_or("e0");
                let code = &what[1..];
                if what.starts_with('e') {
                    let _ = writeln!(
                        self.out,
                        "carcilator_rt::native::vpi::assert_event({scope}, {obj}, {code});"
                    );
                } else {
                    let call = format!(
                        "u64::from(carcilator_rt::native::vpi::assert_query({scope}, {obj}, {code}))"
                    );
                    if let Some((w, _)) = self.tv(vid) {
                        self.assign_t(vid, &format!("({call} as {})", crate::fast::ty(w)));
                    } else {
                        self.assign(vid, &format!("BitVec::from_u64({out_w}, {call})"));
                    }
                }
            }
            SysFn::Ignored(_) => {}
            SysFn::DumpFile => {
                let name = match vals.first() {
                    Some(c) => self.str_bytes(*c)?,
                    // 21.7.1.1: the file name defaults to "dump.vcd".
                    None => "b\"dump.vcd\".to_vec()".to_string(),
                };
                let _ = writeln!(
                    self.out,
                    "k.ctx.dumpfile = String::from_utf8_lossy(&{name}).into_owned();"
                );
            }
            SysFn::DumpVars {
                lrm: true, targets, ..
            } => {
                if self.cx.trace_fmt.is_none() {
                    return unsup("$dumpvars in a model built without a trace table");
                }
                let levels = match vals.first() {
                    Some(v) => format!("({}.low_u64() as u32)", self.vn(*v)),
                    None => "0u32".to_string(),
                };
                let ts: Vec<String> = targets.iter().map(|t| rust_str(t)).collect();
                let _ = writeln!(
                    self.out,
                    "k.lrm_vars(lrm_table(), {levels}, &[{}]);",
                    ts.join(", ")
                );
            }
            SysFn::DumpPorts { targets, file } => {
                if self.cx.trace_fmt.is_none() {
                    return unsup("$dumpports in a model built without a trace table");
                }
                let scope = match vals.first() {
                    Some(c) => self.str_bytes(*c)?,
                    None => "b\"\".to_vec()".to_string(),
                };
                let fname = match vals.get(1).filter(|_| *file) {
                    Some(c) => self.str_bytes(*c)?,
                    None => "b\"\".to_vec()".to_string(),
                };
                let ts: Vec<String> = targets.iter().map(|t| rust_str(t)).collect();
                let _ = writeln!(
                    self.out,
                    "k.ports_open(lrm_table(), &[{}], &String::from_utf8_lossy(&{scope}), &String::from_utf8_lossy(&{fname}));",
                    ts.join(", ")
                );
            }
            SysFn::DumpPortsCtl { op, file } => {
                let o = match op {
                    DumpOp::Off => "Off".to_string(),
                    DumpOp::On => "On".to_string(),
                    DumpOp::All => "All".to_string(),
                    DumpOp::Flush => "Flush".to_string(),
                    DumpOp::Limit => match vals.first() {
                        Some(v) => format!("Limit({}.low_u64())", self.vn(*v)),
                        None => "Limit(0)".to_string(),
                    },
                };
                let first = usize::from(*op == DumpOp::Limit);
                let f = match vals.get(first).filter(|_| *file) {
                    Some(c) => format!(
                        "Some(String::from_utf8_lossy(&{}).into_owned())",
                        self.str_bytes(*c)?
                    ),
                    None => "None::<String>".to_string(),
                };
                let _ = writeln!(
                    self.out,
                    "k.ports_ctl(carcilator_rt::lrm_dump::PortsOp::{o}, ({f}).as_deref());"
                );
            }
            SysFn::DumpCtl(op) => {
                let r = match op {
                    DumpOp::Off => "Off".to_string(),
                    DumpOp::On => "On".to_string(),
                    DumpOp::All => "All".to_string(),
                    DumpOp::Flush => "Flush".to_string(),
                    DumpOp::Limit => match vals.first() {
                        Some(v) => format!("Limit({}.low_u64())", self.vn(*v)),
                        None => "Limit(0)".to_string(),
                    },
                };
                let _ = writeln!(
                    self.out,
                    "k.lrm_ctl(carcilator_rt::native::trace::Req::{r});"
                );
            }
            SysFn::DumpVars { trace, .. } => match (*trace, self.cx.trace_fmt) {
                // `_traceDumpOpen`: the dumper opens on the first `$dumpvars` and dumps at the end
                // of every eval from then on.
                (true, Some(fmt)) => {
                    let _ = writeln!(
                        self.out,
                        "k.dump_vars(trace_table(), carcilator_rt::native::trace::Format::{fmt});"
                    );
                }
                (true, None) => return unsup("$dumpvars in a model built without a trace table"),
                (false, _) => {
                    let msg = format!(
                        "-Info: {file}:{line}: $dumpvar ignored, as Verilated without --trace\n"
                    );
                    let _ = writeln!(self.out, "k.ctx.print({}.as_bytes());", rust_str(&msg));
                }
            },
            SysFn::Cov { op, text } => {
                let args = vals
                    .iter()
                    .map(|v| {
                        let n = self.vn(*v);
                        format!("carcilator_rt::cov::limbs_u128({n}.val_plane(), {n}.unk_plane())")
                    })
                    .collect::<Vec<_>>()
                    .join(", ");
                let call = format!(
                    "k.ctx.cov.exec_at({op}, {}, &[{args}], {})",
                    rust_str(text),
                    rust_str(&self.cx.scope)
                );
                match self.rtv(vd.ty) {
                    Ok(Rt::Real) => {
                        let e = format!(
                            "match {call} {{ carcilator_rt::cov::Ret::Real(r) => r, _ => 0.0 }}"
                        );
                        self.assign(vid, &e);
                    }
                    Ok(Rt::Str) => {
                        let e = format!(
                            "match {call} {{ carcilator_rt::cov::Ret::Str(s) => s.into_bytes(), _ => Vec::new() }}"
                        );
                        self.assign(vid, &e);
                    }
                    Ok(Rt::Bits { .. }) => {
                        let e = format!(
                            "BitVec::from_u64({out_w}, match {call} {{ carcilator_rt::cov::Ret::Int(n) => n, _ => 0 }})"
                        );
                        self.assign(vid, &e);
                    }
                    _ => {
                        let _ = writeln!(self.out, "let _ = {call};");
                    }
                }
            }
            SysFn::ProgExit => {
                if !matches!(self.mode, Mode::Process) {
                    return unsup("$exit outside a process body");
                }
                let _ = writeln!(self.out, "if k.prog_exit(tc.tid) {{ {} }}", self.bail());
            }
            SysFn::ProcSelf => {
                let Some(a) = vals.first() else {
                    return unsup("process::self without an object");
                };
                let e = format!("k.proc_self(&{})", self.vn(*a));
                self.assign(vid, &e);
            }
            SysFn::ProcStatus => {
                let Some(a) = vals.first() else {
                    return unsup("process status without an object");
                };
                let e = format!("BitVec::from_u64({out_w}, k.proc_status(&{}))", self.vn(*a));
                self.assign(vid, &e);
            }
            SysFn::ProcSuspend | SysFn::ProcResume => {
                let Some(a) = vals.first() else {
                    return unsup("process suspend/resume without an object");
                };
                let m = if matches!(f, SysFn::ProcSuspend) {
                    "proc_suspend"
                } else {
                    "proc_resume"
                };
                let _ = writeln!(self.out, "k.{m}(&{});", self.vn(*a));
            }
            SysFn::ProcKill => {
                let Some(a) = vals.first() else {
                    return unsup("process kill without an object");
                };
                let _ = writeln!(self.out, "k.proc_kill(&{});", self.vn(*a));
            }
            SysFn::System => {
                // The command's output must follow what the simulation printed so far.
                let cmd = match vals.first() {
                    Some(c) => self.str_bytes(*c)?,
                    None => "Vec::<u8>::new()".to_string(),
                };
                let r = format!("sy{}", vid.index());
                let _ = writeln!(
                    self.out,
                    "let {r} = {{ k.ctx.flush(); std::process::Command::new(\"sh\").args([\"-c\", &String::from_utf8_lossy(&{cmd})]).status().ok().and_then(|s| s.code()).unwrap_or(-1) }};"
                );
                self.assign_i64(vid, &format!("i64::from({r})"));
            }
            other => return unsup(sys_name_unsup(other)),
        }
        Ok(())
    }

    // ---------------------------------------------------------------------------------
    // Terminators and the block loop
    // ---------------------------------------------------------------------------------

    fn goto(b: carc_ir::BlockId) -> String {
        format!("blk = {}; continue 'run;", b.index())
    }

    fn emit_term(&mut self, blk: &Block, mode: Mode) -> Res<()> {
        let loc = blk.term_loc;
        match &blk.term {
            Terminator::Jump(t) => {
                let _ = writeln!(self.out, "{}", Self::goto(*t));
            }
            Terminator::Branch {
                cond,
                then_,
                else_,
                x_is,
            } => {
                let x = match x_is {
                    XBranch::Else => else_,
                    XBranch::Then => then_,
                };
                if self.tv(*cond).is_some() {
                    let _ = writeln!(
                        self.out,
                        "blk = if {} != 0 {{ {} }} else {{ {} }}; continue 'run;",
                        self.fld(*cond),
                        then_.index(),
                        else_.index()
                    );
                } else {
                    let c = if self.tq(*cond).is_some() {
                        self.fld(*cond)
                    } else {
                        self.vn(*cond)
                    };
                    let _ = writeln!(
                        self.out,
                        "blk = match {c}.truth() {{ Bit::One => {}, Bit::Zero => {}, _ => {} }}; continue 'run;",
                        then_.index(),
                        else_.index(),
                        x.index()
                    );
                }
            }
            Terminator::Switch {
                value,
                cases,
                default,
                mode: cm,
                check,
            } => {
                let m = match cm {
                    CaseMode::Case => 0,
                    CaseMode::CaseZ => 1,
                    CaseMode::CaseX => 2,
                    CaseMode::Inside => 3,
                };
                let signed = self.vinfo(*value).signed;
                // An integer selector against integer items: plain comparisons (a two-state item
                // has no wildcard bits, so every case mode is an equality of the zero-extended
                // values).
                let all_int = self.tv(*value).is_some()
                    && cases.iter().all(|(label, _)| {
                        label
                            .items
                            .iter()
                            .all(|it| matches!(it, CaseItem::Value(i) if self.tv(*i).is_some()))
                    });
                let qconds = self.switch_typed_q(*value, cases, *cm);
                let v = if all_int {
                    self.fld(*value)
                } else if qconds.is_some() {
                    String::new()
                } else if self.tv(*value).is_some() {
                    "sel_".to_string()
                } else {
                    self.vn(*value)
                };
                let mut s = if self.tv(*value).is_some() && !all_int && qconds.is_none() {
                    format!("let sel_ = {}; blk = ", self.vn(*value))
                } else {
                    String::from("blk = ")
                };
                let mut label_conds: Vec<String> = Vec::new();
                for (ci, (label, target)) in cases.iter().enumerate() {
                    let conds: Vec<String> = if let Some(q) = &qconds {
                        q[ci].clone()
                    } else {
                        label
                            .items
                            .iter()
                            .map(|it| match it {
                                CaseItem::Value(i) if all_int => {
                                    let (wv, _) = self.tv(*value).unwrap_or((1, false));
                                    let (wi, _) = self.tv(*i).unwrap_or((1, false));
                                    let mw = wv.max(wi);
                                    format!(
                                        "{} == {}",
                                        crate::fast::conv(&v, wv, mw),
                                        crate::fast::conv(&self.fld(*i), wi, mw)
                                    )
                                }
                                CaseItem::Value(i) => {
                                    format!("ops::case_match({m}, &{v}, &{})", self.vn(*i))
                                }
                                CaseItem::Range(lo, hi) => format!(
                                    "ops::case_range(&{v}, &{}, &{}, {signed})",
                                    self.vn(*lo),
                                    self.vn(*hi)
                                ),
                            })
                            .collect()
                    };
                    let cond = if conds.is_empty() {
                        "false".to_string()
                    } else {
                        conds.join(" || ")
                    };
                    label_conds.push(cond.clone());
                    let _ = write!(s, "if {cond} {{ {} }} else ", target.index());
                }
                let warn = if check.reports_no_match() {
                    let (f, l) = self.fileline(loc);
                    format!(
                        "k.pend_viol({}, {l}, {:?}); ",
                        rust_str(&f),
                        check.no_match_msg()
                    )
                } else {
                    String::new()
                };
                // more than one arm matches (LRM 12.5.3); the first match is taken as before
                if check.checks_overlap()
                    && label_conds.len() > 1
                    && carc_ir::switch_may_overlap(self.body, cases, *cm)
                {
                    let (f, l) = self.fileline(loc);
                    let n = label_conds
                        .iter()
                        .map(|c| format!("(({c}) as u32)"))
                        .collect::<Vec<_>>()
                        .join(" + ");
                    // after the selector binding, before `blk = ...`
                    let pos = s.find("blk = ").unwrap_or(0);
                    s.insert_str(
                        pos,
                        &format!(
                            "if {n} > 1 {{ k.pend_viol({}, {l}, {:?}); }}\n",
                            rust_str(&f),
                            check.overlap_msg()
                        ),
                    );
                }
                let _ = writeln!(s, "{{ {warn}{} }}; continue 'run;", default.index());
                self.out.push_str(&s);
            }
            Terminator::Return(v) => match mode {
                Mode::Process => self.out.push_str("break 'run;\n"),
                Mode::Value => match v {
                    Some(v) => {
                        let n = self.vn(*v);
                        let clone = match self.rtv(self.body.values[*v].ty)? {
                            Rt::Real => "",
                            _ => ".clone()",
                        };
                        let _ = writeln!(self.out, "return {n}{clone};");
                    }
                    None => self.out.push_str("return ();\n"),
                },
            },
            Terminator::Delay { amount, resume } if self.asyn => {
                let t = self.ticks_expr(*amount)?;
                let _ = writeln!(
                    self.out,
                    "k.delay(tc.tid, {t}); blk = {}; suspend().await; continue 'run;",
                    resume.index()
                );
            }
            Terminator::Wait { event, resume } if self.asyn => {
                let terms = self.terms_code_g(event, true)?;
                let _ = writeln!(
                    self.out,
                    "{{ {terms} k.subscribe(tc.tid, terms); blk = {}; suspend().await; continue 'run; }}",
                    resume.index()
                );
            }
            Terminator::Delay { amount, resume } => {
                if mode == Mode::Value {
                    return unsup("delay in an initialiser");
                }
                let p = self.frame_pid()?;
                let t = self.ticks_expr(*amount)?;
                let tg = self.cx.tag();
                let _ = writeln!(
                    self.out,
                    "w.f{tg}{p}.blk = {}; k.delay(tc.tid, {t}); return;",
                    resume.index()
                );
            }
            Terminator::Wait { event, resume } => {
                if mode == Mode::Value {
                    return unsup("event control in an initialiser");
                }
                let p = self.frame_pid()?;
                let terms = self.terms_code_g(event, true)?;
                let tg = self.cx.tag();
                let _ = writeln!(
                    self.out,
                    "{{ {terms} w.f{tg}{p}.blk = {}; k.subscribe(tc.tid, terms); return; }}",
                    resume.index()
                );
            }
            Terminator::Finish(kind) => {
                let (f, l) = self.fileline(loc);
                let stop = matches!(kind, FinishKind::Stop(_));
                let _ = writeln!(self.out, "k.finish({}, {l}, {stop});", rust_str(&f));
                if self.asyn {
                    // The thread ends here, wherever in the call chain it is (callers test it).
                    let _ = writeln!(
                        self.out,
                        "k.finish_in_fork(tc.tid); k.end(tc.tid); {}",
                        self.bail()
                    );
                    return Ok(());
                }
                match mode {
                    Mode::Process => self.out.push_str("k.end(tc.tid); return;\n"),
                    // `sched.rs` ends the initialiser at once with no value; the kernel is
                    // already finishing, so the placeholder is never observed.
                    Mode::Value => {
                        let _ = writeln!(self.out, "{}", self.bail());
                    }
                }
            }
            Terminator::Assert {
                cond, pass, fail, ..
            } => {
                if self.tv(*cond).is_some() {
                    let _ = writeln!(
                        self.out,
                        "blk = if {} != 0 {{ {} }} else {{ {} }}; continue 'run;",
                        self.fld(*cond),
                        pass.index(),
                        fail.index()
                    );
                } else {
                    let _ = writeln!(
                        self.out,
                        "blk = if {}.truth() == Bit::One {{ {} }} else {{ {} }}; continue 'run;",
                        if self.tq(*cond).is_some() {
                            self.fld(*cond)
                        } else {
                            self.vn(*cond)
                        },
                        pass.index(),
                        fail.index()
                    );
                }
            }
            Terminator::Unreachable => {
                let (f, l) = self.fileline(loc);
                match mode {
                    Mode::Process => {
                        let _ = writeln!(
                            self.out,
                            "k.fail(format!(\"reached an unreachable terminator at {{}}:{l}\", {})); return;",
                            rust_str(&f)
                        );
                    }
                    Mode::Value => self.out.push_str("unreachable!();\n"),
                }
            }
            Terminator::WaitCond { cond_body, resume } => {
                self.emit_wait_cond(*cond_body, *resume, mode)?;
            }
            Terminator::Fork {
                branches,
                join,
                resume,
            } => self.emit_fork(branches, *join, *resume)?,
            Terminator::WaitFork { resume } if self.asyn => {
                let _ = writeln!(
                    self.out,
                    "if k.fork_pending(tc.tid) {{ k.wait_fork_arm(tc.tid); suspend().await; }} blk = {}; continue 'run;",
                    resume.index()
                );
            }
            Terminator::WaitFork { .. } => return unsup("wait fork"),
            Terminator::Disable(_) => return unsup("disable"),
            Terminator::ScopeEnter { scope, body, exit } if self.asyn => {
                let _ = writeln!(
                    self.out,
                    "k.scope_enter(tc.tid, {scope}u32, {}u32, fid, {}u32, false); blk = {}; continue 'run;",
                    self.cx.cur,
                    exit.index(),
                    body.index()
                );
            }
            Terminator::ScopeEnter { .. } => return unsup("disable scope"),
        }
        Ok(())
    }

    /// `fork` (`sched.rs` `do_fork`): one thread per branch, queued in branch order; the parent
    /// waits per `join`, then goes on at `resume`. Only async machines can fork (`asyn.rs`).
    fn emit_fork(
        &mut self,
        branches: &[carc_ir::BlockId],
        join: carc_ir::JoinKind,
        resume: carc_ir::BlockId,
    ) -> Res<()> {
        use carc_ir::JoinKind;
        if !self.asyn {
            return unsup("fork");
        }
        let id = self.mid.clone();
        let wait = join != JoinKind::JoinNone && !branches.is_empty();
        let group = if wait {
            format!(
                "k.fork_group(tc.tid, {}, {})",
                join == JoinKind::JoinAny,
                branches.len()
            )
        } else {
            "carcilator_rt::native::coro::NONE".to_string()
        };
        let mut s = format!("{{ let g = {group};\n");
        for &b in branches {
            // As the interpreter: a `join_any`/`join_none` branch that writes no local works on a
            // copy of the locals made now; all others share the parent's.
            let share =
                join == JoinKind::Join || crate::asyn::branch_writes_locals(self.body, b, resume);
            let lr = if share { "lcr.clone()" } else { "lcr.deep()" };
            let _ = writeln!(
                s,
                "{{ let ctid = k.alloc_child(tc.tid, g, tc.inst); let ctc = Tc {{ tid: ctid, inst: tc.inst }}; let cvs = vs.clone(); let clr = {lr}; k.set_future(ctid, Box::pin(async move {{ let _ = m{id}(ctc, cvs, clr, {}, {}).await; }})); k.wake(ctid); }}",
                b.index(),
                resume.index()
            );
        }
        if wait {
            s.push_str("suspend().await;\n");
        }
        let _ = writeln!(s, "blk = {}; continue 'run; }}", resume.index());
        self.out.push_str(&s);
        Ok(())
    }

    /// `wait (cond)` (`sched.rs`): evaluate the condition body; true continues at `resume`,
    /// otherwise the thread stays on this terminator and subscribes (any change) to every cell the
    /// condition reads, re-evaluating when woken.
    fn emit_wait_cond(
        &mut self,
        cond_body: carc_ir::BodyId,
        resume: carc_ir::BlockId,
        mode: Mode,
    ) -> Res<()> {
        if mode == Mode::Value && !self.asyn {
            return unsup("wait(condition) in an initialiser");
        }
        if self.cx.hier.is_none() {
            return unsup("wait(condition) outside a hierarchy process");
        }
        let p = if self.asyn { 0 } else { self.frame_pid()? };
        let d = self.cx.d;
        let cb = match self.cx.own {
            Own::Def => &self.cx.def().bodies[cond_body],
            Own::Pkg(pk) => &d.packages[carc_ir::PkgId::new(pk)].bodies[cond_body],
            Own::Class(c) => &d.classes[carc_ir::ClassId::new(c)].bodies[cond_body],
        };
        let inst = self.cx.cur;
        let tg = self.cx.tag();
        let n = self.cx.wait_conds;
        self.cx.wait_conds += 1;
        let name = format!("wc{tg}{n}");
        let mut f = format!("fn {name}(w: &mut World, k: &mut Kernel<World>) -> BitVec {{\n");
        let mut em = Em::new(&mut *self.cx, cb, None);
        for (sn, t, init) in em.slots()? {
            let _ = writeln!(f, "let mut {sn}: {t} = {init};");
        }
        let start = format!("let mut blk: usize = {};", cb.entry.index());
        em.emit_blocks(Mode::Value, &start)?;
        f.push_str(&em.out);
        f.push_str("}\n\n");
        self.cx.extra_funcs.push_str(&f);
        self.cx.functions += 1;
        let terms = crate::hier::read_terms(self.cx, inst, cb)?;
        if self.asyn {
            let _ = writeln!(
                self.out,
                "{{ if {name}(w, k).truth() == Bit::One {{ blk = {}; continue 'run; }} {terms} k.subscribe(tc.tid, terms); blk = {}; suspend().await; continue 'run; }}",
                resume.index(),
                self.cur_block
            );
            return Ok(());
        }
        let _ = writeln!(
            self.out,
            "{{ if {name}(w, k).truth() == Bit::One {{ blk = {}; continue 'run; }} {terms} w.f{tg}{p}.blk = {}; k.subscribe(tc.tid, terms); return; }}",
            resume.index(),
            self.cur_block
        );
        Ok(())
    }

    fn frame_pid(&self) -> Res<usize> {
        self.frame
            .ok_or_else(|| GenError::Unsupported("suspension outside a frame".into()))
    }

    /// Do the terms of `ev` go through a class handle (`always @h.ev`)?
    pub fn terms_use_handle(ev: &EventExpr) -> bool {
        ev.terms
            .iter()
            .any(|t| matches!(t.place.root(), Some(Place::ClassField(..))))
    }

    /// `{ let mut terms = ..; terms }`: wake when a variable the body reads changes, for a term
    /// through a handle that is still null (`carc-interp` `arm_explicit` subscribes to the cells
    /// the body reads, then re-arms).
    fn handle_wait_terms(&mut self) -> Res<String> {
        let body = self.body;
        let mut parts = String::new();
        for vd in body.values.iter() {
            let Op::Read(p) = &vd.op else { continue };
            if !matches!(p, Place::Var(_) | Place::Hier(..) | Place::Pkg(..)) {
                continue;
            }
            let pr = self.resolve(p)?;
            if let (Some(c), true) = (pr.notify, pr.nonbit) {
                let _ = write!(
                    parts,
                    "terms.push(term_val({c}, dynv::ToVal::to_val(&{}))); ",
                    pr.root
                );
            }
        }
        Ok(format!("{{ let mut terms = Terms::new(); {parts}terms }}"))
    }

    /// Statements assigning every constant value of the body (for arming event lists). With
    /// `reads`, the reads of module and package variables too (`prefill_reads`): the handle of a
    /// term through a class field.
    /// The values the places of `ev` compute their addresses from (an index `v[ix]`), with every
    /// value those depend on: what arming the wait has to know. A run-time index is read when the
    /// thread arms, as `prefill_reads` does in the interpreter.
    pub fn term_address_values(&self, ev: &EventExpr) -> Vec<bool> {
        let body = self.body;
        let mut need = vec![false; body.values.len()];
        let mut work: Vec<ValueId> = Vec::new();
        for t in &ev.terms {
            t.place.values(&mut |v| work.push(v));
        }
        while let Some(v) = work.pop() {
            if std::mem::replace(&mut need[v.index()], true) {
                continue;
            }
            body.values[v].op.operands(&mut |o| work.push(o));
        }
        need
    }

    /// [`Self::const_defs`], where a `Read` is emitted only for the values marked in `reads_of`
    /// (and every read when `reads`).
    pub fn const_defs_for(&mut self, reads: bool, reads_of: Option<&[bool]>) -> Res<String> {
        let body = self.body;
        let saved = std::mem::take(&mut self.out);
        // As `prefill_consts` in the interpreter: constants, and the pure operations whose
        // operands are all already known (a part-select bound such as `msb - lsb`).
        let mut known = vec![false; body.values.len()];
        for (id, vd) in body.values.iter_enumerated() {
            let ok = match &vd.op {
                Op::Const(_) => true,
                Op::Read(p) => {
                    (reads || reads_of.is_some_and(|n| n[id.index()]))
                        && matches!(p, Place::Var(_) | Place::Hier(..) | Place::Pkg(..))
                }
                Op::Un(_, a) | Op::ZExt(a) | Op::SExt(a) | Op::Trunc(a) | Op::Cast(a) => {
                    known[a.index()]
                }
                Op::Bin(_, a, c) => known[a.index()] && known[c.index()],
                _ => false,
            };
            if ok {
                known[id.index()] = true;
                self.emit_op(id, vd)?;
            }
        }
        Ok(std::mem::replace(&mut self.out, saved))
    }

    /// The `loop { match blk { .. } }` of the body. `start` is the statement initialising `blk`.
    pub fn emit_blocks(&mut self, mode: Mode, start: &str) -> Res<()> {
        self.mode = mode;
        let body = self.body;
        self.out.push_str(start);
        let fork_set = fork_branch_blocks(body);
        if self.asyn {
            let _ = write!(
                self.out,
                "\n'run: loop {{\nif blk == stop {{ {} }}\n{}let lc = lcr.get();\nmatch blk {{\n",
                self.bail(),
                self.unwind_check()
            );
        } else {
            self.out.push_str("\n'run: loop { match blk {\n");
        }
        for (bid, blk) in body.blocks.iter_enumerated() {
            let _ = writeln!(self.out, "{} => {{", bid.index());
            self.on_cycle = block_on_cycle(body, bid);
            self.in_fork = fork_set[bid.index()];
            for v in &blk.ops {
                let vd = &body.values[*v];
                self.emit_op(*v, vd)?;
            }
            self.cur_block = bid.index();
            if matches!(blk.term, Terminator::WaitCond { .. }) {
                // A woken `wait (cond)` re-runs only the terminator (`sched.rs` stays on it with
                // `pc` past the ops): state `WAIT_TERM + block` is that terminator alone.
                self.cur_block = WAIT_TERM + bid.index();
                let _ = writeln!(
                    self.out,
                    "blk = {}; continue 'run;\n}}\n{} => {{",
                    self.cur_block, self.cur_block
                );
            }
            self.emit_term(blk, mode)?;
            self.out.push_str("}\n");
        }
        self.out
            .push_str("_ => unreachable!(\"bad block\"),\n} }\n");
        Ok(())
    }
}

/// Do two values share a Rust representation (so one can be passed for the other)?
fn same_kind(a: Rt, b: Rt) -> bool {
    matches!(
        (a, b),
        (Rt::Bits { .. }, Rt::Bits { .. })
            | (Rt::Real, Rt::Real)
            | (Rt::Str, Rt::Str)
            | (Rt::Dyn, Rt::Dyn)
    )
}

/// Rust expression of the `Value` of a constant (`carc-interp` `from_const`).
pub(crate) fn const_val(c: &Const) -> String {
    match c {
        Const::Bits(b) => format!("Value::Bits({})", bits_expr(b)),
        Const::Real(r) => format!("Value::Real(f64::from_bits({:#x}u64))", r.to_bits()),
        Const::Str(t) => format!("Value::Str({t:?}.as_bytes().to_vec())"),
        Const::Null => "Value::Handle(None)".into(),
        Const::Aggregate(v) => format!(
            "Value::Array(vec![{}])",
            v.iter().map(const_val).collect::<Vec<_>>().join(", ")
        ),
    }
}

/// Element type of a queue or dynamic array.
fn elem_of(t: &carc_ir::TypeTable, ty: carc_ir::TypeId) -> Option<carc_ir::TypeId> {
    match t.get(ty) {
        Type::Queue { elem, .. } | Type::Dynamic { elem } | Type::Unpacked { elem, .. } => {
            Some(*elem)
        }
        _ => None,
    }
}

/// The blocks inside a fork branch: reachable from a branch start without passing the fork's
/// join block (`resume`).
fn fork_branch_blocks(body: &carc_ir::Body) -> Vec<bool> {
    let mut inside = vec![false; body.blocks.len()];
    for (_, blk) in body.blocks.iter_enumerated() {
        let carc_ir::Terminator::Fork {
            branches, resume, ..
        } = &blk.term
        else {
            continue;
        };
        let mut stack: Vec<carc_ir::BlockId> = branches.clone();
        while let Some(b) = stack.pop() {
            if b == *resume || std::mem::replace(&mut inside[b.index()], true) {
                continue;
            }
            stack.extend(body.successors(b));
        }
    }
    inside
}

/// True when `start` can reach itself through the control-flow graph of `body`
/// (`carc-interp` `sched.rs` `on_cycle`).
fn block_on_cycle(body: &carc_ir::Body, start: carc_ir::BlockId) -> bool {
    let mut seen = vec![false; body.blocks.len()];
    let mut stack = body.successors(start);
    while let Some(b) = stack.pop() {
        if b == start {
            return true;
        }
        if !std::mem::replace(&mut seen[b.index()], true) {
            stack.extend(body.successors(b));
        }
    }
    false
}

/// The shape string of an aggregate type for the runtime's `%p` printer
/// (`carcilator_rt::native::display`): `h` integer, `s` string, `r` real, `a(E)` array or queue,
/// `m(K,E)` associative array, `t(name:S,...)` struct. `None` for anything else.
fn pattern_shape(t: &carc_ir::TypeTable, ty: carc_ir::TypeId, lrm: bool) -> Option<String> {
    use carc_ir::Type as T;
    Some(match t.get(ty) {
        T::Unpacked { elem, .. } | T::Dynamic { elem } | T::Queue { elem, .. } => {
            format!("a({})", pattern_shape(t, *elem, lrm)?)
        }
        T::Assoc { elem, key } => format!(
            "m({},{})",
            pattern_shape(t, (*key)?, lrm)?,
            pattern_shape(t, *elem, lrm)?
        ),
        T::Struct { fields } => {
            let parts: Option<Vec<String>> = fields
                .iter()
                .map(|(n, ft)| Some(format!("{n}:{}", pattern_shape(t, *ft, lrm)?)))
                .collect();
            format!("t({})", parts?.join(","))
        }
        T::String => "s".into(),
        T::Real(_) => "r".into(),
        T::Bits {
            view: Some(carc_ir::PackedView::Struct(fields)),
            ..
        } if lrm => {
            let parts: Option<Vec<String>> = fields
                .iter()
                .map(|f| {
                    let w = t.bits_info(f.ty)?.width;
                    Some(format!(
                        "{}@{}@{w}:{}",
                        f.name,
                        f.lsb,
                        pattern_shape(t, f.ty, lrm)?
                    ))
                })
                .collect();
            format!("k({})", parts?.join(","))
        }
        T::Bits { .. } | T::Enum { .. } if lrm => if t.bits_info(ty).is_some_and(|i| i.signed) {
            "i"
        } else {
            "d"
        }
        .into(),
        T::Bits { .. } | T::Enum { .. } => "h".into(),
        _ => return None,
    })
}

/// `bv(W, E as u128)` with `W <= 128`: the value expression `E` of a native two-state field read as a
/// `BitVec`, or `None` when `root` has another shape (`CARC_NO_TERM_U=1` refuses).
/// `bvq(w, <packed> as u128)` of a narrow (1 to 64 bit) two-plane field: `(w, "<packed> as u128")`, so a
/// term can be built from the planes (`term_q`) without a `BitVec` (`CARC_NO_TBQ=1` keeps the `BitVec`).
fn packed_q_root(root: &str) -> Option<(u32, &str)> {
    if !crate::fast::tbq_on() {
        return None;
    }
    let rest = root.strip_prefix("bvq(")?.strip_suffix(')')?;
    let (w, e) = rest.split_once(", ")?;
    let w: u32 = w.parse().ok()?;
    if w == 0 || w > 64 || !e.ends_with(" as u128") {
        return None;
    }
    // the parentheses of `e` close among themselves: the whole text is one `bvq(..)` call
    let mut depth = 0i32;
    for ch in e.chars() {
        match ch {
            '(' => depth += 1,
            ')' => depth -= 1,
            _ => {}
        }
        if depth < 0 {
            return None;
        }
    }
    (depth == 0).then_some((w, e))
}

fn native_term_value(root: &str) -> Option<&str> {
    if std::env::var_os("CARC_NO_TERM_U").is_some() {
        return None;
    }
    let rest = root.strip_prefix("bv(")?.strip_suffix(" as u128)")?;
    let (w, e) = rest.split_once(", ")?;
    let w: u32 = w.parse().ok()?;
    if w == 0 || w > 128 {
        return None;
    }
    // a plain path to a field: no calls or operators that could hide a second argument
    if e.is_empty()
        || !e
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.')
    {
        return None;
    }
    Some(e)
}
