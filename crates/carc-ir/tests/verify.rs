// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
use carc_ir::*;

fn one_proc(build: impl FnOnce(&mut BodyBuilder)) -> Design {
    let mut d = Design::new();
    let t8 = d.types.bits(8, false, true);
    let mut def = Definition::new("m", DefKind::Module);
    def.vars.push(Var {
        name: Symbol::new("x"),
        ty: t8,
        kind: VarKind::Variable {
            lifetime: Lifetime::Static,
        },
        init: None,
        attrs: VarAttrs::default(),
        loc: SrcLoc::NONE,
    });
    let mut b = BodyBuilder::new(&mut d.types);
    build(&mut b);
    let body = def.bodies.push(b.finish());
    def.procs.push(Process {
        kind: ProcKind::Initial,
        sens: Sensitivity::None,
        body,
        loc: SrcLoc::NONE,
    });
    let did = d.defs.push(def);
    let i = d.insts.push(Instance {
        name: Symbol::new("top"),
        def: did,
        parent: None,
        children: vec![],
        ports: vec![],
        loc: SrcLoc::NONE,
    });
    d.tops.push(i);
    d
}

#[test]
fn verify_accepts_wellformed() {
    let d = one_proc(|b| {
        let a = b.uint(8, 1);
        b.assign(Place::Var(VarId::new(0)), a);
        b.ret(None);
    });
    verify(&d).unwrap();
}

#[test]
fn verify_rejects_use_before_def() {
    // Swap two ops in a block so the add uses a value defined after it.
    let mut d = one_proc(|b| {
        let a = b.uint(8, 1);
        let c = b.uint(8, 2);
        let s = b.bin(BinOp::Add, a, c);
        b.assign(Place::Var(VarId::new(0)), s);
        b.ret(None);
    });
    verify(&d).unwrap();
    let body = &mut d.defs[DefId::new(0)].bodies[BodyId::new(0)];
    let entry = body.entry;
    body.blocks[entry].ops.swap(0, 2);
    let errs = verify(&d).unwrap_err();
    assert!(
        errs.iter().any(|e| e.contains("before its definition")),
        "{errs:?}"
    );
}

#[test]
fn verify_rejects_cross_block_non_dominating_use() {
    let d = one_proc(|b| {
        let cond = b.uint(1, 1);
        let t = b.new_block();
        let e = b.new_block();
        let j = b.new_block();
        b.branch(cond, t, e);
        b.switch_to(t);
        let a = b.uint(8, 1);
        b.jump(j);
        b.switch_to(e);
        b.jump(j);
        b.switch_to(j);
        b.assign(Place::Var(VarId::new(0)), a);
        b.ret(None);
    });
    let errs = verify(&d).unwrap_err();
    assert!(
        errs.iter().any(|e| e.contains("before its definition")),
        "{errs:?}"
    );
}

#[test]
fn verify_rejects_width_mismatch() {
    let mut d = one_proc(|b| {
        let a = b.uint(8, 1);
        let c = b.uint(4, 2);
        // Builder infers a result; force a mismatched operand pair via raw emit.
        let ty = b.ty(a);
        b.emit(ty, Op::Bin(BinOp::Add, a, c));
        b.ret(None);
    });
    let errs = verify(&d).unwrap_err();
    assert!(
        errs.iter().any(|e| e.contains("different widths")),
        "{errs:?}"
    );
    d.tops.clear();
}

#[test]
fn verify_rejects_missing_block_target() {
    let mut d = one_proc(|b| b.ret(None));
    let body = &mut d.defs[DefId::new(0)].bodies[BodyId::new(0)];
    let entry = body.entry;
    body.blocks[entry].term = Terminator::Jump(BlockId::new(9));
    assert!(verify(&d).is_err());
}
