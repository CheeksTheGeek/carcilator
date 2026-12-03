// SPDX-License-Identifier: GPL-3.0-or-later
//! Regression for the unsynchronised lazy init of the C `flit6_codec.c` GF(2^8) tables (`gf_crc.init`, `gf_ecc.init`): 32 threads
//! released by a barrier make the first `Flit6CrcCalc` / `Flit6EccEncode` / `Flit6EccLog` calls together and every result must equal
//! the Rust port. This is the only test of its binary, so the C tables are still cold when the threads start.
use pcievhost::flit6_codec as rs;
use pcievhost_cref::flit6_codec as c;
use std::sync::{Arc, Barrier};

#[test]
fn concurrent_first_call_is_deterministic() {
    const N: usize = 32;
    let barrier = Arc::new(Barrier::new(N));
    let hs: Vec<_> = (0..N)
        .map(|k| {
            let b = barrier.clone();
            std::thread::spawn(move || {
                let mut m = [0u8; 256];
                for (i, x) in m.iter_mut().enumerate() {
                    *x = (i as u8).wrapping_mul(29).wrapping_add(k as u8 | 1);
                }
                let (mut r_flit, mut r_crc) = (m, [0u8; 8]);
                rs::flit6_crc_calc(&m, &mut r_crc);
                rs::flit6_ecc_encode(&mut r_flit);
                b.wait();
                let mut c_crc = [0u8; 8];
                unsafe { c::Flit6CrcCalc(m.as_ptr(), c_crc.as_mut_ptr()) };
                assert_eq!(c_crc, r_crc, "thread {k} crc");
                let mut c_flit = m;
                unsafe { c::Flit6EccEncode(c_flit.as_mut_ptr()) };
                assert_eq!(c_flit[..], r_flit[..], "thread {k} ecc");
                for v in 0..=255u8 {
                    assert_eq!(unsafe { c::Flit6EccLog(v) }, rs::flit6_ecc_log(v), "thread {k} log {v}");
                }
            })
        })
        .collect();
    for h in hs {
        h.join().unwrap();
    }
}
