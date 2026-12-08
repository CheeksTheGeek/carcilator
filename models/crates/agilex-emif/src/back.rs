// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The word backends behind the front end: 32-byte beats in, 32-byte beats out (reads come back in the order they were pushed).
//! `MemBack` (a flat memory, for the fast tests), `Ddr4Back` (the MIG-shaped controller of `ddr4-mig`), `Ddr5Back` (`ddr5-mc`), `Lpddr5Back` (`lpddr5-mc`) and
//! `Lpddr4Back` (`lpddr4-mc` on the DFI LPDDR4 PHY).

use crate::BEAT;
use ddr4_dfi::{CtlCycle, PhyCycle};
use ddr4_mig::app::{AppIn, CMD_READ, CMD_WRITE, WORD};
use ddr4_mig::Controller;
use ddr5_mc::{AddrMap, Ddr5Mc, Request};
use lpddr4_mc::{AddrMap as L4AddrMap, Link as L4Link, Lpddr4Mc, Request as L4Request};
use lpddr5_mc::{AddrMap as LAddrMap, Lpddr5Mc, Request as LRequest};
use dfi_phy::{DfiIn, DfiOut};
use std::collections::{HashMap, VecDeque};

#[derive(Clone, Copy, Debug)]
pub struct BeatOp {
    pub write: bool,
    /// Beat index = byte address / 32.
    pub beat: u64,
    pub data: [u8; BEAT],
    /// One bit per byte lane, 1 = written.
    pub strb: u32,
}

pub trait Backend {
    /// Calibration / initialization complete.
    fn cal(&self) -> bool;
    fn can_push(&self) -> bool;
    fn push(&mut self, op: BeatOp);
    /// The data of the oldest read that has completed.
    fn pop(&mut self) -> Option<[u8; BEAT]>;
}

/// A flat memory with a fixed read latency and a calibration delay (cycles), unwritten bytes read 0.
pub struct MemBack {
    pub mem: HashMap<u64, [u8; BEAT]>,
    now: u64,
    pub cal_at: u64,
    pub lat: u64,
    rd: VecDeque<(u64, [u8; BEAT])>,
}

impl MemBack {
    pub fn new(cal_at: u64, lat: u64) -> MemBack {
        MemBack { mem: HashMap::new(), now: 0, cal_at, lat, rd: VecDeque::new() }
    }
    pub fn tick(&mut self) {
        self.now += 1;
    }
}

impl Backend for MemBack {
    fn cal(&self) -> bool {
        self.now >= self.cal_at
    }
    fn can_push(&self) -> bool {
        self.cal()
    }
    fn push(&mut self, op: BeatOp) {
        let e = self.mem.entry(op.beat).or_insert([0; BEAT]);
        if op.write {
            for (l, b) in e.iter_mut().enumerate() {
                if op.strb >> l & 1 == 1 {
                    *b = op.data[l];
                }
            }
        } else {
            self.rd.push_back((self.now + self.lat, *e));
        }
    }
    fn pop(&mut self) -> Option<[u8; BEAT]> {
        if self.rd.front().is_some_and(|r| r.0 <= self.now) { self.rd.pop_front().map(|r| r.1) } else { None }
    }
}

/// The DDR4 backend: the MIG native interface driven like `ddr4_mig::axi::AxiAdapter` does (a command and its data accepted separately, reads tagged in order).
pub struct Ddr4Back {
    pub mc: Controller,
    ops: VecDeque<BeatOp>,
    cmd: Option<(bool, u64)>,
    data: Option<([u8; WORD], u64)>,
    last: AppIn,
    app_prev: AppIn,
    outstanding: usize,
    halves: VecDeque<usize>,
    out: VecDeque<[u8; BEAT]>,
    cal: bool,
}

impl Ddr4Back {
    pub fn new(mc: Controller) -> Ddr4Back {
        Ddr4Back { mc, ops: VecDeque::new(), cmd: None, data: None, last: AppIn::default(), app_prev: AppIn::default(), outstanding: 0, halves: VecDeque::new(), out: VecDeque::new(), cal: false }
    }

