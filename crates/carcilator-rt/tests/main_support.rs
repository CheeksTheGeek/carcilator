// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! The generated-main loop against mock models; expected transcripts follow the C++ main
//! of `V3EmitCMain.cpp` (see the module docs of `main_support`).

use carcilator_rt::main_support::{
    BoundedRun, MainHooks, MainOptions, NoHooks, run_bounded, run_main_in,
};
use carcilator_rt::{Context, ContextRef, FileLine, VerilatedModel};
use std::cell::RefCell;
use std::rc::Rc;

/// `TIMING = true`: `initial begin #5; #10; #20 $finish; end`-like schedule (events at
/// 5, 15, 35). `TIMING = false`: finishes on the third eval.
struct Mock<const TIMING: bool> {
    ctx: ContextRef,
    name: String,
    finish_at: Option<u64>,
    events: Vec<u64>,
    evals: Rc<RefCell<Vec<u64>>>,
    finals: u32,
}

thread_local! {
    static LOG: Rc<RefCell<Vec<u64>>> = Rc::default();
}

impl<const T: bool> VerilatedModel for Mock<T> {
    const TIMING: bool = T;
    fn with_name(ctx: &ContextRef, name: &str) -> Self {
        Self {
            ctx: ctx.clone(),
            name: name.to_owned(),
            finish_at: Some(if T { 35 } else { 3 }),
            events: if T { vec![5, 15, 35] } else { vec![] },
            evals: LOG.with(Rc::clone),
            finals: 0,
        }
    }
    fn name(&self) -> &str {
        &self.name
    }
    fn model_name(&self) -> &str {
        "Vmock"
    }
    fn context(&self) -> &ContextRef {
        &self.ctx
    }
    fn eval_step(&mut self) {
        let t = self.ctx.time();
        self.evals.borrow_mut().push(t);
        self.events.retain(|&e| e > t);
        if Some(t) == self.finish_at {
            self.ctx
                .with(|c: &mut Context| c.finish(FileLine::new("t.sv", 7)));
        }
    }
    fn final_(&mut self) {
        self.finals += 1;
        self.ctx.with(|c| c.print(b"final\n"));
    }
    fn events_pending(&self) -> bool {
        !self.events.is_empty()
    }
    fn next_time_slot(&self) -> u64 {
        self.events[0]
    }
}

fn opts() -> MainOptions {
    MainOptions {
        args: Some(vec![]),
        ..MainOptions::default()
    }
}

fn fresh() -> (ContextRef, Rc<RefCell<Vec<u64>>>) {
    let ctx = ContextRef::for_test();
    let log = LOG.with(Rc::clone);
    log.borrow_mut().clear();
    (ctx, log)
}

#[test]
fn untimed_main_steps_time_by_one_until_finish() {
    let (ctx, log) = fresh();
    ctx.with(|c| c.quiet = true);
    assert_eq!(
        run_main_in::<Mock<false>, _>(&ctx, &opts(), &mut NoHooks),
        0
    );
    assert_eq!(*log.borrow(), [0, 1, 2, 3]);
    let out = String::from_utf8(ctx.take_captured()).unwrap();
    assert_eq!(out, "- t.sv:7: Verilog $finish\nfinal\n");
}

#[test]
fn timed_main_jumps_to_next_slot_and_stops_when_idle() {
    let (ctx, log) = fresh();
    ctx.with(|c| c.quiet = true);
    run_main_in::<Mock<true>, _>(&ctx, &opts(), &mut NoHooks);
    assert_eq!(*log.borrow(), [0, 5, 15, 35]);

    // No $finish and nothing scheduled: loop ends silently, final() still runs, exit 0.
    let (ctx, log) = fresh();
    ctx.with(|c| c.quiet = true);
    struct Never;
    impl MainHooks<Mock<true>> for Never {
        fn before_eval(&mut self, top: &mut Mock<true>) {
            top.finish_at = None;
        }
    }
    assert_eq!(run_main_in::<Mock<true>, _>(&ctx, &opts(), &mut Never), 0);
    assert_eq!(*log.borrow(), [0, 5, 15, 35]);
    assert_eq!(String::from_utf8(ctx.take_captured()).unwrap(), "final\n");
}

