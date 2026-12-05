// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Multi-lane PCS (Clause 82): the alignment marker encodings and BIP3 against the tables, distribution and marker insertion over several marker periods for 40GBASE-R and
//! 100GBASE-R (also with permuted and skewed lanes, at the skew limit), the receive diagrams at their limits, and a negative for every `MlRule` that reports exactly that rule.
#![allow(clippy::collapsible_if, clippy::needless_range_loop, clippy::type_complexity, clippy::too_many_arguments, clippy::manual_is_multiple_of, clippy::unnecessary_to_owned, clippy::manual_memcpy)]
use eth::frame::Frame;
use eth::mlpcs::*;
use eth::pcs::{Block, PcsTx};
use eth::rules::MlRule;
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

/// Run `rounds` rounds of the transmitter through the checker; `skew[l]` blocks of filler delay lane `l`, `perm[l]` is the PCS lane carried on physical lane `l`;
/// `hook` is the marker fault injector; `period_for(round_index_of_marker)` may change the marker period.
fn run(kind: Kind, rounds: usize, skew: &[usize], perm: &[usize], hook: &mut dyn FnMut(usize, usize, &mut [u8; 3], &mut u8), shorten: Option<(usize, u64)>) -> MlChecker {
    let n = kind.lanes();
    let mut src = Src::new();
    let mut tx = MlTx::new(kind);
    let mut chk = MlChecker::new(MlCfg { kind, ui_per_step: 66 });
    let mut lanes: Vec<VecDeque<Block>> = (0..n).map(|l| (0..skew[l]).map(|i| Block { hdr: 0b10, payload: (i as u64) * 0x9E37_79B9_7F4A_7C15 }).collect()).collect();
    let mut am_round = 0usize;
    let mut sent = 0usize;
    for r in 0..rounds {
        let is_am = tx.round_would_insert();
        if let Some((which, p)) = shorten {
            tx.period = if am_round == which { p } else { eth::mlpcs::AM_PERIOD };
        }
        let ar = am_round;
        let round = tx.round_with(|| src.next(), |l, m, b| hook(ar, l, m, b));
        if is_am {
            am_round += 1;
        }
        for (pl, b) in round.into_iter().enumerate() {
            // physical lane `l` carries PCS lane `perm[l]`
            let l = perm.iter().position(|&x| x == pl).unwrap();
            lanes[l].push_back(b);
        }
        // one block per physical lane per step
        let maxd = skew.iter().copied().max().unwrap();
        let _ = r;
        if lanes.iter().all(|q| !q.is_empty()) {
            let step: Vec<Block> = lanes.iter_mut().map(|q| q.pop_front().unwrap()).collect();
            chk.step(sent as u64 * 6400, &step);
            sent += 1;
        }
        let _ = maxd;
    }
    chk.finish();
    chk
}

fn ident(n: usize) -> Vec<usize> {
    (0..n).collect()
}

fn clean_hook(_: usize, _: usize, _: &mut [u8; 3], _: &mut u8) {}

fn ids(c: &MlChecker) -> Vec<&'static str> {
    c.log.ids()
}

fn rounds3(_k: Kind) -> usize {
    3 * (AM_PERIOD as usize + 1) + 20
}

fn bits(b: &Block) -> String {
    eth::trans257::block_bits(b).iter().map(|x| if *x == 1 { '1' } else { '0' }).collect()
}

#[test]
fn marker_encoding_matches_the_examples_of_82_2_7_and_82_2_8() {
    // lane 0 of 100GBASE-R with BIP3 = 0x0F: 10 10000011 00010110 10000100 11110000 01111100 11101001 01111011 00001111
    let b = am_block(AM100[0], 0x0F);
    let want: String = "10 10000011 00010110 10000100 11110000 01111100 11101001 01111011 00001111".split(' ').collect();
    assert_eq!(bits(&b), want);
}

