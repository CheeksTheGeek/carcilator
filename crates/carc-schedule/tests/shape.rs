// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Schedule-shape tests: what the scheduler decides, on small Builder designs.
mod common;
use carc_analyze::UnitId;
use carc_ir::{Edge, Idx, InstId};
use carc_schedule::{CombStep, DynReason, Placement, SchedOptions, Schedule, UnitRef, schedule};
use common::*;

struct Sh {
    b: Built,
    a: carc_analyze::Analysis,
    s: Schedule,
}

impl Sh {
    fn new(spec: &Spec) -> Sh {
        let b = build(spec);
        let (a, s) = sched_of(&b.d);
        Sh { b, a, s }
    }
    fn ds(&self) -> &Schedule {
        &self.s
    }
    fn r(&self, n: usize) -> UnitRef {
        UnitRef {
            inst: InstId::new(0),
            unit: self.u(n),
        }
    }
    fn u(&self, n: usize) -> UnitId {
        unit_of(&self.a, &self.b, n)
    }
    fn place(&self, n: usize) -> Placement {
        self.s.placement(InstId::new(0), self.u(n)).clone()
    }
    /// Position of process `n` in the flattened `ico` + `comb` order.
    fn pos(&self, n: usize) -> usize {
        let u = self.r(n);
        self.ds()
            .ico
            .iter()
            .chain(self.ds().comb.iter())
            .position(|s| s.units().contains(&u))
            .unwrap_or_else(|| panic!("process {n} is not a comb step: {:?}", self.place(n)))
    }
    fn reasons(&self, n: usize) -> Vec<DynReason> {
        self.ds()
            .reasons(InstId::new(0), self.u(n))
            .map(<[_]>::to_vec)
            .unwrap_or_default()
    }
}

#[test]
fn chain_is_topologically_ordered() {
    let mut s = Spec::new();
    let a = s.var("a");
    let b = s.net("b");
    let c = s.net("c");
    let d = s.net("d");
    // declared consumer first
    let p_d = s.proc_(P::Cont(d, inc(v(c))));
    let p_c = s.proc_(P::Cont(c, inc(v(b))));
    let p_b = s.proc_(P::Cont(b, inc(v(a))));
    let sh = Sh::new(&s);
    for p in [p_b, p_c, p_d] {
        assert_eq!(sh.place(p), Placement::Comb, "process {p}");
    }
    assert!(sh.pos(p_b) < sh.pos(p_c) && sh.pos(p_c) < sh.pos(p_d));
    assert!(sh.ds().dynamic.is_empty());
}

#[test]
fn register_then_comb_runs_after_nba() {
    let mut s = Spec::new();
    let clk = s.bit("clk");
    let q = s.var("q");
    let y = s.net("y");
    let r = s.var("r");
    let ff = s.proc_(P::Ff(vec![(Edge::Pos, clk)], vec![St::Nba(q, inc(v(q)))]));
    let cb = s.proc_(P::Cont(y, add(v(q), k(1))));
    let ff2 = s.proc_(P::Ff(vec![(Edge::Pos, clk)], vec![St::Nba(r, v(y))]));
    let sh = Sh::new(&s);
    assert!(matches!(sh.place(ff), Placement::Clocked(_)));
    // y is computed from state, so it is settled after the NBA commit (comb stage, not ico)
    assert_eq!(sh.place(cb), Placement::Comb);
    // both register bodies are in one group (same trigger), in process order
    let (Placement::Clocked(g1), Placement::Clocked(g2)) = (sh.place(ff), sh.place(ff2)) else {
        panic!()
    };
    assert_eq!(g1, g2);
    let g = &sh.ds().clocked[g1];
    assert_eq!(g.units, vec![sh.r(ff), sh.r(ff2)]);
    assert_eq!(g.triggers.len(), 1);
    // q and r are the buffered (shadowed) storage
    assert_eq!(g.nba_slots.len(), 2);
}

#[test]
fn two_clock_domains_have_two_groups() {
    let mut s = Spec::new();
    let ca = s.bit("ca");
    let cb = s.bit("cb");
    let a = s.var("a");
    let b = s.var("b");
    let p1 = s.proc_(P::Ff(vec![(Edge::Pos, ca)], vec![St::Nba(a, inc(v(a)))]));
    let p2 = s.proc_(P::Ff(vec![(Edge::Pos, cb)], vec![St::Nba(b, inc(v(b)))]));
    let c = s.var("c");
    let p3 = s.proc_(P::Ff(vec![(Edge::Neg, ca)], vec![St::Nba(c, inc(v(c)))]));
    let _ = p3;
    let sh = Sh::new(&s);
    let (Placement::Clocked(g1), Placement::Clocked(g2)) = (sh.place(p1), sh.place(p2)) else {
        panic!("{:?} {:?}", sh.place(p1), sh.place(p2))
    };
    assert_ne!(g1, g2);
    assert_eq!(
        sh.ds().triggers.len(),
        3,
        "posedge ca, posedge cb, negedge ca"
    );
}

