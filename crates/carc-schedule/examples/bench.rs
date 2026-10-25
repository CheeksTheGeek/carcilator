// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Schedule computation cost on the carc-analyze bench shapes, and interpreter speed scheduled vs
//! event driven. Run: `cargo run --release -p carc-schedule --example bench`.
//!
//! Shape A: one Definition with 100k processes (groups of 7 continuous assignments + an
//! `always_comb` + an `always_ff` on one of two clocks, async reset on odd groups).
//! Shape B: 1000 Definitions of 100 processes each.
//! Interpreter designs: a registered pipeline with combinational logic between the stages, and
//! many independent counters; 2000 clock cycles each. Median of 3 runs.
#![allow(dead_code, unused_imports)]
#[path = "../tests/common/mod.rs"]
mod common;

use carc_analyze::*;
use carc_interp::{Interp, RtOptions};
use carc_ir::*;
use carc_schedule::*;
use carcilator_rt::context::Context;
use common::*;
use std::time::{Duration, Instant};

fn median<T>(mut f: impl FnMut() -> (Duration, T)) -> (Duration, T) {
    let mut v: Vec<(Duration, T)> = (0..3).map(|_| f()).collect();
    v.sort_by_key(|x| x.0);
    v.swap_remove(1)
}

fn var(name: String, ty: TypeId) -> Var {
    Var {
        name: Symbol::new(&name),
        ty,
        kind: VarKind::Variable {
            lifetime: Lifetime::Static,
        },
        init: None,
        attrs: VarAttrs::default(),
        loc: SrcLoc::NONE,
    }
}

fn build_def(d: &mut Design, name: &str, nprocs: usize) -> DefId {
    let t8 = d.types.bits(8, false, true);
    let mut def = Definition::new(name, DefKind::Module);
    let clks = [
        def.vars.push(var("clk0".into(), t8)),
        def.vars.push(var("clk1".into(), t8)),
    ];
    let rst = def.vars.push(var("rst".into(), t8));
    let group = 9; // 8 comb + 1 register
    for g in 0..nprocs / group {
        let vs: Vec<VarId> = (0..9)
            .map(|i| def.vars.push(var(format!("g{g}_{i}"), t8)))
            .collect();
        for w in vs.windows(2).take(7) {
            let mut b = BodyBuilder::new(&mut d.types);
            let r = b.read(Place::Var(w[0]), t8);
            let one = b.uint(8, 1);
            let s = b.bin(BinOp::Add, r, one);
            b.assign(Place::Var(w[1]), s);
            b.ret(None);
            let body = def.bodies.push(b.finish());
            def.procs.push(Process {
                kind: ProcKind::ContAssign,
                sens: Sensitivity::None,
                body,
                loc: SrcLoc::NONE,
            });
        }
        // comb process via always_comb reading the chain end
        let mut b = BodyBuilder::new(&mut d.types);
        let r = b.read(Place::Var(vs[7]), t8);
        b.assign(Place::Var(vs[8]), r);
        b.ret(None);
        let body = def.bodies.push(b.finish());
        def.procs.push(Process {
            kind: ProcKind::AlwaysComb,
            sens: Sensitivity::Implicit,
            body,
            loc: SrcLoc::NONE,
        });
        // register: q <= chain end, on clk[g%2], async reset on odd groups
        let mut b = BodyBuilder::new(&mut d.types);
        let r = b.read(Place::Var(vs[8]), t8);
        let q = vs[0];
        b.nba(Place::Var(q), r);
        b.ret(None);
        let body = def.bodies.push(b.finish());
        let mut terms = vec![EventTerm {
            edge: Edge::Pos,
            place: Place::Var(clks[g % 2]),
            iff: None,
        }];
        if g % 2 == 1 {
            terms.push(EventTerm {
                edge: Edge::Neg,
                place: Place::Var(rst),
                iff: None,
            });
        }
        def.procs.push(Process {
            kind: ProcKind::AlwaysFF,
            sens: Sensitivity::Explicit(EventExpr { terms }),
            body,
            loc: SrcLoc::NONE,
        });
    }
    d.defs.push(def)
}

