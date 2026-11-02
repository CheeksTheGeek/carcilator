// Port of the C++ twin test_regress_rs/vpi/trace_main/t_rsvpi_trace.cpp: a testbench main that
// opens a VCD, dumps after every eval and closes it, through `TraceFile`. The VCD written must
// equal the one the reference Verilator's `VerilatedVcdC` writes (`expected.vcd`).
use crate::{Dut, Env, TraceFile};

pub fn run<M: Dut>(env: &Env) -> i32 {
    let ctx = env.new_ctx();
    ctx.trace_ever_on(true);
    let mut topp = M::with_name(&ctx, "");

    let path = format!("{}/trace.vcd", env.obj_dir);
    let mut tfp = TraceFile::vcd(&mut topp, &path, 99).expect("open the VCD");

    topp.set_bool("clk", false);
    topp.eval();
    tfp.dump(&mut topp, ctx.time());
    while !ctx.got_finish() && ctx.time() < 100 {
        ctx.time_inc(5);
        let clk = topp.get_bool("clk");
        topp.set_bool("clk", !clk);
        topp.eval();
        tfp.dump(&mut topp, ctx.time());
    }
    topp.final_();
    tfp.close().expect("close the VCD");
    0
}
