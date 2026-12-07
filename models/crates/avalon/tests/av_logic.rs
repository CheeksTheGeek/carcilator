// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Directed tests of the Avalon-MM <-> AXI4 bridges (`avalon::bridge`) against hand-derived expectations of their documented rules: INCR bursts cut at 4 KB
//! (AXI REQ-7), the Avalon burst plan of each AXI burst kind (split at the longest burst, FIXED as singles, WRAP as one line-wrapped burst or cut at the wrap
//! point, adjacent byteenable runs, line-aligned power-of-two cuts), the response mapping, `waitrequest`, back-pressure on B / R, and a reset in every state.

use amba::sub::{ErrRange as AxiErr, SubCfg, Subordinate};
use amba::types::{Cfg as AxiCfg, DECERR, MgrSig, RBeat, Req, SLVERR, WBeat};
use avalon::bridge::{AvmToAxi, AxiToAvm};
use avalon::mm::agent::{Agent, AgentCfg};
use avalon::mm::host::ErrWin;
use avalon::mm::*;

const FIXED: u8 = 0;
const INCR: u8 = 1;
const WRAP: u8 = 2;

fn cfg(nb: usize, burst_bits: u32) -> AvmCfg {
    let mut c = AvmCfg::new(nb);
    c.burst_bits = burst_bits;
    c.wrv = true;
    c.response = true;
    c.beginburst = true;
    c.max_pending_reads = 4;
    c.max_pending_writes = 4;
    c
}

// ---------------------------------------------------------------------------------------------------------------------------------
// Avalon Host -> AXI

#[derive(Default)]
struct Ev {
    aws: Vec<(usize, Req)>,
    ars: Vec<(usize, Req)>,
    ws: Vec<(usize, WBeat)>,
    bs: Vec<usize>,
    rs: Vec<(usize, RBeat)>,
    /// Avalon responses seen: (cycle, is read data, response, data)
    resp: Vec<(usize, bool, u8, Vec<u8>)>,
    wait: Vec<bool>,
}

struct RigA {
    br: AvmToAxi,
    sub: Subordinate,
    cyc: usize,
    ev: Ev,
    /// the beats of a write burst are being collected
    collecting: bool,
}

impl RigA {
    fn new(c: AvmCfg, err: Vec<AxiErr>) -> RigA {
        let ac = AxiCfg::axi4(c.data_bytes);
        let mut sc = SubCfg::new(ac);
        sc.err = err;
        let mut r = RigA { br: AvmToAxi::new(c), sub: Subordinate::new(sc), cyc: 0, ev: Ev::default(), collecting: false };
        for _ in 0..3 {
            r.clock(false, &AvM::default());
        }
        r.clock(true, &AvM::default());
        r
    }

    fn clock(&mut self, rn: bool, m: &AvM) {
        let (a, b) = (self.br.axi.clone(), self.sub.sig.clone());
        if rn {
            if a.awvalid && b.awready {
                self.ev.aws.push((self.cyc, a.aw.clone()));
            }
            if a.arvalid && b.arready {
                self.ev.ars.push((self.cyc, a.ar.clone()));
            }
            if a.wvalid && b.wready {
                self.ev.ws.push((self.cyc, a.w.clone()));
            }
            if b.bvalid && a.bready {
                self.ev.bs.push(self.cyc);
            }
            if b.rvalid && a.rready {
                self.ev.rs.push((self.cyc, b.r.clone()));
            }
            self.ev.wait.push(self.br.avs.waitrequest);
        }
        self.br.clock(rn, m, &b);
        self.sub.clock(rn, &a);
        self.cyc += 1;
        if rn {
            // idle() is false while anything of the transaction is outstanding: an AXI channel active, waitrequest HIGH, a burst half collected
            let x = &self.br.axi;
            if x.awvalid || x.wvalid || x.arvalid || x.bready || x.rready || self.br.avs.waitrequest || self.collecting {
                assert!(!self.br.idle(), "idle() with a transaction outstanding");
            }
        }
        if rn {
            // the response on the pins in the coming cycle, whose index in `wait` is the number of cycles sampled so far
            let (s, k) = (&self.br.avs, self.ev.wait.len());
            if s.readdatavalid {
                self.ev.resp.push((k, true, s.response, s.readdata.clone()));
            }
            if s.writeresponsevalid {
                self.ev.resp.push((k, false, s.response, Vec::new()));
            }
        }
    }

    fn write(&mut self, addr: u64, beats: &[(Vec<u8>, u128)], burstcount: u32) {
        let n = beats.len();
        let mut i = 0;
        for _ in 0..4000 {
            let m = if i < n { AvM { write: true, address: addr, writedata: beats[i].0.clone(), byteenable: beats[i].1, burstcount, ..Default::default() } } else { AvM::default() };
            let accepted = i < n && !self.br.avs.waitrequest;
            self.clock(true, &m);
            if accepted {
                i += 1;
            }
            self.collecting = i > 0 && i < n;
            if i == n && self.br.idle() && !self.br.avs.waitrequest {
                break;
            }
        }
        for _ in 0..10 {
            self.clock(true, &AvM::default());
        }
    }

    fn read(&mut self, addr: u64, burstcount: u32) -> Vec<(u8, Vec<u8>)> {
        let first = self.ev.resp.len();
        let mut accepted = false;
        for _ in 0..4000 {
            let m = if accepted { AvM::default() } else { AvM { read: true, address: addr, burstcount, byteenable: u128::MAX, ..Default::default() } };
            let acc = !accepted && !self.br.avs.waitrequest;
            self.clock(true, &m);
            accepted |= acc;
            if accepted && self.br.idle() && !self.br.avs.waitrequest {
                break;
            }
        }
        for _ in 0..10 {
            self.clock(true, &AvM::default());
        }
        self.ev.resp[first..].iter().filter(|r| r.1).map(|r| (r.2, r.3.clone())).collect()
    }
}

