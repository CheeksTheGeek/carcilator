// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! The simulation loops Verilator's VPI tests run under, written against the Rust API.
//!
//! * [`generated_main`] is the `main` that `--binary --vpi` generates
//!   (`V3EmitCMain.cpp:106-157`), for tests whose `.py` has no C++ main of its own.
//! * [`cocotb_main`] is `t/TestVpiMain.cpp`, the cocotb-style loop of the tests that pass
//!   `t/TestVpiMain.cpp` next to their VPI library.
//!
//! The VPI library the C++ test loads (`vlog_startup_routines`) is a closure here: it receives
//! the [`Vpi`] before the first callback is dispatched.

use crate::{CbReason, Dut, Env, Vpi, WithVpi};

/// `--binary --vpi`: the generated main. `timing` is `--timing` (`--binary` implies it).
pub fn generated_main<M: Dut>(
    env: &Env,
    timing: bool,
    startup: impl FnOnce(&mut Vpi<'_>),
) -> i32 {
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

/// `t/TestVpiMain.cpp`.
pub fn cocotb_main<M: Dut>(env: &Env, startup: impl FnOnce(&mut Vpi<'_>)) -> i32 {
    fn settle(vpi: &mut Vpi<'_>) {
        // Value change callbacks can modify signal values, so loop until there are no more.
        let mut again = vpi.call_value_cbs();
        while again {
            again = vpi.call_value_cbs();
        }
    }
    let ctx = env.new_ctx();
    // Note null name - we're flattening it out
    let mut top = M::with_name(&ctx, "");
    top.vpi(|vpi| {
        vpi.set_fatal_on_error(false); // otherwise it will fail on systemtf
        startup(vpi);
    })
    .expect("model built with --vpi");
    top.vpi(|vpi| vpi.call_cbs(CbReason::StartOfSimulation));

    while !ctx.got_finish() {
        loop {
            // We must evaluate whole design until we process all 'events' for this time step.
            loop {
                top.eval_step();
                if !top
                    .vpi(|vpi| {
                        vpi.clear_eval_needed();
                        vpi.do_inertial_puts();
                        settle(vpi);
                        vpi.eval_needed()
                    })
                    .unwrap_or(false)
                {
                    break;
                }
            }
            // Run ReadWrite callback as we are done processing this eval step.
            let again = top
                .vpi(|vpi| {
                    vpi.call_cbs(CbReason::ReadWriteSynch);
                    vpi.do_inertial_puts();
                    settle(vpi);
                    vpi.eval_needed() || vpi.has_cbs(CbReason::ReadWriteSynch)
                })
                .unwrap_or(false);
            if !again {
                break;
            }
        }
        top.eval_end_step();
        // Call ReadOnly callbacks.
        top.vpi(|vpi| vpi.call_cbs(CbReason::ReadOnlySynch));

        // cocotb controls the clock inputs using cbAfterDelay so skip ahead to the next
        // registered callback.
        let next_cocotb = top.vpi(|vpi| vpi.next_deadline()).flatten();
        let next_timing = top.events_pending().then(|| top.next_time_slot());
        let next = match (next_cocotb, next_timing) {
            (None, None) => break, // no more callbacks or events: end the simulation now
            (Some(a), None) | (None, Some(a)) => a,
            (Some(a), Some(b)) => a.min(b),
        };
        ctx.set_time(next);
        top.vpi(|vpi| {
            // It should be called in the simulation cycle before everything else.
            vpi.call_cbs(CbReason::NextSimTime);
            settle(vpi);
            // Timed callbacks (e.g. a clock timer) run at the beginning of the time step.
            vpi.call_timed_cbs();
            settle(vpi);
        });
    }

    top.vpi(|vpi| vpi.call_cbs(CbReason::EndOfSimulation));
    top.final_();
    0
}
