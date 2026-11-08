// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Wide-value pipelines (lane v8-vx2, `docs/spikes/v8-vx2.md`): native must equal the interpreter on the shapes the
//! single-crate full-unroll threshold (`rustflags_for`) rewrites (limb loops, slice writes, wide change detection),
//! and a dispatch arm commits a register shared by its units once.
mod common;
use common::*;
use std::path::PathBuf;

fn elaborate_src(name: &str, src: &str) -> carc_ir::Design {
    let dir = std::env::var_os("TMPDIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("carc-cn-vx2");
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
        "{name}: a unit stayed on the event kernel"
    );
}

/// A Vortex/fpnew-shaped reducer: a pipeline of 200-bit stage registers, each stage one `always_ff` writing its own
/// slice of one packed register, wide combinational muxes that rebuild a value by nibbles, wide shifts and
/// compares, and wide values read in other clusters (change detection by `[u64; N] != [u64; N]`).
#[test]
fn a_wide_slice_pipeline_equals_the_interpreter() {
    check(
        "vx_pipe",
        r#"
module top;
  logic clk = 0;
  always #5 clk = ~clk;
  localparam int S = 4;
  logic [199:0] pipe [S];
  logic [S*200-1:0] packed_q;
  logic [199:0] sel_out, mixed, shifted;
  logic [199:0] in_v;
  logic [4:0] sh;
  logic eq, lt;
  int n = 0;
  initial #615 $finish;
  always @(posedge clk) begin
    n <= n + 1;
    in_v <= {5{40'(n * 40'h9e3779b1 + 40'd5)}};
    sh <= 5'(n * 3);
  end
  for (genvar i = 0; i < S; i++) begin : g
    always_ff @(posedge clk) begin
      if (i == 0) packed_q[i*200 +: 200] <= in_v;
      else if (n % 3 != 1) packed_q[i*200 +: 200] <= packed_q[(i-1)*200 +: 200] ^ {200{n[0]}};
    end
  end
  always_comb begin
    for (int k = 0; k < 50; k++) sel_out[k*4 +: 4] = sh[k % 5] ? packed_q[k*4 +: 4] : packed_q[200 + k*4 +: 4];
  end
  assign mixed = sel_out ^ packed_q[3*200 +: 200];
  assign shifted = mixed << sh;
  assign eq = (mixed == packed_q[200 +: 200]);
  assign lt = (shifted < mixed);
  always @(posedge clk) if (n > 4) $display("%h %h %b %b", mixed, shifted, eq, lt);
endmodule
"#,
        "",
    );
}

/// The units of one dispatch arm that write slices of one packed register each commit it: the commit lines of an
/// arm (`ccm*`) are not repeated (a second copy finds `v == n`).
#[test]
fn an_arm_commits_a_shared_register_once() {
    check(
        "vx_arm",
        r#"
module top;
  logic clk = 0;
  always #5 clk = ~clk;
  logic [127:0] q;
  logic [31:0] d0, d1, d2, d3;
  int n = 0;
  initial #435 $finish;
  always @(posedge clk) begin
    n <= n + 1;
    d0 <= 32'(n * 3); d1 <= 32'(n * 5); d2 <= 32'(n * 7); d3 <= 32'(n * 11);
  end
  always_ff @(posedge clk) q[31:0] <= d0 ^ 32'(n);
  always_ff @(posedge clk) q[63:32] <= d1 ^ 32'(n);
  always_ff @(posedge clk) q[95:64] <= d2 ^ 32'(n);
  always_ff @(posedge clk) q[127:96] <= d3 ^ 32'(n);
  always @(posedge clk) if (n > 2) $display("%h", q);
endmodule
"#,
        "",
    );
    let text = last_source();
    let mut dup = 0;
    let mut in_ccm = false;
    let mut seen: std::collections::HashSet<&str> = Default::default();
    for l in text.lines() {
        if l.contains("fn ccm") {
            in_ccm = true;
        } else if in_ccm && l.starts_with("fn ") {
            in_ccm = false;
        }
        if !in_ccm {
            continue;
        }
        let t = l.trim();
        if t.ends_with("=> {") {
            seen.clear();
        } else if t.contains(" = s.n") || (t.contains(" = ") && t.contains(".n")) {
            if !seen.insert(t) {
                dup += 1;
            }
        } else if t.contains(" != ") && !seen.insert(t) {
            dup += 1;
        }
    }
    assert_eq!(dup, 0, "a commit line repeats inside one ccm arm");
}
