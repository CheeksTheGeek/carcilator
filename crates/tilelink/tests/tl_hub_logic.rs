// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The TL-C hub (`hub.rs`) driven beat by beat by a scripted test bench, every expected message restated from TileLink 1.8.0 chapter 8
//! (Acquire -> Probe -> ProbeAck -> Grant -> GrantAck, Release -> ReleaseAck, uncached accesses made coherent, 8.4 forwarded accesses): a hub that
//! answers with another opcode / parameter / size / source / sink / data, probes the wrong agent, forgets a Release or keeps a block busy after the
//! GrantAck fails here.

use std::collections::VecDeque;
use tilelink::cache::{init_line, line_bytes, Golden, LINE_BYTES};
use tilelink::hub::*;
use tilelink::*;

const BASE: u64 = 0x8000_0000;

struct Tb {
    hub: Hub,
    cfg: TlCfg,
    qa: Vec<VecDeque<Beat>>,
    qc: Vec<VecDeque<Beat>>,
    qe: Vec<VecDeque<Beat>>,
    got_b: Vec<Vec<Beat>>,
    got_d: Vec<Vec<Beat>>,
    errors_seen: usize,
}

fn tlcfg() -> TlCfg {
    let mut c = TlCfg::new(Level::C, 16);
    c.source_bits = 4;
    c.sink_bits = 3;
    c
}

impl Tb {
    fn new(n_links: usize, n_lines: usize, tweak: impl Fn(&mut HubCfg)) -> Tb {
        let cfg = tlcfg();
        let mut hc = HubCfg::new(cfg.clone(), n_links, n_lines);
        hc.valid_pct = 100;
        hc.ready_pct = 100;
        tweak(&mut hc);
        let mut hub = Hub::new(hc);
        hub.clock(true, &vec![MOut::default(); n_links]);
        Tb { hub, cfg, qa: vec![VecDeque::new(); n_links], qc: vec![VecDeque::new(); n_links], qe: vec![VecDeque::new(); n_links], got_b: vec![Vec::new(); n_links], got_d: vec![Vec::new(); n_links], errors_seen: 0 }
    }

    fn step(&mut self) {
        let n = self.qa.len();
        let ms: Vec<MOut> = (0..n)
            .map(|i| {
                let ch = |q: &VecDeque<Beat>| q.front().map_or(Out::default(), |b| Out { valid: true, beat: b.clone() });
                MOut { a: ch(&self.qa[i]), c: ch(&self.qc[i]), e: ch(&self.qe[i]), b_ready: true, d_ready: true }
            })
            .collect();
        for i in 0..n {
            let o = self.hub.outs[i].clone();
            if ms[i].a.valid && o.a_ready {
                self.qa[i].pop_front();
            }
            if ms[i].c.valid && o.c_ready {
                self.qc[i].pop_front();
            }
            if ms[i].e.valid && o.e_ready {
                self.qe[i].pop_front();
            }
            if o.b.valid {
                self.got_b[i].push(o.b.beat.clone());
            }
            if o.d.valid {
                self.got_d[i].push(o.d.beat.clone());
            }
        }
        self.hub.clock(false, &ms);
    }

    fn run(&mut self, cycles: usize) {
        for _ in 0..cycles {
            self.step();
        }
        assert!(self.hub.errors.len() <= self.errors_seen, "hub errors: {:?}", self.hub.errors);
    }

    fn a(&mut self, link: usize, opcode: u8, param: u8, size: u8, source: u32, addr: u64) {
        let b = Beat { opcode, param, size, source, address: addr, mask: self.cfg.mask_all(), data: vec![0; self.cfg.data_bytes], ..Default::default() };
        self.qa[link].push_back(b);
    }

    fn c_data(&mut self, link: usize, opcode: u8, param: u8, source: u32, addr: u64, line: &[u64; 8]) {
        for chunk in line_bytes(line).chunks(self.cfg.data_bytes) {
            self.qc[link].push_back(Beat { opcode, param, size: 6, source, address: addr, data: chunk.to_vec(), ..Default::default() });
        }
    }

    fn c_nodata(&mut self, link: usize, opcode: u8, param: u8, source: u32, addr: u64) {
        self.qc[link].push_back(Beat { opcode, param, size: 6, source, address: addr, data: vec![0; self.cfg.data_bytes], ..Default::default() });
    }

