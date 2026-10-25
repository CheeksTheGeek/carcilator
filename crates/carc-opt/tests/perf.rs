// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Pass-speed measurement on a large synthetic design. Run with
//! `cargo test --release -p carc-opt --test perf -- --ignored --nocapture`.
mod common;
use carc_ir::*;
use carc_opt::{Options, optimize};
use common::*;
use std::time::Instant;

fn body_of(types: &mut TypeTable, m: usize, seed: u64) -> Body {
    let mut x = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
    let mut rnd = move |n: u64| {
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D) % n
    };
    let mut b = BodyBuilder::new(types);
    let t32 = b.types().bits(32, false, true);
    let locals: Vec<LocalId> = (0..6).map(|i| b.local(&format!("l{i}"), t32)).collect();
    let seed_v = b.lit("32'h1234_5678");
    let mut pool = vec![seed_v];
    for &l in &locals {
        b.assign(Place::Local(l), seed_v);
    }
    let mut n = 0usize;
    while n < m {
        let a = pool[rnd(pool.len() as u64) as usize];
        let c = pool[rnd(pool.len() as u64) as usize];
        let v = match rnd(12) {
            0 => b.bin(BinOp::Add, a, c),
            1 => b.bin(BinOp::Xor, a, c),
            2 => b.bin(BinOp::And, a, c),
            3 => {
                let k = b.uint(32, rnd(1000));
                b.bin(BinOp::Add, a, k)
            }
            4 => {
                let z = b.uint(32, 0);
                b.bin(BinOp::Or, a, z)
            }
            5 => {
                let l = locals[rnd(6) as usize];
                b.read(Place::Local(l), t32)
            }
            6 => {
                let l = locals[rnd(6) as usize];
                b.assign(Place::Local(l), a);
                a
            }
            7 => b.bin(BinOp::Mul, a, c),
            8 => {
                let lo = b.uint(32, rnd(16));
                let e = b.extract(a, lo, 8);
                b.zext(e, 32)
            }
            9 => {
                // repeated expression for CSE
                let s1 = b.bin(BinOp::Add, a, c);
                let s2 = b.bin(BinOp::Add, c, a);
                b.bin(BinOp::Sub, s1, s2)
            }
            10 => {
                // diamond
                let cond = b.bin(BinOp::Lt, a, c);
                let (t, e, j) = (b.new_block(), b.new_block(), b.new_block());
                b.branch(cond, t, e);
                let l = locals[rnd(6) as usize];
                b.switch_to(t);
                b.assign(Place::Local(l), a);
                b.jump(j);
                b.switch_to(e);
                b.assign(Place::Local(l), c);
                b.jump(j);
                b.switch_to(j);
                b.read(Place::Local(l), t32)
            }
            _ => {
                let k = b.uint(32, rnd(100));
                let k2 = b.uint(32, rnd(100));
                let s = b.bin(BinOp::Add, k, k2);
                b.bin(BinOp::Xor, a, s)
            }
        };
        n += 1;
        pool.push(v);
        if pool.len() > 40 {
            pool.remove(1);
        }
    }
    for &l in &locals {
        let r = b.read(Place::Local(l), t32);
        b.display(DisplayKind::Display, "%h", &[r]);
    }
    b.ret(None);
    b.finish()
}

fn design(ndefs: usize, m: usize) -> Design {
    let mut d = Design::new();
    for i in 0..ndefs {
        let mut def = Definition::new(&format!("m{i}"), DefKind::Module);
        let body = body_of(&mut d.types, m, i as u64 + 1);
        let bid = def.bodies.push(body);
        def.procs.push(Process {
            kind: ProcKind::Initial,
            sens: Sensitivity::None,
            body: bid,
            loc: SrcLoc::NONE,
        });
        let did = d.defs.push(def);
        let inst = d.insts.push(Instance {
            name: Symbol::new(&format!("i{i}")),
            def: did,
            parent: None,
            children: vec![],
            ports: vec![],
            loc: SrcLoc::NONE,
        });
        d.tops.push(inst);
    }
    verify(&d).expect("verifies");
    d
}

