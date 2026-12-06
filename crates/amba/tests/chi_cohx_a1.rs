// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Survivor triage of `chi_nodes.rs` (group A1: `CWorld`, the RN-F, the Home's begin / request path), IHI0050 E.b.
//!
//! Every test has an oracle that does not read the model's own bookkeeping: counts taken from the flits that cross the pins, the golden memory, the documented
//! contracts of the public `CWorld` helpers, the atomic operation table of E.b 4.2.5, the L-credit / PCrd rules of E.b chapter 2 and 13.
#![allow(clippy::too_many_arguments, clippy::needless_range_loop, clippy::bool_assert_comparison, dead_code)]

use amba::chi::op::*;
use amba::chi::{Ch, Flit, St};
use amba::chi_link::{Ep, LinkIn, LinkOut};
use amba::chi_nodes::*;
use amba::chi_sys::{BASE, HN, SN};

// ------------------------------------------------------------------------------------------------------------------------------------
// harness: an RN-F against a scripted Home that is just a link end (the RN-F's cache state lives in `CWorld`, so tests may set it)

struct Probe {
    w: CWorld,
    rn: RnF,
    peer: Ep,
    cycle: u64,
    /// everything the RN-F sent, with the cycle it was received
    got: Vec<(u64, Flit)>,
    /// answer every request like the Home would (one transaction at a time)
    auto: bool,
    read_resp: u8,
    read_err: u8,
    cu_err: u8,
    pend: std::collections::BTreeMap<u16, Flit>,
}

fn rcfg(seed: u64) -> RnFCfg {
    RnFCfg { idx: 0, n_lines: 4, store_lines: 4, issue_pct: 100, seed, fault: 0, excl_pct: 0, atomic_pct: 0, dvm_pct: 0 }
}

fn probe(cfg: RnFCfg) -> Probe {
    let w = CWorld::new(1, cfg.n_lines);
    Probe { w, rn: RnF::new(cfg), peer: Ep::new(&[Ch::Rsp, Ch::Dat, Ch::Snp], &[Ch::Req, Ch::Rsp, Ch::Dat], 4), cycle: 0, got: Vec::new(), auto: true, read_resp: 0b010, read_err: 0, cu_err: 1, pend: Default::default() }
}

fn rsp(rid: u16, txn: u16, opcode: u8, resp: u8, dbid: u16, resp_err: u8) -> Flit {
    Flit { ch: Ch::Rsp, src: HN, tgt: rid, txn, opcode, resp, dbid, resp_err, ..Default::default() }
}

impl Probe {
    fn step(&mut self) {
        self.cycle += 1;
        let (a, b) = (self.rn.out.clone(), self.peer.out.clone());
        self.peer.clock(&LinkIn::from_peer(&a), false);
        self.rn.clock(&mut self.w, true, &LinkIn::from_peer(&b));
        for ch in [Ch::Req, Ch::Rsp, Ch::Dat] {
            while let Some(f) = self.peer.pop(ch) {
                self.got.push((self.cycle, f.clone()));
                if self.auto {
                    self.answer(f);
                }
            }
        }
    }

    fn run(&mut self, n: u64) {
        for _ in 0..n {
            self.step();
        }
    }

    fn run_to(&mut self, cycle: u64) {
        while self.cycle < cycle {
            self.step();
        }
    }

    fn send(&mut self, f: Flit) {
        self.peer.send(f);
    }

    fn data(&self, rid: u16, txn: u16, resp: u8, resp_err: u8, dbid: u16, words: [u64; 8]) -> Vec<Flit> {
        [0u8, 2].iter().map(|&id| {
            let h = usize::from(id >> 1) * 4;
            let mut d = [0u64; 4];
            d.copy_from_slice(&words[h..h + 4]);
            Flit { ch: Ch::Dat, src: HN, tgt: rid, txn, opcode: COMP_DATA, resp, dbid, home_nid: HN, data_id: id, resp_err, data: d, ..Default::default() }
        }).collect()
    }

    fn answer(&mut self, f: Flit) {
        let rid = f.src;
        match (f.ch, f.opcode) {
            (Ch::Req, READ_SHARED | READ_CLEAN | READ_NOT_SHARED_DIRTY | READ_UNIQUE) => {
                let g = self.w.golden[usize::try_from((f.addr - BASE) / 64).unwrap()];
                for d in self.data(rid, f.txn, self.read_resp, self.read_err, 5, g) {
                    self.send(d);
                }
            }
            (Ch::Req, CLEAN_UNIQUE) => self.send(rsp(rid, f.txn, COMP, 0b010, 6, self.cu_err)),
            (Ch::Req, MAKE_UNIQUE) => self.send(rsp(rid, f.txn, COMP, 0b110, 6, 0)),
            (Ch::Req, EVICT | CLEAN_SHARED | CLEAN_INVALID) => self.send(rsp(rid, f.txn, COMP, 0, 6, 0)),
            (Ch::Req, WRITE_BACK_FULL | WRITE_CLEAN_FULL | WRITE_EVICT_FULL) => self.send(rsp(rid, f.txn, COMP_DBID_RESP, 0, 7, 0)),
            (Ch::Req, 0x28..=0x2F) => self.send(rsp(rid, f.txn, COMP_DBID_RESP, 0, 8, 0)),
            (Ch::Req, 0x30..=0x39) => {
                self.pend.insert(8, f.clone());
                self.send(rsp(rid, f.txn, DBID_RESP, 0, 8, 0));
            }
            (Ch::Req, DVM_OP) => {
                let dbid = 0x800 + (self.pend.len() as u16);
                self.pend.insert(dbid, f.clone());
                self.send(rsp(rid, f.txn, DBID_RESP, 0, dbid, 0));
            }
            (Ch::Dat, NON_COPY_BACK_WR_DATA) => {
                if let Some(r) = self.pend.remove(&f.txn) {
                    if r.opcode == DVM_OP {
                        self.send(rsp(rid, r.txn, COMP, 0, f.txn, 0));
                    } else {
                        let mut d = Flit { ch: Ch::Dat, src: HN, tgt: rid, txn: r.txn, opcode: COMP_DATA, dbid: 8, home_nid: HN, ..Default::default() };
                        d.data_id = f.data_id;
                        self.send(d);
                    }
                }
            }
            _ => {}
        }
    }

    fn reqs(&self) -> Vec<(u64, Flit)> {
        self.got.iter().filter(|(_, f)| f.ch == Ch::Req).cloned().collect()
    }
}

// ------------------------------------------------------------------------------------------------------------------------------------
// world helpers (public, documented contracts)

#[test]
fn world_tables_hold_the_two_non_snoopable_lines_above_the_snoopable_ones() {
    // `RniCfg` (chi_fabric): "lines own_lo..n_lines and the two non-snoopable lines above them": every per-line table has n_lines + 2 entries
    let w = CWorld::new(3, 5);
    assert_eq!(w.golden.len(), 7);
    assert_eq!(w.st.len(), 3);
    for i in 0..3 {
        assert_eq!((w.st[i].len(), w.data[i].len(), w.xd[i].len()), (7, 7, 7));
    }
    for l in 0..7 {
        assert_eq!(w.golden[l], init_line(l));
        assert!(w.st.iter().all(|s| s[l] == St::I));
    }
    assert_eq!(init_line(2), [0x1000_0010, 0x1000_0011, 0x1000_0012, 0x1000_0013, 0x1000_0014, 0x1000_0015, 0x1000_0016, 0x1000_0017]);
}

#[test]
fn world_ops_log_removes_exactly_the_reported_operations() {
    let mut w = CWorld::new(1, 1);
    for c in [5, 7, 5, 9] {
        w.op(c);
    }
    assert_eq!(w.stats.ops, 4);
    assert_eq!(w.take_ops(4), 0);
    assert_eq!(w.take_ops(5), 2, "operations at edges up to and including 5");
    assert_eq!(w.take_ops(5), 0, "reported operations are removed from the log");
    assert_eq!(w.take_ops(7), 1);
    assert_eq!(w.take_ops(100), 1);
    assert_eq!(w.take_ops(100), 0);
}

#[test]
fn world_error_log_keeps_the_first_fifty_messages() {
    let mut w = CWorld::new(1, 1);
    for i in 0..80u64 {
        w.error(i, format!("m{i}"));
    }
    assert_eq!(w.errors.len(), 50);
    assert_eq!(w.errors[0], "cycle 0: m0");
    assert_eq!(w.errors[49], "cycle 49: m49");
}

#[test]
fn world_reports_come_back_in_cycle_node_sequence_order() {
    use amba::chi::{Ev, Why};
    let ev = |a: u64| Ev::State { node: 1, addr: a, from: St::I, to: St::SC, why: Why::Store };
    let mut w = CWorld::new(1, 1);
    w.report(5, 2, ev(1));
    w.report(5, 1, ev(2));
    w.report(4, 3, ev(3));
    w.report(5, 1, ev(4));
    w.report(9, 1, ev(5));
    let key = |e: &Ev| if let Ev::State { addr, .. } = e { *addr } else { 0 };
    assert_eq!(w.take_reports(8).iter().map(key).collect::<Vec<_>>(), [3, 2, 4, 1], "(cycle, node, report order)");
    assert_eq!(w.take_reports(8).len(), 0);
    assert_eq!(w.take_reports(9).iter().map(key).collect::<Vec<_>>(), [5]);
}

fn put(w: &mut CWorld, rn: usize, line: usize, s: St, data_is_golden: bool) {
    w.st[rn][line] = s;
    w.data[rn][line] = if data_is_golden { w.golden[line] } else { [7; 8] };
}

