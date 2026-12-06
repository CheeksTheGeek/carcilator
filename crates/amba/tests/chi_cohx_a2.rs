// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Survivor tests of `chi_nodes.rs` above line 1639 (Home node, Subordinate node, monitor / run controller), written for `tools/mutate/logic.py`.
//!
//! The Home is driven by scripted Request Nodes (a bare link end each, `Ep`) and, where a foreign Subordinate matters, a scripted Subordinate, so that
//! every assertion names the flit the IHI0050 E.b clause requires (or says "defined here: ..." where the model documents an internal choice).
#![allow(clippy::too_many_arguments, dead_code)]

use amba::chi::op::*;
use amba::chi::{Ch, Flit};

mod dvm_ref;
use amba::chi_link::*;
use amba::chi_nodes::*;
use amba::chi_sys::{BASE, HN, SN};

/// One Home with scripted Request Nodes on links `0..n_rn` (the first `n_rnf` are RN-Fs) and a real or scripted Subordinate on the last link.
struct Scr {
    w: CWorld,
    hn: HnF,
    sn: Option<SnF>,
    fsn: Ep,
    rn: Vec<Ep>,
    n_rn: usize,
    inbox: Vec<Vec<Flit>>,
    sn_in: Vec<Flit>,
    /// Every flit that crossed a pin: (cycle, link, driven by the Home, flit).
    log: Vec<(u64, usize, bool, Flit)>,
    cyc: u64,
}

fn tap(log: &mut Vec<(u64, usize, bool, Flit)>, cyc: u64, o: &LinkOut, l: usize, home: bool) {
    for ch in Ch::ALL {
        let c = &o.tx[ch as usize];
        if c.v && c.flit.opcode != 0 {
            log.push((cyc, l, home, c.flit.clone()));
        }
    }
}

impl Scr {
    fn new(n_rnf: usize, n_rn: usize, fault: u32, fake_sn: bool, tweak: impl Fn(&mut HnFCfg)) -> Scr {
        Scr::new2(n_rnf, n_rn, fault, fault, fake_sn, tweak)
    }

    /// `fault` of the Home and `sn_fault` of the Subordinate apart.
    fn new2(n_rnf: usize, n_rn: usize, fault: u32, sn_fault: u32, fake_sn: bool, tweak: impl Fn(&mut HnFCfg)) -> Scr {
        let mut cfg = HnFCfg { n_rn, n_rnf, n_lines: 8, retry_pct: 0, dmt_pct: 0, dct_pct: 0, dwt_pct: 0, fwd_mask: (1 << n_rnf) - 1, seed: 11, fault };
        tweak(&mut cfg);
        let rn = (0..n_rn).map(|_| Ep::new(&[Ch::Req, Ch::Rsp, Ch::Dat], &[Ch::Rsp, Ch::Dat, Ch::Snp], 2)).collect();
        Scr {
            w: CWorld::new(n_rnf, 8),
            hn: HnF::new(cfg),
            sn: if fake_sn { None } else { Some(SnF::new(SnFCfg { n_lines: 8, seed: 5, fault: sn_fault })) },
            fsn: Ep::new(&[Ch::Rsp, Ch::Dat], &[Ch::Req, Ch::Dat], 2),
            rn,
            n_rn,
            inbox: vec![Vec::new(); n_rn],
            sn_in: Vec::new(),
            log: Vec::new(),
            cyc: 0,
        }
    }

    fn step(&mut self) {
        self.cyc += 1;
        let n = self.n_rn;
        let hn_out = self.hn.out.clone();
        let rn_out: Vec<LinkOut> = self.rn.iter().map(|e| e.out.clone()).collect();
        let sn_out = match &self.sn {
            Some(s) => s.out.clone(),
            None => self.fsn.out.clone(),
        };
        for (l, o) in hn_out.iter().enumerate() {
            tap(&mut self.log, self.cyc, o, l, true);
        }
        for (l, o) in rn_out.iter().enumerate() {
            tap(&mut self.log, self.cyc, o, l, false);
        }
        tap(&mut self.log, self.cyc, &sn_out, n, false);
        let mut ins: Vec<LinkIn> = rn_out.iter().map(LinkIn::from_peer).collect();
        ins.push(LinkIn::from_peer(&sn_out));
        for (e, o) in self.rn.iter_mut().zip(&hn_out) {
            e.clock(&LinkIn::from_peer(o), false);
        }
        self.hn.clock(&mut self.w, true, &ins);
        match &mut self.sn {
            Some(s) => s.clock(&mut self.w, true, &LinkIn::from_peer(&hn_out[n])),
            None => self.fsn.clock(&LinkIn::from_peer(&hn_out[n]), false),
        }
        for l in 0..n {
            for ch in [Ch::Rsp, Ch::Dat, Ch::Snp] {
                while let Some(f) = self.rn[l].pop(ch) {
                    self.inbox[l].push(f);
                }
            }
        }
        for ch in [Ch::Req, Ch::Dat] {
            while let Some(f) = self.fsn.pop(ch) {
                self.sn_in.push(f);
            }
        }
    }

    fn run(&mut self, n: u64) {
        for _ in 0..n {
            self.step();
        }
    }

    fn run_to(&mut self, cyc: u64) {
        while self.cyc < cyc {
            self.step();
        }
    }

    fn until(&mut self, max: u64, what: &str, f: impl Fn(&Scr) -> bool) {
        for _ in 0..max {
            if f(self) {
                return;
            }
            self.step();
        }
        assert!(f(self), "timeout waiting for {what}");
    }

    fn rq(&self, l: usize, opc: u8, txn: u16, line: usize, ack: bool) -> Flit {
        Flit { ch: Ch::Req, src: 1 + l as u16, tgt: HN, txn, opcode: opc, addr: addr_of(line), size: 6, exp_ack: ack, mem_attr: 0b0101, ..Default::default() }
    }

    fn snd(&mut self, l: usize, f: Flit) {
        self.rn[l].send(f);
    }

    fn ack(&mut self, l: usize, dbid: u16) {
        let f = Flit { ch: Ch::Rsp, src: 1 + l as u16, tgt: HN, txn: dbid, opcode: COMP_ACK, ..Default::default() };
        self.snd(l, f);
    }

    /// Flits the Home drove to link `l` (or to the Subordinate when `l == n_rn`) that satisfy `p`.
    fn home_to(&self, l: usize, p: impl Fn(&Flit) -> bool) -> Vec<Flit> {
        self.log.iter().filter(|e| e.2 && e.1 == l && p(&e.3)).map(|e| e.3.clone()).collect()
    }

    fn inbox_of(&self, l: usize, p: impl Fn(&Flit) -> bool) -> Vec<Flit> {
        self.inbox[l].iter().filter(|f| p(f)).cloned().collect()
    }

    /// A read the requester completes (CompData of two beats at `l`); returns (resp, dbid) of the data.
    fn read(&mut self, l: usize, opc: u8, txn: u16, line: usize, ack: bool) -> (u8, u16) {
        let f = self.rq(l, opc, txn, line, ack);
        self.snd(l, f);
        self.until(400, "CompData", |s| s.inbox_of(l, |f| f.opcode == COMP_DATA && f.txn == txn).len() >= 2);
        let d = self.inbox_of(l, |f| f.opcode == COMP_DATA && f.txn == txn)[0].clone();
        if ack {
            self.ack(l, d.dbid);
        }
        self.run(12);
        (d.resp, d.dbid)
    }

    fn take_snoop(&self, l: usize, from: usize) -> Option<Flit> {
        self.inbox[l].iter().filter(|f| f.ch == Ch::Snp).nth(from).cloned()
    }

    fn snp_resp(&mut self, l: usize, snp: &Flit, opc: u8, resp: u8, fwd_state: u8) {
        let f = Flit { ch: Ch::Rsp, src: 1 + l as u16, tgt: HN, txn: snp.txn, opcode: opc, resp, fwd_state, ..Default::default() };
        self.snd(l, f);
    }

    fn snp_data(&mut self, l: usize, snp: &Flit, opc: u8, resp: u8, fwd_state: u8, line: &Line, order: [u8; 2]) {
        let mut fl = data_flits(1 + l as u16, HN, snp.txn, opc, resp, 0, line, &[0; 8], &order, 0);
        for f in &mut fl {
            f.fwd_state = fwd_state;
        }
        for f in fl {
            self.snd(l, f);
        }
    }

    fn nsnp(&self, l: usize) -> usize {
        self.home_to(l, |f| f.ch == Ch::Snp).len()
    }
}

/// Wait until the link is up (credits issued) before the first request.
fn up(s: &mut Scr) {
    s.run(40);
}

fn cd(l: usize, txn: u16) -> impl Fn(&Flit) -> bool {
    move |f| f.opcode == COMP_DATA && f.txn == txn && l < 99
}

// ---------------------------------------------------------------------------------------------------------------------------------
// opcodes outside the Home's subset

/// E.b 2.3.6 / 2.11 / 9.4.5: PrefetchTgt (0x3A) goes to a Subordinate, has no response and no Retry, and one that reaches a Home is discarded: the Home neither
/// answers, nor reads, nor holds a tracker. The Home has TRACKERS = 8: nine of them in a row, then a read, must all be served (a leaked tracker is lost for good).
#[test]
fn a_prefetch_target_that_reaches_the_home_is_discarded_and_frees_its_tracker() {
    let mut s = Scr::new(2, 3, 0, false, |_| {});
    up(&mut s);
    for t in 0..9u16 {
        let f = s.rq(0, PREFETCH_TGT, 100 + t, 1, false);
        s.snd(0, f);
        s.run(30);
    }
    assert_eq!(s.log.iter().filter(|e| e.2).count(), 0, "the Home drives no flit at all: {:?}", s.log.iter().filter(|e| e.2).map(|e| (e.1, e.3.opcode)).collect::<Vec<_>>());
    assert!(s.hn.idle(), "no tracker is held");
    assert_eq!(s.w.hn_live, 0);
    s.read(1, READ_ONCE, 3, 1, false);
    assert_eq!(s.inbox_of(1, |f| f.opcode == COMP_DATA && f.txn == 3).len(), 2, "a read is served after nine prefetches");
    assert!(s.hn.idle());
}

