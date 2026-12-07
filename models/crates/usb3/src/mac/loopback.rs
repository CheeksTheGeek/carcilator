// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Loopback and the Gen 1 BERT (USB 3.2 7.5.11, 6.8.4, 6.8.4.1, Tables 6-24..6-27), Gen 1x1 only: the loopback master (the port whose Polling.Configuration TS2 has the Loopback bit
//! set) and slave (the port that received it), the BERT ordered sets BRST, BDAT, BERC, BCNT, the slave's error counter EC, and the Loopback LFPS exit handshake.
//!
//! **Defined here** (the specification leaves them open): the slave retransmits the decoded 8b symbols one tick later (Loopback in the 8b domain, 7.5.11.3.1; an invalid group is
//! K28.4 already in `Item::Sym`); SKP symbols are retransmitted as received (no clock tolerance adjustment, both ends run one clock); the scrambler LFSR is FFFFh at the first BDAT
//! symbol (a COM resets it and the K28.7 that completes BRST does not advance it), every other symbol except SKP advances it; the master sends a SKP ordered set every 354 symbols;
//! the Loopback exit handshake is the U2 one (burst of at least 80 us, 6.9.2).

use super::*;
use std::collections::VecDeque;

/// The Gen 2 SKP and SKPEND symbols (Table 6-13).
const SKP_G2: u8 = 0xcc;
const SKPEND_G2: u8 = 0x33;

/// K28.3 (BERC / BCNT) and K28.7 (BRST) as 8b/10b control symbol values.
pub const K28_3: u8 = 0x7c;
pub const K28_7: u8 = 0xfc;

/// A step of the loopback master's program.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cmd {
    /// BRST: COM, K28.7 (resets the slave's EC and the LFSR).
    Brst,
    /// `n` BDAT symbols (scrambled zero).
    Bdat(u32),
    /// BERC: four K28.3; the slave answers with BCNT (K28.3 K28.3 EC EC).
    Berc,
    /// Leave Loopback: the Loopback LFPS exit handshake.
    Exit,
}

/// The loopback state of a port.
#[derive(Clone, Debug, Default)]
pub struct LoopState {
    /// Directed to be the loopback master (the Loopback bit in its Polling.Configuration TS2).
    pub master_req: bool,
    /// The master's program.
    pub program: VecDeque<Cmd>,
    /// Directed to become the loopback master from Recovery: the program, kept until the port has been in U0 for `Timing::lb_rec_delay` (then `master_req` is set and the port goes to Recovery).
    pub rec_program: Option<VecDeque<Cmd>>,
    master: bool,
    scr: Scr1,
    /// The slave's error count register EC (held at FFh), whether a BRST started the BERT, and the BERC position.
    pub ec: u8,
    bert: bool,
    pending_com: bool,
    berc_i: u8,
    berc_ec: u8,
    out: VecDeque<Sym>,
    /// Gen 2x2 slave: the symbols lane 1 sends back (7.5.11.2: a loopback is per lane).
    out1: VecDeque<Sym>,
    y: u32,
    wait: u32,
    hist: VecDeque<Sym>,
    /// The master: the error counts of the BCNT ordered sets received (EC from the slave), in order.
    pub reports: Vec<u8>,
    /// Symbols the master sent in BDAT chunks and the BERC / BRST ordered sets it sent.
    pub bdat_tx: u64,
    pub brst_tx: u32,
    pub berc_tx: u32,
    /// Slave: BDAT symbols compared and BCNT answers sent.
    pub bdat_rx: u64,
    pub bcnt_tx: u32,
    /// Slave: BRST ordered sets seen.
    pub brst_rx: u32,
    pub exits: u32,
    /// Master: BRST probes sent before the slave's echo came back (the entry handshake); the echo of a BRST has been seen.
    pub probes: u32,
    synced: bool,
    /// Slave: the first COM arrived (symbol lock): nothing is retransmitted before it.
    locked: bool,
    /// Gen 2 (no BERT, 6.8.4): data blocks the master sent (the program's `Bdat(n)` is `n` blocks), blocks queued to send, data blocks since the last SKP ordered sets, blocks
    /// received back, blocks of the master's pattern that came back wrong or missing, the next block number expected back, and the symbols of the block being received.
    pub g2_sent: u32,
    g2_left: u32,
    g2_since_skp: u32,
    pub g2_rx_ok: u32,
    pub g2_rx_err: u32,
    g2_next: [Option<u32>; 2],
    g2_acc: [Vec<u8>; 2],
    /// Slave: SKP symbols seen in the current run per lane, the SKP ordered sets seen and the action taken on the current one (`Timing::lb_skp`).
    skp_n: [u32; 2],
    skp_os: [u32; 2],
    skp_act: [u8; 2],
    /// SKP ordered sets the slave lengthened / shortened.
    pub skp_added: u32,
    pub skp_removed: u32,
    /// Gen 1x2 master: symbols per lane since the last SKP ordered set.
    y2: u32,
}