#[test]
fn world_single_writer_and_dirty_owner_checks() {
    // E.b 4.1: at most one Unique copy and no other valid copy beside it; at most one dirty (UD / SD) copy
    let mut w = CWorld::new(2, 4);
    put(&mut w, 0, 1, St::SD, true);
    put(&mut w, 1, 1, St::SD, true);
    w.touched.push(1);
    w.check_touched(10);
    assert_eq!(w.errors, ["cycle 10: two dirty owners of line 1"]);
    let mut w = CWorld::new(2, 4);
    put(&mut w, 0, 2, St::UC, true);
    put(&mut w, 1, 2, St::UC, true);
    w.touched.push(2);
    w.check_touched(11);
    assert_eq!(w.errors.len(), 1);
    assert!(w.errors[0].starts_with("cycle 11: single-writer violation on line 2"), "{:?}", w.errors);
    let mut w = CWorld::new(2, 4);
    put(&mut w, 0, 3, St::UC, true);
    put(&mut w, 1, 3, St::SC, true);
    w.touched.push(3);
    w.check_touched(12);
    assert_eq!(w.errors.len(), 1, "a Unique copy with another valid copy");
    // legal: Shared copies, one SD beside SCs, a Unique copy alone, UCE needs no data
    let mut w = CWorld::new(3, 4);
    put(&mut w, 0, 0, St::SD, true);
    put(&mut w, 1, 0, St::SC, true);
    put(&mut w, 2, 0, St::SC, true);
    put(&mut w, 0, 1, St::UD, true);
    w.st[1][2] = St::UCE;
    w.touched.extend([0, 1, 2, 0]);
    w.check_touched(13);
    assert!(w.errors.is_empty(), "{:?}", w.errors);
    assert!(w.touched.is_empty());
    // a stale copy
    put(&mut w, 1, 3, St::SC, false);
    w.touched.push(3);
    w.check_touched(14);
    assert!(w.errors[0].contains("stale copy of line 3"), "{:?}", w.errors);
}

// ------------------------------------------------------------------------------------------------------------------------------------
// atomic ordering point (E.b 4.2.5)

fn ref_atomic(opc: u8, old: u64, d: u64, swp: u64, n: usize) -> u64 {
    let bits = 8 * n as u32;
    let mask = if bits == 64 { u64::MAX } else { (1u64 << bits) - 1 };
    let sx = |v: u64| (((v << (64 - bits)) as i64) >> (64 - bits)) as i128;
    match opc {
        0x38 => d,
        0x39 => {
            if old == d {
                swp
            } else {
                old
            }
        }
        _ => match opc & 7 {
            0 => old.wrapping_add(d) & mask,
            1 => old & !d & mask,
            2 => old ^ d,
            3 => old | d,
            4 => if sx(old) >= sx(d) { old } else { d },
            5 => if sx(old) <= sx(d) { old } else { d },
            6 => old.max(d),
            _ => old.min(d),
        },
    }
}

#[test]
fn world_atomic_ordering_point_follows_the_operation_table() {
    let edge = |n: usize| -> Vec<u64> {
        let bits = 8 * n as u32;
        let mask = if bits == 64 { u64::MAX } else { (1u64 << bits) - 1 };
        let top = 1u64 << (bits - 1);
        [0, 1, 2, top - 1, top, top + 1, mask, mask - 1, top >> 1, (top >> 1) | top, top >> 2, 0x5a5a_5a5a_5a5a_5a5a & mask, 0xa5a5_a5a5_a5a5_a5a5 & mask, 0x1234_5678_9abc_def0 & mask, 0x0102_0304_0506_0708 & mask]
            .iter()
            .map(|v| v & mask)
            .collect()
    };
    let mut cases = 0;
    for n in [1usize, 2, 4, 8] {
        let vals = edge(n);
        for opc in (0x28u8..=0x2F).chain(0x30..=0x37).chain([0x38, 0x39]) {
            for off in [n, 64 - n] {
                for (i, &old) in vals.iter().enumerate() {
                    for (j, &d) in vals.iter().enumerate() {
                        let swp = vals[(i + 2 * j + 7) % vals.len()];
                        let mut w = CWorld::new(1, 2);
                        let mut bytes = [0u8; 64];
                        for (k, b) in bytes.iter_mut().enumerate() {
                            *b = (k as u8).wrapping_mul(37).wrapping_add(11);
                        }
                        bytes[off..off + n].copy_from_slice(&old.to_le_bytes()[..n]);
                        for k in 0..8 {
                            w.golden[1][k] = u64::from_le_bytes(bytes[8 * k..8 * k + 8].try_into().unwrap());
                        }
                        let mut operand = d.to_le_bytes()[..n].to_vec();
                        if opc == 0x39 {
                            operand.extend_from_slice(&swp.to_le_bytes()[..n]);
                        }
                        let got = w.atomic_order(1, opc, off, n, &operand);
                        let mut want = bytes;
                        let new = ref_atomic(opc, old, d, swp, n);
                        want[off..off + n].copy_from_slice(&new.to_le_bytes()[..n]);
                        let have: Vec<u8> = w.golden[1].iter().flat_map(|x| x.to_le_bytes()).collect();
                        assert_eq!(got, old.to_le_bytes()[..n].to_vec(), "returned value, opc {opc:#x} n {n} off {off} old {old:#x} d {d:#x}");
                        assert_eq!(have, want.to_vec(), "memory, opc {opc:#x} n {n} off {off} old {old:#x} d {d:#x} swp {swp:#x}");
                        assert_eq!(w.golden[0], init_line(0), "other lines untouched");
                        cases += 1;
                    }
                }
            }
        }
    }
    assert!(cases > 10_000);
}

// ------------------------------------------------------------------------------------------------------------------------------------
// the RN-F: idle, fault arming, atomic faults

#[test]
fn rnf_is_idle_only_when_nothing_is_in_flight() {
    let rn = RnF::new(rcfg(1));
    assert!(rn.idle());
    // a request nobody answers
    let mut p = probe(rcfg(7));
    p.auto = false;
    let mut seen = None;
    for _ in 0..400 {
        p.step();
        if seen.is_none() && p.got.iter().any(|(_, f)| f.ch == Ch::Req) {
            seen = Some(p.cycle);
        }
        if seen.is_some() {
            assert!(!p.rn.idle(), "an unanswered request is in flight (cycle {})", p.cycle);
        }
    }
    assert!(seen.is_some());
    // a DVM operation nobody completes
    let mut c = rcfg(9);
    c.dvm_pct = 100;
    let mut p = probe(c);
    p.auto = false;
    let mut seen = None;
    for _ in 0..400 {
        p.step();
        if seen.is_none() && p.got.iter().any(|(_, f)| f.ch == Ch::Req && f.opcode == DVM_OP) {
            seen = Some(p.cycle);
        }
        if seen.is_some() {
            assert!(!p.rn.idle(), "an unanswered DVMOp is in flight (cycle {})", p.cycle);
        }
    }
    assert!(seen.is_some());
}

/// Run an RN-F that may start a transaction only in the cycle `at` (the run controller's `quiesce_at` gates new work); returns what it sent.
fn gated(seed: u64, fault: u32, work: (u32, u32, u32), at: u64) -> Probe {
    let mut c = rcfg(seed);
    c.fault = fault;
    c.excl_pct = work.0;
    c.atomic_pct = work.1;
    c.dvm_pct = work.2;
    let mut p = probe(c);
    for _ in 0..at + 40 {
        // `rn_issue` runs while `quiesce_at > cyc`: open the gate for the step with cyc == at only
        p.w.quiesce_at = if p.cycle + 1 == at { u64::MAX } else { 0 };
        p.step();
    }
    p
}

#[test]
fn fault_is_armed_at_cycle_fault_at_exactly() {
    // `fault::RET_ON_REQ` (E.b 2.5.3: ReturnNID of a request to the Home): armed from edge FAULT_AT on, consumed by the first request after it
    assert_eq!(FAULT_AT, 2000);
    for seed in 1..6u64 {
        for (at, expect) in [(FAULT_AT - 1, false), (FAULT_AT, true), (FAULT_AT + 1, true)] {
            let p = gated(seed, fault::RET_ON_REQ, (0, 0, 0), at);
            let reqs = p.reqs();
            assert_eq!(reqs.len(), 1, "one request at cycle {at} (seed {seed})");
            assert_eq!(reqs[0].1.ret_nid == SN, expect, "request at {at}, seed {seed}: {:?}", reqs[0].1);
            // the same run without the fault is identical but for ReturnNID
            let q = gated(seed, 0, (0, 0, 0), at);
            let mut f = reqs[0].1.clone();
            f.ret_nid = 0;
            f.ret_txn = 0;
            assert_eq!(q.reqs()[0].1, f);
        }
    }
}

fn atomic_flits(p: &Probe) -> Vec<Flit> {
    p.reqs().into_iter().map(|x| x.1).filter(|f| (0x28..=0x39).contains(&f.opcode)).collect()
}

#[test]
fn atomic_request_fault_misaligns_only_requests_it_can_misalign() {
    // rule ATM-1 (E.b 4.2.5): the address of an atomic is aligned to its data size; the fault adds 1 to the address of the first atomic after FAULT_AT, which is
    // a misalignment only for an operation of more than one byte (a one-byte operation has no alignment): the fault waits for one
    let (mut hit, mut skipped, mut cmp_small, mut cmp_big, mut other_small, mut other_big) = (0, 0, 0, 0, 0, 0);
    for seed in 0..1200u64 {
        let f = atomic_flits(&gated(seed, fault::ATM_ALIGN, (0, 100, 0), FAULT_AT));
        let c = atomic_flits(&gated(seed, 0, (0, 100, 0), FAULT_AT));
        assert_eq!((f.len(), c.len()), (1, 1), "seed {seed}");
        let (f, c) = (&f[0], &c[0]);
        let n_out = 1u64 << c.size;
        let n_in = if c.opcode == 0x39 { n_out / 2 } else { n_out };
        if n_in > 1 {
            assert_eq!(f.addr, c.addr + 1, "seed {seed} opcode {:#x} size {}", c.opcode, c.size);
            assert_ne!(f.addr % n_in, 0, "a misaligned address");
            hit += 1;
            match (c.opcode == 0x39, c.size) {
                (true, 2) => cmp_big += 1,
                (false, 1) => other_big += 1,
                _ => {}
            }
        } else {
            assert_eq!(f, c, "a one-byte atomic cannot be misaligned: the fault is not used (seed {seed})");
            skipped += 1;
            match (c.opcode == 0x39, c.size) {
                (true, 1) => cmp_small += 1,
                (false, 0) => other_small += 1,
                _ => {}
            }
        }
    }
    eprintln!("atm-align: hit {hit} skipped {skipped} compare 1-byte {cmp_small} 2-byte {cmp_big} other 1-byte {other_small} 2-byte {other_big}");
    assert!(cmp_small > 3 && cmp_big > 3 && other_small > 3 && other_big > 3);
}

