// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Tests that pin each check of the checkers individually: a rule can be reported by several checks (a repeated direction error, a
//! visibility check on a receive and another on a query), and a test that only asks for the rule ID does not notice when one of them
//! is gone. Each test here names the message (or the call) of one check and the boundary of its limit. Found by the mutation run
//! (`tools/scemi/mutate.sh`, report in docs/ref/scemi/mutation.tsv).

use scemi::check::PipeChecker;
use scemi::mi::clock::{ClockMon, ClockSpec, CycleObs};
use scemi::mi::model::Hw;
use scemi::mi::{Infra, MessageData, MiFault, SceMi, SceMiParameters};
use scemi::pipe::{Action, Dir, Op, Pipe, PipeCfg, Side, State, Step};
use scemi::rules::{MacroRule, PipeRule, Violations};
use scemi::World;
use std::sync::Arc;

// ---- the world's C-side and HDL-side argument and direction checks, one report per call

fn world_with(dir: Dir) -> (World, scemi::PipeHandle) {
    let w = World::new();
    let mut c = PipeCfg::new(dir);
    c.bytes_per_element = 2;
    c.payload_max_elements = 4;
    c.buffer_max_elements = Some(8);
    c.visibility_mode = 1;
    let h = w.hdl_register("tb.p0", &c);
    (w, h)
}

#[test]
fn every_wrong_direction_call_is_reported_once() {
    let (w, h) = world_with(Dir::Input);
    let mut out = [0u8; 8];
    assert!(w.c_try_receive(h, 0, 1, &mut out).is_err());
    assert_eq!(w.take_violations().len(), 1);
    assert!(w.c_can_receive(h).is_err());
    assert_eq!(w.take_violations().len(), 1);
    let (w, h) = world_with(Dir::Output);
    assert!(w.c_try_send(h, 0, 1, &[0; 2], false).is_err());
    assert_eq!(w.take_violations().len(), 1);
    assert!(w.c_try_flush(h).is_err());
    assert_eq!(w.take_violations().len(), 1);
    assert!(w.c_can_send(h).is_err());
    assert_eq!(w.take_violations().len(), 1);
}

#[test]
fn argument_count_is_checked_on_receive_and_on_the_hdl_side() {
    let (w, h) = world_with(Dir::Output);
    let mut out = [0u8; 8];
    assert!(w.c_try_receive(h, 0, 0, &mut out).is_err());
    let v = w.take_violations();
    assert_eq!((v.len(), v[0].rule.id()), (1, "SCEMI-P-ARG-COUNT"));
    let (w, h) = world_with(Dir::Input);
    assert!(!w.hdl_check_call(h, 0, None), "num_elements 0 on the HDL side");
    assert_eq!(w.violation_ids(), ["SCEMI-P-ARG-COUNT"]);
    w.take_violations();
    assert!(w.hdl_check_call(h, 1, None));
    assert!(w.hdl_check_call(h, 4, None), "PAYLOAD_MAX_ELEMENTS itself is legal");
    assert!(w.violations().is_empty());
}

// ---- the pipe checker, step by step

fn pipe(vis: u32) -> Pipe {
    let mut c = PipeCfg::new(Dir::Input);
    c.bytes_per_element = 1;
    c.payload_max_elements = 4;
    c.buffer_max_elements = Some(8);
    c.visibility_mode = vis;
    Pipe::new(&c)
}

fn step(op: Op) -> Step {
    Step {
        op,
        who: Side::Producer,
        from: State::EmptyBuffering,
        to: State::EmptyBuffering,
        action: None,
        notify: None,
        req: 0,
        done: 0,
        count_before: 0,
        count_after: 0,
        payload: Vec::new(),
        eoms: Vec::new(),
        eom: false,
        auto: false,
        autoflush: false,
        flushed: false,
    }
}

