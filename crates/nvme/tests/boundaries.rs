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

/// An Identify Controller data structure every rule accepts (the values of docs/ref/nvme/audit-2x.md, written down here independently
/// of the model): the tests below change one field at a time.
fn good_identify() -> Vec<u8> {
    let mut d = vec![0u8; 4096];
    d[0..4].copy_from_slice(&[0x1d, 0x1d, 0x1d, 0x1d]);
    d[4..24].copy_from_slice(b"CARC0001            ");
    d[24..64].copy_from_slice(b"Carcilator NVMe model                   ");
    d[64..72].copy_from_slice(b"1.0     ");
    d[72] = 6;
    d[73..76].copy_from_slice(&[0x5e, 0xa3, 0xc4]);
    d[77] = 3;
    d[78..80].copy_from_slice(&1u16.to_le_bytes());
    d[80..84].copy_from_slice(&0x0002_0100u32.to_le_bytes());
    d[84..88].copy_from_slice(&2u32.to_le_bytes());
    d[88..92].copy_from_slice(&2u32.to_le_bytes());
    d[92..96].copy_from_slice(&0x100u32.to_le_bytes());
    d[102] = 1;
    d[111] = 1;
    d[256] = 2;
    d[258] = 3;
    d[259] = 3;
    d[260] = 2;
    d[261] = 0x26;
    d[262] = 63;
    d[266..268].copy_from_slice(&0x0157u16.to_le_bytes());
    d[268..270].copy_from_slice(&0x0166u16.to_le_bytes());
    d[512] = 0x66;
    d[513] = 0x44;
    d[516] = 2;
    d[520] = 0x0d;
    d[525] = 0x07;
    d[536..540].copy_from_slice(&0x0005_0002u32.to_le_bytes());
    let nqn = b"nqn.2026-12.io.carc:nvme-model";
    d[768..768 + nqn.len()].copy_from_slice(nqn);
    d[2048..2050].copy_from_slice(&900u16.to_le_bytes());
    d[2052] = 1;
    d[2056] = 1;
    d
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
        let mut d = good_identify();
        d[77] = mdts;
        d[259] = aerl;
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

/// A legal PMRCAP (Figure 58): CMSS, PMRTO `to`, PMRWBM = CMR | CPMTSTSR, PMRTU `tu`, BIR 2, WDS, RDS.
fn pmrcap(to: u32, tu: u32) -> u32 {
    1 << 24 | to << 16 | 3 << 10 | tu << 8 | 2 << 5 | 1 << 4 | 1 << 3
}

/// A checker that read PMRCAP (`cap`) of a PMR of `bytes` in BAR `bar`, enabled the PMR at clock `t_en` and has not read NRDY.
fn pmr_checker_with(cap: u32, bytes: u64, t_en: u64) -> Checker {
    let mut c = Checker::new();
    c.pmr_bytes = bytes;
    c.rd(PMRCAP, cap);
    at(&mut c, t_en);
    c.wr(PMRCTL, 1);
    c
}

/// A checker that enabled the PMR (64 KiB, PMRTO = 1 of 500 ms) at clock `t_en`.
fn pmr_checker(t_en: u64) -> Checker {
    pmr_checker_with(pmrcap(1, 0), 64 * 1024, t_en)
}

/// The rules a PMRCAP read of `v` raises when the host reached the PMR through BAR `bar`.
fn pmrcap_ids(v: u32, bar: u8) -> Vec<&'static str> {
    let mut c = Checker::new();
    c.pmr_bytes = 64 * 1024;
    c.pmr_bar = bar;
    c.rd(PMRCAP, v);
    ids(&c)
}

/// The rules a PMREBS read of `v` raises.
fn pmrebs_ids(v: u32) -> Vec<&'static str> {
    let mut c = Checker::new();
    c.pmr_bytes = 64 * 1024;
    c.rd(PMREBS, v);
    ids(&c)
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

/// NRDY read `dt` clocks after PMRCTL.EN was set, with PMRCAP of PMRTO `to` and PMRTU `tu`: is NVME-V17 raised, and when (picoseconds)?
fn nrdy_read_after(to: u32, tu: u32, dt: u64) -> (bool, Option<u64>) {
    let mut c = pmr_checker_with(pmrcap(to, tu), 64 * 1024, 1000);
    at(&mut c, 1000 + dt);
    c.rd(PMRSTS, 1 << 8);
    let v = c.viol.iter().find(|v| v.rule == Rule::PmrReady).map(|v| v.t);
    (v.is_some(), v)
}

#[test]
fn the_nrdy_window_is_pmrto_units_of_pmrtu_to_the_picosecond() {
    // (PMRTO, PMRTU, window in clocks): 500 ms units are 2048 clocks, a minute is 120 of them; the slack is 64 clocks; ps_per_clock is 4000
    let cases = [
        (1u32, 0u32, 2048u64),
        (2, 0, 2 * 2048),
        (255, 0, 255 * 2048),
        (1, 1, 120 * 2048),
        (2, 1, 2 * 120 * 2048),
        (255, 1, 255 * 120 * 2048),
        // a reserved PMRTU counts as 500 ms (NVME-V47 reports the value)
        (3, 2, 3 * 2048),
        (3, 3, 3 * 2048),
    ];
    for (to, tu, window) in cases {
        let (late, _) = nrdy_read_after(to, tu, window + 64);
        assert!(!late, "PMRTO {to} PMRTU {tu}: NRDY read at the limit {} is legal", window + 64);
        let (late, t) = nrdy_read_after(to, tu, window + 65);
        assert!(late, "PMRTO {to} PMRTU {tu}: NRDY still set one clock past the limit {}", window + 64);
        assert_eq!(t, Some((1000 + window + 65) * 4000), "PMRTO {to} PMRTU {tu}: the report is stamped with the clock of the read, to the picosecond");
        // NRDY already clear at the limit: legal at any time
        let mut c = pmr_checker_with(pmrcap(to, tu), 64 * 1024, 1000);
        at(&mut c, 1000 + window + 1000);
        c.rd(PMRSTS, 0);
        assert!(!ids(&c).contains(&"NVME-V17"), "PMRTO {to} PMRTU {tu}: NRDY clear late is no late NRDY");
    }
}

#[test]
fn pmrcap_names_each_reserved_bit_and_accepts_every_timeout() {
    assert_eq!(pmrcap_ids(pmrcap(1, 0), 2), Vec::<&str>::new());
    // reserved bits 31:25, 15:14, 2:0: every one is reported on its own, no other bit is
    for bit in (25..=31).chain(14..=15).chain(0..=2) {
        assert_eq!(pmrcap_ids(pmrcap(1, 0) | 1 << bit, 2), vec!["NVME-V47"], "reserved bit {bit}");
    }
    // every other bit of the register is defined: PMRTO takes every value (a PMR may promise any timeout), CMSS / WDS / RDS together
    for to in 0..=255u32 {
        assert_eq!(pmrcap_ids(pmrcap(to, 0), 2), Vec::<&str>::new(), "PMRTO {to}");
        assert_eq!(pmrcap_ids(pmrcap(to, 1), 2), Vec::<&str>::new(), "PMRTO {to} in minutes");
    }
}

#[test]
fn pmrtu_is_500_ms_or_minutes() {
    for (tu, bad) in [(0u32, false), (1, false), (2, true), (3, true)] {
        assert_eq!(pmrcap_ids(pmrcap(1, tu), 2), if bad { vec!["NVME-V47"] } else { vec![] }, "PMRTU {tu}");
    }
}

#[test]
fn bir_is_one_of_the_four_valid_bars_and_names_the_bar_the_host_used() {
    let with_bir = |bir: u32| pmrcap(1, 0) & !(7 << 5) | bir << 5;
    for bar in 0..=7u8 {
        for bir in 0..=7u32 {
            let valid = (2..=5).contains(&bir);
            let want = if valid && u32::from(bar) == bir { vec![] } else { vec!["NVME-V47"] };
            assert_eq!(pmrcap_ids(with_bir(bir), bar), want, "BIR {bir}, host used BAR {bar}");
        }
    }
}

#[test]
fn pmrwbm_has_one_mechanism_and_no_reserved_bits() {
    for wbm in 0..16u32 {
        let v = pmrcap(1, 0) & !(15 << 10) | wbm << 10;
        let bad = wbm == 0 || wbm & 0xc != 0;
        assert_eq!(pmrcap_ids(v, 2), if bad { vec!["NVME-V47"] } else { vec![] }, "PMRWBM {wbm:#x}");
    }
}

#[test]
fn rds_and_wds_need_the_controller_memory_space() {
    for cmss in 0..2u32 {
        for (wds, rds) in [(0u32, 0u32), (1, 0), (0, 1), (1, 1)] {
            let v = pmrcap(1, 0) & !(1 << 24 | 3 << 3) | cmss << 24 | wds << 4 | rds << 3;
            let bad = cmss == 0 && (wds | rds) != 0;
            assert_eq!(pmrcap_ids(v, 2), if bad { vec!["NVME-V47"] } else { vec![] }, "CMSS {cmss} WDS {wds} RDS {rds}");
        }
    }
}

