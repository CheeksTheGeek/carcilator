// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The host side of a configuration intercept interface (CII, Intel P-tile guide 683059 4.11): a queue of configuration requests the
//! shell turns into `cii_req_o` events and the answers it hands back.
//!
//! `Host::cfg_access` is the one place that sees every configuration request with its function, offset, data and byte enables (every host
//! program and the vfio-user bridge go through `cfg_read` / `cfg_write`; the pcievhost endpoint engine of the composed path serves function 0's
//! requests internally and only the host knows them as writes). When an Intel shell has enabled the queue ([`Cii::enabled`]) the host posts
//! a [`CiiReq`] BEFORE it puts the request on the link and waits for the shell's answer: the controller "halts the processing of the CFG
//! request" while the application holds `cii_halt_i`, and the application may replace the data of a write or the data of a read's completion
//! (`cii_override_*`). So a CII event happens at the point where the request reaches the controller, and the host program (a driver) sees the
//! application's delay and its overrides.

use std::collections::{HashMap, VecDeque};

/// One configuration request the host is about to send.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CiiReq {
    pub id: u64,
    /// Function offset the request addresses (0 = PF0; 256 and above: a VF on a further bus number).
    pub func: u16,
    /// Byte offset of the register (DW aligned, 0..0xffc).
    pub reg: u32,
    pub write: bool,
    /// The register value of a write (little endian: the first payload byte in bits [7:0]).
    pub data: u32,
    /// First DW byte enables.
    pub be: u8,
}

/// The queue and the answers.
#[derive(Debug, Default)]
pub struct Cii {
    /// A shell has enabled the interface: the host posts every configuration request here first.
    pub enabled: bool,
    queue: VecDeque<CiiReq>,
    answers: HashMap<u64, Option<u32>>,
    next: u64,
    /// Requests posted and requests the application overrode (statistics).
    pub posted: u64,
    pub overridden: u64,
}

impl Cii {
    /// Post a request; returns its id.
    pub fn post(&mut self, mut r: CiiReq) -> u64 {
        self.next += 1;
        r.id = self.next;
        self.posted += 1;
        self.queue.push_back(r);
        self.next
    }

    /// The next request the shell has not shown the application yet.
    pub fn take(&mut self) -> Option<CiiReq> {
        self.queue.pop_front()
    }

    /// The application is done with request `id`: `Some(data)` = it overrode the data.
    pub fn answer(&mut self, id: u64, over: Option<u32>) {
        self.overridden += u64::from(over.is_some());
        self.answers.insert(id, over);
    }

    /// The answer of request `id` once it is there (consumes it).
    pub fn result(&mut self, id: u64) -> Option<Option<u32>> {
        self.answers.remove(&id)
    }

    pub fn is_answered(&self, id: u64) -> bool {
        self.answers.contains_key(&id)
    }
}
