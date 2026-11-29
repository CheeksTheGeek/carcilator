// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Gen 2 (10 GT/s, 128b/132b) codecs and block-stream checker (USB 3.2 6.3.2, 6.4.1.2, 6.4.3.3, 7.2.1.3): the 23-bit scrambler, block headers with single-bit
//! correction, the TS1 / TS2 / TSEQ / SYNC / SDS / SKP ordered sets with the DC-balance algorithm, a block transmitter and a block-stream checker (rules `U3-G*`).
//! No Gen 2 link layer is modelled (README section 9). A block is a 4-bit header plus 16 payload symbols (24 for a SKP ordered set), symbols as seen on the wire
//! (after scrambling).

use crate::rules::Rule;
use periph::Violation;

pub const HDR_DATA: u8 = 0b0011;
pub const HDR_CTRL: u8 = 0b1100;
pub const SEED_LANE0: u32 = 0x1d_bfbc;
pub const SEED_LANE1: u32 = 0x06_07bb;
const TAPS: u32 = 0x21_0125;
const MASK: u32 = 0x7f_ffff;

/// The Gen 2 scrambler (6.3.2.3, Figure 6-12): Galois LFSR, output `D22`, feedback `D22` into `D0, D2, D5, D8, D16, D21`; data bits LSB first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Scr2 {
    pub s: u32,
}

impl Scr2 {
    pub fn new(seed: u32) -> Scr2 {
        Scr2 { s: seed & MASK }
    }
    /// Advance by one bit and return the scrambler output bit (D22 before the shift).
    pub fn bit(&mut self) -> u32 {
        let o = (self.s >> 22) & 1;
        self.s = ((self.s << 1) & MASK) ^ if o == 1 { TAPS } else { 0 };
        o
    }
    /// Scramble / descramble a byte (LSB first) and advance eight bits.
    pub fn byte(&mut self, b: u8) -> u8 {
        let mut out = 0u8;
        for i in 0..8 {
            out |= ((((b >> i) & 1) as u32 ^ self.bit()) as u8) << i;
        }
        out
    }
    /// Advance by one symbol without touching data.
    pub fn skip(&mut self) {
        for _ in 0..8 {
            self.bit();
        }
    }
}

/// Block header decode with single-bit correction (6.3.2.4): returns the corrected header and whether a bit was corrected; `None` for a two-bit error.
pub fn decode_header(h: u8) -> Option<(u8, bool)> {
    let h = h & 15;
    for want in [HDR_DATA, HDR_CTRL] {
        let d = (h ^ want).count_ones();
        if d == 0 {
            return Some((want, false));
        }
        if d == 1 {
            return Some((want, true));
        }
    }
    None
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Ts1,
    Ts2,
    Tseq,
    Sync,
    Sds,
    Skp,
    Data,
}

/// A block as sent / received: header and the symbols on the wire.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Block {
    pub hdr: u8,
    pub sym: Vec<u8>,
}

fn ones_minus_zeros(b: u8) -> i32 {
    2 * b.count_ones() as i32 - 8
}

/// The DC-balance symbols for symbols 14 and 15 given the running balance after symbol 11 (6.4.1.2.2).
pub fn dc_symbols(balance: i32) -> Option<(u8, u8)> {
    if balance > 31 {
        Some((0x20, 0x08))
    } else if balance < -31 {
        Some((0xdf, 0xf7))
    } else {
        None
    }
}
/// Only symbol 15 is replaced when the balance is beyond +-15 but within +-31.
pub fn dc_symbol15(balance: i32) -> Option<u8> {
    if balance > 15 {
        Some(0x08)
    } else if balance < -15 {
        Some(0xf7)
    } else {
        None
    }
}

/// A Gen 2 block transmitter for one lane.
pub struct Gen2Tx {
    pub scr: Scr2,
    /// Running DC balance (ones - zeros) over TS1 / TS2 / TSEQ payload bits, saturating at +-511.
    pub dc: i32,
}

impl Gen2Tx {
    pub fn new(seed: u32) -> Gen2Tx {
        Gen2Tx { scr: Scr2::new(seed), dc: 0 }
    }