#[test]
fn pmrebs_reserved_bits_and_units() {
    // PMRWBZ takes every value, PMRRBB (bit 4) either, PMRSZU 0 .. 3 (bytes, KiB, MiB, GiB); 4h to Fh and bits 7:5 are reserved
    assert_eq!(pmrebs_ids(0), Vec::<&str>::new(), "no information");
    assert_eq!(pmrebs_ids(0xff_ffff << 8 | 3), Vec::<&str>::new(), "the largest value");
    assert_eq!(pmrebs_ids(4 << 8 | 1 | 1 << 4), Vec::<&str>::new(), "read bypass behaviour");
    for szu in 0..16u32 {
        assert_eq!(pmrebs_ids(4 << 8 | szu), if szu > 3 { vec!["NVME-V48"] } else { vec![] }, "PMRSZU {szu}");
    }
    for bit in 5..=7 {
        assert_eq!(pmrebs_ids(4 << 8 | 1 | 1 << bit), vec!["NVME-V48"], "reserved bit {bit}");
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
fn the_pmr_window_is_exactly_the_bar_at_every_size() {
    // (size in KiB, offset BAR 2 starts at on the register bus): the base is 1 MiB up to 1 MiB, then the size (the bridge aligns BAR 2)
    for (kib, base) in [(4u64, 0x10_0000u64), (8, 0x10_0000), (64, 0x10_0000), (512, 0x10_0000), (1024, 0x10_0000), (2048, 0x20_0000), (4096, 0x40_0000), (8192, 0x80_0000)] {
        let bytes = kib * 1024;
        assert_eq!(bar2_base(bytes), base, "{kib} KiB");
        assert!(base + bytes <= 0x100_0000, "{kib} KiB fits the 24-bit register bus");
        let raised = |off: u64, ready: bool| {
            let mut c = pmr_checker_with(pmrcap(1, 0), bytes, 0);
            if ready {
                c.rd(PMRSTS, 0);
            }
            c.wr(off, 1);
            ids(&c).contains(&"NVME-R14")
        };
        // not ready: an access inside the region is NVME-R14, one outside is not
        assert!(!raised(base - 4, false), "{kib} KiB: the dword before BAR 2");
        assert!(raised(base, false), "{kib} KiB: the first dword");
        assert!(raised(base + bytes - 4, false), "{kib} KiB: the last dword");
        assert!(!raised(base + bytes, false), "{kib} KiB: the dword after BAR 2");
        // ready: nothing is raised anywhere in the region
        assert!(!raised(base, true) && !raised(base + bytes - 4, true), "{kib} KiB: ready");
        // the readback of the first and the last dword
        for off in [base, base + bytes - 4] {
            for (v, bad) in [(9u32, false), (8, true)] {
                let mut c = pmr_checker_with(pmrcap(1, 0), bytes, 0);
                c.rd(PMRSTS, 0);
                c.wr(off, 9);
                c.rd(off, v);
                assert_eq!(ids(&c).contains(&"NVME-V16"), bad, "{kib} KiB offset {off:#x} reads {v}");
            }
        }
    }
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
    for (crto, bad) in [(1u32, false), (0xff, false), (0x8000, false), (0xffff, false), (0, true), (1 | 1 << 16, true), (1 | 1 << 31, true)] {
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

// ---- mandatory Identify Controller fields (NVME-V25 .. V46) ----------------------------------------------------------------

/// The rules raised when Identify Controller returns `good_identify()` changed by `f`.
fn ident_rules(f: impl FnOnce(&mut Vec<u8>)) -> Vec<&'static str> {
    let mut h = H::new();
    let mut d = good_identify();
    f(&mut d);
    h.identify(1, 0, &d);
    h.rules()
}

/// The same for a controller that reports the version `vs` (VS and VER).
fn ident_rules_vs(vs: u32, f: impl FnOnce(&mut Vec<u8>)) -> Vec<&'static str> {
    let mut h = H::new();
    h.c.rd(VS, vs);
    let mut d = good_identify();
    d[80..84].copy_from_slice(&vs.to_le_bytes());
    f(&mut d);
    h.identify(1, 0, &d);
    h.rules()
}

fn expect(bad: bool, id: &'static str) -> Vec<&'static str> {
    if bad { vec![id] } else { vec![] }
}

fn set_bit(d: &mut [u8], base: usize, bit: usize) {
    d[base + bit / 8] |= 1 << (bit % 8);
}

/// An Admin command completed with `st` (and the Completion Queue Head doorbell written).
fn admin_st(h: &mut H, s: Sqe, st: Status) -> u16 {
    let cid = h.submit(s);
    h.complete(cid, st, 0);
    h.c.wr(cq_head_db(0, h.dstrd), h.cq_seen as u32);
    cid
}

/// An I/O command of queue 1 completed with `st`.
fn io_st(h: &mut H, s: Sqe, st: Status) {
    h.io(s);
    let cid = h.cid - 1;
    let e = Cqe { dw0: 0, dw1: 0, sqhd: h.io_tail, sqid: 1, cid, phase: h.io_phase, status: Some(st) };
    h.c.mem_rd(IOCQ_B + h.io_seen as u64 * 16, &e.to_bytes());
    h.io_seen = (h.io_seen + 1) % 16;
    if h.io_seen == 0 {
        h.io_phase = !h.io_phase;
    }
}

/// A controller with the Identify data `d` read and one I/O queue pair; the Identify reports stay.
fn io_h(d: &[u8]) -> H {
    let mut h = H::new();
    h.identify(1, 0, d);
    h.identify_ns(2048, 9);
    h.num_queues(4);
    h.create_cq(1, 15, 1, true);
    h.create_sq(1, 1, 15);
    h
}

#[test]
fn a_valid_identify_controller_raises_nothing() {
    assert_eq!(ident_rules(|_| {}), Vec::<&str>::new());
}

#[test]
fn identify_strings_hold_only_ascii_20h_to_7eh() {
    // NVME-V25: the first and last byte of SN, MN and FR; 1Fh and 7Fh are one beyond the limits
    for (b, bad) in [(0x1fu8, true), (0x20, false), (0x41, false), (0x7e, false), (0x7f, true), (0x00, true), (0xc3, true)] {
        for at in [4usize, 23, 24, 63, 64, 71] {
            assert_eq!(ident_rules(|d| d[at] = b), expect(bad, "NVME-V25"), "byte {at} = {b:#x}");
        }
    }
    for (lo, hi) in [(4usize, 24usize), (24, 64), (64, 72)] {
        assert_eq!(ident_rules(|d| d[lo..hi].fill(b' ')), vec!["NVME-V25"], "all spaces {lo}..{hi}");
    }
}

#[test]
fn identify_version_is_vs_and_nonzero() {
    for (ver, bad) in [(0x0002_0100u32, false), (0x0002_0101, true), (0x0002_00ff, true), (0x0001_0400, true), (0, true)] {
        assert_eq!(ident_rules(|d| d[80..84].copy_from_slice(&ver.to_le_bytes())), expect(bad, "NVME-V27"), "VER {ver:#x}");
    }
}

#[test]
fn the_ieee_oui_is_nonzero() {
    assert_eq!(ident_rules(|d| d[73..76].fill(0)), vec!["NVME-V28"]);
    for at in 73..76 {
        assert_eq!(ident_rules(|d| {
            d[73..76].fill(0);
            d[at] = 1;
        }), Vec::<&str>::new(), "only byte {at}");
    }
}

#[test]
fn the_controller_id_is_below_fff0h() {
    for (id, bad) in [(0u16, false), (1, false), (0xffef, false), (0xfff0, true), (0xfffd, true), (0xffff, true)] {
        let mut h = H::new();
        let mut d = good_identify();
        d[78..80].copy_from_slice(&id.to_le_bytes());
        h.identify(1, 0, &d);
        assert_eq!(h.rules(), expect(bad, "NVME-V29"), "CNTLID {id:#x}");
    }
}

/// Identify with a CNTID in CDW10 and a Controller List of CNS `cns` as data.
fn controller_list(cns: u8, cntid: u16, ids: &[u16], count: Option<u16>) -> Vec<&'static str> {
    let mut h = H::new();
    h.identify(1, 0, &good_identify());
    let mut raw = vec![0u8; 4096];
    raw[0..2].copy_from_slice(&count.unwrap_or(ids.len() as u16).to_le_bytes());
    for (k, i) in ids.iter().enumerate() {
        raw[2 + 2 * k..4 + 2 * k].copy_from_slice(&i.to_le_bytes());
    }
    let mut s = Sqe::new(aop::IDENTIFY, 0, 1);
    s.cdw10 = cns as u32 | (cntid as u32) << 16;
    s.prp1 = BUF;
    h.admin_ok(s, 0);
    h.c.mem_rd(BUF, &raw);
    h.rules()
}

#[test]
fn controller_lists_name_the_controller_at_or_above_the_cntid() {
    for cns in [0x12u8, 0x13] {
        // CNTLID is 1: listed for CNTID 0 and 1, absent for CNTID 2
        assert_eq!(controller_list(cns, 0, &[1], None), Vec::<&str>::new(), "cns {cns:#x}");
        assert_eq!(controller_list(cns, 1, &[1], None), Vec::<&str>::new());
        assert_eq!(controller_list(cns, 2, &[], None), Vec::<&str>::new());
        assert_eq!(controller_list(cns, 2, &[1], None), vec!["NVME-V30"], "named below the CNTID");
        assert_eq!(controller_list(cns, 0, &[], None), vec!["NVME-V30"], "missing");
        assert_eq!(controller_list(cns, 0, &[0], None), vec!["NVME-V30"], "another identifier");
        assert_eq!(controller_list(cns, 0, &[1, 5], None), Vec::<&str>::new(), "ascending");
        assert_eq!(controller_list(cns, 0, &[1, 5, 9], None), Vec::<&str>::new());
        assert_eq!(controller_list(cns, 0, &[5, 1], None), vec!["NVME-V30"], "descending");
        assert_eq!(controller_list(cns, 0, &[1, 1], None), vec!["NVME-V30"], "repeated");
    }
    // at most 2,047 identifiers: the longest list is legal, one more is not
    let ids: Vec<u16> = (1..=2047).collect();
    assert_eq!(controller_list(0x13, 0, &ids, None), Vec::<&str>::new());
    assert_eq!(controller_list(0x13, 0, &ids, Some(2048)), vec!["NVME-V30"]);
}

#[test]
fn oaes_reserved_bits_are_zero() {
    // bits 30:28, 26:23, 18, 10 and 7:0 are reserved; every other bit is defined
    let reserved = [28usize, 29, 30, 23, 24, 25, 26, 18, 10, 0, 1, 2, 3, 4, 5, 6, 7];
    for bit in 0..32usize {
        assert_eq!(ident_rules(|d| d[92..96].copy_from_slice(&(0x100u32 | 1 << bit).to_le_bytes())), expect(reserved.contains(&bit), "NVME-V33"), "OAES bit {bit}");
    }
}

#[test]
fn ctratt_has_no_reserved_bits_and_consistent_attributes() {
    // (CTRATT, OACS, bad)
    let cases: Vec<(u32, u16, bool)> = vec![
        (0, 2, false),
        (1 << 25, 2, true),
        (1 << 31, 2, true),
        (1 << 24, 2, false),
        (1 << 23, 2, false),
        (2 << 23, 2, false),
        (3 << 23, 2, true),
        (1 << 19, 2, false),
        (1 << 11, 2, false),
        (1 << 19 | 1 << 11, 2, true),
        (1 << 7, 0x0a, false),
        (1 << 7, 0x02, true),
        (0x1ff, 0x0a, false),
    ];
    for (c, oacs, bad) in cases {
        let r = ident_rules(|d| {
            d[96..100].copy_from_slice(&c.to_le_bytes());
            d[256..258].copy_from_slice(&oacs.to_le_bytes());
        });
        assert_eq!(r, expect(bad, "NVME-V35"), "CTRATT {c:#x} OACS {oacs:#x}");
    }
}

#[test]
fn rpmbbpwps_is_specified_from_revision_2_1() {
    // VS 2.0.255 is below 2.1.0: 00b is legal; from 2.1.0 only 01b and 10b are; 11b is reserved
    for (vs, rp, bad) in [(0x0002_00ffu32, 0u8, false), (0x0002_0100, 0, true), (0x0002_0100, 1, false), (0x0002_0100, 2, false), (0x0002_0100, 3, true), (0x0002_00ff, 3, true), (0x0001_0400, 0, false)] {
        let r = ident_rules_vs(vs, |d| d[102] = rp);
        assert_eq!(r.contains(&"NVME-V36"), bad, "VS {vs:#x} RPMBBPWPS {rp}");
    }
}

fn full_list(lid: u8) -> Vec<u8> {
    match lid {
        0x00 => lists(&[0usize, 1, 2, 3, 5, 0x12], 512),
        0x05 => lists(&[0usize, 1, 2, 4, 5, 6, 8, 9, 0xa, 0xc, 256, 257, 258], 512),
        _ => lists(&[1usize, 2, 4, 7, 8, 9, 0xb], 512),
    }
}

/// The rules after Identify with LPA `lpa` and the log pages `logs` returned.
fn lpa_rules(lpa: u8, logs: &[u8]) -> Vec<&'static str> {
    let mut h = H::new();
    let mut d = good_identify();
    d[261] = lpa;
    h.identify(1, 0, &d);
    for &l in logs {
        get_log(&mut h, l, &full_list(l));
    }
    h.rules()
}

#[test]
fn log_page_attributes() {
    // bit 7 reserved; MLPS (5) needs CSES (1)
    for (lpa, bad) in [(0x26u8, false), (0xa6, true), (0x20, true), (0x24, true), (0x06, false), (0x02, false), (0x04, false), (0x00, false), (0x62, false)] {
        assert_eq!(lpa_rules(lpa, &[]), expect(bad, "NVME-V37"), "LPA {lpa:#x}");
    }
    // a controller that returned the three log pages reports MLPS and CSES; one that returned only 05h reports CSES
    assert_eq!(lpa_rules(0x26, &[0x00, 0x05, 0x12]), Vec::<&str>::new());
    assert_eq!(lpa_rules(0x06, &[0x00, 0x05, 0x12]), vec!["NVME-V37"], "no MLPS");
    assert_eq!(lpa_rules(0x02, &[0x00, 0x05, 0x12]), vec!["NVME-V37"], "no MLPS (CSES only)");
    assert_eq!(lpa_rules(0x04, &[0x00, 0x05, 0x12]), vec!["NVME-V37"], "neither");
    assert_eq!(lpa_rules(0x02, &[0x05]), Vec::<&str>::new(), "05h needs CSES only");
    assert_eq!(lpa_rules(0x04, &[0x05]), vec!["NVME-V37"], "05h without CSES");
    assert_eq!(lpa_rules(0x02, &[0x00]), Vec::<&str>::new(), "00h alone does not need MLPS");
    assert_eq!(lpa_rules(0x02, &[0x00, 0x12]), Vec::<&str>::new(), "two of the three do not need MLPS");
    assert_eq!(lpa_rules(0x06, &[0x00, 0x05]), Vec::<&str>::new());
}

/// The rules after Identify with FRMW `frmw` and a Firmware Slot Information log page of `afi` (active firmware info) whose slots 1 to 7 hold `frs`.
fn fw_rules(frmw: u8, afi: u8, frs: &[u8; 8]) -> Vec<&'static str> {
    let mut h = H::new();
    let mut d = good_identify();
    d[260] = frmw;
    h.identify(1, 0, &d);
    let mut log = vec![0u8; 512];
    log[0] = afi;
    for s in 1..=7 {
        log[8 * s..8 * s + 8].copy_from_slice(frs);
    }
    let mut s = Sqe::new(aop::GET_LOG_PAGE, 0, 0xffff_ffff);
    s.cdw10 = lid::FW_SLOT as u32 | 127 << 16;
    s.prp1 = BUF;
    h.admin_ok(s, 0);
    h.c.mem_rd(BUF, &log);
    h.rules()
}

