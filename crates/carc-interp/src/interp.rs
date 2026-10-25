// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Interpreter state, storage, place resolution and side-effect-free evaluation.

use crate::bitvec::{Bit, BitVec};
use crate::value::*;
use carc_ir::*;
use carcilator_rt::context::Context;
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::rc::Rc;

pub(crate) type Locals = Rc<RefCell<Vec<Value>>>;
pub(crate) type Res<T> = Result<T, String>;

/// Runtime options (the subset of Verilator's `+verilator+` switches that change semantics).
#[derive(Clone, Debug, Default)]
pub struct RtOptions {
    /// Initial value of four-state variables.
    pub x_initial: XInitial,
    /// `+plusargs` visible to `$test$plusargs` / `$value$plusargs` (including the `+`).
    pub plusargs: Vec<String>,
    /// Abort a time step after this many thread activations (0 = default of 50 million).
    pub max_activations: u64,
}

/// How the run ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ExitStatus {
    /// `$finish` executed.
    Finish,
    /// `$stop` or `$fatal` executed.
    Stop,
    /// No events left.
    Quiescent,
    /// Unsupported construct or malformed design.
    Error(String),
}

/// Net driver bookkeeping for resolved nets.
pub(crate) struct NetInfo {
    pub resolution: Resolution,
    pub drivers: Vec<(usize, BitVec)>,
    /// Drivers of a user-defined nettype, of any data type (`Resolution::User`).
    pub user: Vec<(usize, Value)>,
    /// Where a user resolution function is looked up and run (set once the instance is known).
    pub home: Option<(Owner, InstId)>,
}

pub(crate) struct Cell {
    pub value: Value,
    pub ty: TypeId,
    pub net: Option<NetInfo>,
    pub waiters: Vec<usize>,
    pub forced: bool,
    pub shadow: Option<Value>,
}

#[derive(Clone, Copy)]
pub(crate) enum Owner {
    Def(DefId),
    Pkg(PkgId),
    Class(ClassId),
}

/// Static type of a resolved place.
#[derive(Clone, Copy, Debug)]
pub(crate) enum PTy {
    T(TypeId),
    Raw(u32, bool),
}

pub(crate) struct CopyOut {
    pub loc: Loc,
    pub ty: PTy,
    pub local: usize,
}

pub(crate) struct Frame<'d> {
    pub owner: Owner,
    pub body: &'d Body,
    pub inst: InstId,
    pub func: Option<(Owner, FuncId)>,
    pub block: BlockId,
    pub pc: usize,
    pub vals: Vec<Value>,
    pub locals: Rc<RefCell<Vec<Value>>>,
    pub ret_to: Option<ValueId>,
    pub copyout: Vec<CopyOut>,
    pub fork_resume: Option<BlockId>,
}

pub(crate) struct Env<'a> {
    pub vals: &'a [Value],
    pub body: &'a Body,
    pub inst: InstId,
    pub pkg: Option<PkgId>,
    pub locals: &'a Rc<RefCell<Vec<Value>>>,
}

impl<'d> Frame<'d> {
    pub fn env(&self) -> Env<'_> {
        Env {
            vals: &self.vals,
            body: self.body,
            inst: self.inst,
            pkg: match self.owner {
                Owner::Pkg(p) => Some(p),
                Owner::Def(_) | Owner::Class(_) => None,
            },
            locals: &self.locals,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum ProcKindX {
    Initial,
    Final,
    Always,
    Comb,
}

#[derive(Clone)]
pub(crate) struct ProcInfo<'d> {
    pub inst: InstId,
    pub def: DefId,
    pub body: &'d Body,
    pub kind: ProcKindX,
    pub sens: Option<&'d EventExpr>,
    pub implicit_cells: Vec<usize>,
}

#[derive(Default)]
pub(crate) struct Meta<'d> {
    pub alive: bool,
    pub queued: bool,
    pub epoch: u64,
    pub program: bool,
    pub driver: Option<usize>,
    pub proc_info: Option<ProcInfo<'d>>,
    pub children: Vec<usize>,
    pub group: Option<usize>,
    pub running: bool,
    pub proc_key: Option<(InstId, usize)>,
}

pub(crate) struct Group {
    pub remaining: usize,
    pub join: JoinKind,
    pub parent: usize,
    pub woke: bool,
}

pub(crate) struct TermW {
    pub cell: usize,
    pub loc: Loc,
    pub edge: Edge,
    pub last: Value,
    pub iff: Option<(BodyId, InstId, Owner)>,
}

pub(crate) struct Waiter {
    pub thread: usize,
    pub epoch: u64,
    pub terms: Vec<TermW>,
}

pub(crate) struct PendingWrite {
    pub loc: Loc,
    pub ty: PTy,
    pub value: Value,
    pub driver: Option<usize>,
}

