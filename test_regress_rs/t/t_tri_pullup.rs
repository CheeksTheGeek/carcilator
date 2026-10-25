// Port of t/t_tri_pullup.cpp (instance name "tb").
use crate::{Dut, Env};

fn check<M: Dut>(env: &Env, tb: &M) -> bool {
    let (oe, a) = (tb.get_u64("OE"), tb.get_u64("A"));
    let (z, y, x) = if oe != 0 { (a, a, a) } else { (1, 0, 1) };
    let (gx, gy, gz) = (tb.get_u64("X"), tb.get_u64("Y"), tb.get_u64("Z"));
    let pass = gz == z && gy == y && gx == x;
    if pass {
        if env.verbose {
            env.printf("PASS: ");
        }
    } else {
        env.printf("%E-FAIL: ");
    }
    if !pass || env.verbose {
        env.printf(&format!(
            "OE={oe} A={a}  X={gx} xexp={x}  Y={gy} yexp={y}  Z={gz} zexp={z}\n"
        ));
    }
    pass
}

pub fn run<M: Dut>(env: &Env) -> i32 {
    let ctx = env.default_ctx();
    let mut tb = M::with_name(&ctx, "tb");
    let mut pass = true;
    for oe in 0..2u64 {
        tb.set_u64("OE", oe);
        for a in 0..2u64 {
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
        env.fatal(&ctx, "t_tri_pullup.cpp", 62, "Unexpected results from pullup test\n");
    }
    0
}
