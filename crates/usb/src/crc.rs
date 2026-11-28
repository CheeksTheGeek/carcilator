// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! USB CRCs (USB 2.0 8.3.5): CRC5 over the 11-bit address / endpoint / frame field of a token, CRC16 over the data field.
//!
//! Both are the bit-serial form of the specification text: seed all ones, for each data bit (LSb first on the wire) XOR it with the
//! remainder's high bit and shift left, XOR the polynomial when that XOR was one; the value sent is the inverted remainder, MSb first.

/// G(x) = x^5 + x^2 + 1 (8.3.5.1).
pub const CRC5_POLY: u8 = 0b00101;
/// The residual of a received token whose CRC5 is right (8.3.5.1).
pub const CRC5_RESIDUAL: u8 = 0b01100;
/// G(x) = x^16 + x^15 + x^2 + 1 (8.3.5.2).
pub const CRC16_POLY: u16 = 0x8005;
/// The residual of a received data packet whose CRC16 is right (8.3.5.2: 1000000000001101B).
pub const CRC16_RESIDUAL: u16 = 0x800D;

/// Run the CRC5 shift register over `nbits` bits of `v` (LSb first), starting from `reg`.
pub fn crc5_run(mut reg: u8, v: u32, nbits: u32) -> u8 {
    for i in 0..nbits {
        let bit = ((v >> i) & 1) as u8;
        let top = (reg >> 4) & 1;
        reg = (reg << 1) & 0x1F;
        if top ^ bit == 1 {
            reg ^= CRC5_POLY;
        }
    }
    reg
}

/// The CRC5 field value to send for the 11 protected bits `v` (address 7 + endpoint 4, or the frame number), i.e. the inverted
/// remainder. The 5 bits go on the wire MSb first (use [`crc5_wire`]).
pub fn crc5(v: u16) -> u8 {
    !crc5_run(0x1F, u32::from(v), 11) & 0x1F
}

/// The CRC5 as the 5 high bits of the third token byte: the token bytes are `PID, v[7:0], (crc5 << 3) | v[10:8]`, where the CRC is
/// sent MSb first on the wire; as an integer in the byte it is the bit-reversed field (the wire sends byte bits LSb first).
pub fn crc5_wire(v: u16) -> u8 {
    let c = crc5(v);
    // MSb of the CRC is sent first; the byte is shifted out LSb first, so bit 3 of the byte (the first CRC bit) holds the CRC MSb
    let mut r = 0u8;
    for i in 0..5 {
        r |= ((c >> (4 - i)) & 1) << i;
    }
    r
}

/// Run the CRC16 register over bytes (each LSb first), starting from `reg`.
pub fn crc16_run(mut reg: u16, data: &[u8]) -> u16 {
    for &b in data {
        for i in 0..8 {
            let bit = u16::from((b >> i) & 1);
            let top = (reg >> 15) & 1;
            reg <<= 1;
            if top ^ bit == 1 {
                reg ^= CRC16_POLY;
            }
        }
    }
    reg
}

/// The CRC16 field value of a data field (the inverted remainder, sent MSb first: use [`crc16_bytes`] for the two wire bytes).
pub fn crc16(data: &[u8]) -> u16 {
    !crc16_run(0xFFFF, data)
}

/// The two CRC16 bytes as they appear after the data in a packet (first byte sent first): the field goes on the wire MSb first and a
/// byte LSb first, so each byte holds the bit-reversed half of the field.
pub fn crc16_bytes(data: &[u8]) -> [u8; 2] {
    let c = crc16(data);
    [((c >> 8) as u8).reverse_bits(), (c as u8).reverse_bits()]
}

/// Table-driven CRC16 (reflected form), an independent implementation for the differential KAT.
pub fn crc16_table_driven(data: &[u8]) -> u16 {
    // reflected polynomial of 0x8005 is 0xA001; reflected register holds the bit-reversed remainder
    let mut table = [0u16; 256];
    for (i, t) in table.iter_mut().enumerate() {
        let mut r = i as u16;
        for _ in 0..8 {
            r = if r & 1 == 1 { (r >> 1) ^ 0xA001 } else { r >> 1 };
        }
        *t = r;
    }
    let mut reg = 0xFFFFu16;
    for &b in data {
        reg = (reg >> 8) ^ table[((reg ^ u16::from(b)) & 0xFF) as usize];
    }
    // `reg` is the reflected remainder; the field value is the inverted, un-reflected remainder
    !reg.reverse_bits()
}
