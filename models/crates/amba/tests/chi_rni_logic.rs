// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Directed tests of the CHI request node `amba::chi_fabric::ChiRni` against a scripted Home that answers every request itself: the flits
//! the node sends (opcode, address, size, attributes, TxnID, data beats and byte enables) against a restatement of its operation mix and of
//! the layout of IHI0050 E.b (Tables 13-6, 13-8, 13-9; 2.10.4 for the DataID of a partial write), the read-back scoreboard, Request Retry, and the two injected faults.

use amba::chi::op::*;
use amba::chi::*;
use amba::chi_fabric::{ChiRni, RniCfg};
use amba::chi_link::{Ep, LinkIn, CAP};
use amba::chi_sys::{BASE, HN};
use amba::types::Rng;
use std::collections::VecDeque;

type Line = [u64; 8];

fn pattern(l: usize) -> Line {
    let mut v = [0u64; 8];
    for (w, x) in v.iter_mut().enumerate() {
        *x = 0x1000_0000 + (l * 8 + w) as u64;
    }
    v
}

#[derive(Default)]
struct Opts {
    /// corrupt the data of a read of line l (word 0 value ^= 1, or the unknown plane)
    bad_data: Vec<usize>,
    bad_xd: Vec<usize>,
    /// send the CompData beat with DataID 2 before the one with DataID 0
    reverse_beats: bool,
    /// source NodeID of the write responses (0: the Home)
    wsrc: u16,
    /// RetryAck the first `retries` requests with allow_retry and grant `grants` credits for each
    retries: usize,
    grants: usize,
    /// DBIDResp and Comp as separate responses
    split: bool,
    /// the first `retry_after` requests with allow_retry are accepted at once, the retries start with the next
    retry_after: usize,
    /// with `split`: the Comp follows the DBIDResp this many cycles later
    comp_late: u64,
}

struct Home {
    ep: Ep,
    mem: Vec<Line>,
    memx: Vec<Line>,
    o: Opts,
    reqs: Vec<Flit>,
    wdat: Vec<(Flit, usize)>,
    pending_data: Vec<(u16, usize, usize)>,
    dbid: u16,
    retried: usize,
    grant_q: VecDeque<(u64, u8)>,
    cycle: u64,
    seen_first: usize,
    req_cycles: Vec<u64>,
    retry_cycles: Vec<u64>,
    comp_cycles: Vec<u64>,
    deferred: Vec<(u64, Flit)>,
}

impl Home {
    fn new(n_lines: usize, o: Opts) -> Home {
        Home { ep: Ep::new(&[Ch::Rsp, Ch::Dat], &[Ch::Req, Ch::Rsp, Ch::Dat], 2), mem: (0..n_lines + 2).map(pattern).collect(), memx: vec![[0; 8]; n_lines + 2], o, reqs: vec![], wdat: vec![], pending_data: vec![], dbid: 100, retried: 0, grant_q: VecDeque::new(), cycle: 0, seen_first: 0, req_cycles: vec![], retry_cycles: vec![], comp_cycles: vec![], deferred: vec![] }
    }