#[test]
#[ignore = "performance measurement"]
fn pass_speed_serial_vs_rayon() {
    let (ndefs, m) = (2000, 1500);
    let t = Instant::now();
    let d = design(ndefs, m);
    eprintln!(
        "built {ndefs} defs x ~{m} ops in {:?}; {} ops total",
        t.elapsed(),
        count_ops(&d)
    );
    let before = count_ops(&d);
    let mut results = Vec::new();
    for (label, threads) in [
        ("serial", 0usize),
        ("rayon 1", 1),
        ("rayon 4", 4),
        ("rayon 16", 16),
        ("rayon all", usize::MAX),
    ] {
        let mut dd = d.clone();
        let t = Instant::now();
        let stats = if threads == 0 {
            optimize(
                &mut dd,
                &Options {
                    parallel: false,
                    ..Default::default()
                },
            )
        } else {
            let mut pool = rayon::ThreadPoolBuilder::new();
            if threads != usize::MAX {
                pool = pool.num_threads(threads);
            }
            pool.build()
                .expect("pool")
                .install(|| optimize(&mut dd, &Options::default()))
        };
        let dt = t.elapsed();
        eprintln!(
            "{label:10} {dt:>10.3?}  ops {before} -> {}  iterations {}",
            count_ops(&dd),
            stats.iterations
        );
        results.push((label, dt, dd));
    }
    // all results identical
    for (l, _, r) in &results[1..] {
        assert!(
            results[0]
                .2
                .defs
                .iter()
                .zip(r.defs.iter())
                .all(|(a, b)| a.bodies == b.bodies),
            "{l} differs from serial"
        );
    }
    // behaviour spot check on a few defs
    let first = results.pop().expect("results").2;
    let small = design(8, 400);
    let mut small_o = small.clone();
    optimize(&mut small_o, &Options::default());
    for x in [carc_interp::XInitial::X, carc_interp::XInitial::Zero] {
        assert_eq!(run(&small, x), run(&small_o, x));
    }
    drop(first);
}

#[test]
#[ignore = "performance measurement (iteration cap lifted)"]
fn converged_run() {
    let d = design(200, 1500);
    let before = count_ops(&d);
    for (label, par) in [("serial", false), ("rayon", true)] {
        let mut dd = d.clone();
        let t = Instant::now();
        let st = optimize(
            &mut dd,
            &Options {
                parallel: par,
                max_iters: 64,
                ..Default::default()
            },
        );
        eprintln!(
            "converged {label:7} {:>9.3?} ops {before} -> {} iterations/body {:.1}",
            t.elapsed(),
            count_ops(&dd),
            st.iterations as f64 / 200.0
        );
    }
}

#[test]
#[ignore = "debug: which passes keep reporting changes"]
fn convergence_probe() {
    use carc_opt::*;
    let d = design(1, 300);
    let mut body = d.defs[DefId::new(0)].bodies[BodyId::new(0)].clone();
    let info = BodyInfo {
        anchors_reads: false,
        locals_persist: false,
        static_fn: false,
        dead_vars: std::sync::Arc::from(Vec::new()),
    };
    let opts = Options::default();
    let cx = Cx {
        types: &d.types,
        info: &info,
        opts: &opts,
    };
    let passes: Vec<Box<dyn Pass>> = vec![
        Box::new(simplify_cfg::SimplifyCfg),
        Box::new(mem2reg::Forward),
        Box::new(fold::Fold),
        Box::new(gvn::Gvn),
        Box::new(mem2reg::DeadStores),
        Box::new(dce::Dce),
    ];
    let mut st = Stats::default();
    for it in 0..8 {
        let mut line = format!("iter {it}:");
        for p in &passes {
            let before = st;
            let c = p.run(&mut body, &cx, &mut st);
            if c {
                util::compact_values(&mut body);
            }
            line += &format!(" {}={}", p.name(), if c { "CHANGED" } else { "-" });
            if c && before == st {
                line += "(no-stat)";
            }
        }
        eprintln!("{line}  ops={}", body.values.len());
    }
}
