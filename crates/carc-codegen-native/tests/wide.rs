// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Values wider than 128 bits in the static path (docs/perf-dynamic.md, lane v3-perf3): units that
//! read and write them are static (`[u64; K]` fields), and native equals the interpreter.
mod common;
use common::*;
use std::path::PathBuf;

fn elaborate_src(name: &str, src: &str) -> carc_ir::Design {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("wide");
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

/// Native equals the interpreter, and at least `min_static` units took the static path.
fn check(name: &str, src: &str, min_static: usize) -> String {
    let d = elaborate_src(name, src);
    let want = interp(&d);
    let got = run_generated(&d, name);
    assert_eq!(
        want, got,
        "{name}: native differs from the interpreter\n{src}"
    );
    let n = last_static_units();
    assert!(
        n >= min_static,
        "{name}: {n} static units, wanted at least {min_static}\n{src}"
    );
    got.1
}

/// The `cr_clic_sel` shape of E902: a one-hot select through an array of wide nets, bit by bit.
#[test]
fn onehot_select_through_wide_array() {
    let out = check(
        "wide_sel",
        r#"module top;
  localparam W = 8, N = 40;
  logic clk = 0;
  logic rst = 1;
  logic [63:0] cnt;
  wire [W*N-1:0] din = {5{cnt}} ^ {5{cnt << 3}};
  wire [N-1:0] sel = 40'd1 << (cnt[15:0] % N);
  wire [W-1:0] d2 [N-1:0];
  wire [N-1:0] rev [W-1:0];
  wire [W-1:0] dout;
  genvar i, j;
  for (i = 0; i < N; i++) begin : EX
    assign d2[i][W-1:0] = din[i*W +: W] & {W{sel[i]}};
  end
  for (i = 0; i < N; i++) begin : RI
    for (j = 0; j < W; j++) begin : RJ
      assign rev[j][i] = d2[i][j];
    end
  end
  for (i = 0; i < W; i++) begin : OR
    assign dout[i] = |rev[i][N-1:0];
  end
  always #5 clk = ~clk;
  reg [W-1:0] acc;
  always @(posedge clk) begin
    if (rst) begin cnt <= 64'd7; acc <= 0; end
    else begin cnt <= cnt * 64'd6364136223846793005 + 64'd1442695040888963407; acc <= acc ^ dout; end
  end
  initial begin
    #12 rst = 0;
    repeat (40) begin
      @(negedge clk);
      $display("acc=%h dout=%h", acc, dout);
    end
    $finish;
  end
endmodule
"#,
        10,
    );
    assert!(out.contains("acc="), "{out}");
}

/// Wide registers: concatenation, replication, part selects with constant and dynamic offsets,
/// bitwise and reduction operations, addition, shifts, comparison and a multiplexer. The wide
/// values are only used by static logic; the testbench shows 128-bit folds of them.
#[test]
fn wide_register_operations() {
    let out = check(
        "wide_ops",
        r#"module top;
  logic clk = 0;
  logic rst = 1;
  always #5 clk = ~clk;
  logic [199:0] a, b, c;
  logic [255:0] big;
  logic [9:0] sh;
  logic [15:0] part_c, part_d;
  logic eq, lt, anyb, allb, par;
  logic [199:0] sum, dif, shl, shr, mux, xr, nt;
  logic [63:0] seed;
  assign big = {a[55:0], b, 4'ha};
  assign part_c = big[100 +: 16];
  assign part_d = big[sh +: 16];
  assign sum = a + b;
  assign dif = a - b;
  assign shl = a << sh;
  assign shr = a >> sh;
  assign xr = a ^ b;
  assign nt = ~a;
  assign eq = (a == b);
  assign lt = (a < b);
  assign mux = lt ? a : b;
  assign anyb = |a;
  assign allb = &a;
  assign par = ^b;
  assign c = {4{a[49:0]}};
  wire [127:0] f1 = sum[127:0] ^ sum[199:72] ^ dif[127:0] ^ dif[199:72];
  wire [127:0] f2 = shl[127:0] ^ shl[199:72] ^ shr[127:0] ^ shr[199:72];
  wire [127:0] f3 = mux[127:0] ^ mux[199:72] ^ xr[127:0] ^ nt[199:72] ^ nt[127:0];
  wire [127:0] f4 = big[127:0] ^ big[255:128] ^ c[127:0] ^ c[199:72];
  always @(posedge clk) begin
    if (rst) begin seed <= 64'd1; a <= 0; b <= 200'h3; sh <= 0; end
    else begin
      seed <= seed * 64'd6364136223846793005 + 64'd1442695040888963407;
      a <= {a[135:0], seed};
      b <= {b[135:0], ~seed};
      sh <= sh + 10'd37;
    end
  end
  initial begin
    #12 rst = 0;
    repeat (30) begin
      @(posedge clk); #1;
      $display("%h %h %h %h", f1, f2, f3, f4);
      $display("%h %h %b%b%b%b%b", part_c, part_d, eq, lt, anyb, allb, par);
    end
    $finish;
  end
endmodule
"#,
        10,
    );
    assert!(out.lines().count() >= 30, "{out}");
}

/// Widths at the word boundaries (129, 192, 193, 640), sign extension into a wide value, dynamic
/// selects and inserts that run off either end, shifts by a variable amount, a wide array element
/// stored bit by bit and a wide counter (carry through every word).
#[test]
fn wide_boundaries_and_dynamic_selects() {
    let out = check(
        "wide_bound",
        r#"module top;
  logic clk = 0;
  logic rst = 1;
  always #5 clk = ~clk;
  logic [128:0] w129;
  logic [191:0] w192;
  logic [192:0] w193;
  logic [639:0] w640;
  logic [639:0] sh_l, sh_r;
  logic signed [7:0] sn;
  logic signed [191:0] sx;
  logic [9:0] idx;
  logic [7:0] sel8, sel8b;
  logic [3:0] sel4;
  wire [191:0] ins;
  wire [639:0] arr [0:2];
  reg [63:0] lfsr;
  wire [639:0] e1 = arr[1];
  assign sx = sn;
  assign sel8 = w640[idx +: 8];
  assign sel8b = w193[idx[7:0] -: 8];
  assign sel4 = w192[idx[5:0] +: 4];
  assign sh_l = w640 << idx;
  assign sh_r = w640 >> idx;
  assign arr[0] = w640 ^ {10{lfsr}};
  assign arr[1] = {w193, w192[190:0], w129[126:0], 100'd0, lfsr[31:0]} + 640'd1;
  assign arr[2][639:320] = arr[0][319:0];
  assign arr[2][319:0] = ~arr[1][639:320];
  assign ins = {lfsr[47:0], lfsr[47:0], lfsr[47:0], lfsr[47:0]};
  wire [127:0] f1 = w129[127:0] ^ w192[127:0] ^ w193[127:0] ^ w640[127:0] ^ w640[639:512] ^ sh_l[127:0] ^ sh_l[639:512] ^ sh_r[127:0] ^ sh_r[639:512];
  wire [127:0] f2 = sx[127:0] ^ sx[191:64] ^ e1[127:0] ^ e1[639:512] ^ arr[2][127:0] ^ arr[2][639:512] ^ ins[127:0] ^ ins[191:64];
  always @(posedge clk) begin
    if (rst) begin lfsr <= 64'hace1; w129 <= 0; w192 <= 0; w193 <= 0; w640 <= 1; idx <= 0; sn <= -8'sd3; end
    else begin
      lfsr <= {lfsr[62:0], lfsr[63] ^ lfsr[3] ^ lfsr[2] ^ lfsr[0]};
      w129 <= w129 + {65'd0, lfsr};
      w192 <= w192 + {128'd0, lfsr};
      w193 <= w193 + {129'd0, lfsr};
      w640 <= w640 + {576'd0, lfsr} + {w193[192:0], 447'd0};
      idx <= idx + 10'd13;
      sn <= sn + 8'sd29;
    end
  end
  initial begin
    #12 rst = 0;
    repeat (60) begin
      @(posedge clk); #1;
      $display("%h %h %h %h %h %h", f1, f2, sel8, sel8b, sel4, idx);
    end
    $finish;
  end
endmodule
"#,
        8,
    );
    assert!(out.lines().count() >= 60, "{out}");
}
