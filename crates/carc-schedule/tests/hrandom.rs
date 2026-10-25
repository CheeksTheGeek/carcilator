// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Seeded randomized differential test over *hierarchies*: a top Definition instantiates leaf
//! Definitions (combinational, registered, mixed) and a wrapper Definition that has children of
//! its own, some of them several times, with inputs driven by random expressions over earlier
//! outputs and outputs read by top-level logic. Scheduled and default mode must agree on output,
//! exit status and final state. Connections only read earlier outputs, so the design is acyclic
//! (cross-instance loops have their own test in `hier.rs`).
mod common;
use carc_interp::ExitStatus;
use carc_ir::{BinOp, Edge};
use common::hier::*;
use common::*;

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() >> 11) as usize % n
    }
    fn chance(&mut self, pct: usize) -> bool {
        self.below(100) < pct
    }
    fn pick<'a, T>(&mut self, xs: &'a [T]) -> &'a T {
        &xs[self.below(xs.len())]
    }
}

fn expr(r: &mut Rng, vars: &[usize], depth: u32) -> E {
    if depth == 0 || r.chance(30) {
        return if vars.is_empty() || r.chance(15) {
            k(r.below(256) as u8)
        } else {
            v(*r.pick(vars))
        };
    }
    let a = expr(r, vars, depth - 1);
    let b = expr(r, vars, depth - 1);
    match r.below(6) {
        0 => add(a, b),
        1 => xor(a, b),
        2 => and(a, b),
        3 => or(a, b),
        4 => not(a),
        _ => bin(BinOp::Sub, a, b),
    }
}

/// `o = f(a, b)`: ports `a`=0 `b`=1 `o`=2.
fn comb2(r: &mut Rng) -> HDef {
    let mut s = Spec::new();
    let a = s.input("a");
    let b = s.input("b");
    let o = s.net("o");
    let e = expr(r, &[a, b], 2);
    if r.chance(50) {
        s.proc_(P::Cont(o, e));
    } else {
        // an always_comb writing a variable that a continuous assign then exports
        let t = s.var("t");
        s.proc_(P::Comb(vec![St::Blk(t, e)]));
        s.proc_(P::Cont(o, v(t)));
    }
    HDef::new("comb2", s)
}

/// `cnt <= cnt + f(a)` on `clk`; `o = cnt`: ports `clk`=0 `a`=1 `o`=3 (`cnt`=2).
fn reg1(r: &mut Rng) -> HDef {
    let mut s = Spec::new();
    let clk = s.input("clk");
    let a = s.input("a");
    let cnt = s.var("cnt");
    let o = s.net("o");
    let e = expr(r, &[a, cnt], 1);
    s.proc_(P::Ff(vec![(Edge::Pos, clk)], vec![St::Nba(cnt, e)]));
    s.proc_(P::Cont(o, v(cnt)));
    HDef::new("reg1", s)
}

/// Comb output feeding a register, and a mixed output: ports `clk`=0 `a`=1 `o`=2 `p`=4.
fn mixed(r: &mut Rng) -> HDef {
    let mut s = Spec::new();
    let clk = s.input("clk");
    let a = s.input("a");
    let o = s.net("o");
    let q = s.var("q");
    let p = s.net("p");
    let e = expr(r, &[a], 2);
    s.proc_(P::Cont(o, e));
    s.proc_(P::Ff(vec![(Edge::Pos, clk)], vec![St::Nba(q, v(o))]));
    s.proc_(P::Cont(p, xor(v(q), v(a))));
    HDef::new("mixed", s)
}

/// A wrapper with children of its own: ports `clk`=0 `a`=1 `o`=2.
fn wrap(r: &mut Rng, c2: usize, r1: usize) -> HDef {
    let mut s = Spec::new();
    let clk = s.input("clk");
    let a = s.input("a");
    let o = s.net("o");
    let m = s.net("m");
    let n = s.net("n");
    s.proc_(P::Cont(o, add(v(m), v(n))));
    let mut h = HDef::new("wrap", s);
    h.kid(
        c2,
        "k0",
        vec![
            Conn::In(0, v(a)),
            Conn::In(1, k(r.below(256) as u8)),
            Conn::Out(2, m),
        ],
    );
    h.kid(
        r1,
        "k1",
        vec![Conn::In(0, v(clk)), Conn::In(1, v(m)), Conn::Out(3, n)],
    );
    h
}