fn beat_bytes(nb: usize, k: u64) -> Vec<u8> {
    (0..nb).map(|i| (k as u8).wrapping_mul(17).wrapping_add(i as u8)).collect()
}

fn full(nb: usize) -> u128 {
    (1u128 << nb) - 1
}

#[test]
fn avm_write_burst_becomes_an_axi_incr_burst_with_byteenables_as_strobes() {
    for (nb, wrv) in [(4usize, true), (8, true), (4, false)] {
        let mut r = RigA::new(AvmCfg { wrv, ..cfg(nb, 5) }, Vec::new());
        let beats: Vec<(Vec<u8>, u128)> = (0..4).map(|i| (beat_bytes(nb, i), [full(nb), 0x3, 0x1 << (nb - 1), full(nb) & !1][i as usize])).collect();
        r.write(0x10, &beats, 4);
        assert_eq!(r.ev.aws.iter().map(|a| a.1.clone()).collect::<Vec<_>>(), vec![Req { addr: 0x10 * nb as u64, len: 3, size: nb.trailing_zeros() as u8, burst: INCR, ..Default::default() }]);
        assert_eq!(r.ev.ws.iter().map(|w| (w.1.data.clone(), w.1.strb, w.1.last)).collect::<Vec<_>>(), beats.iter().enumerate().map(|(i, b)| (b.0.clone(), b.1, i == 3)).collect::<Vec<_>>());
        assert_eq!(r.ev.bs.len(), 1);
        // the response: exactly one writeresponsevalid with OKAY when the interface has it
        let wr: Vec<_> = r.ev.resp.iter().filter(|x| !x.1).collect();
        assert_eq!(wr.len(), usize::from(wrv), "nb {nb} wrv {wrv}");
        if wrv {
            assert_eq!(wr[0].2, RESP_OKAY);
        }
        assert_eq!((r.br.transfers, r.br.splits), (1, 0));
        // the memory holds the strobed bytes only
        for (i, (d, be)) in beats.iter().enumerate() {
            for (l, byte) in d.iter().enumerate() {
                let a = (0x10 + i as u64) * nb as u64 + l as u64;
                assert_eq!(r.sub.mem.read_byte(a), if be >> l & 1 != 0 { *byte } else { 0 }, "nb {nb} beat {i} lane {l}");
            }
        }
    }
    // an interface without byteenable: every lane is written
    let mut r = RigA::new(AvmCfg { byteenable: false, ..cfg(4, 5) }, Vec::new());
    r.write(0x10, &[(vec![1, 2, 3, 4], 0), (vec![5, 6, 7, 8], 0)], 2);
    assert_eq!(r.ev.ws.iter().map(|w| w.1.strb).collect::<Vec<_>>(), vec![0xf, 0xf]);
}

#[test]
fn avm_bursts_are_split_at_4kb() {
    // (bytes per word, start word, beats) -> the AXI bursts (byte address, beats)
    type Case = (usize, u64, usize, Vec<(u64, usize)>);
    let cases: Vec<Case> = vec![
        (4, 0x3fe, 6, vec![(0xff8, 2), (0x1000, 4)]),
        (4, 0x3ff, 3, vec![(0xffc, 1), (0x1000, 2)]),
        (4, 0x400, 5, vec![(0x1000, 5)]),
        (4, 0x3fc, 4, vec![(0xff0, 4)]),
        (4, 0x3fb, 5, vec![(0xfec, 5)]),
        (1, 0xffe, 5, vec![(0xffe, 2), (0x1000, 3)]),
        (1, 0xfff, 2, vec![(0xfff, 1), (0x1000, 1)]),
        (1, 0xfff, 1, vec![(0xfff, 1)]),
        (8, 0x1ff, 3, vec![(0xff8, 1), (0x1000, 2)]),
        (8, 0x1fe, 3, vec![(0xff0, 2), (0x1000, 1)]),
        (8, 0x3ff, 2, vec![(0x1ff8, 1), (0x2000, 1)]),
    ];
    for (nb, start, n, want) in cases {
        // a write
        let mut r = RigA::new(cfg(nb, 6), Vec::new());
        let beats: Vec<(Vec<u8>, u128)> = (0..n as u64).map(|i| (beat_bytes(nb, i), full(nb))).collect();
        r.write(start, &beats, n as u32);
        assert_eq!(r.ev.aws.iter().map(|a| (a.1.addr, a.1.len as usize + 1)).collect::<Vec<_>>(), want, "write nb {nb} start {start:#x} n {n}");
        let split = u64::from(want.len() > 1);
        assert_eq!((r.br.splits, r.br.transfers), (split, 1));
        assert_eq!(r.ev.ws.len(), n);
        assert_eq!(r.ev.ws.iter().map(|w| w.1.last).collect::<Vec<_>>(), (0..n).map(|i| want.iter().scan(0, |a, w| { *a += w.1; Some(*a) }).any(|e| e == i + 1)).collect::<Vec<_>>(), "WLAST ends each AXI burst");
        for (i, (d, _)) in beats.iter().enumerate() {
            assert_eq!(r.sub.mem.read((start + i as u64) * nb as u64, nb), *d, "nb {nb} beat {i}");
        }
        // a read of the same shape: the AR commands, the R beats in order
        let mut r = RigA::new(cfg(nb, 6), Vec::new());
        for a in 0..0x3000u64 {
            r.sub.mem.write_byte(a, (a as u8).wrapping_mul(7) ^ 0x21);
        }
        let got = r.read(start, n as u32);
        assert_eq!(r.ev.ars.iter().map(|a| (a.1.addr, a.1.len as usize + 1)).collect::<Vec<_>>(), want, "read nb {nb} start {start:#x} n {n}");
        assert_eq!(got.len(), n);
        for (i, g) in got.iter().enumerate() {
            let exp: Vec<u8> = (0..nb as u64).map(|l| (((start + i as u64) * nb as u64 + l) as u8).wrapping_mul(7) ^ 0x21).collect();
            assert_eq!((g.0, g.1.clone()), (RESP_OKAY, exp), "nb {nb} read beat {i}");
        }
        assert_eq!((r.br.splits, r.br.transfers), (split, 1));
        // the next AXI burst is issued only after the last beat of the previous one
        if want.len() > 1 {
            let last_r_first = r.ev.rs.iter().position(|b| b.1.last).unwrap();
            assert!(r.ev.ars[1].0 > r.ev.rs[last_r_first].0, "the second AR waits for the end of the first burst");
        }
    }
}

