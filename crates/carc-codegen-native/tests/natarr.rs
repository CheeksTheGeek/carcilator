// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Unpacked arrays whose elements are wide (more than 128 bits) or structs, as native fields
//! (lane v8-natarr). Each design is the minimal shape of a unit that the OpenTitan model had to
//! keep on the event kernel ("not a native field (cause: kept out of the native fields)",
//! "local unpacked array of this element type", "non-blocking write to a dynamic part of an array
//! element"): it must run entirely in the static schedule (`last_forced_dynamic() == 0`) and print
//! what the interpreter prints (`docs/spikes/v8-natarr.md` has the census).
mod common;
use common::*;
use std::path::PathBuf;

fn elaborate_src(name: &str, src: &str) -> carc_ir::Design {
    let dir = std::env::var_os("TMPDIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("carc-cn-natarr");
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
        0,
        "{name}: units the emitter could not express stayed on the event kernel"
    );
    assert_eq!(
        last_excluded_arrays(),
        0,
        "{name}: an unpacked array left the native fields"
    );
}

/// `aes_core.key_init_q`: a non-blocking write of 32 bits at a run-time position of a 256-bit
/// element, the element chosen by a constant (a generate index) or a run-time index.
#[test]
fn nonblocking_dynamic_part_write_of_a_wide_element() {
    check(
        "na_nba_part",
        r#"
module top;
  logic clk = 0;
  logic [7:0][31:0] q [2];
  logic [7:0][31:0] d [2];
  logic [7:0] we [2];
  int n = 0;
  logic [0:0] sel;
  always #5 clk = ~clk;
  always @(posedge clk) begin
    n <= n + 1;
    sel <= n[2];
    for (int s = 0; s < 2; s++) begin
      for (int i = 0; i < 8; i++) d[s][i] <= 32'(n * 77 + i * 13 + s);
      we[s] <= 8'(n * 37 + s * 11);
    end
  end
  always_ff @(posedge clk) begin
    for (int s = 0; s < 2; s++)
      for (int i = 0; i < 8; i++)
        if (we[s][i]) q[s][i] <= d[s][i];
    for (int i = 0; i < 8; i++)
      if (we[sel][i]) q[sel][i] <= ~d[sel][i];
  end
  initial begin
    q[0] = '0; q[1] = '0;
    #300 $display("nbapart %h %h", q[0], q[1]);
    $finish;
  end
endmodule
"#,
        "nbapart ",
    );
}

/// `kmac.sw_key_data_reg`: `reg[j*32 +: 32] <= src[j]` in a loop, constant outer index, a 512-bit
/// element.
#[test]
fn nonblocking_loop_part_writes_of_512_bit_elements() {
    check(
        "na_nba_loop",
        r#"
module top;
  logic clk = 0;
  logic [511:0] reg_q [2];
  logic [31:0] src0 [16];
  logic [31:0] src1 [16];
  logic [3:0] wr;
  logic en;
  int n = 0;
  always #5 clk = ~clk;
  always @(posedge clk) begin
    n <= n + 1;
    en <= n[1];
    wr <= 4'(n);
    for (int j = 0; j < 16; j++) begin
      src0[j] <= 32'(n * 1000003 + j);
      src1[j] <= 32'(n * 7919 + j * 31);
    end
  end
  always_ff @(posedge clk) begin
    if (en) begin
      for (int j = 0; j < 16; j++) if (j[3:0] <= wr) reg_q[0][32*j +: 32] <= src0[j];
      for (int j = 0; j < 16; j++) reg_q[1][32*j +: 32] <= src1[j];
    end
  end
  initial begin
    reg_q[0] = '0; reg_q[1] = '0;
    #300 $display("nbaloop %h %h", reg_q[0], reg_q[1]);
    $finish;
  end
endmodule
"#,
        "nbaloop ",
    );
}