#[test]
fn firmware_slots() {
    // FRMW: bits 7:6 reserved, NOFS (3:1) 1 to 7
    for (frmw, bad) in [(0x02u8, false), (0x00, true), (0x01, true), (0x0e, false), (0x0f, false), (0x42, true), (0x82, true), (0x12, false), (0x20 | 0x02, false)] {
        assert_eq!(ident_rules(|d| d[260] = frmw), expect(bad, "NVME-V38"), "FRMW {frmw:#x}");
    }
    // the active slot (AFI bits 2:0) is one of the NOFS slots; the bits above are other fields
    let fr = b"1.0     ";
    for (frmw, afi, bad) in [(0x02u8, 1u8, false), (0x02, 2, true), (0x02, 0, true), (0x04, 2, false), (0x04, 3, true), (0x0e, 7, false), (0x0e, 0x10 | 7, false), (0x02, 0x10 | 2, true), (0x02, 0x10, true), (0x02, 0x80 | 1, false)] {
        assert_eq!(fw_rules(frmw, afi, fr), expect(bad, "NVME-V38"), "FRMW {frmw:#x} AFI {afi:#x}");
    }
}

#[test]
fn the_firmware_revision_is_that_of_the_active_slot() {
    assert_eq!(fw_rules(0x02, 1, b"1.0     "), Vec::<&str>::new());
    assert_eq!(fw_rules(0x02, 1, b"1.1     "), vec!["NVME-V26"]);
    assert_eq!(fw_rules(0x02, 1, b"1.0\0\0\0\0\0"), vec!["NVME-V26"], "padding is part of the revision");
    // only the active slot counts: slot 2 differs, slot 1 (active) matches
    let mut h = H::new();
    let mut d = good_identify();
    d[260] = 0x04;
    h.identify(1, 0, &d);
    for (afi, bad) in [(1u8, false), (2, true)] {
        let mut log = vec![0u8; 512];
        log[0] = afi;
        log[8..16].copy_from_slice(b"1.0     ");
        log[16..24].copy_from_slice(b"2.0     ");
        let mut s = Sqe::new(aop::GET_LOG_PAGE, 0, 0xffff_ffff);
        s.cdw10 = lid::FW_SLOT as u32 | 127 << 16;
        s.prp1 = BUF;
        h.admin_ok(s, 0);
        h.c.mem_rd(BUF, &log);
        assert_eq!(h.rules().contains(&"NVME-V26"), bad, "AFI {afi}");
        h.clear();
    }
}

#[test]
fn composite_temperature_thresholds() {
    // (WCTEMP, CCTEMP, bad): nonzero, WCTEMP not above CCTEMP
    for (wc, cc, bad) in [(0x157u16, 0x166u16, false), (0x166, 0x166, false), (0x167, 0x166, true), (1, 1, false), (0, 0x166, true), (0x157, 0, true), (0, 0, true), (0xffff, 0xffff, false)] {
        let r = ident_rules(|d| {
            d[266..268].copy_from_slice(&wc.to_le_bytes());
            d[268..270].copy_from_slice(&cc.to_le_bytes());
        });
        assert_eq!(r, expect(bad, "NVME-V39"), "WCTEMP {wc:#x} CCTEMP {cc:#x}");
    }
}

#[test]
fn abort_and_event_limits_allow_four_commands() {
    for (acl, aerl, bad) in [(3u8, 3u8, false), (2, 3, true), (3, 2, true), (0, 0, true), (4, 4, false), (255, 255, false)] {
        assert_eq!(ident_rules(|d| {
            d[258] = acl;
            d[259] = aerl;
        }), expect(bad, "NVME-V40"), "ACL {acl} AERL {aerl}");
    }
}

