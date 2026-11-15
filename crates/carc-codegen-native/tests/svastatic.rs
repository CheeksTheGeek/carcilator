// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Single-clock concurrent assertions are static clocked units (lane v9-svast, docs/spikes/v9-svast.md).
//! The LRM lowering (IEEE 1800-2023 16.14.1) kept every assertion as a Reactive event-kernel process
//! plus a Preponed shadow process per sampled variable: two `Timed` units per assertion, woken at
//! every clock edge (`v9b_sva_xcheck.sv`: 400 X checkers, 31 G instructions). Now the attempts advance
//! in the clocked group of the assertion's clock with the pre-edge values, and only a failing tick
//! wakes the Reactive reporting process that runs the action block. `CARC_NO_SVA_STATIC=1` restores
//! the event-kernel lowering; the output of both is identical in both engines.
mod common;
use common::*;
use std::path::PathBuf;
use std::sync::Mutex;

static ENV: Mutex<()> = Mutex::new(());

fn interp_x(d: &carc_ir::Design) -> (i32, String) {
    use carc_interp::{ExitStatus, Interp, RtOptions, XInitial};
    use carcilator_rt::context::Context;
    let opts = RtOptions {
        x_initial: XInitial::X,
        wake_verilator_order: true,
        max_activations: 200_000,
        ..RtOptions::default()
    };
    let mut i = Interp::new(d, opts, Context::for_test());
    let code = match i.run() {
        ExitStatus::Finish | ExitStatus::Quiescent => 0,
        _ => 1,
    };
    (code, String::from_utf8_lossy(i.ctx.captured()).into_owned())
}

fn sorted_lines(s: &str) -> String {
    let mut v: Vec<&str> = s.lines().collect();
    v.sort();
    v.join("\n")
}

fn elaborate_src(name: &str, src: &str, off: bool) -> carc_ir::Design {
    elaborate_env(name, src, if off { &["CARC_NO_SVA_STATIC"] } else { &[] })
}

