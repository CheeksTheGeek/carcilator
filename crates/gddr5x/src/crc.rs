// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The EDC CRC-8 (JESD232A.01 7.12): generator x^8 + x^2 + x + 1 (ATM-8 HEC, 0x83), seed 0, over the 72 bits of one byte lane
//! (8 DQ + DBI_n, 8 UI), the first serial bit being D[71]. `tools/gddr5x/check_crc.py` proves that this LFSR equals the eight
//! equations printed in the standard.

const fn column(i: usize) -> u8 {
    let mut reg: u8 = 0;
    let mut k: i32 = 71;
    while k >= 0 {
        let fb = ((reg >> 7) & 1) ^ if k as usize == i { 1 } else { 0 };
        reg <<= 1;
        if fb == 1 {
            reg ^= 0x07;
        }
        k -= 1;
    }
    reg
}

const fn table() -> [u8; 72] {
    let mut t = [0u8; 72];
    let mut i = 0;
    while i < 72 {
        t[i] = column(i);
        i += 1;
    }
    t
}

/// COLS[i] = the CRC bits D[i] feeds.
pub const COLS: [u8; 72] = table();

/// CRC of the 72-bit vector `d` (bit i = D[i]).
pub fn crc8_72(d: u128) -> u8 {
    let mut c = 0u8;
    for (i, col) in COLS.iter().enumerate() {
        if (d >> i) & 1 == 1 {
            c ^= col;
        }
    }
    c
}

/// CRC of one byte lane: `dq[pin]` holds the 8 UI of DQ pin `pin` (bit u = UI u), `dbi` the 8 UI of DBI_n
/// (Figure 72: D[8 * pin + u] and D[64 + u]).
pub fn lane_crc(dq: &[u8; 8], dbi: u8) -> u8 {
    let mut d: u128 = 0;
    for (p, v) in dq.iter().enumerate() {
        d |= (*v as u128) << (8 * p);
    }
    d |= (dbi as u128) << 64;
    crc8_72(d)
}
