// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Wide (> 128 bit) variables that event-driven code reads or writes stay native `[u64; K]` fields
//! (lane v8-wide, docs/spikes/v8-wide.md): the thread bodies convert at the boundary, the static
//! units keep their fields. Native equals the interpreter.
mod common;
use common::*;
use std::path::PathBuf;

fn elaborate_src(name: &str, src: &str) -> carc_ir::Design {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("wide_thread");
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

fn check(name: &str, src: &str) -> (String, String) {
    let d = elaborate_src(name, src);
    let want = interp(&d);
    let got = run_generated(&d, name);
    assert_eq!(want, got, "{name}: native differs from the interpreter\n{src}");
    (got.1, last_source())
}

/// A testbench thread writes a 200-bit variable that static logic reads (a comb function and a
/// flop), and waits on a 200-bit variable static logic writes. Both stay native fields.
#[test]
fn thread_reads_and_writes_wide_native_fields() {
    let (out, src) = check(
        "wt_basic",
        r#"module top;
  logic clk = 0;
  always #5 clk = ~clk;
  logic [199:0] tb_in;
  logic [199:0] acc;
  wire  [199:0] mix = {tb_in[99:0], tb_in[199:100]} ^ acc;
  always_ff @(posedge clk) acc <= acc + mix[199:0] + 200'd1;
  initial acc = 0;
  initial begin
    tb_in = 200'h123456789abcdef0123456789abcdef0123456789abcdef01;
    repeat (3) @(posedge clk);
    tb_in[150:40] = 111'h5a5a5a5a5a5a5a5a5a5a5a5a5a5;
    repeat (2) @(posedge clk);
    tb_in = ~tb_in;
    @(posedge clk);
    #1 $display("acc=%h", acc);
    $finish;
  end
  logic [199:0] seen;
  always @(acc) seen = acc ^ 200'd3;
  always @(posedge clk) if (acc[7:0] == 8'h00) $display("seen=%h", seen);
endmodule
"#,
    );
    assert!(out.contains("acc="), "{out}");
    assert!(
        src.contains("pub v") && src.contains(": [u64; 4]"),
        "the 200-bit variables are native [u64; 4] fields:\n{src}"
    );
    assert!(
        src.contains("bvw(") && src.contains("ubw::<4>("),
        "the thread bodies convert the wide fields at the boundary:\n{src}"
    );
}

/// Non-blocking and bit-select writes of a thread to a wide native field, an edge-sensitive wait
/// on a bit of one, a part select read, and an unpacked array of wide elements the testbench
/// fills and static logic reads.
#[test]
fn thread_nba_bit_selects_edges_and_wide_arrays() {
    let (out, src) = check(
        "wt_nba",
        r#"module top;
  bit clk = 0;
  always #5 clk = ~clk;
  bit [255:0] w1;
  bit [255:0] w2;
  bit [191:0] mem [0:3];
  bit [191:0] rd;
  bit [1:0] ix = 0;
  always_ff @(posedge clk) begin
    w2 <= {w2[254:0], w1[255]} ^ w1;
    rd <= mem[ix];
    ix <= ix + 1;
  end
  integer edges = 0;
  always @(posedge w1[130]) edges = edges + 1;
  initial begin
    mem[0] = 192'h1111_2222_3333_4444_5555_6666_7777_8888_9999_aaaa_bbbb_cccc;
    mem[1] = ~mem[0];
    mem[2] = mem[0] << 7;
    mem[3] = {64'hdead, 128'hbeef};
    w1 <= 256'h8000_0000_0000_0000_0000_0000_0000_0000_0000_0000_0000_0000_0000_0000_0000_0001;
    repeat (2) @(posedge clk);
    w1[130] <= 1'b1;
    w1[3:0] = 4'ha;
    repeat (2) @(posedge clk);
    w1[130] = 1'b0;
    w1[200 +: 8] <= 8'h5c;
    repeat (6) @(posedge clk) $display("%0t w2=%h rd=%h e=%0d", $time, w2, rd, edges);
    w1[130] = 1'b1;
    #1 $display("edges=%0d w1=%h", edges, w1);
    $finish;
  end
endmodule
"#,
    );
    assert!(out.contains("edges="), "{out}");
    assert!(
        src.contains(": [u64; 4],") && src.contains(": Vec<[u64; 3]>,"),
        "the 256-bit scalar and the array of 192-bit elements are native fields:\n{src}"
    );
}
