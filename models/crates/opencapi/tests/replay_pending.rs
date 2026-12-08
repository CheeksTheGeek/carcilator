// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Decision pinned (DL 2.0 Figure 6-1, 9): a flit with a bad CRC that arrives while the receiver is in replay pending is discarded before the CRC
//! check is made, so it requests no new NACK sequence; it only restarts the count of consecutive good replay flits. A replay sequence that has lost a
//! flit therefore never reaches nine, and the link recovers by the forward progress retrain (OC-DL-18), keeping every frame.

use opencapi::flit::*;
use opencapi::link::*;
use opencapi::train::Beat;

fn run(cat: Cat, hits: &[u64]) -> Link {
    let mut l = Link::new(cat);
    l.keep_log = true;
    l.train(5_000_000);
    for i in 0..40u8 {
        l.submit(0, test_frame(i + 1, (i % 5) as usize));
    }
    l.hit_flits[0] = hits.to_vec();
    let t0 = l.now();
    l.run_until(t0 + 200_000_000);
    l
}

/// Indices (among the flits of direction `d`) of the replay flits, and the number of separate NACK sequences.
fn replay_flits(l: &Link, d: usize, cat: Cat) -> (Vec<u64>, usize) {
    let (mut idx, mut seqs, mut prev, mut n) = (vec![], 0, false, 0u64);
    for (dir, _, b, _) in &l.log {
        if *dir != d {
            continue;
        }
        if let Beat::Flit(f) = b {
            let rep = f.kind() == Kind::Replay;
            let nack = rep && f.fields(cat).nack;
            if rep {
                idx.push(n);
            }
            if nack && !prev {
                seqs += 1;
            }
            prev = nack;
            n += 1;
        }
    }
    (idx, seqs)
}

fn delivered(l: &mut Link) -> usize {
    let mut n = 0;
    while let Some(f) = l.poll(1) {
        if f.ctl.iter().any(|&b| b != 0) || !f.data.is_empty() {
            n += 1;
        }
    }
    n
}

#[test]
fn bad_flit_in_pending_replay_sends_no_new_nack() {
    for cat in [Cat::Dl30, Cat::Dl31, Cat::Dl40] {
        // reference: one wire error, one NACK sequence, one replay, no retrain
        let mut base = run(cat, &[30]);
        let (_, nacks) = replay_flits(&base, 1, cat);
        assert_eq!(nacks, 1, "{cat:?} baseline NACK sequences");
        assert_eq!(base.ep[1].n_retrains + base.ep[0].n_retrains, 0, "{cat:?} baseline retrains");
        assert_eq!(delivered(&mut base), 40);
        let (rep0, _) = replay_flits(&base, 0, cat);
        // the first replay flit of the sequence without NACK that answers the error (the first one after the error flit)
        let first = *rep0.iter().find(|&&i| i > 30).expect("replay sequence");
        // a second error inside that sequence
        let mut l = run(cat, &[30, first + 3]);
        let (_, nacks2) = replay_flits(&l, 1, cat);
        assert_eq!(nacks2, 1, "{cat:?}: a bad flit while replay is pending must not start another NACK sequence");
        assert!(l.ep[1].n_retrains >= 1, "{cat:?} recovery is a forward progress retrain");
        let v = l.chk.violations();
        assert!(v.is_empty(), "{cat:?}\n{}", v.iter().take(5).map(|v| v.to_string()).collect::<Vec<_>>().join("\n"));
        assert_eq!(delivered(&mut l), 40, "{cat:?} frames after recovery");
    }
}