/// Fault isolation: the old bug (`fault::PREFETCH_LEAK`: a tracker for the PrefetchTgt that nothing frees) is seen by the tracker census (the Home never goes
/// idle) and by nothing else: the Home still sends no flit for it, and the next request is served.
#[test]
fn the_old_prefetch_leak_is_seen_by_the_tracker_census_only() {
    let mut s = Scr::new(2, 3, fault::PREFETCH_LEAK, false, |_| {});
    s.run_to(2100);
    let f = s.rq(0, PREFETCH_TGT, 100, 1, false);
    s.snd(0, f);
    s.run(60);
    assert_eq!(s.log.iter().filter(|e| e.2).count(), 0, "no flit");
    assert!(!s.hn.idle(), "the leaked tracker keeps the Home busy for ever");
    assert_eq!(s.w.hn_live, 1, "the census the run controller reads");
    // a line the leaked tracker does not hold is served; the line it holds never is (the request stays queued behind the tracker)
    s.read(1, READ_ONCE, 3, 2, false);
    assert_eq!(s.inbox_of(1, |f| f.opcode == COMP_DATA && f.txn == 3).len(), 2);
    let f = s.rq(1, READ_ONCE, 4, 1, false);
    s.snd(1, f);
    s.run(400);
    assert!(s.inbox_of(1, |f| f.opcode == COMP_DATA && f.txn == 4).is_empty(), "line 1 is locked by the leaked tracker");
    assert!(!s.hn.idle(), "and the Home is still busy after the traffic ended");
}

/// E.b 2.3.5, Table 13-12: CleanSharedPersist (0x27) is a Dataless request answered with Comp after the snoops, as CleanShared (0x08) is: the holder gets
/// SnpCleanShared, the Requester a Comp with Resp I and no CompAck, and the tracker is freed (it was never freed).
#[test]
fn clean_shared_persist_is_answered_with_comp_after_snooping_the_holder() {
    for opc in [CLEAN_SHARED, CLEAN_SHARED_PERSIST] {
        let mut s = Scr::new(2, 3, 0, false, |_| {});
        up(&mut s);
        s.read(0, READ_UNIQUE, 1, 1, true);
        let f = s.rq(1, opc, 7, 1, false);
        s.snd(1, f);
        s.until(200, "the snoop", |s| s.nsnp(0) >= 1);
        let snp = s.home_to(0, |f| f.ch == Ch::Snp)[0].clone();
        assert_eq!(snp.opcode, SNP_CLEAN_SHARED, "opcode {opc:#x}");
        assert_eq!(s.nsnp(1), 0, "the Requester is not snooped");
        assert!(s.inbox_of(1, |f| f.opcode == COMP && f.txn == 7).is_empty(), "no Comp before the snoop response");
        s.snp_resp(0, &snp, SNP_RESP, 0b001, 0);
        s.until(200, "Comp", |s| s.inbox_of(1, |f| f.opcode == COMP && f.txn == 7).len() == 1);
        s.run(30);
        assert_eq!(s.inbox_of(1, |f| f.opcode == COMP && f.txn == 7).len(), 1, "opcode {opc:#x}: exactly one Comp");
        assert!(s.hn.idle(), "opcode {opc:#x}: the tracker is free again");
        assert_eq!(s.home_to(s.n_rn, |f| f.ch == Ch::Req && f.txn != 0 && f.opcode == READ_NO_SNP).len(), 1, "opcode {opc:#x}: only the read of RN-F 0 reaches the Subordinate (a dataless request reads nothing)");
    }
    // nobody holds the line: the Comp follows at once
    let mut s = Scr::new(2, 3, 0, false, |_| {});
    up(&mut s);
    let f = s.rq(1, CLEAN_SHARED_PERSIST, 7, 2, false);
    s.snd(1, f);
    s.until(200, "Comp", |s| s.inbox_of(1, |f| f.opcode == COMP && f.txn == 7).len() == 1);
    s.run(30);
    assert_eq!(s.nsnp(0), 0);
    assert!(s.hn.idle());
}

// ---------------------------------------------------------------------------------------------------------------------------------
// Direct transfers: eligibility, counters, probabilities

fn dmt_count(s: &Scr) -> usize {
    s.home_to(s.n_rn, |f| f.opcode == READ_NO_SNP && f.ret_nid != HN).len()
}

/// E.b 2.5.3 / 4.7.1: Direct Memory Transfer is only for a read that ends Unique Clean / Shared Clean at an RN-F (ReadUnique, ReadClean, ReadNotSharedDirty, ReadShared)
/// with ExpCompAck; a ReadOnce (no copy), a ReadNoSnp or a write never uses it (defined here: `eligible`).
#[test]
fn only_copy_taking_reads_use_direct_memory_transfer() {
    let mut s = Scr::new(2, 3, 0, false, |c| c.dmt_pct = 100);
    up(&mut s);
    s.read(0, READ_ONCE, 1, 1, true);
    s.read(0, READ_NO_SNP, 2, 2, true);
    assert_eq!(dmt_count(&s), 0, "ReadOnce / ReadNoSnp must be served by the Home itself");
    assert_eq!(s.w.stats.dmt, 0);
    s.read(0, READ_UNIQUE, 3, 3, true);
    assert_eq!(dmt_count(&s), 1);
    assert_eq!(s.w.stats.dmt, 1, "one Direct Memory Transfer counted once");
    s.read(1, READ_UNIQUE, 4, 4, true);
    assert_eq!(s.w.stats.dmt, 2);
    assert_eq!(dmt_count(&s), 2);
}

/// Direct Memory Transfer is for an RN-F Requester only (the Home tracks the copy in its directory, which has an entry per RN-F): an RN-I's ReadUnique must not
/// put the RN-I in the directory, which the next RN-F read sees as "no other copy" (UC, `Resp = 0b010`) (defined here: `dir` has `n_rnf` bits).
#[test]
fn a_request_node_without_cache_is_not_tracked_by_the_directory() {
    // DMT of an RN-I
    let mut s = Scr::new(2, 3, 0, false, |c| c.dmt_pct = 100);
    up(&mut s);
    s.read(2, READ_UNIQUE, 1, 1, true);
    assert_eq!(s.w.stats.dmt, 1);
    let (resp, _) = s.read(0, READ_CLEAN, 2, 1, false);
    assert_eq!(resp, 0b010, "the RN-I is not a sharer: ReadClean ends Unique Clean");
    // a plain ReadClean of an RN-I
    let mut s = Scr::new(2, 3, 0, false, |_| {});
    up(&mut s);
    s.read(2, READ_CLEAN, 1, 1, false);
    let (resp, _) = s.read(0, READ_CLEAN, 2, 1, false);
    assert_eq!(resp, 0b010, "the RN-I is not a sharer");
}

/// A Forwarding snoop is for a Requester that is an RN-F (the forwarded CompData is addressed to a cache with a directory entry): an RN-I's ReadShared never gets one.
#[test]
fn no_forwarding_snoop_for_a_request_node_without_cache() {
    let mut s = Scr::new(2, 3, 0, false, |c| c.dct_pct = 100);
    up(&mut s);
    s.read(0, READ_UNIQUE, 1, 1, true);
    let f = s.rq(2, READ_SHARED, 2, 1, true);
    s.snd(2, f);
    s.until(200, "the snoop", |s| s.nsnp(0) >= 1);
    let snp = s.home_to(0, |f| f.ch == Ch::Snp)[0].clone();
    assert!(!matches!(snp.opcode, SNP_SHARED_FWD | SNP_UNIQUE_FWD | SNP_CLEAN_FWD | SNP_NOT_SHARED_DIRTY_FWD | SNP_ONCE_FWD), "forwarding snoop {:#x} for an RN-I", snp.opcode);
}

/// The Forwarding snoop goes only to an RN-F whose bit is set in `fwd_mask` (HnFCfg: "links whose RN-F understands forwarding snoops").
#[test]
fn forwarding_snoops_follow_the_forward_mask() {
    let mut s = Scr::new(3, 4, 0, false, |c| {
        c.dct_pct = 100;
        c.fwd_mask = 0b101;
    });
    up(&mut s);
    s.read(1, READ_UNIQUE, 1, 1, true);
    let f = s.rq(0, READ_SHARED, 2, 1, true);
    s.snd(0, f);
    s.until(200, "the snoop", |s| s.nsnp(1) >= 1);
    let snp = s.home_to(1, |f| f.ch == Ch::Snp)[0].clone();
    assert!(!matches!(snp.opcode, SNP_SHARED_FWD | SNP_UNIQUE_FWD), "RN-F 1 is not in the mask and got a forwarding snoop {:#x}", snp.opcode);
    assert_eq!(s.w.stats.dct, 0);
}

/// Snoop data of one line, and the helper of the DCT scenarios.
fn line_a() -> Line {
    let mut l = [0u64; 8];
    for (k, x) in l.iter_mut().enumerate() {
        *x = 0xA000 + k as u64;
    }
    l
}

/// RN-F 0 owns line 1 (UC); RN-F 1 asks ReadShared with ExpCompAck and the Home sends the Forwarding snoop to RN-F 0.
fn dct_setup(s: &mut Scr) -> Flit {
    up(s);
    s.read(0, READ_UNIQUE, 1, 1, true);
    let f = s.rq(1, READ_SHARED, 2, 1, true);
    s.snd(1, f);
    s.until(200, "the snoop", |s| s.nsnp(0) >= 1);
    let snp = s.home_to(0, |f| f.ch == Ch::Snp)[0].clone();
    assert_eq!(snp.opcode, SNP_SHARED_FWD, "E.b 2.6.1: one holder, a ReadShared with ExpCompAck, DCT enabled");
    assert_eq!((snp.fwd_nid, snp.fwd_txn), (2, 2), "FwdNID / FwdTxnID name the Requester");
    snp
}

/// The data the snooped RN-F 0 sends to the Requester: CompData to RN-F 1 carrying the snoop's TxnID as DBID (E.b 2.6.1).
fn dct_data(s: &mut Scr, snp: &Flit) {
    let mut fl = data_flits(1, 2, 2, COMP_DATA, 0b001, snp.txn, &line_a(), &[0; 8], &[0, 2], 0);
    for f in &mut fl {
        f.home_nid = HN;
    }
    for f in fl {
        s.snd(0, f);
    }
}

