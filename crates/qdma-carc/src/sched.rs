// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The queue engines as concurrent cooperative jobs. The descriptor, MM, H2C-stream and C2H-stream flows of `jobs.rs` are straight-line
//! `async` code: one job per (direction, queue) and one per C2H packet, all running inside one single-threaded executor owned by
//! the [`Qdma`]. A job runs until it needs something only the wires can give (a host read, an AXI response, room on the H2C stream); it
//! then parks on a [`Ticket`]. Everything a job does to the outside world goes into the ordered outbox ([`Out`]): posted effects (host
//! writes, MSI-X, INTx) and requests (`Out::Req`) the environment answers with [`Qdma::complete`]. The shell turns the outbox into TLPs,
//! AXI bursts and stream beats and answers when the wires delivered; the unit tests' synchronous [`Host`] / [`User`] answer at once
//! ([`Qdma::run`]). Several jobs park at the same time, which is the concurrency of the model: queues of both directions, MM and
//! stream, are served in parallel and the wires (the requester's tags, the AXI ids, the H2C stream) arbitrate between them.
//!
//! Determinism: one thread, jobs are polled in creation order, a job runs until it parks. Safety of the shared `Qdma` pointer: a job
//! reaches the device only through [`Shared::with`], whose closure cannot contain an `.await`, so no reference into the device lives
//! across a suspension, and `advance` re-derives the pointer from its `&mut self` before every polling round and does not touch the
//! device while the jobs run.

use crate::dev::Qdma;
use crate::env::*;
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;
use std::task::{Context, Poll, Waker};

pub type Ticket = u64;

/// Where a finished C2H packet job leaves its `axis_c2h_status` for a synchronous caller.
pub type StatusSlot = Rc<RefCell<Option<C2hStatus>>>;

/// A C2H packet waiting for its job: (arrival number, packet, status slot).
pub type NewPacket = (u64, C2hPacket, Option<StatusSlot>);

/// What a job needs from the wires and waits for.
pub enum Io {
    HostRead { func: u16, addr: u64, len: usize },
    AxiRead { addr: u64, len: usize },
    AxiWrite { addr: u64, data: Vec<u8> },
    /// A whole H2C stream packet; answered with [`Resp::Sent`] when the stream took it (backpressure from the user logic).
    H2c(H2cPacket),
}

/// The answer to an [`Io`].
pub enum Resp {
    Read { data: Vec<u8>, ok: bool },
    AxiRead { data: Vec<u8>, resp: u8 },
    AxiWrite { resp: u8 },
    Sent,
}

/// The ordered outbox: posted effects and requests in the order the engines produced them.
pub enum Out {
    HostWrite { func: u16, addr: u64, data: Vec<u8> },
    Msix { func: u16, addr: u64, data: u32 },
    Intx { func: u16, level: bool },
    Req(Ticket, Io),
}

#[derive(Default)]
struct Hub {
    out: VecDeque<Out>,
    resp: HashMap<Ticket, Resp>,
    next: Ticket,
}

/// State shared between the device and its jobs.
pub struct Shared {
    hub: RefCell<Hub>,
    dev: Cell<*mut Qdma>,
    in_with: Cell<bool>,
    /// Bumped by everything that can unpark a job; the executor polls until a whole round leaves it unchanged.
    ver: Cell<u64>,
}

impl Shared {
    pub(crate) fn new() -> Rc<Shared> {
        Rc::new(Shared { hub: RefCell::new(Hub { next: 1, ..Default::default() }), dev: Cell::new(std::ptr::null_mut()), in_with: Cell::new(false), ver: Cell::new(0) })
    }

    fn bump(&self) {
        self.ver.set(self.ver.get() + 1);
    }

