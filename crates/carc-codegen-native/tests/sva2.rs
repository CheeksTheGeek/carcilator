// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Cheap static concurrent-assertion units (lane v9-sva2, docs/spikes/v9-sva2.md): `(^x) !== 1'bx` is `!$isunknown(x)`
//! (`CARC_NO_ISUNKNOWN_FOLD=1` off), the kill-counter bookkeeping is skipped while no assertion control has run
//! (`CARC_NO_ASSERT_PRISTINE=1` off), and a clocked unit with system calls keeps its X-free arm (`CARC_NO_SVA_DUAL=1` off, a
//! generation-time switch). Every variant reports the same messages at the same times, in both engines.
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

/// X checkers whose operand goes unknown at different cycles (a bit `x`, a bit `z`, a wide bus), assertion control in the middle
/// of the run (`$assertoff`, `$asserton`, `$assertkill`), a `disable iff` checker, and a checker whose operand is two-state.
const SRC: &str = r#"
module xchk #(parameter DW = 8) (input logic [DW-1:0] i_dat, input logic clk);
  CHECK_THE_X_VALUE: assert property (@(posedge clk) ((^(i_dat)) !== 1'bx))
    else $display("%0t X detected in %m", $time);
endmodule
module xnchk #(parameter DW = 8) (input logic [DW-1:0] i_dat, input logic clk);
  // XNOR and the equality form
  N1: assert property (@(posedge clk) ((~^(i_dat)) !== 1'bx)) else $display("%0t N1 %m", $time);
  N2: assert property (@(posedge clk) !(((^(i_dat)) === 1'bx))) else $display("%0t N2 %m", $time);
endmodule
module dchk #(parameter DW = 8) (input logic [DW-1:0] i_dat, input logic clk, input logic rst);
  D1: assert property (@(posedge clk) disable iff (rst) ((^(i_dat)) !== 1'bx)) else $display("%0t D1 %m", $time);
endmodule
module top;
  logic clk = 0; always #5 clk = ~clk;
  logic [15:0] cnt = 0; always @(posedge clk) cnt <= cnt + 1;
  logic [7:0] a, b, c, e;
  logic [95:0] w;
  logic [7:0] two = 0; always @(posedge clk) two <= two + 8'd3;
  logic rst;
  assign rst = cnt < 16'd4;
  assign a = (cnt == 16'd8 || cnt == 16'd30) ? 8'bxxxx_0000 : cnt[7:0];
  assign b = (cnt == 16'd9) ? 8'bzzzz_0001 : cnt[7:0] ^ 8'h55;
  assign c = (cnt >= 16'd12 && cnt < 16'd14) ? 8'bx : ~cnt[7:0];
  assign e = (cnt == 16'd3 || cnt == 16'd40 || cnt == 16'd52 || cnt == 16'd64) ? 8'bx : cnt[7:0];
  assign w = {cnt, cnt, cnt, cnt, cnt, cnt} ^ (cnt == 16'd10 ? {88'b0, 8'bx} : 96'b0);
  xchk #(8) ua (.i_dat(a), .clk(clk));
  xchk #(8) ub (.i_dat(b), .clk(clk));
  xchk #(8) uc (.i_dat(c), .clk(clk));
  xchk #(96) uw (.i_dat(w), .clk(clk));
  xchk #(8) u2 (.i_dat(two), .clk(clk));
  xchk #(8) ue (.i_dat(e), .clk(clk));
  xnchk #(8) un (.i_dat(a), .clk(clk));
  dchk #(8) ud (.i_dat(e), .clk(clk), .rst(rst));
  // assertion control mid-run: off over cnt 20..24 (an X at 22 is not reported), on again, a kill at 40 (the X at 40 is dropped
  // with it), off/on pair inside one step at 50 (kills nothing), a kill and an X at 52, a second kill at 60
  logic [7:0] x2;
  assign x2 = (cnt == 16'd22 || cnt == 16'd45 || cnt == 16'd61) ? 8'bx : 8'd1;
  xchk #(8) ux (.i_dat(x2), .clk(clk));
  always @(posedge clk) begin
    if (cnt == 16'd19) $assertoff;
    if (cnt == 16'd25) $asserton;
    if (cnt == 16'd39) $assertkill;
    if (cnt == 16'd41) $asserton;
    if (cnt == 16'd50) begin $assertoff; $asserton; end
    if (cnt == 16'd51) $assertkill;
    if (cnt == 16'd53) $asserton;
    if (cnt == 16'd59) begin $assertkill; $asserton; end
  end
  initial begin #800 $finish; end
endmodule
"#;

fn run_variant(name: &str, elab: &[&str], gen_env: &[&str]) -> ((i32, String), (i32, String)) {
    let d = elaborate_env(name, SRC, elab);
    let want = interp_x(&d);
    unsafe {
        for k in gen_env {
            std::env::set_var(k, "1");
        }
    }
    let got = run_generated(&d, name);
    unsafe {
        for k in gen_env {
            std::env::remove_var(k);
        }
    }
    (want, got)
}

#[test]
fn x_checkers_with_assertion_control_report_the_same_in_every_variant() {
    let _g = ENV.lock().unwrap_or_else(|e| e.into_inner());
    let variants: [(&[&str], &[&str]); 5] = [
        (&[], &[]),
        (&["CARC_NO_ISUNKNOWN_FOLD"], &[]),
        (&["CARC_NO_ASSERT_PRISTINE"], &[]),
        (
            &["CARC_NO_ISUNKNOWN_FOLD", "CARC_NO_ASSERT_PRISTINE"],
            &["CARC_NO_SVA_DUAL"],
        ),
        (&[], &["CARC_NO_SVA_DUAL"]),
    ];
    let mut first: Option<String> = None;
    for (i, (elab, gen_env)) in variants.iter().enumerate() {
        let (want, got) = run_variant("sva2", elab, gen_env);
        assert_eq!(
            want.0, got.0,
            "variant {i} {elab:?} {gen_env:?}: exit status"
        );
        // (the order of the reports of different assertions in one time step is open, 4.4.2.5)
        assert_eq!(
            sorted_lines(&want.1),
            sorted_lines(&got.1),
            "variant {i} {elab:?} {gen_env:?}: native differs from the interpreter"
        );
        match &first {
            None => first = Some(got.1),
            Some(f) => assert_eq!(
                sorted_lines(f),
                sorted_lines(&got.1),
                "variant {i} {elab:?} {gen_env:?} differs from the default"
            ),
        }
    }
    let out = first.unwrap();
    // X at cnt 8 is time 85 ((8 + 1) edges: the first edge is at 5, the counter reads 8 at the edge of 85); the golden lines
    // below are the ones that must (and must not) appear
    let n = |s: &str| out.matches(s).count();
    eprintln!("{out}");
    assert!(n("X detected in top.ua.CHECK_THE_X_VALUE") >= 2, "{out}");
    assert!(n("X detected in top.ub.CHECK_THE_X_VALUE") >= 1, "{out}");
    assert!(n("X detected in top.uc.CHECK_THE_X_VALUE") >= 1, "{out}");
    assert!(n("X detected in top.uw.CHECK_THE_X_VALUE") >= 1, "{out}");
    assert_eq!(n("X detected in top.u2.CHECK_THE_X_VALUE"), 0, "{out}");
    assert!(n("N1 top.un") >= 2 && n("N2 top.un") >= 2, "{out}");
    // the X at cnt 22 falls into the $assertoff window; the ones at 45 and 61 are reported or killed by the controls
    assert!(n("X detected in top.ux.CHECK_THE_X_VALUE") >= 1, "{out}");
}
