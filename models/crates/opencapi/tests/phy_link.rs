// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Real endpoint traffic (training, frames, replay, short idle flits, retraining) through the lane layer: `PhyTx` encodes every beat of both transmitters, `PhyChk` finds
//! nothing, `PhyRx` decodes exactly the beats that were sent.
#![allow(clippy::needless_range_loop)]

use opencapi::chk::ChkCfg;
use opencapi::ep::Cfg;
use opencapi::flit::*;
use opencapi::link::*;
use opencapi::phy::*;
use opencapi::phychk::*;
use opencapi::train::Beat;

fn through_phy(cat: Cat, short: bool, parity: bool) -> (usize, usize, usize) {
    let mut h = Cfg::new(cat, true);
    let mut d = Cfg::new(cat, false);
    h.short_idle = short;
    d.short_idle = short;
    let mut l = Link::with(h, d, ChkCfg::new(cat));
    l.keep_log = true;
    l.train(5_000_000);
    for i in 0..40u8 {
        l.submit(0, test_frame(i + 1, (i % 5) as usize));
        l.submit(1, test_frame(i + 100, ((i + 2) % 4) as usize));
    }
    l.hit_flits[0] = vec![30, 90];
    l.hit_flits[1] = vec![45];
    let t0 = l.now();
    l.run_until(t0 + 1500 * SLOT_PS);
    assert!(l.chk.violations().is_empty());
    let pcfg = PhyCfg { parity, ..Default::default() };
    let mut chk = PhyChk::new(PhyChkCfg { parity, ..Default::default() });
    let mut sent = [0usize; 2];
    let mut shorts = 0;
    let mut misaligned = 0;
    for d in 0..2 {
        let mut tx = PhyTx::new(pcfg.clone());
        let mut rx = PhyRx::new(pcfg.clone());
        let mut want = vec![];
        let mut got = vec![];
        let mut cyc = 0u64;
        for (dir, t, beat, _hit) in l.log.iter() {
            if *dir != d {
                continue;
            }
            // the cycle stream is contiguous: the beat starts where the previous one ended
            let cys = tx.beat(*t, beat);
            assert_eq!(cys[0].t, *t);
            if let Beat::Flit(f) = beat {
                shorts += (f.len == 16) as usize;
            }
            if matches!(beat, Beat::Block(_)) && !cyc.is_multiple_of(4) {
                misaligned += 1;
            }
            cyc += cys.len() as u64;
            chk.beat(d, *t, beat, &cys);
            for cy in &cys {
                if let Some((_, b)) = rx.cycle(cy) {
                    got.push(b);
                }
            }
            want.push(*beat);
        }
        assert_eq!(got.len(), want.len(), "dir {d}");
        for (i, (a, b)) in got.iter().zip(want.iter()).enumerate() {
            assert_eq!(a, b, "dir {d} beat {i}; before: {:?}", &want[i.saturating_sub(5)..i]);
        }
        sent[d] = want.len();
    }
    assert!(chk.violations().is_empty(), "{:?}", chk.violations().iter().take(4).collect::<Vec<_>>());
    (sent[0] + sent[1], shorts, misaligned)
}

#[test]
fn endpoint_traffic_round_trips_through_the_lane_layer() {
    for cat in [Cat::Dl30, Cat::Dl31, Cat::Dl40] {
        for parity in [false, true] {
            let (n, _, _) = through_phy(cat, false, parity);
            assert!(n > 3000, "{cat:?}: {n} beats");
        }
    }
}

#[test]
fn short_idle_traffic_round_trips_through_the_lane_layer() {
    let (n, shorts, mis) = through_phy(Cat::Dl31, true, true);
    assert!(n > 3000 && shorts > 100, "{n} {shorts}");
    assert_eq!(mis, 0, "a training block after short idles starts off a block boundary");
}
