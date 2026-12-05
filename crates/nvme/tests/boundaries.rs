// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Boundary tests of the numeric limits of the checker (every `lim("name", ..)` hook): the value at the limit is legal, one beyond it
//! raises exactly the rule. They feed the checker register and memory events directly (no controller), so each limit is tested in isolation;
//! the mutation run (`tools/nvme/mutate.sh`) shifts every limit by +1 / -1 and expects one of these tests to fail.

use nvme::checker::{Checker, Rule};
use nvme::cmd::{Cqe, Sqe};
use nvme::regs::*;

const ASQ_B: u64 = 0x10_0000;
const ACQ_B: u64 = 0x12_0000;
const IOSQ_B: u64 = 0x14_0000;
const IOCQ_B: u64 = 0x16_0000;
const BUF: u64 = 0x20_0000;
const N: u16 = 16;

struct H {
    c: Checker,
    tail: u16,
    cq_seen: u16,
    phase: bool,
    cid: u16,
    io_tail: u16,
    io_seen: u16,
    io_phase: bool,
    dstrd: u8,
}

fn cap(mqes: u16, mpsmin: u8, mpsmax: u8) -> Cap {
    Cap { mqes, cqr: true, ams: 0, to: 1, dstrd: 1, nssrs: false, css: 1, mpsmin, mpsmax, cmbs: false, pmrs: false, crms: 1 }
}

impl H {
    fn new() -> H {
        H::with(cap(63, 0, 4), N, 0)
    }

    /// Enable the controller with the given CAP, admin queue entries and CC.MPS (relative to nothing: absolute).
    fn with(cap: Cap, entries: u16, mps: u32) -> H {
        let mut c = Checker::new();
        c.msix = true;
        c.vectors = 4;
        let v = cap.encode();
        c.rd(0, v as u32);
        c.rd(4, (v >> 32) as u32);
        c.rd(VS, 0x0002_0100);
        c.wr(AQA, (entries as u32 - 1) << 16 | (entries as u32 - 1));
        c.wr(ASQ, ASQ_B as u32);
        c.wr(ASQ + 4, 0);
        c.wr(ACQ, ACQ_B as u32);
        c.wr(ACQ + 4, 0);
        c.wr(CC, cc::build(true, 0, mps, 0, 0, 6, 4));
        c.rd(CSTS, 1);
        H { c, tail: 0, cq_seen: 0, phase: true, cid: 1, io_tail: 0, io_seen: 0, io_phase: true, dstrd: cap.dstrd }
    }

