// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The sideband message scenarios (rules DP-B1 .. DP-B12) shared by the negative tests (`negatives.rs`) and the sideband suite (`sbchk.rs`): a DPTX that talks to the sideband
//! device of the sink (`sbdev`) through native AUX transactions on an in-memory link.

#![allow(dead_code)]

use dp::Rule;
use dp::aux::Req;
use dp::link::Link;
use dp::mst::{SbHeader, packets};
use dp::ml::SstCfg;
use dp::sbchk::{DOWN_REP, DOWN_REQ, IRQ_VECTOR_ESI0, UP_REP, UP_REQ, parse_hdr};
use dp::sbdev::{SbFault, Step, program, request_packets};
use dp::sbmsg::{self, Req as M};
use dp::sink::SinkCfg;
use std::collections::BTreeSet;

pub const MS: u64 = 1_000_000_000;

pub fn link(fault: SbFault) -> Link {
    let mut l = Link::new(SinkCfg::default(), SstCfg::default());
    l.sink.sb.fault = fault;
    l.plug(100 * MS);
    l.aux(&Req::native_read(0, 16));
    l
}

/// Write one packet to a buffer at `base` as consecutive AUX bursts of at most 16 bytes.
pub fn write_pkt(l: &mut Link, base: u32, p: &[u8]) {
    for (i, c) in p.chunks(16).enumerate() {
        let r = l.aux(&Req::native_write(base + 16 * i as u32, c));
        assert!(r.is_some_and(|r| r.native == 0), "AUX write refused");
    }
}

/// Read one packet from `base` (the header says how long it is); `None` when the buffer holds no packet.
pub fn read_pkt(l: &mut Link, base: u32) -> Option<Vec<u8>> {
    let mut v = l.aux(&Req::native_read(base, 16))?.data;
    let h = parse_hdr(&v)?;
    while v.len() < h.hl + h.len {
        let n = (h.hl + h.len - v.len()).min(16);
        v.extend(l.aux(&Req::native_read(base + v.len() as u32, n))?.data);
    }
    v.truncate(h.hl + h.len);
    Some(v)
}

/// DOWN_REP_MSG_RDY / UP_REQ_MSG_RDY of DEVICE_SERVICE_IRQ_VECTOR_ESI0.
pub fn ready(l: &mut Link, bit: u8) -> bool {
    l.aux(&Req::native_read(IRQ_VECTOR_ESI0, 1)).is_some_and(|r| r.data.first().is_some_and(|b| b & bit != 0))
}

pub fn clear_ready(l: &mut Link, bit: u8) {
    l.aux(&Req::native_write(IRQ_VECTOR_ESI0, &[bit]));
}

/// Send a request message transaction (as packets) and read its reply packets, clearing the ready bit after each.
pub fn exchange(l: &mut Link, pkts: &[Vec<u8>]) -> Vec<Vec<u8>> {
    for p in pkts {
        write_pkt(l, DOWN_REQ, p);
    }
    let mut out = vec![];
    while ready(l, 0x10) {
        let Some(p) = read_pkt(l, DOWN_REP) else { break };
        let emt = parse_hdr(&p).is_some_and(|h| h.emt);
        out.push(p);
        clear_ready(l, 0x10);
        if emt {
            break;
        }
    }
    out
}

pub fn ask(l: &mut Link, r: &M, msn: bool) -> Vec<Vec<u8>> {
    exchange(l, &request_packets(r, msn))
}

