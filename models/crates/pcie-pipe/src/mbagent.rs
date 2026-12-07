// SPDX-License-Identifier: GPL-3.0-or-later
//! The MAC side of the PIPE message bus (Rev 7.1 6.1.4, 8.29.1): an initiator of register writes and reads to the PHY, and a responder to the
//! PHY's writes and reads of the MAC register space. It keeps the discipline of 8.29.1: one write group (write_uncommitted ... write_committed)
//! at a time and a write_ack before the next, one read at a time, reads and writes never mixed, and a write_ack for every write_committed the
//! PHY sends (its own transmission never waits for the PHY's ack).

use crate::mbus::{Dec, Decoder, Msg, Sender};
use std::collections::{HashMap, VecDeque};

#[derive(Clone, Debug, Default)]
pub struct MacBusFaults {
    /// Never acknowledge the PHY's write_committed (`PIPE-REG-12`).
    pub no_ack: bool,
    /// Send the next write group without waiting for the write_ack of the last (`PIPE-MB-02`).
    pub no_wait_for_ack: bool,
    /// Split every write group into single committed writes (the register groups of Table 8-9 broken: `PIPE-REG-05`).
    pub split_groups: bool,
    /// Do not wait for the response of a posted-to-posted write before the next one (`PIPE-REG-04`).
    pub no_wait_response: bool,
}

#[derive(Clone, Debug)]
enum Item {
    Write(Vec<(u16, u8)>),
    Read(u16),
}

/// The MAC's message bus agent of one lane.
#[derive(Clone)]
pub struct MacBus {
    tx: Sender,
    dec: Decoder,
    q: VecDeque<Item>,
    awaiting_ack: bool,
    awaiting_read: bool,
    wbuf: Vec<(u16, u8)>,
    /// Scheduled responses to the PHY's requests: (cycles left, message).
    resp: VecDeque<(u32, Msg)>,
    /// PCLKs the MAC takes to answer a PHY write_committed / read (defined here: 3).
    pub ack_latency: u32,
    /// The MAC register file the PHY writes (7.2).
    pub regs: HashMap<u16, u8>,
    /// Committed groups the PHY wrote, oldest first: (cycle, writes).
    pub commits: VecDeque<(u64, Vec<(u16, u8)>)>,
    /// Count of committed groups that contained each address.
    pub commit_n: HashMap<u16, u32>,
    /// Read completions, oldest first.
    pub reads: VecDeque<u8>,
    pub cycle: u64,
    pub faults: MacBusFaults,
    /// Statistics: groups sent / write_ack received / PHY groups committed.
    pub sent_groups: u64,
    pub acks_in: u64,
    pub phy_commits: u64,
}

impl Default for MacBus {
    fn default() -> Self {
        MacBus {
            tx: Sender::default(),
            dec: Decoder::default(),
            q: VecDeque::new(),
            awaiting_ack: false,
            awaiting_read: false,
            wbuf: Vec::new(),
            resp: VecDeque::new(),
            ack_latency: 3,
            regs: HashMap::new(),
            commits: VecDeque::new(),
            commit_n: HashMap::new(),
            reads: VecDeque::new(),
            cycle: 0,
            faults: MacBusFaults::default(),
            sent_groups: 0,
            acks_in: 0,
            phy_commits: 0,
        }
    }
}

impl MacBus {
    /// Queue one write group: `writes` are sent as write_uncommitted with the last as the write_committed (at most 5 writes: the minimum write buffer).
    pub fn write(&mut self, writes: &[(u16, u8)]) {
        assert!(!writes.is_empty() && writes.len() <= 5, "a write group is 1..=5 writes");
        self.q.push_back(Item::Write(writes.to_vec()));
        if self.faults.no_wait_for_ack {
            // the fault: a second group goes out right behind the first one, without its write_ack
            self.q.push_back(Item::Write(writes.to_vec()));
        }
    }

    pub fn read(&mut self, addr: u16) {
        self.q.push_back(Item::Read(addr));
    }