#[test]
fn async_reset_ff_has_two_triggers_in_one_group() {
    let mut s = Spec::new();
    let clk = s.bit("clk");
    let rst = s.bit("rst_n");
    let q = s.var("q");
    let p = s.proc_(P::Ff(
        vec![(Edge::Pos, clk), (Edge::Neg, rst)],
        vec![St::If(
            v(rst),
            vec![St::Nba(q, inc(v(q)))],
            vec![St::Nba(q, k(0))],
        )],
    ));
    let sh = Sh::new(&s);
    let Placement::Clocked(g) = sh.place(p) else {
        panic!("{:?}", sh.place(p))
    };
    assert_eq!(sh.ds().clocked[g].triggers.len(), 2);
}

#[test]
fn derived_clock_is_ordered_static_domain() {
    let mut s = Spec::new();
    let clk = s.bit("clk");
    let clk2 = s.bit("clk2");
    let n1 = s.var("n1");
    let n2 = s.var("n2");
    let p1 = s.proc_(P::Ff(
        vec![(Edge::Pos, clk)],
        vec![St::Nba(clk2, not(v(clk2))), St::Nba(n1, inc(v(n1)))],
    ));
    let p2 = s.proc_(P::Ff(
        vec![(Edge::Pos, clk2)],
        vec![St::Nba(n2, add(v(n2), v(n1)))],
    ));
    let sh = Sh::new(&s);
    let (Placement::Clocked(g1), Placement::Clocked(g2)) = (sh.place(p1), sh.place(p2)) else {
        panic!("{:?} {:?}", sh.place(p1), sh.place(p2))
    };
    assert_ne!(g1, g2);
    // the clk2 group is only reachable through the NBA commit of the clk group: the round
    // structure (trigger compute, run, commit, recompute) is what orders them, not list order.
    assert_eq!(sh.ds().clocked.len(), 2);
}

/// A flop on a derived clock that reads combinational logic is static: the interpreter queues
/// every combinational process (`ProcKindX::Comb`, `carc-interp` `sched.rs` `wake`) ahead of the
/// active region where the flop's wake-up sits, so the flop sees the settled logic, which is what
/// the round structure (commit, settle, re-sample) gives. `random.rs` covers the shape with 700
/// differential cases (30000 when this rule was dropped).
#[test]
fn derived_clock_reading_comb_is_static() {
    let mut s = Spec::new();
    let clk = s.bit("clk");
    let clk2 = s.bit("clk2");
    let n1 = s.var("n1");
    let c = s.net("c");
    let n2 = s.var("n2");
    s.proc_(P::Ff(
        vec![(Edge::Pos, clk)],
        vec![St::Nba(clk2, not(v(clk2))), St::Nba(n1, inc(v(n1)))],
    ));
    let pc = s.proc_(P::Cont(c, xor(v(n1), k(0x55))));
    let p2 = s.proc_(P::Ff(vec![(Edge::Pos, clk2)], vec![St::Nba(n2, v(c))]));
    let sh = Sh::new(&s);
    assert!(
        matches!(sh.place(p2), Placement::Clocked(_)),
        "{:?}",
        sh.reasons(p2)
    );
    assert_eq!(sh.place(pc), Placement::Comb);
}

#[test]
fn level_sensitive_nba_process_is_clocked_on_value_changes() {
    let mut s = Spec::new();
    let a = s.var("a");
    let q = s.var("q");
    let p = s.proc_(P::Always(
        vec![(Edge::Change, a)],
        vec![St::Nba(q, inc(v(a)))],
    ));
    let sh = Sh::new(&s);
    assert!(
        matches!(sh.place(p), Placement::Clocked(_)),
        "{:?}",
        sh.reasons(p)
    );
}