pub(crate) enum Item {
    Run(usize),
    Write(PendingWrite),
}

#[derive(Default)]
pub(crate) struct Regions {
    pub active: VecDeque<Item>,
    pub inactive: VecDeque<Item>,
    pub nba: VecDeque<Item>,
    pub reactive: VecDeque<Item>,
    pub re_inactive: VecDeque<Item>,
    pub re_nba: VecDeque<Item>,
}

pub(crate) struct Postponed<'d> {
    pub fmt: String,
    pub args: Vec<ValueId>,
    pub frame: Frame<'d>,
    pub fd: Option<u32>,
    pub last: Option<Vec<Value>>,
}

/// The reference interpreter.
pub struct Interp<'d> {
    pub(crate) d: &'d Design,
    pub(crate) opts: RtOptions,
    /// The output and time context.
    pub ctx: Context,
    pub(crate) cells: Vec<Cell>,
    pub(crate) inst_cells: Vec<Vec<usize>>,
    pub(crate) pkg_cells: Vec<Vec<usize>>,
    pub(crate) waiters: Vec<Option<Waiter>>,
    pub(crate) meta: Vec<Meta<'d>>,
    pub(crate) frames: Vec<Vec<Frame<'d>>>,
    pub(crate) groups: Vec<Group>,
    pub(crate) regions: Regions,
    pub(crate) timeq: BTreeMap<u64, Vec<Item>>,
    pub(crate) strobes: Vec<Postponed<'d>>,
    pub(crate) monitor: Option<Postponed<'d>>,
    pub(crate) dpi: Option<Box<dyn crate::dpi::DpiHost + 'd>>,
    /// `$monitoroff` in effect.
    pub(crate) monitor_off: bool,
    pub(crate) files: HashMap<u32, std::fs::File>,
    pub(crate) next_fd: u32,
    pub(crate) statics: HashMap<(usize, usize, usize), Locals>,
    /// Static properties of each class.
    pub(crate) class_statics: Vec<Locals>,
    pub(crate) next_driver: usize,
    /// Non-default drive strengths by driver id (LRM 28.11); empty in strength-free designs.
    pub(crate) strengths: HashMap<usize, DriveStrength>,
    pub(crate) finish: Option<ExitStatus>,
    pub(crate) activations: u64,
    pub(crate) finals: Vec<usize>,
}

impl<'d> Interp<'d> {
    /// Build the interpreter state for `d`.
    pub fn new(d: &'d Design, opts: RtOptions, mut ctx: Context) -> Self {
        ctx.set_time_precision(i32::from(d.timescale.precision.0));
        ctx.set_time_unit(i32::from(d.timescale.unit.0));
        let mut it = Interp {
            d,
            opts,
            ctx,
            cells: Vec::new(),
            inst_cells: Vec::new(),
            pkg_cells: Vec::new(),
            waiters: Vec::new(),
            meta: vec![Meta::default()],
            frames: vec![Vec::new()],
            groups: Vec::new(),
            regions: Regions::default(),
            timeq: BTreeMap::new(),
            strobes: Vec::new(),
            monitor: None,
            dpi: None,
            monitor_off: false,
            files: HashMap::new(),
            next_fd: 3,
            statics: HashMap::new(),
            class_statics: Vec::new(),
            next_driver: 0,
            strengths: HashMap::new(),
            finish: None,
            activations: 0,
            finals: Vec::new(),
        };
        it.build_cells();
        it
    }

    pub(crate) fn new_cell(&mut self, v: &Var) -> usize {
        let xi = self.opts.x_initial;
        let t = &self.d.types;
        let (value, net) = match &v.kind {
            VarKind::Param { value } => (coerce(t, v.ty, from_const(value)), None),
            VarKind::Net {
                resolution: Resolution::User(f),
                ..
            } => (
                default_value(t, v.ty, xi),
                Some(NetInfo {
                    resolution: Resolution::User(*f),
                    drivers: Vec::new(),
                    user: Vec::new(),
                    home: None,
                }),
            ),
            VarKind::Net { resolution, .. } if t.is_bits(v.ty) => {
                let w = t.bits_info(v.ty).map_or(1, |i| i.width);
                let z = if t.bits_info(v.ty).is_some_and(|i| i.four_state) {
                    BitVec::all_z(w)
                } else {
                    BitVec::zero(w)
                };
                let value = match resolution {
                    Resolution::Tri0 => BitVec::zero(w),
                    Resolution::Tri1 => BitVec::ones(w),
                    _ => z,
                };
                (
                    Value::Bits(value),
                    Some(NetInfo {
                        resolution: *resolution,
                        drivers: Vec::new(),
                        user: Vec::new(),
                        home: None,
                    }),
                )
            }
            VarKind::Port { .. } if t.is_bits(v.ty) => {
                let net = Some(NetInfo {
                    resolution: Resolution::Wire,
                    drivers: Vec::new(),
                    user: Vec::new(),
                    home: None,
                });
                (default_value(t, v.ty, xi), net)
            }
            _ => (default_value(t, v.ty, xi), None),
        };
        self.cells.push(Cell {
            value,
            ty: v.ty,
            net,
            waiters: Vec::new(),
            forced: false,
            shadow: None,
        });
        self.cells.len() - 1
    }

