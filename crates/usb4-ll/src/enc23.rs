// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Gen 2 / Gen 3 symbol encoding (USB4 4.3.1.2 .. 4.3.1.6): the 64-bit Ordered Sets (Tables 4-47 .. 4-56, 4-68, 4-69), TS1 / TS2 (Table 4-39), CL_WAKE
//! (Figure 4-17), the 64b/66b and 128b/132b Symbols, the RS-FEC block and the pre-coder.
//!
//! Payloads are in wire order (see `scr23`). Ordered Sets are written below in the specification's 63:0 notation and converted with `swap_bytes`.

use crate::rs::{Decode, Rs};
use crate::scr23::{SCR_PLAIN, SCR_SCRAMBLED};

/// Ordered Sets of Gen 2 / Gen 3 that are 64 bits long.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Os {
    Cl2Req,
    Cl1Req,
    Cl2Ack,
    Cl1Ack,
    Cl0sAck,
    ClNack,
    ClOff,
    Tsnos,
    Skip,
    Deskew,
}

impl Os {
    pub const ALL: [Os; 10] = [Os::Cl2Req, Os::Cl1Req, Os::Cl2Ack, Os::Cl1Ack, Os::Cl0sAck, Os::ClNack, Os::ClOff, Os::Tsnos, Os::Skip, Os::Deskew];

    /// Contents bits 63:10 as printed in the tables, and whether the contents are scrambled (SCR).
    fn spec(self) -> (&'static str, bool) {
        match self {
            Os::Cl2Req => ("111011 0000010010111011 0000010010111011 0000010010111000", true),
            Os::Cl1Req => ("111011 0000010001111011 0000010001111011 0000010001111011", true),
            Os::Cl2Ack => ("101011 0000010010101011 0000010010101011 0000010010111100", true),
            Os::Cl1Ack => ("101011 0000010001101011 0000010001101011 0000010001101011", true),
            Os::Cl0sAck => ("101011 0000010001010110 1011000001000101 0110101100000100", true),
            Os::ClNack => ("111111 0000010001111111 0000010001111111 0000010001000100", true),
            Os::ClOff => ("000011 1111110000111111 1100001111111100 0011111111000100", true),
            Os::Tsnos => ("111001 0011100100111001 0011100100111001 0011100100011100", false),
            Os::Skip => ("001010 1100101011001010 1100101011001010 1100101011011100", false),
            Os::Deskew => ("110111 1001011000111000 0011110010110111 1001011000111000", true),
        }
    }

    /// The Ordered Set as a 64-bit payload in wire order.
    pub fn wire(self) -> u64 {
        let (s, scr) = self.spec();
        let bits: String = s.chars().filter(|c| !c.is_whitespace()).collect();
        assert_eq!(bits.len(), 54);
        let c = u64::from_str_radix(&bits, 2).unwrap();
        ((c << 10) | if scr { SCR_SCRAMBLED } else { SCR_PLAIN }).swap_bytes()
    }

    /// Whether the contents are scrambled.
    pub fn scrambled(self) -> bool {
        self.spec().1
    }

    pub fn from_wire(w: u64) -> Option<Os> {
        Os::ALL.into_iter().find(|o| o.wire() == w)
    }

    pub fn name(self) -> &'static str {
        match self {
            Os::Cl2Req => "CL2_REQ",
            Os::Cl1Req => "CL1_REQ",
            Os::Cl2Ack => "CL2_ACK",
            Os::Cl1Ack => "CL1_ACK",
            Os::Cl0sAck => "CL0s_ACK",
            Os::ClNack => "CL_NACK",
            Os::ClOff => "CL_OFF",
            Os::Tsnos => "TSNOS",
            Os::Skip => "SKIP",
            Os::Deskew => "DESKEW",
        }
    }
}

/// TS1 / TS2 fields (Table 4-39).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ts {
    pub two: bool,
    /// Lane Bonding Target (58:56): 000b two Single-Lane Links, 001b Symmetric Link.
    pub lbt: u8,
    /// Lane Number (55:48).
    pub lane: u8,
    /// Lane Bonding Target 2 (28:26), a copy of `lbt`.
    pub lbt2: u8,
}

