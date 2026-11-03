// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! `flatten` (instance inlining): the flattened design must behave exactly like the hierarchy in
//! the reference interpreter, for random hierarchies with aliased ports (also chained through a
//! wrapper), child `initial`/`final` blocks that print `%m`, parent references (`Up(1)`) and
//! several instances of one Definition.
mod common;
use carc_interp::ExitStatus;
use carc_ir::{BinOp, Edge, Idx};
use carc_schedule::flatten::flatten;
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
}

fn expr(r: &mut Rng, vars: &[usize], depth: u32) -> E {
    if depth == 0 || r.below(100) < 30 {
        return if vars.is_empty() || r.below(100) < 15 {
            k(r.below(256) as u8)
        } else {
            v(vars[r.below(vars.len())])
        };
    }
    let a = expr(r, vars, depth - 1);
    let b = expr(r, vars, depth - 1);
    match r.below(4) {
        0 => add(a, b),
        1 => xor(a, b),
        2 => bin(BinOp::Sub, a, b),
        _ => and(a, b),
    }
}

/// Definition 1: `o = f(a, b)`; ports a=0 b=1 o=2.
fn comb2(r: &mut Rng) -> HDef {
    let mut s = Spec::new();
    let a = s.input("a");
    let b = s.input("b");
    let o = s.net("o");
    let e = expr(r, &[a, b], 2);
    s.proc_(P::Cont(o, e));
    HDef::new("comb2", s)
}

/// Definition 2: a child whose port `p` is an alias of a parent variable; it writes it on `clk`,
/// has an `initial`/`final` printing `%m`. Ports clk=0 p=1 cnt=2 q=3.
fn aliasy(r: &mut Rng) -> HDef {
    let mut s = Spec::new();
    let clk = s.input("clk");
    let p = s.input("p");
    let cnt = s.var("cnt");
    let q = s.net("q");
    s.proc_(P::Ff(
        vec![(Edge::Pos, clk)],
        vec![St::Nba(cnt, add(v(cnt), expr(r, &[p], 1)))],
    ));
    s.proc_(P::Cont(q, xor(v(cnt), v(p))));
    s.proc_(P::Initial(vec![
        St::Blk(cnt, k(r.below(200) as u8)),
        St::Show("init %m cnt=%0d", vec![cnt]),
    ]));
    s.proc_(P::Final(vec![St::Show("final %m cnt=%0d", vec![cnt])]));
    HDef::new("aliasy", s)
}

/// Definition 3: a wrapper whose port `w` aliases a top variable and is aliased by its own child.
/// Ports clk=0 w=1 o=2 m=3.
fn wrap2() -> HDef {
    let mut s = Spec::new();
    let clk = s.input("clk");
    let w = s.input("w");
    let o = s.net("o");
    let m = s.net("m");
    s.proc_(P::Cont(o, add(v(m), v(w))));
    let mut h = HDef::new("wrap2", s);
    h.kid(
        2,
        "inner",
        vec![Conn::In(0, v(clk)), Conn::Alias(1, w), Conn::Out(3, m)],
    );
    h
}

/// Definition 4: reads a variable of its parent (`Up(1)`, variable 1 of the top) and a
/// per-instance `initial` that prints `%m`. Ports a=0 o=1.
fn upper() -> HDef {
    let mut s = Spec::new();
    let a = s.input("a");
    let o = s.net("o");
    let t = s.var("t");
    s.proc_(P::Cont(o, add(E::Up(1), v(a))));
    s.proc_(P::Initial(vec![
        St::Blk(t, add(E::Up(1), k(3))),
        St::Show("up %m %0d", vec![t]),
    ]));
    HDef::new("upper", s)
}

