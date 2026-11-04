// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Function and task calls in static code: each design must run on the static path (asserted) and
//! print what the interpreter prints. The expected strings of the first design were also checked
//! against the reference Verilator (`--binary --timing`).
mod common;
use common::*;
use std::path::PathBuf;

fn elaborate_src(name: &str, src: &str) -> carc_ir::Design {
    let dir = std::env::var_os("TMPDIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("carc-cn-calls");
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

fn check_static(name: &str, src: &str) -> String {
    let d = elaborate_src(name, src);
    let want = interp(&d);
    let got = run_generated(&d, name);
    assert_eq!(want, got, "{name}: native differs from the interpreter");
    assert!(last_static_units() > 0, "{name}: static path not taken");
    got.1
}

/// Automatic and static functions with locals, a nested call, a task with `inout`/`output`
/// arguments, and a function in a continuous assignment, all called from static units.
#[test]
fn functions_and_tasks_in_static_units() {
    let out = check_static(
        "calls_basic",
        r#"
module top;
  logic clk = 0;
  logic [7:0] q = 0, acc = 0, xr = 0, zr = 0;
  wire [7:0] s1;
  function automatic [7:0] mix(input [7:0] a, input [7:0] b);
    logic [7:0] t;
    t = a ^ {b[3:0], b[7:4]};
    return t + 8'd3;
  endfunction
  function [7:0] sq(input [3:0] a);
    logic [7:0] w;
    w = a * a;
    return w;
  endfunction
  function [7:0] twice(input [7:0] a);
    return mix(a, sq(a[3:0]));
  endfunction
  task automatic swapadd(inout [7:0] x, input [7:0] y, output [7:0] z);
    x = x + y;
    z = x ^ y;
  endtask
  assign s1 = mix(q, acc);
  always #1 clk = ~clk;
  always_ff @(posedge clk) begin
    q <= twice(q) + 8'd1;
    acc <= acc + sq(q[3:0]);
  end
  always_ff @(posedge clk) swapadd(xr, q, zr);
  integer i;
  initial begin
    for (i = 0; i < 20; i++) begin
      @(negedge clk);
      $display("%0d: q=%0d acc=%0d s1=%0d xr=%0d zr=%0d", i, q, acc, s1, xr, zr);
    end
    $finish;
  end
endmodule
"#,
    );
    // Recorded from the reference Verilator (`--binary --timing`).
    assert!(
        out.starts_with(
            "0: q=4 acc=0 s1=7 xr=0 zr=0\n1: q=9 acc=16 s1=11 xr=4 zr=0\n2: q=32 acc=97 s1=57 xr=13 zr=4\n"
        ),
        "{out}"
    );
    assert!(
        out.contains("19: q=201 acc=86 s1=175 xr=114 zr=182\n"),
        "{out}"
    );
}

/// A static function whose local carries a value from one call to the next keeps it in the state of
/// the static code (LRM 13.3.1; `CARC_NO_STATIC_STATE=1` refuses such a function), and a function
/// that assigns each local first needs no state. Both run static and must print what the
/// interpreter prints.
#[test]
fn static_function_locals_between_calls() {
    for (name, body, taken) in [
        // `c` is read before it is written: it keeps counting across calls (state of the unit).
        (
            "calls_static_keep",
            "logic [7:0] c; c = c + 8'd1; return c ^ a;",
            true,
        ),
        // `c` is assigned first: nothing survives a call.
        (
            "calls_static_fresh",
            "logic [7:0] c; c = a + 8'd1; return c ^ a;",
            true,
        ),
    ] {
        let src = format!(
            r#"
module top;
  logic clk = 0;
  logic [7:0] q = 0;
  function [7:0] f(input [7:0] a);
    {body}
  endfunction
  always #1 clk = ~clk;
  always_ff @(posedge clk) q <= f(q) + f(q + 8'd1);
  integer i;
  initial begin
    for (i = 0; i < 12; i++) begin
      @(negedge clk);
      $display("%0d: q=%0d", i, q);
    end
    $finish;
  end
endmodule
"#
        );
        let d = elaborate_src(name, &src);
        let want = interp(&d);
        let got = run_generated(&d, name);
        assert_eq!(want, got, "{name}: native differs from the interpreter");
        assert_eq!(last_static_units() > 0, taken, "{name}: static path taken");
    }
}

/// A non-suspending `initial` that assigns a variable a clocked block also writes runs once before
/// any edge, so it does not make the variable dynamic-and-static (the schedule places it
/// `Initial`). The design must stay on the static path and print what the interpreter prints.
#[test]
fn initial_write_plus_clocked_writer_is_static() {
    let out = check_static(
        "initial_once",
        r#"
module top;
  logic clk = 0;
  logic [7:0] q;
  logic [7:0] w;
  initial q = 8'd5;
  initial w = 8'd9;
  always #1 clk = ~clk;
  always_ff @(posedge clk) begin
    q <= q * 8'd3 + 8'd1;
    w <= w ^ q;
  end
  integer i;
  initial begin
    for (i = 0; i < 8; i++) begin
      @(negedge clk);
      $display("%0d: q=%0d w=%0d", i, q, w);
    end
    $finish;
  end
endmodule
"#,
    );
    // Recorded from the reference Verilator (it warns about the two writers; -Wno-fatal).
    assert!(out.starts_with("0: q=16 w=12\n1: q=49 w=28\n"), "{out}");
    assert!(out.contains("7: q=245 w=105\n"), "{out}");
}

/// t_math_cv_concat: `clk` is only written (by the initial block) and waited on (`@(negedge clk)`).
/// The optimiser's dead-variable pass ignored process sensitivity, deleted the writes to `clk`
/// and the clocked block never ran (interpreter and native alike printed 0). Verilator prints 3.
#[test]
fn variable_only_written_and_waited_on_is_live() {
    let d = elaborate_src(
        "cv_concat",
        r#"
module t;
  reg clk;
  reg signed [28:28] in1;
  reg signed [21:8] reg_10;
  always @(negedge clk) begin
    reg_10[14:8] <= {1'b1, ~((in1[28:28] & ~(in1[28:28])))};
  end
  initial begin
    clk = 1; in1 = 1'b0; reg_10 = '0;
    #2; clk = 0;
    #2; $display("a %0d", reg_10);
    in1 = 1'b1; clk = 1;
    #2; clk = 0;
    #2; $display("b %0d", reg_10);
    $finish;
  end
endmodule
"#,
    );
    let want = interp(&d);
    let got = run_generated(&d, "cv_concat");
    // Recorded from the reference Verilator (`--binary --timing`).
    assert!(want.1.starts_with("a 3\nb 3\n"), "interp: {want:?}");
    assert_eq!(want, got);
}

/// t_event_control_star_never: `always @* a = 100;` reads nothing, so it never runs (Verilator
/// and the LRM's wait-for-an-event). The static comb evaluation must not run it at time 0.
#[test]
fn always_star_without_reads_never_runs() {
    let d = elaborate_src(
        "star_never",
        r#"
module t;
  int a;
  always @* a = 100;
  initial begin
    #1;
    $display("a=%0d", a);
    $finish;
  end
endmodule
"#,
    );
    let want = interp(&d);
    let got = run_generated(&d, "star_never");
    assert!(want.1.starts_with("a=0\n"), "interp: {want:?}");
    assert_eq!(want, got);
}
