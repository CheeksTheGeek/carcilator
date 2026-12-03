// SPDX-License-Identifier: GPL-3.0-or-later
//! Regression for the unsynchronised lazy per-node init of the C `codec_si.c` (`SiNodeInited`, `si_ensure_inited`). Threads released
//! by a barrier each drive their own lane of the same, never configured node: a thread that saw the node as not initialised re-runs
//! `SiInit` and wipes the lane state (BER, eye, RNG, waveform history) that the others have already accumulated. Every lane must
//! end up bit-equal to a private Rust model. This is the only test of its binary, so the C node is cold when the threads start.
use pcievhost::si::codec_si::*;
use pcievhost_cref::si_codec_si as csi;
use std::sync::{Arc, Barrier};

/// Each node is cold exactly once, so every node of the library is one independent trial of the race.
const NODES: std::ops::Range<usize> = 1..49;
const THREADS: usize = 16;

fn sym(k: usize, i: usize) -> u32 {
    (((i * 2654435761 + k * 40503) >> 7) as u32) & 0xFFFF
}

#[test]
fn concurrent_first_use_of_a_node_is_deterministic() {
    for node in NODES {
        trial(node);
    }
}

fn trial(node: usize) {
    let barrier = Arc::new(Barrier::new(THREADS));
    let hs: Vec<_> = (0..THREADS)
        .map(|k| {
            let b = barrier.clone();
            std::thread::spawn(move || {
                let mut sn = SiNodeState::new(node);
                for i in 0..48 {
                    let t = si_process_symbol_tx(&mut sn, sym(k, i), k);
                    si_process_symbol_rx(&mut sn, t, k);
                }
                b.wait();
                let n = node as i32;
                for i in 0..48 {
                    // SAFETY: plain value arguments; the first call performs the lazy node init.
                    let t = unsafe { csi::SiProcessSymbolTx(sym(k, i), k as i32, n) };
                    unsafe { csi::SiProcessSymbolRx(t, k as i32, n) };
                }
                let (mut ber, mut bits, mut errs) = (0.0, 0i64, 0i64);
                // SAFETY: valid out-pointers.
                unsafe { csi::SiGetBer(k as i32, n, &mut ber, &mut bits, &mut errs) };
                let (rber, rbits, rerrs) = si_get_ber(&sn, k);
                assert_eq!((ber.to_bits(), bits, errs), (rber.to_bits(), rbits, rerrs), "node {node} thread {k} ber");
                for dir in 0..2usize {
                    // SAFETY: plain value arguments.
                    let r = unsafe { csi::SiGetRngState(k as i32, n, dir as i32) };
                    assert_eq!(r, si_get_rng_state(&sn, k, dir), "node {node} thread {k} rng dir {dir}");
                }
                let (mut h, mut w) = (0.0, 0.0);
                // SAFETY: valid out-pointers.
                unsafe { csi::SiGetEye(k as i32, n, &mut h, &mut w) };
                let (rh, rw) = si_get_eye(&sn, k);
                assert_eq!((h.to_bits(), w.to_bits()), (rh.to_bits(), rw.to_bits()), "node {node} thread {k} eye");
            })
        })
        .collect();
    for h in hs {
        h.join().unwrap();
    }
}
