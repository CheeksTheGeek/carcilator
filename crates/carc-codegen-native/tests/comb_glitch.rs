// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! An `always_comb` that writes a default and then the real value (`y = 0; if (c) y = 1;`) is
//! seen by its readers only as the net change of one run (Verilator evaluates by value). A pair
//! of event-driven blocks that feed each other must not wake each other on the transient value
//! (BlackParrot's CCE FSM and its cache: a zero-delay loop at 5525 ps). Native must print what
//! Verilator prints.
mod common;
use common::*;
use std::path::PathBuf;

fn elaborate_src(name: &str, src: &str) -> carc_ir::Design {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("comb_glitch");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(format!("{name}.sv"));
    std::fs::write(&path, src).unwrap();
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

/// Native output; the expected text is what the reference Verilator prints (the unscheduled
/// event-mode interpreter `interp` wakes on transient values like the old kernel and is no
/// oracle for this case).
fn native(name: &str, src: &str) -> (i32, String) {
    let d = elaborate_src(name, src);
    run_generated(&d, name)
}

/// Two comb blocks in a feedback loop that holds its value (a latch made of two blocks), each
/// writing its output twice per run.
#[test]
fn mutual_default_then_assign_converges() {
    let (rc, out) = native(
        "glitch_pair",
        r#"module top;
  logic en = 0;
  logic x, y, q, g = 1;
  always_comb begin y = 1'b0; if (en | x) y = 1'b1; end
  always_comb begin x = 1'b0; if (y) x = 1'b1; if (y & g) q = x; end
  initial begin
    #1 $display("a x=%b y=%b", x, y);
    en = 1;
    #1 $display("b x=%b y=%b", x, y);
    en = 0;
    #1 $display("c x=%b y=%b q=%b", x, y, q);
    $finish;
  end
endmodule
"#,
    );
    // Verilator 5.053: "a x=0 y=0", "b x=1 y=1", "c x=1 y=1 q=1".
    assert_eq!(rc, 0, "{out}");
    assert_eq!(
        out.lines().take(3).collect::<Vec<_>>(),
        ["a x=0 y=0", "b x=1 y=1", "c x=1 y=1 q=1"],
        "{out}"
    );
}
