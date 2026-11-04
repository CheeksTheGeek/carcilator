// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Code quality of static units (lane v8-layout): the emitted code must keep the interpreter's
//! output (`docs/spikes/v8-layout.md`).
mod common;
use common::*;
use std::path::PathBuf;

fn elaborate_src(name: &str, src: &str) -> carc_ir::Design {
    let dir = std::env::var_os("TMPDIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("carc-cn-layout");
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

/// Native equals the interpreter, on the static path with nothing forced dynamic.
fn check(name: &str, src: &str, expect: &str) {
    let d = elaborate_src(name, src);
    let want = interp(&d);
    assert!(want.1.contains(expect), "{name}: interpreter output: {}", want.1);
    let got = run_generated(&d, name);
    assert_eq!(want, got, "{name}: native differs from the interpreter");
    assert!(last_static_units() > 0, "{name}: nothing static");
    assert_eq!(last_forced_dynamic(), 0, "{name}: a unit stayed on the event kernel");
}

/// Wide shifts by a run-time amount (the `w_shl`/`w_shr` helpers): amounts below, at and above the
/// width, on and off a limb boundary, for widths that fill their limbs and widths that do not.
#[test]
fn wide_shifts_by_a_run_time_amount() {
    check(
        "ly_wshift",
        r#"
module top;
  logic clk = 0;
  always #5 clk = ~clk;
  logic [255:0] a, l1, r1, l3;
  logic [149:0] b, l2, r2;
  logic [191:0] c, l4, r4;
  logic [8:0] sh;
  int n = 0;
  initial #835 $finish;
  always @(posedge clk) begin
    n <= n + 1;
    sh <= 9'(n * 7);
    a <= {8{32'(n * 32'h9e3779b1 + 32'd12345)}} ^ {32'(n), 224'(n)};
    b <= {5{30'(n * 30'h2545f491 + 30'd7)}};
    c <= {6{32'(n * 32'h85ebca6b)}} | 192'(n);
  end
  assign l1 = a << sh;  assign r1 = a >> sh;
  assign l2 = b << sh;  assign r2 = b >> sh;
  assign l3 = 256'd1 << sh;
  assign l4 = c << sh;  assign r4 = c >> sh;
  always @(posedge clk) if (n > 0) $display("%0d %h %h %h %h %h %h %h", sh, l1, r1, l2, r2, l3, l4, r4);
endmodule
"#,
        "1",
    );
}
