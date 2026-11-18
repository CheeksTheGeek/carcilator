// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! The unit functions no call site names are not emitted (`deadfn.rs`, lane v10-build2). Red with `CARC_KEEP_DEAD_FNS=1`.
mod common;
use common::*;
use std::collections::HashMap;
use std::path::PathBuf;

/// The interpreter as the driver configures it for the design's value model.
fn interp_x(d: &carc_ir::Design) -> (i32, String) {
    use carc_interp::{ExitStatus, Interp, RtOptions, XInitial};
    use carcilator_rt::context::Context;
    let opts = RtOptions {
        x_initial: if d.x_initial {
            XInitial::X
        } else {
            XInitial::Zero
        },
        wake_verilator_order: true,
        max_activations: 200_000,
        ..RtOptions::default()
    };
    let mut i = Interp::new(d, opts, Context::for_test());
    let code = match i.run() {
        ExitStatus::Finish | ExitStatus::Quiescent => 0,
        _ => 1,
    };
    (code, String::from_utf8_lossy(i.ctx.captured()).into_owned())
}

fn elaborate(path: &std::path::Path) -> carc_ir::Design {
    let opts = carc_options::options::Options::parse(&[
        "--binary".to_string(),
        path.display().to_string(),
    ])
    .expect("options");
    let mut diag = carc_util::Diag::new_buffered();
    let sd = carc_front::compile(&opts, &mut diag).expect("slang design");
    assert_eq!(diag.error_count(), 0, "{}", diag.take_output());
    let eo = carc_elab::ElabOptions {
        four_state: true,
        ..carc_elab::ElabOptions::default()
    };
    let mut d = carc_elab::elaborate_with(&sd, &mut diag, eo);
    d.x_initial = true;
    assert_eq!(diag.error_count(), 0, "{}", diag.take_output());
    carc_opt::optimize(&mut d, &carc_opt::Options::default());
    carc_ir::verify(&d).expect("optimised design verifies");
    d
}

/// The unit functions (`fn u<d>_<n>[_x]`) of `src` that occur once in it: their own definition.
fn unnamed_units(src: &str) -> Vec<String> {
    let mut count: HashMap<String, usize> = HashMap::new();
    let b = src.as_bytes();
    let mut i = 0;
    while i < b.len() {
        let start = i == 0 || !(b[i - 1].is_ascii_alphanumeric() || b[i - 1] == b'_');
        if b[i] == b'u' && start {
            let mut j = i + 1;
            let d = b[j..].iter().take_while(|c| c.is_ascii_digit()).count();
            if d > 0 && b.get(j + d) == Some(&b'_') {
                j += d + 1;
                let n = b[j..].iter().take_while(|c| c.is_ascii_digit()).count();
                if n > 0 {
                    j += n;
                    if b.get(j) == Some(&b'_') {
                        j += 1 + b[j + 1..]
                            .iter()
                            .take_while(|c| c.is_ascii_lowercase())
                            .count();
                    }
                    if !b
                        .get(j)
                        .is_some_and(|c| c.is_ascii_alphanumeric() || *c == b'_')
                    {
                        *count.entry(src[i..j].to_string()).or_insert(0) += 1;
                        i = j;
                        continue;
                    }
                }
            }
        }
        i += 1;
    }
    let mut v: Vec<String> = count
        .into_iter()
        .filter(|(n, c)| *c == 1 && src.contains(&format!("fn {n}(")))
        .map(|(n, _)| n)
        .collect();
    v.sort();
    v
}

#[test]
fn no_unit_function_is_emitted_that_nothing_calls() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/xspec_x_before_reset.sv");
    let d = elaborate(&path);
    let want = interp_x(&d);
    let got = run_generated(&d, "deadfn_on");
    assert_eq!(want, got, "native differs from the interpreter");
    let on = last_source();
    assert!(on.contains("_s(s: &mut D0)"), "no four-state body at all");
    let dead = unnamed_units(&on);
    assert!(dead.is_empty(), "uncalled unit functions emitted: {dead:?}");
    // the switch brings them back (so the test above is not vacuous); this binary has one test, no other thread reads the environment
    // SAFETY: single test in this binary.
    unsafe { std::env::set_var("CARC_KEEP_DEAD_FNS", "1") };
    let got = run_generated(&d, "deadfn_off");
    unsafe { std::env::remove_var("CARC_KEEP_DEAD_FNS") };
    assert_eq!(want, got);
    let off = last_source();
    assert!(
        !unnamed_units(&off).is_empty() && off.len() > on.len(),
        "the design has no uncalled unit function: pick another"
    );
}
