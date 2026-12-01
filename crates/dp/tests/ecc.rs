// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! RS(15,13) known answers (DP2 2.2.6.1) and the SDP codec.

use dp::sdp::*;

#[test]
fn rs_15_13_known_answers() {
    let p = format!("{}/../../docs/ref/dp/kat_ecc.txt", env!("CARGO_MANIFEST_DIR"));
    let mut n = 0;
    for l in std::fs::read_to_string(p).unwrap().lines().filter(|l| !l.starts_with('#') && !l.trim().is_empty()) {
        let v: Vec<u8> = l.split_whitespace().map(|x| u8::from_str_radix(x, 16).unwrap()).collect();
        assert_eq!(v.len(), 10);
        assert_eq!(parity(&v[..8]), [v[8], v[9]], "message {l}");
        n += 1;
    }
    assert_eq!(n, 3);
}

#[test]
fn sdp_encoding_is_systematic_and_padded() {
    let s = infoframe(0x82, 2, &[1, 2, 3, 4, 5]);
    assert_eq!(s.payload.len(), 32, "28 data bytes padded to a multiple of 8");
    assert_eq!(s.ppar.len(), 8);
    assert_eq!(s.hpar[0], parity_byte(&[0x00]));
}
