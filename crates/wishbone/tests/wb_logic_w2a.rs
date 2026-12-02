// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Directed tests of the Wishbone -> AXI4 bridge (`wishbone::bridge::WbToAxi`) against the burst-merging rules of its documentation (B4 4.2.2 Tables 4-2 / 4-3,
//! AXI REQ-7: no INCR burst crosses 4 KB, FIXED <= 16 beats, WRAP window of 4 / 8 / 16 words): the AXI bursts issued for each Wishbone bus cycle, when each beat is
//! acknowledged, how a cycle that ends inside a burst is written out, the read prefetch and drain, errors, and a reset in every state.

use amba::sub::{ErrRange as AxiErr, SubCfg, Subordinate};
use amba::types::{Cfg as AxiCfg, MgrSig, Req, SLVERR, WBeat};
use wishbone::bridge::WbToAxi;
use wishbone::master::Beat;
use wishbone::*;

const INCR: u8 = 1;
const FIXED: u8 = 0;
const WRAP: u8 = 2;

#[derive(Clone, Debug, Default)]
struct Out {
    /// per beat that terminated: (cycle, ack, err, dat)
    ends: Vec<(usize, bool, bool, u64)>,
    aws: Vec<(usize, Req)>,
    ars: Vec<(usize, Req)>,
    ws: Vec<(usize, WBeat)>,
    bs: Vec<usize>,
}

struct Rig {
    br: WbToAxi,
    sub: Subordinate,
    cyc: usize,
    /// the AXI bursts the next bus cycle is expected to produce: the bridge is not idle from its first posted acknowledge until their last B
    jobs: usize,
    open_until: Option<usize>,
    /// carry on with the bus cycle after an ERR (the default aborts it)
    keep_going: bool,
}

fn beat(write: bool, adr: u64, dat: u64, cti: u8, bte: u8) -> Beat {
    Beat { write, adr, dat, sel: 0xf, cti, bte }
}

impl Rig {
    fn new(cfg: WbCfg, err: Vec<AxiErr>) -> Rig {
        let ac = AxiCfg::axi4(cfg.data_bytes);
        let mut sc = SubCfg::new(ac);
        sc.err = err;
        let mut r = Rig { br: WbToAxi::new(cfg), sub: Subordinate::new(sc), cyc: 0, jobs: 0, open_until: None, keep_going: false };
        for _ in 0..3 {
            r.clock(true, &WbM::default(), &mut Out::default());
        }
        r
    }

    fn clock(&mut self, rst: bool, m: &WbM, out: &mut Out) {
        let (a, b) = (self.br.axi.clone(), self.sub.sig.clone());
        if !rst {
            if a.awvalid && b.awready {
                out.aws.push((self.cyc, a.aw.clone()));
            }
            if a.arvalid && b.arready {
                out.ars.push((self.cyc, a.ar.clone()));
            }
            if a.wvalid && b.wready {
                out.ws.push((self.cyc, a.w.clone()));
            }
            if b.bvalid && a.bready {
                out.bs.push(self.cyc);
            }
        }
        self.br.clock(rst, m, &b);
        self.sub.clock(!rst, &a);
        self.cyc += 1;
        if !rst {
            // idle() is false while anything of the bridge is outstanding: an AXI channel or an acknowledge on the pins, a posted burst not yet written
            let (x, w) = (&self.br.axi, &self.br.wb);
            if x.awvalid || x.wvalid || x.arvalid || x.bready || x.rready || w.ack || w.err {
                assert!(!self.br.idle(), "idle() with traffic on the pins: {x:?} {w:?}");
            }
            if self.open_until.is_some_and(|t| out.bs.len() < t) {
                assert!(!self.br.idle(), "idle() with posted beats not yet written");
            }
        }
    }

    /// One Wishbone bus cycle (standard mode, STB held until the slave terminates the beat); CYC drops after `stop` beats (all when None) or at the first ERR.
    fn cycle(&mut self, beats: &[Beat], stop: Option<usize>) -> Out {
        let mut out = Out::default();
        let n = stop.unwrap_or(beats.len());
        let mut i = 0usize;
        let mk = |b: &Beat| WbM { cyc: true, stb: true, we: b.write, adr: b.adr, sel: b.sel, dat: b.dat, cti: b.cti, bte: b.bte, ..Default::default() };
        let mut m = if n > 0 { mk(&beats[0]) } else { WbM::default() };
        for _ in 0..3000 {
            let s = self.br.wb.clone();
            self.clock(false, &m, &mut out);
            if m.cyc && m.stb && s.term() {
                out.ends.push((self.cyc - 1, s.ack, s.err, s.dat));
                if s.ack && beats[i].write && matches!(beats[i].cti, CTI_INC | CTI_CONST) {
                    self.open_until = Some(self.jobs);
                }
                i += 1;
                m = if (s.err && !self.keep_going) || i >= n { WbM::default() } else { mk(&beats[i]) };
            } else if !m.cyc {
                // the idle cycles after the bus cycle: enough for the bridge to write out / drain
                break;
            }
        }
        for _ in 0..80 {
            self.clock(false, &WbM::default(), &mut out);
        }
        self.open_until = None;
        out
    }
}