    /// One `ui_clk`; `rsp` is the PHY's response of the previous DFI cycle (the Versal core's convention).
    pub fn tick(&mut self, rsp: &PhyCycle) -> CtlCycle {
        let before = *self.mc.out();
        self.cal = before.calib_complete;
        if self.last.en && before.rdy {
            self.cmd = None;
        }
        if self.last.wdf_wren && before.wdf_rdy {
            self.data = None;
        }
        if before.rd_valid {
            let h = self.halves.pop_front().expect("a read response without a read");
            let mut b = [0u8; BEAT];
            b.copy_from_slice(&before.rd_data[h * BEAT..(h + 1) * BEAT]);
            self.out.push_back(b);
            self.outstanding -= 1;
        }
        if self.cmd.is_none() && before.calib_complete && let Some(op) = self.ops.front().copied() {
            let word = op.beat >> 1;
            let h = (op.beat & 1) as usize;
            if op.write {
                if self.data.is_none() {
                    self.ops.pop_front();
                    let mut d = [0u8; WORD];
                    d[h * BEAT..(h + 1) * BEAT].copy_from_slice(&op.data);
                    self.cmd = Some((true, word * 8));
                    self.data = Some((d, !((op.strb as u64) << (32 * h))));
                }
            } else if self.outstanding < 12 {
                self.ops.pop_front();
                self.cmd = Some((false, word * 8));
                self.halves.push_back(h);
                self.outstanding += 1;
            }
        }
        let mut app = AppIn { correct_en: true, ..AppIn::default() };
        if let Some((w, a)) = self.cmd {
            app.en = true;
            app.cmd = if w { CMD_WRITE } else { CMD_READ };
            app.addr = a;
        }
        if let Some((d, m)) = self.data {
            app.wdf_wren = true;
            app.wdf_end = true;
            app.wdf_data = d;
            app.wdf_mask = m;
        }
        self.last = app;
        let (_, ctl) = self.mc.cycle(&self.app_prev, rsp);
        self.app_prev = app;
        ctl
    }
}

impl Backend for Ddr4Back {
    fn cal(&self) -> bool {
        self.cal
    }
    fn can_push(&self) -> bool {
        self.ops.len() < 4
    }
    fn push(&mut self, op: BeatOp) {
        self.ops.push_back(op);
    }
    fn pop(&mut self) -> Option<[u8; BEAT]> {
        self.out.pop_front()
    }
}

fn to_words(b: &[u8; BEAT]) -> [u16; 16] {
    let mut w = [0u16; 16];
    for (k, x) in w.iter_mut().enumerate() {
        *x = b[2 * k] as u16 | (b[2 * k + 1] as u16) << 8;
    }
    w
}

fn to_bytes(w: &[u16; 16]) -> [u8; BEAT] {
    let mut b = [0u8; BEAT];
    for (k, x) in w.iter().enumerate() {
        b[2 * k] = *x as u8;
        b[2 * k + 1] = (*x >> 8) as u8;
    }
    b
}

enum Rmw {
    None,
    /// The read of a read-modify-write is outstanding (tag), the write op waits.
    Wait(u32, BeatOp),
}

/// The DDR5 backend: x16 devices, one BL16 burst = one beat. A write with partial strobes is a read-modify-write (the controller has no byte mask), a refused
/// request is retried the next clock, and read responses (completion order across banks) are released in issue order.
pub struct Ddr5Back {
    pub mc: Ddr5Mc,
    map: AddrMap,
    ops: VecDeque<BeatOp>,
    /// The request being submitted (retried while the bank queue is full).
    pending: Option<Request>,
    next_tag: u32,
    issue: VecDeque<(u32, bool)>,
    done: HashMap<u32, [u8; BEAT]>,
    out: VecDeque<[u8; BEAT]>,
    rmw: Rmw,
}

impl Ddr5Back {
    pub fn new(mc: Ddr5Mc) -> Ddr5Back {
        let map = AddrMap::new(&mc.config().cfg);
        Ddr5Back { mc, map, ops: VecDeque::new(), pending: None, next_tag: 1, issue: VecDeque::new(), done: HashMap::new(), out: VecDeque::new(), rmw: Rmw::None }
    }