    /// A TS1 / TS2 / TSEQ block: symbol 0 bypasses and advances, 1..13 scrambled, 14 / 15 identifier (scrambled) or DC-balance symbols (bypass), all advance.
    fn ts_like(&mut self, id: u8, linkfn: Option<u8>, tseq: bool) -> Block {
        let mut plain = [id; 16];
        if tseq {
            plain[4] = 0;
            plain[5] = 0;
        } else {
            plain[4] = 0;
            plain[5] = linkfn.unwrap_or(0);
        }
        let mut wire = [0u8; 16];
        let mut bal = 0;
        for i in 0..14 {
            wire[i] = if i == 0 { plain[0] } else { self.scr.byte(plain[i]) };
            if i == 0 {
                self.scr.skip();
            }
            self.dc = (self.dc + ones_minus_zeros(wire[i])).clamp(-511, 511);
            if i == 11 {
                bal = self.dc; // the running balance at the end of symbol 11 decides symbols 14 and 15 (6.4.1.2.2)
            }
        }
        // symbols 14 and 15
        let (s14, s15) = match (dc_symbols(bal), dc_symbol15(bal)) {
            (Some((a, b)), _) => (Some(a), Some(b)),
            (None, Some(b)) => (None, Some(b)),
            _ => (None, None),
        };
        for (i, dcs) in [(14usize, s14), (15, s15)] {
            match dcs {
                Some(v) => {
                    wire[i] = v;
                    self.scr.skip();
                }
                None => wire[i] = self.scr.byte(plain[i]),
            }
            self.dc = (self.dc + ones_minus_zeros(wire[i])).clamp(-511, 511);
        }
        Block { hdr: HDR_CTRL, sym: wire.to_vec() }
    }

    pub fn ts1(&mut self, linkfn: u8) -> Block {
        self.ts_like(0x1e, Some(linkfn), false)
    }
    pub fn ts2(&mut self, linkfn: u8) -> Block {
        self.ts_like(0x2d, Some(linkfn), false)
    }
    pub fn tseq(&mut self) -> Block {
        self.ts_like(0x87, None, true)
    }
    /// SYNC: all symbols bypass, the scrambler is re-seeded afterwards (6.3.2.3 rule 5); the DC balance is not part of it.
    pub fn sync(&mut self, seed: u32) -> Block {
        let sym: Vec<u8> = (0..16).map(|i| if i % 2 == 0 { 0x00 } else { 0xff }).collect();
        self.scr = Scr2::new(seed);
        Block { hdr: HDR_CTRL, sym }
    }
    /// SDS: bypass the scrambler but advance it; the DC balance restarts with the data stream.
    pub fn sds(&mut self) -> Block {
        let mut sym = vec![0xe1u8; 4];
        sym.extend(std::iter::repeat_n(0x55u8, 12));
        for _ in 0..16 {
            self.scr.skip();
        }
        self.dc = 0;
        Block { hdr: HDR_CTRL, sym }
    }
    /// SKP ordered set with `n` groups of four SKP symbols: SKP x 4N, SKPEND, three seed symbols carrying the LFSR state; the scrambler does not advance.
    pub fn skp(&mut self, n: usize) -> Block {
        let mut sym = vec![0xccu8; 4 * n];
        sym.push(0x33);
        let s = self.scr.s;
        let b1 = ((!(s >> 22) & 1) << 7) as u8 | ((s >> 16) & 0x7f) as u8;
        sym.push(b1);
        sym.push((s >> 8) as u8);
        sym.push(s as u8);
        Block { hdr: HDR_CTRL, sym }
    }
    /// A data block: all 16 symbols scrambled and advancing.
    pub fn data(&mut self, plain: &[u8; 16]) -> Block {
        let sym = plain.iter().map(|&b| self.scr.byte(b)).collect();
        Block { hdr: HDR_DATA, sym }
    }
}

/// Serialize blocks: header bits first (bit 0 of the 4-bit header first), then each symbol LSB first (Figure 6-10).
pub fn to_bits(blocks: &[Block]) -> Vec<bool> {
    let mut v = Vec::new();
    for b in blocks {
        for i in 0..4 {
            v.push((b.hdr >> i) & 1 == 1);
        }
        for &s in &b.sym {
            for i in 0..8 {
                v.push((s >> i) & 1 == 1);
            }
        }
    }
    v
}