    fn rules(&self) -> Vec<&'static str> {
        self.c.rules().iter().map(|r| r.id()).collect()
    }

    fn clear(&mut self) {
        self.c.viol.clear();
    }

    fn submit(&mut self, mut s: Sqe) -> u16 {
        s.cid = self.cid;
        self.cid += 1;
        self.c.mem_wr(ASQ_B + self.tail as u64 * 64, &s.to_bytes());
        self.tail = (self.tail + 1) % N;
        self.c.wr(sq_tail_db(0, self.dstrd), self.tail as u32);
        s.cid
    }

    fn complete(&mut self, cid: u16, st: Status, dw0: u32) {
        let e = Cqe { dw0, dw1: 0, sqhd: self.tail, sqid: 0, cid, phase: self.phase, status: Some(st) };
        self.c.mem_rd(ACQ_B + self.cq_seen as u64 * 16, &e.to_bytes());
        self.cq_seen += 1;
        if self.cq_seen == N {
            self.cq_seen = 0;
            self.phase = !self.phase;
        }
    }

    fn admin_ok(&mut self, s: Sqe, dw0: u32) -> u16 {
        let cid = self.submit(s);
        self.complete(cid, Status::SUCCESS, dw0);
        self.c.wr(cq_head_db(0, self.dstrd), self.cq_seen as u32);
        cid
    }

    fn identify(&mut self, cns: u8, nsid: u32, data: &[u8]) {
        let mut s = Sqe::new(aop::IDENTIFY, 0, nsid);
        s.cdw10 = cns as u32;
        s.prp1 = BUF;
        self.admin_ok(s, 0);
        self.c.mem_rd(BUF, data);
    }

    fn identify_ctrl(&mut self, mdts: u8, aerl: u8, oncs: u16) {
        let mut d = vec![0u8; 4096];
        d[77] = mdts;
        d[111] = 1;
        d[259] = aerl;
        d[512] = 0x66;
        d[513] = 0x44;
        d[516] = 2;
        d[520..522].copy_from_slice(&oncs.to_le_bytes());
        self.identify(1, 0, &d);
    }

    fn identify_ns(&mut self, nsze: u64, lbads: u8) {
        let mut d = vec![0u8; 4096];
        d[0..8].copy_from_slice(&nsze.to_le_bytes());
        d[128 + 2] = lbads;
        self.identify(0, 1, &d);
    }

    fn num_queues(&mut self, n: u16) {
        let mut s = Sqe::new(aop::SET_FEATURES, 0, 0);
        s.cdw10 = fid::NUM_QUEUES as u32;
        s.cdw11 = (n as u32 - 1) | (n as u32 - 1) << 16;
        self.admin_ok(s, (n as u32 - 1) | (n as u32 - 1) << 16);
    }

    fn create_cq(&mut self, qid: u16, qsize0: u16, iv: u16, ok: bool) -> u16 {
        let mut s = Sqe::new(aop::CREATE_IOCQ, 0, 0);
        s.prp1 = IOCQ_B;
        s.cdw10 = qid as u32 | (qsize0 as u32) << 16;
        s.cdw11 = 1 | 1 << 1 | (iv as u32) << 16;
        let cid = self.submit(s);
        self.complete(cid, if ok { Status::SUCCESS } else { Status::INVALID_QSIZE }, 0);
        self.c.wr(cq_head_db(0, self.dstrd), self.cq_seen as u32);
        cid
    }

    fn create_sq(&mut self, qid: u16, cqid: u16, qsize0: u16) {
        let mut s = Sqe::new(aop::CREATE_IOSQ, 0, 0);
        s.prp1 = IOSQ_B;
        s.cdw10 = qid as u32 | (qsize0 as u32) << 16;
        s.cdw11 = 1 | (cqid as u32) << 16;
        self.admin_ok(s, 0);
    }

    /// A controller with one I/O queue pair (identifiers 1) and Identify data read.
    fn with_io(mdts: u8, oncs: u16, nsze: u64) -> H {
        let mut h = H::new();
        h.identify_ctrl(mdts, 3, oncs);
        h.identify_ns(nsze, 9);
        h.num_queues(4);
        h.create_cq(1, 15, 1, true);
        h.create_sq(1, 1, 15);
        h.clear();
        h
    }

    fn io(&mut self, s: Sqe) {
        let mut s = s;
        s.cid = self.cid;
        self.cid += 1;
        self.c.mem_wr(IOSQ_B + self.io_tail as u64 * 64, &s.to_bytes());
        self.io_tail = (self.io_tail + 1) % 16;
        self.c.wr(sq_tail_db(1, self.dstrd), self.io_tail as u32);
    }

    fn io_cqe(&mut self, cid: u16, sqhd: u16) {
        let e = Cqe { dw0: 0, dw1: 0, sqhd, sqid: 1, cid, phase: self.io_phase, status: Some(Status::SUCCESS) };
        self.c.mem_rd(IOCQ_B + self.io_seen as u64 * 16, &e.to_bytes());
        self.io_seen = (self.io_seen + 1) % 16;
        if self.io_seen == 0 {
            self.io_phase = !self.io_phase;
        }
    }
}

fn rw(opc: u8, slba: u64, nlb: u32) -> Sqe {
    let mut s = Sqe::new(opc, 0, 1);
    s.cdw10 = slba as u32;
    s.cdw11 = (slba >> 32) as u32;
    s.cdw12 = nlb - 1;
    s.prp1 = BUF + 0x10_0000;
    s.prp2 = 0;
    s
}

fn at(c: &mut Checker, t: u64) {
    c.set_time(t);
}

#[test]
fn cap_mqes_of_one_is_legal_zero_is_not() {
    for (mqes, bad) in [(1u16, false), (0, true)] {
        let mut c = Checker::new();
        let v = cap(mqes, 0, 4).encode();
        c.rd(0, v as u32);
        c.rd(4, (v >> 32) as u32);
        assert_eq!(c.rules().contains(&Rule::CapSanity), bad, "MQES {mqes}");
    }
}

#[test]
fn rdy_may_take_the_whole_window_plus_the_settle_margin() {
    // CAP.TO = 1 unit = 2048 clocks, margin 64 clocks (defined here)
    for (dt, bad) in [(2048 + 64, false), (2048 + 65, true)] {
        let mut c = Checker::new();
        let v = cap(63, 0, 4).encode();
        c.rd(0, v as u32);
        c.rd(4, (v >> 32) as u32);
        c.wr(AQA, 0x000f_000f);
        c.wr(ASQ, ASQ_B as u32);
        c.wr(ACQ, ACQ_B as u32);
        at(&mut c, 100);
        c.wr(CC, cc::build(true, 0, 0, 0, 0, 6, 4));
        at(&mut c, 100 + dt);
        c.rd(CSTS, 0);
        assert_eq!(c.rules().contains(&Rule::RdyWithinTo), bad, "delay {dt}");
    }
}

