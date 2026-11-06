// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! End-to-end analyses on designs built with `carc_ir::BodyBuilder` (no front end).
mod common;
use carc_analyze::comb::CycleStep;
use carc_analyze::drivers::ConflictKind;
use carc_analyze::*;
use carc_ir::*;
use common::*;

fn kinds(da: &DefAnalysis) -> Vec<ConflictKind> {
    da.drivers.conflicts.iter().map(|c| c.kind).collect()
}

// ---- read/write sets -------------------------------------------------------------------------

#[test]
fn rw_sets_are_place_granular() {
    let mut m = module("t");
    let (a, _) = m.var("a", 16);
    let (b, _) = m.var("b", 16);
    let t1 = m.ty(1);
    let t4 = m.ty(4);
    let p = m.comb(|bb| {
        let i = bb.uint(32, 4);
        let x = bb.read(BodyBuilder::index(Place::Var(a), i), t1);
        let j = bb.uint(32, 8);
        let w = bb.read(BodyBuilder::slice(Place::Var(a), j, 4, SliceDir::Up), t4);
        let s = bb.zext(x, 4);
        let s2 = bb.bin(BinOp::Or, s, w);
        let k = bb.uint(32, 0);
        bb.assign(BodyBuilder::slice(Place::Var(b), k, 4, SliceDir::Up), s2);
    });
    let (d, def) = m.finish();
    let da = analyze(&d, def);
    let u = &da.units[unit(&da, p)];
    assert_eq!(names(&da, &d, &u.reads), vec![n("a", 4, 5), n("a", 8, 12)]);
    assert_eq!(names(&da, &d, &u.writes), vec![n("b", 0, 4)]);
    assert!(u.writes_nba.is_empty());
    assert!(u.reads.iter().all(|a| a.exact));
}

#[test]
fn dynamic_select_widens_to_hull_and_is_inexact() {
    let mut m = module("t");
    let (a, ta) = m.var("a", 16);
    let (i, ti) = m.var("i", 4);
    let (q, tq) = m.var("q", 1);
    let _ = ta;
    let p = m.comb(|bb| {
        let iv = rd(bb, i, ti);
        let x = bb.read(BodyBuilder::index(Place::Var(a), iv), tq);
        bb.assign(Place::Var(q), x);
    });
    let (d, def) = m.finish();
    let da = analyze(&d, def);
    let u = &da.units[unit(&da, p)];
    assert_eq!(names(&da, &d, &u.reads), vec![n("a", 0, 16), n("i", 0, 4)]);
    assert!(u.reads.iter().any(|a| !a.exact));
}

#[test]
fn nba_is_recorded_separately() {
    let mut m = module("t");
    let (clk, _) = m.var("clk", 1);
    let (q, tq) = m.var("q", 8);
    let (d_, _) = m.var("d", 8);
    let p = m.ff(&[(Edge::Pos, clk)], |bb| {
        let v = rd(bb, d_, tq);
        bb.nba(Place::Var(q), v);
    });
    let (d, def) = m.finish();
    let da = analyze(&d, def);
    let u = &da.units[unit(&da, p)];
    assert_eq!(names(&da, &d, &u.writes_nba), vec![n("q", 0, 8)]);
    assert_eq!(names(&da, &d, &u.writes), vec![n("q", 0, 8)]);
}

// ---- function calls --------------------------------------------------------------------------

/// `function f(x); return x ^ g; endfunction`, plus `h(output o); o = g2; endfunction`.
fn with_funcs(m: &mut Mod, g: VarId, tg: TypeId) -> FuncId {
    let mut b = BodyBuilder::new(&mut m.d.types);
    let x = b.param("x", tg, ArgDir::Input);
    let xv = b.read(Place::Local(x), tg);
    let gv = b.read(Place::Var(g), tg);
    let r = b.bin(BinOp::Xor, xv, gv);
    b.ret(Some(r));
    let body = m.def.bodies.push(b.finish());
    m.def.funcs.push(Func {
        name: Symbol::new("f"),
        kind: FuncKind::Function,
        ret: tg,
        lifetime: Lifetime::Static,
        body,
        loc: SrcLoc::NONE,
    })
}

fn call(bb: &mut BodyBuilder, f: FuncId, ty: TypeId, args: Vec<Arg>) -> ValueId {
    bb.emit(
        ty,
        Op::Call {
            callee: Callee::Func(f),
            args,
        },
    )
}

#[test]
fn function_call_reads_are_followed() {
    let mut m = module("t");
    let (a, ta) = m.var("a", 8);
    let (g, _) = m.var("g", 8);
    let (y, _) = m.var("y", 8);
    let f = with_funcs(&mut m, g, ta);
    let p = m.comb(|bb| {
        let av = rd(bb, a, ta);
        let r = call(bb, f, ta, vec![Arg::Val(av)]);
        bb.assign(Place::Var(y), r);
    });
    let (d, def) = m.finish();
    let da = analyze(&d, def);
    let u = &da.units[unit(&da, p)];
    assert_eq!(names(&da, &d, &u.reads), vec![n("a", 0, 8), n("g", 0, 8)]);
    // LRM 9.2.2.2.1: always_comb is sensitive to the function's reads too.
    assert_eq!(names(&da, &d, &u.trigger), vec![n("a", 0, 8), n("g", 0, 8)]);
    assert_eq!(names(&da, &d, &u.writes), vec![n("y", 0, 8)]);
}

#[test]
fn at_star_excludes_function_internals() {
    let mut m = module("t");
    let (a, ta) = m.var("a", 8);
    let (g, _) = m.var("g", 8);
    let (y, _) = m.var("y", 8);
    let f = with_funcs(&mut m, g, ta);
    let p = m.at_star(|bb| {
        let av = rd(bb, a, ta);
        let r = call(bb, f, ta, vec![Arg::Val(av)]);
        bb.assign(Place::Var(y), r);
    });
    let (d, def) = m.finish();
    let da = analyze(&d, def);
    let u = &da.units[unit(&da, p)];
    // LRM 9.4.2.2: `@*` adds only identifiers of the statement, not those inside the function.
    assert_eq!(names(&da, &d, &u.trigger), vec![n("a", 0, 8)]);
    assert_eq!(names(&da, &d, &u.reads), vec![n("a", 0, 8), n("g", 0, 8)]);
}

#[test]
fn function_output_argument_is_a_write() {
    let mut m = module("t");
    let (a, ta) = m.var("a", 8);
    let (o, _) = m.var("o", 8);
    let mut b = BodyBuilder::new(&mut m.d.types);
    let pi = b.param("i", ta, ArgDir::Input);
    let po = b.param("o", ta, ArgDir::Output);
    let v = b.read(Place::Local(pi), ta);
    b.assign(Place::Local(po), v);
    b.ret(None);
    let body = m.def.bodies.push(b.finish());
    let void = m.d.types.void();
    let f = m.def.funcs.push(Func {
        name: Symbol::new("h"),
        kind: FuncKind::Function,
        ret: void,
        lifetime: Lifetime::Static,
        body,
        loc: SrcLoc::NONE,
    });
    let p = m.comb(|bb| {
        let av = rd(bb, a, ta);
        call(bb, f, void, vec![Arg::Val(av), Arg::Place(Place::Var(o))]);
    });
    let (d, def) = m.finish();
    let da = analyze(&d, def);
    let u = &da.units[unit(&da, p)];
    assert_eq!(names(&da, &d, &u.writes), vec![n("o", 0, 8)]);
    assert_eq!(names(&da, &d, &u.reads), vec![n("a", 0, 8)]);
}

// ---- always_comb vs @* -----------------------------------------------------------------------

#[test]
fn always_comb_vs_at_star_written_and_read_variable() {
    // tmp = a; b = tmp;   (tmp is written then read in the same block)
    let build = |star: bool| {
        let mut m = module("t");
        let (a, ta) = m.var("a", 8);
        let (tmp, _) = m.var("tmp", 8);
        let (b, _) = m.var("b", 8);
        let f = |bb: &mut BodyBuilder| {
            let x = rd(bb, a, ta);
            bb.assign(Place::Var(tmp), x);
            let t = rd(bb, tmp, ta);
            bb.assign(Place::Var(b), t);
        };
        let p = if star { m.at_star(f) } else { m.comb(f) };
        let (d, def) = m.finish();
        let da = analyze(&d, def);
        (d, da, p)
    };
    let (d, da, p) = build(false);
    let u = &da.units[unit(&da, p)];
    assert_eq!(names(&da, &d, &u.trigger), vec![n("a", 0, 8)]);
    assert!(da.comb.cycles.is_empty());
    let (d, da, p) = build(true);
    let u = &da.units[unit(&da, p)];
    assert_eq!(
        names(&da, &d, &u.trigger),
        vec![n("a", 0, 8), n("tmp", 0, 8)]
    );
    assert!(da.comb.cycles.is_empty(), "own writes never form a loop");
    assert_eq!(u.class, UnitClass::Comb);
}

