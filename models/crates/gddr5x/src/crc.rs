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

/// Step 1 of the two-step algorithm (clause 3.8 Figure 12): the pin that is XORed with pin `p` (0..7 = DQ0..DQ7, 8 = DBI_n).
pub const STEP1_PARTNER: [usize; 9] = [8, 4, 5, 6, 0, 1, 2, 3, 7];

/// Step 1 for one byte lane: `x[pin]` holds the 16 UI of a pin (bit u = UI u, pin 8 = DBI_n); the result is the 8 UI intermediate result of
/// Figure 12: bit k of pin p is `x[p][k] ^ x[partner(p)][8 + (k + 6) mod 8]` (spatial and temporal decorrelation). In DDR mode step 1 is
/// bypassed by forcing the second eight bits of the burst to 0, i.e. the first eight UI pass unchanged.
pub fn step1(x: &[u16; 9], qdr: bool) -> [u8; 9] {
    let mut r = [0u8; 9];
    for p in 0..9 {
        let mut v = (x[p] & 0xFF) as u8;
        if qdr {
            let q = x[STEP1_PARTNER[p]] >> 8;
            for k in 0..8 {
                v ^= (((q >> ((k + 6) % 8)) & 1) as u8) << k;
            }
        }
        r[p] = v;
    }
    r
}

/// CRC of one byte lane of a whole burst (16 UI in QDR mode, 8 in DDR mode): step 1 then the CRC-8 of step 2.
pub fn lane_crc_burst(x: &[u16; 9], qdr: bool) -> u8 {
    let r = step1(x, qdr);
    let mut dq = [0u8; 8];
    dq.copy_from_slice(&r[..8]);
    lane_crc(&dq, r[8])
}
