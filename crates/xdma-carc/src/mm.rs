// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The AXI4 memory-mapped master (m_axi_*) the DMA engines share, and the AXI4-Lite master (m_axil_*) of the BAR.
//! Channel handshakes are taken at the edge from what was driven the cycle before and what the user drives now; new beats
//! become visible the next cycle (`sample` before the engines run, `drive` after).

use crate::io::{Ar, Aw, LiteMIn, LiteMOut, MmIn, MmOut, W};
use std::collections::VecDeque;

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

    pub fn aw_pending(&self) -> usize {
        self.aw_q.len() + usize::from(self.aw_cur.is_some())
    }

    pub fn ar_pending(&self) -> usize {
        self.ar_q.len() + usize::from(self.ar_cur.is_some())
    }

    fn r_total(&self) -> usize {
        self.r.iter().map(|q| q.len()).sum()
    }

    /// The edge: handshakes of what was driven last cycle.
    pub fn sample(&mut self, i: &MmIn) {
        if self.out.aw.is_some() && i.aw_ready {
            let (_, beats) = self.aw_cur.take().expect("aw in flight");
            // the data beats follow the address (a slave may rely on AW first)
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

    pub fn busy(&self) -> bool {
        self.cur.is_some() || !self.q.is_empty()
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
