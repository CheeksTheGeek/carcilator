// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Seeded randomized differential test: random designs (registers on several clocks including a
//! derived one, comb logic as assigns / always_comb / always @*, latches, initial blocks, a
//! printing register, occasional conflicting writers and a gated clock) must behave identically
//! in the default and the scheduled mode.
//!
//! Generated designs obey the preconditions of the equivalence rule (acyclic or monotone comb
//! logic; testbench stimulus away from clock edges) but are otherwise unconstrained: the
//! scheduler has to detect racy shapes itself and keep them dynamic.
mod common;
use carc_interp::ExitStatus;
use carc_ir::{BinOp, Edge};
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
        return if vars.is_empty() || r.chance(20) {
            k(r.below(256) as u8)
        } else {
            v(*r.pick(vars))
        };
    }
    let a = expr(r, vars, depth - 1);
    let b = expr(r, vars, depth - 1);
    match r.below(8) {
        0 => add(a, b),
        1 => xor(a, b),
        2 => and(a, b),
        3 => or(a, b),
        4 => not(a),
        5 => cmp(*r.pick(&[BinOp::Lt, BinOp::Eq, BinOp::Ne]), a, b),
        6 => mux(a, b, expr(r, vars, depth - 1)),
        _ => bin(BinOp::Sub, a, b),
    }
}

