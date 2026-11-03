// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! An edge trigger samples its net's value before the time-0 settle (Verilator initialises the
//! `__Vtrigprevexpr` temporaries in the static initialisation, ahead of the settle region), so a
//! net that continuous logic drives away from its initial value is a posedge at time 0
//! (`bsg_nonsynth_reset_gen`'s `async_reset_o`: BlackParrot prints its reset banner "0->1").
//! A net that only a constant drives is folded into its initial value and gives no edge. The edge
//! fires after the `initial` blocks of time 0 ran (`_eval_initial`, `_eval_settle`, act region).
mod common;
use common::*;
use std::path::PathBuf;

fn elaborate_src(name: &str, src: &str) -> carc_ir::Design {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("settle_edge");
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

/// Native output; the expected text is what the reference Verilator prints (the unscheduled
/// event-mode interpreter `interp` wakes on transient values like the old kernel and is no
/// oracle for this case).
fn native(name: &str, src: &str) -> (i32, String) {
    let d = elaborate_src(name, src);
    run_generated(&d, name)
}

#[test]
fn net_moved_by_the_time0_settle_is_an_edge_but_a_constant_net_is_not() {
    let (rc, out) = native(
        "settle_edge",
        r#"module top;
  bit [1:0] ctr;
  wire p1 = (ctr == 2'd0);
  wire p2 = (ctr == 2'd3);
  wire w = p1 ^ p2;
  always @(posedge w) $display("pos w at %0t", $time);
  always @(negedge w) $display("neg w at %0t", $time);
  wire w2 = 1'b1;
  always @(posedge w2) $display("pos w2 at %0t", $time);
  initial $display("init");
  initial begin #1 ctr = 1; #1 ctr = 0; #1 $finish; end
endmodule
"#,
    );
    // Verilator 5.053: no "pos w2".
    assert_eq!(rc, 0, "{out}");
    assert_eq!(
        out.lines().take(4).collect::<Vec<_>>(),
        ["init", "pos w at 0", "neg w at 1", "pos w at 2"],
        "{out}"
    );
}

/// The same edge for a waiter that stays an event-driven thread (`$stime` keeps the block out of
/// the static part): the thread subscribes after the settle, with the value it moved to, and is
/// told the move once the `initial` blocks have run.
#[test]
fn net_moved_by_the_time0_settle_wakes_a_dynamic_waiter() {
    let (rc, out) = native(
        "settle_edge_dyn",
        r#"module top;
  bit [1:0] ctr;
  wire p1 = (ctr == 2'd0);
  wire p2 = (ctr == 2'd3);
  wire w = p1 ^ p2;
  always @(posedge w) $display("pos w at ", $stime);
  always @(negedge w) $display("neg w at %0t", $time);
  initial $display("init");
  initial begin #1 ctr = 1; #1 ctr = 0; #1 $finish; end
endmodule
"#,
    );
    // Verilator 5.053: "init", then the time-0 edge.
    assert_eq!(rc, 0, "{out}");
    assert_eq!(
        out.lines().take(4).collect::<Vec<_>>(),
        [
            "init",
            "pos w at          0",
            "neg w at 1",
            "pos w at          2"
        ],
        "{out}"
    );
}
