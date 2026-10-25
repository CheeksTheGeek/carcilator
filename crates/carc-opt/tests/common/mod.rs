// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Shared oracle: `interp(optimise(d)) == interp(d)`.
#![allow(dead_code)]
use carc_interp::{ExitStatus, Interp, RtOptions, XInitial};
use carc_ir::*;
use carc_opt::{Options, Stats, optimize};
use carcilator_rt::context::Context;

pub fn var(name: &str, ty: TypeId) -> Var {
    Var {
        name: Symbol::new(name),
        ty,
        kind: VarKind::Variable {
            lifetime: Lifetime::Static,
        },
        init: None,
        attrs: VarAttrs::default(),
        loc: SrcLoc::NONE,
    }
}

/// One module `t`, instantiated as the only top. `f` fills in the definition.
pub fn module(f: impl FnOnce(&mut Design, &mut Definition)) -> Design {
    let mut d = Design::new();
    let mut def = Definition::new("t", DefKind::Module);
    f(&mut d, &mut def);
    let did = d.defs.push(def);
    let inst = d.insts.push(Instance {
        name: Symbol::new("t"),
        def: did,
        parent: None,
        children: vec![],
        ports: vec![],
        loc: SrcLoc::NONE,
    });
    d.tops.push(inst);
    verify(&d).expect("design verifies");
    d
}

/// A module with one `initial` process built by `f`.
pub fn one_initial(
    vars: &[(&str, u32)],
    f: impl FnOnce(&mut BodyBuilder, &[VarId], &[TypeId]),
) -> Design {
    module(|d, def| {
        let mut ids = Vec::new();
        let mut tys = Vec::new();
        for (n, w) in vars {
            let ty = d.types.bits(*w, false, true);
            ids.push(def.vars.push(var(n, ty)));
            tys.push(ty);
        }
        let mut b = BodyBuilder::new(&mut d.types);
        f(&mut b, &ids, &tys);
        let body = def.bodies.push(b.finish());
        def.procs.push(Process {
            kind: ProcKind::Initial,
            sens: Sensitivity::None,
            body,
            loc: SrcLoc::NONE,
        });
    })
}

pub fn run(d: &Design, x: XInitial) -> (ExitStatus, String) {
    let opts = RtOptions {
        x_initial: x,
        max_activations: 200_000,
        ..RtOptions::default()
    };
    let mut i = Interp::new(d, opts, Context::for_test());
    let st = i.run();
    (st, String::from_utf8_lossy(i.ctx.captured()).into_owned())
}

pub fn count_ops(d: &Design) -> usize {
    d.defs
        .iter()
        .flat_map(|df| df.bodies.iter())
        .map(|b| b.blocks.iter().map(|bl| bl.ops.len()).sum::<usize>())
        .sum()
}

/// Optimise a clone and compare behaviour under both initial-value policies. Also checks that
/// the serial run, the parallel run and the per-pass-verified run produce the same IR, and that
/// the optimiser is idempotent in behaviour. Returns the stats and the optimised design.
pub fn check_opts(d: &Design, name: &str, opts: &Options) -> (Stats, Design) {
    let mut par = d.clone();
    let stats = optimize(
        &mut par,
        &Options {
            parallel: true,
            ..opts.clone()
        },
    );
    verify(&par).unwrap_or_else(|e| panic!("{name}: optimised design fails verify: {e:?}"));
    let mut ser = d.clone();
    optimize(
        &mut ser,
        &Options {
            parallel: false,
            ..opts.clone()
        },
    );
    assert!(
        par.defs
            .iter()
            .zip(ser.defs.iter())
            .all(|(a, b)| a.bodies == b.bodies),
        "{name}: parallel and serial runs differ"
    );
    let mut ver = d.clone();
    optimize(
        &mut ver,
        &Options {
            parallel: false,
            verify_each: true,
            ..opts.clone()
        },
    );
    assert!(
        par.defs
            .iter()
            .zip(ver.defs.iter())
            .all(|(a, b)| a.bodies == b.bodies),
        "{name}: verify_each run differs"
    );
    for x in [XInitial::X, XInitial::Zero] {
        let before = run(d, x);
        let after = run(&par, x);
        assert_eq!(
            before, after,
            "{name}: behaviour changed ({x:?})\n--- before ---\n{}\n--- after ---\n{}",
            before.1, after.1
        );
    }
    (stats, par)
}

pub fn check(d: &Design, name: &str) -> (Stats, Design) {
    check_opts(d, name, &Options::default())
}

/// `$display("%b", v)`.
pub fn show(b: &mut BodyBuilder, v: ValueId) {
    b.display(DisplayKind::Display, "%b", &[v]);
}
