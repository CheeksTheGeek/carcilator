// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! A continuous assignment that reads its own target (`assign b = {1'b0, b[N-1:1]} ^ g;`, the
//! gray-to-binary decode of OpenPiton's `async_fifo`) has bits that feed each other through the
//! unit: the loop is bit-acyclic ("proven"), but one evaluation of the unit reads the old upper
//! bits. It must iterate to its fixed point (the write pointer of the NoC bridge FIFOs counted
//! one entry ahead, the core never booted).
mod common;
use common::*;
use std::path::PathBuf;

fn native(name: &str, src: &str) -> (i32, String) {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("selfloop_assign");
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
fn gray_decode_through_a_self_reading_assign_reaches_its_fixed_point() {
    let (rc, out) = native(
        "gray",
        r#"module top;
  reg [4:0] g = 0;
  wire [4:0] b;
  assign b = ({1'b0, b[4:1]} ^ g);
  wire [4:0] bn = b + 1;
  wire [4:0] gn = {1'b0, bn[4:1]} ^ bn;
  reg clk = 0;
  always #5 clk = ~clk;
  initial begin
    #1;
    repeat (8) begin
      @(negedge clk);
      $display("%0t g=%b b=%0d", $time, g, b);
      g = gn;
    end
    $finish;
  end
endmodule
"#,
    );
    assert_eq!(rc, 0, "{out}");
    let want = [
        "10 g=00000 b=0",
        "20 g=00001 b=1",
        "30 g=00011 b=2",
        "40 g=00010 b=3",
        "50 g=00110 b=4",
        "60 g=00111 b=5",
        "70 g=00101 b=6",
        "80 g=00100 b=7",
    ];
    assert_eq!(out.lines().take(8).collect::<Vec<_>>(), want, "{out}");
}
