// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! SECDED (72,64) Hamming code for the x72 configuration: one check byte per 64-bit beat. Layout: the 64 data bits fill the
//! positions 1..=71 of a 72-bit codeword that are not powers of two, the seven Hamming bits sit at positions 1, 2, 4, ..., 64
//! (check bits 0..6) and check bit 7 is the overall parity of the other 71 bits.

fn data_positions() -> [u32; 64] {
    let mut pos = [0u32; 64];
    let mut n = 0;
    for p in 1..72u32 {
        if !p.is_power_of_two() {
            pos[n] = p;
            n += 1;
        }
    }
    pos
}

/// The check byte of 64 data bits.
pub fn encode(data: u64) -> u8 {
    let pos = data_positions();
    let mut chk = 0u8;
    let mut ones = 0u32;
    for (i, p) in pos.iter().enumerate() {
        if (data >> i) & 1 == 1 {
            ones += 1;
            for b in 0..7 {
                if (p >> b) & 1 == 1 {
                    chk ^= 1 << b;
                }
            }
        }
    }
    let overall = (ones + (chk & 0x7f).count_ones()) & 1;
    chk | ((overall as u8) << 7)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Ok,
    /// One bit was wrong and has been corrected.
    Corrected,
    /// Two (or more) bits are wrong: uncorrectable.
    Uncorrectable,
}

/// Decode a received (data, check byte): the corrected data and the status.
pub fn decode(data: u64, chk: u8) -> (u64, Status) {
    let want = encode(data);
    let syn = (want ^ chk) & 0x7f;
    let total_ok = ((data.count_ones() + (chk as u32).count_ones()) & 1) == 0;
    // the overall parity covers data and all 8 check bits: it is even for a valid codeword
    match (syn, total_ok) {
        (0, true) => (data, Status::Ok),
        (0, false) => (data, Status::Corrected), // the overall parity bit itself flipped
        (s, false) => {
            let pos = data_positions();
            let fixed = match pos.iter().position(|p| *p == s as u32) {
                Some(i) => data ^ (1u64 << i),
                None => data, // an error in a Hamming check bit
            };
            (fixed, Status::Corrected)
        }
        (_, true) => (data, Status::Uncorrectable),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn corrects_every_single_bit_and_flags_doubles() {
        let d = 0x0123_4567_89ab_cdefu64;
        let c = encode(d);
        assert_eq!(decode(d, c), (d, Status::Ok));
        for i in 0..64 {
            assert_eq!(decode(d ^ (1 << i), c), (d, Status::Corrected), "data bit {i}");
        }
        for i in 0..8 {
            assert_eq!(decode(d, c ^ (1 << i)).1, Status::Corrected, "check bit {i}");
            assert_eq!(decode(d, c ^ (1 << i)).0, d);
        }
        assert_eq!(decode(d ^ 3, c).1, Status::Uncorrectable);
        assert_eq!(decode(d ^ 1, c ^ 0x10).1, Status::Uncorrectable);
    }
}