/// `integer i` shared by several `always` blocks as a loop counter: each assigns it before it
/// reads it, so the order of the blocks is unobservable and nothing is a conflict or a race.
#[test]
fn shared_temporary_assigned_before_read_is_not_a_conflict() {
    let mut s = Spec::new();
    let clk = s.bit("clk");
    let i = s.var("i");
    let q = s.var("q");
    let r = s.var("r");
    let p1 = s.proc_(P::Ff(
        vec![(Edge::Pos, clk)],
        vec![St::Blk(i, k(1)), St::Nba(q, inc(v(i)))],
    ));
    let p2 = s.proc_(P::Ff(
        vec![(Edge::Pos, clk)],
        vec![St::Blk(i, k(5)), St::Nba(r, add(v(i), v(i)))],
    ));
    let sh = Sh::new(&s);
    for p in [p1, p2] {
        assert!(
            matches!(sh.place(p), Placement::Clocked(_)),
            "{:?}",
            sh.reasons(p)
        );
    }
    // one of them reads it before assigning it (it sees the other's value): still a race
    let mut s = Spec::new();
    let clk = s.bit("clk");
    let i = s.var("i");
    let q = s.var("q");
    let r = s.var("r");
    let p1 = s.proc_(P::Ff(
        vec![(Edge::Pos, clk)],
        vec![St::Nba(q, inc(v(i))), St::Blk(i, k(1))],
    ));
    s.proc_(P::Ff(
        vec![(Edge::Pos, clk)],
        vec![St::Blk(i, k(5)), St::Nba(r, v(i))],
    ));
    let sh = Sh::new(&s);
    assert_eq!(sh.place(p1), Placement::Dynamic);
}

#[test]
fn comb_loop_becomes_settle_loop() {
    let mut s = Spec::new();
    let a = s.var("a");
    let p = s.net("p");
    let q = s.net("q");
    let y = s.net("y");
    let pp = s.proc_(P::Cont(p, or(v(a), v(q))));
    let pq = s.proc_(P::Cont(q, and(v(p), k(6))));
    let py = s.proc_(P::Cont(y, inc(v(q))));
    let sh = Sh::new(&s);
    let steps: Vec<&CombStep> = sh.ds().comb.iter().collect();
    assert_eq!(steps.len(), 2, "{steps:?}");
    let CombStep::Loop { units: us, .. } = steps[0] else {
        panic!("loop must come first: {steps:?}")
    };
    assert!(us.contains(&sh.r(pp)) && us.contains(&sh.r(pq)) && us.len() == 2);
    assert_eq!(steps[1], &CombStep::Unit(sh.r(py)));
}

#[test]
fn comb_loop_policy_dynamic_demotes_the_loop() {
    let mut s = Spec::new();
    let a = s.var("a");
    let p = s.net("p");
    let q = s.net("q");
    let pp = s.proc_(P::Cont(p, or(v(a), v(q))));
    s.proc_(P::Cont(q, and(v(p), k(6))));
    let b = build(&s);
    let an = analysis(&b.d);
    let so = SchedOptions {
        loops: carc_schedule::LoopPolicy::Dynamic,
        ..SchedOptions::default()
    };
    let sc = schedule(&b.d, &an, &so);
    let u = unit_of(&an, &b, pp);
    assert_eq!(*sc.placement(InstId::new(0), u), Placement::Dynamic);
    assert!(
        sc.reasons(InstId::new(0), u)
            .unwrap()
            .contains(&DynReason::LoopPolicy)
    );
}

#[test]
fn latch_with_glitch_free_condition_is_static_latch_on_comb_condition_is_not() {
    let mut s = Spec::new();
    let en = s.var("en");
    let d = s.var("d");
    let q = s.var("q");
    let l1 = s.proc_(P::Latch(vec![St::If(
        v(en),
        vec![St::Blk(q, v(d))],
        vec![],
    )]));
    let sh = Sh::new(&s);
    assert_eq!(sh.place(l1), Placement::Comb);

    // Stored data computed combinationally: a glitch on it is overwritten while the latch stays
    // open and ignored while it is closed, so the settled evaluation gives the same value.
    let mut s = Spec::new();
    let en = s.var("en");
    let d = s.var("d");
    let dd = s.net("dd");
    let q = s.var("q");
    s.proc_(P::Cont(dd, inc(v(d))));
    let l2 = s.proc_(P::Latch(vec![St::If(
        v(en),
        vec![St::Blk(q, v(dd))],
        vec![],
    )]));
    let sh = Sh::new(&s);
    assert_eq!(sh.place(l2), Placement::Comb, "{:?}", sh.reasons(l2));

    // The enable itself is computed combinationally: a transient open window could store a value
    // the settled evaluation would not. Both are legal executions (IEEE 1800-2023 4.7: the order
    // of active events is open); the schedule's is the one that evaluates the latch once its
    // inputs have settled, so the unit is static by the settle rule and listed as such.
    let mut s = Spec::new();
    let en = s.var("en");
    let ee = s.net("ee");
    let d = s.var("d");
    let q = s.var("q");
    s.proc_(P::Cont(ee, inc(v(en))));
    let l3 = s.proc_(P::Latch(vec![St::If(
        v(ee),
        vec![St::Blk(q, v(d))],
        vec![],
    )]));
    let sh = Sh::new(&s);
    assert_eq!(sh.place(l3), Placement::Comb, "{:?}", sh.reasons(l3));
    assert!(sh.ds().settled.contains(&sh.r(l3)), "{:?}", sh.ds().settled);
}

