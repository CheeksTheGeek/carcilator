// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Body emission: CIR ops and terminators to Rust statements.
//!
//! The semantics mirror `carc-interp` (`pure.rs`, `interp.rs::resolve`, `sched.rs::exec`,
//! `sys.rs`) operation by operation; where a construct is not emitted yet the generator returns
//! `Unsupported` instead of approximating it.

use crate::GenError;
use crate::ty::{Res, Rt, bits_expr, rt, storage, unsup};
use carc_ir::{
    Arg, ArgDir, BitsInfo, Block, Body, Callee, CaseItem, CaseMode, Const, Design, Edge, EventExpr,
    FinishKind, Idx, InsideItem, Lifetime, Op, PackedView, Place, RealBinOp, RealUnOp, Severity,
    SysFn, Terminator, Type, UniqPrio, ValueDef, ValueId, WriteKind, XBranch,
};
use std::collections::HashMap;
use std::fmt::Write as _;

/// Function ids of different instances share the `need`/`seen`/`statics` sets as
/// `instance * FUNC_STRIDE + function`.
pub(crate) const FUNC_STRIDE: usize = 1 << 24;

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
    pub dirty: std::collections::BTreeSet<usize>,
    /// Top variables stored as native fields of `w.sd` (index to width): reached through
    /// `bv`/`ub` conversions by this BitVec emitter.
    pub native: HashMap<usize, u32>,
    /// DPI imports the emitted code calls (wrappers `dpiw<i>` are generated for them).
    pub imports: std::collections::BTreeSet<usize>,
    /// Instance being emitted (`InstId` index). Always the top in the planned emitter.
    pub cur: usize,
    /// Per-instance storage (the hierarchical emitter); `None` for the single-instance emitters.
    pub hier: Option<Hier>,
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
}

/// Per-instance state of the hierarchical emitter.
pub(crate) struct Hier {
    /// First kernel cell id of each instance.
    pub cellbase: Vec<usize>,
    /// Port aliases, resolved eagerly in instance order exactly as the interpreter builds
    /// `inst_cells` (`interp.rs` `build_cells`): (instance, port) to its storage.
    pub alias: HashMap<(usize, usize), (usize, usize)>,
}

impl<'a> Cx<'a> {
    pub fn new(d: &'a Design, scope: String, unit: i32, tf: u64) -> Self {
        Cx {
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
            dirty: std::collections::BTreeSet::new(),
            native: HashMap::new(),
            imports: std::collections::BTreeSet::new(),
            cur: d.tops[0].index(),
            hier: None,
        }
    }