    fn request(&mut self, write: bool, beat: u64, data: &[u8; BEAT]) -> Request {
        let (bg, ba, row, col) = self.map.decode(beat);
        let id = self.next_tag;
        self.next_tag += 1;
        Request { id, write, bg, ba, row, col, data: to_words(data) }
    }

    /// One DFI clock.
    pub fn tick(&mut self, phy: &DfiOut) -> DfiIn {
        // retry / issue
        if self.pending.is_none() {
            match std::mem::replace(&mut self.rmw, Rmw::None) {
                Rmw::Wait(tag, op) => {
                    if let Some(old) = self.done.remove(&tag) {
                        let mut m = old;
                        for (l, x) in m.iter_mut().enumerate() {
                            if op.strb >> l & 1 == 1 {
                                *x = op.data[l];
                            }
                        }
                        let r = self.request(true, op.beat, &m);
                        self.pending = Some(r);
                    } else {
                        self.rmw = Rmw::Wait(tag, op);
                    }
                }
                Rmw::None => {
                    if let Some(op) = self.ops.pop_front() {
                        if op.write && op.strb != u32::MAX {
                            let r = self.request(false, op.beat, &[0; BEAT]);
                            let tag = r.id;
                            self.pending = Some(r);
                            self.rmw = Rmw::Wait(tag, op);
                        } else {
                            let r = self.request(op.write, op.beat, &op.data);
                            if !op.write {
                                self.issue.push_back((r.id, true));
                            }
                            self.pending = Some(r);
                        }
                    }
                }
            }
        }
        if let Some(r) = self.pending
            && self.mc.init_done
            && self.mc.submit(r).is_ok()
        {
            self.pending = None;
        }
        let d = self.mc.step(phy);
        while let Some(r) = self.mc.pop_response() {
            if !r.write {
                self.done.insert(r.id, to_bytes(&r.data));
            }
        }
        // release front-end reads in issue order (an RMW read is consumed by the RMW)
        while let Some(&(tag, _)) = self.issue.front() {
            if let Some(b) = self.done.remove(&tag) {
                self.issue.pop_front();
                self.out.push_back(b);
            } else {
                break;
            }
        }
        d
    }
}

impl Backend for Ddr5Back {
    fn cal(&self) -> bool {
        self.mc.init_done
    }
    fn can_push(&self) -> bool {
        self.ops.len() < 4
    }
    fn push(&mut self, op: BeatOp) {
        self.ops.push_back(op);
    }
    fn pop(&mut self) -> Option<[u8; BEAT]> {
        self.out.pop_front()
    }
}

fn to_words32(b: &[u8; BEAT]) -> [u16; 32] {
    let mut w = [0u16; 32];
    w[..16].copy_from_slice(&to_words(b));
    w
}

fn to_bytes32(w: &[u16; 32]) -> [u8; BEAT] {
    let mut h = [0u16; 16];
    h.copy_from_slice(&w[..16]);
    to_bytes(&h)
}

enum LRmw {
    None,
    Wait(u32, BeatOp),
}

/// The LPDDR5 backend (`lpddr5-mc` on the bank group or 16-bank architecture): x16 devices, one BL16 burst = one 32-byte beat. A write with partial strobes is a
/// read-modify-write (the controller has no byte mask), a refused request is retried the next clock, and read responses (completion order across banks) are
/// released in issue order. The 8-bank architecture (BL32 = 64 bytes per burst) is not a 32-byte-beat backend.
pub struct Lpddr5Back {
    pub mc: Lpddr5Mc,
    map: LAddrMap,
    ops: VecDeque<BeatOp>,
    pending: Option<LRequest>,
    next_tag: u32,
    issue: VecDeque<u32>,
    done: HashMap<u32, [u8; BEAT]>,
    out: VecDeque<[u8; BEAT]>,
    rmw: LRmw,
}

impl Lpddr5Back {
    pub fn new(mc: Lpddr5Mc) -> Lpddr5Back {
        assert!(mc.p.org != lpddr5::Org::B8, "the 8B architecture moves 64-byte bursts");
        let map = LAddrMap::new(mc.p.org);
        Lpddr5Back { mc, map, ops: VecDeque::new(), pending: None, next_tag: 1, issue: VecDeque::new(), done: HashMap::new(), out: VecDeque::new(), rmw: LRmw::None }
    }

