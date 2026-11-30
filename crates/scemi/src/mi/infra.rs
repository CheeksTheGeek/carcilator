// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The infrastructure side of the macro-based interface (5.2, 5.3): the registry of the macro instances the hardware reports at
//! elaboration, the per uclock edge engine (message port dual-ready handshakes, input-ready propagation, controlled clocks), the
//! monitors that check what the hardware side did, and the queues the software API (`api.rs`) works on.
//!
//! One edge `e` of the uclock goes through three steps, driven by the simulator glue (see `rtl/scemi/scemi_macros.sv`):
//!
//! 1. `sample_*` (at the edge): every macro instance reports the signal values it sees just before the edge;
//! 2. [`Infra::process`] (a quarter uclock later): the edge is evaluated once - handshakes completed, monitors run, events queued;
//!    then the host side runs (the glue calls the service loop of the host programs), then [`Infra::plan_next`] decides what the
//!    hardware shows at edge `e + 1` (the hardware reads it with `drive_*` at the falling uclock edge).
//!
//! No step depends on the order of the macro instances: samples come first, the evaluation is one call per edge.

use super::clock::{ClockEngine, ClockFault, ClockMon, ClockPlan, ClockSpec, CycleObs};
use super::data::{MessageData, SceMiEc, Sink, fail};
use crate::rules::{MacroRule, Violation, Violations};
use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard};

/// Faults of the infrastructure model (`+SCEMI_MI_FAULT=<name>`; the checker self test of a real run).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MiFault {
    None,
    Clock(ClockFault),
    /// No input-ready notification is propagated.
    NoNotify,
    /// A second notification for the same ReceiveReady.
    ExtraNotify,
    /// TransmitReady of an input port is dropped one edge after it was asserted without a transfer.
    DropTr,
    /// The infrastructure's ReceiveReady of an output port is dropped without a transfer.
    DropRr,
    /// Two output messages are delivered to software in swapped order.
    Reorder,
    /// An input message changes while TransmitReady is asserted and not yet taken.
    ChangeData,
}

impl MiFault {
    pub fn from_name(n: &str) -> Option<MiFault> {
        Some(match n {
            "none" => MiFault::None,
            "shortreset" => MiFault::Clock(ClockFault::ShortReset),
            "resetagain" => MiFault::Clock(ClockFault::ResetAgain),
            "readyinreset" => MiFault::Clock(ClockFault::ReadyInReset),
            "ignoreready" => MiFault::Clock(ClockFault::IgnoreReady),
            "stallearly" => MiFault::Clock(ClockFault::StallEarly),
            "partialstop" => MiFault::Clock(ClockFault::PartialStop),
            "careflags" => MiFault::Clock(ClockFault::CareFlags),
            "stampplus1" => MiFault::Clock(ClockFault::StampPlusOne),
            "nonotify" => MiFault::NoNotify,
            "extranotify" => MiFault::ExtraNotify,
            "droptr" => MiFault::DropTr,
            "droprr" => MiFault::DropRr,
            "reorder" => MiFault::Reorder,
            "changedata" => MiFault::ChangeData,
            _ => return None,
        })
    }
}

/// `SceMiMessageInPortBinding` (the `Context` pointer is whatever the closures capture).
#[derive(Default)]
pub struct InBinding {
    pub is_ready: Option<Box<dyn FnMut() + Send>>,
    pub close: Option<Box<dyn FnMut() + Send>>,
}

/// `SceMiMessageOutPortBinding`.
#[derive(Default)]
pub struct OutBinding {
    pub receive: Option<Box<dyn FnMut(&MessageData) + Send>>,
    pub close: Option<Box<dyn FnMut() + Send>>,
}

pub(crate) type Cb = Arc<Mutex<Box<dyn FnMut() + Send>>>;
pub(crate) type RecvCb = Arc<Mutex<Box<dyn FnMut(&MessageData) + Send>>>;

/// A service request of the software side (5.4.3.7): an input-ready notification or an arrived output message.
pub(crate) enum Event {
    Ready(usize),
    Message { port: usize, data: MessageData, move_edge: u64, seq: u64 },
}

struct InPort {
    path: String,
    transactor: String,
    name: String,
    width: u32,
    queue: VecDeque<Vec<u32>>,
    tr: bool,
    data: Vec<u32>,
    // samples of the current edge
    s: Option<(bool, bool, Vec<u32>)>, // (rr, tr seen, data seen)
    prev: Option<(bool, bool, Vec<u32>)>,
    prev_moved: bool,
    armed: bool,
    is_ready: Option<Cb>,
    close: Option<Cb>,
    outstanding: bool,
    bound: bool,
    dropped_once: bool,
}

