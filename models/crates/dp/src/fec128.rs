// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The RS(198,194) FEC of the 128b/132b PHY layer on the PHY logical frame (DP2 3.5.2.11, 3.5.2.13.2, Table 3-27): per physical lane the stream after link training is, with FEC,
//! RS blocks of 12 x (1-bit CDI + super symbol of four 32-bit symbols), four padded bits `0011b` and one 32-bit RS parity symbol (P3 first); eight blocks form a PHY logical frame of
//! 384 symbols (the parity symbols come on top) with the PHY sync symbol as Symbol[44] of the last block (the first symbol of its last super symbol). On one lane four interleaved
//! blocks of 24 super symbols, eight padded bits and two parity symbols (PE3, PO3, PE2, PO2, PE1, PO1, PE0, PO0) form the frame; the even-numbered RS data bytes belong to the
//! even encoder, the odd ones to the odd encoder, and the sync symbols are Symbol[44] and Symbol[92] of each interleaved block's frame position (3.5.2.13.2).
//!
//! RS data bytes are the serial bits of the block, bit 0 of a field first, eight to a byte with the first bit as bit 0. The transmitted CDI is the raw CDI XORed with the 12-bit
//! pattern 333h (the first CDI of a block with its bit 0, DP2 Table 3-25), which keeps the long runs of zero CDIs DC balanced. The pre-coding of 3.5.2.12 follows the FEC (`precode`).
//!
//! **Open point** (verified against the specification's own examples): the one-lane example (Table 3-32: PE3 .. PO0 = 85 8D D2 7D / BD 7C AB 92) is reproduced exactly with all
//! encoder registers cleared before the block, as 3.5.2.11 says. The four- and two-lane example (Table 3-31: FEC_ENC_P3..P0 of lane 0 = 9B 9B 83 E2, and the other three lanes) is
//! reproduced for all four lanes only when the encoder registers hold `TABLE_3_31_PRESET` before the first data byte; the data of that table is the scrambler output exactly. The model
//! follows the text (zero), `Fec128Cfg::preset` carries the other reading, `tests/fec128.rs` documents both.

use crate::fec::RS198;
use crate::mutation::limu;
use crate::rules::Rule;

