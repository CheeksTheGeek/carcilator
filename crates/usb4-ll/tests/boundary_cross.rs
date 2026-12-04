// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
#![allow(dead_code, clippy::needless_range_loop, clippy::field_reassign_with_default, clippy::type_complexity, clippy::manual_range_contains)]
//! U4L-L10 / U4L-L2 for a PM primary that rejects crossing requests (USB4 4.2.1.6.1.2, responding Port, first bullet) at their limits, on synthetic streams: the CL_NACK of a PM primary
//! lasts as long as the partner's request arrives, at most 2 us beyond it (defined here), and does not end more than 2 line units before it (defined here); the CL0s_ACK of a PM primary
//! is 16 Ordered Sets like any other. Written for the survivors of `tools/mutate/mutate.py` on `checker.rs` lines 1658 .. 1709.
use std::collections::BTreeSet;
use usb4_ll::checker::{CheckCfg, Checker};
use usb4_ll::enc23::{Os, Ts};
use usb4_ll::lane::LaneTx23;
use usb4_ll::line::*;
use usb4_ll::t::*;

struct Dir {
    tx: LaneTx23,
    w: Vec<Word>,
}

impl Dir {
    fn new() -> Dir {
        let mut d = Dir { tx: LaneTx23::new(Gen::G3), w: Vec::new() };
        d.tx.slos(false);
        d.tx.slos(false);
        d.tx.slos(true);
        d.tx.slos(true);
        for _ in 0..16 {
            d.tx.ts(Ts::new(false, 0, 0));
        }
        for _ in 0..8 {
            d.tx.ts(Ts::new(true, 0, 0));
        }
        d.flush();
        d.data(6);
        d
    }
    fn flush(&mut self) {
        let q: Vec<Word> = self.tx.q.drain(..).collect();
        self.w.extend(q);
    }
    fn data(&mut self, n: usize) {
        for _ in 0..n {
            let b: Vec<u8> = (0..16).map(|i| IDLE_PACKET[i % 4]).collect();
            self.tx.data_sym(&b);
        }
        self.flush();
    }
    fn os(&mut self, o: Os, n: usize) {
        for _ in 0..n {
            self.tx.os(o);
        }
        self.flush();
    }
    fn ei(&mut self, n: usize) {
        for _ in 0..n {
            self.w.push(Word::EI);
        }
    }
    /// Idle until `tick`: Data Symbols (the Port keeps sending Idle Packets until it has something else to send; idle would reset the lane).
    fn pad_to(&mut self, tick: usize) {
        while self.w.len() < tick {
            self.data(1);
        }
    }
    fn pad_ei_to(&mut self, tick: usize) {
        while self.w.len() < tick {
            self.w.push(Word::EI);
        }
    }
    fn lfps(&mut self, cycles: usize) {
        for _ in 0..cycles {
            for k in 0..8 {
                self.w.push(Word::lfps(k < 4));
            }
        }
    }
}


fn check(d0: &Dir, d1: &Dir, pms: Option<[bool; 2]>) -> BTreeSet<&'static str> {
    let cfg = CheckCfg { tscale: 1000, a_is_dfp: true, pms, ..CheckCfg::default() };
    let mut chk = Checker::new(cfg);
    let quiet = Pins { lane: [Word::EI; 3], sb: Some(false), ssc: false };
    let n = d0.w.len().max(d1.w.len()) + 8;
    for i in 0..n {
        let mut a = quiet;
        let mut b = quiet;
        a.lane[0] = *d0.w.get(i).unwrap_or(&Word::EI);
        b.lane[0] = *d1.w.get(i).unwrap_or(&Word::EI);
        chk.feed(i as u64 * TICK_G23_PS, &a, &b);
    }
    chk.rule_ids().into_iter().filter(|r| r.starts_with("U4L-L")).collect()
}

/// Both Ports request CL1 at the same unit; Port 0 (the PM primary) answers with `nack` CL_NACK right after its `10` requests; the partner's request lasts `10 + m` units.
fn crossing(nack: usize, m: usize) -> BTreeSet<&'static str> {
    let mut d0 = Dir::new();
    let mut d1 = Dir::new();
    let s = d0.w.len();
    d0.os(Os::Cl1Req, 10);
    d0.os(Os::ClNack, nack);
    d0.data(20);
    d1.pad_to(s);
    d1.os(Os::Cl1Req, 10 + m);
    d1.data(20);
    check(&d0, &d1, Some([false, true]))
}

#[test]
fn the_nack_of_a_pm_primary_may_outlast_the_partners_request_by_2_us_and_not_more() {
    // 2 us are 303.03 line units: 303 units after the end of the partner's request is inside, 304 is beyond
    let m = 5;
    assert!(!crossing(m + 303, m).contains("U4L-L10"), "{:?}", crossing(m + 303, m));
    assert!(crossing(m + 304, m).contains("U4L-L10"), "{:?}", crossing(m + 304, m));
}

#[test]
fn the_nack_of_a_pm_primary_may_end_2_units_before_the_partners_request_and_not_more() {
    // the primary rejects for as long as the request arrives: the CL_NACK ends no more than 2 units (defined here) before it
    let nack = 20;
    assert!(!crossing(nack, nack + 2).contains("U4L-L10"), "{:?}", crossing(nack, nack + 2));
    assert!(crossing(nack, nack + 3).contains("U4L-L10"), "{:?}", crossing(nack, nack + 3));
}

#[test]
fn a_cl0s_ack_of_a_pm_primary_is_counted_like_any_other_16_times() {
    // U4L-L2: CL0s_ACK and CL_NACK 16 times, back to back; only the CL_NACK that rejects a crossing request has the length of that request
    for (n, flagged) in [(15usize, true), (16, false), (17, true)] {
        let mut d0 = Dir::new();
        let mut d1 = Dir::new();
        let s = d0.w.len();
        d1.pad_to(s);
        d1.os(Os::Cl1Req, 10);
        d1.data(20);
        d0.pad_to(s + 14);
        d0.os(Os::Cl0sAck, n);
        d0.data(20);
        assert_eq!(check(&d0, &d1, Some([false, true])).contains("U4L-L2"), flagged, "{n} CL0s_ACK");
    }
}
