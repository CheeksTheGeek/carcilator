// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Code size of the bit-select helpers (lane v8-codesz): `setb` of a vector of 65..128 bits with a
//! variable offset was a loop of `w` single-bit steps that LLVM unrolled (a 31-bit window: about 460
//! instructions at every site, in the hot path). A window inside the vector is now one masked insert,
//! the bit-by-bit loops of `selb`/`setb`/`selb64`/`setb64` are out-of-line `#[cold]` functions.
//! The result equals the interpreter's for windows inside, across either end and entirely outside.
mod common;
use common::*;
use std::path::PathBuf;

fn elaborate_src(name: &str, src: &str) -> carc_ir::Design {
    let dir = std::env::var_os("TMPDIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("carc-cn-codesz");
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

const SRC: &str = r#"
module top;
  reg clk = 0;
  reg [123:0] a = 124'h0123_4567_89ab_cdef_0123_4567_89ab_cde;
  reg [99:0]  b = 100'hf_0123_4567_89ab_cdef_0123_4567;
  reg [127:0] c = 128'h0f1e_2d3c_4b5a_6978_8796_a5b4_c3d2_e1f0;
  reg [127:0] e = 0;
  reg signed [7:0] si = -40;
  reg [7:0] i = 0;
  reg [123:0] ra, rb;
  reg [127:0] sum = 0;
  integer k;
  // variable-offset reads (the window starts below 0, inside, across the top, outside)
  always_comb begin
    ra = {93'b0, a[si +: 31]} ^ {116'b0, a[i +: 8]} ^ {123'b0, a[i]};
    rb = {69'b0, b[si +: 31]} ^ {92'b0, b[i +: 8]} ^ {99'b0, b[i]};
  end
  // variable-offset writes: 31, 1, 128 and 40 bits
  always @(posedge clk) begin
    a[si +: 31] <= {i[6:0], ra[23:0]};
    a[i] <= ~b[i[6:0] % 100];
    b[i +: 40] <= c[63:24] ^ {32'b0, i};
    c[i[1:0] +: 128] <= {c[6:0], c[127:7]} ^ {120'b0, i};
    e[si +: 31] <= e[127:97] ^ 31'h5555_5555 ^ {23'b0, i};
    si <= si + 7;
    i <= i + 13;
    sum <= {sum[124:0], sum[127:125]} ^ {4'b0, ra} ^ {28'b0, rb} ^ c ^ e;
  end
  initial begin
    for (k = 0; k < 600; k = k + 1) begin #1 clk = 1; #1 clk = 0; end
    $display("sum=%h a=%h b=%h c=%h e=%h", sum, a, b, c, e);
    $finish;
  end
endmodule
"#;

#[test]
fn wide_variable_offset_writes_are_word_operations() {
    let d = elaborate_src("codesz", SRC);
    let want = interp(&d);
    assert!(want.1.contains("sum="), "interpreter output: {}", want.1);
    let got = run_generated(&d, "codesz");
    assert_eq!(want, got, "native differs from the interpreter");
    assert_eq!(
        last_forced_dynamic(),
        0,
        "a unit stayed on the event kernel"
    );
    let src = last_source();
    let calls = src
        .lines()
        .filter(|l| !l.trim_start().contains("fn "))
        .map(|l| l.matches("setb(").count() + l.matches("selb(").count())
        .sum::<usize>();
    assert!(calls >= 4, "the 128-bit helpers are not exercised: {calls} calls");
    assert!(
        src.contains("pub fn setb_slow(") && src.contains("#[cold]"),
        "the slow path of setb is not out of line"
    );
    assert!(
        src.contains("if w != 0 && l >= 0 && l + i64::from(w) <= i64::from(wv) {"),
        "setb has no in-range fast path"
    );
}

const SRC_LIMB: &str = r#"
module top;
  reg clk = 0;
  reg [511:0] a = {8{64'h0123_4567_89ab_cdef}} ^ {64'h1111_2222_3333_4444, 448'h0};
  reg [511:0] b = 0;
  reg [9:0] i = 0;
  reg [511:0] sum = 0;
  reg [63:0] r1, r2, r3;
  reg [69:0] r4;
  reg [127:0] r5;
  integer k;
  // variable-offset reads and writes of 1, 5, 32, 40, 64, 70 and 128 bits, inside one limb, across a
  // limb boundary and across the top
  always_comb begin
    r1 = {63'b0, a[i]} ^ {59'b0, a[i +: 5]} ^ {32'b0, a[i +: 32]};
    r2 = {24'b0, a[i +: 40]} ^ a[i +: 64];
    r3 = a[(i ^ 10'h155) +: 64];
    r4 = a[i +: 70];
    r5 = a[i +: 128];
  end
  always @(posedge clk) begin
    b[i] <= ~a[i + 3];
    b[i +: 5] <= r1[4:0] ^ i[4:0];
    b[i +: 32] <= r1[31:0] ^ {22'b0, i};
    b[(i * 3) +: 40] <= r2[39:0];
    b[(i + 9) +: 64] <= r3 ^ {54'b0, i};
    b[(i ^ 10'h0aa) +: 70] <= r4;
    b[(i + 31) +: 128] <= r5;
    a[(i + 17) +: 33] <= b[(i * 5) +: 33];
    i <= i + 29;
    sum <= {sum[510:0], sum[511]} ^ b ^ a ^ {r5, r4[63:0], r3, r2, r1, 64'b0, 64'b0, 64'b0};
  end
  initial begin
    for (k = 0; k < 700; k = k + 1) begin #1 clk = 1; #1 clk = 0; end
    $display("sum=%h a=%h b=%h", sum, a, b);
    $finish;
  end
endmodule
"#;

/// The in-limb fast path of `w_get` / `w_put` (a window of at most 64 bits inside one limb, at a variable
/// offset) equals the interpreter for windows inside one limb, across a limb boundary and across the top.
#[test]
fn single_limb_windows_at_variable_offsets_keep_the_result() {
    let d = elaborate_src("codesz_limb", SRC_LIMB);
    let want = interp(&d);
    assert!(want.1.contains("sum="), "interpreter output: {}", want.1);
    let got = run_generated(&d, "codesz_limb");
    assert_eq!(want, got, "native differs from the interpreter");
    assert_eq!(last_forced_dynamic(), 0, "a unit stayed on the event kernel");
    let src = last_source();
    let dynamic = src
        .lines()
        .filter(|l| !l.trim_start().starts_with("pub fn "))
        .filter(|l| (l.contains("w_put(") || l.contains("w_get(")) && l.contains(", lb,"))
        .count();
    assert!(dynamic >= 3, "no variable-offset w_get / w_put in the source: {dynamic}");
    assert!(
        src.contains("if w <= 64 && b + w <= 64 {"),
        "w_get / w_put have no single-limb path"
    );
}
