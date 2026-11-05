// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! `wait (cond)` on a net a statically scheduled unit drives: the static part must tell the
//! waiter when the net changes (OpenPiton `top.v`: `wait (pll_lock == 1'b1)` on a net the fake
//! PLL's counter compare drives; the testbench thread never woke and the run never booted).
mod common;
use common::*;
use std::path::PathBuf;

fn native(name: &str, src: &str) -> (i32, String) {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("wait_static");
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
    run_generated(&d, name)
}

#[test]
fn wait_on_a_statically_driven_net_wakes() {
    let (rc, out) = native(
        "wait_static",
        r#"module top;
  reg clk = 0;
  always #5 clk = ~clk;
  reg [3:0] c = 0;
  always @(posedge clk) c <= c + 1;
  wire locked = (c == 4'd7);
  initial begin
    wait (locked == 1'b1);
    $display("locked at %0t", $time);
    #1 $finish;
  end
  initial begin #500 $display("never woke"); $finish; end
endmodule
"#,
    );
    assert_eq!(rc, 0, "{out}");
    assert!(out.lines().any(|l| l == "locked at 65"), "{out}");
}