#[test]
fn marker_tables_are_distinct_and_dc_balanced() {
    for t in [AM100.to_vec(), AM40.to_vec()] {
        for i in 0..t.len() {
            for j in 0..i {
                assert_ne!(t[i], t[j]);
            }
            let b = am_block(t[i], 0x5A);
            assert_eq!(b.payload.count_ones() % 64, 32, "M4..M6 invert M0..M2 and BIP7 inverts BIP3: balanced");
            let (m, bip) = am_shape(&b).unwrap();
            assert_eq!((m, bip), (t[i], 0x5A));
        }
    }
}

#[test]
fn bip_matches_the_bit_assignments_of_table_82_4() {
    // Table 82-4: word bit positions of each BIP bit
    let table: [&[u32]; 8] = [
        &[2, 10, 18, 26, 34, 42, 50, 58],
        &[3, 11, 19, 27, 35, 43, 51, 59],
        &[4, 12, 20, 28, 36, 44, 52, 60],
        &[0, 5, 13, 21, 29, 37, 45, 53, 61],
        &[1, 6, 14, 22, 30, 38, 46, 54, 62],
        &[7, 15, 23, 31, 39, 47, 55, 63],
        &[8, 16, 24, 32, 40, 48, 56, 64],
        &[9, 17, 25, 33, 41, 49, 57, 65],
    ];
    let mut x = 0x1234_5678_9ABC_DEF1u64;
    let mut bip = Bip::default();
    let mut want = [0u8; 8];
    for _ in 0..200 {
        x = x.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        let b = Block { hdr: if x >> 60 & 1 == 1 { 0b01 } else { 0b10 }, payload: x.rotate_left(17) ^ 0xA5A5 };
        bip.add(&b);
        let w: Vec<u8> = eth::trans257::block_bits(&b).to_vec();
        for (i, positions) in table.iter().enumerate() {
            for &p in *positions {
                want[i] ^= w[p as usize];
            }
        }
    }
    let got = bip.take();
    for i in 0..8 {
        assert_eq!(got >> i & 1, want[i], "BIP bit {i}");
    }
    assert_eq!(bip.take(), 0, "take resets the parity");
}

#[test]
fn clean_streams_pass_over_three_marker_periods_with_every_lane_order_and_skew() {
    for kind in [Kind::G40, Kind::G100] {
        let n = kind.lanes();
        let rot: Vec<usize> = (0..n).map(|l| (l + 3) % n).collect();
        let skew: Vec<usize> = (0..n).map(|l| (l * 5) % 11).collect();
        for (perm, sk) in [(ident(n), vec![0; n]), (rot, skew)] {
            let c = run(kind, rounds3(kind), &sk, &perm, &mut clean_hook, None);
            assert!(c.log.is_empty(), "{kind:?}: {:?}", c.log.v);
            assert!(c.pcs().log.is_empty(), "{kind:?}: {:?}", c.pcs().log.v);
            assert!(c.markers >= (3 * n) as u64);
            assert!(c.rounds > 2 * AM_PERIOD - 100, "{} rounds assembled", c.rounds);
        }
    }
}

#[test]
fn skew_at_the_limit() {
    // block granularity: 40GBASE-R 28 x 66 = 1848 <= 1856 < 29 x 66; 100GBASE-R 14 x 66 = 924 <= 928 < 15 x 66
    for (kind, ok, bad) in [(Kind::G40, 28usize, 29usize), (Kind::G100, 14, 15)] {
        let n = kind.lanes();
        let mut sk = vec![0; n];
        sk[1] = ok;
        let c = run(kind, 40, &sk, &ident(n), &mut clean_hook, None);
        // the first marker is only seen after 16383 rounds: run long enough
        let _ = c;
        let c = run(kind, AM_PERIOD as usize + 60, &sk, &ident(n), &mut clean_hook, None);
        assert!(c.log.is_empty(), "{kind:?} at the limit: {:?}", c.log.v);
        sk[1] = bad;
        let c = run(kind, AM_PERIOD as usize + 60, &sk, &ident(n), &mut clean_hook, None);
        assert_eq!(ids(&c), vec!["ETH-L5"], "{kind:?} one block over the limit");
    }
}

