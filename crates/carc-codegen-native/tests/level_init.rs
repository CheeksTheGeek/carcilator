// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! `--legacy-change-init`: `always @(a or b)` (change terms) runs once at time zero in Verilator
//! 5.053 (master keeps that only for combinational blocks): the change terms fire in
//! the first act iteration (V3SenExprBuilder), after the `initial` blocks. NBA-only blocks (a static
//! clocked group), display-only blocks (a persistent thread) and hybrid `@(posedge c or s)` blocks
//! all see it; a wait in the middle of an `initial` does not. (OpenPiton's `dynamic_output_control`
//! computes `new_route_needed` in such a block: without the run the NoC router arbitrated
//! differently and the core never booted.)
mod common;
use common::*;
use std::path::PathBuf;

fn native(name: &str, src: &str) -> (i32, String) {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("level_init");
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
    run_generated_legacy_init(&d, name)
}

#[test]
fn change_terms_fire_once_at_time_zero() {
    let (rc, out) = native(
        "level_init",
        r#"module top;
  reg [1:0] s;
  reg c = 0;
  reg q1, q2, q4;
  wire w = 1'b1;
  always @(s) q1 <= 1'b1;
  always @(s) $display("disp ran at %0t", $time);
  always @(posedge c or s) q4 <= 1'b1;
  always @(posedge c) $display("posedge c");
  always @(w) q2 <= 1'b1;
  initial begin @(s); $display("initial woke"); end
  initial $display("init");
  initial begin #1 $display("q1=%b q2=%b q4=%b", q1, q2, q4); $finish; end
endmodule
"#,
    );
    // Verilator 5.053
    assert_eq!(rc, 0, "{out}");
    assert_eq!(
        out.lines().take(3).collect::<Vec<_>>(),
        ["init", "disp ran at 0", "q1=1 q2=1 q4=1"],
        "{out}"
    );
}
