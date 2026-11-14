// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Concurrent assertions of one clock run in the Reactive region (IEEE 1800-2023 16.14.1). The
//! native kernel wakes them with one waiter per clock (`Kernel::batch_join`, lane v8-calperf):
//! the earlier members run right after the newest one, in the order the kernel woke them (static
//! `always` threads wake in descending creation order), so everything observable (the
//! order of the action blocks of a tick, `disable iff`, `$finish` in an action) equals the
//! interpreter's. `CARC_NO_BATCH=1` gives every assertion its own waiter.
mod common;
use common::*;
use std::path::PathBuf;

fn elaborate_src(name: &str, src: &str) -> carc_ir::Design {
    let dir = std::env::var_os("TMPDIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("carc-cn-assertbatch");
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
    // The batch is the event-kernel lowering of assertions (one Reactive waiter per clock); a static
    // assertion (`disable iff` included since v9-svast3) reports from a process of its own that
    // the clocked unit wakes, which the LRM orders freely against the batch (4.4.2.5). This test is
    // about the batch.
    let eo = carc_elab::ElabOptions {
        no_static_sva: true,
        ..carc_elab::ElabOptions::default()
    };
    let mut d = carc_elab::elaborate_with(&sd, &mut diag, eo);
    assert_eq!(diag.error_count(), 0, "{}", diag.take_output());
    carc_opt::optimize(&mut d, &carc_opt::Options::default());
    carc_ir::verify(&d).expect("verifies");
    d
}

/// Six assertions on `clk` (a generate loop, so they are one batch), three on `clk2`, a
/// `disable iff` that reads a value updated by a non-blocking assignment at the same edge (current
/// value, not the sample), failing ticks that print from several members in one time step, and a
/// `$finish` in the action of the second member at the last tick: the members after it must not
/// print more than the interpreter does.
#[test]
fn assertions_of_one_clock_share_a_waiter_and_keep_their_order() {
    let d = elaborate_src(
        "batch",
        r#"
module top;
  logic clk = 0, clk2 = 0, rst = 0;
  logic [15:0] cnt = 0;
  logic [7:0] a = 0, b = 0;
  always #5 clk = ~clk;
  always #7 clk2 = ~clk2;
  always @(posedge clk) begin
    cnt <= cnt + 1;
    a <= cnt[7:0];
    b <= cnt[7:0] ^ 8'h0f;
    rst <= cnt > 3;          // updated by an NBA at the edge the assertions sample
    if (cnt == 30) $finish;
  end
  genvar g;
  for (g = 0; g < 6; g++) begin : u
    assert property (@(posedge clk) disable iff (!rst) (a % 6 == g) |-> (b[3:0] != 4'(g + 5)))
      else $display("%0t u[%0d] a=%0d b=%0d", $time, g, a, b);
  end
  // both fail at the tick that sees cnt 29 (30 after the NBA), where the first ends the run
  assert property (@(posedge clk) disable iff (!rst) 1'b1 |-> (cnt != 16'd29))
    else begin $display("%0t first fails at %0d", $time, cnt); $finish; end
  assert property (@(posedge clk) disable iff (!rst) 1'b1 |-> (cnt != 16'd29))
    else $display("%0t second fails at %0d", $time, cnt);
  for (g = 0; g < 3; g++) begin : v
    assert property (@(posedge clk2) (cnt[2:0] != 3'(g)))
      else $display("%0t v[%0d] cnt=%0d", $time, g, cnt);
  end
endmodule
"#,
    );
    let want = interp(&d);
    let got = run_generated(&d, "assertbatch");
    assert_eq!(want, got, "native differs from the interpreter");
    assert!(got.1.contains("u[5] a=6 b=9"), "{}", got.1);
    // two reports of one tick: the later-created assertion reports first (the kernel's order)
    assert!(
        got.1.contains("second fails at 30\n295 first fails at 30"),
        "{}",
        got.1
    );
    assert!(
        last_source().contains("batch_join("),
        "the assertions keep a waiter each"
    );
}
