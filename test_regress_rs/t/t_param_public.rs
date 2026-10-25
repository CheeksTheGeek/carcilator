// Port of t/t_param_public.cpp. The C++ checks the `public` parameter constants emitted as
// `Vt_param_public_t::TOP_PARAM` (expected 30 after `-GTOP_PARAM=30`); the Rust model has no
// per-module parameter classes, so only the eval loop is ported.
use crate::{Dut, Env};

pub fn run<M: Dut>(env: &Env) -> i32 {
    let mut topp: M = env.top();
    for _ in 0..10 {
        topp.eval();
    }
    topp.final_();
    0
}
