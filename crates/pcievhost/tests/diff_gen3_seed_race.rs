// SPDX-License-Identifier: GPL-3.0-or-later
//! Regression for the unsynchronised lazy init of the C `codec_gen3.c` seed table (`Gen3SeedTableReady`): 32 threads released by a
//! barrier make the first `Gen3LaneSeedValue` calls together and every value must equal the Rust port. This is the only test of
//! its binary, so the C table is still cold when the threads start.
use pcievhost::codec_gen3 as rs;
use pcievhost_cref::codec_gen3 as c;
use std::sync::{Arc, Barrier};

#[test]
fn concurrent_first_call_is_deterministic() {
    const N: usize = 32;
    let barrier = Arc::new(Barrier::new(N));
    let hs: Vec<_> = (0..N)
        .map(|k| {
            let b = barrier.clone();
            std::thread::spawn(move || {
                b.wait();
                for lane in 0..rs::MAX_GEN3_LANES as i32 {
                    let l = (lane + k as i32) % rs::MAX_GEN3_LANES as i32;
                    assert_eq!(unsafe { c::Gen3LaneSeedValue(l) }, rs::gen3_lane_seed_value(l), "thread {k} lane {l}");
                }
            })
        })
        .collect();
    for h in hs {
        h.join().unwrap();
    }
}