/// A DCT is counted once; the FwdState decides whether the Requester is a sharer afterwards (E.b 4.7.1: FwdState Invalid = it kept no copy); the Home
/// completes the transaction when the CompAck arrived (also before the snoop response, they use different channels).
#[test]
fn direct_cache_transfer_tracks_the_requester_copy_by_fwd_state() {
    // FwdState (E.b 13.10.45): I = 0, SC = 1, UC = 2, UD = 6, SD = 7
    for (fs, kept) in [(0u8, false), (1, true), (2, true), (6, true), (7, true)] {
        // SnpRespFwded
        let mut s = Scr::new(3, 4, 0, false, |c| c.dct_pct = 100);
        let snp = dct_setup(&mut s);
        dct_data(&mut s, &snp);
        s.run(10);
        s.snp_resp(0, &snp, SNP_RESP_FWDED, 0, fs);
        s.run(10);
        s.ack(1, snp.txn);
        s.run(20);
        assert_eq!(s.w.stats.dct, 1, "fs {fs}");
        // RN-F 2 takes the line: the Home snoops exactly the sharers the directory holds
        let f = s.rq(2, READ_UNIQUE, 3, 1, false);
        s.snd(2, f);
        s.run(60);
        assert_eq!(s.nsnp(1) >= 1, kept, "SnpRespFwded fs {fs}: RN-F 1 is a sharer iff FwdState & 3 != 0");
        assert_eq!(s.nsnp(0), 1, "RN-F 0 answered Invalid");
        // SnpRespDataFwded
        let mut s = Scr::new(3, 4, 0, false, |c| c.dct_pct = 100);
        let snp = dct_setup(&mut s);
        dct_data(&mut s, &snp);
        s.run(10);
        s.snp_data(0, &snp, SNP_RESP_DATA_FWDED, 0, fs, &line_a(), [0, 2]);
        s.run(10);
        s.ack(1, snp.txn);
        s.run(20);
        assert_eq!(s.w.stats.dct, 1, "data fs {fs}");
        let f = s.rq(2, READ_UNIQUE, 3, 1, false);
        s.snd(2, f);
        s.run(60);
        assert_eq!(s.nsnp(1) >= 1, kept, "SnpRespDataFwded fs {fs}");
    }
}

/// The CompAck may overtake the snoop response: the transaction still ends when the response arrives, releasing the line for the next request.
#[test]
fn a_comp_ack_before_the_forwarding_snoop_response_still_ends_the_transaction() {
    let mut s = Scr::new(3, 4, 0, false, |c| c.dct_pct = 100);
    let snp = dct_setup(&mut s);
    dct_data(&mut s, &snp);
    s.run(10);
    s.ack(1, snp.txn);
    s.run(20);
    s.snp_resp(0, &snp, SNP_RESP_FWDED, 0b001, 1);
    s.run(20);
    // the line is free again: RN-F 2 reads it, the Home snoops the sharers and RN-F 2 gets served
    let f = s.rq(2, READ_CLEAN, 3, 1, false);
    s.snd(2, f);
    s.run(60);
    assert!(s.nsnp(1) >= 2 || s.nsnp(0) >= 2, "the next request on the line was never started: the first transaction did not end");
}

// ---------------------------------------------------------------------------------------------------------------------------------
// The CompAck finds its transaction by (Requester, DBID)

/// E.b 2.6.1 / Table 2-6: a CompAck's TxnID is the DBID the Requester was given and it ends only that Requester's transaction: two reads of one RN-F, the second
/// CompAck must not release the first read's line.
#[test]
fn a_comp_ack_ends_the_transaction_of_its_dbid_only() {
    let mut s = Scr::new(2, 3, 0, false, |_| {});
    up(&mut s);
    let (a, b) = (s.rq(1, READ_UNIQUE, 1, 1, true), s.rq(1, READ_UNIQUE, 2, 2, true));
    s.snd(1, a);
    s.snd(1, b);
    s.until(300, "both reads", |s| s.inbox_of(1, |f| f.opcode == COMP_DATA && f.txn == 1).len() >= 2 && s.inbox_of(1, |f| f.opcode == COMP_DATA && f.txn == 2).len() >= 2);
    let da = s.inbox_of(1, |f| f.opcode == COMP_DATA && f.txn == 1)[0].dbid;
    let db = s.inbox_of(1, |f| f.opcode == COMP_DATA && f.txn == 2)[0].dbid;
    assert_ne!(da, db);
    s.ack(1, db);
    s.run(12);
    // RN-F 0 wants line 1 (RN-F 1's copy): the line is still locked by the unacknowledged read, so no snoop yet
    let f = s.rq(0, READ_UNIQUE, 3, 1, false);
    s.snd(0, f);
    s.run(60);
    assert_eq!(s.nsnp(1), 0, "the CompAck of the other transaction released the line");
    s.ack(1, da);
    s.until(100, "the snoop after the CompAck", |s| s.nsnp(1) >= 1);
}

// ---------------------------------------------------------------------------------------------------------------------------------
// Direct Memory Transfer: the Home's snapshot, routing

/// The Home keeps the scoreboard snapshot of a Direct Memory Transfer under the Requester's (link, TxnID): with two reads in flight the data of each carries the
/// golden line of its own address (defined here: `CWorld::snaps`, the data scoreboard of the pin monitor).
#[test]
fn direct_memory_transfer_snapshots_belong_to_their_own_line() {
    let mut s = Scr::new(2, 3, 0, false, |c| c.dmt_pct = 100);
    up(&mut s);
    let (a, b) = (s.rq(0, READ_UNIQUE, 1, 1, true), s.rq(0, READ_UNIQUE, 2, 2, true));
    s.snd(0, a);
    s.snd(0, b);
    s.until(300, "both reads", |s| s.inbox_of(0, |f| f.opcode == COMP_DATA && f.txn == 1).len() >= 2 && s.inbox_of(0, |f| f.opcode == COMP_DATA && f.txn == 2).len() >= 2);
    assert_eq!(s.w.snaps.get(&(0, 1)), Some(&init_line(1)));
    assert_eq!(s.w.snaps.get(&(0, 2)), Some(&init_line(2)));
}

/// A DMT / DCT CompData addressed to a node that is not a Request Node of the Home (or to the sender itself) is dropped, never looped back or sent to the
/// Subordinate link (defined here: `hn_dat` routes only to an existing RN other than the sender).
#[test]
fn comp_data_for_a_missing_or_own_node_is_not_routed() {
    let mut s = Scr::new(2, 3, 0, false, |_| {});
    up(&mut s);
    for (tgt, txn) in [(1u16, 9u16), (4, 10), (0, 11)] {
        let f = Flit { ch: Ch::Dat, src: 1, tgt, txn, opcode: COMP_DATA, ..Default::default() };
        s.snd(0, f);
        s.run(20);
    }
    assert!(s.log.iter().all(|e| !(e.2 && e.3.opcode == COMP_DATA)), "a CompData was routed: {:?}", s.log.iter().filter(|e| e.2 && e.3.opcode == COMP_DATA).map(|e| (e.1, e.3.tgt)).collect::<Vec<_>>());
    // and one for another RN is routed
    let f = Flit { ch: Ch::Dat, src: 1, tgt: 2, txn: 12, opcode: COMP_DATA, ..Default::default() };
    s.snd(0, f);
    s.run(20);
    assert_eq!(s.home_to(1, |f| f.opcode == COMP_DATA && f.txn == 12).len(), 1);
}

/// The DBID namespace of DVMOps starts at 0x800 (the Home hands `0x800 + counter`): write data with a TxnID below it is a plain Subordinate-bound write (DWT
/// data, `TgtID` = the Subordinate), from 0x800 on it belongs to the Miscellaneous Node and is never forwarded (defined here, E.b 8.1.1 for the data of a DVMOp).
#[test]
fn write_data_below_the_dvm_dbid_range_is_routed_and_from_it_is_not() {
    let mut s = Scr::new(2, 3, 0, false, |_| {});
    up(&mut s);
    for txn in [0x7FFu16, 0x800, 0x801] {
        let f = Flit { ch: Ch::Dat, src: 1, tgt: SN, txn, opcode: NON_COPY_BACK_WR_DATA, be: 0xFFFF_FFFF, ..Default::default() };
        s.snd(0, f);
        s.run(20);
    }
    let routed: Vec<u16> = s.home_to(3, |f| f.opcode == NON_COPY_BACK_WR_DATA).iter().map(|f| f.txn).collect();
    assert_eq!(routed, vec![0x7FF]);
}

/// Data for a tracker index that does not exist or is idle is ignored (the Home never indexes beyond its trackers or into a free one).
#[test]
fn stray_data_flits_are_ignored() {
    let mut s = Scr::new(2, 3, 0, false, |_| {});
    up(&mut s);
    for (opc, txn) in [(NON_COPY_BACK_WR_DATA, 8u16), (COPY_BACK_WR_DATA, 8), (COPY_BACK_WR_DATA, 3), (NON_COPY_BACK_WR_DATA, 3), (SNP_RESP_DATA, 3), (COPY_BACK_WR_DATA, 0x7FF)] {
        let f = Flit { ch: Ch::Dat, src: 1, tgt: HN, txn, opcode: opc, be: 0xFFFF_FFFF, ..Default::default() };
        s.snd(0, f);
        s.run(16);
    }
    assert!(s.w.errors.is_empty() && s.log.iter().all(|e| !e.2));
}

// ---------------------------------------------------------------------------------------------------------------------------------
// DVM (E.b chapter 8)

fn dvm_op_at(s: &mut Scr, l: usize, txn: u16, addr: u64, payload: u64) -> u16 {
    let f = Flit { ch: Ch::Req, src: 1 + l as u16, tgt: HN, txn, opcode: DVM_OP, addr, size: 3, ..Default::default() };
    s.snd(l, f);
    s.until(100, "DBIDResp", |s| s.inbox_of(l, |f| f.opcode == DBID_RESP && f.txn == txn).len() == 1);
    let dbid = s.inbox_of(l, |f| f.opcode == DBID_RESP && f.txn == txn)[0].dbid;
    let mut d = Flit { ch: Ch::Dat, src: 1 + l as u16, tgt: HN, txn: dbid, opcode: NON_COPY_BACK_WR_DATA, be: 0xFF, ..Default::default() };
    d.data[0] = payload;
    s.snd(l, d);
    dbid
}

fn dvm_op(s: &mut Scr, l: usize, txn: u16, ty: u64, payload: u64) -> u16 {
    dvm_op_at(s, l, txn, BASE | (ty << 11) | 0x1F0, payload)
}

fn dvm_snoops(s: &Scr, l: usize) -> Vec<Flit> {
    s.inbox_of(l, |f| f.opcode == SNP_DVM_OP)
}