#[test]
fn avm_burstcount_is_ignored_without_burst_support_and_clamped_to_one() {
    // burst_bits 0: a burstcount on the pins is not looked at, every command is one beat
    let mut r = RigA::new(cfg(4, 0), Vec::new());
    for a in 0..64u64 {
        r.sub.mem.write_byte(a, a as u8);
    }
    let got = r.read(0x2, 7);
    assert_eq!(got.len(), 1);
    assert_eq!(r.ev.ars[0].1.len, 0);
    // burst_bits > 0 with burstcount 0 (illegal): treated as 1
    let mut r = RigA::new(cfg(4, 3), Vec::new());
    let got = r.read(0x2, 0);
    assert_eq!(got.len(), 1);
    assert_eq!(r.ev.ars[0].1.len, 0);
    // a write with burstcount 1 and burst_bits 3
    let mut r = RigA::new(cfg(4, 3), Vec::new());
    r.write(0x2, &[(vec![1, 2, 3, 4], 0xf)], 1);
    assert_eq!(r.ev.aws[0].1.len, 0);
    // burst_bits 0 write with a burstcount on the pins: single beat
    let mut r = RigA::new(cfg(4, 0), Vec::new());
    r.write(0x2, &[(vec![1, 2, 3, 4], 0xf)], 5);
    assert_eq!((r.ev.aws[0].1.len, r.ev.ws.len()), (0, 1));
}

#[test]
fn avm_responses_map_axi_errors_and_zero_nothing_else() {
    let e = |lo, hi, resp, beat| AxiErr { lo, hi, resp, read: true, write: true, beat };
    // read: the beat with the error carries SLVERR / DECERR as Avalon 2 / 3, the others OKAY; EXOKAY maps to OKAY
    let mut r = RigA::new(cfg(4, 5), vec![e(0x108, 0x10c, SLVERR, Some(2)), e(0x110, 0x114, DECERR, Some(4)), e(0x118, 0x11c, 1, Some(6))]);
    for a in 0..0x200u64 {
        r.sub.mem.write_byte(a, 0x5a);
    }
    let got = r.read(0x40, 8);
    assert_eq!(got.iter().map(|g| g.0).collect::<Vec<_>>(), vec![0, 0, 2, 0, 3, 0, 0, 0]);
    // write: the worst response of the AXI bursts: SLVERR (2) < DECERR (3)
    for (e1, e2, want) in [(SLVERR, SLVERR, RESP_SLVERR), (SLVERR, DECERR, RESP_DECODEERROR), (DECERR, SLVERR, RESP_DECODEERROR), (1, 1, RESP_OKAY), (0, SLVERR, RESP_SLVERR), (SLVERR, 0, RESP_SLVERR), (0, 0, RESP_OKAY), (1, SLVERR, RESP_SLVERR)] {
        let mut errs = Vec::new();
        if e1 != 0 {
            errs.push(AxiErr { lo: 0xff0, hi: 0x1000, resp: e1, read: true, write: true, beat: None });
        }
        if e2 != 0 {
            errs.push(AxiErr { lo: 0x1000, hi: 0x1010, resp: e2, read: true, write: true, beat: None });
        }
        let mut r = RigA::new(cfg(4, 5), errs);
        let beats: Vec<(Vec<u8>, u128)> = (0..4).map(|i| (beat_bytes(4, i), 0xf)).collect();
        r.write(0x3fe, &beats, 4);
        let wr: Vec<_> = r.ev.resp.iter().filter(|x| !x.1).collect();
        assert_eq!(wr.len(), 1);
        assert_eq!(wr[0].2, want, "{e1} {e2}");
    }
    // a failing read zeroes nothing here: the bridge passes the AXI data and the Avalon response
    let mut r = RigA::new(cfg(4, 5), vec![e(0x100, 0x110, SLVERR, None)]);
    let got = r.read(0x40, 2);
    assert_eq!(got.iter().map(|g| g.0).collect::<Vec<_>>(), vec![2, 2]);
}

