// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Directed tests of the AXI4 -> AHB bridge (`amba::bridge::AxiAhb`) against restatements of the AHB burst rules (ARM IHI 0033 C 3.6, 3.7: INCR bursts never cross
//! a 1KB boundary, WRAP4/8/16 wrap at beats x size) and of the AXI -> AHB attribute map: the AHB beats the bridge issues, their protection bits and
//! HWSTRB, the responses (SLVERR per erroring beat), back-pressure on B / R, `idle()` against the number of outstanding transactions, the
//! write-before-read order of simultaneous AW / AR, and a reset in every state.

use amba::ahb::sub::{ErrRange, SubCfg, Subordinate};
use amba::ahb::{self, AhbCfg};
use amba::bridge::AxiAhb;
use amba::{Cfg, MgrSig, RBeat, Req, WBeat};

const FIXED: u8 = 0;
const INCR: u8 = 1;
const WRAP: u8 = 2;

#[derive(Clone, Debug, PartialEq, Eq)]
struct Beat {
    addr: u64,
    htrans: u8,
    hburst: u8,
    hsize: u8,
    hwrite: bool,
    hprot: u8,
    hnonsec: bool,
}

struct Rig {
    br: AxiAhb,
    sub: Subordinate,
    beats: Vec<Beat>,
    outstanding: i32,
}

impl Rig {
    fn new(bytes: usize, err: Vec<ErrRange>) -> Rig {
        let axi = Cfg::axi4(bytes);
        let ahb = AhbCfg { ext_mem: false, ..AhbCfg::ahb5(bytes) };
        let mut sc = SubCfg::new(ahb.clone());
        sc.err = err;
        let mut rig = Rig { br: AxiAhb::new(axi, ahb), sub: Subordinate::new(sc), beats: Vec::new(), outstanding: 0 };
        for _ in 0..2 {
            rig.tick_ex(false, &MgrSig::default());
        }
        rig.tick_ex(true, &MgrSig::default());
        rig
    }

    fn tick_ex(&mut self, rn: bool, m: &MgrSig) {
        let hm = self.br.ahb.sig.clone();
        let hs = self.sub.sig.clone();
        if rn && hs.hready && hm.htrans >= ahb::NONSEQ {
            self.beats.push(Beat { addr: hm.haddr, htrans: hm.htrans, hburst: hm.hburst, hsize: hm.hsize, hwrite: hm.hwrite, hprot: hm.hprot, hnonsec: hm.hnonsec });
        }
        // the data phase of a read: HWSTRB is LOW (recommendation NC-6)
        self.br.clock(rn, m, &hs);
        self.sub.clock(rn, &hm, true, hs.hready);
    }

    fn tick(&mut self, m: &MgrSig) {
        let (aw, ar, b, r) = (m.awvalid && self.br.axi.awready, m.arvalid && self.br.axi.arready, m.bready && self.br.axi.bvalid, m.rready && self.br.axi.rvalid && self.br.axi.r.last);
        self.tick_ex(true, m);
        self.outstanding += i32::from(aw) + i32::from(ar) - i32::from(b) - i32::from(r);
        assert_eq!(self.br.idle(), self.outstanding == 0, "idle() against {} outstanding", self.outstanding);
    }

    /// One write; the AXI manager follows AW -> W beats -> B with BREADY LOW for `b_stall` cycles after BVALID first shows.
    fn write(&mut self, req: &Req, data: &[Vec<u8>], strb: &[u128], b_stall: u32) -> (u32, u8) {
        let n = req.beats() as usize;
        assert_eq!(data.len(), n);
        let (mut aw_done, mut wi, mut stall) = (false, 0usize, b_stall);
        for _ in 0..4000 {
            let m = MgrSig { awvalid: !aw_done, aw: req.clone(), wvalid: wi < n, w: if wi < n { WBeat { data: data[wi].clone(), strb: strb[wi], last: wi + 1 == n, ..Default::default() } } else { WBeat::default() }, bready: stall == 0, ..Default::default() };
            if self.br.axi.bvalid && stall > 0 {
                stall -= 1;
                let held = self.br.axi.b.clone();
                self.tick(&m);
                assert_eq!(self.br.axi.b, held, "B is held while BREADY is LOW");
                continue;
            }
            if m.awvalid && self.br.axi.awready {
                aw_done = true;
            }
            if m.wvalid && self.br.axi.wready {
                wi += 1;
            }
            let done = m.bready && self.br.axi.bvalid;
            let resp = (self.br.axi.b.id, self.br.axi.b.resp);
            self.tick(&m);
            if done {
                assert!(aw_done && wi == n);
                return resp;
            }
        }
        panic!("write did not finish");
    }