/// The Gen 2 loopback test block number `idx` (defined here: the first two symbols are the block number, the other fourteen a function of it that no idle sequence or scrambler
/// state produces, so that the master tells its own pattern from the slave's idle blocks before the loop starts).
pub fn g2_block(idx: u32) -> [u8; 16] {
    let mut b = [0u8; 16];
    b[0] = idx as u8;
    b[1] = (idx >> 8) as u8;
    for (j, x) in b.iter_mut().enumerate().skip(2) {
        *x = (idx.wrapping_mul(31) as u8) ^ (j as u8).wrapping_mul(7) ^ 0xa5;
    }
    b
}

/// The Gen 1x2 test block of lane `lane` (defined here): lane 0 carries `g2_block`, lane 1 the same block number with the other fourteen symbols inverted, so that a slave that
/// swaps or mixes up its lanes is told from one that does not.
pub fn lane_block(idx: u32, lane: usize) -> [u8; 16] {
    let mut b = g2_block(idx);
    if lane != 0 {
        for x in b.iter_mut().skip(2) {
            *x ^= 0x3c;
        }
    }
    b
}

impl Mac {
    /// Direct this port to be the loopback master in its next Polling (the Loopback bit in the TS2 it sends in Polling.Configuration) running `program` in Loopback.Active.
    pub fn set_loopback_master(&mut self, program: &[Cmd]) {
        self.lb.master_req = true;
        self.lb.program = program.iter().copied().collect();
    }

    /// Direct this port to be the loopback master from Recovery (7.5.10.5.2): it trains to U0, and `Timing::lb_rec_delay` ticks later goes to Recovery, asserts the Loopback bit in the TS2
    /// of Recovery.Configuration and leaves Recovery.Idle for Loopback.Active, where it runs `program`; the partner enters Loopback as the slave on the bit.
    pub fn set_loopback_master_from_recovery(&mut self, program: &[Cmd]) {
        self.lb.rec_program = Some(program.iter().copied().collect());
    }

    /// The error counts the loopback master read from the slave's BCNT ordered sets.
    pub fn bert_reports(&self) -> &[u8] {
        &self.lb.reports
    }

    /// The loopback state (counters).
    pub fn loopback(&self) -> &LoopState {
        &self.lb
    }

    pub(super) fn lb_enter(&mut self, master: bool) {
        self.set(L::LoopActive);
        let prog = std::mem::take(&mut self.lb.program);
        self.lb = LoopState { master_req: self.lb.master_req, program: prog, master, ..LoopState::default() };
        self.lb.exits = 0;
        if master && self.cfg.gen2 {
            // the master's test blocks start on the line's block grid (the receiver's PHY frames 16-symbol blocks from the last control block: a block that starts off the grid would put
            // the master's SKP ordered sets and its test data in the wrong blocks): the block the idle stream left open is completed first
            let pos = if self.tx.x2 {
                self.tx.lt2.clear();
                self.tx.lt2.pop_lane_pos()
            } else {
                self.tx.g2.clear();
                self.tx.g2.pop_pos()
            };
            for _ in 0..(16 - pos) % 16 {
                self.lb.out.push_back(Sym::d(0x5a));
            }
        }
    }

    /// The slave's retransmit queue of `lane`.
    fn lb_q(&mut self, lane: usize) -> &mut VecDeque<Sym> {
        if lane == 0 {
            &mut self.lb.out
        } else {
            &mut self.lb.out1
        }
    }

