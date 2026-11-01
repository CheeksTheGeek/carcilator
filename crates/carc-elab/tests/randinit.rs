// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! `--x-assign unique` / `--x-initial unique`: the values must equal the reference Verilator's
//! (`t_x_rand_stability*`): same RNG, same seeding by scope hash and variable-name hash.

use carc_elab::randinit::{ResetSpec, apply};
use carc_elab::{ElabOptions, elaborate_with};
use carc_interp::{ExitStatus, Interp, RtOptions, XInitial};
use carc_options::options::Options;
use carc_util::Diag;
use carcilator_rt::context::Context;
use std::path::PathBuf;

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

/// Elaborate `x_rand_stability.sv` (with `defines`), run it with `+verilator+rand+reset+<reset>`
/// and return the program output.
fn run(defines: &[&str], reset_vars: bool, reset: i32) -> String {
    let mut args = vec!["--binary".to_string()];
    args.extend(defines.iter().map(|d| (*d).to_string()));
    args.push(fixture("x_rand_stability.sv").display().to_string());
    let opts = Options::parse(&args).expect("opts");
    let mut diag = Diag::new_buffered();
    let sd = carc_front::compile(&opts, &mut diag).expect("slang");
    let eo = ElabOptions {
        x_assign_unique: true,
        ..ElabOptions::default()
    };
    let mut d = elaborate_with(&sd, &mut diag, eo);
    assert_eq!(diag.error_count(), 0, "{}", diag.take_output());
    let no_inline = |m: &str| m == "sub_no_inline";
    apply(
        &mut d,
        &ResetSpec {
            root: "top",
            reset_vars,
            no_inline: &no_inline,
        },
    );
    carc_ir::verify(&d).expect("verify");
    let rt = RtOptions {
        x_initial: XInitial::Zero,
        top_name: Some("top".into()),
        wake_verilator_order: true,
        ..RtOptions::default()
    };
    let mut ctx = Context::for_test();
    ctx.rand_reset = reset;
    let mut i = Interp::new(&d, rt, ctx);
    let st = i.run();
    assert!(
        matches!(st, ExitStatus::Finish | ExitStatus::Quiescent),
        "{st:?}"
    );
    String::from_utf8_lossy(i.ctx.captured())
        .lines()
        .filter(|l| !l.starts_with("- "))
        .map(|l| format!("{l}\n"))
        .collect()
}

fn golden(name: &str) -> String {
    std::fs::read_to_string(fixture(name)).expect("golden")
}

/// The lines in a fixed order: the order in which the four `initial` blocks of the sub-modules
/// print is a scheduling question (`same_tick_initial_order` below), not a value question.
fn sorted(s: &str) -> Vec<&str> {
    let mut v: Vec<&str> = s.lines().collect();
    v.sort_unstable();
    v
}

#[test]
fn x_rand_stability_matches_reference() {
    let got = run(&[], true, 2);
    assert_eq!(sorted(&got), sorted(&golden("x_rand_stability.out")));
}

#[test]
fn x_rand_stability_zeros_matches_reference() {
    // `+verilator+rand+reset+0`: variables start at 0 but an `'x` is still random.
    let got = run(&["-DNOT_RAND"], true, 0);
    let want = golden("x_rand_stability_zeros.out");
    assert_eq!(sorted(&got), sorted(&want));
}