// ---- drivers ---------------------------------------------------------------------------------

fn slice_assign(
    m: &mut Mod,
    target: VarId,
    lsb: u64,
    width: u32,
    src: VarId,
    ty: TypeId,
) -> ProcId {
    m.cont(|bb| {
        let k = bb.uint(32, lsb);
        let x = rd(bb, src, ty);
        bb.assign(
            BodyBuilder::slice(Place::Var(target), k, width, SliceDir::Up),
            x,
        );
    })
}

#[test]
fn disjoint_bit_ranges_are_not_multi_driven() {
    let mut m = module("t");
    let (a, _) = m.var("a", 8);
    let (x, tx) = m.var("x", 4);
    let (y, _) = m.var("y", 4);
    slice_assign(&mut m, a, 0, 4, x, tx);
    slice_assign(&mut m, a, 4, 4, y, tx);
    let (d, def) = m.finish();
    let da = analyze(&d, def);
    assert!(
        da.drivers.conflicts.is_empty(),
        "{:?}",
        da.drivers.conflicts
    );
    assert_eq!(da.drivers.illegal().count(), 0);
}

#[test]
fn overlapping_bit_ranges_conflict() {
    let mut m = module("t");
    let (a, _) = m.var("a", 8);
    let (x, tx) = m.var("x", 4);
    let (y, _) = m.var("y", 4);
    slice_assign(&mut m, a, 0, 4, x, tx);
    slice_assign(&mut m, a, 3, 4, y, tx);
    let (d, def) = m.finish();
    let da = analyze(&d, def);
    assert_eq!(da.drivers.conflicts.len(), 1);
    let c = &da.drivers.conflicts[0];
    // the conflict covers the hull of the transitively overlapping drivers
    assert_eq!((c.lo, c.hi), (0, 7));
    assert_eq!(c.kind, ConflictKind::ContAssignOnVariable);
    assert!(c.precise && c.is_illegal());
    assert_eq!(c.units.len(), 2);
}

#[test]
fn dynamic_index_driver_overlaps_but_is_imprecise() {
    let mut m = module("t");
    let (a, _) = m.var("a", 8);
    let (i, ti) = m.var("i", 3);
    let (x, tx) = m.var("x", 1);
    m.cont(|bb| {
        let iv = rd(bb, i, ti);
        let v = rd(bb, x, tx);
        bb.assign(BodyBuilder::index(Place::Var(a), iv), v);
    });
    m.cont(|bb| {
        let k = bb.uint(32, 0);
        let v = rd(bb, x, tx);
        bb.assign(BodyBuilder::index(Place::Var(a), k), v);
    });
    let (d, def) = m.finish();
    let da = analyze(&d, def);
    assert_eq!(da.drivers.conflicts.len(), 1);
    assert!(!da.drivers.conflicts[0].precise);
}

#[test]
fn net_multi_driver_is_legal_variable_is_not() {
    let mut m = module("t");
    let (w, tw) = m.net("w", 4);
    let (v, _) = m.var("v", 4);
    let (x, _) = m.var("x", 4);
    for t in [w, v] {
        for _ in 0..2 {
            m.cont(|bb| {
                let r = rd(bb, x, tw);
                bb.assign(Place::Var(t), r);
            });
        }
    }
    let (d, def) = m.finish();
    let da = analyze(&d, def);
    let mut k = kinds(&da);
    k.sort_by_key(|k| format!("{k:?}"));
    assert_eq!(
        k,
        vec![
            ConflictKind::ContAssignOnVariable,
            ConflictKind::NetResolved
        ]
    );
    assert_eq!(da.drivers.illegal().count(), 1);
}

#[test]
fn mixed_continuous_and_procedural_and_single_writer() {
    let mut m = module("t");
    let (x, tx) = m.var("x", 4);
    let (v1, _) = m.var("v1", 4);
    let (v2, _) = m.var("v2", 4);
    let (v3, _) = m.var("v3", 4);
    let (clk, _) = m.var("clk", 1);
    // v1: assign + always (mixed)
    m.cont(|bb| {
        let r = rd(bb, x, tx);
        bb.assign(Place::Var(v1), r);
    });
    m.implicit(ProcKind::Always, |bb| {
        let r = rd(bb, x, tx);
        bb.assign(Place::Var(v1), r);
    });
    // v2: always_ff + always (single-writer violation)
    m.ff(&[(Edge::Pos, clk)], |bb| {
        let r = rd(bb, x, tx);
        bb.nba(Place::Var(v2), r);
    });
    m.implicit(ProcKind::Always, |bb| {
        let r = rd(bb, x, tx);
        bb.assign(Place::Var(v2), r);
    });
    // v3: always_comb + initial (tolerated class)
    m.comb(|bb| {
        let r = rd(bb, x, tx);
        bb.assign(Place::Var(v3), r);
    });
    m.initial(|bb| {
        let r = bb.uint(4, 0);
        bb.assign(Place::Var(v3), r);
    });
    let (d, def) = m.finish();
    let da = analyze(&d, def);
    let mut k = kinds(&da);
    k.sort_by_key(|k| format!("{k:?}"));
    let mut want = vec![
        ConflictKind::MixedContProcedural,
        ConflictKind::SingleWriterViolation,
        ConflictKind::SingleWriterVsInitial,
    ];
    want.sort_by_key(|k| format!("{k:?}"));
    assert_eq!(k, want);
}

#[test]
fn two_always_blocks_sharing_a_variable_is_not_illegal() {
    let mut m = module("t");
    let (x, tx) = m.var("x", 4);
    let (v, _) = m.var("v", 4);
    for _ in 0..2 {
        m.implicit(ProcKind::Always, |bb| {
            let r = rd(bb, x, tx);
            bb.assign(Place::Var(v), r);
        });
    }
    let (d, def) = m.finish();
    let da = analyze(&d, def);
    assert_eq!(kinds(&da), vec![ConflictKind::ProceduralShared]);
    assert_eq!(da.drivers.illegal().count(), 0);
}

// ---- clock domains ---------------------------------------------------------------------------

#[test]
fn multiple_clocks_make_multiple_domains() {
    let mut m = module("t");
    let (c1, _) = m.var("c1", 1);
    let (c2, _) = m.var("c2", 1);
    let (d_, td) = m.var("d", 8);
    let (q1, _) = m.var("q1", 8);
    let (q2, _) = m.var("q2", 8);
    let (q3, _) = m.var("q3", 8);
    let mut ps = Vec::new();
    for (c, q) in [(c1, q1), (c2, q2), (c1, q3)] {
        ps.push(m.ff(&[(Edge::Pos, c)], |bb| {
            let r = rd(bb, d_, td);
            bb.nba(Place::Var(q), r);
        }));
    }
    let (d, def) = m.finish();
    let da = analyze(&d, def);
    assert_eq!(da.domains.domains.len(), 2);
    let dom = |i: usize| da.domains.unit_domain[&unit(&da, ps[i])];
    assert_eq!(dom(0), dom(2));
    assert_ne!(dom(0), dom(1));
    assert_eq!(da.domains.signals.len(), 2);
    assert!(da.domains.signals.iter().all(|s| s.driven_by.is_empty()));
    for u in &ps {
        assert_eq!(da.units[unit(&da, *u)].class, UnitClass::Clocked);
    }
    assert!(da.domains.timed.is_empty() && da.domains.ambiguous.is_empty());
}