/// The settle rule needs the latch to give the same result when evaluated again on the inputs it
/// last saw. A unit that reads what it writes (`acc ^= d` while `ee`) does not: an evaluation
/// that nothing triggered would change it, and a transient open window of `ee` would be
/// accumulated by the event-driven order. It stays event-driven.
#[test]
fn latch_that_reads_what_it_writes_stays_dynamic_on_comb_input() {
    let mut s = Spec::new();
    let en = s.var("en");
    let ee = s.net("ee");
    let d = s.var("d");
    let acc = s.var("acc");
    s.proc_(P::Cont(ee, inc(v(en))));
    let l = s.proc_(P::Latch(vec![St::If(
        v(ee),
        vec![St::Blk(acc, xor(v(acc), v(d)))],
        vec![],
    )]));
    let sh = Sh::new(&s);
    assert_eq!(sh.place(l), Placement::Dynamic);
    assert!(sh.reasons(l).contains(&DynReason::LatchGlitch));
    assert!(sh.ds().settled.is_empty(), "{:?}", sh.ds().settled);
}

/// The T-Head idiom `x = 0; x[7:0] = f(y);` (and `x[3:0]` / `x[7:4]` halves) assigns every bit on
/// every path: it is combinational logic, not a latch, so reading a comb-written net is fine.
/// A part select that leaves bits unassigned on some path is still a latch.
#[test]
fn part_select_writes_that_cover_the_variable_are_not_latches() {
    let build = |body: &dyn Fn(usize, usize) -> Vec<St>| {
        let mut s = Spec::new();
        let d = s.var("d");
        let dd = s.net("dd");
        let q = s.var("q");
        s.proc_(P::Cont(dd, inc(v(d))));
        let l = s.proc_(P::Star(body(q, dd)));
        let sh = Sh::new(&s);
        (sh.place(l), sh.reasons(l))
    };
    // full-width select after a clear
    let (pl, why) = build(&|q, dd| vec![St::Blk(q, k(0)), St::Slc(q, 0, 8, v(dd))]);
    assert_eq!(pl, Placement::Comb, "{why:?}");
    // two halves
    let (pl, why) = build(&|q, dd| vec![St::Slc(q, 0, 4, v(dd)), St::Slc(q, 4, 4, v(dd))]);
    assert_eq!(pl, Placement::Comb, "{why:?}");
    // one half only: the unit drives bits 0..4 and nothing else, on every path
    let (pl, why) = build(&|q, dd| vec![St::Slc(q, 0, 4, v(dd))]);
    assert_eq!(pl, Placement::Comb, "{why:?}");
    // the other half on one branch only: bits 4..8 keep their old value on the other path
    // (a latch fed by comb logic: static by the settle rule, see the test above)
    let (pl, why) = build(&|q, dd| {
        vec![
            St::Slc(q, 0, 4, v(dd)),
            St::If(v(dd), vec![St::Slc(q, 4, 4, v(dd))], vec![]),
        ]
    });
    assert_eq!(pl, Placement::Comb, "{why:?}");
}

#[test]
fn input_dependent_comb_goes_to_ico() {
    let mut s = Spec::new();
    let clk = s.bit("clk");
    let i = s.input("i");
    let a = s.net("a");
    let b = s.net("b");
    let q = s.var("q");
    let w = s.net("w");
    let pa = s.proc_(P::Cont(a, inc(v(i))));
    let pb = s.proc_(P::Cont(b, inc(v(a))));
    s.proc_(P::Ff(vec![(Edge::Pos, clk)], vec![St::Nba(q, v(b))]));
    let pw = s.proc_(P::Cont(w, inc(v(q))));
    let sh = Sh::new(&s);
    assert_eq!(sh.place(pa), Placement::Ico);
    assert_eq!(sh.place(pb), Placement::Ico, "transitively input dependent");
    assert_eq!(
        sh.place(pw),
        Placement::Comb,
        "register-fed logic is not ico"
    );
    assert!(sh.pos(pa) < sh.pos(pb));
}

#[test]
fn delay_is_dynamic() {
    use carc_ir::*;
    let mut m = Spec::new();
    let clk = m.bit("clk");
    let q = m.var("q");
    let z = m.var("z");
    let gen_ = m.proc_(P::ClockGen(clk, 5));
    let ff = m.proc_(P::Ff(vec![(Edge::Pos, clk)], vec![St::Nba(q, inc(v(q)))]));
    m.watch = vec![q];
    m.stim = vec![S::At(7), S::Set(z, 3), S::Finish];
    let sh = Sh::new(&m);
    assert_eq!(sh.place(gen_), Placement::Dynamic);
    assert!(
        sh.reasons(gen_).contains(&DynReason::Timed),
        "{:?}",
        sh.reasons(gen_)
    );
    assert!(
        matches!(sh.place(ff), Placement::Clocked(_)),
        "a clock driven by #delay is not 'generated'"
    );
    let stim = m.procs.len();
    assert_eq!(sh.place(stim), Placement::Dynamic);
    let _ = (Edge::Pos, BinOp::Add);
}

