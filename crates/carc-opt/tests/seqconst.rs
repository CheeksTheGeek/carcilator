// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! `carc_opt::seqconst`: sequential constant propagation on a hand-built single-instance design,
//! and the oracle `interp(rewritten) == interp(original)`.
mod common;
use carc_interp::XInitial;
use carc_ir::*;
use carc_opt::seqconst::{Options, run as seqconst};
use common::*;

const CLK: usize = 0;
const RST: usize = 1;
const D: usize = 2;
const TIE0: usize = 3;
const HI: usize = 4;
const QA: usize = 5;
const QB: usize = 6;
const QC: usize = 7;
const QD: usize = 8;
const QE: usize = 9;
const QF: usize = 10;
const PE: usize = 11;
const NE: usize = 12;
const PC: usize = 13;
const NC: usize = 14;
const QG: usize = 15;
const QH: usize = 16;
const AO: usize = 17;
const HI2: usize = 18;
const ST: usize = 19;
const HI3: usize = 20;
const NAMES: [&str; 21] = [
    "clk", "rst", "d", "tie0", "hi", "qa", "qb", "qc", "qd", "qe", "qf", "pe", "ne", "pc", "nc",
    "qg", "qh", "ao", "hi2", "st", "hi3",
];

fn proc_of(def: &mut Definition, kind: ProcKind, sens: Sensitivity, b: Body) {
    let body = def.bodies.push(b);
    def.procs.push(Process {
        kind,
        sens,
        body,
        loc: SrcLoc::NONE,
    });
}

fn edge(e: Edge, v: usize) -> Sensitivity {
    Sensitivity::Explicit(EventExpr {
        terms: vec![EventTerm {
            edge: e,
            place: Place::Var(VarId::new(v)),
            iff: None,
        }],
    })
}