#[test]
fn async_reset_is_not_a_clock() {
    let mut m = module("t");
    let (clk, _) = m.var("clk", 1);
    let (rst, tr) = m.var("rst_n", 1);
    let (d_, td) = m.var("d", 8);
    let (q, _) = m.var("q", 8);
    let p = m.ff(&[(Edge::Pos, clk), (Edge::Neg, rst)], |bb| {
        let r = rd(bb, rst, tr);
        let then_ = bb.new_block();
        let else_ = bb.new_block();
        let join = bb.new_block();
        bb.branch(r, then_, else_);
        bb.switch_to(then_);
        let v = rd(bb, d_, td);
        bb.nba(Place::Var(q), v);
        bb.jump(join);
        bb.switch_to(else_);
        let z = bb.uint(8, 0);
        bb.nba(Place::Var(q), z);
        bb.jump(join);
        bb.switch_to(join);
    });
    let (d, def) = m.finish();
    let da = analyze(&d, def);
    let u = &da.units[unit(&da, p)];
    assert_eq!(u.clocks.len(), 1);
    assert_eq!(u.async_resets.len(), 1);
    assert_eq!(u.async_resets[0].edge, Edge::Neg);
    assert_eq!(da.domains.domains.len(), 1);
    assert_eq!(da.domains.domains[0].clocks.len(), 1);
    assert_eq!(da.domains.domains[0].resets.len(), 1);
    assert_eq!(
        names(&da, &d, &da.domains.domains[0].clocks[0].1),
        vec![n("clk", 0, 1)]
    );
    assert_eq!(
        names(&da, &d, &da.domains.domains[0].resets[0].1),
        vec![n("rst_n", 0, 1)]
    );
}

#[test]
fn generated_clock_is_reported_with_its_driver() {
    let mut m = module("t");
    let (c, _) = m.var("clk", 1);
    let (g, tg) = m.var("gclk", 1);
    let (d_, td) = m.var("d", 8);
    let (q, _) = m.var("q", 8);
    let drv = m.cont(|bb| {
        let r = rd(bb, c, tg);
        bb.assign(Place::Var(g), r);
    });
    m.ff(&[(Edge::Pos, g)], |bb| {
        let r = rd(bb, d_, td);
        bb.nba(Place::Var(q), r);
    });
    let (d, def) = m.finish();
    let da = analyze(&d, def);
    let sig = &da.domains.signals[0];
    assert_eq!(sig.driven_by, vec![unit(&da, drv)]);
}

#[test]
fn sensitivity_none_with_entry_wait_is_clocked() {
    let mut m = module("t");
    let (clk, _) = m.var("clk", 1);
    let (d_, td) = m.var("d", 8);
    let (q, _) = m.var("q", 8);
    let body = m.body(|bb| {
        let entry = bb.cur();
        let next = bb.new_block();
        bb.wait(ev(&[(Edge::Pos, clk)]), next);
        bb.switch_to(next);
        let r = rd(bb, d_, td);
        bb.nba(Place::Var(q), r);
        bb.jump(entry);
    });
    let p = m.proc_(ProcKind::Always, Sensitivity::None, body);
    // and a genuinely timed process
    let tb = m.body(|bb| {
        let entry = bb.cur();
        let next = bb.new_block();
        let amt = bb.uint(32, 5);
        bb.delay(amt, next);
        bb.switch_to(next);
        let z = bb.uint(8, 1);
        bb.assign(Place::Var(q), z);
        bb.jump(entry);
    });
    let t = m.proc_(ProcKind::Always, Sensitivity::None, tb);
    let (d, def) = m.finish();
    let da = analyze(&d, def);
    assert_eq!(da.units[unit(&da, p)].class, UnitClass::Clocked);
    assert_eq!(da.units[unit(&da, t)].class, UnitClass::Timed);
    assert_eq!(da.domains.domains.len(), 1);
}

// ---- combinational graph ---------------------------------------------------------------------

fn chain(m: &mut Mod, vars: &[VarId], ty: TypeId) -> Vec<ProcId> {
    vars.windows(2)
        .map(|w| {
            let (s, t) = (w[0], w[1]);
            m.cont(|bb| {
                let r = rd(bb, s, ty);
                bb.assign(Place::Var(t), r);
            })
        })
        .collect()
}

#[test]
fn comb_chain_levels_and_topo() {
    let mut m = module("t");
    let mut vs = Vec::new();
    let mut ty = None;
    for i in 0..5 {
        let (v, t) = m.var(&format!("v{i}"), 8);
        vs.push(v);
        ty = Some(t);
    }
    // declare the processes in reverse so declaration order is not topological
    let mut ps = chain(&mut m, &vs, ty.unwrap());
    ps.reverse();
    let (d, def) = m.finish();
    let da = analyze(&d, def);
    assert!(da.comb.cycles.is_empty());
    let lv: Vec<u32> = ps
        .iter()
        .map(|p| da.comb.level[unit(&da, *p).index()])
        .collect();
    assert_eq!(lv, vec![3, 2, 1, 0]);
    let pos = |p: ProcId| {
        da.comb
            .topo
            .iter()
            .position(|u| *u == unit(&da, p))
            .unwrap()
    };
    assert!(pos(ps[3]) < pos(ps[2]) && pos(ps[2]) < pos(ps[1]) && pos(ps[1]) < pos(ps[0]));
    assert_eq!(da.comb.topo.len(), 4);
}

#[test]
fn comb_loop_reports_cycle_path_and_candidates() {
    let mut m = module("t");
    let (a, ta) = m.var("a", 8);
    let (b, tb) = m.var("b", 4);
    let (c, _) = m.var("c", 8);
    let (s, _) = m.var("sink", 8);
    // a -> b -> a  (b is narrower), plus a -> c outside the loop
    let p1 = m.cont(|bb| {
        let r = rd(bb, a, ta);
        let t = bb.trunc(r, 4);
        bb.assign(Place::Var(b), t);
    });
    let p2 = m.cont(|bb| {
        let r = rd(bb, b, tb);
        let z = bb.zext(r, 8);
        bb.assign(Place::Var(a), z);
    });
    let p3 = m.cont(|bb| {
        let r = rd(bb, a, ta);
        bb.assign(Place::Var(c), r);
    });
    let _ = (s, p3);
    let (d, def) = m.finish();
    let da = analyze(&d, def);
    assert_eq!(da.comb.cycles.len(), 1);
    let cy = &da.comb.cycles[0];
    let (u1, u2) = (unit(&da, p1), unit(&da, p2));
    assert_eq!(cy.units, {
        let mut v = vec![u1, u2];
        v.sort();
        v
    });
    assert!(!cy.through_latch);
    // path alternates unit, signal, unit, signal and closes
    assert_eq!(cy.path.len(), 4);
    assert!(matches!(cy.path[0], CycleStep::Unit(_)));
    assert!(matches!(cy.path[1], CycleStep::Signal(_)));
    assert!(matches!(cy.path[2], CycleStep::Unit(_)));
    assert!(matches!(cy.path[3], CycleStep::Signal(_)));
    // narrowest signal first
    let first = cy.candidates[0];
    assert_eq!(da.slots.name(&d, da.def, first.slot), "b");
    assert_eq!(first.bits, 4);
    assert_eq!(cy.candidates.len(), 2);
    // the downstream reader is not in the loop
    assert!(!cy.units.contains(&unit(&da, p3)));
}

#[test]
fn latch_in_loop_is_flagged() {
    let mut m = module("t");
    let (a, ta) = m.var("a", 8);
    let (b, _) = m.var("b", 8);
    m.cont(|bb| {
        let r = rd(bb, a, ta);
        bb.assign(Place::Var(b), r);
    });
    m.implicit(ProcKind::AlwaysLatch, |bb| {
        let r = rd(bb, b, ta);
        bb.assign(Place::Var(a), r);
    });
    let (d, def) = m.finish();
    let da = analyze(&d, def);
    assert_eq!(da.comb.cycles.len(), 1);
    assert!(da.comb.cycles[0].through_latch);
}

#[test]
fn bitwise_independent_vector_is_not_a_loop() {
    // v[3:0] = v[7:4] is acyclic at bit granularity (Verilator would report UNOPTFLAT).
    let mut m = module("t");
    let (v, _) = m.var("v", 8);
    let t4 = m.ty(4);
    m.cont(|bb| {
        let k = bb.uint(32, 4);
        let r = bb.read(BodyBuilder::slice(Place::Var(v), k, 4, SliceDir::Up), t4);
        let k0 = bb.uint(32, 0);
        bb.assign(BodyBuilder::slice(Place::Var(v), k0, 4, SliceDir::Up), r);
    });
    let (d, def) = m.finish();
    let da = analyze(&d, def);
    assert!(da.comb.cycles.is_empty());
}

