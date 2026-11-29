// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! A TL-C coherent hub: the slave interface of N caching clients. It owns the memory and a directory (the permissions every client holds
//! on every block) and serializes the transactions of a block: an Acquire probes the other holders (ProbeBlock / ProbePerm with the Cap
//! the request needs), collects every ProbeAck(Data), answers with Grant or GrantData, and holds the block until the GrantAck arrives
//! (TL 8.2). Releases are accepted at any time and answered with ReleaseAck. All channels are served as bursts (a block is `64 / w` beats).
//!
//! Registered outputs: [`Hub::outs`] holds the drive of the current cycle, one [`SOut`] per link.

use std::collections::{HashMap, HashSet, VecDeque};

use amba::types::Rng;

use crate::cache::{LINE_BYTES, WORDS, init_line, line_bytes};
use crate::types::*;

/// A defect the hub can be told to have (once, after warm-up).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HubFault {
    /// Dirty ProbeAckData is discarded (memory keeps the old data): a later GrantData is stale (data scoreboard).
    StaleData,
    /// One holder is not probed when write permission is granted: single-writer scoreboard.
    MissingProbe,
    /// A Grant for NtoT carries cap toB: rule D-8.
    GrantTooWeak,
}

#[derive(Clone, Debug)]
pub struct HubCfg {
    pub cfg: TlCfg,
    pub n_links: usize,
    pub n_lines: usize,
    pub base: u64,
    pub seed: u64,
    pub valid_pct: u32,
    pub ready_pct: u32,
    pub fault: Option<HubFault>,
}

impl HubCfg {
    pub fn new(cfg: TlCfg, n_links: usize, n_lines: usize) -> Self {
        HubCfg { cfg, n_links, n_lines, base: 0x8000_0000, seed: 99, valid_pct: 85, ready_pct: 85, fault: None }
    }
}

#[derive(Clone, Debug, Default)]
pub struct HubStats {
    pub acquires: u64,
    pub probes: u64,
    pub probe_ack_data: u64,
    pub grants: u64,
    pub grant_data: u64,
    pub release_acks: u64,
    pub exclusive_grants: u64,
    pub max_active: usize,
    pub waits_on_line: u64,
}

#[derive(Clone, Debug)]
struct Msg {
    beats: Vec<Beat>,
    next: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Stage {
    Probing { waiting: HashSet<usize> },
    Granting,
    WaitAck { sink: u32 },
}

#[derive(Clone, Debug)]
struct Txn {
    link: usize,
    source: u32,
    grow: u8,
    perm_only: bool,
    stage: Stage,
}

#[derive(Default)]
struct LinkSt {
    b_q: VecDeque<Msg>,
    d_q: VecDeque<Msg>,
    c_rx: Vec<Beat>,
    sinks: u32,
}

pub struct Hub {
    pub outs: Vec<SOut>,
    pub cfg: HubCfg,
    rng: Rng,
    mem: Vec<Line>,
    /// permissions per block per link, as the hub knows them
    dir: Vec<Vec<Perm>>,
    links: Vec<LinkSt>,
    /// Acquires waiting for their block
    pending: VecDeque<(usize, Beat)>,
    active: HashMap<usize, Txn>,
    pub stats: HubStats,
    pub errors: Vec<String>,
    cycle: u64,
    fault_armed: bool,
    pub fault_done: bool,
}

type Line = [u64; WORDS];

impl Hub {
    pub fn new(cfg: HubCfg) -> Self {
        let rng = Rng::new(cfg.seed);
        let n = cfg.n_links;
        Hub { outs: vec![SOut::default(); n], rng, mem: (0..cfg.n_lines).map(init_line).collect(), dir: vec![vec![Perm::N; n]; cfg.n_lines], links: (0..n).map(|_| LinkSt::default()).collect(), pending: VecDeque::new(), active: HashMap::new(), stats: HubStats::default(), errors: Vec::new(), cycle: 0, fault_armed: false, fault_done: false, cfg }
    }

    pub fn arm_fault(&mut self) {
        self.fault_armed = true;
    }

    pub fn idle(&self) -> bool {
        self.active.is_empty() && self.pending.is_empty() && self.links.iter().all(|l| l.b_q.is_empty() && l.d_q.is_empty() && l.c_rx.is_empty())
    }

    pub fn mem_line(&self, line: usize) -> Line {
        self.mem[line]
    }

    pub fn dir_perm(&self, line: usize, link: usize) -> Perm {
        self.dir[line][link]
    }

    fn line_of(&self, addr: u64) -> usize {
        ((addr - self.cfg.base) as usize) / LINE_BYTES
    }

    fn mk_d(&self, opcode: u8, param: u8, source: u32, sink: u32, line_addr: u64) -> Beat {
        Beat { opcode, param, size: self.cfg.cfg.block_log2, source, sink, address: line_addr, data: vec![0; self.cfg.cfg.data_bytes], ..Default::default() }
    }