#[test]
fn the_power_state_descriptor() {
    let psd = |f: &dyn Fn(&mut Vec<u8>)| ident_rules(|d| f(d));
    // reserved bits: the lowest and highest of every reserved range
    for (hi, lo) in [(31usize, 26usize), (23, 16), (127, 125), (119, 117), (111, 109), (103, 101), (149, 144), (159, 152), (181, 179), (223, 220), (239, 235)] {
        for bit in [lo, hi] {
            assert_eq!(psd(&|d| set_bit(d, 2048, bit)), vec!["NVME-V41"], "reserved bit {bit}");
        }
    }
    // the bit next to a reserved range belongs to a defined field (MXPS, NOPS, ENLAT, EXLAT, IDLP, IPS 01b / 10b, ACTP, APW, APS 01b / 10b, EPFRT): nothing is raised
    for bit in [24usize, 25, 32, 95, 128, 143, 150, 151, 160, 175, 176, 178, 182, 183, 184] {
        let r = psd(&|d| set_bit(d, 2048, bit));
        assert!(!r.contains(&"NVME-V41"), "bit {bit}: {r:?}");
    }
    // IPS 11b and APS 11b are reserved, 01b and 10b are scales
    assert_eq!(psd(&|d| {
        set_bit(d, 2048, 150);
        set_bit(d, 2048, 151);
    }), vec!["NVME-V41"], "IPS 11b");
    assert_eq!(psd(&|d| {
        set_bit(d, 2048, 182);
        set_bit(d, 2048, 183);
    }), vec!["NVME-V41"], "APS 11b");
    // MBWS 0 to 5 are scales, 6 and 7 are reserved
    for (mbws, bad) in [(0u8, false), (5, false), (6, true), (7, true)] {
        assert_eq!(psd(&|d| d[2048 + 29] = mbws), expect(bad, "NVME-V41"), "MBWS {mbws}");
    }
    // vault and recovery times 1 to 99, 100 to 255 reserved; time scales 0h to Ch
    for (byte, name) in [(2048 + 25usize, "EPFVT"), (2048 + 24, "FQVT"), (2048 + 23, "EPFRT")] {
        for (v, bad) in [(0u8, false), (99, false), (100, true), (255, true)] {
            assert_eq!(psd(&|d| d[byte] = v), expect(bad, "NVME-V41"), "{name} {v}");
        }
    }
    for (byte, shift, name) in [(2048 + 27usize, 0, "EPFVTS"), (2048 + 26, 4, "FQVTS"), (2048 + 26, 0, "EPFRTS")] {
        for (v, bad) in [(0u8, false), (0xc, false), (0xd, true), (0xf, true)] {
            assert_eq!(psd(&|d| d[byte] = v << shift), expect(bad, "NVME-V41"), "{name} {v:#x}");
        }
    }
    // MIIELL needs the Idle I/O Exit Latency Limit capability (CTRATT.IIELLSS)
    assert_eq!(psd(&|d| d[2048 + 30] = 1), vec!["NVME-V41"]);
    assert_eq!(psd(&|d| {
        d[2048 + 30] = 1;
        d[96..100].copy_from_slice(&(2u32 << 23).to_le_bytes());
    }), Vec::<&str>::new());
}

#[test]
fn power_state_relative_values_are_below_the_number_of_power_states() {
    // RRT (100:96) byte 12, RRL (108:104) byte 13, RWT (116:112) byte 14, RWL (124:120) byte 15; NPSS + 1 power states
    for (npss, v, bad) in [(0u8, 0u8, false), (0, 1, true), (1, 1, false), (1, 2, true), (31, 31, false), (2, 2, false), (2, 3, true)] {
        for (byte, name) in [(2048 + 12usize, "RRT"), (2048 + 13, "RRL"), (2048 + 14, "RWT"), (2048 + 15, "RWL")] {
            assert_eq!(ident_rules(|d| {
                d[263] = npss;
                d[byte] = v;
            }), expect(bad, "NVME-V41"), "NPSS {npss} {name} {v}");
        }
    }
    // NPSS is at most 31
    for (npss, bad) in [(0u8, false), (31, false), (32, true), (255, true)] {
        assert_eq!(ident_rules(|d| d[263] = npss), expect(bad, "NVME-V41"), "NPSS {npss}");
    }
}

/// An NQN field of 256 bytes: `s` then `pad`.
fn nqn_field(s: &[u8], pad: u8) -> impl FnOnce(&mut Vec<u8>) {
    let mut f = s.to_vec();
    f.resize(256, pad);
    move |d: &mut Vec<u8>| d[768..1024].copy_from_slice(&f)
}

#[test]
fn the_subsystem_nqn() {
    let ok: [&[u8]; 5] = [b"nqn.2026-12.io.carc:nvme-model", b"nqn.2014-08.org.nvmexpress:uuid:f81d4fae-7dec-11d0-a765-00a0c91e6bf6", b"nqn.2014-08.com.example", b"nqn.2026-01.a-b.c", b"nqn.2026-12.io.carc:a.b:c_d-e"];
    for s in ok {
        assert_eq!(ident_rules(nqn_field(s, 0)), Vec::<&str>::new(), "{}", String::from_utf8_lossy(s));
    }
    let bad: [&[u8]; 11] = [b"", b"xqn.2026-12.io.carc", b"nqn.2026-13.io.carc", b"nqn.2026-00.io.carc", b"nqn.2026-1.io.carc", b"nqn.2026-12", b"nqn.2026-12.", b"nqn.2026-12.io..carc", b"nqn.2026-12.io.carc:a b", b"nqn.2026-12.io.ca rc", b"nqn.2026-12.io.carc:\x01"];
    for s in bad {
        assert_eq!(ident_rules(nqn_field(s, 0)), vec!["NVME-V42"], "{}", String::from_utf8_lossy(s));
    }
    // space padding leaves no terminator; a byte after the NUL is not zero
    assert_eq!(ident_rules(nqn_field(b"nqn.2026-12.io.carc", b' ')), vec!["NVME-V42"]);
    assert_eq!(ident_rules(|d| {
        nqn_field(b"nqn.2026-12.io.carc", 0)(d);
        d[1000] = b'x';
    }), vec!["NVME-V42"]);
    // at most 223 bytes before the NUL (the field is 256 bytes)
    for (n, bad) in [(223usize, false), (224, true), (255, true)] {
        let mut s = b"nqn.2026-12.io.carc:".to_vec();
        s.resize(n, b'a');
        assert_eq!(ident_rules(nqn_field(&s, 0)), expect(bad, "NVME-V42"), "{n} bytes");
    }
    // 256 bytes without a NUL
    assert_eq!(ident_rules(|d| d[768..1024].fill(b'a')), vec!["NVME-V42"]);
}

#[test]
fn volatile_write_cache_attributes() {
    // static: FB 10b or 11b from revision 1.4 (00b up to 1.3, 01b reserved)
    for (vwc, bad) in [(0x07u8, false), (0x05, false), (0x03, true), (0x01, true), (0x00, true), (0x06, false)] {
        assert_eq!(ident_rules(|d| d[525] = vwc), expect(bad, "NVME-V43"), "VWC {vwc:#x}");
    }
    assert_eq!(ident_rules_vs(0x0001_0300, |d| d[525] = 0x01), Vec::<&str>::new(), "FB 00b up to revision 1.3");
    assert_eq!(ident_rules_vs(0x0001_0400, |d| d[525] = 0x01), vec!["NVME-V43"], "FB 00b from revision 1.4");
    assert_eq!(ident_rules_vs(0x0001_0300, |d| d[525] = 0x03), vec!["NVME-V43"], "FB 01b is reserved in every revision");
    // Flush with NSID FFFFFFFFh: FB 11b when it succeeds, 10b when it is rejected with Invalid Namespace or Format
    for (vwc, st, bad) in [(0x07u8, Status::SUCCESS, false), (0x07, Status::INVALID_NS_OR_FORMAT, true), (0x05, Status::SUCCESS, true), (0x05, Status::INVALID_NS_OR_FORMAT, false)] {
        let mut d = good_identify();
        d[525] = vwc;
        let mut h = io_h(&d);
        io_st(&mut h, Sqe::new(nop::FLUSH, 0, 0xffff_ffff), st);
        assert_eq!(h.rules(), expect(bad, "NVME-V43"), "VWC {vwc:#x} Flush {st:?}");
    }
    // a Flush of one namespace says nothing about FB
    let mut d = good_identify();
    d[525] = 0x05;
    let mut h = io_h(&d);
    io_st(&mut h, Sqe::new(nop::FLUSH, 0, 1), Status::SUCCESS);
    assert_eq!(h.rules(), Vec::<&str>::new());
    // VWCP: the Volatile Write Cache feature (06h) works exactly when the bit is set
    for (vwc, st, bad) in [(0x07u8, Status::SUCCESS, false), (0x07, Status::INVALID_FIELD, true), (0x06, Status::SUCCESS, true), (0x06, Status::INVALID_FIELD, false)] {
        let mut d = good_identify();
        d[525] = vwc;
        let mut h = io_h(&d);
        let mut s = Sqe::new(aop::SET_FEATURES, 0, 0);
        s.cdw10 = fid::VOLATILE_WC as u32;
        s.cdw11 = 1;
        admin_st(&mut h, s, st);
        assert_eq!(h.rules(), expect(bad, "NVME-V43"), "VWC {vwc:#x} Set Features {st:?}");
    }
}

#[test]
fn format_nvm_attributes() {
    // static: reserved bits 7:4; SENS (1) and FNS (0) are 0 when FNVMBS (3) is 1
    for (fna, bad) in [(0x00u8, false), (0x10, true), (0x80, true), (0x0f ^ 0x08, false), (0x08, false), (0x09, true), (0x0a, true), (0x0b, true), (0x04, false)] {
        // (the reserved bits are NVME-V45 as well)
        assert_eq!(ident_rules(|d| d[524] = fna).contains(&"NVME-V44"), bad, "FNA {fna:#x}");
    }
    // Format NVM with NSID FFFFFFFFh: FNVMBS is 0 when it succeeds and 1 when it is rejected; a Format of NSID 1 says nothing
    for (fna, nsid, st, bad) in [
        (0x00u8, 0xffff_ffffu32, Status::SUCCESS, false),
        (0x08, 0xffff_ffff, Status::SUCCESS, true),
        (0x00, 0xffff_ffff, Status::INVALID_NS_OR_FORMAT, true),
        (0x08, 0xffff_ffff, Status::INVALID_NS_OR_FORMAT, false),
        (0x08, 1, Status::SUCCESS, false),
        (0x00, 1, Status::SUCCESS, false),
    ] {
        let mut d = good_identify();
        d[524] = fna;
        let mut h = io_h(&d);
        admin_st(&mut h, Sqe::new(aop::FORMAT_NVM, 0, nsid), st);
        assert_eq!(h.rules(), expect(bad, "NVME-V44"), "FNA {fna:#x} Format NSID {nsid:#x} {st:?}");
    }
    // the rejection is not a valid command failing (NVME-V10)
    let mut d = good_identify();
    d[524] = 0x08;
    let mut h = io_h(&d);
    admin_st(&mut h, Sqe::new(aop::FORMAT_NVM, 0, 0xffff_ffff), Status::INVALID_NS_OR_FORMAT);
    assert!(!h.rules().contains(&"NVME-V10"));
}

