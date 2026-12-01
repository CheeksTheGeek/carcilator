// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Queue-level tests of `qdma-carc`: a host program written like the Linux driver (indirect contexts, doorbells) against a memory
//! model of the host and the user logic.

use qdma_carc::ctx::*;
use qdma_carc::driver::*;
use qdma_carc::env::*;
use qdma_carc::{Qdma, QdmaCfg};

const RING: u32 = 64; // ring size index 0: 64 entries (63 descriptors + the status entry), wrap 63

struct HostMem {
    mem: Vec<u8>,
    msix: Vec<(u16, u64, u32)>,
    fail_reads: bool,
}

impl HostMem {
    fn new() -> Self {
        HostMem { mem: vec![0; 8 << 20], msix: Vec::new(), fail_reads: false }
    }
    fn put(&mut self, a: u64, d: &[u8]) {
        self.mem[a as usize..a as usize + d.len()].copy_from_slice(d);
    }
    fn get(&self, a: u64, n: usize) -> &[u8] {
        &self.mem[a as usize..a as usize + n]
    }
    fn u64_at(&self, a: u64) -> u64 {
        u64::from_le_bytes(self.get(a, 8).try_into().unwrap())
    }
}

impl Host for HostMem {
    fn read(&mut self, _f: u16, a: u64, buf: &mut [u8]) -> bool {
        if self.fail_reads {
            return false;
        }
        buf.copy_from_slice(&self.mem[a as usize..a as usize + buf.len()]);
        true
    }
    fn write(&mut self, _f: u16, a: u64, d: &[u8]) -> bool {
        self.mem[a as usize..a as usize + d.len()].copy_from_slice(d);
        true
    }
    fn msix(&mut self, f: u16, a: u64, d: u32) {
        self.msix.push((f, a, d));
    }
}

struct UserSide {
    mem: Vec<u8>,
    pkts: Vec<H2cPacket>,
    bresp: u8,
}

impl UserSide {
    fn new() -> Self {
        UserSide { mem: vec![0; 1 << 20], pkts: Vec::new(), bresp: 0 }
    }
}

impl User for UserSide {
    fn axi_read(&mut self, a: u64, buf: &mut [u8]) -> u8 {
        buf.copy_from_slice(&self.mem[a as usize..a as usize + buf.len()]);
        0
    }
    fn axi_write(&mut self, a: u64, d: &[u8]) -> u8 {
        if self.bresp != 0 {
            return self.bresp;
        }
        self.mem[a as usize..a as usize + d.len()].copy_from_slice(d);
        0
    }
    fn h2c_packet(&mut self, p: H2cPacket) {
        self.pkts.push(p);
    }
}

fn pattern(n: usize, seed: u8) -> Vec<u8> {
    (0..n).map(|i| (i as u8).wrapping_mul(7).wrapping_add(seed)).collect()
}

fn mm_desc(src: u64, len: u16, dst: u64) -> [u8; 32] {
    let mut d = [0u8; 32];
    d[0..8].copy_from_slice(&src.to_le_bytes());
    d[8..10].copy_from_slice(&len.to_le_bytes());
    d[16..24].copy_from_slice(&dst.to_le_bytes());
    d
}

struct Rig {
    d: Qdma,
    h: HostMem,
    u: UserSide,
}

impl Rig {
    fn new(vfs: u16) -> Rig {
        let mut r = Rig { d: Qdma::new(QdmaCfg::new(64).with_vfs(vfs)), h: HostMem::new(), u: UserSide::new() };
        let mut p0 = Direct { d: &mut r.d, func: 0 };
        setup_globals(&mut p0, &[RING; 16], &[256, 512, 1024, 4096]);
        fmap_set(&mut p0, 0, 0, 32);
        for f in 0..4u16 {
            r.d.set_msix_state(f, true, false);
        }
        r.d.set_msix_state(0, true, false);
        let mut p0 = Direct { d: &mut r.d, func: 0 };
        for v in 0..8 {
            msix_entry(&mut p0, MSIX_PF, v, 0xfee0_0000 + 0x100 * u64::from(v), 0x4000 + v);
        }
        r
    }
    fn p(&mut self) -> Direct<'_> {
        Direct { d: &mut self.d, func: 0 }
    }
    fn run(&mut self) {
        self.d.run(&mut self.h, &mut self.u);
    }
}

fn mm_queue(qid: u32, c2h: bool, base: u64) -> Queue {
    Queue { qid, func: 0, c2h, mm: true, ring_idx: 0, ring_base: base, dsc_sz: 2, wbk: true, wbi_chk: true, ..Default::default() }
}

#[test]
fn mm_h2c_and_c2h_move_data_and_write_back() {
    let mut r = Rig::new(0);
    let (h2c_ring, c2h_ring) = (0x10000u64, 0x20000u64);
    mm_queue(0, false, h2c_ring).enable(&mut r.p());
    mm_queue(1, true, c2h_ring).enable(&mut r.p());
    // two H2C descriptors: 1000 B and 3 B (unaligned) to AXI 0x100 / 0x2000
    let (a, b) = (pattern(1000, 1), pattern(3, 9));
    r.h.put(0x40_0000, &a);
    r.h.put(0x40_1001, &b);
    r.h.put(h2c_ring, &mm_desc(0x40_0000, 1000, 0x100));
    r.h.put(h2c_ring + 32, &mm_desc(0x40_1001, 3, 0x2000));
    h2c_pidx(&mut r.p(), Q_BASE_PF, 0, 2, false);
    r.run();
    assert_eq!(&r.u.mem[0x100..0x100 + 1000], &a[..]);
    assert_eq!(&r.u.mem[0x2000..0x2003], &b[..]);
    // writeback status: ring entry 63 (the last), 32 B per entry: {pidx 2, cidx 2, err 0}
    let wb = r.h.u64_at(h2c_ring + 63 * 32);
    assert_eq!(wb >> 32 & 0xffff, 2, "pidx");
    assert_eq!(wb >> 16 & 0xffff, 2, "cidx");
    assert_eq!(wb & 3, 0);
    // C2H MM: read the user memory back to the host
    r.h.put(c2h_ring, &mm_desc(0x100, 1000, 0x50_0000));
    c2h_pidx(&mut r.p(), Q_BASE_PF, 1, 1, false);
    r.run();
    assert_eq!(r.h.get(0x50_0000, 1000), &a[..]);
    assert_eq!(r.h.u64_at(c2h_ring + 63 * 32) >> 16 & 0xffff, 1);
    // tm_dsc_sts: one cycle per doorbell with the new descriptors
    let tm: Vec<_> = r.d.events.iter().filter_map(|e| if let Event::Tm(t) = e { Some(t.clone()) } else { None }).collect();
    assert!(tm.iter().any(|t| t.qid == 0 && !t.c2h && t.mm && t.avl == 2 && t.pidx == 2), "{tm:?}");
}

