// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Phase 3: L0p as far as the Data Link Layer is involved (4.2.6.7, Table 4-44): request / Ack / Nak, arbitration of simultaneous
//! requests, timing rules, Hardware Autonomous Width Disable, and an end-to-end exchange through flits.

use pcie_flit::dlp::*;
use pcie_flit::l0p::*;
use pcie_flit::link::Link;
use pcie_flit::node::{NodeConfig, NodeEvent};

fn req(e: &mut L0pEngine, lanes: u8, prio: bool) {
    e.request(lanes, prio).unwrap();
}

fn pump(a: &mut L0pEngine, b: &mut L0pEngine) -> Vec<L0pEvent> {
    let mut ev = Vec::new();
    for _ in 0..4 {
        while let Some(d) = a.poll_tx() {
            ev.extend(b.on_dllp(&d));
        }
        while let Some(d) = b.poll_tx() {
            ev.extend(a.on_dllp(&d));
        }
    }
    ev
}

#[test]
fn request_ack_changes_both_widths() {
    let mut a = L0pEngine::new(16, 16);
    let mut b = L0pEngine::new(16, 16);
    a.advance(10_000);
    b.advance(10_000);
    req(&mut a, 4, false);
    assert!(a.pending());
    let ev = pump(&mut a, &mut b);
    assert_eq!((a.width, b.width), (4, 4));
    assert!(ev.contains(&L0pEvent::WidthChange { from: 16, to: 4 }));
    assert!(!a.pending());
}

#[test]
fn dllp_bytes_of_a_request_and_its_ack() {
    let mut a = L0pEngine::new(16, 16);
    a.advance(5000);
    req(&mut a, 8, true);
    assert_eq!(a.poll_tx().unwrap().encode(), [0x28, 0x00, 0x14, 0x08], "Request, high priority, x8");
    let mut b = L0pEngine::new(16, 16);
    b.on_dllp(&Dllp::decode([0x28, 0x00, 0x04, 0x02]));
    assert_eq!(b.poll_tx().unwrap().encode(), [0x28, 0x00, 0x06, 0x20], "Ack: Response Payload = x2 in byte 3 bits 7:4");
    assert_eq!(b.width, 2);
}

#[test]
fn nak_of_a_normal_priority_downsize_is_permitted_but_not_of_a_priority_one() {
    let mut a = L0pEngine::new(16, 16);
    let mut b = L0pEngine::new(16, 16);
    b.nak_downsize = true;
    a.advance(10_000);
    b.advance(10_000);
    req(&mut a, 4, false);
    let ev = pump(&mut a, &mut b);
    assert!(ev.contains(&L0pEvent::RequestNaked(4)));
    assert_eq!((a.width, b.width), (16, 16));
    // priority request (thermal / reliability): the partner must Ack
    a.advance(20_000);
    req(&mut a, 4, true);
    let ev = pump(&mut a, &mut b);
    assert!(ev.contains(&L0pEvent::WidthChange { from: 16, to: 4 }));
    // after a Nak, an up-size or down-size request may follow (nothing was resized, spacing is not required)
}

#[test]
fn hardware_autonomous_width_disable_forbids_downsizing() {
    let mut a = L0pEngine::new(16, 8);
    a.hw_autonomous_width_disable = true;
    assert_eq!(a.request(4, false), Err(L0pRefusal::HwAutonomousWidthDisable));
    assert!(a.request(16, false).is_ok(), "up-size to the full configured width is what it must do");
    let mut a = L0pEngine::new(16, 16);
    assert_eq!(a.request(32, false), Err(L0pRefusal::BadWidth));
    assert_eq!(a.request(3, false), Err(L0pRefusal::BadWidth));
    assert_eq!(a.request(16, false), Err(L0pRefusal::BadWidth), "same as the current width");
}

#[test]
fn simultaneous_requests_arbitration() {
    // returns (A width, B width) after both request at once: A is the Downstream Port
    let run = |wa: u8, pa: bool, wb: u8, pb: bool| {
        let mut a = L0pEngine::new(16, 16);
        a.downstream = true;
        let mut b = L0pEngine::new(16, 16);
        a.advance(10_000);
        b.advance(10_000);
        a.request(wa, pa).unwrap();
        b.request(wb, pb).unwrap();
        pump(&mut a, &mut b);
        (a.width, b.width)
    };
    // both priority: the lower width wins
    assert_eq!(run(4, true, 2, true), (2, 2));
    assert_eq!(run(2, true, 4, true), (2, 2));
    // one priority: it wins
    assert_eq!(run(8, true, 4, false), (8, 8));
    assert_eq!(run(8, false, 4, true), (4, 4));
    // neither: the higher width wins
    assert_eq!(run(4, false, 8, false), (8, 8));
    assert_eq!(run(8, false, 4, false), (8, 8));
    // same width: the Downstream Port wins (the result is the same width either way, but the loser must Ack, not Nak)
    assert_eq!(run(4, false, 4, false), (4, 4));
}