#[test]
fn self_loop_through_overlapping_bits_is_a_loop() {
    let mut m = module("t");
    let (a, ta) = m.var("a", 8);
    m.cont(|bb| {
        let r = rd(bb, a, ta);
        let n = bb.un(UnOp::Not, r);
        bb.assign(Place::Var(a), n);
    });
    let (d, def) = m.finish();
    let da = analyze(&d, def);
    assert_eq!(da.comb.cycles.len(), 1);
    assert_eq!(da.comb.cycles[0].units.len(), 1);
}

// ---- hierarchy -------------------------------------------------------------------------------

/// Parent `top` with child `leaf` (input `i`, output `o`); the parent connects `x -> leaf.i` and
/// `leaf.o -> y`. The leaf defines `o = i`.
fn hier(child_writes_input: bool) -> (Design, DefId, DefId) {
    let mut d = Design::new();
    let t8 = d.types.bits(8, false, true);
    // leaf
    let mut leaf = Definition::new("leaf", DefKind::Module);
    let port = |name: &str, dir| Var {
        name: Symbol::new(name),
        ty: t8,
        kind: VarKind::Port { dir },
        init: None,
        attrs: VarAttrs::default(),
        loc: SrcLoc::NONE,
    };
    let li = leaf.vars.push(port("i", PortDir::Input));
    let lo = leaf.vars.push(port("o", PortDir::Output));
    let mut b = BodyBuilder::new(&mut d.types);
    let r = b.read(Place::Var(li), t8);
    b.assign(Place::Var(lo), r);
    b.ret(None);
    let body = leaf.bodies.push(b.finish());
    leaf.procs.push(Process {
        kind: ProcKind::ContAssign,
        sens: Sensitivity::None,
        body,
        loc: SrcLoc::NONE,
    });
    if child_writes_input {
        let mut b = BodyBuilder::new(&mut d.types);
        let z = b.uint(8, 0);
        b.assign(Place::Var(li), z);
        b.ret(None);
        let body = leaf.bodies.push(b.finish());
        leaf.procs.push(Process {
            kind: ProcKind::ContAssign,
            sens: Sensitivity::None,
            body,
            loc: SrcLoc::NONE,
        });
    }
    let leaf_id = d.defs.push(leaf);
    // top
    let mut top = Definition::new("top", DefKind::Module);
    let plain = |name: &str| Var {
        name: Symbol::new(name),
        ty: t8,
        kind: VarKind::Variable {
            lifetime: Lifetime::Static,
        },
        init: None,
        attrs: VarAttrs::default(),
        loc: SrcLoc::NONE,
    };
    let x = top.vars.push(plain("x"));
    let y = top.vars.push(plain("y"));
    let mut b = BodyBuilder::new(&mut d.types);
    let r = b.read(Place::Var(x), t8);
    b.assign(Place::Hier(HierPath::child(0), li), r);
    b.ret(None);
    let c_in = top.bodies.push(b.finish());
    let mut b = BodyBuilder::new(&mut d.types);
    let r = b.read(Place::Hier(HierPath::child(0), lo), t8);
    b.assign(Place::Var(y), r);
    b.ret(None);
    let c_out = top.bodies.push(b.finish());
    let top_id = d.defs.push(top);
    let ti = d.insts.push(Instance {
        name: Symbol::new("top"),
        def: top_id,
        parent: None,
        children: vec![],
        ports: vec![],
        loc: SrcLoc::NONE,
    });
    let ci = d.insts.push(Instance {
        name: Symbol::new("u"),
        def: leaf_id,
        parent: Some(ti),
        children: vec![],
        ports: vec![
            PortBinding::Connect {
                port: li,
                conn: c_in,
            },
            PortBinding::Connect {
                port: lo,
                conn: c_out,
            },
        ],
        loc: SrcLoc::NONE,
    });
    d.insts[ti].children.push(ci);
    d.tops.push(ti);
    verify(&d).expect("verifies");
    (d, top_id, leaf_id)
}

#[test]
fn port_connections_are_units_of_the_parent() {
    let (d, top, leaf) = hier(false);
    let a = analyze_design(&d, AnalysisOptions::default());
    let t = &a.defs[top];
    assert_eq!(t.units.len(), 2);
    assert!(
        t.units
            .iter()
            .all(|u| matches!(u.origin, UnitOrigin::Conn { .. }))
    );
    assert!(
        t.units
            .iter()
            .all(|u| u.class == UnitClass::Comb || u.class.is_comb_like())
    );
    let writes: Vec<_> = t
        .units
        .iter()
        .flat_map(|u| names(t, &d, &u.writes))
        .map(|x| x.0)
        .collect();
    assert!(writes.iter().any(|w| w == "y"), "{writes:?}");
    assert!(writes.iter().any(|w| w.contains('i')), "{writes:?}");
    // x -> leaf.i -> (inside leaf) -> leaf.o -> y: the parent sees two independent units, no loop
    assert!(t.comb.cycles.is_empty());
    assert_eq!(a.defs[leaf].units.len(), 1);
    assert!(a.port_conflicts.is_empty());
}

#[test]
fn input_port_driven_inside_child_is_reported() {
    let (d, _top, leaf) = hier(true);
    let a = analyze_design(&d, AnalysisOptions::default());
    assert_eq!(a.port_conflicts.len(), 1);
    assert_eq!(a.port_conflicts[0].units.len(), 1);
    assert_eq!(a.defs[leaf].units.len(), 2);
}

// ---- arcs and activity -----------------------------------------------------------------------

#[test]
fn arc_cone_contains_exactly_the_feeding_comb_logic() {
    let mut m = module("t");
    let (clk, _) = m.var("clk", 1);
    let (a, ta) = m.var("a", 8);
    let (b, _) = m.var("b", 8);
    let (c, _) = m.var("c", 8);
    let (other, _) = m.var("other", 8);
    let (junk, _) = m.var("junk", 8);
    let (q, _) = m.var("q", 8);
    let p_ab = m.cont(|bb| {
        let r = rd(bb, a, ta);
        bb.assign(Place::Var(b), r);
    });
    let p_bc = m.cont(|bb| {
        let r = rd(bb, b, ta);
        bb.assign(Place::Var(c), r);
    });
    let p_junk = m.cont(|bb| {
        let r = rd(bb, other, ta);
        bb.assign(Place::Var(junk), r);
    });
    let ff = m.ff(&[(Edge::Pos, clk)], |bb| {
        let r = rd(bb, c, ta);
        bb.nba(Place::Var(q), r);
    });
    let (d, def) = m.finish();
    let da = analyze(&d, def);
    assert_eq!(da.arcs.arcs.len(), 1);
    let arc = da.arcs.of(unit(&da, ff)).unwrap();
    let mut want = vec![unit(&da, p_ab), unit(&da, p_bc)];
    want.sort();
    assert_eq!(arc.cone, want);
    assert_eq!(arc.fanin, vec![unit(&da, p_bc)]);
    assert!(!arc.cone.contains(&unit(&da, p_junk)));
    assert_eq!(names(&da, &d, &arc.state), vec![n("q", 0, 8)]);
    // leaves: the primary input `a` (clk is a trigger, not data)
    let leaves = names(&da, &d, &arc.leaves);
    assert!(leaves.contains(&n("a", 0, 8)), "{leaves:?}");
    assert!(!leaves.contains(&n("b", 0, 8)) && !leaves.contains(&n("c", 0, 8)));
}

