// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! cohmut group B: tests written against the survivors of `tools/mutate/logic.py` on `chi_sys.rs` (transaction-level CHI system), `chi_link.rs`
//! (link layer) and `chi_pin.rs` (flit packing).
//!
//! The oracles are the CHI link rules (IHI0050 E.b chapter 14: one L-credit per consumed flit, `CAP` initial credits, flits only in RUN, every credit
//! returned with link flits at shutdown, a flit never sent without a credit), the memory semantics of the protocol (what a write puts in memory a read
//! returns) and the documented behaviour of the model's pin interface (`ext_*`): wherever a value is only "defined here" the test says so.
#![allow(clippy::too_many_arguments)]

use amba::chi::op::*;
use amba::chi::{Ch, Dir, Ev, Flit, St, Why};
use amba::chi_link::{Ep, LinkIn, LinkOut, PinMon};
use amba::chi_sys::*;
use std::collections::VecDeque;

// =================================================================================================================================
// chi_link.rs
// =================================================================================================================================

struct Pair {
    a: Ep,
    b: Ep,
    mon: PinMon,
    cyc: u64,
    deact_a: bool,
}

impl Pair {
    fn new() -> Pair {
        Pair { a: Ep::new(&[Ch::Req, Ch::Dat], &[Ch::Rsp, Ch::Dat], 1), b: Ep::new(&[Ch::Rsp, Ch::Dat], &[Ch::Req, Ch::Dat], 1), mon: PinMon::default(), cyc: 0, deact_a: false }
    }
    fn step(&mut self) {
        self.cyc += 1;
        let (ao, bo) = (self.a.out.clone(), self.b.out.clone());
        let _ = self.mon.events(0, &ao, &bo);
        let (ia, ib) = (LinkIn::from_peer(&bo), LinkIn::from_peer(&ao));
        self.a.clock(&ia, self.deact_a);
        self.b.clock(&ib, false);
    }
    fn run(&mut self, n: usize) {
        for _ in 0..n {
            self.step();
        }
    }
}

fn req(txn: u16) -> Flit {
    Flit { ch: Ch::Req, opcode: 1, txn, src: 1, tgt: 0, ..Default::default() }
}

/// E.b 14.? shutdown: the transmitter returns every credit it holds with link flits and drops the request only when nothing is queued: a channel whose
/// queue still holds a protocol flit that cannot be sent (no credit) keeps the link up, even if its credit count is zero.
#[test]
fn shutdown_does_not_drop_the_request_while_a_protocol_flit_is_queued_without_a_credit() {
    let mut p = Pair::new();
    p.run(30);
    assert!(p.a.up());
    for t in 0..6 {
        p.a.send(req(t));
    }
    p.run(20);
    // CAP = 4 flits left, the receiver consumed none: A holds no credit and two flits in its queue
    assert_eq!(p.a.credits(Ch::Req), 0);
    assert!(!p.a.drained(Ch::Req));
    p.deact_a = true;
    p.run(60);
    assert!(!p.a.stopped(), "two protocol flits are still queued: the shutdown must wait");
    assert!(p.a.out.txlinkactivereq, "the request stays up");
    // the receiver consumes them one by one: the credits come back, the flits go, then the link flits, then the request drops
    let mut got = 0;
    for _ in 0..400 {
        while p.b.pop(Ch::Req).is_some() {
            got += 1;
        }
        p.step();
        if p.a.stopped() {
            break;
        }
    }
    assert_eq!(got, 6, "every protocol flit was delivered before the shutdown");
    assert!(p.a.stopped());
    assert!(!p.a.out.txlinkactivereq);
}

fn lo(a_req: bool, b_ack: bool, b_req: bool, a_ack: bool) -> (LinkOut, LinkOut) {
    (LinkOut { txlinkactivereq: a_req, rxlinkactiveack: a_ack, ..Default::default() }, LinkOut { txlinkactivereq: b_req, rxlinkactiveack: b_ack, ..Default::default() })
}

fn feed(m: &mut PinMon, states: &[(bool, bool, bool, bool)]) {
    for &(a_req, b_ack, b_req, a_ack) in states {
        let (a, b) = lo(a_req, b_ack, b_req, a_ack);
        m.events(0, &a, &b);
    }
}

