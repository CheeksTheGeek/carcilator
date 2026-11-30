// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Pipe behaviour end to end through the registry, the host API and the blocking layer: data shaping (nozzle and funnel), eom,
//! flush and autoflush, the three use models of 5.8.5.2 (deferred pipe, immediate pipe, fifo), notify callbacks with thresholds
//! and the thread-aware blocking calls of 5.8.4 driven by a simulated HDL side.

use scemi::host::{Cosim, HostPipe};
use scemi::pipe::{Dir, PipeCfg, State};
use scemi::{PipeHandle, World};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

fn cfg(dir: Dir, vis: u32, thr: Option<usize>, cap: usize) -> PipeCfg {
    let mut p = PipeCfg::new(dir);
    p.bytes_per_element = 1;
    p.payload_max_elements = 4;
    p.buffer_max_elements = Some(cap);
    p.visibility_mode = vis;
    p.notification_threshold = thr;
    p
}

fn setup(dir: Dir, vis: u32, thr: Option<usize>, cap: usize) -> (Arc<World>, PipeHandle) {
    let w = Arc::new(World::new());
    let h = w.hdl_register("tb.p", &cfg(dir, vis, thr, cap));
    w.start();
    (w, h)
}

#[test]
fn nozzle_returns_fewer_valid_elements_at_an_eom() {
    // 4.8.8.1.2 / 5.8.4.3.4: the consumer asks for 4 but only 3 elements were sent before the eom
    let (w, h) = setup(Dir::Input, 1, None, 16);
    w.c_try_send(h, 0, 3, &[1, 2, 3], true).unwrap();
    let mut out = [0u8; 4];
    let (got, eom) = w.hdl_try_receive(h, 0, 4, &mut out);
    assert_eq!((got, eom), (3, true));
    assert_eq!(&out[..3], &[1, 2, 3]);
    assert!(w.violations().is_empty());
}

#[test]
fn funnel_sees_the_eom_only_with_the_last_element() {
    // sent in one call with eom, read one element at a time
    let (w, h) = setup(Dir::Input, 1, None, 16);
    w.c_try_send(h, 0, 4, &[9, 8, 7, 6], true).unwrap();
    let mut out = [0u8; 1];
    let mut eoms = Vec::new();
    for _ in 0..4 {
        let (got, eom) = w.hdl_try_receive(h, 0, 1, &mut out);
        assert_eq!(got, 1);
        eoms.push((out[0], eom));
    }
    assert_eq!(eoms, [(9, false), (8, false), (7, false), (6, true)]);
    assert!(w.violations().is_empty());
}

#[test]
fn nozzle_collects_many_small_sends_until_the_eom() {
    let (w, h) = setup(Dir::Input, 1, None, 16);
    for i in 0..3u8 {
        w.c_try_send(h, 0, 1, &[10 + i], i == 2).unwrap();
    }
    let mut out = [0u8; 4];
    assert_eq!(w.hdl_try_receive(h, 0, 4, &mut out), (3, true));
    assert_eq!(&out[..3], &[10, 11, 12]);
}

#[test]
fn partial_try_send_keeps_the_accepted_elements_and_eom_goes_on_the_last() {
    // capacity 4: a 6 element message with eom is accepted in two calls; only the final element carries the eom
    let (w, h) = setup(Dir::Input, 1, None, 5);
    let data = [1u8, 2, 3, 4, 5, 6];
    let sent = w.c_try_send(h, 0, 6, &data, true).unwrap();
    assert_eq!(sent, 5);
    let mut out = [0u8; 8];
    assert_eq!(w.hdl_try_receive(h, 0, 4, &mut out), (4, false));
    let sent2 = w.c_try_send(h, 5, 1, &data, true).unwrap();
    assert_eq!(sent2, 1);
    assert_eq!(w.hdl_try_receive(h, 0, 4, &mut out), (2, true));
    assert_eq!(&out[..2], &[5, 6]);
    assert!(w.violations().is_empty());
}

