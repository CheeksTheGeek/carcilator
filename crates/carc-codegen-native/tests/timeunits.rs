// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Instances under different `timescale`s flatten exactly: delays, `$time`/`$realtime`/`%t` and
//! `$printtimescale` of an instance keep the unit of its own Definition (NVDLA's `csb_master_seq`
//! has no `timescale` and inherits `10ps/1ps` under a `1ns/1ns` top), so the design runs through
//! the static path and prints what the interpreter prints for the hierarchy.
mod common;
use common::*;
use std::path::PathBuf;

fn elaborate_src(name: &str, src: &str) -> carc_ir::Design {
    let dir = std::env::var_os("TMPDIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("carc-cn-timeunits");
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

fn flattens_exactly(name: &str, src: &str) {
    let d = elaborate_src(name, src);
    let want = interp(&d);
    assert!(
        want.1.lines().count() > 3,
        "{name}: the test prints nothing: {:?}",
        want.1
    );
    let got = run_generated(&d, name);
    assert_eq!(want, got, "{name}: native differs from the interpreter");
    assert!(
        last_static_units() > 0,
        "{name}: expected the flattened design on the static path"
    );
}

/// The 3-line reproducer of the v8-hierstat note plus delays: a finer child under a coarser top,
/// printing `$time`, `%0t`, `$realtime`, with integer and real delays and a clocked block.
#[test]
fn finer_child_under_a_coarser_top() {
    flattens_exactly(
        "finer",
        r#"
`timescale 1ns/1ns
module top;
  logic clk = 0;
  always #5 clk = ~clk;
  sub s(.clk(clk));
  initial begin
    $printtimescale;
    #3 $display("top %0t %0d %t", $time, $time, $time);
    #40 $display("top2 %0t %f", $time, $realtime);
    #60 $finish;
  end
endmodule
`timescale 10ps/1ps
module sub(input logic clk);
  logic [7:0] c = 0;
  initial begin
    $printtimescale;
    #7 $display("sub %0t %0d %t %f", $time, $time, $time, $realtime);
    #1.5 $display("sub %0t %0d %f", $time, $time, $realtime);
    #300 $display("sub late %0t %0d", $time, $time);
  end
  always @(posedge clk) begin
    c <= c + 1;
    if (c < 4) $display("clk %0t %0d %m", $time, $time);
  end
endmodule
"#,
    );
}

/// A coarser child (no integer ratio problems: a delay in ns under a ps top).
#[test]
fn coarser_child_under_a_finer_top() {
    flattens_exactly(
        "coarser",
        r#"
`timescale 10ps/1ps
module top;
  logic clk = 0;
  always #50 clk = ~clk;
  sub s(.clk(clk));
  initial begin
    #130 $display("top %0t %0d", $time, $time);
    #1000 $finish;
  end
endmodule
`timescale 1ns/1ps
module sub(input logic clk);
  logic [7:0] c = 0;
  initial #2.25 $display("sub %0t %0d %f", $time, $time, $realtime);
  always @(posedge clk) begin
    c <= c + 1;
    if (c < 3) $display("clk %0t %0d %t", $time, $time, $time);
  end
endmodule
"#,
    );
}
