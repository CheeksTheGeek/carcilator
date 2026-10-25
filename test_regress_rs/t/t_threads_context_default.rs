// Port of t/t_threads_context_default.cpp.
use crate::{Dut, Env};

pub fn run<M: Dut>(env: &Env) -> i32 {
    let ctx = env.new_ctx();
    let mut topp = M::with_name(&ctx, "top");
    topp.set_bool("clk", false);
    while ctx.time() < 1100 && !ctx.got_finish() {
        topp.eval();
        let c = topp.get_bool("clk");
        topp.set_bool("clk", !c);
        ctx.time_inc(5);
    }
    if !ctx.got_finish() {
        env.fatal(&ctx, "t_threads_context_default.cpp", 23, "%Error: Timeout; never got a $finish");
    }
    topp.final_();
    0
}