pub fn gen_spec(seed: u64) -> Spec {
    let mut r = Rng(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
    for _ in 0..4 {
        r.next();
    }
    let mut s = Spec::new();
    // clocks
    let clk = s.bit("clk");
    s.proc_(P::ClockGen(clk, 5));
    let mut clocks = vec![clk];
    if r.chance(40) {
        let c2 = s.bit("clk_b");
        s.proc_(P::ClockGen(c2, 10));
        clocks.push(c2);
    }
    // inputs driven by the testbench
    let nin = 1 + r.below(2);
    let inputs: Vec<usize> = (0..nin).map(|i| s.var(&format!("in{i}"))).collect();
    // registers, one writer each (reserved first so logic can read them)
    let nreg = 1 + r.below(4);
    let regs: Vec<usize> = (0..nreg).map(|i| s.var(&format!("r{i}"))).collect();
    let mut derived = None;
    if r.chance(35) {
        let d = s.bit("dclk");
        derived = Some(d);
    }
    // combinational signals in dependency order
    let ncomb = r.below(6);
    #[derive(Clone, Copy)]
    enum CK {
        Cont,
        Comb,
        Star,
    }
    let mut comb_vars: Vec<(usize, CK)> = Vec::new();
    for i in 0..ncomb {
        let kind = *r.pick(&[CK::Cont, CK::Comb, CK::Star]);
        let id = if matches!(kind, CK::Cont) {
            s.net(&format!("w{i}"))
        } else {
            s.var(&format!("c{i}"))
        };
        comb_vars.push((id, kind));
    }
    // initial block value
    let init_var = if r.chance(20) {
        Some(s.var("iv"))
    } else {
        None
    };
    if let Some(iv) = init_var {
        s.proc_(P::Initial(vec![St::Blk(iv, k(r.below(256) as u8))]));
    }
    // comb logic: reads inputs, registers, the initial value and *earlier* comb vars
    let mut readable: Vec<usize> = inputs.iter().chain(regs.iter()).copied().collect();
    if let Some(iv) = init_var {
        readable.push(iv);
    }
    for (id, kind) in comb_vars.clone() {
        let e = expr(&mut r, &readable, 2);
        match kind {
            CK::Cont => {
                s.proc_(P::Cont(id, e));
            }
            CK::Comb => {
                let st = if r.chance(40) {
                    let c = expr(&mut r, &readable, 1);
                    let alt = expr(&mut r, &readable, 1);
                    vec![St::If(c, vec![St::Blk(id, e)], vec![St::Blk(id, alt)])]
                } else {
                    vec![St::Blk(id, e)]
                };
                s.proc_(P::Comb(st));
            }
            CK::Star => {
                s.proc_(P::Star(vec![St::Blk(id, e)]));
            }
        }
        readable.push(id);
    }
    // gated clock from the base clock and an input bit
    let mut gated = None;
    if r.chance(15) {
        let g = s.bit("gclk");
        s.proc_(P::Cont(g, and(v(clk), v(inputs[0]))));
        gated = Some(g);
    }
    // a monotone comb loop on fresh nets
    if r.chance(10) {
        let p = s.net("lp");
        let q = s.net("lq");
        let a = *r.pick(&readable);
        let m = r.below(256) as u8;
        s.proc_(P::Cont(p, or(v(a), v(q))));
        s.proc_(P::Cont(q, and(v(p), k(m))));
        readable.push(p);
        readable.push(q);
    }
    // latch
    if r.chance(15) {
        let q = s.var("lat");
        let en = expr(&mut r, &readable, 1);
        let d = expr(&mut r, &readable, 1);
        s.proc_(P::Latch(vec![St::If(en, vec![St::Blk(q, d)], vec![])]));
        readable.push(q);
    }
    // registers
    let mut clock_choices = clocks.clone();
    if let Some(d) = derived {
        clock_choices.push(d);
    }
    if let Some(g) = gated {
        clock_choices.push(g);
    }
    let printer = if r.chance(15) {
        Some(r.below(nreg))
    } else {
        None
    };
    let mut rst = None;
    if r.chance(30) {
        let rr = s.bit("rst_n");
        s.watch.push(rr);
        rst = Some(rr);
    }
    for (i, reg) in regs.iter().enumerate() {
        let c = *r.pick(&clock_choices);
        let edge = if r.chance(20) { Edge::Neg } else { Edge::Pos };
        let mut edges = vec![(edge, c)];
        let e = expr(&mut r, &readable, 2);
        let mut body = vec![St::Nba(*reg, e)];
        if r.chance(30) {
            let cnd = expr(&mut r, &readable, 1);
            body = vec![St::If(cnd, body, vec![])];
        }
        if let Some(rr) = rst {
            if r.chance(50) {
                edges.push((Edge::Neg, rr));
            }
            body = vec![St::If(v(rr), body, vec![St::Nba(*reg, k(0))])];
        }
        if printer == Some(i) {
            body.push(St::Show("prn r=%0d", vec![*reg]));
        }
        s.proc_(P::Ff(edges, body));
    }
    if let Some(d) = derived {
        let c = *r.pick(&clocks);
        s.proc_(P::Ff(vec![(Edge::Pos, c)], vec![St::Nba(d, not(v(d)))]));
    }
    // conflicting extra writer
    if r.chance(6) {
        let reg = *r.pick(&regs);
        let e = expr(&mut r, &readable, 1);
        let st = if r.chance(50) {
            St::Nba(reg, e)
        } else {
            St::Blk(reg, e)
        };
        s.proc_(P::Ff(vec![(Edge::Pos, clk)], vec![st]));
    }
    // a clocked body with a private blocking temp
    if r.chance(20) {
        let t = s.var("tmp");
        let o = s.var("tmpo");
        let e = expr(&mut r, &readable, 2);
        let c = *r.pick(&clocks);
        s.proc_(P::Ff(
            vec![(Edge::Pos, c)],
            vec![St::Blk(t, e), St::Nba(o, xor(v(t), k(0x3c)))],
        ));
    }
    // stimulus
    let mut sets: Vec<(u64, usize, u8)> = Vec::new();
    let end = 3 + 5 * (6 + r.below(10)) as u64 / 5 * 5; // 5k+3
    let end = end - end % 5 + 3;
    let nsets = 2 + r.below(8);
    for _ in 0..nsets {
        let t = loop {
            let t = 1 + r.below(end as usize - 4) as u64;
            if matches!(t % 5, 1 | 2 | 4) {
                break t;
            }
        };
        let var = if let Some(rr) = rst {
            if r.chance(25) { rr } else { *r.pick(&inputs) }
        } else {
            *r.pick(&inputs)
        };
        let val = if s.vars[var].1 == 1 {
            r.below(2) as u8
        } else {
            r.below(256) as u8
        };
        sets.push((t, var, val));
    }
    if let Some(rr) = rst {
        sets.push((1, rr, 0));
        sets.push((7, rr, 1));
    }
    sets.sort();
    let mut ev: Vec<(u64, u8, S)> = sets
        .into_iter()
        .map(|(t, v, x)| (t, 0, S::Set(v, x)))
        .collect();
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
    s.watch = (0..s.vars.len()).collect();
    s
}

const CASES: u64 = 700;

#[test]
fn random_differential() {
    let mut static_units = 0usize;
    let mut total_units = 0usize;
    let mut with_clocked = 0usize;
    let mut dyn_cases = 0usize;
    let mut settled_cases = 0usize;
    for seed in 1..=CASES {
        let spec = gen_spec(seed);
        let b = build(&spec);
        // A design with a unit that is static only by the settle rule (a latch or loop fed by
        // comb logic) has several legal executions, and the event-ordered interpreter picks
        // another than the schedule (`docs/spikes/v8-settle.md`, seed 403): only the scheduled
        // run is checked, for finishing.
        let (_, probe) = sched_of(&b.d);
        let (s, o) = if probe.settled.is_empty() {
            same(&format!("seed {seed}"), &b)
        } else {
            settled_cases += 1;
            let o = run_sched(&b.d, carc_interp::RtOptions::default(), probe.clone());
            (probe, o)
        };
        assert_eq!(o.status, ExitStatus::Finish, "seed {seed}");
        let (d, t) = s.counts();
        static_units += t - d;
        total_units += t;
        dyn_cases += usize::from(d > 2);
        with_clocked += usize::from(!s.clocked.is_empty());
    }
    println!(
        "random_differential: {CASES} cases, {static_units}/{total_units} units static, \
         {with_clocked} cases with clocked groups, {dyn_cases} with extra dynamic units, \
         {settled_cases} with settled units"
    );
    assert!(
        settled_cases > 0,
        "the generator never makes a settled unit"
    );
    // vacuity guards: the generator must exercise both partitions
    // every case has a clock generator and a testbench (inherently dynamic, ~25% of units) and the
    // generator plants racy shapes whose cascades are also dynamic; ~49% static at 20000 cases
    assert!(
        static_units * 5 > total_units * 2,
        "{static_units}/{total_units}"
    );
    assert!(with_clocked > CASES as usize / 2);
    assert!(dyn_cases > 20, "{dyn_cases} cases kept racy shapes dynamic");
}

/// Debug aid: `SEED=376 cargo test -p carc-schedule --test random dump_seed -- --ignored --nocapture`.
#[test]
#[ignore]
fn dump_seed() {
    let seed: u64 = std::env::var("SEED")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(1);
    let spec = gen_spec(seed);
    println!("{spec:#?}");
    let b = build(&spec);
    let (_, s) = sched_of(&b.d);
    println!("{:#?}", s.dynamic);
}

#[test]
#[ignore]
fn reason_histogram() {
    let mut h: std::collections::BTreeMap<String, usize> = Default::default();
    for seed in 1..=CASES {
        let b = build(&gen_spec(seed));
        let (_, s) = sched_of(&b.d);
        for d in &s.dynamic {
            *h.entry(format!("{:?}", d.reasons)).or_default() += 1;
        }
    }
    let mut v: Vec<_> = h.into_iter().collect();
    v.sort_by_key(|x| std::cmp::Reverse(x.1));
    for (k, n) in v.iter().take(25) {
        println!("{n:6} {k}");
    }
}