fn req(addr: u64, len: u8, size: u8, burst: u8) -> Req {
    Req { id: 0, addr, len, size, burst, ..Default::default() }
}

fn word(db: usize, v: u64) -> Vec<u8> {
    v.to_le_bytes()[..db].to_vec()
}

fn aws(o: &Out) -> Vec<Req> {
    o.aws.iter().map(|x| x.1.clone()).collect()
}

fn seq_write(adr: u64, n: usize, bte: u8, cti_mid: u8) -> Vec<Beat> {
    let mut a = adr;
    (0..n)
        .map(|i| {
            let b = beat(true, a, 0x1000 + i as u64, if i + 1 == n { CTI_EOB } else { cti_mid }, bte);
            a = next_adr(a, bte);
            b
        })
        .collect()
}

#[test]
fn w2a_incrementing_burst_becomes_incr_bursts_cut_at_4kb_and_256_beats() {
    // 4-byte words: 6 beats from the word 2 before a 4 KB boundary, from the one before it, from the boundary itself
    for (start, want) in [(0x3feu64, vec![(0x0ff8u64, 1u8), (0x1000, 3)]), (0x3ff, vec![(0x0ffc, 0), (0x1000, 4)]), (0x400, vec![(0x1000, 5)]), (0x10, vec![(0x40, 5)])] {
        let mut r = Rig::new(WbCfg::new(4), Vec::new());
        r.jobs = want.len();
        let o = r.cycle(&seq_write(start, 6, 0, CTI_INC), None);
        let got: Vec<(u64, u8)> = aws(&o).iter().map(|q| (q.addr, q.len)).collect();
        assert_eq!(got, want, "start {start:#x}");
        assert!(aws(&o).iter().all(|q| q.burst == INCR && q.size == 2));
        // every beat reached the AXI subordinate memory
        for i in 0..6u64 {
            assert_eq!(r.sub.mem.read(((start + i) * 4) as u64, 4), word(4, 0x1000 + i), "beat {i} of {start:#x}");
        }
    }
    // 1-byte words: 300 beats in one page split at 256, and a start 256 words before the page end splits at the boundary
    for (start, want) in [(0x100u64, vec![(0x100u64, 255u8), (0x200, 43)]), (0xf00, vec![(0xf00, 255), (0x1000, 43)]), (0xfff, vec![(0xfff, 0), (0x1000, 255), (0x1100, 42)])] {
        let mut r = Rig::new(WbCfg { adr_bits: 16, ..WbCfg::new(1) }, Vec::new());
        r.jobs = want.len();
        let o = r.cycle(&seq_write(start, 300, 0, CTI_INC), None);
        let got: Vec<(u64, u8)> = aws(&o).iter().map(|q| (q.addr, q.len)).collect();
        assert_eq!(got, want, "start {start:#x}");
        for i in 0..300u64 {
            assert_eq!(r.sub.mem.read_byte(start + i), (0x1000 + i) as u8, "1-byte beat {i}");
        }
    }
}

#[test]
fn w2a_burst_acknowledges_posted_beats_then_the_last_after_the_response() {
    let mut r = Rig::new(WbCfg::new(4), Vec::new());
    r.jobs = 1;
    let o = r.cycle(&seq_write(0x20, 5, 0, CTI_INC), None);
    assert_eq!(o.ends.len(), 5);
    assert!(o.ends.iter().all(|e| e.1 && !e.2), "every beat ACKed");
    // the four leading beats are acknowledged as they are buffered: before the AW of the run and spaced two cycles (request, acknowledge)
    let aw_cyc = o.aws[0].0;
    assert!(o.ends[..4].iter().all(|e| e.0 < aw_cyc), "posted acks precede the AXI write: {:?} aw {aw_cyc}", o.ends);
    // the end-of-burst beat: acknowledged after the B
    assert!(o.ends[4].0 > o.bs[0], "last ack {} after B {}", o.ends[4].0, o.bs[0]);
    assert_eq!((r.br.transfers, r.br.merged), (1, 1));
    assert!(r.br.idle());
}

