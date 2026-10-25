// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! The whole-design view (`carc_analyze::global`): cells per instance, hierarchical places
//! resolved per instance, cross-instance graphs.
mod common;
use carc_analyze::global::CellKind;
use carc_ir::*;
use common::hier::*;
use common::*;

fn child_inc() -> HDef {
    let mut s = Spec::new();
    let i = s.input("i");
    let o = s.net("o");
    s.proc_(P::Cont(o, inc(v(i))));
    HDef::new("inc1", s)
}

#[test]
fn cells_are_per_instance_and_aliases_share_the_targets_cell() {
    let mut sp = Spec::new();
    let x = sp.var("x");
    let y = sp.net("y");
    let mut top = HDef::new("top", sp);
    top.kid(1, "a", vec![Conn::Alias(0, x), Conn::Out(1, y)]);
    top.kid(1, "b", vec![Conn::In(0, v(x)), Conn::Out(1, y)]);
    let b = build_h(&[top, child_inc()], 0);
    let a = analysis(&b.d);
    let g = &a.global;
    let (t, ca, cb) = (b.inst_of(0, 0), b.inst_of(1, 0), b.inst_of(1, 1));
    let port = |_: ()| VarId::new(0);
    // aliased port: the parent's cell; unaliased port: its own cell
    assert_eq!(g.var_cell(ca, port(())), g.var_cell(t, b.vars[0][x]));
    assert_ne!(g.var_cell(cb, port(())), g.var_cell(t, b.vars[0][x]));
    // the two instances' outputs are different storage
    assert_ne!(g.var_cell(ca, VarId::new(1)), g.var_cell(cb, VarId::new(1)));
    assert!(matches!(
        g.cells[g.var_cell(cb, VarId::new(1))].kind,
        CellKind::Var(i, _) if i == cb
    ));
}

#[test]
fn units_of_every_instance_exist_with_their_own_accesses() {
    // c0.i = x ; c1.i = c0.o : one child unit, two instances, different cells
    let mut sp = Spec::new();
    let x = sp.var("x");
    let m = sp.net("m");
    let y = sp.net("y");
    let mut top = HDef::new("top", sp);
    let c0 = top.kid(1, "c0", vec![Conn::In(0, v(x)), Conn::Out(1, m)]);
    top.kid(1, "c1", vec![Conn::In(0, E::H(c0, 1)), Conn::Out(1, y)]);
    let b = build_h(&[top, child_inc()], 0);
    let a = analysis(&b.d);
    let g = &a.global;
    let (i0, i1) = (b.inst_of(1, 0), b.inst_of(1, 1));
    let da = &a.defs[b.defs[1]];
    let u = da.unit_of_proc(b.procs[1][0]).unwrap();
    let (g0, g1) = (
        g.gid(carc_analyze::global::UnitRef { inst: i0, unit: u }),
        g.gid(carc_analyze::global::UnitRef { inst: i1, unit: u }),
    );
    assert_ne!(g0, g1);
    let r0: Vec<_> = g.units[g0].reads.iter().map(|x| x.slot).collect();
    let r1: Vec<_> = g.units[g1].reads.iter().map(|x| x.slot).collect();
    assert_eq!(r0, vec![g.var_cell(i0, VarId::new(0))]);
    assert_eq!(r1, vec![g.var_cell(i1, VarId::new(0))]);
    assert_eq!(g.unit_ref(g1).inst, i1);
    assert!(!g.is_nonlocal(g0) && !g.is_nonlocal(g1));
    // no loop, and the chain is ordered c0 before c1 in the topological order
    assert!(g.comb.cycles.is_empty());
    let pos = |x| g.comb.topo.iter().position(|t| *t == x).unwrap();
    assert!(pos(g0) < pos(g1));
}

