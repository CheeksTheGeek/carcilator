// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The power-state and wake scenarios (rules DP-W1 .. DP-W5, DP-R11) shared by the negative tests (`negatives.rs`) and the exact-limit suite (`pwr.rs`).

#![allow(dead_code)]

use dp::Rule;
use dp::aux::Req;
use dp::link::Link;
use dp::lt::SrcCfg;
use dp::lttpr::*;
use dp::ml::SstCfg;
use dp::sink::{SinkCfg, SinkFault};
use std::collections::BTreeSet;

pub const US: u64 = 1_000_000;
pub const MS: u64 = 1_000_000_000;
pub const WAKE_REQ_ADDR: u32 = 0x2211;

/// The knobs of one sleep / wake scenario.
#[derive(Clone)]
pub struct Sc {
    /// LTTPRs in the chain (0: none), the request of each in 10 ms units and its fault.
    pub lttprs: usize,
    pub lt_units: u8,
    pub lt_extra: u8,
    pub lt_fault: LttprFault,
    /// The time the DPRX needs to wake (us), its fault.
    pub need_us: u64,
    /// EXTENDED_DPRX_SLEEP_WAKE_TIMEOUT_REQUEST the DPRX reports (None: the code that covers `need_us`).
    pub req_code: Option<u8>,
    pub sink_fault: SinkFault,
    /// The value written to SET_POWER_STATE (2: D3, 5: D3 with the AUX block powered).
    pub sleep: u8,
    /// Read the DPRX / LTTPR wake requests before the sleep, and grant them.
    pub read_req: bool,
    pub grant_dprx: bool,
    pub grant_lt: bool,
    /// Wake attempts before the DPTX gives up (the DPTX then reads the capabilities: another transaction), the spacing of the attempts (us).
    pub tries: usize,
    pub spacing_us: u64,
    pub retrain: bool,
    /// How long the main link carries the stream after the wake (ms).
    pub run_ms: u64,
}

impl Default for Sc {
    fn default() -> Self {
        Sc {
            lttprs: 0,
            lt_units: 0,
            lt_extra: 0,
            lt_fault: LttprFault::None,
            need_us: 900,
            req_code: None,
            sink_fault: SinkFault::None,
            sleep: 2,
            read_req: false,
            grant_dprx: false,
            grant_lt: false,
            tries: 100,
            spacing_us: 450,
            retrain: true,
            run_ms: 1,
        }
    }
}

pub fn link(s: &Sc) -> Link {
    let mut l = Link::new(SinkCfg::default(), SstCfg { lanes: 4, ..Default::default() });
    l.sink.wake_need_ps = s.need_us * US;
    l.sink.fault = s.sink_fault;
    l.sink.init_caps();
    if let Some(c) = s.req_code {
        l.sink.mem[0x2211] = c;
    }
    if s.lttprs > 0 {
        let mut t = Lttpr::new(s.lttprs, SinkCfg::default());
        t.wake_units = s.lt_units;
        t.wake_extra = s.lt_extra;
        t.fault = s.lt_fault;
        l.lttpr = Some(t);
    }
    l.plug(100 * MS);
    l
}

/// Plug, read the capabilities, train, let the stream run.
pub fn up(s: &Sc) -> Link {
    let mut l = link(s);
    if s.lttprs > 0 {
        l.aux(&Req::native_read(CAP, 5));
    }
    l.aux(&Req::native_read(0, 16));
    let r = l.train(SrcCfg::default());
    assert!(r.ok, "training failed: {:?}", r.log);
    l.run_to(l.now + MS);
    l
}

/// Requests read and granted, then the sleep.
pub fn sleep(l: &mut Link, s: &Sc) {
    if s.read_req {
        l.aux(&Req::native_read(WAKE_REQ_ADDR, 1));
        if s.lttprs > 0 {
            l.aux(&Req::native_read(CAP + 5, 1));
        }
    }
    if s.grant_dprx {
        l.aux(&Req::native_write(0x119, &[1]));
    }
    if s.grant_lt {
        l.aux(&Req::native_write(CAP + 5, &[0x80]));
    }
    l.aux(&Req::native_write(0x600, &[s.sleep]));
    l.ml_off = true;
    l.run_to(l.now + 2 * MS);
}

/// The wake write with its retries; after `tries` unanswered attempts the DPTX turns to another transaction.
pub fn wake(l: &mut Link, s: &Sc) -> bool {
    for _ in 0..s.tries {
        if l.aux(&Req::native_write(0x600, &[1])).is_some() {
            return true;
        }
        l.run_to(l.now + s.spacing_us * US);
    }
    // turned to another transaction: later the DPTX wakes the DPRX properly (a long wait first, no spacing rule is involved)
    l.aux(&Req::native_read(0, 16));
    l.run_to(l.now + 3300 * US);
    for _ in 0..100 {
        if l.aux(&Req::native_write(0x600, &[1])).is_some() {
            return false;
        }
        l.run_to(l.now + s.spacing_us.max(450) * US);
    }
    false
}

/// The whole sequence: requests read and granted, the sleep, the wake with its retries, the retraining, the stream.
pub fn run(s: &Sc) -> BTreeSet<Rule> {
    let mut l = up(s);
    sleep(&mut l, s);
    wake(&mut l, s);
    if s.retrain {
        // the transmitter is switched on with the first training pattern
        let r = l.train(SrcCfg::default());
        assert!(r.ok, "retraining failed: {:?}", r.log);
    } else {
        l.ml_off = false;
    }
    l.run_to(l.now + s.run_ms * MS);
    l.finish();
    let r = l.chk.rules();
    if !r.is_empty() {
        eprintln!("{}", l.chk.viol.iter().map(|v| format!("{} t={} {}", v.rule.id(), v.t, v.msg)).collect::<Vec<_>>().join("\n"));
    }
    r
}

/// The rules reported for the scenario of a power rule.
pub fn neg(r: Rule) -> BTreeSet<Rule> {
    match r {
        Rule::PowerStateValue => {
            let mut l = up(&Sc::default());
            l.aux(&Req::native_write(0x600, &[3]));
            l.finish();
            l.chk.rules()
        }
        Rule::WakeRetry => run(&Sc { tries: 1, ..Default::default() }),
        Rule::WakeLatency => run(&Sc { sink_fault: SinkFault::WakeSlow, need_us: 3000, ..Default::default() }),
        Rule::WakeGrant => run(&Sc { grant_dprx: true, ..Default::default() }),
        Rule::LinkAfterWake => run(&Sc { retrain: false, run_ms: 3, ..Default::default() }),
        Rule::LttprWakeRequest => {
            let mut l = up(&Sc { lttprs: 2, lt_units: 5, lt_fault: LttprFault::BadWake, ..Default::default() });
            l.aux(&Req::native_read(CAP + 5, 1));
            l.finish();
            l.chk.rules()
        }
        _ => unreachable!("not a power rule"),
    }
}