#[test]
fn w2a_constant_address_and_wrap_bursts() {
    // constant address: FIXED bursts of at most 16 beats
    for (n, want) in [(2usize, vec![2u8]), (16, vec![16]), (17, vec![16, 1]), (20, vec![16, 4]), (33, vec![16, 16, 1])] {
        let mut r = Rig::new(WbCfg::new(4), Vec::new());
        let beats: Vec<Beat> = (0..n).map(|i| beat(true, 0x30, 0x500 + i as u64, if i + 1 == n { CTI_EOB } else { CTI_CONST }, 0)).collect();
        r.jobs = want.len();
        let o = r.cycle(&beats, None);
        let got: Vec<(u8, u8)> = aws(&o).iter().map(|q| (q.len + 1, q.burst)).collect();
        assert_eq!(got, want.iter().map(|&l| (l, FIXED)).collect::<Vec<_>>(), "n {n}");
        assert!(aws(&o).iter().all(|q| q.addr == 0xc0));
        assert_eq!(r.sub.mem.read(0xc0, 4), word(4, 0x500 + n as u64 - 1), "the last FIXED beat wins");
    }
    // wrap windows of 4 / 8 / 16 words: whole windows are WRAP bursts, a short tail is INCR single beats
    for (bte, w) in [(1u8, 4usize), (2, 8), (3, 16)] {
        for (n, start) in [(w, 2u64), (2 * w, 2), (w + 1, 1), (w + 2, 1), (w + 3, 3), (2 * w + 1, 5), (w - 1, 1)] {
            if n < 2 {
                continue;
            }
            let mut r = Rig::new(WbCfg::new(4), Vec::new());
            let beats = seq_write(start, n, bte, CTI_INC);
            r.jobs = n / w + n % w;
            let o = r.cycle(&beats, None);
            let mut want = Vec::new();
            let mut i = 0;
            while i < n {
                if n - i >= w {
                    want.push((beats[i].adr * 4, w as u8 - 1, WRAP));
                    i += w;
                } else {
                    want.push((beats[i].adr * 4, 0, INCR));
                    i += 1;
                }
            }
            let got: Vec<(u64, u8, u8)> = aws(&o).iter().map(|q| (q.addr, q.len, q.burst)).collect();
            assert_eq!(got, want, "bte {bte} n {n} start {start}");
            for b in &beats {
                let _ = b;
            }
        }
    }
}

#[test]
fn w2a_non_sequential_beats_and_single_writes_are_single_transfers() {
    // a single classic write, a single end-of-burst write: INCR of one beat
    for cti in [CTI_CLASSIC, CTI_EOB] {
        let mut r = Rig::new(WbCfg::new(4), Vec::new());
        let o = r.cycle(&[beat(true, 0x77, 0xaabb_ccdd, cti, 0)], None);
        assert_eq!(aws(&o), vec![req(0x1dc, 0, 2, INCR)], "cti {cti}");
        assert_eq!(o.ends.len(), 1);
        assert!(o.ends[0].1 && o.ends[0].0 > o.bs[0], "a lone write is acknowledged after its response");
        assert_eq!((r.br.transfers, r.br.merged), (1, 0));
    }
    // two beats of an incrementing burst that do not increment, and a run whose middle breaks the sequence: every beat its own transfer
    for adrs in [vec![0x10u64, 0x20], vec![0x10, 0x11, 0x15, 0x16], vec![0x10, 0x10, 0x11]] {
        let n = adrs.len();
        let beats: Vec<Beat> = adrs.iter().enumerate().map(|(i, &a)| beat(true, a, 0x60 + i as u64, if i + 1 == n { CTI_EOB } else { CTI_INC }, 0)).collect();
        let mut r = Rig::new(WbCfg::new(4), Vec::new());
        let o = r.cycle(&beats, None);
        let got: Vec<(u64, u8, u8)> = aws(&o).iter().map(|q| (q.addr, q.len, q.burst)).collect();
        assert_eq!(got, adrs.iter().map(|&a| (a * 4, 0, INCR)).collect::<Vec<_>>(), "{adrs:?}");
    }
    // two beats of a constant-address burst that are not the same address
    let beats = [beat(true, 0x10, 1, CTI_CONST, 0), beat(true, 0x20, 2, CTI_EOB, 0)];
    let mut r = Rig::new(WbCfg::new(4), Vec::new());
    let o = r.cycle(&beats, None);
    assert_eq!(aws(&o).len(), 2);
    assert!(aws(&o).iter().all(|q| q.burst == INCR && q.len == 0));
}

