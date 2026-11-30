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
    master: bool,
    scr: Scr1,
    /// The slave's error count register EC (held at FFh), whether a BRST started the BERT, and the BERC position.
    pub ec: u8,
    bert: bool,
    pending_com: bool,
    berc_i: u8,
    berc_ec: u8,
    out: VecDeque<Sym>,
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
    pub exits: u32,
    /// Master: BRST probes sent before the slave's echo came back (the entry handshake); the echo of a BRST has been seen.
    pub probes: u32,
    synced: bool,
    /// Slave: the first COM arrived (symbol lock): nothing is retransmitted before it.
    locked: bool,
}

impl Mac {
    /// Direct this port to be the loopback master in its next Polling (the Loopback bit in the TS2 it sends in Polling.Configuration) running `program` in Loopback.Active.
    pub fn set_loopback_master(&mut self, program: &[Cmd]) {
        self.lb.master_req = true;
        self.lb.program = program.iter().copied().collect();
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
    }

    /// One symbol received in Loopback.Active (the parser is bypassed).
    pub(super) fn lb_rx(&mut self, s: Sym) {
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
            lb.bert = true;
            lb.ec = 0;
            lb.berc_i = 0;
            s
        } else if s.k && s.d == SKP {
            s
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
            lb.scr.step(s.d, s.k, false);
            s
        };
        lb.out.push_back(out);
    }

    /// Loopback.Active: the slave retransmits, the master runs its program.
    pub(super) fn run_loop_active(&mut self) -> Item {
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
