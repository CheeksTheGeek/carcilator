// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The CHI link layer (`chi_link.rs`) as two back-to-back link ends, cycle by cycle (IHI0050 E.b chapter 14): `LINKACTIVEREQ` / `ACK` in both directions,
//! the initial L-credits and the credit pulse (one per channel per cycle), a flit chosen the cycle before it is driven (`FLITPEND` exactly one cycle before
//! `FLITV`), a credit returned for every consumed flit, no flit without a credit, shutdown that returns every credit with link flits, and the pin monitor
//! that turns the pins into checker events.

use amba::chi::{Ch, Dir, Ev, Flit};
use amba::chi_link::*;

struct Pair {
    a: Ep,
    b: Ep,
    mon: PinMon,
    events: Vec<(u64, Ev)>,
    cyc: u64,
    deact_a: bool,
    deact_b: bool,
    log: Vec<(LinkOut, LinkOut)>,
}

impl Pair {
    /// End A transmits REQ and DAT, receives RSP and DAT; end B the opposite (a requester and a completer).
    fn new(start_a: u64, start_b: u64) -> Pair {
        Pair { a: Ep::new(&[Ch::Req, Ch::Dat], &[Ch::Rsp, Ch::Dat], start_a), b: Ep::new(&[Ch::Rsp, Ch::Dat], &[Ch::Req, Ch::Dat], start_b), mon: PinMon::default(), events: Vec::new(), cyc: 0, deact_a: false, deact_b: false, log: Vec::new() }
    }