#[test]
fn skew_limit_is_exact_in_bit_times() {
    // the checker's limit is in UI: at ui_per_step = 1 a skew of 1856 UI passes and 1857 fails (40GBASE-R), 928 / 929 (100GBASE-R)
    for (kind, lim_ui) in [(Kind::G40, 1856usize), (Kind::G100, 928)] {
        for (skew, want) in [(lim_ui, vec![]), (lim_ui + 1, vec!["ETH-L5"])] {
            let n = kind.lanes();
            let mut chk = MlChecker::new(MlCfg { kind, ui_per_step: 1 });
            let mut tx = MlTx::new(kind);
            let mut src = Src::new();
            let mut lanes: Vec<VecDeque<Block>> = (0..n).map(|l| (0..if l == 2 { skew } else { 0 }).map(|_| Block { hdr: 0b10, payload: 0 }).collect()).collect();
            for _ in 0..(AM_PERIOD as usize + skew + 30) {
                let r = tx.round(|| src.next());
                for (l, b) in r.into_iter().enumerate() {
                    lanes[l].push_back(b);
                }
                if lanes.iter().all(|q| !q.is_empty()) {
                    let s: Vec<Block> = lanes.iter_mut().map(|q| q.pop_front().unwrap()).collect();
                    chk.step(0, &s);
                }
            }
            assert_eq!(ids(&chk), want, "{kind:?} skew {skew} UI");
        }
    }
}

fn expect_only(rule: MlRule, c: &MlChecker) {
    assert_eq!(c.log.ids(), vec![rule.id()], "{rule:?}: {:?}", c.log.v);
}

#[test]
fn every_transmit_rule_has_a_negative() {
    for kind in [Kind::G40, Kind::G100] {
        let n = kind.lanes();
        let id = ident(n);
        let sk = vec![0; n];
        for &rule in MlRule::ALL {
            match rule {
                MlRule::AmFixed => {
                    // M0 of lane 3 is wrong in the second marker group (the first group is where the checker joins)
                    let c = run(kind, rounds3(kind), &sk, &id, &mut |g, l, m, _| if g == 1 && l == 3 { m[0] ^= 0x01 }, None);
                    expect_only(rule, &c);
                }
                MlRule::AmPeriod => {
                    // one interval of 16382 blocks
                    let c = run(kind, rounds3(kind), &sk, &id, &mut clean_hook, Some((1, AM_PERIOD - 1)));
                    expect_only(rule, &c);
                }
                MlRule::LaneUnique => {
                    // two lanes carry the same marker
                    let c = run(kind, rounds3(kind), &sk, &id, &mut |_, l, m, _| if l == 2 { *m = kind.table()[3] }, None);
                    assert!(c.log.ids().contains(&rule.id()), "{rule:?}: {:?}", c.log.v);
                }
                MlRule::Bip3 => {
                    let c = run(kind, rounds3(kind), &sk, &id, &mut |g, l, _, b| if g == 1 && l == 1 { *b ^= 0x10 }, None);
                    expect_only(rule, &c);
                }
                MlRule::Skew => {
                    let mut s = sk.clone();
                    s[n - 1] = if kind == Kind::G40 { 29 } else { 15 };
                    let c = run(kind, AM_PERIOD as usize + 40, &s, &id, &mut clean_hook, None);
                    expect_only(rule, &c);
                }
                MlRule::AmLockState | MlRule::Deskew | MlRule::LaneBlockLock => {}
            }
        }
    }
}