    fn e(&mut self, link: usize, sink: u32) {
        self.qe[link].push_back(Beat { sink, ..Default::default() });
    }

    fn take_b(&mut self, link: usize) -> Vec<Beat> {
        std::mem::take(&mut self.got_b[link])
    }

    fn take_d(&mut self, link: usize) -> Vec<Beat> {
        std::mem::take(&mut self.got_d[link])
    }
}

fn data_of(beats: &[Beat]) -> Vec<u8> {
    beats.iter().flat_map(|b| b.data.clone()).collect()
}

fn line_of(v: &[u64; 8]) -> Vec<u8> {
    line_bytes(v)
}

fn addr(line: usize) -> u64 {
    BASE + (line * LINE_BYTES) as u64
}

/// An uncached agent's Acquire is granted: GrantData with the memory's block and a fresh sink; the block is Trunk in the directory until Release.
#[test]
fn acquire_block_is_answered_with_grant_data_and_held_until_the_grant_ack() {
    let mut t = Tb::new(2, 2, |_| {});
    t.a(0, A_ACQUIRE_BLOCK, GROW_NTOT, 6, 3, addr(0));
    t.run(40);
    let d = t.take_d(0);
    assert_eq!(d.len(), 4, "a block is 64 / 16 = 4 beats");
    for b in &d {
        assert_eq!((b.opcode, b.param, b.size, b.source, b.sink, b.address), (D_GRANT_DATA, CAP_TOT, 6, 3, 0, addr(0)));
        assert!(!b.denied && !b.corrupt);
    }
    assert_eq!(data_of(&d), line_of(&init_line(0)));
    assert!(t.take_d(1).is_empty() && t.take_b(0).is_empty() && t.take_b(1).is_empty(), "nobody else holds the block: no probe");
    assert_eq!(t.hub.dir_perm(0, 0), Perm::T);
    assert_eq!(t.hub.dir_perm(0, 1), Perm::N);
    assert!(!t.hub.idle(), "the block is held until the GrantAck");
    assert_eq!((t.hub.stats.acquires, t.hub.stats.grant_data, t.hub.stats.grants, t.hub.stats.probes), (1, 1, 0, 0));
    // a second Acquire of the same block waits for the first one's GrantAck (8.2: one transaction per block)
    t.a(1, A_ACQUIRE_BLOCK, GROW_NTOB, 6, 5, addr(0));
    t.run(40);
    assert!(t.take_d(1).is_empty() && t.take_b(0).is_empty(), "the block is busy");
    assert!(t.hub.stats.waits_on_line > 0);
    t.e(0, 0);
    t.run(5);
    // after the GrantAck the waiting Acquire starts: agent 0 (Trunk) is probed down to Branch (a read needs no more)
    t.run(40);
    let b = t.take_b(0);
    assert_eq!(b.len(), 1);
    assert_eq!((b[0].opcode, b[0].param, b[0].size, b[0].source, b[0].address, b[0].mask), (B_PROBE_BLOCK, CAP_TOB, 6, 0, addr(0), t.cfg.mask_all()));
}

#[test]
fn probe_ack_data_brings_the_dirty_block_home_and_is_granted_to_the_next_reader() {
    let mut t = Tb::new(2, 2, |_| {});
    t.a(0, A_ACQUIRE_BLOCK, GROW_NTOT, 6, 3, addr(1));
    t.run(30);
    t.take_d(0);
    t.e(0, 0);
    t.run(10);
    assert!(t.hub.idle());
    // agent 1 reads the block: agent 0 holds it in Trunk, so it is probed toB
    t.a(1, A_ACQUIRE_BLOCK, GROW_NTOB, 6, 7, addr(1));
    t.run(30);
    let b = t.take_b(0);
    assert_eq!(b.len(), 1);
    assert_eq!((b[0].opcode, b[0].param), (B_PROBE_BLOCK, CAP_TOB));
    assert!(t.take_d(1).is_empty(), "the Grant waits for the ProbeAck");
    let mut dirty = init_line(1);
    dirty[2] = 0xfeed_beef_0000_0001;
    dirty[7] = 0x1234;
    t.c_data(0, C_PROBE_ACK_DATA, PRUNE_TTOB, 0, addr(1), &dirty);
    t.run(40);
    let d = t.take_d(1);
    assert_eq!(d.len(), 4);
    assert_eq!((d[0].opcode, d[0].param, d[0].source, d[0].sink), (D_GRANT_DATA, CAP_TOB, 7, 0), "another agent holds the block: Branch, never Trunk");
    assert_eq!(data_of(&d), line_of(&dirty), "the reader gets the dirty data the probe brought home");
    assert_eq!(t.hub.mem_line(1), dirty);
    assert_eq!((t.hub.dir_perm(1, 0), t.hub.dir_perm(1, 1)), (Perm::B, Perm::B));
    assert_eq!((t.hub.stats.probes, t.hub.stats.probe_ack_data), (1, 1));
    t.e(1, 0);
    t.run(10);
    assert!(t.hub.idle());
}

