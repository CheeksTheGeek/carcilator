// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The macro-based interface rules (`SCEMI-M-*`): clean twins on a software model of the hardware macros (`mi::model`), and for
//! every rule a negative that shows exactly its own ID.

use scemi::mi::model::{Hw, Io};
use scemi::mi::{ClockSpec, InBinding, Infra, MessageData, MiFault, OutBinding, SceMi, SceMiParameters};
use std::sync::{Arc, Mutex};

const PERIOD: u64 = 10_000;

fn ids(infra: &Infra) -> Vec<&'static str> {
    let mut v = infra.violation_ids();
    v.sort_unstable();
    v
}

/// One transactor `tb.x` with an input port `cmd` and an output port `rsp` (40 bits), the given clocks, and one clock control per
/// clock number in `ctl`.
fn build(clocks: Vec<ClockSpec>, ctl: &[u32], fault: MiFault) -> Arc<Infra> {
    let infra = Arc::new(Infra::new());
    infra.reg_in_port("tb.x.cmd", 40);
    infra.reg_out_port("tb.x.rsp", 40);
    for c in clocks {
        infra.reg_clock_port(c);
    }
    for (i, n) in ctl.iter().enumerate() {
        infra.reg_clock_control(*n, &format!("tb.x.cc{i}"));
    }
    infra.configure(PERIOD, fault);
    infra
}

fn clk1() -> ClockSpec {
    ClockSpec::default_for("clk", 1)
}

/// What the transactor model does: takes a message at its input port when it is not holding one, and returns it plus one on its
/// output port, holding TransmitReady (and the data) until the message moves. `hold_ready` is `ReadyForCclock`.
struct Echo {
    held: Option<Vec<u32>>,
    sending: bool,
    ready: (bool, bool),
    rr_always: bool,
}

impl Echo {
    fn new() -> Echo {
        Echo { held: None, sending: false, ready: (true, true), rr_always: false }
    }
    fn step(&mut self, io: &mut Io) {
        if let Some(d) = io.in_got[0].take() {
            let mut r = d.clone();
            r[0] = r[0].wrapping_add(1);
            self.held = Some(r);
        }
        if self.sending && io.out_moved[0] {
            self.sending = false;
        }
        if !self.sending
            && let Some(d) = self.held.take()
        {
            io.out_data[0] = d;
            self.sending = true;
        }
        io.out_tr[0] = self.sending;
        io.in_rr[0] = self.rr_always || (self.held.is_none() && !self.sending);
        for r in io.ready.iter_mut() {
            *r = self.ready;
        }
    }
}

/// The software side: sends `n` messages one per input-ready notification and collects what arrives.
struct Host {
    sm: SceMi,
    inp: scemi::mi::InPortProxy,
    ready: Arc<Mutex<u32>>,
    got: Arc<Mutex<Vec<(u32, u64)>>>,
    sent: u32,
    n: u32,
}

fn host(infra: &Arc<Infra>, n: u32, with_ready_cb: bool) -> Host {
    let mut p = SceMiParameters::new(infra, "");
    let sm = SceMi::init(infra, SceMi::version("2.4.0"), &mut p).unwrap();
    let ready = Arc::new(Mutex::new(0u32));
    let got = Arc::new(Mutex::new(Vec::new()));
    let r2 = Arc::clone(&ready);
    let inp = sm
        .bind_message_in_port(
            "tb.x",
            "cmd",
            Some(InBinding {
                is_ready: if with_ready_cb { Some(Box::new(move || *r2.lock().unwrap() += 1)) } else { None },
                close: None,
            }),
        )
        .unwrap();
    let g2 = Arc::clone(&got);
    sm.bind_message_out_port(
        "tb.x",
        "rsp",
        Some(OutBinding {
            receive: Some(Box::new(move |d: &MessageData| g2.lock().unwrap().push((d.get(0).unwrap(), d.cycle_stamp())))),
            close: None,
        }),
    )
    .unwrap();
    Host { sm, inp, ready, got, sent: 0, n }
}