impl Ts {
    pub fn new(two: bool, lbt: u8, lane: u8) -> Ts {
        Ts { two, lbt, lane, lbt2: lbt }
    }

    /// The 64-bit TS1 / TS2 in wire order: TSID (15:10) 10 0110b / 01 1001b, SCR 00 1111 0010b.
    pub fn wire(self) -> u64 {
        let tsid: u64 = if self.two { 0b01_1001 } else { 0b10_0110 };
        let v = ((self.lbt as u64 & 7) << 56) | ((self.lane as u64) << 48) | ((self.lbt2 as u64 & 7) << 26) | (tsid << 10) | SCR_SCRAMBLED;
        v.swap_bytes()
    }

    /// Parse a received (descrambled) 64-bit payload; `None` when it is not a TS1 / TS2, or has a Reserved value in a defined field (such a TS is
    /// ignored, 4.2.1.3.4.2). Bits 63:59, 47:32, 25:16 are "any value" for the receiver, bits 31:29 are ignored.
    pub fn parse(w: u64) -> Option<Ts> {
        let v = w.swap_bytes();
        if v & 0x3FF != SCR_SCRAMBLED {
            return None;
        }
        let two = match (v >> 10) & 0x3F {
            0b10_0110 => false,
            0b01_1001 => true,
            _ => return None,
        };
        let lbt = ((v >> 56) & 7) as u8;
        let lane = ((v >> 48) & 0xFF) as u8;
        if lbt > 1 || lane > 1 {
            return None;
        }
        Some(Ts { two, lbt, lane, lbt2: ((v >> 26) & 7) as u8 })
    }
}

/// CL_WAKE1.X / CL_WAKE2.X Symbols (Figure 4-17): the SLOS Symbol `n` with the byte `CXh` (even Symbol) or its inverse (odd Symbol) in the first 8 wire bits
/// of each 64-bit half that the mode defines. `mode`: 0 Gen 2 without RS-FEC (64b/66b, one 64-bit half), 1 Gen 2 with RS-FEC (two halves, 128b/132b), 2 Gen 3 (the
/// high half only: bits 127:120, i.e. the first 8 bits of the second 64-bit word).
pub fn cl_wake_symbol(two: bool, index: u8, n: usize, mode: u8) -> u128 {
    use crate::scr23::{slos_symbols128, slos_words};
    let byte = if n % 2 == 0 { 0xC0 | (index & 0xF) } else { !(0xC0 | (index & 0xF)) };
    // the first 8 wire bits of a 64-bit half = the byte's bits MSB first on the wire (the tables list the byte as bits 63:56 of the 64-bit word)
    let put = |w: u64| -> u64 { (w & !0xFF) | byte.reverse_bits() as u64 };
    match mode {
        0 => put(slos_words(two)[n]) as u128,
        1 => {
            let s = slos_symbols128(two)[n];
            (put(s as u64) as u128) | ((put((s >> 64) as u64) as u128) << 64)
        }
        _ => {
            let s = slos_symbols128(two)[n];
            (s as u64 as u128) | ((put((s >> 64) as u64) as u128) << 64)
        }
    }
}

/// Parse the first 8 wire bits of a received 64-bit half of a CL_WAKE Symbol: `(even Symbol, index)` if they are CXh or ~CXh.
pub fn cl_wake_tag(half: u64) -> Option<(bool, u8)> {
    let b = (half as u8).reverse_bits();
    if b & 0xF0 == 0xC0 {
        Some((true, b & 0xF))
    } else if b & 0xF0 == 0x30 {
        Some((false, !b & 0xF))
    } else {
        None
    }
}

// ---- RS-FEC block (4.3.1.6) ----------------------------------------------------------------------------------------------------------------------------

/// Number of 16-byte Symbol payloads per RS-FEC block and block length in bytes.
pub const FEC_SYMS: usize = 12;
pub const FEC_BYTES: usize = 194 + 4;