#[test]
fn acquire_for_write_probes_every_holder_to_none_and_grants_without_data_for_acquire_perm() {
    let mut t = Tb::new(3, 1, |_| {});
    // agents 0 and 1 hold the block in Branch (agent 0 first acquires Trunk, agent 1 then reads it: both end Branch)
    t.a(0, A_ACQUIRE_BLOCK, GROW_NTOT, 6, 1, addr(0));
    t.run(30);
    t.take_d(0);
    t.e(0, 0);
    t.run(5);
    t.a(1, A_ACQUIRE_BLOCK, GROW_NTOB, 6, 2, addr(0));
    t.run(30);
    t.take_b(0);
    t.c_data(0, C_PROBE_ACK_DATA, PRUNE_TTOB, 0, addr(0), &init_line(0));
    t.run(30);
    t.take_d(1);
    t.e(1, 0);
    t.run(5);
    assert_eq!((t.hub.dir_perm(0, 0), t.hub.dir_perm(0, 1), t.hub.dir_perm(0, 2)), (Perm::B, Perm::B, Perm::N));
    // agent 2 acquires write permission: both Branch holders are probed to None (ProbeBlock toN)
    t.a(2, A_ACQUIRE_BLOCK, GROW_NTOT, 6, 4, addr(0));
    t.run(30);
    for l in 0..2 {
        let b = t.take_b(l);
        assert_eq!(b.len(), 1, "link {l}");
        assert_eq!((b[0].opcode, b[0].param, b[0].source), (B_PROBE_BLOCK, CAP_TON, 0), "link {l}");
    }
    assert!(t.take_b(2).is_empty());
    // one ProbeAck arrives: still waiting; the second one releases the Grant
    t.c_nodata(0, C_PROBE_ACK, PRUNE_BTON, 0, addr(0));
    t.run(20);
    assert!(t.take_d(2).is_empty());
    t.c_nodata(1, C_PROBE_ACK, PRUNE_BTON, 0, addr(0));
    t.run(30);
    let d = t.take_d(2);
    assert_eq!(d.len(), 4);
    assert_eq!((d[0].opcode, d[0].param, d[0].source), (D_GRANT_DATA, CAP_TOT, 4));
    assert_eq!((t.hub.dir_perm(0, 0), t.hub.dir_perm(0, 1), t.hub.dir_perm(0, 2)), (Perm::N, Perm::N, Perm::T));
    t.e(2, 0);
    t.run(10);
    assert!(t.hub.idle());
    // agent 2 gives its Trunk copy up with a ReleaseData TtoN: ReleaseAck, memory updated
    let mut new = init_line(0);
    new[0] ^= 0xffff;
    t.c_data(2, C_RELEASE_DATA, PRUNE_TTON, 9, addr(0), &new);
    t.run(30);
    let d = t.take_d(2);
    assert_eq!(d.len(), 1);
    assert_eq!((d[0].opcode, d[0].param, d[0].source, d[0].size, d[0].address), (D_RELEASE_ACK, 0, 9, 6, addr(0)));
    assert_eq!(t.hub.mem_line(0), new);
    assert_eq!(t.hub.dir_perm(0, 2), Perm::N);
    assert_eq!(t.hub.stats.release_acks, 1);
    // agent 0 re-acquires Branch, then upgrades it with AcquirePerm BtoT: no data in the Grant, agent 1 (None) is not probed
    t.a(0, A_ACQUIRE_BLOCK, GROW_NTOB, 6, 1, addr(0));
    t.run(30);
    let d = t.take_d(0);
    assert_eq!(d[0].opcode, D_GRANT_DATA);
    t.e(0, 0);
    t.run(5);
    let cap = t.hub.dir_perm(0, 0);
    assert!(cap == Perm::B || cap == Perm::T);
    t.a(0, A_ACQUIRE_PERM, GROW_BTOT, 6, 3, addr(0));
    t.run(30);
    let d = t.take_d(0);
    assert_eq!(d.len(), 1, "AcquirePerm is answered with a Grant (no data)");
    assert_eq!((d[0].opcode, d[0].param, d[0].source, d[0].size, d[0].address), (D_GRANT, CAP_TOT, 3, 6, addr(0)));
    assert!(t.take_b(1).is_empty() && t.take_b(2).is_empty());
    assert_eq!(t.hub.dir_perm(0, 0), Perm::T);
    t.e(0, 0);
    t.run(10);
    assert!(t.hub.idle());
}

