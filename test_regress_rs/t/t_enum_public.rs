// Port of t/t_enum_public.cpp. The C++ only proves that `/*verilator public*/` enums emit
// `Vt_enum_public_p3::ZERO` etc.; a Rust model has no per-package enum classes, so only the
// eval loop is ported.
use crate::{Dut, Env};

pub fn run<M: Dut>(env: &Env) -> i32 {
    let mut topp: M = env.top();
    for _ in 0..10 {
        topp.eval();
    }
    topp.final_();
    0
}