/// Bytes of the RS-FEC code word as the code sees them: wire bit `8j` is the most significant bit of byte `j`.
pub fn wire_to_rsbytes(payload: &[u128; FEC_SYMS]) -> Vec<u32> {
    let mut v = Vec::with_capacity(192);
    for s in payload.iter() {
        for j in 0..16 {
            let b = (*s >> (8 * j)) as u8;
            v.push(b.reverse_bits() as u32);
        }
    }
    v
}

/// One RS-FEC block: 12 payloads, the 12 Symbol-type bits (1 = Ordered Set) and the redundancy. Returns the 198 bytes in transmission order
/// (192 payload, 2 sync bytes = (type bits XOR 0333h) high byte first, P3..P0).
pub fn fec_encode(payload: &[u128; FEC_SYMS], is_os: &[bool; FEC_SYMS]) -> Vec<u8> {
    let mut msg = wire_to_rsbytes(payload);
    let mut sync = 0u32;
    for (i, &o) in is_os.iter().enumerate() {
        sync |= (o as u32) << i;
    }
    sync ^= 0x333;
    msg.push(sync >> 8);
    msg.push(sync & 0xFF);
    let par = Rs::gen23().parity(&msg);
    let mut out: Vec<u8> = msg.iter().map(|&b| b as u8).collect();
    out.extend(par.iter().map(|&b| b as u8));
    out
}

/// Decode a received block of 198 bytes: the corrected payloads, the Symbol types and the decoder verdict.
pub fn fec_decode(bytes: &[u8]) -> (Decode, [u128; FEC_SYMS], [bool; FEC_SYMS]) {
    assert_eq!(bytes.len(), FEC_BYTES);
    let mut cw: Vec<u32> = bytes.iter().map(|&b| b as u32).collect();
    let r = Rs::gen23().decode(&mut cw);
    let mut pl = [0u128; FEC_SYMS];
    for (i, p) in pl.iter_mut().enumerate() {
        for j in 0..16 {
            *p |= ((cw[16 * i + j] as u8).reverse_bits() as u128) << (8 * j);
        }
    }
    let sync = ((cw[192] << 8) | cw[193]) ^ 0x333;
    let mut os = [false; FEC_SYMS];
    for (i, o) in os.iter_mut().enumerate() {
        *o = (sync >> i) & 1 == 1;
    }
    (r, pl, os)
}

/// The START_RS_FEC sequence 0F0F0F0Fh, bit 31 first (Table 4-58): sent as 32 wire bits, not scrambled.
pub const START_RS_FEC: u32 = 0x0F0F_0F0F;

/// Pre-coder of Gen 2 / Gen 3 (4.3.1.6.2): each bit is XORed with the previous coded bit, the first with 0.
#[derive(Clone, Copy, Debug, Default)]
pub struct Precode23 {
    last: u8,
}

impl Precode23 {
    /// Encode `n` wire bits (bit 0 first).
    pub fn encode(&mut self, v: u64, n: usize) -> u64 {
        let mut o = 0u64;
        for i in 0..n {
            self.last ^= ((v >> i) & 1) as u8;
            o |= (self.last as u64) << i;
        }
        o
    }
    pub fn decode(&mut self, v: u64, n: usize) -> u64 {
        let mut o = 0u64;
        for i in 0..n {
            let c = ((v >> i) & 1) as u8;
            o |= ((c ^ self.last) as u64) << i;
            self.last = c;
        }
        o
    }
}

/// A block of 198 bytes as 25 line units: 24 chunks of 64 bits (8 bytes, byte 0 first, MSB of each byte first on the wire) and a final chunk of 48 bits.
pub fn block_to_chunks(bytes: &[u8]) -> Vec<(u64, usize)> {
    let mut v = Vec::new();
    for c in bytes.chunks(8) {
        let mut w = 0u64;
        for (j, &b) in c.iter().enumerate() {
            w |= (b.reverse_bits() as u64) << (8 * j);
        }
        v.push((w, 8 * c.len()));
    }
    v
}

pub fn chunks_to_block(chunks: &[(u64, usize)]) -> Vec<u8> {
    let mut o = Vec::new();
    for &(w, n) in chunks {
        for j in 0..n / 8 {
            o.push(((w >> (8 * j)) as u8).reverse_bits());
        }
    }
    o
}