/// `stopped_after_run`: both directions went through (REQ, ACK) = (1, 1) and are in STOP again. The pin states are driven directly, in the orders the
/// handshake can take (E.b 14.2: REQ and ACK change in separate cycles on a real link, but a monitor must classify any sequence it is shown).
#[test]
fn stopped_after_run_needs_the_run_state_itself_not_a_neighbour() {
    // straight from STOP to RUN and back, both directions: no intermediate state is ever shown
    let mut m = PinMon::default();
    feed(&mut m, &[(false, false, false, false), (true, true, true, true), (false, false, false, false)]);
    assert!(m.stopped_after_run(), "RUN was visited by both directions");
    // only the request half of RUN (1, 0) in both directions, then back to STOP: RUN was never reached
    let mut m = PinMon::default();
    feed(&mut m, &[(true, false, true, false), (false, false, false, false)]);
    assert!(!m.stopped_after_run(), "(1, 0) is not RUN");
    // RUN in one direction only
    let mut m = PinMon::default();
    feed(&mut m, &[(true, true, true, false), (false, false, true, false)]);
    assert!(!m.stopped_after_run(), "the other direction is not back in STOP / never ran");
    // (0, 1): the acknowledge of a request that was already withdrawn, never RUN
    let mut m = PinMon::default();
    feed(&mut m, &[(false, true, false, true), (false, false, false, false)]);
    assert!(!m.stopped_after_run(), "(0, 1) is not RUN");
    // both directions up and still up: not stopped
    let mut m = PinMon::default();
    feed(&mut m, &[(true, true, true, true)]);
    assert!(!m.stopped_after_run());
}

// =================================================================================================================================
// chi_sys.rs: the pin interface of the RN-I (ext_*), scripted from the pins
// =================================================================================================================================

/// The RN-I as the pins see it: it drives flits (one per channel per cycle, one L-credit each), counts the credit pulses the Home gives it, hands the
/// Home credits for the flits it consumed.
struct Pins {
    s: ChiSystem,
    cyc: u64,
    out: Vec<(u64, Flit)>,
    pulses: [u32; 4],
    credits: [u32; 4],
    txq: [VecDeque<Flit>; 4],
    drain: bool,
    auto: bool,
    dumps: Vec<String>,
}

impl Pins {
    fn with(cfg: ChiSysCfg) -> Pins {
        let mut cfg = cfg;
        cfg.ext_rni = true;
        let mut s = ChiSystem::new(cfg);
        s.activate_internal();
        s.ext_run();
        Pins { s, cyc: 0, out: Vec::new(), pulses: [0; 4], credits: [0; 4], txq: Default::default(), drain: true, auto: true, dumps: Vec::new() }
    }
    /// n_rnf RN-Fs (idle unless `issue_pct`), no Request Retry by chance.
    fn new(n_rnf: usize, n_lines: usize, seed: u64, issue_pct: u32) -> Pins {
        let mut cfg = ChiSysCfg::new(n_rnf, true, n_lines, seed);
        cfg.retry_pct = 0;
        cfg.issue_pct = issue_pct;
        Pins::with(cfg)
    }
    fn grant(&mut self, ch: Ch, n: u32) {
        for _ in 0..n {
            self.s.ext_credit(ch);
        }
    }
    /// The RN-I's receive credits: CAP per channel it receives.
    fn grant_rx(&mut self) {
        for ch in [Ch::Rsp, Ch::Snp, Ch::Dat] {
            self.grant(ch, CAP);
        }
    }
    fn cycle(&mut self) {
        self.s.step();
        self.cyc += 1;
        if self.drain {
            for (c, f) in self.s.ext_flit_out().into_iter().enumerate() {
                if let Some(f) = f {
                    if self.auto && f.opcode != 0 {
                        self.s.ext_credit(Ch::ALL[c]);
                    }
                    self.out.push((self.cyc, f));
                }
            }
        }
        for (c, p) in self.s.ext_lcrd().into_iter().enumerate() {
            if p {
                self.pulses[c] += 1;
                self.credits[c] += 1;
            }
        }
        for c in [Ch::Req, Ch::Rsp, Ch::Dat] {
            let c = c as usize;
            if self.credits[c] > 0 {
                if let Some(f) = self.txq[c].pop_front() {
                    self.credits[c] -= 1;
                    self.s.ext_flit_in(f);
                }
            }
        }
    }
    fn run(&mut self, n: usize) {
        for _ in 0..n {
            self.cycle();
        }
    }
    fn send(&mut self, f: Flit) {
        self.txq[f.ch as usize].push_back(f);
    }
    fn of(&self, ch: Ch, op: u8) -> Vec<&Flit> {
        self.out.iter().map(|(_, f)| f).filter(|f| f.ch == ch && f.opcode == op).collect()
    }
    fn count(&self, ch: Ch) -> usize {
        self.out.iter().filter(|(_, f)| f.ch == ch).count()
    }
}

