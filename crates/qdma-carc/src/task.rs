// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The queue engines as a cooperative task. `engine.rs` is written as straight-line code against the synchronous [`Host`] / [`User`]
//! traits (a host read returns its data, an AXI write returns its `bresp`); on the PCIe wires those calls take many cycles. The task
//! runs the engines on their own thread and hands control back and forth in lock step: the shell sends one command, the engine thread
//! runs until it needs something only the wires can give (the completion of a read, an AXI response) or finishes, and the shell resumes
//! it when the wires delivered. Exactly one of the two threads runs at any time, so the simulation stays deterministic; the engines
//! see the same call sequence as in the unit tests, which is what makes those tests the oracle for the shell.

use crate::dev::Qdma;
use crate::env::*;
use std::rc::Rc;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::thread::JoinHandle;

/// Work for the engines (one at a time).
pub enum Cmd {
    /// Register accesses of one function, in order: `(offset, Some((value, byte enables)) = write | None = read)`; the reads come
    /// back in [`Reply::reads`].
    Mmio { func: u16, ops: Vec<(u32, Option<(u32, u8)>)> },
    UsrIrq { func: u16, vec: u16 },
    Credit { c2h: bool, qid: u16, n: u16, fence: bool },
    BypMm { c2h: bool, b: BypInMm },
    BypSt(BypInSt),
    BypC2h(BypInC2hSt),
    C2hPacket(C2hPacket),
    Cmpt(CmptBeat),
    Tick(u32),
    /// The core's view of function `func`: bus master enable, MSI-X enable and function mask.
    SetFn { func: u16, bme: bool, msix: bool, fmask: bool },
    /// The core's FLR of `func` (PCIe-FLR, step 3) / the user logic's `usr_flr_done`.
    Flr(u16),
    FlrDone(u16),
}

/// What the engines need from the wires.
pub enum Up {
    HostRead { func: u16, addr: u64, len: usize },
    HostWrite { func: u16, addr: u64, data: Vec<u8> },
    Msix { func: u16, addr: u64, data: u32 },
    Intx { func: u16, level: bool },
    AxiRead { addr: u64, len: usize },
    AxiWrite { addr: u64, data: Vec<u8> },
    H2c(H2cPacket),
    Done(Box<Reply>),
}

/// The answer to the wires' requests.
pub enum Down {
    Read { data: Vec<u8>, ok: bool },
    AxiRead { data: Vec<u8>, resp: u8 },
    AxiWrite { resp: u8 },
}

#[derive(Default)]
pub struct Reply {
    pub reads: Vec<u32>,
    pub c2h_status: Option<C2hStatus>,
    pub events: Vec<Event>,
    pub byp_out: Vec<BypOut>,
    pub log: Vec<String>,
    /// Completion timers are running (the shell must keep sending `Tick`).
    pub timers: bool,
    pub stats: (u64, u64),
}

struct EHost {
    up: Sender<Up>,
    down: Rc<Receiver<Down>>,
}

impl Host for EHost {
    fn read(&mut self, func: u16, addr: u64, buf: &mut [u8]) -> bool {
        if self.up.send(Up::HostRead { func, addr, len: buf.len() }).is_err() {
            return false;
        }
        match self.down.recv() {
            Ok(Down::Read { data, ok }) => {
                let n = buf.len().min(data.len());
                buf[..n].copy_from_slice(&data[..n]);
                ok
            }
            _ => false,
        }
    }
    fn write(&mut self, func: u16, addr: u64, data: &[u8]) -> bool {
        self.up.send(Up::HostWrite { func, addr, data: data.to_vec() }).is_ok()
    }
    fn msix(&mut self, func: u16, addr: u64, data: u32) {
        let _ = self.up.send(Up::Msix { func, addr, data });
    }
    fn intx(&mut self, func: u16, level: bool) {
        let _ = self.up.send(Up::Intx { func, level });
    }
}

struct EUser {
    up: Sender<Up>,
    down: Rc<Receiver<Down>>,
}

impl User for EUser {
    fn axi_read(&mut self, addr: u64, buf: &mut [u8]) -> u8 {
        if self.up.send(Up::AxiRead { addr, len: buf.len() }).is_err() {
            return 2;
        }
        match self.down.recv() {
            Ok(Down::AxiRead { data, resp }) => {
                let n = buf.len().min(data.len());
                buf[..n].copy_from_slice(&data[..n]);
                resp
            }
            _ => 2,
        }
    }
    fn axi_write(&mut self, addr: u64, data: &[u8]) -> u8 {
        if self.up.send(Up::AxiWrite { addr, data: data.to_vec() }).is_err() {
            return 2;
        }
        match self.down.recv() {
            Ok(Down::AxiWrite { resp }) => resp,
            _ => 2,
        }
    }
    fn h2c_packet(&mut self, p: H2cPacket) {
        let _ = self.up.send(Up::H2c(p));
    }
}