#[test]
fn deferred_pipe_hides_data_until_filled_and_notifies_once() {
    // 5.8.5.2.1: cap 4, the producer sends 4 elements (still invisible), the next send fails and notifies the consumer
    let (w, h) = setup(Dir::Input, 2, None, 5);
    let hdl_notes = || w.take_hdl_notify(h);
    w.take_hdl_notify(h);
    w.c_try_send(h, 0, 4, &[1, 2, 3, 4], false).unwrap();
    assert_eq!(w.hdl_can_receive(h), 0, "deferred: nothing visible yet");
    assert!(!hdl_notes());
    assert_eq!(w.c_try_send(h, 0, 1, &[5], false).unwrap(), 1, "the fifth element still fits");
    assert_eq!(w.c_try_send(h, 0, 1, &[6], false).unwrap(), 0, "now full");
    assert!(hdl_notes(), "the failed send notifies the consumer");
    assert_eq!(w.hdl_can_receive(h), 5);
    let mut out = [0u8; 8];
    assert_eq!(w.hdl_try_receive(h, 0, 5, &mut out), (5, false));
    // emptied from Full/Pending Send: the producer is notified (the C side), the pipe is Empty/Buffering again
    assert!(w.c_notify_pending());
    assert_eq!(w.snapshot()[0].2, State::EmptyBuffering);
    assert!(w.violations().is_empty());
}

#[test]
fn deferred_pipe_flush_makes_the_data_visible() {
    let (w, h) = setup(Dir::Input, 2, None, 8);
    w.c_try_send(h, 0, 3, &[1, 2, 3], false).unwrap();
    assert_eq!(w.hdl_can_receive(h), 0);
    assert!(!w.c_try_flush(h).unwrap(), "non-empty: the flush is not done");
    assert!(w.c_in_flush_state(h).unwrap());
    assert!(w.take_hdl_notify(h), "the flush notifies the consumer");
    let mut out = [0u8; 4];
    assert_eq!(w.hdl_try_receive(h, 0, 3, &mut out), (3, false));
    assert!(w.c_try_flush(h).unwrap(), "empty now: the flush completes");
    assert!(!w.c_in_flush_state(h).unwrap());
    assert!(w.violations().is_empty());
}

#[test]
fn immediate_pipe_shows_data_at_once_and_notifies_only_on_pending() {
    let (w, h) = setup(Dir::Input, 1, None, 8);
    w.take_hdl_notify(h);
    w.c_try_send(h, 0, 2, &[1, 2], false).unwrap();
    assert_eq!(w.hdl_can_receive(h), 2, "immediate: visible at once");
    assert!(!w.take_hdl_notify(h), "no notify without a pending receive");
    let mut out = [0u8; 4];
    // the consumer asks for more than there is: pending receive, the producer is notified (immediate only)
    assert_eq!(w.hdl_try_receive(h, 0, 4, &mut out), (2, false));
    assert_eq!(w.snapshot()[0].2, State::EmptyPendingReceive);
    assert!(w.violations().is_empty());
}

#[test]
fn fifo_pipe_notifies_when_the_first_element_arrives() {
    // threshold 1, immediate: the consumer's pending receive is notified by the first element added (5.8.5.2.3)
    let (w, h) = setup(Dir::Input, 1, Some(1), 8);
    w.take_hdl_notify(h);
    let mut out = [0u8; 4];
    assert_eq!(w.hdl_try_receive(h, 0, 1, &mut out), (0, false));
    assert_eq!(w.snapshot()[0].2, State::EmptyPendingReceive);
    w.c_try_send(h, 0, 1, &[5], false).unwrap();
    assert!(w.take_hdl_notify(h));
    assert_eq!(w.snapshot()[0].2, State::FullBuffering);
    // the default threshold (BUFFER_MAX) would not have notified for one element
    let (w2, h2) = setup(Dir::Input, 1, None, 8);
    w2.take_hdl_notify(h2);
    let mut o = [0u8; 4];
    w2.hdl_try_receive(h2, 0, 1, &mut o);
    w2.c_try_send(h2, 0, 1, &[5], false).unwrap();
    assert!(!w2.take_hdl_notify(h2));
}

