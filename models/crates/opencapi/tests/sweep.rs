// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! 20-seed sweep of the clean flows: random traffic and wire errors in both directions, all three categories (short idles on some), the checker reports nothing
//! and every frame is delivered exactly once and in order.
#![allow(clippy::needless_range_loop, clippy::collapsible_if)]

use opencapi::flit::*;
use opencapi::link::*;
use periph::Rng;

#[test]
fn seed_sweep_random_traffic_and_wire_errors() {
    let mut runs = 0;
    let mut nacks = 0;
    for seed in 1..=20u64 {
        for cat in [Cat::Dl30, Cat::Dl31, Cat::Dl40] {
            let mut r = Rng::new(seed * 7919 + cat as u64);
            let mut h = opencapi::ep::Cfg::new(cat, true);
            let mut d = opencapi::ep::Cfg::new(cat, false);
            let short = cat == Cat::Dl31 && r.below(2) == 0;
            h.short_idle = short;
            d.short_idle = short;
            let mut l = Link::with(h, d, opencapi::chk::ChkCfg::new(cat));
            l.train(5_000_000);
            let n = 20 + r.below(40) as usize;
            let mut sent = [vec![], vec![]];
            for i in 0..n {
                for side in 0..2 {
                    let f = test_frame((i as u8).wrapping_mul(3).wrapping_add(side as u8 * 100) | 1, r.below(9) as usize);
                    sent[side].push(f.clone());
                    l.submit(side, f);
                }
            }
            for d in 0..2 {
                for _ in 0..r.below(5) {
                    let h = 12 + r.below(150);
                    l.hit_flits[d].push(h);
                }
            }
            let t0 = l.now();
            l.run_until(t0 + 40_000 * SLOT_PS);
            let v: Vec<String> = l.chk.violations().iter().take(5).map(|v| v.to_string()).collect();
            assert!(v.is_empty(), "seed {seed} {cat:?} short {short}\n{}", v.join("\n"));
            nacks += l.ep[0].n_nacks + l.ep[1].n_nacks;
            for side in 0..2 {
                let mut got = vec![];
                while let Some(f) = l.poll(1 - side) {
                    if f.ctl.iter().any(|&b| b != 0) || !f.data.is_empty() {
                        got.push(f);
                    }
                }
                assert_eq!(got.len(), sent[side].len(), "seed {seed} {cat:?} short {short} side {side}: delivered {} of {}", got.len(), sent[side].len());
                assert_eq!(got, sent[side], "seed {seed} {cat:?} side {side}");
            }
            runs += 1;
        }
    }
    assert_eq!(runs, 60);
    assert!(nacks > 20, "the sweep must exercise NACK replays ({nacks})");
    eprintln!("sweep: {runs} runs, {nacks} NACK flits received");
}
