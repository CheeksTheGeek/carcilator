// Port of t/t_order_quad.cpp.
use crate::{Dut, Env};

pub fn run<M: Dut>(env: &Env) -> i32 {
    let ctx = env.default_ctx();
    ctx.command_args(&env.args);
    let mut topp: M = env.top();
    let mut fail = false;
    let mut check = |got: u64, exp: u64| {
        if got != exp {
            env.printf(&format!("%Error: got=0x{got:x} exp=0x{exp:x}\n"));
            fail = true;
        }
    };
    topp.set_u64("a0", 0);
    topp.eval();
    check(topp.get_u64("y"), 0);
    topp.set_u64("a0", 15);
    topp.eval();
    check(topp.get_u64("y"), 0x3c00000000);
    if !fail {
        env.printf("*-* All Finished *-*\n");
        topp.final_();
    } else {
        env.fatal(&ctx, "t_order_quad.cpp", 41, "Unexpected results\n");
    }
    0
}