struct OutPort {
    path: String,
    transactor: String,
    name: String,
    width: u32,
    rr: bool,
    s: Option<(bool, bool, Vec<u32>)>, // (tr seen, rr seen, data)
    prev: Option<(bool, bool, Vec<u32>)>,
    prev_moved: bool,
    pending: usize,
    next_seq: u64,
    deliver_seq: u64,
    receive: Option<RecvCb>,
    close: Option<Cb>,
    bound: bool,
}

struct ClockPortRt {
    spec: ClockSpec,
    creset_seen: Option<bool>,
}

struct Control {
    path: String,
    clock_num: u32,
    ready: (bool, bool),
    en: (bool, bool),
    ureset: bool,
    sampled: bool,
}

/// What a `SceMiClockPort` drives (read at the falling uclock edge).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClockDrive {
    pub creset: bool,
    pub ureset: bool,
    pub en_pos: bool,
    pub en_neg: bool,
    /// Cclock level after the next uclock edge (explicit duty cycle clocks).
    pub lvl_next: bool,
}

/// The public face of one infrastructure; [`Infra::global`] is the one of a simulator process.
pub struct Infra {
    inner: Mutex<Inner>,
    sink: Sink,
}

struct Inner {
    period_ps: u64,
    in_ports: Vec<InPort>,
    out_ports: Vec<OutPort>,
    clocks: Vec<ClockPortRt>,
    controls: Vec<Control>,
    engine: Option<ClockEngine>,
    mon: Option<ClockMon>,
    plan: Option<ClockPlan>,
    plans: Vec<ClockPlan>,
    next_plan: Option<ClockPlan>,
    events: VecDeque<Event>,
    last_processed: Option<u64>,
    last_planned: Option<u64>,
    edge: u64,
    t_ps: u64,
    fault: MiFault,
    out_depth: usize,
    initialised: bool,
    elab_done: bool,
    ureset_seen_low: bool,
    delivered_edge: u64,
    delivered_seq: Vec<u64>,
    reorder_done: bool,
    version_ok: bool,
    cycles_since_reset: u64,
    /// Physical cclock edges per uclock cycle (cycle of an edge: the uclock edge at or before it).
    edge_map: std::collections::HashMap<u64, Vec<(bool, bool)>>,
    /// Observations of the cycles the monitor has not seen yet (it runs one edge behind, once every edge of a cycle is in).
    pending_obs: VecDeque<(u64, u64, CycleObs)>,
    /// Cycle stamps of delivered messages, to be checked once the monitor has seen their cycle: (move edge, stamp, port, time).
    stamp_checks: Vec<(u64, u64, String, u64)>,
    host_wait: Option<Arc<dyn Fn() + Send + Sync>>,
}

static GLOBAL: Mutex<Option<Arc<Infra>>> = Mutex::new(None);

impl Default for Infra {
    fn default() -> Self {
        Infra::new()
    }
}

