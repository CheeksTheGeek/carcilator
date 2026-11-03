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

/// Like [`native`] through the hierarchy emitter, whose start-up spawns the `initial` blocks
/// after the first settle.
fn native_hier(name: &str, src: &str) -> (i32, String) {
    let d = elaborate_src(name, src);
    run_generated_hier(&d, name)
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

/// BlackParrot's start-up path: the hierarchy emitter spawns the `initial` blocks after its first
/// settle, so the edge must still wait for them. A net with a lone edge term (here `w` has two,
/// `posedge` and `negedge`, as in `bsg_nonsynth_reset_gen`) gets no edge at time 0: Verilator
/// inlines it into the trigger.
#[test]
fn settle_edge_waits_for_initial_blocks_spawned_after_the_first_settle() {
    let src = r#"module gen(input bit [0:0] clk, output bit w);
  bit [1:0] ctr;
  wire p1 = (ctr == 2'd0);
  wire p2 = (ctr == 2'd3);
  assign w = p1 ^ p2;
  always @(negedge clk) ctr <= ctr + 1;
  always @(posedge w) $display("pos w at ", $stime);
  always @(negedge w) $display("neg w at ", $stime);
endmodule
module top;
  bit clk;
  bit w;
  always #5 clk = ~clk;
  gen g(.clk(clk), .w(w));
  initial $display("init");
  initial begin #30 $finish; end
endmodule
"#;
    // Verilator 5.053: "init", the time-0 edge, then the counter's.
    let want = [
        "init",
        "pos w at          0",
        "neg w at         10",
        "- c4.sv:16: Verilog $finish",
        "pos w at         30",
    ];
    for (rc, out) in [
        native_hier("settle_edge_hier", src),
        native("settle_edge_flat", src),
    ] {
        assert_eq!(rc, 0, "{out}");
        let lines: Vec<&str> = out.lines().collect();
        assert_eq!(lines[..3], want[..3], "{out}");
    }
}

/// A lone `@(posedge w)` samples the settled value (Verilator inlines the net into the trigger):
/// no edge at time 0.
#[test]
fn lone_edge_term_gets_no_time0_edge() {
    let (rc, out) = native(
        "settle_edge_lone",
        r#"module top;
  bit [1:0] ctr;
  wire p1 = (ctr == 2'd0);
  wire p2 = (ctr == 2'd3);
  wire w = p1 ^ p2;
  always @(posedge w) $display("pos w at %0t", $time);
  initial begin #1 ctr = 1; #1 ctr = 0; #1 $finish; end
endmodule
"#,
    );
    // Verilator 5.053: only the edge at 2.
    assert_eq!(rc, 0, "{out}");
    assert_eq!(out.lines().next(), Some("pos w at 2"), "{out}");
}