#[test]
fn admin_queue_of_two_entries_is_legal_one_is_not() {
    for (n, bad) in [(2u16, false), (1, true)] {
        let mut c = Checker::new();
        c.wr(AQA, (n as u32 - 1) << 16 | (n as u32 - 1));
        c.wr(ASQ, ASQ_B as u32);
        c.wr(ACQ, ACQ_B as u32);
        c.wr(CC, cc::build(true, 0, 0, 0, 0, 6, 4));
        assert_eq!(c.rules().contains(&Rule::AdminQueueSize), bad, "{n} entries");
    }
}

#[test]
fn memory_page_size_between_min_and_max_is_legal() {
    // MPSMIN 1, MPSMAX 4: MPS 1 and 4 legal, 0 and 5 not (the admin queues are 128 KiB aligned for every value)
    for (mps, bad) in [(0u32, true), (1, false), (4, false), (5, true)] {
        let h = H::with(cap(63, 1, 4), N, mps);
        assert_eq!(h.c.rules().contains(&Rule::MpsRange), bad, "MPS {mps}");
    }
}

#[test]
fn sq_tail_doorbell_below_the_queue_size_is_legal() {
    let mut h = H::new();
    let mut s = Sqe::new(aop::IDENTIFY, 5, 0);
    s.prp1 = BUF;
    s.cdw10 = 1;
    h.c.mem_wr(ASQ_B, &s.to_bytes());
    h.c.wr(sq_tail_db(0, h.dstrd), N as u32 - 1);
    assert!(!h.rules().contains(&"NVME-D1"));
    h.c.wr(sq_tail_db(0, h.dstrd), N as u32);
    assert!(h.rules().contains(&"NVME-D1"));
}

#[test]
fn sq_may_hold_size_minus_one_entries() {
    // 15 new entries on a 16 entry queue are legal; the 16th (tail reaching head) is a full queue overflow
    let mut h = H::new();
    for _ in 0..15 {
        let mut s = Sqe::new(aop::GET_FEATURES, 0, 0);
        s.cdw10 = fid::VOLATILE_WC as u32;
        h.submit(s);
    }
    assert_eq!(h.rules(), Vec::<&str>::new());
    let mut s = Sqe::new(aop::GET_FEATURES, 0, 0);
    s.cdw10 = fid::VOLATILE_WC as u32;
    h.submit(s);
    assert_eq!(h.rules(), vec!["NVME-D2"]);
}

#[test]
fn cq_head_doorbell_range_and_seen_entries() {
    // an entry is seen posted: the head may move by one, not two; the value size is out of range
    let mut h = H::new();
    let cid = h.submit({
        let mut s = Sqe::new(aop::GET_FEATURES, 0, 0);
        s.cdw10 = fid::VOLATILE_WC as u32;
        s
    });
    h.complete(cid, Status::SUCCESS, 1);
    h.c.wr(cq_head_db(0, h.dstrd), 1);
    assert_eq!(h.rules(), Vec::<&str>::new());
    h.c.wr(cq_head_db(0, h.dstrd), 2);
    assert_eq!(h.rules(), vec!["NVME-D4"]);
    h.clear();
    h.c.wr(cq_head_db(0, h.dstrd), N as u32);
    assert_eq!(h.rules(), vec!["NVME-D3"]);
}

#[test]
fn queue_size_between_two_and_mqes_plus_one_is_legal() {
    for (q, bad) in [(0u16, true), (1, false), (63, false), (64, true)] {
        let mut h = H::new();
        h.num_queues(4);
        h.clear();
        h.create_cq(1, q, 1, !bad);
        assert_eq!(h.rules().contains(&"NVME-Q5"), bad, "QSIZE {q}");
    }
}

#[test]
fn queue_identifier_up_to_the_allocated_count_is_legal() {
    for (qid, bad) in [(0u16, true), (1, false), (4, false), (5, true)] {
        let mut h = H::new();
        h.num_queues(4);
        h.clear();
        h.create_cq(qid, 15, 1, !bad);
        assert_eq!(h.rules().contains(&"NVME-Q6"), bad, "QID {qid}");
    }
}

#[test]
fn interrupt_vector_below_the_vector_count_is_legal() {
    for (iv, bad) in [(3u16, false), (4, true)] {
        let mut h = H::new();
        h.num_queues(4);
        h.clear();
        h.create_cq(1, 15, iv, !bad);
        assert_eq!(h.rules().contains(&"NVME-Q10"), bad, "IV {iv}");
    }
}

