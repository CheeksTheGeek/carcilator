// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! A continuous assignment that reads a constant part of a bus wider than the native fields (20480
//! bits) is sensitive to that part only: the generated subscription is `term_bits`, not a
//! `term_cell` of the whole bus (HammerBlade 16x8: 560 waiters on one 107 520-bit net, each woken
//! and each holding a copy of the whole bus, per store to any lane). Native equals the
//! interpreter. Red first: with `CARC_NO_SELTERMS=1` the subscription is `term_cell` of the bus.
mod common;
use common::*;
use std::path::PathBuf;

fn elaborate_src(name: &str, src: &str) -> carc_ir::Design {
    let dir = std::env::var_os("TMPDIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("carc-cn-selterms");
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

#[test]
fn wide_bus_lane_assigns_watch_their_lane_only() {
    let d = elaborate_src(
        "wide_bus",
        r#"
module top;
  localparam N = 64, W = 420;
  logic clk = 0;
  wire [N*W-1:0] bus;
  logic [W-1:0] r [N];
  logic [31:0] sum = 0;
  int cyc = 0;
  genvar i;
  for (i = 0; i < N; i++) begin : g
    assign bus[i*W +: W] = r[i];
  end
  always #5 clk = ~clk;
  always @(posedge clk) begin
    for (int k = 0; k < N; k++) r[k] <= r[k] + k + 1;
    sum <= sum + bus[2*W +: 32] + bus[(N-1)*W +: 32];
    cyc <= cyc + 1;
    if (cyc == 20) begin $display("sum=%0d b0=%h", sum, bus[31:0]); $finish; end
  end
  initial for (int k = 0; k < N; k++) r[k] = k;
  wire [W-1:0] lane3 = bus[3*W +: W];
  int ch = 0;
  always @(lane3) ch++;
  final $display("ch=%0d", ch);
endmodule
"#,
    );
    let want = interp(&d);
    // the bus stays a kernel value here (`CARC_NO_BUS=1`; as a native field, tests/hbwide.rs, it
    // has no subscriptions): this is the event-kernel path of a bus the native fields do not take
    // SAFETY: the tests of this binary run one at a time
    unsafe { std::env::set_var("CARC_NO_BUS", "1") };
    let got = run_generated(&d, "selterms");
    unsafe { std::env::remove_var("CARC_NO_BUS") };
    assert_eq!(want, got, "native differs from the interpreter");
    assert!(got.1.contains("sum="), "{}", got.1);
    let src = last_source();
    assert!(
        src.contains("term_bits("),
        "the lane assigns subscribe to the whole bus"
    );
    // the lane assigns read the bus in place (no clone of the whole bus per activation)
    assert!(
        src.contains("ops::extract(&w."),
        "the extract works on a copy of the bus"
    );
}