#[test]
fn w2a_strobes_and_data_follow_the_beats() {
    let beats: Vec<Beat> = (0..4u64).map(|i| Beat { write: true, adr: 0x40 + i, dat: 0x1111_1111 * (i + 1), sel: [0xf, 0x3, 0xc, 0x5][i as usize], cti: if i == 3 { CTI_EOB } else { CTI_INC }, bte: 0 }).collect();
    let mut r = Rig::new(WbCfg::new(4), Vec::new());
    let o = r.cycle(&beats, None);
    assert_eq!(o.ws.len(), 4);
    for (i, (_, w)) in o.ws.iter().enumerate() {
        assert_eq!(w.data, word(4, 0x1111_1111 * (i as u64 + 1)));
        assert_eq!(w.strb, [0xfu128, 0x3, 0xc, 0x5][i]);
        assert_eq!(w.last, i == 3);
    }
}

#[test]
fn w2a_a_cycle_that_ends_inside_a_burst_is_written_out_unacknowledged_at_the_end() {
    for stop in [1usize, 2, 3] {
        let mut r = Rig::new(WbCfg::new(4), Vec::new());
        let beats = seq_write(0x50, 6, 0, CTI_INC);
        r.jobs = 1;
        let o = r.cycle(&beats, Some(stop));
        assert_eq!(o.ends.len(), stop);
        assert!(o.ends.iter().all(|e| e.1));
        assert_eq!(aws(&o).len(), 1, "stop {stop}");
        assert_eq!((aws(&o)[0].addr, aws(&o)[0].len, aws(&o)[0].burst), (0x140, stop as u8 - 1, INCR), "stop {stop}: the beats already acknowledged are written");
        assert_eq!(o.bs.len(), 1);
        assert_eq!(r.br.transfers, 0, "no final acknowledge: not counted");
        assert!(r.br.idle());
        for i in 0..stop as u64 {
            assert_eq!(r.sub.mem.read(0x140 + 4 * i, 4), word(4, 0x1000 + i));
        }
        assert_eq!(r.sub.mem.read(0x140 + 4 * stop as u64, 4), vec![0; 4], "a beat never presented is not written");
    }
}

#[test]
fn w2a_write_errors() {
    let e = |lo, hi, resp| AxiErr { lo, hi, resp, read: true, write: true, beat: None };
    for (resp, cfg_err) in [(SLVERR, true), (amba::types::DECERR, true), (SLVERR, false)] {
        // a lone write
        let mut r = Rig::new(WbCfg { err: cfg_err, ..WbCfg::new(4) }, vec![e(0x100, 0x110, resp)]);
        let o = r.cycle(&[beat(true, 0x41, 7, CTI_CLASSIC, 0)], None);
        assert_eq!(o.ends.len(), 1);
        assert_eq!((o.ends[0].1, o.ends[0].2), (!cfg_err, cfg_err), "resp {resp} err-pin {cfg_err}");
        // a burst where one of its AXI bursts fails: the error is reported on the end-of-burst beat (all beats before it were acknowledged)
        let mut r = Rig::new(WbCfg { err: cfg_err, ..WbCfg::new(4) }, vec![e(0x100, 0x110, resp)]);
        let o = r.cycle(&seq_write(0x3e, 4, 0, CTI_INC), None);
        assert_eq!(o.ends.len(), 4);
        assert!(o.ends[..3].iter().all(|x| x.1 && !x.2));
        assert_eq!((o.ends[3].1, o.ends[3].2), (!cfg_err, cfg_err));
        assert!(r.br.idle());
        // a burst that does not touch the window is clean
        let mut r = Rig::new(WbCfg { err: cfg_err, ..WbCfg::new(4) }, vec![e(0x100, 0x110, resp)]);
        let o = r.cycle(&seq_write(0x50, 4, 0, CTI_INC), None);
        assert!(o.ends.iter().all(|x| x.1 && !x.2));
    }
    // EXOKAY (1) is not an error
    let mut r = Rig::new(WbCfg::new(4), vec![e(0x100, 0x110, 1)]);
    let o = r.cycle(&[beat(true, 0x41, 7, CTI_CLASSIC, 0)], None);
    assert_eq!((o.ends[0].1, o.ends[0].2), (true, false));
    // the response of an earlier failing burst does not leak into the next cycle
    let mut r = Rig::new(WbCfg::new(4), vec![e(0x100, 0x110, SLVERR)]);
    let o = r.cycle(&[beat(true, 0x41, 7, CTI_CLASSIC, 0)], None);
    assert!(o.ends[0].2);
    let o = r.cycle(&[beat(true, 0x60, 7, CTI_CLASSIC, 0)], None);
    assert_eq!((o.ends[0].1, o.ends[0].2), (true, false));
}