#[test]
fn oacs_says_whether_format_nvm_works() {
    for (oacs, st, bad) in [(0x0002u16, Status::SUCCESS, false), (0x0000, Status::SUCCESS, true), (0x0002, Status::INVALID_OPCODE, true), (0x0000, Status::INVALID_OPCODE, false), (0x000a, Status::SUCCESS, false)] {
        let mut d = good_identify();
        d[256..258].copy_from_slice(&oacs.to_le_bytes());
        let mut h = io_h(&d);
        admin_st(&mut h, Sqe::new(aop::FORMAT_NVM, 0, 1), st);
        assert_eq!(h.rules(), expect(bad, "NVME-V46"), "OACS {oacs:#x} Format {st:?}");
    }
    // the order does not matter: a Format that succeeded before Identify Controller was read is judged when the data arrives
    let mut h = H::new();
    admin_st(&mut h, Sqe::new(aop::FORMAT_NVM, 0, 1), Status::SUCCESS);
    let mut d = good_identify();
    d[256] = 0;
    h.identify(1, 0, &d);
    assert_eq!(h.rules(), vec!["NVME-V46"]);
}

#[test]
fn reserved_bits_and_bytes_of_identify_controller_are_zero() {
    // (byte, mask of the reserved bits): setting any one of them is NVME-V45, every other bit of a defined field is left alone
    let fields: [(usize, u8, &str); 15] = [
        (522, 0xfe, "FUSES 7:1"),
        (76, 0xf0, "CMIC"),
        (102, 0xf8, "BPCAP"),
        (253, 0xfc, "NVMSR"),
        (255, 0xfc, "MEC"),
        (256 + 1, 0xc0, "OACS 15:14"),
        (264, 0xfe, "AVSCC"),
        (521, 0xe0, "ONCS 15:13"),
        (523, 0xff, "FUSES 15:8"),
        (524, 0xf0, "FNA"),
        (525, 0xf8, "VWC"),
        (530, 0xfe, "ICSVSCC"),
        (531, 0xf8, "NWPC"),
        (534, 0xe0, "CDFS 7:5"),
        (535, 0xff, "CDFS 15:8"),
    ];
    for (at, mask, name) in fields {
        for bit in 0..8 {
            let r = ident_rules(|d| d[at] |= 1 << bit);
            assert_eq!(r.contains(&"NVME-V45"), mask >> bit & 1 != 0, "{name} bit {bit}: {r:?}");
        }
    }
    // FUSES bit 0 (FCWS) and the bits below the reserved ones are defined; VWCR is 0 while VWCRV is clear
    assert_eq!(ident_rules(|d| d[522] = 1), Vec::<&str>::new());
    assert_eq!(ident_rules(|d| d[254] = 1), vec!["NVME-V45"]);
    assert_eq!(ident_rules(|d| d[254] = 0x80 | 1), Vec::<&str>::new());
    // SGLS: reserved bits 31:22 and 7:3
    for (bit, bad) in [(21usize, false), (22, true), (31, true), (3, true), (7, true), (2, false), (8, false), (15, false)] {
        let r = ident_rules(|d| {
            let v = 0x0005_0002u32 | 1 << bit;
            d[536..540].copy_from_slice(&v.to_le_bytes());
        });
        assert_eq!(r.contains(&"NVME-V45"), bad, "SGLS bit {bit}");
    }
    // the capabilities this controller does not offer: KAS, CQT, CCRL
    for at in [320usize, 321, 386, 387, 1807] {
        assert_eq!(ident_rules(|d| d[at] = 1), vec!["NVME-V45"], "byte {at}");
    }
    // reserved byte ranges: both ends are checked, the byte outside is a defined (optional) field
    for (lo, hi) in [(108usize, 109usize), (144, 239), (359, 359), (363, 367), (424, 511), (1024, 1791), (1792, 1806), (1808, 2047)] {
        for at in [lo, hi] {
            assert_eq!(ident_rules(|d| d[at] = 1), vec!["NVME-V45"], "byte {at} of {hi}:{lo}");
        }
    }
    for at in [107usize, 110, 143, 240, 252, 358, 360, 362, 368, 423, 2080] {
        let r = ident_rules(|d| d[at] = 1);
        assert!(!r.contains(&"NVME-V45"), "byte {at}: {r:?}");
    }
}

// ---- timing: RTD3R and RTD3E (NVME-V31, V32) --------------------------------------------------------------------------------

/// (rule id, clock in ps) of what is raised when the controller reports RTD3R of `us` and CC.EN is set at clock 200, followed by the reads `reads`
/// of CSTS (clocks after the enable, CSTS value), at `ps` picoseconds per clock.
fn rtd3r_run(ps: u64, us: u32, reads: &[(u64, u32)]) -> Vec<(&'static str, u64)> {
    let mut h = H::new();
    h.c.ps_per_clock = ps;
    let mut d = good_identify();
    d[84..88].copy_from_slice(&us.to_le_bytes());
    h.identify(1, 0, &d);
    h.clear();
    at(&mut h.c, 100);
    h.c.wr(CC, cc::build(false, 0, 0, 0, 0, 6, 4));
    h.c.rd(CSTS, 0);
    at(&mut h.c, 200);
    h.c.wr(CC, cc::build(true, 0, 0, 0, 0, 6, 4));
    for &(dt, v) in reads {
        at(&mut h.c, 200 + dt);
        h.c.rd(CSTS, v);
    }
    h.c.viol.iter().map(|v| (v.rule.id(), v.t)).collect()
}

fn rtd3e_run(ps: u64, us: u32, shn: u32, reads: &[(u64, u32)]) -> Vec<(&'static str, u64)> {
    let mut h = H::new();
    h.c.ps_per_clock = ps;
    let mut d = good_identify();
    d[88..92].copy_from_slice(&us.to_le_bytes());
    h.identify(1, 0, &d);
    h.clear();
    at(&mut h.c, 200);
    h.c.wr(CC, cc::build(true, 0, 0, 0, shn, 6, 4));
    for &(dt, shst) in reads {
        at(&mut h.c, 200 + dt);
        h.c.rd(CSTS, 1 | shst << 2);
    }
    h.c.viol.iter().map(|v| (v.rule.id(), v.t)).collect()
}

#[test]
fn ready_may_take_rtd3r_microseconds_to_the_picosecond() {
    // RTD3R = 2 us = 2,000,000 ps: a read at exactly that is legal, one picosecond later is not
    let none: Vec<(&str, u64)> = vec![];
    assert_eq!(rtd3r_run(2_000_000, 2, &[(1, 0), (1, 1)]), none, "exactly 2,000,000 ps");
    assert_eq!(rtd3r_run(2_000_001, 2, &[(1, 0), (2, 1)]), vec![("NVME-V32", 201 * 2_000_001)], "2,000,001 ps");
    assert_eq!(rtd3r_run(1_000_000, 2, &[(2, 0), (3, 1)]), none, "two clocks of 1,000,000 ps");
    assert_eq!(rtd3r_run(1_000_000, 2, &[(3, 0), (4, 1)]), vec![("NVME-V32", 203 * 1_000_000)], "three clocks of 1,000,000 ps");
    assert_eq!(rtd3r_run(1_999_999, 2, &[(1, 0), (2, 1)]), none, "1,999,999 ps");
    // the simulator clock (4000 ps): 500 clocks
    assert_eq!(rtd3r_run(4000, 2, &[(500, 0), (501, 1)]), none);
    assert_eq!(rtd3r_run(4000, 2, &[(501, 0), (502, 1)]), vec![("NVME-V32", 701 * 4000)]);
}

#[test]
fn rtd3r_is_judged_on_the_reads_not_on_the_completion_read() {
    let none: Vec<(&str, u64)> = vec![];
    // the last read that still showed RDY = 0 was inside RTD3R; the read that showed RDY = 1 came late because the host polled slowly
    assert_eq!(rtd3r_run(4000, 2, &[(499, 0), (2000, 1)]), none);
    // the first read beyond RTD3R names the violation, not a later one
    assert_eq!(rtd3r_run(4000, 2, &[(400, 0), (501, 0), (502, 0), (600, 1)]), vec![("NVME-V32", 701 * 4000)]);
    // RTD3R = 0: not reported
    assert_eq!(rtd3r_run(4000, 0, &[(2000, 0), (2001, 1)]), none);
    // judged when the wait ends: no read of RDY = 1 yet
    assert_eq!(rtd3r_run(4000, 2, &[(501, 0)]), none);
    // a controller that exceeds the whole CAP.TO window is NVME-V1 and nothing more
    assert_eq!(rtd3r_run(4000, 2, &[(501, 0), (2113, 0), (2114, 1)]).iter().map(|x| x.0).collect::<Vec<_>>(), vec!["NVME-V1"]);
}

