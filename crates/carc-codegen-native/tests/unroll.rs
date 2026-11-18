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
            ..Default::default()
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

/// A loop in a process that stores to a plain module variable and reads another one folds (v8-nvdla4;
/// it stayed a loop before because "ports may alias storage"). A destination that is a port of the
/// module may be aliased to the storage of what it is connected to, so that loop stays as written:
/// the result is the interpreter's in both.
#[test]
fn plain_module_variable_destinations_fold_but_ports_do_not() {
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
    assert_eq!(folded, 1);
    let src = r#"
module child(input logic [47:0] a, output logic [47:0] y);
  always_comb begin
    y = '0;
    for (int i = 0; i < 24; i++) y[i + 8] = a[i] ^ a[i + 3];
  end
endmodule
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
  child u (.a(x), .y(y));
  always @(posedge clk) if (n > 0) $display("%h", y);
endmodule
"#;
    let (_t, folded) = check("ul_portdst", src, "");
    assert_eq!(folded, 0, "an output port destination keeps the loop");
}

/// The Verilog-2001 shape of NVDLA's `NV_DW02_tree` input unpack: the induction variables `i`, `j`
/// and the scratch register are module-scope variables, and the loop reads a port and the outer
/// counter (v8-nvdla4). The inner 36-bit copy folds to one word write, the outer 8-iteration loop
/// stays; the induction variables hold their final values afterwards like the loop left them.
const V2001_UNPACK: &str = r#"
module unpack #(parameter N = 8, parameter W = 36) (input [N*W-1:0] INPUT, output [W-1:0] O0, output [W-1:0] O1, output [31:0] JI);
  reg [W-1:0] arr [N-1:0];
  reg [W-1:0] slice;
  integer i, j;
  always @(INPUT) begin
    for (i = 0; i < N; i = i + 1) begin
      for (j = 0; j < W; j = j + 1) begin
        slice[j] = INPUT[i*W + j];
      end
      arr[i] = slice;
    end
  end
  assign O0 = arr[0] ^ arr[3] ^ arr[7];
  assign O1 = arr[1] + arr[5];
  assign JI = {16'(j), 16'(i)};