/// `aes_cipher_core.key_full_d`: an `always_comb` that assigns whole arrays of 256-bit elements
/// by a `case` (the arrays are copied through locals), and a clocked copy of it.
#[test]
fn whole_wide_arrays_are_selected_by_a_case_statically() {
    check(
        "na_case",
        r#"
module top;
  logic clk = 0;
  logic [7:0][31:0] a [2];
  logic [7:0][31:0] b [2];
  logic [7:0][31:0] c [2];
  logic [7:0][31:0] full_d [2];
  logic [7:0][31:0] full_q [2];
  logic [1:0] mode;
  int n = 0;
  always #5 clk = ~clk;
  always_comb begin
    case (mode)
      2'd0: full_d = a;
      2'd1: full_d = b;
      2'd2: full_d = c;
      default: full_d = c;
    endcase
  end
  always_ff @(posedge clk) full_q <= full_d;
  always @(posedge clk) begin
    n <= n + 1;
    mode <= 2'(n / 3);
    for (int s = 0; s < 2; s++)
      for (int i = 0; i < 8; i++) begin
        a[s][i] <= 32'(n * 3 + i + s);
        b[s][i] <= 32'(n * 5 + i * 2 + s);
        c[s][i] <= 32'(n * 11 + i * 7 + s);
      end
  end
  initial begin
    #300 $display("case %h %h", full_q[0], full_q[1]);
    $finish;
  end
endmodule
"#,
        "case ",
    );
}

/// `otp_ctrl_kdi.req_bundles` into `prim_arbiter_ppc.data_i`: an unpacked array of packed structs
/// (264 bits), assigned element by element by continuous assignments, passed through a port, and
/// read at a run-time index.
#[test]
fn arrays_of_wide_packed_structs_cross_a_port_statically() {
    check(
        "na_struct",
        r#"
typedef struct packed {
  logic        ingest;
  logic [7:0]  mode;
  logic [255:0] key;
} req_t;
module arb #(parameter int N = 4) (
  input  logic clk,
  input  req_t data_i [N],
  input  logic [1:0] idx,
  output req_t data_o
);
  always_comb data_o = data_i[idx];
endmodule
module top;
  logic clk = 0;
  req_t reqs [4];
  req_t o;
  logic [1:0] idx = 0;
  int n = 0;
  always #5 clk = ~clk;
  assign reqs[0] = '{ingest: 1'b0, mode: 8'h12, key: {8{n[31:0]}}};
  assign reqs[1] = '{ingest: 1'b1, mode: 8'h34, key: {8{n[31:0] ^ 32'hdeadbeef}}};
  for (genvar k = 2; k < 4; k++) begin : g
    assign reqs[k] = '{ingest: 1'b1, mode: 8'(k), key: {8{n[31:0] + 32'(k)}}};
  end
  arb #(.N(4)) u (.clk(clk), .data_i(reqs), .idx(idx), .data_o(o));
  always @(posedge clk) begin
    n <= n + 1;
    idx <= idx + 1;
  end
  initial begin
    #300 $display("struct %h %0d", o, n);
    $finish;
  end
endmodule
"#,
        "struct ",
    );
}

/// `xbar.hreq_fifo_o`: arrays of 109-bit (not wide) struct elements through a port, a small
/// element count, and an element copy.
#[test]
fn arrays_of_struct_elements_of_109_bits_cross_a_port_statically() {
    check(
        "na_struct109",
        r#"
typedef struct packed {
  logic [31:0] addr;
  logic [31:0] data;
  logic [3:0]  mask;
  logic [40:0] user;
} a_t;
module sel (input a_t fifo_i [3], input logic [1:0] k, output a_t o);
  always_comb o = fifo_i[k];
endmodule
module top;
  logic clk = 0;
  a_t fifo [3];
  a_t o;
  logic [1:0] k = 0;
  int n = 0;
  always #5 clk = ~clk;
  always @(posedge clk) begin
    n <= n + 1;
    k <= k == 2 ? 0 : k + 1;
    for (int i = 0; i < 3; i++)
      fifo[i] <= '{addr: 32'(n + i), data: 32'(n * 9 + i), mask: 4'(n), user: 41'(n * 12345 + i)};
  end
  sel u (.fifo_i(fifo), .k(k), .o(o));
  initial begin
    #300 $display("s109 %h %0d", o, n);
    $finish;
  end
endmodule
"#,
        "s109 ",
    );
}