#[test]
fn avm_waitrequest_covers_the_whole_transaction_and_the_response_delivery() {
    let mut r = RigA::new(cfg(4, 5), Vec::new());
    for a in 0..0x100u64 {
        r.sub.mem.write_byte(a, a as u8);
    }
    r.ev.wait.clear();
    r.ev.resp.clear();
    r.read(0x4, 6);
    // from the cycle after the command until just before the cycle that shows the last read beat waitrequest is HIGH; it is LOW before the command and in the cycle of the last beat
    let first_wait = r.ev.wait.iter().position(|&w| w).expect("waitrequest was never HIGH");
    let reads: Vec<usize> = r.ev.resp.iter().filter(|x| x.1).map(|x| x.0).collect();
    assert_eq!(reads.len(), 6);
    let last = *reads.last().unwrap();
    assert!(reads[0] < last);
    assert!(first_wait > 0 && !r.ev.wait[first_wait - 1], "LOW before the command");
    for t in first_wait..last {
        assert!(r.ev.wait[t], "waitrequest HIGH in cycle {t}");
    }
    assert!(!r.ev.wait[last], "LOW in the cycle of the last beat");
    // while collecting a write burst waitrequest is LOW (the beats are taken), and HIGH once the burst is complete until the response
    let mut r = RigA::new(cfg(4, 5), Vec::new());
    let beats: Vec<(Vec<u8>, u128)> = (0..4).map(|i| (beat_bytes(4, i), 0xf)).collect();
    let mut seen_low_during_collect = 0;
    let mut i = 0;
    for _ in 0..200 {
        let m = if i < 4 { AvM { write: true, address: 0x10, writedata: beats[i].0.clone(), byteenable: 0xf, burstcount: 4, ..Default::default() } } else { AvM::default() };
        let acc = i < 4 && !r.br.avs.waitrequest;
        r.clock(true, &m);
        if acc {
            i += 1;
            if i < 4 {
                assert!(!r.br.avs.waitrequest, "collecting: the next beat is accepted");
                seen_low_during_collect += 1;
            } else {
                assert!(r.br.avs.waitrequest, "the burst is complete: HIGH until the response");
            }
        }
    }
    assert_eq!(seen_low_during_collect, 3);
}

#[test]
fn avm_reset_in_every_state() {
    for stage in 0..4 {
        let mut r = RigA::new(cfg(4, 5), Vec::new());
        for a in 0..0x100u64 {
            r.sub.mem.write_byte(a, a as u8);
        }
        let w = |i: usize| AvM { write: true, address: 0x10, writedata: beat_bytes(4, i as u64), byteenable: 0xf, burstcount: 4, ..Default::default() };
        match stage {
            0 => {
                r.clock(true, &w(0));
                r.clock(true, &w(1));
            }
            1 => {
                for i in 0..4 {
                    r.clock(true, &w(i));
                }
                r.clock(true, &AvM::default());
            }
            2 => {
                r.clock(true, &AvM { read: true, address: 0x4, burstcount: 8, ..Default::default() });
                for _ in 0..6 {
                    r.clock(true, &AvM::default());
                }
            }
            _ => {
                r.clock(true, &AvM { read: true, address: 0x4, burstcount: 8, ..Default::default() });
                for _ in 0..40 {
                    r.clock(true, &AvM::default());
                    if r.br.avs.readdatavalid {
                        break;
                    }
                }
            }
        }
        assert!(!r.br.idle() || stage == 3, "stage {stage}");
        r.clock(false, &AvM::default());
        assert!(r.br.idle(), "stage {stage}");
        assert_eq!(r.br.axi, MgrSig::default(), "stage {stage}");
        assert!(r.br.avs.waitrequest && !r.br.avs.readdatavalid && !r.br.avs.writeresponsevalid, "reset: waitrequest HIGH, no response");
        let seen = r.ev.resp.len();
        // after the reset: nothing stale is delivered, and a fresh read works
        for _ in 0..40 {
            r.clock(true, &AvM::default());
        }
        assert!(r.ev.resp[seen..].is_empty(), "stage {stage}: a stale response appeared: {:?}", &r.ev.resp[seen..]);
        let got = r.read(0x2, 2);
        assert_eq!(got.len(), 2, "stage {stage}");
        assert_eq!(got[0].1, vec![8, 9, 10, 11]);
    }
}

#[test]
fn avm_write_ordering_back_to_back_collects_afresh() {
    // two writes in a row: the second one's beats are its own (the bridge clears its beat buffer at the start of every write)
    let mut r = RigA::new(cfg(4, 5), Vec::new());
    r.write(0x10, &[(vec![1, 1, 1, 1], 0xf), (vec![2, 2, 2, 2], 0xf), (vec![3, 3, 3, 3], 0xf)], 3);
    r.write(0x20, &[(vec![9, 9, 9, 9], 0xf), (vec![8, 8, 8, 8], 0xf)], 2);
    assert_eq!(r.ev.aws.iter().map(|a| (a.1.addr, a.1.len)).collect::<Vec<_>>(), vec![(0x40, 2), (0x80, 1)]);
    assert_eq!(r.ev.ws.iter().map(|w| w.1.data[0]).collect::<Vec<_>>(), vec![1, 2, 3, 9, 8]);
}

// ---------------------------------------------------------------------------------------------------------------------------------
// AXI -> Avalon

#[derive(Clone, Debug, PartialEq, Eq)]
struct AvBurst {
    write: bool,
    addr: u64,
    n: u32,
    /// per beat: (data, byteenable)
    beats: Vec<(Vec<u8>, u128)>,
}

struct RigB {
    br: AxiToAvm,
    ag: Agent,
    cyc: usize,
    cmds: Vec<AvBurst>,
    left: u32,
    /// AXI transactions accepted and not yet answered
    outstanding: i32,
}

impl RigB {
    fn new(c: AvmCfg, err: Vec<ErrWin>) -> RigB {
        let mut ac = AgentCfg::new(c.clone());
        ac.wait_pct = 0;
        ac.lat = (0, 0);
        ac.gap_pct = 0;
        ac.err = err;
        let mut r = RigB { br: AxiToAvm::new(c, 5), ag: Agent::new(ac), cyc: 0, cmds: Vec::new(), left: 0, outstanding: 0 };
        for _ in 0..3 {
            r.clock(false, &MgrSig::default());
        }
        r.clock(true, &MgrSig::default());
        r
    }

