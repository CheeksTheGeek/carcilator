// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Little bit-vector helpers over `[u64]` (bit 0 = LSB of word 0) and over descriptor DW arrays.

/// Read `n` (<= 64) bits starting at bit `lo`.
pub fn get_bits(v: &[u64], lo: usize, n: usize) -> u64 {
    let mut out = 0u64;
    let mut done = 0;
    while done < n {
        let pos = lo + done;
        let (w, off) = (pos / 64, pos % 64);
        let take = (64 - off).min(n - done);
        let mask = if take == 64 { !0 } else { (1u64 << take) - 1 };
        out |= ((v[w] >> off) & mask) << done;
        done += take;
    }
    out
}

/// Write the low `n` (<= 64) bits of `val` at bit `lo`.
pub fn set_bits(v: &mut [u64], lo: usize, n: usize, val: u64) {
    let mut done = 0;
    while done < n {
        let pos = lo + done;
        let (w, off) = (pos / 64, pos % 64);
        let take = (64 - off).min(n - done);
        let mask = if take == 64 { !0 } else { (1u64 << take) - 1 };
        let chunk = (val >> done) & mask;
        v[w] = (v[w] & !(mask << off)) | (chunk << off);
        done += take;
    }
}

/// Read `n` (<= 64) bits at bit `lo` of a descriptor held as DWs (DW0 = bits 31:0), as PG213 numbers them.
pub fn desc_bits(desc: &[u32], lo: usize, n: usize) -> u64 {
    let mut out = 0u64;
    for i in 0..n {
        let b = lo + i;
        out |= u64::from((desc[b / 32] >> (b % 32)) & 1) << i;
    }
    out
}

/// Write the low `n` (<= 64) bits of `val` at bit `lo` of a descriptor held as DWs.
pub fn desc_put(desc: &mut [u32], lo: usize, n: usize, val: u64) {
    for i in 0..n {
        let b = lo + i;
        let bit = ((val >> i) & 1) as u32;
        desc[b / 32] = (desc[b / 32] & !(1 << (b % 32))) | (bit << (b % 32));
    }
}