fn fill(r: &mut Rig, lo: u64, n: u64) {
    for a in lo..lo + n {
        r.sub.mem.write_byte(a, (a as u8).wrapping_mul(13) ^ 0x6b);
    }
}

fn word_at(addr: u64, db: usize) -> u64 {
    (0..db).fold(0u64, |v, i| v | u64::from(((addr + i as u64) as u8).wrapping_mul(13) ^ 0x6b) << (8 * i))
}

fn rd(adr: u64, cti: u8, bte: u8) -> Beat {
    beat(false, adr, 0, cti, bte)
}

#[test]
fn w2a_read_prefetch_serves_a_burst_and_drains_the_rest() {
    // an incrementing burst of 4 words at 0x10: one AXI read of 16 words (to the end of the 4 KB page is more); the beats are served in order
    let mut r = Rig::new(WbCfg::new(4), Vec::new());
    fill(&mut r, 0, 0x2000);
    let beats = [rd(0x10, CTI_INC, 0), rd(0x11, CTI_INC, 0), rd(0x12, CTI_INC, 0), rd(0x13, CTI_EOB, 0)];
    let o = r.cycle(&beats, None);
    assert_eq!(o.ars.iter().map(|x| x.1.clone()).collect::<Vec<_>>(), vec![req(0x40, 15, 2, INCR)]);
    assert_eq!(o.ends.iter().map(|e| (e.1, e.2, e.3)).collect::<Vec<_>>(), (0..4).map(|i| (true, false, word_at(0x40 + 4 * i, 4))).collect::<Vec<_>>());
    assert!(r.br.idle(), "the unused prefetched beats were drained");
    assert_eq!((r.br.transfers, r.br.merged), (4, 1));
    // next to the end of a page the prefetch stops there: 4 words left
    for (adr, want_len) in [(0x3fcu64, 3u8), (0x3fd, 2), (0x3fe, 1), (0x3ff, 0), (0x3f0, 15), (0x3e0, 15), (0x3ec, 15), (0x3ee, 15), (0x3f1, 14), (0x7fc, 3), (0x7ff, 0), (0xbfd, 2)] {
        let mut r = Rig::new(WbCfg::new(4), Vec::new());
        fill(&mut r, 0, 0x2000);
        let o = r.cycle(&[rd(adr, CTI_INC, 0), rd(adr + 1, CTI_EOB, 0)][..if want_len == 0 { 1 } else { 2 }], None);
        assert_eq!(o.ars[0].1, req(adr * 4, want_len, 2, INCR), "adr {adr:#x}");
        assert_eq!(r.br.merged, u64::from(want_len > 0), "a prefetch of more than one beat is counted, one of a single beat is not (adr {adr:#x})");
    }
    // one-byte words: the page is 4096 words
    for (adr, want_len) in [(0xffeu64, 1u8), (0xfffu64, 0), (0xff0, 15), (0xfe0, 15), (0x1ffe, 1), (0x1fff, 0)] {
        let mut r = Rig::new(WbCfg { adr_bits: 16, ..WbCfg::new(1) }, Vec::new());
        let o = r.cycle(&[rd(adr, CTI_INC, 0), rd(adr + 1, CTI_EOB, 0)][..if want_len == 0 { 1 } else { 2 }], None);
        assert_eq!(o.ars[0].1, req(adr, want_len, 0, INCR), "1-byte adr {adr:#x}");
    }
    // a wrap burst of 4 / 8 / 16 words: one WRAP read of that many beats
    for (bte, n) in [(1u8, 4u8), (2, 8), (3, 16)] {
        let mut r = Rig::new(WbCfg::new(4), Vec::new());
        fill(&mut r, 0, 0x400);
        let mut a = 0x12u64;
        let beats: Vec<Beat> = (0..n)
            .map(|i| {
                let b = rd(a, if i + 1 == n { CTI_EOB } else { CTI_INC }, bte);
                a = next_adr(a, bte);
                b
            })
            .collect();
        let o = r.cycle(&beats, None);
        assert_eq!(o.ars.iter().map(|x| x.1.clone()).collect::<Vec<_>>(), vec![req(0x48, n - 1, 2, WRAP)], "bte {bte}");
        for (i, b) in beats.iter().enumerate() {
            assert_eq!(o.ends[i].3, word_at(b.adr * 4, 4), "bte {bte} beat {i}");
        }
        assert!(r.br.idle());
    }
    // constant-address and classic reads: single transfers, one AXI read each
    for cti in [CTI_CLASSIC, CTI_CONST] {
        let mut r = Rig::new(WbCfg::new(4), Vec::new());
        fill(&mut r, 0, 0x400);
        let beats = [rd(0x20, cti, 0), rd(0x20, CTI_EOB, 0)];
        let o = r.cycle(&beats, None);
        assert_eq!(o.ars.len(), 2, "cti {cti}");
        assert!(o.ars.iter().all(|a| a.1 == req(0x80, 0, 2, INCR)));
        assert_eq!((r.br.transfers, r.br.merged), (2, 0));
    }
    // a read whose address does not follow the prefetched sequence restarts it
    let mut r = Rig::new(WbCfg::new(4), Vec::new());
    fill(&mut r, 0, 0x400);
    let beats = [rd(0x20, CTI_INC, 0), rd(0x21, CTI_INC, 0), rd(0x30, CTI_INC, 0), rd(0x31, CTI_EOB, 0)];
    let o = r.cycle(&beats, None);
    assert_eq!(o.ars.iter().map(|x| x.1.addr).collect::<Vec<_>>(), vec![0x80, 0xc0]);
    for (i, b) in beats.iter().enumerate() {
        assert_eq!(o.ends[i].3, word_at(b.adr * 4, 4), "restart beat {i}");
    }
}

