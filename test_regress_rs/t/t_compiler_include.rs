// Port of t/t_compiler_include.cpp. `ext_equal` is the inline function of
// t/t_compiler_include.h (`--compiler-include`), reproduced here.
use crate::{Dut, Env};

fn ext_equal(actual: i32, expected: i32) -> bool {
    actual == expected
}

pub fn run<M: Dut>(env: &Env) -> i32 {
    let mut topp: M = env.top();
    topp.set_u64("in", 123);
    topp.eval();
    let (i, o) = (topp.get_u64("in") as i32, topp.get_u64("out") as i32);
    if ext_equal(i, o) {
        env.printf("*-* All Finished *-*\n");
    } else {
        env.printf(&format!("in ({i}) != out ({o})\n"));
    }
    topp.final_();
    0
}
