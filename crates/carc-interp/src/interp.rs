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
                Owner::Def(_) => None,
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
    pub(crate) files: HashMap<u32, std::fs::File>,
    pub(crate) next_fd: u32,
    pub(crate) statics: HashMap<(usize, usize, usize), Locals>,
    pub(crate) next_driver: usize,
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
            files: HashMap::new(),
            next_fd: 3,
            statics: HashMap::new(),
            next_driver: 0,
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
                    }),
                )
            }
            VarKind::Port { .. } if t.is_bits(v.ty) => {
                let net = Some(NetInfo {
                    resolution: Resolution::Wire,
                    drivers: Vec::new(),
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

    fn build_cells(&mut self) {
        let d = self.d;
        for p in d.packages.iter() {
            let ids: Vec<usize> = p.vars.iter().map(|v| self.new_cell(v)).collect();
            self.pkg_cells.push(ids);
        }
        for inst in d.insts.iter() {
            let def = &d.defs[inst.def];
            let ids: Vec<usize> = def.vars.iter().map(|v| self.new_cell(v)).collect();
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
        if let Some(Step::Bits(l0, _)) = steps.last().copied() {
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
            Place::ClassField(..) => return Err("unsupported: class fields".into()),
            Place::Concat(_) => return Err("concatenation place used as a single location".into()),
            Place::Index(b, i) => {
                let Some((mut loc, pty)) = self.resolve(env, b)? else {
                    return Ok(None);
                };
                let Some(idx) = self.index_value(env, *i)? else {
                    return Ok(None);
                };
                match pty {
                    PTy::Raw(_, f) => {
                        Self::push_bits(&mut loc.steps, idx, 1);
                        Some((loc, PTy::Raw(1, f)))
                    }
                    PTy::T(t) => match types.get(t) {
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

    /// Evaluate an op without side effects. Effectful ops are handled by the scheduler.
    pub(crate) fn eval_pure(&self, env: &Env, vd: &ValueDef) -> Res<Value> {
        let ty = vd.ty;
        match &vd.op {
            Op::Read(p) => self.read_place(env, p, ty),
            Op::Triggered(p) => Ok(match self.resolve(env, p)? {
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
            }),
            _ => crate::pure::eval_pure_op(&self.d.types, env.body, env.vals, vd),
        }
    }
}

fn root_cell(c: usize) -> Loc {
    Loc {
        root: Root::Cell(c),
        steps: vec![],
    }
}
