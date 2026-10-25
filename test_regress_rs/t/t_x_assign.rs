// Port of t/t_x_assign.cpp (variants selected by -DT_X_ASSIGN_0/1/UNIQUE_0/UNIQUE_1, which the
// test name supplies). `Verilated::randReset(n)` sets the default context's policy; the
// interpreter-backed model initialises every variable to zero regardless, so the UNIQUE
// variants (random initial values) cannot pass on it and report as the C++ would.
use crate::{Dut, Env};

pub fn run<M: Dut>(env: &Env) -> i32 {
    let ctx = env.default_ctx();
    if env.defined("T_X_ASSIGN_UNIQUE_0") {
        ctx.set_rand_reset(0);
    } else if env.defined("T_X_ASSIGN_UNIQUE_1") {
        ctx.set_rand_reset(1);
    }
    let mut top: M = env.top();
    top.set_bool("clk", false);
    top.eval();
    top.set_bool("clk", true);
    top.eval();

    let outs = ["o_int", "o_first", "o_second"];
    if env.defined("T_X_ASSIGN_UNIQUE_0") || env.defined("T_X_ASSIGN_UNIQUE_1") {
        for n in outs {
            let v = top.get_u64(n) as u32;
            if v == 0 || v == 0xffff_ffff {
                env.fatal(&ctx, "t_x_assign.cpp", 51, "x assign was not unique");
            }
        }
    } else {
        let expected: u64 = if env.defined("T_X_ASSIGN_1") { 1 } else { 0 };
        if top.get_u64("o") != expected {
            env.fatal(&ctx, "t_x_assign.cpp", 56, "incorrect module output");
        }
        let o_int_expected: u32 = if expected != 0 { 0xffff_ffff } else { 0 };
        for n in outs {
            if top.get_u64(n) as u32 != o_int_expected {
                env.fatal(&ctx, "t_x_assign.cpp", 64, "incorrect module output");
            }
        }
    }
    drop(top);
    env.print(&ctx, "*-* All Finished *-*\n");
    0
}