#[test]
fn rtd3r_is_judged_when_identify_arrives_after_the_enable() {
    // the first enable of a session is before Identify Controller is read: the read that showed RDY = 0 late is judged then
    for (dt, bad) in [(500u64, false), (501, true)] {
        let mut c = Checker::new();
        let v = cap(63, 0, 4).encode();
        c.rd(0, v as u32);
        c.rd(4, (v >> 32) as u32);
        c.rd(VS, 0x0002_0100);
        c.wr(AQA, 0x000f_000f);
        c.wr(ASQ, ASQ_B as u32);
        c.wr(ACQ, ACQ_B as u32);
        at(&mut c, 100);
        c.wr(CC, cc::build(true, 0, 0, 0, 0, 6, 4));
        at(&mut c, 100 + dt);
        c.rd(CSTS, 0);
        at(&mut c, 100 + dt + 1);
        c.rd(CSTS, 1);
        assert!(c.viol.is_empty());
        let mut h = H { c, tail: 0, cq_seen: 0, phase: true, cid: 1, io_tail: 0, io_seen: 0, io_phase: true, dstrd: 1 };
        h.identify(1, 0, &good_identify());
        assert_eq!(h.rules(), expect(bad, "NVME-V32"), "late by {dt} clocks");
        if bad {
            assert_eq!(h.c.viol[0].t, (100 + dt) * 4000);
        }
    }
}

#[test]
fn shutdown_may_take_rtd3e_microseconds_to_the_picosecond() {
    let none: Vec<(&str, u64)> = vec![];
    assert_eq!(rtd3e_run(2_000_000, 2, 1, &[(1, 1), (1, 2)]), none, "exactly 2,000,000 ps");
    assert_eq!(rtd3e_run(2_000_001, 2, 1, &[(1, 1), (2, 2)]), vec![("NVME-V31", 201 * 2_000_001)], "2,000,001 ps");
    assert_eq!(rtd3e_run(1_000_000, 2, 1, &[(2, 1), (3, 2)]), none);
    assert_eq!(rtd3e_run(1_000_000, 2, 1, &[(3, 1), (4, 2)]), vec![("NVME-V31", 203 * 1_000_000)]);
    assert_eq!(rtd3e_run(1_999_999, 2, 1, &[(1, 1), (2, 2)]), none, "1,999,999 ps");
    assert_eq!(rtd3e_run(4000, 2, 1, &[(500, 1), (501, 2)]), none);
    assert_eq!(rtd3e_run(4000, 2, 1, &[(501, 1), (502, 2)]), vec![("NVME-V31", 701 * 4000)]);
    // judged on the reads, not on the completion read; RTD3E = 0 is not reported; an abrupt shutdown (10b) has no entry latency
    assert_eq!(rtd3e_run(4000, 2, 1, &[(499, 1), (2000, 2)]), none);
    assert_eq!(rtd3e_run(4000, 0, 1, &[(2000, 1), (2001, 2)]), none);
    assert_eq!(rtd3e_run(4000, 2, 2, &[(501, 1), (2000, 2)]), none);
    // the whole CAP.TO window exceeded is NVME-V3 and nothing more
    assert_eq!(rtd3e_run(4000, 2, 1, &[(501, 1), (2113, 1), (2114, 2)]).iter().map(|x| x.0).collect::<Vec<_>>(), vec!["NVME-V3"]);
}

// ---- events (NVME-V33, V34) --------------------------------------------------------------------------------------------------

/// The rules after a Namespace Attribute Changed style event `dw0` completes the Asynchronous Event Request of a controller with OAES `oaes`
/// whose host set Asynchronous Event Configuration to `aec`.
fn notice_rules(oaes: u32, aec: Option<u32>, dw0: u32) -> Vec<&'static str> {
    let mut h = H::new();
    let mut d = good_identify();
    d[92..96].copy_from_slice(&oaes.to_le_bytes());
    h.identify(1, 0, &d);
    if let Some(a) = aec {
        let mut s = Sqe::new(aop::SET_FEATURES, 0, 0);
        s.cdw10 = fid::ASYNC_EVENT_CFG as u32;
        s.cdw11 = a;
        h.admin_ok(s, 0);
    }
    let cid = h.submit(Sqe::new(aop::ASYNC_EVENT, 0, 0));
    h.complete(cid, Status::SUCCESS, dw0);
    h.rules()
}

#[test]
fn the_namespace_notice_needs_oaes_and_the_event_configuration() {
    const NOTICE: u32 = 0x0004_0002;
    assert_eq!(notice_rules(0x100, Some(0x100), NOTICE), Vec::<&str>::new());
    assert_eq!(notice_rules(0, Some(0x100), NOTICE), vec!["NVME-V33"], "OAES.NSAN clear");
    assert_eq!(notice_rules(0x100, None, NOTICE), vec!["NVME-V34"], "never enabled");
    assert_eq!(notice_rules(0x100, Some(0xfeff), NOTICE), vec!["NVME-V34"], "bit 8 clear in the configuration");
    assert_eq!(notice_rules(0x100, Some(0x100 | 0xff), NOTICE), Vec::<&str>::new());
    assert_eq!(notice_rules(0, None, NOTICE), vec!["NVME-V33", "NVME-V34"]);
    // other events: information 1 of the notice type, another type
    assert_eq!(notice_rules(0, None, 0x0004_0102), Vec::<&str>::new());
    assert_eq!(notice_rules(0, None, 0x0001_0000), Vec::<&str>::new());
    assert_eq!(notice_rules(0, None, 0x0004_0001), Vec::<&str>::new());
}

#[test]
fn a_controller_reset_clears_the_event_configuration() {
    let mut h = H::new();
    h.identify(1, 0, &good_identify());
    let mut s = Sqe::new(aop::SET_FEATURES, 0, 0);
    s.cdw10 = fid::ASYNC_EVENT_CFG as u32;
    s.cdw11 = 0x100;
    h.admin_ok(s, 0);
    // reset and enable again
    at(&mut h.c, 100);
    h.c.wr(CC, cc::build(false, 0, 0, 0, 0, 6, 4));
    h.c.rd(CSTS, 0);
    at(&mut h.c, 101);
    h.c.wr(CC, cc::build(true, 0, 0, 0, 0, 6, 4));
    h.c.rd(CSTS, 1);
    h.tail = 0;
    h.cq_seen = 0;
    h.phase = true;
    h.clear();
    let cid = h.submit(Sqe::new(aop::ASYNC_EVENT, 0, 0));
    h.complete(cid, Status::SUCCESS, 0x0004_0002);
    assert_eq!(h.rules(), vec!["NVME-V34"]);
}

// ---- closers of the source-mutation survivors of the Identify Controller checks (round 3) -----------------------------------

#[test]
fn the_last_identifier_of_a_full_controller_list_is_checked_for_order() {
    // NVME-V30: the 2,047th identifier is part of the ascending-order check
    let mut ids: Vec<u16> = (1..=2047).collect();
    assert_eq!(controller_list(0x13, 0, &ids, None), Vec::<&str>::new());
    ids[2046] = 5;
    assert_eq!(controller_list(0x13, 0, &ids, None), vec!["NVME-V30"]);
}

#[test]
fn identify_version_zero_is_wrong_even_when_vs_reads_zero() {
    // NVME-V27: VER = VS = 0 agree with each other, and 0 is not a version
    assert!(ident_rules_vs(0, |_| {}).contains(&"NVME-V27"));
    assert!(!ident_rules_vs(0x0001_0000, |_| {}).contains(&"NVME-V27"));
}

#[test]
fn lpa_bit_7_is_the_only_reserved_bit_checked_statically() {
    // NVME-V37: bit 0 (SMART per namespace) is defined, bit 7 reserved
    assert_eq!(lpa_rules(0x27, &[]), Vec::<&str>::new());
    assert_eq!(lpa_rules(0x01, &[]), Vec::<&str>::new());
    assert_eq!(lpa_rules(0x80, &[]), vec!["NVME-V37"]);
    assert_eq!(lpa_rules(0x81, &[]), vec!["NVME-V37"]);
}

#[test]
fn lpa_with_mlps_and_cses_but_no_other_bits_is_accepted_after_the_three_log_pages() {
    // NVME-V37: 0x22 = MLPS + CSES; bit 2 is not needed
    assert_eq!(lpa_rules(0x22, &[0x00, 0x05, 0x12]), Vec::<&str>::new());
    assert_eq!(lpa_rules(0x23, &[0x00, 0x05, 0x12]), Vec::<&str>::new());
    // log page 00h alone does not need CSES
    assert_eq!(lpa_rules(0x04, &[0x00]), Vec::<&str>::new());
    assert_eq!(lpa_rules(0x00, &[0x00]), Vec::<&str>::new());
    assert_eq!(lpa_rules(0x00, &[0x12]), Vec::<&str>::new());
}

#[test]
fn wctemp_and_cctemp_must_be_reported_from_revision_1_2_exactly() {
    // NVME-V39: 1.1.255 is below 1.2.0
    for (vs, bad) in [(0x0001_0100u32, false), (0x0001_01ff, false), (0x0001_0200, true), (0x0001_0300, true)] {
        let r = ident_rules_vs(vs, |d| {
            d[266..270].fill(0);
        });
        assert_eq!(r.contains(&"NVME-V39"), bad, "VS {vs:#x}");
    }
}

/// A controller of revision `vs` with the Identify data `d` read and one I/O queue pair.
fn io_h_vs(vs: u32, d: &mut [u8]) -> H {
    let mut h = H::new();
    h.c.rd(VS, vs);
    d[80..84].copy_from_slice(&vs.to_le_bytes());
    h.identify(1, 0, d);
    h.identify_ns(2048, 9);
    h.num_queues(4);
    h.create_cq(1, 15, 1, true);
    h.create_sq(1, 1, 15);
    h
}

