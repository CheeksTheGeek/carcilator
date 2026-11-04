// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Test support: a small declarative module description (`Spec`) that is lowered to CIR with
//! `carc_ir::BodyBuilder` (no front end), plus runners for the default and scheduled modes.
#![allow(dead_code)]
use carc_analyze::{Analysis, AnalysisOptions, UnitId, analyze_design};
use carc_interp::{ExitStatus, Interp, RtOptions, Value};
use carc_ir::*;
use carc_schedule::{SchedOptions, Schedule, schedule};
use carcilator_rt::context::Context;

// ---------------------------------------------------------------- expressions and statements

/// A data expression; every value is widened/narrowed to 8 bits.
#[derive(Clone, Debug)]
pub enum E {
    V(usize),
    K(u8),
    Not(Box<E>),
    Bin(BinOp, Box<E>, Box<E>),
    /// Comparison, zero-extended to 8 bits.
    Cmp(BinOp, Box<E>, Box<E>),
    /// `c != 0 ? a : b`
    Mux(Box<E>, Box<E>, Box<E>),
    /// Variable `.1` of child instance `.0` (hierarchical read `kid.var`).
    H(usize, usize),
    /// Variable of the parent instance (`Up(1)` hierarchical read).
    Up(usize),
}

pub fn v(i: usize) -> E {
    E::V(i)
}
pub fn k(x: u8) -> E {
    E::K(x)
}
pub fn not(a: E) -> E {
    E::Not(Box::new(a))
}
pub fn bin(op: BinOp, a: E, b: E) -> E {
    E::Bin(op, Box::new(a), Box::new(b))
}
pub fn add(a: E, b: E) -> E {
    bin(BinOp::Add, a, b)
}
pub fn xor(a: E, b: E) -> E {
    bin(BinOp::Xor, a, b)
}
pub fn and(a: E, b: E) -> E {
    bin(BinOp::And, a, b)
}
pub fn or(a: E, b: E) -> E {
    bin(BinOp::Or, a, b)
}
pub fn cmp(op: BinOp, a: E, b: E) -> E {
    E::Cmp(op, Box::new(a), Box::new(b))
}
pub fn mux(c: E, a: E, b: E) -> E {
    E::Mux(Box::new(c), Box::new(a), Box::new(b))
}
/// `a + 1`
pub fn inc(a: E) -> E {
    add(a, k(1))
}

