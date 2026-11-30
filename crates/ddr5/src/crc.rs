// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! DDR5 CRC (JESD79-5 2020 Jul 4.37.1): ATM-8 HEC X^8+X^2+X+1 over 64 data bits per nibble. The eight output equations of
//! the specification were transcribed into the masks below (bit i of the CRC = parity of `data & MASK[i]`, D[j] = bit j).

pub const MASK: [u64; 8] = [
    0x9177298cd0ad51c1,
    0xb3997a9571f7f243,
    0xf645dca63342b547,
    0xec8bb94c66856a8e,
    0xd9177298cd0ad51c,
    0xb22ee5319a15aa38,
    0x645dca63342b5470,
    0xc8bb94c66856a8e0,
];

pub fn crc8(d: u64) -> u8 {
    let mut c = 0u8;
    for (i, m) in MASK.iter().enumerate() {
        c |= (((d & m).count_ones() & 1) as u8) << i;
    }
    c
}

/// The 64-bit input of nibble `n` from the per-UI DQ words (UI k carries d[4k..4k+3] on the nibble's four DQs, Figure 130-132).
/// `ui` holds one `dq` word per UI (up to 16 used); chopped UIs of BC8 are replaced by all ones (4.37.10).
pub fn nibble_data(ui: &[u16], n: u32, bc8: bool) -> u64 {
    let mut d = 0u64;
    for k in 0..16usize {
        let nib = if bc8 && k >= 8 { 0xf } else { ((ui.get(k).copied().unwrap_or(0) >> (4 * n)) & 0xf) as u64 };
        d |= nib << (4 * k);
    }
    d
}

/// Bitwise reference CRC-8 (poly 0x07, init 0, MSB first over D[63]..D[0]) used by the tests to cross-check [`MASK`].
pub fn crc8_ref(d: u64) -> u8 {
    let mut c = 0u8;
    for i in (0..64).rev() {
        let bit = ((d >> i) & 1) as u8;
        let fb = ((c >> 7) & 1) ^ bit;
        c <<= 1;
        if fb == 1 {
            c ^= 0x07;
        }
    }
    c
}