    fn clock(&mut self, inp: &LinkIn) {
        self.cycle += 1;
        self.ep.clock(inp, false);
        while let Some((due, p)) = self.grant_q.front().copied() {
            if due > self.cycle {
                break;
            }
            self.grant_q.pop_front();
            self.ep.send(Flit { ch: Ch::Rsp, src: HN, tgt: 3, opcode: PCRD_GRANT, pcrd: p, ..Flit::default() });
        }
        let now = self.cycle;
        let due: Vec<(u64, Flit)> = self.deferred.iter().filter(|d| d.0 <= now).cloned().collect();
        self.deferred.retain(|d| d.0 > now);
        for (_, f) in due {
            self.comp_cycles.push(now);
            self.ep.send(f);
        }
        if let Some(f) = self.ep.pop(Ch::Req) {
            self.reqs.push(f.clone());
            self.req_cycles.push(self.cycle);
            let line = ((f.addr - BASE) / 64) as usize;
            if f.allow_retry {
                self.seen_first += 1;
            }
            if f.allow_retry && self.seen_first > self.o.retry_after && self.retried < self.o.retries {
                self.retried += 1;
                self.retry_cycles.push(self.cycle);
                self.ep.send(Flit { ch: Ch::Rsp, src: HN, tgt: f.src, txn: f.txn, opcode: RETRY_ACK, pcrd: 5, ..Flit::default() });
                for k in 0..self.o.grants {
                    self.grant_q.push_back((self.cycle + 6 + k as u64, 5));
                }
                return;
            }
            match f.opcode {
                READ_ONCE | READ_NO_SNP => {
                    let mut beats = [(0u8, 0usize), (2, 4)];
                    if self.o.reverse_beats {
                        beats.reverse();
                    }
                    for (id, h) in beats {
                        let mut data = [0u64; 4];
                        data.copy_from_slice(&self.mem[line][h..h + 4]);
                        let mut xd = [0u64; 4];
                        xd.copy_from_slice(&self.memx[line][h..h + 4]);
                        if self.o.bad_data.contains(&line) && h == 0 {
                            data[0] ^= 1;
                        }
                        if self.o.bad_xd.contains(&line) && h == 0 {
                            xd[0] ^= 0xFF;
                        }
                        self.ep.send(Flit { ch: Ch::Dat, src: HN, tgt: f.src, txn: f.txn, opcode: COMP_DATA, data_id: id, be: 0xFFFF_FFFF, data, xd, ..Flit::default() });
                    }
                }
                _ => {
                    let src = if self.o.wsrc == 0 { HN } else { self.o.wsrc };
                    self.dbid += 1;
                    if self.o.split {
                        self.ep.send(Flit { ch: Ch::Rsp, src, tgt: f.src, txn: f.txn, opcode: DBID_RESP, dbid: self.dbid, ..Flit::default() });
                        let comp = Flit { ch: Ch::Rsp, src: HN, tgt: f.src, txn: f.txn, opcode: COMP, ..Flit::default() };
                        if self.o.comp_late > 0 {
                            self.deferred.push((self.cycle + self.o.comp_late, comp));
                        } else {
                            self.ep.send(comp);
                        }
                    } else {
                        self.ep.send(Flit { ch: Ch::Rsp, src, tgt: f.src, txn: f.txn, opcode: COMP_DBID_RESP, dbid: self.dbid, ..Flit::default() });
                    }
                    self.pending_data.push((self.dbid, line, 0));
                }
            }
        }
        if let Some(d) = self.ep.pop(Ch::Dat) {
            let i = self.pending_data.iter().position(|p| p.0 == d.txn).expect("write data for a DBID that was handed out");
            let line = self.pending_data[i].1;
            let h = usize::from(d.data_id >> 1) * 4;
            for w in 0..4 {
                if (d.be >> (w * 8)) & 0xFF == 0xFF {
                    self.mem[line][h + w] = d.data[w];
                    self.memx[line][h + w] = d.xd[w];
                }
            }
            self.wdat.push((d.clone(), line));
        }
    }
}

struct Bench {
    rni: ChiRni,
    home: Home,
    cycle: u64,
    /// (cycle, ops_done) at which a request-channel flit with opcode 0 (a link flit) was on the pins
    link_flits: Vec<(u64, u64)>,
    first_req: Option<u64>,
}

impl Bench {
    fn new(cfg: RniCfg, o: Opts) -> Bench {
        let n = cfg.n_lines;
        Bench { rni: ChiRni::new(cfg), home: Home::new(n, o), cycle: 0, link_flits: vec![], first_req: None }
    }

    fn step(&mut self) {
        self.cycle += 1;
        let r = self.rni.out.clone();
        let h = self.home.ep.out.clone();
        self.rni.clock(true, &LinkIn::from_peer(&h));
        self.home.clock(&LinkIn::from_peer(&r));
        if self.rni.out.txlinkactivereq && self.first_req.is_none() {
            self.first_req = Some(self.cycle);
        }
        let t = &self.rni.out.tx[Ch::Req as usize];
        if t.v && t.flit.opcode == 0 {
            self.link_flits.push((self.cycle, self.rni.ops_done));
        }
    }
}

