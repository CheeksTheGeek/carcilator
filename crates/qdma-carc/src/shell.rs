// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The qdma device on the endpoint core's CQ/CC/RQ/RC interfaces plus the user-side ports (`docs/design/qdma-shell.md`, Q2/Q4).
//! `QdmaDev::tick(&UserIn) -> UserOut` is called once per `axi_aclk` rising edge and has no simulator dependency. The engines of
//! `engine.rs` run as a [`Task`]: one command at a time; whenever they need a host read or an AXI response the shell turns the
//! request into TLPs / AXI bursts, and resumes them when the completion arrived.

use crate::axi::*;
use crate::cfg::ShellCfg;
use crate::env::*;
use crate::ports::*;
use crate::req::Requester;
use crate::task::*;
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

/// What to do with the result of the command in flight.
enum Origin {
    None,
    /// A BAR read: completions for these DWs.
    Read { rid: u16, tag: u8, tc: u8, attr: u8, addr: u64, dc: usize, fbe: u8, lbe: u8, func: u8 },
    /// A C2H packet: its status is on `axis_c2h_status`, and the stream may continue.
    C2hPkt,
}

enum Wait {
    None,
    /// Reads issued to the requester: (handle, bytes to skip, bytes to keep).
    Reads(Vec<(u64, usize, usize)>),
    AxiWrite { bursts: usize },
    AxiRead { bursts: Vec<(usize, usize)>, cur: Vec<u8>, data: Vec<u8>, resp: u8 },
}

struct Cur {
    origin: Origin,
    wait: Wait,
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
    task: Task,
    cmdq: VecDeque<(Cmd, Origin)>,
    cur: Option<Cur>,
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
    c2h_busy: bool,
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
}

