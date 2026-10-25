// Port of t/t_math_pow7.cpp (TestCheck.h's TEST_CHECK_EQ, which counts `errors`).
use crate::{Dut, Env};

pub fn run<M: Dut>(env: &Env) -> i32 {
    let sim_time = 1100u64;
    let ctx = env.new_ctx();
    let mut topp = M::with_name(&ctx, "top");
    let mut errors = 0;
    topp.eval();
    ctx.time_inc(10);
    let mut cyc = 0;
    while ctx.time() < sim_time && !ctx.got_finish() {
        topp.eval();
        ctx.time_inc(5);
        cyc += 1;
        if cyc > 10 {
            break;
        }
    }
    let got = topp.get_u64("out_data");
    if got != 1 {
        env.printf(&format!("%Error: t_math_pow7.cpp:28: GOT = {got}   EXP = 1\n"));
        errors += 1;
    }
    topp.final_();
    drop(topp);
    env.printf("*-* All Finished *-*\n");
    i32::from(errors != 0)
}