    fn clock(&mut self, rn: bool, m: &MgrSig) {
        let (hm, s) = (self.br.host.sig.clone(), self.ag.sig.clone());
        if rn && (hm.read || hm.write) && !s.waitrequest {
            if hm.write {
                if self.left == 0 {
                    let n = if hm.burstcount == 0 { 1 } else { hm.burstcount };
                    self.cmds.push(AvBurst { write: true, addr: hm.address, n, beats: Vec::new() });
                    self.left = n;
                }
                let last = self.cmds.last_mut().unwrap();
                last.beats.push((hm.writedata.clone(), hm.byteenable));
                self.left -= 1;
            } else {
                self.cmds.push(AvBurst { write: false, addr: hm.address, n: hm.burstcount.max(1), beats: vec![(Vec::new(), hm.byteenable)] });
            }
        }
        let (aw, ar, b, rl) = (m.awvalid && self.br.axi.awready, m.arvalid && self.br.axi.arready, m.bready && self.br.axi.bvalid, m.rready && self.br.axi.rvalid && self.br.axi.r.last);
        self.br.clock(rn, m, &s);
        self.ag.clock(rn, &hm);
        self.cyc += 1;
        if rn {
            // idle() is exactly "no accepted AXI transaction is unanswered"
            self.outstanding += i32::from(aw) + i32::from(ar) - i32::from(b) - i32::from(rl);
            assert_eq!(self.br.idle(), self.outstanding == 0, "idle() against {} outstanding", self.outstanding);
        } else {
            self.outstanding = 0;
        }
    }

    fn write(&mut self, rq: &Req, data: &[(Vec<u8>, u128)], b_stall: u32) -> (u32, u8) {
        let n = rq.beats() as usize;
        let (mut aw_done, mut wi, mut stall) = (false, 0usize, b_stall);
        for _ in 0..6000 {
            let m = MgrSig { awvalid: !aw_done, aw: rq.clone(), wvalid: wi < n, w: if wi < n { WBeat { data: data[wi].0.clone(), strb: data[wi].1, last: wi + 1 == n, ..Default::default() } } else { WBeat::default() }, bready: !(self.br.axi.bvalid && stall > 0), ..Default::default() };
            if self.br.axi.bvalid && stall > 0 {
                stall -= 1;
                let held = self.br.axi.b.clone();
                self.clock(true, &m);
                assert_eq!(self.br.axi.b, held, "B held while BREADY is LOW");
                continue;
            }
            if m.awvalid && self.br.axi.awready {
                aw_done = true;
            }
            if m.wvalid && self.br.axi.wready {
                wi += 1;
            }
            let done = self.br.axi.bvalid && m.bready;
            let resp = (self.br.axi.b.id, self.br.axi.b.resp);
            self.clock(true, &m);
            if done {
                for _ in 0..10 {
                    self.clock(true, &MgrSig::default());
                }
                return resp;
            }
        }
        panic!("write did not finish: {}", self.br.idle());
    }

    fn read(&mut self, rq: &Req, r_stall: u32) -> Vec<RBeat> {
        let mut out = Vec::new();
        let (mut ar_done, mut stall) = (false, 0u32);
        for _ in 0..6000 {
            let rv = self.br.axi.rvalid;
            let m = MgrSig { arvalid: !ar_done, ar: rq.clone(), rready: !(rv && stall > 0), ..Default::default() };
            if rv && stall > 0 {
                stall -= 1;
                let held = self.br.axi.r.clone();
                self.clock(true, &m);
                assert_eq!(self.br.axi.r, held, "R held while RREADY is LOW");
                continue;
            }
            if m.arvalid && self.br.axi.arready {
                ar_done = true;
            }
            let got = if rv { Some(self.br.axi.r.clone()) } else { None };
            self.clock(true, &m);
            if let Some(b) = got {
                let last = b.last;
                out.push(b);
                stall = r_stall;
                if last {
                    for _ in 0..10 {
                        self.clock(true, &MgrSig::default());
                    }
                    return out;
                }
            }
        }
        panic!("read did not finish");
    }
}

fn req(id: u32, addr: u64, len: u8, size: u8, burst: u8) -> Req {
    Req { id, addr, len, size, burst, ..Default::default() }
}

fn wbeats(nb: usize, n: usize) -> Vec<(Vec<u8>, u128)> {
    (0..n as u64).map(|i| (beat_bytes(nb, i + 1), full(nb))).collect()
}

fn summary(cmds: &[AvBurst]) -> Vec<(bool, u64, u32)> {
    cmds.iter().map(|c| (c.write, c.addr, c.n)).collect()
}

#[test]
fn axi_incr_write_becomes_avalon_bursts_split_at_the_longest_burst() {
    // burst_bits 5: 16 beats at most
    let mut r = RigB::new(cfg(4, 5), Vec::new());
    assert_eq!(r.write(&req(3, 0x100, 7, 2, INCR), &wbeats(4, 8), 0), (3, 0));
    assert_eq!(summary(&r.cmds), vec![(true, 0x40, 8)]);
    assert_eq!(r.cmds[0].beats, wbeats(4, 8));
    // burst_bits 3: 4 beats at most: 10 beats -> 4, 4, 2
    let mut r = RigB::new(cfg(4, 3), Vec::new());
    r.write(&req(0, 0x100, 9, 2, INCR), &wbeats(4, 10), 0);
    assert_eq!(summary(&r.cmds), vec![(true, 0x40, 4), (true, 0x44, 4), (true, 0x48, 2)]);
    // burst_bits 1: no bursts, every beat a single write
    let mut r = RigB::new(cfg(4, 1), Vec::new());
    r.write(&req(0, 0x100, 2, 2, INCR), &wbeats(4, 3), 0);
    assert_eq!(summary(&r.cmds), vec![(true, 0x40, 1), (true, 0x41, 1), (true, 0x42, 1)]);
    // burst_bits 0 likewise
    let mut r = RigB::new(cfg(4, 0), Vec::new());
    r.write(&req(0, 0x100, 1, 2, INCR), &wbeats(4, 2), 0);
    assert_eq!(summary(&r.cmds), vec![(true, 0x40, 1), (true, 0x41, 1)]);
}