/// Parse a bit stream into blocks of known sizes (16 symbols; `skp_len` symbols when the first symbol is CCh in a control block).
pub fn from_bits(bits: &[bool], skp_len: usize) -> Vec<Block> {
    let mut out = Vec::new();
    let mut i = 0;
    while i + 4 + 128 <= bits.len() {
        let mut h = 0u8;
        for k in 0..4 {
            h |= (bits[i + k] as u8) << k;
        }
        let hdr = decode_header(h).map(|x| x.0).unwrap_or(h);
        let sym_at = |j: usize| (0..8).fold(0u8, |a, k| a | ((bits[i + 4 + 8 * j + k] as u8) << k));
        let first = sym_at(0);
        let n = if hdr == HDR_CTRL && first == 0xcc { skp_len } else { 16 };
        if i + 4 + 8 * n > bits.len() {
            break;
        }
        out.push(Block { hdr, sym: (0..n).map(sym_at).collect() });
        i += 4 + 8 * n;
    }
    out
}

/// The checker for a Gen 2 block stream of one lane (rules `U3-G1`..`U3-G5`). Blocks are fed with the raw (uncorrected) 4-bit header.
pub struct Gen2Checker {
    pub v: Vec<Violation<Rule>>,
    scr: Scr2,
    dc: i32,
    ts_since_sync: u32,
    tseq_since_sync: u32,
    after_sds: bool,
    n: u64,
    pub max_ts_between_sync: u32,
}

impl Gen2Checker {
    pub fn new(seed: u32) -> Gen2Checker {
        Gen2Checker { v: Vec::new(), scr: Scr2::new(seed), dc: 0, ts_since_sync: 0, tseq_since_sync: 0, after_sds: false, n: 0, max_ts_between_sync: 32 }
    }

    fn flag(&mut self, r: Rule, msg: String) {
        self.v.push(Violation { rule: r, t: self.n, msg });
    }

