// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The CEC line (HDMI Supplement 1): message and block framing, a time-driven node model (initiator with arbitration, signal free time, retransmission and
//! acknowledge sampling; follower with validation, acknowledge, error notification and message delivery), a small wired-AND bench and the line checker
//! ([`CecRule`]). The line is open drain: a node's output is "pull low", the line is high when nobody pulls it low.

use crate::mutation::{enabled, lim};
use crate::rules::CecRule;
use crate::{Ps, US, Violation};
use std::collections::VecDeque;

/// The nominal data bit period (CEC Figure 4).
pub const BIT: Ps = 2_400 * US;
pub const START_LOW: Ps = 3_700 * US;
pub const START_PERIOD: Ps = 4_500 * US;
pub const ONE_LOW: Ps = 600 * US;
pub const ZERO_LOW: Ps = 1_500 * US;
pub const SAMPLE: Ps = 1_050 * US;
/// The follower's error notification low time: 1.5 nominal bit periods (CEC 7.4 gives 1.4 .. 1.6).
pub const ERROR_LOW: Ps = 3_600 * US;
pub const MAX_BLOCKS: usize = 16;

/// A CEC message: initiator and destination logical addresses, an optional opcode and its operands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Msg {
    pub init: u8,
    pub dest: u8,
    pub op: Option<u8>,
    pub operands: Vec<u8>,
}

impl Msg {
    pub fn poll(init: u8, dest: u8) -> Msg {
        Msg { init, dest, op: None, operands: vec![] }
    }
    pub fn new(init: u8, dest: u8, op: u8, operands: &[u8]) -> Msg {
        Msg { init, dest, op: Some(op), operands: operands.to_vec() }
    }
    /// The blocks `(byte, eom)`.
    pub fn blocks(&self) -> Vec<(u8, bool)> {
        let mut v = vec![((self.init & 0xF) << 4 | (self.dest & 0xF), self.op.is_none())];
        if let Some(op) = self.op {
            v.push((op, self.operands.is_empty()));
            for (i, b) in self.operands.iter().enumerate() {
                v.push((*b, i + 1 == self.operands.len()));
            }
        }
        v
    }
    pub fn broadcast(&self) -> bool {
        self.dest == 15
    }
    /// The bits of the frame after the start bit, ACK bits as the initiator sends them (1): `(bit, is_ack_bit, block index, bit index in block)`.
    fn bits(&self) -> Vec<bool> {
        let mut v = Vec::new();
        for (byte, eom) in self.blocks() {
            for i in (0..8).rev() {
                v.push((byte >> i) & 1 != 0);
            }
            v.push(eom);
            v.push(true);
        }
        v
    }
}

/// Minimum operand blocks of the opcodes the models know (CEC Tables 8-26).
pub fn min_operands(op: u8) -> Option<usize> {
    Some(match op {
        0x00 => 2,
        0x04 | 0x0D | 0x36 | 0x46 | 0x83 | 0x8C | 0x9F => 0,
        0x47 | 0x8E | 0x9E => 1,
        0x80 => 4,
        0x82 | 0x86 | 0x9D => 2,
        0x84 | 0x87 => 3,
        _ => return None,
    })
}

#[derive(Clone, Debug)]
struct Job {
    msg: Msg,
    tries: u32,
    /// Signal free time in bit periods before the next attempt.
    free: u32,
}

#[derive(Clone, Debug)]
struct Tx {
    job: Job,
    bits: Vec<bool>,
    /// Index of the next data bit to start (the start bit is `started == false`).
    idx: usize,
    started: bool,
    next_at: Ps,
    release_at: Option<Ps>,
    sample_at: Option<Ps>,
    cur_bit: bool,
    cur_idx: usize,
}

/// Outcome of a transmit attempt sequence.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TxResult {
    pub msg: Msg,
    /// Every block acknowledged as required.
    pub ok: bool,
    pub attempts: u32,
    pub t_end: Ps,
}