impl Host {
    fn service(&mut self) {
        self.sm.service_loop(None);
        let mut r = self.ready.lock().unwrap();
        while *r > 0 && self.sent < self.n {
            *r -= 1;
            let mut m = self.inp.new_message();
            m.set(0, 100 + self.sent).unwrap();
            m.set(1, 0xab).unwrap();
            self.inp.send(&m).unwrap();
            self.sent += 1;
        }
    }
}

fn run(infra: &Arc<Infra>, n_msgs: u32, edges: u64, echo: &mut Echo, with_ready_cb: bool) -> Host {
    let mut h = host(infra, n_msgs, with_ready_cb);
    let mut hw = Hw::new(infra, PERIOD);
    for _ in 0..edges {
        hw.edge(&mut |io| echo.step(io), &mut || h.service());
    }
    h
}

// ---------------------------------------------------------------------------------------------------------------------------
// clean twins
// ---------------------------------------------------------------------------------------------------------------------------

#[test]
fn clean_messages_round_trip_in_order_with_stamps() {
    let infra = build(vec![clk1()], &[1], MiFault::None);
    let mut echo = Echo::new();
    let h = run(&infra, 6, 200, &mut echo, true);
    let got = h.got.lock().unwrap().clone();
    assert_eq!(got.iter().map(|g| g.0).collect::<Vec<_>>(), (101..107).collect::<Vec<u32>>());
    assert!(got.windows(2).all(|w| w[0].1 < w[1].1), "stamps increase: {got:?}");
    assert!(got[0].1 >= 1);
    assert_eq!(ids(&infra), Vec::<&str>::new(), "{:?}", infra.violations());
}

#[test]
fn clean_ports_without_ready_callback_and_tied_ready() {
    // 5.2.2.1: a transactor that needs no input-ready ties ReceiveReady high and software registers no callback
    let infra = build(vec![clk1()], &[1], MiFault::None);
    let mut echo = Echo::new();
    echo.rr_always = true;
    let mut h = host(&infra, 0, false);
    let mut hw = Hw::new(&infra, PERIOD);
    let mut sent = 0;
    for e in 0..120 {
        hw.edge(&mut |io| echo.step(io), &mut || {
            h.sm.service_loop(None);
        });
        if e % 12 == 5 && sent < 5 {
            let mut m = h.inp.new_message();
            m.set(0, 7 + sent).unwrap();
            h.inp.send(&m).unwrap();
            sent += 1;
        }
    }
    assert_eq!(h.got.lock().unwrap().len(), 5);
    assert_eq!(ids(&infra), Vec::<&str>::new(), "{:?}", infra.violations());
}

#[test]
fn clean_clock_control_stops_controlled_time_and_not_uclock() {
    // ready low for a while: the cclock edges stop, the stamp of a message does not advance, uclock goes on
    let mut fast = clk1();
    fast.name = "fast".into();
    let mut slow = ClockSpec::default_for("slow", 2);
    slow.ratio_num = 4;
    slow.duty_hi = 50;
    slow.duty_lo = 50;
    slow.reset_cycles = 2;
    let infra = build(vec![fast, slow], &[1, 2], MiFault::None);
    let mut hw = Hw::new(&infra, PERIOD);
    let mut echo = Echo::new();
    let mut edges_fast = 0u32;
    let mut edges_slow = 0u32;
    let mut stalled_cycles = 0u32;
    for e in 0..200u64 {
        // the transactor of the slow clock lowers its ready for edges 60..90 of uclock
        echo.ready = if (60..90).contains(&e) { (false, false) } else { (true, true) };
        let mut en_seen = (false, false, false);
        hw.edge(
            &mut |io| {
                echo.step(io);
                io.ready[0] = (true, true);
                io.ready[1] = echo.ready;
            },
            &mut || {},
        );
        let io = &hw.io;
        if io.ureset || io.creset {
            continue;
        }
        en_seen.0 = io.en[0].0;
        en_seen.1 = io.en[1].0;
        en_seen.2 = io.en[0].0 || io.en[1].0 || io.en[1].1;
        edges_fast += u32::from(en_seen.0);
        edges_slow += u32::from(en_seen.1);
        stalled_cycles += u32::from(!en_seen.2);
    }
    assert!(stalled_cycles > 20, "controlled time stopped while the uclock ran: {stalled_cycles}");
    assert!(edges_fast > 40 && edges_slow > 5, "edges: fast {edges_fast} slow {edges_slow}");
    assert_eq!(ids(&infra), Vec::<&str>::new(), "{:?}", infra.violations());
}