fn addr(line: usize) -> u64 {
    BASE + (line * 64) as u64
}

fn rq(op: u8, txn: u16, line: usize) -> Flit {
    let nosnp = matches!(op, READ_NO_SNP | WRITE_NO_SNP_FULL | WRITE_NO_SNP_PTL);
    Flit { ch: Ch::Req, src: 1, tgt: HN, txn, opcode: op, addr: addr(line), size: if matches!(op, WRITE_UNIQUE_PTL | WRITE_NO_SNP_PTL) { 5 } else { 6 }, allow_retry: true, mem_attr: 0b0101, snp_attr: !nosnp, ..Default::default() }
}

fn wdata(dbid: u16, beat: u8, data: [u64; 4], be: u64) -> Flit {
    Flit { ch: Ch::Dat, src: 1, tgt: HN, txn: dbid, opcode: NON_COPY_BACK_WR_DATA, data_id: beat, be, data, ..Default::default() }
}

const FULLBE: u64 = 0xFFFF_FFFF;

/// The initial memory image (defined here: `chi_sys.rs` `ChiSystem::new`).
fn mem_word(line: usize, w: usize) -> u64 {
    0x1000_0000 + (line * WORDS + w) as u64
}

fn mem_line(line: usize) -> [u64; WORDS] {
    let mut v = [0; WORDS];
    for (w, x) in v.iter_mut().enumerate() {
        *x = mem_word(line, w);
    }
    v
}

/// The two data beats of a CompData in the output of the pins, by transaction.
fn comp_data(p: &Pins, txn: u16) -> Option<[u64; 8]> {
    let beats: Vec<&Flit> = p.of(Ch::Dat, COMP_DATA).into_iter().filter(|f| f.txn == txn).collect();
    if beats.len() != 2 {
        return None;
    }
    let mut d = [0u64; 8];
    for f in beats {
        let h = usize::from(f.data_id >> 1) * 4;
        d[h..h + 4].copy_from_slice(&f.data);
    }
    Some(d)
}

/// L-credit accounting at the pins (E.b 14: CAP credits when the direction reaches RUN, one more per consumed flit; one pulse per channel per cycle),
/// and the flit count of the whole system: every flit is counted once.
#[test]
fn the_home_gives_cap_credits_plus_one_per_consumed_request_and_counts_every_flit_once() {
    let mut p = Pins::new(0, 4, 7, 0);
    p.grant_rx();
    p.run(20);
    // the RN-I transmits REQ, RSP and DAT: CAP credits each, none for SNP; nothing else yet
    assert_eq!(p.pulses, [CAP, CAP, 0, CAP]);
    assert_eq!(p.s.stats.flits, 0);
    for t in 0..6u16 {
        p.send(rq(READ_ONCE, 0x40 + t, usize::from(t) % 4));
    }
    p.run(600);
    for t in 0..6u16 {
        assert!(comp_data(&p, 0x40 + t).is_some(), "read {t} returned two CompData beats");
    }
    assert_eq!(p.count(Ch::Dat), 12);
    assert_eq!(p.count(Ch::Rsp) + p.count(Ch::Req) + p.count(Ch::Snp), 0, "a read of an uncached line is answered by data only");
    // one credit per consumed request on top of the initial ones; nothing more, nothing less
    assert_eq!(p.pulses, [CAP + 6, CAP, 0, CAP]);
    assert!(p.s.errors.is_empty(), "{:?}", p.s.errors);
    // every read is 1 ReadNoSnp + 2 CompData on the Home - Subordinate link and 2 CompData to the RN-I
    assert_eq!(p.s.stats.flits, 6 * (1 + 2 + 2));
    assert!(p.s.quiet());
}