/// `if (cond) { a <= x } else if (c2) { ... }` flop bodies are built by `f`.
fn dut() -> Design {
    module(|d, def| {
        let t1 = d.types.bits(1, false, false);
        let t8 = d.types.bits(8, false, false);
        for (i, n) in NAMES.iter().enumerate() {
            let ty = if matches!(i, CLK | RST | TIE0 | HI | PE | NE | HI2 | HI3) {
                t1
            } else {
                t8
            };
            def.vars.push(var(n, ty));
        }
        let v = |i: usize| Place::Var(VarId::new(i));
        // clock driver: toggles every 5
        {
            let mut b = BodyBuilder::new(&mut d.types);
            let b0 = b.entry();
            let five = b.uint(32, 5);
            let c = b.read(v(CLK), t1);
            let n = b.un(UnOp::Not, c);
            b.assign(v(CLK), n);
            b.delay(five, b0);
            proc_of(def, ProcKind::Initial, Sensitivity::None, b.finish());
        }
        // rst = 1; #12 rst = 0
        {
            let mut b = BodyBuilder::new(&mut d.types);
            let b1 = b.new_block();
            let one = b.uint(1, 1);
            b.assign(v(RST), one);
            let t = b.uint(32, 12);
            b.delay(t, b1);
            b.switch_to(b1);
            let z = b.uint(1, 0);
            b.assign(v(RST), z);
            b.ret(None);
            proc_of(def, ProcKind::Initial, Sensitivity::None, b.finish());
        }
        // #1 d = 0xa5
        {
            let mut b = BodyBuilder::new(&mut d.types);
            let b1 = b.new_block();
            let t = b.uint(32, 1);
            b.delay(t, b1);
            b.switch_to(b1);
            let x = b.uint(8, 0xa5);
            b.assign(v(D), x);
            b.ret(None);
            proc_of(def, ProcKind::Initial, Sensitivity::None, b.finish());
        }
        // assign tie0 = 0; assign hi = 1; assign pe = 1; assign ne = 1
        for (var_, val) in [(TIE0, 0u64), (HI, 1), (PE, 1), (NE, 1), (HI2, 1), (HI3, 1)] {
            let mut b = BodyBuilder::new(&mut d.types);
            let c = b.uint(1, val);
            b.assign(v(var_), c);
            b.ret(None);
            proc_of(def, ProcKind::ContAssign, Sensitivity::Implicit, b.finish());
        }
        // qa: if (tie0) qa <= d
        {
            let mut b = BodyBuilder::new(&mut d.types);
            let (t, e) = (b.new_block(), b.new_block());
            let c = b.read(v(TIE0), t1);
            b.branch(c, t, e);
            b.switch_to(t);
            let x = b.read(v(D), t8);
            b.nba(v(QA), x);
            b.jump(e);
            b.switch_to(e);
            b.ret(None);
            proc_of(def, ProcKind::AlwaysFF, edge(Edge::Pos, CLK), b.finish());
        }
        // qb: if (rst) qb <= 1 else qb <= qb
        {
            let mut b = BodyBuilder::new(&mut d.types);
            let (t, e) = (b.new_block(), b.new_block());
            let c = b.read(v(RST), t1);
            b.branch(c, t, e);
            b.switch_to(t);
            let one = b.uint(8, 1);
            b.nba(v(QB), one);
            b.ret(None);
            b.switch_to(e);
            let x = b.read(v(QB), t8);
            b.nba(v(QB), x);
            b.ret(None);
            proc_of(def, ProcKind::AlwaysFF, edge(Edge::Pos, CLK), b.finish());
        }
        // qc <= ~qc
        {
            let mut b = BodyBuilder::new(&mut d.types);
            let x = b.read(v(QC), t8);
            let n = b.un(UnOp::Not, x);
            b.nba(v(QC), n);
            b.ret(None);
            proc_of(def, ProcKind::AlwaysFF, edge(Edge::Pos, CLK), b.finish());
        }
        // qd <= 0, and a stimulus: #3 qd = 7
        {
            let mut b = BodyBuilder::new(&mut d.types);
            let z = b.uint(8, 0);
            b.nba(v(QD), z);
            b.ret(None);
            proc_of(def, ProcKind::AlwaysFF, edge(Edge::Pos, CLK), b.finish());
            let mut b = BodyBuilder::new(&mut d.types);
            let b1 = b.new_block();
            let t = b.uint(32, 3);
            b.delay(t, b1);
            b.switch_to(b1);
            let x = b.uint(8, 7);
            b.assign(v(QD), x);
            b.ret(None);
            proc_of(def, ProcKind::Initial, Sensitivity::None, b.finish());
        }
        // qe: if (rst) qe <= 0 else qe <= tie0 ? d : qe
        {
            let mut b = BodyBuilder::new(&mut d.types);
            let (t, e) = (b.new_block(), b.new_block());
            let c = b.read(v(RST), t1);
            b.branch(c, t, e);
            b.switch_to(t);
            let z = b.uint(8, 0);
            b.nba(v(QE), z);
            b.ret(None);
            b.switch_to(e);
            let s = b.read(v(TIE0), t1);
            let dd = b.read(v(D), t8);
            let q = b.read(v(QE), t8);
            let m = b.mux(s, dd, q);
            b.nba(v(QE), m);
            b.ret(None);
            proc_of(def, ProcKind::AlwaysFF, edge(Edge::Pos, CLK), b.finish());
        }
        // qf: if (hi2) qf <= d
        {
            let mut b = BodyBuilder::new(&mut d.types);
            let (t, e) = (b.new_block(), b.new_block());
            let c = b.read(v(HI2), t1);
            b.branch(c, t, e);
            b.switch_to(t);
            let x = b.read(v(D), t8);
            b.nba(v(QF), x);
            b.jump(e);
            b.switch_to(e);
            b.ret(None);
            proc_of(def, ProcKind::AlwaysFF, edge(Edge::Pos, CLK), b.finish());
        }
        // always @(posedge pe) pc <= d; always @(negedge ne) nc <= d
        for (e, w, t) in [(Edge::Pos, PE, PC), (Edge::Neg, NE, NC)] {
            let mut b = BodyBuilder::new(&mut d.types);
            let x = b.read(v(D), t8);
            b.nba(v(t), x);
            b.ret(None);
            proc_of(def, ProcKind::AlwaysFF, edge(e, w), b.finish());
        }
        // qg[3:0] <= 0 (never changes); qh[3:0] <= 0, qh[7:4] <= d[3:0] (does)
        {
            let mut b = BodyBuilder::new(&mut d.types);
            let z = b.uint(4, 0);
            let lo = b.uint(32, 0);
            b.nba(BodyBuilder::slice(v(QG), lo, 4, SliceDir::Fixed), z);
            let lo2 = b.uint(32, 0);
            b.nba(BodyBuilder::slice(v(QH), lo2, 4, SliceDir::Fixed), z);
            let dd = b.read(v(D), t8);
            let z32 = b.uint(32, 0);
            let low = b.extract(dd, z32, 4);
            let hi = b.uint(32, 4);
            b.nba(BodyBuilder::slice(v(QH), hi, 4, SliceDir::Fixed), low);
            b.ret(None);
            proc_of(def, ProcKind::AlwaysFF, edge(Edge::Pos, CLK), b.finish());
        }
        // always @* ao = hi ? 8'h5a : 0: `hi` settles 0 -> 1 at time 0, which is the event that
        // runs it (an `always @*` does not run before its first event)
        {
            let mut b = BodyBuilder::new(&mut d.types);
            let c = b.read(v(HI), t1);
            let x = b.uint(8, 0x5a);
            let z = b.uint(8, 0);
            let m = b.mux(c, x, z);
            b.assign(v(AO), m);
            b.ret(None);
            proc_of(def, ProcKind::Always, Sensitivity::Implicit, b.finish());
        }
        // always @* st = st | hi3: reads what it writes (an accumulator): a run more than the
        // original makes is not unobservable, so `hi3` stays a variable
        {
            let mut b = BodyBuilder::new(&mut d.types);
            let c = b.read(v(HI3), t1);
            let z = b.zext(c, 8);
            let x = b.read(v(ST), t8);
            let o = b.bin(BinOp::Or, x, z);
            b.assign(v(ST), o);
            b.ret(None);
            proc_of(def, ProcKind::Always, Sensitivity::Implicit, b.finish());
        }
        // #100: print everything, finish
        {
            let mut b = BodyBuilder::new(&mut d.types);
            let b1 = b.new_block();
            let t = b.uint(32, 100);
            b.delay(t, b1);
            b.switch_to(b1);
            let vals: Vec<ValueId> = (0..NAMES.len())
                .map(|i| {
                    let ty = if matches!(i, CLK | RST | TIE0 | HI | PE | NE | HI2 | HI3) {
                        t1
                    } else {
                        t8
                    };
                    b.read(v(i), ty)
                })
                .collect();
            b.display(DisplayKind::Display, &"%h ".repeat(NAMES.len()), &vals);
            b.sys_finish();
            b.ret(None);
            proc_of(def, ProcKind::Initial, Sensitivity::None, b.finish());
        }
    })
}

