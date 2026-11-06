// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Non-blocking data latches (`always_latch if (en) q <= d;`, BlackParrot's `bsg_dlatch`) run as
//! clocked processes: native equals the interpreter, and the latches leave the event kernel.
//! Red first: `CARC_NO_NBA_LATCH=1` leaves them `NbaInComb` dynamic.
mod common;
use common::*;
use std::path::PathBuf;

fn elaborate_src(name: &str, src: &str) -> carc_ir::Design {
    let dir = std::env::var_os("TMPDIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("carc-cn-nbalatch");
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
    carc_ir::verify(&d).expect("verifies");
    d
}

fn check(name: &str, src: &str, max_dynamic: usize) -> String {
    let d = elaborate_src(name, src);
    let want = interp(&d);
    assert!(
        want.1.lines().count() > 3,
        "{name}: prints too little\n{}",
        want.1
    );
    let mut n = d.clone();
    let k = carc_codegen_native::fold_nba_latches(&mut n);
    let got = run_generated(&n, name);
    assert_eq!(
        want, got,
        "{name}: native differs from the interpreter ({k} latches)"
    );
    assert!(
        last_dynamic_units() <= max_dynamic,
        "{name}: {} dynamic units, {k} latches rewritten",
        last_dynamic_units()
    );
    want.1
}

/// A posedge / negedge latch pair around flops, data changing in the same time step as the enable,
/// an enable with a glitch (a comb function of the clock and a flop), a flop sampling the latch
/// output at the very edge that opens it.
#[test]
fn latch_pair_glitches_and_same_time_updates() {
    check(
        "latch_pair",
        r#"
module dl #(parameter int W = 8)(input logic en, input logic [W-1:0] d, output logic [W-1:0] q);
  logic [W-1:0] r;
  always_latch begin
    if (en) r <= d;
  end
  assign q = r;
endmodule
module top;
  logic clk = 0;
  always #5 clk = ~clk;
  logic [7:0] a = 0, b = 0, c = 0;
  logic [7:0] pq, nq;
  logic pos_en, neg_en, tog = 0;
  assign pos_en = clk & ~(tog & clk & 1'b0);
  assign neg_en = ~clk | (clk & tog & ~tog);
  dl #(8) p (.en(pos_en), .d(a + 8'd1), .q(pq));
  dl #(8) n (.en(neg_en), .d(pq ^ a), .q(nq));
  always @(posedge clk) begin
    a <= a + 3;
    tog <= ~tog;
    b <= nq;
    c <= pq + nq;
  end
  always @(negedge clk) $display("t=%0t a=%0d pq=%0d nq=%0d b=%0d c=%0d", $time, a, pq, nq, b, c);
  initial #200 $finish;
endmodule
"#,
        2,
    );
}

/// LRM 9.2.2.3: an `always_latch` also runs once at time 0. The enable is high from the start and
/// the data never changes: the output takes the data at t=0 (red first: the rewritten process
/// waited for a change and `q` stayed 0).
#[test]
fn latch_runs_at_time_zero() {
    let out = check(
        "latch_t0",
        r#"
module top;
  logic clk = 0;
  always #5 clk = ~clk;
  logic en = 1;
  logic [7:0] d = 8'd5;
  logic [7:0] r = 0, q;
  always_latch begin
    if (en) r <= d;
  end
  assign q = r;
  always @(posedge clk) $display("t=%0t q=%0d", $time, q);
  initial #60 $finish;
endmodule
"#,
        2,
    );
    assert!(out.contains("q=5"), "{out}");
    assert!(!out.contains("q=0"), "{out}");
}

/// `assert final` (LRM 16.4): a transient failing value inside one time step prints nothing, a
/// persistent failure prints once at its time. The native run (the process stays on the event
/// kernel; the clocked rewrite behind `CARC_FINAL_ASSERT=1` is opt-in because it reports at its
/// sample point) does. The interpreter prints the transient `w=9` as well, a divergence from the
/// LRM that predates this lane, so this test pins the native output instead of comparing.
#[test]
fn assert_final_is_deferred_and_glitch_free() {
    let d = elaborate_src(
        "assert_final",
        r#"
module top;
  logic [3:0] v = 1;
  logic [3:0] w;
  assign w = v;
  always_comb
    begin
      assert final (w < 4'd8)
        else $warning("final assertion failed w=%0d", w);
    end
  initial begin
    #10 v = 4'd9;        // transient: fails, then recovers in the same time step
    #0  v = 4'd2;
    #10 v = 4'd12;       // persistent
    #10 v = 4'd13;       // persistent, changes in a later step
    #10 $finish;
  end
endmodule
"#,
    );
    let mut n = d.clone();
    carc_codegen_native::fold_nba_latches(&mut n);
    let got = run_generated(&n, "assert_final").1;
    assert!(!got.contains("w=9"), "transient reported:\n{got}");
    assert_eq!(
        got.matches("final assertion failed w=12").count(),
        1,
        "{got}"
    );
    assert_eq!(
        got.matches("final assertion failed w=13").count(),
        1,
        "{got}"
    );
    assert!(got.contains("[20] "), "{got}");
}