    /// The slave queues `s` on `lane`; a SKP ordered set may be lengthened or shortened by one unit (`Timing::lb_skp`): Gen 1 consumes or inserts whole SKP ordered sets (two SKP
    /// symbols), Gen 2 adds or removes four SKP symbols (6.8.4; the modified ordered set keeps 4..36 SKP symbols followed by SKPEND, 6.4.3.2).
    fn lb_push(&mut self, lane: usize, s: Sym) {
        let skp = if self.cfg.gen2 { SKP_G2 } else { SKP };
        if !(s.k && s.d == skp) {
            self.lb.skp_n[lane] = 0;
            self.lb_q(lane).push_back(s);
            return;
        }
        let unit = if self.cfg.gen2 { 4 } else { 2 };
        let n = self.lb.skp_n[lane];
        self.lb.skp_n[lane] += 1;
        if n == 0 {
            let os = self.lb.skp_os[lane];
            self.lb.skp_os[lane] += 1;
            self.lb.skp_act[lane] = match self.cfg.lb_skp {
                1 => 1,
                2 => 2,
                3 if os.is_multiple_of(2) => 1,
                3 => 2,
                _ => 0,
            };
            if self.fault == Fault::LoopSkp {
                self.lb.skp_act[lane] = 3;
            }
        }
        match self.lb.skp_act[lane] {
            2 if n < unit => {
                if n + 1 == unit && lane == 0 {
                    self.lb.skp_removed += 1;
                }
            }
            1 if n == 0 => {
                for _ in 0..unit {
                    self.lb_q(lane).push_back(s);
                }
                if lane == 0 {
                    self.lb.skp_added += 1;
                }
                self.lb_q(lane).push_back(s);
            }
            // the defect: Gen 1 one extra SKP symbol (an odd number: not a whole ordered set), Gen 2 twenty extra (more than the 36 SKP symbols of 6.4.3.3)
            3 if n == 0 => {
                for _ in 0..(if self.cfg.gen2 { 20 } else { 1 }) {
                    self.lb_q(lane).push_back(s);
                }
                self.lb_q(lane).push_back(s);
            }
            _ => self.lb_q(lane).push_back(s),
        }
    }

    /// One symbol of lane `lane` received in Gen 1x2 Loopback.Active (7.5.11.2: per lane; BERT is Gen 1x1 only, 7.5.11.3.1). The slave retransmits it; the master collects the test
    /// blocks of each lane (the numbered 16-symbol blocks of `lane_block`, started by a COM and cut by every control symbol) and compares them.
    pub(super) fn lb_rx_g1x2(&mut self, lane: usize, s: Sym) {
        if !self.lb.master {
            if s.k && s.d == COM {
                self.lb.locked = true;
            }
            if !self.lb.locked {
                return;
            }
            let mut s = s;
            if !s.k && self.fault == Fault::LoopMute {
                s = Sym::d(0);
            }
            if !s.k && lane == 0 {
                self.lb.bdat_rx += 1;
                if self.fault == Fault::LoopCorrupt(self.lb.bdat_rx as u32) {
                    s = Sym::d(s.d ^ 0x01);
                }
            }
            self.lb_push(lane, s);
            return;
        }
        if s.k {
            if s.d == COM && lane == 0 {
                self.lb.synced = true;
            }
            self.lb.g2_acc[lane].clear();
            return;
        }
        self.lb.g2_acc[lane].push(s.d);
        if self.lb.g2_acc[lane].len() < 16 {
            return;
        }
        let blk: Vec<u8> = std::mem::take(&mut self.lb.g2_acc[lane]);
        let idx = u32::from(blk[0]) | u32::from(blk[1]) << 8;
        let good = blk[..] == lane_block(idx, lane)[..];
        match (self.lb.g2_next[lane], good) {
            (None, false) => {}
            (_, false) => {
                self.lb.g2_rx_err += 1;
                self.lb.g2_next[lane] = self.lb.g2_next[lane].map(|n| n + 1);
            }
            (n, true) => {
                if n.is_some_and(|n| n != idx) {
                    self.lb.g2_rx_err += 1;
                }
                self.lb.g2_rx_ok += 1;
                self.lb.g2_next[lane] = Some(idx + 1);
            }
        }
    }

