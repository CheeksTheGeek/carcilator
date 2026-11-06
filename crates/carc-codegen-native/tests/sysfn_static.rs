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