#[test]
fn async_event_requests_up_to_aerl_plus_one_are_legal() {
    let mut h = H::new();
    h.identify_ctrl(3, 3, 0x0d);
    h.clear();
    for _ in 0..4 {
        h.submit(Sqe::new(aop::ASYNC_EVENT, 0, 0));
    }
    assert_eq!(h.rules(), Vec::<&str>::new());
    h.submit(Sqe::new(aop::ASYNC_EVENT, 0, 0));
    assert_eq!(h.rules(), vec!["NVME-A3"]);
}

#[test]
fn format_lba_format_one_is_legal_two_is_not() {
    for (f, bad) in [(1u32, false), (2, true)] {
        let mut h = H::new();
        let mut s = Sqe::new(aop::FORMAT_NVM, 0, 1);
        s.cdw10 = f;
        h.submit(s);
        assert_eq!(h.rules().contains(&"NVME-A4"), bad, "LBAF {f}");
    }
}

#[test]
fn a_transfer_may_end_at_the_last_block_of_the_namespace() {
    for (slba, bad) in [(2040u64, false), (2041, true)] {
        let mut h = H::with_io(3, 0x0d, 2048);
        h.io(rw(nop::READ, slba, 8));
        assert_eq!(h.rules().contains(&"NVME-N1"), bad, "SLBA {slba}");
    }
}

#[test]
fn a_transfer_may_be_exactly_mdts_long() {
    // MDTS 3: 8 pages of 4 KiB = 64 blocks
    for (nlb, bad) in [(64u32, false), (65, true)] {
        let mut h = H::with_io(3, 0x0d, 2048);
        let mut s = rw(nop::READ, 0, nlb);
        s.prp1 = BUF + 0x10_0000;
        // a PRP list for the pages (not under test here): describe the buffer contiguously
        let pages = (nlb as usize * 512).div_ceil(4096);
        let list = BUF + 0x30_0000;
        let mut raw = Vec::new();
        for i in 1..pages {
            raw.extend_from_slice(&(BUF + 0x10_0000 + i as u64 * 4096).to_le_bytes());
        }
        h.c.mem_wr(list, &raw);
        s.prp2 = list;
        h.io(s);
        assert_eq!(h.rules().contains(&"NVME-P5"), bad, "NLB {nlb}");
    }
}

#[test]
fn a_dataset_management_range_may_end_at_the_namespace_end() {
    for (llb, bad) in [(8u32, false), (9, true)] {
        let mut h = H::with_io(3, 0x0d, 2048);
        let mut raw = Vec::new();
        raw.extend_from_slice(&0u32.to_le_bytes());
        raw.extend_from_slice(&llb.to_le_bytes());
        raw.extend_from_slice(&2040u64.to_le_bytes());
        h.c.mem_wr(BUF + 0x20_0000, &raw);
        let mut s = Sqe::new(nop::DATASET_MGMT, 0, 1);
        s.cdw11 = 4;
        s.prp1 = BUF + 0x20_0000;
        h.io(s);
        assert_eq!(h.rules().contains(&"NVME-N3"), bad, "range of {llb}");
    }
}

#[test]
fn sq_head_pointer_below_the_queue_size_and_up_to_the_tail() {
    // 15 commands submitted: SQHD 15 is the tail (legal); SQHD 16 is beyond the 16 entry queue (fresh controller: only the size limit sees it)
    for (sqhd, bad) in [(15u16, false), (16, true)] {
        let mut h = H::with_io(3, 0x0d, 2048);
        for _ in 0..15 {
            h.io(rw(nop::FLUSH, 0, 1));
        }
        h.clear();
        h.io_cqe(h.cid - 15, sqhd);
        assert_eq!(h.rules().contains(&"NVME-C4"), bad, "SQHD {sqhd}");
    }
}

#[test]
fn an_interrupt_may_be_late_by_the_aggregation_time_plus_the_margin() {
    // TIME = 2 (100 us units, 16 clocks each) + 96 clocks margin = 128 clocks
    for (dt, bad) in [(128u64, false), (129, true)] {
        let mut h = H::with_io(3, 0x0d, 2048);
        let mut s = Sqe::new(aop::SET_FEATURES, 0, 0);
        s.cdw10 = fid::IRQ_COALESCING as u32;
        s.cdw11 = 7 | 2 << 8;
        h.admin_ok(s, 0);
        h.clear();
        at(&mut h.c, 1000);
        h.io(rw(nop::FLUSH, 0, 1));
        let cid = h.cid - 1;
        h.io_cqe(cid, h.io_tail);
        at(&mut h.c, 1000 + dt);
        h.c.tick();
        assert_eq!(h.rules().contains(&"NVME-I4"), bad, "late by {dt}");
    }
}