    /// Gen 1x2 Loopback.Active (7.5.11): the slave sends both lanes back, the master sends COM probes until one comes back (the entry handshake as at Gen 1x1, defined here), then
    /// `Bdat(n)` test blocks per lane with a SKP ordered set after every 354 symbols, and leaves when the echoes are back.
    fn run_loop_active_g1x2(&mut self) -> Item {
        if self.lfps_rx_prev && self.lfps_rx_len >= self.cfg.ns(300) {
            self.set(L::LoopExit);
            return self.run_loop_exit();
        }
        if !self.lb.master {
            return match (self.lb.out.pop_front(), self.lb.out1.pop_front()) {
                (Some(a), Some(b)) => Item::Sym2(a, b),
                _ => Item::Idle,
            };
        }
        if self.lb.out.is_empty() {
            if !self.lb.synced && self.cfg.lb_wait_slave {
                self.lb.out.push_back(Sym::k(COM));
                self.lb.out1.push_back(Sym::k(COM));
                self.lb.probes += 1;
            } else if self.lb.y2 >= 354 {
                self.lb.y2 -= 354;
                for _ in 0..2 {
                    self.lb.out.push_back(Sym::k(SKP));
                    self.lb.out1.push_back(Sym::k(SKP));
                }
            } else if self.lb.g2_left > 0 || matches!(self.lb.program.front(), Some(Cmd::Bdat(_))) {
                if self.lb.g2_left == 0 {
                    if let Some(Cmd::Bdat(n)) = self.lb.program.pop_front() {
                        self.lb.g2_left = n;
                    }
                }
                self.lb.g2_left = self.lb.g2_left.saturating_sub(1);
                self.send_g1x2_block();
            } else if matches!(self.lb.program.front(), Some(Cmd::Exit)) {
                let back = self.lb.g2_rx_ok + self.lb.g2_rx_err;
                if self.lb.g2_next[0].is_none() && self.lb.wait < 4000 || back + 16 < self.lb.g2_sent * 2 && self.lb.wait < 4000 {
                    self.lb.wait += 1;
                    self.send_g1x2_block();
                } else {
                    self.set(L::LoopExit);
                    return self.run_loop_exit();
                }
            } else if self.lb.program.pop_front().is_none() {
                self.send_g1x2_block();
            }
        }
        match (self.lb.out.pop_front(), self.lb.out1.pop_front()) {
            (Some(a), Some(b)) => {
                if !(a.k && a.d == SKP) {
                    self.lb.y2 += 1;
                }
                Item::Sym2(a, b)
            }
            _ => Item::Idle,
        }
    }

    fn send_g1x2_block(&mut self) {
        let idx = self.lb.g2_sent;
        self.lb.g2_sent += 1;
        // the first block of a stream follows a COM (the alignment mark the receivers cut blocks from)
        if idx == 0 {
            self.lb.out.push_back(Sym::k(COM));
            self.lb.out1.push_back(Sym::k(COM));
        }
        for (a, b) in lane_block(idx, 0).into_iter().zip(lane_block(idx, 1)) {
            self.lb.out.push_back(Sym::d(a));
            self.lb.out1.push_back(Sym::d(b));
        }
    }

    /// One symbol received in Gen 2 Loopback.Active on lane `lane`: the slave sends every symbol (block) back as received on the same lane, SKP ordered sets included (no
    /// adjustment: both ends run one clock); the master collects the data blocks of each lane and checks them against the pattern.
    fn lb_rx_g2_lane(&mut self, lane: usize, s: Sym) {
        if !self.lb.master {
            let mut s = s;
            if !s.k && self.fault == Fault::LoopMute {
                s = Sym::d(0x5a);
            }
            if !s.k && lane == 0 {
                self.lb.bdat_rx += 1;
                if self.fault == Fault::LoopCorrupt(self.lb.bdat_rx as u32) {
                    s = Sym::d(s.d ^ 0x01);
                }
            }
            self.lb_push(lane, s);
            return;
        }
        if s.k {
            self.lb.g2_acc[lane].clear();
            return;
        }
        self.lb.g2_acc[lane].push(s.d);
        if self.lb.g2_acc[lane].len() < 16 {
            return;
        }
        let blk: Vec<u8> = std::mem::take(&mut self.lb.g2_acc[lane]);
        let idx = u32::from(blk[0]) | u32::from(blk[1]) << 8;
        let good = blk[..] == g2_block(idx)[..];
        match (self.lb.g2_next[lane], good) {
            // the slave's own idle blocks before it loops back
            (None, false) => {}
            (_, false) => {
                self.lb.g2_rx_err += 1;
                self.lb.g2_next[lane] = self.lb.g2_next[lane].map(|n| n + 1);
            }
            (n, true) => {
                if n.is_some_and(|n| n != idx) {
                    self.lb.g2_rx_err += 1;
                }
                self.lb.g2_rx_ok += 1;
                self.lb.g2_next[lane] = Some(idx + 1);
            }
        }
    }

