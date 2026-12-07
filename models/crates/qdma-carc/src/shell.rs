// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The qdma device on the endpoint core's CQ/CC/RQ/RC interfaces plus the user-side ports (`docs/design/qdma-shell.md`, Q2/Q4).
//! `QdmaDev::tick(&UserIn) -> UserOut` is called once per `axi_aclk` rising edge and has no simulator dependency. The engines of
//! `engine.rs` / `jobs.rs` run as concurrent jobs inside the [`Qdma`]; the shell serves their outbox: posted effects become TLPs / MSI-X
//! messages, every request (host read, AXI read / write, H2C packet) is turned into TLPs / AXI bursts / stream beats, tracked by its
//! ticket and answered when the wires delivered. Register accesses, credits, bypass-in and CMPT beats are applied at once.

use crate::axi::*;
use crate::cfg::ShellCfg;
use crate::env::*;
use crate::ports::*;
use crate::req::Requester;
use crate::dev::Qdma;
use crate::sched::*;
use pcie4_axis::{tuser_width, Beat, CcDesc, CcItem, CcPacker, CqItem, CqUnpacker, Interface, RcUnpacker, RqPacker};
use pcie4_carc::core::{Core, Inputs, Outputs, StreamIn};
use std::collections::VecDeque;

mod tick;

fn stream(b: Option<&Beat>, words: usize, uw: usize) -> StreamIn {
    match b {
        Some(b) => StreamIn { tvalid: true, tdata: b.tdata.clone(), tkeep: b.tkeep, tlast: b.tlast, tuser: b.tuser.clone() },
        None => StreamIn { tvalid: false, tdata: vec![0; words], tkeep: 0, tlast: false, tuser: vec![0; uw] },
    }
}

/// A request of the engines the wires are still serving.
enum Pend {
    /// Reads issued to the requester: (handle, bytes to skip, bytes to keep).
    Reads(Vec<(u64, usize, usize)>),
    AxiWrite { id: u8, bursts: usize, resp: u8 },
    AxiRead { id: u8, bursts: Vec<(usize, usize)>, cur: Vec<u8>, data: Vec<u8>, resp: u8 },
}

/// A BAR access to the AXI4-Lite master BAR in flight.
struct LiteJob {
    write: bool,
    expect: usize,
    results: Vec<(u32, u8)>,
    rid: u16,
    tag: u8,
    tc: u8,
    attr: u8,
    addr: u64,
    dc: usize,
    fbe: u8,
    lbe: u8,
    func: u8,
}

