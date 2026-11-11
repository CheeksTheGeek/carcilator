// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Copy forwarding (`carc_schedule::fwd`, docs/skipping.md trick 3) in generated code: the output
//! equals the interpreter's, and the copies nothing reads any more are not in the static schedule
//! (`CARC_NO_FWD=1` keeps the reads and the copies: the A/B switch).
mod common;
use common::*;
use std::path::PathBuf;
use std::sync::Mutex;

/// ``CARC_NO_FWD` is process-wide: the tests of this file take turns.
static ENV: Mutex<()> = Mutex::new(());

fn elaborate_file(path: &std::path::Path) -> carc_ir::Design {
    let opts = carc_options::options::Options::parse(&[
        "--binary".to_string(),
        path.display().to_string(),
    ])
    .expect("options");
    let mut diag = carc_util::Diag::new_buffered();
    let sd = carc_front::compile(&opts, &mut diag).expect("slang design");
    assert_eq!(diag.error_count(), 0, "{}", diag.take_output());
    let mut d = carc_elab::elaborate(&sd, &mut diag);
    assert_eq!(diag.error_count(), 0, "{}", diag.take_output());
    carc_opt::optimize(&mut d, &carc_opt::Options::default());
    carc_ir::verify(&d).expect("optimised design verifies");
    d
}

/// Call sites of the static unit functions in the generated source (a dropped copy keeps its
/// function but is never called).
fn calls(src: &str) -> usize {
    let mut n = 0;
    let b = src.as_bytes();
    let mut from = 0;
    while let Some(i) = src[from..].find("u0_") {
        let s = from + i + 3;
        let mut e = s;
        while e < b.len() && b[e].is_ascii_digit() {
            e += 1;
        }
        if e > s && src[e..].starts_with("(s)") && !src[..from + i].ends_with("fn ") {
            n += 1;
        }
        from = s;
    }
    n
}

#[test]
fn forwarded_copies_leave_the_static_schedule() {
    let _g = ENV.lock().unwrap_or_else(|e| e.into_inner());
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/fwd_copy.sv");
    let d = elaborate_file(&path);
    let want = interp(&d);
    // SAFETY: serialised by ENV; no other thread of this binary reads the variable meanwhile.
    unsafe { std::env::remove_var("CARC_NO_FWD") };
    let got = run_generated(&d, "fwd_on");
    let on = calls(&last_source());
    unsafe { std::env::set_var("CARC_NO_FWD", "1") };
    let got_off = run_generated(&d, "fwd_off");
    let off = calls(&last_source());
    unsafe { std::env::remove_var("CARC_NO_FWD") };
    assert_eq!(
        want, got,
        "native (copies forwarded) differs from the interpreter"
    );
    assert_eq!(
        want, got_off,
        "native (switch off) differs from the interpreter"
    );
    assert!(
        on > 0 && off > 0,
        "static path taken: {on} {off} unit calls"
    );
    // the data copy chain x1/x2 (nobody else reads them) goes; `cnt_c1` stays for the process
    // that waits, `r_c` stays because its reader writes `r`
    assert!(
        on + 2 <= off,
        "copies still in the schedule: {on} unit calls with forwarding, {off} without"
    );
}

#[test]
fn forwarded_copies_keep_event_order_across_domains_icg_and_inputs() {
    let _g = ENV.lock().unwrap_or_else(|e| e.into_inner());
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/fwd_order.sv");
    let d = elaborate_file(&path);
    let want = interp(&d);
    unsafe { std::env::remove_var("CARC_NO_FWD") };
    let got = run_generated(&d, "fwd_order_on");
    let on = calls(&last_source());
    unsafe { std::env::set_var("CARC_NO_FWD", "1") };
    let got_off = run_generated(&d, "fwd_order_off");
    let off = calls(&last_source());
    unsafe { std::env::remove_var("CARC_NO_FWD") };
    assert_eq!(
        want, got,
        "native (copies forwarded) differs from the interpreter"
    );
    assert_eq!(
        want, got_off,
        "native (switch off) differs from the interpreter"
    );
    assert!(
        on > 0 && off > 0,
        "static path taken: {on} {off} unit calls"
    );
    let lines: std::collections::BTreeSet<&str> = got.1.lines().collect();
    assert!(
        lines.len() >= 15,
        "the fixture prints varying values: {}",
        got.1
    );
    eprintln!("fwd_order: {on} unit calls with forwarding, {off} without");
}

/// Copies of more than 64 bits and of packed structs are forwarded too with `CARC_FWD_WIDE=1` (equal types are
/// bit-identical at any width): `tests/sv/fwd_wide.sv` chains 130- and 200-bit copies and a packed
/// struct copy that readers use through slices and a member. Native equals the interpreter with
/// and without, and the wide copies leave the schedule only with it on.
#[test]
fn wide_and_struct_copies_are_forwarded_and_leave_the_schedule() {
    let _g = ENV.lock().unwrap_or_else(|e| e.into_inner());
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/fwd_wide.sv");
    let d = elaborate_file(&path);
    let want = interp(&d);
    unsafe { std::env::set_var("CARC_FWD_WIDE", "1") };
    let got = run_generated(&d, "fwd_wide_on");
    let on = calls(&last_source());
    unsafe { std::env::remove_var("CARC_FWD_WIDE") };
    let got_off = run_generated(&d, "fwd_wide_off");
    let off = calls(&last_source());
    assert_eq!(
        want, got,
        "native (wide copies forwarded) differs from the interpreter"
    );
    assert_eq!(
        want, got_off,
        "native (narrow only) differs from the interpreter"
    );
    assert!(
        want.1.contains("cyc=7 "),
        "the design did not run: {}",
        want.1
    );
    assert!(
        on > 0 && off > 0,
        "static path taken: {on} {off} unit calls"
    );
    // four variables are forwarded (b1, c1, b2, q); the copies that nothing reads any more leave
    assert!(
        on + 2 <= off,
        "wide copies still in the schedule: {on} unit calls with forwarding, {off} without"
    );
}