/// A CEC node: initiator and follower on one open-drain line.
#[derive(Clone, Debug)]
pub struct CecNode {
    /// Logical address this node answers to (15: unregistered, answers broadcasts only).
    pub addr: u8,
    /// Do not acknowledge anything (a powered-off or silent device).
    pub silent: bool,
    /// Reject broadcast messages (drive 0 in the ACK bit of a broadcast).
    pub reject_broadcast: bool,
    /// How long the node holds the line low for an acknowledge and for an error notification (fault injection: the specified values by default).
    pub ack_low: Ps,
    pub error_low: Ps,
    q: VecDeque<Job>,
    tx: Option<Tx>,
    drive_tx: bool,
    drive_ack_until: Option<Ps>,
    drive_err_until: Option<Ps>,
    last_line: bool,
    /// Time of the latest falling edge seen.
    pub last_fall: Option<Ps>,
    // receive
    phase: u8,
    rx_fall: Ps,
    rx_rise: Ps,
    start_fall: Ps,
    first_bit: bool,
    sample_at: Option<Ps>,
    bit_i: usize,
    blk: u8,
    eom: bool,
    blocks: Vec<(u8, bool)>,
    pub received: Vec<Msg>,
    pub results: Vec<TxResult>,
    pub arb_lost: u32,
    pub errors_sent: u32,
}

impl CecNode {
    pub fn new(addr: u8) -> CecNode {
        CecNode {
            addr,
            silent: false,
            reject_broadcast: false,
            ack_low: ZERO_LOW,
            error_low: ERROR_LOW,
            q: VecDeque::new(),
            tx: None,
            drive_tx: false,
            drive_ack_until: None,
            drive_err_until: None,
            last_line: true,
            last_fall: None,
            phase: 0,
            rx_fall: 0,
            rx_rise: 0,
            start_fall: 0,
            first_bit: false,
            sample_at: None,
            bit_i: 0,
            blk: 0,
            eom: false,
            blocks: Vec::new(),
            received: Vec::new(),
            results: Vec::new(),
            arb_lost: 0,
            errors_sent: 0,
        }
    }

    /// Queue a message for transmission (the initiator address is `msg.init`).
    pub fn send(&mut self, msg: Msg) {
        self.q.push_back(Job { msg, tries: 0, free: 5 });
    }

    pub fn idle(&self) -> bool {
        self.q.is_empty() && self.tx.is_none()
    }

    /// Earliest time the node wants an evaluation without an input change.
    pub fn wake(&self) -> Option<Ps> {
        let mut w: Vec<Ps> = Vec::new();
        if let Some(t) = &self.tx {
            w.push(t.next_at);
            w.extend(t.release_at);
            w.extend(t.sample_at);
        } else if !self.q.is_empty() {
            let need = self.q[0].free as u64 * BIT;
            w.push(self.last_fall.map_or(0, |f| f + need));
        }
        w.extend(self.drive_ack_until);
        w.extend(self.drive_err_until);
        w.extend(self.sample_at);
        if self.phase == 2 {
            w.push(self.rx_rise.max(self.rx_fall) + 2_750 * US + 1);
        }
        w.into_iter().min()
    }

    /// Evaluate at time `t` with the resolved line level; returns whether this node pulls the line low.
    pub fn eval(&mut self, t: Ps, line: bool) -> bool {
        for _ in 0..64 {
            if !self.step(t, line) {
                break;
            }
        }
        self.drive_tx || self.drive_ack_until.is_some_and(|u| t < u) || self.drive_err_until.is_some_and(|u| t < u)
    }

    fn step(&mut self, t: Ps, line: bool) -> bool {
        let mut again = false;
        if line != self.last_line {
            self.last_line = line;
            if line {
                self.rise(t);
            } else {
                self.fall(t);
            }
        }
        if let Some(u) = self.drive_ack_until
            && t >= u
        {
            self.drive_ack_until = None;
        }
        if let Some(u) = self.drive_err_until
            && t >= u
        {
            self.drive_err_until = None;
        }
        // transmit timers
        if let Some(tx) = &mut self.tx {
            if let Some(r) = tx.release_at
                && t >= r
            {
                tx.release_at = None;
                self.drive_tx = false;
            }
            if let Some(s) = tx.sample_at
                && t >= s
            {
                tx.sample_at = None;
                again = true;
                self.tx_sample(line, t);
            }
        }
        if let Some(tx) = &self.tx
            && t >= tx.next_at
        {
            let at = tx.next_at;
            self.tx_next_bit(at);
            again = true;
        } else if self.tx.is_none()
            && let Some(job) = self.q.front()
            && line
            && self.phase == 0
            && self.drive_err_until.is_none()
            && self.last_fall.is_none_or(|f| t >= f + job.free as u64 * BIT)
        {
            let job = self.q.pop_front().unwrap();
            let bits = job.msg.bits();
            self.tx = Some(Tx { job, bits, idx: 0, started: false, next_at: t, release_at: None, sample_at: None, cur_bit: true, cur_idx: 0 });
            again = true;
        }
        // receive timers
        if let Some(s) = self.sample_at
            && t >= s
        {
            self.sample_at = None;
            self.push_bit(line);
        }
        if self.phase == 2 && line && t > self.rx_rise.max(self.rx_fall) + 2_750 * US {
            self.frame_end(t);
        }
        again
    }