pub struct QdmaDev {
    pub cfg: ShellCfg,
    pub core: Core,
    core_out: Outputs,
    next_in: Inputs,
    cqu: CqUnpacker,
    ccp: CcPacker,
    rcu: RcUnpacker,
    req: Requester,
    cq_q: VecDeque<CqItem>,
    cc_q: VecDeque<Beat>,
    words: usize,
    uwords: [usize; 2],
    pub eng: Qdma,
    backlog: VecDeque<Out>,
    pend: Vec<(Ticket, Pend)>,
    h2c_wait: VecDeque<(Ticket, H2cPacket)>,
    wr_busy: [bool; IDS],
    rd_busy: [bool; IDS],
    flr_q: VecDeque<u16>,
    peak_reported: bool,
    mm: MmMaster,
    lite: LiteMaster,
    lite_job: Option<LiteJob>,
    // stream and sideband queues toward the user
    h2c_beats: VecDeque<H2cBeat>,
    h2c_presented: bool,
    tm_q: VecDeque<TmDscSts>,
    tm_presented: bool,
    qsts_q: VecDeque<Qsts>,
    qsts_presented: bool,
    stat_q: VecDeque<(C2hStatus, bool)>,
    byp_q: [VecDeque<BypOut>; 2],
    byp_presented: [bool; 2],
    flr_set_q: VecDeque<u16>,
    irq_pending: bool,
    irq_pulse: Option<bool>,
    irq_cool: u8,
    // C2H stream packet being collected
    c2h_pkt: Vec<u8>,
    c2h_ctrl: Option<C2hBeat>,
    // interrupts toward the core
    msix_out: VecDeque<(u8, u64, u32)>,
    pulse_gap: bool,
    intx: bool,
    flr_done: bool,
    flr_in: bool,
    fnc: Vec<(bool, bool, bool)>,
    fn_flr_done: u64,
    bus: u8,
    timers: bool,
    tick_acc: u32,
    // rdy outputs of the previous cycle (handshakes are taken at the edge)
    prev_byp_rdy: [bool; 4],
    prev_crdt_rdy: bool,
    prev_cmpt_rdy: bool,
    prev_c2h_rdy: bool,
    last_log: Vec<String>,
    pub violations: Vec<String>,
    pub cycle: u64,
    pub stats: (u64, u64),
    /// Largest number of engine jobs alive, wire requests outstanding and C2H packets in flight at one time.
    pub peak: Peak,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Peak {
    pub jobs: usize,
    pub requests: usize,
    pub c2h_packets: usize,
}

impl QdmaDev {
    pub fn new(cfg: ShellCfg, core: Core) -> Result<QdmaDev, String> {
        cfg.validate()?;
        let c = &cfg.core;
        let e = |x: pcie4_axis::Error| x.to_string();
        let (cqa, cca, rqa, rca) = (c.axi(Interface::Cq), c.axi(Interface::Cc), c.axi(Interface::Rq), c.axi(Interface::Rc));
        let words = c.width.bits() / 64;
        let uw = |i| tuser_width(i, c.width).div_ceil(64);
        let eng = Qdma::new(cfg.q.clone());
        let mut d = QdmaDev {
            core,
            core_out: Outputs::default(),
            next_in: Inputs::default(),
            cqu: CqUnpacker::new(cqa).map_err(e)?,
            ccp: CcPacker::new(cca).map_err(e)?,
            rcu: RcUnpacker::new(rca).map_err(e)?,
            req: Requester::new(RqPacker::new(rqa).map_err(e)?),
            cq_q: VecDeque::new(),
            cc_q: VecDeque::new(),
            words,
            uwords: [uw(Interface::Cc), uw(Interface::Rq)],
            eng,
            backlog: VecDeque::new(),
            pend: Vec::new(),
            h2c_wait: VecDeque::new(),
            wr_busy: [false; IDS],
            rd_busy: [false; IDS],
            flr_q: VecDeque::new(),
            peak_reported: false,
            mm: MmMaster::new(),
            lite: LiteMaster::default(),
            lite_job: None,
            h2c_beats: VecDeque::new(),
            h2c_presented: false,
            tm_q: VecDeque::new(),
            tm_presented: false,
            qsts_q: VecDeque::new(),
            qsts_presented: false,
            stat_q: VecDeque::new(),
            byp_q: [VecDeque::new(), VecDeque::new()],
            byp_presented: [false; 2],
            flr_set_q: VecDeque::new(),
            irq_pending: false,
            irq_pulse: None,
            irq_cool: 0,
            c2h_pkt: Vec::new(),
            c2h_ctrl: None,
            msix_out: VecDeque::new(),
            pulse_gap: false,
            intx: false,
            flr_done: false,
            flr_in: false,
            fnc: Vec::new(),
            fn_flr_done: 0,
            bus: 0,
            timers: false,
            tick_acc: 0,
            prev_byp_rdy: [false; 4],
            prev_crdt_rdy: false,
            prev_cmpt_rdy: false,
            prev_c2h_rdy: false,
            last_log: Vec::new(),
            violations: Vec::new(),
            cycle: 0,
            stats: (0, 0),
            peak: Peak::default(),
            cfg,
        };
        d.next_in = d.idle_inputs();
        Ok(d)
    }

    fn idle_inputs(&self) -> Inputs {
        Inputs {
            cq_tready: true,
            rc_tready: true,
            cq_np_req: 3,
            cc: stream(None, self.words, self.uwords[0]),
            rq: stream(None, self.words, self.uwords[1]),
            ..Default::default()
        }
    }

    fn beat(&self) -> usize {
        self.cfg.beat_bytes()
    }

    // ------------------------------------------------------------------ CQ: BAR requests

    fn be_of(it: &CqItem, k: usize, dc: usize) -> u8 {
        if k == 0 { it.first_be } else if k + 1 == dc { it.last_be } else { 0xf }
    }