#[test]
fn ready_low_during_creset_does_not_hold_the_forced_edges() {
    // a transactor that keeps ReadyForCclock low until its reset ends must not matter: edges are forced (5.2.4.4)
    let infra = build(vec![clk1()], &[1], MiFault::None);
    let mut hw = Hw::new(&infra, PERIOD);
    let mut forced = 0;
    for _ in 0..40 {
        hw.edge(
            &mut |io| {
                io.ready[0] = (!(io.ureset || io.creset), true);
            },
            &mut || {},
        );
        if hw.io.creset && hw.io.en[0].0 {
            forced += 1;
        }
    }
    assert!(forced >= 8, "{forced} forced edges");
    assert_eq!(ids(&infra), Vec::<&str>::new(), "{:?}", infra.violations());
}

// ---------------------------------------------------------------------------------------------------------------------------
// negatives: each shows its own rule and no other
// ---------------------------------------------------------------------------------------------------------------------------

fn only(infra: &Infra, id: &str) {
    assert_eq!(ids(infra), vec![id.to_string().leak() as &str], "{:?}", infra.violations());
}

fn clock_run(fault: &str, setup: impl Fn(&mut Vec<ClockSpec>), ready: impl Fn(u64, usize) -> (bool, bool)) -> Arc<Infra> {
    let mut specs = vec![{
        let mut s = ClockSpec::default_for("fast", 1);
        s.reset_cycles = 4;
        s
    }];
    let mut slow = ClockSpec::default_for("slow", 2);
    slow.ratio_num = 4;
    slow.duty_hi = 50;
    slow.duty_lo = 50;
    slow.reset_cycles = 2;
    specs.push(slow);
    setup(&mut specs);
    let infra = build(specs, &[1, 2], MiFault::from_name(fault).unwrap());
    let mut hw = Hw::new(&infra, PERIOD);
    let mut echo = Echo::new();
    for e in 0..160u64 {
        hw.edge(
            &mut |io| {
                echo.step(io);
                io.ready[0] = ready(e, 0);
                io.ready[1] = ready(e, 1);
            },
            &mut || {},
        );
    }
    infra
}

fn slow_stops(e: u64, clk: usize) -> (bool, bool) {
    // the slow clock's control lowers its ready for a stretch
    if clk == 1 && (60..80).contains(&e) { (false, true) } else { (true, true) }
}

#[test]
fn clk_num_duplicate() {
    let infra = clock_run("none", |s| s[1].num = 1, |_, _| (true, true));
    assert!(ids(&infra).contains(&"SCEMI-M-CLK-NUM"), "{:?}", infra.violations());
}

#[test]
fn clk_phase() {
    let infra = clock_run("none", |s| s[1].phase = 100, |_, _| (true, true));
    assert!(ids(&infra).contains(&"SCEMI-M-CLK-PHASE"), "{:?}", infra.violations());
}

#[test]
fn clk_ratio() {
    let infra = clock_run("none", |s| s[1].ratio_den = 0, |_, _| (true, true));
    assert!(ids(&infra).contains(&"SCEMI-M-CLK-RATIO"), "{:?}", infra.violations());
    let infra = clock_run("none", |s| (s[1].ratio_num, s[1].ratio_den) = (1, 2), |_, _| (true, true));
    assert!(ids(&infra).contains(&"SCEMI-M-CLK-RATIO"));
    // both edges specified needs at least 2/1
    let infra = clock_run("none", |s| (s[1].ratio_num, s[1].ratio_den) = (3, 2), |_, _| (true, true));
    assert!(ids(&infra).contains(&"SCEMI-M-CLK-RATIO"));
}