    pub fn rule_set(&self) -> Vec<&'static str> {
        let mut s: Vec<&'static str> = self.v.iter().map(|x| x.rule.id()).collect();
        s.sort_unstable();
        s.dedup();
        s
    }

    /// Feed one block (header as received, 16 symbols, or 24 for a SKP ordered set).
    pub fn block(&mut self, hdr: u8, sym: &[u8]) {
        self.n += 1;
        let Some((h, _corrected)) = decode_header(hdr) else {
            self.flag(Rule::BlockHeader, format!("uncorrectable block header {hdr:04b}"));
            return;
        };
        if hdr & 15 != HDR_DATA && hdr & 15 != HDR_CTRL {
            // a single-bit error is corrected and counted (Soft Error Count), not a rule violation of the transmitter; but a transmitter never sends it
            self.flag(Rule::BlockHeader, format!("block header {hdr:04b} is not 0011b or 1100b"));
        }
        if self.after_sds && h != HDR_DATA {
            self.flag(Rule::SdsOrder, "SDS not followed by a data block".into());
        }
        let was_sds = self.after_sds;
        self.after_sds = false;
        if h == HDR_DATA {
            for &w in sym {
                self.scr.byte(w);
            }
            if was_sds {
                self.dc = 0;
            }
            return;
        }
        let first = sym.first().copied().unwrap_or(0);
        match first {
            0x00 => self.check_sync(sym),
            0xe1 => {
                if !(sym.len() == 16 && sym[..4].iter().all(|&b| b == 0xe1) && sym[4..].iter().all(|&b| b == 0x55)) {
                    self.flag(Rule::TsSymbols, "malformed SDS ordered set".into());
                }
                if was_sds {
                    self.flag(Rule::SdsOrder, "two SDS ordered sets in a row".into());
                }
                for _ in 0..16 {
                    self.scr.skip();
                }
                self.after_sds = true;
            }
            0xcc | 0x33 => self.check_skp(sym),
            0x1e | 0x2d | 0x87 => self.check_ts(first, sym),
            _ => {
                self.flag(Rule::TsSymbols, format!("control block starting with {first:02x}"));
                for _ in 0..sym.len() {
                    self.scr.skip();
                }
            }
        }
    }

    fn check_sync(&mut self, sym: &[u8]) {
        let ok = sym.len() == 16 && sym.iter().enumerate().all(|(i, &b)| b == if i % 2 == 0 { 0x00 } else { 0xff });
        if !ok {
            self.flag(Rule::TsSymbols, "malformed SYNC ordered set".into());
        }
        self.ts_since_sync = 0;
        self.tseq_since_sync = 0;
        self.scr = Scr2::new(SEED_LANE0);
    }

    fn check_skp(&mut self, sym: &[u8]) {
        // 4N x CCh, 33h, three seed symbols; no scrambler advance
        let n = sym.iter().take_while(|&&b| b == 0xcc).count();
        let ok = sym.len() == n + 4 && n % 4 == 0 && n <= 36 && sym[n] == 0x33;
        if !ok {
            self.flag(Rule::SkpBlock, format!("SKP ordered set shape (len {}, {} SKP symbols)", sym.len(), n));
            return;
        }
        let b1 = sym[n + 1];
        let s = (((b1 & 0x7f) as u32) << 16) | ((sym[n + 2] as u32) << 8) | sym[n + 3] as u32;
        if (b1 >> 7) != (!(b1 >> 6) & 1) || s != self.scr.s {
            self.flag(Rule::SkpBlock, format!("SKP scrambler seed {s:06x} != LFSR {:06x}", self.scr.s));
        }
    }

    fn check_ts(&mut self, id: u8, sym: &[u8]) {
        let is_tseq = id == 0x87;
        if sym.len() != 16 {
            self.flag(Rule::TsSymbols, "training set is not 16 symbols".into());
            return;
        }
        if is_tseq {
            self.tseq_since_sync += 1;
            if self.tseq_since_sync > 16384 {
                self.flag(Rule::SyncInterval, "more than 16384 TSEQ ordered sets without SYNC".into());
                self.tseq_since_sync = 0;
            }
        } else {
            self.ts_since_sync += 1;
            if self.ts_since_sync > self.max_ts_between_sync {
                self.flag(Rule::SyncInterval, format!("more than {} TS1/TS2 ordered sets without SYNC", self.max_ts_between_sync));
                self.ts_since_sync = 0;
            }
        }
        let mut plain = [0u8; 16];
        plain[0] = sym[0];
        self.scr.skip();
        self.dc = (self.dc + ones_minus_zeros(sym[0])).clamp(-511, 511);
        let mut bal = self.dc;
        for i in 1..14 {
            plain[i] = self.scr.byte(sym[i]);
            self.dc = (self.dc + ones_minus_zeros(sym[i])).clamp(-511, 511);
            if i == 11 {
                bal = self.dc;
            }
        }
        let (e14, e15) = match (dc_symbols(bal), dc_symbol15(bal)) {
            (Some((a, b)), _) => (Some(a), Some(b)),
            (None, Some(b)) => (None, Some(b)),
            _ => (None, None),
        };
        for (i, e) in [(14usize, e14), (15, e15)] {
            match e {
                Some(v) => {
                    plain[i] = sym[i];
                    self.scr.skip();
                    if sym[i] != v {
                        self.flag(Rule::TsSymbols, format!("symbol {i} should be the DC-balance symbol {v:02x}, is {:02x}", sym[i]));
                    }
                }
                None => {
                    plain[i] = self.scr.byte(sym[i]);
                    if plain[i] != id {
                        self.flag(Rule::TsSymbols, format!("symbol {i} should be the identifier {id:02x} (balance {bal}), is {:02x}", plain[i]));
                    }
                }
            }
            self.dc = (self.dc + ones_minus_zeros(sym[i])).clamp(-511, 511);
        }
        let idok = |r: std::ops::Range<usize>| plain[r].iter().all(|&b| b == id);
        let mut ok = idok(0..4) && idok(6..14);
        ok &= plain[4] == 0 && (!is_tseq || plain[5] == 0);
        if !ok {
            self.flag(Rule::TsSymbols, format!("TS symbols {:02x?}", &plain[..14]));
        }
    }
}