#[test]
fn autoflush_flushes_at_eom_and_set_returns_the_previous_setting() {
    let (w, h) = setup(Dir::Input, 1, None, 8);
    assert_eq!(w.set_eom_auto_flush(h, true), Ok(false));
    assert_eq!(w.set_eom_auto_flush(h, true), Ok(true));
    w.c_try_send(h, 0, 2, &[1, 2], false).unwrap();
    assert!(!w.c_in_flush_state(h).unwrap());
    w.c_try_send(h, 0, 1, &[3], true).unwrap();
    assert!(w.c_in_flush_state(h).unwrap(), "eom on an autoflush pipe enters the Flush state");
    // turning autoflush on later does not flush what is already there (5.8.4.3.3)
    let (w, h) = setup(Dir::Input, 1, None, 8);
    w.c_try_send(h, 0, 2, &[1, 2], true).unwrap();
    w.set_eom_auto_flush(h, true).unwrap();
    assert!(!w.c_in_flush_state(h).unwrap());
    w.c_try_send(h, 0, 1, &[3], true).unwrap();
    assert!(w.c_in_flush_state(h).unwrap(), "all 3 elements are flushed by the next eom send");
    assert!(w.violations().is_empty());
}

#[test]
fn initial_notify_tells_an_input_producer_it_may_send() {
    let (w, h) = setup(Dir::Input, 2, None, 8);
    let n = Arc::new(AtomicUsize::new(0));
    let n2 = Arc::clone(&n);
    let p = HostPipe::bind(&w, "tb.p").unwrap();
    p.on_notify(0, move || {
        n2.fetch_add(1, Ordering::SeqCst);
    });
    w.dispatch_c(h);
    assert_eq!(n.load(Ordering::SeqCst), 1, "empty at simulation start: one ok-to-send notify");
    w.dispatch_c(h);
    assert_eq!(n.load(Ordering::SeqCst), 1, "and no more without a transition");
}

#[test]
fn one_time_callback_with_threshold_fires_once_when_the_condition_holds() {
    // an output pipe: the callback wants 3 elements
    let (w, h) = setup(Dir::Output, 1, None, 8);
    let p = HostPipe::bind(&w, "tb.p").unwrap();
    let n = Arc::new(AtomicUsize::new(0));
    let n2 = Arc::clone(&n);
    p.on_notify(3, move || {
        n2.fetch_add(1, Ordering::SeqCst);
    });
    w.hdl_try_send(h, 0, 2, &[1, 2], false);
    w.dispatch_c(h);
    assert_eq!(n.load(Ordering::SeqCst), 0, "2 < 3 elements");
    w.hdl_try_send(h, 0, 1, &[3], false);
    w.dispatch_c(h);
    assert_eq!(n.load(Ordering::SeqCst), 1);
    w.hdl_try_send(h, 0, 1, &[4], false);
    w.dispatch_c(h);
    assert_eq!(n.load(Ordering::SeqCst), 1, "one-time: expired after the first call");
}

#[test]
fn callbacks_can_use_the_pipe_and_later_callbacks_see_the_effect() {
    // 5.8.5.3.3: a callback that empties the pipe is seen by the callbacks after it
    let (w, h) = setup(Dir::Output, 1, Some(1), 8);
    let p = HostPipe::bind(&w, "tb.p").unwrap();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let (p1, s1) = (p.clone(), Arc::clone(&seen));
    p.on_notify(0, move || {
        let mut out = [0u8; 8];
        let (n, _) = p1.try_receive(0, 4, &mut out).unwrap();
        s1.lock().unwrap().push(("drain", n));
    });
    let (p2, s2) = (p.clone(), Arc::clone(&seen));
    p.on_notify(0, move || {
        s2.lock().unwrap().push(("after", p2.can_receive().unwrap()));
    });
    // the pending receive of the C side makes the next HDL send notify it
    let mut out = [0u8; 8];
    p.try_receive(0, 1, &mut out).unwrap();
    w.hdl_try_send(h, 0, 2, &[1, 2], false);
    w.dispatch_c(h);
    assert_eq!(*seen.lock().unwrap(), [("drain", 2), ("after", 0)]);
}

// ---- blocking (thread-aware) calls, driven by a simulated HDL side

/// The HDL side of an input pipe: every `tick` it takes one element (if any) into `got`.
fn tick_consumer(w: &World, h: PipeHandle, got: &mut Vec<(u8, bool)>) {
    let mut out = [0u8; 1];
    let (n, eom) = w.hdl_try_receive(h, 0, 1, &mut out);
    if n == 1 {
        got.push((out[0], eom));
    }
}

