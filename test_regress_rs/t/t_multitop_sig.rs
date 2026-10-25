// Port of t/t_multitop_sig.cpp (model name ""). Escaped C++ names such as `a__02Ein` are the
// Verilog names `a.in` here.
use crate::{Dut, Env};

pub fn run<M: Dut>(env: &Env) -> i32 {
    let ctx = env.default_ctx();
    let mut topp = M::with_name(&ctx, "");
    let mut errors = 0;
    let mut check = |topp: &M, name: &str, exp: u64, line: u32| {
        let got = topp.get_u64(name);
        if got != exp {
            env.printf(&format!(
                "%Error: t_multitop_sig.cpp:{line}: GOT={got} EXP={exp} {name}\n"
            ));
            errors += 1;
        }
    };
    topp.set_u64("a.in", 0);
    topp.set_u64("b.in", 0);
    topp.set_u64("uniq_in", 0);
    topp.eval();
    check(&topp, "a.out", 1, 24);
    check(&topp, "b.out", 0, 25);
    check(&topp, "uniq_out", 1, 26);
    topp.set_u64("a.in", 1);
    topp.set_u64("b.in", 1);
    topp.set_u64("uniq_in", 1);
    topp.eval();
    check(&topp, "a.out", 0, 31);
    check(&topp, "b.out", 1, 32);
    check(&topp, "uniq_out", 0, 33);
    topp.final_();
    env.printf("*-* All Finished *-*\n");
    if errors > 0 { 10 } else { 0 }
}