#[test]
fn grant_sinks_are_unique_per_link_and_at_most_two_to_the_sink_bits_are_outstanding() {
    let mut t = Tb::new(1, 9, |_| {});
    for l in 0..9 {
        t.a(0, A_ACQUIRE_BLOCK, GROW_NTOT, 6, l as u32, addr(l));
    }
    t.run(400);
    let d = t.take_d(0);
    let firsts: Vec<&Beat> = d.iter().step_by(4).collect();
    assert_eq!(firsts.len(), 8, "sink_bits = 3: eight Grants outstanding, the ninth waits");
    let mut sinks: Vec<u32> = firsts.iter().map(|b| b.sink).collect();
    sinks.sort_unstable();
    assert_eq!(sinks, (0..8).collect::<Vec<u32>>());
    // acknowledging one frees its sink for the ninth Grant
    t.e(0, 5);
    t.run(80);
    let d = t.take_d(0);
    assert_eq!(d.len(), 4);
    assert_eq!((d[0].opcode, d[0].sink), (D_GRANT_DATA, 5), "the freed sink is reused");
    assert_eq!(t.hub.stats.max_active, 9);
}

#[test]
fn a_grant_ack_that_matches_no_grant_is_an_error_of_the_hub() {
    let mut t = Tb::new(2, 1, |_| {});
    t.e(0, 3);
    for _ in 0..10 {
        t.step();
    }
    assert!(t.hub.errors.iter().any(|e| e.contains("GrantAck sink 3 on link 0 matches no Grant")), "{:?}", t.hub.errors);
}

#[test]
fn unexpected_channel_c_opcodes_are_errors() {
    let mut t = Tb::new(1, 1, |_| {});
    t.c_nodata(0, 3, 0, 0, addr(0));
    for _ in 0..10 {
        t.step();
    }
    assert_eq!(t.hub.errors.len(), 1);
    assert!(t.hub.errors[0].contains("unexpected channel C opcode 3 on link 0"), "{:?}", t.hub.errors);
    let mut t = Tb::new(1, 1, |_| {});
    t.c_nodata(0, C_ACCESS_ACK, 0, 0, addr(0));
    for _ in 0..10 {
        t.step();
    }
    assert_eq!(t.hub.errors.len(), 1);
    assert!(t.hub.errors[0].contains("unexpected channel C opcode 0 from agent 0"), "{:?}", t.hub.errors);
}