#[test]
fn w2a_read_prefetch_does_not_outlive_the_bus_cycle_or_a_write() {
    // a bus cycle that ends without an end-of-burst beat: the prefetch is dropped, the next cycle at the following address fetches again
    let mut r = Rig::new(WbCfg::new(4), Vec::new());
    fill(&mut r, 0, 0x400);
    let o = r.cycle(&[rd(0x20, CTI_INC, 0), rd(0x21, CTI_INC, 0), rd(0x22, CTI_INC, 0), rd(0x23, CTI_EOB, 0)], Some(2));
    assert_eq!(o.ends.len(), 2);
    let o = r.cycle(&[rd(0x22, CTI_INC, 0), rd(0x23, CTI_EOB, 0)], None);
    assert_eq!(o.ars.len(), 1, "a new bus cycle starts a new prefetch");
    assert_eq!(o.ars[0].1.addr, 0x88);
    assert_eq!((o.ends[0].3, o.ends[1].3), (word_at(0x88, 4), word_at(0x8c, 4)));
    // a write inside the bus cycle ends the prefetch: the read after it sees the new data
    let mut r = Rig::new(WbCfg::new(4), Vec::new());
    fill(&mut r, 0, 0x400);
    let o = r.cycle(&[rd(0x20, CTI_INC, 0), beat(true, 0x21, 0xabcd_0123, CTI_CLASSIC, 0), rd(0x21, CTI_CLASSIC, 0)], None);
    assert_eq!(o.ends.len(), 3);
    assert_eq!(o.ends[0].3, word_at(0x80, 4));
    assert_eq!(o.ends[2].3, 0xabcd_0123, "the read after the write is not served from the prefetch");
    assert_eq!(o.ars.len(), 2);
    // two bursts in one bus cycle: the end-of-burst beat ends the prefetch, the second burst fetches again; so does a classic beat in the middle of a burst
    let mut r = Rig::new(WbCfg::new(4), Vec::new());
    fill(&mut r, 0, 0x400);
    let o = r.cycle(&[rd(0x20, CTI_INC, 0), rd(0x21, CTI_EOB, 0), rd(0x22, CTI_INC, 0), rd(0x23, CTI_EOB, 0)], None);
    assert_eq!(o.ars.iter().map(|x| x.1.addr).collect::<Vec<_>>(), vec![0x80, 0x88]);
    assert_eq!(o.ends.iter().map(|e| e.3).collect::<Vec<_>>(), (0..4).map(|i| word_at(0x80 + 4 * i, 4)).collect::<Vec<_>>());
    let mut r = Rig::new(WbCfg::new(4), Vec::new());
    fill(&mut r, 0, 0x400);
    let o = r.cycle(&[rd(0x20, CTI_INC, 0), rd(0x21, CTI_CLASSIC, 0), rd(0x22, CTI_CLASSIC, 0)], None);
    assert_eq!(o.ars.iter().map(|x| x.1.addr).collect::<Vec<_>>(), vec![0x80, 0x88], "a classic beat ends the prefetch");
    // a failing prefetch beat that the master does not abort on: the prefetch is over, the next read fetches again
    let mut r = Rig::new(WbCfg::new(4), vec![AxiErr { lo: 0x84, hi: 0x88, resp: SLVERR, read: true, write: true, beat: Some(1) }]);
    fill(&mut r, 0, 0x400);
    r.keep_going = true;
    let o = r.cycle(&[rd(0x20, CTI_INC, 0), rd(0x21, CTI_INC, 0), rd(0x22, CTI_INC, 0)], None);
    assert_eq!(o.ends.iter().map(|e| (e.1, e.2)).collect::<Vec<_>>(), vec![(true, false), (false, true), (true, false)]);
    assert_eq!(o.ars.iter().map(|x| x.1.addr).collect::<Vec<_>>(), vec![0x80, 0x88]);
    // a burst longer than one prefetch (16 beats) is carried on by a second one
    let mut r = Rig::new(WbCfg::new(4), Vec::new());
    fill(&mut r, 0, 0x400);
    let beats: Vec<Beat> = (0..20u64).map(|i| rd(0x20 + i, if i == 19 { CTI_EOB } else { CTI_INC }, 0)).collect();
    let o = r.cycle(&beats, None);
    assert_eq!(o.ars.iter().map(|x| (x.1.addr, x.1.len)).collect::<Vec<_>>(), vec![(0x80, 15), (0xc0, 15)]);
    for (i, e) in o.ends.iter().enumerate() {
        assert_eq!((e.1, e.2, e.3), (true, false, word_at(0x80 + 4 * i as u64, 4)), "beat {i}");
    }
    assert!(r.br.idle());
}

