// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Concurrency tests of the queue engines: many queues of both directions, MM and stream, run at the same time against an asynchronous
//! environment that answers every host read / AXI access / H2C packet after a random delay and in a random order. The data of every
//! transfer is compared with a golden copy, and the tests assert that the engines really overlapped (peak jobs and outstanding requests).

use qdma_carc::ctx::*;
use qdma_carc::driver::*;
use qdma_carc::env::*;
use qdma_carc::sched::{Io, Out, Resp, Ticket};
use qdma_carc::{Qdma, QdmaCfg};

const RING: u32 = 64; // ring size index 0: 64 entries (63 descriptors + the status entry)

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

fn pattern(n: usize, seed: u64) -> Vec<u8> {
    (0..n).map(|i| (i as u64).wrapping_mul(7).wrapping_add(seed.wrapping_mul(31)) as u8 ^ (i >> 8) as u8).collect()
}

enum Held {
    Resp(Resp),
    H2c(H2cPacket),
}

/// The asynchronous environment: host memory, the user's AXI memory, requests that wait for their (random) answer.
struct Wire {
    host: Vec<u8>,
    user: Vec<u8>,
    rng: Rng,
    pend: Vec<(Ticket, Held)>,
    /// Requests are answered in random order (otherwise oldest first).
    shuffle: bool,
    /// The H2C stream accepts packets.
    h2c_open: bool,
    pkts: Vec<H2cPacket>,
    /// Host writes in the order the engines issued them: (address, length).
    writes: Vec<(u64, usize)>,
    peak_jobs: usize,
    peak_pend: usize,
    peak_c2h: usize,
    host_reads: usize,
    axi_ops: usize,
    /// AXI writes to this address are answered SLVERR (and not stored).
    bad_axi: Option<u64>,
}

impl Wire {
    fn new(seed: u64) -> Wire {
        Wire {
            host: vec![0; 16 << 20],
            user: vec![0; 1 << 20],
            rng: Rng(seed | 1),
            pend: Vec::new(),
            shuffle: true,
            h2c_open: true,
            pkts: Vec::new(),
            writes: Vec::new(),
            peak_jobs: 0,
            peak_pend: 0,
            peak_c2h: 0,
            host_reads: 0,
            axi_ops: 0,
            bad_axi: None,
        }
    }

    fn put(&mut self, a: u64, d: &[u8]) {
        self.host[a as usize..a as usize + d.len()].copy_from_slice(d);
    }

    fn get(&self, a: u64, n: usize) -> &[u8] {
        &self.host[a as usize..a as usize + n]
    }

    fn u64_at(&self, a: u64) -> u64 {
        u64::from_le_bytes(self.get(a, 8).try_into().unwrap())
    }

    /// The effects and requests in the order the engines produced them: effects land at once, a read samples memory when issued.
    fn accept(&mut self, o: Out) {
        match o {
            Out::HostWrite { addr, data, .. } => {
                self.put(addr, &data);
                self.writes.push((addr, data.len()));
            }
            Out::Msix { .. } | Out::Intx { .. } => {}
            Out::Req(t, io) => {
                let h = match io {
                    Io::HostRead { addr, len, .. } => {
                        self.host_reads += 1;
                        Held::Resp(Resp::Read { data: self.get(addr, len).to_vec(), ok: true })
                    }
                    Io::AxiRead { addr, len } => {
                        self.axi_ops += 1;
                        Held::Resp(Resp::AxiRead { data: self.user[addr as usize..addr as usize + len].to_vec(), resp: 0 })
                    }
                    Io::AxiWrite { addr, data } => {
                        self.axi_ops += 1;
                        if self.bad_axi == Some(addr) {
                            Held::Resp(Resp::AxiWrite { resp: 2 })
                        } else {
                            self.user[addr as usize..addr as usize + data.len()].copy_from_slice(&data);
                            Held::Resp(Resp::AxiWrite { resp: 0 })
                        }
                    }
                    Io::H2c(p) => Held::H2c(p),
                };
                self.pend.push((t, h));
            }
        }
    }