#[test]
fn atomic_data_fault_adds_the_byte_enable_above_the_window() {
    // rule ATM-3: the byte enables of an atomic's data cover a byte outside its window (the next byte lane of the beat, when there is one)
    let (mut at_top, mut mid, mut last) = (0, 0, 0);
    for seed in 0..4000u64 {
        let data = |p: &Probe| p.got.iter().filter(|(_, f)| f.ch == Ch::Dat && f.opcode == NON_COPY_BACK_WR_DATA).map(|x| x.1.clone()).collect::<Vec<_>>();
        let f = data(&gated(seed, fault::ATM_BE, (0, 100, 0), FAULT_AT));
        let c = data(&gated(seed, 0, (0, 100, 0), FAULT_AT));
        assert_eq!((f.len(), c.len()), (1, 1), "seed {seed}");
        let hi = 63 - c[0].be.leading_zeros() as u64;
        assert_eq!(c[0].be, ((1u64 << (hi + 1)) - 1) & !((1u64 << (hi + 1 - c[0].be.count_ones() as u64)) - 1), "contiguous window");
        let want = if hi + 1 < 32 { c[0].be | 1 << (hi + 1) } else { c[0].be };
        assert_eq!(f[0].be, want, "seed {seed} window ends at lane {hi}");
        match hi {
            31 => last += 1,
            30 => at_top += 1,
            _ => mid += 1,
        }
    }
    eprintln!("atm-be: lane 30 {at_top} lane 31 {last} others {mid}");
    assert!(at_top > 0 && last > 0 && mid > 100);
}

// ------------------------------------------------------------------------------------------------------------------------------------
// real RN-Fs, Home and Subordinate with a pin observer (no RN-I); the run controller is optional

use amba::chi_nodes::{ChiMon, MonCfg};

struct Mini {
    w: CWorld,
    rnfs: Vec<RnF>,
    hn: HnF,
    sn: SnF,
    mon: Option<ChiMon>,
    cycle: u64,
    /// flits that crossed the pins this cycle: (link, sent by the RN / SN end, flit); link = n_rnf is the Home-Subordinate link
    seen: Vec<(usize, bool, Flit)>,
    /// the Home's registered outputs of the previous cycle (FLITPEND of the cycle before a FLITV)
    prev_hn: Vec<LinkOut>,
    /// (cycle, link, channel) of every Home flit driven without FLITPEND in the cycle before
    nopend: Vec<(u64, usize, usize)>,
}

#[derive(Clone)]
struct MiniCfg {
    n_rnf: usize,
    n_lines: usize,
    store_lines: usize,
    issue: u32,
    seed: u64,
    fault: u32,
    work: (u32, u32, u32),
    direct: (u32, u32, u32),
    retry: u32,
    mon: bool,
    ops: u64,
}

impl MiniCfg {
    fn new(seed: u64) -> MiniCfg {
        MiniCfg { n_rnf: 2, n_lines: 6, store_lines: 6, issue: 40, seed, fault: 0, work: (0, 0, 0), direct: (0, 0, 0), retry: 4, mon: false, ops: 200 }
    }
}

fn mini(c: &MiniCfg) -> Mini {
    let w = CWorld::new(c.n_rnf, c.n_lines);
    let rnfs = (0..c.n_rnf)
        .map(|i| RnF::new(RnFCfg { idx: i, n_lines: c.n_lines, store_lines: c.store_lines, issue_pct: c.issue, seed: c.seed * 101 + i as u64, fault: c.fault, excl_pct: c.work.0, atomic_pct: c.work.1, dvm_pct: c.work.2 }))
        .collect();
    let hn = HnF::new(HnFCfg { n_rn: c.n_rnf, n_rnf: c.n_rnf, n_lines: c.n_lines, retry_pct: c.retry, dmt_pct: c.direct.0, dct_pct: c.direct.1, dwt_pct: c.direct.2, fwd_mask: (1 << c.n_rnf) - 1, seed: c.seed * 7919 + 13, fault: c.fault });
    let sn = SnF::new(SnFCfg { n_lines: c.n_lines, seed: c.seed + 5, fault: c.fault });
    let mon = c.mon.then(|| ChiMon::new(MonCfg { n_links: c.n_rnf + 1, ops_target: c.ops, quiet: 100, max_cycles: c.ops * 3000 + 300_000, fault: c.fault, dvm_links: (1 << c.n_rnf) - 1 }));
    Mini { w, rnfs, hn, sn, mon, cycle: 0, seen: Vec::new(), prev_hn: Vec::new(), nopend: Vec::new() }
}

fn through_pins(o: &LinkOut) -> LinkOut {
    use amba::chi_pin::{pack, unpack};
    let mut o = o.clone();
    for c in o.tx.iter_mut().filter(|c| c.v) {
        let ch = c.flit.ch;
        let xd = c.flit.xd;
        c.flit = unpack(ch, &pack(&c.flit));
        c.flit.xd = xd;
    }
    o
}

impl Mini {
    fn step(&mut self) {
        self.cycle += 1;
        let n = self.rnfs.len();
        let rn_out: Vec<LinkOut> = self.rnfs.iter().map(|r| through_pins(&r.out)).collect();
        let hn_out: Vec<LinkOut> = self.hn.out.iter().map(through_pins).collect();
        let sn_out = through_pins(&self.sn.out);
        if !self.prev_hn.is_empty() {
            for (l, o) in hn_out.iter().enumerate() {
                for (c, t) in o.tx.iter().enumerate() {
                    if t.v && !self.prev_hn[l].tx[c].pend {
                        self.nopend.push((self.cycle, l, c));
                    }
                }
            }
        }
        self.seen.clear();
        for (l, o) in rn_out.iter().enumerate() {
            for c in o.tx.iter().filter(|c| c.v) {
                self.seen.push((l, true, c.flit.clone()));
            }
        }
        for (l, o) in hn_out.iter().enumerate() {
            for c in o.tx.iter().filter(|c| c.v) {
                self.seen.push((l, false, c.flit.clone()));
            }
        }
        for c in sn_out.tx.iter().filter(|c| c.v) {
            self.seen.push((n, true, c.flit.clone()));
        }
        let mut ins: Vec<LinkIn> = (0..n).map(|l| LinkIn::from_peer(&rn_out[l])).collect();
        ins.push(LinkIn::from_peer(&sn_out));
        for k in 0..n {
            self.rnfs[k].clock(&mut self.w, true, &LinkIn::from_peer(&hn_out[k]));
        }
        self.hn.clock(&mut self.w, true, &ins);
        self.sn.clock(&mut self.w, true, &LinkIn::from_peer(&hn_out[n]));
        if let Some(m) = self.mon.as_mut() {
            let mut ends: Vec<(LinkOut, LinkOut)> = (0..n).map(|l| (rn_out[l].clone(), hn_out[l].clone())).collect();
            ends.push((hn_out[n].clone(), sn_out.clone()));
            m.clock(&mut self.w, true, &ends, Vec::new(), true);
        }
        self.prev_hn = hn_out;
    }

    fn idle(&self) -> bool {
        self.rnfs.iter().all(RnF::idle) && self.hn.idle() && self.sn.idle()
    }

    /// issue work until cycle `stop`, then drain
    fn run_drain(&mut self, stop: u64, total: u64, mut obs: impl FnMut(&Mini)) {
        while self.cycle < total {
            if self.cycle == stop {
                self.w.quiesce_at = self.cycle;
            }
            self.step();
            obs(self);
        }
    }
}

#[derive(Default, Debug)]
struct Pins {
    retry_acks: u64,
    snoop_resps: u64,
    evict_reqs: u64,
    copyback_data: u64,
    atomic_reqs: u64,
    reqs: u64,
    dvm_reqs: u64,
    excl_reqs: u64,
    golden_changes: u64,
}

fn pins_of(c: &MiniCfg, stop: u64, total: u64) -> (Mini, Pins) {
    let mut m = mini(c);
    let mut p = Pins::default();
    let mut g = m.w.golden.clone();
    let n = c.n_rnf;
    m.run_drain(stop, total, |m| {
        for (l, from_rn, f) in &m.seen {
            if *l >= n {
                continue;
            }
            match (from_rn, f.ch, f.opcode) {
                (false, Ch::Rsp, RETRY_ACK) => p.retry_acks += 1,
                (true, Ch::Rsp, SNP_RESP | SNP_RESP_FWDED) => p.snoop_resps += 1,
                (true, Ch::Dat, SNP_RESP_DATA | SNP_RESP_DATA_FWDED) if f.data_id == 0 => p.snoop_resps += 1,
                (true, Ch::Dat, COPY_BACK_WR_DATA) if f.data_id == 0 => p.copyback_data += 1,
                (true, Ch::Req, op) if f.allow_retry => {
                    p.reqs += 1;
                    if op == EVICT {
                        p.evict_reqs += 1;
                    }
                    if op == DVM_OP {
                        p.dvm_reqs += 1;
                    }
                    if (0x28..=0x39).contains(&op) {
                        p.atomic_reqs += 1;
                    }
                    if f.excl {
                        p.excl_reqs += 1;
                    }
                }
                _ => {}
            }
        }
        for line in 0..c.store_lines.min(c.n_lines) {
            if m.w.golden[line] != g[line] {
                p.golden_changes += 1;
                g[line] = m.w.golden[line];
            }
        }
    });
    (m, p)
}

