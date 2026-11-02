// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! An `always_comb` that writes a default and then the real value (`y = 0; if (c) y = 1;`) is
//! seen by its readers only as the net change of one run (Verilator evaluates by value). A pair
//! of event-driven blocks that feed each other must not wake each other on the transient value
//! (BlackParrot's CCE FSM and its cache: a zero-delay loop at 5525 ps). Native must print what
//! the interpreter prints.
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

fn check(name: &str, src: &str) -> String {
    let d = elaborate_src(name, src);
    let want = interp(&d);
    let got = run_generated(&d, name);
    assert_eq!(
        want, got,
        "{name}: native differs from the interpreter\n{src}"
    );
    got.1
}

/// Two comb blocks in a feedback loop that holds its value (a latch made of two blocks), each
/// writing its output twice per run.
#[test]
fn mutual_default_then_assign_converges() {
    let out = check(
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
    assert!(out.contains("c x=1 y=1 q=1"), "{out}");
}