    fn tx_next_bit(&mut self, at: Ps) {
        let mut done = false;
        let mut bit_low = 0;
        {
            let tx = self.tx.as_mut().unwrap();
            if !tx.started {
                tx.started = true;
                bit_low = START_LOW;
                tx.next_at = at + START_PERIOD;
                tx.sample_at = None;
            } else if tx.idx >= tx.bits.len() {
                done = true;
            } else {
                let b = tx.bits[tx.idx];
                tx.cur_bit = b;
                tx.cur_idx = tx.idx;
                tx.idx += 1;
                bit_low = if b { ONE_LOW } else { ZERO_LOW };
                tx.next_at = at + BIT;
                tx.sample_at = Some(at + SAMPLE);
            }
            if !done {
                tx.release_at = Some(at + bit_low);
            }
        }
        if done {
            // the previous (final) bit period has elapsed: the frame is complete
            let tx = self.tx.take().unwrap();
            self.finish(tx.job, true, at);
        } else {
            self.drive_tx = true;
            if self.last_fall.is_none_or(|f| f < at) {
                self.last_fall = Some(at);
            }
        }
    }

    fn tx_sample(&mut self, line: bool, t: Ps) {
        let Some(tx) = &self.tx else {
            return;
        };
        let in_block = tx.cur_idx % 10;
        let sent = tx.cur_bit;
        let ack_bit = in_block == 9;
        let block = tx.cur_idx / 10;
        if ack_bit {
            let broadcast = tx.job.msg.broadcast();
            let low = !line;
            let ok = if broadcast { !low } else { low };
            if !ok {
                let tx = self.tx.take().unwrap();
                self.drive_tx = false;
                self.finish(tx.job, false, t);
            }
            let _ = block;
        } else if sent && !line {
            // transmitting 1 but the line is low: arbitration lost during the initiator address, else a collision
            let arb = in_block < 4 && block == 0;
            let tx = self.tx.take().unwrap();
            self.drive_tx = false;
            if arb {
                self.arb_lost += 1;
                let mut job = tx.job;
                job.free = 5;
                self.q.push_front(job);
            } else {
                self.finish(tx.job, false, t);
            }
        }
    }

    fn finish(&mut self, mut job: Job, ok: bool, t: Ps) {
        job.tries += 1;
        if ok || job.tries > 5 {
            self.results.push(TxResult { msg: job.msg, ok, attempts: job.tries, t_end: t });
        } else {
            job.free = 3;
            self.q.push_front(job);
        }
    }

    // ---- receive ----

    fn fall(&mut self, t: Ps) {
        if self.last_fall.is_none_or(|f| f < t) {
            self.last_fall = Some(t);
        }
        match self.phase {
            0 => {
                self.phase = 1;
                self.rx_fall = t;
                self.start_fall = t;
            }
            2 => {
                let interval = t - self.rx_fall;
                if self.first_bit {
                    self.first_bit = false;
                    let total = t - self.start_fall;
                    if !(4_300 * US..=4_700 * US).contains(&total) {
                        self.phase = 0;
                        return;
                    }
                } else if interval < 2_050 * US {
                    // a spurious pulse: notify with an error pulse and drop the frame
                    self.drive_err_until = Some(t + self.error_low);
                    self.errors_sent += 1;
                    self.reset_rx();
                    return;
                }
                self.rx_fall = t;
                self.sample_at = Some(t + SAMPLE);
                // the ACK bit: decide whether to drive it
                if self.bit_i == 9 && self.tx.is_none() {
                    self.maybe_ack(t);
                }
            }
            _ => {}
        }
        if self.phase == 2 && self.bit_i == 0 && self.blocks.is_empty() && self.sample_at.is_none() {
            // first data bit after the start bit
            self.rx_fall = t;
            self.sample_at = Some(t + SAMPLE);
        }
    }

