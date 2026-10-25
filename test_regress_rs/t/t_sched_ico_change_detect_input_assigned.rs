// Port of t/t_sched_ico_change_detect_input_assigned.cpp.
use crate::{Dut, Env};

pub fn run<M: Dut>(env: &Env) -> i32 {
    let ctx = env.new_ctx();
    ctx.set_threads(1);
    let mut topp = M::with_name(&ctx, "top");
    topp.set_bool("clk", false);
    topp.set_u64("i", 0);
    topp.eval();
    while ctx.time() < 10000 && !ctx.got_finish() {
        ctx.time_inc(1);
        let c = topp.get_bool("clk");
        topp.set_bool("clk", !c);
        topp.set_u64("i", 500000);
        topp.eval();
        let (o, i) = (topp.get_u64("o") as u32, topp.get_u64("i") as u32);
        if o != i.wrapping_add(10) {
            let msg = format!("%Error: incorrect output, got: {o} expected: {}", i.wrapping_add(10));
            env.fatal(&ctx, "t_sched_ico_change_detect_input_assigned.cpp", 33, &msg);
        }
    }
    if !ctx.got_finish() {
        env.fatal(
            &ctx,
            "t_sched_ico_change_detect_input_assigned.cpp",
            39,
            "%Error: Timeout; never got a $finish",
        );
    }
    topp.final_();
    0
}
