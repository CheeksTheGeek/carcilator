// Port of t/t_vpi_zero_time_cb.cpp: the C++ main and the VPI library it dlopens, in one file.
// The library's `vpi_compat_bootstrap` registers its callbacks directly through `Vpi` instead
// of being loaded from `libvpi.so`; `bzero`/`TestVpiHandle` have no counterpart because
// callbacks are closures and ids need no release.
use crate::{CbReason, Check, Dut, Env, WithVpi};
use std::cell::Cell;
use std::rc::Rc;

pub fn run<M: Dut>(env: &Env) -> i32 {
    let sim_time = 1100u64;
    let ctx = env.new_ctx();
    let check = Rc::new(Check::new(&ctx));
    // Note null name - we're flattening it out
    let mut topp = M::with_name(&ctx, "");

    // Load and initialize the PLI application.
    let callback_count_zero_time = Rc::new(Cell::new(0u32));
    let callback_count_start_of_sim = Rc::new(Cell::new(0u32));
    topp.vpi(|vpi| {
        let (zero, start) = (
            callback_count_zero_time.clone(),
            callback_count_start_of_sim.clone(),
        );
        // _start_of_sim_cb: registers a zero-delay callback.
        vpi.on(CbReason::StartOfSimulation, move |vpi, _| {
            let zero = zero.clone();
            vpi.after_delay(0, move |_, _| zero.set(zero.get() + 1));
            start.set(start.get() + 1);
        });
        // _end_of_sim_cb
        let (zero, start, check, c2) = (
            callback_count_zero_time.clone(),
            callback_count_start_of_sim.clone(),
            check.clone(),
            ctx.clone(),
        );
        vpi.on(CbReason::EndOfSimulation, move |_, _| {
            check.eq("t_vpi_zero_time_cb.cpp", 82, start.get(), 1);
            check.eq("t_vpi_zero_time_cb.cpp", 83, zero.get(), 1);
            if check.errors() == 0 {
                c2.print("*-* All Finished *-*\n");
            }
        });
    })
    .expect("model built with --vpi");

    topp.vpi(|vpi| vpi.call_cbs(CbReason::StartOfSimulation));

    topp.eval();
    topp.set_bool("clk", false);
    ctx.time_inc(1);

    while ctx.time() < sim_time && !ctx.got_finish() {
        ctx.time_inc(1);
        topp.eval();
        topp.vpi(|vpi| {
            vpi.call_value_cbs();
            vpi.call_timed_cbs();
        });
        let clk = topp.get_bool("clk");
        topp.set_bool("clk", !clk);
    }

    topp.vpi(|vpi| vpi.call_cbs(CbReason::EndOfSimulation));

    if !ctx.got_finish() {
        env.fatal(
            &ctx,
            "t_vpi_zero_time_cb.cpp",
            146,
            "%Error: Timeout; never got a $finish",
        );
    }
    topp.final_();
    0
}