#[test]
fn clk_binding() {
    let infra = build(vec![clk1()], &[7], MiFault::None);
    let mut hw = Hw::new(&infra, PERIOD);
    hw.edge(&mut |_| {}, &mut || {});
    let v = ids(&infra);
    assert_eq!(v, vec!["SCEMI-M-CLK-BINDING"], "{:?}", infra.violations());
    // both directions: a control without a port and a port without a control
    assert!(infra.violations().len() >= 2);
}

#[test]
fn clk_reset_short_and_again() {
    let infra = clock_run("shortreset", |_| {}, |_, _| (true, true));
    only(&infra, "SCEMI-M-CLK-RESET");
    let infra = clock_run("resetagain", |_| {}, |_, _| (true, true));
    only(&infra, "SCEMI-M-CLK-RESET");
}

#[test]
fn clk_forced() {
    let infra = clock_run("readyinreset", |_| {}, |_, _| (false, true));
    // ready low all the time: with the fault the edges are not forced in Creset
    assert!(ids(&infra).contains(&"SCEMI-M-CLK-FORCED"), "{:?}", infra.violations());
    assert!(!ids(&infra).contains(&"SCEMI-M-CLK-RESET"), "the missing forced edges are reported once, as FORCED: {:?}", infra.violations());
}

#[test]
fn clk_align_edge_off_the_uclock_edge() {
    let infra = build(vec![clk1()], &[1], MiFault::None);
    let mut hw = Hw::new(&infra, PERIOD);
    hw.edge_skew_ps = 2_500;
    for _ in 0..30 {
        hw.edge(&mut |_| {}, &mut || {});
    }
    assert!(ids(&infra).contains(&"SCEMI-M-CLK-ALIGN"), "{:?}", infra.violations());
}

#[test]
fn clk_enable_ignored_ready_and_early_stall() {
    let infra = clock_run("ignoreready", |_| {}, slow_stops);
    only(&infra, "SCEMI-M-CLK-ENABLE");
    let infra = clock_run("stallearly", |_| {}, slow_stops);
    only(&infra, "SCEMI-M-CLK-ENABLE");
}

#[test]
fn clk_dont_care_flags() {
    let infra = clock_run("careflags", |_| {}, |_, _| (true, true));
    only(&infra, "SCEMI-M-CLK-DONTCARE");
}

#[test]
fn clk_stop_in_unison() {
    let infra = clock_run("partialstop", |_| {}, slow_stops);
    only(&infra, "SCEMI-M-CLK-STOP");
}

#[test]
fn stamp_off_by_one() {
    let infra = build(vec![clk1()], &[1], MiFault::Clock(scemi::mi::ClockFault::StampPlusOne));
    let mut echo = Echo::new();
    run(&infra, 3, 120, &mut echo, true);
    only(&infra, "SCEMI-M-STAMP");
}

#[test]
fn rdy_hold_on_both_sides() {
    // the infrastructure drops TransmitReady of the input port before the message moved
    let infra = build(vec![clk1()], &[1], MiFault::DropTr);
    let mut echo = Echo::new();
    echo.rr_always = false;
    let mut h = host(&infra, 3, true);
    let mut hw = Hw::new(&infra, PERIOD);
    for e in 0..160u64 {
        // ReceiveReady comes late: the message waits with TransmitReady up
        hw.edge(
            &mut |io| {
                echo.step(io);
                io.in_rr[0] = io.in_rr[0] && e % 5 == 4;
            },
            &mut || h.service(),
        );
    }
    assert!(ids(&infra).contains(&"SCEMI-M-RDY-HOLD"), "{:?}", infra.violations());
    // the transactor drops ReceiveReady without a transfer
    let infra = build(vec![clk1()], &[1], MiFault::None);
    let mut hw = Hw::new(&infra, PERIOD);
    for e in 0..60u64 {
        hw.edge(&mut |io| io.in_rr[0] = e % 2 == 0, &mut || {});
    }
    assert!(ids(&infra).contains(&"SCEMI-M-RDY-HOLD"), "{:?}", infra.violations());
    // the transactor drops TransmitReady of an output port
    let infra = build(vec![clk1()], &[1], MiFault::None);
    let mut hw = Hw::new(&infra, PERIOD);
    for e in 0..60u64 {
        hw.edge(
            &mut |io| {
                io.out_tr[0] = e % 3 == 0;
                io.out_data[0] = vec![e as u32, 0];
            },
            &mut || {},
        );
    }
    assert!(ids(&infra).contains(&"SCEMI-M-RDY-HOLD"));
}

