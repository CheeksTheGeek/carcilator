// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The host's transfer log and the transfer-level rule USB-X12 (zero-length packet termination, USB 2.0 5.8.3).
//!
//! The bus checker sees packets, not the host's intent: whether a transfer of 512 bytes is "a whole transfer" or "the first part of a
//! longer one" is not on the wire. The host model therefore records every bulk transfer it ends by a short packet ([`XferRec`]) and
//! [`check`] applies the rule to that log; the Carcilator wrappers report the result with the bus violations.

use crate::Ps;
use crate::rules::Rule;
use periph::Violation;

/// One bulk transfer as the host moved it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct XferRec {
    /// Endpoint number and direction (true: IN).
    pub ep: u8,
    pub dir_in: bool,
    /// The endpoint's wMaxPacketSize.
    pub mps: usize,
    /// The payload size of every data packet of the transfer, in order.
    pub pkts: Vec<usize>,
    /// The end of the transfer is known from its length (a class protocol that carries the length): no short packet is needed.
    pub delimited: bool,
    /// Time the transfer ended.
    pub t: Ps,
}

/// How a data packet of a transaction ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PktEnd {
    /// The data packet was transferred (ACK, NYET, or the data of an IN transaction the host acknowledged).
    Data,
    /// The NAK limit was reached: the endpoint had nothing to give or no room.
    Nak,
    Stall,
    Timeout,
    /// An isochronous transaction (no handshake).
    Iso,
}

/// One data packet of a bulk, interrupt, control or isochronous transaction as the host saw it (`Host::pkt_log`): the packet-level view
/// the class checkers of the `usbclass` crate need (short packets, zero-length packets, NAK behaviour, per-(micro)frame sizes).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PktRec {
    pub ep: u8,
    pub dir_in: bool,
    /// Payload bytes (0 for a zero-length packet; for an IN transaction that ended without data, 0).
    pub len: usize,
    pub end: PktEnd,
    /// NAK handshakes the transaction collected before it ended.
    pub naks: u32,
    pub t: Ps,
    /// The PID of the data packet (the 4-bit code of Table 8-1: DATA0 0011, DATA1 1011, DATA2 0111, MDATA 1111); 0 where the log does not
    /// know it (control, bulk and interrupt transfers). The data PID sequence of a high-bandwidth isochronous endpoint (USB 2.0 5.9.2) is
    /// judged from it.
    pub pid: u8,
}

/// Rule USB-X12 over a transfer log: every transfer that is not delimited by its length is maximum-size packets followed by one
/// packet shorter than wMaxPacketSize (a zero-length packet when the length is a multiple of wMaxPacketSize).
pub fn check(log: &[XferRec]) -> Vec<Violation<Rule>> {
    let mut v = Vec::new();
    for x in log.iter().filter(|x| !x.delimited) {
        let (last, body) = match x.pkts.split_last() {
            Some(p) => p,
            None => {
                v.push(Violation { rule: Rule::ZlpTermination, t: x.t, msg: format!("ep {} {}: a transfer without any packet", x.ep, dir(x)) });
                continue;
            }
        };
        if let Some(i) = body.iter().position(|&n| n != x.mps) {
            v.push(Violation { rule: Rule::ZlpTermination, t: x.t, msg: format!("ep {} {}: packet {i} of {} has {} bytes, a packet before the last one is {} bytes", x.ep, dir(x), x.pkts.len(), body[i], x.mps) });
        }
        if *last >= x.mps {
            v.push(Violation { rule: Rule::ZlpTermination, t: x.t, msg: format!("ep {} {}: {} packets of wMaxPacketSize {} end with a packet of {} bytes, not a short or zero-length one", x.ep, dir(x), x.pkts.len(), x.mps, last) });
        }
    }
    v
}

fn dir(x: &XferRec) -> &'static str {
    if x.dir_in { "IN" } else { "OUT" }
}