/// `keccak`: 1600-bit elements, whole-array assignments between arrays of different names
/// (`state_out = storage`), an element chosen by a run-time index and XORed.
#[test]
fn arrays_of_1600_bit_elements_are_copied_and_indexed_statically() {
    check(
        "na_keccak",
        r#"
module top;
  logic clk = 0;
  logic [1599:0] storage [2];
  logic [1599:0] state_in [2];
  logic [1599:0] state_out [2];
  logic [0:0] sel = 0;
  int n = 0;
  always #5 clk = ~clk;
  assign state_out = storage;
  always_comb begin
    for (int s = 0; s < 2; s++) state_in[s] = storage[s] ^ {50{32'(n + s)}};
  end
  always_ff @(posedge clk) begin
    n <= n + 1;
    sel <= ~sel;
    storage[sel] <= state_in[sel] ^ {state_in[~sel][1599:1000], state_in[sel][999:0]};
    storage[~sel][799:700] <= storage[sel][99:0] + 100'(n);
  end
  initial begin
    storage[0] = '0; storage[1] = '0;
    #300 $display("keccak %h %h", state_out[0][1599:1500], state_out[1][99:0]);
    $finish;
  end
endmodule
"#,
        "keccak ",
    );
}

/// An unpacked array of 129-bit elements written by static code and waited on by event-driven
/// code (the array boundary of `v8-arrwake` for elements above 128 bits), by element and as a whole.
#[test]
fn event_driven_waits_on_wide_array_elements_written_statically() {
    check(
        "na_wait",
        r#"
module top;
  logic clk = 0;
  logic [128:0] arr [4];
  logic [200:0] brr [2];
  int cnt = 0;
  int n2 = 0, nb = 0, nall = 0;
  always #5 clk = ~clk;
  always_ff @(posedge clk) begin
    arr[cnt[1:0]] <= {arr[cnt[1:0]][127:0], cnt[0]} + 129'(cnt);
    brr[cnt[2]] <= 201'(cnt) << 100;
    cnt <= cnt + 1;
  end
  always @(arr[2]) begin n2++; $display("arr2=%h t=%0t", arr[2], $time); end
  always @(brr[1]) begin nb++; end
  always @* begin if (arr[cnt[1:0]] != 0) nall++; end
  initial begin
    for (int i = 0; i < 4; i++) arr[i] = 0;
    #200 $display("wait n2=%0d nb=%0d nall=%0d", n2, nb, nall);
    $finish;
  end
endmodule
"#,
        "wait n2=",
    );
}

/// Event-driven code reads and writes wide arrays whole and by element while static code writes
/// others (a dynamic `initial` with delays, copies of arrays of 256-bit and 109-bit elements).
#[test]
fn event_driven_code_copies_wide_arrays_whole() {
    check(
        "na_dyncopy",
        r#"
typedef struct packed { logic [31:0] a; logic [76:0] b; } s_t;
module top;
  logic clk = 0;
  logic [255:0] x [3];
  logic [255:0] y [3];
  s_t sa [2];
  s_t sb [2];
  s_t sc [2];
  int n = 0;
  always #5 clk = ~clk;
  always_ff @(posedge clk) begin
    n <= n + 1;
    sc[n[0]] <= '{a: 32'(n), b: 77'(n * 3)};
  end
  initial begin
    for (int i = 0; i < 3; i++) x[i] = {8{32'(i + 1)}};
    #12 y = x;
    sa = sc;
    #10 x[1] = y[2] ^ y[0];
    sb = sa;
    sb[1].b = sb[1].b + 1;
    #10 y = '{default: 256'h77};
    #100 $display("dyncopy %h %h %h | %h %h | %h", x[1], y[0], y[2], sa[0], sb[1], sc[1]);
    $finish;
  end
endmodule
"#,
        "dyncopy ",
    );
}

/// A dynamic process stores whole arrays (blocking and non-blocking) that static units read
/// (`dirty_in`), and an `always @*` reads a whole wide array (a whole-array term): the waiter
/// must have copied the last value (wake counts are not compared: the interpreter and the native
/// element filters differ there, see `arrwake.rs`).
#[test]
fn whole_array_stores_of_event_driven_code_reach_static_readers_and_waiters() {
    check(
        "na_dynstore",
        r#"
module top;
  logic clk = 0;
  logic [199:0] src [3];
  logic [199:0] dst [3];
  logic [199:0] shadow [3];
  logic [199:0] sum;
  int n = 0;
  always #5 clk = ~clk;
  always_ff @(posedge clk) begin
    n <= n + 1;
    sum <= dst[0] + dst[1] + dst[2];
  end
  always_comb for (int i = 0; i < 3; i++) shadow[i] = dst[i] ^ 200'(i);
  logic [199:0] tmp [3];
  always @* tmp = src;
  initial begin
    for (int i = 0; i < 3; i++) src[i] = {200{1'b1}} >> (i * 40);
    #7 dst = src;
    #10 dst <= '{default: 200'h5a5a};
    #10 begin src[1] = 200'h77; dst = src; end
    #10 begin src <= dst; dst[2] = 200'h1; end
    #100 $display("dynstore %h %h %h %h", dst[0], shadow[2], sum, tmp[1]);
    $finish;
  end
endmodule
"#,
        "dynstore ",
    );
}

/// Two-dimensional arrays of wide elements: a row read and written whole at a run-time row, an
/// element of a row at run-time indices, a comparison of two rows, a part select of an element.
#[test]
fn two_dimensional_wide_arrays_move_rows_and_compare_statically() {
    check(
        "na_2d",
        r#"
module top;
  logic clk = 0;
  logic [255:0] m [3][2];
  logic [255:0] row [2];
  logic [255:0] row_q [2];
  logic [1:0] ri = 0;
  logic       ci = 0;
  logic       eq;
  logic [63:0] piece;
  int n = 0;
  always #5 clk = ~clk;
  always_comb row = m[ri];
  assign eq = (m[0] == m[1]);
  assign piece = m[ri][ci][64*n[1:0] +: 64];
  always_ff @(posedge clk) begin
    n <= n + 1;
    ri <= ri == 2 ? 0 : ri + 1;
    ci <= ~ci;
    row_q <= row;
    m[ri][ci] <= {4{64'(n * 99991 + 7)}} ^ row[ci];
    m[(ri + 1) % 3] <= row_q;
  end
  initial begin
    for (int i = 0; i < 3; i++) for (int j = 0; j < 2; j++) m[i][j] = 256'(i * 2 + j);
    #300 $display("2d %h %h %b %h", m[1][1], row_q[0], eq, piece);
    $finish;
  end
endmodule
"#,
        "2d ",
    );
}

/// Packed-struct elements: a field of an element chosen at run time, a part select of a field at a
/// run-time position, written by a non-blocking assignment, 300-bit elements.
#[test]
fn fields_and_part_selects_of_struct_elements_run_statically() {
    check(
        "na_fields",
        r#"
typedef struct packed {
  logic        valid;
  logic [7:0]  tag;
  logic [289:0] data;
} ent_t;
module top;
  logic clk = 0;
  ent_t q [4];
  logic [7:0] got;
  logic       any;
  logic [31:0] w32;
  logic [1:0] i = 0, j = 1;
  int n = 0;
  always #5 clk = ~clk;
  always_comb begin
    got = q[j].tag;
    any = 1'b0;
    for (int k = 0; k < 4; k++) any |= q[k].valid;
    w32 = q[i].data[32*n[2:0] +: 32];
  end
  always_ff @(posedge clk) begin
    n <= n + 1;
    i <= i + 1;
    j <= j + 3;
    q[i].valid <= n[0];
    q[i].tag <= 8'(n * 3);
    q[j].data[16*n[3:0] +: 16] <= 16'(n * 4099);
    q[i].data[289:200] <= 90'(n);
  end
  initial begin
    for (int k = 0; k < 4; k++) q[k] = '0;
    #300 $display("fields %0d %b %h | %h %h", got, any, w32, q[0], q[3].data);
    $finish;
  end
endmodule
"#,
        "fields ",
    );
}

/// `$readmemh` into an array of 200-bit elements next to the static array code (the elements are
/// `[u64; K]`), then a clocked unit reads it.
#[test]
fn readmem_into_wide_array_elements_still_works() {
    let dir = std::env::var_os("TMPDIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    let f = dir.join("na_rm.hex");
    std::fs::write(
        &f,
        "1234567890abcdef1234567890abcdef1234567890abcdef12\n0f\n",
    )
    .unwrap();
    let src = format!(
        r#"
module top;
  logic clk = 0;
  logic [199:0] mem [2];
  logic [199:0] o;
  int n = 0;
  always #5 clk = ~clk;
  always_ff @(posedge clk) begin n <= n + 1; o <= mem[n[0]] + 200'(n); end
  initial begin $readmemh("{}", mem); #60 $display("rm %h %h", mem[1], o); $finish; end
endmodule
"#,
        f.display()
    );
    // the system task names the whole array, so it stays on the event kernel (as before this lane):
    // only the result is compared
    let d = elaborate_src("na_rm", &src);
    let want = interp(&d);
    assert!(want.1.contains("rm "), "{}", want.1);
    assert_eq!(want, run_generated(&d, "na_rm"));
}
