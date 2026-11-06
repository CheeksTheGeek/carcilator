// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! System functions in clocked static units (Caliptra's `$isunknown` assertion kill flags and
//! `$urandom_range`): no unit is forced onto the event kernel and the output equals the
//! interpreter's.
mod common;
use common::*;
use std::path::PathBuf;

fn elaborate_src(name: &str, src: &str) -> carc_ir::Design {
    let dir = std::env::var_os("TMPDIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("carc-cn-sysfn");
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
    carc_ir::verify(&d).expect("verifies");
    d
}

fn static_same(name: &str, src: &str) {
    let d = elaborate_src(name, src);
    let want = interp(&d);
    assert!(want.1.lines().count() > 3, "{name}: prints nothing");
    let got = run_generated(&d, name);
    assert_eq!(want, got, "{name}: native differs from the interpreter");
    assert!(last_static_units() > 0, "{name}: no static unit");
    assert_eq!(
        last_forced_dynamic(),
        0,
        "{name}: a unit was forced onto the event kernel"
    );
}

#[test]
fn isunknown_in_a_clocked_unit() {
    static_same(
        "isunk",
        r#"
module top;
  logic clk = 0;
  always #5 clk = ~clk;
  logic [7:0] c = 0;
  logic kill = 0;
  always @(posedge clk) begin
    c <= c + 1;
    kill <= $isunknown(c);
    $display("c=%0d kill=%b", c, kill);
    if (c == 6) $finish;
  end
endmodule
"#,
    );
}

#[test]
fn urandom_range_in_a_clocked_unit() {
    static_same(
        "urange",
        r#"
module top;
  logic clk = 0;
  always #5 clk = ~clk;
  logic [7:0] c = 0;
  logic [7:0] r = 0;
  always @(posedge clk) begin
    c <= c + 1;
    r <= $urandom_range(200, 10);
    $display("c=%0d r=%0d", c, r);
    if (c == 8) $finish;
  end
endmodule
"#,
    );
}

/// `$countones` / `$onehot` / `$onehot0` / `$isunknown` outside the clocked groups (Vortex's
/// `VX_popcount`, a continuous assignment): the unit stays static. Red first: "system task context
/// without a warning scope" forced it onto the event kernel. `CARC_NO_PURE_SYS=1` restores that.
#[test]
fn countones_in_a_combinational_unit() {
    static_same(
        "cones_comb",
        r#"
module top;
  logic clk = 0;
  always #5 clk = ~clk;
  logic [15:0] v = 16'h1;
  logic [4:0] n;
  logic oh, oh0, unk;
  assign n = $countones(v);
  assign oh = $onehot(v);
  always_comb oh0 = $onehot0(v);
  assign unk = $isunknown(v);
  always @(posedge clk) begin
    v <= {v[14:0], v[15] ^ v[2]} + 16'd3;
    $display("v=%h n=%0d oh=%b oh0=%b unk=%b", v, n, oh, oh0, unk);
    if (v == 16'h0) $finish;
  end
  initial #200 $finish;
endmodule
"#,
    );
}

/// A string parameter / literal as a `%s` operand of `$display` / `$error` in a clocked unit
/// (Vortex's `ASSERT(0, ("%t: *** %s ...", $time, INSTANCE_ID, ..))`): the unit stays static, the
/// text is the interpreter's. Red first: "non-bit value in the static path (string)" replanned
/// the whole unit (and the register it writes) onto the event kernel. `CARC_NO_STR_ARG=1` restores it.
#[test]
fn string_operand_in_a_clocked_unit() {
    static_same(
        "str_arg",
        r#"
module sub #(parameter string INSTANCE_ID = "x") (input logic clk, input logic [3:0] a, output logic [3:0] q);
  logic [3:0] r = 0;
  assign q = r;
  always @(posedge clk) begin
    case (a)
      4'd1: r <= 4'd5;
      4'd2: r <= 4'd6;
      default: begin
        assert (a == 4'd0) else $error("%t: *** %s invalid addr: %0h (#%0d)", $time, INSTANCE_ID, a, 3);
      end
    endcase
    $display("%s a=%0d r=%0d", "lit", a, r);
  end
endmodule
module top;
  logic clk = 0;
  always #5 clk = ~clk;
  logic [3:0] a = 0;
  logic [3:0] q;
  sub #(.INSTANCE_ID("core0")) u(.clk(clk), .a(a), .q(q));
  always @(posedge clk) begin
    a <= a + 1;
    if (a == 6) $finish;
  end
endmodule
"#,
    );
}

/// A constant-true assertion in an `always_comb` (bsg's `assert (data_width_p % 8 == 0)`) leaves
/// only its `$assertoff` query behind; the query is dead, the unit empties and nothing but the
/// clock generator stays on the event kernel. Red first: the unit was `SideEffectsInComb` dynamic.
/// `CARC_NO_PURE_QUERY_DCE=1` restores that.
#[test]
fn constant_assertion_in_always_comb_is_dead() {
    let d = elaborate_src(
        "const_assert",
        r#"
module m #(parameter int W = 32)(input logic clk, input logic [W-1:0] d, output logic [W-1:0] q);
  always_comb
    assert (W % 8 == 0)
      else $error("data width should be a multiple of 8");
  always_ff @(posedge clk) q <= d;
endmodule
module top;
  logic clk = 0;
  always #5 clk = ~clk;
  logic [31:0] d = 1, q;
  m u(.clk(clk), .d(d), .q(q));
  always @(posedge clk) begin
    d <= d + 1;
    $display("q=%0d", q);
    if (d == 5) $finish;
  end
endmodule
"#,
    );
    let want = interp(&d);
    let got = run_generated(&d, "const_assert");
    assert_eq!(want, got, "native differs from the interpreter");
    // the clock generator is the one dynamic unit
    assert!(
        last_dynamic_units() <= 1,
        "{} dynamic units",
        last_dynamic_units()
    );
}

/// A wide constant / variable under `%d`, `%h`, `%o`, `%b` next to a string literal `%s`
/// in a static unit (t_display_format_wide_decimal): the constant is a number, not text. Red
/// first: the string-operand path rendered the 1024-bit constant's bytes (`0xef`).
#[test]
fn wide_numbers_beside_string_literals() {
    let d = elaborate_src(
        "wide_fmt",
        r#"
module top;
  logic clk = 0;
  always #5 clk = ~clk;
  int cycle = 0;
  bit [1023:0] x;
  initial x = '1;
  always @(posedge clk) begin
    $display("%d", 1024'hffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff);
    $display("%d|%s|%h", x, "lit", 130'h3_ffff_ffff_ffff_ffff_1234);
    $display("%o %b %s", 140'h5_5555_5555_5555_5555_5555_5555_5555_5555, 130'h2_0000_0000_0000_0000_0000_0000_0000_0001, "end");
    x <= x >> 1;
    cycle <= cycle + 1;
    if (cycle == 2) $finish;
  end
endmodule
"#,
    );
    let want = interp(&d);
    assert!(want.1.lines().count() > 6, "{}", want.1);
    assert_eq!(
        want,
        run_generated(&d, "wide_fmt"),
        "native differs from the interpreter"
    );
}
