// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! A bus above the 20 480-bit limit of plain wide variables (HammerBlade 16x8: 107 520-bit
//! `ruche_link_in`, one driver per lane) is a native `[u64; K]` field when every access is a
//! constant-offset slice: lanes are stored and read in place and the lane drivers and readers are
//! static units. Native equals the interpreter, also with an X driving one lane (the bus is then
//! four-state and stays a kernel value) and with `CARC_NO_BUS=1` (the old behaviour).
mod common;
use common::*;
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard};

/// Two tests set process-wide generation switches (`CARC_NO_BUS`, `CARC_BUS_WHOLE_MAX`), so the
/// tests of this file run one at a time even when the harness runs them in parallel.
fn serial() -> MutexGuard<'static, ()> {
    static SERIAL: Mutex<()> = Mutex::new(());
    SERIAL.lock().unwrap_or_else(|e| e.into_inner())
}

fn elaborate_src(name: &str, src: &str) -> carc_ir::Design {
    let dir = std::env::var_os("TMPDIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("carc-cn-hbwide");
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

const TILE: &str = r#"
module tile #(parameter W = 1700)(input clk, input rst, input [W-1:0] in, output [W-1:0] out, input [31:0] id);
  logic [W-1:0] r;
  assign out = r;
  always_ff @(posedge clk) begin
    if (rst) r <= W'({W/32+1{id + 32'd1}});
    else r <= {r[W-2:0], r[W-1]} ^ in;
  end
endmodule
"#;

fn ring(lane_x: bool) -> String {
    let drv = if lane_x {
        // lane 3 is driven by a variable nothing assigns (X in a four-state simulation)
        "logic [W-1:0] xr; assign bus[3*W +: W] = xr;"
    } else {
        ""
    };
    format!(
        r#"{TILE}
module top;
  localparam N = 16, W = 1700;
  logic clk = 0;
  logic rst = 1;
  wire [N*W-1:0] bus;
  genvar i;
  for (i = 0; i < N; i++) begin : g
    if (i == 3 && {x}) begin : xl
      tile #(W) t(.clk(clk), .rst(rst), .in(bus[((i+1)%N)*W +: W]), .out(), .id(i));
      {drv}
    end else begin : nl
      tile #(W) t(.clk(clk), .rst(rst), .in(bus[((i+1)%N)*W +: W]), .out(bus[i*W+:W]), .id(i));
    end
  end
  int cyc = 0;
  logic [63:0] sum = 0;
  always #5 clk = ~clk;
  always @(posedge clk) begin
    cyc <= cyc + 1;
    if (cyc == 2) rst <= 0;
    sum <= sum + bus[7*W +: 64] + bus[(N-1)*W + 100 +: 64];
    if (cyc == 60) begin $display("sum=%h b=%h c=%b", sum, bus[63:0], bus[3*W +: 8]); $finish; end
  end
endmodule
"#,
        x = if lane_x { 1 } else { 0 },
        drv = drv
    )
}

/// The bus is one `[u64; 425]` field (27 200 bits) of the state, its lanes are stored in place.
#[test]
fn bus_over_the_plain_limit_is_a_native_field() {
    let _serial = serial();
    let d = elaborate_src("ring", &ring(false));
    let want = interp(&d);
    let got = run_generated(&d, "hbwide");
    assert_eq!(want, got, "native differs from the interpreter");
    assert!(got.1.contains("sum="), "{}", got.1);
    let src = last_source();
    assert!(
        src.contains("[u64; 425]"),
        "the bus is not a native wide field"
    );
    assert!(
        src.contains("w_ins(&mut s.v"),
        "the lanes are not stored in place"
    );
    assert_eq!(
        last_forced_dynamic(),
        0,
        "a unit of the ring runs on the event kernel"
    );
}

/// An An undriven lane (X) must not change the result: native == interpreter as the interpreter.
#[test]
fn bus_with_an_x_lane_matches_the_interpreter() {
    let _serial = serial();
    let d = elaborate_src("ring_x", &ring(true));
    let want = interp(&d);
    let got = run_generated(&d, "hbwide_x");
    assert_eq!(want, got, "native differs from the interpreter");
    assert!(got.1.contains("sum="), "{}", got.1);
}