#[derive(Clone, Debug)]
pub enum St {
    Blk(usize, E),
    /// Blocking write of the part select `var[lsb +: w]`.
    Slc(usize, u32, u32, E),
    Nba(usize, E),
    If(E, Vec<St>, Vec<St>),
    /// `$display(fmt, vars...)` of 8-bit-widened variables.
    Show(&'static str, Vec<usize>),
    /// Blocking write of variable `.1` of child `.0` (hierarchical write).
    HBlk(usize, usize, E),
}

// ---------------------------------------------------------------- module specification

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum VK {
    Var,
    Net,
    Input,
    Output,
}

#[derive(Clone, Debug)]
pub enum P {
    /// `assign dst = e`
    Cont(usize, E),
    /// `always_comb` with a statement list.
    Comb(Vec<St>),
    /// `always @*`
    Star(Vec<St>),
    /// `always_latch`
    Latch(Vec<St>),
    /// `always_ff @(edges)`
    Ff(Vec<(Edge, usize)>, Vec<St>),
    /// plain `always @(edges)` (class Clocked as well)
    Always(Vec<(Edge, usize)>, Vec<St>),
    /// `initial` with statements (run once at time 0, never suspends)
    Initial(Vec<St>),
    /// `final`
    Final(Vec<St>),
    /// `always #half dst = ~dst`
    ClockGen(usize, u64),
}

#[derive(Clone, Debug)]
pub enum S {
    /// Advance to absolute time `t` (must be non-decreasing).
    At(u64),
    Set(usize, u8),
    /// `$display("<label> v0=.. v1=..")` of the watch list.
    Show(&'static str),
    Finish,
}

#[derive(Clone, Debug)]
pub struct Spec {
    pub vars: Vec<(String, u32, VK)>,
    pub procs: Vec<P>,
    pub watch: Vec<usize>,
    pub stim: Vec<S>,
}

impl Spec {
    pub fn new() -> Spec {
        Spec {
            vars: vec![],
            procs: vec![],
            watch: vec![],
            stim: vec![],
        }
    }
    /// Add an 8-bit variable.
    pub fn var(&mut self, name: &str) -> usize {
        self.vars.push((name.into(), 8, VK::Var));
        self.vars.len() - 1
    }
    /// Add a 1-bit variable.
    pub fn bit(&mut self, name: &str) -> usize {
        self.vars.push((name.into(), 1, VK::Var));
        self.vars.len() - 1
    }
    /// 8-bit net.
    pub fn net(&mut self, name: &str) -> usize {
        self.vars.push((name.into(), 8, VK::Net));
        self.vars.len() - 1
    }
    /// 8-bit output port (a net: the host reads it).
    pub fn output(&mut self, name: &str) -> usize {
        self.vars.push((name.into(), 8, VK::Output));
        self.vars.len() - 1
    }
    /// 8-bit input port.
    pub fn input(&mut self, name: &str) -> usize {
        self.vars.push((name.into(), 8, VK::Input));
        self.vars.len() - 1
    }
    /// 1-bit input port.
    pub fn input_bit(&mut self, name: &str) -> usize {
        self.vars.push((name.into(), 1, VK::Input));
        self.vars.len() - 1
    }
    pub fn proc_(&mut self, p: P) -> usize {
        self.procs.push(p);
        self.procs.len() - 1
    }
    pub fn watch_all(&mut self) {
        self.watch = (0..self.vars.len()).collect();
    }
}

pub struct Ctx<'a> {
    pub ids: &'a [VarId],
    pub tys: &'a [TypeId],
    pub widths: &'a [u32],
    /// Per child instance: type and width of each of its variables.
    pub kids: &'a [Vec<(TypeId, u32)>],
    /// Type and width of each variable of the parent Definition.
    pub up: &'a [(TypeId, u32)],
}

fn fit(b: &mut BodyBuilder, val: ValueId, w: u32) -> ValueId {
    let cur = b.info(val).width;
    if cur == w {
        val
    } else if cur < w {
        b.zext(val, w)
    } else {
        b.trunc(val, w)
    }
}

fn emit(b: &mut BodyBuilder, c: &Ctx, e: &E) -> ValueId {
    match e {
        E::V(i) => {
            let r = b.read(Place::Var(c.ids[*i]), c.tys[*i]);
            fit(b, r, 8)
        }
        E::K(x) => b.uint(8, u64::from(*x)),
        E::Not(a) => {
            let a = emit(b, c, a);
            b.un(UnOp::Not, a)
        }
        E::Bin(op, x, y) => {
            let x = emit(b, c, x);
            let y = emit(b, c, y);
            b.bin(*op, x, y)
        }
        E::Cmp(op, x, y) => {
            let x = emit(b, c, x);
            let y = emit(b, c, y);
            let r = b.bin(*op, x, y);
            b.zext(r, 8)
        }
        E::H(kid, var) => {
            let r = b.read(
                Place::Hier(HierPath::child(*kid as u32), VarId::new(*var)),
                c.kids[*kid][*var].0,
            );
            fit(b, r, 8)
        }
        E::Up(var) => {
            let path = HierPath {
                root: HierRoot::Up(1),
                steps: vec![],
            };
            let r = b.read(Place::Hier(path, VarId::new(*var)), c.up[*var].0);
            fit(b, r, 8)
        }
        E::Mux(cn, x, y) => {
            let cn = emit(b, c, cn);
            let z = b.uint(8, 0);
            let cn = b.bin(BinOp::Ne, cn, z);
            let x = emit(b, c, x);
            let y = emit(b, c, y);
            b.mux(cn, x, y)
        }
    }
}

fn emit_st(b: &mut BodyBuilder, c: &Ctx, s: &St) {
    match s {
        St::Blk(d, e) | St::Nba(d, e) => {
            let val = emit(b, c, e);
            let val = fit(b, val, c.widths[*d]);
            if matches!(s, St::Blk(..)) {
                b.assign(Place::Var(c.ids[*d]), val);
            } else {
                b.nba(Place::Var(c.ids[*d]), val);
            }
        }
        St::Slc(d, lsb, w, e) => {
            let val = emit(b, c, e);
            let val = fit(b, val, *w);
            let at = b.uint(32, u64::from(*lsb));
            b.assign(
                Place::Slice(Box::new(Place::Var(c.ids[*d])), at, *w, SliceDir::Up),
                val,
            );
        }
        St::HBlk(kid, var, e) => {
            let val = emit(b, c, e);
            let val = fit(b, val, c.kids[*kid][*var].1);
            b.assign(
                Place::Hier(HierPath::child(*kid as u32), VarId::new(*var)),
                val,
            );
        }
        St::If(cond, t, e) => {
            let cv = emit(b, c, cond);
            let z = b.uint(8, 0);
            let cv = b.bin(BinOp::Ne, cv, z);
            let (tb, eb, jb) = (b.new_block(), b.new_block(), b.new_block());
            b.branch(cv, tb, eb);
            b.switch_to(tb);
            for s in t {
                emit_st(b, c, s);
            }
            b.jump(jb);
            b.switch_to(eb);
            for s in e {
                emit_st(b, c, s);
            }
            b.jump(jb);
            b.switch_to(jb);
        }
        St::Show(fmt, vs) => {
            let args: Vec<ValueId> = vs
                .iter()
                .map(|i| {
                    let r = b.read(Place::Var(c.ids[*i]), c.tys[*i]);
                    fit(b, r, 8)
                })
                .collect();
            b.display(DisplayKind::Display, fmt, &args);
        }
    }
}

fn mkvar(name: &str, ty: TypeId, kind: VarKind) -> Var {
    Var {
        name: Symbol::new(name),
        ty,
        kind,
        init: None,
        attrs: VarAttrs::default(),
        loc: SrcLoc::NONE,
    }
}

/// Handles to the processes of a built design, in `Spec::procs` order (stimulus is last).
pub struct Built {
    pub d: Design,
    pub def: DefId,
    pub procs: Vec<ProcId>,
    pub vars: Vec<VarId>,
}

fn event(c: &Ctx, edges: &[(Edge, usize)]) -> EventExpr {
    EventExpr {
        terms: edges
            .iter()
            .map(|(e, i)| EventTerm {
                edge: *e,
                place: Place::Var(c.ids[*i]),
                iff: None,
            })
            .collect(),
    }
}

/// Declare the variables of `spec` in a fresh Definition.
fn declare(
    d: &mut Design,
    name: &str,
    spec: &Spec,
) -> (Definition, Vec<VarId>, Vec<TypeId>, Vec<u32>) {
    let mut def = Definition::new(name, DefKind::Module);
    let mut ids = Vec::new();
    let mut tys = Vec::new();
    let mut widths = Vec::new();
    for (name, w, kind) in &spec.vars {
        let ty = d.types.bits(*w, false, false);
        let vk = match kind {
            VK::Var => VarKind::Variable {
                lifetime: Lifetime::Static,
            },
            VK::Net => VarKind::Net {
                kind: NetKind::Wire,
                resolution: Resolution::Wire,
            },
            VK::Input => VarKind::Port {
                dir: PortDir::Input,
            },
            VK::Output => VarKind::Port {
                dir: PortDir::Output,
            },
        };
        ids.push(def.vars.push(mkvar(name, ty, vk)));
        tys.push(ty);
        widths.push(*w);
    }
    (def, ids, tys, widths)
}

/// Lower the processes (and the stimulus) of `spec` into `def`.
fn lower_procs(d: &mut Design, def: &mut Definition, spec: &Spec, c: &Ctx) -> Vec<ProcId> {
    let mut procs = Vec::new();
    let add = |def: &mut Definition,
               d: &mut Design,
               kind: ProcKind,
               sens: Sensitivity,
               f: &dyn Fn(&mut BodyBuilder)| {
        let mut b = BodyBuilder::new(&mut d.types);
        f(&mut b);
        if matches!(b.body().blocks[b.cur()].term, Terminator::Unreachable) {
            b.ret(None);
        }
        let body = def.bodies.push(b.finish());
        def.procs.push(Process {
            kind,
            sens,
            body,
            loc: SrcLoc::NONE,
        })
    };
    for p in &spec.procs {
        let id = match p {
            P::Cont(dst, e) => add(def, d, ProcKind::ContAssign, Sensitivity::None, &|b| {
                let val = emit(b, c, e);
                let val = fit(b, val, c.widths[*dst]);
                b.assign(Place::Var(c.ids[*dst]), val);
            }),
            P::Comb(ss) | P::Star(ss) | P::Latch(ss) | P::Initial(ss) | P::Final(ss) => {
                let kind = match p {
                    P::Comb(_) => ProcKind::AlwaysComb,
                    P::Star(_) => ProcKind::Always,
                    P::Latch(_) => ProcKind::AlwaysLatch,
                    P::Initial(_) => ProcKind::Initial,
                    _ => ProcKind::Final,
                };
                let sens = if matches!(p, P::Initial(_) | P::Final(_)) {
                    Sensitivity::None
                } else {
                    Sensitivity::Implicit
                };
                add(def, d, kind, sens, &|b| {
                    for s in ss {
                        emit_st(b, c, s);
                    }
                })
            }
            P::Ff(es, ss) | P::Always(es, ss) => {
                let kind = if matches!(p, P::Ff(..)) {
                    ProcKind::AlwaysFF
                } else {
                    ProcKind::Always
                };
                add(def, d, kind, Sensitivity::Explicit(event(c, es)), &|b| {
                    for s in ss {
                        emit_st(b, c, s);
                    }
                })
            }
            P::ClockGen(i, half) => add(def, d, ProcKind::Always, Sensitivity::None, &|b| {
                let amt = b.uint(32, *half);
                let next = b.new_block();
                b.delay(amt, next);
                b.switch_to(next);
                let r = b.read(Place::Var(c.ids[*i]), c.tys[*i]);
                let n = b.un(UnOp::Not, r);
                b.assign(Place::Var(c.ids[*i]), n);
            }),
        };
        procs.push(id);
    }
    // stimulus
    if !spec.stim.is_empty() {
        let id = add(def, d, ProcKind::Initial, Sensitivity::None, &|b| {
            let mut now = 0u64;
            for s in &spec.stim {
                match s {
                    S::At(t) => {
                        assert!(*t >= now, "stimulus time goes backwards");
                        if *t > now {
                            let amt = b.uint(32, *t - now);
                            let next = b.new_block();
                            b.delay(amt, next);
                            b.switch_to(next);
                            now = *t;
                        }
                    }
                    S::Set(i, x) => {
                        let val = b.uint(8, u64::from(*x));
                        let val = fit(b, val, c.widths[*i]);
                        b.assign(Place::Var(c.ids[*i]), val);
                    }
                    S::Show(label) => {
                        let fmt = format!(
                            "{label} {}",
                            spec.watch
                                .iter()
                                .map(|i| format!("{}=%0d", spec.vars[*i].0))
                                .collect::<Vec<_>>()
                                .join(" ")
                        );
                        let mut args = Vec::new();
                        for i in &spec.watch {
                            let r = b.read(Place::Var(c.ids[*i]), c.tys[*i]);
                            args.push(fit(b, r, 8));
                        }
                        b.display(DisplayKind::Display, &fmt, &args);
                    }
                    S::Finish => {
                        b.sys_finish();
                    }
                }
            }
        });
        procs.push(id);
    }
    procs
}

/// Lower a spec to a design with one top instance `top`.
pub fn build(spec: &Spec) -> Built {
    let mut d = Design::new();
    let (mut def, ids, tys, widths) = declare(&mut d, "top", spec);
    let c = Ctx {
        ids: &ids,
        tys: &tys,
        widths: &widths,
        kids: &[],
        up: &[],
    };
    let procs = lower_procs(&mut d, &mut def, spec, &c);
    let did = d.defs.push(def);
    let inst = d.insts.push(Instance {
        name: Symbol::new("top"),
        def: did,
        parent: None,
        children: vec![],
        ports: vec![],
        loc: SrcLoc::NONE,
    });
    d.tops.push(inst);
    verify(&d).expect("design verifies");
    Built {
        d,
        def: did,
        procs,
        vars: ids,
    }
}

pub mod hier;

// ---------------------------------------------------------------- running

#[derive(Debug, PartialEq)]
pub struct Outcome {
    pub status: ExitStatus,
    pub out: String,
    pub state: Vec<(String, Value)>,
}

pub fn run_default(d: &Design, opts: RtOptions) -> Outcome {
    let mut i = Interp::new(d, opts, Context::for_test());
    let status = i.run();
    Outcome {
        status,
        out: String::from_utf8_lossy(i.ctx.captured()).into_owned(),
        state: i.dump_state(),
    }
}

pub fn analysis(d: &Design) -> Analysis {
    analyze_design(d, AnalysisOptions::default())
}

pub fn sched_of(d: &Design) -> (Analysis, Schedule) {
    let a = analysis(d);
    let s = schedule(d, &a, &SchedOptions::default());
    (a, s)
}

pub fn run_sched(d: &Design, opts: RtOptions, s: Schedule) -> Outcome {
    let mut i = Interp::new(d, opts, Context::for_test()).with_schedule(s);
    let status = i.run();
    Outcome {
        status,
        out: String::from_utf8_lossy(i.ctx.captured()).into_owned(),
        state: i.dump_state(),
    }
}

/// Run both modes; assert identical output, status and final state. Returns the schedule and the
/// (shared) outcome. Designs that stop with an error are rejected (the error texts differ by
/// design: see the crate docs).
pub fn same(name: &str, b: &Built) -> (Schedule, Outcome) {
    let (_, s) = sched_of(&b.d);
    let a = run_default(&b.d, RtOptions::default());
    let c = run_sched(&b.d, RtOptions::default(), s.clone());
    assert!(
        !matches!(a.status, ExitStatus::Error(_)),
        "{name}: default mode failed: {:?}",
        a.status
    );
    assert_eq!(
        a.status, c.status,
        "{name}: exit status\n{}\n---\n{}",
        a.out, c.out
    );
    assert_eq!(a.out, c.out, "{name}: output");
    assert_eq!(a.state, c.state, "{name}: final state");
    (s, a)
}

/// The unit of the n-th process of a built design.
pub fn unit_of(a: &Analysis, b: &Built, n: usize) -> UnitId {
    a.defs[b.def]
        .unit_of_proc(b.procs[n])
        .expect("unit of proc")
}

/// A one-entry FIFO's ready/valid logic, structurally cyclic and logically acyclic
/// (`sirv_gnrl_icb_arbt`): `full -> vout -> wen -> bypass -> o_rdy -> i_rdy -> full`, where the
/// path only exists while `vld` is clear. Returns the spec, the source variables to drive
/// (`vreal`, `vld`, `ren`, `oready`: nets computed from them by comb units, so the loop is fed by
/// glitching logic) and the process of `full`.
pub fn ready_valid_loop() -> (Spec, [usize; 4], usize) {
    let mut s = Spec::new();
    let src: [usize; 4] = [
        s.bit("vreal_s"),
        s.bit("vld_s"),
        s.bit("ren_s"),
        s.bit("oready_s"),
    ];
    let vreal = s.net("vreal");
    let vld = s.net("vld");
    let ren = s.net("ren");
    let oready = s.net("oready");
    for (n, i) in [vreal, vld, ren, oready].into_iter().zip(src) {
        s.proc_(P::Cont(n, v(i)));
    }
    let full = s.net("full");
    let vout = s.net("vout");
    let wen = s.net("wen");
    let bypass = s.net("bypass");
    let o_rdy = s.net("o_rdy");
    let i_rdy = s.net("i_rdy");
    let pf = s.proc_(P::Cont(full, and(not(v(i_rdy)), k(1))));
    s.proc_(P::Cont(vout, and(v(vreal), and(not(v(full)), k(1)))));
    s.proc_(P::Cont(wen, and(v(vout), v(oready))));
    s.proc_(P::Cont(
        bypass,
        and(and(not(v(vld)), k(1)), and(v(wen), v(ren))),
    ));
    s.proc_(P::Cont(o_rdy, and(v(ren), and(not(v(bypass)), k(1)))));
    s.proc_(P::Cont(i_rdy, or(and(not(v(vld)), k(1)), v(o_rdy))));
    (s, src, pf)
}

/// A cross-coupled NOR latch built from two continuous assignments: two fixed points when both
/// inputs are clear, so the loop remembers.
pub fn nor_latch_loop() -> (Spec, [usize; 2], usize) {
    let mut s = Spec::new();
    let src: [usize; 2] = [s.bit("set_s"), s.bit("rst_s")];
    let set = s.net("set");
    let rst = s.net("rst");
    for (n, i) in [set, rst].into_iter().zip(src) {
        s.proc_(P::Cont(n, v(i)));
    }
    let q = s.net("q");
    let qb = s.net("qb");
    let pq = s.proc_(P::Cont(q, and(not(or(v(rst), v(qb))), k(1))));
    s.proc_(P::Cont(qb, and(not(or(v(set), v(q))), k(1))));
    (s, src, pq)
}