    /// Run the engines against the environment until nothing is left (requests held back by a closed H2C stream stay parked).
    fn drive(&mut self, d: &mut Qdma) {
        for _ in 0..5_000_000 {
            d.advance();
            for o in d.take_out() {
                self.accept(o);
            }
            self.peak_jobs = self.peak_jobs.max(d.jobs_active());
            self.peak_pend = self.peak_pend.max(self.pend.len());
            self.peak_c2h = self.peak_c2h.max(d.c2h_inflight());
            let ready: Vec<usize> = (0..self.pend.len()).filter(|&i| !matches!(self.pend[i].1, Held::H2c(_)) || self.h2c_open).collect();
            if ready.is_empty() {
                return;
            }
            let i = if self.shuffle { ready[self.rng.below(ready.len() as u64) as usize] } else { ready[0] };
            let (t, h) = self.pend.remove(i);
            match h {
                Held::Resp(r) => d.complete(t, r),
                Held::H2c(p) => {
                    self.pkts.push(p);
                    d.complete(t, Resp::Sent);
                }
            }
        }
        panic!("the engines did not settle");
    }
}

fn new_dev(max_fetch_code: u32) -> Qdma {
    let mut d = Qdma::new(QdmaCfg::new(64));
    let mut p = Direct { d: &mut d, func: 0 };
    setup_globals(&mut p, &[RING; 16], &[256, 512, 1024, 4096]);
    fmap_set(&mut p, 0, 0, 32);
    // GLBL_DSC_CFG: descriptors per fetch request = 8 << max_fetch_code
    p.wr(0x250, max_fetch_code << 3 | 6);
    d
}

fn mm_queue(qid: u32, c2h: bool, base: u64) -> Queue {
    Queue { qid, func: 0, c2h, mm: true, ring_idx: 0, ring_base: base, dsc_sz: 2, wbk: true, wbi_chk: true, ..Default::default() }
}

fn mm_desc(src: u64, len: usize, dst: u64) -> [u8; 32] {
    let mut d = [0u8; 32];
    d[0..8].copy_from_slice(&src.to_le_bytes());
    d[8..10].copy_from_slice(&(len as u16).to_le_bytes());
    d[16..24].copy_from_slice(&dst.to_le_bytes());
    d
}

fn st_desc(mdata: u32, len: usize, addr: u64) -> [u8; 16] {
    let mut d = [0u8; 16];
    d[0..4].copy_from_slice(&mdata.to_le_bytes());
    d[4..6].copy_from_slice(&(len as u16).to_le_bytes());
    d[8..16].copy_from_slice(&addr.to_le_bytes());
    d
}

