// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! `force` of part of a variable that static units drive and read (lane v8-cal3). The Caliptra
//! testbench forces bits of `kv_reg_hwif_in`, which a comb process drives and clocked logic reads;
//! the forced variable used to be a kernel cell, so every reader and driver of it ran on the event
//! kernel. Now only the force/release statements stay dynamic: the variable is a native field with
//! a force mask that every blocking store of the static units honours (`carc-interp` `store_cell`:
//! writes to the forced bits are discarded, a release keeps the value until the next write).
mod common;
use common::*;
use std::path::PathBuf;

fn elaborate_src(name: &str, src: &str) -> carc_ir::Design {
    let dir = std::env::var_os("TMPDIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("carc-cn-forcenat");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(format!("{name}.sv"));
    std::fs::write(&path, src).unwrap();
    let opts = carc_options::options::Options::parse(&[
        "--binary".to_string(),
        "-Wno-fatal".to_string(),
        "--timing".to_string(),
        path.display().to_string(),
    ])
    .expect("options");
    let mut diag = carc_util::Diag::new_buffered();
    let sd = carc_front::compile(&opts, &mut diag).expect("slang design");
    assert_eq!(diag.error_count(), 0, "{}", diag.take_output());
    let mut d = carc_elab::elaborate(&sd, &mut diag);
    assert_eq!(diag.error_count(), 0, "{}", diag.take_output());
    carc_opt::optimize(&mut d, &carc_opt::Options::default());
    carc_ir::verify(&d).expect("verifies");
    d
}

/// Native equals the interpreter, and no more than `max_dyn` units (the force/release process and
/// the clock generator) stay on the event kernel.
fn check(name: &str, src: &str, max_dyn: usize) {
    let d = elaborate_src(name, src);
    let want = interp(&d);
    let got = run_generated(&d, name);
    assert_eq!(
        want, got,
        "{name}: native differs from the interpreter\n{}",
        want.1
    );
    assert!(last_static_units() > 0, "{name}: nothing static");
    assert!(
        last_dynamic_units() <= max_dyn,
        "{name}: {} dynamic units (want <= {max_dyn})",
        last_dynamic_units()
    );
}

/// A comb process drives all of `v`, clocked and comb logic read it, the testbench forces one byte,
/// the driver keeps writing while it is forced, then releases.
#[test]
fn partly_forced_comb_driven_vector() {
    check(
        "fn_part",
        r#"
module top;
  logic clk = 0; always #5 clk = ~clk;
  logic [3:0] n = 0;
  logic [39:0] v; logic [7:0] q, r;
  always_comb begin v = '0; v[n[1:0]*8 +: 8] = {4'h5, n}; v[39:32] = ~{4'h5, n}; end
  always @(posedge clk) begin n <= n + 1; q <= v[15:8]; end
  always_comb r = v[39:32] ^ v[7:0];
  always @(posedge clk) $display("%0t n=%0d v=%h q=%h r=%h", $time, n, v, q, r);
  initial begin
    #12 force v[15:8] = 8'hAA;
    #30 force v[39:32] = 8'h3C;
    #30 release v[15:8];
    #30 release v[39:32];
    #40 $finish;
  end
endmodule
"#,
        2,
    );
}

/// The same over a wide (more than 128 bits) variable and run-time-indexed readers.
#[test]
fn partly_forced_wide_vector() {
    check(
        "fn_wide",
        r#"
module top;
  logic clk = 0; always #5 clk = ~clk;
  logic [3:0] n = 0;
  logic [199:0] v; logic [15:0] q;
  logic [2:0] sel = 3;
  always_comb begin v = '0; for (int i = 0; i < 25; i++) v[i*8 +: 8] = 8'(i) + {4'h0, n}; end
  always @(posedge clk) begin n <= n + 1; q <= v[sel*8 +: 16]; end
  always @(posedge clk) $display("%0t n=%0d q=%h v=%h", $time, n, q, v);
  initial begin
    #12 force v[24 +: 8] = 8'hEE;
    #30 sel = 5;
    #10 force v[136 +: 8] = 8'h77;
    #30 release v[24 +: 8];
    #30 force v = {25{8'h01}};
    #30 release v;
    #40 $finish;
  end
endmodule
"#,
        2,
    );
}

/// A whole-variable force and a release that keeps the forced value until the driver writes again.
#[test]
fn whole_force_and_release_keep_the_value() {
    check(
        "fn_whole",
        r#"
module top;
  logic clk = 0; always #5 clk = ~clk;
  logic [3:0] n = 0;
  logic [15:0] v; logic [15:0] q;
  always_comb v = {12'h0, n} + 16'h100;
  always @(posedge clk) begin n <= n + 1; q <= v; end
  always @(posedge clk) $display("%0t n=%0d v=%h q=%h", $time, n, v, q);
  initial begin
    #12 force v = 16'hBEEF;
    #20 release v;
    #3 $display("after release v=%h", v);
    #40 force v[3:0] = 4'h9;
    #20 release v[3:0];
    #40 $finish;
  end
endmodule
"#,
        2,
    );
}

/// Caliptra's shape: a child instance's comb process drives the variable and the testbench forces
/// part of it through a hierarchical name; a clocked sibling reads it.
#[test]
fn hierarchical_force_of_a_child_variable() {
    check(
        "fn_hier",
        r#"
module kv(input logic clk, input logic [3:0] n, output logic [7:0] q);
  logic [31:0] hwif_in;
  always_comb begin hwif_in = '0; for (int i = 0; i < 4; i++) hwif_in[i*8 +: 8] = 8'(i) + {4'h0, n}; end
  always @(posedge clk) q <= hwif_in[23:16] ^ hwif_in[7:0];
endmodule
module top;
  logic clk = 0; always #5 clk = ~clk;
  logic [3:0] n = 0; logic [7:0] q;
  kv u(.clk(clk), .n(n), .q(q));
  always @(posedge clk) begin n <= n + 1; $display("%0t n=%0d q=%h in=%h", $time, n, q, u.hwif_in); end
  initial begin
    #12 force u.hwif_in[23:16] = 8'hF0;
    #30 release u.hwif_in[23:16];
    #30 force u.hwif_in[7:0] = 8'h0F;
    #30 release u.hwif_in[7:0];
    #20 $finish;
  end
endmodule
"#,
        2,
    );
}

/// A forced register: the clocked process that drives it writes non-blockingly. The commit pass of
/// the static clocked group puts the forced bits back (v8-cal4: the store used to be refused and the
/// unit ran on the event kernel), while a static reader looks at it.
#[test]
fn forced_register_with_a_nonblocking_driver() {
    check(
        "fn_nba",
        r#"
module top;
  logic clk = 0; always #5 clk = ~clk;
  logic [3:0] n = 0;
  logic [15:0] r; logic [7:0] q;
  always @(posedge clk) begin n <= n + 1; r <= {12'h0, n} * 16'h111; end
  always_comb q = r[15:8] ^ r[7:0];
  always @(posedge clk) $display("%0t n=%0d r=%h q=%h", $time, n, r, q);
  initial begin
    #12 force r[7:4] = 4'hA;
    #30 release r[7:4];
    #3 $display("after release r=%h", r);
    #30 force r = 16'hFFFF;
    #20 release r;
    #40 $finish;
  end
endmodule
"#,
        2,
    );
}

/// Partial and wide non-blocking stores to a forced register (a field of a 200-bit register, a
/// whole 40-bit one, a bit select) with a mix of forced and free bits.
#[test]
fn forced_registers_with_partial_and_wide_nonblocking_stores() {
    check(
        "fn_nba2",
        r#"
module top;
  logic clk = 0; always #5 clk = ~clk;
  logic [3:0] n = 0;
  logic [199:0] w; logic [39:0] m; logic [7:0] q;
  always @(posedge clk) begin
    n <= n + 1;
    w[n*8 +: 8] <= {4'hC, n};
    w[199] <= n[0];
    m <= {n, n, n, n, n, n, n, n, n, n};
    if (n[1]) m[3:0] <= 4'h7;
  end
  always_comb q = w[15:8] ^ m[39:32];
  always @(posedge clk) $display("%0t n=%0d w=%h m=%h q=%h", $time, n, w, m, q);
  initial begin
    #12 force w[15:8] = 8'hAA; force m[19:12] = 8'h5A;
    #30 force w[199] = 1'b1;
    #30 release w[15:8];
    #30 release m[19:12]; release w[199];
    #3 $display("after release w=%h m=%h", w, m);
    #30 force m = 40'hFF_FFFF_FFFF;
    #20 release m;
    #40 $finish;
  end
endmodule
"#,
        2,
    );
}

/// Dynamic code waits on a forced variable that static code drives.
#[test]
fn forced_variable_with_a_dynamic_waiter() {
    let d = elaborate_src(
        "fn_wait",
        r#"
module top;
  logic clk = 0; always #5 clk = ~clk;
  logic [3:0] n = 0;
  logic [31:0] v;
  always_comb begin v = '0; v[7:0] = {4'h1, n}; v[31:24] = ~{4'h0, n}; end
  always @(posedge clk) n <= n + 1;
  always @(v) if ($time > 0) $display("%0t v changed to %h", $time, v);
  initial begin
    #12 force v[7:0] = 8'h5C;
    #30 force v[31:24] = 8'hC3;
    #30 release v[7:0];
    #30 release v[31:24];
    #40 $finish;
  end
endmodule
"#,
    );
    let want = interp(&d);
    let got = run_generated(&d, "fn_wait");
    assert_eq!(
        want, got,
        "native differs from the interpreter\n{}\n---native\n{}",
        want.1, got.1
    );
}

/// A forced wide register (non-blocking driver) and a forced narrow variable that a process with
/// delays writes blockingly while it is forced: both writes to forced bits are discarded.
#[test]
fn forced_wide_register_and_dynamic_blocking_writes() {
    let d = elaborate_src(
        "fn_wide_nba",
        r#"
module top;
  logic clk = 0; always #5 clk = ~clk;
  logic [3:0] n = 0;
  logic [159:0] r; logic [7:0] b; logic [7:0] q;
  always @(posedge clk) begin n <= n + 1; r <= {20{4'hF}} ^ {40{n}}; end
  always_comb q = r[7:0] ^ r[159:152];
  always @(posedge clk) $display("%0t n=%0d r=%h b=%h q=%h", $time, n, r, b, q);
  initial begin
    b = 8'h11;
    #12 force r[155:150] = 6'h2A; force b[3:0] = 4'h9;
    #6 b = 8'hEE;
    #20 $display("b=%h", b);
    #20 release b[3:0]; release r[155:150];
    #6 b = 8'h33;
    #4 force r = {5{32'hDEADBEEF}};
    #20 release r;
    #40 $finish;
  end
endmodule
"#,
    );
    let want = interp(&d);
    let got = run_generated(&d, "fn_wide_nba");
    assert_eq!(
        want, got,
        "native differs from the interpreter\n{}\n---native\n{}",
        want.1, got.1
    );
}

/// A variable a continuous assignment drives (an inlined port) goes back to the driver's value on
/// `release`: it keeps its kernel cell, a force mask would keep the forced value.
#[test]
fn continuously_driven_variable_reverts_on_release() {
    let d = elaborate_src(
        "fn_cont",
        r#"
module sub(input wire [7:0] i, output wire [7:0] o);
  assign o = i;
endmodule
module top;
  logic clk = 0; always #5 clk = ~clk;
  reg [7:0] a = 8'h01; wire [7:0] b;
  sub s(.i(a), .o(b));
  always @(posedge clk) $display("%0t a=%h i=%h b=%h", $time, a, s.i, b);
  initial begin
    #12 force s.i = 8'h02;
    #20 release s.i;
    #3 $display("after release i=%h b=%h", s.i, b);
    #10 force s.i[7] = 1'b1; force s.i[3:2] = 2'b11;
    #10 $display("forced bits i=%h b=%h", s.i, b);
    #10 release s.i[7]; release s.i[3:2];
    #3 $display("released i=%h b=%h", s.i, b);
    #30 $finish;
  end
endmodule
"#,
    );
    let want = interp(&d);
    let got = run_generated(&d, "fn_cont");
    assert_eq!(
        want, got,
        "native differs from the interpreter\n{}\n---native\n{}",
        want.1, got.1
    );
}