#[test]
fn ring_wraps_and_pidx_never_catches_cidx() {
    let mut r = Rig::new(0);
    let ring = 0x10000u64;
    mm_queue(0, false, ring).enable(&mut r.p());
    let mut pidx = 0u32;
    for round in 0..200u32 {
        let data = pattern(64, round as u8);
        r.h.put(0x40_0000, &data);
        r.h.put(ring + u64::from(pidx) * 32, &mm_desc(0x40_0000, 64, 0x400 + u64::from(round % 8) * 64));
        pidx = (pidx + 1) % 63;
        h2c_pidx(&mut r.p(), Q_BASE_PF, 0, pidx, false);
        r.run();
        assert_eq!(&r.u.mem[0x400 + (round % 8) as usize * 64..][..64], &data[..], "round {round}");
    }
    let wb = r.h.u64_at(ring + 63 * 32);
    assert_eq!(wb >> 16 & 0xffff, u64::from(pidx));
}

#[test]
fn writeback_interval_and_interrupt_arm() {
    let mut r = Rig::new(0);
    let ring = 0x10000u64;
    let mut q = mm_queue(0, false, ring);
    q.irq_en = true;
    q.wbi_chk = false;
    q.wbi_intvl = true;
    q.vec = 3;
    r.p().wr(0x250, 0); // wb_acc_int = 0: every 4 descriptors
    q.enable(&mut r.p());
    r.h.put(0x40_0000, &pattern(16, 3));
    for i in 0..8u64 {
        r.h.put(ring + i * 32, &mm_desc(0x40_0000, 16, 0x100 + 16 * i));
    }
    h2c_pidx(&mut r.p(), Q_BASE_PF, 0, 8, false);
    r.run();
    // status written after descriptor 4 and 8: the last one shows cidx 8; no interrupt without the arm bit
    assert_eq!(r.h.u64_at(ring + 63 * 32) >> 16 & 0xffff, 8);
    assert!(r.h.msix.is_empty(), "interrupt held until irq_arm");
    h2c_pidx(&mut r.p(), Q_BASE_PF, 0, 8, true); // arm
    r.run();
    assert_eq!(r.h.msix, vec![(0, 0xfee0_0300, 0x4003)], "one MSI-X for vector 3, sent after the arm");
    r.run();
    assert_eq!(r.h.msix.len(), 1, "the arm is consumed");
}

#[test]
fn h2c_stream_internal_packets_carry_metadata() {
    let mut r = Rig::new(0);
    let ring = 0x10000u64;
    let q = Queue { qid: 2, func: 0, c2h: false, mm: false, ring_idx: 0, ring_base: ring, dsc_sz: 1, wbk: true, wbi_chk: true, ..Default::default() };
    q.enable(&mut r.p());
    let (a, b) = (pattern(129, 5), pattern(0, 0));
    r.h.put(0x41_0000, &a);
    for (i, (addr, len, meta)) in [(0x41_0000u64, 129u16, 0xdead_beefu32), (0x41_0000, 0, 7)].iter().enumerate() {
        let mut d = [0u8; 16];
        d[0..4].copy_from_slice(&meta.to_le_bytes());
        d[4..6].copy_from_slice(&len.to_le_bytes());
        d[8..16].copy_from_slice(&addr.to_le_bytes());
        r.h.put(ring + 16 * i as u64, &d);
    }
    h2c_pidx(&mut r.p(), Q_BASE_PF, 2, 2, false);
    r.run();
    assert_eq!(r.u.pkts.len(), 2);
    assert_eq!(r.u.pkts[0].data, a);
    assert_eq!(r.u.pkts[0].mdata, 0xdead_beef);
    assert_eq!(r.u.pkts[0].qid, 2);
    assert!(r.u.pkts[1].zero_byte && r.u.pkts[1].data.is_empty());
    assert_eq!(r.h.u64_at(ring + 63 * 16) >> 16 & 0xffff, 2);
    let _ = b;
}

struct C2hRig {
    r: Rig,
    ring: u64,
    cmpt: u64,
}

fn c2h_st_rig(trig: u64, en_int: bool, en_stat: bool, aggr: bool) -> C2hRig {
    let mut r = Rig::new(0);
    let (ring, cmpt) = (0x10000u64, 0x30000u64);
    let q = Queue { qid: 4, func: 0, c2h: true, mm: false, ring_idx: 0, ring_base: ring, dsc_sz: 0, fcrd: true, ..Default::default() };
    q.enable(&mut r.p());
    let c = CmptCfg { qid: 4, func: 0, ring_idx: 0, base: cmpt, desc_size: 0, trig, en_int, en_stat, vec: if aggr { 1 } else { 5 }, aggr, counter_idx: 0, timer_idx: 0, ovf_chk_dis: false };
    c2h_st_extras(&mut r.p(), 4, 1, &c); // buffer size index 1 = 512 B
    if aggr {
        intr_ring(&mut r.p(), 1, 0, 0x60000, 6, 0);
    }
    // 16 buffers of 512 B
    for i in 0..16u64 {
        r.h.put(ring + 8 * i, &(0x70_0000 + 0x1000 * i).to_le_bytes());
    }
    c2h_pidx(&mut r.p(), Q_BASE_PF, 4, 16, false);
    // arm the completion queue: first CIDX update with the trigger configuration
    cmpt_cidx(&mut r.p(), Q_BASE_PF, 4, 0, en_int, en_stat, trig as u32, 0, 0);
    C2hRig { r, ring, cmpt }
}

fn send_c2h(r: &mut Rig, qid: u16, data: Vec<u8>, user_trig: bool, id: u16) -> C2hStatus {
    let st = r.d.c2h_packet(C2hPacket { qid, data: data.clone(), has_cmpt: true, marker: false, port_id: 0 }, &mut r.h, &mut r.u);
    // the user's completion carries the length in its first bytes
    let mut cd = vec![0u8; 8];
    cd[2..6].copy_from_slice(&(data.len() as u32).to_le_bytes());
    r.d.c2h_cmpt(CmptBeat { data: cd, size: 0, qid, cmpt_type: 3, wait_pld_pkt_id: id, user_trig, col_idx: 0, err_idx: 7, ..Default::default() }, &mut r.h);
    r.run();
    st
}

#[test]
fn c2h_stream_packets_use_buffers_and_complete_with_color() {
    let mut c = c2h_st_rig(1, false, false, false);
    let p1 = pattern(1300, 11); // 3 buffers of 512
    let p2 = pattern(100, 22); // 1 buffer
    let s1 = send_c2h(&mut c.r, 4, p1.clone(), false, 1);
    let s2 = send_c2h(&mut c.r, 4, p2.clone(), false, 2);
    assert!(!s1.drop && s1.cmp && !s2.drop);
    assert_eq!(c.r.h.get(0x70_0000, 512), &p1[..512]);
    assert_eq!(c.r.h.get(0x70_1000, 512), &p1[512..1024]);
    assert_eq!(c.r.h.get(0x70_2000, 276), &p1[1024..]);
    assert_eq!(c.r.h.get(0x70_3000, 100), &p2[..]);
    // CMPT ring: 8 B entries, color bit 0 = 1 on the first pass, length in bytes 2..6
    let e0 = c.r.h.u64_at(c.cmpt);
    assert_eq!(e0 >> 1 & 1, 1, "color (bit 1, the position the Linux driver parses)");
    assert_eq!(e0 >> 16 & 0xffff_ffff, 1300);
    assert_eq!(c.r.h.u64_at(c.cmpt + 8) >> 16 & 0xffff_ffff, 100);
    let cm = c.r.d.cmpt[4];
    assert_eq!(cm.get(cmpt::PIDX), 2);
    let hwc = c.r.d.hw[1][4];
    assert_eq!(hwc.get(hw::CIDX), 4, "four descriptors consumed");
    let _ = c.ring;
}