fn cfg(n_lines: usize, own_lo: usize, n_ops: u64, seed: u64) -> RniCfg {
    RniCfg { id: 3, n_lines, own_lo, n_ops, seed, issue_pct: 100, fault: 0, xdata: false }
}

#[derive(Clone, Debug, PartialEq)]
struct MOp {
    op: u8,
    line: usize,
    mask: u8,
    vals: Line,
}

/// Restatement of the operation mix of the node (`issue_pct` 100, so exactly one draw of the issue decision before every operation): 35 % ReadOnce,
/// 20 % WriteUniquePtl on a half line, 20 % WriteUniqueFull, 13 % ReadNoSnp, 12 % WriteNoSnpFull; the tokens are 0x7000_0000 + (id << 36) + 1, + 2 ...
fn mirror(c: &RniCfg, ops: usize) -> Vec<MOp> {
    let mut r = Rng::new(c.seed);
    let mut token = 0x7000_0000u64 + (u64::from(c.id) << 36);
    let mut out = Vec::new();
    let n = c.n_lines;
    for _ in 0..ops {
        let _ = r.pct(c.issue_pct);
        let pick = r.below(100);
        let mut tokens = |r: &mut Rng, mask: u8| {
            let _ = r;
            let mut v = [0u64; 8];
            for (w, x) in v.iter_mut().enumerate() {
                if mask >> w & 1 != 0 {
                    token += 1;
                    *x = token;
                }
            }
            v
        };
        let own_line = |r: &mut Rng| c.own_lo + r.below((n - c.own_lo) as u64) as usize;
        if pick < 35 {
            let line = r.below(n as u64) as usize;
            out.push(MOp { op: READ_ONCE, line, mask: 0, vals: [0; 8] });
        } else if pick < 55 {
            let line = own_line(&mut r);
            let half = if r.pct(50) { 0x0F } else { 0xF0 };
            let m = loop {
                let m = r.below(256) as u8 & r.below(256) as u8;
                if m != 0 && m != 0xFF {
                    break m;
                }
            };
            let mask = m & half;
            let mask = if mask == 0 { half & 0x11 } else { mask };
            let vals = tokens(&mut r, mask);
            out.push(MOp { op: WRITE_UNIQUE_PTL, line, mask, vals });
        } else if pick < 75 {
            let line = own_line(&mut r);
            let vals = tokens(&mut r, 0xFF);
            out.push(MOp { op: WRITE_UNIQUE_FULL, line, mask: 0xFF, vals });
        } else if pick < 88 {
            let line = n + r.below(2) as usize;
            out.push(MOp { op: READ_NO_SNP, line, mask: 0, vals: [0; 8] });
        } else {
            let line = n + r.below(2) as usize;
            let vals = tokens(&mut r, 0xFF);
            out.push(MOp { op: WRITE_NO_SNP_FULL, line, mask: 0xFF, vals });
        }
    }
    out
}

fn is_write(op: u8) -> bool {
    matches!(op, WRITE_UNIQUE_PTL | WRITE_UNIQUE_FULL | WRITE_NO_SNP_FULL)
}

fn run_ops(c: RniCfg, o: Opts, ops: usize) -> Bench {
    let mut b = Bench::new(c, o);
    for _ in 0..(ops * 60 + 2000) {
        b.step();
        if b.rni.done() {
            break;
        }
    }
    for _ in 0..20 {
        b.step();
    }
    b
}

