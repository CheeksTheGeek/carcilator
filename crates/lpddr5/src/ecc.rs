// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Link ECC (JESD209-5C §7.7.8): the data SEC-DED code over one byte lane x 16 beats (Table 331) and the DMI code (Table 332). The matrices are
//! generated numbers (`ecc_tables.rs`). Encoding follows §7.7.8.1, decoding §7.7.8.2-§7.7.8.4.

use crate::ecc_tables::{DATA_H, DMI_H};

/// 9 check bits C0..C8 of 16 beats x 8 DQ of one byte lane (`beats[b]` = the byte on DQ[7:0] at beat b).
pub fn encode_data(beats: &[u8; 16]) -> u16 {
    let s = syndrome_data(beats, 0);
    let low = s & 0xff;
    let c8 = ((s >> 8) & 1) ^ (low.count_ones() as u16 & 1);
    low | c8 << 8
}

fn syndrome_data(beats: &[u8; 16], c: u16) -> u16 {
    let mut s = 0u16;
    for (b, byte) in beats.iter().enumerate() {
        for dq in 0..8 {
            if (byte >> dq) & 1 == 1 {
                s ^= DATA_H[b * 8 + dq];
            }
        }
    }
    for k in 0..9 {
        if (c >> k) & 1 == 1 {
            s ^= if k < 8 { (1 << k) | 0x100 } else { 0x100 };
        }
    }
    s
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EccStatus {
    Ok,
    /// Single-bit error: location of a data bit (beat, dq), or `None` when the error is in a check bit.
    Sbe(Option<(usize, usize)>),
    /// Double-bit (or larger) error detected.
    Dbe,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Decoded {
    pub syndrome: u16,
    pub status: EccStatus,
}

/// Decode: `c` = the received check bits C0..C8. Returns the syndrome and status, and corrects a single data-bit error in `beats`.
pub fn decode_data(beats: &mut [u8; 16], c: u16) -> Decoded {
    let s = syndrome_data(beats, c);
    if s == 0 {
        return Decoded { syndrome: 0, status: EccStatus::Ok };
    }
    if s & 0x100 == 0 {
        return Decoded { syndrome: s, status: EccStatus::Dbe };
    }
    for b in 0..16 {
        for dq in 0..8 {
            if DATA_H[b * 8 + dq] == s {
                beats[b] ^= 1 << dq;
                return Decoded { syndrome: s, status: EccStatus::Sbe(Some((b, dq))) };
            }
        }
    }
    // error in a check bit (or an uncorrectable pattern that looks like one)
    let chk = (0..9).any(|k| (if k < 8 { (1u16 << k) | 0x100 } else { 0x100 }) == s);
    if chk { Decoded { syndrome: s, status: EccStatus::Sbe(None) } } else { Decoded { syndrome: s, status: EccStatus::Dbe } }
}

/// 6 check bits of the 16 DMI bits `m` (bit b = beat b).
pub fn encode_dmi(m: u16) -> u8 {
    let s = syndrome_dmi(m, 0);
    let low = s & 0x1f;
    let c5 = ((s >> 5) & 1) ^ (low.count_ones() as u8 & 1);
    low | c5 << 5
}

fn syndrome_dmi(m: u16, c: u8) -> u8 {
    let mut s = 0u8;
    for b in 0..16 {
        if (m >> b) & 1 == 1 {
            s ^= DMI_H[b];
        }
    }
    for k in 0..6 {
        if (c >> k) & 1 == 1 {
            s ^= if k < 5 { (1 << k) | 0x20 } else { 0x20 };
        }
    }
    s
}

/// Decode the DMI code; corrects a single DMI-bit error in `m`.
pub fn decode_dmi(m: &mut u16, c: u8) -> (u8, EccStatus) {
    let s = syndrome_dmi(*m, c);
    if s == 0 {
        return (0, EccStatus::Ok);
    }
    if s & 0x20 == 0 {
        return (s, EccStatus::Dbe);
    }
    for b in 0..16 {
        if DMI_H[b] == s {
            *m ^= 1 << b;
            return (s, EccStatus::Sbe(Some((b, 0))));
        }
    }
    let chk = (0..6).any(|k| (if k < 5 { (1u8 << k) | 0x20 } else { 0x20 }) == s);
    if chk { (s, EccStatus::Sbe(None)) } else { (s, EccStatus::Dbe) }
}

/// The RDQS_t parity stream of a 16-beat write quantity (§7.7.8.4 and the beat map after Table 332): beat 0 = 0, beats 1..6 = DMI C0..C5,
/// beats 7..15 = data C0..C8; bit b of the result = beat b.
pub fn write_parity(beats: &[u8; 16], dmi: u16) -> u16 {
    let d = encode_data(beats);
    let m = encode_dmi(dmi) as u16;
    (m << 1) | (d << 7)
}

/// The DMI parity stream of a read quantity: beats 0..6 = 0, beats 7..15 = data C0..C8.
pub fn read_parity(beats: &[u8; 16]) -> u16 {
    encode_data(beats) << 7
}

/// Split a received write parity stream into (DMI check bits C0..C5, data check bits C0..C8).
pub fn split_write_parity(p: u16) -> (u8, u16) {
    (((p >> 1) & 0x3f) as u8, (p >> 7) & 0x1ff)
}
