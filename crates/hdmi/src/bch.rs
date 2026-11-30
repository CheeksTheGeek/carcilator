// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The BCH(64,56) / BCH(32,24) parity of data island packets (5.2.3.5, Figure 5-5): generator G(x) = 1 + x^6 + x^7 + x^8.
//!
//! Interpretation (the specification gives no vector, see docs/ref/hdmi/README.md section 3): the data bytes are fed LSB first, byte 0 first, into a
//! division by G(x) with the first bit at the highest power; the remainder register is the parity byte and its bit 0 (the coefficient of x^7) is sent first.
//! The register is kept bit-reflected, so G(x) minus its x^8 term is the constant [`POLY`].

/// x^7 -> bit 0, x^6 -> bit 1, x^0 -> bit 7 of the reflected register: `0b1000_0011`.
pub const POLY: u8 = 0x83;

/// One step of the LFSR of Figure 5-5 for the input bit `b`.
pub fn step(ecc: u8, b: bool) -> u8 {
    let fb = (ecc & 1 != 0) ^ b;
    (ecc >> 1) ^ if fb { POLY } else { 0 }
}

/// Parity byte of `data` (3 bytes for a header, 7 bytes for a subpacket).
pub fn parity(data: &[u8]) -> u8 {
    let mut e = 0u8;
    for &byte in data {
        for i in 0..8 {
            e = step(e, (byte >> i) & 1 != 0);
        }
    }
    e
}

/// Does `par` match `data`?
pub fn check(data: &[u8], par: u8) -> bool {
    parity(data) == par
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A separately written reference: schoolbook polynomial division over GF(2) on a bit vector (highest power first).
    fn remainder(bits: &[bool]) -> [bool; 8] {
        // G(x) = x^8 + x^7 + x^6 + 1, coefficients x^8 .. x^0
        let g = [true, true, true, false, false, false, false, false, true];
        let mut work: Vec<bool> = bits.to_vec();
        work.extend([false; 8]);
        for i in 0..bits.len() {
            if work[i] {
                for (j, gj) in g.iter().enumerate() {
                    work[i + j] ^= gj;
                }
            }
        }
        let mut r = [false; 8];
        r.copy_from_slice(&work[bits.len()..]);
        r
    }

    fn bits_of(data: &[u8]) -> Vec<bool> {
        data.iter().flat_map(|b| (0..8).map(move |i| (b >> i) & 1 != 0)).collect()
    }

    #[test]
    fn matches_schoolbook_division() {
        let mut x = 99u64;
        for len in [3usize, 7] {
            for _ in 0..300 {
                let data: Vec<u8> = (0..len)
                    .map(|_| {
                        x = x.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                        (x >> 33) as u8
                    })
                    .collect();
                let r = remainder(&bits_of(&data));
                // reg bit 0 = coefficient of x^7 = r[0]
                let mut reg = 0u8;
                for (i, b) in r.iter().enumerate() {
                    if *b {
                        reg |= 1 << i;
                    }
                }
                assert_eq!(parity(&data), reg);
            }
        }
    }

    #[test]
    fn codewords_have_zero_syndrome_and_zero_data_has_zero_parity() {
        assert_eq!(parity(&[0; 3]), 0);
        assert_eq!(parity(&[0; 7]), 0);
        for len in [3usize, 7] {
            for seed in 0..200u32 {
                let data: Vec<u8> = (0..len).map(|i| (seed.wrapping_mul(2654435761).rotate_left(i as u32 * 5) >> 7) as u8).collect();
                let p = parity(&data);
                // data bits then the parity bits, x^7 first: a codeword divides evenly
                let mut bits = bits_of(&data);
                bits.extend((0..8).map(|i| (p >> i) & 1 != 0));
                assert_eq!(remainder(&bits), [false; 8]);
            }
        }
    }

    #[test]
    fn lfsr_has_the_127_period_of_figure_5_5() {
        let mut e = 1u8;
        let mut n = 0;
        loop {
            e = step(e, false);
            n += 1;
            if e == 1 {
                break;
            }
            assert!(n < 1000);
        }
        assert_eq!(n, 127);
    }

    #[test]
    fn single_bit_errors_have_distinct_nonzero_syndromes() {
        for len in [3usize, 7] {
            let data = vec![0u8; len];
            let mut seen = std::collections::HashSet::new();
            for bit in 0..(8 * len + 8) {
                // a codeword of zeros with one flipped bit: syndrome = parity of the received data XOR received parity
                let mut d = data.clone();
                let mut p = 0u8;
                if bit < 8 * len {
                    d[bit / 8] ^= 1 << (bit % 8);
                } else {
                    p ^= 1 << (bit - 8 * len);
                }
                let s = parity(&d) ^ p;
                assert_ne!(s, 0);
                assert!(seen.insert(s), "syndrome collision at bit {bit}");
            }
        }
    }
}