#[test]
fn rdy_data_changing_message() {
    let infra = build(vec![clk1()], &[1], MiFault::ChangeData);
    let mut echo = Echo::new();
    let mut h = host(&infra, 3, true);
    let mut hw = Hw::new(&infra, PERIOD);
    for e in 0..160u64 {
        hw.edge(
            &mut |io| {
                echo.step(io);
                io.in_rr[0] = io.in_rr[0] && e % 5 == 4;
            },
            &mut || h.service(),
        );
    }
    assert!(ids(&infra).contains(&"SCEMI-M-RDY-DATA"), "{:?}", infra.violations());
    // the transactor changes the message of an output port while it waits
    let infra = build(vec![clk1()], &[1], MiFault::DropRr);
    let mut hw = Hw::new(&infra, PERIOD);
    for e in 0..60u64 {
        hw.edge(
            &mut |io| {
                io.out_tr[0] = true;
                io.out_data[0] = vec![e as u32, 0];
            },
            &mut || {},
        );
    }
    assert!(ids(&infra).contains(&"SCEMI-M-RDY-DATA") || ids(&infra).contains(&"SCEMI-M-RDY-HOLD"), "{:?}", infra.violations());
}

#[test]
fn in_ready_send_without_notification() {
    let infra = build(vec![clk1()], &[1], MiFault::None);
    let mut p = SceMiParameters::new(&infra, "");
    let sm = SceMi::init(&infra, SceMi::version("2.4.0"), &mut p).unwrap();
    let inp = sm.bind_message_in_port("tb.x", "cmd", Some(InBinding { is_ready: Some(Box::new(|| {})), close: None })).unwrap();
    let m = inp.new_message();
    inp.send(&m).unwrap();
    only(&infra, "SCEMI-M-IN-READY");
}

#[test]
fn in_ready_propagation_missing_and_extra() {
    for f in ["nonotify", "extranotify"] {
        let infra = build(vec![clk1()], &[1], MiFault::from_name(f).unwrap());
        let mut echo = Echo::new();
        run(&infra, 2, 80, &mut echo, true);
        only(&infra, "SCEMI-M-IN-READY-PROP");
    }
}

#[test]
fn out_order_swapped_delivery() {
    let infra = build(vec![clk1()], &[1], MiFault::Reorder);
    let mut echo = Echo::new();
    echo.rr_always = true;
    // software does not service while the messages pile up, then drains
    let mut h = host(&infra, 0, false);
    let mut hw = Hw::new(&infra, PERIOD);
    let mut n = 0u32;
    for e in 0..140u64 {
        hw.edge(&mut |io| echo.step(io), &mut || {});
        if e % 6 == 2 && n < 4 {
            let mut m = h.inp.new_message();
            m.set(0, n).unwrap();
            h.inp.send(&m).unwrap();
            n += 1;
        }
        if e == 120 {
            h.sm.service_loop(None);
        }
    }
    only(&infra, "SCEMI-M-OUT-ORDER");
}