    /// Take the head of the CQ queue when its target is free.
    fn run_cq(&mut self) {
        if self.lite_job.is_some() {
            return;
        }
        let Some(it) = self.cq_q.front() else { return };
        let d = it.desc;
        let (dc, rt, rid) = ((d[2] & 0x7ff) as usize, (d[2] >> 11) & 0xf, (d[2] >> 16) as u16);
        let func = (d[3] >> 8 & 0xff) as u8;
        let (tag, bar, ap) = ((d[3] & 0xff) as u8, ((d[3] >> 16) & 7) as usize, (d[3] >> 19) & 0x3f);
        let tc = ((d[3] >> 25) & 7) as u8;
        let attr = ((d[3] >> 28) & 7) as u8;
        let addr = u64::from(d[1]) << 32 | u64::from(d[0] & !3);
        let dc = if dc == 0 { 1024 } else { dc };
        let off = addr & if ap >= 63 { u64::MAX } else { (1u64 << ap) - 1 };
        let (is_write, is_read) = (rt == 1, rt == 0);
        let it = self.cq_q.pop_front().expect("cq item");
        if !is_write && !is_read {
            self.violations.push(format!("qdma: CQ request type {rt} is not served"));
            return;
        }
        if bar == self.cfg.dma_bar {
            let f = u16::from(func);
            if is_write {
                for k in (0..dc).filter(|k| Self::be_of(&it, *k, dc) != 0) {
                    let (o, v, be) = (off as u32 + 4 * k as u32, it.payload[k], Self::be_of(&it, k, dc));
                    if be == 0xf {
                        self.eng.mmio_write(f, o, v);
                    } else {
                        let mut w = self.eng.mmio_read(f, o);
                        for b in 0..4 {
                            if be >> b & 1 != 0 {
                                w = w & !(0xff << (8 * b)) | (v & (0xff << (8 * b)));
                            }
                        }
                        self.eng.mmio_write(f, o, w);
                    }
                }
            } else {
                let data: Vec<u32> = (0..dc).map(|k| self.eng.mmio_read(f, off as u32 + 4 * k as u32)).collect();
                self.complete(rid, tag, tc, attr, off, dc, it.first_be, it.last_be, data, 0, func);
            }
        } else if Some(bar) == self.cfg.lite_bar {
            let mut job = LiteJob { write: is_write, expect: 0, results: Vec::new(), rid, tag, tc, attr, addr: off, dc, fbe: it.first_be, lbe: it.last_be, func };
            for k in 0..dc {
                let be = Self::be_of(&it, k, dc);
                if is_write && be == 0 {
                    continue;
                }
                job.expect += 1;
                let a = off as u32 + 4 * k as u32;
                self.lite.push(if is_write { LiteOp::Write(a, it.payload[k], be) } else { LiteOp::Read(a) });
            }
            self.lite_job = Some(job);
        } else {
            self.violations.push(format!("qdma: request to BAR {bar} which has no role"));
        }
    }

    // ------------------------------------------------------------------ CC: completions

    #[allow(clippy::too_many_arguments)]
    fn complete(&mut self, rid: u16, tag: u8, tc: u8, attr: u8, addr: u64, dc: usize, fbe: u8, lbe: u8, data: Vec<u32>, status: u8, func: u8) {
        let lead = if fbe == 0 { 0 } else { fbe.trailing_zeros() as usize };
        let pad = if dc == 1 || lbe == 0 { 0 } else { (lbe.leading_zeros() - 4) as usize };
        let total = if dc == 1 {
            if fbe == 0 { 1 } else { (8 - fbe.leading_zeros() - fbe.trailing_zeros()) as usize }
        } else {
            4 * dc - lead - pad
        };
        let mut k = 0;
        let mut remaining = total;
        while k < dc {
            let a = (addr & !3) + 4 * k as u64;
            let room = (16 - ((a >> 2) & 15) as usize).min(dc - k);
            let last = k + room == dc;
            let mut nbytes = 4 * room;
            if k == 0 {
                nbytes -= lead;
            }
            if last {
                nbytes -= pad;
            }
            let la = if k == 0 { (a & 0x7c) as u8 | lead as u8 } else { (a & 0x7c) as u8 };
            let mut desc = CcDesc { lower_addr: la, byte_count: remaining as u16, dword_count: room as u16, status, requester_id: rid, tag, tc, attr, ..Default::default() };
            if self.cfg.core.multi.is_some() {
                // the completer is the function the request targeted
                desc.completer_id_enable = true;
                desc.completer_bus = self.bus;
                desc.target_function = func;
            }
            let payload = if status == 0 { data[k..k + room].to_vec() } else { vec![] };
            let desc = if status != 0 { CcDesc { dword_count: 0, ..desc } } else { desc };
            let beats = self.ccp.pack(&CcItem { desc: desc.pack(), payload, discontinue: false }).expect("CC beats");
            self.cc_q.extend(beats);
            remaining = remaining.saturating_sub(nbytes);
            k += room;
            if status != 0 {
                break;
            }
        }
    }

