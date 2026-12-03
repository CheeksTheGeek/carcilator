// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The pin-level full-speed host (`usb::pins`): its packets on D+ / D- decode to the bytes the host program sent (NRZI, bit stuffing,
//! SYNC and EOP at five 60 MHz clocks per bit), a device packet built from line edges reaches the host program as the packet it is, the
//! checker sees both, and unknown pin levels are counted.

use std::sync::{Arc, Mutex};
use usb::bus::{Bus, TxReq};
use usb::checker::CheckerCfg;
use usb::line::{Line, Speed, Src, TxOpts, decode, encode};
use usb::pins::{PinBench, PinIn, PinOut, pin_cyc_ps};
use usb::pkt::{Packet, Pid};
use usb::utmi::HostProgram;

fn level(dp: bool, dn: bool) -> Line {
    match (dp, dn) {
        (true, false) => Line::J,
        (false, true) => Line::K,
        _ => Line::Se0,
    }
}

fn pins(l: Line) -> (bool, bool) {
    match l {
        Line::J | Line::Idle => (true, false),
        Line::K => (false, true),
        Line::Se0 => (false, false),
    }
}

fn tx(p: &Packet) -> TxReq {
    TxReq { bytes: p.to_bytes(), gap_bits: 4.0, opts: TxOpts::default(), note: "t".into() }
}

/// A host program: OUT token, DATA0, then wait for the answer; the result is the answer's bytes.
fn program(res: Arc<Mutex<Vec<u8>>>) -> impl FnOnce(usb::utmi::PhyBus) -> HostProgram {
    move |mut bus| {
        Box::pin(async move {
            bus.send(tx(&Packet::token(Pid::Out, 5, 1))).await;
            bus.send(tx(&Packet::data(Pid::Data0, &[0x11, 0xFF, 0xFF, 0x00, 0x7E, 0x80]))).await;
            let m = bus.recv(18.0).await;
            let Some(m) = m else { return Err("no answer".to_string()) };
            *res.lock().unwrap() = m.bytes.clone();
            Ok(format!("answer {:02x?} line_error {}", m.bytes, m.line_error))
        })
    }
}

/// Run the bench against a pin-level device that answers the second host packet with `answer` (edges built with `encode`).
fn run(answer: Option<Vec<u8>>, drive_x: bool) -> (PinBench, Vec<Vec<u8>>) {
    let res = Arc::new(Mutex::new(Vec::new()));
    let mut b = PinBench::new(CheckerCfg::new(Speed::Fs), program(res));
    let mut out = PinOut::default();
    let mut host_edges: Vec<Vec<(u64, Line)>> = vec![Vec::new()];
    let mut host_prev = Line::J;
    let mut was_driving = false;
    let mut host_pkts = 0;
    let mut dev_wave: Vec<(u64, Line)> = Vec::new();
    let mut seen: Vec<Vec<u8>> = Vec::new();
    for c in 0..6000u64 {
        let t = pin_cyc_ps(c);
        // the net as the device and the host see it: the host's drive, else the device's wave, else the pull-up (J)
        let (dp, dn) = if out.oe {
            (out.dp, out.dn)
        } else {
            let l = dev_wave.iter().rev().find(|(et, _)| *et <= t + 1000).map_or(Line::J, |e| e.1);
            pins(l)
        };
        let x = drive_x && c == 100;
        let r = b.clock(&PinIn { reset: c < 4, dp, dn, x });
        // the host's own pins, decoded back to bytes
        if out.oe {
            let l = level(out.dp, out.dn);
            if (l != host_prev || !was_driving)
                && let Some(v) = host_edges.last_mut()
            {
                v.push((t, l));
            }
            host_prev = l;
        } else if was_driving {
            // the host released the line: the packet is over
            host_pkts += 1;
            host_edges.push(Vec::new());
            if host_pkts == 2
                && let Some(a) = &answer
            {
                // the device answers 6 bit times after the end of the data packet
                let sop = t + Speed::Fs.bits_ps(6);
                dev_wave = encode(Speed::Fs, sop, a, false, &TxOpts::default()).edges;
            }
        }
        was_driving = out.oe;
        out = r;
        if b.result.is_some() {
            break;
        }
    }
    // decode what the host drove: the edges of each packet from its first K to the J after the SE0
    for v in host_edges {
        let e: Vec<(u64, Line)> = v.into_iter().skip_while(|(_, l)| *l != Line::K).collect();
        if e.len() > 3 {
            let p = decode(Speed::Fs, Src::Host, &e, None);
            seen.push(p.bytes);
        }
    }
    (b, seen)
}

#[test]
fn host_packets_decode_and_the_device_answer_arrives() {
    let ack = Packet::Handshake(Pid::Ack).to_bytes();
    let (mut b, seen) = run(Some(ack.clone()), false);
    assert_eq!(seen.len(), 2, "{seen:02x?}");
    assert_eq!(seen[0], Packet::token(Pid::Out, 5, 1).to_bytes());
    assert_eq!(seen[1], Packet::data(Pid::Data0, &[0x11, 0xFF, 0xFF, 0x00, 0x7E, 0x80]).to_bytes());
    assert_eq!(b.result, Some(Ok(format!("answer {ack:02x?} line_error false"))));
    assert_eq!(b.rx_packets, 1);
    assert_eq!(b.tx_packets, 2);
    assert_eq!(b.rx_line_errors, 0);
    assert_eq!(b.bad_levels, 0);
    b.finish();
    assert!(b.protocol_violations().is_empty(), "{:?}", b.protocol_violations());
}

#[test]
fn no_answer_is_a_timeout_and_an_unknown_level_is_counted() {
    let (b, _) = run(None, true);
    assert_eq!(b.result, Some(Err("no answer".to_string())));
    assert_eq!(b.bad_levels, 1);
    assert!(b.first_bad.is_some());
}
