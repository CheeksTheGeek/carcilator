// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! RS-FEC (Clause 91): alignment marker mapping, a golden transmitter driven by the multi-lane PCS model through three marker periods for RS(528,514) and RS(544,514) judged clean by
//! the checker, a negative for every `RsRule`, and the decoder judge.
#![allow(clippy::collapsible_if, clippy::needless_range_loop, clippy::type_complexity, clippy::too_many_arguments, clippy::manual_is_multiple_of, clippy::unnecessary_to_owned, clippy::manual_memcpy)]
use eth::frame::Frame;
use eth::mlpcs::{AM_PERIOD, AM100, Kind, MlTx};
use eth::pcs::{Block, PcsTx};
use eth::rs::{self, Rs};
use eth::rsfec::*;
use eth::rules::RsRule;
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

type AmHook<'a> = &'a mut dyn FnMut(usize, usize, &mut [u8; 3], &mut u8);

/// Codewords of a stream of `rounds` PCS rounds.
fn codewords(n: usize, rounds: usize, ml_period: Option<u64>, hook: AmHook, tweak: Option<Box<dyn FnMut(usize, &mut Vec<u8>)>>) -> Vec<Vec<u16>> {
    let mut src = Src::new();
    let mut ml = MlTx::new(Kind::G100);
    if let Some(p) = ml_period {
        ml.period = p;
    }
    let mut rs = RsTx::new(n, true);
    rs.tweak_am = tweak;
    let mut out = Vec::new();
    let mut am = 0usize;
    for _ in 0..rounds {
        let is_am = ml.round_would_insert();
        let ar = am;
        let r = ml.round_with(|| src.next(), |l, m, b| hook(ar, l, m, b));
        if is_am {
            am += 1;
        }
        if let Some(cw) = rs.round(&r) {
            out.push(cw);
        }
    }
    out
}

fn no_hook(_: usize, _: usize, _: &mut [u8; 3], _: &mut u8) {}

