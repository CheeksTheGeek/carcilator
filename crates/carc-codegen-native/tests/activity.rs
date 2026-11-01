// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Activity-driven evaluation of the static schedule (docs/perf-dynamic.md, lane v3-perf3):
//! combinational steps and clocked units run only when something they read changed; level
//! terms may be constant selects; a dynamic process may queue non-blocking writes. Every case
//! must print what the interpreter prints.
mod common;
use common::*;
use std::path::PathBuf;

fn elaborate_src(name: &str, src: &str) -> carc_ir::Design {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("activity");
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

fn check(name: &str, src: &str, min_static: usize) -> String {
    let d = elaborate_src(name, src);
    let want = interp(&d);
    let got = run_generated(&d, name);
    assert_eq!(
        want, got,
        "{name}: native differs from the interpreter\n{src}"
    );
    let n = last_static_units();
    assert!(
        n >= min_static,
        "{name}: {n} static units, wanted at least {min_static}\n{src}"
    );
    got.1
}

/// `always @(a[3:0] or b[1])`-style comb blocks (the generated `&CombBeg` shape of E902) are
/// level-sensitive units on constant selects: static, and run when a selected bit changes.
#[test]
fn level_unit_on_constant_selects() {
    let out = check(
        "act_level_sel",
        r#"module top;
  logic clk = 0;
  logic [7:0] a, b;
  logic [3:0] y;
  logic [7:0] cnt = 0;
  always #5 clk = ~clk;
  always @(posedge clk) begin cnt <= cnt + 8'd5; a <= cnt; b <= {cnt[3:0], cnt[7:4]}; end
  always @(a[3:0] or b[1] or b[7:6]) begin
    case (a[1:0])
      2'b00: y = b[7:6] + 4'd1;
      2'b01: y = {3'b0, b[1]};
      default: y = a[3:0] ^ 4'ha;
    endcase
  end
  initial begin
    repeat (40) begin @(posedge clk); #1 $display("%0d a=%h b=%h y=%h", $time, a, b, y); end
    $finish;
  end
endmodule
"#,
        2,
    );
    assert!(out.lines().count() >= 40, "{out}");
}

/// Clocked units that skip when their inputs are unchanged: enables, counters, a unit that prints
/// (never skipped), two units writing different bits of one register (never skipped), and an
/// input the testbench changes between edges.
#[test]
fn clocked_units_skip_without_changing_results() {
    let out = check(
        "act_skip",
        r#"module top;
  logic clk = 0;
  logic rst = 1;
  logic en = 0;
  logic [7:0] d = 0;
  logic [7:0] q, hold, cnt;
  logic [7:0] split;
  logic tick;
  always #5 clk = ~clk;
  // a flop with an enable: unchanged inputs mean unchanged state
  always @(posedge clk or posedge rst) if (rst) q <= 0; else if (en) q <= d;
  // a counter reads itself: dirty every edge
  always @(posedge clk) if (rst) cnt <= 0; else cnt <= cnt + 1;
  // a hold register fed by a combinational function of q
  wire [7:0] qx = q ^ 8'h3c;
  always @(posedge clk) hold <= qx;
  // two units, one register
  always @(posedge clk) split[3:0] <= cnt[3:0] + d[3:0];
  always @(posedge clk) split[7:4] <= cnt[7:4] ^ d[7:4];
  // prints every edge although nothing it reads changes
  always @(posedge clk) $display("%0d edge", $time);
  assign tick = cnt[2];
  initial begin
    #12 rst = 0;
    #20 en = 1; d = 8'h11;
    #30 d = 8'h22;
    #20 en = 0; d = 8'h33;
    #30 en = 1;
    #50 $display("q=%h hold=%h cnt=%h split=%h tick=%b", q, hold, cnt, split, tick);
    $finish;
  end
endmodule
"#,
        4,
    );
    assert!(out.contains("q="), "{out}");
}

/// A testbench process that suspends (so it stays event-driven) queues non-blocking writes to a
/// variable static logic reads.
#[test]
fn dynamic_process_with_nonblocking_writes() {
    let out = check(
        "act_dyn_nba",
        r#"module top;
  logic clk = 0;
  logic [15:0] seq = 0;
  logic [15:0] mon;
  logic [7:0] sum;
  always #5 clk = ~clk;
  // static: reads what the testbench process writes
  always @(posedge clk) sum <= sum + seq[7:0];
  assign mon = seq ^ 16'h00ff;
  // dynamic: it suspends on a rare path
  always @(posedge clk) begin
    seq <= seq + 16'd3;
    if (seq == 16'd60) begin
      $display("reached %0d", $time);
      #3;
      seq <= 16'd1;
    end
  end
  initial begin
    sum = 0;
    #300 $display("sum=%0d seq=%0d mon=%h", sum, seq, mon);
    $finish;
  end
endmodule
"#,
        2,
    );
    assert!(out.contains("reached"), "{out}");
}
