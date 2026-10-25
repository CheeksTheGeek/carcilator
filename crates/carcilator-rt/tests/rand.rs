// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! `VlRNG` and the `VL_RANDOM*` helpers against the 5.053 reference runtime
//! (`fixtures/rng_ref.cpp`; 5.032 uses a different algorithm and cannot be the oracle).

use carcilator_rt::{Context, VlRng};
use std::collections::HashMap;

fn golden(name: &str) -> HashMap<String, Vec<String>> {
    let path = format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("{path}: {e}"))
        .lines()
        .map(|l| {
            let mut it = l.split_whitespace();
            let k = it.next().unwrap().to_owned();
            (k, it.map(str::to_owned).collect())
        })
        .collect()
}

fn nums<T: std::str::FromStr>(g: &HashMap<String, Vec<String>>, k: &str) -> Vec<T>
where
    T::Err: std::fmt::Debug,
{
    g[k].iter().map(|s| s.parse().unwrap()).collect()
}

fn ctx_with(args: &[&str]) -> Context {
    let mut c = Context::for_test();
    c.command_args(args);
    c
}

/// Mirrors the call sequence of `rng_ref.cpp`.
fn run_ref(ctx: &mut Context) -> HashMap<String, Vec<String>> {
    let mut m: HashMap<String, Vec<String>> = HashMap::new();
    let mut put = |k: &str, v: Vec<String>| {
        m.insert(k.to_owned(), v);
    };
    put("seed", vec![ctx.rand_seed().to_string()]);
    put(
        "rand_i",
        (0..16).map(|_| ctx.random_i().to_string()).collect(),
    );
    put(
        "rand_q",
        (0..4).map(|_| ctx.random_q().to_string()).collect(),
    );
    let mut ur: Vec<String> = (0..6)
        .map(|_| ctx.urandom_range_i(100, 0).to_string())
        .collect();
    ur.push(ctx.urandom_range_i(0, 0xffff_ffff).to_string());
    ur.push(ctx.urandom_range_i(5, 5).to_string());
    put("urandom_range", ur);
    let bits = [8, 32, 1, 17];
    put(
        "rand_reset_i",
        bits.iter()
            .map(|&b| ctx.rand_reset_i(b).to_string())
            .collect(),
    );
    m
}

#[test]
fn rng_bit_exact() {
    let g = golden("rng_1.out");
    let mut ctx = ctx_with(&["+verilator+seed+1"]);
    let got = run_ref(&mut ctx);
    for k in ["seed", "rand_i", "rand_q", "urandom_range", "rand_reset_i"] {
        assert_eq!(got[k], g[k], "{k}");
    }
    assert_eq!(got["rand_i"].len(), 16);

    let mut r = VlRng::new(12345);
    let v: Vec<u64> = (0..4).map(|_| r.rand64()).collect();
    assert_eq!(v, nums::<u64>(&g, "rng12345"));
    assert_eq!(r.get_randstate(), g["randstate"][0]);
    r.srandom(777);
    let v: Vec<u64> = (0..3).map(|_| r.rand64()).collect();
    assert_eq!(v, nums::<u64>(&g, "rng_srandom777"));
    assert_eq!(r.get_randstate(), g["randstate2"][0]);
}

#[test]
fn rng_default_seed_is_one() {
    let g = golden("rng_default.out");
    let mut ctx = ctx_with(&[]);
    let got = run_ref(&mut ctx);
    assert_eq!(got["seed"], g["seed"]);
    assert_eq!(got["rand_i"], g["rand_i"]);
    assert_eq!(got["rand_q"], g["rand_q"]);
}

#[test]
fn rng_seed_42_rand_reset_2() {
    let g = golden("rng_42_reset2.out");
    let mut ctx = ctx_with(&["+verilator+seed+42", "+verilator+rand+reset+2"]);
    let got = run_ref(&mut ctx);
    for k in ["seed", "rand_i", "rand_q", "urandom_range", "rand_reset_i"] {
        assert_eq!(got[k], g[k], "{k}");
    }
}

#[test]
fn randstate_roundtrip() {
    let mut a = VlRng::new(99);
    a.rand64();
    let st = a.get_randstate();
    assert!(st.starts_with('R') && st.len() == 33);
    let mut b = VlRng::new(1);
    assert!(b.set_randstate(&st));
    assert_eq!(a.rand64(), b.rand64());
    assert!(!b.set_randstate("bogus"));
}

#[test]
fn rng_default_ctor_seeded_and_scoped_reset() {
    let g = golden("rng_1.out");
    let mut ctx = ctx_with(&["+verilator+seed+1"]);
    let _ = run_ref(&mut ctx); // same draws as rng_ref.cpp before the default-ctor block
    let mut d = VlRng::from_parent(ctx.thread_rng());
    let v: Vec<u64> = (0..3).map(|_| d.rand64()).collect();
    assert_eq!(v, nums::<u64>(&g, "rng_default"));
    assert_eq!(vec![ctx.random_i()], nums::<u32>(&g, "after_default"));

    let mut seed = 4242u32;
    let a = ctx.random_seeded_ii(&mut seed);
    assert_eq!(vec![a, seed], nums::<u32>(&g, "random_seeded"));
    let u = ctx.urandom_seeded_ii(99);
    assert_eq!(vec![u, ctx.random_i()], nums::<u32>(&g, "urandom_seeded"));

    // randReset is 0 here, so the first two are 0; the ASSIGN variants always randomize.
    let sr = [
        u64::from(ctx.scoped_rand_reset_i(32, 0x1234, 0x55)),
        ctx.scoped_rand_reset_q(64, 0x1234, 0x56),
        u64::from(ctx.scoped_rand_reset_assign_i(16, 0xabcd, 1)),
        u64::from(ctx.scoped_rand_reset_assign_i(16, 0xabcd, 2)),
    ];
    assert_eq!(sr.to_vec(), nums::<u64>(&g, "scoped_reset"));
}

#[test]
fn scoped_reset_randomizes_with_rand_reset_2() {
    let g = golden("rng_42_reset2.out");
    let mut ctx = ctx_with(&["+verilator+seed+42", "+verilator+rand+reset+2"]);
    let _ = run_ref(&mut ctx);
    // rng_ref.cpp reseeds via the default-ctor/seeded calls before scoped_reset: replay them.
    let mut d = VlRng::from_parent(ctx.thread_rng());
    for _ in 0..3 {
        d.rand64();
    }
    ctx.random_i();
    let mut seed = 4242u32;
    ctx.random_seeded_ii(&mut seed);
    ctx.urandom_seeded_ii(99);
    ctx.random_i();
    let sr = [
        u64::from(ctx.scoped_rand_reset_i(32, 0x1234, 0x55)),
        ctx.scoped_rand_reset_q(64, 0x1234, 0x56),
        u64::from(ctx.scoped_rand_reset_assign_i(16, 0xabcd, 1)),
        u64::from(ctx.scoped_rand_reset_assign_i(16, 0xabcd, 2)),
    ];
    assert_eq!(sr.to_vec(), nums::<u64>(&g, "scoped_reset"));
}