#[test]
fn requests_and_write_data_follow_the_layout_and_the_operation_mix() {
    for (seed, xdata) in [(1u64, false), (2, false), (5, true), (11, true)] {
        let mut c = cfg(8, 5, 300, seed);
        c.xdata = xdata;
        let want = mirror(&c, 300);
        let b = run_ops(c.clone(), Opts::default(), 300);
        assert!(b.rni.done(), "seed {seed}: ops {}", b.rni.ops_done);
        assert!(b.rni.errors.is_empty(), "{:?}", b.rni.errors);
        assert_eq!(b.home.reqs.len(), 300);
        let mut dat = b.home.wdat.iter();
        let mut writes_so_far = 0u16;
        for (k, (f, w)) in b.home.reqs.iter().zip(&want).enumerate() {
            let upper = w.op == WRITE_UNIQUE_PTL && w.mask & 0xF0 != 0;
            assert_eq!((f.opcode, f.src, f.tgt), (w.op, 3, HN), "seed {seed} op {k}");
            assert_eq!(f.addr, BASE + (w.line * 64) as u64 + if upper { 0x20 } else { 0 }, "seed {seed} op {k}: address");
            assert_eq!(f.size, if w.op == WRITE_UNIQUE_PTL { 5 } else { 6 }, "op {k}: size");
            assert_eq!((f.allow_retry, f.mem_attr, f.snp_attr), (true, 0b0101, !matches!(w.op, READ_NO_SNP | WRITE_NO_SNP_FULL)), "op {k}");
            assert_eq!(f.txn, (k % 1024) as u16, "seed {seed} op {k}: TxnID counts up and wraps at 1024");
            if is_write(w.op) {
                writes_so_far += 1;
                let n_flits = if w.op == WRITE_UNIQUE_PTL { 1 } else { 2 };
                for j in 0..n_flits {
                    let (d, line) = dat.next().expect("data flit");
                    assert_eq!(*line, w.line);
                    assert_eq!((d.opcode, d.src, d.txn), (NON_COPY_BACK_WR_DATA, 3, 100 + writes_so_far), "op {k}");
                    // payload, byte enables and DataID of the beat
                    let (id, h) = if w.op == WRITE_UNIQUE_PTL { if upper { (2u8, 4usize) } else { (0, 0) } } else { ((j * 2) as u8, j * 4) };
                    assert_eq!(d.data_id, id, "op {k} beat {j}");
                    let mut be = 0u64;
                    for i in 0..4 {
                        if w.mask >> (h + i) & 1 != 0 {
                            be |= 0xFFu64 << (i * 8);
                        }
                    }
                    assert_eq!(d.be, be, "seed {seed} op {k} beat {j}: byte enables");
                    for i in 0..4 {
                        let enabled = w.mask >> (h + i) & 1 != 0;
                        let mut want_w = if enabled { w.vals[h + i] } else { 0 };
                        let mut want_x = 0u64;
                        if xdata && h + i == 2 && enabled {
                            want_w &= !0xFF;
                            want_x = 0xFF;
                        }
                        assert_eq!((d.data[i], d.xd[i]), (want_w, want_x), "seed {seed} op {k} beat {j} word {i}");
                    }
                }
            }
        }
        assert!(dat.next().is_none());
        assert!(want.iter().any(|w| w.op == WRITE_UNIQUE_PTL && w.mask & 0xF0 != 0) && want.iter().any(|w| w.op == WRITE_UNIQUE_PTL && w.mask & 0xF0 == 0), "both halves are exercised");
    }
}

