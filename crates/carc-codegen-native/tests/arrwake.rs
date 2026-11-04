// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! The array boundary: a static unit that writes an unpacked-array element wakes the event-driven
//! code that waits on that array (an explicit `@(arr[i])`, an implicit `always @*` reading a
//! constant element, a run-time element or the whole array) with the semantics of a dynamic write:
//! a value-change filter and, for a constant element, an element filter. Before this lane any
//! event-driven wait on a native array took the array out of the native fields and every static
//! unit touching it went to the event kernel (`last_static_units() == 0`).
mod common;
use common::*;
use std::path::PathBuf;

fn elaborate_src(name: &str, src: &str) -> carc_ir::Design {
    let dir = std::env::var_os("TMPDIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("carc-cn-arrwake");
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

/// Native equals the interpreter and at least `min_static` units run in the static schedule.
fn check(name: &str, src: &str, expect: &str, min_static: usize) {
    let d = elaborate_src(name, src);
    let want = interp(&d);
    assert!(
        want.1.contains(expect),
        "{name}: interpreter output: {}",
        want.1
    );
    let got = run_generated(&d, name);
    assert_eq!(want, got, "{name}: native differs from the interpreter");
    assert!(
        last_static_units() >= min_static,
        "{name}: {} static units, want at least {min_static}: the array left the native fields",
        last_static_units()
    );
}

/// A clocked unit writes elements at a run-time index (NBA); event-driven code waits on one
/// element (`@(arr[2])`) and on another (`@(posedge flag[1])`, an edge of bit 0 of an element).
/// The writer also rewrites element 1 with the value it has: no wake.
#[test]
fn explicit_element_wait_on_an_array_a_static_unit_writes() {
    check(
        "aw_explicit",
        r#"
module top;
  logic clk = 0;
  logic [7:0] arr [4];
  bit         flag [2];
  int cnt = 0;
  int n2 = 0, n1 = 0, nf = 0;
  always #5 clk = ~clk;
  always_ff @(posedge clk) begin
    arr[cnt[1:0]] <= arr[cnt[1:0]] + 8'd3;
    flag[cnt[2]] <= cnt[3];
    cnt <= cnt + 1;
  end
  always @(arr[2]) begin n2++; $display("arr2=%0d t=%0t", arr[2], $time); end
  always @(arr[1]) begin n1++; end
  always @(posedge flag[1]) begin nf++; $display("flag1 up t=%0t", $time); end
  initial begin
    for (int i = 0; i < 4; i++) arr[i] = 0;
    flag[0] = 0; flag[1] = 0;
    #200 $display("done n2=%0d n1=%0d nf=%0d", n2, n1, nf);
    $finish;
  end
endmodule
"#,
        "done n2=",
        1,
    );
}

/// Implicit sensitivity (`always @*`): constant elements are watched one by one, a run-time index
/// and a whole-array read watch the whole array.
#[test]
fn implicit_waits_on_constant_runtime_and_whole_array_reads() {
    check(
        "aw_implicit",
        r#"
module top;
  logic clk = 0;
  logic [7:0] ac [4];
  logic [7:0] arr [4];
  logic [1:0] sel = 0;
  int cnt = 0;
  int ncst = 0, nrun = 0, nall = 0;
  always #5 clk = ~clk;
  always_ff @(posedge clk) begin
    ac[3] <= 8'(cnt * 7);
    arr[cnt[1:0]] <= 8'(cnt * 5);
    cnt <= cnt + 1;
    sel <= sel + 1;
  end
  // the prints never happen (the three blocks wake in the same time step in no defined order);
  // the system call keeps the blocks event-driven and the counters show every wake
  always @* begin ncst++; if (ac[3] == 8'd250) $display("ac3=%0d", ac[3]); end
  always @* begin nrun++; if (arr[sel] == 8'd250) $display("sel=%0d", arr[sel]); end
  always @* begin nall++; if (arr[0] + arr[1] + arr[2] + arr[3] == 8'd251) $display("sum"); end
  initial begin
    for (int i = 0; i < 4; i++) begin arr[i] = 0; ac[i] = 0; end
    #120 $display("done nrun=%0d nall=%0d ncst=%0d", nrun, nall, ncst);
    $finish;
  end
endmodule
"#,
        "done nrun=",
        1,
    );
}

/// Static combinational writers of elements (generate loop) and a whole-array copy; the readers
/// are dynamic.
#[test]
fn combinational_element_writers_and_array_copies_wake_dynamic_readers() {
    check(
        "aw_comb",
        r#"
module top;
  logic clk = 0;
  logic [7:0] base = 0;
  logic [7:0] arr [4];
  logic [7:0] cpy [4];
  int ne = 0, nc = 0;
  always #5 clk = ~clk;
  always_ff @(posedge clk) base <= base + 8'd1;
  for (genvar i = 0; i < 4; i++) begin : g
    assign arr[i] = base + 8'(i);
  end
  assign cpy = arr;
  always @(arr[1]) begin ne++; $display("arr1=%0d", arr[1]); end
  always @* begin nc++; $display("cpy2=%0d", cpy[2]); end
  initial begin
    #80 $display("done ne=%0d nc=%0d", ne, nc);
    $finish;
  end
endmodule
"#,
        "done ne=",
        3,
    );
}

/// The writers of the array are event-driven (a testbench), a static unit and event-driven code
/// read it: the other direction of the boundary.
#[test]
fn dynamic_writes_wake_dynamic_and_static_readers() {
    check(
        "aw_dynwr",
        r#"
module top;
  logic clk = 0;
  logic [7:0] arr [4];
  logic [7:0] y;
  int ny = 0, na = 0;
  always #5 clk = ~clk;
  assign y = arr[1] + 8'd1;
  always @(y) begin ny++; $display("y=%0d t=%0t", y, $time); end
  always @(arr[1]) begin na++; $display("arr1=%0d t=%0t", arr[1], $time); end
  initial begin
    for (int i = 0; i < 4; i++) arr[i] = 0;
    #3 arr[1] = 5;
    #4 arr[1] = 5;
    #4 arr[2] = 9;
    #4 arr[1] = 7;
    #4 $display("done ny=%0d na=%0d", ny, na);
    $finish;
  end
endmodule
"#,
        "done ny=",
        1,
    );
}

/// Elements that are packed structs of more than 64 bits written field by field by combinational
/// units (`tl_u_o` of the TL-UL sockets), read by event-driven code through a run-time index.
#[test]
fn struct_elements_written_by_fields_wake_a_runtime_indexed_reader() {
    check(
        "aw_struct",
        r#"
typedef struct packed {
  logic        v;
  logic [2:0]  op;
  logic [31:0] addr;
  logic [31:0] data;
  logic [3:0]  mask;
  logic [24:0] user;
} req_t;
module top;
  logic clk = 0;
  logic [31:0] base = 0;
  logic [1:0] sel = 0;
  req_t outs [3];
  int n = 0;
  always #5 clk = ~clk;
  always_ff @(posedge clk) begin
    base <= base + 32'd4;
    sel <= (sel == 2'd2) ? 2'd0 : sel + 2'd1;
  end
  for (genvar i = 0; i < 3; i++) begin : g
    assign outs[i].v = base[i];
    assign outs[i].op = 3'(i);
    assign outs[i].addr = base + 32'(i);
    assign outs[i].data = ~base;
    assign outs[i].mask = 4'hf;
    assign outs[i].user = '0;
  end
  always @* begin n++; $display("sel=%0d v=%b addr=%h", sel, outs[sel].v, outs[sel].addr); end
  initial begin
    #90 $display("done n=%0d", n);
    $finish;
  end
endmodule
"#,
        "done n=",
        5,
    );
}

/// A clocked unit that writes an array row-wise (a copy of the previous row) and event-driven code
/// that watches an element of it.
#[test]
fn row_and_whole_array_copies_by_a_static_unit_wake_element_waiters() {
    check(
        "aw_rows",
        r#"
module top;
  logic clk = 0;
  logic [7:0] pipe [3];
  logic [7:0] din = 1;
  int n0 = 0, n2 = 0;
  always #5 clk = ~clk;
  always_ff @(posedge clk) begin
    din <= din * 8'd3 + 8'd1;
    pipe[0] <= din;
    pipe[1] <= pipe[0];
    pipe[2] <= pipe[1];
  end
  always @(pipe[2]) begin n2++; $display("p2=%0d t=%0t", pipe[2], $time); end
  always @(pipe[0]) begin n0++; end
  initial begin
    for (int i = 0; i < 3; i++) pipe[i] = 0;
    #100 $display("done n0=%0d n2=%0d", n0, n2);
    $finish;
  end
endmodule
"#,
        "done n0=",
        1,
    );
}

/// A two-dimensional array with wide (100 bit) elements: a static clocked unit writes it, the
/// event-driven readers watch the whole array (a two-dimensional read is watched whole) and one
/// run-time element.
#[test]
fn two_dimensional_wide_element_arrays_wake_their_waiters() {
    check(
        "aw_2d",
        r#"
module top;
  logic clk = 0;
  logic [99:0] m [2][3];
  logic [99:0] w1 [3];
  int cnt = 0;
  int na = 0, nb = 0;
  always #5 clk = ~clk;
  always_ff @(posedge clk) begin
    m[cnt[0]][cnt % 3] <= {cnt[3:0], 96'h1} + 100'(cnt);
    w1[cnt % 3] <= 100'(cnt) << 70;
    cnt <= cnt + 1;
  end
  always @* begin na++; if (m[1][2] == 100'd77) $display("never"); end
  always @* begin nb++; if (w1[cnt % 3] == 100'd5) $display("never"); end
  initial begin
    for (int i = 0; i < 2; i++) for (int j = 0; j < 3; j++) m[i][j] = 0;
    for (int j = 0; j < 3; j++) w1[j] = 0;
    #100 $display("done na=%0d nb=%0d m12=%h", na, nb, m[1][2]);
    $finish;
  end
endmodule
"#,
        "done na=",
        1,
    );
}

/// The event-driven side writes the array too (non-blocking, at a run-time index) while static
/// combinational units and event-driven code read it; the array stays native.
#[test]
fn event_driven_writers_and_waiters_on_one_array() {
    check(
        "aw_dynwr2",
        r#"
module top;
  logic clk = 0;
  logic [7:0] arr [4];
  logic [7:0] s0, s1;
  int cnt = 0;
  int n3 = 0, nr = 0;
  always #5 clk = ~clk;
  assign s0 = arr[0] + arr[1];
  assign s1 = s0 ^ arr[3];
  always @(posedge clk) begin
    arr[cnt[1:0]] <= 8'(cnt * 11);
    cnt <= cnt + 1;
    if (cnt == 1000) $display("never");
  end
  always @(arr[3]) begin n3++; $display("a3=%0d s1=%0d t=%0t", arr[3], s1, $time); end
  always @(s1) begin nr++; end
  initial begin
    for (int i = 0; i < 4; i++) arr[i] = 0;
    #120 $display("done n3=%0d nr=%0d s1=%0d", n3, nr, s1);
    $finish;
  end
endmodule
"#,
        "done n3=",
        2,
    );
}

/// A whole-array assignment by event-driven code is not expressible against the native fields:
/// the array leaves them (as before this lane) and the design still runs as the interpreter does.
#[test]
fn whole_array_use_by_event_driven_code_falls_back_correctly() {
    check(
        "aw_whole",
        r#"
module top;
  logic clk = 0;
  logic [7:0] arr [4];
  int cnt = 0, n = 0;
  always #5 clk = ~clk;
  always_ff @(posedge clk) begin
    arr[cnt[1:0]] <= 8'(cnt + 1);
    cnt <= cnt + 1;
  end
  always @(arr[2]) begin n++; $display("a2=%0d t=%0t", arr[2], $time); end
  initial begin
    arr = '{default: 8'd0};
    #70 arr = '{8'd1, 8'd2, 8'd3, 8'd4};
    #50 $display("done n=%0d", n);
    $finish;
  end
endmodule
"#,
        "done n=",
        0,
    );
}
