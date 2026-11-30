// SPDX-License-Identifier: GPL-3.0-or-later
//! (copy of crates/pcie-pipe/src/enc.rs for the lane-pin level of the spec-mode training node) 8b/10b as the PIPE PHY does it (no scrambling: PIPE puts scrambling in the MAC, Rev 7.1 Figure 2-1 p.17). The tables are the
//! pcieVhost codec's (`pcievhost::codec::encode` with scrambling off); decoding is a lookup table built from the encoder, which
//! also yields decode errors (RxStatus 100) and disparity errors (RxStatus 111).
#![allow(clippy::collapsible_if, clippy::field_reassign_with_default, clippy::manual_memcpy, clippy::needless_range_loop)]

use crate::codec::{CodecState, encode};
use std::sync::OnceLock;

/// PCIe K symbols (byte value; PIPE carries K as TxDataK/RxDataK).
pub mod k {
    pub const COM: u8 = 0xbc; // K28.5
    pub const STP: u8 = 0xfb; // K27.7
    pub const SDP: u8 = 0x5c; // K28.2
    pub const END: u8 = 0xfd; // K29.7
    pub const EDB: u8 = 0xfe; // K30.7
    pub const PAD: u8 = 0xf7; // K23.7
    pub const SKP: u8 = 0x1c; // K28.0
    pub const FTS: u8 = 0x3c; // K28.1
    pub const IDL: u8 = 0x7c; // K28.3
    pub const EIE: u8 = 0xfc; // K28.7
}

const KCODES: [u8; 12] = [0x1c, 0x3c, 0x5c, 0x7c, 0x9c, 0xbc, 0xdc, 0xfc, 0xf7, 0xfb, 0xfd, 0xfe];

/// One table entry: the byte, K flag, and which starting running disparities the code group is valid in (bit0: RD-, bit1: RD+).
#[derive(Clone, Copy)]
struct Ent {
    byte: u8,
    k: bool,
    rd_ok: u8,
}

fn table() -> &'static [Option<Ent>; 1024] {
    static T: OnceLock<[Option<Ent>; 1024]> = OnceLock::new();
    T.get_or_init(|| {
        let mut t: [Option<Ent>; 1024] = [None; 1024];
        let mut add = |byte: u8, k: bool| {
            for (bit, rd) in [(1u8, -1i32), (2u8, 1i32)] {
                let mut st = CodecState::default();
                st.rd[0] = rd;
                let v = i32::from(byte) | if k { 0x100 } else { 0 };
                let code = encode(v, 1, 0, 0, 1, &mut st, 0, 0, 0) as usize & 0x3ff;
                match &mut t[code] {
                    Some(e) => e.rd_ok |= bit,
                    slot @ None => *slot = Some(Ent { byte, k, rd_ok: bit }),
                }
            }
        };
        for b in 0..=255u8 {
            add(b, false);
        }
        for &c in &KCODES {
            add(c, true);
        }
        t
    })
}

/// Transmit side: running disparity per lane.
#[derive(Clone)]
pub struct Encoder {
    st: CodecState,
    lane: usize,
}

impl Encoder {
    pub fn new(lane: usize) -> Self {
        let mut st = CodecState::default();
        st.rd = [-1; 16];
        Encoder { st, lane }
    }
    /// Force negative running disparity (TxCompliance, section 8.18).
    pub fn set_negative(&mut self) {
        self.st.rd[0] = -1;
    }
    pub fn reset(&mut self) {
        self.st.rd = [-1; 16];
    }
    /// Continue from running disparity `rd` (+1 / -1), for a transmitter that took over a stream it did not encode.
    pub fn set_rd(&mut self, rd: i32) {
        self.st.rd[0] = rd;
    }
    /// Encode one symbol to its 10-bit code group (bit 0 first on the wire, as the pcieVhost lanes).
    pub fn encode(&mut self, byte: u8, k: bool) -> u16 {
        let v = i32::from(byte) | if k { 0x100 } else { 0 };
        let _ = self.lane;
        encode(v, 1, 0, 0, 1, &mut self.st, 0, 0, 0) as u16 & 0x3ff
    }
}

/// What the receiver made of one code group.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rx {
    Sym { byte: u8, k: bool },
    /// Not a valid code group (RxStatus 100).
    DecodeErr,
    /// Valid code group at the wrong running disparity (RxStatus 111); the symbol is still delivered.
    DispErr { byte: u8, k: bool },
}

/// Receive side: running disparity tracking.
#[derive(Clone, Default)]
pub struct Decoder {
    rd: i8, // 0 unknown, -1, +1
}

impl Decoder {
    pub fn reset(&mut self) {
        self.rd = 0;
    }
    pub fn decode(&mut self, code: u16) -> Rx {
        let code = code & 0x3ff;
        let Some(e) = table()[code as usize] else {
            self.rd = 0;
            return Rx::DecodeErr;
        };
        let ones = code.count_ones();
        let mut bad = false;
        if self.rd != 0 {
            let bit = if self.rd < 0 { 1 } else { 2 };
            if e.rd_ok & bit == 0 {
                bad = true;
            }
        }
        // new running disparity: unchanged for balanced groups
        match ones {
            6 => self.rd = 1,
            4 => self.rd = -1,
            _ => {}
        }
        if bad { Rx::DispErr { byte: e.byte, k: e.k } } else { Rx::Sym { byte: e.byte, k: e.k } }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_symbol_round_trips_over_a_random_walk_of_disparity() {
        let mut enc = Encoder::new(0);
        let mut dec = Decoder::default();
        let mut x = 1u32;
        for _ in 0..20000 {
            x = x.wrapping_mul(1664525).wrapping_add(1013904223);
            let (b, kk) = if x >> 28 == 0 { (KCODES[(x as usize >> 8) % 12], true) } else { ((x >> 8) as u8, false) };
            let c = enc.encode(b, kk);
            assert_eq!(dec.decode(c), Rx::Sym { byte: b, k: kk }, "byte {b:02x} k {kk}");
        }
    }

    #[test]
    fn com_is_the_standard_k28_5() {
        let mut enc = Encoder::new(0);
        // K28.5 at RD-: 001111 1010 (abcdei fghj) = bits as the pcieVhost orders them
        let c = enc.encode(k::COM, true);
        let mut dec = Decoder::default();
        assert_eq!(dec.decode(c), Rx::Sym { byte: k::COM, k: true });
        assert_eq!(c.count_ones(), 6);
    }

    #[test]
    fn garbage_is_a_decode_error() {
        let mut dec = Decoder::default();
        assert_eq!(dec.decode(0), Rx::DecodeErr);
        assert_eq!(dec.decode(0x3ff), Rx::DecodeErr);
    }
}
