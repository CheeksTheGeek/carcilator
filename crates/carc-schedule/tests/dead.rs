// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Dead-logic elimination by observer reachability (`carc_schedule::dead`, docs/skipping.md).
mod common;
use carc_ir::{Edge, InstId};
use carc_schedule::dead::prune_dead;
use carc_schedule::{SchedOptions, UnitRef, schedule};
use common::*;

struct D {
    b: Built,
    a: carc_analyze::Analysis,
    s: carc_schedule::Schedule,
}

impl D {
    fn new(spec: &Spec) -> D {
        let b = build(spec);
        let (a, s) = sched_of(&b.d);
        D { b, a, s }
    }
    fn r(&self, n: usize) -> UnitRef {
        UnitRef {
            inst: InstId::new(0),
            unit: unit_of(&self.a, &self.b, n),
        }
    }
    fn prune(&mut self, observe_all: bool) -> carc_schedule::dead::DeadReport {
        prune_dead(&mut self.s, &self.b.d, &self.a, observe_all)
    }
    fn dead(&self, n: usize) -> bool {
        self.s.dead.contains(&self.r(n))
    }
    fn in_comb(&self, n: usize) -> bool {
        let u = self.r(n);
        self.s
            .ico
            .iter()
            .chain(self.s.comb.iter())
            .any(|st| st.units().contains(&u))
    }
}

use carc_ir::Idx;

#[test]
fn unread_chain_is_dead_and_observed_logic_stays() {
    let mut s = Spec::new();
    let a = s.input("a");
    let o = s.output("o");
    let b = s.net("b");
    let c = s.net("c");
    let y = s.net("y");
    let p_o = s.proc_(P::Cont(o, inc(v(a))));
    let p_b = s.proc_(P::Cont(b, inc(v(a))));
    let p_c = s.proc_(P::Cont(c, inc(v(b)))); // nothing reads c: c and then b are dead
    let p_y = s.proc_(P::Cont(y, inc(v(a))));
    let p_show = s.proc_(P::Initial(vec![St::Show("y", vec![y])]));
    let mut d = D::new(&s);
    let rep = d.prune(false);
    assert_eq!(rep.skipped, None);
    assert!(d.dead(p_b) && d.dead(p_c), "unread chain: {rep:?}");
    assert!(!d.dead(p_o), "an output port is an observer");
    assert!(!d.dead(p_y), "read by an initial block");
    assert!(d.in_comb(p_o) && d.in_comb(p_y));
    assert!(
        !d.in_comb(p_b) && !d.in_comb(p_c),
        "removed from the comb schedule"
    );
    assert_eq!(rep.dead_units, 2);
    let _ = p_show;
}

#[test]
fn a_clocked_reader_keeps_its_cone_alive() {
    let mut s = Spec::new();
    let clk = s.input("clk");
    let a = s.input("a");
    let q = s.var("q");
    let n1 = s.net("n1");
    let n2 = s.net("n2");
    let dead = s.net("dead");
    let p1 = s.proc_(P::Cont(n1, inc(v(a))));
    let p2 = s.proc_(P::Cont(n2, inc(v(n1))));
    let pd = s.proc_(P::Cont(dead, inc(v(n1))));
    let _ff = s.proc_(P::Ff(vec![(Edge::Pos, clk)], vec![St::Nba(q, v(n2))]));
    let mut d = D::new(&s);
    d.prune(false);
    assert!(!d.dead(p1) && !d.dead(p2), "feed a flop");
    assert!(d.dead(pd), "branch nothing reads");
}

#[test]
fn observe_all_removes_nothing() {
    let mut s = Spec::new();
    let a = s.input("a");
    let b = s.net("b");
    let _p = s.proc_(P::Cont(b, inc(v(a))));
    let mut d = D::new(&s);
    let rep = d.prune(true);
    assert!(rep.skipped.is_some());
    assert!(d.s.dead.is_empty() && d.in_comb(0));
}

#[test]
fn side_effects_and_dynamic_readers_are_never_dead() {
    let mut s = Spec::new();
    let a = s.input("a");
    let x = s.net("x");
    let z = s.var("z");
    let p_x = s.proc_(P::Cont(x, inc(v(a))));
    // a comb block that prints is not a candidate (it would print on glitches), and reads x
    let p_pr = s.proc_(P::Comb(vec![St::Blk(z, v(x)), St::Show("z", vec![z])]));
    let mut d = D::new(&s);
    d.prune(false);
    assert!(!d.dead(p_x) && !d.dead(p_pr));
}

#[test]
fn removal_is_a_no_op_for_the_interpreter() {
    // the interpreter keeps running every process: its output is the same with and without
    // the pruned schedule (it ignores `dead`), the oracle the native code is compared with
    let mut s = Spec::new();
    let a = s.input("a");
    let b = s.net("b");
    let c = s.net("c");
    let y = s.net("y");
    s.proc_(P::Cont(b, inc(v(a))));
    s.proc_(P::Cont(c, inc(v(b))));
    s.proc_(P::Cont(y, inc(v(a))));
    s.proc_(P::Initial(vec![St::Show("y", vec![y])]));
    let built = build(&s);
    let (_, plain) = same("dead", &built);
    let a = analysis(&built.d);
    let mut sch = schedule(&built.d, &a, &SchedOptions::default());
    let rep = prune_dead(&mut sch, &built.d, &a, false);
    assert_eq!(rep.dead_steps, 2, "{rep:?}");
    let pruned = run_sched(&built.d, carc_interp::RtOptions::default(), sch);
    assert_eq!(pruned.out, plain.out);
    assert_eq!(pruned.state, plain.state);
}
