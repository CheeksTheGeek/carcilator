// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The BASE-R FEC checkers (Clause 74): a clean stream of FEC blocks passes, and every `FecRule` has a negative that reports exactly that rule.
#![allow(clippy::collapsible_if, clippy::needless_range_loop, clippy::type_complexity, clippy::too_many_arguments, clippy::manual_is_multiple_of, clippy::unnecessary_to_owned, clippy::manual_memcpy)]
use eth::fec74::{self, Outcome, Phy};
use eth::fecchk::{FecChecker, FecRxJudge};
use eth::frame::Frame;
use eth::pcs::{Block, PcsTx};
use eth::rules::FecRule;
use eth::xgmii::{self, Col};
use std::collections::VecDeque;

struct Src {
    tx: PcsTx,
    q: VecDeque<Col>,
    n: usize,
}

impl Src {
    fn new() -> Src {
        Src { tx: PcsTx::new(0x155_5555_5555_5555), q: VecDeque::new(), n: 0 }
    }
    fn next(&mut self) -> Block {
        if self.q.is_empty() {
            self.n += 1;
            for _ in 0..(1 + self.n % 3) {
                self.q.push_back(Col::IDLE);
            }
            if self.n % 2 == 0 {
                let f = Frame::new([2, 0, 0, 0, 0, 1], [2, 0, 0, 0, 0, 2], 0x0800, (0..(46 + self.n % 90)).map(|i| (i * 7 + self.n) as u8).collect());
                self.q.extend(xgmii::encode(&f.wire(), (self.n / 2 % 2) * 4));
            }
        }
        let c = self.q.pop_front().unwrap();
        self.tx.block(&c)
    }
}

fn groups(n: usize) -> Vec<[Block; 32]> {
    let mut s = Src::new();
    (0..n).map(|_| std::array::from_fn(|_| s.next())).collect()
}

/// A transmitter with a defect hook `f(block index, blocks, bits)`: `bits` is the scrambled block as `fec74::encode` makes it.
fn run(n: usize, mut f: impl FnMut(usize, &[Block; 32], &mut Vec<u8>)) -> FecChecker {
    let mut c = FecChecker::new();
    for (i, g) in groups(n).iter().enumerate() {
        let mut bits = fec74::encode(g);
        f(i, g, &mut bits);
        c.block(i as u64 * 211_200, &bits);
    }
    c.finish(n as u64 * 211_200);
    c
}

fn all_ids(c: &FecChecker) -> Vec<&'static str> {
    let mut v = c.log.ids();
    if !c.pcs.log.is_empty() {
        v.push("PCS");
    }
    v
}

#[test]
fn a_clean_stream_passes() {
    let c = run(60, |_, _, _| {});
    assert!(all_ids(&c).is_empty(), "{:?} {:?}", c.log.v, c.pcs.log.v);
    assert_eq!(c.good, 60);
}

#[test]
fn every_transmit_rule_has_a_negative() {
    for &rule in FecRule::ALL {
        match rule {
            FecRule::Parity => {
                // a parity bit flipped in block 10
                let c = run(30, |i, _, b| if i == 10 { b[2100] ^= 1 });
                assert_eq!(all_ids(&c), vec![rule.id()], "{:?}", c.log.v);
                assert_eq!(c.log.v.len(), 1);
                // a message bit flipped: the parity does not match either
                let c = run(30, |i, _, b| if i == 10 { b[700] ^= 1 });
                assert!(c.log.ids() == vec![rule.id()], "{:?}", c.log.v);
            }
            FecRule::Scrambled => {
                // block 10 not scrambled; block 11 scrambled with the complement
                let pn = fec74::pn2112();
                let c = run(30, |i, _, b| {
                    if i == 10 {
                        for (x, n) in b.iter_mut().zip(&pn) {
                            *x ^= n;
                        }
                    }
                    if i == 11 {
                        for x in b.iter_mut() {
                            *x ^= 1;
                        }
                    }
                });
                assert_eq!(all_ids(&c), vec![rule.id()], "{:?}", c.log.v);
                assert_eq!(c.log.v.len(), 2);
            }
            FecRule::Transcode => {
                // every block carries the sync header bit as the transcode bit (no XOR with payload bit 8), parity and scrambling right
                let pn = fec74::pn2112();
                let c = run(40, |_, g, b| {
                    let mut m = fec74::transcode(g);
                    for k in 0..32 {
                        m[65 * k] = g[k].hdr >> 1 & 1;
                    }
                    let p = fec74::parity(&m);
                    m.extend((0..32).map(|i| (p >> (31 - i) & 1) as u8));
                    for (x, n) in m.iter_mut().zip(&pn) {
                        *x ^= n;
                    }
                    *b = m;
                });
                assert_eq!(all_ids(&c), vec![rule.id()], "{:?} {:?}", c.log.v, c.pcs.log.v);
            }
            FecRule::ErrorIndication | FecRule::Correction | FecRule::Lock => {}
        }
    }
}