fn instantiate(d: &mut Design, def: DefId) {
    let i = d.insts.push(Instance {
        name: Symbol::new("i"),
        def,
        parent: None,
        children: vec![],
        ports: vec![],
        loc: SrcLoc::NONE,
    });
    d.tops.push(i);
}

/// A hierarchy: an empty root, `mids` empty middle instances, and `per_mid` leaf instances under
/// each, cycling through `ndefs` Definitions of `nprocs` processes (10k instances of 100
/// Definitions for 100 x 100).
fn deep_hierarchy(ndefs: usize, nprocs: usize, mids: usize, per_mid: usize) -> Design {
    let mut d = Design::new();
    let leafs: Vec<DefId> = (0..ndefs)
        .map(|k| build_def(&mut d, &format!("leaf{k}"), nprocs))
        .collect();
    let root_def = d.defs.push(Definition::new("root", DefKind::Module));
    let mid_def = d.defs.push(Definition::new("mid", DefKind::Module));
    let mk = |d: &mut Design, def, parent: Option<InstId>, name: &str| {
        let i = d.insts.push(Instance {
            name: Symbol::new(name),
            def,
            parent,
            children: vec![],
            ports: vec![],
            loc: SrcLoc::NONE,
        });
        if let Some(p) = parent {
            d.insts[p].children.push(i);
        }
        i
    };
    let root = mk(&mut d, root_def, None, "root");
    d.tops.push(root);
    let mut n = 0;
    for m in 0..mids {
        let mi = mk(&mut d, mid_def, Some(root), &format!("m{m}"));
        for l in 0..per_mid {
            mk(&mut d, leafs[n % ndefs], Some(mi), &format!("l{l}"));
            n += 1;
        }
    }
    d
}

fn sched_bench(label: &str, d: &Design) {
    let (ta, a) = median(|| {
        let t = Instant::now();
        let a = analyze_design(d, AnalysisOptions::default());
        (t.elapsed(), a)
    });
    let (ts, s) = median(|| {
        let t = Instant::now();
        let s = schedule(d, &a, &SchedOptions::default());
        (t.elapsed(), s)
    });
    let (dy, total) = s.counts();
    println!(
        "{label}: analysis {:.1} ms, schedule {:.1} ms ({:.0} ns/unit), {total} units, {dy} dynamic",
        ta.as_secs_f64() * 1e3,
        ts.as_secs_f64() * 1e3,
        ts.as_secs_f64() * 1e9 / total as f64
    );
}

fn pipeline(stages: usize, cycles: u64) -> Spec {
    let mut s = Spec::new();
    let clk = s.bit("clk");
    s.proc_(P::ClockGen(clk, 5));
    let inp = s.var("in");
    let mut prev = inp;
    for i in 0..stages {
        let w = s.net(&format!("w{i}"));
        let r = s.var(&format!("r{i}"));
        s.proc_(P::Cont(w, xor(add(v(prev), k(i as u8)), k(0x5a))));
        s.proc_(P::Ff(vec![(Edge::Pos, clk)], vec![St::Nba(r, v(w))]));
        prev = r;
    }
    let end = 10 * cycles + 3;
    s.stim.push(S::At(1));
    s.stim.push(S::Set(inp, 7));
    s.stim.push(S::At(end));
    s.stim.push(S::Show("end"));
    s.stim.push(S::Finish);
    s.watch = vec![prev];
    s
}