    // ------------------------------------------------------------------ the engines

    /// Answer what the wires delivered, run the engines, serve what they asked for; repeat until nothing moves.
    fn pump_engine(&mut self) {
        for _ in 0..64 {
            let mut progressed = self.apply_flr();
            progressed |= self.answer_ready();
            self.eng.advance();
            let outs = self.eng.take_out();
            progressed |= !outs.is_empty();
            self.backlog.extend(outs);
            progressed |= self.issue();
            progressed |= self.feed_h2c();
            self.drain_engine();
            self.peak.jobs = self.peak.jobs.max(self.eng.jobs_active());
            self.peak.requests = self.peak.requests.max(self.pend.len() + self.h2c_wait.len());
            self.peak.c2h_packets = self.peak.c2h_packets.max(self.eng.c2h_inflight());
            if !progressed {
                break;
            }
        }
    }

    /// Function-level resets wait until no job is in flight (the engines never run past a read of a reset function).
    fn apply_flr(&mut self) -> bool {
        let mut any = false;
        while self.eng.jobs_active() == 0
            && let Some(f) = self.flr_q.pop_front()
        {
            self.eng.flr_family(f);
            any = true;
        }
        any
    }

    /// Complete the tickets whose wire activity finished.
    fn answer_ready(&mut self) -> bool {
        let mut any = false;
        let mut i = 0;
        while i < self.pend.len() {
            let done = match &mut self.pend[i].1 {
                Pend::Reads(chunks) => {
                    if chunks.iter().all(|(h, _, _)| self.req.ready(*h)) {
                        let mut data = Vec::new();
                        let mut err = false;
                        for (h, skip, take) in chunks.iter() {
                            let r = self.req.take(*h).expect("finished read");
                            err |= r.err;
                            data.extend_from_slice(&r.data[*skip..*skip + *take]);
                        }
                        Some(Resp::Read { data, ok: !err })
                    } else {
                        None
                    }
                }
                Pend::AxiWrite { id, bursts, resp } => {
                    while *bursts > 0 {
                        let Some(r) = self.mm.b[usize::from(*id)].pop_front() else { break };
                        *resp = (*resp).max(r);
                        *bursts -= 1;
                    }
                    if *bursts == 0 {
                        self.wr_busy[usize::from(*id)] = false;
                        Some(Resp::AxiWrite { resp: *resp })
                    } else {
                        None
                    }
                }
                Pend::AxiRead { id, bursts, cur: beat_acc, data, resp } => {
                    while let Some((d, r, last)) = self.mm.r[usize::from(*id)].pop_front() {
                        *resp = (*resp).max(r);
                        beat_acc.extend_from_slice(&d);
                        if last {
                            let (skip, n) = bursts.remove(0);
                            let end = (skip + n).min(beat_acc.len());
                            data.extend_from_slice(&beat_acc[skip.min(end)..end]);
                            beat_acc.clear();
                        }
                    }
                    if bursts.is_empty() {
                        self.rd_busy[usize::from(*id)] = false;
                        Some(Resp::AxiRead { data: std::mem::take(data), resp: *resp })
                    } else {
                        None
                    }
                }
            };
            if let Some(r) = done {
                let (t, _) = self.pend.remove(i);
                self.eng.complete(t, r);
                any = true;
            } else {
                i += 1;
            }
        }
        any
    }

    fn free_id(busy: &mut [bool; IDS]) -> Option<u8> {
        let i = busy.iter().position(|b| !*b)?;
        busy[i] = true;
        Some(i as u8)
    }

