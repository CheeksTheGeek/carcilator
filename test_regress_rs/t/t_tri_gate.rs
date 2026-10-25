// Port of t/t_tri_gate.cpp (instance name "tb").
use crate::{Dut, Env};

fn check<M: Dut>(env: &Env, tb: &M) -> bool {
    let (sel, a) = (tb.get_u64("SEL"), tb.get_u64("A"));
    let c = (a >> sel) & 1;
    let (w, x, y, z) = (tb.get_u64("W"), tb.get_u64("X"), tb.get_u64("Y"), tb.get_u64("Z"));
    let pass = w == c && x == c && y == c && z == c;
    if pass {
        if env.verbose {
            env.printf("-  pass: ");
        }
    } else {
        env.printf("%E-FAIL: ");
    }
    if !pass || env.verbose {
        env.printf(&format!("SEL={sel} A={a}   got: W={w} X={x} Y={y} Z={z}  exp: WXYZ={c}\n"));
    }
    pass
}

pub fn run<M: Dut>(env: &Env) -> i32 {
    let ctx = env.default_ctx();
    let mut tb = M::with_name(&ctx, "tb");
    let mut pass = true;
    for sel in 0..2u64 {
        tb.set_u64("SEL", sel);
        for a in 0..4u64 {
            tb.set_u64("A", a);
            tb.eval();
            if !check(env, &tb) {
                pass = false;
            }
        }
    }
    if pass {
        env.printf("*-* All Finished *-*\n");
        tb.final_();
    } else {
        env.fatal(&ctx, "t_tri_gate.cpp", 50, "Unexpected results from tristate test\n");
    }
    0
}