/// The Home spends a credit per flit and none that it does not hold: with CAP - 1 credits for DAT it delivers exactly that many beats and keeps the rest
/// queued until another credit arrives (E.b 14: a transmitter may only send with a credit).
#[test]
fn the_home_sends_exactly_as_many_flits_as_the_rn_i_gave_it_credits_for() {
    let mut p = Pins::new(0, 4, 8, 0);
    p.auto = false;
    p.grant(Ch::Dat, 3);
    p.run(10);
    p.send(rq(READ_ONCE, 0x50, 0));
    p.send(rq(READ_ONCE, 0x51, 1));
    p.run(300);
    assert_eq!(p.count(Ch::Dat), 3, "two reads = four beats, three credits");
    assert!(!p.s.quiet(), "the fourth beat is still queued");
    assert!(!p.s.ext_return_credits(), "a queued flit keeps the pin link busy");
    // no credit appears by itself
    p.run(200);
    assert_eq!(p.count(Ch::Dat), 3);
    // one credit releases exactly one flit
    p.grant(Ch::Dat, 1);
    p.run(10);
    assert_eq!(p.count(Ch::Dat), 4);
    p.run(100);
    assert_eq!(p.count(Ch::Dat), 4);
    // a new read cannot send anything without credit
    p.send(rq(READ_ONCE, 0x52, 2));
    p.run(200);
    assert_eq!(p.count(Ch::Dat), 4);
    p.grant(Ch::Dat, 2);
    p.run(50);
    assert_eq!(p.count(Ch::Dat), 6);
    assert!(p.s.errors.is_empty(), "{:?}", p.s.errors);
}

/// Shutdown of the pin link, Home to RN-I direction: one link flit (opcode 0) per credit still held, one per channel per cycle, REQ / SNP excluded, and
/// `ext_return_credits` is true only once nothing is left.
#[test]
fn the_pin_link_shutdown_returns_every_held_credit_with_one_link_flit_per_channel_per_cycle() {
    let mut p = Pins::new(0, 4, 9, 0);
    p.grant_rx();
    p.send(rq(READ_ONCE, 0x60, 0));
    p.run(200);
    assert!(p.s.quiet());
    p.out.clear();
    let mut n = 0;
    while !p.s.ext_return_credits() {
        p.cycle();
        n += 1;
        assert!(n < 100);
        let now = p.cyc;
        for ch in [Ch::Rsp, Ch::Dat] {
            assert!(p.out.iter().filter(|(c, f)| *c == now && f.ch == ch).count() <= 1, "one link flit per channel per cycle");
        }
    }
    assert_eq!(n, CAP as usize, "CAP credits, one flit per cycle");
    assert!(p.out.iter().all(|(_, f)| f.opcode == 0), "only link flits: {:?}", p.out);
    assert_eq!(p.of(Ch::Rsp, 0).len(), CAP as usize);
    assert_eq!(p.of(Ch::Dat, 0).len(), CAP as usize);
    assert_eq!(p.count(Ch::Req) + p.count(Ch::Snp), 0);
    // nothing left: it stays done
    assert!(p.s.ext_return_credits());
    // a link without an RN-I has nothing to return
    let mut q = ChiSystem::new(ChiSysCfg::new(1, true, 2, 1));
    assert!(q.ext_return_credits());
    q.ext_stop();
    q.ext_run();
    assert!(q.ext_return_credits());
}

/// `ext_return_credits` says "left" for every one of the reasons it lists, each on its own.
#[test]
fn ext_return_credits_is_false_while_any_one_thing_is_still_pending() {
    // nothing at all: done at once
    let mut s = Pins::new(0, 2, 1, 0).s;
    assert!(s.ext_return_credits());
    // a credit pulse of the RN-I that the Home has not yet taken up (`ext_lcrd_in`)
    let mut s = Pins::new(0, 2, 1, 0).s;
    s.ext_credit(Ch::Rsp);
    assert!(!s.ext_return_credits(), "an unprocessed RN-I credit");
    // the same credit one cycle later: counted as new, not yet usable (`newc`)
    let mut s = Pins::new(0, 2, 1, 0).s;
    s.ext_credit(Ch::Rsp);
    s.step();
    assert!(!s.ext_return_credits(), "a credit received this cycle");
    // a flit that waits for a credit (`q`): data queued, no DAT credit, RSP side empty
    let mut p = Pins::new(0, 2, 2, 0);
    p.auto = false;
    p.send(rq(READ_ONCE, 0x70, 0));
    p.run(100);
    for _ in 0..4 {
        assert!(!p.s.ext_return_credits(), "a queued CompData");
        p.cycle();
    }
    // a flit that has left the Home but was not taken by the RN-I (`ext_out`)
    let mut p = Pins::new(0, 2, 3, 0);
    p.drain = false;
    p.auto = false;
    p.grant(Ch::Rsp, 1);
    p.send(rq(WRITE_UNIQUE_FULL, 0x71, 1));
    p.run(100);
    assert!(!p.s.ext_return_credits(), "a response waits in the output");
    assert!(!p.s.quiet());
    let drained = p.s.ext_flit_out();
    assert!(drained[Ch::Rsp as usize].is_some(), "the response was in the output");
}