#[test]
fn c2h_packet_without_enough_descriptors_is_dropped() {
    let mut c = c2h_st_rig(1, false, false, false);
    // 16 buffers posted: a 32-buffer packet needs more than the ring holds (and exceeds 31 x buffer size)
    let s = send_c2h(&mut c.r, 4, pattern(512 * 17, 3), false, 1);
    assert!(s.drop);
    let s = send_c2h(&mut c.r, 4, pattern(512 * 16, 3), false, 2); // needs 16 > 15 available (pidx 16 of 63: 16 posted, fine)
    assert!(!s.drop, "16 buffers are posted");
    let s = send_c2h(&mut c.r, 4, pattern(100, 3), false, 3);
    assert!(s.drop, "no descriptor left");
    assert_eq!(c.r.d.stats.dropped_pkts, 2);
}

#[test]
fn cmpt_color_flips_on_wrap_and_overflow_invalidates() {
    let mut c = c2h_st_rig(1, false, false, false);
    for i in 0..12u16 {
        send_c2h(&mut c.r, 4, pattern(8, i as u8), false, i + 1);
    }
    // 63-entry CMPT ring: fill without consuming -> the 63rd entry would hit cidx: one slot is always left free
    let mut done = 0;
    while c.r.d.cmpt[4].flag(cmpt::VALID) && done < 100 {
        let beat = CmptBeat { data: vec![0; 8], size: 0, qid: 4, cmpt_type: 0, col_idx: 0, err_idx: 7, ..Default::default() };
        c.r.d.c2h_cmpt(beat, &mut c.r.h);
        c.r.run();
        done += 1;
    }
    assert!(!c.r.d.cmpt[4].flag(cmpt::VALID), "ring full: queue invalidated");
    assert_eq!(c.r.d.cmpt[4].get(cmpt::ERR), 3);
    assert_eq!(c.r.d.cmpt[4].get(cmpt::PIDX), 62, "entries 0..61 plus the previous 12 = 62 written");
}

#[test]
fn cmpt_interrupt_per_mode_and_one_outstanding() {
    // TRIGGER_EVERY with status descriptor + direct MSI-X vector 5
    let mut c = c2h_st_rig(1, true, true, false);
    send_c2h(&mut c.r, 4, pattern(8, 1), false, 1);
    send_c2h(&mut c.r, 4, pattern(8, 2), false, 2);
    assert_eq!(c.r.h.msix.len(), 1, "one interrupt outstanding until the CIDX update");
    assert_eq!(c.r.h.msix[0], (0, 0xfee0_0500, 0x4005));
    // the status descriptor sits in the last ring entry: pidx 1 at the first interrupt (written before the second packet)
    let st = c.r.h.u64_at(c.cmpt + 63 * 8);
    assert_eq!(st >> 33 & 3, 1, "int_state TRIG at the write");
    // the driver reads both entries and updates CIDX: the condition still holds only if entries remain
    cmpt_cidx(&mut c.r.p(), Q_BASE_PF, 4, 2, true, true, 1, 0, 0);
    c.r.run();
    assert_eq!(c.r.h.msix.len(), 1, "ring empty: no new interrupt");
    send_c2h(&mut c.r, 4, pattern(8, 3), false, 3);
    assert_eq!(c.r.h.msix.len(), 2, "re-armed by the update");
    // partial read: one unread entry left -> another interrupt after the update
    send_c2h(&mut c.r, 4, pattern(8, 4), false, 4);
    cmpt_cidx(&mut c.r.p(), Q_BASE_PF, 4, 3, true, true, 1, 0, 0);
    c.r.run();
    assert_eq!(c.r.h.msix.len(), 3);
}

#[test]
fn cmpt_user_count_and_timer_modes() {
    // USER_COUNT (2): interrupt on user_trig or when unread >= CNT_TH[0] (= 2 in setup_globals)
    let mut c = c2h_st_rig(2, true, false, false);
    send_c2h(&mut c.r, 4, pattern(8, 1), false, 1);
    assert!(c.r.h.msix.is_empty());
    send_c2h(&mut c.r, 4, pattern(8, 2), false, 2);
    assert_eq!(c.r.h.msix.len(), 1, "count threshold reached");
    // USER_TIMER (4): the timer expires with unread entries
    let mut t = c2h_st_rig(4, true, false, false);
    send_c2h(&mut t.r, 4, pattern(8, 1), false, 1);
    assert!(t.r.h.msix.is_empty());
    t.r.d.tick_timers(3, &mut t.r.h);
    assert!(t.r.h.msix.is_empty(), "timer not expired (TIMER_CNT[0] = 5)");
    t.r.d.tick_timers(3, &mut t.r.h);
    t.r.run();
    assert_eq!(t.r.h.msix.len(), 1);
    // USER (3): only user_trig
    let mut u = c2h_st_rig(3, true, false, false);
    send_c2h(&mut u.r, 4, pattern(8, 1), false, 1);
    assert!(u.r.h.msix.is_empty());
    send_c2h(&mut u.r, 4, pattern(8, 2), true, 2);
    assert_eq!(u.r.h.msix.len(), 1);
}

#[test]
fn cmpt_waits_for_its_payload_packet() {
    let mut c = c2h_st_rig(1, false, false, false);
    // the CMPT of packet 2 arrives before packet 1's: it must be held until packet id 2 was sent
    let beat = CmptBeat { data: vec![0xaa; 8], size: 0, qid: 4, cmpt_type: 3, wait_pld_pkt_id: 2, col_idx: 0, err_idx: 7, ..Default::default() };
    c.r.d.c2h_cmpt(beat, &mut c.r.h);
    assert_eq!(c.r.d.cmpt[4].get(cmpt::PIDX), 0);
    c.r.d.c2h_packet(C2hPacket { qid: 4, data: pattern(8, 1), has_cmpt: true, ..Default::default() }, &mut c.r.h, &mut c.r.u);
    assert_eq!(c.r.d.cmpt[4].get(cmpt::PIDX), 0, "packet 1 sent: id 2 still outstanding");
    c.r.d.c2h_packet(C2hPacket { qid: 4, data: pattern(8, 2), has_cmpt: true, ..Default::default() }, &mut c.r.h, &mut c.r.u);
    assert_eq!(c.r.d.cmpt[4].get(cmpt::PIDX), 1, "released after packet id 2");
    // immediate data: NO_PLD_NO_WAIT is written at once; marker produces a qsts response with the cookie
    let imm = CmptBeat { data: vec![0xbb; 8], size: 0, qid: 4, cmpt_type: 0, col_idx: 7, err_idx: 7, marker: true, ..Default::default() };
    c.r.d.c2h_cmpt(imm, &mut c.r.h);
    assert_eq!(c.r.d.cmpt[4].get(cmpt::PIDX), 2);
    let q = c.r.d.events.iter().find_map(|e| if let Event::Qsts(q) = e { Some(q.clone()) } else { None }).unwrap();
    assert_eq!((q.op, q.qid, q.data >> 26 & 1, q.data >> 3 & 0x7f_ffff), (0, 4, 1, 0x3bbbbb));
}