    fn rise(&mut self, t: Ps) {
        self.rx_rise = t;
        if self.phase == 1 {
            let low = t - self.rx_fall;
            if (3_500 * US..=3_900 * US).contains(&low) {
                self.phase = 2;
                self.first_bit = true;
                self.bit_i = 0;
                self.blk = 0;
                self.eom = false;
                self.blocks.clear();
                self.sample_at = None;
            } else {
                self.phase = 0;
            }
        }
    }

    fn reset_rx(&mut self) {
        self.phase = 0;
        self.bit_i = 0;
        self.blocks.clear();
        self.sample_at = None;
        self.first_bit = false;
    }

    fn maybe_ack(&mut self, t: Ps) {
        if self.silent {
            return;
        }
        let dest = if self.blocks.is_empty() { self.blk & 0xF } else { self.blocks[0].0 & 0xF };
        let direct = dest != 15 && dest == self.addr;
        let drive = if dest == 15 { self.reject_broadcast } else { direct };
        if drive {
            self.drive_ack_until = Some(t + self.ack_low);
        }
    }

    fn push_bit(&mut self, level: bool) {
        if self.phase != 2 {
            return;
        }
        match self.bit_i {
            0..=7 => self.blk = self.blk << 1 | u8::from(level),
            8 => self.eom = level,
            _ => {}
        }
        self.bit_i += 1;
        if self.bit_i == 10 {
            self.blocks.push((self.blk, self.eom));
            self.bit_i = 0;
            self.blk = 0;
            self.eom = false;
        }
    }

    fn frame_end(&mut self, _t: Ps) {
        let own = self.tx.is_some();
        let blocks = std::mem::take(&mut self.blocks);
        self.reset_rx();
        if own || blocks.is_empty() || !blocks.last().unwrap().1 {
            return;
        }
        let (h, _) = blocks[0];
        let (init, dest) = (h >> 4, h & 0xF);
        if dest != 15 && dest != self.addr {
            return;
        }
        if dest == 15 && self.addr == 15 && false {
            return;
        }
        let op = blocks.get(1).map(|b| b.0);
        let operands: Vec<u8> = blocks.iter().skip(2).map(|b| b.0).collect();
        if let Some(o) = op
            && min_operands(o).is_some_and(|m| operands.len() < m)
        {
            return;
        }
        self.received.push(Msg { init, dest, op, operands });
    }
}

/// A wired-AND bench of CEC nodes with a checker on the line.
pub struct CecBus {
    pub nodes: Vec<CecNode>,
    pub checker: CecChecker,
    pub t: Ps,
    pub line: bool,
    pub quantum: Ps,
    pub trace: Vec<(Ps, bool)>,
    /// Low pulses forced onto the line by the bench (start, duration), for error injection.
    pub glitches: Vec<(Ps, Ps)>,
}

impl CecBus {
    pub fn new(nodes: Vec<CecNode>) -> CecBus {
        CecBus { nodes, checker: CecChecker::new(), t: 0, line: true, quantum: 20 * US, trace: Vec::new(), glitches: Vec::new() }
    }

    fn settle(&mut self) {
        for _ in 0..16 {
            let mut low = self.glitches.iter().any(|(s, d)| self.t >= *s && self.t < *s + *d);
            for n in &mut self.nodes {
                low |= n.eval(self.t, self.line);
            }
            let nl = !low;
            if nl == self.line {
                return;
            }
            self.line = nl;
            self.trace.push((self.t, nl));
        }
        panic!("cec bench: the line does not settle at t={}", self.t);
    }

    /// Run until every node is idle and the line has been quiet for `quiet`, or `t_end`.
    pub fn run(&mut self, t_end: Ps, quiet: Ps) {
        let mut idle_since: Option<Ps> = None;
        while self.t < t_end {
            self.settle();
            self.checker.eval(self.t, self.line);
            if self.nodes.iter().all(|n| n.idle()) && self.line && self.nodes.iter().all(|n| n.phase == 0) {
                let s = *idle_since.get_or_insert(self.t);
                if self.t >= s + quiet {
                    return;
                }
            } else {
                idle_since = None;
            }
            let gl = self.glitches.iter().flat_map(|(s, d)| [*s, *s + *d]).filter(|x| *x > self.t);
            let next = self.nodes.iter().filter_map(|n| n.wake()).map(|w| w.max(self.t + 1)).chain(gl).min().unwrap_or(self.t + self.quantum);
            let step = next.min(self.t + self.quantum);
            self.t = step.max(self.t + 1);
        }
    }
}