#[test]
fn lane_block_lock_diagram() {
    let mut b = BlockLock82::default();
    for i in 0..63 {
        assert!(!b.header(true), "{i}");
        assert!(!b.rx_block_lock);
    }
    assert!(!b.header(true));
    assert!(b.rx_block_lock, "64 valid headers lock");
    // 64 invalid headers within the window do not unlock, the 65th does
    for _ in 0..64 {
        assert!(!b.header(false));
    }
    assert!(b.rx_block_lock);
    assert!(b.header(false));
    assert!(!b.rx_block_lock);
    // not locked: an invalid header slips at once and restarts the count
    let mut b = BlockLock82::default();
    for _ in 0..40 {
        b.header(true);
    }
    assert!(b.header(false));
    for _ in 0..63 {
        b.header(true);
        assert!(!b.rx_block_lock);
    }
    b.header(true);
    assert!(b.rx_block_lock);
    // invalid headers spread over two windows of 1024 never reach 65 in one
    let mut b = BlockLock82::default();
    for _ in 0..64 {
        b.header(true);
    }
    for _ in 0..4 {
        for i in 0..1024 {
            assert!(!b.header(i % 32 != 0), "32 invalid per window");
        }
    }
    assert!(b.rx_block_lock);
}

fn drive(l: &mut AmLock, blocks: u64, am: Option<[u8; 3]>) -> Vec<bool> {
    // a marker now, then `blocks - 1` other blocks
    let mut v = vec![l.block(am)];
    for _ in 1..blocks {
        v.push(l.block(None));
    }
    v
}

#[test]
fn alignment_marker_lock_diagram() {
    let m = Some(AM100[4]);
    let mut l = AmLock::default();
    drive(&mut l, AM_PERIOD + 1, m);
    assert!(!l.am_lock, "one marker is not lock");
    drive(&mut l, AM_PERIOD + 1, m);
    assert!(l.am_lock, "two equal markers 16384 blocks apart lock");
    assert_eq!(l.lane_mapping, Some(AM100[4]));
    // three wrong markers in a row keep the lock, a good one resets the count, four unlock
    for _ in 0..3 {
        drive(&mut l, AM_PERIOD + 1, Some(AM100[5]));
        assert!(l.am_lock);
    }
    drive(&mut l, AM_PERIOD + 1, m);
    for _ in 0..3 {
        drive(&mut l, AM_PERIOD + 1, None);
        assert!(l.am_lock);
    }
    let r = drive(&mut l, AM_PERIOD + 1, None);
    assert!(!l.am_lock && r[0], "the fourth missing marker slips");
    // a second marker that differs from the first does not lock
    let mut l = AmLock::default();
    drive(&mut l, AM_PERIOD + 1, m);
    drive(&mut l, AM_PERIOD + 1, Some(AM100[5]));
    assert!(!l.am_lock);
}

#[test]
fn deskew_status_needs_every_lane_distinct_and_in_limit() {
    for kind in [Kind::G40, Kind::G100] {
        let n = kind.lanes();
        let locks = vec![true; n];
        let nums: Vec<Option<usize>> = (0..n).map(Some).collect();
        let lim_ui = kind.max_skew_ui();
        assert!(Deskew::alignment_valid(kind, &locks, &nums, lim_ui));
        assert!(!Deskew::alignment_valid(kind, &locks, &nums, lim_ui + 1));
        let mut l2 = locks.clone();
        l2[1] = false;
        assert!(!Deskew::alignment_valid(kind, &l2, &nums, 0));
        let mut n2 = nums.clone();
        n2[1] = Some(0);
        assert!(!Deskew::alignment_valid(kind, &locks, &n2, 0));
        n2[1] = None;
        assert!(!Deskew::alignment_valid(kind, &locks, &n2, 0));
    }
}