    /// One read; RREADY is HIGH except for `r_stall` cycles after each beat shows.
    fn read(&mut self, req: &Req, r_stall: u32) -> Vec<RBeat> {
        let mut out = Vec::new();
        let (mut ar_done, mut stall) = (false, 0u32);
        for _ in 0..4000 {
            let rv = self.br.axi.rvalid;
            let m = MgrSig { arvalid: !ar_done, ar: req.clone(), rready: !(rv && stall > 0), ..Default::default() };
            if rv && stall > 0 {
                stall -= 1;
                let held = self.br.axi.r.clone();
                self.tick(&m);
                assert_eq!(self.br.axi.r, held, "R is held while RREADY is LOW");
                continue;
            }
            if m.arvalid && self.br.axi.arready {
                ar_done = true;
            }
            let got = if rv { Some(self.br.axi.r.clone()) } else { None };
            self.tick(&m);
            if let Some(b) = got {
                let last = b.last;
                out.push(b);
                stall = r_stall;
                if last {
                    return out;
                }
            }
        }
        panic!("read did not finish");
    }
}

fn addrs(r: &Req) -> Vec<u64> {
    let (n, sz) = (u64::from(r.len) + 1, 1u64 << r.size);
    (0..n)
        .map(|i| match r.burst {
            FIXED => r.addr,
            INCR => r.addr + i * sz,
            _ => {
                let span = n * sz;
                let base = r.addr / span * span;
                base + (r.addr + i * sz) % span
            }
        })
        .collect()
}

/// The AHB beats the bridge must issue for `r` and the AHB burst kinds it uses (counts per HBURST) and the number of 1KB splits.
fn expect_ahb(r: &Req, write: bool) -> (Vec<Beat>, [u64; 8], u64) {
    let mk = |addr: u64, htrans: u8, hburst: u8| Beat { addr, htrans, hburst, hsize: r.size, hwrite: write, hprot: u8::from(r.prot & 4 == 0) | (r.prot & 1) << 1 | (r.cache & 1) << 2 | (r.cache >> 1 & 1) << 3, hnonsec: r.prot & 2 != 0 };
    let n = u64::from(r.len) + 1;
    let sz = 1u64 << r.size;
    let ad = addrs(r);
    let (mut out, mut kinds, mut splits) = (Vec::new(), [0u64; 8], 0u64);
    match r.burst {
        FIXED => {
            for a in &ad {
                out.push(mk(*a, ahb::NONSEQ, ahb::SINGLE));
                kinds[0] += 1;
            }
        }
        WRAP if matches!(n, 4 | 8 | 16) => {
            let k = match n {
                4 => ahb::WRAP4,
                8 => ahb::WRAP8,
                _ => ahb::WRAP16,
            };
            for (i, a) in ad.iter().enumerate() {
                out.push(mk(*a, if i == 0 { ahb::NONSEQ } else { ahb::SEQ }, k));
            }
            kinds[k as usize] += 1;
        }
        WRAP => {
            for a in &ad {
                out.push(mk(*a, ahb::NONSEQ, ahb::SINGLE));
                kinds[0] += 1;
            }
        }
        _ => {
            let (mut a, mut left) = (r.addr, n);
            while left > 0 {
                let room = ((0x400 - (a & 0x3ff)) / sz).min(left);
                if room < left {
                    splits += 1;
                }
                let k = match room {
                    1 => ahb::SINGLE,
                    4 => ahb::INCR4,
                    8 => ahb::INCR8,
                    16 => ahb::INCR16,
                    _ => ahb::INCR,
                };
                for i in 0..room {
                    out.push(mk(a + i * sz, if i == 0 { ahb::NONSEQ } else { ahb::SEQ }, k));
                }
                kinds[k as usize] += 1;
                a += room * sz;
                left -= room;
            }
        }
    }
    (out, kinds, splits)
}

fn req(id: u32, addr: u64, len: u8, size: u8, burst: u8, prot: u8, cache: u8) -> Req {
    Req { id, addr, len, size, burst, prot, cache, ..Default::default() }
}

fn pat(seed: u64, bytes: usize) -> Vec<u8> {
    (0..bytes).map(|i| (seed.wrapping_mul(31).wrapping_add(i as u64 * 7) ^ 0xa5) as u8).collect()
}