/// Six H2C and six C2H MM queues and three H2C stream queues, each with a random number of random-length descriptors, all started
/// before the engines run once.
fn mixed_queues(seed: u64, shuffle: bool, max_fetch_code: u32) -> Wire {
    let mut w = Wire::new(seed);
    w.shuffle = shuffle;
    let mut d = new_dev(max_fetch_code);
    let mut rng = Rng(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
    struct MmJob {
        q: u32,
        n: usize,
        regions: Vec<(u64, usize, Vec<u8>)>,
    }
    let (mut h2c_jobs, mut c2h_jobs) = (Vec::new(), Vec::new());
    for k in 0..6u32 {
        // H2C MM: host buffer -> user memory region k
        let ring = 0x1_0000 + 0x2000 * u64::from(k);
        mm_queue(k, false, ring).enable(&mut Direct { d: &mut d, func: 0 });
        let n = 2 + rng.below(7) as usize;
        let mut job = MmJob { q: k, n, regions: Vec::new() };
        for i in 0..n {
            let len = 1 + rng.below(3000) as usize;
            let src = 0x10_0000 + 0x2_0000 * u64::from(k) + 0x4000 * i as u64 + rng.below(8);
            let dst = 0x1_0000 * u64::from(k) + 0x2000 * i as u64 + rng.below(64);
            let data = pattern(len, seed + u64::from(k) * 100 + i as u64);
            w.put(src, &data);
            w.put(ring + 32 * i as u64, &mm_desc(src, len, dst));
            job.regions.push((dst, len, data));
        }
        h2c_jobs.push(job);
        // C2H MM: user memory region (preloaded) -> host buffer
        let ring = 0x3_0000 + 0x2000 * u64::from(k);
        mm_queue(k, true, ring).enable(&mut Direct { d: &mut d, func: 0 });
        let n = 2 + rng.below(7) as usize;
        let mut job = MmJob { q: k, n, regions: Vec::new() };
        for i in 0..n {
            let len = 1 + rng.below(3000) as usize;
            let src = 0x8_0000 + 0x1_0000 * u64::from(k) + 0x2000 * i as u64 + rng.below(64);
            let dst = 0x40_0000 + 0x2_0000 * u64::from(k) + 0x4000 * i as u64 + rng.below(8);
            let data = pattern(len, seed + 1000 + u64::from(k) * 100 + i as u64);
            w.user[src as usize..src as usize + len].copy_from_slice(&data);
            w.put(ring + 32 * i as u64, &mm_desc(src, len, dst));
            job.regions.push((dst, len, data));
        }
        c2h_jobs.push(job);
    }
    type Pkts = Vec<(u32, Vec<u8>)>;
    let mut st_jobs: Vec<(u32, Pkts)> = Vec::new();
    for j in 0..3u32 {
        let qid = 10 + j;
        let ring = 0x5_0000 + 0x2000 * u64::from(j);
        Queue { qid, func: 0, c2h: false, mm: false, ring_idx: 0, ring_base: ring, dsc_sz: 1, wbk: true, wbi_chk: true, ..Default::default() }.enable(&mut Direct { d: &mut d, func: 0 });
        let n = 2 + rng.below(5) as usize;
        let mut pk = Vec::new();
        for i in 0..n {
            let len = if rng.below(6) == 0 { 0 } else { 1 + rng.below(3000) as usize };
            let src = 0x60_0000 + 0x2_0000 * u64::from(j) + 0x4000 * i as u64;
            let data = pattern(len, seed + 5000 + u64::from(j) * 10 + i as u64);
            w.put(src, &data);
            let mdata = (j << 8) | i as u32;
            w.put(ring + 16 * i as u64, &st_desc(mdata, len, src));
            pk.push((mdata, data));
        }
        st_jobs.push((qid, pk));
    }
    // every doorbell, back to back, then the engines run once
    let mut p = Direct { d: &mut d, func: 0 };
    for j in &h2c_jobs {
        h2c_pidx(&mut p, Q_BASE_PF, j.q, j.n as u32, false);
    }
    for j in &c2h_jobs {
        c2h_pidx(&mut p, Q_BASE_PF, j.q, j.n as u32, false);
    }
    for (qid, pk) in &st_jobs {
        h2c_pidx(&mut p, Q_BASE_PF, *qid, pk.len() as u32, false);
    }
    w.drive(&mut d);
    assert!(w.pend.is_empty(), "requests left parked");
    assert_eq!(d.jobs_active(), 0, "every job finished");
    // golden checks
    for j in &h2c_jobs {
        for (i, (dst, len, data)) in j.regions.iter().enumerate() {
            assert_eq!(&w.user[*dst as usize..*dst as usize + len], &data[..], "H2C MM queue {} descriptor {i}", j.q);
        }
        let wb = w.u64_at(0x1_0000 + 0x2000 * u64::from(j.q) + 63 * 32);
        assert_eq!(wb >> 16 & 0xffff, j.n as u64, "H2C MM queue {} status writeback {wb:#x}", j.q);
    }
    for j in &c2h_jobs {
        for (i, (dst, len, data)) in j.regions.iter().enumerate() {
            assert_eq!(w.get(*dst, *len), &data[..], "C2H MM queue {} descriptor {i}", j.q);
        }
        let wb = w.u64_at(0x3_0000 + 0x2000 * u64::from(j.q) + 63 * 32);
        assert_eq!(wb >> 16 & 0xffff, j.n as u64, "C2H MM queue {} status writeback {wb:#x}", j.q);
    }
    for (qid, pk) in &st_jobs {
        let got: Vec<&H2cPacket> = w.pkts.iter().filter(|p| p.qid == *qid as u16).collect();
        assert_eq!(got.len(), pk.len(), "H2C stream queue {qid}: packet count");
        for (g, (mdata, data)) in got.iter().zip(pk) {
            assert_eq!((g.mdata, &g.data, g.zero_byte, g.err), (*mdata, data, data.is_empty(), false), "H2C stream queue {qid}: packets in order, intact");
        }
        let j = (*qid - 10) as u64;
        let wb = w.u64_at(0x5_0000 + 0x2000 * j + 63 * 16);
        assert_eq!(wb >> 16 & 0xffff, pk.len() as u64, "H2C stream queue {qid} status writeback {wb:#x}");
    }
    assert!(d.log.is_empty(), "engine log: {:?}", d.log);
    w
}

#[test]
fn many_queues_random_interleaving_move_the_right_data() {
    for seed in [1u64, 2, 3, 7, 11, 0xbeef, 0x1234_5678] {
        let w = mixed_queues(seed, true, 6);
        // 15 queues were started together: their jobs and their requests overlapped
        assert!(w.peak_jobs >= 12, "seed {seed}: peak jobs {}", w.peak_jobs);
        assert!(w.peak_pend >= 10, "seed {seed}: peak outstanding requests {}", w.peak_pend);
    }
}

#[test]
fn the_same_run_in_order_gives_the_same_result() {
    // the golden checks hold for answers in request order too (the shuffled runs above are not an accident of ordering)
    let w = mixed_queues(5, false, 6);
    assert!(w.peak_pend >= 10);
}

#[test]
fn small_fetch_bursts_pipeline_the_next_fetch_ahead_of_the_data() {
    // 8 descriptors per fetch request: the fetch of the next batch is issued before the data of the current one moves
    for seed in [4u64, 9, 21] {
        let w = mixed_queues(seed, true, 0);
        assert!(w.peak_jobs >= 12);
    }
    let mut w = Wire::new(3);
    let mut d = new_dev(0);
    mm_queue(0, false, 0x1_0000).enable(&mut Direct { d: &mut d, func: 0 });
    for i in 0..30u64 {
        let data = pattern(100, i);
        w.put(0x10_0000 + 0x1000 * i, &data);
        w.put(0x1_0000 + 32 * i, &mm_desc(0x10_0000 + 0x1000 * i, 100, 0x100 * i));
    }
    h2c_pidx(&mut Direct { d: &mut d, func: 0 }, Q_BASE_PF, 0, 30, false);
    d.advance();
    let outs = d.take_out();
    let fetches: Vec<usize> = outs
        .iter()
        .filter_map(|o| match o {
            Out::Req(_, Io::HostRead { addr, len, .. }) if (0x1_0000..0x1_0000 + 32 * 64).contains(addr) => Some(*len),
            _ => None,
        })
        .collect();
    assert_eq!(fetches, vec![8 * 32, 8 * 32], "the second batch is requested together with the first");
    for o in outs {
        w.accept(o);
    }
    w.drive(&mut d);
    for i in 0..30usize {
        assert_eq!(&w.user[0x100 * i..0x100 * i + 100], &pattern(100, i as u64)[..], "descriptor {i}");
    }
}

/// Four C2H stream queues; every packet is submitted before any request is answered.
#[test]
fn c2h_packets_in_flight_are_reported_in_arrival_order() {
    for seed in [1u64, 5, 9] {
        let mut w = Wire::new(seed);
        let mut d = new_dev(6);
        let mut rng = Rng(seed.wrapping_mul(0x2545_f491_4f6c_dd1d) | 1);
        let queues = [4u32, 5, 6, 7];
        let ring = |q: u32| 0x1_0000 + 0x1000 * u64::from(q);
        let cmpt = |q: u32| 0x3_0000 + 0x1000 * u64::from(q);
        let buf = |q: u32, i: u64| 0x70_0000 + 0x10_0000 * u64::from(q - 4) + 0x1000 * i;
        for &q in &queues {
            let mut p = Direct { d: &mut d, func: 0 };
            Queue { qid: q, func: 0, c2h: true, mm: false, ring_idx: 0, ring_base: ring(q), dsc_sz: 0, fcrd: false, ..Default::default() }.enable(&mut p);
            let c = CmptCfg { qid: q, func: 0, ring_idx: 0, base: cmpt(q), desc_size: 0, trig: 1, en_int: false, en_stat: false, vec: 5, aggr: false, counter_idx: 0, timer_idx: 0, ovf_chk_dis: false };
            c2h_st_extras(&mut p, q, 1, &c); // 512 B buffers
            for i in 0..40u64 {
                w.put(ring(q) + 8 * i, &buf(q, i).to_le_bytes());
            }
            c2h_pidx(&mut p, Q_BASE_PF, q, 40, false);
            cmpt_cidx(&mut p, Q_BASE_PF, q, 0, false, false, 1, 0, 0);
        }
        // 24 packets, round robin over the queues with random sizes; the completion of each is sent right behind its packet
        let mut order = Vec::new();
        let mut per_q: Vec<Vec<(Vec<u8>, u64)>> = vec![Vec::new(); 4];
        let mut used = [0u64; 4];
        for k in 0..24u64 {
            let qi = rng.below(4) as usize;
            let q = queues[qi];
            let len = 1 + rng.below(1800) as usize;
            let data = pattern(len, seed * 100 + k);
            let first_buf = used[qi];
            used[qi] += (len as u64).div_ceil(512);
            d.submit_c2h_packet(C2hPacket { qid: q as u16, data: data.clone(), has_cmpt: true, marker: false, port_id: 0 });
            let mut cd = vec![0u8; 8];
            cd[2..6].copy_from_slice(&(len as u32).to_le_bytes());
            d.cmpt_beat(CmptBeat { data: cd, size: 0, qid: q as u16, cmpt_type: 3, wait_pld_pkt_id: (k + 1) as u16, user_trig: false, col_idx: 0, err_idx: 7, ..Default::default() });
            order.push(q as u16);
            per_q[qi].push((data, first_buf));
        }
        w.drive(&mut d);
        assert!(w.pend.is_empty() && d.jobs_active() == 0);
        assert!(w.peak_c2h >= 8, "seed {seed}: C2H packets in flight at once: {}", w.peak_c2h);
        // reports in arrival order, none dropped
        let statuses: Vec<C2hStatus> = d.events.iter().filter_map(|e| if let Event::C2h(s) = e { Some(s.clone()) } else { None }).collect();
        assert_eq!(statuses.iter().map(|s| s.qid).collect::<Vec<_>>(), order, "axis_c2h_status in arrival order");
        assert!(statuses.iter().all(|s| !s.drop && s.cmp && !s.error));
        // payload in the claimed buffers, completion entries in order, every entry written after its payload
        for (qi, &q) in queues.iter().enumerate() {
            for (i, (data, first)) in per_q[qi].iter().enumerate() {
                for (b, chunk) in data.chunks(512).enumerate() {
                    assert_eq!(w.get(buf(q, first + b as u64), chunk.len()), chunk, "queue {q} packet {i} buffer {b}");
                }
                let ent = w.u64_at(cmpt(q) + 8 * i as u64);
                assert_eq!(ent >> 16 & 0xffff_ffff, data.len() as u64, "queue {q}: completion entry {i}");
                let last_payload = buf(q, first + (data.len() as u64).div_ceil(512) - 1);
                let wp = w.writes.iter().position(|&(a, _)| a == last_payload).expect("payload write");
                let wc = w.writes.iter().position(|&(a, _)| a == cmpt(q) + 8 * i as u64).expect("completion write");
                assert!(wp < wc, "queue {q} packet {i}: the payload is written before its completion entry");
            }
            assert_eq!(d.cmpt[q as usize].get(cmpt::PIDX), per_q[qi].len() as u64, "queue {q}: completion ring producer index");
        }
        assert!(d.log.is_empty(), "{:?}", d.log);
    }
}

#[test]
fn a_stalled_h2c_stream_backpressures_its_queues_but_not_mm() {
    let mut w = Wire::new(8);
    w.h2c_open = false;
    let mut d = new_dev(6);
    // MM H2C queue 0 and two stream queues
    mm_queue(0, false, 0x1_0000).enable(&mut Direct { d: &mut d, func: 0 });
    let mm = pattern(2500, 3);
    w.put(0x10_0000, &mm);
    w.put(0x1_0000, &mm_desc(0x10_0000, 2500, 0x400));
    let mut expect = Vec::new();
    for (j, qid) in [10u32, 11].iter().enumerate() {
        let ring = 0x5_0000 + 0x2000 * j as u64;
        Queue { qid: *qid, func: 0, c2h: false, mm: false, ring_idx: 0, ring_base: ring, dsc_sz: 1, wbk: true, wbi_chk: true, ..Default::default() }.enable(&mut Direct { d: &mut d, func: 0 });
        for i in 0..3u64 {
            let data = pattern(200 + 50 * i as usize, 40 + j as u64 * 3 + i);
            let src = 0x60_0000 + 0x1_0000 * j as u64 + 0x1000 * i;
            w.put(src, &data);
            w.put(ring + 16 * i, &st_desc((j as u32) << 8 | i as u32, data.len(), src));
            expect.push((*qid as u16, (j as u32) << 8 | i as u32, data));
        }
    }
    let mut p = Direct { d: &mut d, func: 0 };
    h2c_pidx(&mut p, Q_BASE_PF, 0, 1, false);
    h2c_pidx(&mut p, Q_BASE_PF, 10, 3, false);
    h2c_pidx(&mut p, Q_BASE_PF, 11, 3, false);
    w.drive(&mut d);
    // the stream is closed: no packet went out, each stream queue waits on its first packet (one request each), the MM queue is done
    assert!(w.pkts.is_empty());
    assert_eq!(w.pend.len(), 2, "one parked packet per stream queue");
    assert_eq!(d.jobs_active(), 2);
    assert_eq!(&w.user[0x400..0x400 + 2500], &mm[..], "MM data moved while the stream was stalled");
    assert_eq!(w.u64_at(0x1_0000 + 63 * 32) >> 16 & 0xffff, 1, "MM status written");
    assert_eq!(w.u64_at(0x5_0000 + 63 * 16), 0, "no stream status before the first packet left");
    // open the stream: everything flows, per-queue order kept
    w.h2c_open = true;
    w.drive(&mut d);
    assert_eq!(w.pkts.len(), 6);
    for qid in [10u16, 11] {
        let got: Vec<(u32, &Vec<u8>)> = w.pkts.iter().filter(|p| p.qid == qid).map(|p| (p.mdata, &p.data)).collect();
        let want: Vec<(u32, &Vec<u8>)> = expect.iter().filter(|e| e.0 == qid).map(|e| (e.1, &e.2)).collect();
        assert_eq!(got, want, "queue {qid}");
    }
    assert_eq!(d.jobs_active(), 0);
}

#[test]
fn an_error_on_one_queue_leaves_the_others_running() {
    let mut w = Wire::new(12);
    w.bad_axi = Some(0x1000); // queue 1's destination
    let mut d = new_dev(6);
    for k in 0..3u32 {
        mm_queue(k, false, 0x1_0000 + 0x2000 * u64::from(k)).enable(&mut Direct { d: &mut d, func: 0 });
        for i in 0..3u64 {
            let data = pattern(900, u64::from(k) * 10 + i);
            let src = 0x10_0000 + 0x1_0000 * u64::from(k) + 0x1000 * i;
            w.put(src, &data);
            w.put(0x1_0000 + 0x2000 * u64::from(k) + 32 * i, &mm_desc(src, 900, 0x1000 * u64::from(k) + 0x4000 * i));
        }
    }
    let mut p = Direct { d: &mut d, func: 0 };
    for k in 0..3 {
        h2c_pidx(&mut p, Q_BASE_PF, k, 3, false);
    }
    w.drive(&mut d);
    // queue 1's first descriptor failed on the AXI write: the queue is invalidated with one error status, the others finished
    assert_eq!(d.sw[0][1].get(sw::QEN), 0);
    assert_eq!(d.sw[0][1].get(sw::ERR), 2);
    assert_eq!(w.u64_at(0x1_0000 + 0x2000 + 63 * 32) & 3, 2, "the error status of queue 1");
    for k in [0u64, 2] {
        for i in 0..3u64 {
            let at = (0x1000 * k + 0x4000 * i) as usize;
            assert_eq!(&w.user[at..at + 900], &pattern(900, k * 10 + i)[..], "queue {k} descriptor {i}");
        }
        assert_eq!(w.u64_at(0x1_0000 + 0x2000 * k + 63 * 32) >> 16 & 0xffff, 3);
        assert_eq!(d.sw[0][k as usize].get(sw::ERR), 0);
    }
    assert_eq!(d.jobs_active(), 0);
}
