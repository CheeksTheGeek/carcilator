// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Bit lanes (`bitlane.rs`, lane v8-bpword): one-bit continuous assignments of a generate loop
//! become word operations, and a wire written by constant slices and read once is folded into
//! its reader. Native output equals the interpreter's (which runs the lanes as written) before
//! and after the rewrite; the processes are gone from the plan.
mod common;
use common::*;
use std::path::PathBuf;

fn elaborate_src(name: &str, src: &str, four_state: bool) -> carc_ir::Design {
    let dir = std::env::var_os("TMPDIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("carc-cn-bitlane");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(format!("{name}.sv"));
    std::fs::write(&path, src).unwrap();
    let mut args = vec!["--binary".to_string(), "-Wno-fatal".to_string()];
    args.push(path.display().to_string());
    let opts = carc_options::options::Options::parse(&args).expect("options");
    let mut diag = carc_util::Diag::new_buffered();
    let sd = carc_front::compile(&opts, &mut diag).expect("slang design");
    assert_eq!(diag.error_count(), 0, "{}", diag.take_output());
    let mut d = carc_elab::elaborate_with(
        &sd,
        &mut diag,
        carc_elab::ElabOptions {
            four_state,
            ..Default::default()
        },
    );
    assert_eq!(diag.error_count(), 0, "{}", diag.take_output());
    carc_opt::optimize(&mut d, &carc_opt::Options::default());
    carc_ir::verify(&d).expect("verifies");
    d
}

fn procs(d: &carc_ir::Design) -> usize {
    d.defs.iter().map(|def| def.procs.len()).sum()
}

/// Native equals the interpreter before and after the rewrite; returns the counters and the
/// process counts (before, after).
fn check(
    name: &str,
    src: &str,
    four_state: bool,
) -> (carc_codegen_native::BitLaneStats, usize, usize) {
    // `CARC_NO_BITLANE_X` is read by the pass, also inside `run_generated`: the whole check holds the lock
    let _g = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut d = elaborate_src(name, src, four_state);
    let want = interp(&d);
    assert!(
        want.1.contains("sum="),
        "{name}: interpreter output: {}",
        want.1
    );
    // the native flow folds the lanes of the flattened hierarchy (ports of child instances are
    // variables of another instance until then)
    if d.insts.len() > 1 {
        d = carc_schedule::flatten::flatten(&d).expect("flatten").design;
    }
    let before = procs(&d);
    let st = carc_codegen_native::fold_bit_lanes_with(
        &mut d,
        false,
        carc_codegen_native::BitLaneWires::On,
    );
    carc_ir::verify(&d).expect("rewritten design verifies");
    let got = run_generated(&d, name);
    assert_eq!(want, got, "{name}: native differs from the interpreter");
    assert_eq!(
        last_forced_dynamic(),
        0,
        "{name}: a unit stayed on the event kernel"
    );
    (st, before, procs(&d))
}

/// The basejump_stl one-hot multiplexer: the gather wires and the reductions.
const MUX: &str = r#"
module mux_one_hot #(parameter width_p = 8, els_p = 4)
  (input [els_p-1:0][width_p-1:0] data_i, input [els_p-1:0] sel_i, output [width_p-1:0] data_o);
  wire [els_p-1:0][width_p-1:0] data_masked;
  genvar i, j;
  for (i = 0; i < els_p; i++) begin : mask
    assign data_masked[i] = data_i[i] & {width_p{sel_i[i]}};
  end
  for (i = 0; i < width_p; i++) begin : reduce
    wire [els_p-1:0] gather;
    for (j = 0; j < els_p; j++) begin : reduce2
      assign gather[j] = data_masked[j][i];
    end
    assign data_o[i] = |gather;
  end
endmodule

module top;
  reg clk = 0;
  reg [255:0] r = 256'h0123456789abcdef_fedcba9876543210_0f1e2d3c4b5a6978_8796a5b4c3d2e1f0;
  reg [4:0] sel = 5'b00001;
  reg [2:0] sel3 = 3'b001;
  wire [4:0][69:0] di = {r[69:0] ^ r[139:70], r[139:70], r[209:140] ^ r[69:0], r[199:130], r[255:186] ^ r[69:0]};
  wire [2:0][7:0] d3 = {r[23:16], r[15:8], r[7:0]};
  wire [69:0] o;
  wire [7:0] o3;
  mux_one_hot #(.width_p(70), .els_p(5)) m(.data_i(di), .sel_i(sel), .data_o(o));
  mux_one_hot #(.width_p(8), .els_p(3)) m3(.data_i(d3), .sel_i(sel3), .data_o(o3));
  reg [127:0] sum = 0;
  integer k;
  always @(posedge clk) begin
    r <= {r[254:0], r[255] ^ r[100] ^ r[3]};
    sel <= {sel[3:0], sel[4]};
    sel3 <= {sel3[1:0], sel3[2]};
    sum <= {sum[126:0], sum[127]} ^ {58'b0, o} ^ {120'b0, o3};
  end
  initial begin
    for (k = 0; k < 90; k = k + 1) begin #1 clk = 1; #1 clk = 0; end
    $display("sum=%h o=%h o3=%h", sum, o, o3);
    $finish;
  end
endmodule
"#;

#[test]
fn one_hot_mux_gather_and_reduce_become_word_operations() {
    let (st, before, after) = check("mux", MUX, false);
    assert!(st.wires >= 78, "gather wires folded: {st:?}");
    assert!(st.groups >= 2, "lane groups merged: {st:?}");
    assert!(
        after + 100 <= before,
        "processes before {before}, after {after}"
    );
}

/// Lane shapes: offsets that advance by the lane width or stay, a multiplexer on an invariant
/// condition, signed and wide sources, a run across a 64-bit boundary, an order that reverses
/// (not a lane), a lane that reads another lane group (wires of wires).
const LANES: &str = r#"
module top;
  reg clk = 0;
  reg [127:0] a = 128'h0f1e2d3c4b5a6978_8796a5b4c3d2e1f0;
  reg [127:0] b = 128'hfedcba9876543210_0123456789abcdef;
  reg signed [15:0] sa = 16'sh8f31;
  reg c = 1;
  wire [99:0] x1, x2, x3, x4, x5, x6;
  wire [15:0] x7, x8;
  wire [31:0] x9;
  wire [7:0] y;
  for (genvar i = 0; i < 100; i++) begin : g
    assign x1[i] = a[i] ^ b[i + 3];
    assign x2[i] = ~(a[i + 1] & b[i]);
    assign x3[i] = c ? a[i] : b[i + 7];
    assign x4[i] = a[i] | c;
    assign x5[i] = a[99 - i] ^ b[i];
    assign x6[i] = x1[i] ^ x4[i];
  end
  for (genvar i = 0; i < 16; i++) begin : s
    assign x7[i] = sa[i];
    assign x8[i] = sa[15 - i] ^ sa[i];
  end
  for (genvar i = 0; i < 4; i++) begin : w
    assign x9[4*i +: 4] = a[4*i +: 4] ^ b[4*i + 2 +: 4];
  end
  for (genvar i = 0; i < 8; i++) begin : v
    assign y[i] = ^{a[i], b[i]};
  end
  assign x9[31:16] = a[100 +: 16];
  reg [255:0] sum = 0;
  integer k;
  always @(posedge clk) begin
    a <= {a[126:0], a[127] ^ a[5] ^ b[9]};
    b <= {b[0], b[127:1]} ^ {120'b0, a[7:0]};
    sa <= sa + 16'sh1357;
    c <= ~c ^ a[3];
    sum <= {sum[254:0], sum[255]} ^ {156'b0, x1} ^ {156'b0, x2} ^ {156'b0, x3} ^ {156'b0, x4} ^ {156'b0, x5}
           ^ {156'b0, x6} ^ {240'b0, x7} ^ {240'b0, x8} ^ {224'b0, x9} ^ {248'b0, y};
  end
  initial begin
    for (k = 0; k < 120; k = k + 1) begin #1 clk = 1; #1 clk = 0; end
    $display("sum=%h", sum);
    $finish;
  end
endmodule
"#;

#[test]
fn lane_shapes_keep_the_result() {
    let (st, before, after) = check("lanes", LANES, false);
    assert!(st.groups >= 4, "lane groups merged: {st:?}");
    assert!(
        after + 150 <= before,
        "processes before {before}, after {after}"
    );
}

/// Four-state values (lane v9-dcfast): the one-hot multiplexer folds as in two-state, and native equals
/// the interpreter with X and Z in the data and in the select.
#[test]
fn four_state_designs_fold_their_lanes() {
    let (st, before, after) = check("mux4", MUX, true);
    assert!(st.wires >= 78, "four-state gather wires folded: {st:?}");
    assert!(st.groups >= 2, "four-state lane groups merged: {st:?}");
    assert!(
        after + 100 <= before,
        "processes before {before}, after {after}"
    );
}

#[test]
fn the_four_state_switch_returns_to_two_state_values_only() {
    // generation-time knob: read when the pass runs; this test owns the process environment for its duration
    let _g = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut d = elaborate_src("mux4off", MUX, true);
    let before = procs(&d);
    let st = {
        unsafe { std::env::set_var("CARC_NO_BITLANE_X", "1") };
        let st = carc_codegen_native::fold_bit_lanes_with(
            &mut d,
            false,
            carc_codegen_native::BitLaneWires::On,
        );
        unsafe { std::env::remove_var("CARC_NO_BITLANE_X") };
        st
    };
    let after = procs(&d);
    assert_eq!(
        st.groups + st.wires,
        0,
        "four-state lanes rewritten: {st:?}"
    );
    assert_eq!(before, after);
}

static ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// A reduction tree kept in one vector (Vortex's `find_first`): the leaf level is a lane group
/// writing bits of `t`, the upper levels read other bits of `t`. Merging the leaf level would
/// widen what every upper level waits for (Vortex +3.9 % instructions), so a variable on a
/// combinational cycle is left as written.
const TREE: &str = r#"
module top;
  reg clk = 0;
  reg [15:0] a = 16'h5a3c, b = 16'hc3a5;
  wire [31:0] t;
  for (genvar i = 0; i < 16; i++) begin : leaf
    assign t[16 + i] = a[i] & b[i];
  end
  for (genvar i = 0; i < 8; i++) begin : l1
    assign t[8 + i] = t[16 + 2 * i] | t[17 + 2 * i];
  end
  for (genvar i = 0; i < 4; i++) begin : l2
    assign t[4 + i] = t[8 + 2 * i] | t[9 + 2 * i];
  end
  for (genvar i = 0; i < 4; i++) begin : l3
    assign t[i] = t[4 + i] ^ a[i];
  end
  reg [63:0] sum = 0;
  integer k;
  always @(posedge clk) begin
    a <= {a[14:0], a[15] ^ a[3]};
    b <= {b[0], b[15:1]} ^ {12'b0, a[3:0]};
    sum <= {sum[62:0], sum[63]} ^ {32'b0, t};
  end
  initial begin
    for (k = 0; k < 60; k = k + 1) begin #1 clk = 1; #1 clk = 0; end
    $display("sum=%h", sum);
    $finish;
  end
endmodule
"#;

#[test]
fn a_variable_on_a_cycle_is_not_merged() {
    let (st, before, after) = check("tree", TREE, false);
    assert_eq!(st.groups, 0, "a tree in one vector was merged: {st:?}");
    assert_eq!(before, after);
}

/// Vortex's `VX_dp_ram` write path (lane v9-vx3): `ram[waddr] <= ram_n` under `if (write)` with
/// `ram_n[i*8 +: 8] = wren[i] ? wdata[..] : ram[waddr][..]` as 16 byte drivers of one wire.
/// The wire is read by this one clocked process only; its drivers run there, on a write.
/// X write data, an X byte enable and an X write address (the word and the select merge as LRM 11.4.11 / 7.4.6 say) are driven.
const RAMN: &str = r#"
module dpram #(parameter WRENW = 16, SIZE = 8)
  (input clk, input write, input [WRENW-1:0] wren, input [2:0] waddr, input [WRENW*8-1:0] wdata, input [2:0] raddr, output [WRENW*8-1:0] rdata);
  reg [WRENW*8-1:0] ram [0:SIZE-1];
  wire [WRENW*8-1:0] ram_n;
  for (genvar i = 0; i < WRENW; ++i) begin : g
    assign ram_n[i * 8 +: 8] = wren[i] ? wdata[i * 8 +: 8] : ram[waddr][i * 8 +: 8];
  end
  always @(posedge clk) begin
    if (write) ram[waddr] <= ram_n;
  end
  assign rdata = ram[raddr];
endmodule

module top;
  reg clk = 0;
  reg write = 0;
  reg [15:0] wren = 16'h0;
  reg [2:0] waddr = 0;
  reg [2:0] raddr = 0;
  reg [127:0] wdata = 128'h0123456789abcdef_fedcba9876543210;
  wire [127:0] rd;
  dpram #(.WRENW(16), .SIZE(8)) m(.clk(clk), .write(write), .wren(wren), .waddr(waddr), .wdata(wdata), .raddr(raddr), .rdata(rd));
  reg [127:0] sum = 0;
  integer k;
  always @(posedge clk) begin
    wdata <= {wdata[126:0], wdata[127] ^ wdata[5]};
    wren <= {wren[14:0], ~wren[15] ^ wren[3]} ^ {15'd0, (k == 9)};
    write <= (k % 3) != 1;
    waddr <= waddr + 3'd1 + {2'd0, k[2]};
    raddr <= raddr + 3'd3;
    sum <= {sum[126:0], sum[127]} ^ rd;
  end
  always @(posedge clk) begin
    if (k == 20) wdata[39:32] <= 8'bx1x0z1x0;
    if (k == 31) wren[2] <= 1'bx;
    if (k == 40) waddr <= 3'bx1x;
  end
  initial begin
    for (k = 0; k < 90; k = k + 1) begin #1 clk = 1; #1 clk = 0; end
    $display("sum=%h rd=%h", sum, rd);
    $finish;
  end
endmodule
"#;

#[test]
fn a_wire_read_once_by_a_clocked_process_is_computed_there() {
    for four in [false, true] {
        let (st, before, after) = check(if four { "ramn4" } else { "ramn2" }, RAMN, four);
        assert!(
            st.seq_wires >= 1 && st.seq_procs >= 16,
            "the byte drivers of ram_n stayed continuous assignments ({four}): {st:?}"
        );
        assert!(after + 16 <= before, "{before} -> {after}");
    }
}

/// The same design with a blocking write to a source of the wire by a clocked process: the wire stays.
#[test]
fn a_wire_whose_source_a_clocked_process_writes_blocking_stays_a_wire() {
    let src = RAMN.replace(
        "    sum <= {sum[126:0], sum[127]} ^ rd;",
        "    sum <= {sum[126:0], sum[127]} ^ rd;\n    wdata[7:0] = wdata[15:8];",
    );
    let (st, before, after) = check("ramn_blk", &src, true);
    assert_eq!(st.seq_wires, 0, "{st:?}");
    assert_eq!(before, after);
}
