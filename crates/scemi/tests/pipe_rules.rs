// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The pipe rules (`SCEMI-P-*`): a clean twin of a long mixed workload must show no violation in every visibility configuration,
//! and every rule has a negative that shows its own ID (and only the IDs listed for it).

use scemi::pipe::{Dir, Fault, PipeCfg};
use scemi::{PipeHandle, World};

#[derive(Clone, Copy, Debug)]
struct Conf {
    name: &'static str,
    vis: u32,
    thr: Option<usize>,
}

const CONFS: [Conf; 3] = [
    Conf { name: "immediate", vis: 1, thr: None },
    Conf { name: "fifo", vis: 1, thr: Some(1) },
    Conf { name: "deferred", vis: 2, thr: None },
];

fn cfg(dir: Dir, c: Conf) -> PipeCfg {
    let mut p = PipeCfg::new(dir);
    p.bytes_per_element = 2;
    p.payload_max_elements = 4;
    p.buffer_max_elements = Some(8);
    p.visibility_mode = c.vis;
    p.notification_threshold = c.thr;
    p
}

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        self.0 >> 33
    }
}

/// A deterministic mixed workload on one pipe: sends (with eom), flushes, receives of every size, queries.
fn workload(w: &World, h: PipeHandle, dir: Dir, steps: usize, seed: u64) {
    let mut rng = Rng(seed);
    let mut ctr = 0u8;
    let mut out = [0u8; 16];
    for _ in 0..steps {
        let op = rng.next() % 12;
        let n = 1 + (rng.next() % 4) as usize;
        match op {
            0..=4 => {
                let mut data = [0u8; 16];
                for b in data.iter_mut() {
                    ctr = ctr.wrapping_add(1);
                    *b = ctr;
                }
                let eom = rng.next().is_multiple_of(3);
                match dir {
                    Dir::Input => {
                        w.c_try_send(h, 0, n, &data, eom).unwrap();
                    }
                    Dir::Output => {
                        w.hdl_try_send(h, 0, n, &data, eom);
                    }
                }
            }
            5 => match dir {
                Dir::Input => {
                    w.c_try_flush(h).unwrap();
                }
                Dir::Output => {
                    w.hdl_try_flush(h);
                }
            },
            6..=9 => match dir {
                Dir::Input => {
                    w.hdl_try_receive(h, 0, n, &mut out);
                }
                Dir::Output => {
                    w.c_try_receive(h, 0, n, &mut out).unwrap();
                }
            },
            _ => match dir {
                Dir::Input => {
                    w.hdl_can_receive(h);
                    w.c_can_send(h).unwrap();
                }
                Dir::Output => {
                    w.c_can_receive(h).unwrap();
                    w.hdl_can_send(h);
                }
            },
        }
        w.dispatch_c(h);
        w.take_hdl_notify(h);
    }
    w.finish();
}

fn run(dir: Dir, c: Conf, fault: Option<Fault>, autoflush: bool) -> Vec<&'static str> {
    let w = World::new();
    let h = w.hdl_register("tb.p0", &cfg(dir, c));
    w.set_fault(h, fault);
    w.set_eom_auto_flush(h, autoflush).unwrap();
    workload(&w, h, dir, 600, 12345);
    w.violation_ids()
}

#[test]
fn clean_workload_has_no_violation_in_every_configuration_and_direction() {
    for dir in [Dir::Input, Dir::Output] {
        for c in CONFS {
            for af in [false, true] {
                let ids = run(dir, c, None, af);
                assert!(ids.is_empty(), "{dir:?} {} autoflush={af}: {ids:?}", c.name);
            }
        }
    }
}

fn expect_fault(fault: Fault, c: Conf, autoflush: bool, want: &[&str]) {
    let got = run(Dir::Input, c, Some(fault), autoflush);
    assert_eq!(got, want, "{fault:?} on {} (autoflush {autoflush})", c.name);
}

#[test]
fn data_order_rule() {
    expect_fault(Fault::SwapOrder, CONFS[0], false, &["SCEMI-P-ORDER"]);
    expect_fault(Fault::SwapOrder, CONFS[2], false, &["SCEMI-P-ORDER"]);
}

#[test]
fn dropped_element_shows_the_order_rule_and_its_consequences() {
    // a lost element shifts every later element against the checker's shadow: the order rule is the cause, the others follow
    for c in CONFS {
        let got = run(Dir::Input, c, Some(Fault::DropElement), false);
        assert!(got.contains(&"SCEMI-P-ORDER"), "{}: {got:?}", c.name);
    }
}