    /// The item Loopback.Active sends this tick (Gen 2): the master's queue on both lanes of a Gen 2x2 line, the slave's two lane queues independently.
    fn lb_out_item(&mut self) -> Item {
        if !self.tx.x2 {
            return match self.lb.out.pop_front() {
                Some(s) => Item::Sym(s),
                None => Item::Idle,
            };
        }
        if self.lb.master {
            return match self.lb.out.pop_front() {
                Some(s) => Item::Sym2(s, s),
                None => Item::Idle,
            };
        }
        match (self.lb.out.pop_front(), self.lb.out1.pop_front()) {
            (Some(a), Some(b)) => Item::Sym2(a, b),
            (Some(a), None) => Item::Sym2One(0, a),
            (None, Some(b)) => Item::Sym2One(1, b),
            (None, None) => Item::Idle,
        }
    }

    /// Lane 0 / lane 1 of a Gen 2x2 loopback receive tick (`Mac::tick`).
    pub(super) fn lb_rx2(&mut self, lane: usize, s: Sym) {
        if self.cfg.gen2 {
            self.lb_rx_g2_lane(lane, s);
        } else {
            self.lb_rx_g1x2(lane, s);
        }
    }

    /// Gen 2 Loopback.Active: the slave echoes, the master sends its blocks (a SKP ordered set pair after every 40 data blocks: 2 x Z, 6.4.3.3 rule 3) and leaves when the program
    /// is done and the echoes of what it sent have come back.
    fn run_loop_active_g2(&mut self) -> Item {
        if self.lfps_rx_prev && self.lfps_rx_len >= self.cfg.ns(300) {
            self.set(L::LoopExit);
            return self.run_loop_exit();
        }
        if !self.lb.master {
            return self.lb_out_item();
        }
        if self.lb.out.is_empty() {
            if self.lb.g2_since_skp >= 40 {
                self.lb.g2_since_skp = 0;
                for _ in 0..2 {
                    for _ in 0..20 {
                        self.lb.out.push_back(Sym::k(SKP_G2));
                    }
                    self.lb.out.push_back(Sym::k(SKPEND_G2));
                    for _ in 0..3 {
                        self.lb.out.push_back(Sym::k(0x40));
                    }
                }
            } else if self.lb.g2_left > 0 || matches!(self.lb.program.front(), Some(Cmd::Bdat(_))) {
                if self.lb.g2_left == 0 {
                    if let Some(Cmd::Bdat(n)) = self.lb.program.pop_front() {
                        self.lb.g2_left = n;
                    }
                }
                self.lb.g2_left = self.lb.g2_left.saturating_sub(1);
                self.send_g2_block();
            } else if matches!(self.lb.program.front(), Some(Cmd::Exit)) {
                // the echoes of the blocks sent have to come back first (the slave started a little late: only blocks it saw can come back)
                let back = self.lb.g2_rx_ok + self.lb.g2_rx_err;
                let lanes = if self.tx.x2 { 2 } else { 1 };
                if self.lb.g2_next[0].is_none() && self.lb.wait < 4000 || back + 8 * lanes < self.lb.g2_sent * lanes && self.lb.wait < 4000 {
                    self.lb.wait += 1;
                    self.send_g2_block();
                } else {
                    self.set(L::LoopExit);
                    return self.run_loop_exit();
                }
            } else {
                // Brst / Berc do not exist at Gen 2 (6.8.4); anything else keeps the stream going
                if self.lb.program.pop_front().is_none() {
                    self.send_g2_block();
                }
            }
        }
        self.lb_out_item()
    }