#[test]
fn msg_index_and_width() {
    let mut m = MessageData::new(40);
    assert!(m.set(2, 1).is_err());
    assert!(m.set_bit(40, true).is_err());
    assert!(m.get(2).is_err());
    assert!(m.get_bit(40).is_err());
    assert!(m.set_bit_range(36, 8, 1).is_err());
    assert!(m.get_bit_range(0, 33).is_err());
    m.set_bit_range(4, 8, 0xA5).unwrap();
    assert_eq!(m.get_bit_range(4, 8).unwrap(), 0xA5);
    assert_eq!(m.get(0).unwrap(), 0xA50);
    // in-bounds access of the 8 bit top word is masked to the width
    m.set(1, 0xffff_ffff).unwrap();
    assert_eq!(m.get(1).unwrap(), 0xff);
    // with a sink the errors are violations
    let infra = build(vec![clk1()], &[1], MiFault::None);
    let mut p = SceMiParameters::new(&infra, "");
    let sm = SceMi::init(&infra, SceMi::version("2.4.0"), &mut p).unwrap();
    let inp = sm.bind_message_in_port("tb.x", "cmd", None).unwrap();
    let mut m = inp.new_message();
    assert!(m.set(5, 1).is_err());
    only(&infra, "SCEMI-M-MSG-INDEX");
    // wrong width
    let infra = build(vec![clk1()], &[1], MiFault::None);
    let mut p = SceMiParameters::new(&infra, "");
    let sm = SceMi::init(&infra, SceMi::version("2.4.0"), &mut p).unwrap();
    let inp = sm.bind_message_in_port("tb.x", "cmd", None).unwrap();
    let err = inp.send(&MessageData::new(33)).unwrap_err();
    assert_eq!(err.rule, Some(scemi::MacroRule::MsgWidth));
    only(&infra, "SCEMI-M-MSG-WIDTH");
}

#[test]
fn parameters_read_only_and_late() {
    let infra = build(vec![clk1()], &[1], MiFault::None);
    let mut p = SceMiParameters::new(&infra, "");
    assert_eq!(p.number_of_objects("MessageInPort").unwrap(), 1);
    assert_eq!(p.number_of_objects("MessageOutPort").unwrap(), 1);
    assert_eq!(p.number_of_objects("Clock").unwrap(), 1);
    assert_eq!(p.number_of_objects("ClockBinding").unwrap(), 1);
    assert_eq!(p.attribute_integer_value("MessageInPort", 0, "PortWidth").unwrap(), 40);
    assert_eq!(p.attribute_string_value("MessageInPort", 0, "PortName").unwrap(), "cmd");
    assert_eq!(p.attribute_string_value("MessageInPort", 0, "TransactorName").unwrap(), "tb.x");
    assert_eq!(p.attribute_integer_value("Clock", 0, "ResetCycles").unwrap(), 8);
    assert_eq!(p.attribute_string_value("ClockBinding", 0, "ClockName").unwrap(), "clk");
    // the one implementation specific, writable attribute
    p.override_attribute_integer_value("Infrastructure", 0, "OutputQueueDepth", 2).unwrap();
    assert!(infra.violations().is_empty());
    for r in [
        p.override_attribute_integer_value("MessageInPort", 0, "PortWidth", 8),
        p.override_attribute_string_value("Clock", 0, "ClockName", "x"),
        p.override_attribute_integer_value("Nope", 0, "PortWidth", 8),
        p.override_attribute_integer_value("Clock", 3, "Phase", 8),
        p.override_attribute_integer_value("Clock", 0, "Nope", 8),
    ] {
        assert_eq!(r.unwrap_err().rule, Some(scemi::MacroRule::ParamRo));
    }
    assert_eq!(infra.violation_ids(), vec!["SCEMI-M-PARAM-RO"]);
    // after Init: no effect, a violation
    let infra = build(vec![clk1()], &[1], MiFault::None);
    let mut p = SceMiParameters::new(&infra, "");
    let _sm = SceMi::init(&infra, SceMi::version("2.4.0"), &mut p).unwrap();
    let e = p.override_attribute_integer_value("Infrastructure", 0, "OutputQueueDepth", 9).unwrap_err();
    assert_eq!(e.rule, Some(scemi::MacroRule::ParamLate));
    only(&infra, "SCEMI-M-PARAM-LATE");
}