#[test]
fn eom_rules() {
    expect_fault(Fault::LoseEom, CONFS[0], false, &["SCEMI-P-EOM"]);
    expect_fault(Fault::EomEarly, CONFS[2], false, &["SCEMI-P-EOM"]);
    // running past an eom is a shaping error; the receive then also takes a different Figure 5.11 action than the eom-ended one
    expect_fault(Fault::IgnoreEomStop, CONFS[0], false, &["SCEMI-P-FIG511", "SCEMI-P-SHAPE"]);
}

#[test]
fn visibility_rules() {
    expect_fault(Fault::LeakDeferred, CONFS[2], false, &["SCEMI-P-DEFER-VIS", "SCEMI-P-FIG511"]);
    expect_fault(Fault::HideImmediate, CONFS[0], false, &["SCEMI-P-IMM-VIS"]);
}

#[test]
fn figure_511_rule() {
    for c in CONFS {
        expect_fault(Fault::NoNotify, c, false, &["SCEMI-P-FIG511"]);
        expect_fault(Fault::ExtraNotify, c, false, &["SCEMI-P-FIG511"]);
        expect_fault(Fault::WrongFlushState, c, false, &["SCEMI-P-FIG511"]);
    }
}

#[test]
fn flush_rules() {
    for c in CONFS {
        expect_fault(Fault::FlushEarly, c, false, &["SCEMI-P-FLUSH-DONE"]);
        expect_fault(Fault::NoAutoFlush, c, true, &["SCEMI-P-AUTOFLUSH"]);
    }
}

#[test]
fn capacity_rules() {
    expect_fault(Fault::OverCapacity, CONFS[0], false, &["SCEMI-P-CAPACITY", "SCEMI-P-FULL-ZERO"]);
}

// ---- API boundary rules

fn world_with_pipe(c: Conf, dir: Dir) -> (World, PipeHandle) {
    let w = World::new();
    let h = w.hdl_register("tb.p0", &cfg(dir, c));
    (w, h)
}

#[test]
fn config_rules() {
    let w = World::new();
    let mut c = cfg(Dir::Input, CONFS[0]);
    c.visibility_mode = 0;
    w.hdl_register("a", &c);
    assert_eq!(w.violation_ids(), ["SCEMI-P-CFG-VIS"]);
    w.take_violations();
    let mut c = cfg(Dir::Input, CONFS[0]);
    c.buffer_max_elements = Some(4);
    w.hdl_register("b", &c);
    assert_eq!(w.violation_ids(), ["SCEMI-P-CFG-BUF"]);
    w.take_violations();
    let mut c = cfg(Dir::Input, CONFS[0]);
    c.notification_threshold = Some(3);
    w.hdl_register("c", &c);
    assert_eq!(w.violation_ids(), ["SCEMI-P-CFG-THR"]);
    w.take_violations();
    let mut c = cfg(Dir::Input, CONFS[0]);
    c.bytes_per_element = 0;
    w.hdl_register("d", &c);
    assert_eq!(w.violation_ids(), ["SCEMI-P-CFG-GEOM"]);
    // clean twins: threshold 1 and BUFFER_MAX are both legal, deferred forces the threshold
    w.take_violations();
    for (i, t) in [Some(1), Some(8), None].into_iter().enumerate() {
        let mut c = cfg(Dir::Input, CONFS[2]);
        c.notification_threshold = t;
        w.hdl_register(&format!("ok{i}"), &c);
    }
    assert!(w.violations().is_empty());
}

#[test]
fn hdl_call_rules() {
    let (w, h) = world_with_pipe(CONFS[0], Dir::Input);
    assert!(w.hdl_check_call(h, 4, Some(0)));
    assert!(w.violations().is_empty());
    assert!(!w.hdl_check_call(h, 5, None));
    assert_eq!(w.violation_ids(), ["SCEMI-P-HDL-PAYLOAD"]);
    w.take_violations();
    assert!(w.hdl_check_call(h, 1, Some(1)));
    assert_eq!(w.violation_ids(), ["SCEMI-P-HDL-SYNC"]);
    // a clocked pipe accepts sync_control 1 and 2
    let w = World::new();
    let mut c = cfg(Dir::Input, CONFS[0]);
    c.clocked = true;
    let h = w.hdl_register("tb.clk", &c);
    assert!(w.hdl_check_call(h, 1, Some(1)));
    assert!(w.hdl_check_call(h, 1, Some(2)));
    assert!(w.violations().is_empty());
}