/// A catalogue of requests that reaches every burst kind, every split, every size.
fn requests(bytes: usize) -> Vec<Req> {
    let full = bytes.trailing_zeros() as u8;
    let mut v = Vec::new();
    let mut id = 0u32;
    for size in 0..=full.min(3) {
        let sz = 1u64 << size;
        for (len, burst) in [(0u8, INCR), (1, INCR), (2, INCR), (3, INCR), (4, INCR), (7, INCR), (8, INCR), (15, INCR), (16, INCR), (22, INCR), (3, FIXED), (0, FIXED), (1, WRAP), (3, WRAP), (7, WRAP), (15, WRAP)] {
            let n = u64::from(len) + 1;
            // a start well inside 1KB, one that is 1 / 2 / n-1 beats short of the boundary, and one that is exactly at it
            let starts: Vec<u64> = if burst == INCR {
                vec![0x2000, 0x2400 - sz, 0x2400 - 2 * sz, 0x2400 - n.saturating_sub(1).max(1) * sz, 0x2400, 0x2400 - 4 * sz, 0x2400 - 8 * sz, 0x2400 - 16 * sz, 0x2800 - 3 * sz]
            } else if burst == WRAP {
                vec![0x2000 + sz, 0x2000 + (n - 1) * sz, 0x2400 + n * sz / 2 * ((n / 2) % 2)]
            } else {
                vec![0x2000 + sz * 3]
            };
            for a in starts {
                let a = a & !(sz - 1);
                id += 1;
                let prot = (id % 8) as u8;
                let cache = (id * 7 % 16) as u8;
                v.push(req(id % 16, a, len, size, burst, prot, cache));
            }
        }
    }
    v
}

#[test]
fn axi_ahb_issues_the_specified_ahb_bursts_for_every_axi_burst() {
    for bytes in [4usize, 8] {
        let mut rig = Rig::new(bytes, Vec::new());
        let (mut total_kinds, mut total_splits) = ([0u64; 8], 0u64);
        for (k, r) in requests(bytes).into_iter().enumerate() {
            let n = r.beats() as usize;
            let ad = addrs(&r);
            let sz = 1usize << r.size;
            for write in [false, true] {
                rig.beats.clear();
                let (want, kinds, splits) = expect_ahb(&r, write);
                let (b0, s0) = (rig.br.bursts, rig.br.split_1kb);
                if write {
                    // lanes outside a beat's transfer carry no strobe; inside, a pattern of set / cleared bits
                    let mut data = Vec::new();
                    let mut strb = Vec::new();
                    for (i, a) in ad.iter().enumerate() {
                        let d = pat(k as u64 * 64 + i as u64, bytes);
                        let lo = (*a as usize) & (bytes - 1) & !(sz - 1);
                        let mut s = 0u128;
                        for l in 0..sz {
                            if (i + k + l as usize) % 3 != 1 {
                                s |= 1u128 << (lo + l);
                            }
                        }
                        data.push(d);
                        strb.push(s);
                    }
                    let (id, resp) = rig.write(&r, &data, &strb, (k % 3) as u32);
                    assert_eq!((id, resp), (r.id, 0), "write {r:?}");
                    // memory: only the strobed bytes of every beat arrive (later beats of a FIXED burst overwrite)
                    let mut model = std::collections::BTreeMap::new();
                    for (i, a) in ad.iter().enumerate() {
                        let lo = (*a as usize) & (bytes - 1) & !(sz - 1);
                        for l in 0..sz {
                            if strb[i] >> (lo + l) & 1 != 0 {
                                model.insert((*a & !(sz as u64 - 1)) + l as u64, data[i][lo + l]);
                            }
                        }
                    }
                    for (a, v) in &model {
                        assert_eq!(rig.sub.mem.read_byte(*a), *v, "write {r:?} byte {a:#x}");
                    }
                } else {
                    for i in 0..(n as u64 * sz as u64 + 64).min(0x3000) {
                        let a = 0x1f00 + i;
                        rig.sub.mem.write_byte(a, (a as u8).wrapping_mul(5) ^ 0x3c);
                    }
                    for a in 0x2000..0x2c00u64 {
                        rig.sub.mem.write_byte(a, (a as u8).wrapping_mul(5) ^ 0x3c);
                    }
                    let got = rig.read(&r, (k % 3) as u32);
                    assert_eq!(got.len(), n, "read {r:?}");
                    for (i, b) in got.iter().enumerate() {
                        assert_eq!((b.id, b.resp, b.last), (r.id, 0, i + 1 == n), "read {r:?} beat {i}");
                        let lo = (ad[i] as usize) & (bytes - 1) & !(sz - 1);
                        for l in 0..sz {
                            let x = (ad[i] & !(sz as u64 - 1)) + l as u64;
                            assert_eq!(b.data[lo + l], (x as u8).wrapping_mul(5) ^ 0x3c, "read {r:?} beat {i} byte {x:#x}");
                        }
                    }
                }
                assert_eq!(rig.beats, want, "{} {r:?}", if write { "write" } else { "read" });
                for i in 0..8 {
                    assert_eq!(rig.br.bursts[i] - b0[i], kinds[i], "burst kind {i} of {r:?}");
                    total_kinds[i] += kinds[i];
                }
                assert_eq!(rig.br.split_1kb - s0, splits, "1KB splits of {r:?}");
                total_splits += splits;
            }
        }
        assert!(total_splits > 100 && total_kinds.iter().all(|&k| k > 0), "{total_splits} {total_kinds:?}");
    }
}