    fn data_msg(&self, opcode: u8, param: u8, source: u32, sink: u32, line: usize) -> Msg {
        let w = self.cfg.cfg.data_bytes;
        let addr = self.cfg.base + (line * LINE_BYTES) as u64;
        let beats = line_bytes(&self.mem[line])
            .chunks(w)
            .map(|c| {
                let mut b = self.mk_d(opcode, param, source, sink, addr);
                b.data = c.to_vec();
                b
            })
            .collect();
        Msg { beats, next: 0 }
    }

    fn alloc_sink(&mut self, link: usize) -> Option<u32> {
        let n = 1u32 << self.cfg.cfg.sink_bits;
        let l = &mut self.links[link];
        let s = (0..n).find(|s| l.sinks >> s & 1 == 0)?;
        l.sinks |= 1 << s;
        Some(s)
    }

    fn c_message(&mut self, link: usize, beats: Vec<Beat>) {
        let first = beats[0].clone();
        let line = self.line_of(first.address);
        let (_, to) = Perm::shrink_or_report(first.param).unwrap_or((Perm::N, Perm::N));
        let data = has_data(Chan::C, first.opcode);
        let new_line = |beats: &[Beat]| -> Line {
            let bytes: Vec<u8> = beats.iter().flat_map(|b| b.data.clone()).collect();
            crate::cache::line_from_bytes(&bytes)
        };
        match first.opcode {
            C_PROBE_ACK | C_PROBE_ACK_DATA => {
                self.dir[line][link] = to;
                if data {
                    self.stats.probe_ack_data += 1;
                    let stale = self.fault_armed && !self.fault_done && self.cfg.fault == Some(HubFault::StaleData);
                    if stale {
                        self.fault_done = true;
                    } else {
                        self.mem[line] = new_line(&beats);
                    }
                }
                if let Some(t) = self.active.get_mut(&line)
                    && let Stage::Probing { waiting } = &mut t.stage
                {
                    waiting.remove(&link);
                    if waiting.is_empty() {
                        t.stage = Stage::Granting;
                    }
                }
            }
            C_RELEASE | C_RELEASE_DATA => {
                self.dir[line][link] = to;
                if data {
                    self.mem[line] = new_line(&beats);
                }
                let m = Msg { beats: vec![self.mk_d(D_RELEASE_ACK, 0, first.source, 0, first.address)], next: 0 };
                self.links[link].d_q.push_back(m);
                self.stats.release_acks += 1;
            }
            _ => self.errors.push(format!("cycle {}: hub: unexpected channel C opcode {} on link {link}", self.cycle, first.opcode)),
        }
    }

    fn start(&mut self, link: usize, a: &Beat) {
        let line = self.line_of(a.address);
        let perm_only = a.opcode == A_ACQUIRE_PERM;
        let want_t = a.param != GROW_NTOB;
        let mut waiting = HashSet::new();
        let mut skip_one = self.fault_armed && !self.fault_done && self.cfg.fault == Some(HubFault::MissingProbe) && want_t;
        for j in 0..self.cfg.n_links {
            if j == link {
                continue;
            }
            let p = self.dir[line][j];
            let cap = if want_t {
                if p == Perm::N { None } else { Some(Perm::N) }
            } else if p == Perm::T {
                Some(Perm::B)
            } else {
                None
            };
            let Some(cap) = cap else { continue };
            if skip_one {
                skip_one = false;
                self.fault_done = true;
                continue;
            }
            let mut b = Beat { opcode: if perm_only { B_PROBE_PERM } else { B_PROBE_BLOCK }, param: cap.cap_param(), size: self.cfg.cfg.block_log2, source: 0, address: a.address, mask: self.cfg.cfg.mask_all(), data: vec![0; self.cfg.cfg.data_bytes], ..Default::default() };
            b.corrupt = false;
            self.links[j].b_q.push_back(Msg { beats: vec![b], next: 0 });
            self.stats.probes += 1;
            waiting.insert(j);
        }
        self.stats.acquires += 1;
        let stage = if waiting.is_empty() { Stage::Granting } else { Stage::Probing { waiting } };
        self.active.insert(line, Txn { link, source: a.source, grow: a.param, perm_only, stage });
        self.stats.max_active = self.stats.max_active.max(self.active.len());
    }

