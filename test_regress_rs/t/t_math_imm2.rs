// Port of t/t_math_imm2.cpp.
use crate::{Dut, Env};

fn mask_val(lbit: u32, hbit: u32) -> u64 {
    // The C++ leaves `val` uninitialised before OR-ing; the test only relies on zero here.
    (lbit..=hbit).fold(0u64, |v, b| v | (1u64 << b))
}

pub fn run<M: Dut>(env: &Env) -> i32 {
    let ctx = env.default_ctx();
    ctx.command_args(&env.args);
    let mut sim: M = env.top();
    let mut errs = 0;
    for lbit in 0..32u64 {
        for hbit in lbit..32u64 {
            sim.set_u64("LowMaskSel_Bot", lbit);
            sim.set_u64("LowMaskSel_Top", lbit);
            sim.set_u64("HighMaskSel_Bot", hbit);
            sim.set_u64("HighMaskSel_Top", hbit);
            sim.eval();
            let (lt, ht) = (sim.get_u64("LowMaskSel_Top") as u32, sim.get_u64("HighMaskSel_Top") as u32);
            let (lb, hb) = (sim.get_u64("LowMaskSel_Bot") as u32, sim.get_u64("HighMaskSel_Bot") as u32);
            let expected = (mask_val(lt, ht) << 32) | mask_val(lb, hb);
            let got = sim.get_u64("LogicImm");
            if got != expected {
                env.printf(&format!(
                    "%Error: {lt}.{ht},{lb}.{hb} -> {:016x}/{:016x} -> {got:016x} (expected {expected:016x})\n",
                    sim.get_u64("LowLogicImm"),
                    sim.get_u64("HighLogicImm")
                ));
                errs = 1;
            }
        }
    }
    sim.final_();
    drop(sim);
    if errs != 0 {
        env.stop(&ctx, "t_math_imm2.cpp", 55);
        return 10;
    }
    env.printf("*-* All Finished *-*\n");
    0
}