fn gen_h(seed: u64) -> (Vec<HDef>, usize) {
    let mut r = Rng(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
    for _ in 0..4 {
        r.next();
    }
    // Definitions: 1 comb2, 2 reg1, 3 mixed, 4 wrap (children: comb2 = 1, reg1 = 2)
    let defs_tail = vec![comb2(&mut r), reg1(&mut r), mixed(&mut r)];
    let wrapper = wrap(&mut r, 1, 2);

    let mut s = Spec::new();
    let clk = s.bit("clk");
    s.proc_(P::ClockGen(clk, 5));
    let nin = 1 + r.below(2);
    let inputs: Vec<usize> = (0..nin).map(|i| s.var(&format!("in{i}"))).collect();
    // net handles for kid outputs are created up front, in dependency (creation) order
    let nkids = 2 + r.below(5);
    let mut readable = inputs.clone();
    let mut kids: Vec<(usize, Vec<Conn>)> = Vec::new();
    for i in 0..nkids {
        let which = *r.pick(&[1usize, 1, 2, 3, 4]);
        let mut conns = Vec::new();
        match which {
            1 => {
                conns.push(Conn::In(0, expr(&mut r, &readable, 2)));
                conns.push(Conn::In(1, expr(&mut r, &readable, 1)));
                let o = s.net(&format!("k{i}o"));
                conns.push(Conn::Out(2, o));
                readable.push(o);
            }
            2 => {
                conns.push(Conn::In(0, v(clk)));
                conns.push(Conn::In(1, expr(&mut r, &readable, 2)));
                let o = s.net(&format!("k{i}o"));
                conns.push(Conn::Out(3, o));
                readable.push(o);
            }
            3 => {
                conns.push(Conn::In(0, v(clk)));
                conns.push(Conn::In(1, expr(&mut r, &readable, 2)));
                let o = s.net(&format!("k{i}o"));
                conns.push(Conn::Out(2, o));
                let p = s.net(&format!("k{i}p"));
                conns.push(Conn::Out(4, p));
                readable.push(o);
                readable.push(p);
            }
            _ => {
                conns.push(Conn::In(0, v(clk)));
                conns.push(Conn::In(1, expr(&mut r, &readable, 2)));
                let o = s.net(&format!("k{i}o"));
                conns.push(Conn::Out(2, o));
                readable.push(o);
            }
        }
        kids.push((which, conns));
    }
    // top-level logic reading kid outputs: a comb net and a register
    let z = s.net("z");
    s.proc_(P::Cont(z, expr(&mut r, &readable, 2)));
    readable.push(z);
    let tr = s.var("tr");
    s.proc_(P::Ff(
        vec![(Edge::Pos, clk)],
        vec![St::Nba(tr, expr(&mut r, &readable, 2))],
    ));
    // stimulus away from clock edges (period 10, posedge at 5, 15, ...)
    let end = 43u64;
    let mut ev: Vec<(u64, u8, S)> = Vec::new();
    for _ in 0..(2 + r.below(8)) {
        let t = loop {
            let t = 1 + r.below(end as usize - 4) as u64;
            if matches!(t % 5, 1 | 2 | 4) {
                break t;
            }
        };
        let var = *r.pick(&inputs);
        ev.push((t, 0, S::Set(var, r.below(256) as u8)));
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
    let mut top = HDef::new("top", s);
    for (i, (which, conns)) in kids.into_iter().enumerate() {
        top.kid(which, Box::leak(format!("u{i}").into_boxed_str()), conns);
    }
    let mut all = vec![top];
    all.extend(defs_tail);
    all.push(wrapper);
    (all, 0)
}

const CASES: u64 = 300;

#[test]
fn random_hierarchies_scheduled_equals_default() {
    let (mut stat, mut total, mut with_clocked, mut nonstim_dyn) = (0usize, 0usize, 0usize, 0usize);
    for seed in 1..=CASES {
        let (defs, top) = gen_h(seed);
        let b = build_h(&defs, top);
        let (s, o) = same_h(&format!("seed {seed}"), &b);
        assert_eq!(o.status, ExitStatus::Finish, "seed {seed}");
        let (d, t) = s.counts();
        stat += t - d;
        total += t;
        with_clocked += usize::from(!s.clocked.is_empty());
        // everything except the clock generator and the testbench must have been scheduled
        nonstim_dyn += s
            .dynamic
            .iter()
            .filter(|u| {
                !u.reasons.iter().all(|r| {
                    matches!(
                        r,
                        carc_schedule::DynReason::Timed | carc_schedule::DynReason::Suspends
                    )
                })
            })
            .count();
    }
    println!(
        "random_hierarchies: {CASES} cases, {stat}/{total} units static, {with_clocked} with \
         clocked groups, {nonstim_dyn} units dynamic for a reason other than timing"
    );
    assert!(stat * 10 > total * 7, "{stat}/{total}");
    assert!(with_clocked > CASES as usize / 2);
    assert_eq!(nonstim_dyn, 0, "hierarchy must not demote anything");
}