/// `quiet` = the system is idle and nothing is waiting in the pin output.
#[test]
fn quiet_needs_both_an_idle_system_and_an_empty_pin_output() {
    let mut p = Pins::new(0, 2, 4, 0);
    p.grant_rx();
    p.run(20);
    assert!(p.s.quiet());
    // a request in flight: the system is busy while the pin output is still empty
    p.send(rq(READ_ONCE, 0x80, 0));
    p.run(4);
    assert!(p.s.ext_flit_out().iter().all(Option::is_none));
    assert!(!p.s.quiet(), "busy, nothing at the pins yet");
    // the reply is complete but nobody takes it from the pins
    p.drain = false;
    p.run(100);
    assert!(!p.s.quiet(), "idle, but flits wait at the pins");
    while p.s.ext_flit_out().iter().any(Option::is_some) {
        p.s.step();
    }
    p.run(10);
    assert!(p.s.quiet());
}

/// Link flits (opcode 0) are not protocol content and are dropped at the pins; every other opcode of the RN-I reaches the Home (E.b 13.2: opcode 0 of
/// a REQ is `ReqLCrdReturn`, opcode 1 is `ReadShared`).
#[test]
fn a_link_flit_is_dropped_and_a_protocol_flit_of_opcode_one_reaches_the_home() {
    let mut p = Pins::new(0, 2, 5, 0);
    p.grant_rx();
    p.run(10);
    // the RN-I returns a credit with a link flit: nothing happens, no credit is handed back for it
    p.s.ext_flit_in(Flit { ch: Ch::Req, opcode: 0, ..Default::default() });
    p.s.ext_flit_in(Flit { ch: Ch::Rsp, opcode: 0, ..Default::default() });
    p.s.ext_flit_in(Flit { ch: Ch::Dat, opcode: 0, ..Default::default() });
    p.run(50);
    assert!(p.s.quiet());
    assert_eq!(p.pulses, [CAP, CAP, 0, CAP], "no credit comes back for a link flit");
    assert!(p.s.errors.is_empty());
    assert!(!p.s.dump().contains("hn0:"), "no request was started: {}", p.s.dump());
    // ReadShared (opcode 1) is a request like any other
    p.send(rq(READ_SHARED, 0x90, 1));
    p.run(200);
    assert!(comp_data(&p, 0x90).is_some(), "ReadShared answered with two CompData beats");
    assert_eq!(p.pulses[Ch::Req as usize], CAP + 1);
    // and a system without an RN-I at the pins drops what is driven at it
    let mut q = ChiSystem::new(ChiSysCfg::new(1, true, 2, 3));
    q.ext_flit_in(rq(READ_SHARED, 0x91, 0));
    q.ext_run();
    for _ in 0..50 {
        q.step();
    }
    assert!(q.ext_flit_out().iter().all(Option::is_none));
}

/// After `ext_stop` the pin link is down: the Home neither delivers flits nor hands out credits.
#[test]
fn nothing_crosses_the_pin_link_after_ext_stop() {
    let mut p = Pins::new(0, 2, 6, 0);
    p.grant_rx();
    p.run(20);
    p.s.ext_stop();
    p.s.ext_flit_in(rq(READ_ONCE, 0xA0, 0));
    p.run(200);
    assert!(p.out.is_empty(), "no flit while the link is down: {:?}", p.out);
    assert_eq!(p.pulses, [CAP, CAP, 0, CAP], "no credit pulse for the request consumed while the link was down");
}