    /// Serve the engines' outbox in order. A request that finds no free AXI id stays at the head (the order of effects is kept).
    fn issue(&mut self) -> bool {
        let mut any = false;
        while let Some(o) = self.backlog.pop_front() {
            match o {
                Out::HostWrite { func, addr, data } => self.req.write(func as u8, addr, &data),
                Out::Msix { func, addr, data } => self.msix_out.push_back((func as u8, addr, data)),
                Out::Intx { level, .. } => self.intx = level,
                Out::Req(t, io) => match io {
                    Io::HostRead { func, addr, len } => {
                        let mut chunks = Vec::new();
                        let (mut a, mut left) = (addr, len as u64);
                        while left > 0 {
                            let (start, span, skip, take) = self.req.plan_read(a, left);
                            chunks.push((self.req.read(func as u8, start, span), skip, take));
                            a += take as u64;
                            left -= take as u64;
                        }
                        self.pend.push((t, Pend::Reads(chunks)));
                    }
                    Io::AxiWrite { addr, data } => {
                        let Some(id) = Self::free_id(&mut self.wr_busy) else {
                            self.backlog.push_front(Out::Req(t, Io::AxiWrite { addr, data }));
                            return any;
                        };
                        let plan = plan_write(addr, &data, self.beat());
                        let bursts = plan.len();
                        for (mut aw, beats) in plan {
                            aw.id = id;
                            self.mm.write_burst(aw, beats);
                        }
                        self.pend.push((t, Pend::AxiWrite { id, bursts, resp: 0 }));
                    }
                    Io::AxiRead { addr, len } => {
                        let Some(id) = Self::free_id(&mut self.rd_busy) else {
                            self.backlog.push_front(Out::Req(t, Io::AxiRead { addr, len }));
                            return any;
                        };
                        let plan = plan_read(addr, len, self.beat());
                        let bursts = plan.iter().map(|(_, s, n)| (*s, *n)).collect();
                        for (mut ar, _, _) in plan {
                            ar.id = id;
                            self.mm.read_burst(ar);
                        }
                        self.pend.push((t, Pend::AxiRead { id, bursts, cur: Vec::new(), data: Vec::new(), resp: 0 }));
                    }
                    Io::H2c(p) => self.h2c_wait.push_back((t, p)),
                },
            }
            any = true;
        }
        any
    }

    /// One packet at a time on the H2C stream: the next one is taken when the user logic consumed the last beat of the previous one.
    fn feed_h2c(&mut self) -> bool {
        if self.h2c_beats.is_empty()
            && let Some((t, p)) = self.h2c_wait.pop_front()
        {
            self.push_h2c(p);
            self.eng.complete(t, Resp::Sent);
            return true;
        }
        false
    }

    fn push_h2c(&mut self, p: H2cPacket) {
        let beat = self.beat();
        let n = p.data.len().div_ceil(beat).max(1);
        for i in 0..n {
            let lo = i * beat;
            let hi = (lo + beat).min(p.data.len());
            let mut data = p.data.get(lo..hi).unwrap_or(&[]).to_vec();
            let last = i + 1 == n;
            let mty = if last { (beat - data.len()) as u8 } else { 0 };
            data.resize(beat, 0);
            self.h2c_beats.push_back(H2cBeat { data, last, mty, qid: p.qid, port_id: p.port_id, err: p.err, mdata: p.mdata, zero_byte: p.zero_byte });
        }
    }

    /// Move what the engines reported to the queues toward the user.
    fn drain_engine(&mut self) {
        for l in self.eng.log.drain(..) {
            self.last_log.push(l);
        }
        self.violations.append(&mut self.eng.violations);
        self.timers = self.eng.timers_active();
        self.stats = (self.eng.stats.h2c_bytes, self.eng.stats.c2h_bytes);
        let mut flr_auto = Vec::new();
        for e in self.eng.events.drain(..) {
            match e {
                Event::Tm(t) => self.tm_q.push_back(t),
                Event::Qsts(q) => self.qsts_q.push_back(q),
                Event::C2h(s) => self.stat_q.push_back((s, false)),
                Event::C2hWrCmp => self.stat_q.push_back((C2hStatus::default(), true)),
                Event::UsrIrqAck { .. } => self.irq_pulse = Some(true),
                Event::UsrIrqFail { .. } => self.irq_pulse = Some(false),
                Event::FlrSet { func } => {
                    if self.cfg.sriov {
                        self.flr_set_q.push_back(func);
                    } else {
                        flr_auto.push(func); // no usr_flr_* ports: nothing for the user logic to reset
                    }
                }
            }
        }
        for f in flr_auto {
            self.eng.usr_flr_done(f);
        }
        for b in self.eng.byp_out.drain(..) {
            self.byp_q[usize::from(b.c2h)].extend(b.beats());
        }
    }

    /// A function-level reset while the engines wait for host reads: answer them with an error so they unwind through their own error path
    /// (the completions still in flight are collected and dropped by the requester) instead of waiting across the reset.
    fn abort_reads(&mut self) {
        let mut i = 0;
        while i < self.pend.len() {
            if let Pend::Reads(chunks) = &self.pend[i].1 {
                let n = chunks.iter().map(|c| c.2).sum();
                let (t, _) = self.pend.remove(i);
                self.eng.complete(t, Resp::Read { data: vec![0; n], ok: false });
            } else {
                i += 1;
            }
        }
    }
}

