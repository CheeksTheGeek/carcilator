// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! 25GBASE-R RS-FEC (Clause 108): the codeword marker, a golden transmitter judged clean over three marker periods, a negative for every `Rs25Rule`, the decoder judge.
#![allow(clippy::collapsible_if, clippy::needless_range_loop, clippy::type_complexity, clippy::too_many_arguments, clippy::manual_is_multiple_of, clippy::unnecessary_to_owned, clippy::manual_memcpy)]
use eth::frame::Frame;
use eth::pcs::{Block, PcsTx};
use eth::rs::Rs;
use eth::rsfec25::*;
use eth::rules::Rs25Rule;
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

fn codewords(n: usize, period: u64, tweak: Option<Box<dyn FnMut(u64, &mut [u8; 257])>>, bad_block_at: Option<usize>) -> Vec<Vec<u16>> {
    let mut src = Src::new();
    let mut tx = Rs25Tx::new();
    tx.period = period;
    tx.tweak_cwm = tweak;
    let mut out = Vec::new();
    let mut k = 0;
    while out.len() < n {
        let mut b = src.next();
        k += 1;
        if Some(k) == bad_block_at {
            b.hdr = 0b11;
        }
        if let Some(cw) = tx.block(b) {
            out.push(cw);
        }
    }
    out
}

fn check(cws: &[Vec<u16>], f: impl Fn(usize, &mut Vec<u16>)) -> Rs25Checker {
    let mut c = Rs25Checker::new();
    for (i, cw) in cws.iter().enumerate() {
        let mut w = cw.clone();
        f(i, &mut w);
        for (k, g) in w.chunks(4).enumerate() {
            c.symbols(i as u64 * 1000 + k as u64, [g[0], g[1], g[2], g[3]], k == 0);
        }
    }
    c.finish();
    c
}

#[test]
fn the_codeword_marker_has_the_fixed_bytes_and_bip_constants() {
    let c = cwm();
    // first octet of lane 0 (0xC1, LSB first), then M1 = 0x68, M2 = 0x21, BIP3 = 0x33
    let oct = |k: usize| (0..8).fold(0u8, |v, i| v | c[8 * k + i] << i);
    assert_eq!([oct(0), oct(1), oct(2), oct(3), oct(4), oct(5), oct(6), oct(7)], [0xC1, 0x68, 0x21, 0x33, 0x3E, 0x97, 0xDE, 0xCC]);
    // lane 1 is the entry of Table 82-3 lane 1 (0xF0, 0xC4, 0xE6)
    assert_eq!([oct(8), oct(9), oct(10)], [0xF0, 0xC4, 0xE6]);
    assert_eq!(c[256], 0);
}

#[test]
fn clean_stream_over_three_marker_periods() {
    let cws = codewords(3 * 1024 + 50, CWM_CODEWORDS, None, None);
    let mut c = check(&cws, |_, _| {});
    assert!(c.log.is_empty(), "{:?}", c.log.v);
    assert!(c.pcs.log.is_empty() && c.pcs_log.is_empty());
    assert!(c.markers >= 3);
    let _ = &mut c;
}

#[test]
fn every_transmit_rule_has_a_negative() {
    for &rule in Rs25Rule::ALL {
        match rule {
            Rs25Rule::Parity => {
                let cws = codewords(1100, CWM_CODEWORDS, None, None);
                let c = check(&cws, |i, w| if i == 50 { w[100] ^= 0x1F });
                assert_eq!(c.log.ids(), vec![rule.id()], "{:?}", c.log.v);
                assert!(c.pcs_log.is_empty() && c.pcs.log.is_empty());
            }
            Rs25Rule::Transcode => {
                let cws = codewords(1100, CWM_CODEWORDS, None, Some(80 * 40 + 7));
                let c = check(&cws, |_, _| {});
                assert_eq!(c.log.ids(), vec![rule.id()], "{:?}", c.log.v);
                assert!(c.pcs_log.is_empty());
            }
            Rs25Rule::CwmContent => {
                // BIP3 0x34; and a one bit in the final zero bit
                let cws = codewords(1100, CWM_CODEWORDS, Some(Box::new(|g, c| if g == 1 { c[24] ^= 1 })), None);
                let c = check(&cws, |_, _| {});
                assert_eq!(c.log.ids(), vec![rule.id()], "{:?}", c.log.v);
                let cws = codewords(1100, CWM_CODEWORDS, Some(Box::new(|g, c| if g == 1 { c[256] = 1 })), None);
                let c = check(&cws, |_, _| {});
                assert_eq!(c.log.ids(), vec![rule.id()], "{:?}", c.log.v);
            }
            Rs25Rule::CwmPeriod => {
                for p in [1023u64, 1025] {
                    let cws = codewords(2200, p, None, None);
                    let c = check(&cws, |_, _| {});
                    assert_eq!(c.log.ids(), vec![rule.id()], "period {p}: {:?}", c.log.v);
                }
            }
            Rs25Rule::Correction => {}
        }
    }
}

#[test]
fn receive_judge() {
    let r = Rs::new(528, 514);
    let msg: Vec<u16> = (0..514).map(|i| ((i * 37 + 11) % 1024) as u16).collect();
    let cw = r.encode(&msg);
    let mut j = Rs25RxJudge::new();
    let mut rx = cw.clone();
    for k in 0..7 {
        rx[3 + 17 * k] ^= 0x155;
    }
    j.codeword(1, &msg, &rx, &msg, false);
    assert!(j.log.is_empty());
    j.codeword(2, &msg, &rx, &rx[..514], false);
    assert_eq!(j.log.ids(), vec![Rs25Rule::Correction.id()]);
    let mut j = Rs25RxJudge::new();
    rx[3 + 17 * 7] ^= 0x2AA;
    j.codeword(3, &msg, &rx, &rx[..514], true);
    assert!(j.log.is_empty());
    j.codeword(4, &msg, &rx, &rx[..514], false);
    assert_eq!(j.log.ids(), vec![Rs25Rule::Correction.id()]);
}
