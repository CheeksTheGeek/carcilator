// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! A TL-C coherent hub: the slave interface of N caching clients. It owns the memory and a directory (the permissions every agent holds
//! on every block) and serializes the transactions of a block: an Acquire probes the other holders (ProbeBlock / ProbePerm with the Cap
//! the request needs), collects every ProbeAck(Data), answers with Grant or GrantData, and holds the block until the GrantAck arrives
//! (TL 8.2). Releases are accepted at any time and answered with ReleaseAck. All channels are served as bursts (a block is `64 / w` beats).
//!
//! A link may carry several agents (behind a crossbar: `agents_per_link`, the agent is `source >> agent_shift`, TL 5.4); a link may also
//! belong to an uncached TL-UL / TL-UH master. Its Get, Put and atomic accesses to a block that caches hold are made coherent: the holders
//! are probed (a Trunk holder down to Branch for a read, every holder to None for a write; ProbeAckData brings the dirty data home) and
//! the access then executes on the memory; or, when exactly one agent holds the block in Trunk, the access is forwarded to it on channel B
//! (TL 8.4: Get / Put / atomic / Intent on B, AccessAck / AccessAckData / HintAck on C) and executed on its copy. Intent is acknowledged.
//!
//! Registered outputs: [`Hub::outs`] holds the drive of the current cycle, one [`SOut`] per link.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use amba::types::Rng;

use crate::access;
use crate::cache::{Golden, LINE_BYTES, WORDS, init_line, line_bytes, line_from_bytes};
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
    /// Uncached writes are executed on the memory without probing the holders (from the first one after the fault is armed on): a stale
    /// copy stays valid, a dirty copy is written back over the write (golden scoreboard).
    UncachedWriteNoProbe,
    /// Uncached Gets are served from the memory without probing a Trunk holder: stale data (golden scoreboard).
    UncachedGetNoProbe,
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
    /// agents behind each link (a crossbar in front of the hub) and the source bit the agent number starts at (32: one agent per link)
    pub agents_per_link: usize,
    pub agent_shift: u32,
    /// the global number of this hub's line 0 (several hubs share one golden)
    pub line_off: usize,
    /// percent of uncached accesses to a Trunk-held block that are forwarded on channel B instead of probing
    pub fwd_pct: u32,
    /// StaleData applies only to the write-back of this agent
    pub fault_agent: Option<usize>,
}

impl HubCfg {
    pub fn new(cfg: TlCfg, n_links: usize, n_lines: usize) -> Self {
        HubCfg { cfg, n_links, n_lines, base: 0x8000_0000, seed: 99, valid_pct: 85, ready_pct: 85, fault: None, agents_per_link: 1, agent_shift: 32, line_off: 0, fwd_pct: 0, fault_agent: None }
    }
    pub fn n_agents(&self) -> usize {
        self.n_links * self.agents_per_link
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
    /// uncached accesses executed on the memory, of which after probing holders; forwarded to a Trunk holder on channel B, of which answered
    /// without effect (the holder had released); Intent
    pub accesses: u64,
    pub probed_for_access: u64,
    pub forwards: u64,
    pub forward_fallbacks: u64,
    pub hints: u64,
    /// forwards by opcode (PutFull, PutPartial, Arith, Logic, Get, Intent)
    pub fwd_ops: [u64; 6],
    /// forwarded writes that found the owner gone: the copies left are probed to None before the memory is written
    pub forward_reprobes: u64,
}

#[derive(Clone, Debug)]
struct Msg {
    beats: Vec<Beat>,
    next: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Stage {
    Probing { waiting: BTreeSet<usize> },
    Granting,
    WaitAck { sink: u32 },
    /// an uncached access forwarded to this agent on channel B, answer awaited
    Forwarding { holder: usize },
    /// an uncached access ready to execute (the holders are probed, or the owner answered)
    Executing,
}

#[derive(Clone, Debug)]
enum Kind {
    Acquire { grow: u8, perm_only: bool },
    Access { beats: Vec<Beat>, forwarded: Option<usize>, owner_resp: Vec<Beat> },
}

#[derive(Clone, Debug)]
struct Txn {
    link: usize,
    agent: usize,
    source: u32,
    kind: Kind,
    stage: Stage,
}

#[derive(Default)]
struct LinkSt {
    b_q: VecDeque<Msg>,
    d_q: VecDeque<Msg>,
    c_rx: Vec<Beat>,
    a_rx: Vec<Beat>,
    sinks: u32,
}

pub struct Hub {
    pub outs: Vec<SOut>,
    pub cfg: HubCfg,
    rng: Rng,
    mem: Vec<Line>,
    /// permissions per block per agent, as the hub knows them
    dir: Vec<Vec<Perm>>,
    links: Vec<LinkSt>,
    /// Acquires and uncached accesses (all beats of the message) waiting for their block
    pending: VecDeque<(usize, Vec<Beat>)>,
    active: BTreeMap<usize, Txn>,
    golden: Option<Golden>,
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
        let na = cfg.n_agents();
        let mem = (0..cfg.n_lines).map(|l| init_line(cfg.line_off + l)).collect();
        Hub { outs: vec![SOut::default(); n], rng, mem, dir: vec![vec![Perm::N; na]; cfg.n_lines], links: (0..n).map(|_| LinkSt::default()).collect(), pending: VecDeque::new(), active: BTreeMap::new(), golden: None, stats: HubStats::default(), errors: Vec::new(), cycle: 0, fault_armed: false, fault_done: false, cfg }
    }

