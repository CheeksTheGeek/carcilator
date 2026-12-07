// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The AXI4 memory-mapped master (`m_axi_*`) and AXI4-Lite master (`m_axil_*`) of the shell as plain values (the same shape as
//! `xdma-carc`'s `io.rs` / `mm.rs`: handshakes are taken at the edge from what was driven the cycle before and what the user
//! drives now; new beats become visible the next cycle). Data is bytes, lane 0 first.

use std::collections::VecDeque;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Aw {
    pub addr: u64,
    pub len: u8,
    pub size: u8,
    pub burst: u8,
    pub id: u8,
}

/// One AXI4 write-data beat; `strb` bit k = byte k.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct W {
    pub data: Vec<u8>,
    pub strb: u64,
    pub last: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Ar {
    pub addr: u64,
    pub len: u8,
    pub size: u8,
    pub burst: u8,
    pub id: u8,
}

/// What the user's AXI4 slave drives into the shell's master (`m_axi_*` inputs).
#[derive(Clone, Debug, Default)]
pub struct MmIn {
    pub aw_ready: bool,
    pub w_ready: bool,
    pub b_valid: bool,
    pub b_resp: u8,
    pub b_id: u8,
    pub ar_ready: bool,
    pub r_valid: bool,
    pub r_data: Vec<u8>,
    pub r_resp: u8,
    pub r_last: bool,
    pub r_id: u8,
}

/// What the shell's master drives (`m_axi_*` outputs).
#[derive(Clone, Debug, Default)]
pub struct MmOut {
    pub aw: Option<Aw>,
    pub w: Option<W>,
    pub b_ready: bool,
    pub ar: Option<Ar>,
    pub r_ready: bool,
}

#[derive(Clone, Debug, Default)]
pub struct LiteMIn {
    pub aw_ready: bool,
    pub w_ready: bool,
    pub b_valid: bool,
    pub b_resp: u8,
    pub ar_ready: bool,
    pub r_valid: bool,
    pub r_data: u32,
    pub r_resp: u8,
}

#[derive(Clone, Debug, Default)]
pub struct LiteMOut {
    pub aw: Option<u32>,
    pub w: Option<(u32, u8)>,
    pub b_ready: bool,
    pub ar: Option<u32>,
    pub r_ready: bool,
}

pub const IDS: usize = 16;

#[derive(Default)]
pub struct MmMaster {
    aw_q: VecDeque<(Aw, Vec<W>)>,
    aw_cur: Option<(Aw, Vec<W>)>,
    w_q: VecDeque<W>,
    w_cur: Option<W>,
    ar_q: VecDeque<Ar>,
    ar_cur: Option<Ar>,
    /// Responses by id: write responses, read beats (data, resp, last).
    pub b: Vec<VecDeque<u8>>,
    pub r: Vec<VecDeque<(Vec<u8>, u8, bool)>>,
    out: MmOut,
    pub violations: Vec<String>,
    pub aw_count: u64,
    pub ar_count: u64,
}

impl MmMaster {
    pub fn new() -> Self {
        MmMaster { b: vec![VecDeque::new(); IDS], r: vec![VecDeque::new(); IDS], ..Default::default() }
    }

    pub fn write_burst(&mut self, aw: Aw, beats: Vec<W>) {
        self.aw_q.push_back((aw, beats));
    }

    pub fn read_burst(&mut self, ar: Ar) {
        self.ar_q.push_back(ar);
    }

    fn r_total(&self) -> usize {
        self.r.iter().map(|q| q.len()).sum()
    }

    /// The edge: handshakes of what was driven last cycle.
    pub fn sample(&mut self, i: &MmIn) {
        if self.out.aw.is_some() && i.aw_ready {
            let (_, beats) = self.aw_cur.take().expect("aw in flight");
            self.w_q.extend(beats);
            self.aw_count += 1;
        }
        if self.out.w.is_some() && i.w_ready {
            self.w_cur = None;
        }
        if self.out.ar.is_some() && i.ar_ready {
            self.ar_cur = None;
            self.ar_count += 1;
        }
        if self.out.b_ready && i.b_valid {
            match self.b.get_mut(usize::from(i.b_id)) {
                Some(q) => q.push_back(i.b_resp),
                None => self.violations.push(format!("m_axi_bid {} out of range", i.b_id)),
            }
        }
        if self.out.r_ready && i.r_valid {
            match self.r.get_mut(usize::from(i.r_id)) {
                Some(q) => q.push_back((i.r_data.clone(), i.r_resp, i.r_last)),
                None => self.violations.push(format!("m_axi_rid {} out of range", i.r_id)),
            }
        }
    }

