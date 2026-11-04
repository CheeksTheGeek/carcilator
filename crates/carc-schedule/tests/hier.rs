// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Hierarchical designs: the schedule must be static across instances (shape) and, whatever it
//! decides, the scheduled interpreter must agree with the default one (equivalence).
mod common;
use carc_analyze::{Analysis, UnitId, UnitOrigin};
use carc_ir::*;
use carc_schedule::{CombStep, DynReason, Placement, Schedule};
use common::hier::*;
use common::*;

/// Unit of process `n` of `hdef`.
fn pu(a: &Analysis, b: &HBuilt, hdef: usize, n: usize) -> UnitId {
    a.defs[b.defs[hdef]]
        .unit_of_proc(b.procs[hdef][n])
        .expect("unit of proc")
}

/// Unit of the connection of port `port` of child `kid` of Definition `hdef`.
fn cu(a: &Analysis, b: &HBuilt, hdef: usize, kid: usize, port: usize) -> UnitId {
    let inst = b.inst_of(hdef, 0);
    let child = b.d.insts[inst].children[kid];
    let conn = b.d.insts[child]
        .ports
        .iter()
        .find_map(|p| match p {
            PortBinding::Connect { port: q, conn } if q.index() == port => Some(*conn),
            _ => None,
        })
        .expect("connected port");
    a.defs[b.defs[hdef]]
        .units
        .iter_enumerated()
        .find(|(_, u)| matches!(u.origin, UnitOrigin::Conn { body, .. } if body == conn))
        .map(|(i, _)| i)
        .expect("conn unit")
}

fn placement(s: &Schedule, _b: &HBuilt, inst: InstId, u: UnitId) -> Placement {
    s.placement(inst, u).clone()
}

fn rank(s: &Schedule, inst: InstId, u: UnitId) -> u32 {
    s.comb_rank(inst, u)
}

/// Every unit that is dynamic, with its reasons.
fn dynamic_units(s: &Schedule) -> Vec<String> {
    s.dynamic
        .iter()
        .map(|d| format!("{:?}.{:?}: {:?}", d.inst, d.unit, d.reasons))
        .collect()
}

/// Only the testbench (timed, suspending) may be dynamic.
fn only_stimulus_dynamic(s: &Schedule) {
    for d in &s.dynamic {
        assert!(
            d.reasons
                .iter()
                .all(|r| matches!(r, DynReason::Timed | DynReason::Suspends)),
            "dynamic: {:?}",
            dynamic_units(s)
        );
    }
}

fn child_inc() -> HDef {
    // child: o = i + 1
    let mut s = Spec::new();
    let i = s.input("i");
    let o = s.net("o");
    s.proc_(P::Cont(o, inc(v(i))));
    HDef::new("inc1", s)
}

#[test]
fn comb_path_through_a_child_is_static_and_ordered() {
    let mut s = Spec::new();
    let x = s.var("x");
    let y = s.net("y");
    let z = s.net("z");
    // declared consumer first
    let pz = s.proc_(P::Cont(z, inc(v(y))));
    s.watch_all();
    s.stim = vec![
        S::At(1),
        S::Set(x, 5),
        S::At(2),
        S::Show("a"),
        S::Set(x, 9),
        S::At(3),
        S::Show("b"),
        S::Finish,
    ];
    let mut top = HDef::new("top", s);
    top.kid(1, "c", vec![Conn::In(0, v(x)), Conn::Out(1, y)]);
    let b = build_h(&[top, child_inc()], 0);
    let (s, out) = same_h("comb_path", &b);
    assert!(out.out.contains("a x=5 y=6 z=7"), "{}", out.out);
    let a = analysis(&b.d);
    let (top_i, c_i) = (b.inst_of(0, 0), b.inst_of(1, 0));
    let conn_in = cu(&a, &b, 0, 0, 0);
    let conn_out = cu(&a, &b, 0, 0, 1);
    let child = pu(&a, &b, 1, 0);
    let zu = pu(&a, &b, 0, pz);
    only_stimulus_dynamic(&s);
    for (i, u) in [
        (top_i, conn_in),
        (c_i, child),
        (top_i, conn_out),
        (top_i, zu),
    ] {
        assert!(
            matches!(placement(&s, &b, i, u), Placement::Comb | Placement::Ico),
            "{:?}",
            dynamic_units(&s)
        );
    }
    let (r0, r1, r2, r3) = (
        rank(&s, top_i, conn_in),
        rank(&s, c_i, child),
        rank(&s, top_i, conn_out),
        rank(&s, top_i, zu),
    );
    assert!(r0 < r1 && r1 < r2 && r2 < r3, "{r0} {r1} {r2} {r3}");
}

