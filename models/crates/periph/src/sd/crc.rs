// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The two checksums of the SD bus (SD-PM 4.6): CRC7 (G = x^7 + x^3 + 1) for commands, responses, CID and CSD, and CRC16 (CCITT,
//! G = x^16 + x^12 + x^5 + 1) for data blocks, computed per DAT line in 4-bit mode.

/// CRC7 over a bit string (first bit first).
pub fn crc7_bits(bits: impl IntoIterator<Item = bool>) -> u8 {
    let mut c: u8 = 0;
    for b in bits {
        let fb = ((c >> 6) & 1 != 0) != b;
        c = (c << 1) & 0x7f;
        if fb {
            c ^= 0x09;
        }
    }
    c
}

/// CRC7 over whole bytes, MSB first.
pub fn crc7(bytes: &[u8]) -> u8 {
    crc7_bits(bytes.iter().flat_map(|b| (0..8).rev().map(move |i| (b >> i) & 1 != 0)))
}

/// The CRC7 of a command or response frame: over start, transmitter bit, 6-bit index and 32-bit argument (40 bits).
pub fn frame_crc7(tx: bool, idx: u8, arg: u32) -> u8 {
    let b0 = (u8::from(tx) << 6) | (idx & 0x3f);
    crc7(&[b0, (arg >> 24) as u8, (arg >> 16) as u8, (arg >> 8) as u8, arg as u8])
}

/// Incremental CRC16 (CCITT, initial value 0), one bit at a time.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Crc16(pub u16);

impl Crc16 {
    pub fn bit(&mut self, b: bool) {
        let fb = ((self.0 >> 15) & 1 != 0) != b;
        self.0 <<= 1;
        if fb {
            self.0 ^= 0x1021;
        }
    }
    pub fn byte(&mut self, b: u8) {
        for i in (0..8).rev() {
            self.bit((b >> i) & 1 != 0);
        }
    }
}

/// CRC16 of a byte string (the single-line / SPI-mode data CRC).
pub fn crc16(bytes: &[u8]) -> u16 {
    let mut c = Crc16::default();
    for &b in bytes {
        c.byte(b);
    }
    c.0
}

/// The four per-line CRC16 of a data block sent on DAT3..DAT0: each byte is two nibbles, high nibble first, and DAT3 carries the
/// top bit of a nibble. Returned as `[DAT0, DAT1, DAT2, DAT3]`.
pub fn crc16_wide(bytes: &[u8]) -> [u16; 4] {
    let mut c = [Crc16::default(); 4];
    for &b in bytes {
        for nib in [b >> 4, b & 15] {
            for (l, cl) in c.iter_mut().enumerate() {
                cl.bit((nib >> l) & 1 != 0);
            }
        }
    }
    [c[0].0, c[1].0, c[2].0, c[3].0]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_vectors() {
        // CMD0 (SD-PM 5.1.1: the CRC7 is 4Ah, the byte 95h)
        assert_eq!(frame_crc7(true, 0, 0), 0x4a);
        assert_eq!((frame_crc7(true, 0, 0) << 1) | 1, 0x95);
        // CRC16 of 512 bytes of 0xFF and the CCITT check value of "123456789"
        assert_eq!(crc16(&[0xff; 512]), 0x7fa1);
        assert_eq!(crc16(b"123456789"), 0x31c3);
    }

    #[test]
    fn wide_equals_narrow_for_one_lane_patterns() {
        // a block whose only 1 bits are on DAT0 has CRC16 of the bit stream on DAT0 and zero on the others
        let data = [0x11u8, 0x01, 0x10, 0x00];
        let w = crc16_wide(&data);
        assert_eq!(w[1], 0);
        assert_eq!(w[2], 0);
        assert_eq!(w[3], 0);
        let mut c = Crc16::default();
        for b in data {
            c.bit(b & 0x10 != 0);
            c.bit(b & 1 != 0);
        }
        assert_eq!(w[0], c.0);
    }
}
