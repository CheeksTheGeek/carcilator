// Port of t/t_var_overwidth_bad.cpp. The generated C++ `eval()` checks inputs for bits above
// their width (`Verilated::overWidthError`); the Rust ports store masked values, so the check
// is made on the value the testbench is about to set.
use crate::{Dut, Env};

fn set_checked<M: Dut>(env: &Env, tb: &mut M, name: &str, v: u64) {
    let w = tb.port_width(name).expect("port");
    if w < 64 && v >> w != 0 {
        let ctx = env.default_ctx();
        env.fatal(
            &ctx,
            "unknown",
            0,
            &format!(
                "Testbench C set input '{name}' to value that overflows what the signal's width can fit"
            ),
        );
    }
    tb.set_u64(name, v);
}

pub fn run<M: Dut>(env: &Env) -> i32 {
    let ctx = env.default_ctx();
    let mut topp = M::with_name(&ctx, ""); // Note null name - we're flattening it out
    set_checked(env, &mut topp, "clk", 0);
    topp.eval();
    set_checked(env, &mut topp, "clk", 0x2); // ILLEGAL
    topp.eval();
    topp.final_();
    0
}