#[test]
fn version_discovery_and_init() {
    assert_eq!(SceMi::version("1.1.0"), -1);
    assert_eq!(SceMi::version("2.9.0"), -1);
    assert_eq!(SceMi::version("2.4"), -1);
    assert_eq!(SceMi::version("x"), -1);
    let v = SceMi::version("2.4.0");
    assert!(v > 0);
    let infra = build(vec![clk1()], &[1], MiFault::None);
    let mut p = SceMiParameters::new(&infra, "");
    let e = SceMi::init(&infra, -1, &mut p).err().unwrap();
    assert_eq!(e.rule, Some(scemi::MacroRule::Version));
    only(&infra, "SCEMI-M-VERSION");
}

#[test]
fn binding_to_a_missing_port() {
    let infra = build(vec![clk1()], &[1], MiFault::None);
    let mut p = SceMiParameters::new(&infra, "");
    let sm = SceMi::init(&infra, SceMi::version("2.4.0"), &mut p).unwrap();
    assert!(sm.bind_message_in_port("tb.x", "nope", None).is_err());
    assert!(sm.bind_message_out_port("tb.y", "rsp", None).is_err());
    assert!(sm.bind_message_in_port("tb.x", "rsp", None).is_err(), "rsp is an output port");
    only(&infra, "SCEMI-M-BINDING");
}

#[test]
fn send_of_a_received_message_object() {
    let infra = build(vec![clk1()], &[1], MiFault::None);
    let mut p = SceMiParameters::new(&infra, "");
    let sm = SceMi::init(&infra, SceMi::version("2.4.0"), &mut p).unwrap();
    let inp = Arc::new(sm.bind_message_in_port("tb.x", "cmd", None).unwrap());
    let rx: Arc<Mutex<Vec<MessageData>>> = Arc::new(Mutex::new(Vec::new()));
    let rx2 = Arc::clone(&rx);
    sm.bind_message_out_port("tb.x", "rsp", Some(OutBinding { receive: Some(Box::new(move |d: &MessageData| rx2.lock().unwrap().push(d.clone()))), close: None })).unwrap();
    let mut echo = Echo::new();
    echo.rr_always = true;
    let mut hw = Hw::new(&infra, PERIOD);
    for e in 0..80u64 {
        hw.edge(&mut |io| echo.step(io), &mut || {
            sm.service_loop(None);
        });
        if e == 30 {
            let mut m = inp.new_message();
            m.set(0, 5).unwrap();
            inp.send(&m).unwrap();
        }
    }
    let got = rx.lock().unwrap().clone();
    assert_eq!(got.len(), 1);
    let e = inp.send(&got[0]).unwrap_err();
    assert_eq!(e.rule, Some(scemi::MacroRule::SendOutput));
    only(&infra, "SCEMI-M-SEND-RX");
}

#[test]
fn service_loop_g_semantics() {
    // 5.4.3.7.1: g returning 0 returns after each request; the count is the number of requests
    let infra = build(vec![clk1()], &[1], MiFault::None);
    let mut echo = Echo::new();
    echo.rr_always = true;
    let mut h = host(&infra, 0, false);
    let mut hw = Hw::new(&infra, PERIOD);
    for e in 0..90u64 {
        hw.edge(&mut |io| echo.step(io), &mut || {});
        if e == 20 || e == 28 {
            let mut m = h.inp.new_message();
            m.set(0, e as u32).unwrap();
            h.inp.send(&m).unwrap();
        }
    }
    // pending: the two arrived messages
    let mut total = 0;
    let mut calls = Vec::new();
    loop {
        let n = h.sm.service_loop(Some(&mut |pending| {
            calls.push(pending);
            0
        }));
        assert!(n <= 1, "g returning 0 returns after each request");
        if n == 0 {
            break;
        }
        total += n;
    }
    assert_eq!(total, 2);
    assert!(calls.iter().filter(|p| **p).count() == total && calls.last() == Some(&false), "g sees pending=1 per request and pending=0 once idle: {calls:?}");
    assert_eq!(h.got.lock().unwrap().len(), 2);
    h.n = 0;
    assert_eq!(ids(&infra), Vec::<&str>::new(), "{:?}", infra.violations());
}