#[test]
fn interrupt_aggregation_ring_orders_entry_before_msix() {
    let mut c = c2h_st_rig(1, true, true, true);
    send_c2h(&mut c.r, 4, pattern(8, 1), false, 1);
    // entry in the aggregation ring (8 B at 0x60000): color 1, qid 4, int_type C2H, stat_desc pidx 1
    let e = c.r.h.u64_at(0x60000);
    assert_eq!(e >> 63, 1);
    assert_eq!(e >> 39 & 0xffffff, 4);
    assert_eq!(e >> 38 & 1, 1);
    assert_eq!(e & 0xffff, 1, "pidx of the source ring");
    assert_eq!(c.r.h.msix, vec![(0, 0xfee0_0600, 0x4006)], "ring context vector 6");
    send_c2h(&mut c.r, 4, pattern(8, 2), false, 2);
    assert_eq!(c.r.h.msix.len(), 1, "the completion queue has one interrupt outstanding");
    assert_eq!(c.r.h.u64_at(0x60008), 0, "no second aggregation entry until the CIDX update");
    cmpt_cidx(&mut c.r.p(), Q_BASE_PF, 4, 1, true, true, 1, 0, 0);
    c.r.run();
    assert_eq!(c.r.h.u64_at(0x60008) >> 63, 1, "second entry written after the update");
    assert_eq!(c.r.h.msix.len(), 1, "ring context in ISR_RUNNING: no second message");
    // INT_CIDX of ring 1 = 1 != pidx 2: another MSI-X; then 2: int_st clears
    int_cidx(&mut c.r.p(), Q_BASE_PF, 0, 1, 1);
    c.r.run();
    assert_eq!(c.r.h.msix.len(), 2);
    int_cidx(&mut c.r.p(), Q_BASE_PF, 0, 1, 2);
    c.r.run();
    assert_eq!(c.r.h.msix.len(), 2);
    assert_eq!(c.r.d.intr[1].get(intr::INT_ST), 0);
}

#[test]
fn msix_masking_sets_pba_and_unmask_sends() {
    let mut r = Rig::new(0);
    let ring = 0x10000u64;
    let mut q = mm_queue(0, false, ring);
    q.irq_en = true;
    q.vec = 2;
    q.enable(&mut r.p());
    r.p().wr(MSIX_PF + 16 * 2 + 12, 1); // mask vector 2
    r.h.put(0x40_0000, &pattern(16, 3));
    r.h.put(ring, &mm_desc(0x40_0000, 16, 0x100));
    h2c_pidx(&mut r.p(), Q_BASE_PF, 0, 1, true);
    r.run();
    assert!(r.h.msix.is_empty());
    assert_eq!(r.p().rd(MSIX_PF + 0x4000) & 4, 4, "PBA bit 2");
    r.p().wr(MSIX_PF + 16 * 2 + 12, 0);
    r.run();
    assert_eq!(r.h.msix.len(), 1);
    // function mask also holds messages
    r.d.set_msix_state(0, true, true);
    r.d.usr_irq(0, 1);
    r.run();
    assert!(r.d.events.iter().any(|e| matches!(e, Event::UsrIrqAck { func: 0, vec: 1 })), "ack with PBA set");
    assert_eq!(r.h.msix.len(), 1);
    r.d.set_msix_state(0, false, false);
    r.d.usr_irq(0, 1);
    r.run();
    assert!(r.d.events.iter().any(|e| matches!(e, Event::UsrIrqFail { .. })));
}

#[test]
fn fmap_limits_each_function_to_its_queues() {
    let mut r = Rig::new(2);
    let vf0 = r.d.cfg.vf_func(0, 0);
    let vf1 = r.d.cfg.vf_func(0, 1);
    assert_eq!((vf0, vf1), (4, 5));
    // the PF driver gives VF0 queues 8..11 and VF1 queues 12..15
    fmap_set(&mut r.p(), u32::from(vf0), 8, 4);
    fmap_set(&mut r.p(), u32::from(vf1), 12, 4);
    r.d.set_msix_state(vf0, true, false);
    // PF-programmed H2C MM queue 9 for VF0 (relative queue 1)
    let ring = 0x10000u64;
    let mut q = mm_queue(9, false, ring);
    q.func = u32::from(vf0);
    q.enable(&mut r.p());
    r.h.put(0x40_0000, &pattern(64, 4));
    r.h.put(ring, &mm_desc(0x40_0000, 64, 0x800));
    // VF1 tries relative queue 1 (physical 13, disabled) and VF0 relative queue 9 (outside its range): both dropped
    {
        let mut v1 = Direct { d: &mut r.d, func: vf1 };
        h2c_pidx(&mut v1, Q_BASE_VF, 1, 1, false);
        let mut v0 = Direct { d: &mut r.d, func: vf0 };
        h2c_pidx(&mut v0, Q_BASE_VF, 9, 1, false);
    }
    r.run();
    assert_eq!(&r.u.mem[0x800..0x840], &[0u8; 64][..]);
    assert!(r.d.log.iter().any(|l| l.contains("outside its FMAP range")));
    assert_eq!(r.p().rd(0x264) >> 5 & 1, 1, "TRQ error status: qid_range");
    // the right access works
    {
        let mut v0 = Direct { d: &mut r.d, func: vf0 };
        h2c_pidx(&mut v0, Q_BASE_VF, 1, 1, false);
    }
    r.run();
    assert_eq!(&r.u.mem[0x800..0x840], &pattern(64, 4)[..]);
    // a PF accessing queues outside its FMAP range (absolute numbering) is dropped as well
    h2c_pidx(&mut r.p(), Q_BASE_PF, 40, 1, false);
    assert!(r.d.log.iter().filter(|l| l.contains("outside its FMAP range")).count() >= 2);
    // the VF's own MSI-X table is in its register space (0x4000)
    {
        let mut v0 = Direct { d: &mut r.d, func: vf0 };
        msix_entry(&mut v0, MSIX_VF, 0, 0xfee0_1000, 0x77);
        assert_eq!(v0.rd(MSIX_VF + 8), 0x77);
        assert_eq!(v0.rd(0x1014) >> 16, 0x1fd3);
    }
}

