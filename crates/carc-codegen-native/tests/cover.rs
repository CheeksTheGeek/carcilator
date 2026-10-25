// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Coverage of the static path, construct by construct: each design contains one construct the
//! static partition once rejected; the generated program must equal the interpreter's and
//! `last_static_units() > 0` proves the typed scheduled path (not the event kernel) ran it.
mod common;
use common::*;
use std::path::PathBuf;

fn elaborate_src(name: &str, src: &str) -> carc_ir::Design {
    let dir = std::env::var_os("TMPDIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("carc-cn-cover-src");
    std::fs::create_dir_all(&dir).expect("mkdir");
    let path = dir.join(format!("{name}.sv"));
    std::fs::write(&path, src).expect("write");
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

/// Run `src` on the interpreter and the native generator; the static path must be taken.
fn check_static(name: &str, src: &str) {
    let d = elaborate_src(name, src);
    let want = interp(&d);
    let got = run_generated(&d, name);
    assert_eq!(want, got, "{name}: native differs from the interpreter");
    assert!(
        last_static_units() > 0,
        "{name}: the static path was not taken"
    );
    assert!(!want.1.is_empty(), "{name}: the design printed nothing");
}

#[test]
fn casez_casex_inside_and_range_items() {
    check_static(
        "cz",
        r#"
module top;
  logic clk = 0;
  logic [7:0] x = 0, y = 0, w = 0;
  logic [3:0] z = 0;
  always #1 clk = ~clk;
  always_ff @(posedge clk) begin
    x <= x + 8'd37;
    casez (x[7:5])
      3'b1??: y <= y + 1;
      3'b01?: y <= y + 2;
      default: y <= y ^ 8'h5a;
    endcase
    casex (x[3:0])
      4'b1x00: w <= w + 3;
      4'b0zz1: w <= w + 5;
      default: w <= w ^ 8'h11;
    endcase
    case (x) inside
      [8'd10:8'd20]: z <= z + 1;
      8'd33, 8'd34: z <= z + 3;
      default: ;
    endcase
  end
  initial begin
    repeat (300) @(posedge clk);
    $display("%h %h %h %h", x, y, z, w);
    $finish;
  end
endmodule
"#,
    );
}

#[test]
fn inside_operator_and_power() {
    check_static(
        "insidepow",
        r#"
module top;
  logic clk = 0;
  logic [7:0] a = 1;
  logic [15:0] p = 0;
  logic [31:0] q = 0;
  logic signed [7:0] sa = -3;
  logic signed [7:0] n = 0;
  logic i1 = 0, i2 = 0;
  always #1 clk = ~clk;
  always_ff @(posedge clk) begin
    a <= a * 8'd3 + 8'd1;
    i1 <= a inside {[8'd10:8'd50], 8'd200, 8'b1010_1???};
    i2 <= !(a inside {8'd7, 8'd9});
    p <= 16'd3 ** a[3:0];
    q <= 32'd7 ** n[3:0] + (sa ** 3);
    n <= n - 1;
    sa <= sa - 1;
  end
  initial begin
    repeat (300) @(posedge clk);
    $display("%h %h %h %h %h", a, p, q, i1, i2);
    $finish;
  end
endmodule
"#,
    );
}
