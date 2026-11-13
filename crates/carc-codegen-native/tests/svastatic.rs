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
    let unsafe_d = elaborate_env(name, src, &["CARC_SVA_UNSAFE_NO_CHECK"]);
    let (ui, un) = (interp_x(&unsafe_d), run_generated(&unsafe_d, name));
    assert!(
        reports(&ui) != golden || reports(&un) != golden,
        "{name}: skipping the whole-design check still gives the golden, the reducer proves nothing\n{}",
        ui.1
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
    assert!(reports(&want).iter().any(|l| l.contains("G d=")), "{}", want.1);
    assert_eq!(want, got, "native differs from the interpreter");
}
