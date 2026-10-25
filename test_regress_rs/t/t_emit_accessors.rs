// Port of t/t_emit_accessors.cpp. `--emit-accessors` generates C++ getter/setter methods; the
// Rust model reaches ports by name, so the accessors are the `get_*`/`set_*` calls.
use crate::{Dut, Env};

pub fn run<M: Dut>(env: &Env) -> i32 {
    let mut topp: M = env.top();
    let big_in = 0xffff_ffffu64;
    topp.set_u64("in1", 0);
    topp.set_u64("in2", 1);
    topp.set_u64("in3", big_in);
    topp.set_u64("in4", big_in);
    topp.eval();
    assert_eq!(topp.get_u64("out1"), 0);
    assert_eq!(topp.get_u64("out2"), 0xffff_ffff);
    assert_eq!(topp.port("out3").expect("out3")[0], 1);
    topp.final_();
    0
}
