// Port of t/t_func_rand.cpp.
use crate::{Dut, Env};

pub fn run<M: Dut>(env: &Env) -> i32 {
    let ctx = env.default_ctx();
    ctx.command_args(&env.args);
    let mut topp: M = env.top();
    env.printf("\nTesting\n");
    for _ in 0..10 {
        topp.set_bool("clk", false);
        topp.eval();
        topp.set_bool("clk", true);
        topp.eval();
    }
    if topp.get_u64("Rand") as u32 != 0xfeed0fad {
        env.fatal(&ctx, "t_func_rand.cpp", 24, "Unexpected value for Rand output\n");
    }
    topp.final_();
    drop(topp);
    env.printf("*-* All Finished *-*\n");
    0
}
