// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The 36-bit DL CRC, a bit-serial model of DL 2.0 Figure 4-1 ("Logical checking of CRC with a 36-bit binary shift register").
//!
//! The figure (read from the PDF, the text extract loses it) shows a register of stages 35 .. 0 shifting towards stage 0; stage 0 is the feedback.
//! XOR gates sit at the input of stages 35 (where the data bit enters), 34, 33, 30, 23, 21, 20, 18, 17, 16, 11, 8, 5, 4 and 1, which is exactly the generator
//! x^36 + x^34 + x^31 + x^30 + x^27 + x^24 + x^19 + x^18 + x^17 + x^15 + x^14 + x^12 + x^5 + x^2 + x + 1 of section 4.1 (stage i carries x^(35-i)).
//! "The register is initialized to all zeroes. Bits are then processed serially ... starting with the LSB of byte 0 of the oldest flit, and ending with the MSB of
//! byte 63 of the newest flit. The resulting CRC register value will be all zeros if the flits are good. This logic can also be used to generate CRC, by feeding
//! the flits through with the CRC(35:0) field set to zeroes, and the resulting register value is correct CRC to put into the CRC(35:0) field of the flit."

/// Stages whose input is XORed with the feedback (stage 35 takes the data bit XOR feedback, handled separately).
const TAP_MASK: u64 = (1 << 34) | (1 << 33) | (1 << 30) | (1 << 23) | (1 << 21) | (1 << 20) | (1 << 18) | (1 << 17) | (1 << 16) | (1 << 11) | (1 << 8) | (1 << 5) | (1 << 4) | (1 << 1);

/// Shift every bit of `chunks` (oldest chunk first, LSB of byte 0 first) through the register and return the final 36-bit value.
pub fn crc36(chunks: &[&[u8]]) -> u64 {
    let mut r: u64 = 0;
    for c in chunks {
        for byte in c.iter() {
            for k in 0..8 {
                let din = ((byte >> k) & 1) as u64;
                let fb = r & 1;
                let mut n = r >> 1;
                if fb == 1 {
                    n ^= TAP_MASK;
                }
                n |= (din ^ fb) << 35;
                r = n;
            }
        }
    }
    r
}

/// The stage numbers of the XOR gates of Figure 4-1 (the data input counts as stage 35).
pub fn taps() -> Vec<u32> {
    let mut v: Vec<u32> = (0..35).filter(|i| TAP_MASK >> i & 1 == 1).collect();
    v.push(35);
    v.sort_unstable_by(|a, b| b.cmp(a));
    v
}

/// The generator polynomial exponents of section 4.1 (without x^36 and with the constant term), highest first.
pub const POLY_EXPONENTS: [u32; 16] = [36, 34, 31, 30, 27, 24, 19, 18, 17, 15, 14, 12, 5, 2, 1, 0];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn taps_match_the_polynomial() {
        // stage i <-> x^(35-i); the x^36 term is the feedback itself
        let mut exps: Vec<u32> = taps().iter().map(|s| 35 - s).collect();
        exps.sort_unstable_by(|a, b| b.cmp(a));
        let want: Vec<u32> = POLY_EXPONENTS[1..].to_vec();
        assert_eq!(exps, want);
    }

    #[test]
    fn single_bit_response_is_nonzero_and_linear() {
        let a = crc36(&[&[1, 0, 0, 0]]);
        let b = crc36(&[&[0, 2, 0, 0]]);
        let ab = crc36(&[&[1, 2, 0, 0]]);
        assert_ne!(a, 0);
        assert_eq!(a ^ b, ab);
        assert_eq!(crc36(&[&[0u8; 64]]), 0);
    }
}
