// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! A bus above the 20 480-bit limit of plain wide variables (HammerBlade 16x8: 107 520-bit
//! `ruche_link_in`, one driver per lane) is a native `[u64; K]` field when every access is a
//! constant-offset slice: lanes are stored and read in place and the lane drivers and readers are
//! static units. Native equals the interpreter, also with an X driving one lane (the bus is then
//! four-state and stays a kernel value) and with `CARC_NO_BUS=1` (the old behaviour).
mod common;
use common::*;
use std::path::PathBuf;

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
    let d = elaborate_src("ring", &ring(false));
    let want = interp(&d);
    let got = run_generated(&d, "hbwide");
    assert_eq!(want, got, "native differs from the interpreter");
    assert!(got.1.contains("sum="), "{}", got.1);
    let src = last_source();
    assert!(src.contains("[u64; 425]"), "the bus is not a native wide field");
    assert!(src.contains("w_ins(&mut s.v"), "the lanes are not stored in place");
    assert_eq!(last_forced_dynamic(), 0, "a unit of the ring runs on the event kernel");
}

/// An An undriven lane (X) must not change the result: native == interpreter as the interpreter.
#[test]
fn bus_with_an_x_lane_matches_the_interpreter() {
    let d = elaborate_src("ring_x", &ring(true));
    let want = interp(&d);
    let got = run_generated(&d, "hbwide_x");
    assert_eq!(want, got, "native differs from the interpreter");
    assert!(got.1.contains("sum="), "{}", got.1);
}

/// `CARC_NO_BUS=1`: the bus stays a kernel value (old behaviour), output unchanged.
#[test]
fn no_bus_switch_keeps_the_kernel_value() {
    let d = elaborate_src("ring_nb", &ring(false));
    let want = interp(&d);
    // SAFETY: tests of this binary run one at a time (`--test-threads 1`)
    unsafe { std::env::set_var("CARC_NO_BUS", "1") };
    let got = run_generated(&d, "hbwide_nb");
    let src = last_source();
    unsafe { std::env::remove_var("CARC_NO_BUS") };
    assert_eq!(want, got, "native differs from the interpreter");
    assert!(!src.contains("[u64; 425]"), "the switch left the bus native");
}
