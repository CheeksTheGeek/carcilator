// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Clean flows: both endpoints train, exchange TL frames, survive wire errors, and the checker reports nothing.
#![allow(clippy::needless_range_loop, clippy::collapsible_if)]

use opencapi::flit::*;
use opencapi::link::*;

fn dump(l: &Link) -> String {
    l.chk.violations().iter().take(8).map(|v| v.to_string()).collect::<Vec<_>>().join("\n")
}

#[test]
fn trains_in_every_category() {
    for cat in [Cat::Dl30, Cat::Dl31, Cat::Dl40] {
        let mut l = Link::new(cat);
        let t = l.train(5_000_000);
        assert!(l.trained(), "{cat:?} did not train by {t}");
        l.run_until(t + 100 * SLOT_PS);
        assert!(l.chk.violations().is_empty(), "{cat:?}\n{}", dump(&l));
    }
}

#[test]
fn frames_flow_both_ways() {
    for cat in [Cat::Dl30, Cat::Dl31, Cat::Dl40] {
        let mut l = Link::new(cat);
        l.train(5_000_000);
        let mut sent = [vec![], vec![]];
        for i in 0..30u8 {
            let side = (i % 2) as usize;
            let f = test_frame(i + 1, (i % 9) as usize);
            sent[side].push(f.clone());
            l.submit(side, f);
        }
        let t0 = l.now();
        l.run_until(t0 + 400 * SLOT_PS);
        for side in 0..2 {
            let mut got = vec![];
            while let Some(f) = l.poll(1 - side) {
                if f.ctl.iter().any(|&b| b != 0) || !f.data.is_empty() {
                    got.push(f);
                }
            }
            assert_eq!(got, sent[side], "{cat:?} side {side}");
        }
        assert!(l.chk.violations().is_empty(), "{cat:?}\n{}", dump(&l));
    }
}

#[test]
fn wire_errors_are_recovered_by_replay() {
    for cat in [Cat::Dl30, Cat::Dl31, Cat::Dl40] {
        let mut l = Link::new(cat);
        l.train(5_000_000);
        for i in 0..40u8 {
            l.submit(0, test_frame(i + 1, (i % 5) as usize));
            l.submit(1, test_frame(i + 100, ((i + 2) % 4) as usize));
        }
        // corrupt a few flits well after the training replay flits
        l.hit_flits[0] = vec![30, 31, 90];
        l.hit_flits[1] = vec![45, 120];
        let t0 = l.now();
        l.run_until(t0 + 2000 * SLOT_PS);
        assert!(l.chk.violations().is_empty(), "{cat:?}\n{}", dump(&l));
        assert!(l.ep[1].n_nacks > 0 || l.ep[0].n_nacks > 0, "no NACK happened");
        for side in 0..2 {
            let mut n = 0;
            while let Some(f) = l.poll(1 - side) {
                if f.ctl.iter().any(|&b| b != 0) || !f.data.is_empty() {
                    n += 1;
                }
            }
            assert_eq!(n, 40, "{cat:?} frames delivered to side {}", 1 - side);
        }
    }
}