    fn set_net_homes(&mut self, cells: &[usize], home: (Owner, Option<InstId>)) {
        let Some(inst) = home.1 else { return };
        for &c in cells {
            if let Some(n) = self.cells[c].net.as_mut() {
                n.home = Some((home.0, inst));
            }
        }
    }

    fn build_cells(&mut self) {
        let d = self.d;
        for c in d.classes.iter() {
            let vals = c
                .statics
                .iter()
                .map(|(_, t)| default_value(&d.types, *t, self.opts.x_initial))
                .collect();
            self.class_statics.push(Rc::new(RefCell::new(vals)));
        }
        for (pid, p) in d.packages.iter_enumerated() {
            let ids: Vec<usize> = p.vars.iter().map(|v| self.new_cell(v)).collect();
            let home = (Owner::Pkg(pid), d.tops.first().copied());
            self.set_net_homes(&ids, home);
            self.pkg_cells.push(ids);
        }
        for (iid, inst) in d.insts.iter_enumerated() {
            let def = &d.defs[inst.def];
            let ids: Vec<usize> = def.vars.iter().map(|v| self.new_cell(v)).collect();
            self.set_net_homes(&ids, (Owner::Def(inst.def), Some(iid)));
            self.inst_cells.push(ids);
        }
        for (iid, inst) in d.insts.iter_enumerated() {
            for pb in &inst.ports {
                if let PortBinding::Alias { port, target } = pb {
                    let parent = inst.parent.unwrap_or(iid);
                    if let Some(ti) = self.walk(parent, &target.path) {
                        let tc = self.inst_cells[ti.index()][target.var.index()];
                        self.inst_cells[iid.index()][port.index()] = tc;
                    }
                }
            }
        }
    }

    /// Follow a hierarchical path from `from`.
    pub(crate) fn walk(&self, from: InstId, path: &HierPath) -> Option<InstId> {
        let mut cur = match path.root {
            HierRoot::Up(n) => {
                let mut c = from;
                for _ in 0..n {
                    c = self.d.insts[c].parent?;
                }
                c
            }
            HierRoot::Top(n) => *self.d.tops.get(n as usize)?,
        };
        for s in &path.steps {
            cur = *self.d.insts[cur].children.get(*s as usize)?;
        }
        Some(cur)
    }

    // ----------------------------------------------------------------------------------
    // Places
    // ----------------------------------------------------------------------------------

    fn pty_bits(&self, p: PTy) -> Option<BitsInfo> {
        match p {
            PTy::T(t) => self.d.types.bits_info(t),
            PTy::Raw(w, f) => Some(BitsInfo {
                width: w,
                signed: false,
                four_state: f,
            }),
        }
    }

    pub(crate) fn pty_width(&self, p: PTy) -> u32 {
        self.pty_bits(p).map_or(1, |i| i.width)
    }

    fn push_bits(steps: &mut Vec<Step>, lsb: i64, w: u32) {
        if let Some(Step::Bits(l0, _)) = steps.last().cloned() {
            steps.pop();
            steps.push(Step::Bits(l0 + lsb, w));
        } else {
            steps.push(Step::Bits(lsb, w));
        }
    }

    fn index_value(&self, env: &Env, v: ValueId) -> Res<Option<i64>> {
        let signed = self
            .d
            .types
            .bits_info(env.body.values[v].ty)
            .is_some_and(|i| i.signed);
        Ok(env.vals[v.index()].bits()?.to_i64(signed))
    }