#[test]
fn statistics_equal_the_counts_taken_at_the_pins() {
    // plain traffic: loads (hits, no pins), stores, evictions / copy-backs, snoops, retries
    let mut tot = [0u64; 6];
    for seed in 0..10u64 {
        let mut c = MiniCfg::new(seed);
        c.n_rnf = 2 + (seed % 2) as usize;
        c.retry = 20;
        c.issue = 30 + (seed % 3) as u32 * 30;
        let (m, p) = pins_of(&c, 8000, 12_000);
        assert!(m.idle() && m.w.errors.is_empty(), "seed {seed}: {:?}", m.w.errors);
        let s = &m.w.stats;
        assert_eq!(s.retries, p.retry_acks, "seed {seed}");
        assert_eq!(s.snoops, p.snoop_resps, "seed {seed}");
        assert_eq!(s.evicts, p.copyback_data + p.evict_reqs, "seed {seed}");
        assert_eq!(s.stores, p.golden_changes, "seed {seed}: every store gives the line fresh data");
        tot[0] += s.retries;
        tot[1] += s.snoops;
        tot[2] += s.evicts;
        tot[3] += s.stores;
    }
    assert!(tot[..4].iter().all(|&t| t > 50), "{tot:?}");
    // loads: with no stores every operation is a hit (no pins) or one request that completes exactly once
    let mut hits = 0;
    for seed in 0..6u64 {
        let mut c = MiniCfg::new(seed + 40);
        c.store_lines = 0;
        c.issue = 60;
        let (m, p) = pins_of(&c, 8000, 12_000);
        assert!(m.idle() && m.w.errors.is_empty());
        assert_eq!(m.w.stats.stores, 0);
        assert_eq!(m.w.stats.loads, m.w.stats.ops - p.reqs, "seed {seed}: loads = operations that sent no request");
        hits += m.w.stats.loads;
    }
    assert!(hits > 100);
    // atomics: one per request, each completes once (AtomicStore with Comp, the others with CompData)
    let mut n = 0;
    for seed in 0..8u64 {
        let mut c = MiniCfg::new(seed + 60);
        c.work = (0, 40, 0);
        c.n_rnf = 2 + (seed % 2) as usize;
        let (m, p) = pins_of(&c, 8000, 12_000);
        assert!(m.idle() && m.w.errors.is_empty(), "seed {seed}: {:?}", m.w.errors);
        assert_eq!(m.w.stats.atomics, p.atomic_reqs, "seed {seed}");
        n += p.atomic_reqs;
    }
    assert!(n > 100);
}

// ------------------------------------------------------------------------------------------------------------------------------------
// the Home against scripted Request Node / Subordinate link ends

struct HProbe {
    w: CWorld,
    hn: HnF,
    rn: Vec<Ep>,
    sn: Ep,
    cycle: u64,
    rn_got: Vec<Vec<(u64, Flit)>>,
    sn_got: Vec<(u64, Flit)>,
    /// the Subordinate answers reads with data and writes with CompDBIDResp
    auto_sn: bool,
    /// the Request Nodes acknowledge CompData, answer snoops (SnpResp, keeping a Shared copy for the Shared-type snoops) and send the operand of an atomic
    auto_rn: bool,
    /// the Subordinate holds its read data (the test sends it)
    sn_hold: bool,
    atomics: std::collections::BTreeMap<(usize, u16), u8>,
}

fn hprobe(n_rn: usize, n_lines: usize, retry: u32, seed: u64, fault: u32) -> HProbe {
    let hn = HnF::new(HnFCfg { n_rn, n_rnf: n_rn, n_lines, retry_pct: retry, dmt_pct: 0, dct_pct: 0, dwt_pct: 0, fwd_mask: 0, seed, fault });
    HProbe {
        w: CWorld::new(n_rn, n_lines),
        hn,
        rn: (0..n_rn).map(|_| Ep::new(&[Ch::Req, Ch::Rsp, Ch::Dat], &[Ch::Rsp, Ch::Dat, Ch::Snp], 2)).collect(),
        sn: Ep::new(&[Ch::Rsp, Ch::Dat], &[Ch::Req, Ch::Dat], 4),
        cycle: 0,
        rn_got: vec![Vec::new(); n_rn],
        sn_got: Vec::new(),
        auto_sn: true,
        auto_rn: true,
        sn_hold: false,
        atomics: Default::default(),
    }
}

fn req(l: usize, txn: u16, opcode: u8, line: usize, excl: bool, ack: bool) -> Flit {
    Flit { ch: Ch::Req, src: 1 + l as u16, tgt: HN, txn, opcode, addr: addr_of(line), size: 6, allow_retry: true, mem_attr: 0b0101, snp_attr: true, exp_ack: ack, excl, ..Default::default() }
}

impl HProbe {
    fn step(&mut self) {
        self.cycle += 1;
        let n = self.rn.len();
        let rn_out: Vec<LinkOut> = self.rn.iter().map(|e| e.out.clone()).collect();
        let sn_out = self.sn.out.clone();
        let hn_out = self.hn.out.clone();
        for l in 0..n {
            self.rn[l].clock(&LinkIn::from_peer(&hn_out[l]), false);
        }
        self.sn.clock(&LinkIn::from_peer(&hn_out[n]), false);
        let mut ins: Vec<LinkIn> = rn_out.iter().map(LinkIn::from_peer).collect();
        ins.push(LinkIn::from_peer(&sn_out));
        self.hn.clock(&mut self.w, true, &ins);
        for l in 0..n {
            for ch in [Ch::Rsp, Ch::Dat, Ch::Snp] {
                while let Some(f) = self.rn[l].pop(ch) {
                    self.rn_got[l].push((self.cycle, f.clone()));
                    if self.auto_rn {
                        self.rn_answer(l, f);
                    }
                }
            }
        }
        for ch in [Ch::Req, Ch::Dat] {
            while let Some(f) = self.sn.pop(ch) {
                self.sn_got.push((self.cycle, f.clone()));
                if self.auto_sn {
                    self.sn_answer(f);
                }
            }
        }
    }

    fn run(&mut self, n: u64) {
        for _ in 0..n {
            self.step();
        }
    }

    fn run_until(&mut self, cycle: u64) {
        while self.cycle < cycle {
            self.step();
        }
    }

    fn rn_send(&mut self, l: usize, f: Flit) {
        if (0x28..=0x39).contains(&f.opcode) {
            self.atomics.insert((l, f.txn), f.opcode);
        }
        self.rn[l].send(f);
    }

    fn sn_data(&mut self, f: &Flit, ids: &[u8]) {
        let line = line_of(f.addr);
        let words = init_line(line);
        for &id in ids {
            let h = usize::from(id >> 1) * 4;
            let mut d = [0u64; 4];
            d.copy_from_slice(&words[h..h + 4]);
            self.sn.send(Flit { ch: Ch::Dat, src: SN, tgt: f.src, txn: f.txn, opcode: COMP_DATA, dbid: f.txn, home_nid: SN, data_id: id, data: d, ..Default::default() });
        }
    }

    fn sn_answer(&mut self, f: Flit) {
        match (f.ch, f.opcode) {
            (Ch::Req, READ_NO_SNP) if !self.sn_hold => self.sn_data(&f, &[0, 2]),
            (Ch::Req, WRITE_NO_SNP_FULL | WRITE_NO_SNP_PTL) => self.sn.send(Flit { ch: Ch::Rsp, src: SN, tgt: HN, txn: f.txn, opcode: COMP_DBID_RESP, dbid: f.txn & 0xF, ..Default::default() }),
            _ => {}
        }
    }

    fn rn_answer(&mut self, l: usize, f: Flit) {
        let id = 1 + l as u16;
        match (f.ch, f.opcode) {
            (Ch::Dat, COMP_DATA) if f.data_id == 0 => self.rn[l].send(Flit { ch: Ch::Rsp, src: id, tgt: HN, txn: f.dbid, opcode: COMP_ACK, ..Default::default() }),
            (Ch::Snp, o) => {
                let keep = matches!(o, SNP_SHARED | SNP_CLEAN | SNP_NOT_SHARED_DIRTY | SNP_ONCE);
                self.rn[l].send(Flit { ch: Ch::Rsp, src: id, tgt: HN, txn: f.txn, opcode: SNP_RESP, resp: u8::from(keep), ..Default::default() });
            }
            (Ch::Rsp, COMP_DBID_RESP) if !self.atomics.contains_key(&(l, f.txn)) => {
                // a copy-back: the line was not held (Resp = I), the data flits carry nothing
                for d in [0u8, 2] {
                    self.rn[l].send(Flit { ch: Ch::Dat, src: id, tgt: HN, txn: f.dbid, opcode: COPY_BACK_WR_DATA, data_id: d, be: 0xFFFF_FFFF, ..Default::default() });
                }
            }
            (Ch::Rsp, DBID_RESP | COMP_DBID_RESP) => {
                // the operand of an atomic: 8 bytes (AtomicStore ADD 0x28) or compare + swap of 8 bytes each (AtomicCompare 0x39) at offset 0 of the line
                if let Some(op) = self.atomics.get(&(l, f.txn)).copied() {
                    let (be, w1) = if op == 0x39 { (0xFFFFu64, 5u64) } else { (0xFFu64, 1) };
                    self.rn[l].send(Flit { ch: Ch::Dat, src: id, tgt: HN, txn: f.dbid, opcode: NON_COPY_BACK_WR_DATA, data_id: 0, be, data: [1, w1, 0, 0], ..Default::default() });
                }
            }
            _ => {}
        }
    }
}

