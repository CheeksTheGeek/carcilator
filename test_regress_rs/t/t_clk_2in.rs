// Port of t/t_clk_2in.cpp. `sc_time_stamp()` has no effect on the Rust models and is dropped.
use crate::{Dut, Env};

fn clockit<M: Dut>(env: &Env, top: &mut M, time: &mut u32, clk1: u64, clk0: u64) {
    top.set_u64("clks", clk1 << 1 | clk0);
    if !env.defined("T_CLK_2IN_VEC") {
        top.set_u64("c1", clk1);
        top.set_u64("c0", clk0);
    }
    if env.verbose {
        env.print(&top.context().clone(), &format!("[{}] c1={clk1} c0={clk0}\n", *time));
    }
    top.eval();
    *time += 1;
}

pub fn run<M: Dut>(env: &Env) -> i32 {
    env.default_ctx().command_args(&env.args);
    let mut time = 0u32;
    let mut top: M = env.top();
    top.set_u64("check", 0);
    clockit(env, &mut top, &mut time, 0, 0);
    time += 10;
    for _ in 0..2 {
        for (c1, c0) in [(0, 0), (0, 1), (1, 1), (0, 0), (1, 1), (1, 0), (0, 0), (0, 1), (1, 0), (0, 0)] {
            clockit(env, &mut top, &mut time, c1, c0);
        }
    }
    top.set_u64("check", 1);
    clockit(env, &mut top, &mut time, 0, 0);
    top.final_();
    0
}
