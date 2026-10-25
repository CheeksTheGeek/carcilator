// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Variables written both by one clocked body and by time-zero / stimulus code
//! (`ConflictKind::ProceduralShared`, `SingleWriterVsInitial`).
//!
//! The relaxed rule: a one-shot `initial` body that never suspends, or stimulus-like timed code,
//! is not a competing writer of a clocked body's variable (it runs before the first edge, or
//! away from the static instants: precondition 1 of the equivalence rule). Two or more clocked or
//! combinational writers, and any conflict that is not procedural, stay dynamic.
//!
//! Every positive case is also checked against the event-driven interpreter (`same`).
mod common;
use carc_analyze::UnitId;
use carc_ir::{Edge, Idx, InstId};
use carc_schedule::{DynReason, Placement, Schedule};
use common::*;

/// Clock `clk` (half period 5), `sets` as `(time, var, value)`, state printed every 10 units from
/// 3, finish at `end` (`5k+3`). Same stimulus convention as `equiv.rs`.
fn tb(s: &mut Spec, clk: usize, sets: &[(u64, usize, u8)], end: u64) {
    s.proc_(P::ClockGen(clk, 5));
    let mut ev: Vec<(u64, u8, S)> = Vec::new();
    for (t, v, x) in sets {
        assert!(matches!(t % 5, 1 | 2 | 4));
        ev.push((*t, 0, S::Set(*v, *x)));
    }
    let mut t = 3;
    while t < end {
        ev.push((t, 1, S::Show("show")));
        t += 10;
    }
    ev.push((end, 1, S::Show("end")));
    ev.push((end, 2, S::Finish));
    ev.sort_by_key(|e| (e.0, e.1));
    for (t, _, e) in ev {
        s.stim.push(S::At(t));
        s.stim.push(e);
    }
    s.watch_all();
}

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
    fn u(&self, n: usize) -> UnitId {
        unit_of(&self.a, &self.b, n)
    }
    fn place(&self, n: usize) -> Placement {
        self.s.placement(InstId::new(0), self.u(n)).clone()
    }
    fn reasons(&self, n: usize) -> Vec<DynReason> {
        self.s
            .reasons(InstId::new(0), self.u(n))
            .map(<[_]>::to_vec)
            .unwrap_or_default()
    }
}

fn clocked(p: Placement) -> bool {
    matches!(p, Placement::Clocked(_))
}

#[test]
fn initial_value_and_ff_write_stay_static() {
    // `initial x = 7;` plus `always_ff x <= x + 1;`
    let mut s = Spec::new();
    let clk = s.bit("clk");
    let x = s.var("x");
    let ini = s.proc_(P::Initial(vec![St::Blk(x, k(7))]));
    let ff = s.proc_(P::Ff(vec![(Edge::Pos, clk)], vec![St::Nba(x, inc(v(x)))]));
    tb(&mut s, clk, &[], 63);
    let sh = Sh::new(&s);
    assert_eq!(sh.place(ini), Placement::Initial, "{:?}", sh.reasons(ini));
    assert!(clocked(sh.place(ff)), "{:?}", sh.reasons(ff));
    same("initial_value_and_ff_write", &sh.b);
}

#[test]
fn initial_and_blocking_ff_temp_stay_static() {
    // the ff blocking-writes a temporary that the initial body also writes (alu / wide_shift)
    let mut s = Spec::new();
    let clk = s.bit("clk");
    let t = s.var("t");
    let n = s.var("n");
    let ini = s.proc_(P::Initial(vec![St::Blk(t, k(5)), St::Blk(n, k(0))]));
    let ff = s.proc_(P::Always(
        vec![(Edge::Pos, clk)],
        vec![St::Blk(t, add(v(t), k(3))), St::Blk(n, add(v(n), v(t)))],
    ));
    tb(&mut s, clk, &[], 63);
    let sh = Sh::new(&s);
    assert_eq!(sh.place(ini), Placement::Initial, "{:?}", sh.reasons(ini));
    assert!(clocked(sh.place(ff)), "{:?}", sh.reasons(ff));
    same("initial_and_blocking_ff_temp", &sh.b);
}

#[test]
fn stimulus_and_ff_write_stay_static() {
    // the testbench sets `x` at times away from the edges while the ff also writes it
    let mut s = Spec::new();
    let clk = s.bit("clk");
    let x = s.var("x");
    let ff = s.proc_(P::Ff(vec![(Edge::Pos, clk)], vec![St::Nba(x, inc(v(x)))]));
    tb(&mut s, clk, &[(1, x, 20), (22, x, 100)], 63);
    let sh = Sh::new(&s);
    assert!(clocked(sh.place(ff)), "{:?}", sh.reasons(ff));
    same("stimulus_and_ff_write", &sh.b);
}

#[test]
fn two_ffs_and_an_initial_stay_dynamic() {
    let mut s = Spec::new();
    let clk = s.bit("clk");
    let x = s.var("x");
    s.proc_(P::Initial(vec![St::Blk(x, k(7))]));
    let f1 = s.proc_(P::Ff(vec![(Edge::Pos, clk)], vec![St::Nba(x, inc(v(x)))]));
    let f2 = s.proc_(P::Ff(vec![(Edge::Pos, clk)], vec![St::Nba(x, k(2))]));
    let sh = Sh::new(&s);
    for p in [f1, f2] {
        assert_eq!(sh.place(p), Placement::Dynamic);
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
fn initial_and_comb_writer_stay_dynamic() {
    // a combinational writer racing the initial body at time zero is not exempt
    let mut s = Spec::new();
    let a = s.var("a");
    let y = s.var("y");
    s.proc_(P::Initial(vec![St::Blk(y, k(9))]));
    let c = s.proc_(P::Comb(vec![St::Blk(y, inc(v(a)))]));
    let sh = Sh::new(&s);
    assert_eq!(sh.place(c), Placement::Dynamic);
}

#[test]
fn blocking_ff_value_read_by_another_ff_stays_dynamic() {
    // an initial body does not excuse a real ff-to-ff blocking race
    let mut s = Spec::new();
    let clk = s.bit("clk");
    let t = s.var("t");
    let r = s.var("r");
    s.proc_(P::Initial(vec![St::Blk(t, k(1))]));
    let p1 = s.proc_(P::Ff(vec![(Edge::Pos, clk)], vec![St::Blk(t, inc(v(t)))]));
    let p2 = s.proc_(P::Ff(vec![(Edge::Pos, clk)], vec![St::Nba(r, v(t))]));
    let sh = Sh::new(&s);
    for p in [p1, p2] {
        assert_eq!(sh.place(p), Placement::Dynamic, "{:?}", sh.reasons(p));
        assert!(sh.reasons(p).contains(&DynReason::BlockingRace));
    }
}