    fn step(&mut self) {
        self.cyc += 1;
        let (ao, bo) = (self.a.out.clone(), self.b.out.clone());
        let ev = self.mon.events(0, &ao, &bo);
        self.events.extend(ev.into_iter().map(|e| (self.cyc, e)));
        self.log.push((ao.clone(), bo.clone()));
        let (ia, ib) = (LinkIn::from_peer(&bo), LinkIn::from_peer(&ao));
        self.a.clock(&ia, self.deact_a);
        self.b.clock(&ib, self.deact_b);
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

#[test]
fn the_link_comes_up_and_issues_the_initial_credits() {
    let mut p = Pair::new(2, 4);
    assert!(!p.a.up() && !p.b.up() && !p.a.stopped());
    assert!(p.a.tx_idle() && p.a.quiet() && p.a.drained(Ch::Req));
    assert_eq!(p.a.credits(Ch::Req), 0);
    p.run(1);
    assert!(!p.a.out.txlinkactivereq, "the request is raised at the start cycle, not before");
    assert!(p.a.out.txsactive && p.b.out.txsactive);
    p.run(1);
    assert!(p.a.out.txlinkactivereq, "A raises its request at cycle 2");
    assert!(!p.b.out.txlinkactivereq);
    p.run(1);
    assert!(p.b.out.rxlinkactiveack, "B acknowledges A's request");
    assert!(!p.a.up());
    p.run(30);
    assert!(p.a.up() && p.b.up(), "both directions in RUN");
    // each receiver gave CAP = 4 credits per received channel, one pulse per cycle: A transmits REQ and DAT
    assert_eq!(p.a.credits(Ch::Req), CAP);
    assert_eq!(p.a.credits(Ch::Dat), CAP);
    assert_eq!(p.a.credits(Ch::Rsp), 0, "RSP is not a channel A transmits");
    assert_eq!(p.b.credits(Ch::Rsp), CAP);
    assert_eq!(p.b.credits(Ch::Dat), CAP);
    assert_eq!(p.b.credits(Ch::Req), 0);
    // the credit pulses: at most one per channel per cycle
    let mut a_to_b = [0u32; 4];
    for (ao, _) in &p.log {
        for c in 0..4 {
            a_to_b[c] += u32::from(ao.rx_lcrdv[c]);
        }
    }
    assert_eq!(a_to_b, [0, CAP, 0, CAP], "A gave credits for RSP (index 1) and DAT (index 3) only");
    assert_eq!(p.mon.credits, u64::from(4 * CAP));
}

#[test]
fn flitpend_is_exactly_one_cycle_before_the_flit_and_a_credit_is_spent_when_it_is_chosen() {
    let mut p = Pair::new(1, 1);
    p.run(30);
    assert!(p.a.up());
    p.a.send(req(7));
    assert!(!p.a.drained(Ch::Req) && !p.a.tx_idle() && !p.a.quiet());
    let before = p.a.credits(Ch::Req);
    p.step();
    // the flit was chosen in this cycle: FLITPEND high, no FLITV, credit spent
    assert!(p.a.out.tx[Ch::Req as usize].pend && !p.a.out.tx[Ch::Req as usize].v);
    assert_eq!(p.a.credits(Ch::Req), before - 1);
    assert!(!p.a.drained(Ch::Req), "a flit is staged");
    p.step();
    assert!(p.a.out.tx[Ch::Req as usize].v && p.a.out.tx[Ch::Req as usize].flit.txn == 7, "FLITV with the flit one cycle later");
    assert!(!p.a.out.tx[Ch::Req as usize].pend);
    assert!(!p.a.drained(Ch::Req), "the flit is on the pins");
    p.step();
    assert!(!p.a.out.tx[Ch::Req as usize].v && p.a.drained(Ch::Req));
    // the checker events of the transfer, in order: FLITPEND, then the flit one cycle later
    let ev: Vec<&(u64, Ev)> = p.events.iter().filter(|(_, e)| matches!(e, Ev::Pend { dir: Dir::AtoB, ch: Ch::Req, .. } | Ev::Flit { dir: Dir::AtoB, .. })).collect();
    assert_eq!(ev.len(), 2, "{ev:?}");
    assert!(matches!(ev[0].1, Ev::Pend { .. }) && matches!(ev[1].1, Ev::Flit { .. }));
    assert_eq!(ev[1].0, ev[0].0 + 1);
    assert_eq!(p.mon.flits, 1);
    // B received it; consuming it returns the credit with an LCRDV pulse
    assert!(!p.b.quiet());
    let got = p.b.pop(Ch::Req).expect("the request");
    assert_eq!(got.txn, 7);
    assert!(p.b.pop(Ch::Req).is_none());
    assert!(!p.b.quiet(), "a credit pulse is still to be given");
    p.run(3);
    assert_eq!(p.a.credits(Ch::Req), before, "the credit came back");
    assert!(p.b.quiet() && p.a.quiet());
}

#[test]
fn a_transmitter_never_sends_more_flits_than_it_has_credits() {
    let mut p = Pair::new(1, 1);
    p.run(30);
    for t in 0..6 {
        p.a.send(req(t));
    }
    p.run(20);
    let sent: Vec<u16> = p.events.iter().filter_map(|(_, e)| if let Ev::Flit { dir: Dir::AtoB, flit, .. } = e { Some(flit.txn) } else { None }).collect();
    assert_eq!(sent, vec![0, 1, 2, 3], "CAP = 4 credits: four flits leave, in order");
    assert_eq!(p.a.credits(Ch::Req), 0);
    assert!(!p.a.drained(Ch::Req));
    // consuming one flit at B returns one credit: the fifth flit goes
    assert_eq!(p.b.pop(Ch::Req).map(|f| f.txn), Some(0));
    p.run(8);
    let sent: Vec<u16> = p.events.iter().filter_map(|(_, e)| if let Ev::Flit { dir: Dir::AtoB, flit, .. } = e { Some(flit.txn) } else { None }).collect();
    assert_eq!(sent, vec![0, 1, 2, 3, 4]);
    // the credit received in a cycle cannot be used in the same cycle: the flit leaves two cycles after the pulse (chosen, then driven)
    assert_eq!(p.b.pop(Ch::Req).map(|f| f.txn), Some(1));
    assert_eq!(p.b.pop(Ch::Req).map(|f| f.txn), Some(2));
    p.run(8);
    let sent: Vec<u16> = p.events.iter().filter_map(|(_, e)| if let Ev::Flit { dir: Dir::AtoB, flit, .. } = e { Some(flit.txn) } else { None }).collect();
    assert_eq!(sent, vec![0, 1, 2, 3, 4, 5]);
}

#[test]
fn flits_of_different_channels_leave_independently_and_a_link_flit_is_not_a_message() {
    let mut p = Pair::new(1, 1);
    p.run(30);
    p.a.send(req(1));
    p.a.send(Flit { ch: Ch::Dat, opcode: 4, txn: 9, ..Default::default() });
    p.run(6);
    assert_eq!(p.b.pop(Ch::Req).map(|f| f.txn), Some(1));
    assert_eq!(p.b.pop(Ch::Dat).map(|f| f.txn), Some(9));
    // a link flit (opcode 0) is accepted and dropped: it queues nothing for the model
    p.a.send(Flit { ch: Ch::Req, opcode: 0, ..Default::default() });
    p.run(6);
    assert!(p.b.pop(Ch::Req).is_none());
    // only the channels an end transmits take flits: RX is enabled on RSP / DAT at A, so a flit B sends on RSP is received at A
    p.b.send(Flit { ch: Ch::Rsp, opcode: 4, txn: 3, ..Default::default() });
    p.run(6);
    assert_eq!(p.a.pop(Ch::Rsp).map(|f| f.txn), Some(3));
    assert!(p.a.pop(Ch::Req).is_none(), "REQ is not a channel A receives");
}

#[test]
fn shutdown_returns_every_credit_with_link_flits_and_then_drops_the_request() {
    let mut p = Pair::new(1, 1);
    p.run(30);
    // one real flit in flight when A shuts down; B consumes it
    p.a.send(req(5));
    p.run(5);
    assert_eq!(p.b.pop(Ch::Req).map(|f| f.txn), Some(5));
    p.deact_a = true;
    p.run(4);
    assert!(!p.a.stopped() || p.a.credits(Ch::Req) == 0);
    p.run(40);
    assert!(p.a.stopped(), "the transmit direction completed its shutdown");
    assert!(!p.a.out.txlinkactivereq);
    assert_eq!((p.a.credits(Ch::Req), p.a.credits(Ch::Dat)), (0, 0), "every credit was returned");
    // the credits were returned with link flits: opcode 0 flits crossed on A's channels, none as protocol messages
    let link_flits = p.events.iter().filter(|(_, e)| matches!(e, Ev::Flit { dir: Dir::AtoB, flit, .. } if flit.opcode == 0)).count();
    assert_eq!(link_flits, 2 * CAP as usize, "four credits on REQ and four on DAT: REQ one was spent on the real flit and came back before");
    assert!(p.b.pop(Ch::Req).is_none() && p.b.pop(Ch::Dat).is_none());
    // B sees the request low and drops its acknowledge; B's own direction is still up until it shuts down
    assert!(!p.b.out.rxlinkactiveack);
    assert!(p.b.out.txlinkactivereq);
    p.deact_b = true;
    p.run(60);
    assert!(p.b.stopped());
    assert!(p.mon.stopped_after_run());
    assert!(p.events.iter().any(|(_, e)| matches!(e, Ev::Active { dir: Dir::AtoB, req: false, ack: false, .. })));
    // the request is never raised again once stopped
    p.run(10);
    assert!(!p.a.out.txlinkactivereq && !p.b.out.txlinkactivereq);
}

#[test]
fn the_pin_monitor_reports_link_state_changes_credits_pend_and_flits() {
    let mut p = Pair::new(1, 3);
    p.run(30);
    let act: Vec<(Dir, bool, bool)> = p.events.iter().filter_map(|(_, e)| if let Ev::Active { dir, req, ack, .. } = e { Some((*dir, *req, *ack)) } else { None }).collect();
    assert_eq!(act, vec![(Dir::AtoB, true, false), (Dir::AtoB, true, true), (Dir::BtoA, true, false), (Dir::BtoA, true, true)], "REQ then ACK in each direction, A first");
    let lc_a_b = p.events.iter().filter(|(_, e)| matches!(e, Ev::Lcrd { dir: Dir::AtoB, .. })).count();
    let lc_b_a = p.events.iter().filter(|(_, e)| matches!(e, Ev::Lcrd { dir: Dir::BtoA, .. })).count();
    assert_eq!((lc_a_b, lc_b_a), (2 * CAP as usize, 2 * CAP as usize));
    // an Lcrd of direction AtoB is the credit B gives A's transmitter: it appears when B drives RX*LCRDV
    let first_credit_cycle = p.events.iter().find(|(_, e)| matches!(e, Ev::Lcrd { dir: Dir::AtoB, .. })).unwrap().0;
    let first_ack = p.events.iter().find(|(_, e)| matches!(e, Ev::Active { dir: Dir::AtoB, ack: true, .. })).unwrap().0;
    assert!(first_credit_cycle > first_ack, "credits follow the acknowledge");
    assert_eq!(p.mon.flits, 0);
    // a flit on each end at once: both reported, A->B first of each channel
    p.a.send(req(1));
    p.b.send(Flit { ch: Ch::Rsp, opcode: 4, txn: 1, ..Default::default() });
    p.run(6);
    assert_eq!(p.mon.flits, 2);
    let fl: Vec<Dir> = p.events.iter().filter_map(|(_, e)| if let Ev::Flit { dir, .. } = e { Some(*dir) } else { None }).collect();
    assert_eq!(fl.len(), 2);
    assert!(fl.contains(&Dir::AtoB) && fl.contains(&Dir::BtoA));
}

#[test]
fn injected_link_faults_fire_once_when_armed() {
    // lose a credit: after one flit the credit count stays one lower than it should
    let mut p = Pair::new(1, 1);
    p.a.fault = Some(EpFault::LoseCredit(Ch::Req));
    p.run(30);
    assert!(!p.a.fault_done, "not armed");
    assert_eq!(p.a.credits(Ch::Req), CAP);
    p.a.armed = true;
    p.run(2);
    assert!(p.a.fault_done);
    assert_eq!(p.a.credits(Ch::Req), CAP - 1);
    p.run(10);
    assert_eq!(p.a.credits(Ch::Req), CAP - 1, "once");
    // a flit without FLITPEND
    let mut p = Pair::new(1, 1);
    p.a.fault = Some(EpFault::NoPend(Ch::Req));
    p.a.armed = true;
    p.run(30);
    p.a.send(req(1));
    p.a.send(req(2));
    p.run(8);
    let pends = p.events.iter().filter(|(_, e)| matches!(e, Ev::Pend { dir: Dir::AtoB, ch: Ch::Req, .. })).count();
    let flits = p.events.iter().filter(|(_, e)| matches!(e, Ev::Flit { dir: Dir::AtoB, flit, .. } if flit.ch == Ch::Req)).count();
    assert_eq!((flits, pends), (2, 1), "one of the two flits has no FLITPEND before it");
    assert!(p.a.fault_done);
    // a flit without a credit: sent while holding none
    let mut p = Pair::new(1, 1);
    p.a.fault = Some(EpFault::NoCredit(Ch::Req));
    p.run(30);
    for t in 0..5 {
        p.a.send(req(t));
    }
    p.run(20);
    assert_eq!(p.events.iter().filter(|(_, e)| matches!(e, Ev::Flit { dir: Dir::AtoB, .. })).count(), 4);
    p.a.armed = true;
    p.run(8);
    assert!(p.a.fault_done);
    assert_eq!(p.events.iter().filter(|(_, e)| matches!(e, Ev::Flit { dir: Dir::AtoB, .. })).count(), 5, "the fifth flit left without a credit");
    assert_eq!(p.a.credits(Ch::Req), 0);
}
