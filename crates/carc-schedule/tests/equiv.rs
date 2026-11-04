// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! `sched_equals_interp`: the default event-driven interpreter and the scheduled mode must agree
//! on everything observable (output text, exit status, final value of every variable) for a set
//! of hand-written designs, including the cases a review of the equivalence rule asked for.
//!
//! Stimulus convention (the precondition of the equivalence rule, see the crate docs): testbench
//! `Set`s happen at times `5k+1`, `5k+2` or `5k+4`, never at a clock edge (clocks toggle every 5
//! or 10 time units from time 0) and never at the `5k+3` instants where state is printed.
mod common;
use carc_interp::{ExitStatus, RtOptions};
use carc_ir::{BinOp, Edge};
use carc_schedule::{SchedOptions, schedule};
use common::*;

/// Clock `clk` (half period 5), `sets` as `(time, var, value)`, state printed every 10 units from
/// 3, finish at `end` (which is `5k+3`).
fn tb(s: &mut Spec, clk: Option<usize>, sets: &[(u64, usize, u8)], end: u64) {
    if let Some(c) = clk {
        s.proc_(P::ClockGen(c, 5));
    }
    for (t, ..) in sets {
        assert!(
            matches!(t % 5, 1 | 2 | 4),
            "set at {t} collides with an edge or a print"
        );
    }
    assert_eq!(end % 5, 3);
    let mut ev: Vec<(u64, u8, S)> = Vec::new();
    for (t, v, x) in sets {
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

fn rst_counter(async_reset: bool) -> Spec {
    let mut s = Spec::new();
    let clk = s.bit("clk");
    let rst = s.bit("rst_n");
    let cnt = s.var("cnt");
    let edges = if async_reset {
        vec![(Edge::Pos, clk), (Edge::Neg, rst)]
    } else {
        vec![(Edge::Pos, clk)]
    };
    s.proc_(P::Ff(
        edges,
        vec![St::If(
            v(rst),
            vec![St::Nba(cnt, inc(v(cnt)))],
            vec![St::Nba(cnt, k(0))],
        )],
    ));
    tb(
        &mut s,
        Some(clk),
        &[(1, rst, 0), (12, rst, 1), (62, rst, 0), (72, rst, 1)],
        103,
    );
    s
}

fn designs() -> Vec<(&'static str, Spec)> {
    let mut out: Vec<(&'static str, Spec)> = Vec::new();

    out.push(("counter_sync_reset", rst_counter(false)));
    out.push(("counter_async_reset", rst_counter(true)));

    // pipeline: q1 <= in; c = q1 + 3; q2 <= c; y = q2 ^ q1
    {
        let mut s = Spec::new();
        let clk = s.bit("clk");
        let inp = s.var("inp");
        let q1 = s.var("q1");
        let c = s.var("c");
        let q2 = s.var("q2");
        let y = s.var("y");
        s.proc_(P::Ff(vec![(Edge::Pos, clk)], vec![St::Nba(q1, v(inp))]));
        s.proc_(P::Comb(vec![St::Blk(c, add(v(q1), k(3)))]));
        s.proc_(P::Ff(vec![(Edge::Pos, clk)], vec![St::Nba(q2, v(c))]));
        s.proc_(P::Cont(y, xor(v(q2), v(q1))));
        tb(
            &mut s,
            Some(clk),
            &[(1, inp, 7), (22, inp, 9), (44, inp, 200)],
            83,
        );
        out.push(("pipeline", s));
    }

    // continuous-assign chain declared consumer-first
    {
        let mut s = Spec::new();
        let a = s.var("a");
        let b = s.net("b");
        let c = s.net("c");
        let d = s.net("d");
        let e = s.net("e");
        s.proc_(P::Cont(e, add(v(d), k(1))));
        s.proc_(P::Cont(d, add(v(c), k(1))));
        s.proc_(P::Cont(c, add(v(b), k(1))));
        s.proc_(P::Cont(b, add(v(a), k(1))));
        tb(&mut s, None, &[(1, a, 5), (12, a, 6), (24, a, 250)], 43);
        out.push(("cont_chain_reversed", s));
    }

    // two clock domains and a crossing
    {
        let mut s = Spec::new();
        let ca = s.bit("ca");
        let cb = s.bit("cb");
        let a = s.var("a");
        let b = s.var("b");
        let x = s.var("x");
        s.proc_(P::ClockGen(cb, 10));
        s.proc_(P::Ff(vec![(Edge::Pos, ca)], vec![St::Nba(a, inc(v(a)))]));
        s.proc_(P::Ff(
            vec![(Edge::Pos, cb)],
            vec![St::Nba(b, add(v(b), v(a)))],
        ));
        s.proc_(P::Cont(x, xor(v(a), v(b))));
        tb(&mut s, Some(ca), &[], 103);
        out.push(("two_clock_domains", s));
    }

    // review case: swap through NBA, two always_ff on one clock
    {
        let mut s = Spec::new();
        let clk = s.bit("clk");
        let a = s.var("a");
        let b = s.var("b");
        let go = s.var("go");
        s.proc_(P::Ff(
            vec![(Edge::Pos, clk)],
            vec![St::If(
                v(go),
                vec![St::Nba(a, v(b))],
                vec![St::Nba(a, add(v(a), k(1)))],
            )],
        ));
        s.proc_(P::Ff(
            vec![(Edge::Pos, clk)],
            vec![St::If(
                v(go),
                vec![St::Nba(b, v(a))],
                vec![St::Nba(b, add(v(b), k(2)))],
            )],
        ));
        tb(
            &mut s,
            Some(clk),
            &[(1, go, 0), (32, go, 1), (62, go, 0), (82, go, 1)],
            123,
        );
        out.push(("swap_two_ff_same_clock", s));
    }

    // review case: blocking and NBA to the same variable from two processes in one step
    {
        let mut s = Spec::new();
        let clk = s.bit("clk");
        let x = s.var("x");
        let seen = s.var("seen");
        s.proc_(P::Ff(vec![(Edge::Pos, clk)], vec![St::Blk(x, k(1))]));
        s.proc_(P::Ff(vec![(Edge::Pos, clk)], vec![St::Nba(x, k(2))]));
        s.proc_(P::Ff(
            vec![(Edge::Neg, clk)],
            vec![St::Nba(seen, add(v(seen), v(x)))],
        ));
        tb(&mut s, Some(clk), &[], 63);
        out.push(("blocking_vs_nba_two_procs", s));
    }

    // review case: clocked block reading a comb value computed from another clocked block's NBA
    {
        let mut s = Spec::new();
        let clk = s.bit("clk");
        let q = s.var("q");
        let c = s.var("c");
        let r = s.var("r");
        let r2 = s.var("r2");
        s.proc_(P::Ff(
            vec![(Edge::Pos, clk)],
            vec![St::Nba(q, add(v(q), k(3)))],
        ));
        s.proc_(P::Comb(vec![St::Blk(c, add(v(q), v(q)))]));
        s.proc_(P::Ff(vec![(Edge::Pos, clk)], vec![St::Nba(r, v(c))]));
        s.proc_(P::Ff(vec![(Edge::Neg, clk)], vec![St::Nba(r2, v(c))]));
        tb(&mut s, Some(clk), &[], 83);
        out.push(("clocked_reads_post_nba_comb", s));
    }

    // review case: derived clock driving a second domain in the same time step
    {
        let mut s = Spec::new();
        let clk = s.bit("clk");
        let clk2 = s.bit("clk2");
        let n1 = s.var("n1");
        let n2 = s.var("n2");
        s.proc_(P::Ff(
            vec![(Edge::Pos, clk)],
            vec![St::Nba(clk2, not(v(clk2))), St::Nba(n1, inc(v(n1)))],
        ));
        s.proc_(P::Ff(
            vec![(Edge::Pos, clk2)],
            vec![St::Nba(n2, add(v(n2), v(n1)))],
        ));
        tb(&mut s, Some(clk), &[], 103);
        out.push(("derived_clock_same_step", s));
    }

    // derived clock whose domain reads a comb value of the first domain's state: LRM-racy in the
    // event-driven model, so the scheduler must keep it dynamic (checked in shape.rs)
    {
        let mut s = Spec::new();
        let clk = s.bit("clk");
        let clk2 = s.bit("clk2");
        let n1 = s.var("n1");
        let c = s.var("c");
        let n2 = s.var("n2");
        s.proc_(P::Ff(
            vec![(Edge::Pos, clk)],
            vec![St::Nba(clk2, not(v(clk2))), St::Nba(n1, inc(v(n1)))],
        ));
        s.proc_(P::Cont(c, xor(v(n1), k(0x55))));
        s.proc_(P::Ff(vec![(Edge::Pos, clk2)], vec![St::Nba(n2, v(c))]));
        tb(&mut s, Some(clk), &[], 103);
        out.push(("derived_clock_reads_comb", s));
    }

    // always @* reading its own output
    {
        let mut s = Spec::new();
        let a = s.var("a");
        let x = s.var("x");
        let y = s.var("y");
        s.proc_(P::Star(vec![
            St::Blk(x, or(v(x), v(a))),
            St::Blk(y, add(v(x), k(1))),
        ]));
        tb(&mut s, None, &[(1, a, 1), (12, a, 4), (24, a, 2)], 43);
        out.push(("star_reads_own_output", s));
    }

    // latches
    {
        let mut s = Spec::new();
        let en = s.var("en");
        let d = s.var("d");
        let q = s.var("q");
        s.proc_(P::Latch(vec![St::If(
            v(en),
            vec![St::Blk(q, v(d))],
            vec![],
        )]));
        tb(
            &mut s,
            None,
            &[
                (1, d, 3),
                (2, en, 1),
                (12, d, 9),
                (14, en, 0),
                (21, d, 5),
                (32, en, 1),
            ],
            53,
        );
        out.push(("latch_on_inputs", s));
    }
    {
        let mut s = Spec::new();
        let en = s.var("en");
        let d = s.var("d");
        let dd = s.net("dd");
        let q = s.var("q");
        s.proc_(P::Cont(dd, add(v(d), k(1))));
        s.proc_(P::Latch(vec![St::If(
            v(en),
            vec![St::Blk(q, v(dd))],
            vec![],
        )]));
        tb(
            &mut s,
            None,
            &[
                (1, d, 3),
                (2, en, 1),
                (12, d, 9),
                (14, en, 0),
                (21, d, 5),
                (32, en, 1),
            ],
            53,
        );
        out.push(("latch_on_comb", s));
    }

    // convergent combinational loops
    {
        let mut s = Spec::new();
        let a = s.var("a");
        let p = s.net("p");
        let q = s.net("q");
        // p = a | q ; q = p & 6  (monotone: unique fixed point reachable from 0)
        s.proc_(P::Cont(p, or(v(a), v(q))));
        s.proc_(P::Cont(q, and(v(p), k(6))));
        tb(&mut s, None, &[(1, a, 5), (12, a, 0), (24, a, 3)], 43);
        out.push(("comb_loop_convergent", s));
    }
    {
        let mut s = Spec::new();
        let a = s.var("a");
        let x = s.var("x");
        s.proc_(P::Star(vec![St::Blk(x, or(v(x), v(a)))]));
        tb(&mut s, None, &[(1, a, 1), (12, a, 8)], 33);
        out.push(("comb_self_loop", s));
    }

    // always_comb with if/else and mux
    {
        let mut s = Spec::new();
        let sel = s.var("sel");
        let a = s.var("a");
        let b = s.var("b");
        let y = s.var("y");
        let z = s.var("z");
        s.proc_(P::Comb(vec![St::If(
            v(sel),
            vec![St::Blk(y, add(v(a), v(b)))],
            vec![St::Blk(y, xor(v(a), v(b)))],
        )]));
        s.proc_(P::Comb(vec![St::Blk(
            z,
            mux(cmp(BinOp::Lt, v(a), v(b)), v(a), v(b)),
        )]));
        tb(
            &mut s,
            None,
            &[(1, a, 9), (2, b, 4), (12, sel, 1), (24, a, 2), (34, sel, 0)],
            53,
        );
        out.push(("comb_if_mux", s));
    }

    // shift register
    {
        let mut s = Spec::new();
        let clk = s.bit("clk");
        let din = s.var("din");
        let r: Vec<usize> = (0..4).map(|i| s.var(&format!("r{i}"))).collect();
        s.proc_(P::Ff(vec![(Edge::Pos, clk)], vec![St::Nba(r[0], v(din))]));
        for i in 1..4 {
            s.proc_(P::Ff(
                vec![(Edge::Pos, clk)],
                vec![St::Nba(r[i], v(r[i - 1]))],
            ));
        }
        tb(
            &mut s,
            Some(clk),
            &[(1, din, 1), (12, din, 2), (22, din, 3), (32, din, 4)],
            83,
        );
        out.push(("shift_register", s));
    }

    // private blocking temporary inside a clocked body
    {
        let mut s = Spec::new();
        let clk = s.bit("clk");
        let tmp = s.var("tmp");
        let acc = s.var("acc");
        s.proc_(P::Ff(
            vec![(Edge::Pos, clk)],
            vec![
                St::Blk(tmp, add(v(acc), k(2))),
                St::Nba(acc, xor(v(tmp), k(0x0f))),
            ],
        ));
        tb(&mut s, Some(clk), &[], 63);
        out.push(("private_blocking_temp", s));
    }

    // blocking write observed by another clocked body (race: must stay dynamic)
    {
        let mut s = Spec::new();
        let clk = s.bit("clk");
        let t = s.var("t");
        let r = s.var("r");
        s.proc_(P::Ff(vec![(Edge::Pos, clk)], vec![St::Blk(t, inc(v(t)))]));
        s.proc_(P::Ff(vec![(Edge::Pos, clk)], vec![St::Nba(r, v(t))]));
        tb(&mut s, Some(clk), &[], 63);
        out.push(("blocking_observed_by_other_ff", s));
    }

    // initial / final
    {
        let mut s = Spec::new();
        let x = s.var("x");
        let y = s.var("y");
        let z = s.var("z");
        s.proc_(P::Initial(vec![
            St::Blk(x, k(5)),
            St::Show("init x=%0d", vec![x]),
        ]));
        s.proc_(P::Cont(y, add(v(x), k(1))));
        s.proc_(P::Final(vec![St::Show("final y=%0d z=%0d", vec![y, z])]));
        s.proc_(P::Comb(vec![St::Blk(z, add(v(y), v(y)))]));
        tb(&mut s, None, &[], 23);
        out.push(("initial_final", s));
    }

    // comb with $display is kept dynamic
    {
        let mut s = Spec::new();
        let a = s.var("a");
        let y = s.var("y");
        s.proc_(P::Comb(vec![
            St::Blk(y, add(v(a), k(1))),
            St::Show("comb y=%0d", vec![y]),
        ]));
        tb(&mut s, None, &[(1, a, 4), (12, a, 8)], 33);
        out.push(("comb_display", s));
    }

    // a level-sensitive process that only writes non-blocking is a clocked process on value
    // changes: its result lands one delta after the change, and it fires once at time zero
    {
        let mut s = Spec::new();
        let a = s.var("a");
        let q = s.var("q");
        let r = s.var("r");
        s.proc_(P::Always(
            vec![(Edge::Change, a)],
            vec![St::Nba(q, inc(v(a)))],
        ));
        s.proc_(P::Cont(r, xor(v(q), k(3))));
        tb(
            &mut s,
            None,
            &[(1, a, 4), (7, a, 9), (12, a, 9), (14, a, 2)],
            33,
        );
        out.push(("level_nba_is_change_triggered", s));
    }

    // a shared temporary (module-level loop counter) assigned before it is read
    {
        let mut s = Spec::new();
        let clk = s.bit("clk");
        let i = s.var("i");
        let q = s.var("q");
        let r = s.var("r");
        s.proc_(P::Ff(
            vec![(Edge::Pos, clk)],
            vec![St::Blk(i, add(v(q), k(1))), St::Nba(q, add(v(i), v(i)))],
        ));
        s.proc_(P::Ff(
            vec![(Edge::Pos, clk)],
            vec![St::Blk(i, k(5)), St::Nba(r, add(v(r), v(i)))],
        ));
        tb(&mut s, Some(clk), &[], 43);
        out.push(("shared_temporary", s));
    }

    // several printing clocked bodies: on one clock, on a second clock edge in the same time
    // step, and one reading what another wrote (the print order is the subscription order)
    {
        let mut s = Spec::new();
        let clk = s.bit("clk");
        let clk2 = s.bit("clk2");
        let n = s.var("n");
        let m = s.var("m");
        let o = s.var("o");
        s.proc_(P::Ff(
            vec![(Edge::Pos, clk)],
            vec![St::Nba(n, inc(v(n))), St::Show("n=%0d", vec![n])],
        ));
        s.proc_(P::Ff(
            vec![(Edge::Pos, clk)],
            vec![
                St::Nba(m, add(v(m), v(n))),
                St::Show("m=%0d n=%0d", vec![m, n]),
            ],
        ));
        s.proc_(P::Ff(
            vec![(Edge::Pos, clk2)],
            vec![St::Nba(o, inc(v(o))), St::Show("o=%0d m=%0d", vec![o, m])],
        ));
        s.proc_(P::Ff(
            vec![(Edge::Pos, clk)],
            vec![
                St::Nba(clk2, not(v(clk2))),
                St::Show("clk2=%0d", vec![clk2]),
            ],
        ));
        tb(&mut s, Some(clk), &[], 63);
        out.push(("several_printing_ffs", s));
    }

    // exactly one side-effecting clocked body
    {
        let mut s = Spec::new();
        let clk = s.bit("clk");
        let n = s.var("n");
        s.proc_(P::Ff(
            vec![(Edge::Pos, clk)],
            vec![St::Nba(n, inc(v(n))), St::Show("tick n=%0d", vec![n])],
        ));
        tb(&mut s, Some(clk), &[], 53);
        out.push(("one_printing_ff", s));
    }

    // two side-effecting clocked bodies
    {
        let mut s = Spec::new();
        let clk = s.bit("clk");
        let n = s.var("n");
        let m = s.var("m");
        s.proc_(P::Ff(
            vec![(Edge::Pos, clk)],
            vec![St::Nba(n, inc(v(n))), St::Show("A n=%0d", vec![n])],
        ));
        s.proc_(P::Ff(
            vec![(Edge::Pos, clk)],
            vec![St::Nba(m, add(v(m), k(2))), St::Show("B m=%0d", vec![m])],
        ));
        tb(&mut s, Some(clk), &[], 43);
        out.push(("two_printing_ffs", s));
    }

    // posedge and negedge bodies on one clock
    {
        let mut s = Spec::new();
        let clk = s.bit("clk");
        let p = s.var("p");
        let n = s.var("n");
        let d = s.var("d");
        s.proc_(P::Ff(vec![(Edge::Pos, clk)], vec![St::Nba(p, inc(v(p)))]));
        s.proc_(P::Ff(
            vec![(Edge::Neg, clk)],
            vec![St::Nba(n, add(v(n), v(p)))],
        ));
        s.proc_(P::Cont(d, add(v(p), v(n))));
        tb(&mut s, Some(clk), &[], 73);
        out.push(("pos_and_neg_edge", s));
    }

    // enable register
    {
        let mut s = Spec::new();
        let clk = s.bit("clk");
        let en = s.var("en");
        let d = s.var("d");
        let q = s.var("q");
        s.proc_(P::Ff(
            vec![(Edge::Pos, clk)],
            vec![St::If(v(en), vec![St::Nba(q, v(d))], vec![])],
        ));
        tb(
            &mut s,
            Some(clk),
            &[(1, d, 3), (12, en, 1), (22, d, 8), (32, en, 0), (42, d, 1)],
            63,
        );
        out.push(("enable_register", s));
    }

    // fan-out of one register
    {
        let mut s = Spec::new();
        let clk = s.bit("clk");
        let r = s.var("r");
        let o: Vec<usize> = (0..8).map(|i| s.net(&format!("o{i}"))).collect();
        s.proc_(P::Ff(
            vec![(Edge::Pos, clk)],
            vec![St::Nba(r, add(v(r), k(7)))],
        ));
        for (i, x) in o.iter().enumerate() {
            s.proc_(P::Cont(*x, add(v(r), k(i as u8))));
        }
        tb(&mut s, Some(clk), &[], 43);
        out.push(("fanout", s));
    }

    // gated clock from a comb expression of the clock and an enable
    {
        let mut s = Spec::new();
        let clk = s.bit("clk");
        let en = s.var("en");
        let g = s.bit("g");
        let q = s.var("q");
        s.proc_(P::Cont(g, and(v(clk), v(en))));
        s.proc_(P::Ff(vec![(Edge::Pos, g)], vec![St::Nba(q, inc(v(q)))]));
        tb(
            &mut s,
            Some(clk),
            &[(1, en, 1), (32, en, 0), (52, en, 1)],
            83,
        );
        out.push(("gated_clock", s));
    }

    // input port driven by the testbench feeding comb
    {
        let mut s = Spec::new();
        let i = s.input("i");
        let a = s.net("a");
        let b = s.net("b");
        s.proc_(P::Cont(a, add(v(i), k(1))));
        s.proc_(P::Cont(b, add(v(a), k(1))));
        tb(&mut s, None, &[(1, i, 1), (12, i, 20), (24, i, 255)], 43);
        out.push(("input_port_comb", s));
    }

    // data processed by a clocked body and a latch-free ring of registers
    {
        let mut s = Spec::new();
        let clk = s.bit("clk");
        let a = s.var("a");
        let b = s.var("b");
        let c = s.var("c");
        s.proc_(P::Ff(
            vec![(Edge::Pos, clk)],
            vec![St::Nba(a, add(v(c), k(1)))],
        ));
        s.proc_(P::Ff(
            vec![(Edge::Pos, clk)],
            vec![St::Nba(b, xor(v(a), k(0xaa)))],
        ));
        s.proc_(P::Ff(vec![(Edge::Pos, clk)], vec![St::Nba(c, v(b))]));
        tb(&mut s, Some(clk), &[], 73);
        out.push(("register_ring", s));
    }

    // timed process mixed with static logic: a delayed update
    {
        let mut s = Spec::new();
        let a = s.var("a");
        let y = s.net("y");
        s.proc_(P::Cont(y, add(v(a), k(10))));
        s.proc_(P::Initial(vec![St::Blk(a, k(1))]));
        tb(&mut s, None, &[(2, a, 7), (14, a, 9)], 33);
        out.push(("initial_then_stimulus", s));
    }

    // two-stage pipeline with combinational logic between and after the registers
    {
        let mut s = Spec::new();
        let clk = s.bit("clk");
        let i = s.var("i");
        let a = s.net("a");
        let r1 = s.var("r1");
        let b = s.net("b");
        let r2 = s.var("r2");
        let o = s.net("o");
        s.proc_(P::Cont(a, xor(v(i), k(0x5a))));
        s.proc_(P::Ff(vec![(Edge::Pos, clk)], vec![St::Nba(r1, v(a))]));
        s.proc_(P::Cont(b, add(v(r1), v(r1))));
        s.proc_(P::Ff(vec![(Edge::Pos, clk)], vec![St::Nba(r2, v(b))]));
        s.proc_(P::Cont(o, and(v(r2), k(0x7f))));
        tb(
            &mut s,
            Some(clk),
            &[(1, i, 3), (12, i, 9), (24, i, 200)],
            53,
        );
        out.push(("comb_between_registers", s));
    }

    // a mux-selected accumulator with a comb flag
    {
        let mut s = Spec::new();
        let clk = s.bit("clk");
        let sel = s.var("sel");
        let acc = s.var("acc");
        let f = s.net("f");
        s.proc_(P::Cont(f, cmp(BinOp::Eq, v(acc), k(0))));
        s.proc_(P::Ff(
            vec![(Edge::Pos, clk)],
            vec![St::If(
                v(sel),
                vec![St::Nba(acc, add(v(acc), k(3)))],
                vec![St::Nba(acc, xor(v(acc), v(f)))],
            )],
        ));
        tb(
            &mut s,
            Some(clk),
            &[(1, sel, 1), (22, sel, 0), (42, sel, 1)],
            63,
        );
        out.push(("mux_accumulator", s));
    }

    // two registers in different domains feeding one comb sum
    {
        let mut s = Spec::new();
        let ca = s.bit("ca");
        let cb = s.bit("cb");
        let a = s.var("a");
        let b = s.var("b");
        let y = s.net("y");
        s.proc_(P::Ff(vec![(Edge::Pos, ca)], vec![St::Nba(a, inc(v(a)))]));
        s.proc_(P::Ff(
            vec![(Edge::Neg, cb)],
            vec![St::Nba(b, add(v(b), k(2)))],
        ));
        s.proc_(P::Cont(y, add(v(a), v(b))));
        tb(&mut s, Some(ca), &[], 53);
        out.push(("sum_of_two_domains", s));
    }

    // a logically acyclic ready/valid loop and a NOR latch, driven through every input combination
    {
        let (mut s, src, _) = ready_valid_loop();
        let mut sets = Vec::new();
        let mut cur = [0u8; 4];
        for i in 0..16u64 {
            for (j, off) in [1u64, 2, 4, 6].into_iter().enumerate() {
                let bit = ((i >> j) & 1) as u8;
                if cur[j] != bit {
                    cur[j] = bit;
                    sets.push((10 * i + off, src[j], bit));
                }
            }
        }
        tb(&mut s, None, &sets, 163);
        out.push(("ready_valid_loop", s));
    }
    {
        let (mut s, src, _) = nor_latch_loop();
        // set, hold, reset, hold, both, release one (the latch remembers), release both
        let sets = [
            (1, src[0], 1),
            (12, src[0], 0),
            (21, src[1], 1),
            (32, src[1], 0),
            (41, src[0], 1),
            (42, src[1], 1),
            (52, src[0], 0),
            (62, src[1], 0),
        ];
        tb(&mut s, None, &sets, 73);
        out.push(("nor_latch_loop", s));
    }
    {
        // a unit-level loop that is a bit-level chain, with a stateful member off the feedback
        // paths (`shape.rs`): the cut-down loop is static; `sel` clear keeps the old `u`
        let mut s = Spec::new();
        let y = s.var("y");
        let x = s.net("x");
        s.proc_(P::Cont(x, inc(v(y))));
        let sel = s.var("sel");
        let t = s.var("t");
        let u = s.var("u");
        s.proc_(P::Star(vec![St::Blk(t, v(u))]));
        s.proc_(P::Comb(vec![St::If(
            v(sel),
            vec![St::Slc(u, 0, 4, v(x)), St::Slc(u, 4, 4, v(t))],
            vec![],
        )]));
        let sets = [
            (1, sel, 1),
            (2, y, 3),
            (11, y, 9),
            (22, sel, 0),
            (24, y, 5),
            (31, y, 7),
            (41, sel, 1),
            (52, y, 12),
            (61, sel, 0),
            (62, y, 1),
        ];
        tb(&mut s, None, &sets, 73);
        out.push(("stateful_member_off_feedback", s));
    }
    out
}

#[test]
fn sched_equals_interp() {
    let ds = designs();
    assert!(ds.len() >= 25, "only {} designs", ds.len());
    let mut static_units = 0usize;
    for (name, spec) in &ds {
        let b = build(spec);
        let (s, o) = same(name, &b);
        assert_eq!(o.status, ExitStatus::Finish, "{name}");
        assert!(o.out.contains("end "), "{name}: no final print\n{}", o.out);
        let (dynamic, total) = s.counts();
        static_units += total - dynamic;
    }
    println!(
        "sched_equals_interp: {} designs, {} static units",
        ds.len(),
        static_units
    );
    // vacuity guard: scheduled mode must actually have scheduled something
    assert!(
        static_units >= 60,
        "only {static_units} statically scheduled units"
    );
}

#[test]
fn equiv_designs_are_not_all_dynamic() {
    // per-design guard: these designs consist of nothing the rule excludes
    for (name, spec) in designs() {
        if !matches!(
            name,
            "counter_sync_reset"
                | "counter_async_reset"
                | "pipeline"
                | "cont_chain_reversed"
                | "two_clock_domains"
                | "swap_two_ff_same_clock"
                | "shift_register"
                | "fanout"
                | "pos_and_neg_edge"
        ) {
            continue;
        }
        let b = build(&spec);
        let (_, s) = sched_of(&b.d);
        let ds = &s;
        // the only dynamic processes are clock generators and the testbench
        assert!(
            ds.dynamic.iter().all(|d| d.reasons.iter().all(|r| matches!(
                r,
                carc_schedule::DynReason::Timed | carc_schedule::DynReason::Suspends
            ))),
            "{name}: dynamic: {:?}",
            ds.dynamic
        );
        assert!(ds.dynamic.len() < b.procs.len(), "{name}: nothing static");
    }
}

// ---------------------------------------------------------------- DIDNOTCONVERGE

fn oscillator() -> Spec {
    // a = ~b ; b = a   (an odd ring: no fixed point)
    let mut s = Spec::new();
    let a = s.net("a");
    let b = s.net("b");
    s.proc_(P::Cont(a, not(v(b))));
    s.proc_(P::Cont(b, v(a)));
    tb(&mut s, None, &[], 13);
    s
}

#[test]
fn didnotconverge_true_oscillating_loop() {
    let b = build(&oscillator());
    let a = analysis(&b.d);
    let so = SchedOptions {
        converge_limit: 100,
        ..SchedOptions::default()
    };
    let s = schedule(&b.d, &a, &so);
    let ds = &s;
    assert!(
        ds.comb
            .iter()
            .any(|c| matches!(c, carc_schedule::CombStep::Loop { units: us, .. } if us.len() == 2)),
        "expected a two-unit settle loop, got {:?}",
        ds.comb
    );
    let out = run_sched(&b.d, RtOptions::default(), s);
    match out.status {
        ExitStatus::Error(m) => {
            assert!(
                m.contains("DIDNOTCONVERGE") && m.contains("--converge-limit") && m.contains("100"),
                "{m}"
            );
        }
        o => panic!("expected DIDNOTCONVERGE, got {o:?}"),
    }
    // the default (event-driven) mode has no iteration bound; it fails on its activation limit
    let o = run_default(
        &b.d,
        RtOptions {
            max_activations: 10_000,
            ..RtOptions::default()
        },
    );
    assert!(matches!(o.status, ExitStatus::Error(_)), "{:?}", o.status);
}