    /// Run `f` on the device. The closure cannot await, so the exclusive reference never lives across a suspension.
    pub fn with<R>(&self, f: impl FnOnce(&mut Qdma, &mut HubHost<'_>) -> R) -> R {
        assert!(!self.in_with.replace(true), "qdma: nested device access from a job");
        let p = self.dev.get();
        assert!(!p.is_null(), "qdma: a job ran outside Qdma::advance");
        // SAFETY: see the module comment: `p` was derived from the `&mut Qdma` of `advance`, which is idle while the jobs are polled, and
        // `in_with` rules out a second reference.
        let r = f(unsafe { &mut *p }, &mut HubHost(self));
        self.in_with.set(false);
        self.bump();
        r
    }

    /// Read-only look at the device for a wait condition (no progress is recorded).
    fn peek<R>(&self, f: impl FnOnce(&Qdma) -> R) -> R {
        assert!(!self.in_with.get(), "qdma: peek inside a device access");
        let p = self.dev.get();
        assert!(!p.is_null(), "qdma: a job ran outside Qdma::advance");
        // SAFETY: as in `with`; shared reference only, nothing else is live.
        f(unsafe { &*p })
    }

    pub fn submit(&self, io: Io) -> Ticket {
        let mut h = self.hub.borrow_mut();
        let t = h.next;
        h.next += 1;
        h.out.push_back(Out::Req(t, io));
        drop(h);
        self.bump();
        t
    }

    /// Park until the environment answered `t`.
    pub fn wait(&self, t: Ticket) -> impl Future<Output = Resp> + '_ {
        std::future::poll_fn(move |_| {
            let r = self.hub.borrow_mut().resp.remove(&t);
            match r {
                Some(r) => {
                    self.bump();
                    Poll::Ready(r)
                }
                None => Poll::Pending,
            }
        })
    }

    /// Park until `c` holds for the device.
    pub fn until<'a>(&'a self, c: impl Fn(&Qdma) -> bool + 'a) -> impl Future<Output = ()> + 'a {
        std::future::poll_fn(move |_| if self.peek(&c) { Poll::Ready(()) } else { Poll::Pending })
    }

    fn effect(&self, o: Out) {
        self.hub.borrow_mut().out.push_back(o);
        self.bump();
    }

    // ---- helpers for jobs (each one device access + one park)

    pub async fn host_read(&self, func: u16, addr: u64, len: usize) -> (Vec<u8>, bool) {
        match self.with(|d, h| d.read_start(h, func, addr, len)) {
            Some(t) => self.read_answer(t).await,
            None => (vec![0; len], false),
        }
    }

    pub async fn read_answer(&self, t: Ticket) -> (Vec<u8>, bool) {
        match self.wait(t).await {
            Resp::Read { data, ok } => (data, ok),
            _ => (Vec::new(), false),
        }
    }

    pub async fn axi_read(&self, addr: u64, len: usize) -> (Vec<u8>, u8) {
        let t = self.submit(Io::AxiRead { addr, len });
        self.axi_read_answer(t).await
    }

    pub async fn axi_read_answer(&self, t: Ticket) -> (Vec<u8>, u8) {
        match self.wait(t).await {
            Resp::AxiRead { data, resp } => (data, resp),
            _ => (Vec::new(), 2),
        }
    }

    pub async fn axi_write(&self, addr: u64, data: Vec<u8>) -> u8 {
        let t = self.submit(Io::AxiWrite { addr, data });
        match self.wait(t).await {
            Resp::AxiWrite { resp } => resp,
            _ => 2,
        }
    }

    pub async fn h2c(&self, p: H2cPacket) {
        let t = self.submit(Io::H2c(p));
        let _ = self.wait(t).await;
    }
}

/// The `Host` the synchronous engine code writes its posted effects to: they go to the outbox in order. Reads are never made through
/// it (they are asynchronous, `Shared::host_read`).
pub struct HubHost<'a>(&'a Shared);

impl<'a> HubHost<'a> {
    pub fn new(s: &'a Shared) -> Self {
        HubHost(s)
    }