    /// Nothing queued, nothing in flight.
    pub fn idle(&self) -> bool {
        self.q.is_empty() && !self.awaiting_ack && !self.awaiting_read && !self.tx.busy()
    }

    /// A write group of the MAC has not been acknowledged yet.
    pub fn write_outstanding(&self) -> bool {
        self.awaiting_ack
    }

    pub fn commits_of(&self, addr: u16) -> u32 {
        self.commit_n.get(&addr).copied().unwrap_or(0)
    }

    pub fn reg(&self, addr: u16) -> u8 {
        self.regs.get(&addr).copied().unwrap_or(0)
    }

    pub fn reset(&mut self) {
        let f = self.faults.clone();
        let l = self.ack_latency;
        *self = MacBus::default();
        self.faults = f;
        self.ack_latency = l;
    }

    /// One PCLK: the PHY's byte in, the MAC's byte out.
    pub fn step(&mut self, p2m: u8) -> u8 {
        self.cycle += 1;
        for r in self.resp.iter_mut() {
            r.0 = r.0.saturating_sub(1);
        }
        match self.dec.push(p2m) {
            Dec::Msg(Msg::WriteU { addr, data }) => self.wbuf.push((addr, data)),
            Dec::Msg(Msg::WriteC { addr, data }) => {
                self.wbuf.push((addr, data));
                let w = std::mem::take(&mut self.wbuf);
                for &(a, d) in &w {
                    self.regs.insert(a, d);
                    *self.commit_n.entry(a).or_insert(0) += 1;
                }
                self.phy_commits += 1;
                self.commits.push_back((self.cycle, w));
                if !self.faults.no_ack {
                    self.resp.push_back((self.ack_latency, Msg::WriteAck));
                }
            }
            Dec::Msg(Msg::Read { addr }) => {
                let d = self.reg(addr);
                self.resp.push_back((self.ack_latency, Msg::ReadCpl { data: d }));
            }
            Dec::Msg(Msg::WriteAck) => {
                self.awaiting_ack = false;
                self.acks_in += 1;
            }
            Dec::Msg(Msg::ReadCpl { data }) => {
                self.awaiting_read = false;
                self.reads.push_back(data);
            }
            Dec::None | Dec::Reserved(_) => {}
        }
        if !self.tx.busy() {
            if self.resp.front().is_some_and(|r| r.0 == 0) {
                let (_, m) = self.resp.pop_front().unwrap();
                self.tx.send(m);
            } else {
                let can_write = !self.awaiting_read && (!self.awaiting_ack || self.faults.no_wait_for_ack);
                let can_read = !self.awaiting_read && !self.awaiting_ack;
                match self.q.front() {
                    Some(Item::Write(_)) if can_write => {
                        let Some(Item::Write(w)) = self.q.pop_front() else { unreachable!() };
                        self.send_group(&w);
                    }
                    Some(Item::Read(_)) if can_read => {
                        let Some(Item::Read(a)) = self.q.pop_front() else { unreachable!() };
                        self.tx.send(Msg::Read { addr: a });
                        self.awaiting_read = true;
                    }
                    _ => {}
                }
            }
        }
        self.tx.next()
    }

    fn send_group(&mut self, w: &[(u16, u8)]) {
        if self.faults.split_groups {
            // every write goes as its own committed write; the group is then not atomic (the ack of the first lets the next one go)
            let (first, rest) = w.split_first().unwrap();
            self.tx.send(Msg::WriteC { addr: first.0, data: first.1 });
            self.awaiting_ack = true;
            for r in rest.iter().rev() {
                self.q.push_front(Item::Write(vec![*r]));
            }
            self.sent_groups += 1;
            return;
        }
        for (i, &(a, d)) in w.iter().enumerate() {
            if i + 1 == w.len() {
                self.tx.send(Msg::WriteC { addr: a, data: d });
            } else {
                self.tx.send(Msg::WriteU { addr: a, data: d });
            }
        }
        self.awaiting_ack = true;
        self.sent_groups += 1;
    }
}