    fn request(&mut self, write: bool, beat: u64, data: &[u8; BEAT]) -> LRequest {
        let (bank, row, col) = self.map.decode(beat);
        let id = self.next_tag;
        self.next_tag += 1;
        LRequest { id, write, bank, row, col, data: to_words32(data) }
    }

    /// One DFI clock.
    pub fn tick(&mut self, phy: &DfiOut) -> DfiIn {
        if self.pending.is_none() {
            match std::mem::replace(&mut self.rmw, LRmw::None) {
                LRmw::Wait(tag, op) => {
                    if let Some(old) = self.done.remove(&tag) {
                        let mut m = old;
                        for (l, x) in m.iter_mut().enumerate() {
                            if op.strb >> l & 1 == 1 {
                                *x = op.data[l];
                            }
                        }
                        let r = self.request(true, op.beat, &m);
                        self.pending = Some(r);
                    } else {
                        self.rmw = LRmw::Wait(tag, op);
                    }
                }
                LRmw::None => {
                    if let Some(op) = self.ops.pop_front() {
                        if op.write && op.strb != u32::MAX {
                            let r = self.request(false, op.beat, &[0; BEAT]);
                            let tag = r.id;
                            self.pending = Some(r);
                            self.rmw = LRmw::Wait(tag, op);
                        } else {
                            let r = self.request(op.write, op.beat, &op.data);
                            if !op.write {
                                self.issue.push_back(r.id);
                            }
                            self.pending = Some(r);
                        }
                    }
                }
            }
        }
        if let Some(r) = self.pending
            && self.mc.init_done
            && self.mc.submit(r).is_ok()
        {
            self.pending = None;
        }
        let d = self.mc.step(phy);
        while let Some(r) = self.mc.pop_response() {
            if !r.write {
                self.done.insert(r.id, to_bytes32(&r.data));
            }
        }
        while let Some(&tag) = self.issue.front() {
            if let Some(b) = self.done.remove(&tag) {
                self.issue.pop_front();
                self.out.push_back(b);
            } else {
                break;
            }
        }
        d
    }
}

impl Backend for Lpddr5Back {
    fn cal(&self) -> bool {
        self.mc.init_done
    }
    fn can_push(&self) -> bool {
        self.ops.len() < 4
    }
    fn push(&mut self, op: BeatOp) {
        self.ops.push_back(op);
    }
    fn pop(&mut self) -> Option<[u8; BEAT]> {
        self.out.pop_front()
    }
}

enum L4Rmw {
    None,
    Wait(u32, BeatOp),
}

/// The request side of the LPDDR4 backends: one 32-byte beat is one BL16 burst. A write with partial strobes is a read-modify-write (the controller has no byte
/// mask: MWR is not used), a refused request is retried the next clock, and read responses are released in issue order.
struct L4Queue {
    map: L4AddrMap,
    ops: VecDeque<BeatOp>,
    pending: Option<L4Request>,
    next_tag: u32,
    issue: VecDeque<u32>,
    done: HashMap<u32, [u8; BEAT]>,
    out: VecDeque<[u8; BEAT]>,
    rmw: L4Rmw,
}

impl L4Queue {
    fn new(mc: &Lpddr4Mc) -> L4Queue {
        L4Queue { map: L4AddrMap::new(&mc.p), ops: VecDeque::new(), pending: None, next_tag: 1, issue: VecDeque::new(), done: HashMap::new(), out: VecDeque::new(), rmw: L4Rmw::None }
    }

    fn request(&mut self, write: bool, beat: u64, data: &[u8; BEAT]) -> L4Request {
        let (bank, row, col) = self.map.decode(beat);
        let id = self.next_tag;
        self.next_tag += 1;
        L4Request { id, write, bank, row, col, data: to_words(data) }
    }