#[test]
fn request_without_response_is_abandoned_after_2us() {
    let mut a = L0pEngine::new(16, 16);
    a.advance(10_000);
    req(&mut a, 4, false);
    assert!(a.advance(11_999).is_empty());
    let ev = a.advance(12_000);
    assert_eq!(ev, vec![L0pEvent::RequestAbandoned(4)]);
    assert!(!a.pending());
    assert_eq!(a.width, 16);
    // abandoning permits a new request at once
    assert!(a.request(2, false).is_ok());
}

#[test]
fn response_later_than_1us_is_a_violation() {
    let mut b = L0pEngine::new(16, 16);
    b.advance(10_000);
    b.on_dllp(&Dllp::decode([0x28, 0x00, 0x04, 0x02]));
    // the Ack is queued but never taken out of the engine
    let ev = b.advance(11_500);
    assert!(ev.iter().any(|e| matches!(e, L0pEvent::Violation(m) if m.contains("1 us"))));
}

#[test]
fn spacing_between_resizes() {
    let mut a = L0pEngine::new(16, 16);
    let mut b = L0pEngine::new(16, 16);
    a.advance(10_000);
    b.advance(10_000);
    req(&mut a, 8, false);
    pump(&mut a, &mut b);
    // we requested the last resize: 1 us after it completed
    a.advance(10_500);
    assert_eq!(a.request(4, false), Err(L0pRefusal::Spacing));
    a.advance(11_000);
    assert!(a.request(4, false).is_ok());
    // the remote requested the last resize: wait 2 us after sending the Ack
    let mut c = L0pEngine::new(16, 16);
    c.advance(20_000);
    c.on_dllp(&Dllp::decode([0x28, 0x00, 0x04, 0x04]));
    c.poll_tx();
    c.advance(21_500);
    assert_eq!(c.request(16, false), Err(L0pRefusal::Spacing));
    c.advance(22_000);
    assert!(c.request(16, false).is_ok());
}

#[test]
fn reserved_encodings_are_silently_ignored() {
    let mut b = L0pEngine::new(16, 16);
    b.advance(1000);
    // reserved width 0011b in a Request, reserved L0p.Cmd, reserved Link Mgmt Type
    assert!(b.on_dllp(&Dllp::decode([0x28, 0x00, 0x04, 0x03])).is_none());
    assert!(b.on_dllp(&Dllp::decode([0x28, 0x00, 0x05, 0x04])).is_none());
    assert!(b.on_dllp(&Dllp::decode([0x28, 0x01, 0x04, 0x04])).is_none());
    assert!(b.poll_tx().is_none());
    assert_eq!(b.width, 16);
    // an Ack with a reserved payload while nothing is pending is ignored
    assert!(b.on_dllp(&Dllp::decode([0x28, 0x00, 0x06, 0x30])).is_none());
}

#[test]
fn recovery_restores_the_configured_width() {
    let mut a = L0pEngine::new(16, 16);
    let mut b = L0pEngine::new(16, 16);
    a.advance(10_000);
    b.advance(10_000);
    req(&mut a, 2, false);
    pump(&mut a, &mut b);
    assert_eq!(a.width, 2);
    a.recovery();
    b.recovery();
    assert_eq!((a.width, b.width), (16, 16), "an entry to Recovery results in the Link going to its maximum configured width");
}

#[test]
fn l0p_exchange_through_flits_between_two_ports() {
    let mut l = Link::new(NodeConfig::default(), NodeConfig::default(), 2);
    l.bring_up(4).unwrap();
    l.run(2000); // let the 1 us spacing elapse (flit = 2 ns)
    l.a.l0p.request(4, false).unwrap();
    assert!(l.run_until(200, |l| l.a.l0p.width == 4 && l.b.l0p.width == 4), "request and Ack travelled in DLP bytes");
    // up-size from the other side
    l.run(1000);
    l.b.l0p.request(16, false).unwrap();
    assert!(l.run_until(200, |l| l.a.l0p.width == 16 && l.b.l0p.width == 16));
    let violations = l.a.events.iter().chain(l.b.events.iter()).filter(|e| matches!(e, NodeEvent::L0p(L0pEvent::Violation(_)))).count();
    assert_eq!(violations, 0);
}

#[test]
fn l0p_dllps_survive_a_corrupt_flit() {
    // the flit carrying the Ack is lost: the Ack is not retransmitted (DLLPs are not replayed, 3.6.2.3); the requester abandons after
    // 2 us and can ask again
    let mut l = Link::new(NodeConfig::default(), NodeConfig::default(), 2);
    l.bring_up(4).unwrap();
    l.run(2000);
    l.a.l0p.request(4, false).unwrap();
    let n = l.pb.sent();
    l.pb.set_tx_fault(pcie_flit::phy::corrupt_indices((n..n + 6).collect()));
    l.run(40);
    assert_eq!(l.a.l0p.width, 16, "the Ack never arrived");
    assert_eq!(l.b.l0p.width, 4, "the responder already moved");
    l.run(1100);
    assert!(!l.a.l0p.pending(), "abandoned after 2 us");
}