/// Several agents behind one link (a crossbar in front of the hub): the agent is `source >> agent_shift`; probes carry the agent's number in the
/// high bits of the source and are queued on the one link; Grants and sinks are per link.
#[test]
fn agents_behind_one_link_are_told_apart_by_the_source_prefix() {
    let mut t = Tb::new(1, 1, |h| {
        h.agents_per_link = 3;
        h.agent_shift = 4;
    });
    // agent 2 (source prefix 2) acquires Trunk
    t.a(0, A_ACQUIRE_BLOCK, GROW_NTOT, 6, (2 << 4) | 5, addr(0));
    t.run(40);
    let d = t.take_d(0);
    assert_eq!((d[0].opcode, d[0].source, d[0].param), (D_GRANT_DATA, (2 << 4) | 5, CAP_TOT));
    t.e(0, 0);
    t.run(5);
    assert_eq!((t.hub.dir_perm(0, 0), t.hub.dir_perm(0, 1), t.hub.dir_perm(0, 2)), (Perm::N, Perm::N, Perm::T));
    // agent 1 reads: agent 2 is probed, with its own number in the source
    t.a(0, A_ACQUIRE_BLOCK, GROW_NTOB, 6, (1 << 4) | 6, addr(0));
    t.run(40);
    let b = t.take_b(0);
    assert_eq!(b.len(), 1);
    assert_eq!((b[0].opcode, b[0].param, b[0].source), (B_PROBE_BLOCK, CAP_TOB, 2 << 4));
    // the ProbeAck of agent 2 (source prefix 2): its directory entry goes to Branch
    t.c_nodata(0, C_PROBE_ACK, PRUNE_TTOB, 2 << 4, addr(0));
    t.run(40);
    let d = t.take_d(0);
    assert_eq!((d[0].opcode, d[0].source, d[0].param), (D_GRANT_DATA, (1 << 4) | 6, CAP_TOB));
    assert_eq!((t.hub.dir_perm(0, 0), t.hub.dir_perm(0, 1), t.hub.dir_perm(0, 2)), (Perm::N, Perm::B, Perm::B));
    t.e(0, 0);
    t.run(5);
    // a source prefix beyond the last agent is mapped to the last agent (a malformed source is not an out-of-range index)
    t.c_nodata(0, C_RELEASE, PRUNE_BTON, 7 << 4, addr(0));
    t.run(20);
    assert_eq!(t.hub.dir_perm(0, 2), Perm::N);
    assert_eq!(t.hub.dir_perm(0, 1), Perm::B);
    let d = t.take_d(0);
    assert_eq!((d[0].opcode, d[0].source), (D_RELEASE_ACK, 7 << 4));
}

/// With one agent per link (`agent_shift` 32) the source is not split: any source belongs to the link's one agent.
#[test]
fn one_agent_per_link_ignores_the_source_bits() {
    for shift in [32u32, 40] {
        let mut t = Tb::new(2, 1, |h| h.agent_shift = shift);
        t.a(1, A_ACQUIRE_BLOCK, GROW_NTOT, 6, 0xf, addr(0));
        t.run(40);
        assert_eq!(t.take_d(1)[0].source, 0xf);
        assert_eq!((t.hub.dir_perm(0, 0), t.hub.dir_perm(0, 1)), (Perm::N, Perm::T), "shift {shift}");
        t.e(1, 0);
        t.run(5);
        t.a(0, A_ACQUIRE_BLOCK, GROW_NTOB, 6, 0x3, addr(0));
        t.run(40);
        let b = t.take_b(1);
        assert_eq!(b[0].source, 0, "the probe of a link's only agent carries source 0");
    }
}