// ---- MSI-X table in BAR 0 (NVME-I6 .. I9) ----------------------------------------------------------------------------------

fn mx_program(c: &mut Checker, v: u64) {
    c.wr(MSIX_TABLE + 16 * v, MSIX_ADDR as u32);
    c.wr(MSIX_TABLE + 16 * v + 4, 0);
    c.wr(MSIX_TABLE + 16 * v + 8, MSIX_DATA + v as u32);
    c.wr(MSIX_TABLE + 16 * v + 12, 0);
}

/// A checker with the I/O queue pair of vector 1 created, the table programmed and unmasked, then vector 1 masked.
fn mx_with_io() -> H {
    let mut h = H::new();
    h.c.msix_table = true;
    for v in 0..4 {
        mx_program(&mut h.c, v);
    }
    h.identify_ctrl(3, 3, 0x0d);
    h.identify_ns(2048, 9);
    h.num_queues(4);
    h.create_cq(1, 15, 1, true);
    h.create_sq(1, 1, 15);
    h.c.wr(MSIX_TABLE + 16 + 12, 1);
    h.clear();
    h
}

#[test]
fn a_held_message_may_be_late_by_2048_clocks_after_the_unmask() {
    // NVME-I8: window 2048 clocks (defined here); the report is stamped with the unmask time + the window + 1 clock exactly
    for (dt, bad) in [(2048u64, false), (2049, true)] {
        let mut h = mx_with_io();
        at(&mut h.c, 100);
        h.io(rw(nop::FLUSH, 0, 1));
        let cid = h.cid - 1;
        h.io_cqe(cid, h.io_tail);
        at(&mut h.c, 1000);
        h.c.wr(MSIX_TABLE + 16 + 12, 0);
        at(&mut h.c, 1000 + dt);
        h.c.tick();
        assert_eq!(h.rules().contains(&"NVME-I8"), bad, "late by {dt}: {:?}", h.c.viol.iter().map(|v| v.to_string()).collect::<Vec<_>>());
        if bad {
            assert_eq!(h.c.viol.iter().find(|v| v.rule == Rule::MsixUnmask).unwrap().t, (1000 + dt) * h.c.ps_per_clock);
        }
    }
}

#[test]
fn a_message_that_arrives_inside_the_window_satisfies_the_unmask() {
    let mut h = mx_with_io();
    h.io(rw(nop::FLUSH, 0, 1));
    let cid = h.cid - 1;
    h.io_cqe(cid, h.io_tail);
    at(&mut h.c, 1000);
    h.c.wr(MSIX_TABLE + 16 + 12, 0);
    at(&mut h.c, 1200);
    h.c.irq(1);
    at(&mut h.c, 5000);
    h.c.tick();
    assert_eq!(h.rules(), Vec::<&str>::new());
}

#[test]
fn an_interrupt_is_legal_on_an_unmasked_vector_and_not_on_a_masked_one() {
    let mut h = mx_with_io();
    h.c.wr(MSIX_TABLE + 16 + 12, 0);
    h.c.irq(1);
    assert_eq!(h.rules(), Vec::<&str>::new());
    h.c.wr(MSIX_TABLE + 16 + 12, 1);
    h.c.irq(1);
    assert_eq!(h.rules(), vec!["NVME-I6"]);
}

#[test]
fn the_pba_bit_of_a_held_vector_must_read_one() {
    for (pba, bad) in [(0u32, true), (1 << 1, false), (1 << 1 | 1 << 5, false)] {
        let mut h = mx_with_io();
        h.io(rw(nop::FLUSH, 0, 1));
        let cid = h.cid - 1;
        h.io_cqe(cid, h.io_tail);
        h.c.rd(MSIX_PBA, pba);
        assert_eq!(h.rules().contains(&"NVME-I7"), bad, "PBA {pba:#x}");
    }
}

#[test]
fn the_pba_of_a_vector_that_holds_nothing_may_read_zero() {
    let mut h = mx_with_io();
    h.c.rd(MSIX_PBA, 0);
    assert_eq!(h.rules(), Vec::<&str>::new());
}

#[test]
fn the_message_address_must_be_programmed_before_the_queue_is_created() {
    // the last vector (3 of 4) programmed is legal; vector 2 left unprogrammed is NVME-I9; vector 4 is NVME-Q10, not I9
    for (iv, prog, want) in [(3u16, true, None), (2, false, Some("NVME-I9")), (4, false, Some("NVME-Q10"))] {
        let mut h = H::new();
        h.c.msix_table = true;
        h.identify_ctrl(3, 3, 0x0d);
        h.identify_ns(2048, 9);
        h.num_queues(4);
        if prog {
            mx_program(&mut h.c, iv as u64);
        }
        h.create_cq(1, 15, iv, true);
        assert_eq!(h.rules(), want.into_iter().collect::<Vec<_>>(), "vector {iv}");
    }
}