    pub fn submit(&self, io: Io) -> Ticket {
        self.0.submit(io)
    }
}

impl Host for HubHost<'_> {
    fn read(&mut self, _: u16, _: u64, _: &mut [u8]) -> bool {
        unreachable!("host reads are asynchronous: Shared::host_read")
    }
    fn write(&mut self, func: u16, addr: u64, data: &[u8]) -> bool {
        self.0.effect(Out::HostWrite { func, addr, data: data.to_vec() });
        true
    }
    fn msix(&mut self, func: u16, addr: u64, data: u32) {
        self.0.effect(Out::Msix { func, addr, data });
    }
    fn intx(&mut self, func: u16, level: bool) {
        self.0.effect(Out::Intx { func, level });
    }
}

/// Which flow a job is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum JobKey {
    Queue(bool, u16),
    Packet(u64),
}

type Fut = Pin<Box<dyn Future<Output = ()>>>;

#[derive(Default)]
pub(crate) struct Sched {
    jobs: Vec<(JobKey, Fut)>,
}

impl Sched {
    pub(crate) fn live(&self, k: JobKey) -> bool {
        self.jobs.iter().any(|(j, _)| *j == k)
    }

    pub(crate) fn spawn(&mut self, k: JobKey, f: Fut) {
        self.jobs.push((k, f));
    }

    pub(crate) fn len(&self) -> usize {
        self.jobs.len()
    }

    /// Poll every job once, in creation order; finished jobs go.
    fn round(&mut self, sh: &Shared) {
        let mut cx = Context::from_waker(Waker::noop());
        let mut i = 0;
        while i < self.jobs.len() {
            // jobs spawned by this very round are polled in the next one
            if self.jobs[i].1.as_mut().poll(&mut cx).is_ready() {
                drop(self.jobs.remove(i));
                sh.bump();
            } else {
                i += 1;
            }
        }
    }
}

impl Qdma {
    /// Start the jobs that have work and poll all jobs until none can progress. Posted effects and requests accumulate in the outbox
    /// ([`Self::take_out`]); answers come back through [`Self::complete`] and another `advance`.
    pub fn advance(&mut self) {
        self.advance_with(true);
    }

    /// `services` = false: only the jobs that exist run (the synchronous `c2h_packet` of the unit tests does not start queue services).
    pub(crate) fn advance_with(&mut self, services: bool) {
        let sh = self.sh.clone();
        let mut sched = self.sched.take().unwrap_or_default();
        for _ in 0..1_000_000 {
            let mut progressed = false;
            if services {
                let mut host = HubHost(&sh);
                progressed |= self.flush_msix(&mut host);
                let cm: Vec<u16> = std::mem::take(&mut self.cmpt_dirty).into_iter().collect();
                for q in cm {
                    progressed |= self.cmpt_resume(q, &mut host);
                }
                let work: Vec<(bool, u16)> = self.dirty.iter().copied().filter(|&(c, q)| !sched.live(JobKey::Queue(c, q))).collect();
                for (c2h, q) in work {
                    self.dirty.remove(&(c2h, q));
                    sched.spawn(JobKey::Queue(c2h, q), Box::pin(crate::jobs::serve_queue(sh.clone(), c2h, q)));
                    progressed = true;
                }
            }
            for (seq, p, slot) in std::mem::take(&mut self.new_pkts) {
                sched.spawn(JobKey::Packet(seq), Box::pin(crate::jobs::c2h_packet_job(sh.clone(), seq, p, slot)));
                progressed = true;
            }
            let v0 = sh.ver.get();
            sh.dev.set(self as *mut Qdma);
            sched.round(&sh);
            sh.dev.set(std::ptr::null_mut());
            progressed |= sh.ver.get() != v0;
            if !progressed {
                break;
            }
        }
        self.sched = Some(sched);
    }