#[test]
fn capacity_and_full_pipe_accept_boundaries() {
    let mut ck = PipeChecker::new("p", &pipe(1));
    let mut v = Violations::default();
    // 9 elements in a pipe of 8: one over, accepted although the pipe was full before
    let mut s = step(Op::TrySend);
    s.req = 1;
    s.done = 1;
    s.count_before = 8;
    s.count_after = 9;
    s.payload = vec![1];
    s.eoms = vec![false];
    ck.observe(&s, 10, &mut v);
    assert!(v.has(PipeRule::Capacity), "{:?}", v.all());
    assert!(v.has(PipeRule::FullZero), "{:?}", v.all());
    // a full pipe holding exactly its capacity is not over capacity
    let mut ck = PipeChecker::new("p", &pipe(1));
    let mut v = Violations::default();
    let mut s = step(Op::TrySend);
    s.req = 1;
    s.done = 0;
    s.count_before = 8;
    s.count_after = 8;
    ck.observe(&s, 10, &mut v);
    assert!(!v.has(PipeRule::Capacity) && !v.has(PipeRule::FullZero), "{:?}", v.all());
}

#[test]
fn autoflush_that_never_came() {
    let mut ck = PipeChecker::new("p", &pipe(1));
    let mut v = Violations::default();
    let mut s = step(Op::TrySend);
    s.req = 1;
    s.done = 1;
    s.count_after = 1;
    s.payload = vec![1];
    s.eoms = vec![true];
    s.eom = true;
    s.autoflush = true;
    ck.observe(&s, 10, &mut v);
    assert!(!v.has(PipeRule::AutoFlush));
    ck.finish(20, &mut v);
    assert!(v.all().iter().any(|x| x.msg.contains("never followed")), "{:?}", v.all());
}

#[test]
fn visibility_checks_on_receive_and_on_the_query() {
    // deferred: nothing may be received while the producer side is serviceable
    let mut ck = PipeChecker::new("p", &pipe(2));
    let mut v = Violations::default();
    let mut s = step(Op::TryReceive);
    s.who = Side::Consumer;
    s.req = 1;
    s.done = 1;
    s.count_before = 1;
    s.payload = vec![0];
    s.eoms = vec![false];
    ck.observe(&s, 10, &mut v);
    assert!(v.all().iter().any(|x| x.rule == PipeRule::DeferVis.into() && x.msg.contains("received in")), "{:?}", v.all());
    let mut v = Violations::default();
    let mut q = step(Op::CanReceive);
    q.who = Side::Consumer;
    q.done = 1;
    ck.observe(&q, 11, &mut v);
    assert!(v.all().iter().any(|x| x.rule == PipeRule::DeferVis.into() && x.msg.contains("can_receive")), "{:?}", v.all());
    // immediate: what the producer sent is visible
    let mut ck = PipeChecker::new("p", &pipe(1));
    let mut v = Violations::default();
    let mut s = step(Op::TrySend);
    s.req = 2;
    s.done = 2;
    s.count_after = 2;
    s.payload = vec![1, 2];
    s.eoms = vec![false, true];
    s.eom = true;
    ck.observe(&s, 10, &mut v);
    let mut r = step(Op::TryReceive);
    r.who = Side::Consumer;
    r.req = 2;
    r.done = 0;
    r.count_before = 2;
    let mut v = Violations::default();
    ck.observe(&r, 11, &mut v);
    assert!(v.all().iter().any(|x| x.rule == PipeRule::ImmVis.into() && x.msg.contains("only 0 were delivered")), "{:?}", v.all());
    let mut q = step(Op::CanReceive);
    q.who = Side::Consumer;
    q.done = 1;
    let mut v = Violations::default();
    ck.observe(&q, 12, &mut v);
    assert!(v.all().iter().any(|x| x.rule == PipeRule::ImmVis.into() && x.msg.contains("can_receive shows 1 of 2")), "{:?}", v.all());
    let _ = Action::Adds;
}

// ---- SceMiMessageData bounds and the version

