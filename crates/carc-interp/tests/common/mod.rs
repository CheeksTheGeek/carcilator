// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Shared builders for interpreter tests.
#![allow(dead_code)]
use carc_interp::{ExitStatus, Interp, RtOptions};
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

/// One module `t` with an `initial` process built by `f`, instantiated as the only top.
pub fn one_initial(
    vars: &[(&str, u32)],
    f: impl FnOnce(&mut BodyBuilder, &[VarId], &[TypeId]),
) -> Design {
    initial_in(Design::new(), vars, f)
}

/// Like [`one_initial`] on a design that already has types, classes or packages.
pub fn initial_in(
    mut d: Design,
    vars: &[(&str, u32)],
    f: impl FnOnce(&mut BodyBuilder, &[VarId], &[TypeId]),
) -> Design {
    let mut def = Definition::new("t", DefKind::Module);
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

pub fn run(d: &Design, opts: RtOptions) -> (ExitStatus, String) {
    let mut i = Interp::new(d, opts, Context::for_test());
    let st = i.run();
    (st, String::from_utf8_lossy(i.ctx.captured()).into_owned())
}