fn gen_h(seed: u64) -> Vec<HDef> {
    let mut r = Rng(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
    for _ in 0..4 {
        r.next();
    }
    let defs_tail = vec![comb2(&mut r), aliasy(&mut r), wrap2(), upper()];
    let mut s = Spec::new();
    let clk = s.bit("clk");
    s.proc_(P::ClockGen(clk, 5));
    let ins: Vec<usize> = (0..2).map(|i| s.var(&format!("in{i}"))).collect();
    let mut readable = ins.clone();
    let nkids = 2 + r.below(4);
    let mut kids: Vec<(usize, Vec<Conn>)> = Vec::new();
    for i in 0..nkids {
        // the last kid is always an `upper` (every Definition lowered needs a parent for `Up`)
        let which = if i + 1 == nkids { 4 } else { 1 + r.below(4) };
        let conns = match which {
            1 => {
                let o = s.net(&format!("k{i}o"));
                let c = vec![
                    Conn::In(0, expr(&mut r, &readable, 2)),
                    Conn::In(1, expr(&mut r, &readable, 1)),
                    Conn::Out(2, o),
                ];
                readable.push(o);
                c
            }
            2 => {
                let o = s.net(&format!("k{i}o"));
                let target = ins[r.below(2)];
                let c = vec![Conn::In(0, v(clk)), Conn::Alias(1, target), Conn::Out(3, o)];
                readable.push(o);
                c
            }
            3 => {
                let o = s.net(&format!("k{i}o"));
                let target = ins[r.below(2)];
                let c = vec![Conn::In(0, v(clk)), Conn::Alias(1, target), Conn::Out(2, o)];
                readable.push(o);
                c
            }
            _ => {
                let o = s.net(&format!("k{i}o"));
                let c = vec![Conn::In(0, expr(&mut r, &readable, 1)), Conn::Out(1, o)];
                readable.push(o);
                c
            }
        };
        kids.push((which, conns));
    }
    let z = s.net("z");
    s.proc_(P::Cont(z, expr(&mut r, &readable, 2)));
    let end = 43u64;
    let mut ev: Vec<(u64, u8, S)> = Vec::new();
    for _ in 0..(2 + r.below(6)) {
        let t = loop {
            let t = 1 + r.below(end as usize - 4) as u64;
            if matches!(t % 5, 1 | 2 | 4) {
                break t;
            }
        };
        ev.push((t, 0, S::Set(ins[r.below(2)], r.below(256) as u8)));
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
    all
}

const CASES: u64 = 600;

#[test]
fn flattened_equals_hierarchy() {
    let (mut inlined, mut shared, mut with_m, mut copies) = (0usize, 0usize, 0usize, 0usize);
    for seed in 1..=CASES {
        let defs = gen_h(seed);
        let b = build_h(&defs, 0);
        let f = flatten(&b.d).unwrap_or_else(|e| panic!("seed {seed}: {e}"));
        carc_ir::verify(&f.design).unwrap_or_else(|e| panic!("seed {seed}: flat design: {e:?}"));
        assert_eq!(f.design.insts.len(), 1, "seed {seed}");
        let a = run_default(&b.d, carc_interp::RtOptions::default());
        let c = run_default(&f.design, carc_interp::RtOptions::default());
        assert_eq!(a.status, ExitStatus::Finish, "seed {seed}: {:?}", a.status);
        assert_eq!(a.status, c.status, "seed {seed}: status");
        assert_eq!(a.out, c.out, "seed {seed}: output");
        inlined += f.inlined;
        shared += f.shared_vars;
        copies += f.merged_copies;
        with_m += usize::from(a.out.contains("init top.u"));
    }
    println!(
        "flatten: {CASES} cases, {inlined} instances inlined, {shared} shared vars ({copies} folded copies), {with_m} with %m"
    );
    assert!(inlined > CASES as usize);
    assert!(shared > 0);
    assert!(copies > CASES as usize, "copy-only connections are folded");
    assert!(with_m > CASES as usize / 2);
}

#[test]
fn flat_design_runs_on_the_schedule() {
    // the flat design is an ordinary single-instance design: the schedule must agree with the
    // interpreter on it too
    for seed in 1..=40 {
        let defs = gen_h(seed);
        let b = build_h(&defs, 0);
        let f = flatten(&b.d).expect("flatten");
        let bb = Built {
            d: f.design,
            def: carc_ir::DefId::new(0),
            procs: vec![],
            vars: vec![],
        };
        same(&format!("seed {seed}"), &bb);
    }
}

#[test]
fn bails_are_reported() {
    let defs = gen_h(1);
    let b = build_h(&defs, 0);
    // a single-instance design has nothing to flatten
    let one = build(&Spec::new());
    assert!(flatten(&one.d).is_err());
    assert!(flatten(&b.d).is_ok());
}

/// A connection whose destination has another driver is not a plain copy and must stay a process;
/// without the second driver it is folded.
#[test]
fn second_driver_keeps_the_connection() {
    let build_top = |second: bool| {
        let mut r = Rng(7);
        let mut s = Spec::new();
        let clk = s.bit("clk");
        s.proc_(P::ClockGen(clk, 5));
        let a = s.var("a");
        let o = s.net("o");
        if second {
            s.proc_(P::Ff(vec![(Edge::Pos, clk)], vec![St::Nba(o, k(1))]));
        }
        let up = s.net("up");
        let mut top = HDef::new("top", s);
        top.kid(4, "u1", vec![Conn::In(0, k(0)), Conn::Out(1, up)]);
        top.kid(
            1,
            "u0",
            vec![Conn::In(0, v(a)), Conn::In(1, k(3)), Conn::Out(2, o)],
        );
        vec![top, comb2(&mut r), aliasy(&mut r), wrap2(), upper()]
    };
    let plain = flatten(&build_h(&build_top(false), 0).d).expect("flatten");
    let driven = flatten(&build_h(&build_top(true), 0).d).expect("flatten");
    assert_eq!(plain.merged_copies, 3);
    assert_eq!(driven.merged_copies, 2, "the output connection stays");
}

/// Definitions under another `timescale` flatten when nothing in them depends on the unit (NVDLA's
/// `10ps/1ps` standard cells under a `1ns/1ns` top): the flat design prints what the hierarchy
/// prints.
#[test]
fn other_time_units_flatten_when_the_child_has_no_timing() {
    for seed in 1..=20 {
        let defs = gen_h(seed);
        let mut b = build_h(&defs, 0);
        let top = b.d.insts[b.d.tops[0]].def;
        for (i, d) in b.d.defs.iter_mut().enumerate() {
            if i != top.index() {
                d.time_unit = carc_ir::TimeUnit(-9);
            }
        }
        let f = flatten(&b.d).unwrap_or_else(|e| panic!("seed {seed}: {e}"));
        let a = run_default(&b.d, carc_interp::RtOptions::default());
        let c = run_default(&f.design, carc_interp::RtOptions::default());
        assert_eq!(a.status, c.status, "seed {seed}: status");
        assert_eq!(a.out, c.out, "seed {seed}: output");
    }
}

/// A DPI export of a child definition: `flatten` refuses (the export dispatch of the flat design
/// knows the top scope only), `flatten_unreachable_exports` drops it, which is what a design
/// without any foreign caller needs (OpenTitan's `prim_util_memload`).
#[test]
fn exports_outside_the_top_are_dropped_when_unreachable() {
    let defs = gen_h(3);
    let mut b = build_h(&defs, 0);
    let top = b.d.insts[b.d.tops[0]].def;
    let child =
        b.d.defs
            .iter_enumerated()
            .map(|(i, _)| i)
            .find(|&i| i != top)
            .unwrap();
    let mk = |def| carc_ir::DpiExport {
        c_name: carc_ir::Symbol::new("simutil_get_mem"),
        pkg: None,
        def: Some(def),
        func: carc_ir::FuncId::new(0),
        arg_c: vec![],
        ret_c: Default::default(),
        arg_names: vec![],
        dirs: vec![],
        arg_w: vec![],
    };
    b.d.exports.push(mk(child));
    assert!(flatten(&b.d).is_err(), "reachable: refused");
    let f = carc_schedule::flatten::flatten_unreachable_exports(&b.d).expect("flatten");
    assert!(f.design.exports.is_empty(), "the export has no caller");
}