#[test]
fn initial_and_final_are_listed_in_order() {
    let mut s = Spec::new();
    let x = s.var("x");
    let y = s.var("y");
    let i1 = s.proc_(P::Initial(vec![St::Blk(x, k(1))]));
    let i2 = s.proc_(P::Initial(vec![St::Blk(y, k(2))]));
    let f1 = s.proc_(P::Final(vec![St::Show("f %0d", vec![x])]));
    let sh = Sh::new(&s);
    assert_eq!(sh.ds().initial, vec![sh.r(i1), sh.r(i2)]);
    assert_eq!(sh.ds().finals, vec![sh.r(f1)]);
}

#[test]
fn blocking_write_seen_by_another_unit_is_dynamic() {
    let mut s = Spec::new();
    let clk = s.bit("clk");
    let t = s.var("t");
    let r = s.var("r");
    let p1 = s.proc_(P::Ff(vec![(Edge::Pos, clk)], vec![St::Blk(t, inc(v(t)))]));
    let p2 = s.proc_(P::Ff(vec![(Edge::Pos, clk)], vec![St::Nba(r, v(t))]));
    let sh = Sh::new(&s);
    assert_eq!(sh.place(p1), Placement::Dynamic);
    assert!(
        sh.reasons(p1).contains(&DynReason::BlockingRace),
        "{:?}",
        sh.reasons(p1)
    );
    // the reader is dynamic too: a static reader would run after the dynamic writer whatever the
    // process order, while the event-driven order depends on it
    assert_eq!(sh.place(p2), Placement::Dynamic);
    assert!(
        sh.reasons(p2).contains(&DynReason::BlockingRace),
        "{:?}",
        sh.reasons(p2)
    );
}

#[test]
fn two_procedural_writers_are_dynamic() {
    let mut s = Spec::new();
    let clk = s.bit("clk");
    let x = s.var("x");
    let p1 = s.proc_(P::Ff(vec![(Edge::Pos, clk)], vec![St::Blk(x, k(1))]));
    let p2 = s.proc_(P::Ff(vec![(Edge::Pos, clk)], vec![St::Nba(x, k(2))]));
    let sh = Sh::new(&s);
    for p in [p1, p2] {
        assert_eq!(sh.place(p), Placement::Dynamic, "{p}");
        assert!(
            sh.reasons(p)
                .iter()
                .any(|r| matches!(r, DynReason::Conflict(_))),
            "{:?}",
            sh.reasons(p)
        );
    }
}

#[test]
fn side_effects_are_dynamic_in_comb_and_ordered_in_clocked() {
    // comb with $display
    let mut s = Spec::new();
    let a = s.var("a");
    let y = s.var("y");
    let c = s.proc_(P::Comb(vec![
        St::Blk(y, inc(v(a))),
        St::Show("y=%0d", vec![y]),
    ]));
    let sh = Sh::new(&s);
    assert_eq!(sh.place(c), Placement::Dynamic);
    assert!(sh.reasons(c).contains(&DynReason::SideEffectsInComb));

    // printing ffs are static, several of them too (the group runs them in process order, the
    // order the interpreter subscribes them in; `equiv.rs` several_printing_ffs)
    let mut s = Spec::new();
    let clk = s.bit("clk");
    let n = s.var("n");
    let m = s.var("m");
    let f1 = s.proc_(P::Ff(
        vec![(Edge::Pos, clk)],
        vec![St::Nba(n, inc(v(n))), St::Show("n=%0d", vec![n])],
    ));
    let sh = Sh::new(&s);
    assert!(matches!(sh.place(f1), Placement::Clocked(_)));
    let f2 = s.proc_(P::Ff(
        vec![(Edge::Pos, clk)],
        vec![St::Nba(m, inc(v(m))), St::Show("m=%0d", vec![m])],
    ));
    let sh = Sh::new(&s);
    for p in [f1, f2] {
        assert!(matches!(sh.place(p), Placement::Clocked(_)));
    }
}