#[test]
fn activity_partitions_are_acyclic_and_complete() {
    let mut m = module("t");
    let (clk, _) = m.var("clk", 1);
    let mut ty = None;
    let mut ps = Vec::new();
    // two independent chains of 20, fan-in node joining them, and a register
    let mut all: Vec<Vec<VarId>> = Vec::new();
    for k in 0..2 {
        let mut vs = Vec::new();
        for i in 0..21 {
            let (v, t) = m.var(&format!("c{k}_{i}"), 8);
            vs.push(v);
            ty = Some(t);
        }
        ps.extend(chain(&mut m, &vs, ty.unwrap()));
        all.push(vs);
    }
    let (j, _) = m.var("join", 8);
    let (q, _) = m.var("q", 8);
    let (l0, l1) = (*all[0].last().unwrap(), *all[1].last().unwrap());
    ps.push(m.cont(|bb| {
        let x = rd(bb, l0, ty.unwrap());
        let y = rd(bb, l1, ty.unwrap());
        let s = bb.bin(BinOp::Add, x, y);
        bb.assign(Place::Var(j), s);
    }));
    let ff = m.ff(&[(Edge::Pos, clk)], |bb| {
        let r = rd(bb, j, ty.unwrap());
        bb.nba(Place::Var(q), r);
    });
    let (d, def) = m.finish();
    let opts = AnalysisOptions {
        activity: activity::ActivityOptions {
            max_cost: 1 << 20,
            min_cost: 0,
        },
        ..Default::default()
    };
    let a = analyze_design(&d, opts);
    let da = &a.defs[def];
    let plan = &da.activity;
    assert!(!plan.fell_back);
    for p in &ps {
        assert!(plan.unit_part.contains_key(&unit(da, *p)));
    }
    // predecessors always precede (acyclic + topological numbering)
    for (i, p) in plan.partitions.iter().enumerate() {
        for &q in &p.preds {
            assert!(q < i, "partition {i} depends on later {q}");
        }
    }
    // the clocked unit is in its own clocked partition
    let cp = plan.unit_part[&unit(da, ff)];
    assert!(matches!(
        plan.partitions[cp].kind,
        activity::PartKind::Clocked(_)
    ));
    // with an unlimited cap, each chain collapses (single-parent) so far fewer partitions than units
    let comb_parts = plan
        .partitions
        .iter()
        .filter(|p| p.kind == activity::PartKind::Comb)
        .count();
    assert!(comb_parts <= 3, "{comb_parts}");
    // with a tiny cap every unit stays alone
    let tiny = analyze_design(
        &d,
        AnalysisOptions {
            activity: activity::ActivityOptions {
                max_cost: 1,
                min_cost: 0,
            },
            ..Default::default()
        },
    );
    let n_comb = tiny.defs[def]
        .activity
        .partitions
        .iter()
        .filter(|p| p.kind == activity::PartKind::Comb)
        .count();
    assert_eq!(n_comb, ps.len());
}

#[test]
fn parallel_and_serial_agree() {
    let mut m = module("t");
    let (clk, _) = m.var("clk", 1);
    let mut vs = Vec::new();
    let mut ty = None;
    for i in 0..400 {
        let (v, t) = m.var(&format!("v{i}"), 8);
        vs.push(v);
        ty = Some(t);
    }
    chain(&mut m, &vs, ty.unwrap());
    for w in vs.windows(2).take(300) {
        let (s, t) = (w[0], w[1]);
        m.ff(&[(Edge::Pos, clk)], |bb| {
            let r = rd(bb, s, ty.unwrap());
            bb.nba(Place::Var(t), r);
        });
    }
    let (d, def) = m.finish();
    let p = analyze_design(&d, AnalysisOptions::default());
    let s = analyze_design(
        &d,
        AnalysisOptions {
            parallel: false,
            ..Default::default()
        },
    );
    let (p, s) = (&p.defs[def], &s.defs[def]);
    assert_eq!(p.units.len(), s.units.len());
    for (a, b) in p.units.iter().zip(s.units.iter()) {
        assert_eq!(a.reads, b.reads);
        assert_eq!(a.writes, b.writes);
    }
    assert_eq!(p.comb.topo, s.comb.topo);
    assert_eq!(p.arcs.arcs.len(), s.arcs.arcs.len());
    for (a, b) in p.arcs.arcs.iter().zip(s.arcs.arcs.iter()) {
        assert_eq!(a.cone, b.cone);
    }
}

#[test]
fn lean_analysis_skips_arcs_and_changes_nothing_else() {
    let mut m = module("t");
    let (clk, _) = m.var("clk", 1);
    let mut vs = Vec::new();
    let mut ty = None;
    for i in 0..100 {
        let (v, t) = m.var(&format!("v{i}"), 8);
        vs.push(v);
        ty = Some(t);
    }
    chain(&mut m, &vs, ty.unwrap());
    for w in vs.windows(2).take(60) {
        let (s, t) = (w[0], w[1]);
        m.ff(&[(Edge::Pos, clk)], |bb| {
            let r = rd(bb, s, ty.unwrap());
            bb.nba(Place::Var(t), r);
        });
    }
    let (d, def) = m.finish();
    let full = analyze_design(&d, AnalysisOptions::default());
    let lean = analyze_design(
        &d,
        AnalysisOptions {
            arcs: false,
            ..Default::default()
        },
    );
    let (f, l) = (&full.defs[def], &lean.defs[def]);
    assert!(!f.arcs.arcs.is_empty());
    assert!(l.arcs.arcs.is_empty());
    assert_eq!(f.units.len(), l.units.len());
    assert_eq!(f.comb.topo, l.comb.topo);
    assert_eq!(f.activity.partitions.len(), l.activity.partitions.len());
    // the generators' options leave the arcs out unless CARC_ARCS is set
    if std::env::var_os("CARC_ARCS").is_none() {
        assert!(!AnalysisOptions::lean().arcs);
    }
}

#[test]
fn alias_port_reads_are_path_keyed_per_definition() {
    let mut d = Design::new();
    let t8 = d.types.bits(8, false, true);
    let mk = |name: &str, kind| Var {
        name: Symbol::new(name),
        ty: t8,
        kind,
        init: None,
        attrs: VarAttrs::default(),
        loc: SrcLoc::NONE,
    };
    let mut leaf = Definition::new("leaf", DefKind::Module);
    let lp = leaf.vars.push(mk(
        "p",
        VarKind::Port {
            dir: PortDir::Inout,
        },
    ));
    let leaf_id = d.defs.push(leaf);
    let mut top = Definition::new("top", DefKind::Module);
    let st = VarKind::Variable {
        lifetime: Lifetime::Static,
    };
    let v = top.vars.push(mk("v", st.clone()));
    let y = top.vars.push(mk("y", st));
    let mut b = BodyBuilder::new(&mut d.types);
    let r = b.read(Place::Hier(HierPath::child(0), lp), t8);
    b.assign(Place::Var(y), r);
    b.ret(None);
    let body = top.bodies.push(b.finish());
    let proc_ = top.procs.push(Process {
        kind: ProcKind::ContAssign,
        sens: Sensitivity::None,
        body,
        loc: SrcLoc::NONE,
    });
    let top_id = d.defs.push(top);
    let ti = d.insts.push(Instance {
        name: Symbol::new("top"),
        def: top_id,
        parent: None,
        children: vec![],
        ports: vec![],
        loc: SrcLoc::NONE,
    });
    let ci = d.insts.push(Instance {
        name: Symbol::new("u"),
        def: leaf_id,
        parent: Some(ti),
        children: vec![],
        ports: vec![PortBinding::Alias {
            port: lp,
            target: HierPlace {
                path: HierPath::here(),
                var: v,
                sel: None,
            },
        }],
        loc: SrcLoc::NONE,
    });
    d.insts[ti].children.push(ci);
    d.tops.push(ti);
    verify(&d).expect("verifies");
    let da = analyze(&d, top_id);
    let u = &da.units[unit(&da, proc_)];
    // A Definition's analysis names the child's port by path; the design view
    // (`carc_analyze::global`) maps it to the parent's storage per instance.
    assert_eq!(names(&da, &d, &u.reads), vec![n("u.p", 0, 8)]);
}

// ---- counted loops in the must-write analysis --------------------------------------------------

/// `for (iv = lo; iv <cmp> hi; iv += step) body(iv)`, `iv` a module variable of type `ti`.
fn counted_loop(
    bb: &mut BodyBuilder,
    iv: VarId,
    ti: TypeId,
    (lo, cmp, hi, step): (i64, BinOp, i64, i64),
    body: impl FnOnce(&mut BodyBuilder),
) {
    let k = bb.sint(32, lo);
    bb.assign(Place::Var(iv), k);
    let (head, bod, st, exit) = (
        bb.new_block(),
        bb.new_block(),
        bb.new_block(),
        bb.new_block(),
    );
    bb.jump(head);
    bb.switch_to(head);
    let cur = rd(bb, iv, ti);
    let lim = bb.sint(32, hi);
    let c = bb.bin(cmp, cur, lim);
    bb.branch(c, bod, exit);
    bb.switch_to(bod);
    body(bb);
    bb.jump(st);
    bb.switch_to(st);
    let cur = rd(bb, iv, ti);
    let one = bb.sint(32, step);
    let n = bb.bin(BinOp::Add, cur, one);
    bb.assign(Place::Var(iv), n);
    bb.jump(head);
    bb.switch_to(exit);
}

