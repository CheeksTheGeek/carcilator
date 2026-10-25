// Port of t/t_force_mid.cpp (the driver-style main with `topin` preset). srand48 is not modelled.
use crate::{Dut, Env};

pub fn run<M: Dut>(env: &Env) -> i32 {
    let sim_time = 1100u64;
    let ctx = env.new_ctx();
    let mut topp = M::with_name(&ctx, "top");
    topp.set_u64("topin", 0x9);
    topp.eval();
    topp.set_bool("clk", false);
    ctx.time_inc(10);
    while ctx.time() < sim_time && !ctx.got_finish() {
        let c = topp.get_bool("clk");
        topp.set_bool("clk", !c);
        topp.eval();
        ctx.time_inc(5);
    }
    if !ctx.got_finish() {
        env.fatal(&ctx, "t_force_mid.cpp", 33, "%Error: Timeout; never got a $finish");
    }
    topp.final_();
    0
}
