// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! A concatenation lvalue (`assign {v[1], rest} = w;`) is a write of every variable it names.
//! The static planner must see those writes: a bit of `v` stored by event-driven code through such
//! a concatenation is an input of the static logic that reads `v`, even when static code drives
//! another bit of `v` (BlackParrot's `bsg_dlatch` outputs: the LCE response valid stayed stale,
//! so the CCE saw a response that no LCE had sent). Native must print what Verilator prints.
mod common;
use common::*;
use std::path::PathBuf;

fn elaborate_src(name: &str, src: &str) -> carc_ir::Design {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("concat_lvalue");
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

/// `v[1]` comes from a wide latch through a concatenation lvalue (event-driven: the latch stores
/// non-blockingly and the wide variables cannot be static inputs); `v[0]` is a static flop. The
/// static `y` reads both.
#[test]
fn concat_lvalue_write_of_a_partly_static_variable_reaches_static_readers() {
    let (rc, out) = native(
        "concat_partial",
        r#"module top;
  logic clk = 0;
  always #5 clk = ~clk;
  logic [199:0] d = '1;
  logic [199:0] q;
  always_latch if (clk) q <= d;
  logic [199:0] qq;
  assign qq = q;
  logic r = 1;
  always_ff @(posedge clk) r <= r;
  logic [1:0] v;
  assign v[0] = r;
  logic [7:0] rest;
  assign {v[1], rest} = qq[8:0];
  logic y;
  assign y = v[1] & r;
  initial begin
    #1  $display("a v=%b y=%b", v, y);
    #5  $display("b v=%b y=%b", v, y);
    d = 0;
    #5  $display("c v=%b y=%b", v, y);
    #10 $display("d v=%b y=%b", v, y);
    $finish;
  end
endmodule
"#,
    );
    // Verilator 5.053: the same four lines.
    assert_eq!(rc, 0, "{out}");
    assert_eq!(
        out.lines().take(4).collect::<Vec<_>>(),
        ["a v=01 y=0", "b v=11 y=1", "c v=01 y=0", "d v=01 y=0"],
        "{out}"
    );
}
