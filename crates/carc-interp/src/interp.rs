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
    /// Wake the processes waiting on one signal change newest-subscriber first. The LRM leaves
    /// the order of simultaneously triggered processes open; this is the order the reference
    /// (Verilator) produces on the eight acceptance designs, so races resolve the same way.
    pub wake_verilator_order: bool,
    /// Instance name of the model (Verilator's `Vtop{"top"}` name): the `%m` prefix.
    pub top_name: Option<String>,
    /// `--x-initial-edge`: every sensitivity trigger fires once at initialisation.
    pub x_initial_edge: bool,
    /// `--legacy-random-stream`: one global RNG stream for all processes (Verilator's
    /// `vl_thread_rng`), not the per-process RNGs of IEEE 1800-2023 18.14.
    pub legacy_random_stream: bool,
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
    /// The net's type is two-state: conflicting drivers resolve as Verilator's OR (see
    /// `resolve_net`).
    pub two_state: bool,
    /// Drivers of a user-defined nettype, of any data type (`Resolution::User`).
    pub user: Vec<(usize, Value)>,
    /// Where a user resolution function is looked up and run (set once the instance is known).
    pub home: Option<(Owner, InstId)>,
    /// A variable procedural blocks drive with Z (`VarAttrs::proc_tri`): the stores of every
    /// process are drivers. Otherwise only continuous drivers count and a procedural store
    /// overwrites the value.
    pub proc: bool,
}

pub(crate) struct Cell {
    pub value: Value,
    pub ty: TypeId,
    pub net: Option<NetInfo>,
    pub waiters: Vec<usize>,
    pub forced: bool,
    /// The forced bits of a bit-vector cell forced through a select (`force v[2] = 1`); `None`
    /// with `forced` is the whole cell. Writes keep these bits (Verilator `__VforceEn`).
    pub force_mask: Option<BitVec>,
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
    pub code: Option<&'static crate::native::CodeBody>,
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

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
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
    /// An `always_comb` (see `Regions::comb_late`).
    pub always_comb: bool,
}

/// An entered named block that a `disable` can leave (see `Terminator::ScopeEnter`).
#[derive(Clone)]
pub(crate) struct ScopeEntry {
    pub scope: u32,
    /// Index of the frame the block lives in.
    pub depth: usize,
    /// Where the owning thread continues when the block is disabled.
    pub exit: BlockId,
    /// The module instance: a `disable` reaches every activation within its instance (LRM 9.6.2).
    pub inst: InstId,
}

#[derive(Default)]
pub(crate) struct Meta<'d> {
    /// Bumped when queued run items of the thread become stale (a `disable` redirected it).
    pub run_gen: u64,
    /// Event-term values at the moment an `always @(...)` block woke. A body that runs to its
    /// end without suspending re-arms against these, so a change it made itself to a signal in
    /// its own event list wakes it again (Verilator evaluates triggers by value comparison).
    pub snap: Option<Vec<Value>>,
    /// The event terms' locations, to sample `snap` when the woken thread actually starts
    /// (writes between the wake and the run belong to the same trigger evaluation).
    pub snap_locs: Option<Vec<Loc>>,
    /// Named blocks the thread is currently inside, outermost first.
    pub scopes: Vec<ScopeEntry>,
    /// Named blocks (scope, activation) that were active in the ancestors when this thread was
    /// forked: `disable` of such a block ends the thread (LRM 9.6.2).
    pub anc: Vec<(u32, InstId)>,
    pub alive: bool,
    pub queued: bool,
    pub epoch: u64,
    pub program: bool,
    /// The program instance whose `initial` procedure this thread, or its ancestor, is (LRM
    /// 24.7: the simulation ends when every such thread has ended; `$exit` ends the ones of one
    /// program).
    pub prog_inst: Option<usize>,
    /// `process::suspend` was called on the thread; it does not run until `resume`.
    pub suspended: bool,
    /// A run of the suspended thread was held back; `resume` queues it again.
    pub susp_pending: bool,
    /// Woken into the Observed region (`ProcKind::Observed`).
    pub observed: bool,
    pub driver: Option<usize>,
    pub proc_info: Option<ProcInfo<'d>>,
    pub children: Vec<usize>,
    /// The thread that forked this one.
    pub parent: Option<usize>,
    /// Blocked in `wait fork` until every child has ended.
    pub wait_fork: bool,
    pub group: Option<usize>,
    pub running: bool,
    pub proc_key: Option<(InstId, usize)>,
    /// Position in the static schedule (scheduled mode only): `(phase, rank, unit, instance)`.
    pub sched_key: Option<(u8, u32, u32, u32)>,
    /// The `process` object of this thread (`process::self()`), if one was made.
    pub proc_obj: Option<Value>,
    /// Ended by `kill` / `disable fork` rather than by finishing.
    pub killed: bool,
    /// A fork branch that executed `$finish`: it ends without counting for its `join`.
    pub finished_in_fork: bool,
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
    /// The terms could not be resolved yet (a null handle on the path): when a cell on the path
    /// changes, arm the thread's event control again instead of waking it.
    pub rearm: bool,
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
    /// Run a thread; ignored if the thread's `gen` has moved on.
    Run(usize, u64),
    Write(PendingWrite),
}

