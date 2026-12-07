// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Codec and credit-handshake tests of the R-tile interface (no checker).
mod common;
use common::*;
use rtile_axis::credit::{RxGrant, TxGen, PD};
use rtile_axis::{Cycle, Mode, RxPacker, Unpacker};

#[test]
fn rx_pack_unpack_round_trip_all_modes() {
    for mode in [Mode::X8, Mode::X16, Mode::X16W, Mode::X4] {
        let tlps = vec![cpld(1, 3), mwr(0xA000, 40), mrd(0x1000, 4, 2), mwr(0xB000, 8), cpld(3, 64)];
        let mut p = RxPacker::new(mode);
        for t in &tlps {
            p.push(t.clone());
        }
        let mut u = Unpacker::for_mode(mode, false);
        let mut got = Vec::new();
        let mut guard = 0;
        while !p.is_empty() && guard < 1000 {
            let c: Cycle = p.pop(&mut |_| true);
            got.extend(u.push(&c));
            guard += 1;
        }
        assert_eq!(got.len(), tlps.len(), "{mode:?}");
        for (a, b) in got.iter().zip(&tlps) {
            assert_eq!((&a.hdr, &a.data), (&b.hdr, &b.data), "{mode:?}");
        }
    }
}

#[test]
fn rx_start_follows_the_previous_tlp_and_sops_are_capped_at_three() {
    let mut p = RxPacker::new(Mode::X16W);
    for k in 0..6 {
        p.push(mrd(0x1000, 1, k));
    }
    let c = p.pop(&mut |_| true);
    assert_eq!(c.0.iter().filter(|s| s.sop).count(), 3.min(c.0.iter().filter(|s| s.sop).count()));
    assert!(c.0.iter().filter(|s| s.sop).count() <= 3);
    // the next cycle continues in the segment after the last used one
    let n1 = c.0.iter().rposition(|s| s.sop).expect("a segment");
    let c2 = p.pop(&mut |_| true);
    let first = c2.0.iter().position(|s| s.sop);
    assert!(first.is_none_or(|f| f == (n1 + 1) % 4), "next TLP starts in segment {first:?} after one ended in {n1}");
}

#[test]
fn rx_credit_gate_holds_a_tlp_until_granted() {
    let mut g = RxGrant::default();
    let mut ack = [false; 6];
    // init: 3 cycles of init with updates, then init low
    for i in 0..10 {
        let init = [(1..6).contains(&i); 6];
        let upd = [(3..5).contains(&i); 6];
        ack = g.step(init, upd, [3, 3, 3, 15, 15, 15]);
    }
    let _ = ack;
    assert!(g.ready());
    assert_eq!(g.avail[0], 6);
    let w = mwr(0, 16); // 1 header credit, 4 data credits
    assert!(g.take(w.hdr[0], 16));
    assert_eq!((g.avail[0], g.avail[PD]), (5, 26));
    let big = mwr(0, 64);
    assert!(g.take(big.hdr[0], 64)); // 16 data credits: 26 -> 10
    assert!(!g.take(big.hdr[0], 64), "data credits exhausted");
}

#[test]
fn tx_generator_reports_a_finite_and_an_infinite_grant() {
    let mut t = TxGen::default();
    let limits = [10, 7, 0, 100, 33, 0];
    let mut sums = [0u32; 6];
    let mut inf = [false; 6];
    let mut init_fell = [None; 6];
    let mut prev_init = [false; 6];
    for i in 0..400u64 {
        let started = i >= 5;
        let ack = [i >= 8; 6];
        let o = t.step(started, limits, ack);
        for k in 0..6 {
            if o.update[k] {
                assert!(!ack_missing(i, 8), "update before ack");
                sums[k] += o.cnt[k];
                inf[k] |= o.cnt[k] == 0;
                assert!(o.cnt[k] <= if k < 3 { 3 } else { 15 });
            }
            if prev_init[k] && !o.init[k] {
                init_fell[k] = Some(i);
            }
            prev_init[k] = o.init[k];
        }
    }
    assert_eq!(sums[0], 10);
    assert_eq!(sums[1], 7);
    assert_eq!(sums[3], 100);
    assert_eq!(sums[4], 33);
    assert!(inf[2] && inf[5] && !inf[0]);
    assert!(init_fell.iter().all(Option::is_some));
    assert!(t.steady());
    // later growth of a limit is reported by updates
    let mut grown = 0;
    for _ in 0..10 {
        let o = t.step(true, [12, 7, 0, 100, 33, 0], [true; 6]);
        grown += o.cnt[0];
    }
    assert_eq!(grown, 2);
}

fn ack_missing(i: u64, from: u64) -> bool {
    i < from
}