/// E.b 8.2 / Table 8-8: the DVMOp type is Addr[13:11] and only type 0b100 is the Synchronization, whose Comp must follow every SnpResp; the injected fault
/// `DVM_COMP_EARLY` answers a Sync before its snoops are answered and only a Sync (the Home must tell it by exactly those three address bits). The DVM round ends
/// with the last SnpResp: one Comp, counted once, and the Home is idle only then.
#[test]
fn dvm_sync_is_type_four_in_addr_13_11_and_the_round_ends_with_the_last_snoop_response() {
    for ty in 0..8u64 {
        let mut s = Scr::new(3, 4, fault::DVM_COMP_EARLY, false, |_| {});
        s.run_to(2100);
        let txn = 7u16;
        dvm_op(&mut s, 0, txn, ty, 0x0123_4567_89AF);
        s.run(80);
        let comps = |s: &Scr| s.inbox_of(0, |f| f.opcode == COMP && f.txn == txn).len();
        assert_eq!(comps(&s), usize::from(ty == 4), "type {ty}: Comp before the snoop responses only for the injected Sync fault");
        assert!(!s.hn.idle(), "type {ty}: snoops are unanswered, the operation is in flight");
        for l in [1usize, 2] {
            let sn = dvm_snoops(&s, l);
            assert_eq!(sn.len(), 2, "two parts to RN-F {l}");
            assert_eq!(sn[0].txn, sn[1].txn);
            // E.b 8.2.2 Table 8-8 / 8-9: the two parts are what the request address and the payload make of them, Addr[0] (flit bit 3) tells them apart
            let want = dvm_ref::parts(BASE | (ty << 11) | 0x1F0, 0x0123_4567_89AF, 48);
            for f in &sn {
                let k = usize::from(f.addr >> 3 & 1 == 1);
                assert_eq!((f.addr, f.fwd_nid, f.fwd_txn), (want[k].0, want[k].1, u16::from(want[k].2)), "type {ty}: part {}", k + 1);
            }
            assert_ne!(sn[0].addr >> 3 & 1, sn[1].addr >> 3 & 1, "one part 1 and one part 2");
            let r = Flit { ch: Ch::Rsp, src: 1 + l as u16, tgt: HN, txn: sn[0].txn, opcode: SNP_RESP, ..Default::default() };
            s.snd(l, r);
            s.run(3);
        }
        s.run(30);
        assert_eq!(comps(&s), 1, "type {ty}: exactly one Comp");
        assert_eq!(s.w.stats.dvm, 1);
        assert!(s.hn.idle(), "type {ty}: the last SnpResp ends the DVM operation");
    }
}

/// A DVMOp reaches only the RN-Fs the Home forwards DVM to (`fwd_mask`), and with no other RN-F the Comp is immediate and the operation ends.
#[test]
fn dvm_goes_to_the_masked_request_nodes_only() {
    let mut s = Scr::new(3, 4, 0, false, |c| c.fwd_mask = 0b101);
    up(&mut s);
    dvm_op(&mut s, 0, 3, 0, 0x55);
    s.run(60);
    assert_eq!(dvm_snoops(&s, 1).len(), 0, "RN-F 1 is not in the mask");
    assert_eq!(dvm_snoops(&s, 2).len(), 2);
    // alone
    let mut s = Scr::new(1, 2, 0, false, |_| {});
    up(&mut s);
    dvm_op(&mut s, 0, 3, 0, 0x55);
    s.run(40);
    assert_eq!(s.inbox_of(0, |f| f.opcode == COMP && f.txn == 3).len(), 1);
    assert_eq!(s.w.stats.dvm, 1);
    assert!(s.hn.idle());
}

/// The fault `DVM_OLD_PACK` makes the first SnpDVMOp round carry the pre-fix packing exactly: part 1 = the request address with the low four bits cleared, part 2 =
/// the payload bits 47:4 with Snp.Addr[0] set, FwdNID and VMIDExt zero; the other recipient of the round and every later round carry Table 8-8.
#[test]
fn the_old_dvm_packing_fault_sends_exactly_the_pre_fix_parts_once() {
    let mut s = Scr::new(3, 4, fault::DVM_OLD_PACK, false, |_| {});
    s.run_to(2100);
    let (ty, payload) = (3u64, 0x0123_4567_89AFu64);
    // Addr[2:0] of the request are unused and may be anything but Addr[3]: the pre-fix part 1 cleared the low four bits
    let req = BASE | (ty << 11) | 0x1F7;
    dvm_op_at(&mut s, 0, 7, req, payload);
    s.run(80);
    let old: Vec<(u64, u16, u16)> = vec![(req & !0xF, 0, 0), ((payload & 0xFFFF_FFFF_FFF0) | 8, 0, 0)];
    let new = dvm_ref::parts(req, payload, 48);
    let got = |l: usize| {
        let mut v: Vec<(u64, u16, u16)> = dvm_snoops(&s, l).iter().map(|f| (f.addr, f.fwd_nid, f.fwd_txn)).collect();
        v.sort();
        v
    };
    let mut want_old = old.clone();
    want_old.sort();
    let mut want_new: Vec<(u64, u16, u16)> = new.iter().map(|p| (p.0, p.1, u16::from(p.2))).collect();
    want_new.sort();
    assert_eq!(got(1), want_old, "the first recipient of the faulty round");
    assert_eq!(got(2), want_new, "the second recipient gets Table 8-8 (the fault is injected once)");
    // the next round is clean
    for l in [1usize, 2] {
        let sn = dvm_snoops(&s, l);
        let r = Flit { ch: Ch::Rsp, src: 1 + l as u16, tgt: HN, txn: sn[0].txn, opcode: SNP_RESP, ..Default::default() };
        s.snd(l, r);
    }
    s.run(60);
    dvm_op_at(&mut s, 0, 8, req, payload);
    s.run(80);
    assert_eq!(dvm_snoops(&s, 1).len(), 4);
    let mut second: Vec<_> = dvm_snoops(&s, 1).into_iter().skip(2).map(|f| (f.addr, f.fwd_nid, f.fwd_txn)).collect();
    second.sort();
    assert_eq!(second, want_new, "the second round of the first recipient");
}

/// With the early-Comp fault the operation outlives the Comp until the last SnpResp (no second Comp).
#[test]
fn an_early_dvm_comp_is_not_repeated() {
    let mut s = Scr::new(3, 4, fault::DVM_COMP_EARLY, false, |_| {});
    s.run_to(2100);
    dvm_op(&mut s, 0, 7, 4, 0x1);
    s.run(80);
    assert_eq!(s.inbox_of(0, |f| f.opcode == COMP && f.txn == 7).len(), 1);
    for l in [1usize, 2] {
        let sn = dvm_snoops(&s, l);
        let r = Flit { ch: Ch::Rsp, src: 1 + l as u16, tgt: HN, txn: sn[0].txn, opcode: SNP_RESP, ..Default::default() };
        s.snd(l, r);
        s.run(20);
        assert_eq!(s.inbox_of(0, |f| f.opcode == COMP && f.txn == 7).len(), 1, "after the response of RN-F {l}");
    }
    assert_eq!(s.w.stats.dvm, 1);
}

// ---------------------------------------------------------------------------------------------------------------------------------
// the injected stale-data fault

fn line_b() -> Line {
    let mut l = [0u64; 8];
    for (k, x) in l.iter_mut().enumerate() {
        *x = 0xB000 + k as u64;
    }
    l
}

/// Number of ReadNoSnp the Home sent the Subordinate for itself (not a Direct Memory Transfer).
fn sn_reads(s: &Scr) -> usize {
    s.home_to(s.n_rn, |f| f.opcode == READ_NO_SNP).len()
}

/// `fault::STALE_DATA`: the dirty data a ReadUnique snoop returned is dropped and the Home reads the (stale) memory instead, also when another sharer returned a
/// clean copy (the fault drops every snoop data it holds, so the stale value reaches the Requester and the data scoreboard catches it); without the fault the
/// snoop data is used and memory is not read.
#[test]
fn the_stale_data_fault_drops_every_snoop_copy_not_only_the_dirty_one() {
    for faulty in [false, true] {
        let mut s = Scr::new(3, 4, if faulty { fault::STALE_DATA } else { 0 }, false, |_| {});
        s.run_to(2100);
        s.read(0, READ_SHARED, 1, 1, false);
        let f = s.rq(1, READ_SHARED, 2, 1, false);
        s.snd(1, f);
        s.until(100, "snoop of RN-F 0", |s| s.nsnp(0) >= 1);
        let snp = s.home_to(0, |f| f.ch == Ch::Snp)[0].clone();
        s.snp_resp(0, &snp, SNP_RESP, 0b001, 0);
        s.until(300, "RN-F 1 data", |s| s.inbox_of(1, |f| f.opcode == COMP_DATA && f.txn == 2).len() >= 2);
        s.run(12);
        let reads = sn_reads(&s);
        // RN-F 2 takes the line: RN-F 0 returns dirty data (PassDirty, now Invalid), RN-F 1 a clean copy
        let f = s.rq(2, READ_UNIQUE, 3, 1, false);
        s.snd(2, f);
        s.until(100, "snoops", |s| s.nsnp(0) >= 2 && s.nsnp(1) >= 1);
        let (s0, s1) = (s.home_to(0, |f| f.ch == Ch::Snp)[1].clone(), s.home_to(1, |f| f.ch == Ch::Snp)[0].clone());
        s.snp_data(0, &s0, SNP_RESP_DATA, 0b100, 0, &line_a(), [0, 2]);
        s.snp_data(1, &s1, SNP_RESP_DATA, 0, 0, &line_b(), [0, 2]);
        s.run(150);
        let more = sn_reads(&s) - reads;
        assert_eq!(more, usize::from(faulty), "fault {faulty}: the Home reads memory exactly when the snoop data is dropped");
    }
}

// ---------------------------------------------------------------------------------------------------------------------------------
// atomics at the Home (near) and at the Subordinate (far)

struct AtomicRun {
    far: bool,
    data: Vec<Flit>,
    comp: Vec<Flit>,
    line: Vec<u64>,
}

