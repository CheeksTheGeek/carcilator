// Port of t/t_wrapper_reuse_context_bad.cpp.
use crate::{Dut, Env};

pub fn run<M: Dut>(env: &Env) -> i32 {
    let ctx = env.new_ctx();
    for _ in 0..2 {
        let mut topp = M::with_name(&ctx, "TOP");
        topp.eval();
        ctx.time_inc(1);
        topp.eval();
    }
    0
}