    pub fn drive(&mut self) -> &MmOut {
        if self.aw_cur.is_none() {
            self.aw_cur = self.aw_q.pop_front();
        }
        if self.w_cur.is_none() {
            self.w_cur = self.w_q.pop_front();
        }
        if self.ar_cur.is_none() {
            self.ar_cur = self.ar_q.pop_front();
        }
        self.out = MmOut {
            aw: self.aw_cur.as_ref().map(|(a, _)| a.clone()),
            w: self.w_cur.clone(),
            b_ready: true,
            ar: self.ar_cur.clone(),
            r_ready: self.r_total() < 256,
        };
        &self.out
    }
}

/// Split a write of `data` at byte address `addr` into INCR bursts for a `beat`-byte bus: <= 256 beats, never across a 4 KB page,
/// the first / last beat carrying strobes for the bytes inside the transfer.
pub fn plan_write(addr: u64, data: &[u8], beat: usize) -> Vec<(Aw, Vec<W>)> {
    let size = beat.trailing_zeros() as u8;
    let mut out = Vec::new();
    let (mut a, mut rest) = (addr, data);
    while !rest.is_empty() {
        let page_left = 4096 - (a & 4095) as usize;
        let bus_a = a & !(beat as u64 - 1);
        let max_bytes = page_left.min(256 * beat - (a - bus_a) as usize);
        let n = rest.len().min(max_bytes);
        let first_lane = (a - bus_a) as usize;
        let beats = (first_lane + n).div_ceil(beat);
        let mut ws = Vec::with_capacity(beats);
        for b in 0..beats {
            let mut w = W { data: vec![0; beat], strb: 0, last: b + 1 == beats };
            let lo = if b == 0 { first_lane } else { 0 };
            let hi = if b + 1 == beats { (first_lane + n) - b * beat } else { beat };
            for lane in lo..hi {
                w.data[lane] = rest[b * beat + lane - first_lane];
                w.strb |= 1 << lane;
            }
            ws.push(w);
        }
        out.push((Aw { addr: a, len: (beats - 1) as u8, size, burst: 1, id: 0 }, ws));
        a += n as u64;
        rest = &rest[n..];
    }
    out
}

/// The AR bursts of a read of `len` bytes at `addr` and, per burst, `(bytes to skip in the first beat, bytes wanted)`.
pub fn plan_read(addr: u64, len: usize, beat: usize) -> Vec<(Ar, usize, usize)> {
    let size = beat.trailing_zeros() as u8;
    let mut out = Vec::new();
    let (mut a, mut left) = (addr, len);
    while left > 0 {
        let page_left = 4096 - (a & 4095) as usize;
        let bus_a = a & !(beat as u64 - 1);
        let skip = (a - bus_a) as usize;
        let n = left.min(page_left).min(256 * beat - skip);
        let beats = (skip + n).div_ceil(beat);
        out.push((Ar { addr: a, len: (beats - 1) as u8, size, burst: 1, id: 0 }, skip, n));
        a += n as u64;
        left -= n;
    }
    out
}

/// One AXI4-Lite access.
#[derive(Clone, Copy, Debug)]
pub enum LiteOp {
    Write(u32, u32, u8),
    Read(u32),
}

#[derive(Default)]
pub struct LiteMaster {
    q: VecDeque<LiteOp>,
    cur: Option<LiteOp>,
    aw_done: bool,
    w_done: bool,
    ar_done: bool,
    /// Finished accesses in order: (read data or 0, resp).
    pub done: VecDeque<(u32, u8)>,
    out: LiteMOut,
}

impl LiteMaster {
    pub fn push(&mut self, op: LiteOp) {
        self.q.push_back(op);
    }

    pub fn sample(&mut self, i: &LiteMIn) {
        if self.out.aw.is_some() && i.aw_ready {
            self.aw_done = true;
        }
        if self.out.w.is_some() && i.w_ready {
            self.w_done = true;
        }
        if self.out.ar.is_some() && i.ar_ready {
            self.ar_done = true;
        }
        if let Some(op) = self.cur {
            match op {
                LiteOp::Write(..) if self.aw_done && self.w_done && i.b_valid && self.out.b_ready => {
                    self.done.push_back((0, i.b_resp));
                    self.cur = None;
                }
                LiteOp::Read(_) if self.ar_done && i.r_valid && self.out.r_ready => {
                    self.done.push_back((i.r_data, i.r_resp));
                    self.cur = None;
                }
                _ => {}
            }
        }
    }

    pub fn drive(&mut self) -> &LiteMOut {
        if self.cur.is_none() {
            self.cur = self.q.pop_front();
            self.aw_done = false;
            self.w_done = false;
            self.ar_done = false;
        }
        self.out = match self.cur {
            Some(LiteOp::Write(a, d, s)) => LiteMOut {
                aw: (!self.aw_done).then_some(a),
                w: (!self.w_done).then_some((d, s)),
                b_ready: true,
                ..Default::default()
            },
            Some(LiteOp::Read(a)) => LiteMOut { ar: (!self.ar_done).then_some(a), r_ready: true, ..Default::default() },
            None => LiteMOut::default(),
        };
        &self.out
    }
}