    /// Before the controller's clock: pick the next request (or the write half of a read-modify-write) and offer it.
    fn pre(&mut self, mc: &mut Lpddr4Mc) {
        if self.pending.is_none() {
            match std::mem::replace(&mut self.rmw, L4Rmw::None) {
                L4Rmw::Wait(tag, op) => {
                    if let Some(old) = self.done.remove(&tag) {
                        let mut m = old;
                        for (l, x) in m.iter_mut().enumerate() {
                            if op.strb >> l & 1 == 1 {
                                *x = op.data[l];
                            }
                        }
                        let r = self.request(true, op.beat, &m);
                        self.pending = Some(r);
                    } else {
                        self.rmw = L4Rmw::Wait(tag, op);
                    }
                }
                L4Rmw::None => {
                    if let Some(op) = self.ops.pop_front() {
                        if op.write && op.strb != u32::MAX {
                            let r = self.request(false, op.beat, &[0; BEAT]);
                            let tag = r.id;
                            self.pending = Some(r);
                            self.rmw = L4Rmw::Wait(tag, op);
                        } else {
                            let r = self.request(op.write, op.beat, &op.data);
                            if !op.write {
                                self.issue.push_back(r.id);
                            }
                            self.pending = Some(r);
                        }
                    }
                }
            }
        }
        if let Some(r) = self.pending
            && mc.init_done
            && mc.push(r)
        {
            self.pending = None;
        }
    }

    /// After the controller's clock: collect the responses, release the reads in issue order.
    fn post(&mut self, mc: &mut Lpddr4Mc) {
        while let Some(r) = mc.pop_response() {
            if !r.write {
                self.done.insert(r.id, to_bytes(&r.data));
            }
        }
        while let Some(&tag) = self.issue.front() {
            if let Some(b) = self.done.remove(&tag) {
                self.issue.pop_front();
                self.out.push_back(b);
            } else {
                break;
            }
        }
    }
}

/// The LPDDR4 backend (`lpddr4-mc`, one x16 channel, BL16) in its own closed loop: the controller runs on the DFI LPDDR4 PHY of `crates/dfi-phy`
/// ([`lpddr4_mc::Link`]: controller, PHY with the device model and its checker, DFI checker) at the 1:1 ratio, one `tick` = one DFI clock = one CK cycle.
pub struct Lpddr4Back {
    pub link: L4Link,
    q: L4Queue,
}

impl Lpddr4Back {
    pub fn new(link: L4Link) -> Lpddr4Back {
        let q = L4Queue::new(&link.mc);
        Lpddr4Back { link, q }
    }

    /// One CK cycle.
    pub fn tick(&mut self) {
        self.q.pre(&mut self.link.mc);
        self.link.tick();
        self.q.post(&mut self.link.mc);
    }
}

impl Backend for Lpddr4Back {
    fn cal(&self) -> bool {
        self.link.mc.init_done
    }
    fn can_push(&self) -> bool {
        self.q.ops.len() < 4
    }
    fn push(&mut self, op: BeatOp) {
        self.q.ops.push_back(op);
    }
    fn pop(&mut self) -> Option<[u8; BEAT]> {
        self.q.out.pop_front()
    }
}

/// The same backend with the DFI as ports (the Carcilator foreign core of `crates/lpddr4-mc-carc`): the controller steps on the PHY outputs it is given.
pub struct Lpddr4DfiBack {
    pub mc: Lpddr4Mc,
    q: L4Queue,
}

impl Lpddr4DfiBack {
    pub fn new(mc: Lpddr4Mc) -> Lpddr4DfiBack {
        let q = L4Queue::new(&mc);
        Lpddr4DfiBack { mc, q }
    }

    /// One DFI clock.
    pub fn tick(&mut self, phy: &DfiOut) -> DfiIn {
        self.q.pre(&mut self.mc);
        let d = self.mc.step_dfi(phy);
        self.q.post(&mut self.mc);
        d
    }
}

impl Backend for Lpddr4DfiBack {
    fn cal(&self) -> bool {
        self.mc.init_done
    }
    fn can_push(&self) -> bool {
        self.q.ops.len() < 4
    }
    fn push(&mut self, op: BeatOp) {
        self.q.ops.push_back(op);
    }
    fn pop(&mut self) -> Option<[u8; BEAT]> {
        self.q.out.pop_front()
    }
}