    fn grant(&mut self, line: usize) {
        let t = self.active.get(&line).cloned().expect("txn");
        let Some(sink) = self.alloc_sink(t.link) else { return };
        let others_hold = (0..self.cfg.n_links).any(|j| j != t.link && self.dir[line][j] != Perm::N);
        let want_t = t.grow != GROW_NTOB;
        let mut cap = if want_t || (!others_hold && self.rng.pct(30)) { Perm::T } else { Perm::B };
        if !want_t && cap == Perm::T {
            self.stats.exclusive_grants += 1;
        }
        if self.fault_armed && !self.fault_done && self.cfg.fault == Some(HubFault::GrantTooWeak) && t.grow == GROW_NTOT {
            cap = Perm::B;
            self.fault_done = true;
        }
        let addr = self.cfg.base + (line * LINE_BYTES) as u64;
        // data is omitted only when the requester still holds the block (a Probe since its Acquire may have taken the copy away)
        let holds = self.dir[line][t.link] != Perm::N;
        let with_data = !t.perm_only && !(t.grow == GROW_BTOT && holds && self.rng.pct(50));
        let msg = if with_data {
            self.stats.grant_data += 1;
            self.data_msg(D_GRANT_DATA, cap.cap_param(), t.source, sink, line)
        } else {
            self.stats.grants += 1;
            Msg { beats: vec![self.mk_d(D_GRANT, cap.cap_param(), t.source, sink, addr)], next: 0 }
        };
        self.links[t.link].d_q.push_back(msg);
        self.dir[line][t.link] = cap;
        self.active.get_mut(&line).expect("txn").stage = Stage::WaitAck { sink };
    }

    pub fn clock(&mut self, rst: bool, ms: &[MOut]) {
        let n = self.cfg.n_links;
        if rst {
            self.outs = vec![SOut::default(); n];
            return;
        }
        self.cycle += 1;
        let c = self.cfg.cfg.clone();
        for i in 0..n {
            let (m, o) = (&ms[i], self.outs[i].clone());
            // beats accepted at this edge
            if m.a.valid && o.a_ready {
                self.pending.push_back((i, m.a.beat.clone()));
            }
            if m.c.valid && o.c_ready {
                self.links[i].c_rx.push(m.c.beat.clone());
                let first = self.links[i].c_rx[0].clone();
                let need = c.beats(first.size, has_data(Chan::C, first.opcode)) as usize;
                if self.links[i].c_rx.len() == need {
                    let beats = std::mem::take(&mut self.links[i].c_rx);
                    self.c_message(i, beats);
                }
            }
            if m.e.valid && o.e_ready {
                let sink = m.e.beat.sink;
                let done = self.active.iter().find(|(_, t)| t.link == i && t.stage == Stage::WaitAck { sink }).map(|(l, _)| *l);
                match done {
                    Some(l) => {
                        self.active.remove(&l);
                        self.links[i].sinks &= !(1 << sink);
                    }
                    None => self.errors.push(format!("cycle {}: hub: GrantAck sink {sink} on link {i} matches no Grant", self.cycle)),
                }
            }
            if o.b.valid && m.b_ready {
                let l = &mut self.links[i];
                let q = l.b_q.front_mut().expect("probe");
                q.next += 1;
                if q.next == q.beats.len() {
                    l.b_q.pop_front();
                }
            }
            if o.d.valid && m.d_ready {
                let l = &mut self.links[i];
                let q = l.d_q.front_mut().expect("response");
                q.next += 1;
                if q.next == q.beats.len() {
                    l.d_q.pop_front();
                }
            }
        }
        // start Acquires whose block is free; the rest wait (the oldest first)
        let mut rest = VecDeque::new();
        while let Some((link, a)) = self.pending.pop_front() {
            let line = self.line_of(a.address);
            if self.active.contains_key(&line) {
                self.stats.waits_on_line += 1;
                rest.push_back((link, a));
            } else {
                self.start(link, &a);
            }
        }
        self.pending = rest;
        let ready: Vec<usize> = self.active.iter().filter(|(_, t)| t.stage == Stage::Granting).map(|(l, _)| *l).collect();
        for line in ready {
            self.grant(line);
        }
        // drive
        for i in 0..n {
            let (m, old) = (&ms[i], self.outs[i].clone());
            let mut o = SOut::default();
            let l = &self.links[i];
            o.b = if old.b.valid && !m.b_ready {
                old.b.clone()
            } else {
                match l.b_q.front() {
                    Some(q) if self.rng.pct(self.cfg.valid_pct) => Out { valid: true, beat: q.beats[q.next].clone() },
                    _ => Out::default(),
                }
            };
            o.d = if old.d.valid && !m.d_ready {
                old.d.clone()
            } else {
                match l.d_q.front() {
                    Some(q) if q.next > 0 || self.rng.pct(self.cfg.valid_pct) => Out { valid: true, beat: q.beats[q.next].clone() },
                    _ => Out::default(),
                }
            };
            o.a_ready = self.rng.pct(self.cfg.ready_pct);
            o.c_ready = self.rng.pct(self.cfg.ready_pct);
            o.e_ready = self.rng.pct(self.cfg.ready_pct);
            self.outs[i] = o;
        }
    }
}