    /// The golden the uncached accesses are checked against and update (without one they are executed unchecked).
    pub fn with_golden(mut self, g: Golden) -> Self {
        self.golden = Some(g);
        self
    }

    pub fn arm_fault(&mut self) {
        self.fault_armed = true;
    }

    pub fn idle(&self) -> bool {
        self.active.is_empty() && self.pending.is_empty() && self.links.iter().all(|l| l.b_q.is_empty() && l.d_q.is_empty() && l.c_rx.is_empty() && l.a_rx.is_empty())
    }

    pub fn mem_line(&self, line: usize) -> Line {
        self.mem[line]
    }

    pub fn dir_perm(&self, line: usize, agent: usize) -> Perm {
        self.dir[line][agent]
    }

    fn agent_of(&self, link: usize, source: u32) -> usize {
        let apl = self.cfg.agents_per_link;
        let local = if self.cfg.agent_shift >= 32 { 0 } else { (source >> self.cfg.agent_shift) as usize };
        link * apl + local.min(apl - 1)
    }

    /// The source identifier a request to `agent` carries (its agent number in the high bits).
    fn agent_source(&self, agent: usize) -> u32 {
        if self.cfg.agent_shift >= 32 { 0 } else { ((agent % self.cfg.agents_per_link) as u32) << self.cfg.agent_shift }
    }

    fn line_of(&self, addr: u64) -> usize {
        ((addr - self.cfg.base) as usize) / LINE_BYTES
    }

    fn line_addr(&self, line: usize) -> u64 {
        self.cfg.base + (line * LINE_BYTES) as u64
    }

    fn mk_d(&self, opcode: u8, param: u8, source: u32, sink: u32, line_addr: u64) -> Beat {
        Beat { opcode, param, size: self.cfg.cfg.block_log2, source, sink, address: line_addr, data: vec![0; self.cfg.cfg.data_bytes], ..Default::default() }
    }

    fn data_msg(&self, opcode: u8, param: u8, source: u32, sink: u32, line: usize) -> Msg {
        let w = self.cfg.cfg.data_bytes;
        let addr = self.line_addr(line);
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
        let agent = self.agent_of(link, first.source);
        let (_, to) = Perm::shrink_or_report(first.param).unwrap_or((Perm::N, Perm::N));
        let data = has_data(Chan::C, first.opcode);
        let new_line = |beats: &[Beat]| -> Line {
            let bytes: Vec<u8> = beats.iter().flat_map(|b| b.data.clone()).collect();
            line_from_bytes(&bytes)
        };
        match first.opcode {
            C_PROBE_ACK | C_PROBE_ACK_DATA => {
                self.dir[line][agent] = to;
                if data {
                    self.stats.probe_ack_data += 1;
                    let stale = self.fault_armed && !self.fault_done && self.cfg.fault == Some(HubFault::StaleData) && self.cfg.fault_agent.is_none_or(|a| a == agent);
                    if stale {
                        self.fault_done = true;
                    } else {
                        self.mem[line] = new_line(&beats);
                    }
                }
                if let Some(t) = self.active.get_mut(&line)
                    && let Stage::Probing { waiting } = &mut t.stage
                {
                    waiting.remove(&agent);
                    if waiting.is_empty() {
                        t.stage = if matches!(t.kind, Kind::Acquire { .. }) { Stage::Granting } else { Stage::Executing };
                    }
                }
            }
            C_RELEASE | C_RELEASE_DATA => {
                self.dir[line][agent] = to;
                if data {
                    self.mem[line] = new_line(&beats);
                }
                let m = Msg { beats: vec![self.mk_d(D_RELEASE_ACK, 0, first.source, 0, first.address)], next: 0 };
                self.links[link].d_q.push_back(m);
                self.stats.release_acks += 1;
            }
            C_ACCESS_ACK | C_ACCESS_ACK_DATA | C_HINT_ACK => match self.active.get_mut(&line) {
                Some(t) if t.stage == (Stage::Forwarding { holder: agent }) => {
                    if let Kind::Access { owner_resp, .. } = &mut t.kind {
                        *owner_resp = beats;
                    }
                    t.stage = Stage::Executing;
                }
                _ => self.errors.push(format!("cycle {}: hub: unexpected channel C opcode {} from agent {agent} (no forwarded access waits on it)", self.cycle, first.opcode)),
            },
            _ => self.errors.push(format!("cycle {}: hub: unexpected channel C opcode {} on link {link}", self.cycle, first.opcode)),
        }
    }