    /// Resolve a place to a location; `None` for an unknown or out-of-range index.
    pub(crate) fn resolve(&self, env: &Env, p: &Place) -> Res<Option<(Loc, PTy)>> {
        let types = &self.d.types;
        Ok(match p {
            Place::Var(v) => {
                if let Some(pk) = env.pkg {
                    let c = self.pkg_cells[pk.index()][v.index()];
                    let ty = self.d.packages[pk].vars[*v].ty;
                    Some((root_cell(c), PTy::T(ty)))
                } else {
                    let c = self.inst_cells[env.inst.index()][v.index()];
                    let def = &self.d.defs[self.d.insts[env.inst].def];
                    Some((root_cell(c), PTy::T(def.vars[*v].ty)))
                }
            }
            Place::Local(l) => Some((
                Loc {
                    root: Root::Local(env.locals.clone(), l.index()),
                    steps: vec![],
                },
                PTy::T(env.body.locals[*l].ty),
            )),
            Place::Hier(path, v) => {
                let i = self
                    .walk(env.inst, path)
                    .ok_or_else(|| format!("unresolvable hierarchical path {path:?}"))?;
                let c = self.inst_cells[i.index()][v.index()];
                let ty = self.d.defs[self.d.insts[i].def].vars[*v].ty;
                Some((root_cell(c), PTy::T(ty)))
            }
            Place::Pkg(pk, v) => {
                let c = self.pkg_cells[pk.index()][v.index()];
                Some((root_cell(c), PTy::T(self.d.packages[*pk].vars[*v].ty)))
            }
            Place::ClassField(h, f) => {
                let Value::Handle(o) = &env.vals[h.index()] else {
                    return Err(format!(
                        "class field of a non-handle {:?}",
                        env.vals[h.index()]
                    ));
                };
                let Some(o) = o else {
                    return Err("null object dereference".into());
                };
                let Type::Class(c) = types.get(env.body.values[*h].ty) else {
                    return Err("class field of a non-class value".into());
                };
                let ty = self
                    .d
                    .class_fields(*c)
                    .get(f.index())
                    .map(|x| x.1)
                    .ok_or_else(|| format!("class {c} has no field {f}"))?;
                Some((
                    Loc {
                        root: Root::Local(o.fields.clone(), f.index()),
                        steps: vec![],
                    },
                    PTy::T(ty),
                ))
            }
            Place::ClassStatic(c, i) => {
                let ty = self.d.classes[*c].statics[*i as usize].1;
                Some((
                    Loc {
                        root: Root::Local(self.class_statics[c.index()].clone(), *i as usize),
                        steps: vec![],
                    },
                    PTy::T(ty),
                ))
            }
            Place::Concat(_) => return Err("concatenation place used as a single location".into()),
            Place::Index(b, i) => {
                let Some((mut loc, pty)) = self.resolve(env, b)? else {
                    return Ok(None);
                };
                if let PTy::T(t) = pty {
                    #[allow(clippy::collapsible_if)]
                    if let Type::Assoc { elem, key } = types.get(t) {
                        let kv = match (&env.vals[i.index()], key) {
                            (Value::Bits(b), _) if b.has_unknown() => return Ok(None),
                            (Value::Bits(b), Some(kt)) => {
                                coerce(types, *kt, Value::Bits(b.clone()))
                            }
                            (v, _) => v.clone(),
                        };
                        let signed = key
                            .and_then(|k| types.bits_info(k))
                            .is_some_and(|i| i.signed);
                        let default = default_value(types, *elem, self.opts.x_initial);
                        loc.steps.push(Step::Key {
                            key: Rc::new(kv),
                            signed,
                            default: Rc::new(default),
                        });
                        return Ok(Some((loc, PTy::T(*elem))));
                    }
                }
                let Some(idx) = self.index_value(env, *i)? else {
                    return Ok(None);
                };
                match pty {
                    PTy::Raw(_, f) => {
                        Self::push_bits(&mut loc.steps, idx, 1);
                        Some((loc, PTy::Raw(1, f)))
                    }
                    PTy::T(t) => match types.get(t) {
                        Type::Queue { elem, .. } | Type::Dynamic { elem } => {
                            if idx < 0 {
                                None
                            } else {
                                let q = matches!(types.get(t), Type::Queue { .. });
                                loc.steps.push(if q {
                                    Step::QElem(idx as usize)
                                } else {
                                    Step::Elem(idx as usize)
                                });
                                Some((loc, PTy::T(*elem)))
                            }
                        }
                        Type::Unpacked { elem, range } => match range.position(idx) {
                            Some(pos) => {
                                loc.steps.push(Step::Elem(pos as usize));
                                Some((loc, PTy::T(*elem)))
                            }
                            None => None,
                        },
                        Type::Bits {
                            view: Some(PackedView::Array { range, elem }),
                            ..
                        } => {
                            let ew = types.bits_info(*elem).map_or(1, |i| i.width);
                            match range.offset(idx) {
                                Some(off) => {
                                    Self::push_bits(
                                        &mut loc.steps,
                                        i64::from(off) * i64::from(ew),
                                        ew,
                                    );
                                    Some((loc, PTy::T(*elem)))
                                }
                                None => None,
                            }
                        }
                        Type::Bits { four_state, .. } => {
                            Self::push_bits(&mut loc.steps, idx, 1);
                            Some((loc, PTy::Raw(1, *four_state)))
                        }
                        Type::Enum { base, .. } => {
                            let f = types.bits_info(*base).is_some_and(|i| i.four_state);
                            Self::push_bits(&mut loc.steps, idx, 1);
                            Some((loc, PTy::Raw(1, f)))
                        }
                        other => return Err(format!("unsupported: index into {other:?}")),
                    },
                }
            }
            Place::Slice(b, i, w, _) => {
                let Some((mut loc, pty)) = self.resolve(env, b)? else {
                    return Ok(None);
                };
                let Some(lsb) = self.index_value(env, *i)? else {
                    return Ok(None);
                };
                let f = self.pty_bits(pty).is_some_and(|i| i.four_state);
                Self::push_bits(&mut loc.steps, lsb, *w);
                Some((loc, PTy::Raw(*w, f)))
            }
            Place::Field(b, k) => {
                let Some((mut loc, pty)) = self.resolve(env, b)? else {
                    return Ok(None);
                };
                let PTy::T(t) = pty else {
                    return Err("field of untyped place".into());
                };
                let k = *k as usize;
                match types.get(t) {
                    Type::Struct { fields } => {
                        loc.steps.push(Step::Elem(k));
                        Some((loc, PTy::T(fields[k].1)))
                    }
                    Type::Bits {
                        view: Some(PackedView::Struct(fs) | PackedView::Union(fs)),
                        ..
                    } => {
                        let f = &fs[k];
                        let w = types.bits_info(f.ty).map_or(1, |i| i.width);
                        Self::push_bits(&mut loc.steps, i64::from(f.lsb), w);
                        Some((loc, PTy::T(f.ty)))
                    }
                    other => return Err(format!("unsupported: field of {other:?}")),
                }
            }
        })
    }