fn consts(d: &Design) -> Vec<(String, char)> {
    let o = seqconst(d, &Options::default()).expect("something is constant");
    let mut v: Vec<_> = o
        .report
        .names
        .iter()
        .map(|(n, k, _)| (n.clone(), *k))
        .collect();
    v.sort();
    v
}

#[test]
fn classifies_the_flops_and_wires() {
    let c = consts(&dut());
    let names: Vec<&str> = c.iter().map(|(n, _)| n.as_str()).collect();
    // tie0 settles to 0 = its initial value: constant from the start (F); hi settles 1 (K);
    // pe goes 0 -> 1 under a posedge watcher (kept); ne goes 0 -> 1 under a negedge watcher (K)
    assert!(names.contains(&"tie0"), "{c:?}");
    // read by a stateless `always @*` (a re-run is harmless): still a constant
    assert!(names.contains(&"hi"), "{c:?}");
    // read by an `always @*` that reads what it writes: its extra run at the settle would show
    assert!(!names.contains(&"hi3"), "{c:?}");
    assert!(names.contains(&"hi2"), "{c:?}");
    assert!(!names.contains(&"pe"), "posedge sees the settle: {c:?}");
    assert!(names.contains(&"ne"), "negedge does not: {c:?}");
    // qa never changes (its enable is the tied-off wire); qe holds 0 through reset 0 and enable 0
    assert!(names.contains(&"qa"), "{c:?}");
    assert!(names.contains(&"qe"), "{c:?}");
    // a variable written only through a constant part select of its initial bits
    assert!(names.contains(&"qg"), "{c:?}");
    assert!(!names.contains(&"qh"), "{c:?}");
    // reset value 1 differs from the initial 0: a clock edge before reset keeps 0, then 1
    assert!(!names.contains(&"qb"), "{c:?}");
    // toggling, stimulus-written, enabled by a wire that is 1, driven by a varying input
    for n in ["qc", "qd", "qf", "clk", "rst", "d", "pc", "nc"] {
        assert!(!names.contains(&n), "{n} must not be constant: {c:?}");
    }
    let kinds: std::collections::HashMap<_, _> = c.iter().cloned().collect();
    assert_eq!(kinds["ne"], 'K');
    assert_eq!(kinds["qa"], 'F');
}