/// Module with `a[0:3]` (8-bit elements), an index `i`, a source `x` and a condition `c`.
fn loop_mod() -> (Mod, VarId, TypeId, VarId, TypeId, VarId, TypeId, VarId) {
    let mut m = module("t");
    let t8 = m.ty(8);
    let ta = m.d.types.unpacked(t8, Range { left: 0, right: 3 });
    let a = m.var_of("a", ta);
    let ti = m.d.types.bits(32, true, true);
    let i = m.var_of("i", ti);
    let (x, _) = m.var("x", 8);
    let (c, tc) = m.var("c", 1);
    (m, a, t8, i, ti, x, tc, c)
}

/// The bits the unit writes that it does not write on every path.
fn glitchy(da: &DefAnalysis, d: &Design, p: ProcId) -> Vec<(String, u64, u64)> {
    let u = &da.units[unit(da, p)];
    names(da, d, &u.writes.subtract(&u.must_writes))
}

#[test]
fn counted_loop_writes_every_element() {
    let (mut m, a, t8, i, ti, x, _, _) = loop_mod();
    let p = m.comb(|bb| {
        counted_loop(bb, i, ti, (0, BinOp::Lt, 4, 1), |bb| {
            let iv = rd(bb, i, ti);
            let v = rd(bb, x, t8);
            bb.assign(BodyBuilder::index(Place::Var(a), iv), v);
        });
    });
    let (d, def) = m.finish();
    let da = analyze(&d, def);
    assert_eq!(glitchy(&da, &d, p), vec![]);
}

/// A pure function (`f(x) = x ^ g`) called in the body of a counted loop does not change what the
/// loop writes: `a[i] = f(x)` still writes every element (OpenTitan: `region_match[i] = ...
/// mubi4_test_true_strict(...)`, `lc_tx_test_true_strict(lc_escalate_en[k])`).
#[test]
fn counted_loop_with_a_pure_call_writes_every_element() {
    let (mut m, a, t8, i, ti, x, _, _) = loop_mod();
    let (g, _) = m.var("g", 8);
    let f = with_funcs(&mut m, g, t8);
    let p = m.comb(|bb| {
        counted_loop(bb, i, ti, (0, BinOp::Lt, 4, 1), |bb| {
            let iv = rd(bb, i, ti);
            let v = rd(bb, x, t8);
            let r = call(bb, f, t8, vec![Arg::Val(v)]);
            bb.assign(BodyBuilder::index(Place::Var(a), iv), r);
        });
    });
    let (d, def) = m.finish();
    let da = analyze(&d, def);
    assert_eq!(glitchy(&da, &d, p), vec![]);
}

/// A call whose callee writes the loop counter (`f` here writes `i` through an output argument)
/// can change the trip count: the loop is not counted and the store stays a hazard.
#[test]
fn counted_loop_whose_call_takes_the_counter_by_reference_stays_a_hazard() {
    let (mut m, a, t8, i, ti, x, _, _) = loop_mod();
    // function h(output o); o = 1; endfunction
    let mut b = BodyBuilder::new(&mut m.d.types);
    let o = b.param("o", ti, ArgDir::Output);
    let one = b.sint(32, 1);
    b.assign(Place::Local(o), one);
    b.ret(None);
    let body = m.def.bodies.push(b.finish());
    let void = m.d.types.void();
    let h = m.def.funcs.push(Func {
        name: Symbol::new("h"),
        kind: FuncKind::Function,
        ret: void,
        lifetime: Lifetime::Static,
        body,
        loc: SrcLoc::NONE,
    });
    let p = m.comb(|bb| {
        counted_loop(bb, i, ti, (0, BinOp::Lt, 4, 1), |bb| {
            let iv = rd(bb, i, ti);
            let v = rd(bb, x, t8);
            bb.assign(BodyBuilder::index(Place::Var(a), iv), v);
            call(bb, h, void, vec![Arg::Place(Place::Var(i))]);
        });
    });
    let (d, def) = m.finish();
    let da = analyze(&d, def);
    assert_eq!(glitchy(&da, &d, p), vec![n("a", 0, 32)]);
}

#[test]
fn counted_loop_inclusive_bound_and_nested() {
    // for (i = 0; i <= 1; i++) for (j = 0; j < 2; j++) a[2*i + j] = x;
    let (mut m, a, t8, i, ti, x, _, _) = loop_mod();
    let j = m.var_of("j", ti);
    let p = m.comb(|bb| {
        counted_loop(bb, i, ti, (0, BinOp::Le, 1, 1), |bb| {
            counted_loop(bb, j, ti, (0, BinOp::Lt, 2, 1), |bb| {
                let iv = rd(bb, i, ti);
                let two = bb.sint(32, 2);
                let t = bb.bin(BinOp::Mul, iv, two);
                let jv = rd(bb, j, ti);
                let idx = bb.bin(BinOp::Add, t, jv);
                let v = rd(bb, x, t8);
                bb.assign(BodyBuilder::index(Place::Var(a), idx), v);
            });
        });
    });
    let (d, def) = m.finish();
    let da = analyze(&d, def);
    assert_eq!(glitchy(&da, &d, p), vec![]);
}

#[test]
fn counted_loop_that_misses_elements_stays_a_hazard() {
    // bound one short: a[3] is not written. With `CARC_LOOP_WRITES=1` (lane v8-cal3) the stores are
    // recorded per counter value, so a[3] is not a may-write either and nothing is conditionally
    // written; with the hull of the run-time index (the default) it is reported as a[3].
    let (mut m, a, t8, i, ti, x, _, _) = loop_mod();
    let p = m.comb(|bb| {
        counted_loop(bb, i, ti, (0, BinOp::Lt, 3, 1), |bb| {
            let iv = rd(bb, i, ti);
            let v = rd(bb, x, t8);
            bb.assign(BodyBuilder::index(Place::Var(a), iv), v);
        });
    });
    let (d, def) = m.finish();
    let da = analyze(&d, def);
    let want = if std::env::var_os("CARC_LOOP_WRITES").is_some() {
        vec![]
    } else {
        vec![n("a", 24, 32)]
    };
    assert_eq!(glitchy(&da, &d, p), want);
}

#[test]
fn loop_with_stride_two_or_conditional_store_stays_a_hazard() {
    let (mut m, a, t8, i, ti, x, tc, c) = loop_mod();
    let stride = m.comb(|bb| {
        counted_loop(bb, i, ti, (0, BinOp::Lt, 4, 2), |bb| {
            let iv = rd(bb, i, ti);
            let v = rd(bb, x, t8);
            bb.assign(BodyBuilder::index(Place::Var(a), iv), v);
        });
    });
    let (mut m2, a2, t82, i2, ti2, x2, tc2, c2) = (m, a, t8, i, ti, x, tc, c);
    let cond = m2.comb(|bb| {
        counted_loop(bb, i2, ti2, (0, BinOp::Lt, 4, 1), |bb| {
            let (yes, join) = (bb.new_block(), bb.new_block());
            let cv = rd(bb, c2, tc2);
            bb.branch(cv, yes, join);
            bb.switch_to(yes);
            let iv = rd(bb, i2, ti2);
            let v = rd(bb, x2, t82);
            bb.assign(BodyBuilder::index(Place::Var(a2), iv), v);
            bb.jump(join);
            bb.switch_to(join);
        });
    });
    let (d, def) = m2.finish();
    let da = analyze(&d, def);
    // stride 2 writes a[0] and a[2] only: a[1] and a[3] are never written when the stores are
    // recorded per counter value (`CARC_LOOP_WRITES=1`, lane v8-cal3); the hull of the run-time
    // index (the default) reports them
    let want = if std::env::var_os("CARC_LOOP_WRITES").is_some() {
        vec![]
    } else {
        vec![n("a", 8, 16), n("a", 24, 32)]
    };
    assert_eq!(glitchy(&da, &d, stride), want);
    assert_eq!(glitchy(&da, &d, cond), vec![n("a", 0, 32)]);
}