    pub(crate) fn get_loc(&self, loc: &Loc) -> Value {
        match &loc.root {
            Root::Cell(c) => get_steps(&self.cells[*c].value, &loc.steps),
            Root::Local(rc, i) => get_steps(&rc.borrow()[*i], &loc.steps),
        }
        .unwrap_or(Value::Void)
    }

    /// Value read through a place (X when the index is unknown or out of range).
    pub(crate) fn read_place(&self, env: &Env, p: &Place, ty: TypeId) -> Res<Value> {
        Ok(match self.resolve(env, p)? {
            Some((loc, _)) => match self.get_loc(&loc) {
                Value::Void => unknown_value(&self.d.types, ty),
                v => v,
            },
            None => unknown_value(&self.d.types, ty),
        })
    }

    pub(crate) fn coerce_pty(&self, p: PTy, v: Value) -> Value {
        match (p, v) {
            (PTy::T(t), v) => coerce(&self.d.types, t, v),
            (PTy::Raw(w, f), Value::Bits(b)) => Value::Bits(coerce_bits(b, w, f)),
            (_, v) => v,
        }
    }

    // ----------------------------------------------------------------------------------
    // Pure evaluation
    // ----------------------------------------------------------------------------------

    fn vbits<'a>(&self, env: &'a Env, v: ValueId) -> Res<&'a BitVec> {
        env.vals[v.index()].bits()
    }

    fn vinfo(&self, env: &Env, v: ValueId) -> BitsInfo {
        self.d
            .types
            .bits_info(env.body.values[v].ty)
            .unwrap_or(BitsInfo {
                width: 1,
                signed: false,
                four_state: true,
            })
    }

    fn fit(&self, ty: TypeId, b: BitVec) -> Value {
        match self.d.types.bits_info(ty) {
            Some(i) => Value::Bits(coerce_bits(b, i.width, i.four_state)),
            None => Value::Bits(b),
        }
    }

    /// Evaluate an op without side effects. Effectful ops are handled by the scheduler.
    pub(crate) fn eval_pure(&self, env: &Env, vd: &ValueDef) -> Res<Value> {
        let ty = vd.ty;
        Ok(match &vd.op {
            Op::Read(p) => self.read_place(env, p, ty)?,
            Op::Const(c) => coerce(&self.d.types, ty, from_const(c)),
            Op::Un(op, a) => {
                let x = self.vbits(env, *a)?;
                let r = match op {
                    UnOp::Neg => x.neg(),
                    UnOp::Not => x.not(),
                    UnOp::RedAnd => x.red_and(),
                    UnOp::RedOr => x.red_or(),
                    UnOp::RedXor => x.red_xor(),
                    UnOp::RedNand => x.red_and().not(),
                    UnOp::RedNor => x.red_or().not(),
                    UnOp::RedXnor => x.red_xor().not(),
                    UnOp::LogNot => x.log_not(),
                };
                self.fit(ty, r)
            }
            Op::Bin(op, a, b) => {
                let (ia, ib) = (self.vinfo(env, *a), self.vinfo(env, *b));
                let signed = ia.signed && ib.signed;
                let (mut x, mut y) = (self.vbits(env, *a)?.clone(), self.vbits(env, *b)?.clone());
                if !op.is_shift_or_pow() && !op.is_logical() {
                    let w = x.width().max(y.width());
                    x = x.extend(w, ia.signed && signed);
                    y = y.extend(w, ib.signed && signed);
                }
                use BinOp::*;
                let r = match op {
                    Add => x.add(&y),
                    Sub => x.sub(&y),
                    Mul => x.mul(&y),
                    Div => x.div(&y, signed),
                    Mod => x.rem(&y, signed),
                    Pow => x.pow(&y, ia.signed, ib.signed),
                    And => x.and(&y),
                    Or => x.or(&y),
                    Xor => x.xor(&y),
                    Xnor => x.xnor(&y),
                    Shl => x.shl(&y),
                    Shr => x.shr(&y),
                    AShr => x.shrs(&y, ia.signed),
                    Eq => x.eq(&y),
                    Ne => x.neq(&y),
                    CaseEq => x.case_eq(&y),
                    CaseNe => x.case_neq(&y),
                    WildEq => x.wild_eq(&y),
                    WildNe => x.wild_neq(&y),
                    Lt => x.lt(&y, signed),
                    Le => x.le(&y, signed),
                    Gt => x.gt(&y, signed),
                    Ge => x.ge(&y, signed),
                    LogAnd => x.log_and(&y),
                    LogOr => x.log_or(&y),
                    LogImpl => x.log_if(&y),
                    LogEquiv => x.log_eq(&y),
                };
                self.fit(ty, r)
            }
            Op::Inside(v, items) => {
                let info = self.vinfo(env, *v);
                let x = self.vbits(env, *v)?;
                let mut any_x = false;
                let mut hit = false;
                for it in items {
                    let r = match it {
                        InsideItem::Value(y) => x.wild_eq(self.vbits(env, *y)?).bit(0),
                        InsideItem::Range(lo, hi) => {
                            let s = info.signed && self.vinfo(env, *lo).signed;
                            let a = x.ge(self.vbits(env, *lo)?, s);
                            let b = x.le(self.vbits(env, *hi)?, s);
                            a.and(&b).bit(0)
                        }
                    };
                    match r {
                        Bit::One => {
                            hit = true;
                            break;
                        }
                        Bit::Zero => {}
                        _ => any_x = true,
                    }
                }
                Value::bit(if hit {
                    Bit::One
                } else if any_x {
                    Bit::X
                } else {
                    Bit::Zero
                })
            }
            Op::Concat(vs) => {
                let parts: Vec<&BitVec> =
                    vs.iter().map(|v| self.vbits(env, *v)).collect::<Res<_>>()?;
                self.fit(ty, BitVec::concat(&parts))
            }
            Op::Replicate(v, n) => self.fit(ty, self.vbits(env, *v)?.repl(*n)),
            Op::Extract { value, lsb, width } => {
                let b = self.vbits(env, *value)?;
                match self.index_value(env, *lsb)? {
                    Some(l) => self.fit(ty, b.sel(l, *width)),
                    None => self.fit(ty, BitVec::all_x(*width)),
                }
            }
            Op::ZExt(a) => self.fit(ty, self.vbits(env, *a)?.clone()),
            Op::SExt(a) => {
                let w = self.d.types.bits_info(ty).map_or(1, |i| i.width);
                self.fit(ty, self.vbits(env, *a)?.sext(w))
            }
            Op::Trunc(a) => self.fit(ty, self.vbits(env, *a)?.clone()),
            Op::Cast(a) => self.fit(ty, self.vbits(env, *a)?.clone()),
            Op::Mux(c, a, b) => {
                let (va, vb) = (&env.vals[a.index()], &env.vals[b.index()]);
                match self.vbits(env, *c)?.truth() {
                    Bit::One => va.clone(),
                    Bit::Zero => vb.clone(),
                    _ => match (va, vb) {
                        (Value::Bits(x), Value::Bits(y)) => {
                            let w = x.width().max(y.width());
                            let (x, y) = (x.resize(w), y.resize(w));
                            let mut r = x.clone();
                            for i in 0..w {
                                if x.bit(i) != y.bit(i) || x.bit(i).is_unknown() {
                                    r.set_bit(i, Bit::X);
                                }
                            }
                            self.fit(ty, r)
                        }
                        (x, y) if x == y => x.clone(),
                        (x, _) => x.clone(),
                    },
                }
            }
            Op::RealBin(op, a, b) => {
                let (x, y) = (env.vals[a.index()].real()?, env.vals[b.index()].real()?);
                use RealBinOp::*;
                let p = |c: bool| Value::bit(if c { Bit::One } else { Bit::Zero });
                match op {
                    Add => Value::Real(x + y),
                    Sub => Value::Real(x - y),
                    Mul => Value::Real(x * y),
                    Div => Value::Real(x / y),
                    Pow => Value::Real(x.powf(y)),
                    Atan2 => Value::Real(x.atan2(y)),
                    Hypot => Value::Real(x.hypot(y)),
                    Eq => p(x == y),
                    Ne => p(x != y),
                    Lt => p(x < y),
                    Le => p(x <= y),
                    Gt => p(x > y),
                    Ge => p(x >= y),
                    LogAnd => p(x != 0.0 && y != 0.0),
                    LogOr => p(x != 0.0 || y != 0.0),
                }
            }
            Op::RealUn(op, a) => {
                let x = env.vals[a.index()].real()?;
                use RealUnOp::*;
                Value::Real(match op {
                    Neg => -x,
                    LogNot => return Ok(Value::bit(if x == 0.0 { Bit::One } else { Bit::Zero })),
                    Sqrt => x.sqrt(),
                    Exp => x.exp(),
                    Ln => x.ln(),
                    Log10 => x.log10(),
                    Floor => x.floor(),
                    Ceil => x.ceil(),
                    Sin => x.sin(),
                    Cos => x.cos(),
                    Tan => x.tan(),
                    Asin => x.asin(),
                    Acos => x.acos(),
                    Atan => x.atan(),
                    Sinh => x.sinh(),
                    Cosh => x.cosh(),
                    Tanh => x.tanh(),
                    Asinh => x.asinh(),
                    Acosh => x.acosh(),
                    Atanh => x.atanh(),
                })
            }
            Op::IntToReal(a) => {
                let i = self.vinfo(env, *a);
                let b = self.vbits(env, *a)?;
                let b = BitVec::from_planes(
                    b.width(),
                    &b.val_plane()
                        .iter()
                        .zip(b.unk_plane())
                        .map(|(v, u)| v & !u)
                        .collect::<Vec<_>>(),
                    &vec![0; b.val_plane().len()],
                );
                let mut r = 0.0f64;
                let neg = i.signed && b.msb() == Bit::One;
                let mag = if neg { b.neg() } else { b };
                for l in mag.val_plane().iter().rev() {
                    r = r * 18446744073709551616.0 + *l as f64;
                }
                Value::Real(if neg { -r } else { r })
            }
            Op::RealToInt(a) => {
                let x = env.vals[a.index()].real()?;
                let w = self.d.types.bits_info(ty).map_or(32, |i| i.width);
                let r = x.round();
                let b = if r.is_finite() {
                    BitVec::from_i64(w.max(64), r as i64).resize(w)
                } else {
                    BitVec::zero(w)
                };
                self.fit(ty, b)
            }
            Op::BitsToReal(a) => Value::Real(f64::from_bits(self.vbits(env, *a)?.low_u64())),
            Op::RealToBits(a) => Value::u(64, env.vals[a.index()].real()?.to_bits()),
            Op::Str(op, args) => self.eval_str(env, ty, *op, args)?,
            Op::HandleEq { a, b, ne } => {
                let same = env.vals[a.index()] == env.vals[b.index()];
                Value::Bits(BitVec::from_u64(1, u64::from(same != *ne)))
            }
            Op::InstanceOf(a, c) => {
                let hit = match &env.vals[a.index()] {
                    Value::Handle(Some(o)) => self.d.class_derives(o.class, *c),
                    _ => false,
                };
                Value::Bits(BitVec::from_u64(1, u64::from(hit)))
            }
            Op::DownCast(a, c) => match &env.vals[a.index()] {
                Value::Handle(Some(o)) if self.d.class_derives(o.class, *c) => {
                    env.vals[a.index()].clone()
                }
                _ => Value::Handle(None),
            },
            Op::Triggered(p) => match self.resolve(env, p)? {
                Some((loc, _)) => match self.get_loc(&loc) {
                    Value::Event { count, time } => {
                        Value::bit(if count > 0 && time == self.ctx.time {
                            Bit::One
                        } else {
                            Bit::Zero
                        })
                    }
                    _ => Value::bit(Bit::Zero),
                },
                None => Value::bit(Bit::Zero),
            },
            other => return Err(format!("not a pure op: {other:?}")),
        })
    }

    fn eval_str(&self, env: &Env, ty: TypeId, op: StrOp, args: &[ValueId]) -> Res<Value> {
        let s = |i: usize| env.vals[args[i].index()].string_bytes();
        let int = |i: usize| -> i64 {
            env.vals[args[i].index()]
                .bits()
                .ok()
                .and_then(|b| b.to_i64(true))
                .unwrap_or(0)
        };
        let bit = |c: bool| Value::bit(if c { Bit::One } else { Bit::Zero });
        let w = self.d.types.bits_info(ty).map_or(32, |i| i.width);
        let num = |v: i64| Value::Bits(BitVec::from_i64(w.max(1), v));
        Ok(match op {
            StrOp::Len => num(s(0).len() as i64),
            StrOp::Concat => Value::Str((0..args.len()).flat_map(s).collect()),
            StrOp::Replicate => Value::Str(s(0).repeat(int(1).max(0) as usize)),
            StrOp::Substr => {
                let x = s(0);
                let (lo, hi) = (int(1), int(2));
                if lo < 0 || hi < lo || hi as usize >= x.len() {
                    Value::Str(Vec::new())
                } else {
                    Value::Str(x[lo as usize..=hi as usize].to_vec())
                }
            }
            StrOp::Eq => bit(s(0) == s(1)),
            StrOp::Ne => bit(s(0) != s(1)),
            StrOp::Lt => bit(s(0) < s(1)),
            StrOp::Le => bit(s(0) <= s(1)),
            StrOp::Gt => bit(s(0) > s(1)),
            StrOp::Ge => bit(s(0) >= s(1)),
            StrOp::Compare => num(match s(0).cmp(&s(1)) {
                std::cmp::Ordering::Less => -1,
                std::cmp::Ordering::Equal => 0,
                std::cmp::Ordering::Greater => 1,
            }),
            StrOp::ICompare => num(
                match s(0).to_ascii_lowercase().cmp(&s(1).to_ascii_lowercase()) {
                    std::cmp::Ordering::Less => -1,
                    std::cmp::Ordering::Equal => 0,
                    std::cmp::Ordering::Greater => 1,
                },
            ),
            StrOp::ToUpper => Value::Str(s(0).to_ascii_uppercase()),
            StrOp::ToLower => Value::Str(s(0).to_ascii_lowercase()),
            StrOp::Atoi | StrOp::Atohex | StrOp::Atooct | StrOp::Atobin => {
                let radix = match op {
                    StrOp::Atohex => 16,
                    StrOp::Atooct => 8,
                    StrOp::Atobin => 2,
                    _ => 10,
                };
                let text: String = String::from_utf8_lossy(&s(0)).replace('_', "");
                let t = text.trim();
                let (neg, t) = match t.strip_prefix('-') {
                    Some(r) => (true, r),
                    None => (false, t),
                };
                let digits: String = t.chars().take_while(|c| c.is_digit(radix)).collect();
                let v = i64::from_str_radix(&digits, radix).unwrap_or(0);
                num(if neg { -v } else { v })
            }
            StrOp::Atoreal => Value::Real(
                String::from_utf8_lossy(&s(0))
                    .trim()
                    .parse::<f64>()
                    .unwrap_or(0.0),
            ),
            StrOp::Getc => {
                let x = s(0);
                let i = int(1);
                num(if i >= 0 && (i as usize) < x.len() {
                    i64::from(x[i as usize])
                } else {
                    0
                })
            }
            StrOp::Putc => {
                let mut x = s(0);
                let (i, c) = (int(1), int(2) as u8);
                if i >= 0 && (i as usize) < x.len() && c != 0 {
                    x[i as usize] = c;
                }
                Value::Str(x)
            }
            StrOp::Itoa => {
                let b = self.vbits(env, args[0])?;
                let signed = self.vinfo(env, args[0]).signed;
                Value::Str(match b.to_i64(signed) {
                    Some(v) => v.to_string().into_bytes(),
                    None => b"0".to_vec(),
                })
            }
            StrOp::Hextoa | StrOp::Octtoa | StrOp::Bintoa => {
                let b = self.vbits(env, args[0])?;
                let k = match op {
                    StrOp::Hextoa => 4,
                    StrOp::Octtoa => 3,
                    _ => 1,
                };
                let mut digits = Vec::new();
                let mut lsb = 0;
                while lsb < b.width() {
                    let d = b.sel(i64::from(lsb), k).low_u64();
                    digits.push(char::from_digit(d as u32, 16).unwrap_or('0') as u8);
                    lsb += k;
                }
                while digits.len() > 1 && digits.last() == Some(&b'0') {
                    digits.pop();
                }
                digits.reverse();
                Value::Str(digits)
            }
            StrOp::Realtoa => {
                let r = env.vals[args[0].index()].real()?;
                Value::Str(carcilator_rt::fmt::format(
                    &self.ctx,
                    &carcilator_rt::fmt::FmtSpec::new(b"%g"),
                    &[carcilator_rt::fmt::Arg::Real(r)],
                ))
            }
            StrOp::FromBits => Value::Str(bits_to_string(self.vbits(env, args[0])?)),
            StrOp::ToBits => {
                let x = s(0);
                let mut b = BitVec::zero(w);
                for (k, c) in x.iter().rev().enumerate() {
                    b.set_slice(k as i64 * 8, &BitVec::from_u64(8, u64::from(*c)));
                }
                Value::Bits(b)
            }
        })
    }
}

fn root_cell(c: usize) -> Loc {
    Loc {
        root: Root::Cell(c),
        steps: vec![],
    }
}
