// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Scheduler loop: region nesting order and `--converge-limit` diagnostics.
//! Reference: `VerilatedEvalLoop::evalImpl` (`include/verilated.cpp:4154`).

use carcilator_rt::{Context, Model, Region, TriggerVec, eval_step};
use std::panic::{AssertUnwindSafe, catch_unwind};

#[derive(Default)]
struct Log {
    did_init: bool,
    log: Vec<String>,
    act_iters: u32,
    /// Remaining extra Active iterations to request (usize::MAX = never converge).
    act_loops: u32,
    stl_loops: u32,
    triggers: TriggerVec<1>,
}

impl Model for Log {
    fn did_init(&self) -> bool {
        self.did_init
    }
    fn set_did_init(&mut self, v: bool) {
        self.did_init = v;
    }
    fn eval_begin(&mut self, _: &mut Context) {
        self.log.push("begin".into());
    }
    fn eval_end(&mut self, _: &mut Context) {
        self.log.push("end".into());
    }
    fn eval_static(&mut self, _: &mut Context) {
        self.log.push("static".into());
    }
    fn eval_initial(&mut self, _: &mut Context) {
        self.log.push("initial".into());
    }
    fn eval_sample(&mut self, _: &mut Context) {
        self.log.push("sample".into());
    }
    fn eval_stl(&mut self, _: &mut Context, first: bool) -> bool {
        self.log.push(format!("stl first={first}"));
        if self.stl_loops > 0 {
            self.stl_loops -= 1;
            return true;
        }
        false
    }
    fn eval_ico(&mut self, _: &mut Context, first: bool) -> bool {
        self.log.push(format!("ico first={first}"));
        false
    }
    fn eval_act(&mut self, _: &mut Context) -> bool {
        self.log.push("act".into());
        self.act_iters += 1;
        self.triggers.set(3, true);
        if self.act_loops > 0 {
            self.act_loops -= 1;
            return true;
        }
        false
    }
    fn eval_inact(&mut self, _: &mut Context) -> bool {
        self.log.push("inact".into());
        false
    }
    fn eval_nba(&mut self, _: &mut Context) -> bool {
        self.log.push("nba".into());
        false
    }
    fn eval_obs(&mut self, _: &mut Context) -> bool {
        self.log.push("obs".into());
        false
    }
    fn eval_react(&mut self, _: &mut Context) -> bool {
        self.log.push("react".into());
        false
    }
    fn eval_postponed(&mut self, _: &mut Context) {
        self.log.push("postponed".into());
    }
    fn dump_triggers(&self, region: Region) -> String {
        match region {
            Region::Act => String::new(),
            _ => String::new(),
        }
    }
}

#[test]
fn region_order_first_and_later_steps() {
    let mut ctx = Context::for_test();
    let mut m = Log::default();
    eval_step(&mut m, &mut ctx);
    assert_eq!(
        m.log,
        [
            "begin",
            "static",
            "initial",
            "stl first=true",
            "sample",
            "ico first=true",
            "act",
            "inact",
            "nba",
            "obs",
            "react",
            "postponed",
            "end"
        ]
    );
    m.log.clear();
    eval_step(&mut m, &mut ctx);
    assert_eq!(m.log.first().map(String::as_str), Some("begin"));
    assert!(!m.log.iter().any(|l| l == "static" || l == "initial"));
}

#[test]
fn settle_iterates_with_first_flag() {
    let mut ctx = Context::for_test();
    let mut m = Log {
        stl_loops: 2,
        ..Log::default()
    };
    eval_step(&mut m, &mut ctx);
    let stl: Vec<&str> = m
        .log
        .iter()
        .filter(|l| l.starts_with("stl"))
        .map(String::as_str)
        .collect();
    assert_eq!(
        stl,
        ["stl first=true", "stl first=false", "stl first=false"]
    );
}

#[test]
fn converge_limit_message() {
    let mut ctx = Context::for_test();
    let mut m = Log {
        act_loops: u32::MAX,
        ..Log::default()
    };
    let r = catch_unwind(AssertUnwindSafe(|| eval_step(&mut m, &mut ctx)));
    assert!(r.is_err(), "non-converging Active region must abort");
    let out = String::from_utf8(ctx.captured().to_vec()).unwrap();
    assert_eq!(
        out,
        "%Error-DIDNOTCONVERGE: Active region did not converge after '--converge-limit' of 100 tries\nAborting...\n"
    );
    // 100 iterations were allowed, the 101st check failed.
    assert_eq!(m.act_iters, 100);
    assert!(ctx.got_error && ctx.got_finish);
}

#[test]
fn converge_limit_is_configurable_and_settle_message() {
    let mut ctx = Context::for_test();
    ctx.converge_limit = 3;
    let mut m = Log {
        stl_loops: u32::MAX,
        ..Log::default()
    };
    let _ = catch_unwind(AssertUnwindSafe(|| eval_step(&mut m, &mut ctx)));
    let out = String::from_utf8(ctx.captured().to_vec()).unwrap();
    assert!(
        out.starts_with(
            "%Error-DIDNOTCONVERGE: Settle region did not converge after '--converge-limit' of 3 tries\n"
        ),
        "{out}"
    );
}

#[test]
fn trigger_vec_ops() {
    let mut a = TriggerVec::<2>::new();
    assert!(!a.any());
    a.set(1, true);
    a.set(70, true);
    assert!(a.get(1) && a.get(70) && !a.get(2));
    assert_eq!(a.word(1), 1 << 6);
    let mut b = TriggerVec::<2>::new();
    b.set(1, true);
    let mut c = TriggerVec::<2>::new();
    c.and_not(&a, &b);
    assert!(!c.get(1) && c.get(70));
    c.this_or(&b);
    assert!(c.get(1));
    c.clear();
    assert!(!c.any());
}

#[test]
fn finish_and_stop_messages() {
    use carcilator_rt::FileLine;
    let mut ctx = Context::for_test();
    ctx.finish(FileLine::new("a.sv", 7));
    assert_eq!(ctx.captured(), b"- a.sv:7: Verilog $finish\n");
    assert!(ctx.got_finish && !ctx.got_error);
    // $stop after $finish is ignored (vl_stop early return).
    ctx.stop(FileLine::new("a.sv", 8));
    assert_eq!(ctx.captured(), b"- a.sv:7: Verilog $finish\n");
    let mut c2 = Context::for_test();
    let r = catch_unwind(AssertUnwindSafe(|| c2.stop(FileLine::new("b.sv", 9))));
    assert!(r.is_err());
    assert_eq!(
        String::from_utf8(c2.captured().to_vec()).unwrap(),
        "%Error: b.sv:9: Verilog $stop\nAborting...\n"
    );
}
