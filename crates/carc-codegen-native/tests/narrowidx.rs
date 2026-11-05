// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Narrow variable-index bit selects (lane v8-codeq): a read or write of `x[i +: w]` of a vector of
//! at most 64 bits is done in 64-bit arithmetic with an in-range fast path, not through the
//! 128-bit `selb`/`setb` helpers (shifts of a `u128` by a variable amount, a per-bit loop).
//! Red with `CARC_NO_NARROW_IDX=1`: the generated source then calls `setb(`/`selb(`.
mod common;
use common::*;
use std::path::PathBuf;

fn elaborate_src(name: &str, src: &str) -> carc_ir::Design {
    let dir = std::env::var_os("TMPDIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("carc-cn-narrowidx");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(format!("{name}.sv"));
    std::fs::write(&path, src).unwrap();
    let opts = carc_options::options::Options::parse(&[
        "--binary".to_string(),
        "-Wno-fatal".to_string(),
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

/// Uses of the 128-bit helpers in the generated source, not counting their definitions and the
/// cold paths of the narrow helpers (a line that is only the call).
fn wide_helper_calls(src: &str) -> usize {
    src.lines()
        .filter(|l| {
            let t = l.trim_start();
            !t.contains("fn ") && !t.starts_with("selb(") && !t.starts_with("setb(")
        })
        .map(|l| l.matches("setb(").count() + l.matches("selb(").count())
        .sum()
}

const SRC: &str = r#"
module top;
  reg clk = 0;
  reg [31:0] a = 32'hdead_beef;
  reg [30:0] b = 31'h1234_5678;
  reg [63:0] c = 64'h0123_4567_89ab_cdef;
  reg [7:0]  d = 8'h5a;
  reg signed [7:0] si = 0;
  reg [5:0] i = 0;
  reg [31:0] ra, rb, rc, rd;
  reg [63:0] sum = 0;
  integer k;
  // variable-index bit and part selects (reads), some out of range or negative
  always_comb begin
    ra = {31'b0, a[i]} ^ {28'b0, a[i +: 4]} ^ {24'b0, b[i +: 8]};
    rb = {31'b0, b[si[5:0] +: 1]} ^ {28'b0, d[i +: 4]};
    rc = {31'b0, c[i +: 1]} ^ {16'b0, c[i +: 16]};
    rd = {31'b0, d[si]} ^ {28'b0, a[si +: 4]};
  end
  // variable-index bit and part writes
  always @(posedge clk) begin
    a[i] <= ~a[i + 1];
    b[i +: 3] <= i[2:0] ^ 3'b101;
    c[i +: 12] <= c[63 -: 12] ^ {6'b0, i};
    d[si] <= a[0];
    si <= si + 3;
    i <= (i + 5) % 45;
    sum <= {sum[60:0], sum[63:61]} ^ {32'b0, ra} ^ {rb, 32'b0} ^ {rc, rd} ^ {a[7:0], c[55:0]};
  end
  initial begin
    for (k = 0; k < 400; k = k + 1) begin #1 clk = 1; #1 clk = 0; end
    $display("sum=%h a=%h b=%h c=%h d=%h", sum, a, b, c, d);
    $finish;
  end
endmodule
"#;

#[test]
fn narrow_variable_index_selects_avoid_the_wide_helpers() {
    let d = elaborate_src("narrowidx", SRC);
    let want = interp(&d);
    assert!(want.1.contains("sum="), "interpreter output: {}", want.1);
    let got = run_generated(&d, "narrowidx");
    assert_eq!(want, got, "native differs from the interpreter");
    assert_eq!(last_forced_dynamic(), 0, "a unit stayed on the event kernel");
    let src = last_source();
    let n = wide_helper_calls(&src);
    assert_eq!(n, 0, "calls of the 128-bit selb/setb helpers: {n}");
    assert!(
        src.contains("selb64(") && src.contains("setb64("),
        "the narrow helpers are not used"
    );
}
