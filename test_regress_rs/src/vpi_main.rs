// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! The simulation loops Verilator's VPI tests run under, written against the Rust API.
//!
//! * [`generated_main`] is the `main` that `--binary --vpi` generates
//!   (`V3EmitCMain.cpp:106-157`), for tests whose `.py` has no C++ main of its own.
//!
//! `t/TestVpiMain.cpp` (the cocotb-style loop) has no Rust counterpart yet: the tests that use it
//! (`t_vpi_dyn_types`, ...) fail natively for generator reasons, not for lack of API.
//!
//! The VPI library the C++ test loads (`vlog_startup_routines`) is a closure here: it receives
//! the [`Vpi`] before the first callback is dispatched.

use crate::{CbReason, Dut, Env, Vpi, WithVpi};

/// `--binary --vpi`: the generated main. `timing` is `--timing` (`--binary` implies it).
pub fn generated_main<M: Dut>(env: &Env, timing: bool, startup: impl FnOnce(&mut Vpi<'_>)) -> i32 {
    let ctx = env.new_ctx();
    let mut topp = M::with_name(&ctx, "TOP");
    topp.vpi(startup).expect("model built with --vpi");
    topp.vpi(|vpi| vpi.call_cbs(CbReason::StartOfSimulation));

    // Simulate until $finish
    while !ctx.got_finish() {
        topp.vpi(|vpi| {
            vpi.call_timed_cbs();
            vpi.call_cbs(CbReason::NextSimTime); // before next event queue
            vpi.call_cbs(CbReason::AtStartOfSimTime); // before time queue
        });
        topp.eval();
        topp.vpi(|vpi| {
            vpi.call_value_cbs();
            vpi.call_cbs(CbReason::AtEndOfSimTime); // after nonblocking events
            vpi.call_cbs(CbReason::ReadWriteSynch); // after a specified time
            vpi.call_cbs(CbReason::ReadOnlySynch); // after ReadWriteSynch
        });
        // Advance time
        if timing && !topp.events_pending() {
            break;
        }
        let next = if timing {
            topp.next_time_slot()
        } else {
            ctx.time() + 1
        };
        let deadline = topp
            .vpi(|vpi| vpi.next_deadline())
            .flatten()
            .unwrap_or(u64::MAX);
        ctx.set_time(next.min(deadline));
    }

    // Execute 'final' processes
    topp.final_();
    topp.vpi(|vpi| vpi.call_cbs(CbReason::EndOfSimulation));
    // Print statistical summary report
    ctx.stats_print_summary();
    0
}