/// Before `ext_run` the pin link is down too (`activate_internal` leaves it alone), and `ext_run` brings it up with `CAP` credits on REQ / RSP / DAT.
#[test]
fn activate_internal_leaves_the_pin_link_down_until_ext_run() {
    let cfg = ChiSysCfg::new(1, true, 2, 4);
    let mut cfg = cfg;
    cfg.ext_rni = true;
    let mut s = ChiSystem::new(cfg);
    s.trace = true;
    s.activate_internal();
    let mut pulses = [0u32; 4];
    for _ in 0..30 {
        s.step();
        for (c, p) in s.ext_lcrd().into_iter().enumerate() {
            pulses[c] += u32::from(p);
        }
    }
    assert_eq!(pulses, [0; 4], "no credit before ext_run");
    // the checker events of the pin link are the pin monitor's: the model shows none for link 1 (the RN-I)
    assert!(!s.log.iter().any(|l| l.contains("Active { link: 1,")), "{:?}", s.log.iter().filter(|l| l.contains("Active")).collect::<Vec<_>>());
    assert!(s.log.iter().any(|l| l.contains("Active { link: 0,")));
    assert!(s.log.iter().any(|l| l.contains("Active { link: 2,")));
    s.ext_run();
    for _ in 0..30 {
        s.step();
        for (c, p) in s.ext_lcrd().into_iter().enumerate() {
            pulses[c] += u32::from(p);
        }
    }
    assert_eq!(pulses, [CAP, CAP, 0, CAP]);
}

/// `run` brings every link up, the pin link included (`activate` = all links), and ends with every internal link stopped and drained.
#[test]
fn run_activates_the_pin_link_too_and_leaves_a_drained_stopped_system() {
    let mut cfg = ChiSysCfg::new(2, true, 3, 11);
    cfg.ext_rni = true;
    let mut s = ChiSystem::new(cfg);
    s.trace = true;
    s.run(40, 100_000);
    assert!(s.log.iter().any(|l| l.contains("Active { link: 2, dir: AtoB, req: true, ack: false }")), "the pin link (link 2) was activated by run()");
    assert!(s.errors.is_empty(), "{:?}", s.errors);
    // a fault-free run of the internal system
    let mut t = ChiSystem::new(ChiSysCfg::new(2, true, 3, 12));
    t.run(300, 200_000);
    assert!(t.errors.is_empty() && t.ck.violations.is_empty(), "{:?} {:?}", t.errors, t.ck.violations.iter().take(2).map(|v| v.to_string()).collect::<Vec<_>>());
    // nothing is left anywhere: every credit was returned with link flits, none is queued
    assert!(t.quiet(), "{}", t.dump());
    // E.b 14: no flit crosses a link in STOP
    let flits = t.stats.flits;
    t.set_quiesce(false);
    for _ in 0..400 {
        t.step();
    }
    assert_eq!(t.stats.flits, flits, "links are down: nothing is sent");
}

/// The scoreboard keeps at most 50 messages.
#[test]
fn the_error_list_is_capped_at_fifty_messages() {
    let mut cfg = ChiSysCfg::new(0, true, 2, 1);
    cfg.ext_rni = true;
    let mut s = ChiSystem::new(cfg);
    for i in 0..49u16 {
        s.ext_check_read(i, &[0; 8]);
        assert_eq!(s.errors.len(), usize::from(i) + 1);
    }
    s.ext_check_read(49, &[0; 8]);
    assert_eq!(s.errors.len(), 50, "the fiftieth message is kept");
    for i in 50..70u16 {
        s.ext_check_read(i, &[0; 8]);
    }
    assert_eq!(s.errors.len(), 50, "and no more");
    assert!(s.errors[49].starts_with("cycle 0: rn-i (pins) data for txn 49 without a Home snapshot"), "{}", s.errors[49]);
}