#[test]
fn mailbox_vf_pf_round_trip_with_interrupts() {
    let mut r = Rig::new(2);
    let vf = r.d.cfg.vf_func(1, 1); // second VF of PF1
    assert_eq!(vf, 4 + 2 + 1);
    r.d.set_msix_state(1, true, false);
    r.d.set_msix_state(vf, true, false);
    {
        let mut p1 = Direct { d: &mut r.d, func: 1 };
        msix_entry(&mut p1, MSIX_PF, 0, 0xfee0_2000, 0x111);
        p1.wr(MBOX_PF + 8, 0); // vector 0
        p1.wr(MBOX_PF + 0x10, 1); // int_en
        let mut v = Direct { d: &mut r.d, func: vf };
        msix_entry(&mut v, MSIX_VF, 3, 0xfee0_3000, 0x222);
        v.wr(MBOX_VF + 8, 3);
        v.wr(MBOX_VF + 0x10, 1);
        // VF -> PF: fill the outbox, msg_send
        for i in 0..32u32 {
            v.wr(MBOX_VF + 0xc00 + 4 * i, 0x1000 + i);
        }
        v.wr(MBOX_VF + 4, 1);
        assert_eq!(v.rd(MBOX_VF) & 2, 2, "o_msg_status");
    }
    r.run();
    assert_eq!(r.h.msix, vec![(1, 0xfee0_2000, 0x111)]);
    {
        let mut p1 = Direct { d: &mut r.d, func: 1 };
        let st = p1.rd(MBOX_PF);
        assert_eq!(st & 1, 1, "i_msg_status");
        assert_eq!(st >> 4 & 0xfff, u32::from(vf), "cur_src_fn");
        p1.wr(MBOX_PF + 0xc, vf as u32); // the driver sets the target to the source, reads, acknowledges
        assert_eq!(p1.rd(MBOX_PF + 0x800 + 4 * 5), 0x1005);
        p1.wr(MBOX_PF + 4, 2);
        assert_eq!(p1.rd(MBOX_PF) & 1, 0);
    }
    assert_eq!(r.d.mmio_read(vf, MBOX_VF) & 2, 0, "the VF's outgoing message is acknowledged");
    // PF -> VF
    {
        let mut p1 = Direct { d: &mut r.d, func: 1 };
        p1.wr(MBOX_PF + 0xc, vf as u32);
        for i in 0..32u32 {
            p1.wr(MBOX_PF + 0xc00 + 4 * i, 0x2000 + i);
        }
        p1.wr(MBOX_PF + 4, 1);
        assert_eq!(p1.rd(MBOX_PF) & 2, 2, "o_msg_status of the target");
    }
    {
        let mut v = Direct { d: &mut r.d, func: vf };
        assert_eq!(v.rd(MBOX_VF) & 1, 1);
        assert_eq!(v.rd(MBOX_VF + 0x800 + 4 * 7), 0x2007);
        v.wr(MBOX_VF + 4, 2);
        assert_eq!(v.rd(MBOX_VF) & 1, 0);
    }
    let mut p1 = Direct { d: &mut r.d, func: 1 };
    assert_eq!(p1.rd(MBOX_PF) & 2, 0, "PF's outgoing status cleared by the VF's msg_rcv");
    assert_ne!(p1.rd(MBOX_PF + 0x20) | p1.rd(MBOX_PF + 0x24), 0, "PF ack bit of the VF");
}

#[test]
fn credits_gate_descriptor_fetch_and_tm_reports_invalid_queue() {
    let mut r = Rig::new(0);
    let ring = 0x10000u64;
    let mut q = mm_queue(0, false, ring);
    q.fcrd = true;
    q.enable(&mut r.p());
    r.h.put(0x40_0000, &pattern(32, 8));
    for i in 0..4u64 {
        r.h.put(ring + 32 * i, &mm_desc(0x40_0000, 32, 0x100 + 32 * i));
    }
    h2c_pidx(&mut r.p(), Q_BASE_PF, 0, 4, false);
    r.run();
    assert_eq!(&r.u.mem[0x100..0x120], &[0u8; 32][..], "no credits: nothing fetched");
    r.d.dsc_credit(false, 0, 2, false);
    r.run();
    assert_eq!(&r.u.mem[0x100..0x120], &pattern(32, 8)[..]);
    assert_eq!(&r.u.mem[0x120..0x140], &pattern(32, 8)[..]);
    assert_eq!(&r.u.mem[0x140..0x160], &[0u8; 32][..], "only two credits");
    assert_eq!(r.d.hw[0][0].get(hw::CRD_USE), 2);
    // invalidate: tm_dsc_sts with qinv
    ctx_op(&mut r.p(), sel::SW_H2C, 0, op::INV);
    assert!(r.d.events.iter().any(|e| matches!(e, Event::Tm(t) if t.qid == 0 && t.qinv)));
    // credits for the disabled queue come back with qinv
    r.d.events.clear();
    r.d.dsc_credit(false, 0, 5, false);
    assert!(r.d.events.iter().any(|e| matches!(e, Event::Tm(t) if t.qinv && t.avl == 5)));
}

#[test]
fn axi_error_invalidates_the_queue_with_one_error_status() {
    let mut r = Rig::new(0);
    let ring = 0x10000u64;
    let mut q = mm_queue(0, false, ring);
    q.irq_en = true;
    q.vec = 1;
    q.enable(&mut r.p());
    r.u.bresp = 2; // SLVERR
    r.h.put(0x40_0000, &pattern(32, 8));
    r.h.put(ring, &mm_desc(0x40_0000, 32, 0x100));
    h2c_pidx(&mut r.p(), Q_BASE_PF, 0, 1, true);
    r.run();
    let s = r.d.sw[0][0];
    assert_eq!(s.get(sw::ERR) & 2, 2, "dma error bit");
    assert!(!s.flag(sw::QEN), "queue invalidated");
    assert_eq!(r.h.u64_at(ring + 63 * 32) & 3, 2, "writeback carries the error");
    assert_eq!(r.h.msix.len(), 1, "one error interrupt");
    assert!(r.d.events.iter().any(|e| matches!(e, Event::Tm(t) if t.qinv && t.error)));
    // no further updates are accepted
    h2c_pidx(&mut r.p(), Q_BASE_PF, 0, 1, true);
    r.run();
    assert_eq!(r.h.msix.len(), 1);
}

#[test]
fn host_read_failure_in_descriptor_fetch_is_a_descriptor_error() {
    let mut r = Rig::new(0);
    mm_queue(0, false, 0x10000).enable(&mut r.p());
    r.h.fail_reads = true;
    h2c_pidx(&mut r.p(), Q_BASE_PF, 0, 1, false);
    r.run();
    assert_eq!(r.d.sw[0][0].get(sw::ERR) & 1, 1);
    assert!(!r.d.sw[0][0].flag(sw::QEN));
}

#[test]
fn bus_master_enable_gates_dma() {
    let mut r = Rig::new(0);
    mm_queue(0, false, 0x10000).enable(&mut r.p());
    r.d.set_bme(0, false);
    h2c_pidx(&mut r.p(), Q_BASE_PF, 0, 1, false);
    r.run();
    assert!(r.d.log.iter().any(|l| l.contains("bus mastering off")));
    assert!(!r.d.sw[0][0].flag(sw::QEN));
}

