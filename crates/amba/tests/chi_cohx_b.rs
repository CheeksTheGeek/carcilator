// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! cohmut group B: tests written against the survivors of `tools/mutate/logic.py` on `chi_sys.rs` (transaction-level CHI system), `chi_link.rs`
//! (link layer) and `chi_pin.rs` (flit packing).
//!
//! The oracles are the CHI link rules (IHI0050 E.b chapter 14: one L-credit per consumed flit, `CAP` initial credits, flits only in RUN, every credit
//! returned with link flits at shutdown, a flit never sent without a credit), the memory semantics of the protocol (what a write puts in memory a read
//! returns) and the documented behaviour of the model's pin interface (`ext_*`): wherever a value is only "defined here" the test says so.
#![allow(clippy::too_many_arguments)]

use amba::chi::op::*;
use amba::chi::{Ch, Flit, Rule};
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
    rec: bool,
    dumps: Vec<String>,
}

impl Pins {
    fn with(cfg: ChiSysCfg) -> Pins {
        let mut cfg = cfg;
        cfg.ext_rni = true;
        let mut s = ChiSystem::new(cfg);
        s.activate_internal();
        s.ext_run();
        Pins { s, cyc: 0, out: Vec::new(), pulses: [0; 4], credits: [0; 4], txq: Default::default(), drain: true, auto: true, rec: false, dumps: Vec::new() }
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
        if self.rec {
            self.dumps.push(self.s.dump());
        }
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
            if self.credits[c] > 0
                && let Some(f) = self.txq[c].pop_front()
            {
                self.credits[c] -= 1;
                self.s.ext_flit_in(f);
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

// =================================================================================================================================
// dump(): the description of everything in flight (defined here: the text format of `ChiSystem::dump`)
// =================================================================================================================================

fn link_lines(s: &ChiSystem) -> Vec<String> {
    s.dump().lines().filter(|l| l.starts_with("link")).map(str::to_string).collect()
}

/// `dump` lists a channel when it holds a queued or received flit, has no credit, or still owes a credit return; an idle, activated system lists none.
#[test]
fn dump_lists_exactly_the_channels_that_are_down_busy_or_owe_a_credit() {
    let mut cfg = ChiSysCfg::new(1, false, 2, 3);
    cfg.issue_pct = 0;
    let mut s = ChiSystem::new(cfg);
    // not activated: every channel of every link holds no credit
    let l = link_lines(&s);
    assert_eq!(l.len(), 16, "2 links x 2 directions x 4 channels");
    assert_eq!(l[0], "link0 dir0 ch0: q 0 rx 0 credits 0 new 0 to_issue 0");
    assert_eq!(l[15], "link1 dir1 ch3: q 0 rx 0 credits 0 new 0 to_issue 0");
    // activated: the receivers owe CAP credits each; they are issued one per cycle and arrive a cycle later
    s.activate_internal();
    let want = |credits: u32, new: u32, owe: u32| format!("link0 dir0 ch0: q 0 rx 0 credits {credits} new {new} to_issue {owe}");
    assert_eq!(link_lines(&s)[0], want(0, 0, 4));
    s.step();
    assert_eq!(link_lines(&s)[0], want(0, 1, 3));
    s.step();
    assert_eq!(link_lines(&s)[0], want(1, 1, 2));
    s.step();
    assert_eq!(link_lines(&s).len(), 16);
    assert_eq!(link_lines(&s)[0], want(2, 1, 1), "a credit still to issue is listed although the channel holds credits");
    s.step();
    assert!(link_lines(&s).is_empty(), "credits 3, nothing queued, nothing owed: {:?}", link_lines(&s));
    s.step();
    assert!(link_lines(&s).is_empty());
    let d = s.dump();
    assert!(d.contains("locks [None, None, None, None] wb [0, 0, 0, 0] waiters [] reserved 0 dir [0, 0, 0, 0]\n"), "{d}");
    assert!(!d.contains("rn0:") && !d.contains("hn0:"));
}

#[test]
fn dump_shows_the_transactions_in_flight_a_queued_flit_and_the_tracker_phases() {
    let mut p = Pins::new(0, 4, 31, 0);
    p.rec = true;
    p.grant_rx();
    // a read: the Home sends its two CompData beats in the same cycle, the second waits in the queue of the channel for the next cycle
    p.send(rq(READ_ONCE, 0x300, 1));
    p.run(100);
    assert!(p.dumps.iter().any(|d| d.contains("link0 dir1 ch3: q 1 rx 0 credits 3 new 0 to_issue 0\n")), "a queued beat with credits left and nothing else to list");
    assert!(p.dumps.iter().any(|d| d.contains("hn0: ReadOnce line 1 phase SnRd link 0 snp_out 0\n")), "a read waits for the Subordinate");
    // two writes to one line: the first waits for its data, the second for the line lock
    p.dumps.clear();
    p.send(rq(WRITE_UNIQUE_FULL, 0x301, 2));
    p.send(rq(WRITE_UNIQUE_FULL, 0x302, 2));
    p.run(60);
    let last = p.dumps.last().unwrap();
    assert!(last.contains("hn0: WriteUniqueFull line 2 phase WaitData link 0 snp_out 0\n"), "{last}");
    assert!(last.contains("hn1: WriteUniqueFull line 2 phase Queued link 0 snp_out 0\n"), "{last}");
    assert!(last.contains("locks [None, None, Some(0), None, None, None]"), "{last}");
    // the data of the first: the write goes to the Subordinate
    p.dumps.clear();
    let d = dbid_of(&p, 0x301).unwrap();
    write_data(&mut p, d, 0x700);
    p.run(100);
    assert!(p.dumps.iter().any(|d| d.contains("hn0: WriteUniqueFull line 2 phase SnWr link 0 snp_out 0\n")), "the write to the Subordinate is in flight");
    // a copy-back (WriteBackFull) waits for its data in phase CbData; the Home counts it as pending on its line
    p.dumps.clear();
    p.send(rq(WRITE_BACK_FULL, 0x303, 3));
    p.run(40);
    let last = p.dumps.last().unwrap();
    assert!(last.contains("WriteBackFull line 3 phase CbData link 0 snp_out 0\n"), "{last}");
    assert!(last.contains("wb [0, 0, 0, 1, 0, 0]"), "{last}");
    assert!(p.s.errors.is_empty(), "{:?}", p.s.errors);
}

/// The phases a tracker passes through while the Home snoops the RN-Fs and waits for the Subordinate, as the dump names them.
#[test]
fn dump_names_the_snoop_and_acknowledge_phases_of_a_busy_system() {
    let mut cfg = ChiSysCfg::new(3, true, 3, 41);
    cfg.issue_pct = 60;
    let mut s = ChiSystem::new(cfg);
    s.activate_internal();
    let mut phases = std::collections::BTreeSet::new();
    let mut rn_lines = 0;
    for _ in 0..3000 {
        s.step();
        let d = s.dump();
        for l in d.lines() {
            if let Some(i) = l.find(" phase ") {
                phases.insert(l[i + 7..].split(' ').next().unwrap().to_string());
            }
            rn_lines += usize::from(l.starts_with("rn0: ") && l.contains(" stage Wait "));
        }
    }
    for want in ["Queued", "Snoop", "SnRd", "SnWr", "WaitData", "WaitAck", "CbData"] {
        assert!(phases.contains(want), "no tracker was ever seen in phase {want}: {phases:?}");
    }
    assert!(rn_lines > 0, "an RN-F request waiting for its completion is listed");
    assert!(s.errors.is_empty(), "{:?}", s.errors);
}

// =================================================================================================================================
// memory semantics of the writes the RN-I makes (CHI: a write puts its enabled bytes in memory, a read returns them)
// =================================================================================================================================

fn read_back(p: &mut Pins, txn: u16, line: usize) -> [u64; 8] {
    p.send(rq(READ_ONCE, txn, line));
    p.run(200);
    comp_data(p, txn).expect("two CompData beats")
}

/// A partial write of the upper half (`WriteUniquePtl`, 32 bytes, addressed at line + 0x20, E.b 2.10.4) lands in its own line, whatever the line number.
#[test]
fn a_partial_write_of_the_upper_half_of_a_high_numbered_line_is_read_back_from_that_line() {
    let mut p = Pins::new(0, 50, 51, 0);
    p.grant_rx();
    let mut w = rq(WRITE_UNIQUE_PTL, 0x500, 40);
    w.addr += 0x20;
    p.send(w);
    p.run(80);
    let d = dbid_of(&p, 0x500).expect("DBID");
    p.send(wdata(d, 2, [0xA1, 0xA2, 0xA3, 0xA4], FULLBE));
    p.run(200);
    let got = read_back(&mut p, 0x501, 40);
    let mut want = mem_line(40);
    want[4..].copy_from_slice(&[0xA1, 0xA2, 0xA3, 0xA4]);
    assert_eq!(got, want, "the upper half of line 40 was written");
    // and the neighbours are untouched
    assert_eq!(read_back(&mut p, 0x502, 41), mem_line(41));
    assert_eq!(read_back(&mut p, 0x503, 39), mem_line(39));
    assert!(p.s.errors.is_empty(), "{:?}", p.s.errors);
}

/// Byte enables: a beat whose only enabled byte is the lowest byte of a word writes that word (the model merges at 8-byte granularity: defined here);
/// words with no enabled byte keep the memory contents.
#[test]
fn a_single_enabled_byte_writes_its_word_and_disabled_words_keep_memory() {
    let mut p = Pins::new(0, 8, 52, 0);
    p.grant_rx();
    p.send(rq(WRITE_UNIQUE_PTL, 0x510, 5));
    p.run(80);
    let d = dbid_of(&p, 0x510).expect("DBID");
    // byte 0 of word 0 changed (the other bytes of the word equal memory); words 1..3 are not enabled and carry junk
    p.send(wdata(d, 0, [mem_word(5, 0) ^ 1, 0xDEAD, 0xBEEF, 0xF00D], 0x0000_0001));
    p.run(200);
    let got = read_back(&mut p, 0x511, 5);
    let mut want = mem_line(5);
    want[0] ^= 1;
    assert_eq!(got, want);
    // the top byte of the last word of the beat enables that word, and only that
    p.send(rq(WRITE_UNIQUE_PTL, 0x512, 6));
    p.run(80);
    let d = dbid_of(&p, 0x512).expect("DBID");
    p.send(wdata(d, 0, [1, 2, 3, mem_word(6, 3) ^ (0x80 << 56)], 0x8000_0000));
    p.run(200);
    let got = read_back(&mut p, 0x513, 6);
    let mut want = mem_line(6);
    want[3] ^= 0x80 << 56;
    assert_eq!(got, want);
}

/// One `WriteNoSnpPtl` (32 bytes, line `line` of the non-snooped region; `upper`: the upper half, addressed at +0x20 with DataID 2, E.b 2.10.4) with the
/// given byte enables and data words of its beat, then a `ReadNoSnp` of the line: what memory holds afterwards. `fault` arms the injected bug.
fn ptl_write_then_read(fault: Option<ChiFault>, seed: u64, line: usize, upper: bool, be: u64, data: [u64; 4]) -> (Pins, [u64; 8]) {
    let mut cfg = ChiSysCfg::new(0, true, 4, seed);
    cfg.retry_pct = 0;
    cfg.issue_pct = 0;
    cfg.fault = fault;
    let mut p = Pins::with(cfg);
    p.s.arm_faults();
    p.grant_rx();
    let mut r = rq(WRITE_NO_SNP_PTL, 0x520, line);
    if upper {
        r.addr += 0x20;
    }
    p.send(r);
    p.run(80);
    let d = dbid_of(&p, 0x520).expect("DBID");
    p.send(wdata(d, if upper { 2 } else { 0 }, data, be));
    p.run(200);
    p.send(rq(READ_NO_SNP, 0x521, line));
    p.run(200);
    let got = comp_data(&p, 0x521).expect("two CompData beats");
    p.s.ext_check_read(0x521, &got);
    (p, got)
}

/// E.b 2.10.3: "a deasserted byte enable indicates that the associated data byte ... must not be updated in memory", and for WriteNoSnpPtl to Normal memory
/// "any combination of byte enables can be asserted ... including asserting all and asserting none". The Home merges into the line it read first (as for
/// WriteUniquePtl): the words of the beat that carry no enabled byte keep the memory contents (this was a zero fill: the model bug of the mutation report).
#[test]
fn write_no_snp_ptl_changes_only_the_bytes_it_enables() {
    let mem = mem_line(4);
    // one enabled word (bytes 8..15), the rest of the line keeps memory
    let (p, got) = ptl_write_then_read(None, 53, 4, false, 0x0000_FF00, [9, 0x77, 11, 12]);
    let mut want = mem;
    want[1] = 0x77;
    assert_eq!(got, want);
    assert!(p.s.errors.is_empty() && p.s.ck.violations.is_empty(), "{:?} {:?}", p.s.errors, p.s.ck.violations.iter().map(|v| v.to_string()).collect::<Vec<_>>());
    // byte granularity: the low four bytes of word 0 only, the four above keep memory
    let (_, got) = ptl_write_then_read(None, 53, 4, false, 0x0000_000F, [0xAAAA_BBBB_CCCC_DDDD, 0, 0, 0]);
    let mut want = mem;
    want[0] = (mem[0] & 0xFFFF_FFFF_0000_0000) | 0xCCCC_DDDD;
    assert_eq!(got, want, "bytes without an enable are not written, whatever the word holds");
    // a single byte in the middle of the last word of the beat
    let (_, got) = ptl_write_then_read(None, 53, 4, false, 1 << 27, [0, 0, 0, u64::MAX]);
    let mut want = mem;
    want[3] = (mem[3] & !(0xFF << 24)) | (0xFF << 24);
    assert_eq!(got, want);
    // the upper half (DataID 2) merges into words 4..8 only
    let (_, got) = ptl_write_then_read(None, 53, 4, true, 0x0000_0F00, [0, 0x55, 0, 0]);
    let mut want = mem;
    want[5] = (mem[5] & !0xFFFF_FFFF) | 0x55;
    assert_eq!(got, want, "the upper-half beat touches words 4..7 only: BE bits 8..11 are the low four bytes of word 5");
    // limit: no byte enabled (E.b 2.10.3 permits it): memory is unchanged, nothing is zeroed
    let (p, got) = ptl_write_then_read(None, 53, 4, false, 0, [1, 2, 3, 4]);
    assert_eq!(got, mem);
    assert!(p.s.errors.is_empty() && p.s.ck.violations.is_empty());
    // limit: every byte of the 32-byte beat enabled: the four words are replaced, the other half of the line is not
    let (_, got) = ptl_write_then_read(None, 53, 4, false, FULLBE, [1, 2, 3, 4]);
    let mut want = mem;
    want[..4].copy_from_slice(&[1, 2, 3, 4]);
    assert_eq!(got, want);
    // negative: another line of the memory is not touched by any of them
    let mut cfg = ChiSysCfg::new(0, true, 4, 53);
    cfg.retry_pct = 0;
    let mut p = Pins::with(cfg);
    p.grant_rx();
    p.send(rq(WRITE_NO_SNP_PTL, 0x520, 4));
    p.run(80);
    let d = dbid_of(&p, 0x520).expect("DBID");
    p.send(wdata(d, 0, [9, 0x77, 11, 12], 0x0000_FF00));
    p.run(200);
    p.send(rq(READ_NO_SNP, 0x522, 5));
    p.run(200);
    assert_eq!(comp_data(&p, 0x522), Some(mem_line(5)));
}

/// Fault isolation: the old behaviour (`ChiFault::PtlZeroFill`) leaves the words the write did not enable at zero. It is caught by the data scoreboard (the Home's
/// check of the merged line against the golden line, and the read of the line, which returns data that differs from the golden snapshot) and by no protocol rule:
/// the pins carry only legal flits.
#[test]
fn the_old_ptl_zero_fill_is_caught_by_the_data_scoreboard_alone() {
    let (good, got_good) = ptl_write_then_read(None, 53, 4, false, 0x0000_FF00, [9, 0x77, 11, 12]);
    let (bad, got_bad) = ptl_write_then_read(Some(ChiFault::PtlZeroFill), 53, 4, false, 0x0000_FF00, [9, 0x77, 11, 12]);
    assert!(good.s.errors.is_empty() && good.s.ck.violations.is_empty());
    assert!(bad.s.fault_consumed() || got_bad != got_good, "the fault must have been applied");
    assert_eq!(got_bad, [0, 0x77, 0, 0, 0, 0, 0, 0]);
    assert!(bad.s.errors.iter().any(|e| e.contains("received stale data")), "{:?}", bad.s.errors);
    assert!(bad.s.errors.iter().any(|e| e.contains("partial write 0x1c of line 4 leaves")), "the Home's own check of the merged line: {:?}", bad.s.errors);
    assert!(good.s.errors.is_empty());
    assert!(bad.s.ck.violations.is_empty(), "no protocol rule fires for a wrong memory image: {:?}", bad.s.ck.violations.iter().map(|v| v.to_string()).collect::<Vec<_>>());
}

/// Addresses past the modelled memory (n_lines + 2 lines) are rejected by the Home model: it indexes its tables with the line number.
#[test]
fn a_request_past_the_modelled_lines_is_not_accepted() {
    let r = std::panic::catch_unwind(|| {
        let mut p = Pins::new(0, 4, 54, 0);
        p.grant_rx();
        p.send(rq(READ_NO_SNP, 0x530, 6));
        p.run(100);
    });
    assert!(r.is_err(), "line 6 of a 4 + 2 line memory does not exist");
    // the last line that does exist (n_lines + 1) is served
    let mut p = Pins::new(0, 4, 54, 0);
    p.grant_rx();
    p.send(rq(READ_NO_SNP, 0x531, 5));
    p.run(100);
    assert_eq!(comp_data(&p, 0x531), Some(mem_line(5)));
}

/// The directory tracks up to eight Request Nodes (one bit each): a system of eight RN-Fs, and of seven RN-Fs plus the RN-I, stays coherent.
#[test]
fn eight_request_nodes_stay_coherent() {
    for (n_rnf, rni, seed) in [(8usize, false, 61u64), (7, true, 62), (8, false, 63)] {
        let mut cfg = ChiSysCfg::new(n_rnf, rni, 3, seed);
        cfg.issue_pct = 50;
        let mut s = ChiSystem::new(cfg);
        s.run(3000, 600_000);
        assert!(s.errors.is_empty(), "{n_rnf} RN-F, rni {rni}: {:?}", s.errors.iter().take(3).collect::<Vec<_>>());
        assert!(s.ck.violations.is_empty(), "{n_rnf} RN-F, rni {rni}: {:?}", s.ck.violations.iter().take(3).map(|v| v.to_string()).collect::<Vec<_>>());
        assert!(s.stats.ops >= 3000);
        assert!(s.stats.snoops > 100, "{n_rnf}: the directory found holders to snoop");
    }
}

/// The RN-I holds no cache: whatever it reads, a lone RN-F that reads a line nobody else holds is granted a Unique copy (`Resp` UC = 0b010 or UD
/// 0b110), never Shared Clean.
#[test]
fn a_read_of_the_rn_i_does_not_make_the_home_believe_the_line_is_shared() {
    let mut cfg = ChiSysCfg::new(1, true, 1, 71);
    cfg.retry_pct = 0;
    cfg.issue_pct = 40;
    let mut p = Pins::with(cfg);
    p.s.trace = true;
    p.grant_rx();
    p.send(rq(READ_SHARED, 0x540, 0));
    p.run(5000);
    assert!(comp_data(&p, 0x540).is_some());
    let mut reads = 0;
    for l in &p.s.log {
        if l.contains("State { node: 1,") && (l.contains("why: Req { opc: 1,") || l.contains("why: Req { opc: 2,") || l.contains("why: Req { opc: 38,")) {
            reads += 1;
            assert!(l.contains("to: UC,") || l.contains("to: UD,"), "a lone RN-F read must end Unique: {l}");
        }
    }
    assert!(reads > 5, "the RN-F read the line {reads} times");
    assert!(p.s.errors.is_empty(), "{:?}", p.s.errors);
}

// =================================================================================================================================
// fault injection: when a fault is applied, and that it is always caught by its own detector
// =================================================================================================================================

fn cyc_of(l: &str) -> u64 {
    l.split(' ').next().unwrap().parse().unwrap()
}

fn after<'a>(l: &'a str, key: &str) -> &'a str {
    let i = l.find(key).unwrap_or_else(|| panic!("`{key}` not in `{l}`")) + key.len();
    let r = &l[i..];
    let e = r.find([',', ' ', '}']).unwrap_or(r.len());
    &r[..e]
}

fn traced(cfg: ChiSysCfg, ops: u64, max_cycles: u64) -> ChiSystem {
    let mut s = ChiSystem::new(cfg);
    s.trace = true;
    s.run(ops, max_cycles);
    s
}

fn fcfg(seed: u64, fault: Option<ChiFault>) -> ChiSysCfg {
    let mut c = ChiSysCfg::new(2, false, 2, seed * 7919 + 3);
    c.issue_pct = 70;
    c.retry_pct = 0;
    c.fault = fault;
    c
}

/// Cycles at which an RN-F sent a `CompAck` to the Home (RSP, opcode 2, RN to Home).
fn ack_cycles(s: &ChiSystem) -> Vec<u64> {
    s.log.iter().filter(|l| l.contains(" Flit { link: ") && l.contains("dir: AtoB, flit: Flit { ch: Rsp,") && l.contains("opcode: 2,")).map(|l| cyc_of(l)).collect()
}

/// "Injected once, after warm-up": the fault is armed at cycle 2000 and applied to the first eligible event after it. A fault-free run and a
/// `MissingCompAck` run of the same seed are identical up to the first `CompAck` sent at cycle 2001 or later, and that one is the one missing.
#[test]
fn a_fault_is_armed_after_cycle_2000_and_applies_to_the_first_eligible_event_after_it() {
    let (mut at_2000, mut at_2001, mut checked) = (0, 0, 0);
    for seed in 0..220u64 {
        let good = traced(fcfg(seed, None), 1_000_000, 2100);
        let bad = traced(fcfg(seed, Some(ChiFault::MissingCompAck)), 1_000_000, 2100);
        let acks = ack_cycles(&good);
        let first = acks.iter().copied().find(|c| *c >= 2001);
        let div = good.log.iter().zip(bad.log.iter()).position(|(a, b)| a != b).map(|i| cyc_of(&good.log[i]));
        assert_eq!(div, first, "seed {seed}: the first CompAck after warm-up goes missing, nothing earlier changes (acks near 2000: {:?})", acks.iter().filter(|c| (1990..2010).contains(*c)).collect::<Vec<_>>());
        at_2000 += usize::from(acks.contains(&2000));
        at_2001 += usize::from(acks.contains(&2001));
        checked += usize::from(first.is_some());
    }
    assert!(at_2000 > 0 && at_2001 > 0 && checked > 100, "the seeds must put CompAcks right at the edge of the warm-up: {at_2000} at 2000, {at_2001} at 2001, {checked} checked");
}

/// Every injected fault that was applied is caught by its own detector (data scoreboard, checker rule), over many seeds.
#[test]
fn every_applied_fault_is_detected_over_many_seeds() {
    for seed in 0..24u64 {
        for f in [ChiFault::StaleData, ChiFault::IllegalState, ChiFault::CreditLeak, ChiFault::MissingCompAck] {
            let mut c = ChiSysCfg::new(2 + (seed % 3) as usize, seed % 4 != 3, 2 + (seed / 3 % 6) as usize, seed * 104_729 + 7);
            c.issue_pct = 10 + (seed % 5) as u32 * 15;
            c.retry_pct = (seed % 3) as u32 * 4;
            c.fault = Some(f);
            let mut s = ChiSystem::new(c);
            s.run(3000, 300_000);
            assert!(s.fault_consumed(), "seed {seed}: {f:?} was never applied");
            let ok = match f {
                ChiFault::StaleData => s.errors.iter().any(|e| e.contains("stale")),
                ChiFault::IllegalState => s.ck.fired(Rule::ReqEndState),
                ChiFault::CreditLeak => s.ck.fired(Rule::CreditLeak),
                ChiFault::MissingCompAck => s.ck.fired(Rule::CompAckMissing),
                // the random RN-I never issues a WriteNoSnpPtl: this fault is driven from the pins (`the_old_ptl_zero_fill_is_caught_by_the_data_scoreboard_alone`)
                ChiFault::MissingSnoop | ChiFault::PtlZeroFill => unreachable!(),
            };
            assert!(ok, "seed {seed}: {f:?} went unnoticed: errors {:?}, violations {:?}", s.errors.iter().take(2).collect::<Vec<_>>(), s.ck.violations.iter().take(2).map(|v| v.to_string()).collect::<Vec<_>>());
        }
    }
}

/// `StaleData`: "the Home ignores dirty snoop data for a ReadUnique / ReadShared and returns stale memory". It drops everything the snoops brought: when a
/// second sharer also answered with (clean) data, that copy must not rescue the read either, or the injected bug would not be a bug.
#[test]
fn the_stale_data_fault_drops_every_copy_the_snoops_returned() {
    let mut n = 0;
    for (n_rnf, rni, lines, issue, seeds) in [(4usize, false, 2usize, 60u32, &[96u64][..]), (5, false, 2, 80, &[22, 25]), (4, true, 3, 70, &[20, 76, 91]), (6, false, 2, 90, &[12, 55, 87, 117])] {
        for &seed in seeds {
            let mut c = ChiSysCfg::new(n_rnf, rni, lines, seed * 1000 + 17);
            c.issue_pct = issue;
            c.retry_pct = 0;
            c.fault = Some(ChiFault::StaleData);
            let mut s = ChiSystem::new(c);
            s.run(3000, 300_000);
            assert!(s.fault_consumed(), "{n_rnf} RN-F seed {seed}: never applied");
            assert!(s.errors.iter().any(|e| e.contains("stale")), "{n_rnf} RN-F, seed {seed}: the stale data went unnoticed: {:?}", s.errors.iter().take(2).collect::<Vec<_>>());
            n += 1;
        }
    }
    assert_eq!(n, 10);
}

struct Seen {
    single: usize,
    two_unique: usize,
    dirty2: usize,
    stale: usize,
}

/// The scoreboard's contract (module doc): the single-writer invariant on the RN-F states and the data of every valid copy are checked after every
/// cycle. Replay the cache-state events of the trace and demand a message for every violation visible there, in the cycle it arises.
fn check_scoreboard_against_the_event_log(s: &ChiSystem, n_rnf: usize) -> Seen {
    use std::collections::{BTreeMap, BTreeSet};
    let cap_cycle = if s.errors.len() >= 50 { Some(s.errors[49].split([' ', ':']).nth(1).unwrap().parse::<u64>().unwrap()) } else { None };
    let mut st: BTreeMap<(u16, u64), String> = BTreeMap::new();
    let mut seen = Seen { single: 0, two_unique: 0, dirty2: 0, stale: 0 };
    let log = &s.log;
    let has = |prefix: &str| s.errors.iter().any(|e| e.starts_with(prefix));
    let (mut i, mut stores) = (0, 0);
    while i < log.len() {
        let c = cyc_of(&log[i]);
        let mut j = i;
        let (mut touched, mut stored) = (BTreeSet::new(), Vec::new());
        while j < log.len() && cyc_of(&log[j]) == c {
            let l = &log[j];
            if l.contains(" State { node: ") {
                let node: u16 = after(l, "node: ").parse().unwrap();
                let a: u64 = after(l, "addr: ").parse().unwrap();
                st.insert((node, a), after(l, "to: ").to_string());
                touched.insert(a);
                if l.contains("why: Store") {
                    stored.push((node, a));
                }
            }
            j += 1;
        }
        i = j;
        if cap_cycle.is_some_and(|cc| c >= cc) {
            continue;
        }
        let name = |n: u16, a: u64| st.get(&(n, a)).cloned().unwrap_or_else(|| "I".to_string());
        for &a in &touched {
            let line = (a - BASE) / 64;
            let (mut uniq, mut valid, mut dirty) = (0, 0, 0);
            for n in 1..=n_rnf as u16 {
                let s = name(n, a);
                valid += usize::from(s != "I");
                uniq += usize::from(matches!(s.as_str(), "UC" | "UCE" | "UD" | "UDP"));
                dirty += usize::from(matches!(s.as_str(), "UD" | "UDP" | "SD"));
            }
            if uniq > 1 || (uniq == 1 && valid > 1) {
                assert!(has(&format!("cycle {c}: single-writer violation on line {line}:")), "cycle {c}: line {line} has {uniq} unique of {valid} valid copies and the scoreboard is silent");
                seen.single += 1;
                seen.two_unique += usize::from(uniq > 1);
            }
            if dirty > 1 {
                assert!(has(&format!("cycle {c}: two dirty owners of line {line}")), "cycle {c}: line {line} has {dirty} dirty copies and the scoreboard is silent");
                seen.dirty2 += 1;
            }
        }
        for (a_node, a) in stored {
            let line = (a - BASE) / 64;
            for n in 1..=n_rnf as u16 {
                let s = name(n, a);
                if n != a_node && s != "I" && s != "UCE" {
                    // the store changed the golden data: every other valid copy is stale
                    assert!(has(&format!("cycle {c}: rn {} holds stale copy of line {line} in {s}:", n - 1)), "cycle {c}: rn {} holds a copy ({s}) of line {line} that rn {} just overwrote; no stale-copy message", n - 1, a_node - 1);
                    seen.stale += 1;
                }
            }
            stores += 1;
        }
    }
    assert!(stores > 0);
    seen
}

#[test]
fn the_scoreboard_reports_every_violation_that_the_event_log_shows_in_the_cycle_it_arises() {
    let mut tot = Seen { single: 0, two_unique: 0, dirty2: 0, stale: 0 };
    for seed in 0..40u64 {
        for f in [ChiFault::MissingSnoop, ChiFault::IllegalState] {
            let n_rnf = 2 + (seed % 3) as usize;
            let mut c = ChiSysCfg::new(n_rnf, seed % 4 != 3, 2 + (seed / 3 % 4) as usize, seed * 104_729 + 7);
            c.issue_pct = 30 + (seed % 4) as u32 * 20;
            c.fault = Some(f);
            let s = traced(c, 3000, 300_000);
            let sn = check_scoreboard_against_the_event_log(&s, n_rnf);
            tot.single += sn.single;
            tot.two_unique += sn.two_unique;
            tot.dirty2 += sn.dirty2;
            tot.stale += sn.stale;
        }
    }
    assert!(tot.single > 20 && tot.two_unique > 0 && tot.dirty2 > 0 && tot.stale > 0, "the seeds must exercise every kind of violation: {} single-writer, {} with two unique copies, {} with two dirty copies, {} stale copies after a store", tot.single, tot.two_unique, tot.dirty2, tot.stale);
}

// =================================================================================================================================
// the credit-leak fault never takes the last credit; the order of the snoops; the store masks of the RN-Fs
// =================================================================================================================================

fn leak_cfg(fault: Option<ChiFault>) -> ChiSysCfg {
    let mut c = ChiSysCfg::new(8, false, 8, 1234);
    c.issue_pct = 100;
    c.retry_pct = 0;
    c.fault = fault;
    c
}

/// `ChiFault::CreditLeak` "loses one L-credit": while armed, the transmitter of link 0 / RSP (RN-F 0 to the Home) gives up one credit at the first cycle in
/// which it holds more than one (the last credit is left alone, so the link cannot stall). The credits it holds are counted independently from the
/// checker events of the run (credit pulses minus flits sent, minus the credits already leaked); the fault is re-armed after each leak, so that the
/// channel is driven down to one credit and the guard is met at 1, 2 and 3 credits.
#[test]
fn a_credit_leak_takes_a_credit_exactly_when_the_channel_holds_more_than_one() {
    let mut s = ChiSystem::new(leak_cfg(Some(ChiFault::CreditLeak)));
    s.trace = true;
    s.activate_internal();
    let (mut seen, mut lc, mut fl, mut leaked) = (0usize, 0i64, 0i64, 0i64);
    let (mut armed, mut idle_since, mut leaks) = (false, 0u64, 0);
    let mut at = [0usize; 5];
    while s.now < 6500 {
        // the events of the cycles so far
        while seen < s.log.len() {
            let l = &s.log[seen];
            lc += i64::from(l.contains(" Lcrd { link: 0, dir: AtoB, ch: Rsp }"));
            fl += i64::from(l.contains(" Flit { link: 0, dir: AtoB, flit: Flit { ch: Rsp,"));
            seen += 1;
        }
        let credits = lc - fl - leaked;
        if !armed && s.now >= 2000 && s.now >= idle_since && leaks < 4 {
            s.arm_faults();
            armed = true;
        }
        s.step();
        if armed {
            at[credits.clamp(0, 4) as usize] += 1;
            let took = s.fault_consumed();
            assert_eq!(took, credits > 1, "cycle {}: the channel holds {credits} credits (leak {leaks} of the run) and the leak {} happen", s.now, if took { "did" } else { "did not" });
            if took {
                armed = false;
                leaked += 1;
                leaks += 1;
                idle_since = s.now + 30;
            }
        }
    }
    assert_eq!(leaks, 3, "the channel is driven down to one credit and the last one is left alone: {at:?}");
    assert!(at[1] > 10 && at[2] > 0 && at[3] > 0, "the guard was met with 1, 2 and 3 credits: {at:?}");
    // the link was never starved: the Home still finishes its work
    assert!(s.stats.ops > 2000, "{}", s.stats.ops);
}

/// The store mask of an RN-F that does not store a whole line is neither empty nor full (`rand_mask`); 0xFE (all words but the first) is a valid one,
/// so a store whose draw is 0xFE writes exactly words 1..7. The seed is found by replaying the generator the way the system consumes it for the first
/// request of a lone RN-F (issue draw, line draw, operation draw, the two draws of the mask); the stored words are read back through the pins.
#[test]
fn a_store_mask_of_0xfe_writes_words_one_to_seven() {
    use amba::types::Rng;
    let mut found = None;
    for seed in 1..6_000_000u64 {
        let mut r = Rng::new(seed);
        r.pct(100);
        r.below(1);
        let op = r.below(100);
        if !(38..62).contains(&op) {
            continue;
        }
        let (a, b) = (r.below(256) as u8, r.below(256) as u8);
        if a & b == 0xFE {
            found = Some(seed);
            break;
        }
    }
    let seed = found.expect("a seed whose first partial store draws 0xFE");
    let mut cfg = ChiSysCfg::new(1, true, 1, seed);
    cfg.retry_pct = 0;
    cfg.issue_pct = 100;
    let mut p = Pins::with(cfg);
    p.grant_rx();
    p.cycle();
    p.s.set_quiesce(true);
    p.run(150);
    let got = read_back(&mut p, 0x600, 0);
    let mut want = mem_line(0);
    for (k, w) in want.iter_mut().enumerate().skip(1) {
        *w = 0x2000_0000 + k as u64;
    }
    assert_eq!(got, want, "words 1..7 hold the seven fresh store tokens, word 0 the memory image (seed {seed})");
    assert!(p.s.errors.is_empty(), "{:?}", p.s.errors);
}

/// The Home snoops the holders of a line in a random order: with `MissingSnoop` the first holder of that order is the one skipped, so with two holders
/// either may be the victim. A fault-free run and a faulty run of one seed differ at the first missing snoop.
#[test]
fn the_holder_skipped_by_a_missing_snoop_is_either_of_two() {
    let (mut low, mut high, mut informative) = (0, 0, 0);
    for seed in 0..120u64 {
        let mk = |f| {
            let mut c = ChiSysCfg::new(3, false, 2, seed * 31 + 5);
            c.issue_pct = 70;
            c.retry_pct = 0;
            c.fault = f;
            c
        };
        let good = traced(mk(None), 1_000_000, 4000);
        let bad = traced(mk(Some(ChiFault::MissingSnoop)), 1_000_000, 4000);
        let Some(i) = good.log.iter().zip(bad.log.iter()).position(|(a, b)| a != b) else { continue };
        let l = &good.log[i];
        if !(l.contains("dir: BtoA, flit: Flit { ch: Snp,")) {
            continue;
        }
        let c = cyc_of(l);
        let snoops: Vec<usize> = good.log.iter().filter(|x| cyc_of(x) == c && x.contains("dir: BtoA, flit: Flit { ch: Snp,")).map(|x| after(x, "link: ").parse().unwrap()).collect();
        if snoops.len() != 2 {
            continue;
        }
        let victim: usize = after(l, "link: ").parse().unwrap();
        informative += 1;
        if victim == *snoops.iter().min().unwrap() {
            low += 1;
        } else {
            high += 1;
        }
    }
    assert!(informative >= 12, "{informative} seeds with a two-holder fault");
    assert!(low >= informative / 4 && high >= informative / 4, "the shuffle is uniform, the victim of two holders is either of them about equally often: victim was the lower-numbered holder {low} times and the higher one {high} times");
}

// =================================================================================================================================
// shutdown in the middle of traffic; idle detection
// =================================================================================================================================

/// The link-return sequence at shutdown (E.b 14.2.2): every flit that is still in flight when the transmitters are told to deactivate is consumed, its
/// credit is returned, and every credit goes back with a link flit, so the checker sees no credit leak (LNK-6) however busy the links were.
#[test]
fn a_shutdown_in_the_middle_of_traffic_still_returns_every_credit() {
    for seed in 0..12u64 {
        let mut c = ChiSysCfg::new(3, true, 3, 900 + seed);
        c.issue_pct = 80;
        let mut s = ChiSystem::new(c);
        s.trace = true;
        s.activate_internal();
        for _ in 0..(150 + 17 * seed) {
            s.step();
        }
        s.deactivate_internal();
        s.ck.finish();
        assert!(!s.ck.fired(Rule::CreditLeak), "seed {seed}: {:?}", s.ck.violations.iter().filter(|v| v.to_string().contains("LNK")).take(3).map(|v| v.to_string()).collect::<Vec<_>>());
        assert!(s.errors.is_empty(), "{:?}", s.errors);
        // E.b 14.2.1: the receiver issues CAP credits when the link comes up and one for every protocol flit it consumes, not one more (the link flits of the
        // return sequence consume nothing): per link, direction and channel
        let mut bal: std::collections::BTreeMap<(usize, String, String), (i64, i64)> = std::collections::BTreeMap::new();
        for l in &s.log {
            let key = |l: &str| (after(l, "link: ").parse::<usize>().unwrap(), after(l, "dir: ").to_string(), after(l, "ch: ").to_string());
            if l.contains(" Lcrd { link: ") {
                bal.entry(key(l)).or_default().0 += 1;
            } else if l.contains(" Flit { link: ") && !l.contains("opcode: 0,") {
                bal.entry(key(l)).or_default().1 += 1;
            }
        }
        assert_eq!(bal.len(), 4 * 2 * 5, "every channel of every link");
        for (k, (pulses, flits)) in bal {
            assert_eq!(pulses, i64::from(CAP) + flits, "seed {seed}: {k:?}: credit pulses = CAP + consumed protocol flits");
        }
    }
}

/// `quiet()` (idle) means nothing more will happen on its own: once the system is quiesced and reports quiet it stays silent (no flit, no operation).
#[test]
fn a_quiet_system_stays_quiet() {
    let mut quiet_seen = 0;
    for seed in 0..40u64 {
        let mut c = ChiSysCfg::new(2 + (seed % 3) as usize, seed % 2 == 0, 2 + (seed % 4) as usize, 3000 + seed);
        c.issue_pct = 20 + (seed % 5) as u32 * 20;
        c.retry_pct = (seed % 3) as u32 * 6;
        let mut s = ChiSystem::new(c);
        s.activate_internal();
        for _ in 0..(100 + 29 * seed) {
            s.step();
        }
        s.set_quiesce(true);
        for _ in 0..4000 {
            if s.quiet() {
                break;
            }
            s.step();
        }
        assert!(s.quiet(), "seed {seed}: never went quiet");
        quiet_seen += 1;
        let (flits, ops) = (s.stats.flits, s.stats.ops);
        for _ in 0..60 {
            assert!(s.quiet());
            s.step();
        }
        assert_eq!((s.stats.flits, s.stats.ops), (flits, ops), "seed {seed}: activity after quiet()");
    }
    assert_eq!(quiet_seen, 40);
}

// =================================================================================================================================
// the operation mix of the RN-F traffic generator (defined here: `rn_issue_f`)
// =================================================================================================================================

/// `rn_issue_f` draws `r` in 0..100: 0..38 load, 38..74 store, 74..92 evict / write back, 92..100 clean / invalidate; on the lines an RN-F may not
/// store to (`rnf_store_lines`) the store band reads as a load. The exact operation counts of seeded runs are the documented mix (the mutants of the
/// band edges move one draw in a hundred from one operation to another).
#[test]
fn the_operation_mix_of_the_rn_f_generator_on_lines_that_cannot_be_stored_to() {
    let mut out = Vec::new();
    for (i, (n_rnf, n_lines, store_lines, seed)) in [(2usize, 3usize, 0usize, 801u64), (2, 3, 1, 802), (3, 4, 2, 803), (1, 1, 0, 804)].into_iter().enumerate() {
        let mut c = ChiSysCfg::new(n_rnf, false, n_lines, seed);
        c.issue_pct = 60;
        c.rnf_store_lines = store_lines;
        let mut s = ChiSystem::new(c);
        s.run(8000, 2_000_000);
        assert!(s.errors.is_empty() && s.ck.violations.is_empty(), "config {i}: {:?}", s.errors.iter().take(2).collect::<Vec<_>>());
        if store_lines == 0 {
            assert_eq!(s.stats.stores, 0, "config {i}: no line may be stored to");
        }
        out.push(format!("{} {} {} {} {} {}", s.stats.ops, s.stats.loads, s.stats.stores, s.stats.evicts, s.stats.retries, s.stats.snoops));
    }
    assert_eq!(out.join(" | "), "8001 4529 0 1042 124 1946 | 8001 3642 985 990 167 2459 | 8002 2630 1460 772 193 4846 | 8000 5046 0 1265 123 0", "ops loads stores evicts retries snoops of the four configurations");
}

/// `DataID[1]` names the 32-byte half of the line a data beat belongs to (`h = (DataID >> 1) * 4`, defined here; E.b 2.10.4 for a 256-bit data channel):
/// two beats that name the same half do not make a line, the write waits for the other half and completes with it.
#[test]
fn two_data_beats_naming_the_same_half_do_not_complete_a_full_line_write() {
    let mut p = Pins::new(0, 4, 55, 0);
    p.grant_rx();
    p.send(rq(WRITE_UNIQUE_FULL, 0x550, 1));
    p.run(60);
    let d = dbid_of(&p, 0x550).expect("DBID");
    p.send(wdata(d, 0, [1, 2, 3, 4], FULLBE));
    p.send(wdata(d, 1, [5, 6, 7, 8], FULLBE));
    p.run(100);
    assert!(p.s.dump().contains("hn0: WriteUniqueFull line 1 phase WaitData"), "the upper half is still missing: {}", p.s.dump());
    assert!(p.of(Ch::Rsp, COMP).is_empty());
    p.send(wdata(d, 2, [9, 10, 11, 12], FULLBE));
    p.run(200);
    assert!(p.s.quiet(), "{}", p.s.dump());
    assert_eq!(read_back(&mut p, 0x551, 1), [5, 6, 7, 8, 9, 10, 11, 12], "the later beat of the lower half replaced the earlier one");
    assert!(p.s.errors.is_empty(), "{:?}", p.s.errors);
}

/// E.b 2.3.6 / 2.11 / 9.4.5: a PrefetchTgt that reaches the Home is discarded (no response, no Retry, no tracker); the Home has `TRACKERS` = 8 of them, so nine in
/// a row followed by a read prove that none is held. (The model allocated a tracker for the opcode and never freed it.)
#[test]
fn a_prefetch_target_at_the_home_is_discarded_without_holding_a_tracker() {
    let mut p = Pins::new(0, 4, 54, 0);
    p.grant_rx();
    for t in 0..9u16 {
        p.send(rq(PREFETCH_TGT, 0x600 + t, 1));
        p.run(30);
    }
    assert_eq!((p.count(Ch::Rsp), p.count(Ch::Dat), p.count(Ch::Snp)), (0, 0, 0), "no response of any kind");
    assert!(p.s.quiet(), "no tracker is held");
    p.send(rq(READ_ONCE, 0x610, 1));
    p.run(200);
    assert!(comp_data(&p, 0x610).is_some(), "the read after nine prefetches is served");
    assert!(p.s.errors.is_empty() && p.s.ck.violations.is_empty(), "{:?}", p.s.errors);
    assert!(p.s.quiet());
}

/// E.b 2.3.5: CleanSharedPersist (0x27) is a Dataless request completed by `Comp` from the Home (as CleanShared is); the tracker ends with the Comp.
#[test]
fn clean_shared_persist_is_completed_with_comp_by_the_home() {
    for opc in [CLEAN_SHARED, CLEAN_SHARED_PERSIST] {
        let mut p = Pins::new(0, 4, 55, 0);
        p.grant_rx();
        p.send(rq(opc, 0x620, 1));
        p.run(120);
        let comps: Vec<&Flit> = p.of(Ch::Rsp, COMP).into_iter().filter(|f| f.txn == 0x620).collect();
        assert_eq!(comps.len(), 1, "opcode {opc:#x}: exactly one Comp");
        assert_eq!(comps[0].resp & 7, 0, "Resp I: the Requester keeps no copy");
        assert!(p.s.quiet(), "opcode {opc:#x}: the tracker is free");
        assert!(p.s.errors.is_empty() && p.s.ck.violations.is_empty(), "{:?} {:?}", p.s.errors, p.s.ck.violations.iter().map(|v| v.to_string()).collect::<Vec<_>>());
    }
}