/// The two ends of the lock-step channel. `Down` answers go through one sender shared by the host and user halves of the engine thread.
pub struct Task {
    cmd: Option<Sender<Cmd>>,
    down: Option<Sender<Down>>,
    up: Receiver<Up>,
    th: Option<JoinHandle<Qdma>>,
    /// The command in flight (its `Done` has not come yet).
    pub busy: bool,
}

fn serve(mut q: Qdma, cmds: Receiver<Cmd>, up: Sender<Up>, down: Receiver<Down>) -> Qdma {
    // the host and the user halves of the engines' environment share one answer channel: only one of them waits at a time
    let down = Rc::new(down);
    let mut host = EHost { up: up.clone(), down: down.clone() };
    let mut user = EUser { up: up.clone(), down };
    while let Ok(c) = cmds.recv() {
        let mut r = Reply::default();
        match c {
            Cmd::Mmio { func, ops } => {
                for (off, v) in ops {
                    match v {
                        Some((v, 0xf)) => q.mmio_write(func, off, v),
                        Some((v, be)) => {
                            let mut w = q.mmio_read(func, off);
                            for b in 0..4 {
                                if be >> b & 1 != 0 {
                                    w = w & !(0xff << (8 * b)) | (v & (0xff << (8 * b)));
                                }
                            }
                            q.mmio_write(func, off, w);
                        }
                        None => r.reads.push(q.mmio_read(func, off)),
                    }
                }
            }
            Cmd::UsrIrq { func, vec } => q.usr_irq(func, vec),
            Cmd::Credit { c2h, qid, n, fence } => q.dsc_credit(c2h, qid, n, fence),
            Cmd::BypMm { c2h, b } => {
                if c2h {
                    q.c2h_byp_in_mm(b)
                } else {
                    q.h2c_byp_in_mm(b)
                }
            }
            Cmd::BypSt(b) => q.h2c_byp_in_st(b),
            Cmd::BypC2h(b) => q.c2h_byp_in_st(b),
            Cmd::C2hPacket(p) => r.c2h_status = Some(q.c2h_packet(p, &mut host, &mut user)),
            Cmd::Cmpt(b) => q.c2h_cmpt(b, &mut host),
            Cmd::Tick(n) => q.tick_timers(n, &mut host),
            Cmd::SetFn { func, bme, msix, fmask } => {
                q.set_bme(func, bme);
                q.set_msix_state(func, msix, fmask);
            }
            Cmd::Flr(f) => q.flr_family(f),
            Cmd::FlrDone(f) => q.usr_flr_done(f),
        }
        q.run(&mut host, &mut user);
        r.events = q.events.drain(..).collect();
        r.byp_out = q.byp_out.drain(..).collect();
        r.log = std::mem::take(&mut q.log);
        r.timers = q.timers_active();
        r.stats = (q.stats.h2c_bytes, q.stats.c2h_bytes);
        if up.send(Up::Done(Box::new(r))).is_err() {
            break;
        }
    }
    q
}

impl Task {
    pub fn new(q: Qdma) -> Task {
        let (cmd_tx, cmd_rx) = channel();
        let (up_tx, up_rx) = channel();
        let (down_tx, down_rx) = channel();
        let th = std::thread::Builder::new().name("qdma-engine".into()).spawn(move || serve(q, cmd_rx, up_tx, down_rx)).expect("spawn the engine thread");
        Task { cmd: Some(cmd_tx), down: Some(down_tx), up: up_rx, th: Some(th), busy: false }
    }

    /// Hand the engines a command; returns what they need first. Call only when not `busy`.
    pub fn start(&mut self, c: Cmd) -> Up {
        assert!(!self.busy, "engine command while another is running");
        self.busy = true;
        self.cmd.as_ref().expect("task alive").send(c).expect("engine thread alive");
        self.recv()
    }

    /// Answer the request the engines are waiting for; returns what they need next.
    pub fn resume(&mut self, d: Down) -> Up {
        self.down.as_ref().expect("task alive").send(d).expect("engine thread alive");
        self.recv()
    }

    /// The next message: after `HostWrite` / `Msix` / `Intx` / `H2c` the engines have already moved on, ask again with [`Self::proceed`].
    pub fn proceed(&mut self) -> Up {
        self.recv()
    }

    fn recv(&mut self) -> Up {
        let u = self.up.recv().expect("engine thread alive");
        if matches!(u, Up::Done(_)) {
            self.busy = false;
        }
        u
    }
}

impl Drop for Task {
    fn drop(&mut self) {
        // close both channels: an engine thread waiting for the wires (a host read, an AXI answer) gets an error, unwinds through its
        // own error path and finds the command channel closed; joining first would wait for an answer that never comes
        self.cmd = None;
        self.down = None;
        if let Some(h) = self.th.take() {
            let _ = h.join();
        }
    }
}
