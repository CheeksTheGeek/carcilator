// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Loop unrolling and bit-loop folding of static units (lane v8-unroll).
mod common;
use common::*;
use std::path::PathBuf;

fn elaborate_src(name: &str, src: &str) -> carc_ir::Design {
    let dir = std::env::var_os("TMPDIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("carc-cn-unroll");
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

fn check(name: &str, src: &str, expect: &str) -> (String, usize) {
    check_cfg(name, src, expect, 512)
}

fn check_cfg(name: &str, src: &str, expect: &str, count: u64) -> (String, usize) {
    let mut d = elaborate_src(name, src);
    if let Some(p) = std::env::var_os("CARC_DUMP_CIR") {
        std::fs::write(p, carc_ir::print::print(&d)).unwrap();
    }
    let want = interp(&d);
    assert!(
        want.1.contains(expect),
        "{name}: interpreter output: {}",
        want.1
    );
    let folded = carc_codegen_native::fold_bit_loops(
        &mut d,
        &carc_codegen_native::BitFoldConfig {
            count,
            stmts: 30000,
        },
    );
    carc_ir::verify(&d).expect("folded design verifies");
    let got = run_generated(&d, name);
    assert_eq!(want, got, "{name}: native differs from the interpreter");
    assert!(last_static_units() > 0, "{name}: nothing static");
    assert_eq!(
        last_forced_dynamic(),
        0,
        "{name}: a unit stayed on the event kernel"
    );
    let text = last_source();
    if let Some(p) = std::env::var_os("CARC_DUMP_SRC") {
        std::fs::write(p, &text).unwrap();
    }
    (text, folded)
}

const KECCAK: &str = r#"
module top;
  logic clk = 0;
  always #5 clk = ~clk;
  localparam int W = 64;
  localparam int Width = 1600;
  typedef logic [4:0][4:0][W-1:0] box_t;
  function automatic box_t bitarray_to_box(logic [Width-1:0] s_in);
    automatic box_t box;
    for (int y = 0 ; y < 5 ; y++) begin
      for (int x = 0 ; x < 5 ; x++) begin
        for (int z = 0 ; z < W ; z++) begin
          box[x][y][z] = s_in[W*(5*y+x) + z];
        end
      end
    end
    return box;
  endfunction
  function automatic logic [Width-1:0] box_to_bitarray(box_t state);
    automatic logic [Width-1:0] bitarray;
    for (int y = 0 ; y < 5 ; y++) begin
      for (int x = 0 ; x < 5 ; x++) begin
        for (int z = 0 ; z < W ; z++) begin
          bitarray[W*(5*y+x)+z] = state[x][y][z];
        end
      end
    end
    return bitarray;
  endfunction
  logic [Width-1:0] a, c;
  box_t b;
  int n = 0;
  initial #205 $finish;
  always @(posedge clk) begin
    n <= n + 1;
    for (int i = 0; i < 25; i++) a[64*i +: 64] <= (64'(n) + 64'(i)) * 64'h9e3779b97f4a7c15;
  end
  assign b = bitarray_to_box(a);
  assign c = box_to_bitarray(b);
  always @(posedge clk) if (n > 0) $display("%h %h", b[3][2] ^ b[0][4] ^ b[4][4], c ^ a);
endmodule
"#;

#[test]
fn keccak_bit_transposition() {
    let (_text, folded) = check("ul_keccak", KECCAK, "");
    assert_eq!(folded, 2);
}

/// Bitwise lanes: xor/and/not of two loads and an invariant bit, loops that start above 0, a loop
/// with `<=`, and the induction variable read after the loop.
#[test]
fn bitwise_lanes_with_invariant_bits() {
    let src = r#"
module top;
  logic clk = 0;
  always #5 clk = ~clk;
  function automatic logic [199:0] mix(logic [199:0] a, logic [199:0] b, logic s);
    logic [199:0] r;
    int i, j;
    r = '0;
    for (i = 3; i < 41; i++) r[i + 20] = (a[i + 7] ^ ~b[i]) & s;
    for (j = 0; j <= 30; j++) r[150 + j] = a[100 + j] | b[2 * 0 + j] ^ s;
    $display("i=%0d j=%0d", i, j);
    return r;
  endfunction
  logic [199:0] a, b, c;
  logic s;
  int n = 0;
  initial #165 $finish;
  always @(posedge clk) begin
    n <= n + 1;
    a <= {4{50'(n) * 50'h2545f4914f6cdd1d}} ^ 200'(n);
    b <= {a[99:0], a[199:100]} + 200'(n);
    s <= n[0];
  end
  assign c = mix(a, b, s);
  always @(posedge clk) if (n > 0) $display("%h", c);
endmodule
"#;
    let (_t, folded) = check("ul_lanes", src, "i=41 j=31");
    assert_eq!(folded, 2);
}

/// A window that leaves its parent for some calls: the guard fails and the loop runs as written.
#[test]
fn a_partly_out_of_range_window_runs_the_loop() {
    let src = r#"
module top;
  logic clk = 0;
  always #5 clk = ~clk;
  function automatic logic [99:0] sh(logic [99:0] a, int off, int to);
    logic [99:0] r;
    r = '0;
    for (int i = 0; i < 40; i++) r[i + to] = a[i + off];
    return r;
  endfunction
  logic [99:0] a, c;
  int n = 0;
  initial #285 $finish;
  always @(posedge clk) begin
    n <= n + 1;
    a <= {2{50'(n) * 50'h2545f4914f6cdd1d}} | 100'(n);
  end
  assign c = sh(a, (n * 7) % 90 - 5, (n * 13) % 80 - 3);
  always @(posedge clk) if (n > 0) $display("%0d %h", n, c);
endmodule
"#;
    let (_t, folded) = check("ul_range", src, "");
    assert_eq!(folded, 1);
}

/// Loops that are not unit-stride copies stay loops; so does one over `--unroll-count`.
#[test]
fn other_loops_are_left_alone() {
    let src = r#"
module top;
  logic clk = 0;
  always #5 clk = ~clk;
  function automatic logic [63:0] rev(logic [63:0] a);
    logic [63:0] r;
    for (int i = 0; i < 64; i++) r[i] = a[63 - i];
    return r;
  endfunction
  function automatic logic [63:0] smear(logic [63:0] a);
    logic [63:0] r;
    r = a;
    for (int i = 0; i < 63; i++) r[i + 1] = r[i];
    return r;
  endfunction
  logic [63:0] a, b, c;
  int n = 0;
  initial #85 $finish;
  always @(posedge clk) begin
    n <= n + 1;
    a <= 64'(n) * 64'h9e3779b97f4a7c15;
  end
  assign b = rev(a);
  assign c = smear(a);
  always @(posedge clk) if (n > 0) $display("%h %h", b, c);
endmodule
"#;
    let (_t, folded) = check("ul_other", src, "");
    assert_eq!(folded, 0);
    let copy = KECCAK;
    let (_t, folded) = check_cfg("ul_count", copy, "", 32);
    assert_eq!(folded, 0, "--unroll-count 32 is below the 64 iterations");
}

/// Keccak theta's `D[x][z] = C[x-1][z] ^ C[x+1][z-1]`: the rotation `z == 0 ? W-1 : z-1` cuts
/// the 64 iterations into two unit-stride pieces; the parameter-table row indices are invariant.
#[test]
fn a_rotated_load_cuts_the_loop_into_pieces() {
    let src = r#"
module top;
  logic clk = 0;
  always #5 clk = ~clk;
  localparam int W = 64;
  typedef logic [4:0][W-1:0] plane_t;
  localparam int ThetaIndexX1 [5] = '{4, 0, 1, 2, 3};
  localparam int ThetaIndexX2 [5] = '{1, 2, 3, 4, 0};
  function automatic plane_t dcol(plane_t c);
    plane_t d;
    for (int x = 0 ; x < 5 ; x++) begin
      for (int z = 0 ; z < W ; z++) begin
        int index_z;
        index_z = (z == 0) ? W-1 : z-1;
        d[x][z] = c[ThetaIndexX1[x]][z] ^ c[ThetaIndexX2[x]][index_z];
      end
    end
    return d;
  endfunction
  plane_t a, d;
  int n = 0;
  initial #165 $finish;
  always @(posedge clk) begin
    n <= n + 1;
    for (int i = 0; i < 5; i++) a[i] <= (64'(n) + 64'(i)) * 64'h9e3779b97f4a7c15;
  end
  assign d = dcol(a);
  always @(posedge clk) if (n > 0) $display("%h", d);
endmodule
"#;
    let (_t, folded) = check("ul_theta", src, "");
    assert_eq!(folded, 1);
}

/// A small unpacked array is a `[T; N]` field of the state (no `Vec` pointer, constant bound); a
/// large one stays a `Vec`. Dynamic reads and writes, a wide element and an out-of-range index
/// keep the interpreter's results.
#[test]
fn small_unpacked_arrays_are_inline_fields() {
    let src = r#"
module top;
  logic clk = 0;
  always #5 clk = ~clk;
  logic [31:0] sm [8];
  logic [99:0] wd [4];
  logic [7:0] bg [1048576];
  int n = 0;
  logic [31:0] q, r;
  logic [99:0] w;
  initial #205 $finish;
  always @(posedge clk) begin
    n <= n + 1;
    sm[n % 8] <= 32'(n) * 32'h9e3779b9;
    wd[n % 4] <= {3{33'(n)}} + 100'(n);
    bg[(n * 4099) % 1048576] <= 8'(n);
    q <= sm[(n + 3) % 8] + sm[n % 11];
    w <= wd[(n + 1) % 4] ^ wd[n % 5];
    r <= {24'b0, bg[(n * 4099 - 4099) % 1048576]};
  end
  always @(posedge clk) if (n > 0) $display("%h %h %h", q, w, r);
endmodule
"#;
    let (text, _) = check("ul_arrays", src, "");
    assert!(
        text.contains(": [u32; 8],") && text.contains(": [u128; 4],"),
        "the small arrays are not inline fields"
    );
    assert!(text.contains(": Vec<u8>,"), "the large array is not a Vec");
}

/// A loop in a process that stores to a module variable and reads another one is left alone (ports
/// may alias storage, so the order of the bit stores could be observable); the result is the
/// interpreter's.
#[test]
fn module_variable_loops_stay_loops() {
    let src = r#"
module top;
  logic clk = 0;
  always #5 clk = ~clk;
  logic [47:0] x, y;
  int n = 0;
  initial #85 $finish;
  always @(posedge clk) begin
    n <= n + 1;
    x <= 48'(n) * 48'h9e3779b97f4a;
  end
  always_comb begin
    y = '0;
    for (int i = 0; i < 24; i++) y[i + 8] = x[i] ^ x[i + 3];
  end
  always @(posedge clk) if (n > 0) $display("%h", y);
endmodule
"#;
    let (_t, folded) = check("ul_modvar", src, "");
    assert_eq!(folded, 0);
}