#[test]
fn read_back_of_owned_and_non_snoopable_lines_is_compared_exactly() {
    let n = 8usize;
    let own_lo = 5usize;
    // only reads of a given line: a seed whose operations include reads of each class is found by the mirror
    let mut c = cfg(n, own_lo, 400, 9);
    c.issue_pct = 100;
    let want = mirror(&c, 400);
    let reads = |l: usize| want.iter().filter(|w| matches!(w.op, READ_ONCE | READ_NO_SNP) && w.line == l).count();
    for l in [0usize, 4, 5, 7, 8, 9] {
        assert!(reads(l) > 0, "line {l} is read");
    }
    // a Home that is right: every read of a line the node owns, or of the non-snoopable lines, is compared
    let b = run_ops(c.clone(), Opts::default(), 400);
    assert!(b.rni.errors.is_empty(), "{:?}", b.rni.errors);
    let compared = want.iter().filter(|w| matches!(w.op, READ_ONCE | READ_NO_SNP) && (w.line >= own_lo)).count() as u64;
    assert_eq!(b.rni.checked, compared);
    // a Home that returns wrong data for exactly one line: a report for every read of an owned / non-snoopable line, none for the others
    for bad in 0..n + 2 {
        let o = Opts { bad_data: vec![bad], ..Opts::default() };
        let b = run_ops(c.clone(), o, 400);
        let expect = if bad >= own_lo { reads(bad) } else { 0 };
        assert_eq!(b.rni.errors.len(), expect, "wrong data on line {bad}: {:?}", b.rni.errors);
        let o = Opts { bad_xd: vec![bad], ..Opts::default() };
        let b = run_ops(c.clone(), o, 400);
        assert_eq!(b.rni.errors.len(), expect, "wrong unknown plane on line {bad}: {:?}", b.rni.errors);
        if expect > 0 {
            assert!(b.rni.errors[0].contains(&format!("read of own line {bad}")), "{}", b.rni.errors[0]);
        }
    }
}

#[test]
fn a_read_completes_when_both_beats_have_arrived_in_either_order() {
    for reverse in [false, true] {
        let c = cfg(8, 5, 60, 4);
        let b = run_ops(c, Opts { reverse_beats: reverse, ..Opts::default() }, 60);
        assert!(b.rni.done());
        assert!(b.rni.errors.is_empty(), "reverse {reverse}: {:?}", b.rni.errors);
        assert_eq!(b.rni.ops_done, 60);
        assert!(b.rni.checked > 5);
    }
}

#[test]
fn the_node_runs_exactly_n_ops_and_starts_from_nothing() {
    let b = Bench::new(cfg(8, 5, 0, 1), Opts::default());
    assert!(b.rni.done(), "no operations to do");
    let b = Bench::new(cfg(8, 5, 1, 1), Opts::default());
    assert!(!b.rni.done());
    assert_eq!((b.rni.ops_done, b.rni.checked), (0, 0));
    for n in [1u64, 2, 7] {
        let b = run_ops(cfg(8, 5, n, 3), Opts::default(), n as usize);
        assert_eq!((b.rni.ops_done, b.home.reqs.len() as u64), (n, n));
        assert_eq!(b.home.reqs[0].txn, 0, "the first TxnID");
    }
    // the first transmit request: two cycles after reset
    let mut b = Bench::new(cfg(8, 5, 4, 1), Opts::default());
    for _ in 0..6 {
        b.step();
    }
    assert_eq!(b.first_req, Some(2));
}

#[test]
fn reset_returns_the_node_to_its_initial_state() {
    let c = cfg(8, 5, 20, 6);
    let mut b = Bench::new(c, Opts::default());
    for _ in 0..80 {
        b.step();
    }
    assert!(b.rni.ops_done > 0);
    b.rni.clock(false, &LinkIn::default());
    assert_eq!((b.rni.ops_done, b.rni.checked), (0, 0));
    assert!(!b.rni.done() && b.rni.errors.is_empty());
    assert!(!b.rni.out.txlinkactivereq);
}

#[test]
fn request_retry_resends_once_per_grant_with_a_new_txnid_and_the_granted_credit_type() {
    let c = cfg(8, 5, 30, 2);
    let b = run_ops(c.clone(), Opts { retries: 3, grants: 2, ..Opts::default() }, 30);
    assert!(b.rni.done(), "ops {}", b.rni.ops_done);
    assert!(b.rni.errors.is_empty(), "{:?}", b.rni.errors);
    // 3 requests were retried; every retry was granted twice, the node used one grant per RetryAck and keeps the others in credit
    let reqs = &b.home.reqs;
    let first_try: Vec<_> = reqs.iter().filter(|f| f.allow_retry).collect();
    let resent: Vec<_> = reqs.iter().filter(|f| !f.allow_retry).collect();
    assert_eq!(first_try.len(), 30);
    assert_eq!(resent.len(), 3, "one resend per RetryAck, not per grant: {:?}", resent.iter().map(|f| (f.opcode, f.txn)).collect::<Vec<_>>());
    assert!(resent.iter().all(|f| f.pcrd == 5));
    // TxnIDs are consecutive over requests and resends in the order they were sent
    for (k, f) in reqs.iter().enumerate() {
        assert_eq!(f.txn, (k % 1024) as u16, "request {k}");
    }
    // the resend repeats the request itself
    for f in &resent {
        let orig = reqs.iter().find(|g| g.allow_retry && g.addr == f.addr && g.opcode == f.opcode && g.txn < f.txn);
        assert!(orig.is_some());
    }
    // write data for a retried write goes out under the DBID of its final response
    assert!(b.home.wdat.iter().all(|(d, _)| d.txn > 100));
}