fn counters(n: usize, cycles: u64) -> Spec {
    let mut s = Spec::new();
    let clk = s.bit("clk");
    s.proc_(P::ClockGen(clk, 5));
    let mut last = 0;
    for i in 0..n {
        let c = s.var(&format!("c{i}"));
        let f = s.net(&format!("f{i}"));
        s.proc_(P::Ff(
            vec![(Edge::Pos, clk)],
            vec![St::Nba(c, add(v(c), v(f)))],
        ));
        s.proc_(P::Cont(f, and(add(v(c), k(1)), k(3))));
        last = c;
    }
    let end = 10 * cycles + 3;
    s.stim.push(S::At(end));
    s.stim.push(S::Show("end"));
    s.stim.push(S::Finish);
    s.watch = vec![last];
    s
}

/// A register feeding a chain of continuous assignments declared in reverse dependency order:
/// event-driven evaluation re-runs the chain once per link per change, levelized runs it once.
fn reversed_chain(len: usize, cycles: u64) -> Spec {
    let mut s = Spec::new();
    let clk = s.bit("clk");
    s.proc_(P::ClockGen(clk, 5));
    let r = s.var("r");
    let ws: Vec<usize> = (0..len).map(|i| s.net(&format!("w{i}"))).collect();
    for i in (0..len).rev() {
        let src = if i == 0 { r } else { ws[i - 1] };
        s.proc_(P::Cont(ws[i], add(v(src), k(1))));
    }
    s.proc_(P::Ff(
        vec![(Edge::Pos, clk)],
        vec![St::Nba(r, add(v(ws[len - 1]), k(1)))],
    ));
    let end = 10 * cycles + 3;
    s.stim.push(S::At(end));
    s.stim.push(S::Show("end"));
    s.stim.push(S::Finish);
    s.watch = vec![r];
    s
}

fn interp_bench(label: &str, spec: &Spec) {
    let b = build(spec);
    let (_, s) = sched_of(&b.d);
    let (dy, total) = s.counts();
    let (td, od) = median(|| {
        let mut i = Interp::new(&b.d, RtOptions::default(), Context::for_test());
        let t = Instant::now();
        let st = i.run();
        (t.elapsed(), (format!("{st:?}"), i.dump_state()))
    });
    let (tsch, os) = median(|| {
        let mut i =
            Interp::new(&b.d, RtOptions::default(), Context::for_test()).with_schedule(s.clone());
        let t = Instant::now();
        let st = i.run();
        (t.elapsed(), (format!("{st:?}"), i.dump_state()))
    });
    assert_eq!(od.0, os.0);
    assert_eq!(od.1, os.1, "scheduled mode diverged");
    println!(
        "{label}: event-driven {:.1} ms, scheduled {:.1} ms, speedup {:.2}x ({} of {total} units dynamic)",
        td.as_secs_f64() * 1e3,
        tsch.as_secs_f64() * 1e3,
        td.as_secs_f64() / tsch.as_secs_f64(),
        dy
    );
}

fn main() {
    println!("threads = {}", rayon::current_num_threads());
    let mut d = Design::new();
    let def = build_def(&mut d, "big", 100_000);
    instantiate(&mut d, def);
    sched_bench("A 1 def x 100k procs", &d);
    let mut d = Design::new();
    for k in 0..1000 {
        let def = build_def(&mut d, &format!("m{k}"), 100);
        instantiate(&mut d, def);
    }
    sched_bench("B 1000 defs x 100 procs", &d);
    sched_bench(
        "C hierarchy: 10k instances of 100 defs x 100 procs",
        &deep_hierarchy(100, 100, 100, 100),
    );
    sched_bench(
        "D hierarchy: 1k instances of 10 defs x 100 procs",
        &deep_hierarchy(10, 100, 10, 100),
    );
    interp_bench("pipeline 50 stages x 2000 cycles", &pipeline(50, 2000));
    interp_bench("pipeline 200 stages x 500 cycles", &pipeline(200, 500));
    interp_bench(
        "reversed comb chain 64 x 2000 cycles",
        &reversed_chain(64, 2000),
    );
    interp_bench("counters 400 x 1000 cycles", &counters(400, 1000));
}