/// A posedge and a negedge body of one clock never fire in one time step, so neither the order of
/// their side effects nor a blocking write seen by the other phase is a race (the RTLMeter
/// utility module: `always @(posedge clk) ++cycles; always @(negedge clk) if (cycles >= m) ...`).
#[test]
fn opposite_edges_of_one_clock_do_not_race() {
    let mut s = Spec::new();
    let clk = s.bit("clk");
    let cnt = s.var("cnt");
    let m = s.var("m");
    let n = s.var("n");
    s.proc_(P::ClockGen(clk, 5));
    let p = s.proc_(P::Ff(
        vec![(Edge::Pos, clk)],
        vec![St::Blk(cnt, inc(v(cnt))), St::Show("pos %0d", vec![cnt])],
    ));
    let q = s.proc_(P::Ff(
        vec![(Edge::Neg, clk)],
        vec![St::Nba(m, v(cnt)), St::Show("neg %0d", vec![cnt])],
    ));
    // the reader of the same-edge blocking write stays dynamic
    let r = s.proc_(P::Ff(vec![(Edge::Pos, clk)], vec![St::Nba(n, v(cnt))]));
    let sh = Sh::new(&s);
    assert_eq!(sh.place(p), Placement::Dynamic, "same-edge reader races");
    assert_eq!(sh.place(r), Placement::Dynamic);
    // without the same-edge reader both phases are static
    let mut s = Spec::new();
    let clk = s.bit("clk");
    let cnt = s.var("cnt");
    let m = s.var("m");
    s.proc_(P::ClockGen(clk, 5));
    let p = s.proc_(P::Ff(
        vec![(Edge::Pos, clk)],
        vec![St::Blk(cnt, inc(v(cnt))), St::Show("pos %0d", vec![cnt])],
    ));
    let q2 = s.proc_(P::Ff(
        vec![(Edge::Neg, clk)],
        vec![St::Nba(m, v(cnt)), St::Show("neg %0d", vec![cnt])],
    ));
    s.stim.push(S::At(43));
    s.stim.push(S::Finish);
    let sh = Sh::new(&s);
    for u in [p, q2] {
        assert!(
            matches!(sh.place(u), Placement::Clocked(_)),
            "{:?} {:?}",
            sh.place(u),
            sh.reasons(u)
        );
    }
    let _ = q;
    // and the schedule agrees with the interpreter on it
    same("opposite edges", &build(&s));
}

#[test]
fn schedule_is_deterministic() {
    let mut s = Spec::new();
    let clk = s.bit("clk");
    let mut prev = s.var("v0");
    for i in 1..20 {
        let n = s.net(&format!("n{i}"));
        s.proc_(P::Cont(n, inc(v(prev))));
        prev = n;
    }
    let q = s.var("q");
    s.proc_(P::Ff(vec![(Edge::Pos, clk)], vec![St::Nba(q, v(prev))]));
    let b = build(&s);
    let a = analysis(&b.d);
    let one = format!("{:?}", schedule(&b.d, &a, &SchedOptions::default()));
    for _ in 0..5 {
        assert_eq!(
            one,
            format!(
                "{:?}",
                schedule(&b.d, &analysis(&b.d), &SchedOptions::default())
            )
        );
    }
}

#[test]
fn every_unit_has_exactly_one_home() {
    // the placement table, the lists and `dynamic` must agree for a mixed design
    let mut s = Spec::new();
    let clk = s.bit("clk");
    let a = s.var("a");
    let b = s.net("b");
    let q = s.var("q");
    let t = s.var("t");
    s.proc_(P::ClockGen(clk, 5));
    s.proc_(P::Cont(b, inc(v(a))));
    s.proc_(P::Ff(vec![(Edge::Pos, clk)], vec![St::Nba(q, v(b))]));
    s.proc_(P::Initial(vec![St::Blk(t, k(1))]));
    s.proc_(P::Comb(vec![St::Blk(a, v(t))]));
    let sh = Sh::new(&s);
    let ds = sh.ds();
    let mut count = vec![0usize; ds.insts[InstId::new(0)].placement.len()];
    for st in ds.ico.iter().chain(ds.comb.iter()) {
        for u in st.units() {
            count[u.unit.0 as usize] += 1;
        }
    }
    for g in &ds.clocked {
        for u in &g.units {
            count[u.unit.0 as usize] += 1;
        }
    }
    for u in ds.initial.iter().chain(ds.finals.iter()) {
        count[u.unit.0 as usize] += 1;
    }
    for d in &ds.dynamic {
        count[d.unit.0 as usize] += 1;
    }
    assert!(count.iter().all(|&c| c == 1), "{count:?}\n{ds:#?}");
}

/// `t = u;  u = {t[3:0], x[3:0]}`: the two units read and write each other, but bit by bit it is a
/// chain (x -> u[3:0] -> t[3:0] -> u[7:4] -> t[7:4]). Splitting the copy and the concatenation at
/// bit level proves the loop false, so both stay static.
#[test]
fn unit_level_loop_that_is_acyclic_per_bit_range_stays_static() {
    let mut s = Spec::new();
    let y = s.var("y");
    let x = s.net("x");
    s.proc_(P::Cont(x, inc(v(y))));
    let t = s.var("t");
    let u = s.var("u");
    let copy = s.proc_(P::Star(vec![St::Blk(t, v(u))]));
    let cat = s.proc_(P::Star(vec![
        St::Slc(u, 0, 4, v(x)),
        St::Slc(u, 4, 4, v(t)),
    ]));
    let sh = Sh::new(&s);
    assert_eq!(sh.place(copy), Placement::Comb, "{:?}", sh.reasons(copy));
    assert_eq!(sh.place(cat), Placement::Comb, "{:?}", sh.reasons(cat));
}