#[test]
fn flush_of_all_namespaces_is_checked_against_fb_in_every_revision() {
    // NVME-V43: before revision 1.4 FB 00b says nothing, but FB 10b / 11b still have to match the Flush outcome
    for (vs, vwc, st, bad) in [
        (0x0001_0300u32, 0x01u8, Status::SUCCESS, false),
        (0x0001_0300, 0x01, Status::INVALID_NS_OR_FORMAT, false),
        (0x0001_0300, 0x05, Status::SUCCESS, true),
        (0x0001_0300, 0x05, Status::INVALID_NS_OR_FORMAT, false),
        (0x0001_0300, 0x07, Status::SUCCESS, false),
        (0x0001_0300, 0x07, Status::INVALID_NS_OR_FORMAT, true),
        (0x0001_0400, 0x05, Status::SUCCESS, true),
        (0x0001_0400, 0x07, Status::INVALID_NS_OR_FORMAT, true),
    ] {
        let mut d = good_identify();
        d[525] = vwc;
        let mut h = io_h_vs(vs, &mut d);
        io_st(&mut h, Sqe::new(nop::FLUSH, 0, 0xffff_ffff), st);
        assert_eq!(h.rules(), expect(bad, "NVME-V43"), "VS {vs:#x} VWC {vwc:#x} Flush {st:?}");
    }
}

// ---- closers of the source-mutation survivors of the register checks (round 3) ----------------------------------------------

#[test]
fn cap_reserved_bits_each_raise_nvme_v5_and_their_neighbours_do_not() {
    let base = cap(63, 0, 4).encode();
    // CAP[23:19] reserved: every bit; CAP[18:17] (AMS), CAP[24] and CAP[63:62] / CAP[61] (NSSES)
    for bit in 0..64u32 {
        let v = base | 1u64 << bit;
        if bit < 16 || (24..32).contains(&bit) || (32..62).contains(&bit) && bit != 61 {
            continue; // MQES, TO and the other defined fields change other things; only the reserved ranges and their edges are probed
        }
        let mut c = Checker::new();
        c.rd(0, v as u32);
        c.rd(4, (v >> 32) as u32);
        let reserved = (19..=23).contains(&bit) || bit >= 62;
        assert_eq!(c.rules().contains(&Rule::CapSanity), reserved, "CAP bit {bit}");
    }
}

#[test]
fn mpsmin_equal_to_mpsmax_is_legal_above_it_is_not() {
    for (mn, mx, bad) in [(2u8, 2u8, false), (2, 3, false), (3, 2, true), (0, 0, false), (15, 15, false)] {
        let mut c = Checker::new();
        let v = cap(63, mn, mx).encode();
        c.rd(0, v as u32);
        c.rd(4, (v >> 32) as u32);
        assert_eq!(c.rules().contains(&Rule::CapSanity), bad, "MPSMIN {mn} MPSMAX {mx}");
    }
}

#[test]
fn vs_must_be_one_of_the_eleven_defined_versions() {
    let defined = [0x0001_0000u32, 0x0001_0100, 0x0001_0200, 0x0001_0201, 0x0001_0300, 0x0001_0400, 0x0002_0000, 0x0002_0100, 0x0002_0200, 0x0002_0300, 0x0002_0400];
    for v in defined {
        let mut c = Checker::new();
        c.rd(VS, v);
        assert!(!c.rules().contains(&Rule::VersionDefined), "VS {v:#x} is defined");
    }
    // every defined version, one below and one above it
    for v in defined {
        for bad in [v.wrapping_sub(1), v + 1] {
            if defined.contains(&bad) {
                continue;
            }
            let mut c = Checker::new();
            c.rd(VS, bad);
            assert!(c.rules().contains(&Rule::VersionDefined), "VS {bad:#x} is not defined");
        }
    }
    for bad in [0u32, 0x0000_ffff, 0x0001_00ff, 0x0001_0101, 0x0003_0000] {
        let mut c = Checker::new();
        c.rd(VS, bad);
        assert!(c.rules().contains(&Rule::VersionDefined), "VS {bad:#x} is not defined");
    }
}

/// A checker with 65 MSI-X vectors programmed and a completion queue on vector `iv` that is masked: one completion is held back.
fn mx_big(iv: u16) -> H {
    let mut h = H::new();
    h.c.msix_table = true;
    h.c.vectors = 65;
    for v in 0..65 {
        mx_program(&mut h.c, v);
    }
    h.identify_ctrl(3, 3, 0x0d);
    h.identify_ns(2048, 9);
    h.num_queues(4);
    h.create_cq(1, 15, iv, true);
    h.create_sq(1, 1, 15);
    h.c.wr(MSIX_TABLE + 16 * iv as u64 + 12, 1);
    h.clear();
    h.io(rw(nop::FLUSH, 0, 1));
    let cid = h.cid - 1;
    h.io_cqe(cid, h.io_tail);
    h
}

#[test]
fn the_pba_of_a_held_vector_is_checked_at_its_own_bit_in_its_own_dword() {
    // vector 33 is bit 1 of PBA dword 1: bits 0 and 2 set around it must not satisfy it
    let mut h = mx_big(33);
    h.c.rd(MSIX_PBA + 4, 0b101);
    assert!(h.rules().contains(&"NVME-I7"), "bit 1 of dword 1 clear");
    let mut h = mx_big(33);
    h.c.rd(MSIX_PBA + 4, 0b010);
    assert!(!h.rules().contains(&"NVME-I7"), "bit 1 of dword 1 set");
    // vector 31 is bit 31 of dword 0, vector 32 bit 0 of dword 1
    let mut h = mx_big(31);
    h.c.rd(MSIX_PBA, 1);
    assert!(h.rules().contains(&"NVME-I7"), "vector 31");
    let mut h = mx_big(31);
    h.c.rd(MSIX_PBA, 1 << 31);
    assert!(!h.rules().contains(&"NVME-I7"), "vector 31 set");
    // vector 64 lives in the second quadword of the PBA, which a 65-vector table has
    let mut h = mx_big(64);
    h.c.rd(MSIX_PBA + 8, 0);
    assert!(h.rules().contains(&"NVME-I7"), "vector 64");
    let mut h = mx_big(64);
    h.c.rd(MSIX_PBA + 8, 1);
    assert!(!h.rules().contains(&"NVME-I7"), "vector 64 set");
}

// ---- closers of the source-mutation survivors of the controller register and command checks (round 3) -----------------------

/// A checker for a controller with CAP `cp`, AQA 16 / 16 entries, ASQ / ACQ at `asq` / `acq`, enabled with CC.MPS `mps` at time 0.
fn enabled(cp: Cap, asq: u32, acq: u32, mps: u32) -> Checker {
    let mut c = Checker::new();
    let v = cp.encode();
    c.rd(0, v as u32);
    c.rd(4, (v >> 32) as u32);
    c.wr(AQA, 0x000f_000f);
    c.wr(ASQ, asq);
    c.wr(ACQ, acq);
    c.wr(CC, cc::build(true, 0, mps, 0, 0, 6, 4));
    c
}

#[test]
fn rdy_may_stay_set_for_the_whole_window_plus_the_margin_after_en_is_cleared() {
    // NVME-V2: CAP.TO = 1 unit = 2048 clocks, margin 64 clocks (defined here): the end of the window is legal
    for (dt, bad) in [(2048 + 64, false), (2048 + 65, true)] {
        let mut c = enabled(cap(63, 0, 4), ASQ_B as u32, ACQ_B as u32, 0);
        c.rd(CSTS, 1);
        at(&mut c, 100);
        c.wr(CC, cc::build(false, 0, 0, 0, 0, 6, 4));
        at(&mut c, 100 + dt);
        c.rd(CSTS, 1);
        assert_eq!(c.rules().contains(&Rule::RdyClearWithinTo), bad, "delay {dt}");
    }
}

#[test]
fn shutdown_may_take_the_whole_window_plus_the_margin() {
    // NVME-V3: the window is CAP.TO plus the margin, the same as for RDY
    for (dt, bad) in [(2048 + 64, false), (2048 + 65, true)] {
        let mut c = enabled(cap(63, 0, 4), ASQ_B as u32, ACQ_B as u32, 0);
        c.rd(CSTS, 1);
        at(&mut c, 100);
        c.wr(CC, cc::build(true, 0, 0, 0, 1, 6, 4));
        at(&mut c, 100 + dt);
        c.rd(CSTS, 1 | 1 << 2);
        assert_eq!(c.rules().contains(&Rule::ShutdownWithinTo), bad, "delay {dt}");
    }
}

#[test]
fn aqa_asq_and_acq_read_back_what_was_written() {
    // NVME-V4: AQA reserved bits read 0; ASQ[11:0] and ACQ[11:0] read 0; the upper dwords read back exactly
    let run = |wr: u64, w: u32, rd: u64, v: u32| {
        let mut c = Checker::new();
        c.wr(wr, w);
        c.rd(rd, v);
        c.rules().contains(&Rule::AdminQueuePersist)
    };
    assert!(!run(AQA, 0xffff_ffff, AQA, 0x0fff_0fff));
    assert!(run(AQA, 0xffff_ffff, AQA, 0x0fff_0ffe));
    assert!(run(AQA, 0x000f_000f, AQA, 0x000f_000e));
    for base in [ASQ, ACQ] {
        assert!(!run(base, 0x1234_5001, base, 0x1234_5000));
        assert!(run(base, 0x1234_5001, base, 0x1234_5001));
        assert!(run(base, 0x1234_5001, base, 0x1234_6000));
        assert!(run(base, 0x1234_5001, base, 0x1234_4000));
        assert!(!run(base + 4, 1, base + 4, 1));
        assert!(run(base + 4, 1, base + 4, 0));
        assert!(run(base + 4, 0xffff_ffff, base + 4, 0xffff_fffe));
        assert!(!run(base + 4, 0xffff_ffff, base + 4, 0xffff_ffff));
    }
}