#[test]
fn blocking_send_streams_more_than_the_pipe_holds_and_flush_waits_for_the_consumer() {
    let (w, h) = setup(Dir::Input, 1, None, 5);
    let mut cosim = Cosim::new(&w);
    cosim.spawn("producer", |ctx| {
        let p = ctx.pipe("tb.p").unwrap();
        let msg: Vec<u8> = (1..=40).collect();
        p.send(40, &msg, true).unwrap();
        p.flush().unwrap();
        p.send(2, &[200, 201], false).unwrap();
    });
    let mut got = Vec::new();
    for _ in 0..500 {
        cosim.run();
        w.dispatch_c(h);
        w.take_hdl_notify(h);
        tick_consumer(&w, h, &mut got);
        w.dispatch_c(h);
        if cosim.all_done() {
            break;
        }
    }
    assert!(cosim.all_done(), "blocked: {:?}", cosim.blocked());
    let fails = cosim.shutdown();
    assert!(fails.is_empty(), "{fails:?}");
    while w.hdl_can_receive(h) > 0 {
        tick_consumer(&w, h, &mut got);
    }
    let data: Vec<u8> = got.iter().map(|x| x.0).collect();
    let mut want: Vec<u8> = (1..=40).collect();
    want.extend([200, 201]);
    assert_eq!(data, want);
    // eom on element 40 (the end of the first message) and nowhere else
    let eoms: Vec<usize> = got.iter().enumerate().filter(|(_, x)| x.1).map(|(i, _)| i).collect();
    assert_eq!(eoms, [39]);
    assert!(w.violations().is_empty(), "{:?}", w.violations());
}

#[test]
fn blocking_receive_returns_on_eom_and_on_flush() {
    // an output pipe: the HDL side sends 5 elements with eom after the host asked for 8 (nozzle), then 3 more and a flush
    // (an eom alone notifies nobody on an immediate pipe with the default threshold; autoflush turns the eom into a flush)
    let (w, h) = setup(Dir::Output, 1, None, 16);
    w.set_eom_auto_flush(h, true).unwrap();
    let mut cosim = Cosim::new(&w);
    let res = Arc::new(Mutex::new(Vec::new()));
    let r2 = Arc::clone(&res);
    cosim.spawn("consumer", move |ctx| {
        let p = ctx.pipe("tb.p").unwrap();
        let mut out = [0u8; 8];
        let a = p.receive(8, &mut out).unwrap();
        r2.lock().unwrap().push((a, out[..a.0].to_vec()));
        let b = p.receive(8, &mut out).unwrap();
        r2.lock().unwrap().push((b, out[..b.0].to_vec()));
    });
    cosim.run();
    assert_eq!(cosim.blocked(), ["consumer"]);
    w.hdl_try_send(h, 0, 4, &[1, 2, 3, 4], false);
    w.hdl_try_send(h, 0, 1, &[5], true);
    w.dispatch_c(h);
    cosim.run();
    assert_eq!(res.lock().unwrap().len(), 1, "first receive ended by the eom");
    w.hdl_try_send(h, 0, 3, &[6, 7, 8], false);
    // not enough for 8 and no eom: still blocked until the flush
    w.dispatch_c(h);
    cosim.run();
    assert_eq!(res.lock().unwrap().len(), 1);
    assert!(!w.hdl_try_flush(h));
    w.dispatch_c(h);
    cosim.run();
    let r = res.lock().unwrap().clone();
    assert_eq!(r[0], ((5, true), vec![1, 2, 3, 4, 5]));
    assert_eq!(r[1], ((3, false), vec![6, 7, 8]));
    assert!(cosim.all_done());
    assert!(w.violations().is_empty(), "{:?}", w.violations());
}

#[test]
fn a_blocked_host_thread_is_abandoned_at_shutdown() {
    let (w, _h) = setup(Dir::Output, 1, None, 8);
    let mut cosim = Cosim::new(&w);
    cosim.spawn("stuck", |ctx| {
        let p = ctx.pipe("tb.p").unwrap();
        let mut out = [0u8; 2];
        let _ = p.receive(2, &mut out);
        unreachable!("never gets data");
    });
    cosim.run();
    assert_eq!(cosim.blocked(), ["stuck"]);
    // it is not resumed (it would reach the unreachable!) and shutdown does not wait for it
    assert!(cosim.shutdown().is_empty());
    assert_eq!(cosim.blocked(), ["stuck"]);
}

