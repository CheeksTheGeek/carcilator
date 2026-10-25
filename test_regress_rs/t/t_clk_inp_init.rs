// Port of t/t_clk_inp_init.cpp. srand48 is not modelled.
use crate::{Dut, Env};

fn one_test<M: Dut>(env: &Env, seed: i32) {
    let sim_time = 1000u64;
    if env.verbose {
        env.printf(&format!("== Seed={seed}\n"));
    }
    let ctx = env.new_ctx();
    ctx.set_rand_reset(123);
    let mut topp = M::new(&ctx);
    topp.set_bool("rst_n", true);
    topp.set_bool("clk", false);
    topp.eval();
    while ctx.time() < sim_time && !ctx.got_finish() {
        topp.set_bool("clk", false);
        topp.eval();
        ctx.time_inc(5);
        topp.set_bool("clk", true);
        topp.eval();
        ctx.time_inc(5);
    }
    if !ctx.got_finish() {
        env.fatal(&ctx, "t_clk_inp_init.cpp", 43, "%Error: Timeout; never got a $finish");
    }
    topp.final_();
}

pub fn run<M: Dut>(env: &Env) -> i32 {
    for seed in 123..133 {
        one_test::<M>(env, seed);
    }
    0
}
