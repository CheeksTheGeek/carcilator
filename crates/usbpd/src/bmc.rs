// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The USB PD physical layer coding (USB PD R3.3 chapter 5): 4b5b symbols and K-codes (Table 5.2), the ordered sets (Tables 5.3, 5.4), CRC-32 (5.3.1.1.4), BMC line coding
//! at the pin level (edge lists with ps timestamps) and the decoder that turns the edges of one transmission back into a frame and the list of coding defects it found.

use crate::cc::{Ps, US};

pub const K_SYNC1: u8 = 0b11000;
pub const K_SYNC2: u8 = 0b10001;
pub const K_SYNC3: u8 = 0b00110;
pub const K_RST1: u8 = 0b00111;
pub const K_RST2: u8 = 0b11001;
pub const K_EOP: u8 = 0b01101;

/// Data symbols of Table 5.2, index = nibble.
pub const SYM4: [u8; 16] = [
    0b11110, 0b01001, 0b10100, 0b10101, 0b01010, 0b01011, 0b01110, 0b01111, 0b10010, 0b10011, 0b10110, 0b10111, 0b11010, 0b11011, 0b11100, 0b11101,
];

/// The nominal bit time (3.333 us = 1 / 300 kbps) and the preamble length.
pub const UI_NOM: Ps = 3_333_333;
pub const PREAMBLE_BITS: usize = 64;

pub fn nibble_of(sym: u8) -> Option<u8> {
    SYM4.iter().position(|&s| s == sym).map(|i| i as u8)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Sop {
    Sop,
    SopP,
    SopPP,
    SopPDebug,
    SopPPDebug,
    HardReset,
    CableReset,
}

impl Sop {
    /// The four K-codes of the ordered set, first transmitted first.
    pub fn codes(self) -> [u8; 4] {
        match self {
            Sop::Sop => [K_SYNC1, K_SYNC1, K_SYNC1, K_SYNC2],
            Sop::SopP => [K_SYNC1, K_SYNC1, K_SYNC3, K_SYNC3],
            Sop::SopPP => [K_SYNC1, K_SYNC3, K_SYNC1, K_SYNC3],
            Sop::SopPDebug => [K_SYNC1, K_RST2, K_RST2, K_SYNC3],
            Sop::SopPPDebug => [K_SYNC1, K_RST2, K_SYNC3, K_SYNC2],
            Sop::HardReset => [K_RST1, K_RST1, K_RST1, K_RST2],
            Sop::CableReset => [K_RST1, K_SYNC1, K_RST1, K_SYNC3],
        }
    }
    pub fn from_codes(c: [u8; 4]) -> Option<Sop> {
        [Sop::Sop, Sop::SopP, Sop::SopPP, Sop::SopPDebug, Sop::SopPPDebug, Sop::HardReset, Sop::CableReset].into_iter().find(|s| s.codes() == c)
    }
    pub fn is_reset(self) -> bool {
        matches!(self, Sop::HardReset | Sop::CableReset)
    }
}

/// CRC-32 of USB PD (polynomial 04C11DB7h, initial FFFFFFFFh, reflected, complemented; residual C704DD7Bh), identical to the one of USB 3.
pub fn crc32(data: &[u8]) -> u32 {
    let mut c = 0xFFFF_FFFFu32;
    for &b in data {
        c ^= u32::from(b);
        for _ in 0..8 {
            c = if c & 1 != 0 { (c >> 1) ^ 0xEDB8_8320 } else { c >> 1 };
        }
    }
    !c
}

/// The residual: the CRC of the payload followed by its CRC (little endian) is this constant.
pub const CRC_RESIDUAL: u32 = 0xC704_DD7B;

pub fn residual(data_with_crc: &[u8]) -> u32 {
    // the register of the reflected implementation after the data and its CRC is DEBB20E3h, the constant of the specification is that value read MSB first
    let mut c = 0xFFFF_FFFFu32;
    for &b in data_with_crc {
        c ^= u32::from(b);
        for _ in 0..8 {
            c = if c & 1 != 0 { (c >> 1) ^ 0xEDB8_8320 } else { c >> 1 };
        }
    }
    c.reverse_bits()
}

/// The data bits (before BMC) of a transmission: preamble, ordered set and for a message the 4b5b payload, CRC and EOP. Transmitted LSB first per 5-bit symbol.
pub fn bits(sop: Sop, payload: &[u8]) -> Vec<bool> {
    let mut v = Vec::new();
    for i in 0..PREAMBLE_BITS {
        v.push(i % 2 == 1);
    }
    let sym = |s: u8, v: &mut Vec<bool>| {
        for i in 0..5 {
            v.push((s >> i) & 1 != 0);
        }
    };
    for k in sop.codes() {
        sym(k, &mut v);
    }
    if !sop.is_reset() {
        let crc = crc32(payload);
        for &b in payload.iter().chain(crc.to_le_bytes().iter()) {
            sym(SYM4[(b & 15) as usize], &mut v);
            sym(SYM4[(b >> 4) as usize], &mut v);
        }
        sym(K_EOP, &mut v);
    }
    v
}

/// BMC line coding of `data` starting at `t0` with the unit interval `ui`: the list of (time, new level) transitions. The line is idle low before the first bit, every cell
/// starts with a transition and a 1 has one more at mid cell. The second return value is the end of the last cell; the line level there is the last level of the list.
pub fn edges(data: &[bool], t0: Ps, ui: Ps) -> (Vec<(Ps, bool)>, Ps) {
    let mut e = Vec::with_capacity(data.len() * 2);
    let mut lvl = false;
    let mut t = t0;
    for &b in data {
        lvl = !lvl;
        e.push((t, lvl));
        if b {
            lvl = !lvl;
            e.push((t + ui / 2, lvl));
        }
        t += ui;
    }
    (e, t)
}

/// Defects the decoder finds in one transmission, each with the rule it violates (the checker maps them).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Defect {
    /// Fewer or more than 64 preamble bits, or not alternating 0 1 0 1 ... starting with 0 and ending with 1.
    Preamble,
    /// A cell without its boundary transition, or more than one mid cell transition, or a transition at a time that fits neither.
    Coding,
    /// A unit interval outside 3.03 .. 3.70 us.
    UiRange,
    /// The bit rate after the preamble differs from the bit rate of the last 32 preamble bits by more than 0.25 %.
    BitRate,
    /// A 5-bit symbol that is not in Table 5.2, or a K-code inside the payload.
    Symbol,
    /// The first four symbols are not a valid ordered set.
    OrderedSet,
    /// CRC residual is not C704DD7Bh.
    Crc,
    /// No EOP K-code at the end, or symbols after it, or a payload that is not a whole number of bytes.
    Eop,
    /// A reset signalling that carries a payload.
    ResetPayload,
}

