// SPDX-License-Identifier: GPL-3.0-or-later
//! Regression for the flaky `diff_fec::diff_encode_decode_random` (2 of 100 runs failed at case 0): the C `FecEncode` builds its GF tables
//! lazily and unsynchronised (`gf_init`), so threads making the first call together corrupted the shared generator polynomial. This test
//! is the only one of its binary: 32 threads released together by a barrier make the first C call concurrently, and each result must equal
//! the Rust port. `pcievhost_cref::fec` serialises the first call; without that the run fails most of the time.
use pcievhost::fec::fec_encode;
use pcievhost_cref::fec as c;
use std::sync::{Arc, Barrier};

#[test]
fn concurrent_first_call_is_deterministic() {
    const N: usize = 32;
    let barrier = Arc::new(Barrier::new(N));
    let hs: Vec<_> = (0..N)
        .map(|k| {
            let b = barrier.clone();
            std::thread::spawn(move || {
                let mut a = [0u8; 800];
                for (i, x) in a.iter_mut().enumerate().take(256) {
                    *x = (i as u8).wrapping_mul(31).wrapping_add(k as u8 | 1);
                }
                let mut r = a;
                fec_encode(&mut r, 256);
                b.wait();
                unsafe { c::FecEncode(a.as_mut_ptr(), 256) };
                assert_eq!(a[..], r[..], "thread {k}");
            })
        })
        .collect();
    for h in hs {
        h.join().unwrap();
    }
}