// ---- Controller Memory Buffer and Persistent Memory Region (NVME-R14, Q13, P13, V16 .. V20) ----------------------------------

const CBA: u64 = 0x0800_0000;

fn ids(c: &Checker) -> Vec<&'static str> {
    c.rules().iter().map(|r| r.id()).collect()
}

/// A checker that read PMRCAP (PMRTO = 1) and CMBSZ (64 KiB, flags `flags`) and enabled the CMB at `CBA`.
fn cmb_checker(flags: u32) -> Checker {
    let mut c = Checker::new();
    cmb_on(&mut c, flags);
    c
}

fn cmb_on(c: &mut Checker, flags: u32) {
    c.pmr_bytes = 64 * 1024;
    c.wr(CMBMSC + 4, 0);
    c.wr(CMBMSC, CBA as u32 | 1);
    c.rd(CMBLOC, (CMB_OFST as u32 / 4096) << 12);
    c.rd(CMBSZ, 16 << 12 | flags);
    c.wr(CMBMSC, CBA as u32 | 3);
}

#[test]
fn cmbloc_and_cmbsz_read_zero_until_cre_is_set() {
    for (v, cre, bad) in [(0u32, false, false), (1, false, true), (16 << 12, true, false)] {
        let mut c = Checker::new();
        if cre {
            c.wr(CMBMSC, 1);
        }
        c.rd(CMBSZ, v);
        assert_eq!(ids(&c).contains(&"NVME-V18"), bad, "CMBSZ {v:#x} CRE {cre}");
    }
}

#[test]
fn the_base_address_is_invalid_only_when_the_ranges_overlap() {
    // CMB 64 KiB at CBA; the PMR (64 KiB) directly above is valid, one 4 KiB unit lower overlaps
    for (pmr, invalid) in [(CBA + 0x1_0000, false), (CBA + 0x1_0000 - 0x1000, true), (CBA - 0x1_0000, false), (CBA - 0x1_0000 + 0x1000, true)] {
        let mut c = cmb_checker(0x1f);
        c.wr(PMRMSCU, (pmr >> 32) as u32);
        c.wr(PMRMSCL, pmr as u32 | 2);
        c.rd(0x58, u32::from(invalid));
        assert_eq!(ids(&c), Vec::<&str>::new(), "PMR at {pmr:#x}: CBAI {invalid}");
        c.rd(0x58, u32::from(!invalid));
        assert_eq!(ids(&c), vec!["NVME-V20"], "PMR at {pmr:#x}: CBAI {}", !invalid);
    }
}

#[test]
fn the_cmb_scratch_area_reads_back_what_was_written() {
    for (v, bad) in [(0xc0de_0001u32, false), (0xc0de_0002, true)] {
        let mut c = cmb_checker(0x1f);
        c.wr(CMB_OFST + 8, 0xc0de_0001);
        c.rd(CMB_OFST + 8, v);
        assert_eq!(ids(&c).contains(&"NVME-V19"), bad);
    }
    // the last dword of the CMB is inside the window; the dword after it is not
    let mut c = cmb_checker(0x1f);
    c.wr(CMB_OFST + 0x1_0000 - 4, 7);
    c.rd(CMB_OFST + 0x1_0000 - 4, 8);
    assert_eq!(ids(&c), vec!["NVME-V19"]);
    let mut c = cmb_checker(0x1f);
    c.wr(CMB_OFST + 0x1_0000, 7);
    c.rd(CMB_OFST + 0x1_0000, 8);
    assert!(!ids(&c).contains(&"NVME-V19"));
}

/// A checker that enabled the PMR at clock `t_en` and read NRDY = 0 (ready) when `ready_at` is `Some`.
fn pmr_checker(t_en: u64) -> Checker {
    let mut c = Checker::new();
    c.pmr_bytes = 64 * 1024;
    c.rd(PMRCAP, 1 << 16);
    at(&mut c, t_en);
    c.wr(PMRCTL, 1);
    c
}

