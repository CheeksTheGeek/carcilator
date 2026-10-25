// Port of t/t_timescale_parse.cpp. `sc_time_stamp()` returning 2e9 is not modelled (no effect).
use crate::{Dut, Env};

pub fn run<M: Dut>(env: &Env) -> i32 {
    let mut tb = M::with_name(&env.default_ctx(), "tb");
    tb.eval();
    tb.eval();
    tb.eval();
    tb.final_();
    0
}