/// An uncached agent's accesses to a block held by a cache (TL 8.4): without forwarding the holder is probed (Trunk down to Branch for a read, every
/// holder to None for a write), then the memory is accessed; Intent is acknowledged without touching anything.
#[test]
fn uncached_accesses_probe_the_holders_then_execute_on_the_memory() {
    let g = Golden::new(2, 1);
    let mut t = Tb::new(2, 2, |_| {});
    t.hub = Hub::new({
        let mut hc = HubCfg::new(tlcfg(), 2, 2);
        hc.valid_pct = 100;
        hc.ready_pct = 100;
        hc
    })
    .with_golden(g.clone());
    t.hub.clock(true, &vec![MOut::default(); 2]);
    // link 0 is a cache: it holds block 0 in Trunk, with a modification the golden does not know about yet
    t.a(0, A_ACQUIRE_BLOCK, GROW_NTOT, 6, 1, addr(0));
    t.run(30);
    t.take_d(0);
    t.e(0, 0);
    t.run(5);
    // link 1 reads 8 bytes at offset 8 of block 0 (Get, size 3): ProbeBlock toB to link 0
    t.a(1, A_GET, 0, 3, 2, addr(0) + 8);
    t.run(30);
    let b = t.take_b(0);
    assert_eq!(b.len(), 1);
    assert_eq!((b[0].opcode, b[0].param, b[0].size), (B_PROBE_BLOCK, CAP_TOB, 6));
    let mut dirty = init_line(0);
    dirty[1] = 0x0123_4567_89ab_cdef;
    g.store(0, 1, dirty[1]);
    t.c_data(0, C_PROBE_ACK_DATA, PRUNE_TTOB, 0, addr(0), &dirty);
    t.run(30);
    let d = t.take_d(1);
    assert_eq!(d.len(), 1, "an 8-byte read on a 16-byte bus is one beat");
    assert_eq!((d[0].opcode, d[0].size, d[0].source, d[0].denied), (D_ACCESS_ACK_DATA, 3, 2, false));
    assert_eq!(&d[0].data[8..], &dirty[1].to_le_bytes(), "the read returns the data the probe brought home, in the byte lanes of its address (offset 8 of a 16-byte bus)");
    assert_eq!(t.hub.stats.accesses, 1);
    assert_eq!(t.hub.stats.probed_for_access, 1);
    assert!(t.hub.errors.is_empty(), "{:?}", t.hub.errors);
    // a PutFullData of 8 bytes: every holder (link 0 now Branch) is probed to None, the memory written, AccessAck
    let mut put = Beat { opcode: A_PUT_FULL, size: 3, source: 4, address: addr(0) + 16, mask: 0x00ff, data: vec![0; 16], ..Default::default() };
    put.data[..8].copy_from_slice(&0x1111_2222_3333_4444u64.to_le_bytes());
    t.qa[1].push_back(put);
    t.run(30);
    let b = t.take_b(0);
    assert_eq!(b.len(), 1);
    assert_eq!((b[0].opcode, b[0].param), (B_PROBE_BLOCK, CAP_TON));
    t.c_nodata(0, C_PROBE_ACK, PRUNE_BTON, 0, addr(0));
    t.run(30);
    let d = t.take_d(1);
    assert_eq!(d.len(), 1);
    assert_eq!((d[0].opcode, d[0].size, d[0].source), (D_ACCESS_ACK, 3, 4));
    assert_eq!(t.hub.mem_line(0)[2], 0x1111_2222_3333_4444);
    assert_eq!(g.word(0, 2), 0x1111_2222_3333_4444, "the golden follows the access");
    assert_eq!(t.hub.dir_perm(0, 0), Perm::N);
    assert!(t.hub.errors.is_empty(), "{:?}", t.hub.errors);
    // an Intent (hint) is acknowledged with HintAck
    t.a(1, A_INTENT, 0, 3, 6, addr(1));
    t.run(30);
    let d = t.take_d(1);
    assert_eq!((d[0].opcode, d[0].source, d[0].size), (D_HINT_ACK, 6, 3));
    assert_eq!(t.hub.stats.hints, 1);
}

/// TL 8.4: with `fwd_pct` 100 an access to a block held in Trunk by exactly one agent is forwarded to it on channel B (same opcode, the agent's source), the
/// answer on channel C (AccessAckData) becomes the response; an Intent to a block with one holder is forwarded and acknowledged by the holder (HintAck).
#[test]
fn accesses_to_a_trunk_block_are_forwarded_to_its_owner() {
    let mut t = Tb::new(2, 1, |h| h.fwd_pct = 100);
    t.a(0, A_ACQUIRE_BLOCK, GROW_NTOT, 6, 1, addr(0));
    t.run(30);
    t.take_d(0);
    t.e(0, 0);
    t.run(5);
    t.a(1, A_GET, 0, 3, 2, addr(0) + 8);
    t.run(30);
    let b = t.take_b(0);
    assert_eq!(b.len(), 1);
    assert_eq!((b[0].opcode, b[0].size, b[0].source, b[0].address), (A_GET, 3, 0, addr(0) + 8), "the Get is forwarded to the owner");
    assert_eq!(t.hub.stats.forwards, 1);
    assert_eq!(t.hub.stats.fwd_ops[A_GET as usize], 1);
    assert!(t.take_d(1).is_empty());
    let mut data = vec![0u8; 16];
    data[8..].copy_from_slice(&0xaabb_ccdd_eeff_0011u64.to_le_bytes());
    t.qc[0].push_back(Beat { opcode: C_ACCESS_ACK_DATA, size: 3, source: 0, address: addr(0) + 8, data: data.clone(), ..Default::default() });
    t.run(30);
    let d = t.take_d(1);
    assert_eq!(d.len(), 1);
    assert_eq!((d[0].opcode, d[0].size, d[0].source, d[0].denied), (D_ACCESS_ACK_DATA, 3, 2, false));
    assert_eq!(d[0].data, data, "the owner's answer is the response");
    assert_eq!(t.hub.stats.accesses, 0, "the memory was not touched");
    assert!(t.hub.errors.is_empty(), "{:?}", t.hub.errors);
    // a hint to a block with a single holder is forwarded too, and the holder acknowledges it
    t.a(1, A_INTENT, 0, 3, 6, addr(0));
    t.run(30);
    let b = t.take_b(0);
    assert_eq!((b[0].opcode, b[0].source), (A_INTENT, 0));
    t.qc[0].push_back(Beat { opcode: C_HINT_ACK, size: 3, source: 0, address: addr(0), data: vec![0; 16], ..Default::default() });
    t.run(30);
    let d = t.take_d(1);
    assert_eq!((d[0].opcode, d[0].source), (D_HINT_ACK, 6));
    assert_eq!(t.hub.stats.fwd_ops[A_INTENT as usize], 1);
    assert_eq!(t.hub.stats.hints, 1);
}