fn answer_read(h: &mut HProbe, line: usize) {
    let f = h.sn_got.iter().map(|x| x.1.clone()).find(|f| f.ch == Ch::Req && f.opcode == READ_NO_SNP && f.addr == addr_of(line)).unwrap_or_else(|| panic!("no read of line {line} at the Subordinate"));
    h.sn_data(&f, &[0, 2]);
}

fn count_rn(h: &HProbe, l: usize, ch: Ch, opcode: u8) -> usize {
    h.rn_got[l].iter().filter(|(_, f)| f.ch == ch && f.opcode == opcode).count()
}

fn sn_reads(h: &HProbe, line: usize) -> usize {
    h.sn_got.iter().filter(|(_, f)| f.ch == Ch::Req && f.opcode == READ_NO_SNP && f.addr == addr_of(line)).count()
}

#[test]
fn home_is_idle_only_with_no_tracker_credit_or_message_outstanding() {
    // a fresh Home owes nothing (no PCrd reservation)
    assert!(hprobe(2, 4, 0, 1, 0).hn.idle());
    // a request whose data the Subordinate never returns keeps the Home busy
    let mut h = hprobe(2, 4, 0, 1, 0);
    h.sn_hold = true;
    h.run(40);
    assert!(h.hn.idle());
    h.rn_send(0, req(0, 5, READ_SHARED, 1, false, true));
    let mut busy = false;
    for _ in 0..300 {
        h.step();
        busy |= h.sn_got.iter().any(|(_, f)| f.ch == Ch::Req && f.opcode == READ_NO_SNP);
        if busy {
            assert!(!h.hn.idle(), "cycle {}", h.cycle);
        }
    }
    assert!(busy);
    // ... and is idle again once the transaction is over
    answer_read(&mut h, 1);
    h.run(200);
    assert!(h.hn.idle());
    assert_eq!(count_rn(&h, 0, Ch::Dat, COMP_DATA), 2);
}

/// Eight reads of link 0 on lines 0..8 that the Subordinate holds; returns the probe after the Home accepted them all.
fn full_home(retry: u32) -> HProbe {
    let mut h = hprobe(3, 16, retry, 1, 0);
    h.sn_hold = true;
    for k in 0..8u16 {
        h.rn_send(0, req(0, k, READ_SHARED, usize::from(k), false, true));
    }
    h.run(300);
    assert_eq!((0..8).map(|l| sn_reads(&h, l)).sum::<usize>(), 8, "eight trackers are busy");
    assert!(h.w.errors.is_empty());
    h
}

fn finish_all(h: &mut HProbe, lines: std::ops::Range<usize>) {
    for l in lines {
        if sn_reads(h, l) > 0 {
            answer_read(h, l);
            h.run(80);
        }
    }
    h.run(300);
}

#[test]
fn home_retries_when_full_grants_when_a_slot_is_free_and_holds_the_slot() {
    // Request Retry (E.b 2.3): a request that finds no tracker gets RetryAck; PCrdGrant is sent when a slot is free and the slot is held for the credit
    let mut h = full_home(0);
    h.rn_send(1, req(1, 100, READ_SHARED, 8, false, true));
    h.run(200);
    assert_eq!(count_rn(&h, 1, Ch::Rsp, RETRY_ACK), 1, "all eight trackers busy: RetryAck");
    assert_eq!(count_rn(&h, 1, Ch::Rsp, PCRD_GRANT), 0, "no credit while there is no free tracker");
    assert!(h.w.errors.is_empty(), "{:?}", h.w.errors);
    assert_eq!(sn_reads(&h, 8), 0);
    // a tracker is freed: one credit
    answer_read(&mut h, 0);
    h.run(150);
    assert_eq!(count_rn(&h, 1, Ch::Rsp, PCRD_GRANT), 1);
    let p = h.rn_got[1].iter().find(|(_, f)| f.ch == Ch::Rsp && f.opcode == PCRD_GRANT).unwrap().1.pcrd;
    assert_eq!(h.rn_got[1].iter().find(|(_, f)| f.ch == Ch::Rsp && f.opcode == RETRY_ACK).unwrap().1.pcrd, p, "the credit has the type of the RetryAck");
    // seven trackers busy + one credit held = full: a request without credit is retried
    h.rn_send(0, req(0, 50, READ_SHARED, 10, false, true));
    h.run(150);
    assert_eq!(count_rn(&h, 0, Ch::Rsp, RETRY_ACK), 1, "the credit holds the slot");
    assert_eq!(sn_reads(&h, 10), 0);
    // the request that uses the credit is accepted
    let mut f = req(1, 101, READ_SHARED, 8, false, true);
    f.allow_retry = false;
    f.pcrd = p;
    h.rn_send(1, f);
    h.run(150);
    assert_eq!(sn_reads(&h, 8), 1, "a credited request is accepted");
    assert!(h.w.errors.is_empty(), "{:?}", h.w.errors);
}

/// Two requests of link 1 are retried and granted (two credits held), the rest of the work is done; returns the probe and the two credit types.
fn two_credits() -> (HProbe, [u8; 2]) {
    let mut h = full_home(0);
    h.rn_send(1, req(1, 100, READ_SHARED, 8, false, true));
    h.rn_send(1, req(1, 101, READ_SHARED, 9, false, true));
    h.run(200);
    assert_eq!(count_rn(&h, 1, Ch::Rsp, RETRY_ACK), 2);
    answer_read(&mut h, 0);
    answer_read(&mut h, 1);
    h.run(300);
    let ps: Vec<u8> = h.rn_got[1].iter().filter(|(_, f)| f.ch == Ch::Rsp && f.opcode == PCRD_GRANT).map(|x| x.1.pcrd).collect();
    assert_eq!(ps.len(), 2, "two credits");
    (h, [ps[0], ps[1]])
}

fn pcrd_return(l: usize, p: u8) -> Flit {
    Flit { ch: Ch::Req, src: 1 + l as u16, tgt: HN, opcode: PCRD_RETURN, pcrd: p, ..Default::default() }
}

#[test]
fn home_takes_back_one_reservation_per_returned_credit() {
    // PCrdReturn gives an unused credit back (E.b 2.3): each one frees one reserved slot, and a Home that still holds a credit is not idle
    let (mut h, ps) = two_credits();
    h.rn_send(1, pcrd_return(1, ps[0]));
    h.run(100);
    finish_all(&mut h, 2..8);
    assert!(!h.hn.idle(), "one credit is still held");
    h.rn_send(1, pcrd_return(1, ps[1]));
    h.run(100);
    assert!(h.hn.idle(), "both credits were returned and every read is done");
}

#[test]
fn home_takes_back_one_reservation_per_credited_request() {
    let (mut h, ps) = two_credits();
    let mut f = req(1, 102, READ_SHARED, 10, false, true);
    f.allow_retry = false;
    f.pcrd = ps[0];
    h.rn_send(1, f);
    h.run(100);
    answer_read(&mut h, 10);
    finish_all(&mut h, 2..8);
    h.run(200);
    assert!(!h.hn.idle(), "the second credit is still held");
    h.rn_send(1, pcrd_return(1, ps[1]));
    h.run(100);
    assert!(h.hn.idle());
}

#[test]
fn home_exclusive_monitor_loses_the_reservation_of_an_evicted_line() {
    // E.b 6.2 / 6.3: an Exclusive Load sets the reservation of its Requester; an Exclusive CleanUnique passes only while it is intact; the eviction (Evict, or a
    // copy-back) of the line by the Requester ends it
    for kind in 0..3 {
        let mut h = hprobe(2, 4, 0, 1, 0);
        h.rn_send(0, req(0, 1, READ_SHARED, 0, true, true));
        h.run(100);
        let d = h.rn_got[0].iter().find(|(_, f)| f.ch == Ch::Dat && f.opcode == COMP_DATA).expect("data").1.clone();
        assert_eq!(d.resp_err, 1, "Exclusive Okay: the reservation is set");
        match kind {
            0 => {} // control: nothing ends the reservation
            1 => h.rn_send(0, req(0, 2, EVICT, 0, false, false)),
            _ => h.rn_send(0, req(0, 2, WRITE_BACK_FULL, 0, false, false)),
        }
        h.run(100);
        h.rn_send(0, req(0, 3, CLEAN_UNIQUE, 0, true, true));
        h.run(150);
        let c = h.rn_got[0].iter().find(|(_, f)| f.ch == Ch::Rsp && f.opcode == COMP && f.txn == 3).unwrap_or_else(|| panic!("kind {kind}: no Comp")).1.clone();
        assert_eq!(c.resp_err, u8::from(kind == 0), "kind {kind}: the Exclusive Store passes only with an intact reservation");
        assert!(h.w.errors.is_empty(), "{:?}", h.w.errors);
    }
}

#[test]
fn home_atomics_end_every_reservation_of_their_line() {
    // E.b 6.2: a store resets the reservations of the line (AtomicStore ADD = REQ opcode 0x28 .. AtomicCompare = 0x39)
    for op in [0x28u8, 0x2c, 0x2f, 0x30, 0x37, 0x38, 0x39] {
        let mut done = false;
        for seed in 0..16u64 {
            let mut h = hprobe(2, 4, 0, seed, 0);
            h.rn_send(0, req(0, 1, READ_SHARED, 0, true, true));
            h.run(100);
            assert_eq!(h.rn_got[0].iter().find(|(_, f)| f.ch == Ch::Dat && f.opcode == COMP_DATA).unwrap().1.resp_err, 1);
            let mut a = req(1, 7, op, 0, false, false);
            a.size = if op == 0x39 { 4 } else { 3 };
            h.rn_send(1, a);
            h.run(400);
            if h.sn_got.iter().any(|(_, f)| f.ch == Ch::Req && f.opcode == op) {
                continue; // a far atomic: the Subordinate would have to execute it (the Home draws near / far)
            }
            assert!(h.hn.idle(), "op {op:#x} seed {seed}: the atomic did not complete");
            h.rn_send(0, req(0, 9, CLEAN_UNIQUE, 0, true, true));
            h.run(200);
            let c = h.rn_got[0].iter().find(|(_, f)| f.ch == Ch::Rsp && f.opcode == COMP && f.txn == 9).unwrap_or_else(|| panic!("op {op:#x}: no Comp")).1.clone();
            assert_eq!(c.resp_err, 0, "op {op:#x} seed {seed}: the reservation of the line is gone");
            assert!(h.w.errors.is_empty(), "{:?}", h.w.errors);
            done = true;
            break;
        }
        assert!(done, "op {op:#x}: no seed with a near atomic");
    }
}