    fn send_g2_block(&mut self) {
        let b = g2_block(self.lb.g2_sent);
        self.lb.g2_sent += 1;
        self.lb.g2_since_skp += 1;
        for d in b {
            self.lb.out.push_back(Sym::d(d));
        }
    }

    /// One symbol received in Loopback.Active (the parser is bypassed).
    pub(super) fn lb_rx(&mut self, s: Sym) {
        if self.cfg.gen2 {
            return self.lb_rx_g2_lane(0, s);
        }
        if self.lb.master {
            self.lb.hist.push_back(s);
            if self.lb.hist.len() > 4 {
                self.lb.hist.pop_front();
            }
            let h: Vec<Sym> = self.lb.hist.iter().copied().collect();
            if h.len() >= 2 && h[h.len() - 2] == Sym::k(COM) && h[h.len() - 1] == Sym::k(K28_7) {
                self.lb.synced = true;
            }
            if h.len() == 4 && h[0] == Sym::k(K28_3) && h[1] == Sym::k(K28_3) && !h[2].k && !h[3].k && h[2].d == h[3].d && self.lb.berc_tx as usize > self.lb.reports.len() {
                self.lb.reports.push(h[2].d);
            }
            return;
        }
        let fault = self.fault;
        if !(s.k && s.d == SKP) {
            self.lb.skp_n[0] = 0;
        }
        let lb = &mut self.lb;
        if s.k && s.d == COM {
            lb.locked = true;
        }
        if !lb.locked {
            return;
        }
        let out = if s.k && s.d == COM {
            lb.scr.lfsr = 0xffff;
            lb.pending_com = true;
            s
        } else if s.k && s.d == K28_7 && lb.pending_com {
            lb.pending_com = false;
            lb.brst_rx += 1;
            lb.bert = true;
            lb.ec = 0;
            lb.berc_i = 0;
            s
        } else if s.k && s.d == SKP {
            self.lb_push(0, s);
            return;
        } else if s.k && s.d == K28_3 && lb.bert {
            lb.pending_com = false;
            lb.scr.step(s.d, true, false);
            if lb.berc_i == 0 {
                lb.berc_ec = lb.ec;
            }
            let o = match lb.berc_i {
                _ if fault == Fault::LoopBerc => s,
                0 | 1 => Sym::k(K28_3),
                _ if fault == Fault::LoopEc => Sym::d(lb.berc_ec.wrapping_add(1)),
                _ => Sym::d(lb.berc_ec),
            };
            lb.berc_i = (lb.berc_i + 1) % 4;
            if lb.berc_i == 0 {
                lb.bcnt_tx += 1;
            }
            o
        } else if !s.k && lb.bert {
            lb.pending_com = false;
            let want = lb.scr.step(0, false, true);
            lb.bdat_rx += 1;
            if s.d != want {
                lb.ec = lb.ec.saturating_add(1);
            }
            if fault == Fault::LoopCorrupt(lb.bdat_rx as u32) {
                lb.ec = lb.ec.saturating_add(1);
                Sym::d(s.d ^ 0x01)
            } else {
                s
            }
        } else {
            lb.pending_com = false;
            if lb.bert && s.k && s.d == crate::code::SUB {
                // an invalid code group of the master's stream (8b domain, ECN Gen1 Passthrough Loopback: K28.4 in its place) is compared with the BDAT sequence: an error (6.8.4.1)
                lb.ec = lb.ec.saturating_add(1);
            }
            lb.scr.step(s.d, s.k, false);
            s
        };
        lb.out.push_back(out);
    }

