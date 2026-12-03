// SPDX-License-Identifier: GPL-3.0-or-later
//! Regression for the unsynchronised lazy per-node init of the C `si_pam4.c` (`SiP4Node[].inited`, `si_pam4_ensure`): threads
//! released by a barrier each drive their own lane of the same, never configured node; a thread that saw the node as not
//! initialised re-runs `SiPam4Configure` and wipes the other lanes' accumulated state. Every lane must end up bit-equal to a private
//! Rust model. This is the only test of its binary, so the C node is cold when the threads start.
use pcievhost::si::codec_si::SiNodeState;
use pcievhost::si::pam4::*;
use pcievhost_cref::si_pam4 as cp;
use std::sync::{Arc, Barrier};

/// Each node is cold exactly once, so every node of the library is one independent trial of the race.
const NODES: std::ops::Range<usize> = 1..49;
const THREADS: usize = 16;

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
                let syms: Vec<i32> = (0..64).map(|i| ((i * 7 + k * 5 + (i >> 2)) & 3) as i32).collect();
                let mut rrec = vec![0i32; 64];
                si_pam4_process_block(&mut sn, &syms, Some(&mut rrec), k);
                b.wait();
                let mut crec = vec![0i32; 64];
                // SAFETY: both buffers hold 64 elements; the first call performs the lazy node init.
                unsafe { cp::SiPam4ProcessBlock(syms.as_ptr(), crec.as_mut_ptr(), k as i32, node as i32) };
                assert_eq!(crec, rrec, "node {node} thread {k} recovered");
                let (mut ser, mut ber, mut n, mut se, mut be) = (0.0, 0.0, 0i64, 0i64, 0i64);
                // SAFETY: valid out-pointers.
                unsafe { cp::SiPam4GetBer(k as i32, node as i32, &mut ser, &mut ber, &mut n, &mut se, &mut be) };
                let (rser, rber, rn, rse, rbe) = si_pam4_get_ber(&sn, k);
                assert_eq!(
                    (ser.to_bits(), ber.to_bits(), n, se, be),
                    (rser.to_bits(), rber.to_bits(), rn, rse, rbe),
                    "node {node} thread {k} ber"
                );
            })
        })
        .collect();
    for h in hs {
        h.join().unwrap();
    }
}
