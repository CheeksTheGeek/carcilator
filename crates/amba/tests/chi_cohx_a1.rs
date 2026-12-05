// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Survivor triage of `chi_nodes.rs` (group A1: `CWorld`, the RN-F, the Home's begin / request path), IHI0050 E.b.
//!
//! Every test has an oracle that does not read the model's own bookkeeping: counts taken from the flits that cross the pins, the golden memory, the documented
//! contracts of the public `CWorld` helpers, the atomic operation table of E.b 4.2.5, the L-credit / PCrd rules of E.b chapter 2 and 13.
#![allow(clippy::too_many_arguments, dead_code)]

use amba::chi::op::*;
use amba::chi::{Ch, Flit, St};
use amba::chi_link::{Ep, LinkIn, LinkOut};
use amba::chi_nodes::*;
use amba::chi_pin::{pack, unpack};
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
        [0, 1, 2, top - 1, top, top + 1, mask, mask - 1, 0x5a5a_5a5a_5a5a_5a5a & mask, 0xa5a5_a5a5_a5a5_a5a5 & mask, 0x1234_5678_9abc_def0 & mask, 0x0102_0304_0506_0708 & mask]
            .iter()
            .map(|v| v & mask)
            .collect()
    };
    let mut cases = 0;
    for n in [1usize, 2, 4, 8] {
        let vals = edge(n);
        for opc in (0x28u8..=0x2F).chain(0x30..=0x37).chain([0x38, 0x39]) {
            for off in [0usize, n, 64 - n, 32 & !(n - 1)] {
                for (i, &old) in vals.iter().enumerate() {
                    for &d in [vals[i], vals[(i + 3) % vals.len()], vals[(i + 5) % vals.len()]].iter() {
                        let swp = vals[(i + 7) % vals.len()];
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
        if seen.is_none() && p.got.iter().any(|(_, f)| f.opcode == DVM_OP) {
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