#[test]
fn w2a_a_freshly_built_bridge_works_without_a_reset() {
    let mut cfg = WbCfg::new(4);
    cfg.cti = true;
    let br = WbToAxi::new(cfg.clone());
    assert!(br.idle());
    assert_eq!((br.transfers, br.merged), (0, 0));
    // no reset clock at all: a prefetched read and a merged write straight away
    let ac = AxiCfg::axi4(4);
    let mut r = Rig { br, sub: Subordinate::new(SubCfg::new(ac)), cyc: 0, jobs: 0, open_until: None, keep_going: false };
    fill(&mut r, 0, 0x400);
    let o = r.cycle(&[rd(0x20, CTI_INC, 0), rd(0x21, CTI_EOB, 0)], None);
    assert_eq!(o.ends.iter().map(|e| e.3).collect::<Vec<_>>(), vec![word_at(0x80, 4), word_at(0x84, 4)]);
    let o = r.cycle(&seq_write(0x60, 4, 0, CTI_INC), None);
    assert_eq!(o.ends.len(), 4);
    assert_eq!(aws(&o).len(), 1);
    assert!(r.br.idle());
}

#[test]
fn w2a_read_errors_are_reported_only_on_the_beats_that_are_used() {
    let e = |lo, hi, beat| AxiErr { lo, hi, resp: SLVERR, read: true, write: true, beat };
    // beat 2 of the prefetch fails: the master sees ERR on its third beat and the cycle ends; the read prefetch is dropped
    let mut r = Rig::new(WbCfg::new(4), vec![e(0x80, 0x90, Some(2))]);
    fill(&mut r, 0, 0x400);
    let beats: Vec<Beat> = (0..4).map(|i| rd(0x20 + i, if i == 3 { CTI_EOB } else { CTI_INC }, 0)).collect();
    let o = r.cycle(&beats, None);
    assert_eq!(o.ends.len(), 3);
    assert_eq!((o.ends[0].1, o.ends[0].2, o.ends[1].1, o.ends[1].2), (true, false, true, false));
    assert_eq!((o.ends[2].1, o.ends[2].2, o.ends[2].3), (false, true, 0), "ERR carries no data");
    assert!(r.br.idle());
    // the erroring beat is beyond the beats used (beat 8 of 16, the master reads 4): not reported
    let mut r = Rig::new(WbCfg::new(4), vec![e(0x80 + 8 * 4, 0x80 + 9 * 4, None)]);
    fill(&mut r, 0, 0x400);
    let beats: Vec<Beat> = (0..4).map(|i| rd(0x20 + i, if i == 3 { CTI_EOB } else { CTI_INC }, 0)).collect();
    let o = r.cycle(&beats, None);
    assert!(o.ends.iter().all(|x| x.1 && !x.2));
    // the interface without ERR: the failing read is acknowledged with zero data
    let mut r = Rig::new(WbCfg { err: false, ..WbCfg::new(4) }, vec![e(0x80, 0x90, None)]);
    fill(&mut r, 0, 0x400);
    let o = r.cycle(&[rd(0x20, CTI_CLASSIC, 0)], None);
    assert_eq!((o.ends[0].1, o.ends[0].2, o.ends[0].3), (true, false, 0));
}

