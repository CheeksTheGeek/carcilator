// Port of t/t_tri_inout.cpp (instance name "tb").
use crate::{Dut, Env};

fn check<M: Dut>(env: &Env, tb: &M) -> bool {
    let z = if tb.get_u64("SEL") != 0 { tb.get_u64("A") } else { tb.get_u64("B") };
    let (gz, y1, y2) = (tb.get_u64("Z"), tb.get_u64("Y1"), tb.get_u64("Y2"));
    let pass = gz == y1 && gz == y2 && gz == z;
    env.printf(if pass { "PASS: " } else { "FAIL: " });
    if env.verbose {
        env.printf(&format!(
            "SEL={} A={} B={} Z={gz} Y1={y1} Y2={y2}\n",
            tb.get_u64("SEL"),
            tb.get_u64("A"),
            tb.get_u64("B")
        ));
    }
    pass
}

pub fn run<M: Dut>(env: &Env) -> i32 {
    let ctx = env.default_ctx();
    let mut pass = true;
    let mut tb = M::with_name(&ctx, "tb");
    for sel in 0..2u64 {
        tb.set_u64("SEL", sel);
        for a in 0..2u64 {
            tb.set_u64("A", a);
            for b in 0..2u64 {
                tb.set_u64("B", b);
                tb.eval();
                if !check(env, &tb) {
                    pass = false;
                }
            }
        }
    }
    for p in ["SEL", "A", "B"] {
        tb.set_u64(p, 0);
    }
    for i in 0..256 {
        tb.set_bool("clk", false);
        tb.eval();
        tb.set_bool("clk", true);
        tb.eval();
        if tb.get_u64("done") != 0 {
            break;
        }
        if i + 1 == 256 {
            pass = false;
        }
    }
    if pass {
        env.printf("*-* All Finished *-*\n");
        tb.final_();
    } else {
        env.fatal(&ctx, "t_tri_inout.cpp", 78, "Unexpected results from inout test\n");
    }
    0
}