#[test]
fn axi_ahb_maps_error_responses_per_beat() {
    // an AHB ERROR window over the middle of the bursts: SLVERR on exactly the erroring read beats, SLVERR on a write if any beat errs
    let err = vec![ErrRange { lo: 0x2010, hi: 0x2020, read: true, write: false }, ErrRange { lo: 0x2108, hi: 0x2110, read: false, write: true }];
    let mut rig = Rig::new(4, err);
    let r = req(3, 0x2000, 7, 2, INCR, 0, 0);
    let got = rig.read(&r, 0);
    let resp: Vec<u8> = got.iter().map(|b| b.resp).collect();
    assert_eq!(resp, vec![0, 0, 0, 0, 2, 2, 2, 2], "beats at 0x2010..0x2020 answer SLVERR");
    assert_eq!(rig.br.errors, 4);
    // a write that does not touch the window, one that ends in it, one that starts in it
    for (a, want) in [(0x2000u64, 0u8), (0x2104, 2), (0x2108, 2), (0x2100, 0), (0x2110, 0)] {
        let r = req(4, a, 1, 2, INCR, 0, 0);
        let (id, resp) = rig.write(&r, &[vec![1, 2, 3, 4], vec![5, 6, 7, 8]], &[0xf, 0xf], 0);
        assert_eq!((id, resp), (4, want), "write at {a:#x}");
    }
    assert_eq!(rig.br.errors, 4 + 1 + 2, "one erroring beat in the first failing write, two in the second");
    // read and write windows are independent: reading the write window is fine
    let got = rig.read(&req(5, 0x2100, 3, 2, INCR, 0, 0), 0);
    assert!(got.iter().all(|b| b.resp == 0));
}

#[test]
fn axi_ahb_write_comes_before_a_simultaneous_read_and_idle_tracks_outstanding() {
    let mut rig = Rig::new(4, Vec::new());
    for a in 0x3000..0x3040u64 {
        rig.sub.mem.write_byte(a, a as u8);
    }
    let w = req(1, 0x3010, 0, 2, INCR, 0, 0);
    let r = req(2, 0x3020, 1, 2, INCR, 0, 0);
    let mut state = (false, false, false, 0usize); // aw, ar, w sent, r beats
    let (mut wresp, mut rbeats) = (None, Vec::new());
    for _ in 0..200 {
        let m = MgrSig { awvalid: !state.0, aw: w.clone(), arvalid: !state.1, ar: r.clone(), wvalid: !state.2, w: WBeat { data: vec![9, 9, 9, 9], strb: 0xf, last: true, ..Default::default() }, bready: true, rready: true };
        let ahs = (m.awvalid && rig.br.axi.awready, m.arvalid && rig.br.axi.arready, m.wvalid && rig.br.axi.wready);
        if rig.br.axi.bvalid {
            wresp = Some(rig.br.axi.b.clone());
        }
        if rig.br.axi.rvalid {
            rbeats.push(rig.br.axi.r.clone());
        }
        rig.tick(&m);
        state.0 |= ahs.0;
        state.1 |= ahs.1;
        state.2 |= ahs.2;
        if state.0 && state.1 && wresp.is_some() && rbeats.len() == 2 {
            break;
        }
    }
    assert!(state.0 && state.1, "AW and AR taken together");
    assert_eq!(wresp.map(|b| (b.id, b.resp)), Some((1, 0)));
    assert_eq!(rbeats.iter().map(|b| (b.id, b.resp)).collect::<Vec<_>>(), vec![(2, 0), (2, 0)]);
    assert!(rig.beats[0].hwrite && rig.beats[0].addr == 0x3010, "the write is issued first");
    assert!(!rig.beats[1].hwrite && rig.beats[1].addr == 0x3020);
    assert_eq!(rig.outstanding, 0);
    assert!(rig.br.idle());
}