    /// Drain the outbox (effects and requests in order).
    pub fn take_out(&mut self) -> Vec<Out> {
        self.sh.hub.borrow_mut().out.drain(..).collect()
    }

    /// Answer a request of the outbox.
    pub fn complete(&mut self, t: Ticket, r: Resp) {
        self.sh.hub.borrow_mut().resp.insert(t, r);
        self.sh.bump();
    }

    /// Number of jobs alive (queue services and C2H packets).
    pub fn jobs_active(&self) -> usize {
        self.sched.as_ref().map_or(0, Sched::len)
    }

    /// C2H stream packets submitted and not yet reported.
    pub fn c2h_inflight(&self) -> usize {
        (self.pkt_seq - self.pkt_turn) as usize
    }

    /// A C2H stream packet (`s_axis_c2h_*` with its `ctrl_*`); its `axis_c2h_status` appears in `events` in arrival order.
    pub fn submit_c2h_packet(&mut self, p: C2hPacket) {
        self.queue_packet(p, None);
    }

    pub(crate) fn queue_packet(&mut self, p: C2hPacket, slot: Option<StatusSlot>) {
        let seq = self.pkt_seq;
        self.pkt_seq += 1;
        self.new_pkts.push((seq, p, slot));
    }

    /// A CMPT beat without a caller-supplied `Host`: its writes go to the outbox.
    pub fn cmpt_beat(&mut self, b: CmptBeat) {
        let sh = self.sh.clone();
        self.c2h_cmpt(b, &mut HubHost(&sh));
    }

    /// Advance the completion timers; their writes go to the outbox.
    pub fn timer_tick(&mut self, n: u32) {
        let sh = self.sh.clone();
        self.tick_timers(n, &mut HubHost(&sh));
    }

    fn answer_sync(&mut self, o: Out, host: &mut dyn Host, user: &mut dyn User) {
        match o {
            Out::HostWrite { func, addr, data } => {
                host.write(func, addr, &data);
            }
            Out::Msix { func, addr, data } => host.msix(func, addr, data),
            Out::Intx { func, level } => host.intx(func, level),
            Out::Req(t, io) => {
                let r = match io {
                    Io::HostRead { func, addr, len } => {
                        let mut data = vec![0u8; len];
                        let ok = host.read(func, addr, &mut data);
                        Resp::Read { data, ok }
                    }
                    Io::AxiRead { addr, len } => {
                        let mut data = vec![0u8; len];
                        let resp = user.axi_read(addr, &mut data);
                        Resp::AxiRead { data, resp }
                    }
                    Io::AxiWrite { addr, data } => Resp::AxiWrite { resp: user.axi_write(addr, &data) },
                    Io::H2c(p) => {
                        user.h2c_packet(p);
                        Resp::Sent
                    }
                };
                self.complete(t, r);
            }
        }
    }

    fn pump_sync(&mut self, host: &mut dyn Host, user: &mut dyn User, services: bool) {
        for _ in 0..1_000_000 {
            self.advance_with(services);
            let outs = self.take_out();
            if outs.is_empty() {
                return;
            }
            for o in outs {
                self.answer_sync(o, host, user);
            }
        }
        self.log.push("qdma: run() did not converge".into());
    }

    /// Run every engine until nothing is left to do, answering every request at once from the synchronous environment (the unit tests).
    pub fn run(&mut self, host: &mut dyn Host, user: &mut dyn User) {
        self.pump_sync(host, user, true);
    }

    /// A C2H stream packet, run to its report on its own. Returns the `axis_c2h_status` of the packet.
    pub fn c2h_packet(&mut self, p: C2hPacket, host: &mut dyn Host, user: &mut dyn User) -> C2hStatus {
        let slot = Rc::new(RefCell::new(None));
        self.queue_packet(p, Some(slot.clone()));
        self.pump_sync(host, user, false);
        let st = slot.borrow_mut().take();
        st.expect("the packet job finished")
    }
}
