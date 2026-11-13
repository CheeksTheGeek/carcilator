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

fn elaborate_src(name: &str, src: &str, off: bool) -> carc_ir::Design {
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
    // The switch is read while the assertions are lowered.
    unsafe {
        if off {
            std::env::set_var("CARC_NO_SVA_STATIC", "1");
        } else {
            std::env::remove_var("CARC_NO_SVA_STATIC");
        }
    }
    // The LRM default: four-state, initial X, assertions of 16.14.1 (the library default is Verilator's).
    let eo = carc_elab::ElabOptions {
        four_state: true,
        no_stop_fail: true,
        ..carc_elab::ElabOptions::default()
    };
    let mut d = carc_elab::elaborate_with(&sd, &mut diag, eo);
    d.x_initial = true;
    unsafe { std::env::remove_var("CARC_NO_SVA_STATIC") };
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
    assert_eq!(iw, nw, "native differs from the interpreter\n{}", iw.1);
    assert_eq!(
        iw, ioff,
        "the interpreter differs with CARC_NO_SVA_STATIC\n{}",
        ioff.1
    );
    // The event-kernel lowering orders the reports of different assertions in one time step as the
    // kernel woke them (the LRM leaves the order of Reactive events open, 4.4.2.5); the reports
    // themselves are the same.
    let sorted = |s: &str| {
        let mut v: Vec<&str> = s.lines().collect();
        v.sort();
        v.join("\n")
    };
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