/// `CARC_NO_BUS=1`: the bus stays a kernel value (old behaviour), output unchanged.
#[test]
fn no_bus_switch_keeps_the_kernel_value() {
    let _serial = serial();
    let d = elaborate_src("ring_nb", &ring(false));
    let want = interp(&d);
    // SAFETY: the tests of this file run one at a time (`serial`)
    unsafe { std::env::set_var("CARC_NO_BUS", "1") };
    let got = run_generated(&d, "hbwide_nb");
    let src = last_source();
    unsafe { std::env::remove_var("CARC_NO_BUS") };
    assert_eq!(want, got, "native differs from the interpreter");
    assert!(
        !src.contains("[u64; 425]"),
        "the switch left the bus native"
    );
}

/// HammerBlade's buses are packed arrays of structs: `bus[y][x].fwd` is a constant-offset lane
/// reached through nested selects, not a flat part select.
fn struct_bus() -> String {
    r#"
typedef struct packed { logic [1499:0] fwd; logic [1499:0] rev; } sif_s;
module lane_cell(input clk, input rst, input sif_s in, output sif_s out, input [31:0] id);
  sif_s r;
  assign out = r;
  always_ff @(posedge clk) begin
    if (rst) r <= {2*1500/32+1{id + 32'd1}};
    else begin r.fwd <= {r.fwd[1498:0], r.rev[0]} ^ in.fwd; r.rev <= {r.rev[1498:0], r.fwd[1499]} ^ in.rev; end
  end
endmodule
module top;
  logic clk = 0;
  logic rst = 1;
  sif_s [7:0][1:0] bus;
  genvar y, x;
  for (y = 0; y < 8; y++) begin : gy
    for (x = 0; x < 2; x++) begin : gx
      lane_cell c(.clk(clk), .rst(rst), .in(bus[(y+1)%8][1-x]), .out(bus[y][x]), .id(y*2+x));
    end
  end
  int cyc = 0;
  logic [63:0] sum = 0;
  always #5 clk = ~clk;
  always @(posedge clk) begin
    cyc <= cyc + 1;
    if (cyc == 2) rst <= 0;
    sum <= sum + bus[3][1].fwd[63:0] + bus[7][0].rev[100 +: 64];
    if (cyc == 40) begin $display("sum=%h f=%h", sum, bus[5][1].fwd[31:0]); $finish; end
  end
endmodule
"#
    .to_string()
}

/// A packed array of structs (48 000 bits) is a bus: nested constant selects are lanes.
#[test]
fn packed_struct_array_bus_is_a_native_field() {
    let _serial = serial();
    let d = elaborate_src("sbus", &struct_bus());
    let want = interp(&d);
    let got = run_generated(&d, "hbwide_sbus");
    assert_eq!(want, got, "native differs from the interpreter");
    assert!(got.1.contains("sum="), "{}", got.1);
    assert!(
        last_source().contains("[u64; 750]"),
        "the struct bus is not a native wide field"
    );
}

/// With no whole or non-constant use allowed (`CARC_BUS_WHOLE_MAX=0`) a bus read at a run-time
/// offset stays a kernel value; the output is unchanged.
#[test]
fn bus_read_at_a_run_time_offset_stays_a_kernel_value() {
    let _serial = serial();
    let src = ring(false).replace(
        "sum <= sum + bus[7*W +: 64]",
        "sum <= sum + bus[(cyc % N)*W +: 64] + bus[7*W +: 64]",
    );
    let d = elaborate_src("ring_dyn", &src);
    let want = interp(&d);
    // SAFETY: the tests of this file run one at a time (`serial`)
    unsafe { std::env::set_var("CARC_BUS_WHOLE_MAX", "0") };
    let got = run_generated(&d, "hbwide_dyn");
    let src = last_source();
    unsafe { std::env::remove_var("CARC_BUS_WHOLE_MAX") };
    assert_eq!(want, got, "native differs from the interpreter");
    assert!(
        !src.contains("[u64; 425]"),
        "a run-time offset left the bus native"
    );
    // the default allows it: the dynamic read is one of at most 256 irregular uses
    let got = run_generated(&d, "hbwide_dyn2");
    assert_eq!(want, got, "native differs from the interpreter");
    assert!(
        last_source().contains("[u64; 425]"),
        "the bus is not native by default"
    );
}
