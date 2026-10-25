// Port of t/t_mem_slot.cpp. `random()` is glibc's, reproduced by `GlibcRandom`.
use crate::{Dut, Env, GlibcRandom};

pub fn run<M: Dut>(env: &Env) -> i32 {
    env.default_ctx().command_args(&env.args);
    let mut sim: M = env.top();
    let mut array = [0u32; 3];
    let mut step = |sim: &mut M, slot: usize, bit: u32, val: u32, rslot: usize| -> Result<(), i32> {
        if env.verbose {
            env.printf(&format!("StepSim: slot={slot} bit={bit} val={val} rslot={rslot}\n"));
        }
        sim.set_u64("SlotIdx", slot as u64);
        sim.set_u64("BitToChange", u64::from(bit));
        sim.set_u64("BitVal", u64::from(val));
        sim.set_u64("SlotToReturn", rslot as u64);
        sim.set_bool("Clk", false);
        sim.eval();
        sim.set_bool("Clk", true);
        sim.eval();
        let out = sim.get_u64("OutputVal") as u32;
        if out != array[rslot] {
            env.printf(&format!("%Error: got {out:x} - expected {:x}\n", array[rslot]));
            return Err(1);
        }
        if val != 0 {
            array[slot] |= 1 << bit;
        } else {
            array[slot] &= !(1 << bit);
        }
        Ok(())
    };
    for slot in 0..3 {
        for bit in 0..2 {
            if let Err(rc) = step(&mut sim, slot, bit, 0, 0) {
                return rc;
            }
        }
    }
    env.printf("\nTesting\n");
    let mut rnd = GlibcRandom::new();
    for _ in 0..100 {
        // C++ argument evaluation order is unspecified; GCC evaluates right to left.
        let rslot = (rnd.random() % 3) as usize;
        let val = rnd.random() % 2;
        let bit = rnd.random() % 2;
        let slot = (rnd.random() % 3) as usize;
        if let Err(rc) = step(&mut sim, slot, bit, val, rslot) {
            return rc;
        }
    }
    sim.final_();
    drop(sim);
    env.printf("*-* All Finished *-*\n");
    0
}
