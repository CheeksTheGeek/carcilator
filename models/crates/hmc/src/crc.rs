// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The HMC packet CRC: Koopman CRC-32K (HMC 2.1 "Packet Integrity", Transaction Layer). Polynomial x32+x30+x29+x28+x26+x20+x19+x17+x16+x15+x11+x10+x7+x6+x4+x2+x+1,
//! the least significant bit of the packet first, initial value 0, no final inversion (a FLIT of zeros has a correct CRC, "NULL Command"). The convention is checked against the
//! combinational CRC matrix of the openHMC controller (rev 1.1): the CRC of a single FLIT with one bit set (tests below).

/// The polynomial in normal form (x32 implicit).
pub const POLY: u32 = 0x741B_8CD7;

const fn table() -> [u32; 256] {
    let mut t = [0u32; 256];
    let mut i = 0;
    while i < 256 {
        let mut c = (i as u32) << 24;
        let mut k = 0;
        while k < 8 {
            c = if c & 0x8000_0000 != 0 { (c << 1) ^ POLY } else { c << 1 };
            k += 1;
        }
        t[i] = c;
        i += 1;
    }
    t
}

static TABLE: [u32; 256] = table();

/// CRC of `bytes`, byte 0 first, each byte least significant bit first.
pub fn crc32k(bytes: &[u8]) -> u32 {
    let mut c = 0u32;
    for &b in bytes {
        // the byte is fed LSB first, which is the bit-reversed byte fed MSB first
        c = (c << 8) ^ TABLE[((c >> 24) as u8 ^ b.reverse_bits()) as usize];
    }
    c
}

/// Bit-serial reference (the definition), used by the tests against the table version.
pub fn crc32k_bitwise(bytes: &[u8]) -> u32 {
    let mut c = 0u32;
    for &b in bytes {
        for k in 0..8 {
            let fb = (c >> 31) & 1 ^ ((b >> k) as u32 & 1);
            c <<= 1;
            if fb != 0 {
                c ^= POLY;
            }
        }
    }
    c
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zero_flit_has_zero_crc() {
        assert_eq!(crc32k(&[0u8; 16]), 0);
    }

    #[test]
    fn table_matches_bitwise() {
        let mut v = Vec::new();
        let mut x = 0x1234_5678u32;
        for _ in 0..272 {
            x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            v.push((x >> 24) as u8);
        }
        for n in [1usize, 16, 17, 32, 272] {
            assert_eq!(crc32k(&v[..n]), crc32k_bitwise(&v[..n]));
        }
    }

    /// One-hot CRCs of a 128-bit FLIT read from the openHMC `crc_128_init` matrix (pinned commit 0cf58e2f, simulated with iverilog).
    #[test]
    fn matches_openhmc_one_hot_matrix() {
        for (bit, want) in [(0usize, 0x1e13d2deu32), (1, 0x0f09e96f), (2, 0xbd8932dc), (7, 0x2b6f380c), (8, 0x15b79c06), (63, 0x3e80c1a5), (64, 0xa54da6b9), (100, 0xb92b6c5a), (127, POLY)] {
            let mut f = [0u8; 16];
            f[bit / 8] = 1 << (bit % 8);
            assert_eq!(crc32k(&f), want, "bit {bit}");
        }
    }
}
