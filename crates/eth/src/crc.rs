// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The frame check sequence of IEEE 802.3-2022 3.2.9: generator G(x) = x32 + x26 + x23 + x22 + x16 + x12 + x11 + x10 + x8 + x7 + x5 + x4 + x2 + x + 1,
//! first 32 bits complemented, the remainder complemented, transmitted x31 first. Computed here in the reflected (LSB-first octet) form.

/// Reflected generator polynomial (bit-reversed 0x04C11DB7).
const POLY: u32 = 0xEDB8_8320;

/// The CRC register value after the FCS of an error-free frame has been fed through the receiver (the "residue").
pub const RESIDUE: u32 = 0xDEBB_20E3;

const fn table() -> [u32; 256] {
    let mut t = [0u32; 256];
    let mut i = 0;
    while i < 256 {
        let mut c = i as u32;
        let mut k = 0;
        while k < 8 {
            c = if c & 1 != 0 { (c >> 1) ^ POLY } else { c >> 1 };
            k += 1;
        }
        t[i] = c;
        i += 1;
    }
    t
}

static TABLE: [u32; 256] = table();

/// Run the register over `data` starting from `state` (initial value `0xFFFF_FFFF`: "the first 32 bits are complemented").
pub fn update(state: u32, data: &[u8]) -> u32 {
    data.iter().fold(state, |c, &b| TABLE[((c ^ u32::from(b)) & 0xFF) as usize] ^ (c >> 8))
}

/// The 32-bit FCS value of the protected fields `data` (DA .. last client data / pad octet).
pub fn fcs(data: &[u8]) -> u32 {
    !update(0xFFFF_FFFF, data)
}

/// The four FCS octets in transmission order (the x31 term is the left-most bit of the first octet in 3.2.9; as octets sent LSB first this is the
/// little-endian form of [`fcs`]).
pub fn fcs_octets(data: &[u8]) -> [u8; 4] {
    fcs(data).to_le_bytes()
}

/// Is the last four octets of `frame` (DA .. FCS) the correct FCS of the octets before them?
pub fn fcs_ok(frame: &[u8]) -> bool {
    frame.len() >= 4 && update(0xFFFF_FFFF, frame) == RESIDUE
}