#[test]
fn counted_loop_temporaries_are_private() {
    // for (i = 0; i < 4; i++) begin t[i] = x; a[i] = t[i]; end
    // `t` is written before it is read in every iteration; `a` is only written.
    let mut m = module("t");
    let t8 = m.ty(8);
    let ta = m.d.types.unpacked(t8, Range { left: 0, right: 3 });
    let a = m.var_of("a", ta);
    let t = m.var_of("t", ta);
    let ti = m.d.types.bits(32, true, true);
    let i = m.var_of("i", ti);
    let (x, _) = m.var("x", 8);
    let p = m.comb(|bb| {
        counted_loop(bb, i, ti, (0, BinOp::Lt, 4, 1), |bb| {
            let iv = rd(bb, i, ti);
            let v = rd(bb, x, t8);
            bb.assign(BodyBuilder::index(Place::Var(t), iv), v);
            let iv = rd(bb, i, ti);
            let r = bb.read(BodyBuilder::index(Place::Var(t), iv), t8);
            let iv = rd(bb, i, ti);
            bb.assign(BodyBuilder::index(Place::Var(a), iv), r);
        });
    });
    let (d, def) = m.finish();
    let da = analyze(&d, def);
    let u = &da.units[unit(&da, p)];
    // the counter is a temporary as well
    assert_eq!(names(&da, &d, &u.temps), vec![n("t", 0, 32), n("i", 0, 32)]);
}

/// `region_end[i] = base + size; match[i] = f(x) & addr < region_end[i];` (flash_mp_data_region_sel):
/// a pure call in the counted loop must not stop the loop from being run through, or `t` looks
/// like a variable the unit reads before it writes.
#[test]
fn counted_loop_temporary_with_a_pure_call_is_private() {
    let mut m = module("t");
    let t8 = m.ty(8);
    let ta = m.d.types.unpacked(t8, Range { left: 0, right: 3 });
    let a = m.var_of("a", ta);
    let t = m.var_of("t", ta);
    let ti = m.d.types.bits(32, true, true);
    let i = m.var_of("i", ti);
    let (x, _) = m.var("x", 8);
    let (g, _) = m.var("g", 8);
    let f = with_funcs(&mut m, g, t8);
    let p = m.comb(|bb| {
        counted_loop(bb, i, ti, (0, BinOp::Lt, 4, 1), |bb| {
            let iv = rd(bb, i, ti);
            let v = rd(bb, x, t8);
            bb.assign(BodyBuilder::index(Place::Var(t), iv), v);
            let iv = rd(bb, i, ti);
            let r = bb.read(BodyBuilder::index(Place::Var(t), iv), t8);
            let c = call(bb, f, t8, vec![Arg::Val(r)]);
            let iv = rd(bb, i, ti);
            bb.assign(BodyBuilder::index(Place::Var(a), iv), c);
        });
    });
    let (d, def) = m.finish();
    let da = analyze(&d, def);
    let u = &da.units[unit(&da, p)];
    assert_eq!(names(&da, &d, &u.temps), vec![n("t", 0, 32), n("i", 0, 32)]);
}

/// The same loop, but the called function reads `t` itself (`g` is `t`'s storage): the callee sees
/// the variable, so it is not a private temporary.
#[test]
fn counted_loop_temporary_the_callee_reads_is_not_private() {
    let mut m = module("t");
    let t8 = m.ty(8);
    let ti = m.d.types.bits(32, true, true);
    let i = m.var_of("i", ti);
    let (t, _) = m.var("t", 8);
    let (x, _) = m.var("x", 8);
    let (y, _) = m.var("y", 8);
    let f = with_funcs(&mut m, t, t8);
    let p = m.comb(|bb| {
        counted_loop(bb, i, ti, (0, BinOp::Lt, 4, 1), |bb| {
            let v = rd(bb, x, t8);
            bb.assign(Place::Var(t), v);
            let r = rd(bb, t, t8);
            let c = call(bb, f, t8, vec![Arg::Val(r)]);
            bb.assign(Place::Var(y), c);
        });
    });
    let (d, def) = m.finish();
    let da = analyze(&d, def);
    let u = &da.units[unit(&da, p)];
    assert_eq!(names(&da, &d, &u.temps), vec![n("i", 0, 32)]);
}

/// Which part of `t` (8 bits) the unit reads: `field(cover)` is the shape of dm_csrs
/// `a_abstractcs = '0; a_abstractcs.datacount = d; err = a_abstractcs.cmderr != 0`. `cover` writes
/// `t` first (`0`: nothing, `1`: whole, `2`: only `t[4]`, `3`: whole but under a condition),
/// then the unit reads the field `t[5:4]` through `read t; extract t, 4, 2`.
fn field_read_unit(cover: u8) -> (Mod, ProcId, VarId) {
    let mut m = module("t");
    let (t, t8) = m.var("t", 8);
    let (y, _) = m.var("y", 2);
    let (dd, td) = m.var("d", 4);
    let (c, tc) = m.var("c", 1);
    let ty2 = m.ty(2);
    let p = m.comb(|bb| {
        match cover {
            1 => {
                let z = bb.uint(8, 0);
                bb.assign(Place::Var(t), z);
            }
            2 => {
                let k = bb.uint(32, 4);
                let dv = rd(bb, c, tc);
                bb.assign(BodyBuilder::slice(Place::Var(t), k, 1, SliceDir::Up), dv);
            }
            3 => {
                let (yes, join) = (bb.new_block(), bb.new_block());
                let cv = rd(bb, c, tc);
                bb.branch(cv, yes, join);
                bb.switch_to(yes);
                let z = bb.uint(8, 0);
                bb.assign(Place::Var(t), z);
                bb.jump(join);
                bb.switch_to(join);
            }
            _ => {}
        }
        // another field is set, then the one of interest is read, then it is set again
        let k = bb.uint(32, 0);
        let dv = rd(bb, dd, td);
        bb.assign(BodyBuilder::slice(Place::Var(t), k, 4, SliceDir::Up), dv);
        let whole = bb.read(Place::Var(t), t8);
        let lsb = bb.uint(32, 4);
        let f = bb.extract(whole, lsb, 2);
        let _ = ty2;
        bb.assign(Place::Var(y), f);
        let k = bb.uint(32, 4);
        let dv = rd(bb, dd, td);
        bb.assign(BodyBuilder::slice(Place::Var(t), k, 4, SliceDir::Up), dv);
    });
    (m, p, t)
}

/// `a_abstractcs = '0; a_abstractcs.datacount = d; err = a_abstractcs.cmderr`: the unit reads
/// only the field bits, all assigned first, so the struct is a temporary and the unit does not
/// read what it writes. Red before: the footprint recorded the read as the whole struct, of which
/// only the bits `used` were temporaries, so `reads - temps` still overlapped the writes.
#[test]
fn struct_assigned_whole_then_field_read_is_a_temporary() {
    let (m, p, _) = field_read_unit(1);
    let (d, def) = m.finish();
    let da = analyze(&d, def);
    let u = &da.units[unit(&da, p)];
    // the whole-struct write covers the field read (`Unit::covered`), with or without
    // `CARC_NARROW_READS`
    assert!(
        !u.reads.subtract(&u.covered).overlaps(&u.writes),
        "reads {:?} covered {:?}",
        names(&da, &d, &u.reads),
        names(&da, &d, &u.covered)
    );
}

/// Counter-examples: the field is read without any write before it, after a write of other bits
/// only, or after a write under a condition. The unit reads what it writes.
#[test]
fn field_read_not_covered_by_a_write_before_it_is_not_a_temporary() {
    for cover in [0u8, 2, 3] {
        let (m, p, _) = field_read_unit(cover);
        let (d, def) = m.finish();
        let da = analyze(&d, def);
        let u = &da.units[unit(&da, p)];
        assert!(
            u.reads.subtract(&u.temps).overlaps(&u.writes),
            "cover {cover}: reads {:?} temps {:?} writes {:?}",
            names(&da, &d, &u.reads),
            names(&da, &d, &u.temps),
            names(&da, &d, &u.writes)
        );
        assert!(
            !names(&da, &d, &u.temps).contains(&n("t", 4, 6)),
            "cover {cover}: the field is a temporary: {:?}",
            names(&da, &d, &u.temps)
        );
    }
}