/// One atomic of RN-F 0 on line 1 with the given operand window (`size` log2 of the outbound bytes); the requester answers the first DBIDResp with the data; then the
/// line is read back with a ReadOnce.
fn atomic_run(seed: u64, hn_fault: u32, opc: u8, addr: u64, size: u8, payload: &[u8]) -> AtomicRun {
    let mut s = Scr::new2(2, 3, hn_fault, 0, false, |c| c.seed = seed);
    s.run_to(2100);
    let f = Flit { ch: Ch::Req, src: 1, tgt: HN, txn: 5, opcode: opc, addr, size, mem_attr: 0b0101, ..Default::default() };
    s.snd(0, f);
    s.until(300, "DBIDResp", |s| s.inbox_of(0, |f| f.opcode == DBID_RESP && f.txn == 5).len() == 1);
    let d = s.inbox_of(0, |f| f.opcode == DBID_RESP && f.txn == 5)[0].clone();
    let n_out = 1usize << size;
    let wo = (addr as usize & 63) & !(n_out - 1);
    let (beat, lane) = (wo / 32, wo % 32);
    let mut b = [0u8; 32];
    b[lane..lane + n_out].copy_from_slice(payload);
    let mut words = [0u64; 4];
    for (k, w) in words.iter_mut().enumerate() {
        *w = u64::from_le_bytes(b[8 * k..8 * k + 8].try_into().unwrap());
    }
    let fl = Flit { ch: Ch::Dat, src: 1, tgt: d.src, txn: d.dbid, opcode: NON_COPY_BACK_WR_DATA, data_id: 2 * beat as u8, be: ((1u64 << n_out) - 1) << lane, data: words, ..Default::default() };
    s.snd(0, fl);
    s.run(200);
    let far = !s.home_to(3, |f| f.opcode == opc).is_empty();
    let data = s.inbox_of(0, |f| f.opcode == COMP_DATA && f.txn == 5);
    let comp = s.inbox_of(0, |f| f.opcode == COMP && f.txn == 5);
    // read the line back
    s.read(0, READ_ONCE, 6, 1, false);
    let mut line = vec![0u64; 8];
    for f in s.inbox_of(0, |f| f.opcode == COMP_DATA && f.txn == 6) {
        let h = usize::from(f.data_id >> 1) * 4;
        line[h..h + 4].copy_from_slice(&f.data);
    }
    assert!(s.w.errors.is_empty(), "{:?}", s.w.errors);
    AtomicRun { far, data, comp, line }
}

/// E.b 2.10.5: in an AtomicCompare the Compare data is at the addressed byte location and the Swap data in the remaining half of the window. The compare value
/// matches (memory holds zeros above the low word), so the swap value must land in memory, whether the Home or the Subordinate executes it.
#[test]
fn atomic_compare_swaps_the_data_of_the_other_half_at_home_and_subordinate() {
    let (mut near, mut far) = (0, 0);
    for seed in 0..24u64 {
        // window 0..8 of line 1, addressed in its upper half (byte 4): compare = bytes 4..8 of the window, swap = bytes 0..4
        let addr = addr_of(1) + 4;
        let r = atomic_run(seed, 0, 0x39, addr, 3, &[0xDD, 0xCC, 0xBB, 0xAA, 0, 0, 0, 0]);
        assert_eq!(r.line[0], 0xAABB_CCDD_1000_0008, "seed {seed} far {}: the swap value is written next to the untouched low half", r.far);
        assert_eq!(&r.line[1..], &init_line(1)[1..]);
        if r.far {
            far += 1;
        } else {
            near += 1;
        }
        // addressed in the lower half: compare = bytes 0..4 (= 0x1000_0008 : matches), swap = bytes 4..8
        let addr = addr_of(1);
        let r = atomic_run(seed, 0, 0x39, addr, 3, &[0x08, 0x00, 0x00, 0x10, 0x11, 0x22, 0x33, 0x44]);
        assert_eq!(r.line[0], 0x4433_2211, "seed {seed} far {}: compare matched in the lower half, swap = upper half of the window", r.far);
    }
    assert!(near > 0 && far > 0, "both the near and the far execution must have been exercised ({near} near, {far} far)");
}

/// `fault::ATM_RESP`: the CompData of an atomic carries a nonzero `Resp` (an atomic's data is always Resp 0, E.b 4.2.5) from the first atomic after the fault cycle,
/// whether the Home or the Subordinate answers: the Home's own copy of the fault must act on a response it forwards.
#[test]
fn the_atomic_response_fault_acts_on_the_home_when_it_forwards_the_data() {
    let (mut near, mut far) = (0, 0);
    for seed in 0..24u64 {
        let r = atomic_run(seed, fault::ATM_RESP, 0x30, addr_of(1), 3, &[1, 0, 0, 0, 0, 0, 0, 0]);
        assert_eq!(r.data.len(), 1);
        assert_eq!(r.data[0].resp, 0b010, "seed {seed} far {}", r.far);
        if r.far {
            far += 1;
        } else {
            near += 1;
        }
    }
    assert!(near > 0 && far > 0, "{near} near, {far} far");
}

/// A far atomic's CompData from a foreign Subordinate is forwarded with the Home's own `HomeNID` (E.b 2.5.5: the Requester addresses its CompAck / the data
/// belongs to the Home's transaction), whatever the Subordinate put in it.
#[test]
fn a_far_atomic_data_leaves_the_home_with_the_home_node_id() {
    let mut far_seen = 0;
    for seed in 0..24u64 {
        let mut s = Scr::new2(2, 3, 0, 0, true, |c| c.seed = seed);
        up(&mut s);
        let f = Flit { ch: Ch::Req, src: 1, tgt: HN, txn: 5, opcode: 0x30, addr: addr_of(1), size: 3, mem_attr: 0b0101, ..Default::default() };
        s.snd(0, f);
        let (mut handled, mut saved, mut sent) = (0usize, None::<Flit>, false);
        for _ in 0..300 {
            s.step();
            while handled < s.sn_in.len() {
                let f = s.sn_in[handled].clone();
                handled += 1;
                match f.ch {
                    Ch::Req => {
                        s.fsn.send(Flit { ch: Ch::Rsp, src: SN, tgt: HN, txn: f.txn, opcode: DBID_RESP, dbid: 7, ..Default::default() });
                        saved = Some(f);
                    }
                    _ => {
                        let r = saved.clone().unwrap();
                        s.fsn.send(Flit { ch: Ch::Dat, src: SN, tgt: r.ret_nid, txn: r.ret_txn, opcode: COMP_DATA, dbid: r.txn, home_nid: 0, data_id: 0, be: 0xFF, ..Default::default() });
                    }
                }
            }
            if !sent && !s.inbox_of(0, |f| f.opcode == DBID_RESP && f.txn == 5).is_empty() {
                let d = s.inbox_of(0, |f| f.opcode == DBID_RESP && f.txn == 5)[0].clone();
                s.snd(0, Flit { ch: Ch::Dat, src: 1, tgt: d.src, txn: d.dbid, opcode: NON_COPY_BACK_WR_DATA, data_id: 0, be: 0xFF, ..Default::default() });
                sent = true;
            }
        }
        if saved.is_some() {
            far_seen += 1;
            let d = s.inbox_of(0, |f| f.opcode == COMP_DATA && f.txn == 5);
            assert_eq!(d.len(), 1, "seed {seed}");
            assert_eq!(d[0].home_nid, HN, "seed {seed}");
        }
    }
    assert!(far_seen > 0);
}

/// A CompData of the Subordinate for a node the Home does not have (TgtID beyond its Request Nodes) is dropped, not sent back onto the Subordinate link; one for an
/// existing Request Node is routed to it (defined here: `hn_sn_dat`).
#[test]
fn subordinate_data_for_a_missing_request_node_is_dropped() {
    let mut s = Scr::new2(2, 3, 0, 0, true, |_| {});
    up(&mut s);
    s.fsn.send(Flit { ch: Ch::Dat, src: SN, tgt: 4, txn: 9, opcode: COMP_DATA, dbid: 9, data_id: 0, ..Default::default() });
    s.run(30);
    assert!(s.home_to(3, |f| f.opcode == COMP_DATA).is_empty());
    s.fsn.send(Flit { ch: Ch::Dat, src: SN, tgt: 2, txn: 10, opcode: COMP_DATA, dbid: 9, data_id: 0, ..Default::default() });
    s.run(30);
    assert_eq!(s.home_to(1, |f| f.opcode == COMP_DATA && f.txn == 10).len(), 1);
    // the DBIDResp of a Direct Write-data Transfer for a missing node is dropped too (nothing queued on a channel the Subordinate link does not transmit)
    s.fsn.send(Flit { ch: Ch::Rsp, src: SN, tgt: 4, txn: 11, opcode: DBID_RESP, dbid: 3, ..Default::default() });
    s.run(30);
    assert!(s.home_to(3, |f| f.ch == Ch::Rsp).is_empty() && s.hn.idle());
}

/// Snoop data beats may arrive in either order (E.b 2.10.4: the DataIDs of a transfer are distinct and complete, not ordered): the Home waits for both halves
/// and hands the Requester the complete line.
#[test]
fn snoop_data_beats_in_reverse_order_are_assembled() {
    let mut s = Scr::new(2, 3, 0, false, |_| {});
    up(&mut s);
    s.read(0, READ_UNIQUE, 1, 1, false);
    let f = s.rq(1, READ_UNIQUE, 2, 1, false);
    s.snd(1, f);
    s.until(100, "snoop", |s| s.nsnp(0) >= 1);
    let snp = s.home_to(0, |f| f.ch == Ch::Snp)[0].clone();
    s.snp_data(0, &snp, SNP_RESP_DATA, 0b100, 0, &line_a(), [2, 0]);
    s.until(300, "RN-F 1 data", |s| s.inbox_of(1, |f| f.opcode == COMP_DATA && f.txn == 2).len() >= 2);
    let mut got = [0u64; 8];
    for f in s.inbox_of(1, |f| f.opcode == COMP_DATA && f.txn == 2) {
        let h = usize::from(f.data_id >> 1) * 4;
        got[h..h + 4].copy_from_slice(&f.data);
    }
    assert_eq!(got, line_a());
}

