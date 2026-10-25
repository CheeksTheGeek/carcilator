// Port of t/t_runflag_uninit_bad.cpp: the model runs without `commandArgs`, so
// `$test$plusargs` is a fatal error.
use crate::{Dut, Env};

pub fn run<M: Dut>(env: &Env) -> i32 {
    let mut topp: M = env.top();
    // We aren't calling Verilated::commandArgs(argc, argv)
    topp.eval();
    0
}