/// `esc = sy; for (k = 0; k < 3; k++) begin if (c) esc[k] = x; y |= esc[k]; end` over a four-element
/// array (otp_ctrl `lc_escalate_en`): the footprint reads the hull of `esc` (the index is the
/// counter), the loop reads three elements, all assigned by the whole-array write before it. The
/// fourth element is written and never read: not a temporary (a signal), but covered, and the unit
/// does not read what it writes.
#[test]
fn counted_loop_reading_part_of_an_array_assigned_whole_is_covered() {
    for whole_first in [true, false] {
        let mut m = module("t");
        let t8 = m.ty(8);
        let ta = m.d.types.unpacked(t8, Range { left: 0, right: 3 });
        let esc = m.var_of("esc", ta);
        let sy = m.var_of("sy", ta);
        let ti = m.d.types.bits(32, true, true);
        let i = m.var_of("i", ti);
        let (x, _) = m.var("x", 8);
        let (y, _) = m.var("y", 8);
        let (c, tc) = m.var("c", 1);
        let p = m.comb(|bb| {
            if whole_first {
                let v = bb.read(Place::Var(sy), ta);
                bb.assign(Place::Var(esc), v);
            }
            counted_loop(bb, i, ti, (0, BinOp::Lt, 3, 1), |bb| {
                let (yes, join) = (bb.new_block(), bb.new_block());
                let cv = rd(bb, c, tc);
                bb.branch(cv, yes, join);
                bb.switch_to(yes);
                let iv = rd(bb, i, ti);
                let v = rd(bb, x, t8);
                bb.assign(BodyBuilder::index(Place::Var(esc), iv), v);
                bb.jump(join);
                bb.switch_to(join);
                let iv = rd(bb, i, ti);
                let r = bb.read(BodyBuilder::index(Place::Var(esc), iv), t8);
                bb.assign(Place::Var(y), r);
            });
        });
        let (d, def) = m.finish();
        let da = analyze(&d, def);
        let u = &da.units[unit(&da, p)];
        let selfread = u.reads.subtract(&u.covered).overlaps(&u.writes);
        if whole_first {
            assert_eq!(
                names(&da, &d, &u.temps),
                vec![n("esc", 0, 24), n("i", 0, 32)]
            );
            assert!(
                !selfread,
                "reads {:?} covered {:?}",
                names(&da, &d, &u.reads),
                names(&da, &d, &u.covered)
            );
        } else {
            // without the whole-array write the loop reads elements it only wrote under a condition
            assert!(selfread, "covered {:?}", names(&da, &d, &u.covered));
        }
    }
}

#[test]
fn counted_loop_reading_before_writing_is_not_private() {
    // for (i = 0; i < 4; i++) begin a[i] = t[i]; t[i] = x; end : the read sees the last activation
    let mut m = module("t");
    let t8 = m.ty(8);
    let ta = m.d.types.unpacked(t8, Range { left: 0, right: 3 });
    let a = m.var_of("a", ta);
    let t = m.var_of("t", ta);
    let ti = m.d.types.bits(32, true, true);
    let i = m.var_of("i", ti);
    let (x, _) = m.var("x", 8);
    let p = m.comb(|bb| {
        counted_loop(bb, i, ti, (0, BinOp::Lt, 4, 1), |bb| {
            let iv = rd(bb, i, ti);
            let r = bb.read(BodyBuilder::index(Place::Var(t), iv), t8);
            let iv = rd(bb, i, ti);
            bb.assign(BodyBuilder::index(Place::Var(a), iv), r);
            let iv = rd(bb, i, ti);
            let v = rd(bb, x, t8);
            bb.assign(BodyBuilder::index(Place::Var(t), iv), v);
        });
    });
    let (d, def) = m.finish();
    let da = analyze(&d, def);
    let u = &da.units[unit(&da, p)];
    assert_eq!(names(&da, &d, &u.temps), vec![n("i", 0, 32)]);
}

#[test]
fn dynamic_index_store_over_bits_already_assigned_keeps_a_temporary() {
    // t = q; t[k] = b; y = t : `t` is assigned whole before the store at an unknown index and
    // before the read, so no activation sees a stale value of it (keymgr_ctrl's
    // `key_state_d = key_state_q; key_state_d[cdi_sel_o] = ...`)
    let mut m = module("t");
    let (t, t8) = m.var("t", 8);
    let (q, _) = m.var("q", 8);
    let (y, _) = m.var("y", 8);
    let (bit, tb) = m.var("b", 1);
    let ti = m.d.types.bits(32, true, true);
    let k = m.var_of("k", ti);
    let p = m.comb(|bb| {
        let qv = rd(bb, q, t8);
        bb.assign(Place::Var(t), qv);
        let kv = rd(bb, k, ti);
        let bv = rd(bb, bit, tb);
        bb.assign(BodyBuilder::index(Place::Var(t), kv), bv);
        let tv = rd(bb, t, t8);
        bb.assign(Place::Var(y), tv);
    });
    let (d, def) = m.finish();
    let da = analyze(&d, def);
    let u = &da.units[unit(&da, p)];
    assert_eq!(names(&da, &d, &u.temps), vec![n("t", 0, 8)]);
}

#[test]
fn dynamic_index_store_over_bits_not_assigned_is_not_a_temporary_beyond_the_assigned_ones() {
    // t[0] = b; t[k] = b; y = t : the store at an unknown index may leave t[7:1] from the
    // previous activation (only t[0], assigned and read back, is private)
    let mut m = module("t");
    let (t, t8) = m.var("t", 8);
    let (y, _) = m.var("y", 8);
    let (bit, tb) = m.var("b", 1);
    let ti = m.d.types.bits(32, true, true);
    let k = m.var_of("k", ti);
    let p = m.comb(|bb| {
        let zero = bb.sint(32, 0);
        let bv = rd(bb, bit, tb);
        bb.assign(BodyBuilder::index(Place::Var(t), zero), bv);
        let kv = rd(bb, k, ti);
        let bv = rd(bb, bit, tb);
        bb.assign(BodyBuilder::index(Place::Var(t), kv), bv);
        let tv = rd(bb, t, t8);
        bb.assign(Place::Var(y), tv);
    });
    let (d, def) = m.finish();
    let da = analyze(&d, def);
    let u = &da.units[unit(&da, p)];
    assert_eq!(names(&da, &d, &u.temps), vec![n("t", 0, 1)]);
}

#[test]
fn store_depends_only_on_the_conditions_that_decide_it() {
    // y = a;  if (c) z = b;   => y does not depend on c, z does
    let mut m = module("t");
    let (a, ta) = m.var("a", 4);
    let (b, _) = m.var("b", 4);
    let (c, tc) = m.var("c", 1);
    let (y, _) = m.var("y", 4);
    let (z, _) = m.var("z", 4);
    let p = m.comb(|bb| {
        let av = rd(bb, a, ta);
        bb.assign(Place::Var(y), av);
        let (yes, join) = (bb.new_block(), bb.new_block());
        let cv = rd(bb, c, tc);
        bb.branch(cv, yes, join);
        bb.switch_to(yes);
        let bv = rd(bb, b, ta);
        bb.assign(Place::Var(z), bv);
        bb.jump(join);
        bb.switch_to(join);
    });
    let (d, def) = m.finish();
    let da = analyze(&d, def);
    let u = &da.units[unit(&da, p)];
    let deps = u.write_deps.as_ref().expect("deps");
    let of = |name: &str| {
        deps.iter()
            .find(|w| names(&da, &d, &w.writes).iter().any(|x| x.0 == name))
            .map(|w| names(&da, &d, &w.reads))
            .expect("store")
    };
    assert_eq!(of("y"), vec![n("a", 0, 4)]);
    assert_eq!(of("z"), vec![n("b", 0, 4), n("c", 0, 1)]);
}

#[test]
fn concat_store_is_split_by_bit_range() {
    // v[3:0] = {a[1:0], b[1:0]} : v[3:2] depends on a only, v[1:0] on b only
    let mut m = module("t");
    let (a, _) = m.var("a", 2);
    let (b, tb) = m.var("b", 2);
    let (v, _) = m.var("v", 4);
    let t2 = tb;
    let p = m.comb(|bb| {
        let av = bb.read(Place::Var(a), t2);
        let bv = bb.read(Place::Var(b), t2);
        let cat = bb.concat(&[av, bv]);
        bb.assign(Place::Var(v), cat);
    });
    let (d, def) = m.finish();
    let da = analyze(&d, def);
    let u = &da.units[unit(&da, p)];
    let deps = u.write_deps.as_ref().expect("deps");
    let got: Vec<_> = deps
        .iter()
        .map(|w| (names(&da, &d, &w.writes), names(&da, &d, &w.reads)))
        .collect();
    assert_eq!(got.len(), 2, "{got:?}");
    assert!(
        got.contains(&(vec![n("v", 0, 2)], vec![n("b", 0, 2)])),
        "{got:?}"
    );
    assert!(
        got.contains(&(vec![n("v", 2, 4)], vec![n("a", 0, 2)])),
        "{got:?}"
    );
}