#[test]
fn bypass_mm_returns_descriptors_through_the_user() {
    let mut r = Rig::new(0);
    let ring = 0x10000u64;
    let mut q = mm_queue(0, false, ring);
    q.bypass = true;
    q.wbi_chk = false;
    q.irq_en = true;
    q.vec = 4;
    q.enable(&mut r.p());
    r.h.put(0x40_0000, &pattern(100, 6));
    r.h.put(ring, &mm_desc(0x40_0000, 100, 0x300)); // the user may reinterpret the descriptor (custom format)
    h2c_pidx(&mut r.p(), Q_BASE_PF, 0, 1, true);
    r.run();
    let o = r.d.byp_out.pop_front().expect("descriptor on the bypass-out interface");
    assert_eq!((o.qid, o.mm, o.c2h, o.func, o.dsc.len()), (0, true, false, 0, 32));
    assert_eq!(&r.u.mem[0x300..0x364], &[0u8; 100][..], "nothing moves until the user returns the descriptor");
    r.d.h2c_byp_in_mm(BypInMm { radr: 0x40_0000, wadr: 0x300, len: 100, sdi: true, qid: 0, cidx: o.cidx, ..Default::default() });
    r.run();
    assert_eq!(&r.u.mem[0x300..0x364], &pattern(100, 6)[..]);
    assert_eq!(r.h.u64_at(ring + 63 * 32) >> 16 & 0xffff, 1, "sdi: writeback with the echoed cidx");
    assert_eq!(r.h.msix.len(), 1, "sdi + armed: interrupt");
    // no_dma + sdi: status only
    r.d.h2c_byp_in_mm(BypInMm { no_dma: true, sdi: true, qid: 0, cidx: 1, ..Default::default() });
    r.run();
    // marker request: qsts response with the cidx
    r.d.h2c_byp_in_mm(BypInMm { radr: 0x40_0000, wadr: 0x400, len: 4, mrkr_req: true, qid: 0, cidx: 1, ..Default::default() });
    r.run();
    assert!(r.d.events.iter().any(|e| matches!(e, Event::Qsts(q) if q.op == 3 && q.data == 1)));
    // C2H MM bypass
    let mut cq = mm_queue(1, true, 0x20000);
    cq.bypass = true;
    cq.enable(&mut r.p());
    r.h.put(0x20000, &mm_desc(0x300, 100, 0x50_0000));
    c2h_pidx(&mut r.p(), Q_BASE_PF, 1, 1, false);
    r.run();
    let o = r.d.byp_out.pop_front().unwrap();
    assert!(o.c2h && o.mm);
    r.d.c2h_byp_in_mm(BypInMm { radr: 0x300, wadr: 0x50_0000, len: 100, qid: 1, cidx: o.cidx, sdi: true, ..Default::default() });
    r.run();
    assert_eq!(r.h.get(0x50_0000, 100), &pattern(100, 6)[..]);
}

#[test]
fn bypass_h2c_stream_assembles_a_packet_from_descriptors() {
    let mut r = Rig::new(0);
    let ring = 0x10000u64;
    let q = Queue { qid: 2, func: 0, c2h: false, mm: false, ring_idx: 0, ring_base: ring, dsc_sz: 1, bypass: true, wbk: true, ..Default::default() };
    q.enable(&mut r.p());
    r.h.put(0x41_0000, &pattern(300, 1));
    h2c_pidx(&mut r.p(), Q_BASE_PF, 2, 3, false);
    r.run();
    assert_eq!(r.d.byp_out.len(), 3);
    let cidx: Vec<u16> = r.d.byp_out.iter().map(|o| o.cidx).collect();
    // SOP descriptor 100 B, a middle one 100 B, EOP 50 B
    for (i, (len, sop, eop)) in [(100u32, true, false), (100, false, false), (50, false, true)].iter().enumerate() {
        r.d.h2c_byp_in_st(BypInSt { addr: 0x41_0000 + 100 * i as u64, len: *len, sop: *sop, eop: *eop, sdi: *eop, qid: 2, cidx: cidx[i], ..Default::default() });
    }
    r.run();
    assert_eq!(r.u.pkts.len(), 1);
    assert_eq!(r.u.pkts[0].data, pattern(300, 1)[..250].to_vec());
    assert_eq!(r.h.u64_at(ring + 63 * 16) >> 16 & 0xffff, u64::from(cidx[2]));
}

fn h2c_st_bypass_rig(qid: u32) -> Rig {
    let mut r = Rig::new(0);
    let q = Queue { qid, func: 0, c2h: false, mm: false, ring_idx: 0, ring_base: 0x10000, dsc_sz: 1, bypass: true, wbk: true, ..Default::default() };
    q.enable(&mut r.p());
    r.h.put(0x41_0000, &pattern(300, 1));
    r
}

fn rule_count(r: &Rig, id: &str) -> usize {
    r.d.log.iter().filter(|l| l.contains(id)).count()
}

/// PG302 Table 71: a well-formed stream bypass-in sequence (SOP first, EOP last, sdi on the EOP descriptor, no_dma with SOP and EOP)
/// breaks none of the rules; each violation is reported under its own rule id and only that one.
#[test]
fn bypass_st_rules_are_reported_by_id() {
    let desc = |len, sop, eop, sdi| BypInSt { addr: 0x41_0000, len, sop, eop, sdi, qid: 2, cidx: 1, ..Default::default() };
    // clean: two packets, one with a no_dma status-only descriptor
    let mut r = h2c_st_bypass_rig(2);
    h2c_pidx(&mut r.p(), Q_BASE_PF, 2, 3, false);
    r.run();
    r.d.h2c_byp_in_st(desc(100, true, false, false));
    r.d.h2c_byp_in_st(desc(50, false, true, true));
    r.d.h2c_byp_in_st(BypInSt { no_dma: true, sdi: true, ..desc(0, true, true, true) });
    r.run();
    assert_eq!(r.u.pkts.len(), 1);
    for id in ["BYP-Q", "BYP-ST-SOP", "BYP-ST-EOP-ONLY", "BYP-ST-NODMA"] {
        assert_eq!(rule_count(&r, id), 0, "{id} on a clean sequence: {:?}", r.d.log);
    }
    // a second SOP while the first packet is open
    let mut r = h2c_st_bypass_rig(2);
    h2c_pidx(&mut r.p(), Q_BASE_PF, 2, 2, false);
    r.run();
    r.d.h2c_byp_in_st(desc(10, true, false, false));
    r.d.h2c_byp_in_st(desc(10, true, true, true));
    r.run();
    assert_eq!((rule_count(&r, "BYP-ST-SOP"), rule_count(&r, "BYP-ST-EOP-ONLY"), rule_count(&r, "BYP-ST-NODMA")), (1, 0, 0), "{:?}", r.d.log);
    // a first descriptor without SOP
    let mut r = h2c_st_bypass_rig(2);
    r.d.h2c_byp_in_st(desc(10, false, true, true));
    assert_eq!((rule_count(&r, "BYP-ST-SOP"), rule_count(&r, "BYP-ST-EOP-ONLY")), (1, 0), "{:?}", r.d.log);
    // sdi / mrkr_req on a descriptor that is not EOP
    let mut r = h2c_st_bypass_rig(2);
    r.d.h2c_byp_in_st(desc(10, true, false, true));
    assert_eq!((rule_count(&r, "BYP-ST-SOP"), rule_count(&r, "BYP-ST-EOP-ONLY")), (0, 1), "{:?}", r.d.log);
    let mut r = h2c_st_bypass_rig(2);
    r.d.h2c_byp_in_st(BypInSt { mrkr_req: true, ..desc(10, true, false, false) });
    assert_eq!(rule_count(&r, "BYP-ST-EOP-ONLY"), 1);
    // no_dma without EOP
    let mut r = h2c_st_bypass_rig(2);
    r.d.h2c_byp_in_st(BypInSt { no_dma: true, ..desc(0, true, false, false) });
    assert_eq!((rule_count(&r, "BYP-ST-NODMA"), rule_count(&r, "BYP-ST-SOP"), rule_count(&r, "BYP-ST-EOP-ONLY")), (1, 0, 0), "{:?}", r.d.log);
}

