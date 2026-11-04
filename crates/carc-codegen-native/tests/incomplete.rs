// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Shapes the static emitter used to refuse (the unit stayed on the event kernel as `Incomplete`,
//! dragging its readers and writers along): each design must now run entirely in the static
//! schedule (`last_forced_dynamic() == 0`) and print what the interpreter prints.
mod common;
use common::*;
use std::path::PathBuf;

fn elaborate_src(name: &str, src: &str) -> carc_ir::Design {
    let dir = std::env::var_os("TMPDIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("carc-cn-incomplete");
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

/// Native equals the interpreter, the static path is taken and nothing is forced dynamic.
fn check(name: &str, src: &str, expect: &str) {
    check_forced(name, src, expect, 0);
}

/// As [`check`], with exactly `forced` units the emitter still cannot express.
fn check_forced(name: &str, src: &str, expect: &str, forced: usize) {
    let d = elaborate_src(name, src);
    let want = interp(&d);
    assert!(
        want.1.contains(expect),
        "{name}: interpreter output: {}",
        want.1
    );
    let got = run_generated(&d, name);
    assert_eq!(want, got, "{name}: native differs from the interpreter");
    assert!(last_static_units() > 0, "{name}: nothing static");
    assert_eq!(
        last_forced_dynamic(),
        forced,
        "{name}: units the emitter could not express stayed on the event kernel"
    );
}

/// The ibex lockstep shadow registers: a row of a two-dimensional unpacked array assigned an
/// aggregate constant, assigned the previous row, assigned a one-dimensional array port, and read
/// whole by a continuous assignment.
#[test]
fn rows_of_a_two_dimensional_array_are_copied_and_cleared_statically() {
    check(
        "inc_rows",
        r#"
module top;
  localparam A = 3, B = 3;
  logic clk = 0, rst_n = 0;
  logic [3:0] q [A][B];
  logic [3:0] inp [B];
  logic [3:0] outp [B];
  assign outp = q[0];
  always_ff @(posedge clk or negedge rst_n) begin
    if (!rst_n) begin
      for (int unsigned i = 0; i < A; i++) q[i] <= '{default: 0};
    end else begin
      for (int unsigned i = 0; i < A - 1; i++) q[i] <= q[i+1];
      q[A-1] <= inp;
    end
  end
  always #5 clk = ~clk;
  int n = 0;
  always @(posedge clk) begin
    n <= n + 1;
    inp[0] <= 4'(n); inp[1] <= 4'(n + 1); inp[2] <= 4'(n + 2);
  end
  initial begin
    #12 rst_n = 1;
    #100 $display("rows %0d %0d %0d | %0d %0d %0d | %0d", q[0][0], q[0][1], q[0][2], outp[0], outp[1], outp[2], q[2][1]);
    $finish;
  end
endmodule
"#,
        "rows ",
    );
}

/// The generic `prim_ram_1p`: a non-blocking write of single bits of an array element at a run
/// time bit position, `mem[addr][i] <= wdata[i]` under a bit mask.
#[test]
fn nonblocking_bit_writes_into_array_elements_run_statically() {
    check(
        "inc_bitnba",
        r#"
module top;
  logic clk = 0;
  logic [7:0] mem [0:3];
  logic [7:0] rdata;
  logic [1:0] addr;
  logic [7:0] wdata, wmask;
  int n = 0;
  always #5 clk = ~clk;
  always @(posedge clk) begin
    n <= n + 1;
    addr <= 2'(n);
    wdata <= 8'(n * 37 + 5);
    wmask <= 8'(n * 91 + 3);
  end
  always @(posedge clk) begin
    for (int i = 0; i < 8; i++) if (wmask[i]) mem[addr][i] <= wdata[i];
    rdata <= mem[addr];
  end
  initial begin
    for (int j = 0; j < 4; j++) mem[j] = 8'h5a;
    #200 $display("bitnba %h %h %h %h %h", mem[0], mem[1], mem[2], mem[3], rdata);
    $finish;
  end
endmodule
"#,
        "bitnba ",
    );
}

/// `ibex_alu`/`ibex_ex_block`: an unpacked array port assigned an assignment pattern of
/// non-constant elements (`imd_val_d_o = '{a, 32'h0}`), in a continuous assignment and in an
/// `always_comb`, and a local array of a function built element by element.
#[test]
fn assignment_patterns_of_expressions_build_arrays_statically() {
    check(
        "inc_pattern",
        r#"
module top;
  logic clk = 0;
  logic [33:0] imd_q [2];
  logic [31:0] alu_q [2];
  logic [31:0] alu_d [2];
  logic [31:0] sel_d [2];
  logic [2:0] mode;
  assign alu_q = '{imd_q[0][31:0], imd_q[1][31:0]};
  always_comb begin
    case (mode)
      3'd0: alu_d = '{alu_q[1], 32'h0};
      3'd1: alu_d = '{alu_q[0] ^ alu_q[1], alu_q[0]};
      3'd2: alu_d = '{default: '0};
      default: alu_d = '{alu_q[1], alu_q[0] + 32'd7};
    endcase
    sel_d = alu_d;
  end
  function automatic logic [31:0] mix(input logic [31:0] a, input logic [31:0] b);
    logic [31:0] t [3];
    t = '{a, b, a ^ b};
    return t[0] + t[1] * 3 + t[2];
  endfunction
  int n = 0;
  logic [31:0] m;
  always #5 clk = ~clk;
  always @(posedge clk) begin
    n <= n + 1;
    mode <= 3'(n);
    imd_q[0] <= 34'(n * 7 + 1);
    imd_q[1] <= 34'(n * 3 + 2);
    m <= mix(32'(n), 32'(n + 5));
  end
  initial begin
    #190 $display("pattern %0d %0d | %0d %0d | %0d %0d | %0d", alu_q[0], alu_q[1], alu_d[0], alu_d[1], sel_d[0], sel_d[1], m);
    $finish;
  end
endmodule
"#,
        "pattern ",
    );
}

/// `aes_mvm(data_i, A2X)`: a function with an unpacked array input, called with a package
/// parameter array and with a variable array.
#[test]
fn functions_taking_unpacked_array_inputs_run_statically() {
    check(
        "inc_fnarr",
        r#"
package pk;
  localparam logic [7:0] A2X [8] = '{8'h98, 8'hf3, 8'hf2, 8'h48, 8'h09, 8'h81, 8'ha9, 8'hff};
  function automatic logic [7:0] mvm(logic [7:0] vec_b, logic [7:0] mat_a [8]);
    logic [7:0] vec_c;
    vec_c = '0;
    for (int i = 0; i < 8; i++) begin
      for (int j = 0; j < 8; j++) begin
        vec_c[i] = vec_c[i] ^ (mat_a[j][i] & vec_b[7-j]);
      end
    end
    return vec_c;
  endfunction
endpackage
module top;
  logic clk = 0;
  logic [7:0] din, dout;
  logic [7:0] tab [8];
  logic [7:0] dout2;
  assign dout = pk::mvm(din, pk::A2X);
  assign dout2 = pk::mvm(din, tab);
  int n = 0;
  always #5 clk = ~clk;
  always @(posedge clk) begin
    n <= n + 1;
    din <= 8'(n * 29 + 3);
    for (int i = 0; i < 8; i++) tab[i] <= 8'(n + i * 5);
  end
  initial begin #120 $display("fnarr %h %h %h", din, dout, dout2); $finish; end
endmodule
"#,
        "fnarr ",
    );
}

/// Rows chosen at run time, some of them out of range: a write to a missing row is dropped and a
/// read of one gives the default value (two-state elements), in blocking and queued copies.
#[test]
fn rows_at_run_time_indices_out_of_range_behave() {
    check(
        "inc_rows_oob",
        r#"
module top;
  logic clk = 0;
  bit [3:0] a [3][2];
  bit [3:0] b [2];
  bit [3:0] c [2];
  bit [3:0] d [3][2];
  int k = 0;
  int n = 0;
  always #5 clk = ~clk;
  always @(posedge clk) begin
    n <= n + 1;
    k <= (n % 5) - 1;               // -1, 0, 1, 2, 3
    a[k] <= '{default: 4'(n)};      // rows -1 and 3 do not exist
    d[k] <= c;
    c <= b;
  end
  always_comb b = a[k];
  initial begin
    #130 $display("oob %0d | %0d %0d | %0d %0d | %0d %0d | %0d %0d | %0d %0d | %0d", k,
      a[0][0], a[0][1], a[1][0], a[1][1], a[2][0], a[2][1], b[0], b[1], d[1][0], d[2][1], c[1]);
    $finish;
  end
endmodule
"#,
        "oob ",
    );
}

/// One vector written bit by bit by continuous assignments, one of them event-driven (a `real`
/// operand keeps it, and the `real` register's clocked update, on the kernel): the static writers of the other bits stay static, the two
/// sides share the native field (they used to follow the dynamic writer, `written by both`).
#[test]
fn static_writers_of_other_bits_share_a_field_with_a_dynamic_writer() {
    check_forced(
        "inc_bitshare",
        r#"
module top;
  logic clk = 0;
  real r = 0.0;
  logic [7:0] v;
  int n = 0;
  always #5 clk = ~clk;
  always @(posedge clk) begin n <= n + 1; r <= r + 1.5; end
  assign v[0] = 1'($rtoi(r) & 1);
  assign v[1] = n[0];
  assign v[2] = n[1] ^ n[0];
  assign v[7:3] = 5'(n);
  logic [7:0] w;
  always @(v) w = v ^ 8'h5a;
  initial begin
    #93 $display("bitshare %h %h %0d", v, w, n);
    $finish;
  end
endmodule
"#,
        "bitshare ",
        2,
    );
}