/// A percentage of one selects the direct transfers about once in a hundred eligible requests: over a long deterministic run each of DMT, DWT and DCT happens at
/// least once (`HnFCfg` percentages, defined here).
#[test]
#[allow(clippy::needless_range_loop)]
fn one_percent_selects_the_direct_transfers_sometimes() {
    // DMT
    let mut s = Scr::new(2, 3, 0, false, |c| c.dmt_pct = 1);
    up(&mut s);
    for k in 0..3000u16 {
        s.read(0, READ_UNIQUE, 1 + k % 4000, 1 + usize::from(k % 5), true);
        if s.w.stats.dmt > 0 {
            break;
        }
    }
    assert!(s.w.stats.dmt >= 1, "dmt_pct = 1 never selected a Direct Memory Transfer");
    // DWT
    let mut s = Scr::new(2, 3, 0, false, |c| c.dwt_pct = 1);
    up(&mut s);
    for k in 0..3000u16 {
        let txn = 1 + k % 4000;
        let f = s.rq(2, WRITE_NO_SNP_FULL, txn, 1 + usize::from(k % 5), false);
        s.snd(2, f);
        let is = move |f: &Flit| (f.opcode == DBID_RESP || f.opcode == COMP_DBID_RESP) && f.txn == txn;
        s.until(400, "write DBID", |s| s.inbox_of(2, is).len() == 1);
        let d = s.inbox_of(2, is)[0].clone();
        for id in [0u8, 2] {
            s.snd(2, Flit { ch: Ch::Dat, src: 3, tgt: d.src, txn: d.dbid, opcode: NON_COPY_BACK_WR_DATA, data_id: id, be: 0xFFFF_FFFF, ..Default::default() });
        }
        s.run(60);
        if s.w.stats.dwt > 0 {
            break;
        }
    }
    assert!(s.w.stats.dwt >= 1, "dwt_pct = 1 never selected a Direct Write-data Transfer");
    // DCT: two RN-Fs hand one line to each other with ReadShared + ExpCompAck; the previous requester answers every snoop with Invalid
    let mut s = Scr::new(2, 3, 0, false, |c| c.dct_pct = 1);
    up(&mut s);
    let mut cursor = [0usize; 2];
    for k in 0..4000u16 {
        let r = usize::from(k % 2);
        let txn = 1 + k % 4000;
        let f = s.rq(r, READ_SHARED, txn, 1, true);
        s.snd(r, f);
        for _ in 0..400 {
            s.step();
            for o in 0..2 {
                while cursor[o] < s.inbox[o].len() {
                    let f = s.inbox[o][cursor[o]].clone();
                    cursor[o] += 1;
                    if f.ch != Ch::Snp {
                        continue;
                    }
                    if f.opcode == SNP_SHARED_FWD {
                        let mut fl = data_flits(1 + o as u16, f.fwd_nid, f.fwd_txn, COMP_DATA, 0b001, f.txn, &line_a(), &[0; 8], &[0, 2], 0);
                        fl.iter_mut().for_each(|x| x.home_nid = HN);
                        fl.into_iter().for_each(|x| s.snd(o, x));
                        s.snp_resp(o, &f, SNP_RESP_FWDED, 0, 1);
                    } else {
                        s.snp_resp(o, &f, SNP_RESP, 0, 0);
                    }
                }
            }
            if s.inbox_of(r, |f| f.opcode == COMP_DATA && f.txn == txn).len() >= 2 {
                break;
            }
        }
        let d = s.inbox_of(r, |f| f.opcode == COMP_DATA && f.txn == txn)[0].clone();
        s.ack(r, d.dbid);
        s.run(20);
        if s.w.stats.dct > 0 {
            break;
        }
    }
    assert!(s.w.stats.dct >= 1, "dct_pct = 1 never selected a Direct Cache Transfer");
}

/// E.b 2.3.2 (Direct Write-data Transfer): with two writes in flight, the DBID the Subordinate hands one Requester is remembered for that Requester's
/// transaction (the Comp carries it back) and each DWT is counted once.
#[test]
fn a_direct_write_dbid_is_remembered_for_its_own_requester() {
    let mut s = Scr::new2(2, 3, 0, 0, true, |c| c.dwt_pct = 100);
    up(&mut s);
    for (l, txn, line) in [(0usize, 1u16, 1usize), (1, 2, 2)] {
        let f = s.rq(l, WRITE_NO_SNP_FULL, txn, line, false);
        s.snd(l, f);
    }
    s.until(300, "both requests at the Subordinate", |s| s.sn_in.iter().filter(|f| f.ch == Ch::Req).count() == 2);
    let reqs: Vec<Flit> = s.sn_in.iter().filter(|f| f.ch == Ch::Req).cloned().collect();
    assert!(reqs.iter().all(|f| f.snp_attr && f.opcode == WRITE_NO_SNP_FULL), "DoDWT = 1");
    assert_eq!(s.w.stats.dwt, 2);
    let r1 = reqs.iter().find(|f| f.ret_nid == 2).unwrap().clone();
    s.fsn.send(Flit { ch: Ch::Rsp, src: SN, tgt: 2, txn: r1.ret_txn, opcode: DBID_RESP, dbid: 10, ..Default::default() });
    s.until(100, "DBIDResp at RN-F 1", |s| s.inbox_of(1, |f| f.opcode == DBID_RESP && f.txn == 2).len() == 1);
    for id in [0u8, 2] {
        s.snd(1, Flit { ch: Ch::Dat, src: 2, tgt: SN, txn: 10, opcode: NON_COPY_BACK_WR_DATA, data_id: id, be: 0xFFFF_FFFF, ..Default::default() });
    }
    s.until(100, "the data at the Subordinate", |s| s.sn_in.iter().filter(|f| f.ch == Ch::Dat).count() == 2);
    s.fsn.send(Flit { ch: Ch::Rsp, src: SN, tgt: HN, txn: r1.txn, opcode: COMP, dbid: 10, ..Default::default() });
    s.until(100, "Comp at RN-F 1", |s| s.inbox_of(1, |f| f.opcode == COMP && f.txn == 2).len() == 1);
    assert_eq!(s.inbox_of(1, |f| f.opcode == COMP && f.txn == 2)[0].dbid, 10);
}

// ---------------------------------------------------------------------------------------------------------------------------------
// partial writes

fn write_ptl(s: &mut Scr, l: usize, opc: u8, txn: u16, line: usize, beat: u8, be: u64, data: [u64; 4]) {
    let f = s.rq(l, opc, txn, line, false);
    s.snd(l, f);
    let is = move |f: &Flit| (f.opcode == DBID_RESP || f.opcode == COMP_DBID_RESP) && f.txn == txn;
    s.until(400, "write DBID", |s| s.inbox_of(l, is).len() == 1);
    let d = s.inbox_of(l, is)[0].clone();
    s.snd(l, Flit { ch: Ch::Dat, src: 1 + l as u16, tgt: HN, txn: d.dbid, opcode: NON_COPY_BACK_WR_DATA, data_id: beat, be, data, ..Default::default() });
    s.run(120);
}

fn read_line(s: &mut Scr, l: usize, txn: u16, line: usize) -> (Vec<u64>, Vec<u64>) {
    s.read(l, READ_ONCE, txn, line, false);
    let (mut v, mut x) = (vec![0u64; 8], vec![9u64; 8]);
    for f in s.inbox_of(l, |f| f.opcode == COMP_DATA && f.txn == txn) {
        let h = usize::from(f.data_id >> 1) * 4;
        v[h..h + 4].copy_from_slice(&f.data);
        x[h..h + 4].copy_from_slice(&f.xd);
    }
    (v, x)
}

/// E.b 4.2.? (WriteUniquePtl): the byte enables decide which words of the line change, in either data beat: one enabled byte (BE = 0x01) of word 0 of beat 0, and
/// the second word of beat 1 (DataID 2); every other word keeps its memory value.
#[test]
fn a_partial_write_changes_exactly_the_words_with_an_enabled_byte() {
    let mut s = Scr::new(2, 3, 0, false, |_| {});
    up(&mut s);
    write_ptl(&mut s, 2, WRITE_UNIQUE_PTL, 1, 3, 0, 0x01, [0x7777, 0, 0, 0]);
    let (v, _) = read_line(&mut s, 2, 2, 3);
    let mut want = init_line(3).to_vec();
    // E.b 2.10.3: only the enabled byte (byte 0 of word 0) is written
    want[0] = (want[0] & !0xFF) | 0x77;
    assert_eq!(v, want);
    write_ptl(&mut s, 2, WRITE_UNIQUE_PTL, 3, 3, 2, 0xFF00, [0, 0x5555, 0, 0]);
    let (v, _) = read_line(&mut s, 2, 4, 3);
    want[5] = 0x5555;
    assert_eq!(v, want);
}

/// E.b 2.10.3: "a deasserted byte enable ... must not be updated in memory", and WriteNoSnpPtl to Normal memory may enable any combination of bytes, "including
/// asserting all and asserting none". The Home reads the line first and merges (it was merged into a zero line: the model bug of the mutation report).
#[test]
fn a_partial_non_snooped_write_changes_only_the_enabled_bytes() {
    let mem = init_line(4);
    let run = |txn_beat: u8, be: u64, data: [u64; 4]| -> (Vec<u64>, Vec<u64>) {
        let mut s = Scr::new(2, 3, 0, false, |_| {});
        up(&mut s);
        write_ptl(&mut s, 2, WRITE_NO_SNP_PTL, 1, 4, txn_beat, be, data);
        read_line(&mut s, 2, 2, 4)
    };
    // one enabled word, beat 0
    let (v, x) = run(0, 0x01, [0x99, 0, 0, 0]);
    let mut want = mem.to_vec();
    want[0] = (mem[0] & !0xFF) | 0x99;
    assert_eq!(v, want, "BE = 0x01: byte 0 only");
    assert_eq!(x, vec![0; 8]);
    // byte granularity inside a word, and the top byte of the beat
    let (v, _) = run(0, 0x8000_0F00, [0, 0xAAAA_BBBB_CCCC_DDDD, 0, u64::MAX]);
    let mut want = mem.to_vec();
    want[1] = (mem[1] & !0xFFFF_FFFF) | 0xCCCC_DDDD;
    want[3] = (mem[3] & !(0xFF << 56)) | (0xFF << 56);
    assert_eq!(v, want);
    // the upper beat (DataID 2) merges into words 4..8
    let (v, _) = run(2, 0xFF00, [0, 0x5555, 0, 0]);
    let mut want = mem.to_vec();
    want[5] = 0x5555;
    assert_eq!(v, want);
    // limits: no byte enabled (E.b 2.10.3 allows it) leaves memory as it was; every byte of the beat replaces its four words
    let (v, _) = run(0, 0, [1, 2, 3, 4]);
    assert_eq!(v, mem.to_vec(), "no byte enable: nothing is written, nothing is zeroed");
    let (v, _) = run(0, 0xFFFF_FFFF, [1, 2, 3, 4]);
    let mut want = mem.to_vec();
    want[..4].copy_from_slice(&[1, 2, 3, 4]);
    assert_eq!(v, want);
    // negative: another line is not touched
    let mut s = Scr::new(2, 3, 0, false, |_| {});
    up(&mut s);
    write_ptl(&mut s, 2, WRITE_NO_SNP_PTL, 1, 4, 0, 0x01, [0x99, 0, 0, 0]);
    let (v, _) = read_line(&mut s, 2, 2, 5);
    assert_eq!(v, init_line(5).to_vec());
    assert!(s.w.errors.is_empty(), "{:?}", s.w.errors);
}