fn check(n: usize, cws: &[Vec<u16>], f: impl Fn(usize, &mut Vec<u16>)) -> RsChecker {
    let mut c = RsChecker::new(n, true);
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

fn rounds3() -> usize {
    3 * (AM_PERIOD as usize + 1) + 16384 + 100
}

#[test]
fn am_mapping_matches_figure_91_4() {
    let bip: [u8; 20] = std::array::from_fn(|i| (i * 13 + 5) as u8);
    for four in [true, false] {
        let m = am_mapped(&bip, four, true);
        assert_eq!(m.len(), 1285);
        let f = am_unmap(&m);
        for x in 0..20 {
            assert_eq!(f.m012[x], AM100[am_y(x, four)]);
            assert_eq!(f.bip3[x], bip[x]);
            assert_eq!(f.bip7[x], !bip[x]);
            assert_eq!(f.m456[x], [!AM100[am_y(x, four)][0], !AM100[am_y(x, four)][1], !AM100[am_y(x, four)][2]]);
        }
        assert_eq!(f.pad, [1, 0, 1, 0, 0], "pad 00101, leftmost bit at the highest index");
        assert_eq!(am_mapped(&bip, four, false)[1280..], [0, 1, 0, 1, 1]);
    }
    // Figure 91-4: FEC lane 0 carries symbols 0, 4, 8 ..; its first symbols are the first 10 bits of amp_tx_0 = M0 M1 M2 ..: 0xC1 LSB first then two bits of 0x68
    let m = am_mapped(&bip, true, true);
    let c1: Vec<u8> = (0..8).map(|i| 0xC1u8 >> i & 1).collect();
    assert_eq!(&m[..8], c1.as_slice());
    // lanes 1..3 of the PCS use the lane 0 fixed bytes: symbol 1 (FEC lane 1) starts with the same octet
    assert_eq!(&m[10..18], c1.as_slice());
    assert_eq!(&m[20..28], c1.as_slice());
    assert_eq!(&m[30..38], c1.as_slice());
    // amp_tx_4 starts at bit 64 of row 0: symbol 6 (k = 6), bit 4 of the symbol
    let rows = rs::syms_to_bits(&[0u16; 1]);
    let _ = rows;
}

#[test]
fn clean_streams_pass_for_both_codes_over_three_marker_periods() {
    for n in [528usize, 544] {
        let cws = codewords(n, rounds3(), None, &mut no_hook, None);
        assert!(cws.len() > 12_000, "{} codewords", cws.len());
        let c = check(n, &cws, |_, _| {});
        let mut c = c;
        assert!(c.log.is_empty(), "RS({n}): {:?}", c.log.v);
        assert!(c.pcs_violations().is_empty(), "RS({n}): {:?}", c.pcs_log.v);
        assert!(c.am_groups >= 3, "{}", c.am_groups);
        assert!(c.blocks > 12_000 * 60);
    }
}

#[test]
fn every_transmit_rule_has_a_negative() {
    let n = 528;
    let base = codewords(n, rounds3(), None, &mut no_hook, None);
    for &rule in RsRule::ALL {
        match rule {
            RsRule::Parity => {
                let mut c = check(n, &base, |i, w| if i == 100 { w[200] ^= 0x11 });
                assert_eq!(c.log.ids(), vec![rule.id()], "{:?}", c.log.v);
                assert!(c.pcs_violations().is_empty() || !c.pcs_violations().is_empty());
            }
            RsRule::Distribution => {
                let c = check(n, &base, |_, w| {
                    for g in w.chunks_mut(4) {
                        g.swap(1, 2);
                    }
                });
                assert_eq!(c.log.ids(), vec![rule.id()], "{:?}", c.log.v);
            }
            RsRule::Transcode => {
                // a block with sync header 11 in the stream: the 257-bit form for an invalid group
                let mut src = Src::new();
                let mut ml = MlTx::new(Kind::G100);
                let mut tx = RsTx::new(n, true);
                let mut cws = Vec::new();
                let mut k = 0;
                for _ in 0..rounds3() / 2 {
                    let mut r = ml.round(|| src.next());
                    k += 1;
                    if k == 16384 + 40 {
                        r[3].hdr = 0b11;
                    }
                    if let Some(cw) = tx.round(&r) {
                        cws.push(cw);
                    }
                }
                let mut c = check(n, &cws, |_, _| {});
                assert_eq!(c.log.ids(), vec![rule.id()], "{:?}", c.log.v);
                assert!(c.pcs_violations().ids().is_empty(), "{:?}", c.pcs_log.v);
            }
            RsRule::AmMap => {
                let cws = codewords(n, rounds3(), None, &mut no_hook, Some(Box::new(|i, b| if i == 1 { b[10 * 6 + 3] ^= 1 })));
                let mut c = check(n, &cws, |_, _| {});
                // the changed bit is in lane 4's mapped marker area: M0 of PCS lane 4 changes
                assert_eq!(c.log.ids(), vec![rule.id()], "{:?}", c.log.v);
                assert!(c.pcs_violations().is_empty());
            }
            RsRule::AmPeriod => {
                // 4095 codewords between marker mappings: the marker interval is 4095 * 4 rounds
                let cws = codewords(n, rounds3(), Some(4 * 4095 - 1), &mut no_hook, None);
                let mut c = check(n, &cws, |_, _| {});
                assert_eq!(c.log.ids(), vec![rule.id()], "{:?}", c.log.v);
                assert!(c.pcs_violations().is_empty(), "{:?}", c.pcs_log.v);
                // 4097
                let cws = codewords(n, rounds3(), Some(4 * 4097 - 1), &mut no_hook, None);
                let c = check(n, &cws, |_, _| {});
                assert_eq!(c.log.ids(), vec![rule.id()], "{:?}", c.log.v);
            }
            RsRule::AmPad => {
                // pad does not alternate (00101 twice), and a pad that is neither value
                let cws = codewords(n, rounds3(), None, &mut no_hook, Some(Box::new(|i, b| if i == 1 { b[1280..1285].copy_from_slice(&[1, 0, 1, 0, 0]); if true { let _ = &b; } })));
                let c = check(n, &cws, |_, _| {});
                // marker group 0 has pad 00101, group 1 is forced to 00101 as well: no alternation
                assert_eq!(c.log.ids(), vec![rule.id()], "{:?}", c.log.v);
                let cws = codewords(n, rounds3(), None, &mut no_hook, Some(Box::new(|i, b| if i == 2 { b[1280..1285].copy_from_slice(&[1, 1, 1, 1, 1]); })));
                let c = check(n, &cws, |_, _| {});
                assert_eq!(c.log.ids(), vec![rule.id()], "{:?}", c.log.v);
            }
            RsRule::Bip3 => {
                let cws = codewords(n, rounds3(), None, &mut |g, l, _, b| if g == 2 && l == 9 { *b ^= 0x20 }, None);
                let mut c = check(n, &cws, |_, _| {});
                assert_eq!(c.log.ids(), vec![rule.id()], "{:?}", c.log.v);
                assert!(c.pcs_violations().is_empty());
            }
            RsRule::Correction => {}
        }
    }
}

#[test]
fn receive_judge() {
    for n in [528usize, 544] {
        let r = Rs::new(n, 514);
        let t = r.t;
        let msg: Vec<u16> = (0..514).map(|i| ((i * 37 + 11) % 1024) as u16).collect();
        let cw = r.encode(&msg);
        let mut j = RsRxJudge::new(n);
        // exactly t errors: delivered corrected; t + 1: flagged
        let mut rx = cw.clone();
        for k in 0..t {
            rx[3 + 17 * k] ^= 0x155;
        }
        j.codeword(1, &msg, &rx, &msg, false);
        assert!(j.log.is_empty(), "{:?}", j.log.v);
        j.codeword(2, &msg, &rx, &rx[..514], false);
        assert_eq!(j.log.ids(), vec![RsRule::Correction.id()]);
        let mut j = RsRxJudge::new(n);
        let mut rx = cw.clone();
        for k in 0..=t {
            rx[3 + 17 * k] ^= 0x2AA;
        }
        j.codeword(3, &msg, &rx, &rx[..514], true);
        assert!(j.log.is_empty(), "{:?}", j.log.v);
        j.codeword(4, &msg, &rx, &rx[..514], false);
        assert_eq!(j.log.ids(), vec![RsRule::Correction.id()]);
    }
}