#[test]
fn removes_the_writes_and_folds_the_readers() {
    let d = dut();
    let o = seqconst(&d, &Options::default()).unwrap();
    verify(&o.design).expect("rewritten design verifies");
    let def = &o.design.defs[DefId::new(0)];
    // nothing writes qa/qe/tie0/hi/ne any more, nothing reads hi (folded to 1)
    let mut writes = std::collections::HashSet::new();
    let mut reads = std::collections::HashSet::new();
    for b in def.bodies.iter() {
        for blk in b.blocks.iter() {
            for &v in &blk.ops {
                match &b.values[v].op {
                    Op::Write {
                        place: Place::Var(x),
                        ..
                    } => {
                        writes.insert(x.index());
                    }
                    Op::Write {
                        place: Place::Slice(base, ..),
                        ..
                    } => {
                        if let Place::Var(x) = **base {
                            writes.insert(x.index());
                        }
                    }
                    Op::Read(Place::Var(x)) => {
                        reads.insert(x.index());
                    }
                    _ => {}
                }
            }
        }
    }
    for gone in [QA, QE, TIE0, NE, QG, HI2, HI] {
        assert!(!writes.contains(&gone), "{} is still written", NAMES[gone]);
    }
    for kept in [QB, QC, QD, QF, PE, CLK, RST, D, QH] {
        assert!(writes.contains(&kept), "{} lost its writer", NAMES[kept]);
    }
    assert!(reads.contains(&HI), "the `always @*` keeps its sensitivity");
    assert!(
        reads.contains(&HI3),
        "the stateful `always @*` reads it still"
    );
    assert!(!reads.contains(&HI2), "reads of hi2 are folded to 1");
    assert!(!reads.contains(&TIE0), "reads of tie0 are folded");
    assert!(o.report.procs_removed >= 4, "{:?}", o.report);
    // K variables get their value as the initialiser (the settle value from time 0 on)
    assert!(def.vars[VarId::new(NE)].init.is_some());
}

#[test]
fn behaviour_is_unchanged() {
    let d = dut();
    let o = seqconst(&d, &Options::default()).unwrap();
    for x in [XInitial::X, XInitial::Zero] {
        let before = run(&d, x);
        let after = run(&o.design, x);
        assert_eq!(before, after, "{x:?}");
        assert!(!before.1.is_empty(), "the design prints");
    }
}

#[test]
fn a_design_with_a_public_or_input_variable_is_left_alone() {
    // qa made public: the host may write it, so it is not constant
    let mut d = dut();
    d.defs[DefId::new(0)].vars[VarId::new(QA)].attrs.public = true;
    let names: Vec<String> = consts(&d).into_iter().map(|(n, _)| n).collect();
    assert!(!names.contains(&"qa".to_string()), "{names:?}");
    // an input port is written from outside
    let mut d = dut();
    d.defs[DefId::new(0)].vars[VarId::new(QA)].kind = VarKind::Port {
        dir: PortDir::Input,
    };
    let names: Vec<String> = consts(&d).into_iter().map(|(n, _)| n).collect();
    assert!(!names.contains(&"qa".to_string()), "{names:?}");
}