#[test]
fn nrdy_may_stay_set_for_pmrto_units_plus_the_slack() {
    // PMRTO = 1 unit of 2048 clocks + 64 clocks of slack (defined here); the report is stamped with the clock of the read
    for (dt, bad) in [(2048 + 64u64, false), (2048 + 65, true)] {
        let mut c = pmr_checker(1000);
        at(&mut c, 1000 + dt);
        c.rd(PMRSTS, 1 << 8);
        assert_eq!(ids(&c).contains(&"NVME-V17"), bad, "NRDY read {dt} clocks after EN");
        if bad {
            assert_eq!(c.viol[0].t, (1000 + dt) * c.ps_per_clock);
        }
    }
}

#[test]
fn pmr_memory_is_accessed_only_when_enabled_and_ready() {
    let mut c = Checker::new();
    c.pmr_bytes = 64 * 1024;
    c.wr(BAR2_BASE, 1);
    assert_eq!(ids(&c), vec!["NVME-R14"]);
    let mut c = pmr_checker(0);
    c.wr(BAR2_BASE, 1);
    assert_eq!(ids(&c), vec!["NVME-R14"], "NRDY not read yet");
    let mut c = pmr_checker(0);
    c.rd(PMRSTS, 0);
    c.wr(BAR2_BASE + 64 * 1024 - 4, 1);
    assert_eq!(ids(&c), Vec::<&str>::new(), "last dword of the PMR");
    c.wr(BAR2_BASE + 64 * 1024, 1);
    assert!(!ids(&c).contains(&"NVME-R14"), "the dword after the PMR is no PMR access");
    c.wr(PMRCTL, 0);
    c.wr(BAR2_BASE, 1);
    assert!(ids(&c).contains(&"NVME-R14"), "after PMRCTL.EN is cleared");
}

#[test]
fn a_pmr_read_returns_the_last_write() {
    for (v, bad) in [(5u32, false), (6, true)] {
        let mut c = pmr_checker(0);
        c.rd(PMRSTS, 0);
        c.wr(BAR2_BASE + 0x40, 5);
        c.rd(BAR2_BASE + 0x40, v);
        assert_eq!(ids(&c).contains(&"NVME-V16"), bad);
    }
}

fn cmb_queue(flags: u32, prp1: u64) -> Vec<&'static str> {
    // Create I/O Completion Queue 1 with its memory at `prp1`
    let mut h = H::new();
    cmb_on(&mut h.c, flags);
    h.identify_ctrl(3, 3, 0x0d);
    h.identify_ns(2048, 9);
    h.num_queues(4);
    let mut s = Sqe::new(aop::CREATE_IOCQ, 0, 0);
    s.prp1 = prp1;
    s.cdw10 = 1 | 15 << 16;
    s.cdw11 = 1 | 1 << 1 | 1 << 16;
    let cid = h.submit(s);
    h.complete(cid, Status::SUCCESS, 0);
    h.rules()
}

#[test]
fn a_queue_in_the_cmb_needs_its_support_flag() {
    // CQS is bit 1 of CMBSZ: the first byte of the CMB is inside, the byte after the CMB is not
    for (flags, prp1, bad) in [(0x1fu32, CBA, false), (0x1d, CBA, true), (0x1d, CBA + 0x1_0000, false), (0x1d, CBA + 0x1_0000 - 0x1000, true)] {
        let r = cmb_queue(flags, prp1);
        assert_eq!(r.contains(&"NVME-Q13"), bad, "flags {flags:#x} PRP1 {prp1:#x}: {r:?}");
    }
}

#[test]
fn a_prp_list_in_the_cmb_is_not_for_a_host_queue() {
    // a three-page Read of a host queue: PRP2 is the list pointer; inside the CMB it is NVME-P13, one byte outside it is not
    for (prp2, bad) in [(CBA + 0x1_0000 - 8, true), (CBA, true), (CBA + 0x1_0000, false), (CBA - 8, false)] {
        let mut h = H::with_io(3, 0x0d, 2048);
        cmb_on(&mut h.c, 0x1f);
        let mut s = rw(nop::READ, 0, 24);
        s.prp1 = BUF;
        s.prp2 = prp2;
        h.io(s);
        assert_eq!(h.rules().contains(&"NVME-P13"), bad, "PRP2 {prp2:#x}: {:?}", h.rules());
    }
}

// ---- mandatory 2.x items (NVME-V21 .. V24) ---------------------------------------------------------------------------------

#[test]
fn the_controller_type_must_be_reported() {
    for (t, bad) in [(1u8, false), (0, true)] {
        let mut h = H::new();
        let mut d = vec![0u8; 4096];
        d[512] = 0x66;
        d[513] = 0x44;
        d[111] = t;
        h.identify(1, 0, &d);
        assert_eq!(h.rules().contains(&"NVME-V21"), bad, "CNTRLTYPE {t}");
    }
}

