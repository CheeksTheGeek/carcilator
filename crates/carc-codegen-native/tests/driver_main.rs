// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Designs the regress drives through the driver's generated `main` (toggling `clk`): the
//! initial `eval` must settle combinational loops before the first clock edge.
mod common;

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
        "fn testbench<M: VerilatedModel + PortAccess>(top: &mut M) -> i32 {{\n    \
         let dm = carcilator_rt::driver_main::DriverMain::parse({:?}).expect(\"driver main\");\n    \
         let args: Vec<String> = std::env::args().skip(1).collect();\n    \
         let ctx = top.context().clone();\n    \
         carcilator_rt::driver_main::apply_context(&ctx, &dm, &args);\n    \
         carcilator_rt::driver_main::run_driver_main(top, &dm)\n}}\n",
        MAIN_CPP
    )
}

#[test]
fn combinational_loop_settles_in_the_first_eval() {
    let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/sv/order_comboloop.sv");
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
    let (code, out) = common::run_generated_tb(&d, "order_comboloop", &tb());
    assert!(out.contains("All Finished"), "output: {out}");
    assert!(!out.contains("$stop"), "output: {out}");
    assert_eq!(code, 0);
}
