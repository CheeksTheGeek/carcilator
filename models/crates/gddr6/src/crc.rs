// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The GDDR6 EDC checksum (JESD250D §7.14, Figure 90): CRC-8 with polynomial x^8 + x^2 + x + 1, seed 0, over 72 bits (8 DQ + DBI_n, 8 beats).
//!
//! Data index (Figure 90): `D[8*dq + beat]` for DQ0..DQ7 and `D[64 + beat]` for DBI_n. The checksum bit i is the parity of the data bits in column i of the
//! printed matrix, which equals the serial LFSR with D[71] shifted first. Full data rate EDC: CRC-L over beats 0-7, CRC-U over beats 8-15 (16 bits, at
//! the data rate). Half data rate: the bitwise XOR of CRC-L and CRC-U (8 bits, at half the rate) where bit 7 of each half uses the second printed matrix
//! (`HALF_BIT7_MASK`: README Resolved 5).

/// Bit 7 of the half-rate matrix as a parity mask over D[71:0] (printed second formula for CRC[7]; equals the complement of the full-rate bit-7 column).
pub const HALF_BIT7_MASK: u128 = 0xe1_3744_6b39_97a9_571f;

/// CRC of one 72-bit group, full data rate matrix.
pub fn crc72(d: u128) -> u8 {
    let mut r: u8 = 0;
    for i in (0..72).rev() {
        let top = (r >> 7) & 1;
        let bit = ((d >> i) & 1) as u8;
        r <<= 1;
        if top ^ bit == 1 {
            r ^= 0x07;
        }
    }
    r
}

/// CRC of one 72-bit group for the half data rate EDC (bit 7 from the second matrix).
pub fn crc72_half(d: u128) -> u8 {
    let r = crc72(d) & 0x7f;
    let b7 = ((d & HALF_BIT7_MASK).count_ones() & 1) as u8;
    r | (b7 << 7)
}

/// The 72-bit group of beats `beat0..beat0+8` of one byte lane: `dq[beat]` = DQ7..0 of the beat, `dbi[beat]` = DBI_n level.
pub fn group(dq: &[u8; 16], dbi: &[bool; 16], beat0: usize) -> u128 {
    let mut d: u128 = 0;
    for k in 0..8 {
        for b in 0..8 {
            if (dq[beat0 + k] >> b) & 1 == 1 {
                d |= 1u128 << (8 * b + k);
            }
        }
        if dbi[beat0 + k] {
            d |= 1u128 << (64 + k);
        }
    }
    d
}

/// The 16 EDC bits of a burst in transmit order. Full rate: CRC-L bit 0..7 (X0..X7) then CRC-U bit 0..7; half rate: the 8 XOR bits, each lasting 2 UI.
pub fn edc_bits(dq: &[u8; 16], dbi: &[bool; 16], half: bool) -> [bool; 16] {
    let mut out = [false; 16];
    if half {
        let x = crc72_half(group(dq, dbi, 0)) ^ crc72_half(group(dq, dbi, 8));
        for i in 0..8 {
            out[2 * i] = (x >> i) & 1 == 1;
            out[2 * i + 1] = out[2 * i];
        }
    } else {
        let l = crc72(group(dq, dbi, 0));
        let u = crc72(group(dq, dbi, 8));
        for i in 0..8 {
            out[i] = (l >> i) & 1 == 1;
            out[8 + i] = (u >> i) & 1 == 1;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn single_bit_columns_are_x_pow() {
        // D[0] is the last bit shifted: its column is x^8 mod p = 0x07; D[1] -> x^9 = 0x0e ...
        assert_eq!(crc72(1), 0x07);
        assert_eq!(crc72(2), 0x0e);
        assert_eq!(crc72(1 << 3), 0x38);
        assert_eq!(crc72(1 << 5), 0xe0);
        assert_eq!(crc72(1 << 6), 0xc7);
        assert_eq!(crc72(1 << 7), 0x89);
        // printed matrix columns 71 and 70 (x^79, x^78 mod p)
        assert_eq!(crc72(1u128 << 71), 0x34);
        assert_eq!(crc72(1u128 << 70), 0x1a);
    }

    #[test]
    fn zero_data_zero_crc_and_linearity() {
        assert_eq!(crc72(0), 0);
        let m = (1u128 << 72) - 1;
        let a = 0x12_3456_789a_bcde_f012u128 & m;
        let b = 0xfe_dcba_9876_5432_10ffu128 & m;
        assert_eq!(crc72(a ^ b), crc72(a) ^ crc72(b));
        assert_eq!(crc72_half(a ^ b), crc72_half(a) ^ crc72_half(b));
    }

    #[test]
    fn half_matrix_bit7_is_complement_of_full() {
        // the printed half-rate CRC[7] column set is the complement of the full-rate one over the 72 data bits (README Resolved 5)
        for i in 0..72 {
            let full = (crc72(1u128 << i) >> 7) & 1;
            let half = (crc72_half(1u128 << i) >> 7) & 1;
            assert_eq!(full ^ half, 1, "column {i}");
            assert_eq!(crc72_half(1u128 << i) & 0x7f, crc72(1u128 << i) & 0x7f);
        }
    }

    #[test]
    fn single_and_double_bit_errors_are_detected() {
        let all = 0x5a_5aa5_a53c_3cc3_c301u128 & ((1 << 72) - 1);
        let c = crc72(all);
        for i in 0..72 {
            assert_ne!(crc72(all ^ (1 << i)), c);
            for j in i + 1..72 {
                assert_ne!(crc72(all ^ (1 << i) ^ (1 << j)), c, "{i},{j}");
            }
        }
    }

    #[test]
    fn burst_bits_full_and_half() {
        let mut dq = [0u8; 16];
        for (i, d) in dq.iter_mut().enumerate() {
            *d = (i as u8).wrapping_mul(37) ^ 0x5a;
        }
        let dbi = [false; 16];
        let f = edc_bits(&dq, &dbi, false);
        let l = crc72(group(&dq, &dbi, 0));
        for (i, fi) in f.iter().enumerate().take(8) {
            assert_eq!(*fi, (l >> i) & 1 == 1);
        }
        let h = edc_bits(&dq, &dbi, true);
        for i in 0..8 {
            assert_eq!(h[2 * i], h[2 * i + 1]);
        }
    }
}