#[test]
fn w2a_a_write_after_a_prefetch_waits_for_the_drain_and_a_read_after_a_write_waits_for_the_write() {
    let mut r = Rig::new(WbCfg::new(4), Vec::new());
    fill(&mut r, 0, 0x400);
    // read 2 words of an incrementing burst (prefetching 16), end the cycle, then write and read back
    let o1 = r.cycle(&[rd(0x20, CTI_INC, 0), rd(0x21, CTI_EOB, 0)], None);
    assert_eq!(o1.ends.len(), 2);
    let o2 = r.cycle(&[beat(true, 0x21, 0x1234_5678, CTI_CLASSIC, 0)], None);
    assert!(o2.ends[0].1);
    assert_eq!(r.sub.mem.read(0x84, 4), word(4, 0x1234_5678));
    let o3 = r.cycle(&[rd(0x21, CTI_CLASSIC, 0)], None);
    assert_eq!(o3.ends[0].3, 0x1234_5678);
}

#[test]
fn w2a_new_state_and_reset_in_every_state() {
    let r = Rig::new(WbCfg::new(4), Vec::new());
    assert!(r.br.idle());
    assert_eq!((r.br.transfers, r.br.merged), (0, 0));
    assert_eq!((r.br.wb.clone(), r.br.axi.clone()), (WbS::default(), MgrSig::default()));
    // reset while: a posted burst is buffered, AXI writes are in flight, a prefetch is in flight
    for stage in 0..4 {
        let mut r = Rig::new(WbCfg::new(4), Vec::new());
        fill(&mut r, 0, 0x400);
        let mut out = Out::default();
        let beats = seq_write(0x30, 8, 0, CTI_INC);
        let drive = |r: &mut Rig, out: &mut Out, m: &WbM, n: usize| {
            for _ in 0..n {
                r.clock(false, m, out);
            }
        };
        let mk = |b: &Beat| WbM { cyc: true, stb: true, we: b.write, adr: b.adr, sel: b.sel, dat: b.dat, cti: b.cti, bte: b.bte, ..Default::default() };
        match stage {
            0 => drive(&mut r, &mut out, &mk(&beats[0]), 2),
            1 => {
                for b in &beats[..3] {
                    drive(&mut r, &mut out, &mk(b), 2);
                }
            }
            2 => drive(&mut r, &mut out, &mk(&rd(0x20, CTI_INC, 0)), 1),
            _ => {
                drive(&mut r, &mut out, &mk(&rd(0x20, CTI_INC, 0)), 2);
                for _ in 0..12 {
                    r.clock(false, &WbM::default(), &mut out);
                }
            }
        }
        // a write already issued to AXI may still complete there; what matters is the bridge afterwards
        r.clock(true, &WbM::default(), &mut out);
        assert!(r.br.idle(), "stage {stage}");
        assert_eq!((r.br.wb.clone(), r.br.axi.clone()), (WbS::default(), MgrSig::default()), "stage {stage}");
        // drain the AXI side (a transaction in flight completes in the subordinate), then check a clean new read works with no stale beats
        for _ in 0..60 {
            r.clock(false, &WbM::default(), &mut out);
        }
        let aw0 = out.aws.len();
        let o = r.cycle(&[rd(0x40, CTI_CLASSIC, 0)], None);
        assert_eq!(o.ends.len(), 1, "stage {stage}");
        assert_eq!(o.ends[0].3, word_at(0x100, 4), "stage {stage}: the data of the new read");
        assert_eq!(o.ars.len(), 1);
        assert_eq!(out.aws.len(), aw0, "stage {stage}: no write issued after the reset");
    }
}