#[test]
fn message_data_boundaries() {
    let mut m = MessageData::new(40);
    assert!(m.set_bit(39, true).is_ok() && m.set_bit(40, true).is_err());
    assert!(m.get_bit(39).unwrap() && m.get_bit(40).is_err());
    assert!(m.set(1, 1).is_ok() && m.set(2, 1).is_err());
    assert!(m.get(1).is_ok() && m.get(2).is_err());
    // ranges: 1 to 32 bits, ending at the width at the latest
    assert!(m.set_bit_range(0, 32, 0xffff_ffff).is_ok());
    assert!(m.set_bit_range(0, 33, 0).is_err());
    assert!(m.set_bit_range(0, 0, 0).is_err());
    assert!(m.set_bit_range(32, 8, 0xff).is_ok());
    assert!(m.set_bit_range(33, 8, 0xff).is_err());
    assert!(m.get_bit_range(0, 32).is_ok() && m.get_bit_range(0, 33).is_err());
    assert!(m.get_bit_range(32, 8).is_ok() && m.get_bit_range(33, 8).is_err());
    assert!(m.get_bit_range(0, 0).is_err());
    assert_eq!(m.get(1).unwrap(), 0xff);
}

#[test]
fn version_discovery_boundaries() {
    assert!(SceMi::version("2.0.0") > 0 && SceMi::version("2.4.99") > 0);
    assert_eq!(SceMi::version("2.5.0"), -1);
    assert_eq!(SceMi::version("2.4.100"), -1);
    assert_eq!(SceMi::version("3.0.0"), -1);
    assert_eq!(SceMi::version("2.-1.0"), -1);
}

// ---- the clock monitor and the message port checks, one check each

fn obs(creset: bool, ureset: bool) -> CycleObs {
    CycleObs { creset, ureset, ready: vec![(true, true)], en: vec![(false, false)], edge: vec![(false, false)] }
}

#[test]
fn reset_pattern_checks() {
    let mut mon = ClockMon::new(vec![ClockSpec::default_for("c", 1)]);
    let mut v = Violations::default();
    mon.observe(0, 0, &obs(true, true), &mut v);
    assert!(v.all().iter().any(|x| x.rule == MacroRule::ClkReset.into() && x.msg.contains("starts low")), "{:?}", v.all());
    let mut mon = ClockMon::new(vec![ClockSpec::default_for("c", 1)]);
    let mut v = Violations::default();
    mon.observe(0, 0, &obs(false, true), &mut v);
    let mut o = obs(true, true);
    o.edge = vec![(true, false)];
    mon.observe(1, 1, &o, &mut v);
    assert!(v.is_empty(), "{:?}", v.all());
    let mut o = obs(true, false);
    o.edge = vec![(true, false)];
    mon.observe(2, 2, &o, &mut v);
    assert!(v.all().iter().any(|x| x.rule == MacroRule::ClkReset.into() && x.msg.contains("Ureset fell while Creset")), "{:?}", v.all());
}

fn rig(fault: MiFault) -> (Arc<Infra>, Hw) {
    let infra = Arc::new(Infra::new());
    infra.reg_in_port("tb.x.cmd", 40);
    infra.reg_out_port("tb.x.rsp", 40);
    infra.reg_clock_port(ClockSpec::default_for("clk", 1));
    infra.reg_clock_control(1, "tb.x.cc");
    infra.configure(10_000, fault);
    let hw = Hw::new(&infra, 10_000);
    (infra, hw)
}

#[test]
fn point_of_alignment_edge_missing() {
    let (infra, mut hw) = rig(MiFault::None);
    hw.report_edges = false;
    for _ in 0..40 {
        hw.edge(&mut |_| {}, &mut || {});
    }
    assert!(infra.violations().iter().any(|v| v.msg.contains("point of alignment")), "{:?}", infra.violations());
}

#[test]
fn transmit_ready_removed_before_the_message_moved() {
    // ReceiveReady stays low, the message waits with TransmitReady up, the infrastructure drops it once
    let (infra, mut hw) = rig(MiFault::DropTr);
    let mut p = SceMiParameters::new(&infra, "");
    let sm = SceMi::init(&infra, SceMi::version("2.4.0"), &mut p).unwrap();
    let inp = sm.bind_message_in_port("tb.x", "cmd", None).unwrap();
    let mut sent = false;
    for e in 0..60u64 {
        hw.edge(&mut |_| {}, &mut || {});
        if e == 20 && !sent {
            sent = true;
            inp.send(&inp.new_message()).unwrap();
        }
    }
    assert!(infra.violations().iter().any(|v| v.msg.contains("TransmitReady was removed")), "{:?}", infra.violations());
    assert!(!infra.violations().iter().any(|v| v.msg.contains("ReceiveReady was removed")));
}