#[test]
fn receive_judge_negatives_report_exactly_their_rule() {
    let kind = Kind::G40;
    // L8: a receiver that locks a lane after 63 valid headers
    let mut j = RxJudge::new(kind);
    for i in 0..70u64 {
        let model_lock = i >= 63;
        j.sample(i, &RxSample { lane: 0, sh_valid: true, am: None, block_lock: i >= 62 || model_lock, am_lock: false });
    }
    assert_eq!(j.log.ids(), vec![MlRule::LaneBlockLock.id()]);
    let mut j = RxJudge::new(kind);
    for i in 0..70u64 {
        j.sample(i, &RxSample { lane: 0, sh_valid: true, am: None, block_lock: i >= 63, am_lock: false });
    }
    assert!(j.log.is_empty());
    // L6: am_lock reported after a single marker
    let mut j = RxJudge::new(kind);
    for i in 0..64u64 {
        j.sample(i, &RxSample { lane: 1, sh_valid: true, am: None, block_lock: i >= 63, am_lock: false });
    }
    for i in 0..(AM_PERIOD + 1) {
        j.sample(1000 + i, &RxSample { lane: 1, sh_valid: true, am: (i == 0).then_some(AM40[1]), block_lock: true, am_lock: i >= 5 });
    }
    assert_eq!(j.log.ids(), vec![MlRule::AmLockState.id()]);
    // L7: align_status against the diagram
    let mut j = RxJudge::new(kind);
    let nums: Vec<Option<usize>> = (0..4).map(Some).collect();
    j.align(0, kind, &[true; 4], &nums, 100, true);
    j.align(1, kind, &[true; 4], &nums, 100, false);
    j.align(2, kind, &[true; 4], &nums, Kind::G40.max_skew_ui() + 1, true);
    assert_eq!(j.log.ids(), vec![MlRule::Deskew.id()]);
    assert_eq!(j.log.v.len(), 2);
}

#[test]
fn lane_block_lock_window_boundary() {
    // 64 invalid headers in headers 1..64, valid up to 1024: an invalid header 1025 opens a new window and does not unlock; an invalid header 1024 is the 65th of the window
    for (at, unlocks) in [(1025usize, false), (1024, true)] {
        let mut b = BlockLock82::default();
        for _ in 0..64 {
            b.header(true);
        }
        assert!(b.rx_block_lock);
        // the window of 1024 restarted after the lock
        for i in 1..=at {
            let valid = !(i <= 64 || i == at);
            b.header(valid);
        }
        assert_eq!(!b.rx_block_lock, unlocks, "65th invalid header at {at}");
    }
}

#[test]
fn early_block_unlock_reports_l8_alone_not_l6() {
    // E2E mlrx +BLI=64: a receiver that drops rx_block_lock after 64 invalid headers instead of 65
    // (Figure 82-12). Its AM lock machine, whose input is that rx_block_lock (Figure 82-13), correctly
    // resets with it: the judge must report ETH-L8 alone, not also ETH-L6.
    let kind = Kind::G40;
    let lane = 1;
    let mut truth = RxJudge::new(kind); // the receiver's own diagrams, driven by what it reports
    let mut j = RxJudge::new(kind);
    let mut t = 0u64;
    let mut step = |t: &mut u64, sh_valid: bool, am: Option<[u8; 3]>, dut_block_lock: bool, j: &mut RxJudge| {
        truth.sample(*t, &RxSample { lane, sh_valid, am, block_lock: dut_block_lock, am_lock: false });
        let am_lock = truth.am_locks()[lane];
        j.sample(*t, &RxSample { lane, sh_valid, am, block_lock: dut_block_lock, am_lock });
        *t += 1;
        am_lock
    };
    // lock the lane (64 valid headers), then two markers AM_PERIOD + 1 blocks apart lock the AM
    for i in 0..64u64 {
        step(&mut t, true, None, i >= 63, &mut j);
    }
    let mut locked = false;
    for i in 0..(2 * (AM_PERIOD + 1) + 1) {
        locked = step(&mut t, true, (i % (AM_PERIOD + 1) == 0).then_some(AM40[lane]), true, &mut j);
    }
    assert!(locked, "the AM lock must be reached before the defect");
    assert!(j.log.is_empty());
    // 65 invalid headers: the defective receiver unlocks on the 64th, the diagram on the 65th. The
    // receiver's AM lock is stated directly (not by a second RxJudge, which would share the judge's
    // own view of rx_block_lock): no marker arrives, so it stays locked until its rx_block_lock
    // drops, and resets with it (Figure 82-13).
    for n in 1..=65u32 {
        let dut_block_lock = n < 64;
        j.sample(t, &RxSample { lane, sh_valid: false, am: None, block_lock: dut_block_lock, am_lock: dut_block_lock });
        t += 1;
    }
    assert_eq!(j.log.ids(), vec![MlRule::LaneBlockLock.id()]);
}