/// A four-state (`logic`) design: a flop enabled by a wire tied to 0. With X as the initial value
/// (`Design::x_initial`) neither is constant: the wire and the flop start as X, and X is not the
/// 0 they are written with. With 0 as the initial value both are. Written after the code (not red
/// first).
fn four_state(x_initial: bool) -> Design {
    let mut d = module(|d, def| {
        let t1 = d.types.bits(1, false, true);
        let t8 = d.types.bits(8, false, true);
        let clk = def.vars.push(var("clk", t1));
        let dd = def.vars.push(var("d", t8));
        let tie = def.vars.push(var("tie", t1));
        let q = def.vars.push(var("q", t8));
        let v = |x: VarId| Place::Var(x);
        {
            let mut b = BodyBuilder::new(&mut d.types);
            let b0 = b.entry();
            let five = b.uint(32, 5);
            let one = b.uint(1, 1);
            let c = b.read(v(clk), t1);
            let n = b.bin(BinOp::Xor, c, one);
            b.assign(v(clk), n);
            b.delay(five, b0);
            proc_of(def, ProcKind::Initial, Sensitivity::None, b.finish());
        }
        {
            let mut b = BodyBuilder::new(&mut d.types);
            let (b1, b2) = (b.new_block(), b.new_block());
            let one = b.uint(32, 1);
            b.delay(one, b1);
            b.switch_to(b1);
            let x = b.uint(8, 0xa5);
            b.assign(v(dd), x);
            let wait = b.uint(32, 5);
            b.delay(wait, b2);
            b.switch_to(b2);
            let y = b.uint(8, 0x3c);
            b.assign(v(dd), y);
            b.ret(None);
            proc_of(def, ProcKind::Initial, Sensitivity::None, b.finish());
        }
        {
            let mut b = BodyBuilder::new(&mut d.types);
            let z = b.uint(1, 0);
            b.assign(v(tie), z);
            b.ret(None);
            proc_of(def, ProcKind::ContAssign, Sensitivity::Implicit, b.finish());
        }
        {
            let mut b = BodyBuilder::new(&mut d.types);
            let (t, e) = (b.new_block(), b.new_block());
            let c = b.read(v(tie), t1);
            b.branch(c, t, e);
            b.switch_to(t);
            let x = b.read(v(dd), t8);
            b.nba(v(q), x);
            b.jump(e);
            b.switch_to(e);
            b.ret(None);
            proc_of(
                def,
                ProcKind::AlwaysFF,
                Sensitivity::Explicit(EventExpr {
                    terms: vec![EventTerm {
                        edge: Edge::Pos,
                        place: v(clk),
                        iff: None,
                    }],
                }),
                b.finish(),
            );
        }
        {
            let mut b = BodyBuilder::new(&mut d.types);
            let b1 = b.new_block();
            let t = b.uint(32, 60);
            b.delay(t, b1);
            b.switch_to(b1);
            let x = b.read(v(q), t8);
            let y = b.read(v(tie), t1);
            b.display(DisplayKind::Display, "%b %b", &[x, y]);
            b.sys_finish();
            b.ret(None);
            proc_of(def, ProcKind::Initial, Sensitivity::None, b.finish());
        }
    });
    d.x_initial = x_initial;
    d
}

#[test]
fn four_state_values_fold_only_when_the_initial_value_is_known() {
    // X initial (lane v9-xconst, LRM 6.8): `clk` toggles X forever (x ^ 1 = x), so it is the constant X (an F fact).
    // The tied-off wire settles at 0 (a K fact that starts at z/X: off by default, `CARC_XCONST_K=1`), so `q`, written
    // only under it, is not proved either; `d` is written.
    let d = four_state(true);
    let o = seqconst(&d, &Options::default()).expect("constant X variables");
    let names: Vec<_> = o.report.names.iter().map(|n| n.0.as_str()).collect();
    assert_eq!(names, ["clk"]);
    assert_eq!(run(&d, XInitial::X), run(&o.design, XInitial::X));
    // 0 initial: the wire and the flop are, and the rewritten design behaves the same
    let d = four_state(false);
    let o = seqconst(&d, &Options::default()).expect("constant under a zero initial value");
    let mut names: Vec<_> = o.report.names.iter().map(|n| n.0.as_str()).collect();
    names.sort();
    assert_eq!(names, ["q", "tie"]);
    assert_eq!(run(&d, XInitial::Zero), run(&o.design, XInitial::Zero));
    // the same design with X start-up values prints X and does not fold
    let dx = four_state(true);
    let (_, out) = run(&dx, XInitial::X);
    assert!(out.contains('x'), "{out}");
}
