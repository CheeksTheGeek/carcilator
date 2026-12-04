// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
#![allow(dead_code, clippy::needless_range_loop, clippy::field_reassign_with_default)]
//! Transport Layer stand-in for the Logical Layer tests: a numbered stream of 4-byte words in each direction, checked for loss, garbling and reordering at the other end.
use super::Pair;
use usb4_ll::line::IDLE_PACKET;
use usb4_ll::port::Port;

/// One numbered word: three bytes of sequence number and 0xA5 (never an Idle Packet, `IDLE_PACKET` ends in 0x11).
pub fn word(n: u32) -> [u8; 4] {
    [n as u8, (n >> 8) as u8, (n >> 16) as u8, 0xA5]
}

pub struct Stream {
    pub sent: u32,
    pub got: u32,
    pub bad: Vec<String>,
    pub bad_t: u64,
    pub now: u64,
    pub lost: u32,
    pub garbled: u32,
    rx: Vec<u8>,
}

impl Stream {
    pub fn new() -> Stream {
        Stream { sent: 0, got: 0, bad: vec![], bad_t: 0, now: 0, lost: 0, garbled: 0, rx: vec![] }
    }

    /// Queue `n` more words at the transmitter of `p`.
    pub fn push(&mut self, p: &mut Port, n: u32) {
        for _ in 0..n {
            p.tl_tx.extend(word(self.sent));
            self.sent += 1;
        }
    }

    /// Take what `p` received, drop the Idle Packets and check the numbering.
    pub fn collect(&mut self, p: &mut Port) {
        self.rx.extend(std::mem::take(&mut p.tl_rx));
        let mut at = 0;
        while self.rx.len() - at >= 4 {
            let w = [self.rx[at], self.rx[at + 1], self.rx[at + 2], self.rx[at + 3]];
            at += 4;
            if w == IDLE_PACKET {
                continue;
            }
            let seq = u32::from(w[0]) | u32::from(w[1]) << 8 | u32::from(w[2]) << 16;
            if w == word(self.got) {
                self.got += 1;
            } else {
                if self.bad_t == 0 {
                    self.bad_t = self.now;
                }
                if self.bad.len() < 8 {
                    self.bad.push(format!("t={} expected word {} got {w:02x?}", self.now, self.got));
                }
                // resynchronise on a word that is intact (a lost run of words), count anything else as garbled
                if w == word(seq) && seq > self.got {
                    self.lost += seq - self.got;
                    self.got = seq + 1;
                } else {
                    self.garbled += 1;
                }
            }
        }
        self.rx.drain(..at);
    }
}

/// Both directions of a Pair: `burst` words every `period` ps from each side, for `dur` ps.
pub struct Traffic {
    pub ab: Stream,
    pub ba: Stream,
}

impl Traffic {
    pub fn new() -> Traffic {
        Traffic { ab: Stream::new(), ba: Stream::new() }
    }

    pub fn run(&mut self, p: &mut Pair, burst: u32, period: u64, dur: u64) {
        let end = p.t + dur;
        let mut next = p.t;
        while p.t < end {
            if p.t >= next {
                // no more than a few packets queued: a transmitter that is off must not pile up data without bound
                if p.a.tl_tx.len() < 256 {
                    self.ab.push(&mut p.a, burst);
                }
                if p.b.tl_tx.len() < 256 {
                    self.ba.push(&mut p.b, burst);
                }
                next += period;
            }
            p.step();
            self.ab.now = p.t;
            self.ba.now = p.t;
            self.ab.collect(&mut p.b);
            self.ba.collect(&mut p.a);
        }
    }

    /// Every word sent more than `slack` words ago arrived, in order, none garbled.
    pub fn verdict(&self, slack: u32) -> Result<(), String> {
        let mut e = vec![];
        for (n, s) in [("A->B", &self.ab), ("B->A", &self.ba)] {
            if s.lost > 0 || s.garbled > 0 {
                e.push(format!("{n}: lost {} garbled {} first {:?}", s.lost, s.garbled, &s.bad[..s.bad.len().min(2)]));
            }
            if s.got + slack < s.sent {
                e.push(format!("{n}: sent {} got {}", s.sent, s.got));
            }
        }
        if e.is_empty() { Ok(()) } else { Err(e.join("; ")) }
    }
}