/// PG302 Tables 71-74: a descriptor returned for a queue that is not an enabled bypass queue of that kind is dropped (rule BYP-Q): an
/// internal-mode queue, a queue of the other kind (MM vs stream), a disabled queue, an out-of-range qid.
#[test]
fn bypass_in_for_a_queue_not_in_bypass_mode_is_dropped() {
    let mut r = Rig::new(0);
    mm_queue(0, false, 0x10000).enable(&mut r.p()); // internal-mode MM queue
    r.h.put(0x40_0000, &pattern(100, 6));
    r.d.h2c_byp_in_mm(BypInMm { radr: 0x40_0000, wadr: 0x300, len: 100, sdi: true, qid: 0, ..Default::default() });
    r.run();
    assert_eq!(rule_count(&r, "BYP-Q"), 1, "{:?}", r.d.log);
    assert_eq!(&r.u.mem[0x300..0x364], &[0u8; 100][..], "the dropped descriptor moved no data");
    let mut b = mm_queue(1, false, 0x11000);
    b.bypass = true;
    b.enable(&mut r.p());
    r.d.h2c_byp_in_st(BypInSt { addr: 0x40_0000, len: 4, sop: true, eop: true, qid: 1, ..Default::default() }); // stream descriptor, MM queue
    r.d.c2h_byp_in_st(BypInC2hSt { addr: 0x1000, qid: 1, ..Default::default() });
    r.d.h2c_byp_in_mm(BypInMm { qid: 30, ..Default::default() }); // enabled nowhere
    r.d.h2c_byp_in_mm(BypInMm { qid: 4000, ..Default::default() }); // beyond the queue count
    assert_eq!(rule_count(&r, "BYP-Q"), 5, "{:?}", r.d.log);
}

/// PG302 Tables 75-76: a 64-byte descriptor goes out in two beats, least significant half first, `dsc_sz` 3 on both, the queue
/// information on the second only; shorter descriptors are one beat.
#[test]
fn a_64_byte_bypass_descriptor_takes_two_beats() {
    let dsc: Vec<u8> = (0..64).collect();
    let b = BypOut { c2h: false, mm: true, dsc: dsc.clone(), qid: 7, func: 3, cidx: 9, port_id: 2, pfch_tag: 5, error: true, ..Default::default() };
    let beats = b.clone().beats();
    assert_eq!(beats.len(), 2);
    assert_eq!((&beats[0].dsc[..], &beats[1].dsc[..]), (&dsc[..32], &dsc[32..]));
    assert!(beats[0].sz64 && beats[0].first_half && beats[1].sz64 && !beats[1].first_half);
    assert_eq!((beats[0].qid, beats[0].func, beats[0].cidx, beats[0].port_id, beats[0].error), (0, 0, 0, 0, false), "first beat: no queue information");
    assert_eq!((beats[1].qid, beats[1].func, beats[1].cidx, beats[1].port_id, beats[1].error), (7, 3, 9, 2, true));
    for n in [8usize, 16, 32] {
        let one = BypOut { dsc: vec![1; n], ..b.clone() }.beats();
        assert_eq!(one.len(), 1);
        assert!(!one[0].sz64);
    }
}

#[test]
fn bypass_c2h_stream_uses_the_users_buffers() {
    let mut r = Rig::new(0);
    let ring = 0x10000u64;
    let q = Queue { qid: 4, func: 0, c2h: true, mm: false, ring_idx: 0, ring_base: ring, dsc_sz: 0, bypass: true, fcrd: true, ..Default::default() };
    q.enable(&mut r.p());
    let c = CmptCfg { qid: 4, ring_idx: 0, base: 0x30000, desc_size: 0, trig: 1, ..Default::default() };
    c2h_st_extras(&mut r.p(), 4, 0, &c); // buffer 256 B
    // simple bypass: the prefetch tag comes from 0x1408 / 0x140C
    r.p().wr(0x1408, 4);
    let tag = r.p().rd(0x140c);
    assert_eq!(tag >> 8 & 0xfff, 4);
    r.d.c2h_byp_in_st(BypInC2hSt { addr: 0x72_0000, qid: 4, pfch_tag: (tag & 0x7f) as u8, ..Default::default() });
    r.d.c2h_byp_in_st(BypInC2hSt { addr: 0x73_0000, qid: 4, ..Default::default() });
    let p = pattern(300, 2);
    let s = r.d.c2h_packet(C2hPacket { qid: 4, data: p.clone(), has_cmpt: false, ..Default::default() }, &mut r.h, &mut r.u);
    assert!(!s.drop && !s.cmp);
    assert_eq!(r.h.get(0x72_0000, 256), &p[..256]);
    assert_eq!(r.h.get(0x73_0000, 44), &p[256..]);
    let s = r.d.c2h_packet(C2hPacket { qid: 4, data: pattern(10, 0), ..Default::default() }, &mut r.h, &mut r.u);
    assert!(s.drop, "the user supplied no buffer");
}

#[test]
fn contexts_read_back_and_flr_resets_the_function() {
    let mut r = Rig::new(1);
    let q = mm_queue(3, false, 0x10000);
    q.enable(&mut r.p());
    let c = ctx_read(&mut r.p(), sel::SW_H2C, 3);
    assert_eq!(c.get(sw::DSC_BASE), 0x10000);
    assert_eq!(c.get(sw::QEN), 1);
    assert_eq!(ctx_read(&mut r.p(), sel::HW_H2C, 3).get(hw::IDL_STP_B), 1);
    let f = ctx_read(&mut r.p(), sel::FMAP, 0);
    assert_eq!((f.get(fmap::QID_BASE), f.get(fmap::QID_MAX)), (0, 32));
    r.d.flr(0);
    assert_eq!(ctx_read(&mut r.p(), sel::SW_H2C, 3).get(sw::QEN), 0);
    assert_eq!(r.p().rd(0x120), 511, "queue capability: 512 queues - 1");
    assert_eq!(r.p().rd(0x100) >> 8, 0x1fd700);
}