#[test]
fn a_host_thread_can_wait_for_simulation_time() {
    let (w, h) = setup(Dir::Input, 2, None, 8);
    let mut cosim = Cosim::new(&w);
    let seen = Arc::new(Mutex::new(Vec::new()));
    let s2 = Arc::clone(&seen);
    cosim.spawn("slow", move |ctx| {
        let p = ctx.pipe("tb.p").unwrap();
        for i in 0..3u8 {
            s2.lock().unwrap().push((ctx.time_ps(), i));
            p.send(1, &[i], false).unwrap();
            ctx.sleep_ps(1000);
        }
        p.flush().unwrap();
        s2.lock().unwrap().push((ctx.time_ps(), 99));
    });
    let mut out = [0u8; 1];
    let mut got = Vec::new();
    for t in (0..=6000u64).step_by(250) {
        w.set_time(t);
        cosim.run();
        w.dispatch_c(h);
        // deferred pipe: the elements stay invisible until the flush, whatever the time
        let (n, _) = w.hdl_try_receive(h, 0, 1, &mut out);
        if n == 1 {
            got.push((t, out[0]));
        }
        w.dispatch_c(h);
    }
    assert!(cosim.all_done(), "{:?}", cosim.blocked());
    let s = seen.lock().unwrap().clone();
    // the thread ran at time 0, then every 1000 ps (the service granularity here is 250 ps); the flush at 3000 completes when
    // the consumer has taken the third element (3500), the thread resumes at the next service
    assert_eq!(s, [(0, 0), (1000, 1), (2000, 2), (3750, 99)]);
    // all three elements became visible together, at the flush (after the third sleep)
    assert_eq!(got.iter().map(|x| x.1).collect::<Vec<_>>(), [0, 1, 2]);
    assert!(got.iter().all(|x| x.0 >= 3000), "{got:?}");
    assert!(w.violations().is_empty(), "{:?}", w.violations());
}

#[test]
fn a_panicking_host_thread_is_reported() {
    let (w, _h) = setup(Dir::Output, 1, None, 8);
    let mut cosim = Cosim::new(&w);
    cosim.spawn("bad", |_| panic!("host check failed"));
    cosim.run();
    let f = cosim.shutdown();
    assert_eq!(f, [("bad".to_string(), "host check failed".to_string())]);
}

#[test]
#[should_panic(expected = "not a host thread")]
fn blocking_call_outside_a_host_thread_panics_when_it_would_block() {
    let (w, _h) = setup(Dir::Output, 1, None, 8);
    let p = HostPipe::bind(&w, "tb.p").unwrap();
    let mut out = [0u8; 2];
    let _ = p.receive(2, &mut out);
}

#[test]
fn scheduling_is_deterministic() {
    // two producers on two pipes and one consumer each: the interleaving of the consumed elements is the same on every run
    let run = || {
        let w = Arc::new(World::new());
        let ha = w.hdl_register("tb.a", &cfg(Dir::Input, 1, None, 3));
        let hb = w.hdl_register("tb.b", &cfg(Dir::Input, 1, None, 3));
        w.start();
        let mut cosim = Cosim::new(&w);
        for (name, base) in [("tb.a", 0u8), ("tb.b", 100u8)] {
            cosim.spawn(name, move |ctx| {
                let p = ctx.pipe(name).unwrap();
                let msg: Vec<u8> = (base..base + 20).collect();
                p.send(20, &msg, true).unwrap();
            });
        }
        let mut trace = Vec::new();
        for _ in 0..200 {
            cosim.run();
            for h in [ha, hb] {
                w.dispatch_c(h);
                let mut o = [0u8; 1];
                let (n, _) = w.hdl_try_receive(h, 0, 1, &mut o);
                if n == 1 {
                    trace.push(o[0]);
                }
                w.dispatch_c(h);
            }
            if cosim.all_done() && w.hdl_can_receive(ha) == 0 && w.hdl_can_receive(hb) == 0 {
                break;
            }
        }
        cosim.shutdown();
        trace
    };
    let a = run();
    let b = run();
    assert_eq!(a.len(), 40);
    assert_eq!(a, b);
}