endmodule
module top;
  logic clk = 0;
  always #5 clk = ~clk;
  logic [287:0] din;
  wire [35:0] o0, o1;
  wire [31:0] ji;
  unpack u (.INPUT(din), .O0(o0), .O1(o1), .JI(ji));
  int n = 0;
  initial #165 $finish;
  always @(posedge clk) begin
    n <= n + 1;
    din <= {8{36'(n) * 36'h9e3779b9}} ^ {n[7:0], 280'(n)};
  end
  always @(posedge clk) if (n > 0) $display("%h %h %h", o0, o1, ji);
endmodule
"#;

#[test]
fn verilog2001_module_scope_loop_variables_fold() {
    let (text, folded) = check("ul_v2001", V2001_UNPACK, "");
    assert!(folded >= 1, "the 36-bit unpack loop was not folded");
    let _ = text;
}

#[test]
fn the_var_loop_switch_restores_the_loop() {
    let mut d = elaborate_src("ul_v2001_off", V2001_UNPACK);
    let n0 = carc_codegen_native::fold_bit_loops(
        &mut d,
        &carc_codegen_native::BitFoldConfig {
            count: 512,
            stmts: 30000,
            vars: false,
        },
    );
    assert_eq!(n0, 0, "without the variable-loop fold nothing folds");
}

/// `NV_DW02_tree` as NVDLA has it (8 rows of 36 bits): nested loops over module-scope integers
/// with a carry-save level loop whose row count (`num_in = num_in - num_in/3`) is a constant
/// sequence 8, 6, 4, 3. Every branch is decided by constants, so the whole body unrolls into
/// straight-line word operations (v8-nvdla4, `traceunroll.rs`).
const DW02_TREE: &str = r#"
module NV_DW02_tree( INPUT, OUT0, OUT1 );
parameter num_inputs = 8;
parameter input_width = 8;
input [num_inputs*input_width-1 : 0] INPUT;
output [input_width-1:0] OUT0, OUT1;
reg [input_width-1 : 0] input_array [num_inputs-1 : 0];
reg [input_width-1 : 0] temp_array [num_inputs-1 : 0];
reg [input_width-1 : 0] input_slice;
integer num_in;
integer i, j;
always @ (INPUT) begin
    for (i=0 ; i < num_inputs ; i=i+1) begin
        for (j=0 ; j < input_width ; j=j+1) begin
            input_slice[j] = INPUT[i*input_width+j];
        end
        input_array[i] = input_slice;
    end
    for (num_in = num_inputs; num_in > 2 ; num_in = num_in - (num_in/3)) begin
        for (i=0 ; i < (num_in/3) ; i = i+1) begin
            temp_array[i*2] = input_array[i*3] ^ input_array[i*3+1] ^ input_array[i*3+2];
            temp_array[i*2+1] = ((input_array[i*3] & input_array[i*3+1]) |(input_array[i*3+1] & input_array[i*3+2]) | (input_array[i*3] & input_array[i*3+2])) << 1;
        end
        if ((num_in % 3) > 0) begin
            for (i=0 ; i < (num_in % 3) ; i = i + 1)
                temp_array[2 * (num_in/3) + i] = input_array[3 * (num_in/3) + i];
        end
        for (i=0 ; i < num_in ; i = i + 1)
             input_array[i] = temp_array[i];
    end
end
assign OUT0 = input_array[0];
assign OUT1 = input_array[1];
endmodule
module top;
  logic clk = 0;
  always #5 clk = ~clk;
  logic [287:0] din;
  wire [35:0] o0 [0:2];
  wire [35:0] o1 [0:2];
  NV_DW02_tree #(.num_inputs(8), .input_width(36)) u0 (.INPUT(din), .OUT0(o0[0]), .OUT1(o1[0]));
  NV_DW02_tree #(.num_inputs(8), .input_width(36)) u1 (.INPUT(~din), .OUT0(o0[1]), .OUT1(o1[1]));
  NV_DW02_tree #(.num_inputs(8), .input_width(36)) u2 (.INPUT({din[143:0], din[287:144]}), .OUT0(o0[2]), .OUT1(o1[2]));
  int n = 0;
  initial #165 $finish;
  always @(posedge clk) begin
    n <= n + 1;
    din <= {8{36'(n) * 36'h9e3779b9}} ^ {n[7:0], 280'(n)};
  end
  // the module-scope loop variables and scratch registers keep the values the loops left
  always @(posedge clk) if (n > 0) $display("%h %h %h %h %h %h %0d %0d %0d %h", o0[0], o1[0], o0[1], o1[1], o0[2], o1[2], u0.i, u0.j, u1.num_in, u2.input_slice);
endmodule
"#;

fn check_unroll(name: &str, src: &str, bitfold_vars: bool) -> (String, usize) {
    let mut d = elaborate_src(name, src);
    let want = interp(&d);
    let _ = carc_codegen_native::fold_bit_loops(
        &mut d,
        &carc_codegen_native::BitFoldConfig {
            count: 512,
            stmts: 30000,
            vars: bitfold_vars,
        },
    );
    let n = carc_codegen_native::unroll_const_loops(
        &mut d,
        &carc_codegen_native::TraceUnrollConfig::default(),
    );
    carc_ir::verify(&d).expect("unrolled design verifies");
    if let Some(p) = std::env::var_os("CARC_DUMP_CIR") {
        std::fs::write(p, carc_ir::print::print(&d)).unwrap();
    }
    let got = run_generated(&d, name);
    assert_eq!(want, got, "{name}: native differs from the interpreter");
    assert_eq!(
        last_forced_dynamic(),
        0,
        "{name}: a unit stayed on the event kernel"
    );
    let text = last_source();
    if let Some(p) = std::env::var_os("CARC_DUMP_SRC") {
        std::fs::write(p, &text).unwrap();
    }
    (text, n)
}

#[test]
fn constant_control_loops_unroll_completely() {
    let (text, n) = check_unroll("ul_dw02", DW02_TREE, true);
    assert!(n >= 1, "no body was unrolled");
    // the loops of the source are `'L<n>: loop {` (the runtime has `'run: loop`)
    let user_loops = text
        .match_indices(": loop {")
        .filter(|(i, _)| {
            let head = &text[..*i];
            head.rsplit('\'')
                .next()
                .is_some_and(|l| l.starts_with('L') && l[1..].chars().all(|c| c.is_ascii_digit()))
        })
        .count();
    assert_eq!(
        user_loops, 0,
        "a loop of the source is left in the generated tree"
    );
}

#[test]
fn data_dependent_loops_are_left_alone() {
    let src = r#"
module top;
  logic clk = 0;
  always #5 clk = ~clk;
  logic [15:0] a, c;
  integer k, m;
  int n = 0;
  initial #165 $finish;
  always @(posedge clk) begin
    n <= n + 1;
    a <= 16'(n) * 16'h9e37;
  end
  always @(a) begin
    c = 0;
    for (k = 0; k < a[3:0]; k = k + 1) c = c + 16'(k);
    m = k;
  end
  always @(posedge clk) if (n > 0) $display("%h %h %0d", a, c, m);
endmodule
"#;
    let (_t, n) = check_unroll("ul_data", src, true);
    assert_eq!(n, 0, "a trip count that depends on data stays a loop");
}

/// VeeR's `dec_gpr_ctl` read ports in miniature: an `always_comb` whose constant-trip loop ORs masked registers of a packed table
/// into two outputs, in a `--two-state` design (lane v10-eh1two).
const TWO_STATE_REGFILE: &str = r#"
module top;
  logic clk = 0;
  always #5 clk = ~clk;
  logic [31:0][15:0] tab;
  logic [4:0] ra0, ra1;
  logic [15:0] r0, r1;
  int n = 0;
  initial #205 $finish;
  always_comb begin
    r0 = '0;
    r1 = '0;
    for (int j = 1; j < 32; j++) begin
      r0 |= {16{ra0 == 5'(j)}} & tab[j];
      r1 |= {16{ra1 == 5'(j)}} & tab[j];
    end
  end
  always @(posedge clk) begin
    n <= n + 1;
    tab[n % 32] <= 16'(n * 16'h9e37) ^ 16'(n);
    ra0 <= 5'(n * 3);
    ra1 <= 5'(n * 7 + 1);
  end
  always @(posedge clk) if (n > 0) $display("%0d %h %h %h %h", n, ra0, ra1, r0, r1);
endmodule
"#;

fn two_state_regfile(cfg: &carc_codegen_native::TraceUnrollConfig, name: &str) -> (String, usize) {
    let dir = std::env::var_os("TMPDIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("carc-cn-unroll");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(format!("{name}.sv"));
    std::fs::write(&path, TWO_STATE_REGFILE).unwrap();
    let opts = carc_options::options::Options::parse(&[
        "--binary".to_string(),
        "--two-state".to_string(),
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
    let want = interp(&d);
    assert!(
        want.1.contains("20"),
        "{name}: interpreter output: {}",
        want.1
    );
    let n = carc_codegen_native::unroll_const_loops(&mut d, cfg);
    carc_ir::verify(&d).expect("unrolled design verifies");
    let got = run_generated(&d, name);
    assert_eq!(want, got, "{name}: native differs from the interpreter");
    (last_source(), n)
}

fn user_loops(text: &str) -> usize {
    text.match_indices(": loop {")
        .filter(|(i, _)| {
            text[..*i]
                .rsplit('\'')
                .next()
                .is_some_and(|l| l.starts_with('L') && l[1..].chars().all(|c| c.is_ascii_digit()))
        })
        .count()
}

#[test]
fn a_two_state_always_comb_loop_unrolls_and_equals_the_interpreter() {
    let on = carc_codegen_native::TraceUnrollConfig {
        comb_two_state: true,
        ..Default::default()
    };
    let off = carc_codegen_native::TraceUnrollConfig {
        comb_two_state: false,
        ..Default::default()
    };
    let (text, n) = two_state_regfile(&on, "ul_ts_regfile_on");
    assert!(n >= 1, "the two-state always_comb loop was not unrolled");
    assert_eq!(user_loops(&text), 0, "a loop is left in the unrolled tree");
    // negative control: with the switch off the same design keeps its loop (and still equals the interpreter)
    let (text_off, n_off) = two_state_regfile(&off, "ul_ts_regfile_off");
    assert_eq!(n_off, 0, "the switch did not turn the pass off");
    assert!(
        user_loops(&text_off) >= 1,
        "the control has no loop to unroll"
    );
}