#[test]
fn cc_mps_css_and_ams_are_each_frozen_while_enabled() {
    // NVME-R6: a change of any one of the three fields is the rule, a change of the entry sizes is not
    for (css, mps, ams, iosqes, bad) in [(0u32, 0u32, 0u32, 6u32, false), (1, 0, 0, 6, true), (0, 1, 0, 6, true), (0, 0, 1, 6, true), (0, 0, 0, 5, false)] {
        let mut c = enabled(cap(63, 0, 4), ASQ_B as u32, ACQ_B as u32, 0);
        c.wr(CC, cc::build(true, css, mps, ams, 0, iosqes, 4));
        assert_eq!(c.rules().contains(&Rule::CcWhileEnabled), bad, "CSS {css} MPS {mps} AMS {ams} IOSQES {iosqes}");
    }
}

#[test]
fn the_two_admin_queue_sizes_are_each_at_least_two() {
    // NVME-R3: ASQS is bits 11:0, ACQS bits 27:16 (0's based); bit 15 is reserved
    for (aqa, bad) in [(0x0001_0001u32, false), (0x000f_0000, true), (0x0000_000f, true), (0x0000_800f, true), (0x8001_0001, false), (0x0001_0000, true), (0x0000_0001, true), (0x0fff_0fff, false)] {
        let mut c = Checker::new();
        c.wr(AQA, aqa);
        c.wr(ASQ, ASQ_B as u32);
        c.wr(ACQ, ACQ_B as u32);
        c.wr(CC, cc::build(true, 0, 0, 0, 0, 6, 4));
        assert_eq!(c.rules().contains(&Rule::AdminQueueSize), bad, "AQA {aqa:#x}");
    }
}

#[test]
fn mps_may_be_the_only_page_size_when_min_equals_max() {
    // NVME-R5: MPSMIN = MPSMAX = 2
    for (mps, bad) in [(1u32, true), (2, false), (3, true)] {
        let h = H::with(cap(63, 2, 2), N, mps);
        assert_eq!(h.c.rules().contains(&Rule::MpsRange), bad, "MPS {mps}");
    }
}

#[test]
fn admin_queue_base_addresses_are_aligned_to_the_selected_page() {
    // NVME-R4: a 4 KiB aligned base is not enough for an 8 KiB page; the low bits are checked bit by bit
    for (asq, acq, mps, bad) in [
        (0x10_0000u32, 0x12_0000u32, 0u32, false),
        (0x10_1000, 0x12_0000, 0, false),
        (0x10_1000, 0x12_0000, 1, true),
        (0x10_0000, 0x12_1000, 1, true),
        (0x10_2000, 0x12_2000, 1, false),
        (0x10_2000, 0x12_2000, 2, true),
        (0x10_4000, 0x12_4000, 2, false),
        (0x10_0001, 0x12_0000, 0, true),
        (0x10_0000, 0x12_0001, 0, true),
        (0x10_0800, 0x12_0000, 0, true),
        (0x10_0fff, 0x12_0000, 0, true),
    ] {
        let c = enabled(cap(63, 0, 4), asq, acq, mps);
        assert_eq!(c.rules().contains(&Rule::AdminQueueAlign), bad, "ASQ {asq:#x} ACQ {acq:#x} MPS {mps}");
    }
}

#[test]
fn clearing_en_while_rdy_is_still_0_is_the_enable_toggle_rule() {
    // NVME-R8, second half
    let mut c = enabled(cap(63, 0, 4), ASQ_B as u32, ACQ_B as u32, 0);
    c.wr(CC, cc::build(false, 0, 0, 0, 0, 6, 4));
    assert!(c.rules().contains(&Rule::EnableToggle));
    let mut c = enabled(cap(63, 0, 4), ASQ_B as u32, ACQ_B as u32, 0);
    c.rd(CSTS, 1);
    c.wr(CC, cc::build(false, 0, 0, 0, 0, 6, 4));
    assert!(!c.rules().contains(&Rule::EnableToggle));
}

#[test]
fn a_doorbell_of_a_queue_that_does_not_exist_is_nvme_d5_for_both_kinds() {
    let mut h = H::new();
    h.c.wr(cq_head_db(3, h.dstrd), 0);
    assert!(h.rules().contains(&"NVME-D5"), "completion queue 3");
    let mut h = H::new();
    h.c.wr(sq_tail_db(3, h.dstrd), 0);
    assert!(h.rules().contains(&"NVME-D5"), "submission queue 3");
    let mut h = H::new();
    h.c.wr(cq_head_db(0, h.dstrd), 0);
    h.c.wr(sq_tail_db(0, h.dstrd), 0);
    assert!(!h.rules().contains(&"NVME-D5"), "the Admin queues exist");
}

#[test]
fn the_supported_lists_hold_zero_or_bit_0_in_every_dword_of_their_own_length() {
    // NVME-V23: LSUPP and FSUPP have 256 dwords, CSUPP 512; dword 0 of FSUPP is not a mandatory entry
    for (lid, full, n) in [(lid::SUPPORTED, vec![0usize, 1, 2, 3, 5, 0x12], 256usize), (lid::CMD_EFFECTS, vec![0, 1, 2, 4, 5, 6, 8, 9, 0xa, 0xc, 256, 257, 258], 512), (lid::FEAT_EFFECTS, vec![1, 2, 4, 7, 8, 9, 0xb], 256)] {
        for (at, bad) in [(n - 1, true), (n, false), (n + 1, false)] {
            let mut h = H::new();
            let mut d = lists(&full, 512);
            d[4 * at + 2] = 1;
            get_log(&mut h, lid, &d);
            assert_eq!(h.rules().contains(&"NVME-V23"), bad, "log {lid:#x} stray field at dword {at}");
        }
    }
    let mut h = H::new();
    let mut d = lists(&[1usize, 2, 4, 7, 8, 9, 0xb], 512);
    d[0] = 2;
    get_log(&mut h, lid::FEAT_EFFECTS, &d);
    assert!(h.rules().contains(&"NVME-V23"), "dword 0 of FSUPP with a field but not bit 0");
}

#[test]
fn smart_counters_are_compared_for_a_read_of_96_bytes_or_more() {
    // NVME-V14: a 96 byte read holds the counters (bytes 64..72 and 80..88); 95 bytes do not
    for (len, bad) in [(95usize, false), (96, true), (97, true), (512, true)] {
        let mut h = H::new();
        let mut d = vec![0u8; len];
        d[64] = 1;
        get_log(&mut h, lid::SMART, &d);
        assert_eq!(h.rules().contains(&"NVME-V14"), bad, "read of {len} bytes");
    }
    let mut h = H::new();
    get_log(&mut h, lid::SMART, &vec![0u8; 96]);
    assert!(!h.rules().contains(&"NVME-V14"));
}

#[test]
fn either_entry_size_alone_is_nvme_v11() {
    assert_eq!(ident_rules(|d| d[512] = 0x65), vec!["NVME-V11"]);
    assert_eq!(ident_rules(|d| d[513] = 0x43), vec!["NVME-V11"]);
    assert_eq!(ident_rules(|d| d[512] = 0x67), vec!["NVME-V11"]);
    assert_eq!(ident_rules(|d| d[513] = 0x45), vec!["NVME-V11"]);
}

#[test]
fn a_valid_admin_or_io_command_that_fails_is_nvme_v10() {
    // an Identify of CNS 1 is valid: Invalid Field is wrong
    let mut h = H::new();
    let mut s = Sqe::new(aop::IDENTIFY, 0, 0);
    s.cdw10 = 1;
    s.prp1 = BUF;
    admin_st(&mut h, s, Status::INVALID_FIELD);
    assert!(h.rules().contains(&"NVME-V10"), "admin");
    let mut h = io_h(&good_identify());
    io_st(&mut h, rw(nop::WRITE, 0, 1), Status::INVALID_FIELD);
    assert!(h.rules().contains(&"NVME-V10"), "io");
    // LBA Out of Range inside the namespace is NVME-V9 instead, not V10
    let mut h = io_h(&good_identify());
    io_st(&mut h, rw(nop::WRITE, 0, 1), Status::LBA_RANGE);
    assert!(!h.rules().contains(&"NVME-V10"));
}

#[test]
fn a_compare_whose_data_was_never_seen_is_not_judged() {
    // NVME-V8: no data in the checker's view means no verdict
    let mut h = io_h(&good_identify());
    io_st(&mut h, rw(nop::COMPARE, 0, 1), Status::SUCCESS);
    assert!(!h.rules().contains(&"NVME-V8"));
    // a null PRP1 yields no data pointer at all (the pointer is the host's mistake, a different rule): nothing to compare
    let mut h = io_h(&good_identify());
    let mut s = rw(nop::COMPARE, 0, 1);
    s.prp1 = 0;
    io_st(&mut h, s, Status::SUCCESS);
    assert!(!h.rules().contains(&"NVME-V8"));
    // a deliberately invalid Compare (negative mode, LBA beyond the namespace) with its data in place is not judged by the data either
    let mut h = io_h(&good_identify());
    h.c.set_negative(true);
    io_st(&mut h, rw(nop::COMPARE, 5000, 1), Status::LBA_RANGE);
    assert!(!h.rules().contains(&"NVME-V8"));
}

#[test]
fn pin_and_msi_interrupt_masking_covers_vectors_0_to_31_only() {
    // NVME-I2
    for (vec, bad) in [(0u16, true), (1, true), (31, true), (32, false), (33, false)] {
        let mut c = Checker::new();
        c.msix = false;
        c.wr(INTMS, 0xffff_ffff);
        c.irq(vec);
        assert_eq!(c.rules().contains(&Rule::IrqMasked), bad, "vector {vec}");
    }
    let mut c = Checker::new();
    c.msix = false;
    c.wr(INTMS, 1 << 31);
    c.irq(30);
    assert!(!c.rules().contains(&Rule::IrqMasked));
    c.irq(31);
    assert!(c.rules().contains(&Rule::IrqMasked));
}