#[test]
fn home_assembles_subordinate_data_beats_in_any_order() {
    // E.b 2.10: a receiver must not rely on the order of the Data packets of a transaction
    let mut h = hprobe(1, 4, 0, 1, 0);
    h.sn_hold = true;
    h.rn_send(0, req(0, 1, READ_SHARED, 3, false, true));
    h.run(100);
    let f = h.sn_got.iter().map(|x| x.1.clone()).find(|f| f.ch == Ch::Req && f.opcode == READ_NO_SNP).unwrap();
    h.sn_data(&f, &[2]);
    h.run(100);
    assert_eq!(count_rn(&h, 0, Ch::Dat, COMP_DATA), 0, "half a line is not a response");
    h.sn_data(&f, &[0]);
    h.run(100);
    let beats: Vec<Flit> = h.rn_got[0].iter().filter(|(_, f)| f.ch == Ch::Dat && f.opcode == COMP_DATA).map(|x| x.1.clone()).collect();
    assert_eq!(beats.len(), 2);
    let want = init_line(3);
    for b in &beats {
        let hh = usize::from(b.data_id >> 1) * 4;
        assert_eq!(b.data, want[hh..hh + 4], "beat {}", b.data_id);
    }
}

#[test]
fn home_snoop_order_is_a_uniform_shuffle() {
    // MISSING_SNOOP skips the first holder of the (shuffled) snoop list: over many runs every one of the three holders is the one skipped
    let mut skipped = [0u32; 4];
    for seed in 0..90u64 {
        let mut h = hprobe(4, 4, 0, seed, fault::MISSING_SNOOP);
        // links 1..=3 share line 0 before the fault is armed
        for l in 1..4usize {
            h.rn_send(l, req(l, 1, READ_SHARED, 0, false, true));
            h.run(150);
        }
        h.run_until(FAULT_AT + 20);
        let cnt = |h: &HProbe| -> Vec<usize> { (0..4).map(|l| count_rn(h, l, Ch::Snp, SNP_UNIQUE) + count_rn(h, l, Ch::Snp, SNP_CLEAN_INVALID)).collect() };
        let before = cnt(&h);
        h.rn_send(0, req(0, 9, READ_UNIQUE, 0, false, true));
        h.run(300);
        let after = cnt(&h);
        let got: Vec<usize> = (0..4).map(|l| after[l] - before[l]).collect();
        assert_eq!(got[0], 0);
        assert_eq!(got.iter().sum::<usize>(), 2, "seed {seed}: two of the three holders are snooped: {got:?}");
        let miss = (1..4).find(|&l| got[l] == 0).unwrap();
        skipped[miss] += 1;
    }
    eprintln!("skipped holder: {skipped:?}");
    assert!(skipped[1..].iter().all(|&n| n >= 15), "{skipped:?}");
}

// ------------------------------------------------------------------------------------------------------------------------------------
// the RN-F against a scripted Home

fn first_req(p: &Probe) -> Option<Flit> {
    p.reqs().into_iter().map(|x| x.1).next()
}

/// a probe whose RN-F starts nothing on its own unless the test opens the gate
fn quiet_probe(c: RnFCfg) -> Probe {
    let mut p = probe(c);
    p.auto = false;
    p
}

fn rn_snoop(txn: u16, opcode: u8, line: usize) -> Flit {
    Flit { ch: Ch::Snp, src: HN, tgt: 1, txn, opcode, addr: addr_of(line), ..Default::default() }
}

#[test]
fn rnf_read_completes_when_both_data_packets_arrived_in_any_order() {
    // E.b 2.10: the receiver of Data must not rely on the Data packets of a transaction arriving in a particular order
    let mut tested = 0;
    for seed in 0..40u64 {
        let mut c = rcfg(seed);
        c.store_lines = 0;
        let mut p = quiet_probe(c);
        p.run(60);
        let Some(r) = first_req(&p) else { continue };
        if !matches!(r.opcode, READ_SHARED | READ_CLEAN | READ_NOT_SHARED_DIRTY) {
            continue;
        }
        p.w.quiesce_at = 0;
        let line = line_of(r.addr);
        let a = [1u64, 2, 3, 4, 5, 6, 7, 8];
        let beats = p.data(1, r.txn, 0b010, 0, 5, a);
        // beat 1 (DataID 2) first
        p.send(beats[1].clone());
        p.run(60);
        assert!(!p.got.iter().any(|(_, f)| f.ch == Ch::Rsp && f.opcode == COMP_ACK), "seed {seed}: no CompAck with half of the data: {:?} {:?}", r, p.got);
        assert_eq!(p.w.st[0][line], St::I);
        p.send(beats[0].clone());
        p.run(60);
        assert!(p.got.iter().any(|(_, f)| f.ch == Ch::Rsp && f.opcode == COMP_ACK && f.txn == 5), "seed {seed}: CompAck after both beats");
        assert_eq!(p.w.st[0][line], St::UC);
        assert_eq!(p.w.data[0][line], a);
        tested += 1;
    }
    assert!(tested >= 3);
}

#[test]
fn rnf_atomic_store_waits_for_its_data_request_when_comp_comes_first() {
    // E.b 2.3.? AtomicStore, separate responses: Comp and DBIDResp may come in either order; the data is sent after DBIDResp
    let mut tested = 0;
    for order in [false, true] {
        for seed in 0..60u64 {
            let mut c = rcfg(seed);
            c.atomic_pct = 100;
            let mut p = quiet_probe(c);
            p.run(60);
            let Some(r) = first_req(&p) else { continue };
            if !(0x28..=0x2F).contains(&r.opcode) {
                continue;
            }
            p.w.quiesce_at = 0;
            let (comp, dbid) = (rsp(1, r.txn, COMP, 0, 8, 0), rsp(1, r.txn, DBID_RESP, 0, 8, 0));
            let (first, second) = if order { (comp, dbid) } else { (dbid, comp) };
            p.send(first);
            p.run(60);
            let data = |p: &Probe| p.got.iter().filter(|(_, f)| f.ch == Ch::Dat && f.opcode == NON_COPY_BACK_WR_DATA).count();
            assert_eq!(data(&p), usize::from(!order), "seed {seed} order {order}: data after DBIDResp only");
            assert!(!p.rn.idle(), "the transaction is not complete");
            p.send(second);
            p.run(60);
            assert_eq!(data(&p), 1, "seed {seed} order {order}");
            assert!(p.rn.idle(), "seed {seed} order {order}: complete after both");
            assert_eq!(p.w.stats.atomics, 1);
            tested += 1;
            break;
        }
    }
    assert_eq!(tested, 2);
}

#[test]
fn rnf_uses_each_granted_credit_once() {
    // E.b 2.3 Request Retry: one resend per RetryAck, with the credit of its PCrdGrant; a second credit is not a second request
    let mut p = quiet_probe(rcfg(3));
    p.run(60);
    let r = first_req(&p).unwrap();
    p.w.quiesce_at = 0;
    let mut ra = rsp(1, r.txn, RETRY_ACK, 0, 0, 0);
    ra.pcrd = 2;
    p.send(ra);
    let mut g = rsp(1, 0, PCRD_GRANT, 0, 0, 0);
    g.pcrd = 2;
    g.txn = 0;
    p.send(g.clone());
    p.send(g);
    p.run(200);
    let again: Vec<Flit> = p.reqs().into_iter().map(|x| x.1).skip(1).collect();
    assert_eq!(again.len(), 1, "one resend");
    assert!(!again[0].allow_retry && again[0].pcrd == 2);
    assert_eq!((again[0].opcode, again[0].addr), (r.opcode, r.addr));
    assert_eq!(p.w.stats.retries, 1);
}

#[test]
fn rnf_stored_words_have_no_unknown_bits() {
    // a store writes known data: the unknown plane of the words it writes is cleared, the other words keep theirs
    let mut tested = 0;
    for seed in 0..60u64 {
        let mut c = rcfg(seed);
        c.n_lines = 1;
        c.store_lines = 1;
        let mut p = quiet_probe(c);
        p.w.st[0][0] = St::UC;
        p.w.data[0][0] = p.w.golden[0];
        p.w.xd[0][0] = [0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88];
        let g0 = p.w.golden[0];
        for _ in 0..80 {
            p.step();
            if p.w.golden[0] != g0 || !p.reqs().is_empty() {
                break;
            }
        }
        if p.w.golden[0] == g0 || p.w.st[0][0] != St::UD {
            continue;
        }
        for k in 0..8 {
            let stored = p.w.golden[0][k] != g0[k];
            assert_eq!(p.w.data[0][0][k] == p.w.golden[0][k], true);
            assert_eq!(p.w.xd[0][0][k], if stored { 0 } else { 0x11 * (k as u64 + 1) }, "seed {seed} word {k}");
        }
        tested += 1;
    }
    assert!(tested >= 5);
}