/// The CEC line checker: decodes bits and frames from the edges of the resolved line and judges [`CecRule`].
#[derive(Clone, Debug)]
pub struct CecChecker {
    pub violations: Vec<Violation<CecRule>>,
    last: bool,
    fall: Option<Ps>,
    last_rise: Ps,
    prev_fall: Option<Ps>,
    in_frame: bool,
    first_bit_pending: bool,
    bit_i: usize,
    blk: u8,
    eom: bool,
    blocks: Vec<(u8, bool, bool)>,
    last_frame_fall: Option<Ps>,
    last_init: Option<u8>,
    last_failed: bool,
    last_msg: Option<(Vec<(u8, bool)>, u32)>,
    start_gap: Option<Ps>,
    t: Ps,
    pub frames: Vec<Vec<(u8, bool, bool)>>,
}

impl Default for CecChecker {
    fn default() -> CecChecker {
        CecChecker::new()
    }
}

impl CecChecker {
    pub fn new() -> CecChecker {
        CecChecker {
            violations: Vec::new(),
            last: true,
            fall: None,
            last_rise: 0,
            prev_fall: None,
            in_frame: false,
            first_bit_pending: false,
            bit_i: 0,
            blk: 0,
            eom: false,
            blocks: Vec::new(),
            last_frame_fall: None,
            last_init: None,
            last_failed: false,
            last_msg: None,
            start_gap: None,
            t: 0,
            frames: Vec::new(),
        }
    }

    pub fn rules(&self) -> Vec<CecRule> {
        let mut v: Vec<CecRule> = self.violations.iter().map(|x| x.rule).collect();
        v.sort();
        v.dedup();
        v
    }

    fn flag(&mut self, rule: CecRule, msg: String) {
        if enabled(rule.id()) {
            self.violations.push(Violation { rule, t: self.t, msg });
        }
    }

    fn within(&self, v: Ps, key: &str, lo_us: i64, hi_us: i64) -> bool {
        let v = v as i64;
        v >= lim(&format!("{key}.min"), lo_us) * US as i64 && v <= lim(&format!("{key}.max"), hi_us) * US as i64
    }

    /// Observe the line at time `t`.
    pub fn eval(&mut self, t: Ps, line: bool) {
        self.t = t;
        // the frame ended if the line was high for longer than the latest start of a next bit (judged before this edge is applied)
        if self.in_frame && self.last && t > self.last_rise + (lim("T3.max", 2750) as u64) * US + 1 {
            self.end_frame();
        }
        if line != self.last {
            self.last = line;
            if line {
                self.rise(t);
            } else {
                self.fall(t);
            }
        }
    }

    fn fall(&mut self, t: Ps) {
        let prev = self.fall;
        self.prev_fall = prev;
        self.fall = Some(t);
        if !self.in_frame {
            // a possible start bit: remember the gap since the previous frame's final bit (judged at the end of the frame, when the initiator is known)
            self.start_gap = self.last_frame_fall.map(|lf| t - lf);
            self.in_frame = true;
            self.first_bit_pending = true;
            self.bit_i = 0;
            self.blk = 0;
            self.eom = false;
            self.blocks.clear();
        } else if let Some(p) = prev {
            let interval = t - p;
            if self.first_bit_pending {
                self.first_bit_pending = false;
                if !self.within(interval, "T2", 4300, 4700) {
                    self.flag(CecRule::StartPeriod, format!("start bit period {interval} ps"));
                }
            } else if !self.within(interval, "T3", 2050, 2750) && interval < 3_000 * US {
                self.flag(CecRule::BitPeriod, format!("bit period {interval} ps"));
            }
        }
    }