/// `fault_consumed`: a fault was configured, is no longer armed, and the warm-up (2000 cycles) is over.
#[test]
fn fault_consumed_needs_a_configured_fault_that_is_not_armed_after_cycle_2000() {
    // configured, never armed: consumed exactly from cycle 2001 on
    let mut cfg = ChiSysCfg::new(1, false, 1, 1);
    cfg.issue_pct = 0;
    cfg.fault = Some(ChiFault::MissingSnoop);
    let mut s = ChiSystem::new(cfg.clone());
    for _ in 0..2000 {
        assert!(!s.fault_consumed());
        s.step();
    }
    assert_eq!(s.now, 2000);
    assert!(!s.fault_consumed(), "cycle 2000 is still warm-up");
    s.step();
    assert!(s.fault_consumed(), "cycle 2001");
    // armed and not yet applied: not consumed, however late
    let mut s = ChiSystem::new(cfg);
    s.arm_faults();
    for _ in 0..2100 {
        s.step();
    }
    assert!(!s.fault_consumed(), "an armed fault that found nothing to corrupt is not consumed");
    // no fault configured: never consumed, and arming it is a no-op
    let mut cfg = ChiSysCfg::new(1, false, 1, 1);
    cfg.issue_pct = 0;
    let mut s = ChiSystem::new(cfg);
    s.arm_faults();
    for _ in 0..2100 {
        s.step();
    }
    assert!(!s.fault_consumed());
}

// =================================================================================================================================
// the Home's tracker table: capacity 8, Request Retry, PCrdGrant / PCrdReturn accounting
// =================================================================================================================================

/// The DBID of the response (`DBIDResp` / `CompDBIDResp`) the Home gave the RN-I's write `txn`, if any.
fn dbid_of(p: &Pins, txn: u16) -> Option<u16> {
    p.out.iter().map(|(_, f)| f).find(|f| f.ch == Ch::Rsp && f.txn == txn && (f.opcode == DBID_RESP || f.opcode == COMP_DBID_RESP)).map(|f| f.dbid)
}

fn retried(p: &Pins, txn: u16) -> Option<u8> {
    p.out.iter().map(|(_, f)| f).find(|f| f.ch == Ch::Rsp && f.txn == txn && f.opcode == RETRY_ACK).map(|f| f.pcrd)
}

fn grants(p: &Pins) -> Vec<u8> {
    p.of(Ch::Rsp, PCRD_GRANT).iter().map(|f| f.pcrd).collect()
}

fn write_data(p: &mut Pins, dbid: u16, value: u64) {
    for beat in [0u8, 2] {
        p.send(wdata(dbid, beat, [value, value + 1, value + 2, value + 3], FULLBE));
    }
}