/// The same pair, but the concatenation is an `always_comb` that assigns only while `sel` holds (it
/// keeps state on the other path). The loop is fed by comb logic (`x`), and a stateful member used to
/// make the whole loop dynamic. The state is not on a feedback path (bit by bit it is a chain), so the
/// latch rule alone decides the unit, and `sel` is not computed by comb logic: both stay static, and the
/// loop is proven, so the codegen may run its members as ordinary steps.
#[test]
fn stateful_member_off_every_feedback_path_does_not_make_its_loop_dynamic() {
    let mut s = Spec::new();
    let y = s.var("y");
    let x = s.net("x");
    s.proc_(P::Cont(x, inc(v(y))));
    let sel = s.var("sel");
    let t = s.var("t");
    let u = s.var("u");
    let copy = s.proc_(P::Star(vec![St::Blk(t, v(u))]));
    let cat = s.proc_(P::Comb(vec![St::If(
        v(sel),
        vec![St::Slc(u, 0, 4, v(x)), St::Slc(u, 4, 4, v(t))],
        vec![],
    )]));
    let sh = Sh::new(&s);
    assert_eq!(sh.place(copy), Placement::Comb, "{:?}", sh.reasons(copy));
    assert_eq!(sh.place(cat), Placement::Comb, "{:?}", sh.reasons(cat));
    let loops: Vec<&CombStep> = sh
        .ds()
        .comb
        .iter()
        .filter(|st| matches!(st, CombStep::Loop { .. }))
        .collect();
    assert!(
        loops
            .iter()
            .all(|st| matches!(st, CombStep::Loop { proven: true, .. })),
        "{loops:?}"
    );
}

/// A stateful member on a real feedback path (`u[3:0] = t[3:0]` while `t = u`, kept when `sel` is
/// clear) is a latch inside a loop fed by comb logic. Evaluated only when something it reads
/// changed it stores the settled value or nothing (idempotent), so the group is static by the
/// settle rule: one settled loop step, not proven.
#[test]
fn stateful_member_on_a_feedback_path_is_a_settled_loop() {
    let mut s = Spec::new();
    let y = s.var("y");
    let x = s.net("x");
    s.proc_(P::Cont(x, inc(v(y))));
    let sel = s.var("sel");
    let t = s.var("t");
    let u = s.var("u");
    let copy = s.proc_(P::Star(vec![St::Blk(t, v(u))]));
    let cat = s.proc_(P::Comb(vec![St::If(
        v(sel),
        vec![St::Slc(u, 0, 4, v(t)), St::Slc(u, 4, 4, v(x))],
        vec![],
    )]));
    let sh = Sh::new(&s);
    assert_eq!(sh.place(copy), Placement::Comb, "{:?}", sh.reasons(copy));
    assert_eq!(sh.place(cat), Placement::Comb, "{:?}", sh.reasons(cat));
    assert_settled_loop(&sh, &[copy, cat]);
}

/// The one loop step of the design holds exactly `members`, flagged `settled` and not `proven`,
/// and the members are listed as settled units.
fn assert_settled_loop(sh: &Sh, members: &[usize]) {
    let loops: Vec<&CombStep> = sh
        .ds()
        .ico
        .iter()
        .chain(sh.ds().comb.iter())
        .filter(|st| matches!(st, CombStep::Loop { .. }))
        .collect();
    assert_eq!(loops.len(), 1, "{:?}", sh.ds().comb);
    let CombStep::Loop {
        units,
        proven,
        settled,
    } = loops[0]
    else {
        unreachable!()
    };
    assert!(*settled && !*proven, "{:?}", loops[0]);
    for m in members {
        assert!(units.contains(&sh.r(*m)), "{:?}", loops[0]);
        assert!(sh.ds().settled.contains(&sh.r(*m)), "{:?}", sh.ds().settled);
    }
}

/// A feedback group with a member that reads what it writes (`u[3:0] = u[3:0] ^ x` while `sel`) is
/// not idempotent: re-evaluating it on unchanged inputs would change it. It stays event-driven
/// with its partner.
#[test]
fn feedback_member_that_reads_what_it_writes_stays_dynamic() {
    let mut s = Spec::new();
    let y = s.var("y");
    let x = s.net("x");
    s.proc_(P::Cont(x, inc(v(y))));
    let sel = s.var("sel");
    let t = s.var("t");
    let u = s.var("u");
    let copy = s.proc_(P::Star(vec![St::Blk(t, v(u))]));
    let acc = s.proc_(P::Comb(vec![St::If(
        v(sel),
        vec![St::Slc(u, 4, 4, v(t)), St::Slc(u, 0, 4, xor(v(u), v(x)))],
        vec![],
    )]));
    let sh = Sh::new(&s);
    assert_eq!(sh.place(copy), Placement::Dynamic);
    assert_eq!(sh.place(acc), Placement::Dynamic);
    assert!(sh.reasons(acc).contains(&DynReason::LatchGlitch));
}

