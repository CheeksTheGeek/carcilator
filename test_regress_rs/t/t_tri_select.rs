// Port of t/t_tri_select.cpp (instance name "tb").
use crate::{Dut, Env};

fn check<M: Dut>(env: &Env, tb: &M) -> bool {
    let g = |n: &str| tb.get_u64(n) as i64;
    let (oe1, oe2, a1, a2) = (g("OE1"), g("OE2"), g("A1"), g("A2"));
    let y = if oe1 != 0 && oe2 == 0 {
        a1
    } else if oe1 == 0 && oe2 != 0 {
        a2
    } else if oe1 != 0 && oe2 != 0 {
        a1 | a2
    } else {
        3 // pullup
    };
    let w = ((if oe2 != 0 { a2 & 1 } else { 0 }) << a1) | ((if oe1 != 0 { (a2 >> 1) & 1 } else { 0 }) << a2);
    let (y1, y2, y3, gw) = (g("Y1"), g("Y2"), g("Y3"), g("W"));
    let pass = y1 == y && y2 == y && y3 == y && gw == w;
    if pass {
        if env.verbose {
            env.printf("-  pass: ");
        }
    } else {
        env.printf("%E-Fail: ");
    }
    if !pass || env.verbose {
        env.printf(&format!(
            "Read: OE1={oe1} OE2={oe2} A1=0x{a1:x} A2=0x{a2:x} Y1=0x{y1:x} Y2=0x{y2:x} Y3=0x{y3:x} W=0x{gw:x}  Expected: Y1=Y2=Y3={y} and W=0x{w:x}\n"
        ));
    }
    pass
}

pub fn run<M: Dut>(env: &Env) -> i32 {
    let ctx = env.default_ctx();
    let mut tb = M::with_name(&ctx, "tb");
    let mut pass = true;
    for oe1 in 0..2u64 {
        tb.set_u64("OE1", oe1);
        for oe2 in 0..2u64 {
            tb.set_u64("OE2", oe2);
            for a1 in 0..4u64 {
                tb.set_u64("A1", a1);
                for a2 in 0..4u64 {
                    tb.set_u64("A2", a2);
                    tb.eval();
                    if !check(env, &tb) {
                        pass = false;
                    }
                }
            }
        }
    }
    if pass {
        env.printf("*-* All Finished *-*\n");
        tb.final_();
    } else {
        env.fatal(&ctx, "t_tri_select.cpp", 62, "Unexpected results from t_tri_select\n");
    }
    0
}