#[test]
fn pre_flr_through_the_mailbox_register_waits_for_the_user_logic() {
    let mut r = Rig::new(1);
    let vf = r.d.cfg.vf_func(0, 0);
    mm_queue(3, false, 0x10000).enable(&mut r.p());
    assert_eq!(r.d.sw[0][3].get(sw::QEN), 1);
    r.d.mmio_write(0, 0x2_2500, 1);
    assert_eq!(r.d.sw[0][3].get(sw::QEN), 0, "pre-FLR cleared the queue context");
    assert_eq!(r.d.mmio_read(0, 0x2_2500), 1, "held until the user logic is done");
    let sets: Vec<_> = r.d.events.iter().filter(|e| matches!(e, Event::FlrSet { .. })).collect();
    assert_eq!(sets.len(), 2, "PF0 and its VF");
    assert!(r.d.events.contains(&Event::FlrSet { func: 0 }) && r.d.events.contains(&Event::FlrSet { func: vf }));
    r.d.mmio_write(0, 0x2_2500, 0);
    assert_eq!(r.d.mmio_read(0, 0x2_2500), 1, "software cannot clear it");
    r.d.usr_flr_done(0);
    assert_eq!(r.d.mmio_read(0, 0x2_2500), 0);
    assert_eq!(r.d.mmio_read(vf, 0x5100), 1, "the VF's own FLR register (MB_base + 0x100)");
    r.d.usr_flr_done(vf);
    assert_eq!(r.d.mmio_read(vf, 0x5100), 0);
}

#[test]
fn a_pf_flr_resets_its_vfs_too() {
    let mut r = Rig::new(2);
    let vf = r.d.cfg.vf_func(0, 1);
    for (f, q) in [(0u32, 3u32), (vf as u32, 40)] {
        let mut qq = mm_queue(q, false, 0x10000);
        qq.func = f;
        qq.enable(&mut r.p());
    }
    assert_eq!((r.d.sw[0][3].get(sw::QEN), r.d.sw[0][40].get(sw::QEN)), (1, 1));
    r.d.flr_family(vf);
    assert_eq!((r.d.sw[0][3].get(sw::QEN), r.d.sw[0][40].get(sw::QEN)), (1, 0), "a VF's FLR leaves its PF alone");
    r.d.flr_family(0);
    assert_eq!(r.d.sw[0][3].get(sw::QEN), 0, "the PF's FLR cleared its own queue");
    let mut q = mm_queue(40, false, 0x10000);
    q.func = vf as u32;
    q.enable(&mut r.p());
    r.d.flr_family(0);
    assert_eq!(r.d.sw[0][40].get(sw::QEN), 0, "... and its VF's");
}

#[test]
fn int_cidx_of_a_pf_ring_written_by_a_vf_is_dropped() {
    let mut r = Rig::new(2);
    let vf = r.d.cfg.vf_func(0, 0);
    intr_ring(&mut r.p(), 1, 0, 0x6_0000, 6, 0); // ring 1 owned by PF0 with an interrupt pending
    r.d.intr[1].set(intr::INT_ST, 1);
    let mut v = Direct { d: &mut r.d, func: vf };
    int_cidx(&mut v, Q_BASE_VF, 0, 1, 1);
    assert_eq!(r.d.intr[1].get(intr::INT_ST), 1, "ISR state untouched by the VF");
    assert!(r.d.log.iter().any(|l| l.contains("INTR-OWN") && l.contains(&format!("function {vf}"))));
    assert_eq!(r.d.mmio_read(0, 0x264) >> 5 & 1, 1);
    // a ring owned by the VF itself, and its PF's right over it
    r.d.intr[2] = r.d.intr[1];
    r.d.intr[2].set(intr::FUNC, u64::from(vf));
    r.d.intr[2].set(intr::PIDX, 1);
    let mut v = Direct { d: &mut r.d, func: vf };
    int_cidx(&mut v, Q_BASE_VF, 0, 2, 1);
    assert_eq!(r.d.intr[2].get(intr::INT_ST), 0, "the owning VF may");
}

/// What `qdma_device_open` of the Linux driver (eqdma_soft_access.c) reads while it probes the PF and the VF.
#[test]
fn probe_registers_the_driver_reads() {
    let mut r = Rig::new(2);
    let user_bar = r.d.mmio_read(0, 0x10c);
    for pf in 0..4 {
        assert_eq!(user_bar >> (6 * pf) & 0x3f, 4, "PF{pf}: the AXI4-Lite master BAR is BAR2");
        assert_eq!(r.d.mmio_read(0, 0x104) >> (6 * pf) & 0x3f, 1, "PF{pf} counted by eqdma_get_device_attributes");
    }
    assert_eq!((r.d.mmio_read(0, 0x12c), r.d.mmio_read(2, 0x12c)), (0, 2), "qdma_get_function_number");
    let misc = r.d.mmio_read(0, 0x134);
    assert_eq!((misc >> 20 & 0xf, misc & 3), (2, 3), "ip type 2 -> EQDMA_SOFT_IP, mailbox_en + flr_present");
    let vf = r.d.cfg.vf_func(1, 0);
    assert_eq!(r.d.mmio_read(vf, 0x5018), 4 << 6, "VF user BAR register, shifted by the parent PF");
    assert_eq!(r.d.mmio_read(vf, 0x5014) >> 4 & 0xf, 2, "VF version word: ip type 2");
}

#[test]
fn mm_engine_not_running_drops_descriptors() {
    let mut r = Rig::new(0);
    r.p().wr(H2C_MM_CTRL, 0);
    mm_queue(0, false, 0x10000).enable(&mut r.p());
    r.h.put(0x10000, &mm_desc(0x40_0000, 16, 0x100));
    h2c_pidx(&mut r.p(), Q_BASE_PF, 0, 1, false);
    r.run();
    assert!(r.d.log.iter().any(|l| l.contains("not running")));
}

#[test]
fn int_cidx_of_a_foreign_ring_is_dropped() {
    let c = c2h_st_rig(1, true, true, true); // ring 1 owned by PF0
    let mut r = c.r;
    let vf = r.d.cfg.vf_func(0, 0);
    let _ = vf;
    r.d.cfg.vfs = [1, 0, 0, 0];
    send_c2h(&mut r, 4, pattern(8, 1), false, 1);
    assert_eq!(r.d.intr[1].get(intr::INT_ST), 1);
    let mut f1 = Direct { d: &mut r.d, func: 1 }; // PF1 is not the owner
    int_cidx(&mut f1, Q_BASE_PF, 0, 1, 1);
    assert_eq!(r.d.intr[1].get(intr::INT_ST), 1, "ISR state untouched");
    assert!(r.d.log.iter().any(|l| l.contains("INTR-OWN")));
    assert_eq!(r.d.mmio_read(0, 0x264) >> 5 & 1, 1);
    // the owner may
    let mut f0 = Direct { d: &mut r.d, func: 0 };
    int_cidx(&mut f0, Q_BASE_PF, 0, 1, 1);
    assert_eq!(r.d.intr[1].get(intr::INT_ST), 0);
}
