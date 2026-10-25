// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Randomised differential: the structure generator of `carc-opt/tests/random.rs` (widths
//! 1..=200, signed/unsigned, two-/four-state, X/Z constants, partial writes, diamonds, switches,
//! bounded loops), optimised, then run as generated Rust and on the interpreter.
//!
//! `CARC_CG_FUZZ_N` sets the number of designs (default 200). Every generated design is
//! executable (nothing is skipped as unsupported: ops the generator does not natively compile are
//! delegated to the interpreter's implementation, see the crate docs).
mod common;
use common::*;

#[allow(dead_code, clippy::all)]
#[path = "../../carc-opt/tests/random.rs"]
mod gen_src;

#[test]
fn random_rust_equals_interp() {
    let n: u64 = std::env::var("CARC_CG_FUZZ_N")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(200);
    let mut skipped = 0;
    for s in 0..n {
        let mut d = gen_src::build(s, s * 31);
        carc_opt::optimize(&mut d, &carc_opt::Options::default());
        if carc_ir::verify(&d).is_err() {
            skipped += 1;
            continue;
        }
        rust_equals_interp(&d, &format!("random_{s}"));
    }
    eprintln!("random differential: {} designs compared, {skipped} skipped", n - skipped);
    assert_eq!(skipped, 0);
}