/// Run the whole E2E exchange (`program()`); the number of up requests is passed to the device first.
pub fn drive(l: &mut Link) {
    let steps = program();
    let downs: u64 = steps.iter().map(|s| match s { Step::Down { .. } => 1, Step::DownPair { .. } => 2, Step::Up { .. } => 0 }).sum();
    l.sink.sb_up_after = downs;
    for s in &steps {
        match s {
            Step::Down { pkts, reply_lens, .. } => {
                for p in pkts {
                    write_pkt(l, DOWN_REQ, p);
                }
                for n in reply_lens {
                    assert!(ready(l, 0x10), "no reply ready");
                    let p = read_pkt(l, DOWN_REP).expect("reply packet");
                    assert_eq!(p.len(), *n);
                    clear_ready(l, 0x10);
                }
            }
            Step::DownPair { a, b, reply_lens } => {
                for p in a.iter().chain(b) {
                    write_pkt(l, DOWN_REQ, p);
                }
                for n in reply_lens {
                    assert!(ready(l, 0x10), "no reply ready");
                    let p = read_pkt(l, DOWN_REP).expect("reply packet");
                    assert_eq!(p.len(), *n);
                    clear_ready(l, 0x10);
                }
            }
            Step::Up { req_lens, ack } => {
                for n in req_lens {
                    assert!(ready(l, 0x20), "no up request ready");
                    let p = read_pkt(l, UP_REQ).expect("up request packet");
                    assert_eq!(p.len(), *n);
                    clear_ready(l, 0x20);
                }
                for p in ack {
                    write_pkt(l, UP_REP, p);
                }
            }
        }
    }
}

fn hdr(broadcast: bool, lcr: u8) -> SbHeader {
    SbHeader { lct: 1, lcr, rad: vec![], broadcast, path: false, smt: true, emt: true, msn: false }
}

fn done(l: Link) -> BTreeSet<Rule> {
    let mut l = l;
    l.finish();
    l.chk.rules()
}

pub fn neg(r: Rule) -> BTreeSet<Rule> {
    let mut l = link(SbFault::None);
    match r {
        Rule::SbRequestFormat => {
            let mut b = M::DpcdRead { port: 1, addr: 0, n: 4 }.encode();
            b.pop();
            exchange(&mut l, &packets(&hdr(false, 1), &b));
        }
        Rule::SbReserved => {
            exchange(&mut l, &packets(&hdr(false, 1), &[0x10, 0x11]));
        }
        Rule::SbParameters => {
            ask(&mut l, &M::Alloc { port: 1, vcpi: 0, pbn: 100, sinks: vec![] }, false);
        }
        Rule::SbReplyFormat => {
            l = link(SbFault::TrailingByte);
            ask(&mut l, &M::DpcdRead { port: 1, addr: 0, n: 4 }, false);
        }
        Rule::SbPairing => {
            l = link(SbFault::WrongId);
            ask(&mut l, &M::GetVersion { port: 0 }, false);
        }
        Rule::SbNakReason => {
            l = link(SbFault::NakReason);
            ask(&mut l, &M::LinkAddress, false);
        }
        Rule::SbAckContent => {
            l = link(SbFault::PortNotEchoed);
            ask(&mut l, &M::Alloc { port: 1, vcpi: 1, pbn: 100, sinks: vec![] }, false);
        }
        Rule::SbVersion => {
            l = link(SbFault::OldVersion);
            ask(&mut l, &M::GetVersion { port: 0 }, false);
        }
        Rule::SbRouting => {
            exchange(&mut l, &packets(&hdr(true, 6), &M::LinkAddress.encode()));
        }
        Rule::SbOutstanding => {
            for i in 0..3 {
                for p in request_packets(&M::EnumPath { port: 1 }, i % 2 == 1) {
                    write_pkt(&mut l, DOWN_REQ, &p);
                }
            }
        }
        Rule::SbBufferStart => {
            let p = request_packets(&M::LinkAddress, false).remove(0);
            write_pkt(&mut l, DOWN_REQ + 16, &p);
        }
        Rule::SbReadyClear => {
            for p in request_packets(&M::EnumPath { port: 1 }, false) {
                write_pkt(&mut l, DOWN_REQ, &p);
            }
            assert!(ready(&mut l, 0x10));
            read_pkt(&mut l, DOWN_REP).expect("reply");
        }
        _ => unreachable!("not a sideband rule"),
    }
    done(l)
}

pub fn name_of(rid: u8) -> &'static str {
    sbmsg::name(rid)
}
