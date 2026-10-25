// Port of t/t_comb_input_0.cpp (t_comb_input_1/2 use the same source).
use crate::{Dut, Env};

pub fn run<M: Dut>(env: &Env) -> i32 {
    let ctx = env.new_ctx();
    // contextp->debug(0): the models print no debug trace.
    let mut top = M::new(&ctx);
    top.set_u64("inc", 1);
    top.set_bool("clk", false);
    top.eval();
    while !ctx.got_finish() && ctx.time() < 100000 {
        ctx.time_inc(5);
        if top.get_bool("clk") {
            let v = top.get_u64("inc");
            top.set_u64("inc", v + 1);
        }
        let c = top.get_bool("clk");
        top.set_bool("clk", !c);
        top.eval();
    }
    if !ctx.got_finish() {
        env.fatal(&ctx, "t_comb_input_0.cpp", 31, "%Error: Timeout; never got a $finish");
    }
    0
}