#[test]
fn axi_fixed_and_wrap_bursts() {
    // FIXED: every beat its own Avalon transfer on the same word
    let mut r = RigB::new(cfg(4, 5), Vec::new());
    r.write(&req(0, 0x100, 2, 2, FIXED), &wbeats(4, 3), 0);
    assert_eq!(summary(&r.cmds), vec![(true, 0x40, 1), (true, 0x40, 1), (true, 0x40, 1)]);
    // WRAP 4 at word 2 on an interface with linewrapBursts: one burst starting at the requested word
    let mut c = cfg(4, 5);
    c.linewrap = true;
    let mut r = RigB::new(c, Vec::new());
    r.write(&req(0, 0x8, 3, 2, WRAP), &wbeats(4, 4), 0);
    assert_eq!(summary(&r.cmds), vec![(true, 2, 4)]);
    // without linewrap: cut at the wrap point: words 2 3 | 0 1
    let mut r = RigB::new(cfg(4, 5), Vec::new());
    r.write(&req(0, 0x8, 3, 2, WRAP), &wbeats(4, 4), 0);
    assert_eq!(summary(&r.cmds), vec![(true, 2, 2), (true, 0, 2)]);
    // WRAP 8 on a linewrap interface whose longest burst is 4: not one burst: line-aligned cuts 2-3 | 4-7?? the walk 6 7 0 1 2 3 4 5
    let mut c = cfg(4, 3);
    c.linewrap = true;
    let mut r = RigB::new(c, Vec::new());
    r.write(&req(0, 0x18, 7, 2, WRAP), &wbeats(4, 8), 0);
    assert!(r.cmds.iter().all(|b| b.n <= 4 && b.n.is_power_of_two()), "{:?}", summary(&r.cmds));
    assert_eq!(r.cmds.iter().map(|b| b.n).sum::<u32>(), 8);
    // WRAP 2 on a linewrap interface: a 2-word line, one burst starting at the requested word
    let mut c = cfg(4, 5);
    c.linewrap = true;
    let mut r = RigB::new(c, Vec::new());
    r.write(&req(0, 0x4, 1, 2, WRAP), &wbeats(4, 2), 0);
    assert_eq!(summary(&r.cmds), vec![(true, 1, 2)]);
    // and without linewrap: two singles on words 1, 0
    let mut r = RigB::new(cfg(4, 5), Vec::new());
    r.write(&req(0, 0x4, 1, 2, WRAP), &wbeats(4, 2), 0);
    assert_eq!(summary(&r.cmds), vec![(true, 1, 1), (true, 0, 1)]);
}

#[test]
fn axi_linewrap_interface_cuts_incr_runs_at_aligned_power_of_two_lines() {
    let mut c = cfg(4, 5);
    c.linewrap = true;
    for (start, n, want) in [(1u64, 6usize, vec![(1u64, 1u32), (2, 2), (4, 2), (6, 1)]), (0, 8, vec![(0, 8)]), (4, 4, vec![(4, 4)]), (2, 6, vec![(2, 2), (4, 4)]), (3, 3, vec![(3, 1), (4, 2)]), (0, 16, vec![(0, 16)]), (0, 3, vec![(0, 2), (2, 1)])] {
        let mut r = RigB::new(c.clone(), Vec::new());
        r.write(&req(0, start * 4, n as u8 - 1, 2, INCR), &wbeats(4, n), 0);
        assert_eq!(summary(&r.cmds), want.iter().map(|&(a, k)| (true, a, k)).collect::<Vec<_>>(), "start {start} n {n}");
    }
    // the line-aligned cut never exceeds the longest burst (burst_bits 3: 4 words)
    let mut c4 = cfg(4, 3);
    c4.linewrap = true;
    for (start, n, want) in [(0u64, 8usize, vec![(0u64, 4u32), (4, 4)]), (0, 12, vec![(0, 4), (4, 4), (8, 4)]), (2, 8, vec![(2, 2), (4, 2), (6, 2), (8, 2)]), (0, 5, vec![(0, 4), (4, 1)]), (0, 2, vec![(0, 2)]), (2, 2, vec![(2, 2)]), (4, 2, vec![(4, 2)]), (0, 6, vec![(0, 4), (4, 2)])] {
        let mut r = RigB::new(c4.clone(), Vec::new());
        r.write(&req(0, start * 4, n as u8 - 1, 2, INCR), &wbeats(4, n), 0);
        assert_eq!(summary(&r.cmds), want.iter().map(|&(a, k)| (true, a, k)).collect::<Vec<_>>(), "start {start} n {n}");
    }
    // any start: every burst is a power of two, no longer than 4, aligned to its own length, and together they walk the words in order
    for start in 0..8u64 {
        for n in 1..=12usize {
            let mut r = RigB::new(c4.clone(), Vec::new());
            r.write(&req(0, start * 4, n as u8 - 1, 2, INCR), &wbeats(4, n), 0);
            let mut next = start;
            for c in &r.cmds {
                assert!(c.n.is_power_of_two() && c.n <= 4 && c.addr % u64::from(c.n) == 0 && c.addr == next, "start {start} n {n}: {:?}", summary(&r.cmds));
                next += u64::from(c.n);
            }
            assert_eq!(next, start + n as u64, "start {start} n {n}");
        }
    }
    // reads are planned the same way
    let mut r = RigB::new(c, Vec::new());
    r.read(&req(0, 4, 5, 2, INCR), 0);
    assert_eq!(summary(&r.cmds), vec![(false, 1, 1), (false, 2, 2), (false, 4, 2), (false, 6, 1)]);
}

