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
        want.1.lines().count() > 8,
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

/// `assert final` in an `always_comb` (bsg_circular_ptr): a write-less reporting block becomes a
/// clocked process; the producers of its inputs stay static. Failing cases report like the
/// interpreter. `CARC_NO_FINAL_ASSERT=1` leaves it `SideEffectsInComb` dynamic.
#[test]
fn assert_final_in_always_comb() {
    let out = check(
        "assert_final",
        r#"
module cp #(parameter int N = 6)(input logic clk, input logic [2:0] add, output logic [2:0] ptr);
  logic [2:0] n;
  logic [3:0] wrap;
  assign wrap = {1'b0, ptr} - N + add;
  assign n = ~wrap[3] ? wrap[2:0] : ptr + add;
  always_ff @(posedge clk) ptr <= n;
  always_comb
    begin
      assert final ((n < 3) || (add > N))
        else $warning("counter overflow (ptr=%b add=%b n=%b)", ptr, add, n);
    end
endmodule
module top;
  logic clk = 0;
  always #5 clk = ~clk;
  logic [2:0] add = 0, p;
  cp u(.clk(clk), .add(add), .ptr(p));
  always @(posedge clk) begin add <= add + 1; $display("t=%0t add=%0d p=%0d", $time, add, p); end
  initial #150 $finish;
endmodule
"#,
        2,
    );
    assert!(
        out.contains("counter overflow"),
        "no failing report to compare:\n{out}"
    );
}