#[test]
fn split_responses_and_the_dbid_source_decide_where_the_write_data_goes() {
    for split in [false, true] {
        for wsrc in [0u16, 20] {
            let c = cfg(8, 5, 80, 8);
            let b = run_ops(c, Opts { split, wsrc, ..Opts::default() }, 80);
            assert!(b.rni.done(), "split {split} wsrc {wsrc}");
            assert!(b.rni.errors.is_empty(), "{:?}", b.rni.errors);
            let want_tgt = if wsrc == 0 { HN } else { wsrc };
            assert!(!b.home.wdat.is_empty() && b.home.wdat.iter().all(|(d, _)| d.tgt == want_tgt), "split {split} wsrc {wsrc}");
        }
    }
}

/// Seeds whose operation 19 and 20 are both writes, so that the boundaries of the fault threshold are told apart
fn seed_with_writes_at_19_and_20() -> u64 {
    (1u64..2000)
        .find(|s| {
            let c = cfg(8, 5, 30, *s);
            let w = mirror(&c, 22);
            is_write(w[19].op) && is_write(w[20].op) && !is_write(w[18].op)
        })
        .expect("a seed")
}

#[test]
fn fault_3_sends_the_write_data_of_one_direct_write_to_the_home() {
    let seed = seed_with_writes_at_19_and_20();
    let mut c = cfg(8, 5, 60, seed);
    c.fault = 3;
    let want = mirror(&c, 60);
    let b = run_ops(c, Opts { wsrc: 20, ..Opts::default() }, 60);
    assert!(b.rni.done());
    let wrong: Vec<_> = b.home.wdat.iter().enumerate().filter(|(_, (d, _))| d.tgt == HN).collect();
    assert!(!wrong.is_empty() && wrong.len() <= 2, "one write (one or two beats): {}", wrong.len());
    // which write: the first one that starts once 20 operations are done
    let first_write = (20..60).find(|k| is_write(want[*k].op)).unwrap();
    assert_eq!(first_write, 20, "the seed puts a write at operation 20");
    let writes_before = want[..first_write].iter().filter(|w| is_write(w.op)).map(|w| if w.op == WRITE_UNIQUE_PTL { 1 } else { 2 }).sum::<usize>();
    assert_eq!(wrong[0].0, writes_before, "the data flits of operation 20");
    assert_eq!(wrong.len(), if want[20].op == WRITE_UNIQUE_PTL { 1 } else { 2 });
    // every other write data flit went to the DBIDResp source
    assert_eq!(b.home.wdat.iter().filter(|(d, _)| d.tgt == 20).count() + wrong.len(), b.home.wdat.len());
    // without the fault: none
    let mut c = cfg(8, 5, 60, seed);
    c.fault = 0;
    let b = run_ops(c, Opts { wsrc: 20, ..Opts::default() }, 60);
    assert!(b.home.wdat.iter().all(|(d, _)| d.tgt == 20));
    // a Home that is the source of the DBIDResp: nothing to redirect
    let mut c = cfg(8, 5, 60, seed);
    c.fault = 3;
    let b = run_ops(c, Opts::default(), 60);
    assert!(b.home.wdat.iter().all(|(d, _)| d.tgt == HN));
}

