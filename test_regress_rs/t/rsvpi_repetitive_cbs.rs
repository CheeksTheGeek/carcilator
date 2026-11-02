// Port of t/t_vpi_repetitive_cbs.cpp (the non-VPI-library variant: its own `main`, callbacks
// compiled in). A cbValueChange callback walks through the states "not registered / active /
// active again / removed and re-registered / removed" once every 10 time units, driven by a
// cbAfterDelay callback that checks the previous step's call counts.
use crate::sim::CbId;
use crate::{CbReason, Check, Dut, Env, Vpi, WithVpi};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

const FILE: &str = "t_vpi_repetitive_cbs.cpp";

// CallbackState
const PRE_REGISTER: usize = 0;
const ACTIVE: usize = 1;
const REM_REREG_ACTIVE: usize = 3;
const POST_REMOVE: usize = 4;
const N_STATES: usize = 5;

/// `cbs_to_test` has the one entry `cbValueChange`.
const CBS_TO_TEST: usize = 1;

struct Shared {
    check: Rc<Check>,
    ctx: carcilator_rt::ContextRef,
    registered: RefCell<Option<CbId>>,
    callback_count: Cell<u32>,
    expected_count: Cell<u32>,
    called: Cell<bool>,
    expected_called: Cell<bool>,
    cb_iter: Cell<usize>,
    state_iter: Cell<usize>,
}

/// `register_cb`: bring the value-change callback to `next_state`; returns `__LINE__` on error.
fn register_cb(sh: &Rc<Shared>, vpi: &mut Vpi<'_>, next_state: usize) -> i32 {
    let count_h = vpi.var("t.count");
    if !sh.check.nz_result(FILE, 98, count_h.is_some()) {
        return 98;
    }
    let count_h = count_h.expect("checked");
    let mut make = |vpi: &mut Vpi<'_>| {
        let s2 = sh.clone();
        vpi.on_value_change(&count_h, move |_, _| {
            // the_callback
            s2.ctx.print("     The callback\n");
            s2.callback_count.set(s2.callback_count.get() + 1);
        })
    };
    match next_state {
        ACTIVE => {
            // `release()` frees the handle, the callback stays registered.
            *sh.registered.borrow_mut() = make(vpi);
        }
        REM_REREG_ACTIVE => {
            let old = sh.registered.borrow_mut().take();
            let ret = old.is_some_and(|cb| vpi.remove_cb(cb));
            if !sh.check.result(FILE, 130, i32::from(ret), 1) {
                return 130;
            }
            *sh.registered.borrow_mut() = make(vpi);
        }
        POST_REMOVE => {
            let old = sh.registered.borrow_mut().take();
            let ret = old.is_some_and(|cb| vpi.remove_cb(cb));
            if !sh.check.result(FILE, 144, i32::from(ret), 1) {
                return 144;
            }
        }
        _ => {}
    }
    0
}

fn test_callbacks(sh: &Rc<Shared>, vpi: &mut Vpi<'_>) -> i32 {
    // Check results from previous loop
    if !sh
        .check
        .result(FILE, 178, sh.callback_count.get(), sh.expected_count.get())
    {
        return 178;
    }
    if !sh.check.result(
        FILE,
        183,
        u8::from(sh.called.get()),
        u8::from(sh.expected_called.get()),
    ) {
        return 183;
    }
    // Update expected values based on state of callback in next time through main loop
    sh.expected_called.set(false);
    let next_state = (sh.state_iter.get() + 1) % N_STATES;
    if next_state != POST_REMOVE {
        // PRE_REGISTER, ACTIVE, ACTIVE_AGAIN, REM_REREG_ACTIVE: cb_will_be_called
        sh.expected_count.set(sh.expected_count.get() + 1);
        sh.expected_called.set(true);
    }
    let ret = register_cb(sh, vpi, next_state);
    if ret != 0 {
        return ret;
    }
    // Update iterators for next loop
    sh.state_iter.set(sh.state_iter.get() + 1);
    if sh.state_iter.get() == N_STATES {
        sh.cb_iter.set(sh.cb_iter.get() + 1);
        sh.state_iter.set(PRE_REGISTER);
    }
    // Re-register this cb for next time step
    if sh.cb_iter.get() != CBS_TO_TEST {
        let s2 = sh.clone();
        let h = vpi.after_delay(10, move |vpi, _| {
            test_callbacks(&s2, vpi);
        });
        sh.check.nz_result(FILE, 227, h.is_some());
    }
    ret
}

pub fn run<M: Dut>(env: &Env) -> i32 {
    let sim_time = 100u64;
    let ctx = env.new_ctx();
    let check = Rc::new(Check::new(&ctx));
    // Note null name - we're flattening it out
    let mut topp = M::with_name(&ctx, "");
    let sh = Rc::new(Shared {
        check: check.clone(),
        ctx: ctx.clone(),
        registered: RefCell::new(None),
        callback_count: Cell::new(0),
        expected_count: Cell::new(0),
        called: Cell::new(false),
        expected_called: Cell::new(false),
        cb_iter: Cell::new(0),
        state_iter: Cell::new(PRE_REGISTER),
    });

    // register_test_callback(nullptr)
    topp.vpi(|vpi| {
        let s2 = sh.clone();
        let h = vpi.after_delay(10, move |vpi, _| {
            test_callbacks(&s2, vpi);
        });
        check.nz_result(FILE, 268, h.is_some());
    })
    .expect("model built with --vpi");

    topp.eval();
    topp.set_bool("clk", false);
    ctx.time_inc(1);

    while ctx.time() < sim_time && !ctx.got_finish() {
        topp.eval();
        // cbValueChange is the only callback under test.
        let called = topp.vpi(|vpi| vpi.call_value_cbs()).unwrap_or(false);
        sh.called.set(called);
        // Always calling this so we can get code coverage on the Verilator debug routine
        // (VerilatedVpi::dumpCbs: debug output only, no counterpart).
        topp.vpi(|vpi| vpi.call_timed_cbs());

        let next_time = topp
            .vpi(|vpi| vpi.next_deadline())
            .flatten()
            .unwrap_or(u64::MAX);
        ctx.set_time(next_time);
        if next_time == u64::MAX && !ctx.got_finish() {
            ctx.print("*-* All Finished *-*\n");
            ctx.set_got_finish(true);
        }
        // Count updates on rising edge, so cycle through falling edge as well
        let clk = topp.get_bool("clk");
        topp.set_bool("clk", !clk);
        topp.eval();
        let clk = topp.get_bool("clk");
        topp.set_bool("clk", !clk);
    }

    if !ctx.got_finish() {
        env.fatal(&ctx, FILE, 389, "%Error: Timeout; never got a $finish");
    }
    topp.final_();
    0
}