#[test]
fn loop_that_exists_only_across_instances_is_a_settle_loop() {
    // top: b = c.o ; c.i = b | s ; child: o = i & 6   (b -> c.i -> c.o -> b)
    let mut sp = Spec::new();
    let sv = sp.var("s");
    let bn = sp.net("b");
    sp.watch_all();
    sp.stim = vec![
        S::At(1),
        S::Set(sv, 3),
        S::At(2),
        S::Show("a"),
        S::Set(sv, 12),
        S::At(3),
        S::Show("b"),
        S::Finish,
    ];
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
    let (s, _) = same_h("cross_loop", &b);
    let a = analysis(&b.d);
    // no loop is visible inside either Definition
    assert!(a.defs[b.defs[0]].comb.cycles.is_empty());
    only_stimulus_dynamic(&s);
    let steps: Vec<&CombStep> = s.ico.iter().chain(s.comb.iter()).collect();
    let l = steps
        .iter()
        .find_map(|st| match st {
            CombStep::Loop { units: us, .. } => Some(us),
            _ => None,
        })
        .unwrap_or_else(|| panic!("no settle loop: {steps:?}"));
    let insts: std::collections::HashSet<_> = l.iter().map(|r| r.inst).collect();
    assert_eq!(l.len(), 3, "{l:?}");
    assert_eq!(insts.len(), 2, "members of both instances: {l:?}");
}

#[test]
fn two_instances_of_one_definition_get_their_own_order() {
    // c0.i = x ; c1.i = c0.o ; y = c1.o : the single child unit has two places in the order
    let mut sp = Spec::new();
    let x = sp.var("x");
    let m = sp.net("m");
    let y = sp.net("y");
    sp.watch_all();
    sp.stim = vec![
        S::At(1),
        S::Set(x, 5),
        S::At(2),
        S::Show("a"),
        S::Set(x, 40),
        S::At(3),
        S::Show("b"),
        S::Finish,
    ];
    let mut top = HDef::new("top", sp);
    let c0 = top.kid(1, "c0", vec![Conn::In(0, v(x)), Conn::Out(1, m)]);
    top.kid(1, "c1", vec![Conn::In(0, E::H(c0, 1)), Conn::Out(1, y)]);
    let b = build_h(&[top, child_inc()], 0);
    let (s, out) = same_h("two_inst", &b);
    assert!(out.out.contains("a x=5 m=6 y=7"), "{}", out.out);
    let a = analysis(&b.d);
    only_stimulus_dynamic(&s);
    let child = pu(&a, &b, 1, 0);
    let (i0, i1) = (b.inst_of(1, 0), b.inst_of(1, 1));
    let (r0, r1) = (rank(&s, i0, child), rank(&s, i1, child));
    assert!(r0 < r1, "first instance must run first: {r0} {r1}");
}

#[test]
fn child_driving_a_parent_net_from_clocked_logic() {
    // child: always @(posedge clk) cnt <= cnt + 1 ; o = cnt   top: q = c.o + 1 (comb)
    let mut cs = Spec::new();
    let clk = cs.input("clk");
    let cnt = cs.var("cnt");
    let o = cs.net("o");
    cs.proc_(P::Ff(
        vec![(Edge::Pos, clk)],
        vec![St::Nba(cnt, inc(v(cnt)))],
    ));
    cs.proc_(P::Cont(o, v(cnt)));
    let mut sp = Spec::new();
    let tclk = sp.var("clk");
    let y = sp.net("y");
    let q = sp.net("q");
    sp.proc_(P::Cont(q, inc(v(y))));
    sp.proc_(P::ClockGen(tclk, 5));
    sp.watch_all();
    sp.stim = vec![S::At(33), S::Show("a"), S::At(52), S::Show("b"), S::Finish];
    let mut top = HDef::new("top", sp);
    top.kid(1, "c", vec![Conn::In(0, v(tclk)), Conn::Out(2, y)]);
    let b = build_h(&[top, HDef::new("ctr", cs)], 0);
    let (s, out) = same_h("child_drives", &b);
    assert!(out.out.contains("a "), "{}", out.out);
    let a = analysis(&b.d);
    let ff = pu(&a, &b, 1, 0);
    assert!(
        matches!(
            placement(&s, &b, b.inst_of(1, 0), ff),
            Placement::Clocked(_)
        ),
        "{:?}",
        dynamic_units(&s)
    );
    let _ = pu;
}

#[test]
fn hierarchical_references_are_static() {
    // top reads c.v (written by c's clocked logic) in a continuous assignment and writes c.w from
    // an always_comb; the child reads w
    let mut cs = Spec::new();
    let clk = cs.input("clk");
    let vv = cs.var("v");
    let w = cs.var("w");
    let r = cs.net("r");
    cs.proc_(P::Ff(vec![(Edge::Pos, clk)], vec![St::Nba(vv, inc(v(w)))]));
    cs.proc_(P::Cont(r, inc(v(w))));
    let mut sp = Spec::new();
    let tclk = sp.var("clk");
    let sv = sp.var("s");
    let z = sp.net("z");
    sp.proc_(P::Cont(z, inc(E::H(0, 1))));
    sp.proc_(P::Comb(vec![St::HBlk(0, 2, inc(v(sv)))]));
    sp.proc_(P::ClockGen(tclk, 5));
    sp.watch_all();
    sp.stim = vec![
        S::At(2),
        S::Set(sv, 4),
        S::At(33),
        S::Show("a"),
        S::At(52),
        S::Show("b"),
        S::Finish,
    ];
    let mut top = HDef::new("top", sp);
    top.kid(1, "c", vec![Conn::In(0, v(tclk))]);
    let b = build_h(&[top, HDef::new("child", cs)], 0);
    let (s, _) = same_h("hier_refs", &b);
    let a = analysis(&b.d);
    let zc = pu(&a, &b, 0, 0);
    let wr = pu(&a, &b, 0, 1);
    for u in [zc, wr] {
        assert!(
            matches!(
                placement(&s, &b, b.inst_of(0, 0), u),
                Placement::Comb | Placement::Ico
            ),
            "{:?}",
            dynamic_units(&s)
        );
    }
}