/// Super symbols of an RS block on 4 / 2 lanes, RS blocks (interleaved: pairs) of a PHY logical frame, the position of the sync symbol in the last block (Symbol[44]).
pub const SS_PER_BLOCK: usize = 12;
pub const BLOCKS: usize = 8;
pub const SYNC_POS: usize = 44;
/// The register preset that reproduces Table 3-31 (r0, r1, r2, r3).
pub const TABLE_3_31_PRESET: [u8; 4] = [0xcc, 0xc6, 0xbd, 0x8a];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Item {
    /// The transmitted 1-bit CDI.
    Cdi(bool),
    /// A 32-bit symbol (data, control or the PHY sync symbol).
    Sym(u32),
    /// The padded bits: 0011b (value 3) on 4 / 2 lanes, 0011 0011b (33h) on one lane.
    Pad(u8),
    /// A 32-bit RS parity symbol: the four parity bytes, the first transmitted in bits 31:24.
    Par(u32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Fec128Fault {
    #[default]
    None,
    /// A bit of the parity symbol of block 1 is wrong (F12).
    BadParity,
    /// The CDIs are not XORed with 333h before the encoder (F12).
    CdiNotXored,
    /// The padded bits are 0010b (F13).
    BadPad,
    /// The sync symbol is Symbol[40] of the last block, not Symbol[44] (F13).
    SyncMisplaced,
    /// The last block has eleven super symbols (F13).
    ShortBlock,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Cfg {
    pub one_lane: bool,
    /// Encoder register preset (r0..r3); zero is the specification's text.
    pub preset: [u8; 4],
    pub fault: Fec128Fault,
}

fn one(l: bool) -> usize {
    if l { 2 } else { 1 }
}

/// Super symbols per RS block (per interleaved block on one lane).
pub fn ss_per_block(one_lane: bool) -> usize {
    SS_PER_BLOCK * one(one_lane)
}

/// RS blocks per PHY logical frame as the framing sees them (interleaved blocks on one lane).
pub fn blocks_per_frame(one_lane: bool) -> usize {
    BLOCKS / one(one_lane)
}

/// Symbols of one block / interleaved block.
pub fn symbols_per_block(one_lane: bool) -> usize {
    4 * ss_per_block(one_lane)
}

fn pad_bits(one_lane: bool) -> usize {
    4 * one(one_lane)
}

/// The XOR pattern of the CDI group field (DP2 Table 3-25): the CDI of super symbol `i` of a 12-super-symbol group.
pub fn cdi_xor(i: usize) -> bool {
    (0x333u16 >> (i % 12)) & 1 != 0
}

fn bytes_of(bits: &[bool]) -> Vec<u16> {
    bits.chunks(8).map(|c| c.iter().enumerate().fold(0u16, |v, (i, &b)| if b { v | 1 << i } else { v })).collect()
}

/// P3..P0 of an RS data block: the encoder of DP2 Figure 3-42 over the bytes, registers preset to `preset`.
pub fn parity(bytes: &[u16], preset: [u8; 4]) -> [u8; 4] {
    let mut r = [u16::from(preset[0]), u16::from(preset[1]), u16::from(preset[2]), u16::from(preset[3])];
    let (g, gf) = (RS198.g, &RS198.gf);
    for &d in bytes {
        let fb = d ^ r[3];
        r[3] = r[2] ^ gf.mul(g[3], fb);
        r[2] = r[1] ^ gf.mul(g[2], fb);
        r[1] = r[0] ^ gf.mul(g[1], fb);
        r[0] = gf.mul(g[0], fb);
    }
    [r[3] as u8, r[2] as u8, r[1] as u8, r[0] as u8]
}

/// The parity symbols of the data items of one block (the CDI, symbol and pad items, not the parity): one `[u8; 4]` (P3..P0) per block, or per encoder (even, odd) on one lane.
pub fn block_parity(one_lane: bool, data: &[Item], preset: [u8; 4]) -> Vec<[u8; 4]> {
    let mut bits = vec![];
    for it in data {
        match *it {
            Item::Cdi(b) => bits.push(b),
            Item::Sym(w) => bits.extend((0..32).map(|i| (w >> i) & 1 != 0)),
            Item::Pad(p) => bits.extend((0..pad_bits(one_lane)).map(|i| (p >> i) & 1 != 0)),
            Item::Par(_) => {}
        }
    }
    let bytes = bytes_of(&bits);
    if one_lane {
        let e: Vec<u16> = bytes.iter().step_by(2).copied().collect();
        let o: Vec<u16> = bytes.iter().skip(1).step_by(2).copied().collect();
        vec![parity(&e, preset), parity(&o, preset)]
    } else {
        vec![parity(&bytes, preset)]
    }
}

fn par_items(one_lane: bool, p: &[[u8; 4]]) -> Vec<Item> {
    if one_lane {
        let (e, o) = (p[0], p[1]);
        vec![
            Item::Par(u32::from_be_bytes([e[0], o[0], e[1], o[1]])),
            Item::Par(u32::from_be_bytes([e[2], o[2], e[3], o[3]])),
        ]
    } else {
        vec![Item::Par(u32::from_be_bytes(p[0]))]
    }
}

/// The items of one PHY logical frame of one lane: `cdi` the raw CDI of each super symbol (`4 * ... ` of them: 96 per frame) and `syms` the 384 link symbols and the PHY sync symbol
/// in their positions (the sync symbol is Symbol[44] of the last block: index 380; the caller puts it there). Returns the transmitted stream with the CDIs XORed and the parity symbols.
pub fn encode_frame(cfg: &Cfg, cdi: &[bool], syms: &[u32]) -> Vec<Item> {
    let ol = cfg.one_lane;
    let nb = blocks_per_frame(ol);
    let ss = ss_per_block(ol);
    let mut out = vec![];
    let mut syms = syms.to_vec();
    if cfg.fault == Fec128Fault::SyncMisplaced && syms.len() == 384 {
        let (a, b) = (syms[380], syms[376]);
        syms[380] = b;
        syms[376] = a;
    }
    for b in 0..nb {
        let mut data = vec![];
        for s in 0..ss {
            let k = b * ss + s;
            let raw = cdi.get(k).copied().unwrap_or(false);
            // the XORed CDI is what goes on the wire; CdiNotXored feeds the raw one to the encoder and sends the XORed one
            data.push(Item::Cdi(raw ^ cdi_xor(s)));
            if cfg.fault == Fec128Fault::ShortBlock && b == nb - 1 && s == ss - 1 {
                break;
            }
            for i in 0..4 {
                data.push(Item::Sym(syms.get(b * 4 * ss + 4 * s + i).copied().unwrap_or(0)));
            }
        }
        data.push(Item::Pad(match (cfg.fault, ol) {
            (Fec128Fault::BadPad, false) => 2,
            (Fec128Fault::BadPad, true) => 0x32,
            (_, false) => 3,
            (_, true) => 0x33,
        }));
        let mut enc_data = data.clone();
        if cfg.fault == Fec128Fault::CdiNotXored {
            for it in enc_data.iter_mut() {
                if let Item::Cdi(c) = it {
                    *c ^= true;
                }
            }
        }
        let mut p = block_parity(ol, &enc_data, cfg.preset);
        if cfg.fault == Fec128Fault::BadParity && b == 1 {
            p[0][2] ^= 0x10;
        }
        out.extend(data);
        out.extend(par_items(ol, &p));
    }
    out
}

/// The serial bit stream of items (bit 0 first; the parity symbol most significant byte first, DP2 3.5.2.14).
pub fn serialize(items: &[Item]) -> Vec<bool> {
    let mut v = vec![];
    for it in items {
        match *it {
            Item::Cdi(b) => v.push(b),
            Item::Sym(w) => v.extend((0..32).map(|i| (w >> i) & 1 != 0)),
            // 0011b (four bits) on 4 / 2 lanes, 33h (eight) on one lane
            Item::Pad(p) => v.extend((0..if p > 15 { 8 } else { 4 }).map(|i| (p >> i) & 1 != 0)),
            Item::Par(p) => v.extend(p.to_be_bytes().iter().flat_map(|b| (0..8).map(move |i| (b >> i) & 1 != 0))),
        }
    }
    v
}

/// The pre-coding of the serial stream (DP2 3.5.2.12): `btx[n] = a[n] xor btx[n - 1]`.
pub fn precode(bits: &[bool]) -> Vec<bool> {
    crate::fec::precode(bits)
}

/// What the receiver found in a frame.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    pub blocks: usize,
}

/// The receiver of one lane's PHY logical frame: the block structure (DP-F13), the padded bits, the position of the sync symbol and the RS parity of every block (DP-F12). A block
/// the decoder could correct (up to two RS symbol errors) is still reported: the transmitter's parity has to be right. `is_sync` recognises the PHY sync symbol.
pub fn check_frame(cfg: &Cfg, items: &[Item], is_sync: &dyn Fn(u32) -> bool) -> (Vec<(Rule, String)>, Stats) {
    let ol = cfg.one_lane;
    let mut v = vec![];
    let mut st = Stats::default();
    let mut add = |r: Rule, m: String| {
        if !crate::mutation::off(r.id()) {
            v.push((r, m));
        }
    };
    let nb = limu("F128_blocks", blocks_per_frame(ol) as u64) as usize;
    let ss = limu("F128_ss", ss_per_block(ol) as u64) as usize;
    let sync_at = limu("F128_sync", SYNC_POS as u64) as usize;
    let mut i = 0usize;
    let mut sync_seen = 0usize;
    for b in 0..nb {
        let start = i;
        let mut data: Vec<Item> = vec![];
        for s in 0..ss {
            let Some(Item::Cdi(c)) = items.get(i).copied() else {
                add(Rule::RsBlockLayout, format!("block {b}: no CDI bit at super symbol {s}: {:?}", items.get(i)));
                return (v, st);
            };
            data.push(Item::Cdi(c));
            i += 1;
            for k in 0..4 {
                let Some(Item::Sym(w)) = items.get(i).copied() else {
                    add(Rule::RsBlockLayout, format!("block {b}: no symbol at super symbol {s}, symbol {k}: {:?}", items.get(i)));
                    return (v, st);
                };
                if is_sync(w) {
                    sync_seen += 1;
                    let pos = 4 * s + k;
                    // the sync symbol is Symbol[44], the first symbol of the last super symbol, of the last block (one lane: Table 3-27 names Symbol[44] and Symbol[92], the text
                    // after that is cut off in the extraction: both are accepted, the frame position of one lane is not checked further)
                    let ok = b + 1 == nb && (pos == sync_at || ol && pos == sync_at + 48);
                    if !ok {
                        add(Rule::RsBlockLayout, format!("PHY sync symbol {w:08x} at Symbol[{pos}] of block {b}, expected Symbol[{sync_at}] of the last block"));
                    }
                }
                data.push(Item::Sym(w));
                i += 1;
            }
        }
        let want_pad: u8 = if ol { 0x33 } else { 3 };
        match items.get(i).copied() {
            Some(Item::Pad(p)) if p == want_pad => {
                data.push(Item::Pad(p));
                i += 1;
            }
            other => {
                add(Rule::RsBlockLayout, format!("block {b}: padded bits {other:?}, {want_pad:02x} expected"));
                if let Some(Item::Pad(p)) = other {
                    data.push(Item::Pad(p));
                    i += 1;
                } else {
                    return (v, st);
                }
            }
        }
        let npar = if ol { 2 } else { 1 };
        let mut got = vec![];
        for _ in 0..npar {
            let Some(Item::Par(p)) = items.get(i).copied() else {
                add(Rule::RsBlockLayout, format!("block {b}: no parity symbol: {:?}", items.get(i)));
                return (v, st);
            };
            got.push(p);
            i += 1;
        }
        let want = block_parity(ol, &data, cfg.preset);
        let want_syms = par_items(ol, &want);
        let got_items: Vec<Item> = got.iter().map(|&p| Item::Par(p)).collect();
        if want_syms != got_items {
            add(Rule::RsParity128, format!("block {b} (items {start}..{i}): parity {got:08x?}, {:08x?} expected", want_syms.iter().map(|x| if let Item::Par(p) = x { *p } else { 0 }).collect::<Vec<_>>()));
        }
        st.blocks += 1;
    }
    if sync_seen == 0 || sync_seen > 1 + usize::from(ol) {
        add(Rule::RsBlockLayout, format!("{sync_seen} PHY sync symbols in the frame, one expected"));
    }
    if i != items.len() {
        add(Rule::RsBlockLayout, format!("{} items after the last block", items.len() - i));
    }
    (v, st)
}

// ---- the receiver of the serial lane bits: pre-coding removal, 1584-bit block aligner, block parser ---------------------------------------------------------------------------

/// Bits of an RS(198,194) codeword on the wire: 194 data bytes (12 x 129 bits and four padded bits) and the 32-bit parity symbol (DP2 3.5.2.11: 198 x 8 = 1584).
pub const CODEWORD_BITS: usize = 1584;
/// Consecutive blocks with a valid RS parity that make an alignment (defined here: a wrong offset passes one block with probability 2^-32).
pub const HUNT_BLOCKS: usize = 3;

/// Bits of one block of the framing: a codeword on 4 / 2 lanes, the two interleaved codewords of an interleaved block on one lane.
pub fn block_bits(one_lane: bool) -> usize {
    CODEWORD_BITS * one(one_lane)
}

fn bit_field(bits: &[bool]) -> u32 {
    bits.iter().enumerate().fold(0u32, |v, (i, &b)| v | u32::from(b) << i)
}

/// A block of serial bits (pre-coding already removed, first bit of the block first) as the items of the framing, `None` when the number of bits is not `block_bits`.
pub fn parse_block(one_lane: bool, bits: &[bool]) -> Option<Vec<Item>> {
    if bits.len() != block_bits(one_lane) {
        return None;
    }
    let mut items = vec![];
    let mut i = 0;
    for _ in 0..ss_per_block(one_lane) {
        items.push(Item::Cdi(bits[i]));
        i += 1;
        for _ in 0..4 {
            items.push(Item::Sym(bit_field(&bits[i..i + 32])));
            i += 32;
        }
    }
    let pb = pad_bits(one_lane);
    items.push(Item::Pad(bit_field(&bits[i..i + pb]) as u8));
    i += pb;
    for _ in 0..one(one_lane) {
        let b: [u8; 4] = std::array::from_fn(|k| bit_field(&bits[i + 8 * k..i + 8 * k + 8]) as u8);
        items.push(Item::Par(u32::from_be_bytes(b)));
        i += 32;
    }
    debug_assert_eq!(i, bits.len());
    Some(items)
}

/// Does the block at the start of `bits` have the parity symbol the RS(198,194) encoder gives for its data (the structure is not judged)?
fn block_parity_ok(one_lane: bool, bits: &[bool], preset: [u8; 4]) -> bool {
    let Some(items) = parse_block(one_lane, bits) else { return false };
    let n = items.len() - one(one_lane);
    let want = par_items(one_lane, &block_parity(one_lane, &items[..n], preset));
    want == items[n..]
}

/// The block aligner of a receiver that joins a lane's bit stream (pre-coding removed): the offset in `0..block_bits` at which `blocks` consecutive blocks carry a valid RS parity
/// symbol, the lowest such offset. `None` while there are not enough bits (offset + `blocks` x `block_bits`) or no offset qualifies.
pub fn find_alignment(one_lane: bool, bits: &[bool], blocks: usize, preset: [u8; 4]) -> Option<usize> {
    let bb = block_bits(one_lane);
    (0..bb).find(|&off| (0..blocks).all(|k| bits.get(off + k * bb..off + (k + 1) * bb).is_some_and(|b| block_parity_ok(one_lane, b, preset))))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Lock {
    /// Collecting the first blocks: the alignment is looked for (the first bit after link training is the first CDI of RS Block[0], 3.5.2.13.1: offset 0 is expected).
    Hunt,
    Locked,
    /// No alignment was found (reported once).
    Lost,
}

/// The receiver of the RS(198,194) FEC of a 128b/132b link: it takes 32 serial bits per lane per clock (the stream after link training: 1-bit CDI, link symbols, padded bits and
/// parity symbols, pre-coded), removes the pre-coding (DP2 3.5.2.12), aligns on the RS blocks, judges every PHY logical frame with `check_frame` (DP-F12 parity, DP-F13 structure,
/// the sync symbol position) and hands the link symbols with their CDI bits (the XOR pattern of Table 3-25 removed) on as `words`, one `[W; 4]` per link symbol cycle, so that the
/// receiver of the link layer sees the stream it would see without the FEC.
pub struct Rx {
    pub lanes: usize,
    pub cfg: Cfg,
    prev: [bool; 4],
    bits: [Vec<bool>; 4],
    lock: Lock,
    frame: [Vec<Item>; 4],
    blocks_in_frame: usize,
    pub viol: Vec<(Rule, String)>,
    pub words: std::collections::VecDeque<[crate::c128::W; 4]>,
    /// Blocks and PHY logical frames received.
    pub blocks: u64,
    pub frames: u64,
}

impl Rx {
    pub fn new(lanes: usize) -> Rx {
        Rx {
            lanes,
            cfg: Cfg { one_lane: lanes == 1, ..Default::default() },
            prev: [false; 4],
            bits: Default::default(),
            lock: Lock::Hunt,
            frame: Default::default(),
            blocks_in_frame: 0,
            viol: vec![],
            words: Default::default(),
            blocks: 0,
            frames: 0,
        }
    }

    /// 32 serial bits of every lane (bit 0 of the word first).
    pub fn push(&mut self, w: [u32; 4]) {
        let n = self.lanes;
        for (l, x) in w.iter().enumerate().take(n) {
            for i in 0..32 {
                let b = (x >> i) & 1 != 0;
                // arx[n] = brx[n - 1] xor brx[n]
                self.bits[l].push(self.prev[l] ^ b);
                self.prev[l] = b;
            }
        }
        let ol = self.cfg.one_lane;
        let bb = block_bits(ol);
        if self.lock == Lock::Hunt {
            let hb = limu("F128_hunt", HUNT_BLOCKS as u64) as usize;
            if self.bits[0].len() < hb * bb {
                return;
            }
            let found = (0..n).map(|l| if self.bits[l].len() >= (hb + 1) * bb || block_parity_chain(ol, &self.bits[l], hb, self.cfg.preset) { find_alignment(ol, &self.bits[l], hb, self.cfg.preset) } else { None }).collect::<Vec<_>>();
            if found.iter().all(|f| *f == Some(0)) {
                self.lock = Lock::Locked;
            } else if self.bits[0].len() >= (hb + 1) * bb {
                self.lock = Lock::Lost;
                let msg = if found.iter().all(Option::is_some) {
                    format!("the RS blocks start at bit offsets {found:?} of the stream after link training, the first CDI field of RS Block[0] is its first bit (DP2 3.5.2.13.1)")
                } else {
                    format!("no RS(198,194) block alignment in the first {} bits of the stream after link training (lanes {found:?})", self.bits[0].len())
                };
                self.add(Rule::RsBlockLayout, msg);
                return;
            } else {
                return;
            }
        }
        if self.lock != Lock::Locked {
            for b in &mut self.bits {
                b.clear();
            }
            return;
        }
        while (0..n).all(|l| self.bits[l].len() >= bb) {
            let blocks: Vec<Vec<Item>> = (0..n).map(|l| parse_block(ol, &self.bits[l].drain(..bb).collect::<Vec<_>>()).unwrap_or_default()).collect();
            self.block(blocks);
        }
    }

    fn add(&mut self, r: Rule, m: String) {
        if !crate::mutation::off(r.id()) {
            self.viol.push((r, m));
        }
    }

    fn block(&mut self, blocks: Vec<Vec<Item>>) {
        let ol = self.cfg.one_lane;
        let n = self.lanes;
        // the link symbols: a super symbol is a CDI bit and four symbols; the raw CDI is the transmitted one XORed with the pattern of Table 3-25
        for k in 0..symbols_per_block(ol) {
            let mut c = [crate::c128::W::default(); 4];
            for (l, w) in c.iter_mut().enumerate().take(n) {
                let (s, pos) = (k / 4, k % 4);
                let it = blocks[l][s * 5 + 1 + pos];
                if let Item::Sym(v) = it {
                    w.v = v;
                }
                if pos == 0
                    && let Item::Cdi(tx) = blocks[l][s * 5]
                {
                    w.cdi = Some(u8::from(tx ^ cdi_xor(s)));
                }
            }
            self.words.push_back(c);
        }
        for (l, b) in blocks.into_iter().enumerate() {
            self.frame[l].extend(b);
        }
        self.blocks += 1;
        self.blocks_in_frame += 1;
        if self.blocks_in_frame == blocks_per_frame(ol) {
            self.blocks_in_frame = 0;
            self.frames += 1;
            let cfg = self.cfg;
            for l in 0..n {
                let items = std::mem::take(&mut self.frame[l]);
                let (v, _) = check_frame(&cfg, &items, &crate::c128::looks_sync);
                for (r, m) in v {
                    self.add(r, format!("lane {l}, frame {}: {m}", self.frames - 1));
                }
            }
        }
    }
}

/// The first `blocks` blocks at offset 0 all carry a valid parity (the quick check before the offsets are scanned).
fn block_parity_chain(one_lane: bool, bits: &[bool], blocks: usize, preset: [u8; 4]) -> bool {
    let bb = block_bits(one_lane);
    (0..blocks).all(|k| bits.get(k * bb..(k + 1) * bb).is_some_and(|b| block_parity_ok(one_lane, b, preset)))
}