/// IEEE 1800-2023 20.2: the default diagnostic level 1 of a `$finish` prints the time but no statistics.
#[test]
fn summary_at_the_default_finish_level_has_no_statistics() {
    let (ctx, _) = fresh();
    run_main_in::<Mock<false>, _>(&ctx, &opts(), &mut NoHooks);
    let out = String::from_utf8(ctx.take_captured()).unwrap();
    assert!(out.contains("- Verilator: $finish at 4ps\n"), "{out}");
    assert!(!out.contains("walltime"), "{out}");
}

#[test]
fn summary_and_options() {
    let (ctx, _) = fresh();
    // level 2 (`--verilator-compat`): Verilator's full report
    ctx.with(|c| c.set_finish_level(2));
    let o = MainOptions {
        args: Some(vec!["+verilator+seed+7".into(), "+x=1".into()]),
        threads: 2,
        trace: true,
        ..opts()
    };
    run_main_in::<Mock<false>, _>(&ctx, &o, &mut NoHooks);
    let out = String::from_utf8(ctx.take_captured()).unwrap();
    assert!(
        out.contains("- S i m u l a t i o n   R e p o r t: Verilator"),
        "{out}"
    );
    assert!(out.contains("- Verilator: $finish at 4ps;"), "{out}");
    assert_eq!(ctx.rand_seed(), 7);
    assert_eq!(ctx.threads(), 2);
    assert!(ctx.with(|c| c.trace_ever_on));
}

#[test]
fn hooks_deadline_limits_next_time() {
    let (ctx, log) = fresh();
    ctx.with(|c| c.quiet = true);
    struct Dl;
    impl MainHooks<Mock<true>> for Dl {
        fn next_deadline(&mut self) -> Option<u64> {
            Some(2)
        }
    }
    // Deadline 2 is always "<= next slot", so time crawls only to 2 then stays: bound by
    // eval count to keep the test finite.
    let mut n = 0;
    struct Cap<'a>(&'a mut i32, Dl);
    impl MainHooks<Mock<true>> for Cap<'_> {
        fn before_eval(&mut self, top: &mut Mock<true>) {
            *self.0 += 1;
            if *self.0 > 3 {
                top.ctx.set_got_finish(true);
            }
        }
        fn next_deadline(&mut self) -> Option<u64> {
            self.1.next_deadline()
        }
    }
    run_main_in::<Mock<true>, _>(&ctx, &opts(), &mut Cap(&mut n, Dl));
    assert_eq!(*log.borrow(), [0, 2, 2, 2]);
}

#[test]
fn bounded_run_matches_driver_loop() {
    // clk toggles once per whole cycle; model finishes when time reaches 3.
    let (ctx, log) = fresh();
    ctx.with(|c| c.quiet = true);
    let mut top = Mock::<false>::with_name(&ctx, "top");
    let mut toggles = 0;
    let mut f = |_: &mut Mock<false>| toggles += 1;
    assert_eq!(
        run_bounded(&mut top, BoundedRun::default(), Some(&mut f)),
        0
    );
    assert_eq!(*log.borrow(), [0, 1, 2, 3]);
    assert_eq!(toggles, 4); // the iteration that finishes still toggles and advances time
    assert_eq!(top.finals, 1);
}

#[test]
fn bounded_run_without_finish_is_a_fatal_timeout() {
    let (ctx, _) = fresh();
    let mut top = Mock::<false>::with_name(&ctx, "top");
    top.finish_at = None;
    let mut f = |_: &mut Mock<false>| {};
    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        run_bounded(
            &mut top,
            BoundedRun {
                sim_time: 5,
                time_multiplier: 1,
            },
            Some(&mut f),
        )
    }));
    let err = r.unwrap_err();
    let msg = err.downcast_ref::<String>().unwrap();
    assert_eq!(
        msg,
        "%Error: main.rs:0: %Error: Timeout; never got a $finish"
    );
    assert!(ctx.got_error());
}