#[test]
fn fault_1_sends_one_request_flit_more_than_the_credits_once_after_20_operations() {
    let mut c = cfg(8, 5, 80, 7);
    c.issue_pct = 30;
    c.fault = 1;
    // the flits spend the credits that nothing returns: the node stops there, as the pin monitor ends the run at LNK-1
    let b = run_ops(c, Opts::default(), 80);
    assert_eq!(b.link_flits.len() as u32, CAP + 1, "one flit more than the {CAP} credits held: {:?}", b.link_flits);
    assert!(b.link_flits.iter().all(|(_, ops)| *ops == 20), "sent when the 20th operation is done: {:?}", b.link_flits);
    let mut c = cfg(8, 5, 80, 7);
    c.issue_pct = 30;
    let b = run_ops(c, Opts::default(), 80);
    assert!(b.link_flits.iter().all(|(_, ops)| *ops == 80), "only the link flits of the shutdown at the end: {:?}", b.link_flits);
}

/// The raw random mask of the first WriteUniquePtl of a node whose first operation is one (before the zero / full rejection): a mask of all ones or of
/// 0xFE is a 1-in-65536 draw, found here by searching seeds.
fn first_raw_mask(seed: u64, n: usize, own_lo: usize) -> Option<u8> {
    let mut r = Rng::new(seed);
    let _ = r.pct(100);
    let pick = r.below(100);
    if !(35..55).contains(&pick) {
        return None;
    }
    let _ = r.below((n - own_lo) as u64);
    let _ = r.pct(50);
    Some(r.below(256) as u8 & r.below(256) as u8)
}

#[test]
fn the_random_byte_mask_of_a_partial_write_is_never_zero_and_never_full() {
    let mut found = [None, None];
    for seed in 1u64..6_000_000 {
        match first_raw_mask(seed, 8, 5) {
            Some(0xFF) if found[0].is_none() => found[0] = Some(seed),
            Some(0xFE) if found[1].is_none() => found[1] = Some(seed),
            _ => {}
        }
        if found.iter().all(Option::is_some) {
            break;
        }
    }
    for (what, seed) in ["a full mask", "mask 0xFE"].iter().zip(found) {
        let seed = seed.unwrap_or_else(|| panic!("a seed with {what}"));
        let c = cfg(8, 5, 4, seed);
        let want = mirror(&c, 4);
        assert_eq!(want[0].op, WRITE_UNIQUE_PTL);
        let b = run_ops(c, Opts::default(), 4);
        assert!(b.rni.errors.is_empty());
        let upper = want[0].mask & 0xF0 != 0;
        let be = (0..4).fold(0u64, |a, i| if want[0].mask >> (i + if upper { 4 } else { 0 }) & 1 != 0 { a | 0xFF << (8 * i) } else { a });
        assert_eq!(b.home.wdat[0].0.be, be, "{what} (seed {seed}): {:#x}", want[0].mask);
    }
}

#[test]
fn a_retried_request_is_resent_when_its_credit_arrives_and_not_before() {
    for grants in [1usize, 2] {
        let b = run_ops(cfg(8, 5, 40, 2), Opts { retries: 3, grants, retry_after: 1, ..Opts::default() }, 40);
        assert!(b.rni.done(), "grants {grants}: ops {}", b.rni.ops_done);
        assert!(b.rni.errors.is_empty(), "{:?}", b.rni.errors);
        let resent: Vec<u64> = b.home.reqs.iter().zip(&b.home.req_cycles).filter(|(f, _)| !f.allow_retry).map(|(_, c)| *c).collect();
        assert_eq!((resent.len(), b.home.retry_cycles.len()), (3, 3), "grants {grants}");
        // the turnaround of the link between RetryAck and the resend is 6 cycles; a resend that has to wait for its PCrdGrant (sent 6 cycles after the RetryAck by
        // this Home) takes 6 more. A second grant of the same PCrdType stays banked and serves the next retry at once.
        let gaps: Vec<u64> = resent.iter().zip(&b.home.retry_cycles).map(|(r, t)| r - t).collect();
        let want: Vec<u64> = if grants == 1 { vec![12, 12, 12] } else { vec![12, 6, 6] };
        assert_eq!(gaps, want, "grants {grants}: cycles from the RetryAck to the resend");
        // TxnIDs count over requests and resends alike, also when a resend takes an even one
        for (k, f) in b.home.reqs.iter().enumerate() {
            assert_eq!(f.txn, (k % 1024) as u16, "grants {grants}: request {k}");
        }
    }
}