impl QdmaDev {
    pub fn new(cfg: ShellCfg, core: Core) -> Result<QdmaDev, String> {
        cfg.validate()?;
        let c = &cfg.core;
        let e = |x: pcie4_axis::Error| x.to_string();
        let (cqa, cca, rqa, rca) = (c.axi(Interface::Cq), c.axi(Interface::Cc), c.axi(Interface::Rq), c.axi(Interface::Rc));
        let words = c.width.bits() / 64;
        let uw = |i| tuser_width(i, c.width).div_ceil(64);
        let task = Task::new(crate::dev::Qdma::new(cfg.q.clone()));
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
            task,
            cmdq: VecDeque::new(),
            cur: None,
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
            c2h_busy: false,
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
        if self.lite_job.is_some() || self.cmdq.len() > 8 {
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
            if is_write {
                let ops = (0..dc).filter(|k| Self::be_of(&it, *k, dc) != 0).map(|k| (off as u32 + 4 * k as u32, Some((it.payload[k], Self::be_of(&it, k, dc))))).collect();
                self.cmdq.push_back((Cmd::Mmio { func: u16::from(func), ops }, Origin::None));
            } else {
                let ops = (0..dc).map(|k| (off as u32 + 4 * k as u32, None)).collect();
                self.cmdq.push_back((Cmd::Mmio { func: u16::from(func), ops }, Origin::Read { rid, tag, tc, attr, addr: off, dc, fbe: it.first_be, lbe: it.last_be, func }));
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

    // ------------------------------------------------------------------ the engine task

    /// Start queued commands and advance the running one while the wires have what it waits for.
    fn pump_engine(&mut self) {
        for _ in 0..64 {
            let mut progressed = false;
            if self.cur.is_none()
                && let Some((cmd, origin)) = self.cmdq.pop_front()
            {
                self.cur = Some(Cur { origin, wait: Wait::None });
                let up = self.task.start(cmd);
                self.handle_up(up);
                progressed = true;
            }
            if let Some(cur) = self.cur.as_mut() {
                let down = match &mut cur.wait {
                    Wait::None => None,
                    Wait::Reads(chunks) => {
                        if chunks.iter().all(|(h, _, _)| self.req.ready(*h)) {
                            let mut data = Vec::new();
                            let mut err = false;
                            for (h, skip, take) in chunks.iter() {
                                let r = self.req.take(*h).expect("finished read");
                                err |= r.err;
                                data.extend_from_slice(&r.data[*skip..*skip + *take]);
                            }
                            Some(Down::Read { data, ok: !err })
                        } else {
                            None
                        }
                    }
                    Wait::AxiWrite { bursts } => {
                        let mut resp = 0;
                        while *bursts > 0 {
                            let Some(r) = self.mm.b[0].pop_front() else { break };
                            resp = resp.max(r);
                            *bursts -= 1;
                        }
                        (*bursts == 0).then_some(Down::AxiWrite { resp })
                    }
                    Wait::AxiRead { bursts, cur: beat_acc, data, resp } => {
                        while let Some((d, r, last)) = self.mm.r[0].pop_front() {
                            *resp = (*resp).max(r);
                            beat_acc.extend_from_slice(&d);
                            if last {
                                let (skip, n) = bursts.remove(0);
                                let end = (skip + n).min(beat_acc.len());
                                data.extend_from_slice(&beat_acc[skip.min(end)..end]);
                                beat_acc.clear();
                            }
                        }
                        bursts.is_empty().then(|| Down::AxiRead { data: std::mem::take(data), resp: *resp })
                    }
                };
                if let Some(d) = down {
                    cur.wait = Wait::None;
                    let up = self.task.resume(d);
                    self.handle_up(up);
                    progressed = true;
                }
            }
            if !progressed {
                break;
            }
        }
    }

    /// Consume what the engines sent, until they block on the wires or finish.
    fn handle_up(&mut self, mut up: Up) {
        loop {
            match up {
                Up::HostWrite { func, addr, data } => {
                    self.req.write(func as u8, addr, &data);
                    up = self.task.proceed();
                }
                Up::Msix { func, addr, data } => {
                    self.msix_out.push_back((func as u8, addr, data));
                    up = self.task.proceed();
                }
                Up::Intx { level, .. } => {
                    self.intx = level;
                    up = self.task.proceed();
                }
                Up::H2c(p) => {
                    self.push_h2c(p);
                    up = self.task.proceed();
                }
                Up::HostRead { func, addr, len } => {
                    let mut chunks = Vec::new();
                    let (mut a, mut left) = (addr, len as u64);
                    while left > 0 {
                        let (start, span, skip, take) = self.req.plan_read(a, left);
                        chunks.push((self.req.read(func as u8, start, span), skip, take));
                        a += take as u64;
                        left -= take as u64;
                    }
                    self.cur.as_mut().expect("command in flight").wait = Wait::Reads(chunks);
                    return;
                }
                Up::AxiWrite { addr, data } => {
                    let plan = plan_write(addr, &data, self.beat());
                    let bursts = plan.len();
                    for (aw, beats) in plan {
                        self.mm.write_burst(aw, beats);
                    }
                    self.cur.as_mut().expect("command in flight").wait = Wait::AxiWrite { bursts };
                    return;
                }
                Up::AxiRead { addr, len } => {
                    let plan = plan_read(addr, len, self.beat());
                    let bursts = plan.iter().map(|(_, s, n)| (*s, *n)).collect();
                    for (ar, _, _) in plan {
                        self.mm.read_burst(ar);
                    }
                    self.cur.as_mut().expect("command in flight").wait = Wait::AxiRead { bursts, cur: Vec::new(), data: Vec::new(), resp: 0 };
                    return;
                }
                Up::Done(r) => {
                    self.finish(*r);
                    return;
                }
            }
        }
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

    fn finish(&mut self, r: Reply) {
        let cur = self.cur.take().expect("command in flight");
        for l in r.log {
            self.violations_log(l);
        }
        self.timers = r.timers;
        self.stats = r.stats;
        let mut flr_auto = Vec::new();
        for e in r.events {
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
            self.cmdq.push_back((Cmd::FlrDone(f), Origin::None));
        }
        for b in r.byp_out {
            self.byp_q[usize::from(b.c2h)].push_back(b);
        }
        match cur.origin {
            Origin::None => {}
            Origin::Read { rid, tag, tc, attr, addr, dc, fbe, lbe, func } => self.complete(rid, tag, tc, attr, addr, dc, fbe, lbe, r.reads, 0, func),
            Origin::C2hPkt => self.c2h_busy = false,
        }
    }

    /// A function-level reset while the engines wait for host reads: answer them with an error so they unwind through their own error path
    /// (the completions still in flight are collected and dropped by the requester) instead of waiting across the reset.
    fn abort_reads(&mut self) {
        let Some(cur) = self.cur.as_mut() else { return };
        let Wait::Reads(chunks) = &cur.wait else { return };
        let n = chunks.iter().map(|c| c.2).sum();
        cur.wait = Wait::None;
        let up = self.task.resume(Down::Read { data: vec![0; n], ok: false });
        self.handle_up(up);
    }

    fn violations_log(&mut self, l: String) {
        self.last_log.push(l);
    }
}

