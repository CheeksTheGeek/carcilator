// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Timing on synthetic designs. Run: `cargo run --release -p carc-analyze --example bench`.
//!
//! Shape A: one Definition with 100k processes: chains of 8 continuous assignments feeding one
//! register each (clocked, two clocks, async reset on every other one).
//! Shape B: 1000 Definitions of 100 processes each.
use carc_analyze::*;
use carc_ir::*;
use std::time::Instant;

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

fn run(label: &str, d: &Design) {
    for (name, parallel) in [("1 thread", false), ("rayon", true)] {
        let o = AnalysisOptions {
            parallel,
            ..Default::default()
        };
        let _ = analyze_design(d, o); // warm
        let t = Instant::now();
        let a = analyze_design(d, o);
        let el = t.elapsed();
        let units: usize = a.defs.iter().map(|x| x.units.len()).sum();
        let parts: usize = a.defs.iter().map(|x| x.activity.partitions.len()).sum();
        let arcs: usize = a.defs.iter().map(|x| x.arcs.arcs.len()).sum();
        println!(
            "{label} [{name}]: {:.1} ms  units={units} arcs={arcs} partitions={parts}",
            el.as_secs_f64() * 1e3
        );
    }
}

fn main() {
    let mut d = Design::new();
    let def = build_def(&mut d, "big", 100_000);
    instantiate(&mut d, def);
    println!("threads = {}", rayon::current_num_threads());
    run("A 1 def x 100k procs", &d);
    let mut d = Design::new();
    for k in 0..1000 {
        let def = build_def(&mut d, &format!("m{k}"), 100);
        instantiate(&mut d, def);
    }
    run("B 1000 defs x 100 procs", &d);
}