/// The old behaviour (`fault::PTL_ZERO_FILL`) changes the data of the write to the Subordinate and nothing else: the Home's flits (opcodes and order) equal the
/// clean run's and no protocol flit is wrong; only a read of the line shows it (memory differs from the golden line of the scoreboard).
#[test]
fn the_old_ptl_zero_fill_changes_only_the_data_of_the_write() {
    let run = |fault: u32| {
        let mut s = Scr::new(2, 3, fault, false, |_| {});
        s.run_to(2100);
        write_ptl(&mut s, 2, WRITE_NO_SNP_PTL, 1, 4, 0, 0x01, [0x99, 0, 0, 0]);
        let (v, _) = read_line(&mut s, 2, 2, 4);
        let ops: Vec<(usize, u8)> = s.log.iter().filter(|e| e.2).map(|e| (e.1, e.3.opcode)).collect();
        (v, s.w.golden[4], ops, s.w.errors.clone())
    };
    let (good, golden, good_ops, good_err) = run(0);
    let (bad, bad_golden, bad_ops, bad_err) = run(fault::PTL_ZERO_FILL);
    let mut want = init_line(4).to_vec();
    want[0] = (want[0] & !0xFF) | 0x99;
    assert_eq!(good, want);
    assert_eq!(good, golden.to_vec(), "clean: the memory the read returns is the scoreboard's line");
    assert_eq!(bad_golden, golden, "the scoreboard line is the same in both runs");
    assert_eq!(bad, vec![0x99, 0, 0, 0, 0, 0, 0, 0], "the bug: the words the write does not enable are zero");
    assert_ne!(bad, bad_golden.to_vec(), "and the scoreboard sees it");
    assert_eq!(good_ops, bad_ops, "no flit of the protocol differs");
    assert!(good_err.is_empty(), "{good_err:?}");
    assert_eq!(bad_err.len(), 1, "the Home's check of the merged line against the golden line: {bad_err:?}");
    assert!(bad_err[0].contains("partial write 0x1c of line 4 leaves"), "{bad_err:?}");
}

// ---------------------------------------------------------------------------------------------------------------------------------
// the Subordinate's idle flag

/// `SnF::idle` is "nothing in flight": false from the request's arrival until its data has left the link (both the tracker and the link must be empty).
#[test]
fn the_subordinate_is_busy_from_its_request_until_its_data_is_gone() {
    let mut s = Scr::new(2, 3, 0, false, |_| {});
    up(&mut s);
    assert!(s.sn.as_ref().unwrap().idle());
    let f = s.rq(2, READ_NO_SNP, 1, 1, false);
    s.snd(2, f);
    let mut hist = Vec::new();
    for _ in 0..200 {
        s.step();
        hist.push((s.cyc, s.sn.as_ref().unwrap().idle()));
    }
    let t0 = s.log.iter().find(|e| e.1 == 3 && e.2 && e.3.opcode == READ_NO_SNP).unwrap().0;
    let t1 = s.log.iter().filter(|e| e.1 == 3 && !e.2 && e.3.opcode == COMP_DATA).map(|e| e.0).max().unwrap();
    for (c, idle) in hist.iter().copied() {
        if (t0..t1).contains(&c) {
            assert!(!idle, "idle at cycle {c} with the request seen at {t0} and the last data beat on the pins at {t1}");
        }
    }
    assert!(s.sn.as_ref().unwrap().idle());
}

/// Cycles from the request flit on the pins to the CompData of an atomic when its operand arrives together with the request (an early operand is legal: the
/// Requester knows the DBID it will be given only after the DBIDResp, but a Home that issues the operand with the request is a legal peer of the Subordinate too).
fn sn_atomic_latency(seed: u64) -> u64 {
    let mut sn = SnF::new(SnFCfg { n_lines: 8, seed, fault: 0 });
    let mut hm = Ep::new(&[Ch::Req, Ch::Dat], &[Ch::Rsp, Ch::Dat], 2);
    let mut w = CWorld::new(2, 8);
    let step = |sn: &mut SnF, hm: &mut Ep, w: &mut CWorld| -> (LinkOut, LinkOut) {
        let (a, b) = (hm.out.clone(), sn.out.clone());
        hm.clock(&LinkIn::from_peer(&b), false);
        sn.clock(w, true, &LinkIn::from_peer(&a));
        (a, b)
    };
    for _ in 0..40 {
        step(&mut sn, &mut hm, &mut w);
    }
    hm.send(Flit { ch: Ch::Req, src: HN, tgt: SN, txn: 3, opcode: 0x30, addr: addr_of(1), size: 3, ..Default::default() });
    hm.send(Flit { ch: Ch::Dat, src: HN, tgt: SN, txn: 0, opcode: NON_COPY_BACK_WR_DATA, data_id: 0, be: 0xFF, data: [1, 0, 0, 0], ..Default::default() });
    let (mut t_req, mut t_resp) = (0u64, 0u64);
    for c in 1..200u64 {
        let (a, b) = step(&mut sn, &mut hm, &mut w);
        if t_req == 0 && a.tx[Ch::Req as usize].v {
            t_req = c;
        }
        if t_resp == 0 && b.tx[Ch::Dat as usize].v && b.tx[Ch::Dat as usize].flit.opcode == COMP_DATA {
            t_resp = c;
        }
    }
    assert!(t_req > 0 && t_resp > t_req, "{t_req} {t_resp}");
    t_resp - t_req
}

/// The Subordinate executes an atomic `1 + below(4)` clocks after it took the request (`SnTx::delay`, defined here) and not one clock later: with the operand
/// present at once, the latency to the CompData is a constant plus that delay.
#[test]
fn a_subordinate_atomic_runs_at_its_delay_clock() {
    for seed in 0..12u64 {
        let b = amba::types::Rng::new(seed).below(4);
        let lat = sn_atomic_latency(seed);
        // 4 = the clock after the request is taken executes at `delay` (`b + 1` later), the link layer then picks the flit one clock before it drives it
        assert_eq!(lat, 4 + b, "seed {seed}");
    }
}

// ---------------------------------------------------------------------------------------------------------------------------------
// the monitor and run controller

fn ends(n: usize) -> Vec<(LinkOut, LinkOut)> {
    vec![(LinkOut::default(), LinkOut::default()); n]
}

fn put(e: &mut [(LinkOut, LinkOut)], l: usize, a_side: bool, f: Flit, v: bool) {
    let o = if a_side { &mut e[l].0 } else { &mut e[l].1 };
    let c = &mut o.tx[f.ch as usize];
    c.v = v;
    c.flit = f;
}

fn mon(cfg: impl Fn(&mut MonCfg)) -> (ChiMon, CWorld) {
    let mut c = MonCfg { n_links: 3, ops_target: 0, quiet: 100, max_cycles: 1_000_000, fault: 0, dvm_links: 0 };
    cfg(&mut c);
    (ChiMon::new(c), CWorld::new(2, 8))
}

fn tick(m: &mut ChiMon, w: &mut CWorld, e: &[(LinkOut, LinkOut)]) {
    m.clock(w, true, e, Vec::new(), true);
}

fn mreq(l: usize, opc: u8, txn: u16, line: usize, excl: bool) -> Flit {
    Flit { ch: Ch::Req, src: 1 + l as u16, tgt: HN, txn, opcode: opc, addr: addr_of(line), size: 6, excl, ..Default::default() }
}

fn mresp(l: usize, ch: Ch, opc: u8, txn: u16, resp_err: u8) -> Flit {
    Flit { ch, src: HN, tgt: 1 + l as u16, txn, opcode: opc, resp_err, ..Default::default() }
}

/// One request then its response through the monitor's pins.
fn xs_pair(m: &mut ChiMon, w: &mut CWorld, l: usize, req: Flit, rsp: Flit) {
    let mut e = ends(3);
    put(&mut e, l, true, req, true);
    tick(m, w, &e);
    let mut e = ends(3);
    put(&mut e, l, false, rsp, true);
    tick(m, w, &e);
}

/// E.b 6.2 / 6.3 (exclusive monitor scoreboard): a store or ownership request of anybody, atomics included (0x28..=0x39 and no other opcode), resets the
/// reservations of its line, so a following Exclusive CleanUnique must fail; any other opcode leaves the reservation intact.
#[test]
fn the_exclusive_scoreboard_resets_a_line_on_atomics_and_only_on_atomics() {
    for (opc, clears) in [(0x27u8, false), (0x28, true), (0x29, true), (0x38, true), (0x39, true), (0x3A, false)] {
        let (mut m, mut w) = mon(|_| {});
        xs_pair(&mut m, &mut w, 0, mreq(0, READ_CLEAN, 1, 1, true), mresp(0, Ch::Dat, COMP_DATA, 1, 1));
        xs_pair(&mut m, &mut w, 1, mreq(1, opc, 2, 1, false), mresp(1, Ch::Rsp, COMP, 2, 0));
        xs_pair(&mut m, &mut w, 0, mreq(0, CLEAN_UNIQUE, 3, 1, true), mresp(0, Ch::Rsp, COMP, 3, u8::from(!clears)));
        assert!(w.errors.is_empty(), "opcode {opc:#x}: {:?}", w.errors);
    }
}

/// Requests below the memory base and DVMOps are not memory requests; a flit is a request / response only when its valid bit is set and it is not a link flit
/// (opcode 0), and a response of any other opcode counts.
#[test]
fn the_exclusive_scoreboard_looks_only_at_valid_protocol_flits_of_memory_requests() {
    // below BASE: not tracked, so the response does not trip the monitor
    let (mut m, mut w) = mon(|_| {});
    let mut r = mreq(0, CLEAN_UNIQUE, 1, 1, true);
    r.addr = 0x1000;
    xs_pair(&mut m, &mut w, 0, r, mresp(0, Ch::Rsp, COMP, 1, 1));
    assert!(w.errors.is_empty(), "{:?}", w.errors);
    // a request flit without its valid bit is not a request
    let (mut m, mut w) = mon(|_| {});
    let mut e = ends(3);
    put(&mut e, 0, true, mreq(0, CLEAN_UNIQUE, 1, 1, true), false);
    tick(&mut m, &mut w, &e);
    let mut e = ends(3);
    put(&mut e, 0, false, mresp(0, Ch::Rsp, COMP, 1, 1), true);
    tick(&mut m, &mut w, &e);
    assert!(w.errors.is_empty(), "{:?}", w.errors);
    // a response flit without its valid bit, or a link flit (opcode 0), is not a response
    for (opc, v) in [(COMP, false), (0, true)] {
        let (mut m, mut w) = mon(|_| {});
        let mut e = ends(3);
        put(&mut e, 0, true, mreq(0, READ_CLEAN, 1, 1, true), true);
        tick(&mut m, &mut w, &e);
        let mut e = ends(3);
        put(&mut e, 0, false, mresp(0, Ch::Rsp, opc, 1, 0), v);
        tick(&mut m, &mut w, &e);
        assert!(w.errors.is_empty(), "opcode {opc} valid {v}: {:?}", w.errors);
    }
    // the first flit of the request's TxnID counts as its response whatever its opcode (1 = SnpResp / SnpRespData)
    let (mut m, mut w) = mon(|_| {});
    xs_pair(&mut m, &mut w, 0, mreq(0, READ_CLEAN, 1, 1, true), mresp(0, Ch::Dat, SNP_RESP_DATA, 1, 1));
    xs_pair(&mut m, &mut w, 0, mreq(0, CLEAN_UNIQUE, 3, 1, true), mresp(0, Ch::Rsp, COMP, 3, 1));
    assert!(w.errors.is_empty(), "{:?}", w.errors);
}