#[test]
fn the_independent_namespace_structure_has_no_reserved_bits_set() {
    // NSFEAT bit 5 (VWCNP), 4 (RMEDIA), 3 (UIDREUSE) are defined; 7:6 and 2:0 are not. NMIC bits 1:0 are defined, 7:2 are not.
    for (b0, b1, bad) in [(0x38u8, 0x03u8, false), (0x40, 0, true), (0x80, 0, true), (0x01, 0, true), (0x04, 0, true), (0, 0x04, true), (0, 0x80, true)] {
        let mut h = H::new();
        let mut d = vec![0u8; 4096];
        d[0] = b0;
        d[1] = b1;
        h.identify(8, 1, &d);
        assert_eq!(h.rules().contains(&"NVME-V22"), bad, "NSFEAT {b0:#x} NMIC {b1:#x}");
    }
}

fn get_log(h: &mut H, lid: u8, d: &[u8]) {
    let mut s = Sqe::new(aop::GET_LOG_PAGE, 0, 0xffff_ffff);
    s.cdw10 = lid as u32 | 1023 << 16;
    s.prp1 = BUF;
    h.admin_ok(s, 0);
    h.c.mem_rd(BUF, d);
}

fn lists(set: &[usize], n: usize) -> Vec<u8> {
    let mut d = vec![0u8; 4096];
    for &i in set.iter().filter(|&&i| i < n) {
        d[4 * i] = 1;
    }
    d
}

#[test]
fn the_supported_lists_name_every_mandatory_entry_and_keep_unsupported_entries_zero() {
    let log00 = [0usize, 1, 2, 3, 5, 0x12];
    let log05 = [0usize, 1, 2, 4, 5, 6, 8, 9, 0xa, 0xc, 256, 257, 258];
    let log12 = [1usize, 2, 4, 7, 8, 9, 0xb];
    for (lid, full) in [(lid::SUPPORTED, &log00[..]), (lid::CMD_EFFECTS, &log05[..]), (lid::FEAT_EFFECTS, &log12[..])] {
        // every mandatory entry is legal; dropping any one of them is NVME-V23; so is a stray field on an unsupported entry
        let mut h = H::new();
        get_log(&mut h, lid, &lists(full, 512));
        assert!(!h.rules().contains(&"NVME-V23"), "log {lid:#x} complete");
        for k in 0..full.len() {
            let mut part = full.to_vec();
            part.remove(k);
            let mut h = H::new();
            get_log(&mut h, lid, &lists(&part, 512));
            assert!(h.rules().contains(&"NVME-V23"), "log {lid:#x} without entry {:#x}", full[k]);
        }
        let mut h = H::new();
        let mut d = lists(full, 512);
        d[4 * 0x7c + 2] = 1;
        get_log(&mut h, lid, &d);
        assert!(h.rules().contains(&"NVME-V23"), "log {lid:#x} stray field on an unsupported entry");
    }
}

#[test]
fn crto_needs_a_nonzero_crwmt_and_a_zero_crimt_without_crims() {
    // CAP.CRMS = 01b (CRWMS only): CRWMT = 1 legal, CRWMT = 0 and CRIMT = 1 are not
    for (crto, bad) in [(1u32, false), (0xff, false), (0, true), (1 | 1 << 16, true)] {
        let mut c = Checker::new();
        let mut cp = cap(63, 0, 4);
        cp.crms = 1;
        let v = cp.encode();
        c.rd(0, v as u32);
        c.rd(4, (v >> 32) as u32);
        c.rd(CRTO, crto);
        assert_eq!(ids(&c).contains(&"NVME-V24"), bad, "CRTO {crto:#x}");
    }
}

#[test]
fn a_message_that_arrives_masked_after_the_completion_was_seen_is_only_nvme_i6() {
    // the completion is seen first, the message follows over the link: the vector is masked, so it is NVME-I6; nothing is held back
    // (no NVME-I7 for the PBA, no NVME-I8 after the later unmask)
    let mut h = mx_with_io();
    h.io(rw(nop::FLUSH, 0, 1));
    let cid = h.cid - 1;
    h.io_cqe(cid, h.io_tail);
    h.c.irq(1);
    h.c.rd(MSIX_PBA, 0);
    at(&mut h.c, 1000);
    h.c.wr(MSIX_TABLE + 16 + 12, 0);
    at(&mut h.c, 1000 + 4000);
    h.c.tick();
    let got: Vec<&str> = h.rules().into_iter().filter(|r| r.starts_with("NVME-I6") || r.starts_with("NVME-I7") || r.starts_with("NVME-I8")).collect();
    assert_eq!(got, vec!["NVME-I6"]);
}