/// run until `done`, then stop issuing and let what is in flight finish
fn drive(p: &mut Probe, done: impl Fn(&Probe) -> bool) {
    for _ in 0..2000 {
        p.step();
        if done(p) {
            break;
        }
    }
    p.w.quiesce_at = 0;
    p.run(150);
}

#[test]
fn rnf_exclusive_sequences_count_their_outcomes() {
    // E.b 6.3.3: an Exclusive Load (Exclusive Okay sets the local monitor), then the Exclusive Store: local when the line is Unique, an Exclusive CleanUnique when
    // it is Shared; Normal Okay of the CleanUnique, a lost monitor or a lost copy fail the store without changing the line
    let base = || {
        let mut c = rcfg(11);
        c.excl_pct = 100;
        c.n_lines = 1;
        c.store_lines = 1;
        c
    };
    // A: Unique copy, local store
    let mut p = probe(base());
    p.read_resp = 0b010;
    p.read_err = 1;
    let g0 = p.w.golden[0];
    drive(&mut p, |p| p.w.stats.excl_pass >= 1);
    let s = &p.w.stats;
    assert_eq!((s.excl_pass, s.excl_fail, s.stores), (1, 0, 1));
    assert_ne!(p.w.golden[0], g0);
    assert!(p.reqs().iter().all(|(_, f)| f.excl), "only the Exclusive Load went to the Home");
    // I: Shared copy, Exclusive CleanUnique passes
    let mut p = probe(base());
    p.read_resp = 0b001;
    p.read_err = 1;
    p.cu_err = 1;
    drive(&mut p, |p| p.w.stats.excl_pass >= 1);
    let s = &p.w.stats;
    assert_eq!((s.excl_pass, s.excl_fail, s.stores), (1, 0, 1));
    assert!(p.reqs().iter().any(|(_, f)| f.opcode == CLEAN_UNIQUE && f.excl));
    // F: Normal Okay: the store failed
    let mut p = probe(base());
    p.read_resp = 0b001;
    p.read_err = 1;
    p.cu_err = 0;
    let g0 = p.w.golden[0];
    drive(&mut p, |p| p.w.stats.excl_fail >= 1);
    let s = &p.w.stats;
    assert_eq!((s.excl_pass, s.excl_fail, s.stores), (0, 1, 0));
    assert_eq!(p.w.golden[0], g0);
    assert!(p.got.iter().any(|(_, f)| f.ch == Ch::Rsp && f.opcode == COMP_ACK), "the CleanUnique is acknowledged");
    // G: the copy is lost while the CleanUnique is in flight (a manual script: the answer to the CleanUnique is held back)
    let mut p = quiet_probe(base());
    let mut state = 0;
    for _ in 0..800 {
        p.step();
        let reqs = p.reqs();
        match (state, reqs.last()) {
            (0, Some((_, f))) if f.opcode != CLEAN_UNIQUE => {
                let beats = p.data(1, f.txn, 0b001, 1, 5, [9; 8]);
                for b in beats {
                    p.send(b);
                }
                state = 1;
            }
            (1, Some((_, f))) if f.opcode == CLEAN_UNIQUE => {
                p.send(rn_snoop(77, SNP_MAKE_INVALID, 0));
                state = 2;
                p.run(30);
                p.send(rsp(1, f.txn, COMP, 0b010, 6, 1));
                p.w.quiesce_at = 0;
                p.run(100);
                break;
            }
            _ => {}
        }
    }
    assert_eq!(state, 2);
    let s = &p.w.stats;
    assert_eq!((s.excl_pass, s.excl_fail, s.stores), (0, 1, 0), "the monitor was reset by the snoop: the Exclusive Store fails");
    // B: the copy granted with the Exclusive Load is Invalid: the store fails without a transaction and the monitor restarts
    let mut p = probe(base());
    p.read_resp = 0b000;
    p.read_err = 1;
    for _ in 0..600 {
        p.step();
        if p.reqs().len() >= 3 {
            break;
        }
    }
    let flags: Vec<bool> = p.reqs().iter().map(|(_, f)| f.excl).collect();
    assert_eq!(&flags[..3], &[true, false, true], "Exclusive Load, then (the failed store issues nothing) an ordinary operation, then a new Exclusive Load");
    assert_eq!(p.w.stats.excl_fail, 1);
}

#[test]
fn rnf_dvm_snoop_parts_straddling_the_fault_cycle() {
    // DVM-3 fault: the RN-F answers a SnpDVMOp after its first part; a pair whose first part came before the fault was armed is answered after its second part
    let mut c = rcfg(5);
    c.fault = fault::DVM_RESP_EARLY;
    let mut p = quiet_probe(c);
    p.w.quiesce_at = 0;
    let part = |txn: u16, k: u64| Flit { ch: Ch::Snp, src: HN, tgt: 1, txn, opcode: SNP_DVM_OP, addr: k << 3, ..Default::default() };
    let resps = |p: &Probe, txn: u16| p.got.iter().filter(|(_, f)| f.ch == Ch::Rsp && f.opcode == SNP_RESP && f.txn == txn).count();
    p.run_to(FAULT_AT - 50);
    p.send(part(0x35, 0));
    p.run(20);
    assert_eq!(resps(&p, 0x35), 0, "a clean RN-F waits for both parts");
    p.run_to(FAULT_AT + 20);
    p.send(part(0x35, 1));
    p.run(30);
    assert_eq!(resps(&p, 0x35), 1, "answered after the second part");
    p.send(part(0x35, 0));
    p.run(30);
    assert_eq!(resps(&p, 0x35), 2, "the armed fault answers after the first part of the next SnpDVMOp of that TxnID");
    p.send(part(0x35, 1));
    p.run(30);
    assert_eq!(resps(&p, 0x35), 2, "and drops the second part");
}

#[test]
fn rnf_copyback_data_carries_the_unknown_plane_of_what_it_sends() {
    // a WriteEvictFull answered after a snoop changed the line: CopyBackWrData_SC carries the data (and its unknown bits), CopyBackWrData_I carries nothing
    let x = [0x10u64, 0x20, 0x30, 0x40, 0x50, 0x60, 0x70, 0x80];
    let mut tested = [0, 0];
    for seed in 0..80u64 {
        for to_sc in [false, true] {
            let mut c = rcfg(seed);
            c.n_lines = 1;
            c.store_lines = 0;
            let mut p = quiet_probe(c);
            p.w.st[0][0] = St::UC;
            p.w.data[0][0] = p.w.golden[0];
            p.w.xd[0][0] = x;
            p.run(200);
            let Some((_, r)) = p.reqs().into_iter().find(|(_, f)| f.opcode == WRITE_EVICT_FULL || f.opcode == WRITE_CLEAN_FULL || f.opcode == WRITE_BACK_FULL) else { continue };
            if r.opcode != WRITE_EVICT_FULL {
                continue;
            }
            p.w.quiesce_at = 0;
            p.w.st[0][0] = if to_sc { St::SC } else { St::I };
            p.send(rsp(1, r.txn, COMP_DBID_RESP, 0, 7, 0));
            p.run(60);
            let d: Vec<Flit> = p.got.iter().filter(|(_, f)| f.ch == Ch::Dat && f.opcode == COPY_BACK_WR_DATA).map(|x| x.1.clone()).collect();
            assert_eq!(d.len(), 2, "seed {seed}");
            for f in &d {
                let h = usize::from(f.data_id >> 1) * 4;
                if to_sc {
                    assert_eq!(f.resp, 0b001);
                    assert_eq!(f.data, p.w.golden[0][h..h + 4], "data of the Shared Clean copy");
                    assert_eq!(f.xd, x[h..h + 4], "its unknown plane");
                } else {
                    assert_eq!(f.resp, 0);
                    assert_eq!((f.data, f.xd), ([0; 4], [0; 4]), "CopyBackWrData_I carries no data");
                }
            }
            tested[usize::from(to_sc)] += 1;
        }
    }
    assert!(tested[0] > 0 && tested[1] > 0, "{tested:?}");
}

#[test]
fn rnf_completion_report_carries_resp_of_the_response() {
    // `Why::Req { resp }`: Resp[2:0] of the completion response, including bit 0
    use amba::chi::{Ev, Why};
    let mut tested = 0;
    for seed in 0..80u64 {
        let mut c = rcfg(seed);
        c.n_lines = 1;
        c.store_lines = 1;
        let mut p = quiet_probe(c);
        p.w.st[0][0] = St::SC;
        p.w.data[0][0] = p.w.golden[0];
        p.run(100);
        let Some((_, r)) = p.reqs().into_iter().next() else { continue };
        if r.opcode != CLEAN_UNIQUE {
            continue;
        }
        p.w.quiesce_at = 0;
        p.w.take_reports(u64::MAX);
        p.send(rsp(1, r.txn, COMP, 0b011, 6, 0));
        p.run(60);
        let rep = p.w.take_reports(u64::MAX);
        let got: Vec<u8> = rep.iter().filter_map(|e| if let Ev::State { why: Why::Req { opc, resp }, .. } = e { (*opc == CLEAN_UNIQUE).then_some(*resp) } else { None }).collect();
        assert_eq!(got, [0b011], "seed {seed}");
        tested += 1;
        if tested >= 3 {
            break;
        }
    }
    assert!(tested >= 1);
}