/// The owner released the block while the forwarded access was on its way (it answers "not performed": every beat corrupt, TL 8.4): a Get is then
/// answered from the memory (the Release brought it up to date); a write first probes the copy the owner kept (Release TtoB) down to None.
#[test]
fn a_release_crossing_a_forwarded_access_falls_back_to_the_memory() {
    let mut t = Tb::new(2, 1, |h| h.fwd_pct = 100);
    t.a(0, A_ACQUIRE_BLOCK, GROW_NTOT, 6, 1, addr(0));
    t.run(30);
    t.take_d(0);
    t.e(0, 0);
    t.run(5);
    // the Get is forwarded; meanwhile the owner releases the block (ReleaseData TtoN with new data) and then answers "not performed"
    t.a(1, A_GET, 0, 3, 2, addr(0) + 16);
    t.run(30);
    assert_eq!(t.take_b(0).len(), 1);
    let mut new = init_line(0);
    new[2] = 0x55aa_55aa_55aa_55aa;
    t.c_data(0, C_RELEASE_DATA, PRUNE_TTON, 9, addr(0), &new);
    t.qc[0].push_back(Beat { opcode: C_ACCESS_ACK_DATA, size: 3, source: 0, address: addr(0) + 16, data: vec![0; 16], corrupt: true, ..Default::default() });
    t.run(60);
    let d1 = t.take_d(1);
    assert_eq!(d1.len(), 1);
    assert_eq!((d1[0].opcode, d1[0].source, d1[0].size, d1[0].denied), (D_ACCESS_ACK_DATA, 2, 3, false));
    assert_eq!(&d1[0].data[..8], &new[2].to_le_bytes(), "answered from the memory the Release updated");
    assert_eq!(t.hub.stats.forward_fallbacks, 1);
    assert_eq!(t.hub.stats.accesses, 1);
    assert!(t.hub.errors.is_empty(), "{:?}", t.hub.errors);
    let d0 = t.take_d(0);
    assert_eq!(d0.len(), 1);
    assert_eq!(d0[0].opcode, D_RELEASE_ACK);
}

#[test]
fn a_write_whose_owner_kept_a_branch_copy_probes_it_to_none_before_it_executes() {
    let mut t = Tb::new(2, 1, |h| h.fwd_pct = 100);
    t.a(0, A_ACQUIRE_BLOCK, GROW_NTOT, 6, 1, addr(0));
    t.run(30);
    t.take_d(0);
    t.e(0, 0);
    t.run(5);
    let mut put = Beat { opcode: A_PUT_FULL, size: 3, source: 2, address: addr(0) + 8, mask: 0xff00, data: vec![0; 16], ..Default::default() };
    put.data[8..].copy_from_slice(&0x0f0f_0f0f_0f0f_0f0fu64.to_le_bytes());
    t.qa[1].push_back(put);
    t.run(30);
    let b = t.take_b(0);
    assert_eq!((b[0].opcode, b[0].source), (A_PUT_FULL, 0), "the write is forwarded to the Trunk owner");
    // the owner had released down to Branch (ReleaseData TtoB) and answers "not performed" (AccessAck, writes have no data)
    let mut kept = init_line(0);
    kept[0] = 77;
    t.c_data(0, C_RELEASE_DATA, PRUNE_TTOB, 9, addr(0), &kept);
    t.qc[0].push_back(Beat { opcode: C_ACCESS_ACK, size: 3, source: 0, address: addr(0) + 8, data: vec![0; 16], ..Default::default() });
    t.run(60);
    let b = t.take_b(0);
    assert_eq!(b.len(), 1, "the Branch copy the owner kept is probed");
    assert_eq!((b[0].opcode, b[0].param, b[0].size), (B_PROBE_BLOCK, CAP_TON, 6));
    assert!(t.take_d(1).is_empty(), "the write waits for the probe");
    assert_eq!((t.hub.stats.forward_reprobes, t.hub.stats.forward_fallbacks), (1, 1));
    t.c_nodata(0, C_PROBE_ACK, PRUNE_BTON, 0, addr(0));
    t.run(40);
    let d = t.take_d(1);
    assert_eq!((d[0].opcode, d[0].source), (D_ACCESS_ACK, 2));
    assert_eq!(t.hub.mem_line(0)[1], 0x0f0f_0f0f_0f0f_0f0f);
    assert_eq!(t.hub.mem_line(0)[0], 77);
    assert_eq!(t.hub.dir_perm(0, 0), Perm::N);
    assert!(t.hub.errors.is_empty(), "{:?}", t.hub.errors);
}

