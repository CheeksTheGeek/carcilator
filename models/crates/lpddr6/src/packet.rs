// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The 12-DQ x 24-beat data packet of JESD209-6 §2.4.2 (Tables 6-11): 256 payload bits D0-D255 plus 32 non-payload bits
//! carrying system meta (M0-M15), DBI control (I0-I15) or link-protection check bits (L0-L15), or a fixed low level (FIXL).

/// What rides in the non-payload slots of a packet.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Side {
    /// System meta M0-M15 (slot group of beats 8-11), when system meta mode is on.
    pub meta: Option<u16>,
    /// DBI control I0-I15 or link-protection L0-L15 (slot group of beats 20-23); the two are exclusive (Table 5).
    pub tail: Option<u16>,
}

/// One 24-beat packet: bit d of `beat[b]` is DQ d at beat b.
pub type Beats = [u16; 24];

/// Payload bit index at (dq, beat), or None for the 32 non-payload slots.
pub fn payload_index(dq: usize, beat: usize) -> Option<usize> {
    let (g, s) = (beat / 4, beat % 4);
    let base = match g {
        0 => 4 * dq,
        1 => 48 + 4 * dq,
        2 => match dq {
            0..=3 => 96 + 4 * dq,
            6..=9 => 112 + 4 * (dq - 6),
            _ => return None,
        },
        3 => 128 + 4 * dq,
        4 => 176 + 4 * dq,
        _ => match dq {
            0..=3 => 224 + 4 * dq,
            6..=9 => 240 + 4 * (dq - 6),
            _ => return None,
        },
    };
    Some(base + s)
}

/// Non-payload slot at (dq, beat): (is_tail_group, bit index 0..15 of M / I / L), None for payload slots.
pub fn side_index(dq: usize, beat: usize) -> Option<(bool, usize)> {
    if payload_index(dq, beat).is_some() {
        return None;
    }
    let k = match dq {
        4 => 0,
        5 => 1,
        10 => 2,
        _ => 3,
    };
    Some((beat / 4 == 5, 4 * k + beat % 4))
}

/// Pack a 32-byte payload (D(n) = bit n % 8 of byte n / 8) into beats.
pub fn pack(payload: &[u8; 32], side: Side) -> Beats {
    let mut out = [0u16; 24];
    for (b, beat) in out.iter_mut().enumerate() {
        for dq in 0..12 {
            let bit = if let Some(n) = payload_index(dq, b) {
                (payload[n / 8] >> (n % 8)) & 1 == 1
            } else {
                let (tail, i) = side_index(dq, b).unwrap();
                let w = if tail { side.tail } else { side.meta };
                w.is_some_and(|w| (w >> i) & 1 == 1)
            };
            if bit {
                *beat |= 1 << dq;
            }
        }
    }
    out
}

/// Unpack beats into the payload and the meta / tail words.
pub fn unpack(beats: &Beats) -> ([u8; 32], u16, u16) {
    let (mut p, mut meta, mut tail) = ([0u8; 32], 0u16, 0u16);
    for (b, beat) in beats.iter().enumerate() {
        for dq in 0..12 {
            let bit = (beat >> dq) & 1 == 1;
            if let Some(n) = payload_index(dq, b) {
                if bit {
                    p[n / 8] |= 1 << (n % 8);
                }
            } else if bit {
                let (is_tail, i) = side_index(dq, b).unwrap();
                if is_tail { tail |= 1 << i } else { meta |= 1 << i }
            }
        }
    }
    (p, meta, tail)
}

/// Read DBI (JESD209-6 7.5.5.1.2): per two-byte group, invert when more than eight bits are one; returns the wire payload and I[15:0].
pub fn read_dbi(payload: &[u8; 32]) -> ([u8; 32], u16) {
    let mut out = *payload;
    let mut i = 0u16;
    for k in 0..16 {
        let ones = payload[2 * k].count_ones() + payload[2 * k + 1].count_ones();
        if ones > 8 {
            out[2 * k] = !out[2 * k];
            out[2 * k + 1] = !out[2 * k + 1];
            i |= 1 << k;
        }
    }
    (out, i)
}

/// Enhanced write DBI (JESD209-6 7.5.5.2, Table 295): each DBI bit selects MR93 (low) or MR94 (high); the register's 8 bits are XORed onto the
/// data bits of the two-byte group. Returns the decoded payload.
pub fn write_dbi_decode(wire: &[u8; 32], i: u16, mr93: u8, mr94: u8) -> [u8; 32] {
    let mut out = *wire;
    for k in 0..16 {
        let m = if (i >> k) & 1 == 1 { mr94 } else { mr93 };
        out[2 * k] ^= m;
        out[2 * k + 1] ^= m;
    }
    out
}

/// Number of ones of each two-byte group of a wire payload that exceed the write-DBI limit of eight (Table 292 note 1).
pub fn wire_ones_violation(wire: &[u8; 32]) -> bool {
    (0..16).any(|k| wire[2 * k].count_ones() + wire[2 * k + 1].count_ones() > 8)
}