    pub fn def(&self) -> &'a carc_ir::Definition {
        &self.d.defs[self.d.insts[carc_ir::InstId::new(self.cur)].def]
    }

    /// Identifier infix of the current instance's generated items (empty in single-instance
    /// emission, where the names are the plain ones).
    pub fn tag(&self) -> String {
        if self.hier.is_some() {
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
        self.tf = if e > 0 { 10u64.saturating_pow(e as u32) } else { 1 };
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

    /// Request that function `f` of the current instance be emitted.
    pub fn need_func(&mut self, f: usize) {
        let key = self.cur * FUNC_STRIDE + f;
        if self.seen.insert(key) {
            self.need.push(key);
        }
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
        let (field, cell) = match &self.hier {
            Some(h) => (format!("i{ti}s{tv}"), (h.cellbase[ti] + tv) as u32),
            None => (format!("s{tv}"), tv as u32),
        };
        VarLoc {
            inst: ti,
            var: tv,
            field,
            cell,
            bits,
            net,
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
    /// Native top variable (index, width): the root is a `bv(..)` temporary.
    native: Option<(usize, u32)>,
    /// Net storage: (driver-list field, resolution kind, width, four-state).
    net: Option<(String, u8, u32, bool)>,
    /// Is the root a local of a body that is not a frame?
    plain_local: bool,
    /// `Option<usize>` expressions, outermost array first.
    elems: Vec<String>,
    /// `Option<i64>` expression of the merged bit offset.
    lsb: Option<String>,
    /// Width of the bit selection.
    width: u32,
    pty: Pty,
}

impl PRes {
    fn base(&self) -> String {
        let mut s = self.root.clone();
        for i in 0..self.elems.len() {
            let _ = write!(s, "[e{i}]");
        }
        s
    }

    fn push_bits(&mut self, lsb: String, w: u32) {
        self.lsb = Some(match self.lsb.take() {
            Some(o) => format!("ops::addo({o}, {lsb})"),
            None => lsb,
        });
        self.width = w;
    }

    /// `let Some(..) = .. else { break 'label };` for every dynamic part.
    fn resolve_lines(&self, label: &str) -> String {
        let mut s = String::new();
        for (i, e) in self.elems.iter().enumerate() {
            let _ = writeln!(s, "let Some(e{i}) = {e} else {{ break '{label} }};");
        }
        if let Some(l) = &self.lsb {
            let _ = writeln!(s, "let Some(lb) = {l} else {{ break '{label} }};");
        }
        s
    }
}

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
}

fn rust_str(s: &str) -> String {
    format!("{s:?}")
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
        }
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

    pub fn vn(&self, v: ValueId) -> String {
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
            let (ty, init) = match self.rtv(vd.ty) {
                Ok(Rt::Bits { .. }) => ("BitVec", "BitVec::placeholder()"),
                Ok(Rt::Real) => ("f64", "0.0f64"),
                Ok(Rt::Str) => ("Vec<u8>", "Vec::new()"),
                _ => continue,
            };
            v.push((format!("v{}", id.index()), ty.into(), init.into()));
        }
        if self.lpre.is_some() && self.frame.is_none() {
            return Ok(v);
        }
        for (id, l) in self.body.locals.iter_enumerated() {
            let (ty, init) = storage(self.types(), l.ty)?;
            v.push((format!("l{}", id.index()), ty, init));
        }
        Ok(v)
    }

    // ---------------------------------------------------------------------------------
    // Places
    // ---------------------------------------------------------------------------------

    fn idx_expr(&self, v: ValueId) -> String {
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

    fn resolve(&mut self, p: &Place) -> Res<PRes> {
        let types = self.types();
        Ok(match p {
            Place::Var(v) => self.var_res(self.cx.cur, v.index()),
            Place::Hier(path, v) => {
                let Some(i) = self.cx.walk(self.cx.cur, path) else {
                    return unsup(format!("unresolvable hierarchical path {path:?}"));
                };
                if self.cx.hier.is_none() && i != self.cx.cur {
                    return unsup("place Hier");
                }
                self.var_res(i, v.index())
            }
            Place::Local(l) => PRes {
                native: None,
                net: None,
                root: self.ln(l.index()),
                notify: None,
                plain_local: true,
                elems: vec![],
                lsb: None,
                width: 0,
                pty: Pty::T(self.body.locals[*l].ty),
            },
            Place::Index(b, i) => {
                let mut r = self.resolve(b)?;
                let idx = self.idx_expr(*i);
                match r.pty {
                    Pty::Raw(_, f) => {
                        r.push_bits(idx, 1);
                        r.pty = Pty::Raw(1, f);
                    }
                    Pty::T(t) => match types.get(t) {
                        Type::Unpacked { elem, range } => {
                            r.elems
                                .push(format!("ops::upos({idx}, {}, {})", range.left, range.right));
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
            other => return unsup(format!("place {other:?}")),
        })
    }

    /// The place of variable `v` of instance `inst` (the declared type of `inst`'s own
    /// variable; the storage of whatever its port aliases).
    fn var_res(&self, inst: usize, v: usize) -> PRes {
        let types = self.types();
        let decl = &self.cx.d.defs[self.cx.d.insts[carc_ir::InstId::new(inst)].def].vars[carc_ir::VarId::new(v)];
        let bits = types.bits_info(decl.ty).is_some();
        let native = if inst == self.cx.cur {
            self.cx.native.get(&v).map(|w| (v, *w))
        } else {
            None
        };
        let loc = self.cx.var_loc(inst, v);
        let net = loc.net.map(|r| {
            let i = types.bits_info(decl.ty).unwrap_or(BitsInfo {
                width: 1,
                signed: false,
                four_state: true,
            });
            (format!("i{}d{}", loc.inst, loc.var), r, i.width, i.four_state)
        });
        PRes {
            root: match native {
                Some((i, w)) => format!("bv({w}, w.sd.v{i} as u128)"),
                None => format!("w.{}", loc.field),
            },
            native,
            net,
            notify: bits.then_some(loc.cell),
            plain_local: false,
            elems: vec![],
            lsb: None,
            width: 0,
            pty: Pty::T(decl.ty),
        }
    }

    fn read_expr(&mut self, p: &Place, ty: carc_ir::TypeId) -> Res<String> {
        let pr = self.resolve(p)?;
        let r = self.rtv(ty)?;
        let (unk, copy) = match r {
            Rt::Bits { w, four, .. } => (format!("ops::unknown({w}, {four})"), false),
            Rt::Real => ("0.0f64".to_string(), true),
            Rt::Str => ("Vec::new()".to_string(), false),
            Rt::Void => return unsup("read of a void place"),
        };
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
        match self.pty_bits(pr.pty) {
            Some(i) => format!("ops::fit({val}.clone(), {}, {})", i.width, i.four_state),
            None => format!("{val}.clone()"),
        }
    }

    fn store_core(&self, pr: &PRes, nv: &str) -> String {
        let base = if pr.native.is_some() {
            "cur".to_string()
        } else {
            pr.base()
        };
        let mut s = String::new();
        if let Some((i, w)) = pr.native {
            let _ = writeln!(s, "let mut cur = bv({w}, w.sd.v{i} as u128);");
        }
        let direct = if pr.lsb.is_some() {
            format!("{base}.set_slice(lb, &{nv});\n")
        } else {
            format!("{base} = {nv};\n")
        };
        match &pr.net {
            // A driver's store: keep its per-driver value and re-resolve the net
            // (`carc-interp` `store_cell`; `dr` is the process's driver, 0 for a plain process).
            Some((df, res, wd, four)) => {
                let upd = if pr.lsb.is_some() {
                    format!("w.{df}[pos].1.set_slice(lb, &{nv});")
                } else {
                    format!("w.{df}[pos].1 = {nv};")
                };
                let _ = writeln!(
                    s,
                    "if dr != 0 {{ let pos = match w.{df}.iter().position(|d| d.0 == dr) {{ Some(p) => p, None => {{ w.{df}.push((dr, BitVec::all_z({wd}))); w.{df}.len() - 1 }} }}; {upd} let r = net::resolve_net({res}, &w.{df}, &{base}); {base} = ops::fit(r, {wd}, {four}); }} else {{ {direct} }}"
                );
            }
            None => s.push_str(&direct),
        }
        let cell = if let Some((i, w)) = pr.native {
            let _ = writeln!(s, "w.sd.v{i} = ub(&cur) as {};", crate::fast::ty(w));
            "cur".to_string()
        } else {
            pr.root.clone()
        };
        if let Some(c) = pr.notify {
            let _ = writeln!(s, "if k.watched({c}) {{ k.notify({c}, &{cell}); }}");
            if self.cx.dirty.contains(&(c as usize)) {
                s.push_str("k.static_dirty = true;\n");
            }
        }
        s
    }

    fn ticks_expr(&self, v: ValueId) -> Res<String> {
        let tf = self.cx.tf;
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

    /// Statements building `terms: Vec<Term>` for an event expression.
    pub fn terms_code(&mut self, ev: &EventExpr) -> Res<String> {
        let mut s = String::from("let mut terms = Terms::new();\n");
        for t in &ev.terms {
            if t.iff.is_some() {
                return unsup("event control with an iff guard");
            }
            let edge = match t.edge {
                Edge::Change => "KEdge::Change",
                Edge::Pos => "KEdge::Pos",
                Edge::Neg => "KEdge::Neg",
                Edge::Event => return unsup("named event control"),
            };
            let pr = self.resolve(&t.place)?;
            let (Some(c), true) = (pr.notify, pr.elems.is_empty()) else {
                return unsup("event control on a non-bit variable, array element or local");
            };
            match &pr.lsb {
                None => {
                    let _ = writeln!(s, "terms.push(term_cell({c}, {edge}, &{}));", pr.root);
                }
                Some(l) => {
                    let _ = writeln!(
                        s,
                        "if let Some(lb) = {l} {{ terms.push(term_bits({c}, {edge}, &{}, lb, {})); }}",
                        pr.root, pr.width
                    );
                }
            }
        }
        Ok(s)
    }

    // ---------------------------------------------------------------------------------
    // Ops
    // ---------------------------------------------------------------------------------

    fn assign(&mut self, v: ValueId, rhs: &str) {
        let n = self.vn(v);
        let _ = writeln!(self.out, "{n} = {rhs};");
    }

    fn fmt_args(&self, vals: &[ValueId]) -> Res<String> {
        let mut parts = Vec::new();
        for v in vals {
            let n = self.vn(*v);
            let signed = self.vinfo(*v).signed;
            parts.push(match self.rtv(self.body.values[*v].ty)? {
                Rt::Bits { .. } => {
                    format!("FmtArg {{ value: FmtVal::Bits(&{n}), signed: {signed} }}")
                }
                Rt::Real => format!("FmtArg {{ value: FmtVal::Real({n}), signed: false }}"),
                Rt::Str => format!("FmtArg {{ value: FmtVal::Str(&{n}), signed: false }}"),
                Rt::Void => return unsup("format argument without a value"),
            });
        }
        Ok(format!("[{}]", parts.join(", ")))
    }

    fn val_args(args: &[Arg]) -> Res<Vec<ValueId>> {
        args.iter()
            .map(|a| match a {
                Arg::Val(v) => Ok(*v),
                Arg::Place(_) => unsup("place argument of a system task"),
            })
            .collect()
    }

    fn emit_op(&mut self, vid: ValueId, vd: &ValueDef) -> Res<()> {
        let ty = vd.ty;
        match &vd.op {
            Op::Read(p) => {
                let e = self.read_expr(p, ty)?;
                self.assign(vid, &e);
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
                let e = format!(
                    "ops::extract(&{}, {}, {width}, {w}, {four})",
                    self.vn(*value),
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
                    _ => return unsup("mux of a non-numeric value"),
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
            Op::SysCall(f, args) => self.emit_sys(vid, vd, f, args)?,
            Op::Call { callee, args } => self.emit_call(vid, vd, callee, args)?,
            Op::DpiCall { import, args } => self.emit_dpi(vid, vd, import.index(), args)?,
            other => return unsup(format!("op {other:?}")),
        }
        Ok(())
    }

    fn emit_write(&mut self, place: &Place, value: ValueId, kind: WriteKind) -> Res<()> {
        let v = self.vn(value);
        self.emit_store(place, &v, kind)
    }

    fn emit_store(&mut self, place: &Place, valexpr: &str, kind: WriteKind) -> Res<()> {
        match kind {
            WriteKind::Blocking | WriteKind::ProcAssign | WriteKind::NonBlocking { .. } => {}
            WriteKind::Force | WriteKind::Release => return unsup("force/release"),
            WriteKind::ProcDeassign => return unsup("procedural deassign"),
        }
        if matches!(place, Place::Concat(_)) {
            return unsup("concatenation as an assignment target");
        }
        let pr = self.resolve(place)?;
        let l = format!("p{}", self.next_label());
        let lines = pr.resolve_lines(&l);
        let nv = self.coerce_expr(&pr, valexpr);
        match kind {
            WriteKind::NonBlocking { delay } => {
                if pr.plain_local {
                    return unsup("non-blocking write to a local");
                }
                let core = self.store_core(&pr, "nv");
                let queue = match delay {
                    None => format!(
                        "k.nba(Box::new(move |w: &mut World, k: &mut Kernel<World>| {{ {core} }}));"
                    ),
                    Some(d) => format!(
                        "k.nba_after({}, Box::new(move |w: &mut World, k: &mut Kernel<World>| {{ {core} }}));",
                        self.ticks_expr(d)?
                    ),
                };
                let dr = if pr.net.is_some() { "let dr = w.drv; " } else { "" };
                let _ = writeln!(self.out, "'{l}: {{ {lines} let nv = {nv}; {dr}{queue} }}");
            }
            _ => {
                let core = self.store_core(&pr, "nv");
                let dr = if pr.net.is_some() { "let dr = w.drv; " } else { "" };
                let _ = writeln!(self.out, "'{l}: {{ {lines} let nv = {nv}; {dr}{core} }}");
            }
        }
        Ok(())
    }

    fn emit_call(&mut self, vid: ValueId, vd: &ValueDef, callee: &Callee, args: &[Arg]) -> Res<()> {
        // The instance whose Definition holds the function (`Callee::Hier` reaches another one).
        let (fid, target) = match callee {
            Callee::Func(f) => (f, self.cx.cur),
            Callee::Hier(path, f) if self.cx.hier.is_some() => {
                let Some(t) = self.cx.walk(self.cx.cur, path) else {
                    return unsup(format!("unresolvable hierarchical call {path:?}"));
                };
                (f, t)
            }
            _ => return unsup(format!("call target {callee:?}")),
        };
        let def = &self.cx.d.defs[self.cx.d.insts[carc_ir::InstId::new(target)].def];
        let func = &def.funcs[*fid];
        let fb = &def.bodies[func.body];
        if fb.may_suspend() {
            return unsup(format!("task `{}` that suspends", func.name.as_str()));
        }
        let fi = fid.index();
        let key = target * FUNC_STRIDE + fi;
        if self.cx.seen.insert(key) {
            self.cx.need.push(key);
        }
        let tg = if self.cx.hier.is_some() {
            format!("i{target}_")
        } else {
            String::new()
        };
        let fi_s = format!("{tg}{fi}");
        let st = func.lifetime == Lifetime::Static;
        let mut s = String::from("{ ");
        if st {
            self.cx.statics.insert(key);
            let _ = write!(
                s,
                "let mut clc = std::mem::replace(&mut w.st{fi_s}, L{fi_s}::new()); "
            );
        } else {
            let _ = write!(s, "let mut clc = L{fi_s}::new(); ");
        }
        let mut copyout: Vec<(&Place, usize)> = Vec::new();
        for (k, a) in args.iter().enumerate() {
            let Some(&param) = fb.params.get(k) else {
                return unsup("call passes too many arguments");
            };
            let pty = fb.locals[param].ty;
            let prt = rt(self.types(), pty)?;
            let coerce = |e: String| -> Res<String> {
                Ok(match prt {
                    Rt::Bits { w, four, .. } => format!("ops::fit({e}, {w}, {four})"),
                    _ => e,
                })
            };
            match a {
                Arg::Val(v) => {
                    let e = coerce(format!("{}.clone()", self.vn(*v)))?;
                    let _ = write!(s, "clc.l{} = {e}; ", param.index());
                }
                Arg::Place(p) => {
                    if fb.locals[param].dir != Some(ArgDir::Output) {
                        let r = self.read_expr(p, pty)?;
                        let e = coerce(r)?;
                        let _ = write!(s, "clc.l{} = {e}; ", param.index());
                    }
                    copyout.push((p, param.index()));
                }
            }
        }
        let _ = write!(s, "let r = f{fi_s}(w, k, &mut clc);");
        self.out.push_str(&s);
        self.out.push('\n');
        for (p, li) in copyout {
            let e = format!("clc.l{li}.clone()");
            self.emit_store(p, &e, WriteKind::Blocking)?;
        }
        if st {
            let _ = writeln!(self.out, "w.st{fi_s} = clc;");
        }
        match (self.rtv(vd.ty)?, self.rtv(func.ret)?) {
            (Rt::Bits { w, four, .. }, Rt::Bits { .. }) => {
                let n = self.vn(vid);
                let _ = writeln!(self.out, "{n} = ops::fit(r, {w}, {four});");
            }
            (Rt::Real, Rt::Real) => {
                let n = self.vn(vid);
                let _ = writeln!(self.out, "{n} = r;");
            }
            (Rt::Void, _) => {}
            (a, b) => return unsup(format!("call result {b:?} used as {a:?}")),
        }
        self.out.push_str("}\n");
        Ok(())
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
        let mut back: Vec<(&Place, usize)> = Vec::new();
        for (k, a) in args.iter().enumerate() {
            let Some(&aty) = imp.args.get(k) else {
                return unsup("DPI call passes too many arguments");
            };
            let dir = imp.dirs.get(k).copied().unwrap_or(ArgDir::Input);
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
                        Rt::Str => format!("&{n}"),
                        Rt::Void => return unsup("void DPI argument"),
                    });
                }
                (ArgDir::Input, Arg::Place(p)) => {
                    let r = self.read_expr(p, aty)?;
                    let e = coerce(r);
                    call.push(match art {
                        Rt::Real => e,
                        _ => format!("&{e}"),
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
                    back.push((p, k));
                }
                _ => return unsup(format!("DPI argument {k} direction {dir:?}")),
            }
        }
        let rret = self.rtv(imp.ret)?;
        let callexpr = format!(
            "dpiw{ix}(w, k, c{file:?}, {line}{}{})",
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
        for (p, k) in back {
            self.emit_store(p, &format!("t{k}.clone()"), WriteKind::Blocking)?;
        }
        match (self.rtv(vd.ty)?, rret) {
            (Rt::Bits { w, four, .. }, Rt::Bits { .. }) => {
                let n = self.vn(vid);
                let _ = writeln!(self.out, "{n} = ops::fit(r, {w}, {four});");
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

    fn emit_sys(&mut self, vid: ValueId, vd: &ValueDef, f: &SysFn, args: &[Arg]) -> Res<()> {
        let (file, line) = self.fileline(vd.loc);
        let out_w = self.types().bits_info(vd.ty).map_or(32, |i| i.width);
        let vals = Self::val_args(args)?;
        let unit = self.cx.unit;
        let scope = rust_str(&self.cx.scope);
        match f {
            SysFn::Display { kind, fmt, fd } => {
                if !matches!(
                    kind,
                    carc_ir::DisplayKind::Display | carc_ir::DisplayKind::Write
                ) {
                    return unsup("$strobe/$monitor");
                }
                let (fdx, rest) = if *fd {
                    let Some(first) = vals.first() else {
                        return unsup("file display without a descriptor");
                    };
                    (format!("{}.to_u64()", self.vn(*first)), &vals[1..])
                } else {
                    ("None".to_string(), &vals[..])
                };
                let a = self.fmt_args(rest)?;
                let nl = if *kind == carc_ir::DisplayKind::Display {
                    "s.push(b'\\n');"
                } else {
                    ""
                };
                let _ = writeln!(
                    self.out,
                    "{{ let mut s = render(&k.ctx, {}, &{a}, {unit}, \"\", {scope}); {nl} match {fdx} {{ None | Some(1) => k.ctx.print(&s), Some(2) => {{ let _ = std::io::Write::write_all(&mut std::io::stderr(), &s); }} _ => {{}} }} }}",
                    rust_str(fmt)
                );
            }
            SysFn::Time | SysFn::STime => {
                let tf = self.cx.tf.max(1);
                let e = format!("BitVec::from_u64({out_w}, (k.ctx.time + {tf}u64 / 2) / {tf}u64)");
                self.assign(vid, &e);
            }
            SysFn::RealTime => {
                let tf = self.cx.tf.max(1);
                let e = format!("k.ctx.time as f64 / {tf}u64 as f64");
                self.assign(vid, &e);
            }
            SysFn::Random | SysFn::Urandom => {
                let e = format!("BitVec::from_u64({out_w}, u64::from(k.ctx.random_i()))");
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
            SysFn::Finish { .. } => {
                let _ = writeln!(self.out, "k.finish({}, {line}, false);", rust_str(&file));
            }
            SysFn::Stop { .. } => {
                let _ = writeln!(self.out, "k.finish({}, {line}, true);", rust_str(&file));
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
            SysFn::Ignored(_) => {}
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
                let _ = writeln!(
                    self.out,
                    "blk = match {}.truth() {{ Bit::One => {}, Bit::Zero => {}, _ => {} }}; continue 'run;",
                    self.vn(*cond),
                    then_.index(),
                    else_.index(),
                    x.index()
                );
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
                let v = self.vn(*value);
                let mut s = String::from("blk = ");
                for (label, target) in cases {
                    let conds: Vec<String> = label
                        .items
                        .iter()
                        .map(|it| match it {
                            CaseItem::Value(i) => {
                                format!("ops::case_match({m}, &{v}, &{})", self.vn(*i))
                            }
                            CaseItem::Range(lo, hi) => format!(
                                "ops::case_range(&{v}, &{}, &{}, {signed})",
                                self.vn(*lo),
                                self.vn(*hi)
                            ),
                        })
                        .collect();
                    let cond = if conds.is_empty() {
                        "false".to_string()
                    } else {
                        conds.join(" || ")
                    };
                    let _ = write!(s, "if {cond} {{ {} }} else ", target.index());
                }
                let warn = if matches!(check, UniqPrio::Unique | UniqPrio::Priority) {
                    let (f, l) = self.fileline(loc);
                    format!(
                        "k.ctx.warn(FileLine::new({}, {l}), \"case statement has no matching item and no default\"); ",
                        rust_str(&f)
                    )
                } else {
                    String::new()
                };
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
                let terms = self.terms_code(event)?;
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
                match mode {
                    Mode::Process => self.out.push_str("k.end(tc.tid); return;\n"),
                    Mode::Value => return unsup("$finish ends an initialiser"),
                }
            }
            Terminator::Assert {
                cond, pass, fail, ..
            } => {
                let _ = writeln!(
                    self.out,
                    "blk = if {}.truth() == Bit::One {{ {} }} else {{ {} }}; continue 'run;",
                    self.vn(*cond),
                    pass.index(),
                    fail.index()
                );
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
            Terminator::WaitCond { .. } => return unsup("wait(condition)"),
            Terminator::Fork { .. } => return unsup("fork"),
            Terminator::Disable(_) => return unsup("disable"),
            Terminator::ScopeEnter { .. } => return unsup("disable scope"),
        }
        Ok(())
    }

    fn frame_pid(&self) -> Res<usize> {
        self.frame
            .ok_or_else(|| GenError::Unsupported("suspension outside a frame".into()))
    }

    /// Statements assigning every constant value of the body (for arming event lists).
    pub fn const_defs(&mut self) -> Res<String> {
        let body = self.body;
        let saved = std::mem::take(&mut self.out);
        for (id, vd) in body.values.iter_enumerated() {
            if matches!(vd.op, Op::Const(_)) {
                self.emit_op(id, vd)?;
            }
        }
        Ok(std::mem::replace(&mut self.out, saved))
    }

    /// The `loop { match blk { .. } }` of the body. `start` is the statement initialising `blk`.
    pub fn emit_blocks(&mut self, mode: Mode, start: &str) -> Res<()> {
        let body = self.body;
        self.out.push_str(start);
        self.out.push_str("\n'run: loop { match blk {\n");
        for (bid, blk) in body.blocks.iter_enumerated() {
            let _ = writeln!(self.out, "{} => {{", bid.index());
            for v in &blk.ops {
                let vd = &body.values[*v];
                self.emit_op(*v, vd)?;
            }
            self.emit_term(blk, mode)?;
            self.out.push_str("}\n");
        }
        self.out
            .push_str("_ => unreachable!(\"bad block\"),\n} }\n");
        Ok(())
    }
}