#[test]
fn rnf_dirty_owner_split_of_a_shared_forwarding_snoop() {
    // a dirty owner answers SnpSharedFwd either by passing the dirty line to the Home (CompData_SC to the Requester) or to the Requester (CompData_SD_PD): the
    // choice is a 50 % draw (draw < 50 = Home)
    let mut found = None;
    for seed in 0..400_000u64 {
        let mut r = amba::Rng::new(seed);
        let d1 = r.below(3);
        let d2 = r.below(100);
        let d3 = r.below(100);
        if d1 != 0 && d2 < 85 && d3 == 50 {
            found = Some((seed, d1));
            break;
        }
    }
    let (seed, d1) = found.expect("a seed with the draw at the boundary");
    let mut c = rcfg(seed);
    c.n_lines = 1;
    c.store_lines = 1;
    let mut p = quiet_probe(c);
    p.w.quiesce_at = 0;
    p.w.st[0][0] = St::UD;
    p.w.data[0][0] = p.w.golden[0];
    let mut s = rn_snoop(7, SNP_SHARED_FWD, 0);
    s.fwd_nid = 2;
    s.fwd_txn = 0x33;
    p.send(s);
    p.run(80);
    let cd: Vec<Flit> = p.got.iter().filter(|(_, f)| f.ch == Ch::Dat && f.opcode == COMP_DATA).map(|x| x.1.clone()).collect();
    assert_eq!(cd.len(), 2, "seed {seed} (to = {})", ["SD", "SC", "I"][d1 as usize]);
    // draw 50 is not < 50: the dirty data goes to the Requester (CompData_SD_PD = 0b111), not to the Home
    assert_eq!(cd[0].resp, 0b111);
}

#[test]
fn rnf_snoop_marks_the_line_for_the_state_check() {
    // `CWorld::touched` lists the lines whose state changed since the last check: a snoop that changes a cache state is among them, forwarding or not
    let mut seen = [0, 0];
    for seed in 0..60u64 {
        for (opc, is_fwd) in [(SNP_UNIQUE, false), (SNP_UNIQUE_FWD, true)] {
            let mut c = rcfg(seed);
            c.n_lines = 2;
            c.store_lines = 2;
            let mut p = quiet_probe(c);
            p.w.quiesce_at = 0;
            p.w.st[0][1] = St::UC;
            p.w.data[0][1] = p.w.golden[1];
            let mut s = rn_snoop(9, opc, 1);
            s.fwd_nid = 2;
            s.fwd_txn = 0x44;
            p.send(s);
            p.run(60);
            let forwarded = p.got.iter().any(|(_, f)| f.ch == Ch::Dat && f.opcode == COMP_DATA);
            assert_eq!(forwarded, is_fwd && forwarded, "only the forwarding snoop forwards");
            if is_fwd && !forwarded {
                continue; // the 15 % that do not forward
            }
            assert_eq!(p.w.st[0][1], St::I);
            assert!(p.w.touched.contains(&1), "seed {seed} fwd {is_fwd}: state changed but the line is not marked");
            seen[usize::from(is_fwd)] += 1;
        }
    }
    assert!(seen[0] > 0 && seen[1] > 0, "{seen:?}");
}

#[test]
fn rnf_partial_store_masks_are_never_empty_or_full() {
    // `rand_mask`: the mask of a partial store is the AND of two random bytes, redrawn when it is 0 or 0xFF (a full-line store is a separate decision)
    let (mut m254, mut m255) = (None, None);
    for seed in 0..3_000_000u64 {
        let mut r = amba::Rng::new(seed);
        let (_p, line, rr) = (r.below(100), r.below(4), r.below(100));
        if !(38..62).contains(&rr) || line >= 4 {
            continue;
        }
        let m = r.below(256) & r.below(256);
        if m == 254 && m254.is_none() {
            m254 = Some(seed);
        }
        if m == 255 && m255.is_none() {
            m255 = Some(seed);
        }
        if m254.is_some() && m255.is_some() {
            break;
        }
    }
    let (m254, m255) = (m254.expect("seed with first mask 0xFE"), m255.expect("seed with first mask 0xFF"));
    for (seed, first) in [(m254, 254u8), (m255, 255)] {
        let mut p = probe(rcfg(seed));
        let g0 = p.w.golden.clone();
        for _ in 0..200 {
            p.step();
            if p.w.stats.stores > 0 {
                break;
            }
        }
        assert_eq!(p.w.stats.stores, 1);
        let changed: u8 = (0..4).flat_map(|l| (0..8).map(move |k| (l, k))).filter(|&(l, k)| p.w.golden[l][k] != g0[l][k]).fold(0, |m, (_, k)| m | 1 << k);
        assert_ne!(changed, 0xFF, "a partial store never writes the whole line (first draw {first:#x})");
        if first == 254 {
            assert_eq!(changed, 0xFE);
        }
    }
}


#[test]
fn rnf_transaction_ids_wrap_at_1024_and_a_response_with_txnid_1023_is_an_ordinary_one() {
    // RN-F TxnIDs of ordinary requests run 0..=0x3FF (DVMOps use 0x400 and up): a Comp / CompDBIDResp with TxnID 0x3FF completes its request
    let mut c = MiniCfg::new(5);
    c.issue = 100;
    c.n_lines = 6;
    c.retry = 4;
    let mut m = mini(&c);
    let mut hit = 0;
    m.run_drain(80_000, 95_000, |m| {
        for (l, from_rn, f) in &m.seen {
            if !*from_rn && *l < 2 && f.ch == Ch::Rsp && f.txn == 1023 && matches!(f.opcode, COMP | COMP_DBID_RESP) {
                hit += 1;
            }
        }
    });
    assert!(hit > 0, "the run never answered a request of TxnID 0x3FF with a response on RSP");
    assert!(m.idle(), "an RN-F still waits for a response");
    assert!(m.w.errors.is_empty(), "{:?}", m.w.errors);
}

#[test]
fn eight_request_nodes_fill_the_home_and_stay_coherent() {
    // eight RN-Fs saturate the eight trackers of the Home: Request Retry and PCrdGrant under load, and every RN-F (bit 7 of the directory) is snooped
    let mut c = MiniCfg::new(7);
    c.n_rnf = 8;
    c.n_lines = 4;
    c.store_lines = 4;
    c.issue = 100;
    c.retry = 0;
    c.mon = true;
    c.ops = 1200;
    let mut m = mini(&c);
    let cap = c.ops * 4000 + 400_000;
    let mut per_rn = [0u64; 8];
    while !m.mon.as_ref().unwrap().done() && m.cycle < cap {
        m.step();
        for (l, from_rn, f) in &m.seen {
            if *from_rn && *l < 8 && f.ch == Ch::Rsp && matches!(f.opcode, SNP_RESP | SNP_RESP_FWDED) || *from_rn && *l < 8 && f.ch == Ch::Dat && f.opcode == SNP_RESP_DATA {
                per_rn[*l] += 1;
            }
        }
    }
    let mon = m.mon.as_ref().unwrap();
    assert!(mon.done() && mon.stalled.is_none(), "{:?}", mon.stalled);
    assert_eq!(mon.violations(&m.w), 0, "{:?} {:?}", m.w.errors.iter().take(3).collect::<Vec<_>>(), mon.ck.violations.iter().take(3).map(|v| v.to_string()).collect::<Vec<_>>());
    assert!(m.w.stats.retries > 20, "the Home is full: {:?}", m.w.stats);
    assert!(per_rn.iter().all(|&n| n > 10), "every RN-F is snooped: {per_rn:?}");
}

#[test]
fn flitpend_fault_reaches_a_system_with_one_request_node() {
    // the fault drives one DAT flit to RN-F 0 without FLITPEND in the cycle before (rule LNK-8); it is injected whenever there is an RN-F link
    for n_rnf in [1usize, 2] {
        let mut c = MiniCfg::new(4);
        c.n_rnf = n_rnf;
        c.fault = fault::NO_FLITPEND;
        c.issue = 60;
        let mut m = mini(&c);
        for _ in 0..8000 {
            m.step();
        }
        let dat = Ch::Dat as usize;
        let bad: Vec<_> = m.nopend.iter().filter(|x| x.2 == dat).collect();
        assert_eq!(bad.len(), 1, "{n_rnf} RN-Fs: {:?}", m.nopend);
        assert!(bad[0].0 > FAULT_AT && bad[0].1 == 0);
        assert!(m.nopend.iter().all(|x| x.2 == dat), "{:?}", m.nopend);
        // without the fault every flit follows a FLITPEND
        let mut c = MiniCfg::new(4);
        c.n_rnf = n_rnf;
        c.issue = 60;
        let mut m = mini(&c);
        for _ in 0..8000 {
            m.step();
        }
        assert!(m.nopend.is_empty(), "{:?}", m.nopend);
    }
}

#[test]
fn dvm_sync_completion_fault_is_code_26() {
    // fault 26: the Home (MN) completes a DVMOp(Sync) before its snoop responses are in (rule DVM-5); 99 is no fault
    for (code, expect) in [(0u32, false), (fault::DVM_COMP_EARLY, true), (99, false)] {
        let mut c = MiniCfg::new(6);
        c.n_rnf = 3;
        c.work = (0, 0, 40);
        c.fault = code;
        c.issue = 60;
        c.mon = true;
        c.ops = 2500;
        let mut m = mini(&c);
        for _ in 0..60_000 {
            m.step();
            if m.mon.as_ref().unwrap().done() {
                break;
            }
        }
        let v: Vec<String> = m.mon.as_ref().unwrap().ck.violations.iter().map(|v| v.to_string()).collect();
        assert_eq!(v.iter().any(|s| s.contains("DVM-5")), expect, "fault {code}: {v:?}");
    }
}

#[test]
fn work_percentages_of_one_percent_still_start_work() {
    // `excl_pct` / `atomic_pct` / `dvm_pct` are percentages of the operations: 1 % of ~20000 operations is not none
    let mut c = MiniCfg::new(3);
    c.issue = 100;
    c.work = (1, 1, 1);
    c.n_rnf = 3;
    let (m, p) = pins_of(&c, 60_000, 70_000);
    assert!(m.idle() && m.w.errors.is_empty(), "{:?}", m.w.errors);
    eprintln!("1% work: {p:?} stats {:?}", m.w.stats);
    assert!(p.dvm_reqs > 5, "{p:?}");
    assert!(p.atomic_reqs > 5, "{p:?}");
    assert!(p.excl_reqs > 5, "{p:?}");
}