    /// Loopback.Active: the slave retransmits, the master runs its program.
    pub(super) fn run_loop_active(&mut self) -> Item {
        if self.cfg.gen2 {
            return self.run_loop_active_g2();
        }
        if self.x2_on {
            return self.run_loop_active_g1x2();
        }
        // the Loopback LFPS exit handshake: LFPS from the partner (the master directed to exit)
        if self.lfps_rx_prev && self.lfps_rx_len >= self.cfg.ns(300) {
            self.set(L::LoopExit);
            return self.run_loop_exit();
        }
        if !self.lb.master {
            return match self.lb.out.pop_front() {
                Some(s) => Item::Sym(s),
                None => Item::Idle,
            };
        }
        if self.lb.out.is_empty() && !self.lb.synced && self.cfg.lb_wait_slave {
            // Loopback entry (defined here: 7.5.11 has no handshake, the two ports leave Polling.Idle independently and a BRST sent before the slave is in Loopback.Active is lost): the master
            // sends BRST ordered sets ("any number of consecutive BRST may be received", 6.8.4.1) until one comes back, which only a slave in Loopback.Active retransmits (7.5.11.3.1)
            self.lb.scr.lfsr = 0xffff;
            self.lb.out.push_back(Sym::k(COM));
            self.lb.out.push_back(Sym::k(K28_7));
            self.lb.probes += 1;
        } else if self.lb.out.is_empty() {
            // the master's next command; after a BERC it goes on with BDAT until the BCNT came back (or 4000 ticks passed)
            let waiting = self.lb.reports.len() < self.lb.berc_tx as usize && self.lb.wait < 4000;
            if waiting {
                self.lb.wait += 1;
            } else {
                self.lb.wait = 0;
            }
            let cmd = if waiting { None } else { self.lb.program.pop_front() };
            match cmd {
                Some(Cmd::Brst) => {
                    self.lb.scr.lfsr = 0xffff;
                    self.lb.out.push_back(Sym::k(COM));
                    self.lb.out.push_back(Sym::k(K28_7));
                    self.lb.brst_tx += 1;
                }
                Some(Cmd::Bdat(n)) => {
                    for _ in 0..n {
                        let mut d = self.lb.scr.step(0, false, true);
                        if self.fault == Fault::LoopBdat(self.lb.bdat_tx as u32 + 1) {
                            d ^= 0x01;
                        }
                        self.lb.bdat_tx += 1;
                        self.lb.out.push_back(Sym::d(d));
                    }
                }
                Some(Cmd::Berc) => {
                    for _ in 0..4 {
                        self.lb.scr.step(K28_3, true, false);
                        self.lb.out.push_back(Sym::k(K28_3));
                    }
                    self.lb.berc_tx += 1;
                }
                Some(Cmd::Exit) => {
                    self.set(L::LoopExit);
                    return self.run_loop_exit();
                }
                None => {
                    // BERT goes on (BDAT) until the loopback is terminated
                    let d = self.lb.scr.step(0, false, true);
                    self.lb.out.push_back(Sym::d(d));
                    self.lb.bdat_tx += 1;
                }
            }
        }
        // a SKP ordered set every 354 symbols (it does not advance the LFSR)
        if self.lb.y >= 354 {
            self.lb.y -= 354;
            self.lb.out.push_front(Sym::k(SKP));
            self.lb.out.push_front(Sym::k(SKP));
        }
        match self.lb.out.pop_front() {
            Some(s) => {
                if !(s.k && s.d == SKP) {
                    self.lb.y += 1;
                }
                Item::Sym(s)
            }
            None => Item::Idle,
        }
    }

    /// Loopback.Exit (7.5.11.4): the Loopback LFPS exit handshake, 2 ms timer; Rx.Detect on success.
    pub(super) fn run_loop_exit(&mut self) -> Item {
        let age = self.now - self.t_st;
        let burst = self.cfg.u2_exit_burst;
        if age >= self.cfg.ns(2_000_000) {
            self.set(L::Inactive);
            return Item::Idle;
        }
        if self.lb.master {
            if age >= burst && self.lfps_rx_prev && self.lfps_rx_len >= self.cfg.ns(120) {
                self.lb.exits += 1;
                self.stats.lb_exits += 1;
                self.set(L::RxDetectQuiet);
                return Item::Idle;
            }
            return Item::Lfps;
        }
        // the slave answers with its own burst, and leaves when the master's has ended
        if age >= burst && !self.lfps_rx_prev {
            self.lb.exits += 1;
            self.stats.lb_exits += 1;
            self.set(L::RxDetectQuiet);
            return Item::Idle;
        }
        Item::Lfps
    }
}