/// One decoded transmission.
#[derive(Clone, Debug)]
pub struct Rx {
    /// First edge (start of the first preamble bit).
    pub start: Ps,
    /// End of the last bit cell.
    pub end: Ps,
    /// The driver left the line (`oe` fell).
    pub release: Ps,
    /// The unit interval measured over the last 32 preamble bits.
    pub ui: Ps,
    pub sop: Option<Sop>,
    /// The payload without CRC (empty for a reset).
    pub payload: Vec<u8>,
    pub defects: Vec<Defect>,
    /// The line level at the end of the last bit and the time of the last high-to-low transition of the driven line.
    pub last_level: bool,
    pub last_fall: Option<Ps>,
    /// Number of decoded bits (incl. preamble).
    pub nbits: usize,
}

impl Rx {
    pub fn ok(&self) -> bool {
        self.defects.is_empty()
    }
}

/// UI limits (Table 5.9) in ps.
pub const UI_MIN: Ps = 3_030_000;
pub const UI_MAX: Ps = 3_700_000;

/// Decode the transmission with the transitions `e` (time, new level), released at `release`. A relative drift beyond the limit is `drift_ppm` (2500 = 0.25 %).
pub fn decode(e: &[(Ps, bool)], release: Ps) -> Rx {
    let mut rx = Rx { start: e.first().map_or(release, |x| x.0), end: release, release, ui: 0, sop: None, payload: vec![], defects: vec![], last_level: false, last_fall: None, nbits: 0 };
    let d = |x: Defect, rx: &mut Rx| {
        if !rx.defects.contains(&x) {
            rx.defects.push(x);
        }
    };
    if e.len() < 97 {
        d(Defect::Preamble, &mut rx);
        return rx;
    }
    // the preamble: cell 2k starts at edge 3k, cell 2k+1 at edge 3k+1, mid cell at 3k+2
    let ui = (e[96].0 - e[48].0) / 32;
    rx.ui = ui;
    if !(UI_MIN..=UI_MAX).contains(&ui) {
        d(Defect::UiRange, &mut rx);
    }
    let thr = ui * 3 / 4;
    // walk the cells
    let mut bits: Vec<bool> = Vec::new();
    let mut cell_start: Vec<Ps> = Vec::new();
    let mut i = 0usize;
    let mut s = e[0].0;
    let mut lvl_prev = false;
    let mut coding_bad = false;
    while i < e.len() {
        // e[i] is the start of a cell: it has to be a transition
        if e[i].1 == lvl_prev {
            coding_bad = true;
        }
        s = e[i].0;
        cell_start.push(s);
        let next = e.get(i + 1);
        match next {
            Some(&(tn, ln)) if tn - s < thr => {
                bits.push(true);
                if ln == e[i].1 {
                    coding_bad = true;
                }
                lvl_prev = ln;
                i += 2;
                // the next cell's start must be about half a UI after the mid transition
                if let Some(&(t3, _)) = e.get(i) {
                    let dt = t3 - tn;
                    if dt + dt / 4 < ui / 2 || dt > ui / 2 + ui / 4 {
                        // a boundary that is early or late by more than a quarter of a UI is not a cell boundary
                        coding_bad = true;
                    }
                }
            }
            _ => {
                bits.push(false);
                lvl_prev = e[i].1;
                i += 1;
                if let Some(&(t3, _)) = e.get(i) {
                    let dt = t3 - s;
                    if dt + ui / 4 < ui || dt > ui + ui / 4 {
                        coding_bad = true;
                    }
                }
            }
        }
    }
    let _ = s;
    // end of the last cell: a last cell that is a 0 ends one UI after its start, a 1 one UI after its start too
    let last_start = *cell_start.last().unwrap();
    rx.end = last_start + ui;
    rx.nbits = bits.len();
    rx.last_level = e.last().unwrap().1;
    rx.last_fall = e.iter().rev().find(|x| !x.1).map(|x| x.0);
    if release + ui / 4 < rx.end {
        coding_bad = true;
    }
    // the preamble: 64 alternating bits starting with 0 (PD 5.3.1.1.1)
    let pre_ok = bits.len() >= PREAMBLE_BITS && bits[..PREAMBLE_BITS].iter().enumerate().all(|(i, &b)| b == (i % 2 == 1));
    // bit rate after the preamble against the preamble's: the reference is the last 32 bits of a 64-bit preamble (PD 5.3.4), so a frame whose preamble is wrong is reported
    // by UPD-P3 only and the bit rate rule is not applied to it
    if pre_ok && cell_start.len() > 64 {
        let n = cell_start.len() - 64 - 1;
        if n >= 8 {
            let span = cell_start[cell_start.len() - 1] - cell_start[64];
            let per = span / n as u64;
            if per.abs_diff(ui) * 1_000_000 > ui.max(1) * crate::mutation::limu("pBitRate_ppm", 2500) {
                d(Defect::BitRate, &mut rx);
            }
        }
    }
    // every cell inside the UI window
    for w in cell_start.windows(2) {
        let c = w[1] - w[0];
        if !(UI_MIN..=UI_MAX).contains(&c) {
            d(Defect::UiRange, &mut rx);
        }
    }
    if coding_bad {
        d(Defect::Coding, &mut rx);
    }
    // preamble content
    if !pre_ok {
        d(Defect::Preamble, &mut rx);
        return rx;
    }
    // a preamble that runs longer than 64 bits continues the alternation: the first non-alternating bit is a symbol bit, so the ordered set then starts late and fails below
    let body = &bits[PREAMBLE_BITS..];
    let mut syms: Vec<u8> = body.chunks(5).filter(|c| c.len() == 5).map(|c| c.iter().enumerate().fold(0u8, |a, (i, &b)| a | (u8::from(b) << i))).collect();
    let rem = body.len() % 5;
    if syms.len() < 4 {
        d(Defect::OrderedSet, &mut rx);
        return rx;
    }
    let os: [u8; 4] = [syms[0], syms[1], syms[2], syms[3]];
    rx.sop = Sop::from_codes(os);
    if rx.sop.is_none() {
        d(Defect::OrderedSet, &mut rx);
        return rx;
    }
    syms.drain(..4);
    if rx.sop.unwrap().is_reset() {
        if !syms.is_empty() || rem != 0 {
            d(Defect::ResetPayload, &mut rx);
        }
        return rx;
    }
    if rem != 0 {
        d(Defect::Eop, &mut rx);
    }
    // payload symbols up to the EOP
    let Some(eop) = syms.iter().position(|&s| s == K_EOP) else {
        d(Defect::Eop, &mut rx);
        // the symbols still have to be data symbols
        if syms.iter().any(|&s| nibble_of(s).is_none()) {
            d(Defect::Symbol, &mut rx);
        }
        return rx;
    };
    if eop + 1 != syms.len() {
        d(Defect::Eop, &mut rx);
    }
    let mut nibs = Vec::new();
    for &s in &syms[..eop] {
        match nibble_of(s) {
            Some(n) => nibs.push(n),
            None => d(Defect::Symbol, &mut rx),
        }
    }
    if rx.defects.contains(&Defect::Symbol) {
        return rx;
    }
    if nibs.len() % 2 != 0 || nibs.len() < 8 {
        d(Defect::Crc, &mut rx);
        return rx;
    }
    let bytes: Vec<u8> = nibs.chunks(2).map(|c| c[0] | (c[1] << 4)).collect();
    if residual(&bytes) != CRC_RESIDUAL {
        d(Defect::Crc, &mut rx);
    }
    rx.payload = bytes[..bytes.len() - 4].to_vec();
    rx
}

pub const _US: Ps = US;
