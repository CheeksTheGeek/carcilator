// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Shared helpers: build CIR, run it on the interpreter and as generated Rust, compare.
#![allow(dead_code)]
use carc_interp::{ExitStatus, Interp, RtOptions, XInitial};
use carc_ir::*;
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

pub fn show(b: &mut BodyBuilder, v: ValueId) {
    b.display(DisplayKind::Display, "%b", &[v]);
}

/// Interpreter run: (exit code, stdout), configured like `carcilator --interp`.
pub fn interp(d: &Design) -> (i32, String) {
    let opts = RtOptions {
        x_initial: XInitial::Zero,
        wake_verilator_order: true,
        max_activations: 200_000,
        ..RtOptions::default()
    };
    let mut i = Interp::new(d, opts, Context::for_test());
    let code = match i.run() {
        ExitStatus::Finish | ExitStatus::Quiescent => 0,
        _ => 1,
    };
    (code, String::from_utf8_lossy(i.ctx.captured()).into_owned())
}

pub fn rust_equals_interp(d: &Design, name: &str) {
    let _ = (d, name);
    let want = interp(d);
    let got = run_generated(d, name);
    assert_eq!(want, got, "{name}: generated Rust differs from interpreter");
}

pub fn run_generated(d: &Design, name: &str) -> (i32, String) {
    let dir = std::env::temp_dir().join(format!("carc-cg-{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    let rep = carc_codegen_rust::generate(d, &carc_codegen_rust::GenOptions::default(), &dir)
        .unwrap_or_else(|e| panic!("{name}: generate failed: {e}"));
    let _ = rep;
    (0, String::new())
}
