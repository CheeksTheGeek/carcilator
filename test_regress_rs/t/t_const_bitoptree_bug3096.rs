// Port of t/t_const_bitoptree_bug3096.cpp (`assert` becomes a nonzero exit after the C++ abort).
use crate::{Dut, Env};

pub fn run<M: Dut>(env: &Env) -> i32 {
    let mut tb: M = env.top();
    tb.set_u64("instr_i", 0x08c0006f);
    tb.eval();
    let v = tb.get_u64("illegal_instr_o");
    env.printf(&format!("tb->illegal_instr_o: {v}\n"));
    if v != 0 {
        eprintln!("Assertion `tb->illegal_instr_o == 0' failed.");
        return 134;
    }
    0
}