    fn rise(&mut self, t: Ps) {
        self.last_rise = t;
        let Some(f) = self.fall else {
            return;
        };
        if !self.in_frame {
            return;
        }
        let low = t - f;
        if self.blocks.is_empty() && self.bit_i == 0 && self.first_bit_pending && self.prev_start_low() {
            // the start bit's low time
            if !self.within(low, "T1", 3500, 3900) {
                self.flag(CecRule::StartLow, format!("start bit low {low} ps"));
            }
            return;
        }
        if low as i64 >= 2_000 * US as i64 {
            // error notification
            if !self.within(low, "T7", 3360, 3840) {
                self.flag(CecRule::ErrorPulse, format!("error pulse {low} ps"));
            }
            self.in_frame = false;
            self.last_failed = true;
            self.last_frame_fall = self.fall;
            return;
        }
        let ack_bit = self.bit_i == 9;
        let v = (low as i64) <= 1_050 * US as i64;
        if v {
            if !self.within(low, "T4", 400, 800) {
                self.flag(CecRule::OneLow, format!("logical 1 low {low} ps"));
            }
        } else if ack_bit {
            if !self.within(low, "T6", 1300, 1700) {
                self.flag(CecRule::AckLow, format!("acknowledge low {low} ps"));
            }
        } else if !self.within(low, "T5", 1300, 1700) {
            self.flag(CecRule::ZeroLow, format!("logical 0 low {low} ps"));
        }
        match self.bit_i {
            0..=7 => self.blk = self.blk << 1 | u8::from(v),
            8 => self.eom = v,
            _ => {}
        }
        let acked = !v;
        self.bit_i += 1;
        if self.bit_i == 10 {
            self.blocks.push((self.blk, self.eom, acked));
            if self.blocks.len() > lim("F1.max", MAX_BLOCKS as i64) as usize {
                self.flag(CecRule::MaxBlocks, format!("{} blocks", self.blocks.len()));
            }
            let n = self.blocks.len();
            if n >= 2 && self.blocks[n - 2].1 {
                self.flag(CecRule::EomLast, "a block follows EOM".into());
            }
            self.bit_i = 0;
            self.blk = 0;
            self.eom = false;
        }
    }

    fn prev_start_low(&self) -> bool {
        // the first low of a frame is its start bit
        self.blocks.is_empty() && self.bit_i == 0 && self.first_bit_pending
    }

    fn end_frame(&mut self) {
        self.in_frame = false;
        let blocks = std::mem::take(&mut self.blocks);
        if blocks.is_empty() {
            return;
        }
        let (h, _, _) = blocks[0];
        let (init, dest) = (h >> 4, h & 0xF);
        if matches!(init, 12 | 13) || matches!(dest, 12 | 13) {
            self.flag(CecRule::ReservedAddress, format!("header {h:#04x}"));
        }
        let last = *blocks.last().unwrap();
        // an unacknowledged block ends the frame early (the initiator gives up, CEC 7.1): that is not a missing EOM
        let last_ok = if dest == 15 { !last.2 } else { last.2 };
        if !last.1 && last_ok {
            self.flag(CecRule::EomMissing, "the frame ends after a block without EOM".into());
        } else if let Some(op) = blocks.get(1).map(|b| b.0)
            && let Some(m) = min_operands(op)
            && blocks.len() - 2 < m
        {
            self.flag(CecRule::OperandCount, format!("opcode {op:#04x} with {} operand blocks", blocks.len() - 2));
        }
        if let Some(gap) = self.start_gap.take() {
            self.signal_free_check(gap, Some(init) == self.last_init);
        }
        let broadcast = dest == 15;
        let failed = blocks.iter().any(|b| if broadcast { b.2 } else { !b.2 });
        let key: Vec<(u8, bool)> = blocks.iter().map(|b| (b.0, b.1)).collect();
        let rep = match &self.last_msg {
            Some((k, n)) if self.last_failed && *k == key => n + 1,
            _ => 0,
        };
        if rep as i64 > lim("F6.max", 5) {
            self.flag(CecRule::Retransmit, format!("{rep} retransmissions"));
        }
        self.last_msg = Some((key, rep));
        self.last_failed = failed;
        self.last_init = Some(init);
        self.last_frame_fall = self.fall;
        self.frames.push(blocks);
    }

    /// Signal free time is judged at the start bit: called by `fall` through the frame context.
    pub fn signal_free_check(&mut self, gap: Ps, same_initiator: bool) {
        let n = if self.last_failed { lim("S1.retry", 3) } else if same_initiator { lim("S1.same", 7) } else { lim("S1.new", 5) };
        if (gap as i64) < n * BIT as i64 {
            self.flag(CecRule::SignalFree, format!("start bit {gap} ps after the previous frame's final bit (< {n} bit periods)"));
        }
    }
}