impl Infra {
    /// A fresh infrastructure (unit tests); the simulator glue uses [`Infra::global`].
    pub fn new() -> Infra {
        Infra {
            inner: Mutex::new(Inner {
                period_ps: 10_000,
                in_ports: Vec::new(),
                out_ports: Vec::new(),
                clocks: Vec::new(),
                controls: Vec::new(),
                engine: None,
                mon: None,
                plan: None,
                plans: Vec::new(),
                next_plan: None,
                events: VecDeque::new(),
                last_processed: None,
                last_planned: None,
                edge: 0,
                t_ps: 0,
                fault: MiFault::None,
                out_depth: 4,
                initialised: false,
                elab_done: false,
                ureset_seen_low: false,
                delivered_edge: 0,
                delivered_seq: Vec::new(),
                reorder_done: false,
                version_ok: true,
                cycles_since_reset: 0,
                edge_map: std::collections::HashMap::new(),
                pending_obs: VecDeque::new(),
                stamp_checks: Vec::new(),
                host_wait: None,
            }),
            sink: Arc::new(Mutex::new(Violations::default())),
        }
    }
    /// The process wide infrastructure.
    pub fn global() -> Arc<Infra> {
        let mut g = GLOBAL.lock().unwrap_or_else(|e| e.into_inner());
        Arc::clone(g.get_or_insert_with(|| Arc::new(Infra::new())))
    }
    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }
    pub(crate) fn sink(&self) -> Sink {
        Arc::clone(&self.sink)
    }
    fn viol(&self, rule: MacroRule, t: u64, who: &str, msg: String) {
        self.sink.lock().unwrap_or_else(|e| e.into_inner()).push(rule, t, who, msg);
    }

    /// The violations recorded so far (kept).
    pub fn violations(&self) -> Vec<Violation> {
        self.sink.lock().unwrap_or_else(|e| e.into_inner()).all().to_vec()
    }
    /// The violations recorded since the last call (removed).
    pub fn take_violations(&self) -> Vec<Violation> {
        self.sink.lock().unwrap_or_else(|e| e.into_inner()).take()
    }
    pub fn violation_ids(&self) -> Vec<&'static str> {
        self.sink.lock().unwrap_or_else(|e| e.into_inner()).ids()
    }

    /// Set the uclock period (ps) and the fault of the model; call before the first edge.
    pub fn configure(&self, period_ps: u64, fault: MiFault) {
        let mut g = self.lock();
        g.period_ps = period_ps;
        g.fault = fault;
    }
    /// A function the thread-aware host calls to wait for the next uclock edge (set by the glue).
    pub fn set_host_wait(&self, f: Arc<dyn Fn() + Send + Sync>) {
        self.lock().host_wait = Some(f);
    }
    pub(crate) fn host_wait(&self) -> Option<Arc<dyn Fn() + Send + Sync>> {
        self.lock().host_wait.clone()
    }

    // ------------------------------------------------------------------------------------------------------------------
    // registration (elaboration)
    // ------------------------------------------------------------------------------------------------------------------

    fn split_path(path: &str) -> (String, String) {
        match path.rsplit_once('.') {
            Some((t, p)) => (t.to_string(), p.to_string()),
            None => (String::new(), path.to_string()),
        }
    }

    /// A `SceMiMessageInPort` instance at hierarchical path `path`: the transactor is the enclosing instance, the port name the
    /// instance label (defined here, see README).
    pub fn reg_in_port(&self, path: &str, width: u32) -> usize {
        let mut g = self.lock();
        let (transactor, name) = Infra::split_path(path);
        g.in_ports.push(InPort {
            path: path.into(),
            transactor,
            name,
            width,
            queue: VecDeque::new(),
            tr: false,
            data: vec![0; width.div_ceil(32) as usize],
            s: None,
            prev: None,
            prev_moved: false,
            armed: true,
            is_ready: None,
            close: None,
            outstanding: false,
            bound: false,
            dropped_once: false,
        });
        g.in_ports.len() - 1
    }
    pub fn reg_out_port(&self, path: &str, width: u32) -> usize {
        let mut g = self.lock();
        let (transactor, name) = Infra::split_path(path);
        g.out_ports.push(OutPort {
            path: path.into(),
            transactor,
            name,
            width,
            rr: false,
            s: None,
            prev: None,
            prev_moved: false,
            pending: 0,
            next_seq: 0,
            deliver_seq: 0,
            receive: None,
            close: None,
            bound: false,
        });
        g.out_ports.len() - 1
    }
    /// A `SceMiClockPort`. Returns the index of the clock.
    pub fn reg_clock_port(&self, spec: ClockSpec) -> usize {
        let mut g = self.lock();
        g.clocks.push(ClockPortRt { spec, creset_seen: None });
        g.clocks.len() - 1
    }
    /// A `SceMiClockControl` instance of clock `clock_num` at `path`.
    pub fn reg_clock_control(&self, clock_num: u32, path: &str) -> usize {
        let mut g = self.lock();
        g.controls.push(Control { path: path.into(), clock_num, ready: (true, true), en: (false, false), ureset: true, sampled: false });
        g.controls.len() - 1
    }

    /// End of elaboration (the first edge): the checks of the infrastructure linker (5.2.4.1, 5.2.5.1) and the engines.
    fn finalize(&self, g: &mut Inner) {
        if g.elab_done {
            return;
        }
        g.elab_done = true;
        let t = g.t_ps;
        let mut seen: Vec<u32> = Vec::new();
        for c in &g.clocks {
            if seen.contains(&c.spec.num) {
                self.viol(MacroRule::ClkNum, t, &c.spec.name, format!("ClockNum {} is used by more than one SceMiClockPort (5.2.4.1)", c.spec.num));
            }
            seen.push(c.spec.num);
            for (r, m) in c.spec.validate() {
                self.viol(r, t, &c.spec.name, m);
            }
        }
        for ctl in &g.controls {
            if !g.clocks.iter().any(|c| c.spec.num == ctl.clock_num) {
                self.viol(MacroRule::ClkBinding, t, &ctl.path, format!("SceMiClockControl names ClockNum {} but no SceMiClockPort has it (5.2.5.1)", ctl.clock_num));
            }
        }
        for c in &g.clocks {
            if !g.controls.iter().any(|ctl| ctl.clock_num == c.spec.num) {
                self.viol(MacroRule::ClkBinding, t, &c.spec.name, format!("SceMiClockPort {} has no SceMiClockControl (5.2.5.1: at least one per clock)", c.spec.num));
            }
        }
        let mut specs: Vec<ClockSpec> = g.clocks.iter().map(|c| c.spec.clone()).collect();
        let mon_specs = specs.clone();
        // the implicit 1/1 controlled clock of 5.2.4 exists when no explicit one has that shape
        if !specs.iter().any(|s| s.ratio_num == 1 && s.ratio_den == 1 && s.duty_hi == 0 && s.reset_cycles >= 1) {
            specs.push(ClockSpec::default_for("implicit_1_1", u32::MAX));
        }
        let cf = if let MiFault::Clock(f) = g.fault { f } else { ClockFault::None };
        // a clock with an invalid spec would make the schedule meaningless: the elaboration error is the diagnosis
        let broken = specs.iter().any(|s| !s.validate().is_empty());
        if broken {
            for s in specs.iter_mut() {
                if !s.validate().is_empty() {
                    s.phase = 0;
                    s.ratio_num = s.ratio_num.max(2).max(s.ratio_den.max(1) * 2);
                    s.ratio_den = s.ratio_den.max(1);
                    if s.duty_hi == 0 && s.duty_lo == 0 {
                        s.duty_lo = 100;
                    }
                }
            }
        }
        let mon_specs_fixed: Vec<ClockSpec> = if broken { specs.iter().take(mon_specs.len()).cloned().collect() } else { mon_specs };
        g.engine = Some(ClockEngine::new(specs, cf));
        let mut mon = ClockMon::new(mon_specs_fixed);
        // a later clock port with an already used ClockNum is a linker error: the monitor leaves it out
        let nums: Vec<u32> = g.clocks.iter().map(|c| c.spec.num).collect();
        for (i, n) in nums.iter().enumerate() {
            if nums[..i].contains(n) {
                mon.ignore(i);
            }
        }
        g.mon = Some(mon);
        g.delivered_seq = vec![0; g.out_ports.len()];
    }

    // ------------------------------------------------------------------------------------------------------------------
    // samples (step 1)
    // ------------------------------------------------------------------------------------------------------------------

    /// `SceMiMessageInPort` at edge `e`: ReceiveReady, TransmitReady and Message as seen just before the edge.
    pub fn sample_in(&self, id: usize, rr: bool, tr_seen: bool, data: &[u32]) {
        let mut g = self.lock();
        let w = g.in_ports[id].width.div_ceil(32) as usize;
        g.in_ports[id].s = Some((rr, tr_seen, data.iter().copied().take(w).collect()));
    }
    pub fn sample_out(&self, id: usize, tr: bool, rr_seen: bool, data: &[u32]) {
        let mut g = self.lock();
        let w = g.out_ports[id].width.div_ceil(32) as usize;
        g.out_ports[id].s = Some((tr, rr_seen, data.iter().copied().take(w).collect()));
    }
    /// `SceMiClockControl`: ReadyForCclock, ReadyForCclockNegEdge, the enabled flags and Ureset as seen at the edge.
    pub fn sample_ctl(&self, id: usize, ready: (bool, bool), en: (bool, bool), ureset: bool) {
        let mut g = self.lock();
        let c = &mut g.controls[id];
        c.ready = ready;
        c.en = en;
        c.ureset = ureset;
        c.sampled = true;
    }
    /// `SceMiClockPort`: Creset as seen at the edge.
    pub fn sample_clock(&self, clock: usize, creset: bool) {
        self.lock().clocks[clock].creset_seen = Some(creset);
    }
    /// A physical edge of the Cclock output of clock `clock` at time `t_ps` (reported by the macro on every transition).
    /// An edge that is not at a uclock rising edge is a violation of 5.2.4.5 unless the don't care duty cycle excludes it.
    pub fn clock_edge(&self, clock: usize, t_ps: u64, rising: bool) {
        let mut g = self.lock();
        let first = g.period_ps / 2;
        let aligned = t_ps >= first && (t_ps - first).is_multiple_of(g.period_ps);
        let care = g.clocks[clock].spec.care();
        let active = match care {
            super::clock::Care::Both => true,
            super::clock::Care::PosOnly => rising,
            super::clock::Care::NegOnly => !rising,
        };
        if !aligned && active && t_ps > 0 {
            let name = g.clocks[clock].spec.name.clone();
            self.viol(MacroRule::ClkAlign, t_ps, &name, format!("{} edge of the cclock at {t_ps} ps is not on a uclock rising edge (5.2.4.5)", if rising { "rising" } else { "falling" }));
        }
        if t_ps < first {
            return;
        }
        let _ = aligned;
        let nclk = g.clocks.len();
        let cycle = (t_ps.saturating_sub(first)) / g.period_ps;
        let e = g.edge_map.entry(cycle).or_insert_with(|| vec![(false, false); nclk]);
        if rising {
            e[clock].0 = true;
        } else {
            e[clock].1 = true;
        }
    }

    // ------------------------------------------------------------------------------------------------------------------
    // step 2: evaluate edge e
    // ------------------------------------------------------------------------------------------------------------------

    /// Evaluate uclock edge `e` at time `t_ps` (the first caller of an edge does the work, later calls return at once).
    /// Returns true when this call evaluated the edge.
    pub fn process(&self, e: u64, t_ps: u64) -> bool {
        let mut g = self.lock();
        if g.last_processed.is_some_and(|l| l >= e) {
            return false;
        }
        g.last_processed = Some(e);
        g.edge = e;
        g.t_ps = t_ps;
        self.finalize(&mut g);
        let plan = g.plan.clone();
        let creset = plan.as_ref().is_some_and(|p| p.creset);
        let ureset_plan = plan.as_ref().map_or(true, |p| p.ureset);
        // ---- clock monitor
        let nclk = g.clocks.len();
        let mut ready = vec![(true, true); nclk];
        let mut en = vec![(false, false); nclk];
        for ctl in &g.controls {
            if let Some(i) = g.clocks.iter().position(|c| c.spec.num == ctl.clock_num) {
                ready[i] = (ready[i].0 && ctl.ready.0, ready[i].1 && ctl.ready.1);
                en[i] = (en[i].0 || ctl.en.0, en[i].1 || ctl.en.1);
            }
        }
        let creset_seen = g.clocks.iter().find_map(|c| c.creset_seen).unwrap_or(creset);
        let ureset_seen = g.controls.iter().find(|c| c.sampled).map_or(ureset_plan, |c| c.ureset);
        for c in g.clocks.iter_mut() {
            c.creset_seen = None;
        }
        let obs = CycleObs { creset: creset_seen, ureset: ureset_seen, ready, en, edge: Vec::new() };
        g.pending_obs.push_back((e, t_ps, obs));
        // the monitor sees cycle e - 1 now: every cclock edge reported at or after its uclock edge (also a late one) is in
        if g.pending_obs.len() >= 2 {
            self.monitor_one(&mut g);
        }
        if !ureset_seen {
            g.ureset_seen_low = true;
        }
        let stamp_fault = g.fault == MiFault::Clock(ClockFault::StampPlusOne);
        let stamp = plan.as_ref().map_or(0, |p| p.stamp) + u64::from(stamp_fault && !creset);
        let reset_active = ureset_seen;
        // ---- input ports
        for i in 0..g.in_ports.len() {
            self.process_in(&mut g, i, e, t_ps, reset_active);
        }
        // ---- output ports
        for i in 0..g.out_ports.len() {
            self.process_out(&mut g, i, e, t_ps, stamp);
        }
        true
    }

    fn monitor_one(&self, g: &mut Inner) {
        let nclk = g.clocks.len();
        let Some((pe, pt, mut pobs)) = g.pending_obs.pop_front() else { return };
        pobs.edge = g.edge_map.remove(&pe).unwrap_or_else(|| vec![(false, false); nclk]);
        let mut v = Violations::default();
        if let Some(mon) = g.mon.as_mut() {
            mon.observe(pe, pt, &pobs, &mut v);
        }
        for x in v.take() {
            self.viol_rule(x);
        }
        let checks = std::mem::take(&mut g.stamp_checks);
        for (me, stamp, who, t) in checks {
            if me > pe {
                g.stamp_checks.push((me, stamp, who, t));
                continue;
            }
            let exp = g.mon.as_ref().map(|m| m.expected_stamp(me));
            if let Some(exp) = exp
                && exp != stamp
            {
                self.viol(MacroRule::Stamp, t, &who, format!("cycle stamp {stamp} but {exp} 1/1 cycles had passed (5.4.5.2)"));
            }
        }
    }

    /// End of the run: the monitor sees the cycles still waiting for their edges.
    pub fn flush(&self) {
        let mut g = self.lock();
        while !g.pending_obs.is_empty() {
            self.monitor_one(&mut g);
        }
    }

    fn viol_rule(&self, v: Violation) {
        if let crate::rules::Rule::Macro(r) = v.rule {
            self.viol(r, v.t, &v.who, v.msg);
        }
    }

    fn process_in(&self, g: &mut Inner, i: usize, e: u64, t: u64, in_reset: bool) {
        let fault = g.fault;
        let p = &mut g.in_ports[i];
        let (rr, tr_seen, data_seen) = p.s.take().unwrap_or((false, p.tr, p.data.clone()));
        let who = p.path.clone();
        // dual-ready monitor (5.2.1 notes)
        if let Some((prr, ptr, pdata)) = p.prev.clone() {
            let moved_prev = prr && ptr;
            if ptr && !moved_prev && !tr_seen {
                self.viol(MacroRule::RdyHold, t, &who, "TransmitReady was removed before the message moved".into());
            }
            if prr && !moved_prev && !rr {
                self.viol(MacroRule::RdyHold, t, &who, "ReceiveReady was removed before a message moved".into());
            }
            if ptr && !moved_prev && tr_seen && pdata != data_seen {
                self.viol(MacroRule::RdyData, t, &who, "the message changed while TransmitReady was asserted and not yet taken".into());
            }
        }
        let moved = p.tr && rr;
        if moved {
            p.queue.pop_front();
        }
        // input-ready propagation (5.2.2.2)
        if !in_reset && p.armed && rr {
            p.armed = false;
            if p.is_ready.is_some() {
                let expected = true;
                let post = expected && fault != MiFault::NoNotify;
                if post {
                    g.events.push_back(Event::Ready(i));
                    if fault == MiFault::ExtraNotify {
                        g.events.push_back(Event::Ready(i));
                    }
                } else {
                    self.viol(MacroRule::InReadyProp, t, &who, "no input-ready notification for the first edge with ReceiveReady asserted".into());
                }
            }
        }
        let p = &mut g.in_ports[i];
        if moved {
            p.armed = true;
        }
        if g.fault == MiFault::ExtraNotify && p.is_ready.is_some() {
            // a second notification must be seen by the monitor as extra: it is posted above, the check is here
            let extra = g.events.iter().filter(|ev| matches!(ev, Event::Ready(x) if *x == i)).count();
            if extra > 1 {
                self.viol(MacroRule::InReadyProp, t, &who, "a second input-ready notification for one ReceiveReady (5.2.2.2)".into());
                // drop the surplus so the software sees one
                let mut seen = 0;
                g.events.retain(|ev| {
                    if matches!(ev, Event::Ready(x) if *x == i) {
                        seen += 1;
                        seen <= 1
                    } else {
                        true
                    }
                });
            }
        }
        let p = &mut g.in_ports[i];
        p.prev = Some((rr, p.tr, data_seen));
        p.prev_moved = moved;
        let _ = e;
    }

    fn process_out(&self, g: &mut Inner, i: usize, e: u64, t: u64, stamp: u64) {
        let fault = g.fault;
        let p = &mut g.out_ports[i];
        let (tr, rr_seen, data) = p.s.take().unwrap_or((false, p.rr, vec![0; p.width.div_ceil(32) as usize]));
        let who = p.path.clone();
        if let Some((ptr, prr, pdata)) = p.prev.clone() {
            let moved_prev = ptr && prr;
            if ptr && !moved_prev && !tr {
                self.viol(MacroRule::RdyHold, t, &who, "TransmitReady was removed before the message moved".into());
            }
            if prr && !moved_prev && !rr_seen {
                self.viol(MacroRule::RdyHold, t, &who, "the infrastructure's ReceiveReady was removed before a message moved".into());
            }
            if ptr && !moved_prev && tr && pdata != data {
                self.viol(MacroRule::RdyData, t, &who, "the message changed while TransmitReady was asserted and not yet taken".into());
            }
        }
        let moved = tr && p.rr;
        p.prev = Some((tr, p.rr, data.clone()));
        p.prev_moved = moved;
        if moved {
            let seq = p.next_seq;
            p.next_seq += 1;
            p.pending += 1;
            let msg = MessageData::from_words(p.width, &data, stamp);
            g.events.push_back(Event::Message { port: i, data: msg, move_edge: e, seq });
            if fault == MiFault::Reorder && !g.reorder_done && g.events.len() >= 2 {
                // swap the last two events of different... of any two messages
                let n = g.events.len();
                if matches!((&g.events[n - 1], &g.events[n - 2]), (Event::Message { .. }, Event::Message { .. })) {
                    g.events.swap(n - 1, n - 2);
                    g.reorder_done = true;
                }
            }
        }
    }

    // ------------------------------------------------------------------------------------------------------------------
    // step 2b: decide edge e + 1
    // ------------------------------------------------------------------------------------------------------------------

    /// Decide what the hardware shows at edge `e + 1` (call after the host side ran for edge `e`).
    pub fn plan_next(&self, e: u64) {
        let mut g = self.lock();
        if g.last_planned.is_some_and(|l| l >= e + 1) {
            return;
        }
        self.finalize(&mut g);
        g.last_planned = Some(e + 1);
        // clock plan for edge e + 1
        let n = g.engine.as_ref().map_or(0, |en| en.specs().len());
        let mut gate = vec![(true, true); n];
        let nclk = g.clocks.len();
        for ctl in &g.controls {
            if let Some(i) = g.clocks.iter().position(|c| c.spec.num == ctl.clock_num)
                && i < nclk
            {
                gate[i] = (gate[i].0 && ctl.ready.0, gate[i].1 && ctl.ready.1);
            }
        }
        let plan = {
            let eng = g.engine.as_mut().expect("engine");
            eng.plan(e + 1, &|i| gate.get(i).copied().unwrap_or((true, true)))
        };
        g.plans.push(plan.clone());
        g.next_plan = Some(plan);
        // message ports
        let depth = g.out_depth;
        let fault = g.fault;
        for p in g.in_ports.iter_mut() {
            let front = p.queue.front().cloned();
            match front {
                Some(d) => {
                    if fault == MiFault::DropTr && p.tr && !p.prev_moved && !p.dropped_once {
                        // asserted at the previous edge and not taken: drop it once
                        p.dropped_once = true;
                        p.tr = false;
                    } else {
                        if fault == MiFault::ChangeData && p.tr && !p.prev_moved && !p.dropped_once && !d.is_empty() {
                            p.dropped_once = true;
                            let mut d2 = d.clone();
                            d2[0] ^= 1;
                            p.data = d2;
                        } else {
                            p.data = d;
                        }
                        p.tr = true;
                    }
                }
                None => p.tr = false,
            }
        }
        for p in g.out_ports.iter_mut() {
            let rr = p.pending < depth;
            p.rr = if fault == MiFault::DropRr && p.rr && p.deliver_seq == 1 && !p.prev_moved { false } else { rr };
        }
        // the plan becomes visible to `process` of the next edge
        let np = g.next_plan.take();
        g.plan = np;
    }

    // ------------------------------------------------------------------------------------------------------------------
    // what the hardware reads (falling uclock edge)
    // ------------------------------------------------------------------------------------------------------------------

    pub fn drive_in(&self, id: usize) -> (bool, Vec<u32>) {
        let g = self.lock();
        let p = &g.in_ports[id];
        (p.tr, p.data.clone())
    }
    pub fn drive_out(&self, id: usize) -> bool {
        self.lock().out_ports[id].rr
    }
    pub fn drive_clock(&self, clock: usize) -> ClockDrive {
        let g = self.lock();
        match &g.plan {
            Some(p) => ClockDrive {
                creset: p.creset,
                ureset: p.ureset,
                en_pos: p.en_pos.get(clock).copied().unwrap_or(false),
                en_neg: p.en_neg.get(clock).copied().unwrap_or(false),
                lvl_next: p.lvl.get(clock).copied().unwrap_or(false),
            },
            None => ClockDrive { creset: false, ureset: true, en_pos: false, en_neg: false, lvl_next: false },
        }
    }
    /// Ureset and CclockEnabled / NegEdgeEnabled for a control of clock number `clock_num`.
    pub fn drive_ctl(&self, id: usize) -> (bool, bool, bool) {
        let g = self.lock();
        let num = g.controls[id].clock_num;
        let ci = g.clocks.iter().position(|c| c.spec.num == num);
        match (&g.plan, ci) {
            (Some(p), Some(i)) => (p.ureset, p.en_pos[i], p.en_neg[i]),
            (Some(p), None) => (p.ureset, false, false),
            _ => (true, false, false),
        }
    }
    /// Number of ports and clocks (for the glue and the tests).
    pub fn counts(&self) -> (usize, usize, usize, usize) {
        let g = self.lock();
        (g.in_ports.len(), g.out_ports.len(), g.clocks.len(), g.controls.len())
    }

    // ------------------------------------------------------------------------------------------------------------------
    // software side (used by api.rs)
    // ------------------------------------------------------------------------------------------------------------------

    pub(crate) fn time_ps(&self) -> u64 {
        self.lock().t_ps
    }
    pub(crate) fn set_initialised(&self, v: bool) {
        self.lock().initialised = v;
    }
    pub(crate) fn initialised(&self) -> bool {
        self.lock().initialised
    }
    pub(crate) fn set_out_depth(&self, d: usize) {
        self.lock().out_depth = d.max(1);
    }
    pub(crate) fn out_depth(&self) -> usize {
        self.lock().out_depth
    }
    pub(crate) fn find_in(&self, transactor: &str, port: &str) -> Option<usize> {
        self.lock().in_ports.iter().position(|p| p.transactor == transactor && p.name == port)
    }
    pub(crate) fn find_out(&self, transactor: &str, port: &str) -> Option<usize> {
        self.lock().out_ports.iter().position(|p| p.transactor == transactor && p.name == port)
    }
    pub(crate) fn in_info(&self, i: usize) -> (String, String, u32) {
        let g = self.lock();
        let p = &g.in_ports[i];
        (p.transactor.clone(), p.name.clone(), p.width)
    }
    pub(crate) fn out_info(&self, i: usize) -> (String, String, u32) {
        let g = self.lock();
        let p = &g.out_ports[i];
        (p.transactor.clone(), p.name.clone(), p.width)
    }
    pub(crate) fn clock_specs(&self) -> Vec<ClockSpec> {
        self.lock().clocks.iter().map(|c| c.spec.clone()).collect()
    }
    pub(crate) fn control_bindings(&self) -> Vec<(String, String)> {
        let g = self.lock();
        g.controls
            .iter()
            .filter_map(|c| {
                let name = g.clocks.iter().find(|k| k.spec.num == c.clock_num)?.spec.name.clone();
                Some((Infra::split_path(&c.path).0, name))
            })
            .collect()
    }
    pub(crate) fn bind_in(&self, i: usize, b: Option<InBinding>) {
        let mut g = self.lock();
        let p = &mut g.in_ports[i];
        let b = b.unwrap_or_default();
        p.is_ready = b.is_ready.map(|f| Arc::new(Mutex::new(f)));
        p.close = b.close.map(|f| Arc::new(Mutex::new(f)));
        p.bound = true;
        p.outstanding = false;
    }
    pub(crate) fn bind_out(&self, i: usize, b: Option<OutBinding>) {
        let mut g = self.lock();
        let p = &mut g.out_ports[i];
        let b = b.unwrap_or_default();
        p.receive = b.receive.map(|f| Arc::new(Mutex::new(f)));
        p.close = b.close.map(|f| Arc::new(Mutex::new(f)));
        p.bound = true;
    }
    pub(crate) fn in_has_ready_cb(&self, i: usize) -> bool {
        self.lock().in_ports[i].is_ready.is_some()
    }
    /// `SceMiMessageInPortProxy::Send`: queue the message (it reaches the port at the next edge the glue plans).
    pub(crate) fn send(&self, i: usize, data: &MessageData) -> Result<(), SceMiEc> {
        let mut g = self.lock();
        let t = g.t_ps;
        let sink = Some(Arc::clone(&self.sink));
        let p = &mut g.in_ports[i];
        let who = p.path.clone();
        if data.is_receive_object() {
            return Err(fail(&sink, t, &who, MacroRule::SendOutput, "SceMiMessageInPortProxy::Send", "the message object of a receive callback was passed to Send (5.4.7.1)".into()));
        }
        if data.width_in_bits() != p.width {
            return Err(fail(&sink, t, &who, MacroRule::MsgWidth, "SceMiMessageInPortProxy::Send", format!("message of {} bits sent on a port of {} bits", data.width_in_bits(), p.width)));
        }
        if p.is_ready.is_some() && !p.outstanding {
            self.viol(MacroRule::InReady, t, &who, "Send without an outstanding input-ready notification (5.2.2.2)".into());
        }
        p.outstanding = false;
        p.queue.push_back(data.words().to_vec());
        Ok(())
    }
    pub(crate) fn pending_events(&self) -> bool {
        !self.lock().events.is_empty()
    }
    pub(crate) fn pending_in_queue(&self) -> bool {
        self.lock().in_ports.iter().any(|p| !p.queue.is_empty())
    }
    /// Dispatch the next service request: returns false when none is pending. Callbacks run with the lock released.
    pub(crate) fn dispatch_one(&self) -> bool {
        // input-ready notifications first, then arrived messages (the pseudo code of 5.4.3.7)
        let ev = {
            let mut g = self.lock();
            match g.events.iter().position(|e| matches!(e, Event::Ready(_))) {
                Some(i) => g.events.remove(i),
                None => g.events.pop_front(),
            }
        };
        match ev {
            None => false,
            Some(Event::Ready(i)) => {
                let cb = {
                    let mut g = self.lock();
                    g.in_ports[i].outstanding = true;
                    g.in_ports[i].is_ready.clone()
                };
                if let Some(cb) = cb {
                    (cb.lock().unwrap_or_else(|e| e.into_inner()))();
                }
                true
            }
            Some(Event::Message { port, data, move_edge, seq }) => {
                let (cb, t, who) = {
                    let mut g = self.lock();
                    let who = g.out_ports[port].path.clone();
                    g.out_ports[port].pending = g.out_ports[port].pending.saturating_sub(1);
                    g.out_ports[port].deliver_seq += 1;
                    let t = g.t_ps;
                    // order checks (5.2.3.3)
                    let mut bad = Vec::new();
                    if g.delivered_seq.len() > port && g.delivered_seq[port] != seq {
                        bad.push(format!("message {seq} of the port delivered after {} (per port order)", g.delivered_seq[port]));
                    }
                    if g.delivered_seq.len() > port {
                        g.delivered_seq[port] = seq + 1;
                    }
                    if move_edge < g.delivered_edge {
                        bad.push(format!("a message that moved at edge {move_edge} delivered after one of edge {} (time order)", g.delivered_edge));
                    }
                    g.delivered_edge = g.delivered_edge.max(move_edge);
                    for b in bad {
                        self.viol(MacroRule::OutOrder, t, &who, b);
                    }
                    (g.out_ports[port].receive.clone(), t, who)
                };
                self.lock().stamp_checks.push((move_edge, data.cycle_stamp(), who.clone(), t));
                if let Some(cb) = cb {
                    (cb.lock().unwrap_or_else(|e| e.into_inner()))(&data);
                }
                true
            }
        }
    }
    /// Run the close callbacks of every bound port (`SceMi::Shutdown`).
    pub(crate) fn close_all(&self) {
        let cbs: Vec<Cb> = {
            let g = self.lock();
            g.in_ports.iter().filter_map(|p| p.close.clone()).chain(g.out_ports.iter().filter_map(|p| p.close.clone())).collect()
        };
        for cb in cbs {
            (cb.lock().unwrap_or_else(|e| e.into_inner()))();
        }
    }
    pub(crate) fn mark_version(&self, ok: bool) {
        self.lock().version_ok = ok;
    }
    pub(crate) fn record(&self, rule: MacroRule, who: &str, msg: String) {
        let t = self.time_ps();
        self.viol(rule, t, who, msg);
    }
}