/// Elaborate with the given environment switches set while the assertions are lowered.
fn elaborate_env(name: &str, src: &str, switches: &[&str]) -> carc_ir::Design {
    let dir = std::env::var_os("TMPDIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("carc-cn-svastatic");
    let _ = name;
    // Every test writes the same `top.sv` and toggles process-wide switches: one elaboration at a
    // time (a distinct lock from `ENV`, which tests hold across their whole body).
    static ELAB: Mutex<()> = Mutex::new(());
    let _elab = ELAB.lock().unwrap_or_else(|e| e.into_inner());
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("top.sv");
    std::fs::write(&path, src).unwrap();
    let opts = carc_options::options::Options::parse(&[
        "--binary".to_string(),
        "-Wno-fatal".to_string(),
        "--timing".to_string(),
        path.display().to_string(),
    ])
    .expect("options");
    let mut diag = carc_util::Diag::new_buffered();
    let sd = carc_front::compile(&opts, &mut diag).expect("slang design");
    assert_eq!(diag.error_count(), 0, "{}", diag.take_output());
    // The switches are read while the assertions are lowered.
    unsafe {
        for k in switches {
            std::env::set_var(k, "1");
        }
    }
    // The LRM default: four-state, initial X, assertions of 16.14.1 (the library default is Verilator's).
    let eo = carc_elab::ElabOptions {
        four_state: true,
        no_stop_fail: true,
        cover_actions: true,
        ..carc_elab::ElabOptions::default()
    };
    let mut d = carc_elab::elaborate_with(&sd, &mut diag, eo);
    d.x_initial = true;
    unsafe {
        for k in switches {
            std::env::remove_var(k);
        }
    }
    assert_eq!(diag.error_count(), 0, "{}", diag.take_output());
    carc_opt::optimize(&mut d, &carc_opt::Options::default());
    carc_ir::verify(&d).expect("verifies");
    d
}

/// Every assertion shape the static lowering takes, plus the shapes that keep the event-kernel
/// lowering (a sampled-value function, `disable iff`, a pass action, a variable that a blocking
/// assignment writes). All failures are at distinct ticks, so the report order cannot differ.
const SRC: &str = r#"
module chk #(parameter W = 8, parameter K = 3) (input logic [W-1:0] d, input logic clk);
  X: assert property (@(posedge clk) (^d) !== 1'bx) else $display("%0t X in %m", $time);
  R: assert property (@(posedge clk) d != W'(K)) else $display("%0t chk K=%0d d=%0d", $time, K, d);
endmodule
module top;
  logic clk = 0; always #5 clk = ~clk;
  logic [7:0] cnt = 0; logic [7:0] a = 0;
  logic [7:0] blk = 0;
  logic bad = 0;
  always @(posedge clk) begin cnt <= cnt + 1; a <= cnt; end
  always @(posedge clk) blk = cnt;                       // a blocking write: assertions on blk keep the shadow
  wire [7:0] e = a ^ 8'(cnt == 8'd9);
  // takes the static lowering
  A1: assert property (@(posedge clk) a != 8'd4) else $display("%0t A1 a=%0d now=%0d", $time, a, cnt);
  A2: assert property (@(posedge clk) (a == 8'd6) |-> ##1 (a == 8'd9)) else $display("%0t A2", $time);
  A3: assert property (@(posedge clk) (a == 8'd10) |-> ##[1:3] (a == 8'd20)) else $display("%0t A3", $time);
  A4: assert property (@(posedge clk) a != 8'd12) else $display("%0t A4 a=%0d", $time, a);
  A5: assert property (@(posedge clk) (a == 8'd14) |=> a[0]) else $display("%0t A5", $time);
  A6: assert property (@(posedge clk) a == e) else $display("%0t A6 a=%0d e=%0d", $time, a, e);
  generate for (genvar g = 0; g < 6; g++) begin : u
    chk #(.W(8), .K(16 + 2 * g)) c (.d(a), .clk(clk));
  end endgenerate
  // sampled-value functions: their chains are static units too
  S1: assert property (@(posedge clk) $fell(a[3]) |-> a[1:0] == 2'd1) else $display("%0t S1 a=%0d", $time, a);
  S2: assert property (@(posedge clk) $past(a, 2) != 8'd20) else $display("%0t S2 a=%0d", $time, a);
  S3: assert property (@(posedge clk) $stable(a[7:5]) || a[4:0] == 5'd0) else $display("%0t S3 a=%0d", $time, a);
  // keeps the event-kernel lowering
  K1: assert property (@(posedge clk) $rose(a[3], @(negedge clk)) |-> a[2:0] == 3'd0) else $display("%0t K1", $time);
  K2: assert property (@(posedge clk) disable iff (cnt < 8'd3) a != 8'd30) else $display("%0t K2", $time);
  K3: assert property (@(posedge clk) a != 8'd40) $display("%0t K3 pass", $time); else $display("%0t K3 fail", $time);
  K4: assert property (@(posedge clk) blk != 8'd50) else $display("%0t K4 blk=%0d", $time, blk);
  // reads a continuous function of a blocking-written variable: the same race
  wire [7:0] bw = blk + 8'd1;
  K5: assert property (@(posedge clk) bw != 8'd60) else $display("%0t K5 bw=%0d", $time, bw);
  initial begin #700 $finish; end
endmodule
"#;

fn run(name: &str, off: bool) -> ((i32, String), (i32, String), usize, usize) {
    let d = elaborate_src(name, SRC, off);
    let want = interp_x(&d);
    let got = run_generated(&d, name);
    (want, got, last_static_units(), last_dynamic_units())
}

#[test]
fn static_assertions_report_like_the_event_kernel_lowering() {
    let _g = ENV.lock().unwrap_or_else(|e| e.into_inner());
    let (iw, nw, sw, dw) = run("svast_on", false);
    let (ioff, noff, soff, doff) = run("svast_off", true);
    // (The order of the Reactive reporting processes of different assertions in one time step is
    // open, 4.4.2.5: the interpreter wakes them in Verilator's order, the native code in the order of
    // the design; the reports are compared as a set.)
    assert_eq!(iw.0, nw.0);
    assert_eq!(
        sorted_lines(&iw.1),
        sorted_lines(&nw.1),
        "native differs from the interpreter\n{}",
        iw.1
    );
    assert_eq!(iw.0, ioff.0);
    assert_eq!(
        sorted_lines(&iw.1),
        sorted_lines(&ioff.1),
        "the interpreter differs with CARC_NO_SVA_STATIC\n{}",
        ioff.1
    );
    // The event-kernel lowering orders the reports of different assertions in one time step as the
    // kernel woke them (the LRM leaves the order of Reactive events open, 4.4.2.5); the reports
    // themselves are the same.
    let sorted = sorted_lines;
    assert_eq!(nw.0, noff.0);
    assert_eq!(
        sorted(&nw.1),
        sorted(&noff.1),
        "native reports differ with CARC_NO_SVA_STATIC"
    );
    for want in [
        "A1 a=5 now=6",
        "A2",
        "A3",
        "A4 a=13",
        "A6 a=9 e=9",
        "S1 a=17",
        "S2 a=23",
        "chk K=16 d=17",
        "chk K=26 d=27",
        "K2",
        "K3 fail",
        "K4 blk=51",
        "K5 bw=",
    ] {
        assert!(nw.1.contains(want), "missing {want:?} in\n{}", nw.1);
    }
    // 6 + 12 assertions are static units, each with one dormant Reactive reporting process: the
    // off run keeps a Reactive process and a Preponed shadow process per assertion (the K shapes
    // are the same in both runs).
    eprintln!("static {sw} dynamic {dw} | off: static {soff} dynamic {doff}");
    assert!(
        sw > soff,
        "the assertions did not move to the static schedule ({sw} vs {soff})"
    );
    assert!(
        dw < doff,
        "the event kernel keeps as many units ({dw} vs {doff})"
    );
}

/// The census reducer: sixteen four-state X checkers (the E203 `sirv_gnrl_xchecker` shape) are sixteen
/// static clocked units plus sixteen dormant Reactive reporting processes; the event-kernel lowering
/// has a Reactive process and a Preponed shadow process for each. Native equals the interpreter.
#[test]
fn x_checkers_leave_only_dormant_waiters() {
    let _g = ENV.lock().unwrap_or_else(|e| e.into_inner());
    const X: &str = r#"
module xchecker #(parameter DW = 8) (input logic [DW-1:0] i_dat, input logic clk);
  CHECK_THE_X_VALUE: assert property (@(posedge clk) ((^(i_dat)) !== 1'bx))
    else $display("%0t X detected in %m", $time);
endmodule
module top;
  logic clk = 0; always #1 clk = ~clk;
  logic [15:0] cnt = 0; always @(posedge clk) cnt <= cnt + 1;
  logic [7:0] d [16];
  generate for (genvar i = 0; i < 16; i++) begin : g
    assign d[i] = (i == 5 && cnt > 100 && cnt < 104) ? 8'bxxxx_0000 : cnt[7:0] ^ 8'(i);
    xchecker #(.DW(8)) u (.i_dat(d[i]), .clk(clk));
  end endgenerate
  initial begin #400 $finish; end
endmodule
"#;
    let mut out = Vec::new();
    for off in [false, true] {
        let d = elaborate_src("xchk", X, off);
        let want = interp_x(&d);
        let got = run_generated(&d, "xchk");
        assert_eq!(want, got, "native differs from the interpreter (off={off})");
        out.push((got, last_static_units(), last_dynamic_units()));
    }
    let ((on, _, dyn_on), (off, _, dyn_off)) = (&out[0], &out[1]);
    assert_eq!(
        on.1.matches("X detected in top.g[5].u.CHECK_THE_X_VALUE")
            .count(),
        3,
        "{}",
        on.1
    );
    assert_eq!(
        on.1.lines().filter(|l| l.contains("X detected")).count(),
        off.1.lines().filter(|l| l.contains("X detected")).count()
    );
    eprintln!("dynamic units: static {dyn_on}, event-kernel {dyn_off}");
    assert!(*dyn_on <= 16 + 2, "{dyn_on} dynamic units");
    assert!(
        *dyn_off >= 2 * 16,
        "{dyn_off} dynamic units with CARC_NO_SVA_STATIC"
    );
}

// ---------------------------------------------------------------------------------------------
// Soundness over the whole design (lane v9-svast2, docs/spikes/v9-svast2.md).
//
// A static assertion reads the variables of the property at the clock edge, which is the Preponed
// value (IEEE 1800-2023 16.5.1: the value at the start of the time step) only if no writer changes
// them earlier in the time step. The writer may be in another definition and reach the assertion
// through a port, so the check runs over the whole design after elaboration (`carc_analyze::
// svastatic`). Each reducer has a golden worked out from the LRM; the event-kernel lowering (the
// Preponed shadows, `CARC_NO_SVA_STATIC`) is the oracle; and the variant that skips the
// whole-design check (`CARC_SVA_UNSAFE_NO_CHECK`) must differ from the golden, which is what makes
// the reducer a test of the check and not of the lowering.
// ---------------------------------------------------------------------------------------------

/// The report lines of an output (the simulator's own `- ...` banner lines dropped).
fn reports(o: &(i32, String)) -> Vec<String> {
    o.1.lines()
        .filter(|l| !l.starts_with("- ") && !l.trim().is_empty())
        .map(str::to_string)
        .collect()
}

/// Run `src` three ways and compare with the LRM golden: the default (both engines), the
/// event-kernel lowering, and the unsafe variant (must be wrong).
fn soundness_case(name: &str, src: &str, golden: &[&str]) {
    soundness_case_with(name, src, golden, "CARC_SVA_UNSAFE_NO_CHECK");
}

/// As `soundness_case`; `unsafe_switch` restores the approximation (or the whole-design check
/// altogether) the reducer is about, and the run with it must differ from the golden.
fn soundness_case_with(name: &str, src: &str, golden: &[&str], unsafe_switch: &str) {
    let _g = ENV.lock().unwrap_or_else(|e| e.into_inner());
    let golden: Vec<String> = golden.iter().map(|s| s.to_string()).collect();
    let d = elaborate_env(name, src, &[]);
    let want = interp_x(&d);
    let got = run_generated(&d, name);
    assert_eq!(want, got, "{name}: native differs from the interpreter");
    assert_eq!(
        reports(&want),
        golden,
        "{name}: default lowering vs the LRM golden"
    );
    let off = elaborate_env(name, src, &["CARC_NO_SVA_STATIC"]);
    assert_eq!(
        reports(&interp_x(&off)),
        golden,
        "{name}: the Preponed-shadow lowering is not the golden (the golden is wrong)"
    );
    let offn = run_generated(&off, name);
    assert_eq!(
        reports(&offn),
        golden,
        "{name}: the native Preponed-shadow lowering is not the golden"
    );
    let unsafe_d = elaborate_env(name, src, &[unsafe_switch]);
    let (ui, un) = (interp_x(&unsafe_d), run_generated(&unsafe_d, name));
    assert!(
        reports(&ui) != golden || reports(&un) != golden,
        "{name}: {unsafe_switch} still gives the golden, the reducer proves nothing\n{}",
        ui.1
    );
}

/// The assertion stays a static unit (more static units than with `CARC_NO_SVA_STATIC`), and
/// every engine reports the golden.
fn stays_static_case(name: &str, src: &str, golden: &[&str]) {
    let _g = ENV.lock().unwrap_or_else(|e| e.into_inner());
    let golden: Vec<String> = golden.iter().map(|s| s.to_string()).collect();
    let mut counts = Vec::new();
    for off in [false, true] {
        let d = elaborate_src(name, src, off);
        let want = interp_x(&d);
        let got = run_generated(&d, name);
        assert_eq!(
            want, got,
            "{name}: native differs from the interpreter (off={off})"
        );
        assert_eq!(reports(&want), golden, "{name}: golden (off={off})");
        counts.push((last_static_units(), last_dynamic_units()));
    }
    assert!(
        counts[0].0 > counts[1].0 && counts[0].1 < counts[1].1,
        "{name}: the assertion did not stay static: static/dynamic {:?} vs {:?} with the event-kernel lowering",
        counts[0],
        counts[1]
    );
}

/// A blocking write of another definition reaches the assertion through a port. `q` is 0 at the
/// first edge (time 5), k at the edge after edge k; the Preponed `d` at edge k is k - 1, so `d != 5`
/// fails at edge 6 (time 55). The action block reports the Reactive-region value, 6.
#[test]
fn cross_module_blocking_write_keeps_the_preponed_value() {
    soundness_case(
        "svsound_xmod",
        r#"
module drv(input logic clk, output logic [7:0] q);
  initial q = 0;
  always @(posedge clk) q = q + 8'd1;
endmodule
module chk(input logic clk, input logic [7:0] d);
  A: assert property (@(posedge clk) d != 8'd5) else $display("%0t A d=%0d", $time, d);
endmodule
module t;
  logic clk = 0; always #5 clk = ~clk;
  logic [7:0] w;
  drv u (.clk(clk), .q(w));
  chk c (.clk(clk), .d(w));
  initial #100 $finish;
endmodule
"#,
        &["55 A d=6"],
    );
}

/// Combinational logic of a third definition between the blocking write (in `t`) and the
/// assertion: `y = cnt + 1`, the Preponed `y` at edge k is k, `y != 6` fails at edge 6.
#[test]
fn comb_logic_through_a_port_keeps_the_preponed_value() {
    soundness_case(
        "svsound_comb",
        r#"
module inc(input logic [7:0] a, output logic [7:0] y);
  assign y = a + 8'd1;
endmodule
module chk(input logic clk, input logic [7:0] d);
  B: assert property (@(posedge clk) d != 8'd6) else $display("%0t B d=%0d", $time, d);
endmodule
module t;
  logic clk = 0; always #5 clk = ~clk;
  logic [7:0] cnt = 0; logic [7:0] y;
  always @(posedge clk) cnt = cnt + 8'd1;
  inc u (.a(cnt), .y(y));
  chk c (.clk(clk), .d(y));
  initial #100 $finish;
endmodule
"#,
        &["55 B d=7"],
    );
}

/// A `force` executed at the edge (time 35) makes `dd` 99 at once; the Preponed `dd` at that edge
/// is still 2, so the failure is at the next edge (45), where `release` and the non-blocking
/// assignment of `cnt` give the Reactive-region value 4.
#[test]
fn force_at_the_edge_keeps_the_preponed_value() {
    soundness_case(
        "svsound_force",
        r#"
module chk(input logic clk, input logic [7:0] d);
  C: assert property (@(posedge clk) d != 8'd99) else $display("%0t C d=%0d", $time, d);
endmodule
module t;
  logic clk = 0; always #5 clk = ~clk;
  logic [7:0] cnt = 0; logic [7:0] dd = 0;
  always @(posedge clk) begin cnt <= cnt + 8'd1; dd <= cnt; end
  always @(posedge clk) if (cnt == 8'd3) force dd = 8'd99; else if (cnt == 8'd4) release dd;
  chk c (.clk(clk), .d(dd));
  initial #100 $finish;
endmodule
"#,
        &["45 C d=4"],
    );
}

/// The race the LRM defines itself: the clock and the data change by blocking assignments of one
/// `initial` at one time (both orders). The sampled value at the edge of time 5 is the Preponed
/// 0 whichever statement comes first, so the first edge passes; the edge at 15 samples 1.
#[test]
fn clock_and_data_written_in_one_initial_sample_the_old_data() {
    for (name, order) in [
        ("svsound_race_dc", "d = 1; clk = 1;"),
        ("svsound_race_cd", "clk = 1; d = 1;"),
    ] {
        let src = format!(
            r#"
module chk(input logic clk, input logic d);
  D: assert property (@(posedge clk) d == 1'b0) else $display("%0t D d=%0b", $time, d);
endmodule
module t;
  logic clk = 0; logic d = 0;
  chk c (.clk(clk), .d(d));
  initial begin #5 {order} #5 clk = 0; #5 clk = 1; #5 clk = 0; end
  initial #50 $finish;
endmodule
"#
        );
        soundness_case_race(name, &src, &["15 D d=1"]);
    }
}

/// As `soundness_case` without the event-kernel run: with the clock and the data in one definition
/// each (`chk` reads `d` through a port), the shadow lowering is not the oracle for the race.
fn soundness_case_race(name: &str, src: &str, golden: &[&str]) {
    let _g = ENV.lock().unwrap_or_else(|e| e.into_inner());
    let golden: Vec<String> = golden.iter().map(|s| s.to_string()).collect();
    let d = elaborate_env(name, src, &[]);
    let want = interp_x(&d);
    let got = run_generated(&d, name);
    assert_eq!(want, got, "{name}: native differs from the interpreter");
    assert_eq!(
        reports(&want),
        golden,
        "{name}: default lowering vs the LRM golden"
    );
    let unsafe_d = elaborate_env(name, src, &["CARC_SVA_UNSAFE_NO_CHECK"]);
    let ui = interp_x(&unsafe_d);
    assert!(
        reports(&ui) != golden,
        "{name}: the unsafe variant gives the golden\n{}",
        ui.1
    );
}

/// A divided clock: `div` toggles by non-blocking assignment at every `clk` edge, so its edge is in
/// the second round of the time step, after the commit of `q`. The assertion on `div` samples the
/// Preponed `q`: at the `div` edges of times 5, 25, 45, 65 the start-of-step `q` is 0, 2, 4, 6, so
/// `q != 4` fails at 45 (the action block reports the Reactive-region value, 5). A live read at the
/// second round would see 1, 3, 5, 7 and never fail.
#[test]
fn derived_clock_samples_the_start_of_step_values() {
    soundness_case(
        "svsound_div",
        r#"
module chk(input logic clk, input logic [7:0] d);
  E: assert property (@(posedge clk) d != 8'd4) else $display("%0t E d=%0d", $time, d);
endmodule
module t;
  logic clk = 0; always #5 clk = ~clk;
  logic [7:0] q = 0; logic div = 0;
  always @(posedge clk) begin q <= q + 8'd1; div <= ~div; end
  chk c (.clk(div), .d(q));
  initial #100 $finish;
endmodule
"#,
        &["45 E d=5"],
    );
}

/// A clock gate (`if (!clk) en = x; gclk = clk & en`, the shape of the E203 clock gates) keeps its
/// edges with the edge of `clk`: an assertion on the gated clock reading flops of the ungated domain
/// stays a static unit, and reports as the Preponed-shadow lowering does.
#[test]
fn latch_clock_gate_keeps_the_assertion_static() {
    let _g = ENV.lock().unwrap_or_else(|e| e.into_inner());
    const SRC: &str = r#"
module icg(input logic clk_in, input logic clock_en, output logic clk_out);
  logic enb;
  always @(*) if (!clk_in) enb = clock_en;
  assign clk_out = enb & clk_in;
endmodule
module chk(input logic clk, input logic [7:0] d);
  G: assert property (@(posedge clk) d != 8'd7) else $display("%0t G d=%0d", $time, d);
endmodule
module t;
  logic clk = 0; always #5 clk = ~clk;
  logic [7:0] q = 0; logic en = 0;
  always @(posedge clk) begin q <= q + 8'd1; en <= (q != 8'd30); end
  logic gclk;
  icg u (.clk_in(clk), .clock_en(en), .clk_out(gclk));
  chk c (.clk(gclk), .d(q));
  initial #200 $finish;
endmodule
"#;
    let mut res = Vec::new();
    for off in [false, true] {
        let d = elaborate_src("svsound_icg", SRC, off);
        let want = interp_x(&d);
        let got = run_generated(&d, "svsound_icg");
        assert_eq!(want, got, "native differs from the interpreter (off={off})");
        res.push((want, last_static_units(), last_dynamic_units()));
    }
    let (on, off) = (&res[0], &res[1]);
    assert_eq!(reports(&on.0), reports(&off.0));
    assert!(
        reports(&on.0).iter().any(|l| l.contains("G d=")),
        "{}",
        on.0.1
    );
    assert!(
        on.1 > off.1,
        "the gated assertion did not stay static ({} vs {})",
        on.1,
        off.1
    );
}

/// Pass actions and `cover` directives are static units too (lane v9-svast2 part 3): the clocked
/// unit hands the outcome of a tick to the Reactive reporting process, which runs the pass and fail
/// actions per attempt exactly as the event-kernel lowering does.
#[test]
fn pass_actions_and_covers_report_like_the_event_kernel_lowering() {
    let _g = ENV.lock().unwrap_or_else(|e| e.into_inner());
    const SRC: &str = r#"
module top;
  logic clk = 0; always #5 clk = ~clk;
  logic [7:0] cnt = 0; logic [7:0] a = 0;
  always @(posedge clk) begin cnt <= cnt + 1; a <= cnt; end
  P1: assert property (@(posedge clk) a != 8'd4) $display("%0t P1 pass a=%0d", $time, a); else $display("%0t P1 fail a=%0d", $time, a);
  P2: assert property (@(posedge clk) a < 8'd9) $display("%0t P2 pass a=%0d", $time, a);
  P3: assert property (@(posedge clk) (a == 8'd6) |-> ##1 (a == 8'd7)) $display("%0t P3 pass", $time); else $display("%0t P3 fail", $time);
  P4: assert property (@(posedge clk) (a == 8'd8) |-> ##1 (a == 8'd5)) $display("%0t P4 pass", $time); else $display("%0t P4 fail", $time);
  C1: cover property (@(posedge clk) a == 8'd9) $display("%0t C1 a=%0d", $time, a);
  C2: cover property (@(posedge clk) (a == 8'd10) ##2 (a == 8'd12)) $display("%0t C2", $time);
  C3: cover sequence (@(posedge clk) a[1:0] == 2'd3 ##1 a[1:0] == 2'd0) $display("%0t C3 a=%0d", $time, a);
  C4: cover property (@(posedge clk) a[0] ##1 a[0]) $display("%0t C4 never", $time);
  initial #200 $finish;
endmodule
"#;
    let sorted = |s: &str| {
        let mut v: Vec<&str> = s.lines().filter(|l| !l.starts_with("- ")).collect();
        v.sort();
        v.join("\n")
    };
    let mut res = Vec::new();
    for off in [false, true] {
        let d = elaborate_src("svpass", SRC, off);
        let want = interp_x(&d);
        let got = run_generated(&d, "svpass");
        if !off {
            assert_eq!(want.0, got.0);
            assert_eq!(
                sorted(&want.1),
                sorted(&got.1),
                "native differs from the interpreter\n{}",
                want.1
            );
        }
        res.push((want, last_static_units(), last_dynamic_units()));
    }
    let (on, off) = (&res[0], &res[1]);
    assert_eq!(
        sorted(&on.0.1),
        sorted(&off.0.1),
        "the static lowering reports differently from the event-kernel lowering"
    );
    for want in [
        "P1 pass a=3",
        "P1 fail a=5",
        "P2 pass a=8",
        "P3 pass",
        "P4 fail",
        "C1 a=10",
        "C2",
        "C3 a=5",
    ] {
        assert!(on.0.1.contains(want), "missing {want:?} in\n{}", on.0.1);
    }
    assert!(!on.0.1.contains("C4 never"));
    eprintln!(
        "static {} dynamic {} | off: static {} dynamic {}",
        on.1, on.2, off.1, off.2
    );
    assert!(
        on.2 < off.2,
        "{} dynamic units, {} with the event-kernel lowering",
        on.2,
        off.2
    );
}

/// IEEE 1800-2023 16.14.1: a vacuous success runs the pass action (default `$assertcontrol`). An
/// implication whose antecedent is a sequence with a delay (`c ##1 a |-> b`, `c ##[1:2] a |-> b`)
/// has no single-tick vacuity value, so every tick without a failure runs the pass action. The
/// static lowering woke its reporting process only for a failure or a match and ran no pass action
/// on those ticks (v9-vacfix).
#[test]
fn sequence_antecedent_implications_run_the_pass_action_on_vacuous_successes() {
    let _g = ENV.lock().unwrap_or_else(|e| e.into_inner());
    const SRC: &str = r#"
module top;
  logic clk = 0; always #5 clk = ~clk;
  int cyc = 0; logic a = 0, b = 0, c = 0;
  int p1, f1, p2, f2, p3, f3, p4, f4;
  always @(posedge clk) begin
    cyc <= cyc + 1;
    a <= (cyc % 3) == 0; b <= (cyc % 3) == 2; c <= (cyc % 4) == 1;
  end
  A1: assert property (@(posedge clk) c ##1 a |-> b) p1++; else f1++;
  A2: assert property (@(posedge clk) c ##[1:2] a |-> b) p2++; else f2++;
  A3: assert property (@(posedge clk) c ##1 a |=> b) p3++; else f3++;
  A4: assert property (@(posedge clk) c ##1 a |-> b) $display("%0t A4 pass", $time); else $display("%0t A4 fail", $time);
  always @(negedge clk) if (cyc == 12) begin
    $display("cnt p1=%0d f1=%0d p2=%0d f2=%0d p3=%0d f3=%0d", p1, f1, p2, f2, p3, f3);
    $finish;
  end
endmodule
"#;
    let sorted = |s: &str| {
        let mut v: Vec<&str> = s.lines().filter(|l| !l.starts_with("- ")).collect();
        v.sort();
        v.join("\n")
    };
    let mut outs = Vec::new();
    for off in [false, true] {
        let d = elaborate_src("svvacseq", SRC, off);
        let want = interp_x(&d);
        let got = run_generated(&d, "svvacseq");
        assert_eq!(want.0, got.0);
        assert_eq!(
            sorted(&want.1),
            sorted(&got.1),
            "native differs from the interpreter (event-kernel lowering: {off})\n{}",
            want.1
        );
        outs.push(want.1);
    }
    assert_eq!(
        sorted(&outs[0]),
        sorted(&outs[1]),
        "the static lowering reports differently from the event-kernel lowering"
    );
    // every tick is a pass or a fail (the attempts that have not started pass vacuously)
    let line = outs[0]
        .lines()
        .find(|l| l.starts_with("cnt "))
        .expect("counts");
    let n = |k: &str| -> u32 {
        let i = line.find(k).unwrap() + k.len();
        line[i..].split(' ').next().unwrap().parse().unwrap()
    };
    for (p, f) in [("p1=", "f1="), ("p2=", "f2="), ("p3=", "f3=")] {
        assert!(n(p) > 0, "no pass action ran: {line}");
        assert_eq!(n(p) + n(f), 12, "a tick ran neither action: {line}");
    }
    let a4 = outs[0].lines().filter(|l| l.contains("A4 pass")).count();
    assert!(a4 > 0, "A4 never passed\n{}", outs[0]);
}

/// The event-kernel lowering (`CARC_NO_SVA_STATIC`) of an assertion on a latch-gated clock: the
/// native code must report what the interpreter does (v9-svast2 found it silent).
#[test]
fn old_lowering_on_a_latch_gated_clock_native_equals_interpreter() {
    let _g = ENV.lock().unwrap_or_else(|e| e.into_inner());
    const SRC: &str = r#"
module icg(input logic clk_in, input logic clock_en, output logic clk_out);
  logic enb;
  always @(*) if (!clk_in) enb = clock_en;
  assign clk_out = enb & clk_in;
endmodule
module chk(input logic clk, input logic [7:0] d);
  G: assert property (@(posedge clk) d != 8'd7) else $display("%0t G d=%0d", $time, d);
endmodule
module t;
  logic clk = 0; always #5 clk = ~clk;
  logic [7:0] q = 0; logic en = 0;
  always @(posedge clk) begin q <= q + 8'd1; en <= (q != 8'd30); end
  logic gclk;
  icg u (.clk_in(clk), .clock_en(en), .clk_out(gclk));
  chk c (.clk(gclk), .d(q));
  initial #200 $finish;
endmodule
"#;
    let d = elaborate_src("svlatch_old", SRC, true);
    let want = interp_x(&d);
    let got = run_generated(&d, "svlatch_old");
    assert!(
        reports(&want).iter().any(|l| l.contains("G d=")),
        "{}",
        want.1
    );
    assert_eq!(want, got, "native differs from the interpreter");
}

// ---------------------------------------------------------------------------------------------
// v9-svast3: the three stated approximations of the rule of v9-svast2 made exact.
// ---------------------------------------------------------------------------------------------

/// Approximation 1 (rank = longest derivation path): `d = xq ^ yq` is combinational logic of a flop
/// of the `clk` domain (`xq`, changes after round 1) and of a flop three rounds deep (`yq`, clocked
/// by `div2 = div / 2`, `div = clk / 2`); the longest path puts `d` after round 3, but `d` changes
/// as soon as `xq` does. The checker is clocked by `div` (round 2).
///
/// `div` rises at 5, 25, 45, 65, 85 (every second `clk` edge); the Preponed `xq` at those steps is
/// 0, 2, 4, 6, 8 and `yq` (incremented at the `div2` edges of 5, 45, 85, round 3) is 0, 1, 1, 2, 2:
/// `d` is 0, 3, 5, 4, 10, so `d != 3` fails at 25. The action block reports the Reactive-region
/// value, `xq = 3`, `yq = 1`: 2. A live read at round 2 sees `xq` already incremented (1, 3, 5, 7, 9
/// against 0, 2, 4, 6, 8) and `d` is 1, 2, 4, 5, 11: it never fails.
#[test]
fn the_earliest_change_not_the_longest_path_decides_the_data() {
    soundness_case_with(
        "svsound_lo",
        r#"
module chk(input logic clk, input logic [7:0] d);
  A: assert property (@(posedge clk) d != 8'd3) else $display("%0t A d=%0d", $time, d);
endmodule
module t;
  logic clk = 0; always #5 clk = ~clk;
  logic [7:0] xq = 0; logic [7:0] yq = 0; logic div = 0; logic div2 = 0;
  always @(posedge clk) begin xq <= xq + 8'd1; div <= ~div; end
  always @(posedge div) div2 <= ~div2;
  always @(posedge div2) yq <= yq + 8'd1;
  wire [7:0] d = xq ^ yq;
  chk c (.clk(div), .d(d));
  initial #100 $finish;
endmodule
"#,
        &["25 A d=2"],
        "CARC_SVA_UNSAFE_OLD_RANK",
    );
}

/// Approximation 1 (two clocks of the same estimate fire in the same round): `x = clk ^ div ^ div2`
/// changes in three rounds of one time step, so its edge can fire twice in a step, the second time
/// after the commit of the flop `z` that the first edge wrote. At 5: `x` rises (round 1), falls
/// (round 2: `div` rose), rises again (round 3: `div2` rose); `z` is 0 for the Preponed value at
/// both ticks, and `z != 1` holds at every tick of the run (z goes 0, 2, 3, 4, ...). A live read at
/// the second tick of 5 sees 1 and fails.
#[test]
fn a_clock_that_changes_three_times_in_a_step_samples_the_start_of_step_value_at_every_edge() {
    soundness_case_with(
        "svsound_twice",
        r#"
module chk(input logic clk, input logic [7:0] d);
  B: assert property (@(posedge clk) d != 8'd1) else $display("%0t B d=%0d", $time, d);
endmodule
module t;
  logic clk = 0; always #5 clk = ~clk;
  logic div = 0; logic div2 = 0;
  always @(posedge clk) div <= ~div;
  always @(posedge div) div2 <= ~div2;
  wire x = clk ^ div ^ div2;
  logic [7:0] z = 0;
  always @(posedge x) z <= z + 8'd1;
  chk c (.clk(x), .d(z));
  initial #100 $finish;
endmodule
"#,
        &[],
        "CARC_SVA_UNSAFE_OLD_RANK",
    );
}

/// The exact proof that keeps real RTL static: a muxed clock (the E203 `hclk`) changes in rounds 0
/// and 1, its flops and a checker on it fire from one event, so the checker reads its own domain's
/// flop before the commit whichever round the event comes in.
#[test]
fn a_muxed_clock_checker_reading_its_own_domain_stays_static() {
    stays_static_case(
        "svsound_mux",
        r#"
module chk(input logic clk, input logic [7:0] d);
  M: assert property (@(posedge clk) d != 8'd4) else $display("%0t M d=%0d", $time, d);
endmodule
module t;
  logic clk = 0; always #5 clk = ~clk;
  logic div = 0; logic sel = 0;
  always @(posedge clk) div <= ~div;
  wire hclk = sel ? clk : div;
  logic [7:0] hq = 0;
  always @(posedge hclk) hq <= hq + 8'd1;
  chk c (.clk(hclk), .d(hq));
  initial #100 $finish;
endmodule
"#,
        &["85 M d=5"],
    );
}

/// Approximation 3 (a latch open while the clock is high is not modelled): the latch is open while
/// `clk` is high, so the enable (a flop of `clk`) passes through right after the clock edge and the
/// gate `enb & clk` rises late, in round 2, after `q` committed. `en` toggles every cycle: the gated
/// clock rises early (at 25, 65: `en` was 1) and late (at 5, 45, 85). The Preponed `q` at 5, 25, 45,
/// 65, 85 is 0, 2, 4, 6, 8, so `q != 4` fails at 45 (Reactive value 5); the late edge at 45 would
/// read 5 live.
#[test]
fn a_latch_open_while_the_clock_is_high_makes_a_glitching_gate() {
    soundness_case_with(
        "svsound_glitch",
        r#"
module icg(input logic clk_in, input logic clock_en, output logic clk_out);
  logic enb;
  always @(*) if (clk_in) enb = clock_en;
  assign clk_out = enb & clk_in;
endmodule
module chk(input logic clk, input logic [7:0] d);
  H: assert property (@(posedge clk) d != 8'd4) else $display("%0t H d=%0d", $time, d);
endmodule
module t;
  logic clk = 0; always #5 clk = ~clk;
  logic [7:0] q = 0; logic en = 0;
  always @(posedge clk) begin q <= q + 8'd1; en <= ~en; end
  logic gclk;
  icg u (.clk_in(clk), .clock_en(en), .clk_out(gclk));
  chk c (.clk(gclk), .d(q));
  initial #100 $finish;
endmodule
"#,
        &["45 H d=5"],
        "CARC_SVA_UNSAFE_OLD_LATCH",
    );
}

/// Approximation 2 (a clock edge at time 0 may sample settled values): `clk` is x until the
/// `initial` block sets it, so it rises (x to 1) at time 0 and again at 10. The Preponed value of
/// the net `y = q + 1` at time 0 is its initial value, x (16.5.1; the Preponed region precedes the
/// first evaluation of the continuous assignment), so `y !== 6` holds at 0; at 10 `y` is 6 and the
/// assertion fails. A live read at time 0 sees the settled 6 and reports at 0 too.
#[test]
fn a_clock_edge_at_time_zero_samples_the_initial_values() {
    soundness_case_with(
        "svsound_t0",
        r#"
module chk(input logic clk, input logic [7:0] d);
  T: assert property (@(posedge clk) d !== 8'd6) else $display("%0t T d=%0d", $time, d);
endmodule
module t;
  logic clk;
  logic [7:0] q = 8'd5;
  wire [7:0] y = q + 8'd1;
  chk c (.clk(clk), .d(y));
  initial begin clk = 1; #5 clk = 0; #5 clk = 1; #5 clk = 0; #5 $finish; end
endmodule
"#,
        &["10 T d=6"],
        "CARC_SVA_UNSAFE_OLD_T0",
    );
}

/// The exact proof for the same shape when the value cannot differ: `q` has no declared initial
/// value (x) and is written by a flop, so `y = q + 1` computes x from x, which is its initial value:
/// the first evaluation reads the Preponed value and the assertion stays static.
#[test]
fn a_clock_edge_at_time_zero_over_x_data_stays_static() {
    stays_static_case(
        "svsound_t0x",
        r#"
module chk(input logic clk, input logic [7:0] d);
  T: assert property (@(posedge clk) d !== 8'd6) else $display("%0t T d=%0d", $time, d);
endmodule
module t;
  logic clk;
  logic [7:0] q;
  always @(posedge clk) q <= 8'd5;
  wire [7:0] y = q + 8'd1;
  chk c (.clk(clk), .d(y));
  initial begin clk = 1; #5 clk = 0; #5 clk = 1; #5 clk = 0; #5 $finish; end
endmodule
"#,
        &["10 T d=6"],
    );
}

// ---------------------------------------------------------------------------------------------
// v9-svast3: `disable iff` under the static lowering (IEEE 1800-2023 16.12, 16.15).
//
// The condition reads current values, so it is looked at in the Reactive region (after the NBA
// region of the edge) and aborts the attempts whenever it holds, between ticks too. The clocked
// unit runs the engine without it; the Reactive reporting process clears the attempts and drops the
// report while the condition holds; a rise of the condition wakes it. The variant that reads the
// condition in the clocked unit (the pre-edge value, `CARC_SVA_UNSAFE_DIS_PRE`) is wrong exactly on
// the edges that assert or release the condition and between ticks.
// ---------------------------------------------------------------------------------------------

const DIS_SRC: &str = r#"
module chk(input logic clk, input logic rst1, input logic rst2, input logic rst3, input logic [7:0] d);
  A1: assert property (@(posedge clk) disable iff (rst1) d != 8'd2) else $display("%0t A1 d=%0d", $time, d);
  A2: assert property (@(posedge clk) disable iff (rst1) d != 8'd4) else $display("%0t A2 d=%0d", $time, d);
  A3: assert property (@(posedge clk) disable iff (rst1) d != 8'd3) else $display("%0t A3 d=%0d", $time, d);
  A4: assert property (@(posedge clk) disable iff (rst1) d != 8'd8) else $display("%0t A4 d=%0d", $time, d);
  B1: assert property (@(posedge clk) disable iff (rst1) (d == 8'd3) |-> ##1 (d == 8'd99)) else $display("%0t B1 d=%0d", $time, d);
  B2: assert property (@(posedge clk) disable iff (rst2) (d == 8'd2) |-> ##1 (d == 8'd99)) else $display("%0t B2 d=%0d", $time, d);
  B3: assert property (@(posedge clk) disable iff (rst2) (d == 8'd5) |-> ##1 (d == 8'd99)) else $display("%0t B3 d=%0d", $time, d);
  B4: assert property (@(posedge clk) disable iff (rst3) (d == 8'd7) |-> ##1 (d == 8'd99)) else $display("%0t B4 d=%0d", $time, d);
endmodule
module t;
  logic clk = 0; always #5 clk = ~clk;
  logic [7:0] cnt = 0; logic [7:0] d = 0;
  logic rst1 = 0; logic rst2 = 0; logic rst3 = 0;
  always @(posedge clk) begin cnt <= cnt + 8'd1; d <= cnt; rst1 <= (cnt == 8'd3 || cnt == 8'd4); end
  initial begin #42 rst2 = 1; #1 rst2 = 0; end
  initial begin #80 rst3 = 1; #8 rst3 = 0; end
  chk c (.clk(clk), .rst1(rst1), .rst2(rst2), .rst3(rst3), .d(d));
  initial #120 $finish;
endmodule
"#;

/// Edge k is at 5 + 10 (k - 1); `d` before it is k - 2, after it k - 1; `rst1` is high after edges 4
/// and 5 (it is set by the edges at which `cnt` was 3 or 4); `rst2` is a pulse from 42 to 43.
///
/// * A1 (`d != 2`): fails at edge 4 (35), where `rst1` rises: the condition holds in the Reactive
///   region of the edge, no failure is reported.
/// * A2 (`d != 4`): fails at edge 6 (55), where `rst1` falls: the condition does not hold any more
///   in the Reactive region, the failure is reported (the action block sees `d` = 5).
/// * A3 (`d != 3`): fails at edge 5 (45), with `rst1` high before and after: not reported.
/// * A4 (`d != 8`): fails at edge 10 (95), `rst1` low: reported.
/// * B1: the antecedent holds at edge 5 (45) while `rst1` is high after the edge: no attempt
///   starts; at edge 6 nothing fails.
/// * B2: the antecedent holds at edge 4 (35), an attempt starts; `rst2` pulses at 42 and aborts it,
///   so edge 5 does not fail it.
/// * B3: the antecedent holds at edge 7 (65); the pulse is long over, the attempt fails at edge 8
///   (75), the action block sees `d` = 7.
/// * B4: `rst3` holds from 80 to 88, across edge 9 (85), where the antecedent holds: no attempt
///   starts, and the condition falls before edge 10 (95), where it would have failed.
#[test]
fn disable_iff_assert_release_and_pulse_between_ticks() {
    soundness_case_with(
        "svdis",
        DIS_SRC,
        &["55 A2 d=5", "75 B3 d=7", "95 A4 d=9"],
        "CARC_SVA_UNSAFE_DIS_PRE",
    );
    stays_static_case(
        "svdis_static",
        DIS_SRC,
        &["55 A2 d=5", "75 B3 d=7", "95 A4 d=9"],
    );
}

/// A condition that rises and falls in one time step (round 0: `rstS`, set by a process woken by
/// edge 4 as the event arrives; round 1: `rstF`, a flop that edge sets) aborts the
/// attempt that was live at the edge in the Active region, before the Reactive region sees it low
/// again. The reporting process of a static assertion would not see the pulse, so the assertion
/// keeps the event-kernel lowering (the whole-design check refuses it): the reference here is that
/// lowering. The attempt started at edge 3 (25, `d == 1`) would fail at edge 4 (35) if it survived.
#[test]
fn a_disable_condition_that_pulses_within_a_step_keeps_the_event_kernel_lowering() {
    const SRC: &str = r#"
module chk(input logic clk, input logic rst, input logic [7:0] d);
  B: assert property (@(posedge clk) disable iff (rst) (d == 8'd1) |-> ##1 (d == 8'd99)) else $display("%0t B d=%0d", $time, d);
endmodule
module t;
  logic clk = 0; logic rstS = 0; logic rstF = 0;
  logic [7:0] cnt = 0; logic [7:0] d = 0;
  always #5 clk = ~clk;
  always @(posedge clk) begin if (cnt == 8'd3) rstS = 1; #1 rstS = 0; end
  always @(posedge clk) begin cnt <= cnt + 8'd1; d <= cnt; rstF <= (cnt == 8'd3); end
  wire rst = rstS & ~rstF;
  chk c (.clk(clk), .rst(rst), .d(d));
  initial #80 $finish;
endmodule
"#;
    let _g = ENV.lock().unwrap_or_else(|e| e.into_inner());
    let mut res = Vec::new();
    for sw in [
        &[][..],
        &["CARC_NO_SVA_STATIC"][..],
        &["CARC_SVA_UNSAFE_DIS_ROUNDS"][..],
    ] {
        let d = elaborate_env("svdis_pulse", SRC, sw);
        let want = interp_x(&d);
        let got = run_generated(&d, "svdis_pulse");
        assert_eq!(want, got, "native differs from the interpreter ({sw:?})");
        res.push((reports(&want), last_static_units()));
    }
    // default == reference, both without the failure the aborted attempt would report; the same
    // number of static units as the event-kernel lowering (the assertion was refused)
    assert_eq!(
        res[0].0, res[1].0,
        "default differs from the event-kernel lowering"
    );
    assert!(res[0].0.is_empty(), "{:?}", res[0].0);
    assert_eq!(res[0].1, res[1].1, "the assertion stayed static");
    assert_ne!(
        res[0].0, res[2].0,
        "without the rounds rule the pulse is still seen: the reducer proves nothing"
    );
}

// ---------------------------------------------------------------------------------------------
// v9-e203: `disable iff` on an assertion that keeps no attempt across ticks.
//
// A boolean property has nothing for the condition to abort between ticks: the reporting process
// reads the condition once, in the Reactive region at the end of the step, which is where the
// event-kernel lowering evaluates it too, so the round rule on the condition (it must change in
// one round of a step) is not needed. E203's `disable iff (~rst_n)` checkers read a reset that is
// part of a watchdog feedback loop (the cell the rule cannot bound), and end the simulation from
// the action. `CARC_NO_SVA_DIS_STATELESS=1` restores the v9-svast3 refusal.
// ---------------------------------------------------------------------------------------------

/// `rst` rises after edge 4 (both flops load 1) and the asynchronous reset of the same flops
/// clears it again in the same time step: a pulse in round 2/3, in a feedback loop (the watch of
/// the flops is the cell they write). `hold` is high after edges 5 and 6.
///
/// Edge k is at 5 + 10 (k - 1); `d` before it is k - 2, after it k - 1 (the action block sees the
/// value after the NBA region).
///
/// * A (`d != 2`, `disable iff (rst)`) fails at edge 4 (35), the edge at which `rst` pulses: the
///   condition is low again in the Reactive region, so the failure is reported (`d` = 3).
/// * H (`d != 3`, `disable iff (hold)`) fails at edge 5 (45), `hold` is high after the edge (it is
///   set by edge 5 itself): dropped. H2 (`d != 5`) fails at edge 7 (65): `hold` falls at that edge, so it is low in the Reactive region: reported.
/// * F (`d != 7`, `disable iff (rst)`, action ends the simulation) fails at edge 9 (85): reported,
///   then `$finish`.
const DIS_BOOL_SRC: &str = r#"
module t;
  logic clk = 0; always #5 clk = ~clk;
  logic [7:0] cnt = 0; logic [7:0] d = 0;
  logic a = 0, b = 0, hold = 0;
  wire rst = a & b;
  always @(posedge clk) begin cnt <= cnt + 8'd1; d <= cnt; hold <= (cnt == 8'd4 || cnt == 8'd5); end
  always @(posedge clk or posedge rst) if (rst) a <= 0; else a <= (cnt == 8'd3);
  always @(posedge clk or posedge rst) if (rst) b <= 0; else b <= (cnt == 8'd3);
  A: assert property (@(posedge clk) disable iff (rst) d != 8'd2) else $display("%0t A d=%0d", $time, d);
  H1: assert property (@(posedge clk) disable iff (hold) d != 8'd3) else $display("%0t H1 d=%0d", $time, d);
  H2: assert property (@(posedge clk) disable iff (hold) d != 8'd5) else $display("%0t H2 d=%0d", $time, d);
  F: assert property (@(posedge clk) disable iff (rst) d != 8'd7) else begin $display("%0t F d=%0d", $time, d); $finish; end
  initial #200 $finish;
endmodule
"#;

#[test]
fn a_stateless_disable_iff_assertion_stays_static_whatever_its_condition_does() {
    let _g = ENV.lock().unwrap_or_else(|e| e.into_inner());
    let golden: Vec<String> = ["35 A d=3", "65 H2 d=6", "85 F d=8"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    let mut counts = Vec::new();
    for sw in [
        &[][..],
        &["CARC_NO_SVA_STATIC"][..],
        &["CARC_NO_SVA_DIS_STATELESS"][..],
    ] {
        let d = elaborate_env("svdisbool", DIS_BOOL_SRC, sw);
        let want = interp_x(&d);
        let got = run_generated(&d, "svdisbool");
        assert_eq!(want, got, "native differs from the interpreter ({sw:?})");
        assert_eq!(reports(&want), golden, "golden ({sw:?})");
        counts.push((last_static_units(), last_dynamic_units()));
    }
    assert!(
        counts[0].0 > counts[1].0 && counts[0].1 < counts[1].1,
        "the assertions did not stay static: {:?} vs {:?} (event-kernel lowering)",
        counts[0],
        counts[1]
    );
    // the old rule keeps A (its condition sits in a feedback loop) and F (the action ends the
    // simulation) on the event kernel; the flop-driven `hold` assertions were static already
    assert!(
        counts[2].0 < counts[0].0 && counts[2].1 > counts[0].1,
        "CARC_NO_SVA_DIS_STATELESS must give back the event-kernel lowering of A and F: {:?} vs {:?}",
        counts[2],
        counts[0]
    );
}

// ---------------------------------------------------------------------------------------------
// Delayed non-blocking data (lane v9-e203d): `q <= #10 d` lands in the NBA region of its time step
// (the kernel's timed queue moves matured writes to the NBA queue after the Active items), at the
// end of round 1 at the earliest: it is no unstable cell and its `lo` is 1, not the cap. A group
// that fires in round 1 (clock written in the Active region only) reads the Preponed value; a group
// of a clock that toggles by non-blocking assignment fires in round 2 and sees the landing.
// ---------------------------------------------------------------------------------------------

const DLY_DATA_SRC: &str = r#"
module chk(input logic clk, input logic [7:0] d);
  E: assert property (@(posedge clk) d != 8'd4) else $display("%0t E d=%0d", $time, d);
endmodule
module t;
  logic clk = 0; always #5 clk = ~clk;
  logic [7:0] d = 0, q = 0;
  always @(posedge clk) d <= d + 8'd1;
  always @(posedge clk) q <= #10 d;
  chk c (.clk(clk), .d(q));
  initial #100 $finish;
endmodule
"#;

/// The data lands at the very time of the next clock edge (delay = period): the assertion samples
/// the value before the landing (`q` at edge k is k-2: edge k writes the value k, which lands at edge
/// k+1), so `q != 4` fails at the seventh edge (65) and the action block reports the value after the
/// landing (5). It stays a static unit.
#[test]
fn delayed_data_landing_at_the_clock_edge_stays_static() {
    let _g = ENV.lock().unwrap_or_else(|e| e.into_inner());
    let golden: Vec<String> = vec!["65 E d=5".to_string()];
    let mut counts = Vec::new();
    for sw in [
        &[][..],
        &["CARC_NO_SVA_STATIC"][..],
        &["CARC_NO_SVA_DLY_LO"][..],
    ] {
        let d = elaborate_env("svdlydata", DLY_DATA_SRC, sw);
        let want = interp_x(&d);
        let got = run_generated(&d, "svdlydata");
        assert_eq!(want, got, "native differs from the interpreter ({sw:?})");
        assert_eq!(reports(&want), golden, "golden ({sw:?})");
        counts.push((last_static_units(), last_dynamic_units()));
    }
    assert!(
        counts[0].0 > counts[1].0 && counts[0].1 < counts[1].1,
        "the assertion did not stay static: {:?} vs {:?} (event-kernel lowering)",
        counts[0],
        counts[1]
    );
    // red structurally: the old rule (delayed cells at the cap and unstable) refuses it
    assert!(
        counts[2].0 < counts[0].0 && counts[2].1 > counts[0].1,
        "CARC_NO_SVA_DLY_LO must give back the event-kernel lowering: {:?} vs {:?}",
        counts[2],
        counts[0]
    );
}

/// A divided clock (toggled by non-blocking assignment) fires the group in round 2 of the step in
/// which the delayed write lands (the landing is round 1 at the earliest, so `lo` is 1, not the cap
/// that would let the group read after it): the assertion is refused (event-kernel lowering) and
/// every engine reports what the Preponed value says. The Preponed `q` at the `div` edges (the clk
/// edges k = 0, 2, 4, 6, ... at 5, 25, 45, 65) is k-2 = 0, 0, 2, 4 so `q != 4` fails at 65 (the
/// action block reports the value after the landing, 5); a read after the landing (q = k-1 = 1, 3,
/// 5, 7) would never fail.
#[test]
fn delayed_data_with_a_derived_clock_reports_the_preponed_value() {
    let _g = ENV.lock().unwrap_or_else(|e| e.into_inner());
    let src = r#"
module chk(input logic clk, input logic [7:0] d);
  E: assert property (@(posedge clk) d != 8'd4) else $display("%0t E d=%0d", $time, d);
endmodule
module t;
  logic clk = 0; always #5 clk = ~clk;
  logic div = 0; logic [7:0] d = 0, q = 0;
  always @(posedge clk) begin div <= ~div; d <= d + 8'd1; end
  always @(posedge clk) q <= #10 d;
  chk c (.clk(div), .d(q));
  initial #130 $finish;
endmodule
"#;
    let mut counts = Vec::new();
    for sw in [&[][..], &["CARC_NO_SVA_STATIC"][..]] {
        let d = elaborate_env("svdlydiv", src, sw);
        let want = interp_x(&d);
        let got = run_generated(&d, "svdlydiv");
        assert_eq!(want, got, "native differs from the interpreter ({sw:?})");
        assert_eq!(reports(&want), ["65 E d=5"], "golden ({sw:?})");
        counts.push((last_static_units(), last_dynamic_units()));
    }
    // the round-2 reader is refused: the default keeps the event-kernel lowering (`lo` 1 < 2)
    assert_eq!(
        counts[0], counts[1],
        "the assertion of a derived clock must stay on the event kernel"
    );
}