#[test]
fn axi_strobes_become_runs_of_adjacent_byteenables() {
    let strobes: [(u128, Vec<u128>); 9] = [(0b1111, vec![0b1111]), (0b0110, vec![0b0110]), (0b0001, vec![0b0001]), (0b1000, vec![0b1000]), (0b0101, vec![0b0001, 0b0100]), (0b1011, vec![0b0011, 0b1000]), (0b1010, vec![0b0010, 0b1000]), (0b1101, vec![0b0001, 0b1100]), (0b0000, vec![0b0000])];
    for (strb, runs) in strobes {
        let mut r = RigB::new(cfg(4, 5), Vec::new());
        let beat = (vec![0xa1, 0xa2, 0xa3, 0xa4], strb);
        r.write(&req(0, 0x20, 0, 2, INCR), std::slice::from_ref(&beat), 0);
        assert_eq!(r.cmds.len(), runs.len(), "strb {strb:#b}");
        for (c, run) in r.cmds.iter().zip(&runs) {
            assert_eq!((c.write, c.addr, c.n, c.beats.len()), (true, 8, 1, 1));
            assert_eq!(c.beats[0], (beat.0.clone(), *run), "strb {strb:#b}");
        }
    }
    // a sparse beat inside a burst: the burst is cut around it
    let mut r = RigB::new(cfg(4, 5), Vec::new());
    let mut d = wbeats(4, 4);
    d[1].1 = 0b0101;
    r.write(&req(0, 0x20, 3, 2, INCR), &d, 0);
    assert_eq!(summary(&r.cmds), vec![(true, 8, 1), (true, 9, 1), (true, 9, 1), (true, 10, 2)]);
}

#[test]
fn axi_reads_fetch_whole_words_and_return_the_avalon_responses() {
    let mut r = RigB::new(cfg(4, 5), vec![ErrWin { lo: 0x44, hi: 0x48, resp: RESP_SLVERR }, ErrWin { lo: 0x50, hi: 0x51, resp: RESP_DECODEERROR }]);
    for a in 0..0x400u64 {
        r.ag.mem.write_byte(a, (a as u8) ^ 0x3c);
    }
    // a narrow read of 2-byte beats: whole words are read, 2 beats per word
    let got = r.read(&req(2, 0x102, 3, 1, INCR), 0);
    assert_eq!(got.len(), 4);
    assert!(r.cmds.iter().all(|c| !c.write && c.beats[0].1 == 0xf), "every read fetches the whole word: {:?}", r.cmds);
    assert_eq!(r.cmds.iter().map(|c| (c.addr, c.n)).collect::<Vec<_>>(), vec![(0x40, 2), (0x41, 2)]);
    assert_eq!(got[0].data, vec![0x3c, 0x3d, 0x3e, 0x3f]);
    // an Avalon SLVERR / DECODEERROR makes every R beat of that AXI transaction SLVERR / DECERR with zero data
    let got = r.read(&req(5, 0x110, 3, 2, INCR), 0);
    assert!(got.iter().all(|b| b.resp == SLVERR && b.data == vec![0; 4] && b.id == 5), "{got:?}");
    assert_eq!(got.iter().map(|b| b.last).collect::<Vec<_>>(), vec![false, false, false, true]);
    let got = r.read(&req(6, 0x180, 1, 2, INCR), 0);
    assert!(got.iter().all(|b| b.resp == 0));
    // the first error wins when two Avalon bursts of one AXI transaction fail differently: words 0x44.. SLVERR first, DECODEERROR (0x50) second (two bursts: non-adjacent)
    let mut c = cfg(4, 3);
    c.max_pending_reads = 8;
    let mut r = RigB::new(c, vec![ErrWin { lo: 0x44, hi: 0x45, resp: RESP_SLVERR }, ErrWin { lo: 0x48, hi: 0x49, resp: RESP_DECODEERROR }]);
    let got = r.read(&req(1, 0x110, 7, 2, INCR), 0);
    assert!(got.iter().all(|b| b.resp == SLVERR), "{got:?}");
    let mut r = RigB::new(cfg(4, 3), vec![ErrWin { lo: 0x44, hi: 0x45, resp: RESP_DECODEERROR }, ErrWin { lo: 0x48, hi: 0x49, resp: RESP_SLVERR }]);
    let got = r.read(&req(1, 0x110, 7, 2, INCR), 0);
    assert!(got.iter().all(|b| b.resp == DECERR), "{got:?}");
    // a write error: B = SLVERR / DECERR
    let mut r = RigB::new(cfg(4, 5), vec![ErrWin { lo: 0x40, hi: 0x44, resp: RESP_SLVERR }]);
    assert_eq!(r.write(&req(4, 0x100, 1, 2, INCR), &wbeats(4, 2), 0), (4, SLVERR));
    assert_eq!(r.write(&req(4, 0x200, 1, 2, INCR), &wbeats(4, 2), 0), (4, 0));
    let mut r = RigB::new(cfg(4, 5), vec![ErrWin { lo: 0x40, hi: 0x44, resp: RESP_DECODEERROR }]);
    assert_eq!(r.write(&req(4, 0x100, 1, 2, INCR), &wbeats(4, 2), 0), (4, DECERR));
}