#[test]
fn a_write_ends_with_its_completion_response() {
    let b = run_ops(cfg(8, 5, 40, 5), Opts { split: true, comp_late: 40, ..Opts::default() }, 40);
    assert!(b.rni.done());
    assert!(b.rni.errors.is_empty(), "{:?}", b.rni.errors);
    let writes: Vec<usize> = b.home.reqs.iter().enumerate().filter(|(_, f)| is_write(f.opcode)).map(|(i, _)| i).collect();
    assert_eq!(writes.len(), b.home.comp_cycles.len());
    assert!(writes.len() > 5);
    for (j, comp) in writes.iter().zip(&b.home.comp_cycles) {
        if let Some(next) = b.home.req_cycles.get(j + 1) {
            assert!(next > comp, "the request after write {j} came at {next}, before its Comp at {comp}");
        }
    }
}

/// The draw of the half-line choice of the first WriteUniquePtl of a node whose first operation is one.
fn first_half_draw(seed: u64, n: usize, own_lo: usize) -> Option<u64> {
    let mut r = Rng::new(seed);
    let _ = r.pct(100);
    let pick = r.below(100);
    if !(35..55).contains(&pick) {
        return None;
    }
    let _ = r.below((n - own_lo) as u64);
    Some(r.below(100))
}

#[test]
fn the_half_line_of_a_partial_write_is_chosen_at_fifty_percent() {
    let seed = (1u64..2_000_000).find(|s| first_half_draw(*s, 8, 5) == Some(49)).expect("a seed");
    let c = cfg(8, 5, 4, seed);
    let want = mirror(&c, 4);
    assert_eq!(want[0].op, WRITE_UNIQUE_PTL);
    assert_eq!(want[0].mask & 0xF0, 0, "a draw of 49 chooses the lower half");
    let b = run_ops(c, Opts::default(), 4);
    assert_eq!(b.home.reqs[0].addr, BASE + (want[0].line * 64) as u64);
    assert_eq!(b.home.wdat[0].0.data_id, 0);
}

/// Number of draws of the issue decision until the first success at `pct` percent.
fn draws_until_issue(seed: u64, pct: u32) -> u64 {
    let mut r = Rng::new(seed);
    let mut k = 1;
    while !r.pct(pct) {
        k += 1;
    }
    k
}

#[test]
fn the_node_draws_its_issue_decision_only_while_the_link_is_up() {
    let seed = (1u64..10_000).find(|s| draws_until_issue(*s, 10) >= 6).expect("a seed");
    let k = draws_until_issue(seed, 10);
    let first = |pct: u32, seed: u64| {
        let mut c = cfg(8, 5, 1, seed);
        c.issue_pct = pct;
        let b = run_ops(c, Opts::default(), 1);
        b.home.req_cycles[0]
    };
    let base = first(100, seed);
    assert_eq!(first(10, seed), base + k - 1, "the first operation is issued at the k-th cycle with the link up ({k} draws)");
}

#[test]
fn the_link_is_shut_down_when_the_node_is_done_and_holds_every_credit() {
    let mut b = Bench::new(cfg(8, 5, 12, 3), Opts::default());
    for _ in 0..3000 {
        b.step();
        if b.rni.done() {
            break;
        }
    }
    assert!(b.rni.done());
    assert!(b.rni.out.txlinkactivereq, "the link is still up when the last operation ends");
    for _ in 0..200 {
        b.step();
    }
    assert!(!b.rni.out.txlinkactivereq, "the transmit direction was shut down");
    assert!(b.link_flits.len() as u32 >= CAP, "every held credit was returned with a link flit: {}", b.link_flits.len());
}