#[test]
fn infrastructure_receive_ready_removed_before_a_message_moved() {
    let (infra, mut hw) = rig(MiFault::DropRr);
    let mut p = SceMiParameters::new(&infra, "");
    let sm = SceMi::init(&infra, SceMi::version("2.4.0"), &mut p).unwrap();
    sm.bind_message_out_port("tb.x", "rsp", None).unwrap();
    for e in 0..80u64 {
        // one message moves at edge 20, then the transactor is idle
        hw.edge(
            &mut |io| {
                io.out_tr[0] = e == 19;
                io.out_data[0] = vec![1, 0];
            },
            &mut || {
                sm.service_loop(None);
            },
        );
    }
    assert!(infra.violations().iter().any(|v| v.msg.contains("infrastructure's ReceiveReady was removed")), "{:?}", infra.violations());
}

// ---- every error of the parameter and message data API is reported once, by its own check

#[test]
fn parameter_errors_are_each_reported() {
    let infra = Arc::new(Infra::new());
    infra.reg_in_port("tb.x.cmd", 40);
    let mut p = SceMiParameters::new(&infra, "");
    let mut once = |r: Result<(), scemi::mi::SceMiEc>| {
        assert!(r.is_err());
        let v = infra.take_violations();
        assert_eq!((v.len(), v[0].rule.id()), (1, "SCEMI-M-PARAM-RO"), "{v:?}");
    };
    once(p.attribute_integer_value("Nope", 0, "PortWidth").map(|_| ()));
    once(p.attribute_integer_value("MessageInPort", 3, "PortWidth").map(|_| ()));
    once(p.attribute_integer_value("MessageInPort", 0, "Nope").map(|_| ()));
    once(p.number_of_objects("Nope").map(|_| ()));
    once(p.attribute_integer_value("MessageInPort", 0, "PortName").map(|_| ()));
    once(p.attribute_string_value("MessageInPort", 0, "PortWidth").map(|_| ()));
    once(p.override_attribute_integer_value("MessageInPort", 0, "PortWidth", 1));
}

#[test]
fn binding_errors_are_each_reported() {
    let infra = Arc::new(Infra::new());
    infra.reg_in_port("tb.x.cmd", 40);
    infra.reg_out_port("tb.x.rsp", 40);
    let mut p = SceMiParameters::new(&infra, "");
    let sm = SceMi::init(&infra, SceMi::version("2.4.0"), &mut p).unwrap();
    assert!(sm.bind_message_in_port("tb.x", "nope", None).is_err());
    assert_eq!(infra.take_violations().len(), 1);
    assert!(sm.bind_message_out_port("tb.x", "nope", None).is_err());
    assert_eq!(infra.take_violations().len(), 1);
}

#[test]
fn message_index_errors_are_each_reported() {
    let infra = Arc::new(Infra::new());
    infra.reg_in_port("tb.x.cmd", 40);
    let mut p = SceMiParameters::new(&infra, "");
    let sm = SceMi::init(&infra, SceMi::version("2.4.0"), &mut p).unwrap();
    let inp = sm.bind_message_in_port("tb.x", "cmd", None).unwrap();
    let mut m = inp.new_message();
    let mut once = |r: bool| {
        assert!(r);
        let v = infra.take_violations();
        assert_eq!((v.len(), v[0].rule.id()), (1, "SCEMI-M-MSG-INDEX"), "{v:?}");
    };
    once(m.set(2, 0).is_err());
    once(m.set_bit(40, true).is_err());
    once(m.set_bit_range(33, 8, 0).is_err());
    once(m.get(2).is_err());
    once(m.get_bit(40).is_err());
    once(m.get_bit_range(33, 8).is_err());
}
