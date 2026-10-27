// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Designs the regress drives through the driver's generated `main` (toggling `clk`): the
//! initial `eval` must settle combinational loops before the first clock edge.
mod common;
use std::path::PathBuf;

const MAIN_CPP: &str = r#"// Test defines
#define MAIN_TIME_MULTIPLIER 1
#include <memory>
// OS header
#include "verilatedos.h"
// Generated header
#include "Vt_order_comboloop.h"
// General headers
#include "verilated.h"
std::unique_ptr<Vt_order_comboloop> topp;
int main(int argc, char** argv) {
    uint64_t sim_time = 1100;
    const std::unique_ptr<VerilatedContext> contextp{new VerilatedContext};
    contextp->threads(1);
    contextp->commandArgs(argc, argv);
    contextp->debug(0);
    srand48(5);
    topp.reset(new Vt_order_comboloop{"top"});
    topp->eval();
    {
        topp->clk = false;
        contextp->timeInc(10 * MAIN_TIME_MULTIPLIER);
    }
    while ((contextp->time() < sim_time * MAIN_TIME_MULTIPLIER) && !contextp->gotFinish()) {
        topp->clk = !topp->clk;
        topp->eval();
        contextp->timeInc(1 * MAIN_TIME_MULTIPLIER);
        contextp->timeInc(1 * MAIN_TIME_MULTIPLIER);
        contextp->timeInc(1 * MAIN_TIME_MULTIPLIER);
        contextp->timeInc(1 * MAIN_TIME_MULTIPLIER);
        contextp->timeInc(1 * MAIN_TIME_MULTIPLIER);
    }
    if (!contextp->gotFinish()) {
        vl_fatal(__FILE__, __LINE__, "main", "%Error: Timeout; never got a $finish");
    }
    topp->final();

    topp.reset();
    return 0;
}
"#;

fn tb() -> String {
    format!(
        "fn driver_main_text() -> carcilator_rt::driver_main::DriverMain {{\n    \
         carcilator_rt::driver_main::DriverMain::parse({:?}).expect(\"driver main\")\n}}\n\
         fn testbench_pre(ctx: &ContextRef) {{\n    \
         let args: Vec<String> = std::env::args().skip(1).collect();\n    \
         carcilator_rt::driver_main::apply_context(ctx, &driver_main_text(), &args);\n}}\n\
         fn testbench<M: VerilatedModel + PortAccess>(top: &mut M) -> i32 {{\n    \
         let dm = driver_main_text();\n    \
         carcilator_rt::driver_main::run_driver_main(top, &dm)\n}}\n",
        MAIN_CPP
    )
}

/// Run `src` (a module `t` with `input clk`) under the driver's generated main.
fn run(name: &str, src: &str) -> (i32, String) {
    let dir = std::env::var_os("TMPDIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("carc-cn-driver-main");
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
    common::run_generated_tb(&d, name, &tb())
}

fn finishes(name: &str, src: &str) {
    let (code, out) = run(name, src);
    assert!(out.contains("All Finished"), "{name}: output: {out}");
    assert!(!out.contains("$stop"), "{name}: output: {out}");
    assert_eq!(code, 0, "{name}");
}

#[test]
fn combinational_loop_settles_in_the_first_eval() {
    finishes("order_comboloop", include_str!("sv/order_comboloop.sv"));
}

#[test]
fn comb_blocks_reading_before_writing_agree() {
    finishes(
        "order_multialways",
        r#"
module t (input clk);
  reg [31:0] in_a, in_b;
  reg [31:0] e, f, g, h;
  always @(in_a) begin
    e = in_a;
    f = {e[15:0], e[31:16]};
    g = {f[15:0], f[31:16]};
    h = {g[15:0], g[31:16]};
  end
  reg [31:0] e2, f2, g2, h2;
  always @(f2, g2) begin
    h2 = {g2[15:0], g2[31:16]};
    g2 = {f2[15:0], f2[31:16]};
  end
  always @(in_a, e2) begin
    f2 = {e2[15:0], e2[31:16]};
    e2 = in_a;
  end
  integer cyc;
  initial cyc = 1;
  always @(posedge clk) begin
    if (cyc != 0) begin
      cyc <= cyc + 1;
      if (h != h2) $stop;
      if (cyc == 1) begin in_a <= 32'h89a14fab; in_b <= 32'h7ab512fa; end
      if (cyc == 2) begin
        in_a <= 32'hf4c11a42; in_b <= 32'h359967c6;
        if (h != 32'h4fab89a1) $stop;
      end
      if (cyc == 3) begin if (h != 32'h1a42f4c1) $stop; end
      if (cyc == 9) begin $write("*-* All Finished *-*\n"); $finish; end
    end
  end
endmodule
"#,
    );
}

#[test]
fn always_does_not_restart_after_finish() {
    // t_timing_finish2: the static local is re-initialised on a restart, so a restarted
    // always block would print the loop again after `$finish`.
    finishes(
        "timing_finish2",
        r#"
module t (input clk);
  reg c2 = 1'b0;
  int messages;
  always #1 c2 = ~c2;
  always begin
    static int counter = 0;
    while (counter < 3) begin
      counter += 1;
      messages += 1;
      @(posedge c2);
    end
    $write("*-* All Finished *-*\n");
    $finish;
  end
  final if (messages != 3) begin $write("bad %0d\n", messages); $stop; end
endmodule
"#,
    );
}

#[test]
fn constant_always_comb_runs_before_initial() {
    // t_concat_casts: an always_comb that reads nothing still runs ahead of the initial blocks.
    finishes(
        "comb_before_initial",
        r#"
module t (input clk);
  logic [31:0] a;
  logic [1:0][7:0] f;
  always_comb begin a = 32'd7; f[0] = a[7:0]; end
  initial begin
    if (a != 7) $stop;
    if (f[0] != 7) $stop;
    $write("*-* All Finished *-*\n");
    $finish;
  end
endmodule
"#,
    );
}

#[test]
fn plusargs_in_a_variable_initialiser_see_the_command_line() {
    // t_interface_bind_public: the model's construction runs the initialisers, so the context
    // must carry the command line (`testbench_pre`) before the model is built.
    finishes(
        "plusargs_init",
        r#"
module t (input clk);
  string s = "";
  bit has = |($value$plusargs("testfile=%s", s));
  bit t = $test$plusargs("nope");
  initial begin
    if (has || t) $stop;
    $write("*-* All Finished *-*\n");
    $finish;
  end
endmodule
"#,
    );
}