#[test]
fn argument_rules() {
    let (w, h) = world_with_pipe(CONFS[0], Dir::Input);
    assert!(w.c_try_send(h, 0, 0, &[0; 8], false).is_err());
    assert_eq!(w.violation_ids(), ["SCEMI-P-ARG-COUNT"]);
    w.take_violations();
    // 4 elements of 2 bytes need 8 bytes; offset 2 makes it 10
    assert!(w.c_try_send(h, 2, 4, &[0; 8], false).is_err());
    assert_eq!(w.violation_ids(), ["SCEMI-P-ARG-COUNT"]);
    w.take_violations();
    assert!(w.c_try_send(h, 0, 4, &[0; 8], false).is_ok());
    assert!(w.violations().is_empty());
}

#[test]
fn direction_rule() {
    let (w, h) = world_with_pipe(CONFS[0], Dir::Input);
    let mut out = [0u8; 8];
    assert!(w.c_try_receive(h, 0, 1, &mut out).is_err());
    assert_eq!(w.violation_ids(), ["SCEMI-P-DIR"]);
    let (w, h) = world_with_pipe(CONFS[0], Dir::Output);
    assert!(w.c_try_send(h, 0, 1, &[0; 2], false).is_err());
    assert_eq!(w.violation_ids(), ["SCEMI-P-DIR"]);
    assert!(w.c_try_flush(h).is_err());
    assert!(w.c_can_send(h).is_err());
}

#[test]
fn handle_rule() {
    let (w, h) = world_with_pipe(CONFS[0], Dir::Input);
    assert_eq!(w.c_handle("tb.p0"), Ok(h));
    assert!(w.violations().is_empty());
    assert!(w.c_handle("tb.nope").is_err());
    assert_eq!(w.violation_ids(), ["SCEMI-P-HANDLE"]);
    w.take_violations();
    assert!(w.get_depth(PipeHandle(99)).is_err());
    assert!(w.c_can_send(PipeHandle(0)).is_err());
    assert_eq!(w.violation_ids(), ["SCEMI-P-HANDLE"]);
}

#[test]
fn user_data_rule() {
    let (w, h) = world_with_pipe(CONFS[0], Dir::Input);
    assert_eq!(w.get_user_data(h, 5), 0);
    w.put_user_data(h, 5, 77).unwrap();
    assert_eq!(w.get_user_data(h, 5), 77);
    assert_eq!(w.get_user_data(h, 6), 0);
    assert!(w.violations().is_empty());
    assert!(w.put_user_data(h, 5, 0).is_err());
    assert_eq!(w.violation_ids(), ["SCEMI-P-USER-DATA"]);
    w.take_violations();
    assert!(w.put_user_data(PipeHandle(40), 5, 1).is_err());
    assert_eq!(w.violation_ids(), ["SCEMI-P-USER-DATA"]);
}

#[test]
fn callback_clear_rule() {
    let (w, h) = world_with_pipe(CONFS[0], Dir::Input);
    let cb = w.set_notify_callback(h, Box::new(|| {}), 0, 9).unwrap();
    assert_eq!(w.get_notify_context(cb), 9);
    w.clear_notify_callback(cb).unwrap();
    assert!(w.violations().is_empty());
    // already removed
    assert!(w.clear_notify_callback(cb).is_err());
    assert_eq!(w.violation_ids(), ["SCEMI-P-CB-CLEAR"]);
    w.take_violations();
    // never registered
    assert!(w.clear_notify_callback(scemi::CallbackHandle(4242)).is_err());
    assert_eq!(w.violation_ids(), ["SCEMI-P-CB-CLEAR"]);
    w.take_violations();
    // an expired one-time callback: threshold 1 on an input pipe fires at the first dispatch (room for 1)
    let cb = w.set_notify_callback(h, Box::new(|| {}), 1, 0).unwrap();
    w.dispatch_c(h);
    assert_eq!(w.get_notify_context(cb), 0);
    assert!(w.clear_notify_callback(cb).is_err());
    assert_eq!(w.violation_ids(), ["SCEMI-P-CB-CLEAR"]);
}

#[test]
fn callback_order_rule() {
    use std::sync::{Arc, Mutex};
    let log = Arc::new(Mutex::new(Vec::new()));
    for reverse in [false, true] {
        let (w, h) = world_with_pipe(CONFS[0], Dir::Input);
        log.lock().unwrap().clear();
        for i in 0..3 {
            let l = Arc::clone(&log);
            w.set_notify_callback(h, Box::new(move || l.lock().unwrap().push(i)), 0, 0).unwrap();
        }
        w.set_reverse_callbacks(reverse);
        w.start();
        w.dispatch_c(h);
        if reverse {
            assert_eq!(*log.lock().unwrap(), [2, 1, 0]);
            assert_eq!(w.violation_ids(), ["SCEMI-P-CB-ORDER"]);
        } else {
            assert_eq!(*log.lock().unwrap(), [0, 1, 2]);
            assert!(w.violations().is_empty());
        }
    }
}
