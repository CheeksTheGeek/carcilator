// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The SPD CRC (JESD406-5D section 7, block 7): CRC-16, polynomial 0x1021, initial value 0, no reflection, MSB first, over bytes 0~509,
//! stored least significant byte first in bytes 510 and 511.

/// The `Crc16` routine of the spec, transcribed bit by bit.
pub fn crc16(data: &[u8]) -> u16 {
    let mut crc: u32 = 0;
    for &b in data {
        crc ^= u32::from(b) << 8;
        for _ in 0..8 {
            if crc & 0x8000 != 0 {
                crc = (crc << 1) ^ 0x1021;
            } else {
                crc <<= 1;
            }
        }
    }
    (crc & 0xFFFF) as u16
}

/// Number of bytes the CRC covers (0~509).
pub const CRC_SPAN: usize = 510;

/// The CRC of an image's first 510 bytes.
pub fn image_crc(image: &[u8]) -> u16 {
    crc16(&image[..CRC_SPAN])
}