#[test]
fn axi_back_pressure_buffer_limit_idle_and_reset() {
    for stall in [1u32, 3] {
        let mut r = RigB::new(cfg(4, 5), Vec::new());
        assert_eq!(r.write(&req(2, 0x40, 1, 2, INCR), &wbeats(4, 2), stall), (2, 0));
        let got = r.read(&req(3, 0x40, 3, 2, INCR), stall);
        assert_eq!(got.len(), 4);
        assert_eq!(got[1].data, beat_bytes(4, 2));
    }
    // W before AW is buffered up to 300 beats
    let mut r = RigB::new(cfg(4, 5), Vec::new());
    let beat = WBeat { data: vec![1; 4], strb: 0xf, last: false, ..Default::default() };
    let mut accepted = 0;
    for _ in 0..400 {
        if r.br.axi.wready {
            accepted += 1;
        }
        r.clock(true, &MgrSig { wvalid: true, w: beat.clone(), ..Default::default() });
    }
    assert_eq!(accepted, 300);
    assert!(!r.br.axi.wready);
    // idle(): AW only -> not idle; B pending -> not idle; AR -> not idle
    let mut r = RigB::new(cfg(4, 5), Vec::new());
    assert!(r.br.idle());
    r.clock(true, &MgrSig { awvalid: true, aw: req(1, 0x40, 0, 2, INCR), ..Default::default() });
    assert!(!r.br.idle() && !r.br.axi.awready, "AW held, waiting for data");
    let mut r = RigB::new(cfg(4, 5), Vec::new());
    r.clock(true, &MgrSig { arvalid: true, ar: req(1, 0x40, 0, 2, INCR), ..Default::default() });
    assert!(!r.br.idle());
    for _ in 0..60 {
        r.clock(true, &MgrSig::default());
    }
    assert!(r.br.axi.rvalid && !r.br.idle(), "R pending, not accepted");
    r.clock(true, &MgrSig { rready: true, ..Default::default() });
    for _ in 0..4 {
        r.clock(true, &MgrSig::default());
    }
    assert!(r.br.idle());
    // a response pending to be accepted: B
    let mut r = RigB::new(cfg(4, 5), Vec::new());
    r.clock(true, &MgrSig { awvalid: true, aw: req(1, 0x40, 0, 2, INCR), wvalid: true, w: WBeat { data: vec![1; 4], strb: 0xf, last: true, ..Default::default() }, ..Default::default() });
    for _ in 0..60 {
        r.clock(true, &MgrSig::default());
    }
    assert!(r.br.axi.bvalid && !r.br.idle());
    r.clock(true, &MgrSig { bready: true, ..Default::default() });
    for _ in 0..4 {
        r.clock(true, &MgrSig::default());
    }
    assert!(r.br.idle());
    // R and B handshakes need their own READY: BREADY does not release R, RREADY does not release B
    let mut r = RigB::new(cfg(4, 5), Vec::new());
    r.clock(true, &MgrSig { arvalid: true, ar: req(1, 0x40, 0, 2, INCR), ..Default::default() });
    for _ in 0..60 {
        r.clock(true, &MgrSig { bready: true, ..Default::default() });
    }
    assert!(r.br.axi.rvalid);
    let mut r = RigB::new(cfg(4, 5), Vec::new());
    r.clock(true, &MgrSig { awvalid: true, aw: req(1, 0x40, 0, 2, INCR), wvalid: true, w: WBeat { data: vec![1; 4], strb: 0xf, last: true, ..Default::default() }, ..Default::default() });
    for _ in 0..60 {
        r.clock(true, &MgrSig { rready: true, ..Default::default() });
    }
    assert!(r.br.axi.bvalid);
}

#[test]
fn axi_reset_in_every_state_discards_the_queued_avalon_operations() {
    for stage in 0..4 {
        let mut r = RigB::new(cfg(4, 3), Vec::new());
        for a in 0..0x400u64 {
            r.ag.mem.write_byte(a, a as u8);
        }
        match stage {
            // a write of 10 beats (3 Avalon bursts) queued, the first still in progress
            0 => {
                r.clock(true, &MgrSig { awvalid: true, aw: req(1, 0x100, 9, 2, INCR), ..Default::default() });
                for i in 0..10 {
                    r.clock(true, &MgrSig { wvalid: true, w: WBeat { data: beat_bytes(4, i), strb: 0xf, last: i == 9, ..Default::default() }, ..Default::default() });
                }
            }
            1 => {
                r.clock(true, &MgrSig { arvalid: true, ar: req(1, 0x100, 9, 2, INCR), ..Default::default() });
            }
            2 => {
                r.clock(true, &MgrSig { arvalid: true, ar: req(1, 0x100, 3, 2, INCR), ..Default::default() });
                for _ in 0..40 {
                    r.clock(true, &MgrSig::default());
                }
            }
            _ => {
                r.clock(true, &MgrSig { awvalid: true, aw: req(1, 0x100, 3, 2, INCR), ..Default::default() });
            }
        }
        let n_before = r.cmds.len();
        r.clock(false, &MgrSig::default());
        assert!(r.br.idle(), "stage {stage}");
        assert_eq!(r.br.axi, amba::types::SubSig::default(), "stage {stage}");
        for _ in 0..60 {
            r.clock(true, &MgrSig::default());
        }
        let after = r.cmds.len() - n_before;
        // an Avalon burst already on the bus may finish; nothing new is started
        assert!(after <= 10, "stage {stage}: {after} commands after the reset: {:?}", summary(&r.cmds[n_before..]));
        assert!(!r.br.axi.rvalid && !r.br.axi.bvalid, "stage {stage}: no stale AXI response");
        assert!(r.br.idle());
        r.cmds.clear();
        r.left = 0;
        let got = r.read(&req(7, 0x40, 1, 2, INCR), 0);
        assert_eq!(got.len(), 2, "stage {stage}");
        assert_eq!(summary(&r.cmds), vec![(false, 0x10, 2)], "stage {stage}: only the new read is issued");
    }
}