fn damaged(g: &[Block; 32], start: usize, len: usize) -> Vec<u8> {
    let mut b = fec74::encode(g);
    for i in 0..len {
        if i == 0 || i == len - 1 || i % 3 == 1 {
            b[start + i] ^= 1;
        }
    }
    b
}

#[test]
fn receive_judge_negatives() {
    let g = &groups(1)[0];
    let sent = g.to_vec();
    for phy in [Phy::R10or25, Phy::R40or100] {
        // F5: a correctable burst of 11 bits that the receiver does not correct
        let rx = damaged(g, 500, 11);
        let (o, msg) = fec74::decode_bits(&rx);
        assert!(matches!(o, Outcome::Corrected(11)));
        let mut j = FecRxJudge::new(phy, true);
        j.block(1, &sent, &rx, &fec74::reconstruct(&msg, &o, true, phy));
        assert!(j.log.is_empty());
        let mut wrong = sent.clone();
        wrong[5].payload ^= 1 << 20;
        j.block(2, &sent, &rx, &wrong);
        assert_eq!(j.log.ids(), vec![FecRule::Correction.id()]);
        // F5 alone (E2E fecrx +FAULT=250): a decoder limited to 10-bit bursts leaves the 11-bit burst
        // in the payload AND marks the block uncorrectable. The wrong payload is the defect; the
        // sync-header 11 marks follow from it and must not also report ETH-F4.
        let mut j = FecRxJudge::new(phy, true);
        let mut uncorrected = sent.clone();
        uncorrected[5].payload ^= 1 << 20;
        for k in [0usize, 8, 16, 24, 31] {
            uncorrected[k].hdr = 0b11;
        }
        j.block(2, &sent, &rx, &uncorrected);
        assert_eq!(j.log.ids(), vec![FecRule::Correction.id()]);
        // F4: an uncorrectable block: marks as the model says; without indication on, or marking a correctable block, F4 / F5
        let mut rx = fec74::encode(g);
        for i in (100..2000).step_by(50) {
            rx[i] ^= 1;
        }
        let (o, msg) = fec74::decode_bits(&rx);
        assert_eq!(o, Outcome::Uncorrectable);
        let mut j = FecRxJudge::new(phy, true);
        j.block(1, &sent, &rx, &fec74::reconstruct(&msg, &o, true, phy));
        assert!(j.log.is_empty());
        j.block(2, &sent, &rx, &fec74::reconstruct(&msg, &o, false, phy));
        assert_eq!(j.log.ids(), vec![FecRule::ErrorIndication.id()]);
        let mut j = FecRxJudge::new(phy, true);
        let mut marked = sent.clone();
        marked[0].hdr = 0b11;
        let rx = fec74::encode(g);
        j.block(3, &sent, &rx, &marked);
        assert_eq!(j.log.ids(), vec![FecRule::ErrorIndication.id()]);
    }
    // F6: the lock indication against the diagram
    let mut j = FecRxJudge::new(Phy::R10or25, false);
    for i in 0..3 {
        j.lock(i, true, false);
    }
    j.lock(3, true, true);
    for i in 4..11 {
        j.lock(i, false, true);
    }
    j.lock(11, false, false);
    assert!(j.log.is_empty(), "{:?}", j.log.v);
    j.lock(12, true, false);
    j.lock(13, true, false);
    j.lock(14, true, false);
    j.lock(15, true, true);
    assert!(j.log.is_empty());
    j.lock(16, true, false);
    assert_eq!(j.log.ids(), vec![FecRule::Lock.id()]);
}
