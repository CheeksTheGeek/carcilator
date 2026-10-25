// Port of t/t_wrapper_del_context_bad.cpp.
use crate::{Dut, Env};

pub fn run<M: Dut>(env: &Env) -> i32 {
    let ctx = env.new_ctx();
    // Test mistake - the context is no longer valid
    ctx.self_test_clear_magic();
    let _topp = M::with_name(&ctx, "TOP");
    0
}