/// The same pair with a real loop at bit level (`u[3:0] = t[3:0]` while `t = u`) keeps whatever
/// state it holds. Fed by comb logic it is static by the settle rule, as one settled loop step.
#[test]
fn unit_level_loop_with_a_real_bit_cycle_is_a_settled_loop() {
    let mut s = Spec::new();
    let y = s.var("y");
    let x = s.net("x");
    s.proc_(P::Cont(x, inc(v(y))));
    let t = s.var("t");
    let u = s.var("u");
    let copy = s.proc_(P::Star(vec![St::Blk(t, v(u))]));
    let cat = s.proc_(P::Star(vec![
        St::Slc(u, 0, 4, v(t)),
        St::Slc(u, 4, 4, v(x)),
    ]));
    let sh = Sh::new(&s);
    assert_eq!(sh.place(copy), Placement::Comb, "{:?}", sh.reasons(copy));
    assert_eq!(sh.place(cat), Placement::Comb, "{:?}", sh.reasons(cat));
    assert_settled_loop(&sh, &[copy, cat]);
}

/// A valid/ready handshake whose cycle is switched off by a condition (`vld`): the loop has one
/// fixed point for every input, so it holds no state and a glitch on its inputs leaves no trace.
/// Three-valued simulation with case splitting proves it (`build/proof.rs`); the loop is one
/// static settle step.
#[test]
fn logically_acyclic_handshake_loop_is_one_static_settle_loop() {
    let (s, _, full) = ready_valid_loop();
    let sh = Sh::new(&s);
    assert_eq!(sh.place(full), Placement::Comb, "{:?}", sh.reasons(full));
    let loops: Vec<&CombStep> = sh
        .ds()
        .comb
        .iter()
        .filter(|st| matches!(st, CombStep::Loop { .. }))
        .collect();
    assert_eq!(loops.len(), 1, "{:?}", sh.ds().comb);
    assert!(loops[0].units().contains(&sh.r(full)));
    // the proof is recorded on the step, so that code generation may run its members once per
    // trigger as ordinary dirty-driven steps
    assert!(
        matches!(loops[0], CombStep::Loop { proven: true, .. }),
        "{:?}",
        loops[0]
    );
    assert!(sh.ds().dynamic.is_empty(), "{:?}", sh.ds().dynamic);
}

/// A cross-coupled NOR latch is a real state element (two fixed points with both inputs clear):
/// the uniqueness proof must fail. Fed by comb logic it is static by the settle rule (the
/// members are stateless, evaluated only when an input changed), as a settled, not proven, loop.
#[test]
fn cross_coupled_nor_latch_is_settled_not_proven() {
    let (s, _, q) = nor_latch_loop();
    let sh = Sh::new(&s);
    assert_eq!(sh.place(q), Placement::Comb, "{:?}", sh.reasons(q));
    let steps: Vec<&CombStep> = sh
        .ds()
        .ico
        .iter()
        .chain(sh.ds().comb.iter())
        .filter(|st| matches!(st, CombStep::Loop { .. }))
        .collect();
    assert_eq!(steps.len(), 1, "{steps:?}");
    assert!(
        matches!(
            steps[0],
            CombStep::Loop {
                proven: false,
                settled: true,
                ..
            }
        ),
        "{:?}",
        steps[0]
    );
}

/// A loop that is a cycle only until the Boolean identity `q & ~q = 0` is applied: the functions have no
/// cycle at all, so the proof needs no case split and the loop stays static although it is fed by
/// comb logic (`a`) and the bit-level data-flow check sees a real cycle.
#[test]
fn loop_that_cancels_by_a_boolean_identity_is_static() {
    let mut s = Spec::new();
    let src = s.var("src");
    let a = s.net("a");
    s.proc_(P::Cont(a, v(src)));
    let p = s.net("p");
    let q = s.net("q");
    let pp = s.proc_(P::Cont(p, or(v(a), and(v(q), not(v(q))))));
    let pq = s.proc_(P::Cont(q, v(p)));
    let sh = Sh::new(&s);
    assert_eq!(sh.place(pp), Placement::Comb, "{:?}", sh.reasons(pp));
    assert_eq!(sh.place(pq), Placement::Comb, "{:?}", sh.reasons(pq));
}