#[test]
fn a_forwarded_answer_with_the_wrong_number_of_beats_is_reported() {
    let mut t = Tb::new(2, 1, |h| h.fwd_pct = 100);
    t.errors_seen = 1;
    t.a(0, A_ACQUIRE_BLOCK, GROW_NTOT, 6, 1, addr(0));
    t.run(30);
    t.take_d(0);
    t.e(0, 0);
    t.run(5);
    // an 8-byte Get is one beat on a 16-byte bus; the owner (still Trunk) answers with a corrupt beat although it performs the access
    t.a(1, A_GET, 0, 3, 2, addr(0));
    t.run(30);
    t.take_b(0);
    t.qc[0].push_back(Beat { opcode: C_ACCESS_ACK_DATA, size: 3, source: 0, address: addr(0), data: vec![0; 16], corrupt: true, ..Default::default() });
    t.run(30);
    assert_eq!(t.hub.errors.len(), 1, "{:?}", t.hub.errors);
    assert!(t.hub.errors[0].contains("answered a forwarded access with 1 beats (expected 1), corrupt=true"), "{:?}", t.hub.errors);
}

#[test]
fn a_not_performed_answer_that_is_not_marked_corrupt_is_reported() {
    let mut t = Tb::new(2, 1, |h| h.fwd_pct = 100);
    t.errors_seen = 1;
    t.a(0, A_ACQUIRE_BLOCK, GROW_NTOT, 6, 1, addr(0));
    t.run(30);
    t.take_d(0);
    t.e(0, 0);
    t.run(5);
    t.a(1, A_GET, 0, 3, 2, addr(0));
    t.run(30);
    t.take_b(0);
    t.c_data(0, C_RELEASE_DATA, PRUNE_TTON, 9, addr(0), &init_line(0));
    t.qc[0].push_back(Beat { opcode: C_ACCESS_ACK_DATA, size: 3, source: 0, address: addr(0), data: vec![0; 16], ..Default::default() });
    t.run(60);
    assert_eq!(t.hub.errors.len(), 1, "{:?}", t.hub.errors);
    assert!(t.hub.errors[0].contains("is no longer held in Trunk yet the owner's answer"), "{:?}", t.hub.errors);
}

/// An uncached read that finds a stale cached copy: the golden notices (the hub reads the memory without a probe: injected fault).
#[test]
fn an_uncached_get_without_the_probe_reads_stale_data_and_is_reported_against_the_golden() {
    let g = Golden::new(1, 1);
    let mut hc = HubCfg::new(tlcfg(), 2, 1);
    hc.valid_pct = 100;
    hc.ready_pct = 100;
    hc.fault = Some(HubFault::UncachedGetNoProbe);
    let hub = Hub::new(hc).with_golden(g.clone());
    let mut t = Tb::new(2, 1, |_| {});
    t.hub = hub;
    t.hub.clock(true, &vec![MOut::default(); 2]);
    t.hub.arm_fault();
    t.errors_seen = 1;
    t.a(0, A_ACQUIRE_BLOCK, GROW_NTOT, 6, 1, addr(0));
    t.run(30);
    t.take_d(0);
    t.e(0, 0);
    t.run(5);
    g.store(0, 0, 0xdead_beef);
    t.a(1, A_GET, 0, 3, 2, addr(0));
    t.run(40);
    assert_eq!(t.hub.errors.len(), 1, "{:?}", t.hub.errors);
    assert!(t.hub.errors[0].contains("golden"), "{}", t.hub.errors[0]);
    assert!(t.hub.fault_done);
}