#[test]
fn program_units_stay_dynamic_at_any_depth() {
    // a top-level program reading a child through a connection: Reactive region, never static
    let mut sp = Spec::new();
    let x = sp.var("x");
    let y = sp.net("y");
    sp.watch_all();
    sp.stim = vec![S::At(1), S::Set(x, 5), S::At(2), S::Show("a"), S::Finish];
    let mut top = HDef::new("top", sp);
    top.kid(1, "c", vec![Conn::In(0, v(x)), Conn::Out(1, y)]);
    let mut b = build_h(&[top, child_inc()], 0);
    b.d.defs[b.defs[0]].kind = DefKind::Program;
    let (_, s) = sched_of(&b.d);
    let top_i = b.inst_of(0, 0);
    let a = analysis(&b.d);
    let conn_out = cu(&a, &b, 0, 0, 1);
    assert_eq!(placement(&s, &b, top_i, conn_out), Placement::Dynamic);
    assert!(
        s.reasons(top_i, conn_out)
            .is_some_and(|r| r.contains(&DynReason::Program))
    );
}

#[test]
fn opposite_edges_of_a_clock_passed_through_a_port_do_not_race() {
    // child: input clk (a copy of the parent's clock, not an alias); `always_ff @(posedge clk)
    // t = t + 1` (a blocking write). top: `always_ff @(negedge clk) r <= c.t`. The two clocks are
    // different cells joined by a plain copy, so they have the same edges: the posedge writer and
    // the negedge reader never run in one time step (LRM 4.4, 9.4.2), whatever the order.
    let mut cs = Spec::new();
    let clk = cs.input_bit("clk");
    let t = cs.var("t");
    cs.proc_(P::Ff(vec![(Edge::Pos, clk)], vec![St::Blk(t, inc(v(t)))]));
    let mut sp = Spec::new();
    let tclk = sp.bit("clk");
    let r = sp.var("r");
    sp.proc_(P::Ff(vec![(Edge::Neg, tclk)], vec![St::Nba(r, E::H(0, 1))]));
    sp.proc_(P::ClockGen(tclk, 5));
    sp.watch_all();
    sp.stim = vec![S::At(33), S::Show("a"), S::At(52), S::Show("b"), S::Finish];
    let mut top = HDef::new("top", sp);
    top.kid(1, "c", vec![Conn::In(0, v(tclk))]);
    let b = build_h(&[top, HDef::new("ctr", cs)], 0);
    let (s, _) = same_h("opposite_alias", &b);
    let a = analysis(&b.d);
    let writer = pu(&a, &b, 1, 0);
    let reader = pu(&a, &b, 0, 0);
    for (inst, u) in [(b.inst_of(1, 0), writer), (b.inst_of(0, 0), reader)] {
        assert!(
            matches!(placement(&s, &b, inst, u), Placement::Clocked(_)),
            "{:?}",
            dynamic_units(&s)
        );
    }
}

#[test]
fn same_edge_of_a_clock_passed_through_a_port_still_races() {
    // the same design, but both bodies wait on the rising edge: the read sees an order-dependent value
    let mut cs = Spec::new();
    let clk = cs.input_bit("clk");
    let t = cs.var("t");
    cs.proc_(P::Ff(vec![(Edge::Pos, clk)], vec![St::Blk(t, inc(v(t)))]));
    let mut sp = Spec::new();
    let tclk = sp.bit("clk");
    let r = sp.var("r");
    sp.proc_(P::Ff(vec![(Edge::Pos, tclk)], vec![St::Nba(r, E::H(0, 1))]));
    sp.proc_(P::ClockGen(tclk, 5));
    sp.watch_all();
    sp.stim = vec![S::At(33), S::Show("a"), S::Finish];
    let mut top = HDef::new("top", sp);
    top.kid(1, "c", vec![Conn::In(0, v(tclk))]);
    let b = build_h(&[top, HDef::new("ctr", cs)], 0);
    let (s, _) = same_h("same_edge_alias", &b);
    let a = analysis(&b.d);
    let reader = pu(&a, &b, 0, 0);
    assert!(
        s.dynamic
            .iter()
            .any(|d| d.reasons.contains(&DynReason::BlockingRace)),
        "{:?} {:?}",
        dynamic_units(&s),
        reader
    );
}
