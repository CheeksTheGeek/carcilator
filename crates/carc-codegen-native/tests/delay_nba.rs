// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Flops with an intra-assignment delay (`q <= #1 d`, RTLMeter HummingbirdV2-E203 `default`) run
//! as static clocked units (lane v8-slow): the value is sampled at the edge, the update lands
//! `d` later in the NBA region through the kernel's timed queue.
mod common;
use common::*;
use std::path::PathBuf;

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

#[test]
fn delayed_nba_flops_run_static_and_equal_the_interpreter() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/delayed_nba_flops.sv");
    let d = elaborate_file(&path);
    let want = interp(&d);
    let got = run_generated(&d, "delayed_nba_flops");
    assert_eq!(want, got, "native differs from the interpreter");
    assert!(got.1.contains("snap="), "{}", got.1);
    // Dynamic by design: the clock generator, the stimulus `initial` and the display `always`
    // (3), the two writers of `m` (a delayed one and an undelayed one in another unit: both stay
    // event-driven, so their stores keep creation order) and the 130-bit flop (a delayed update of
    // more than 128 bits is not queued). Red before: 12 (every flop with a delayed update was
    // event-driven).
    assert!(
        last_dynamic_units() <= 6,
        "dynamic units: {} (the flops with a delayed update stay event-driven)",
        last_dynamic_units()
    );
}

/// `always #3 clk <= !clk;` runs as a kernel clock tick (no thread for the generator) and the
/// output equals the interpreter's. Red before: the generator was an event-driven thread.
#[test]
fn nba_clock_generator_is_a_kernel_tick() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/nba_clkgen.sv");
    let d = elaborate_file(&path);
    let want = interp(&d);
    let got = run_generated(&d, "nba_clkgen");
    assert_eq!(want, got, "native differs from the interpreter");
    assert!(got.1.contains("a="), "{}", got.1);
    assert!(
        last_source().contains("k.new_tick("),
        "the clock generator is not a tick:\n{}",
        last_source()
    );
}

/// More shapes (print in the same unit, negedge flop, variable delay, array element, run-time
/// bit select, a level reader of the landing, delay 0): native equals the interpreter.
#[test]
fn delayed_nba_shapes_equal_the_interpreter() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/delayed_nba_shapes.sv");
    let d = elaborate_file(&path);
    let want = interp(&d);
    let got = run_generated(&d, "delayed_nba_shapes");
    assert_eq!(want, got, "native differs from the interpreter");
    assert!(got.1.contains("lvl="), "{}", got.1);
    assert!(
        last_source().contains("s.dq.push("),
        "no delayed write was queued by a static unit"
    );
}

/// A lone `always #d clk <= !clk;` applies its toggle in place (`Kernel::nba_t_tick`) when nothing else runs in the
/// step and queues it as before otherwise: the output equals the interpreter's across steps with a timed `initial`
/// at the toggle's instant, an event thread and a combinational reader of the clock.
#[test]
fn lone_nba_clock_generator_applies_in_place_and_equals_the_interpreter() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/nba_clkgen_lone.sv");
    let d = elaborate_file(&path);
    let want = interp(&d);
    let got = run_generated(&d, "nba_clkgen_lone");
    assert_eq!(want, got, "native differs from the interpreter");
    assert!(got.1.contains("neg a="), "{}", got.1);
    assert!(
        last_source().contains("k.nba_t_tick(w, "),
        "the toggle does not take the in-place path:\n{}",
        last_source()
    );
    // few dirty inputs: one out-of-line arm function per input, not the match in the drain loop
    assert!(
        last_source().contains("fn dirty_one("),
        "no dirty_one:\n{}",
        last_source()
    );
}