#[test]
fn axi_ahb_ready_outputs_follow_the_state() {
    let mut rig = Rig::new(4, Vec::new());
    assert!(rig.br.axi.awready && rig.br.axi.arready && !rig.br.axi.wready);
    let r = req(1, 0x2000, 1, 2, INCR, 0, 0);
    rig.tick(&MgrSig { awvalid: true, aw: r.clone(), ..Default::default() });
    assert!(!rig.br.axi.awready && !rig.br.axi.arready && rig.br.axi.wready, "collecting W: AW / AR closed, W open");
    let w = WBeat { data: vec![1, 2, 3, 4], strb: 0xf, last: false, ..Default::default() };
    rig.tick(&MgrSig { wvalid: true, w: w.clone(), ..Default::default() });
    assert!(rig.br.axi.wready, "still collecting");
    rig.tick(&MgrSig { wvalid: true, w: WBeat { last: true, ..w }, ..Default::default() });
    assert!(!rig.br.axi.wready && !rig.br.axi.awready && !rig.br.axi.arready, "running");
    for _ in 0..40 {
        rig.tick(&MgrSig::default());
        if rig.br.axi.bvalid {
            break;
        }
    }
    assert!(rig.br.axi.bvalid && !rig.br.axi.awready && !rig.br.axi.arready && !rig.br.axi.wready);
    rig.tick(&MgrSig { bready: true, ..Default::default() });
    assert!(!rig.br.axi.bvalid && rig.br.axi.awready && rig.br.axi.arready && !rig.br.axi.wready);
}

#[test]
fn axi_ahb_reset_in_every_state_drops_everything() {
    // states: W collection, running, response pending, and a read queued behind a write
    let w = req(1, 0x2000, 3, 2, INCR, 0, 0);
    let rd = req(2, 0x2100, 1, 2, INCR, 0, 0);
    let wb = |last| WBeat { data: vec![1, 2, 3, 4], strb: 0xf, last, ..Default::default() };
    for stage in 0..4 {
        let mut rig = Rig::new(4, Vec::new());
        for a in 0x2000..0x2200u64 {
            rig.sub.mem.write_byte(a, a as u8);
        }
        match stage {
            0 => rig.tick(&MgrSig { awvalid: true, aw: w.clone(), ..Default::default() }),
            1 | 2 => {
                rig.tick(&MgrSig { awvalid: true, aw: w.clone(), ..Default::default() });
                for i in 0..4 {
                    rig.tick(&MgrSig { wvalid: true, w: wb(i == 3), ..Default::default() });
                }
                if stage == 2 {
                    for _ in 0..60 {
                        rig.tick(&MgrSig::default());
                        if rig.br.axi.bvalid {
                            break;
                        }
                    }
                    assert!(rig.br.axi.bvalid);
                }
            }
            _ => {
                // AW and AR in the same cycle: the read waits in the queue
                rig.tick(&MgrSig { awvalid: true, aw: w.clone(), arvalid: true, ar: rd.clone(), ..Default::default() });
            }
        }
        assert!(!rig.br.idle(), "stage {stage}");
        rig.outstanding = 0;
        rig.beats.clear();
        rig.tick_ex(false, &MgrSig::default());
        rig.tick_ex(false, &MgrSig::default());
        assert!(rig.br.idle(), "stage {stage}");
        assert_eq!(rig.br.axi, amba::SubSig::default(), "stage {stage}: outputs LOW in reset");
        // after the reset: a read proceeds normally and nothing of the discarded work is issued
        rig.beats.clear();
        let r = req(7, 0x2040, 1, 2, INCR, 0, 0);
        for _ in 0..3 {
            rig.tick(&MgrSig::default());
        }
        assert!(rig.beats.is_empty(), "stage {stage}: stale work after reset: {:?}", rig.beats);
        let got = rig.read(&r, 0);
        assert_eq!(got.iter().map(|b| (b.id, b.resp)).collect::<Vec<_>>(), vec![(7, 0), (7, 0)], "stage {stage}");
        assert_eq!(rig.beats.len(), 2, "stage {stage}: only the new read is issued: {:?}", rig.beats);
        assert_eq!(rig.beats[0].addr, 0x2040);
        for _ in 0..30 {
            rig.tick(&MgrSig::default());
        }
        assert!(rig.br.idle() && !rig.br.axi.bvalid && !rig.br.axi.rvalid, "stage {stage}");
    }
}