#[derive(Default)]
pub(crate) struct Regions {
    /// Combinational processes (continuous assignments, port connections, `always_comb`): run
    /// before the rest of the active region so sequential logic sees settled nets, as Verilator's
    /// ordered `act`/`nba` evaluation does.
    pub comb: VecDeque<Item>,
    /// `always_comb` processes that stay event driven: they run once the continuous assignments
    /// and port connections queued in `comb` settled, so they do not observe a glitch between two
    /// of them (the levelized order of Verilator's `V3Order`).
    pub comb_late: VecDeque<Item>,
    pub active: VecDeque<Item>,
    pub inactive: VecDeque<Item>,
    pub nba: VecDeque<Item>,
    pub observed: VecDeque<Item>,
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
    /// Ports that name a bit range of another variable's cell (`HierPlace::sel`): (instance,
    /// variable) to `(lsb, width)` of the shared cell.
    pub(crate) inst_views: HashMap<(usize, usize), (i64, u32)>,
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
    /// Multichannel descriptor files (21.3.1): channel `i` (1..=30) is bit `i` of an mcd.
    pub(crate) mcd: Vec<Option<std::fs::File>>,
    pub(crate) next_fd: u32,
    /// Characters pushed back by `$ungetc`, last in first out.
    pub(crate) unget: HashMap<u32, Vec<u8>>,
    /// `errno` of the most recent failed open (`$ferror`).
    pub(crate) last_errno: i32,
    /// Descriptors whose last read hit the end of the file (`$feof`).
    pub(crate) eof: std::collections::HashSet<u32>,
    pub(crate) statics: HashMap<(usize, usize, usize), Locals>,
    /// Static properties of each class.
    pub(crate) class_statics: Vec<Locals>,
    pub(crate) next_driver: usize,
    /// The RNG key of every process (`Design::proc_rng_keys`).
    pub(crate) rng_keys: std::collections::HashMap<(usize, usize), u64>,
    /// The RNG key of the process being spawned (`spawn_all` sets it, `spawn` takes it).
    pub(crate) next_rng_key: Option<u64>,
    /// Non-default drive strengths by driver id (LRM 28.11); empty in strength-free designs.
    pub(crate) strengths: HashMap<usize, DriveStrength>,
    pub(crate) finish: Option<ExitStatus>,
    /// True when the thread being run started after `$finish`/`$stop` had already been requested
    /// (finals run in that state); only a thread that requests the finish itself stops at once.
    pub(crate) finish_at_entry: bool,
    /// Some program `initial` procedure was started (LRM 24.3: the run then ends with them).
    pub(crate) prog_started: bool,
    /// A thread of a program ended since the last check.
    pub(crate) prog_dirty: bool,
    pub(crate) activations: u64,
    /// `CARC_RT_STATS` (diagnostic): per-thread runs and per-time-step activations in the current window.
    pub(crate) stat_window: u64,
    pub(crate) stat_runs: Option<crate::sched::StepStats>,
    /// Execution-loop iterations in the current time step (zero-delay loop guard).
    pub(crate) steps: u64,
    pub(crate) finals: Vec<usize>,
    /// Static schedule to run in scheduled mode (see `crate::scheduled`).
    pub(crate) schedule: Option<carc_schedule::Schedule>,
    /// Woken statically scheduled units, in schedule order (scheduled mode).
    pub(crate) pending_static: BTreeMap<(u8, u32, u32, u32), usize>,
    /// `always @(x)` threads that run once at time 0 instead of arming (see `spawn`).
    pub(crate) time0_fire: Vec<usize>,
    /// Pending `unique`/`priority` violation reports (LRM 12.5.3.1): (process, file, line).
    pub(crate) viol: Vec<(usize, String, i32, &'static str)>,
    /// `ProcKind::Preponed` processes (instance, body), run before the first event of every time
    /// step.
    pub(crate) preponed: Vec<(InstId, DefId, &'d Body)>,
    /// `ProcKind::Postponed` processes, run at the end of every time step.
    pub(crate) next_observed: bool,
    /// Pseudo cell that stands for every heap (object field / frame local) location: waiters on a
    /// local root subscribe to it and `store` bumps it after every local store (see `store`).
    pub(crate) heap_cell: usize,
    pub(crate) heap_ctr: u64,
    pub(crate) postponed_procs: Vec<(InstId, DefId, &'d Body)>,
    /// Runs of each comb unit since the last clocked run / commit (`--converge-limit`).
    pub(crate) comb_runs: HashMap<usize, u32>,
    /// Compiled code by body address (see [`crate::native`]).
    pub(crate) code: std::collections::HashMap<*const Body, &'static crate::native::CodeBody>,
    /// Stepping-mode state (see `crate::drive`).
    pub(crate) drive: crate::drive::DriveState,
    /// The clause 21.7.1 dump (`$dumpvars` in LRM mode) and its variables.
    pub(crate) lrm: carcilator_rt::lrm_dump::LrmCtl,
    pub(crate) lrm_vars: Vec<carc_ir::LrmWalkVar>,
    /// The clause 21.7.3 extended VCD files (`$dumpports`).
    pub(crate) ports: carcilator_rt::lrm_dump::PortsCtl,
}

impl<'d> Interp<'d> {
    /// Build the interpreter state for `d`.
    pub fn new(d: &'d Design, opts: RtOptions, mut ctx: Context) -> Self {
        if opts.legacy_random_stream {
            ctx.set_legacy_random_stream(true);
        }
        ctx.set_time_precision(i32::from(d.timescale.precision.0));
        ctx.set_time_unit(i32::from(d.timescale.unit.0));
        let mut it = Interp {
            d,
            opts,
            ctx,
            cells: Vec::new(),
            inst_cells: Vec::new(),
            inst_views: HashMap::new(),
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
            mcd: (0..31).map(|_| None).collect(),
            next_fd: 3,
            unget: HashMap::new(),
            last_errno: 0,
            lrm: Default::default(),
            lrm_vars: Vec::new(),
            ports: Default::default(),
            eof: Default::default(),
            statics: HashMap::new(),
            class_statics: Vec::new(),
            next_driver: 0,
            rng_keys: d.proc_rng_keys(),
            next_rng_key: None,
            strengths: HashMap::new(),
            finish: None,
            finish_at_entry: false,
            prog_started: false,
            prog_dirty: false,
            activations: 0,
            stat_window: std::env::var("CARC_RT_STATS")
                .ok()
                .and_then(|v| v.parse().ok())
                .filter(|n| *n > 1)
                .unwrap_or(500),
            stat_runs: std::env::var_os("CARC_RT_STATS").map(|_| Default::default()),
            steps: 0,
            finals: Vec::new(),
            schedule: None,
            pending_static: BTreeMap::new(),
            time0_fire: Vec::new(),
            viol: Vec::new(),
            preponed: Vec::new(),
            next_observed: false,
            heap_cell: 0,
            heap_ctr: 0,
            postponed_procs: Vec::new(),
            comb_runs: HashMap::new(),
            code: std::collections::HashMap::new(),
            drive: Default::default(),
        };
        it.build_cells();
        it.heap_cell = it.cells.len();
        it.cells.push(Cell {
            value: Value::Bits(BitVec::from_u64(64, 0)),
            ty: carc_ir::id(0),
            net: None,
            waiters: Vec::new(),
            forced: false,
            force_mask: None,
            shadow: None,
        });
        it
    }

    pub(crate) fn new_cell(&mut self, v: &Var, two_state: bool) -> usize {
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
                    two_state: false,
                    drivers: Vec::new(),
                    user: Vec::new(),
                    home: None,
                    proc: v.attrs.proc_tri,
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
                    // LRM 6.6.4: a trireg holds an unknown charge until something drives it
                    Resolution::Trireg if t.bits_info(v.ty).is_some_and(|i| i.four_state) => {
                        BitVec::all_x(w)
                    }
                    _ => z,
                };
                (
                    Value::Bits(value),
                    Some(NetInfo {
                        resolution: *resolution,
                        two_state,
                        drivers: Vec::new(),
                        user: Vec::new(),
                        home: None,
                        proc: v.attrs.proc_tri,
                    }),
                )
            }
            VarKind::Port { .. } if t.is_bits(v.ty) => {
                let net = Some(NetInfo {
                    resolution: Resolution::Wire,
                    two_state,
                    drivers: Vec::new(),
                    user: Vec::new(),
                    home: None,
                    proc: v.attrs.proc_tri,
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
            force_mask: None,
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
            let ids: Vec<usize> = p.vars.iter().map(|v| self.new_cell(v, false)).collect();
            let home = (Owner::Pkg(pid), d.tops.first().copied());
            self.set_net_homes(&ids, home);
            self.pkg_cells.push(ids);
        }
        for (iid, inst) in d.insts.iter_enumerated() {
            let def = &d.defs[inst.def];
            let ids: Vec<usize> = def
                .vars
                .iter()
                .map(|v| self.new_cell(v, !def.four_state))
                .collect();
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
                        // a view of a view adds up
                        let outer = self
                            .inst_views
                            .get(&(ti.index(), target.var.index()))
                            .map_or(0, |v| v.0);
                        if let Some((l, w)) = target.sel {
                            self.inst_views
                                .insert((iid.index(), port.index()), (outer + i64::from(l), w));
                        } else if let Some(v) = self
                            .inst_views
                            .get(&(ti.index(), target.var.index()))
                            .copied()
                        {
                            self.inst_views.insert((iid.index(), port.index()), v);
                        }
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
        // A select of a select folds into one window only when it lies inside the first one; a window
        // partly outside it (LRM 11.5.1: the bits outside read x and are not written) stays a second
        // step, which `get_steps`/`set_steps` apply to the value of the first.
        if let Some(Step::Bits(l0, w0)) = steps.last().cloned()
            && lsb >= 0
            && lsb + i64::from(w) <= i64::from(w0)
        {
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

    /// The location of variable `v` of instance `inst` whose cell is `c`: the cell, or the bit
    /// range of it that an aliased port names.
    fn view_loc(&self, inst: usize, v: usize, c: usize) -> Loc {
        let mut loc = root_cell(c);
        if !self.inst_views.is_empty()
            && let Some(&(l, w)) = self.inst_views.get(&(inst, v))
        {
            loc.steps.push(Step::Bits(l, w));
        }
        loc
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
                    Some((
                        self.view_loc(env.inst.index(), v.index(), c),
                        PTy::T(def.vars[*v].ty),
                    ))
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
                Some((self.view_loc(i.index(), v.index(), c), PTy::T(ty)))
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

    /// Evaluate an op without side effects. Effectful ops are handled by the scheduler.
    pub(crate) fn eval_pure(&self, env: &Env, vd: &ValueDef) -> Res<Value> {
        let ty = vd.ty;
        match &vd.op {
            Op::Read(p) => self.read_place(env, p, ty),
            Op::InstanceOf(a, c) => {
                let hit = match &env.vals[a.index()] {
                    Value::Handle(Some(o)) => self.d.class_derives(o.class, *c),
                    _ => false,
                };
                Ok(Value::Bits(BitVec::from_u64(1, u64::from(hit))))
            }
            Op::DownCast(a, c) => Ok(match &env.vals[a.index()] {
                Value::Handle(Some(o)) if self.d.class_derives(o.class, *c) => {
                    env.vals[a.index()].clone()
                }
                _ => Value::Handle(None),
            }),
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