/// The atomic-return scoreboard looks at the Request Nodes' links only (the Subordinate's link is the last one) and the data scoreboard reassembles a line whose
/// beats come in either order (DataID 2 first).
#[test]
fn the_data_scoreboard_is_per_request_link_and_per_beat() {
    let (mut m, mut w) = mon(|_| {});
    w.atomic_exp.insert((2, 7), vec![1, 2, 3, 4]);
    let mut e = ends(3);
    put(&mut e, 2, false, Flit { ch: Ch::Dat, src: SN, tgt: HN, txn: 7, opcode: COMP_DATA, be: 0xF, ..Default::default() }, true);
    tick(&mut m, &mut w, &e);
    assert!(w.errors.is_empty() && w.atomic_exp.contains_key(&(2, 7)), "{:?}", w.errors);
    // beats in reverse order
    w.snaps.insert((0, 5), line_a());
    for id in [2u8, 0] {
        let h = usize::from(id >> 1) * 4;
        let mut d = [0u64; 4];
        d.copy_from_slice(&line_a()[h..h + 4]);
        let mut e = ends(3);
        put(&mut e, 0, false, Flit { ch: Ch::Dat, src: HN, tgt: 1, txn: 5, opcode: COMP_DATA, data_id: id, data: d, ..Default::default() }, true);
        tick(&mut m, &mut w, &e);
    }
    assert!(w.errors.is_empty(), "{:?}", w.errors);
    assert!(w.snaps.is_empty(), "the completed read consumed its snapshot");
}

/// `violations` is the checker's violations plus the scoreboard errors.
#[test]
fn violations_add_the_checker_and_the_scoreboard() {
    let (mut m, mut w) = mon(|_| {});
    w.error(0, "a".to_string());
    w.error(0, "b".to_string());
    assert_eq!(m.violations(&w), 2 + m.ck.violations.len());
    m.clock(&mut w, true, &ends(3), vec![amba::chi::Ev::Unknown { link: 0, what: "l0a req flitv".into() }], true);
    assert!(!m.ck.violations.is_empty());
    assert_eq!(m.violations(&w), 2 + m.ck.violations.len());
}

/// The run controller, cycle by cycle: an operation done at edge `c` is counted by the clock `c + 1` (a node never sees a decision in the edge that made it),
/// quiescing needs `ops_target` operations (equal is enough) and is announced one edge later, the quiet time counts from reset, the cycle limit ends the run with a
/// message.
#[test]
fn the_run_controller_counts_edges_exactly() {
    // ops_target 1: the operation of edge 5 is counted at clock 6
    let (mut m, mut w) = mon(|c| c.ops_target = 1);
    for c in 1..=4 {
        tick(&mut m, &mut w, &ends(3));
        assert_eq!(m.phase, Phase::Run, "clock {c}");
    }
    w.op(5);
    tick(&mut m, &mut w, &ends(3));
    assert_eq!(m.phase, Phase::Run, "clock 5 does not count the operation of edge 5");
    tick(&mut m, &mut w, &ends(3));
    assert_eq!(m.phase, Phase::Quiet, "clock 6 counts it");
    assert_eq!(w.quiesce_at, 7);
    // no operation: stays in Run
    let (mut m, mut w) = mon(|c| c.ops_target = 1);
    for _ in 0..30 {
        tick(&mut m, &mut w, &ends(3));
    }
    assert_eq!(m.phase, Phase::Run);
    // the quiet time counts from reset (no flit at all)
    let (mut m, mut w) = mon(|_| {});
    for _ in 0..99 {
        tick(&mut m, &mut w, &ends(3));
    }
    assert_eq!(m.phase, Phase::Quiet);
    tick(&mut m, &mut w, &ends(3));
    assert_eq!((m.phase, w.deact_at), (Phase::Deact, 101));
}

/// A quiet system holds no Home tracker (defined here: the run controller's census at the end of the quiet time): a tracker still held then is a leak and is
/// reported as a scoreboard error, not left to a timeout.
#[test]
fn the_run_controller_reports_a_tracker_that_is_still_held_when_the_link_went_quiet() {
    for (live, fault, leak) in [(0usize, 0u32, false), (1, 0, true), (3, 0, true), (1, fault::MISSING_COMPACK, false)] {
        let (mut m, mut w) = mon(|c| c.fault = fault);
        w.hn_live = live;
        for _ in 0..99 {
            tick(&mut m, &mut w, &ends(3));
        }
        assert!(w.errors.is_empty(), "99 quiet cycles are not yet the quiet time: {:?}", w.errors);
        tick(&mut m, &mut w, &ends(3));
        assert_eq!(w.errors.len(), usize::from(leak), "live {live}, fault {fault}: {:?}", w.errors);
        if leak {
            assert!(w.errors[0].contains(&format!("tracker leak: {live} Home tracker(s)")), "{:?}", w.errors);
        }
        assert_eq!(m.phase, if fault == 0 { Phase::Deact } else { Phase::Epilogue }, "the run still ends: the leak is reported, not waited for");
    }
    // a world that no Home has clocked holds no tracker (the census starts at 0)
    let (mut m, mut w) = mon(|_| {});
    assert_eq!(w.hn_live, 0);
    for _ in 0..100 {
        tick(&mut m, &mut w, &ends(3));
    }
    assert!(w.errors.is_empty() && m.phase == Phase::Deact, "{:?}", w.errors);
    // the fault run with the epilogue: the census is taken when the epilogue ends, and the deliberate leak of the fault is not one
    let (mut m, mut w) = mon(|c| c.fault = fault::MISSING_COMPACK);
    w.hn_live = 2;
    for _ in 0..100 {
        tick(&mut m, &mut w, &ends(3));
    }
    assert_eq!(m.phase, Phase::Epilogue);
    w.epilogue_done_at = 50;
    for _ in 0..200 {
        tick(&mut m, &mut w, &ends(3));
    }
    assert_eq!(m.phase, Phase::Deact);
    assert!(w.errors.is_empty(), "{:?}", w.errors);
}

/// The fault codes are the numbers of `+AMBA_FAULT=n` (tools/amba/run_coh.sh names them: 22 .. 28 for the DVM runs) and of `HnFCfg::fault`: a renumbered constant
/// would run another fault.
#[test]
fn the_fault_codes_are_the_numbers_of_the_plusarg() {
    let codes = [
        (fault::STALE_DATA, 1), (fault::ILLEGAL_STATE, 2), (fault::MISSING_SNOOP, 3), (fault::CREDIT_LEAK, 4), (fault::MISSING_COMPACK, 5), (fault::NO_FLITPEND, 6), (fault::RET_ON_REQ, 7),
        (fault::DIRECT_SRC, 8), (fault::ACK_TO_SRC, 9), (fault::DCT_FWD_IDS, 10), (fault::DCT_RESP_STATE, 11), (fault::DCT_DATA_IDS, 12), (fault::DWT_COMP_DBID, 13), (fault::EXCL_OKAY, 14),
        (fault::EXCL_DMT, 15), (fault::EXCL_NO_SET, 16), (fault::ATM_ALIGN, 17), (fault::ATM_RESP, 18), (fault::ATM_BE, 19), (fault::ATM_WRONG, 20), (fault::ATM_BAD_RETURN, 21),
        (fault::DVM_REQ, 22), (fault::DVM_PAYLOAD, 23), (fault::DVM_RESP_EARLY, 24), (fault::DVM_SYNC_EARLY, 25), (fault::DVM_COMP_EARLY, 26), (fault::PTL_ZERO_FILL, 27), (fault::DVM_OLD_PACK, 28),
        (fault::PREFETCH_LEAK, 29),
    ];
    for (code, want) in codes {
        assert_eq!(code, want);
    }
}

/// The fault run's epilogue (`MISSING_COMPACK`): after the quiet time the controller announces the epilogue read at the next edge and waits for it; it ends when
/// the epilogue read is done and the link has been quiet again, or after four quiet times.
#[test]
fn the_epilogue_of_the_missing_comp_ack_fault_is_timed_exactly() {
    // the epilogue read never completes: four quiet times after the epilogue starts
    let (mut m, mut w) = mon(|c| {
        c.quiet = 10;
        c.fault = fault::MISSING_COMPACK;
    });
    for _ in 0..10 {
        tick(&mut m, &mut w, &ends(3));
    }
    assert_eq!((m.phase, w.epilogue_at), (Phase::Epilogue, 11));
    for c in 11..50 {
        tick(&mut m, &mut w, &ends(3));
        assert_eq!(m.phase, Phase::Epilogue, "clock {c}");
    }
    tick(&mut m, &mut w, &ends(3));
    assert_eq!((m.phase, w.deact_at), (Phase::Deact, 51));
    // the epilogue read completed at edge 20: the controller leaves at the first clock after it where the link was quiet for a quiet time
    let (mut m, mut w) = mon(|c| {
        c.quiet = 10;
        c.fault = fault::MISSING_COMPACK;
    });
    w.epilogue_done_at = 20;
    for _ in 0..20 {
        tick(&mut m, &mut w, &ends(3));
    }
    assert_eq!(m.phase, Phase::Epilogue, "clock 20: the read finished at edge 20, not before it");
    tick(&mut m, &mut w, &ends(3));
    assert_eq!((m.phase, w.deact_at), (Phase::Deact, 22));
}

/// A run that never ends stops at `max_cycles` with its phase in the message, and is then done.
#[test]
fn the_cycle_limit_ends_a_stuck_run() {
    let (mut m, mut w) = mon(|c| {
        c.ops_target = 99;
        c.max_cycles = 30;
    });
    for c in 1..=30 {
        tick(&mut m, &mut w, &ends(3));
        assert!(!m.done() && m.stalled.is_none(), "clock {c}");
    }
    tick(&mut m, &mut w, &ends(3));
    assert!(m.done());
    assert_eq!(m.stalled.as_deref(), Some("cycle limit reached in phase Run (RN-F ops 0)"));
}