#[test]
fn a_loop_only_across_instances_is_in_the_global_comb_graph() {
    let mut sp = Spec::new();
    let sv = sp.var("s");
    let bn = sp.net("b");
    let mut top = HDef::new("top", sp);
    top.kid(
        1,
        "c",
        vec![Conn::In(0, or(v(sv), v(bn))), Conn::Out(1, bn)],
    );
    let mut cs = Spec::new();
    let i = cs.input("i");
    let o = cs.net("o");
    cs.proc_(P::Cont(o, and(v(i), k(6))));
    let b = build_h(&[top, HDef::new("and6", cs)], 0);
    let a = analysis(&b.d);
    assert!(a.defs[b.defs[0]].comb.cycles.is_empty());
    assert!(a.defs[b.defs[1]].comb.cycles.is_empty());
    assert_eq!(a.global.comb.cycles.len(), 1);
    assert_eq!(a.global.comb.cycles[0].units.len(), 3);
}

#[test]
fn up_references_resolve_per_instance_and_a_retyped_target_is_variant() {
    // leaf: o = parent.var0. Parents A (8-bit var0) and B (16-bit var0) instantiate it.
    let mut ls = Spec::new();
    let o = ls.net("o");
    ls.proc_(P::Cont(o, E::Up(0)));
    let mut pa = Spec::new();
    pa.var("p");
    let mut pb = Spec::new();
    pb.vars.push(("p".into(), 16, VK::Var));
    let mut ha = HDef::new("pa", pa);
    ha.kid(2, "l", vec![]);
    let mut hb = HDef::new("pb", pb);
    hb.kid(2, "l", vec![]);
    let mut top = HDef::new("top", Spec::new());
    top.kid(0, "a", vec![]);
    top.kid(1, "b", vec![]);
    let b = build_h(&[ha, hb, HDef::new("leaf", ls), top], 3);
    let a = analysis(&b.d);
    let g = &a.global;
    let (la, lb) = (b.inst_of(2, 0), b.inst_of(2, 1));
    let (pa_i, pb_i) = (b.inst_of(0, 0), b.inst_of(1, 0));
    let da = &a.defs[b.defs[2]];
    let u = da.unit_of_proc(b.procs[2][0]).unwrap();
    let slot = da.units[u].reads.iter().next().unwrap().slot;
    assert_eq!(g.cell(la, slot), g.var_cell(pa_i, VarId::new(0)));
    assert_eq!(g.cell(lb, slot), g.var_cell(pb_i, VarId::new(0)));
    assert!(!g.is_variant(la, slot));
    assert!(g.is_variant(lb, slot));
    let gu = |inst| g.gid(carc_analyze::global::UnitRef { inst, unit: u });
    assert!(!g.is_nonlocal(gu(la)));
    assert!(g.is_nonlocal(gu(lb)));
}

#[test]
fn global_cells_equal_the_interpreters_storage_cells() {
    // aliased ports share the target's cell in both numberings, in every instance
    let mut sp = Spec::new();
    let x = sp.var("x");
    let y = sp.net("y");
    let z = sp.net("z");
    let mut top = HDef::new("top", sp);
    top.kid(1, "a", vec![Conn::Alias(0, x), Conn::Out(1, y)]);
    let m = top.kid(1, "b", vec![Conn::In(0, v(x)), Conn::Out(1, z)]);
    let _ = m;
    let b = build_h(&[top, child_inc()], 0);
    let a = analysis(&b.d);
    let it = carc_interp::Interp::new(
        &b.d,
        carc_interp::RtOptions::default(),
        carcilator_rt::context::Context::new(),
    );
    let (inst_cells, pkg_cells) = it.cell_tables();
    assert_eq!(inst_cells.len(), b.d.insts.len());
    for (iid, inst) in b.d.insts.iter_enumerated() {
        for vi in 0..b.d.defs[inst.def].vars.len() {
            assert_eq!(
                a.global.var_cell(iid, VarId::new(vi)).index(),
                inst_cells[iid.index()][vi],
                "{iid:?} var {vi}"
            );
        }
    }
    for (pi, cells) in pkg_cells.iter().enumerate() {
        for (vi, c) in cells.iter().enumerate() {
            assert_eq!(a.global.pkg_cells[pi][vi].index(), *c);
        }
    }
}