    fn probe_msg(&self, agent: usize, perm_only: bool, cap: Perm, address: u64) -> Msg {
        let c = &self.cfg.cfg;
        let b = Beat { opcode: if perm_only { B_PROBE_PERM } else { B_PROBE_BLOCK }, param: cap.cap_param(), size: c.block_log2, source: self.agent_source(agent), address, mask: c.mask_all(), data: vec![0; c.data_bytes], ..Default::default() };
        Msg { beats: vec![b], next: 0 }
    }

    fn start(&mut self, link: usize, a: &Beat) {
        let line = self.line_of(a.address);
        let agent = self.agent_of(link, a.source);
        let perm_only = a.opcode == A_ACQUIRE_PERM;
        let want_t = a.param != GROW_NTOB;
        let mut waiting = BTreeSet::new();
        let mut skip_one = self.fault_armed && !self.fault_done && self.cfg.fault == Some(HubFault::MissingProbe) && want_t;
        for j in 0..self.cfg.n_agents() {
            if j == agent {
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
            let m = self.probe_msg(j, perm_only, cap, a.address);
            self.links[j / self.cfg.agents_per_link].b_q.push_back(m);
            self.stats.probes += 1;
            waiting.insert(j);
        }
        self.stats.acquires += 1;
        let stage = if waiting.is_empty() { Stage::Granting } else { Stage::Probing { waiting } };
        self.active.insert(line, Txn { link, agent, source: a.source, kind: Kind::Acquire { grow: a.param, perm_only }, stage });
        self.stats.max_active = self.stats.max_active.max(self.active.len());
    }

    /// An uncached access (all its beats): make the caches coherent with it, then execute it.
    fn start_access(&mut self, link: usize, beats: Vec<Beat>) {
        let first = beats[0].clone();
        let line = self.line_of(first.address);
        let agent = self.agent_of(link, first.source);
        let writes = matches!(first.opcode, A_PUT_FULL | A_PUT_PARTIAL | A_ARITH | A_LOGIC);
        let na = self.cfg.n_agents();
        let holders: Vec<usize> = (0..na).filter(|&j| self.dir[line][j] != Perm::N).collect();
        let faulty = self.fault_armed && match self.cfg.fault {
            Some(HubFault::UncachedWriteNoProbe) => writes,
            Some(HubFault::UncachedGetNoProbe) => first.opcode == A_GET,
            _ => false,
        };
        let mut stage = Stage::Executing;
        let mut forwarded = None;
        let forward = |h: &mut Hub, to: usize| {
            let src = h.agent_source(to);
            let msgs: Vec<Beat> = beats.iter().map(|b| Beat { source: src, corrupt: false, ..b.clone() }).collect();
            h.links[to / h.cfg.agents_per_link].b_q.push_back(Msg { beats: msgs, next: 0 });
            h.stats.forwards += 1;
            h.stats.fwd_ops[first.opcode as usize] += 1;
        };
        if first.opcode == A_INTENT {
            // a hint changes nothing: acknowledged by the hub, or forwarded to the one agent that holds the block
            if holders.len() == 1 && self.rng.pct(self.cfg.fwd_pct) {
                forward(self, holders[0]);
                stage = Stage::Forwarding { holder: holders[0] };
                forwarded = Some(holders[0]);
            }
        } else if holders.is_empty() {
        } else if faulty {
            self.fault_done = true;
        } else if holders.len() == 1 && self.dir[line][holders[0]] == Perm::T && self.rng.pct(self.cfg.fwd_pct) {
            // forward to the Trunk owner on channel B
            let h = holders[0];
            forward(self, h);
            stage = Stage::Forwarding { holder: h };
            forwarded = Some(h);
        } else {
            let mut waiting = BTreeSet::new();
            for &j in &holders {
                let cap = if writes { Some(Perm::N) } else if self.dir[line][j] == Perm::T { Some(Perm::B) } else { None };
                if let Some(cap) = cap {
                    let m = self.probe_msg(j, false, cap, self.line_addr(line));
                    self.links[j / self.cfg.agents_per_link].b_q.push_back(m);
                    self.stats.probes += 1;
                    waiting.insert(j);
                }
            }
            if !waiting.is_empty() {
                self.stats.probed_for_access += 1;
                stage = Stage::Probing { waiting };
            }
        }
        self.active.insert(line, Txn { link, agent, source: first.source, kind: Kind::Access { beats, forwarded, owner_resp: Vec::new() }, stage });
        self.stats.max_active = self.stats.max_active.max(self.active.len());
    }

    /// The access of the transaction on `line` is ready: execute it on the memory (or take the answer of the owner it was forwarded to) and respond.
    fn finish_access(&mut self, line: usize) {
        let t = self.active.remove(&line).expect("txn");
        let Kind::Access { beats, forwarded, owner_resp } = t.kind else { return };
        let c = self.cfg.cfg.clone();
        let first = beats[0].clone();
        let resp_op = access::resp_opcode(first.opcode);
        let n = if resp_op == D_ACCESS_ACK_DATA { c.beats(first.size, true) as usize } else { 1 };
        let mut data: Vec<Vec<u8>> = Vec::new();
        let owner_performed = forwarded.is_some_and(|h| self.dir[line][h] == Perm::T);
        let writes = matches!(first.opcode, A_PUT_FULL | A_PUT_PARTIAL | A_ARITH | A_LOGIC);
        if forwarded.is_some() && !owner_performed && writes && first.opcode != A_INTENT {
            // the owner released the block while the request was on its way and did not perform it; a copy it kept (Release TtoB) or any other copy
            // must be invalidated before the memory is written: probe the holders down to None, then execute on the memory
            let holders: Vec<usize> = (0..self.cfg.n_agents()).filter(|&j| self.dir[line][j] != Perm::N).collect();
            if !holders.is_empty() {
                let mut waiting = BTreeSet::new();
                for j in holders {
                    let m = self.probe_msg(j, false, Perm::N, self.line_addr(line));
                    self.links[j / self.cfg.agents_per_link].b_q.push_back(m);
                    self.stats.probes += 1;
                    waiting.insert(j);
                }
                self.stats.forward_fallbacks += 1;
                self.stats.forward_reprobes += 1;
                self.active.insert(line, Txn { link: t.link, agent: t.agent, source: t.source, kind: Kind::Access { beats, forwarded: None, owner_resp: Vec::new() }, stage: Stage::Probing { waiting } });
                return;
            }
        }
        if first.opcode == A_INTENT {
            self.stats.hints += 1;
        } else if forwarded.is_some() && owner_performed {
            // executed on the owner's copy (and the golden updated there): its answer is the response
            if owner_resp.len() != n || owner_resp.iter().any(|b| b.corrupt) {
                self.errors.push(format!("cycle {}: hub: the owner of line {line} answered a forwarded access with {} beats (expected {n}), corrupt={}", self.cycle, owner_resp.len(), owner_resp.iter().any(|b| b.corrupt)));
            }
            data = owner_resp.iter().map(|b| b.data.clone()).collect();
        } else {
            if forwarded.is_some() {
                // the owner released the block while the request was on its way: it did not perform the access; the memory (which the Release
                // brought up to date) is authoritative
                if !writes {
                    self.stats.forward_fallbacks += 1;
                }
                if resp_op == D_ACCESS_ACK_DATA && !owner_resp.iter().all(|b| b.corrupt) {
                    self.errors.push(format!("cycle {}: hub: line {line} is no longer held in Trunk yet the owner's answer to the forwarded access is not marked as not performed", self.cycle));
                }
            }
            let base = self.line_addr(line);
            let mut bytes = line_bytes(&self.mem[line]);
            let eff = access::execute(&c, &beats, &mut |a, w| {
                let o = (a - base) as usize;
                if let Some(v) = w {
                    bytes[o] = v;
                }
                bytes[o]
            });
            {
                self.stats.accesses += 1;
                if let Some(g) = &self.golden {
                    let gl = self.cfg.line_off + line;
                    for &(a, v) in &eff.reads {
                        let o = (a - base) as usize;
                        let gv = g.read_bytes(gl, o, 1)[0];
                        if gv != v {
                            self.errors.push(format!("cycle {}: hub: uncached access at {a:#x} read byte {v:#04x}, golden {gv:#04x} (a cached copy was not brought up to date, or a write was lost)", self.cycle));
                            break;
                        }
                    }
                    if !eff.writes.is_empty() {
                        let w: Vec<(usize, u8)> = eff.writes.iter().map(|&(a, v)| ((a - base) as usize, v)).collect();
                        g.write_bytes(gl, &w);
                    }
                }
            }
            self.mem[line] = line_from_bytes(&bytes);
            data = eff.resp;
        }
        let beats_out: Vec<Beat> = (0..n)
            .map(|i| {
                let mut b = Beat { opcode: resp_op, size: first.size, source: first.source, data: vec![0; c.data_bytes], ..Default::default() };
                if resp_op == D_ACCESS_ACK_DATA {
                    b.data = data.get(i).cloned().unwrap_or_else(|| vec![0; c.data_bytes]);
                }
                b
            })
            .collect();
        self.links[t.link].d_q.push_back(Msg { beats: beats_out, next: 0 });
    }

    fn grant(&mut self, line: usize) {
        let t = self.active.get(&line).cloned().expect("txn");
        let Kind::Acquire { grow, perm_only } = t.kind else { return };
        let Some(sink) = self.alloc_sink(t.link) else { return };
        let others_hold = (0..self.cfg.n_agents()).any(|j| j != t.agent && self.dir[line][j] != Perm::N);
        let want_t = grow != GROW_NTOB;
        let mut cap = if want_t || (!others_hold && self.rng.pct(30)) { Perm::T } else { Perm::B };
        if !want_t && cap == Perm::T {
            self.stats.exclusive_grants += 1;
        }
        if self.fault_armed && !self.fault_done && self.cfg.fault == Some(HubFault::GrantTooWeak) && grow == GROW_NTOT {
            cap = Perm::B;
            self.fault_done = true;
        }
        let addr = self.line_addr(line);
        // data is omitted only when the requester still holds the block (a Probe since its Acquire may have taken the copy away)
        let holds = self.dir[line][t.agent] != Perm::N;
        let with_data = !perm_only && !(grow == GROW_BTOT && holds && self.rng.pct(50));
        let msg = if with_data {
            self.stats.grant_data += 1;
            self.data_msg(D_GRANT_DATA, cap.cap_param(), t.source, sink, line)
        } else {
            self.stats.grants += 1;
            Msg { beats: vec![self.mk_d(D_GRANT, cap.cap_param(), t.source, sink, addr)], next: 0 }
        };
        self.links[t.link].d_q.push_back(msg);
        self.dir[line][t.agent] = cap;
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
                let b = m.a.beat.clone();
                let need = c.beats(b.size, has_data(Chan::A, b.opcode)) as usize;
                self.links[i].a_rx.push(b);
                if self.links[i].a_rx.len() == need {
                    let beats = std::mem::take(&mut self.links[i].a_rx);
                    self.pending.push_back((i, beats));
                }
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
        // start transactions whose block is free; the rest wait (the oldest first)
        let mut rest = VecDeque::new();
        while let Some((link, beats)) = self.pending.pop_front() {
            let line = self.line_of(beats[0].address);
            if self.active.contains_key(&line) {
                self.stats.waits_on_line += 1;
                rest.push_back((link, beats));
            } else if matches!(beats[0].opcode, A_ACQUIRE_BLOCK | A_ACQUIRE_PERM) {
                self.start(link, &beats[0]);
            } else {
                self.start_access(link, beats);
            }
        }
        self.pending = rest;
        let ready: Vec<usize> = self.active.iter().filter(|(_, t)| t.stage == Stage::Granting).map(|(l, _)| *l).collect();
        for line in ready {
            self.grant(line);
        }
        let ready: Vec<usize> = self.active.iter().filter(|(_, t)| t.stage == Stage::Executing).map(|(l, _)| *l).collect();
        for line in ready {
            self.finish_access(line);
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
                    Some(q) if q.next > 0 || self.rng.pct(self.cfg.valid_pct) => Out { valid: true, beat: q.beats[q.next].clone() },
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