/// The Home has `TRACKERS` = 8 tracker entries (defined here, `chi_sys.rs`): a request that finds `used + reserved >= 8` is answered with `RetryAck`,
/// a `PCrdGrant` of the type it carries goes out as soon as `used + reserved < 8` and reserves one entry, a retried request (`AllowRetry` = 0) or a
/// `PCrdReturn` releases the reservation (one credit is outstanding per `PCrdGrant` until the Requester uses or returns it).
#[test]
fn the_home_has_eight_trackers_and_accounts_every_protocol_credit() {
    let mut p = Pins::new(0, 16, 21, 0);
    p.grant_rx();
    // eight writes on eight lines, their data withheld: eight trackers busy
    for k in 0..8u16 {
        p.send(rq(WRITE_UNIQUE_FULL, 0x100 + k, usize::from(k)));
    }
    p.run(120);
    let mut dbids: Vec<u16> = (0..8u16).map(|k| dbid_of(&p, 0x100 + k).unwrap_or_else(|| panic!("write {k} got no DBID"))).collect();
    dbids.sort();
    assert_eq!(dbids, (0..8).collect::<Vec<u16>>(), "tracker ids 0..7");
    assert!(p.of(Ch::Rsp, RETRY_ACK).is_empty());
    assert!(p.s.errors.is_empty(), "{:?}", p.s.errors);
    // the ninth finds no entry: Request Retry, and no credit is granted while all eight are busy
    p.send(rq(WRITE_UNIQUE_FULL, 0x108, 8));
    p.run(60);
    let p9 = retried(&p, 0x108).expect("RetryAck for the ninth request");
    assert!(dbid_of(&p, 0x108).is_none());
    assert!(grants(&p).is_empty(), "no PCrdGrant while the table is full");
    assert!(p.s.errors.is_empty(), "{:?}", p.s.errors);
    // (a) the first write completes: its entry is free, the waiting requester gets its PCrdGrant (of the type it was told)
    let d0 = dbid_of(&p, 0x100).unwrap();
    write_data(&mut p, d0, 0x5000);
    p.run(200);
    assert_eq!(grants(&p), vec![p9], "exactly one PCrdGrant, of the retried request's type");
    // (b) that entry is reserved: fresh requests find 7 busy + 1 reserved = full
    p.send(rq(WRITE_UNIQUE_FULL, 0x109, 9));
    p.run(60);
    let pf = retried(&p, 0x109).expect("RetryAck: the freed entry is reserved for the credit holder");
    p.send(rq(WRITE_UNIQUE_FULL, 0x10A, 10));
    p.run(60);
    let pf2 = retried(&p, 0x10A).expect("RetryAck");
    assert_eq!(grants(&p), vec![p9], "still no further grant: 7 busy + 1 reserved");
    // (c) two more writes complete: both waiters get their grant
    let (d1, d2) = (dbid_of(&p, 0x101).unwrap(), dbid_of(&p, 0x102).unwrap());
    write_data(&mut p, d1, 0x6000);
    write_data(&mut p, d2, 0x7000);
    p.run(300);
    let g = grants(&p);
    assert_eq!(g, vec![p9, pf, pf2], "granted in the order the retries were issued");
    // (d) the ninth request is resent with its credit (AllowRetry = 0): accepted although only entries reserved for others remain
    let mut resend = rq(WRITE_UNIQUE_FULL, 0x108, 8);
    resend.allow_retry = false;
    resend.pcrd = p9;
    p.send(resend);
    p.run(60);
    assert!(dbid_of(&p, 0x108).is_some(), "the credit holder's request is accepted");
    // (e) one requester gives its credit back (PCrdReturn): one reservation less
    let mut ret = rq(PCRD_RETURN, 0x109, 9);
    ret.allow_retry = false;
    ret.pcrd = pf;
    p.send(ret);
    p.run(30);
    // now 6 busy + 1 reserved: a fresh request is accepted and a second one is not
    p.send(rq(WRITE_UNIQUE_FULL, 0x10B, 11));
    p.run(60);
    assert!(dbid_of(&p, 0x10B).is_some(), "6 busy + 1 reserved: room for one");
    p.send(rq(WRITE_UNIQUE_FULL, 0x10C, 12));
    p.run(60);
    assert!(retried(&p, 0x10C).is_some(), "7 busy + 1 reserved: full");
    assert!(dbid_of(&p, 0x10C).is_none());
    assert!(p.s.errors.is_empty(), "{:?}", p.s.errors);
}

/// A completion acknowledge or write data that names no tracker waiting for it is ignored: no panic, no state change, the real transaction is
/// unharmed.
#[test]
fn acknowledges_and_data_for_trackers_that_do_not_wait_for_them_are_ignored() {
    let mut p = Pins::new(0, 16, 22, 0);
    p.grant_rx();
    p.send(rq(WRITE_UNIQUE_FULL, 0x200, 3));
    p.run(60);
    let d = dbid_of(&p, 0x200).expect("DBID");
    let ack = |txn: u16| Flit { ch: Ch::Rsp, src: 1, tgt: HN, txn, opcode: COMP_ACK, ..Default::default() };
    // tracker numbers: none allocated, the waiting write (in WaitData, not WaitAck), the first index past the table, a far one
    for t in [d + 1, d, 7, 8, 9, 200] {
        p.send(ack(t));
    }
    // write data for the same: nothing there, or past the table
    for t in [d + 1, 5, 8, 9, 300] {
        p.send(wdata(t, 0, [1, 2, 3, 4], FULLBE));
        p.send(wdata(t, 2, [5, 6, 7, 8], FULLBE));
    }
    p.run(100);
    assert!(p.s.errors.is_empty(), "{:?}", p.s.errors);
    // the write is still waiting for its data (nothing was completed by the stray acknowledge) and completes normally
    assert!(p.s.dump().contains("hn0: WriteUniqueFull line 3 phase WaitData"), "{}", p.s.dump());
    write_data(&mut p, d, 0x9000);
    p.run(200);
    assert!(p.s.quiet());
    // memory has the data: a read of the line returns it
    p.send(rq(READ_ONCE, 0x201, 3));
    p.run(200);
    assert_eq!(comp_data(&p, 0x201), Some([0x9000, 0x9001, 0x9002, 0x9003, 0x9000, 0x9001, 0x9002, 0x9003]), "WriteUniqueFull of one data pattern in both beats");
}
