// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The codes of the USB4 transport and configuration layers (USB4 Specification 2.0, Appendix A; known answers in `tests/kats.rs`): the 8-bit header error control (HEC,
//! 5.1.2.1.1), the 8-bit error correction code (ECC, 5.1.2.3) and the 32-bit Control Packet / AUX / DP clock sync CRC (6.4.2.2, 10.3.4.2.1.1).
//! HEC and ECC are CRC-8 with polynomial 07h, init 00h, no reflection, bits processed from the most significant bit; HEC xors 55h at the end, ECC does not.

/// CRC-8, polynomial 07h, init 00h, `RefIn` / `RefOut` false, over the low `nbits` bits of `v` from the most significant of them down.
fn crc8_bits(v: u32, nbits: u32) -> u8 {
    let mut c: u8 = 0;
    for i in (0..nbits).rev() {
        let fb = ((c >> 7) & 1) ^ ((v >> i) & 1) as u8;
        c <<= 1;
        if fb == 1 {
            c ^= 0x07;
        }
    }
    c
}

/// HEC of a Transport Layer Packet header: over bits 31:8 of the header, xor 55h (5.1.2.1.1). `hdr_hi24` is the header shifted right by 8.
pub fn hec(hdr_hi24: u32) -> u8 {
    crc8_bits(hdr_hi24 & 0x00ff_ffff, 24) ^ 0x55
}

/// ECC over bits 31:8 of a DW (Credit Grant Record, Credit Sync payload, HPD packet, E2E credit packets; 5.1.2.3).
pub fn ecc(dw: u32) -> u8 {
    crc8_bits(dw >> 8, 24)
}

/// The header word with its HEC field (bits 7:0) filled in.
pub fn with_hec(h: u32) -> u32 {
    (h & 0xffff_ff00) | hec(h >> 8) as u32
}

/// The DW with its ECC field (bits 7:0) filled in.
pub fn with_ecc(w: u32) -> u32 {
    (w & 0xffff_ff00) | ecc(w) as u32
}

/// Result of checking a protected word.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fix {
    /// The word is intact.
    Clean(u32),
    /// A single-bit error was corrected (the corrected word, the bit that was wrong).
    Corrected(u32, u32),
    /// More than one bit is wrong: not correctable.
    Bad,
}

fn fix_with(w: u32, good: impl Fn(u32) -> bool) -> Fix {
    if good(w) {
        return Fix::Clean(w);
    }
    for b in 0..32 {
        if good(w ^ (1 << b)) {
            return Fix::Corrected(w ^ (1 << b), b);
        }
    }
    Fix::Bad
}

/// Verify a header and correct a single-bit error (5.1.2.1.1: "shall correct any single-bit errors in the Transport Layer Packet Header").
pub fn fix_hec(h: u32) -> Fix {
    fix_with(h, |x| hec(x >> 8) as u32 == x & 0xff)
}

/// Verify an ECC protected DW and correct a single-bit error (5.3.2.1.3, 5.3.2.3).
pub fn fix_ecc(w: u32) -> Fix {
    fix_with(w, |x| ecc(x) as u32 == x & 0xff)
}

/// CRC-32C (polynomial 1EDC6F41h, init FFFFFFFFh, reflected in and out, xor FFFFFFFFh) of a byte string.
pub fn crc32c(bytes: &[u8]) -> u32 {
    let mut c: u32 = 0xffff_ffff;
    for &b in bytes {
        c ^= b as u32;
        for _ in 0..8 {
            c = if c & 1 == 1 { (c >> 1) ^ 0x82f6_3b78 } else { c >> 1 };
        }
    }
    !c
}

/// The Control Packet CRC (6.4.2.2): CRC-32C over the Route String High DW onward, "in increasing DW order, within each DW from bit 31 to bit 0".
/// `tests/kats.rs` settles the byte order against Table A-1.
pub fn ctrl_crc(dws: &[u32]) -> u32 {
    let mut v = Vec::with_capacity(dws.len() * 4);
    for d in dws {
        v.extend_from_slice(&d.to_be_bytes());
    }
    crc32c(&v)
}

/// The DP Clock Sync Packet CRC (10.6.1.3): over payload DW1, DW3, DW2, DW7, DW6, DW5, DW4 (indices as in Figure 10-67, the header being DW0).
pub fn clock_sync_crc(dw: &[u32; 9]) -> u32 {
    ctrl_crc(&[dw[1], dw[3], dw[2], dw[7], dw[6], dw[5], dw[4]])
}
