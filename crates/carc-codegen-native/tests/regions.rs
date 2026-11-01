// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Preponed / Observed / Reactive / Postponed regions on the native event kernel: `$sampled`,
//! `$past`, assertions, clocking blocks, `$strobe` and `$monitor`. Native output equals the
//! interpreter's (the oracle); every design is bounded by `$finish`.
mod common;
use common::*;
use std::path::PathBuf;

fn elaborate_src(name: &str, src: &str) -> carc_ir::Design {
    let dir = std::env::var_os("TMPDIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("carc-cn-regions");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(format!("{name}.sv"));
    std::fs::write(&path, src).unwrap();
    let opts = carc_options::options::Options::parse(&[
        "--binary".to_string(),
        "--assert".to_string(),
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

/// Native output equals the interpreter's, and is not empty (so the test proves something).
fn same(name: &str, src: &str) -> String {
    let d = elaborate_src(name, src);
    let want = interp(&d);
    let got = run_generated_hier(&d, name);
    assert_eq!(want, got, "{name}: native differs from the interpreter");
    let text = format!("{want:?}");
    assert!(text.len() > 20, "{name}: no output: {text}");
    text
}

#[test]
fn strobe_prints_the_end_of_step_value() {
    let t = same(
        "strobe_basic",
        r#"
module top;
  logic [7:0] a = 1;
  integer i;
  initial begin
    $strobe("strobe a=%0d t=%0t", a, $time);
    $display("display a=%0d", a);
    a = 2;
    #5;
    a = 3;
    $strobe("second a=%0d", a);
    a = 9;
    #1 $finish;
  end
endmodule
"#,
    );
    assert!(t.contains("strobe a=2"), "{t}");
    assert!(t.contains("second a=9"), "{t}");
}

#[test]
fn monitor_prints_on_change() {
    let t = same(
        "monitor_basic",
        r#"
module top;
  logic [3:0] a = 0;
  logic b = 0;
  initial begin
    $monitor("mon a=%0d b=%b", a, b);
    #1 a = 1;
    #1 a = 1;
    #1 b = 1;
    #1 a = 5;
    #1 a = 6;
    #1 $finish;
  end
endmodule
"#,
    );
    assert!(t.contains("mon a=6 b=1"), "{t}");
}

#[test]
fn sampled_and_past_use_preponed_values() {
    same(
        "sampled_past",
        r#"
module top;
  logic clk = 0;
  logic [3:0] cnt = 0;
  always #1 clk = ~clk;
  always @(posedge clk) cnt <= cnt + 1;
  always @(posedge clk) begin
    $display("t=%0t cnt=%0d sampled=%0d past=%0d past2=%0d", $time, cnt, $sampled(cnt), $past(cnt), $past(cnt, 2));
  end
  initial begin #12 $finish; end
endmodule
"#,
    );
}

#[test]
fn concurrent_assertion_runs_in_the_observed_region() {
    same(
        "assert_conc",
        r#"
module top;
  logic clk = 0;
  logic [3:0] cnt = 0;
  logic en = 0;
  always #1 clk = ~clk;
  always @(posedge clk) begin cnt <= cnt + 1; en <= cnt[0]; end
  assert property (@(posedge clk) en |=> cnt != 4'd3) $display("pass %0d", cnt); else $display("fail %0d", cnt);
  initial begin #14 $finish; end
endmodule
"#,
    );
}

#[test]
fn clocking_block_samples_and_drives() {
    same(
        "clocking",
        r#"
module top;
  logic clk = 0;
  logic [3:0] d = 0;
  logic [3:0] q = 0;
  always #1 clk = ~clk;
  clocking cb @(posedge clk);
    input #1step din = d;
    output dout = q;
  endclocking
  always @(posedge clk) d <= d + 1;
  initial begin
    repeat (5) begin
      @(cb);
      $display("t=%0t din=%0d d=%0d", $time, cb.din, d);
      cb.dout <= cb.din + 4'd1;
    end
    #2 $display("q=%0d", q);
    $finish;
  end
endmodule
"#,
    );
}

#[test]
fn edge_on_a_struct_member() {
    let t = same(
        "struct_clk",
        r#"
typedef struct { logic clk1; logic [1:0] pad; int n; } clks_t;
module top;
  logic clk = 0;
  int cyc = 0, p = 0, q = 0;
  clks_t clks;
  always_comb clks.clk1 = clk;
  always #1 clk = ~clk;
  always @(negedge clks.clk1) p = p + 1;
  always @(posedge clks.clk1) q = q + 1;
  initial begin #20 $display("p=%0d q=%0d", p, q); $finish; end
endmodule
"#,
    );
    assert!(t.contains("p=9 q=10"), "{t}");
}

/// The generated model driven from outside (the C++ main shape): `clk` toggled by the host, the
/// time advanced between evals. Preponed sampling must see the pre-toggle values.
#[test]
fn host_driven_clock_samples_in_preponed() {
    let path =
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/regions_host.sv");
    let opts = carc_options::options::Options::parse(&[
        "--binary".to_string(),
        "--assert".to_string(),
        path.display().to_string(),
    ])
    .expect("options");
    let mut diag = carc_util::Diag::new_buffered();
    let sd = carc_front::compile(&opts, &mut diag).expect("slang design");
    let mut d = carc_elab::elaborate(&sd, &mut diag);
    assert_eq!(diag.error_count(), 0, "{}", diag.take_output());
    carc_opt::optimize(&mut d, &carc_opt::Options::default());
    const TB: &str = r#"
fn testbench(top: &mut Vdut) -> i32 {
    top.eval();
    top.context().time_inc(10);
    let mut clk = 0u64;
    for _ in 0..40 {
        clk ^= 1;
        top.set_u64("clk", clk);
        top.eval();
        top.context().time_inc(5);
    }
    0
}
"#;
    let (code, out) = run_generated_tb(&d, "regions_host", TB);
    assert_eq!(code, 0, "{out}");
    // The timed-clock form of the same design prints `fails=3` in the interpreter, native code and
    // reference Verilator.
    assert!(out.contains("fails=3"), "{out}");
}
