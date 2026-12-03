// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Gen 4 (PAM3) coding of the USB4 Logical Layer: binary to ternary Symbol conversion (USB4 4.3.2.5, Tables 4-59 .. 4-63), control Symbols (App. F),
//! the pseudo-random sequences PRBS11 / PRTS7 / PRTS19 (Table 4-66, App. A.9), the ternary scrambler (4.3.2.7), the pre-coder (4.3.2.8), the Gen 4
//! Training Sequences TS1 .. TS4 (4.2.1.3.5), the RS-FEC block with its transmitter distribution (4.3.2.3, 4.3.2.4) and the De-skew Block (4.4.4, Table 4-70).
//!
//! A trit is 0, 1 or 2. A *Symbol* is 7 trits (11 bits), a *Set* is 4 Symbols = 28 trits = one line unit of the Gen 4 lane interface (README section 1).

use crate::rs::Rs;

pub type Trit = u8;
pub const SET_TRITS: usize = 28;
/// Symbols per RS-FEC block (480 payload + 24 redundancy), Sets per block (96 data / 24 ordered-set slots + 6 redundancy).
pub const BLOCK_SYMS: usize = 504;
pub const BLOCK_SETS: usize = 126;
pub const BLOCK_PAYLOAD_SETS: usize = 120;
pub const BLOCK_RED_SETS: usize = 6;
/// Gen 4 line unit: 28 trits = 1093.75 ps (UI 39.0625 ps); the `lclk` period used by the lane interface (defined here, README section 1).
pub const SET_PS: u64 = 1094;
pub const UI_FS: u64 = 39_062; // 39.0625 ps rounded to fs for reference only

// ---- binary <-> ternary Symbol conversion -----------------------------------------------------------------------------------------------------------

/// Table 4-61: 3 bits to 2 trits.
const B3: [[Trit; 2]; 8] = [[0, 0], [0, 1], [0, 2], [1, 0], [1, 2], [2, 0], [2, 1], [2, 2]];

/// Binary Symbol (11 bits) to 7 trits, trit 6 first. `ctrl` replaces trits 6:4 from 210t to 111t (4.3.2.5 step 4).
pub fn sym_to_trits(v: u16, ctrl: bool) -> [Trit; 7] {
    assert!(v < 2048);
    let a = (v >> 9) & 3;
    let b = ((v >> 6) & 7) as usize;
    let c = ((v >> 3) & 7) as usize;
    let d = (v & 7) as usize;
    let mut t = [0u8; 7];
    if a != 3 {
        t[0] = a as u8; // Table 4-60: 00 -> 0t, 01 -> 1t, 10 -> 2t
        t[1..3].copy_from_slice(&B3[b]);
        t[3..5].copy_from_slice(&B3[c]);
        t[5..7].copy_from_slice(&B3[d]);
    } else {
        // Table 4-63
        let t6 = [0, 1, 2, 0, 1, 2, 0, 2][b];
        t[0] = t6;
        let c_ = B3[c];
        let d_ = B3[d];
        let (p54, p32, p10): ([Trit; 2], [Trit; 2], [Trit; 2]) = match b {
            0..=2 => (c_, d_, [1, 1]),
            3..=5 => (c_, [1, 1], d_),
            _ => ([1, 1], c_, d_),
        };
        t[1..3].copy_from_slice(&p54);
        t[3..5].copy_from_slice(&p32);
        t[5..7].copy_from_slice(&p10);
    }
    if ctrl {
        assert_eq!(&t[0..3], &[2, 1, 0], "only symbols with trits 6:4 = 210t are control symbols");
        t[0] = 1;
        t[1] = 1;
        t[2] = 1;
    }
    t
}

/// Inverse of [`sym_to_trits`]: `(binary, is_control)`, or `None` for a trit pattern that no Symbol converts to (built from the forward table, so the two
/// can never disagree; the receiver replaces 111t in trits 6:4 by 210t, 4.3.2.5).
pub fn trits_to_sym(t: [Trit; 7]) -> Option<(u16, bool)> {
    static INV: std::sync::OnceLock<std::collections::HashMap<[Trit; 7], u16>> = std::sync::OnceLock::new();
    let inv = INV.get_or_init(|| (0..2048u16).map(|v| (sym_to_trits(v, false), v)).collect());
    if t.iter().any(|&x| x > 2) {
        return None;
    }
    let mut u = t;
    let ctrl = t[0..3] == [1, 1, 1];
    if ctrl {
        u[0] = 2;
        u[1] = 1;
        u[2] = 0;
    }
    inv.get(&u).map(|&v| (v, ctrl))
}

// ---- control Symbols (App. F, Table F-1) -------------------------------------------------------------------------------------------------------------

/// A Gen 4 control Symbol by name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ctl {
    /// DESKEW.X, X = 0 ..= 17.
    Deskew(u8),
    Tsnos,
    Ignore,
    Unbond,
    /// CL0s_EXIT with the CL0s Phase field (Table 4-64): 0 AckLFPS, 1 StartP3, 2 StartClkSw, 3 ClkSwAck (coded 00t, 01t, 02t, 10t).
    Cl0sExit(u8),
    /// CL_OFF with the CLx State (1t CL1, 2t CL2) and the Index (0 ..= 8, ternary).
    ClOff(u8, u8),
}

impl Ctl {
    /// The 7 trits as printed in App. F (trit 6 first).
    pub fn trits(self) -> [Trit; 7] {
        match self {
            Ctl::Deskew(x) => [1, 1, 1, 0, x / 9, (x / 3) % 3, x % 3],
            Ctl::Tsnos => [1, 1, 1, 0, 2, 1, 1],
            Ctl::Ignore => [1, 1, 1, 0, 2, 1, 2],
            Ctl::Unbond => [1, 1, 1, 0, 2, 2, 0],
            Ctl::Cl0sExit(p) => {
                let (hi, lo) = match p {
                    0 => (0, 0),
                    1 => (0, 1),
                    2 => (0, 2),
                    _ => (1, 0),
                };
                [1, 1, 1, 2, 0, hi, lo]
            }
            Ctl::ClOff(st, ix) => [1, 1, 1, 2, st, ix / 3, ix % 3],
        }
    }

    /// The binary value of Table F-1 (`trits_to_sym` of the control pattern).
    pub fn binary(self) -> u16 {
        trits_to_sym(self.trits()).expect("control symbol").0
    }

    /// Every control Symbol the Logical Layer defines (App. F Table F-1).
    pub fn all() -> Vec<Ctl> {
        let mut v: Vec<Ctl> = (0..18).map(Ctl::Deskew).collect();
        v.extend([Ctl::Tsnos, Ctl::Ignore, Ctl::Unbond]);
        v.extend((0..4).map(Ctl::Cl0sExit));
        for st in 1..=2 {
            v.extend((0..=6).map(|i| Ctl::ClOff(st, i)));
        }
        v
    }

    pub fn from_trits(t: [Trit; 7]) -> Option<Ctl> {
        Ctl::all().into_iter().find(|c| c.trits() == t)
    }
}

// ---- pseudo-random sequences (Table 4-66, App. A.9) ------------------------------------------------------------------------------------------------

/// Seeds per transmitter (0, 1, 2), the first character of the printed seed is the first value produced.
pub const PRBS11_SEED: [&str; 3] = ["11111111111", "11101110000", "11011110000"];
pub const PRTS7_SEED: [&str; 3] = ["1111111", "0120210", "1210212"];
pub const PRTS19_SEED: [&str; 3] = ["1111111111111111111", "1210120212021012101", "1210121020102120212"];

/// PRBS11, G(x) = 1 + x^9 + x^11 over GF(2): a[n] = a[n-9] XOR a[n-11].
#[derive(Clone, Debug)]
pub struct Prbs11 {
    h: [u8; 11], // h[0] = oldest
}

impl Prbs11 {
    pub fn new(seed: &str) -> Prbs11 {
        let mut h = [0u8; 11];
        for (i, c) in seed.chars().enumerate() {
            h[i] = (c == '1') as u8;
        }
        Prbs11 { h }
    }
    pub fn for_tx(tx: usize) -> Prbs11 {
        Prbs11::new(PRBS11_SEED[tx])
    }
    /// The next output bit: the seed values come out first, then the recurrence.
    #[allow(clippy::should_implement_trait)]
    pub fn next(&mut self) -> u8 {
        let o = self.h[0];
        let n = self.h[2] ^ self.h[0]; // a[n] = a[n-9] ^ a[n-11]; h[0] = a[n-11], h[2] = a[n-9]
        self.h.rotate_left(1);
        self.h[10] = n;
        o
    }
}

/// PRTS7 / PRTS19, G(x) = 1 + x^2 + 2x^N over GF(3): a[n] = a[n-2] + 2 a[n-N] (mod 3), N = 7 or 19.
#[derive(Clone, Debug)]
pub struct Prts {
    pub h: Vec<u8>, // h[0] = oldest = a[n-N]
}

impl Prts {
    pub fn new(seed: &str) -> Prts {
        Prts { h: seed.chars().map(|c| c.to_digit(3).unwrap() as u8).collect() }
    }
    pub fn prts7(tx: usize) -> Prts {
        Prts::new(PRTS7_SEED[tx])
    }
    pub fn prts19(tx: usize) -> Prts {
        Prts::new(PRTS19_SEED[tx])
    }
    #[allow(clippy::should_implement_trait)]
    pub fn next(&mut self) -> Trit {
        let n = self.h.len();
        let o = self.h[0];
        let v = (self.h[n - 2] + 2 * self.h[0]) % 3;
        self.h.rotate_left(1);
        self.h[n - 1] = v;
        o
    }
}

// ---- scrambler and pre-coder ---------------------------------------------------------------------------------------------------------------------------

/// Function F (Table 4-65): the PRTS19 value is kept when the PRBS11 bit is 1 and 2t <-> 0t swapped when it is 0.
pub fn func_f(prts: Trit, prbs: u8) -> Trit {
    if prbs == 1 { prts } else { 2 - prts }
}

/// The Gen 4 scrambler of one transmitter / receiver (4.3.2.7): adds F(PRTS19, PRBS11) modulo 3 to each trit.
#[derive(Clone, Debug)]
pub struct Scr4 {
    prts: Prts,
    prbs: Prbs11,
}

impl Scr4 {
    pub fn new(tx: usize) -> Scr4 {
        Scr4 { prts: Prts::prts19(tx), prbs: Prbs11::for_tx(tx) }
    }
    pub fn mask(&mut self) -> Trit {
        let a = self.prts.next();
        let b = self.prbs.next();
        func_f(a, b)
    }
    pub fn scramble(&mut self, t: Trit) -> Trit {
        (t + self.mask()) % 3
    }
    pub fn descramble(&mut self, t: Trit) -> Trit {
        (t + 3 - self.mask()) % 3
    }
}

/// Pre-coder (4.3.2.8): Out[n] = (In[n] - Out[n-1]) mod 3, the first trit subtracts 0.
#[derive(Clone, Debug, Default)]
pub struct Precode {
    last: Trit,
}

impl Precode {
    pub fn encode(&mut self, t: Trit) -> Trit {
        let o = (t + 3 - self.last) % 3;
        self.last = o;
        o
    }
    /// Pre-coding removal: In[n] = Out[n] + Out[n-1].
    pub fn decode(&mut self, o: Trit) -> Trit {
        let t = (o + self.last) % 3;
        self.last = o;
        t
    }
}

// ---- Sets --------------------------------------------------------------------------------------------------------------------------------------------------------

/// A Set of 28 trits, first trit on the wire first.
pub type SetTrits = [Trit; SET_TRITS];

/// Pack into the lane interface value: trit `i` (0 = first on the wire) occupies bits `2*(27-i)+1 : 2*(27-i)` (trit 27 of the specification numbering = first = bits 55:54).
pub fn pack_set(s: &SetTrits) -> u64 {
    s.iter().enumerate().fold(0u64, |a, (i, &t)| a | ((t as u64) << (2 * (SET_TRITS - 1 - i))))
}

pub fn unpack_set(v: u64) -> Option<SetTrits> {
    let mut s = [0u8; SET_TRITS];
    for i in 0..SET_TRITS {
        let t = ((v >> (2 * (SET_TRITS - 1 - i))) & 3) as u8;
        if t == 3 {
            return None;
        }
        s[i] = t;
    }
    Some(s)
}

/// Four Symbols (binary, is-control) to one Set of 28 trits.
pub fn set_from_syms(syms: &[(u16, bool); 4]) -> SetTrits {
    let mut s = [0u8; SET_TRITS];
    for (k, &(v, c)) in syms.iter().enumerate() {
        s[7 * k..7 * k + 7].copy_from_slice(&sym_to_trits(v, c));
    }
    s
}

pub fn syms_from_set(s: &SetTrits) -> Option<[(u16, bool); 4]> {
    let mut o = [(0u16, false); 4];
    for k in 0..4 {
        let mut t = [0u8; 7];
        t.copy_from_slice(&s[7 * k..7 * k + 7]);
        o[k] = trits_to_sym(t)?;
    }
    Some(o)
}

/// A Set made of one Ordered Set (four identical control Symbols).
pub fn os_set(c: Ctl) -> SetTrits {
    let b = c.binary();
    set_from_syms(&[(b, true); 4])
}

// ---- Training Sequences (4.2.1.3.5) -------------------------------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TsKind {
    Ts1,
    Ts2,
    Ts3,
    Ts4,
}

/// The 28 header trits (PAM2: bit 1 -> 2t, bit 0 -> 0t) of a Gen 4 TS: Cursor 7E0h, Indication, its complement, Counter (TS1 .. TS3: 0Fh;
/// TS4: Indication F0h, Counter and its complement; Tables 4-41 .. 4-44). `value` is the Indication (TS1 .. TS3, 1..=6) or the Counter (TS4, 0..=15).
pub fn ts_header(kind: TsKind, value: u8) -> [Trit; 28] {
    let mut bits: u32 = 0x7E0; // 12 bits
    match kind {
        TsKind::Ts4 => {
            bits = (bits << 8) | 0xF0;
            bits = (bits << 4) | (value as u32 & 0xF);
            bits = (bits << 4) | (!value as u32 & 0xF);
        }
        _ => {
            bits = (bits << 4) | (value as u32 & 0xF);
            bits = (bits << 4) | (!value as u32 & 0xF);
            bits = (bits << 8) | 0x0F;
        }
    }
    let mut t = [0u8; 28];
    for i in 0..28 {
        t[i] = if (bits >> (27 - i)) & 1 == 1 { 2 } else { 0 };
    }
    t
}

/// Parsed header of a received TS: `(kind, indication or counter)`. TS1 .. TS3 share the layout and are told apart by the Indication value
/// (1, 2: TS1; 3, 4: TS2; 5, 6: TS3); a header whose complement or fixed fields are wrong is `None` (a receiver ignores it, 4.2.1.3.5).
pub fn parse_ts_header(t: &[Trit; 28]) -> Option<(TsKind, u8)> {
    if t.contains(&1) {
        return None;
    }
    let mut bits = 0u32;
    for &x in t.iter() {
        bits = (bits << 1) | (x == 2) as u32;
    }
    if (bits >> 16) & 0xFFF != 0x7E0 {
        return None;
    }
    let a = (bits >> 12) & 0xF;
    let b = (bits >> 8) & 0xF;
    // TS4: Indication F0h (bits 15:8), Counter (7:4) and its complement (3:0)
    if (bits >> 8) & 0xFF == 0xF0 && (bits >> 4) & 0xF == (!bits & 0xF) {
        return Some((TsKind::Ts4, ((bits >> 4) & 0xF) as u8));
    }
    // TS1 .. TS3: Indication | complement | Counter = 0Fh
    if bits & 0xFF == 0x0F && a == (!b & 0xF) {
        let kind = match a {
            1 | 2 => TsKind::Ts1,
            3 | 4 => TsKind::Ts2,
            5 | 6 => TsKind::Ts3,
            _ => return None,
        };
        return Some((kind, a as u8));
    }
    None
}

/// Pseudo-random body of a TS: TS1 uses PRBS11 (PAM2: 1 -> 2t, 0 -> 0t), TS2 .. TS4 PRTS7. Both advance by 448 per Training Sequence, the first
/// 28 values being replaced by the header (Figure 4-15).
#[derive(Clone, Debug)]
pub struct TsGen {
    prbs: Prbs11,
    prts: Prts,
}

impl TsGen {
    /// `tx` selects the seed of Table 4-66; seeds are loaded on entry to TS1 (PRBS11) / TS2 (PRTS7).
    pub fn new(tx: usize) -> TsGen {
        TsGen { prbs: Prbs11::for_tx(tx), prts: Prts::prts7(tx) }
    }
    pub fn load_prts(&mut self, tx: usize) {
        self.prts = Prts::prts7(tx);
    }
    pub fn load_prbs(&mut self, tx: usize) {
        self.prbs = Prbs11::for_tx(tx);
    }
    /// One TS as 448 trits (first on the wire first).
    pub fn ts(&mut self, kind: TsKind, value: u8) -> Vec<Trit> {
        let hdr = ts_header(kind, value);
        let mut v = Vec::with_capacity(448);
        for i in 0..448 {
            let x = if kind == TsKind::Ts1 { 2 * self.prbs.next() } else { self.prts.next() };
            v.push(if i < 28 { hdr[i] } else { x });
        }
        v
    }
}

pub fn sets_of(trits: &[Trit]) -> Vec<SetTrits> {
    trits.chunks(SET_TRITS).map(|c| c.try_into().unwrap()).collect()
}

/// TS2.clksw (4.2.1.3.5.3): the repeating 28-trit sequence a re-timer sends while switching clocks.
pub const TS2_CLKSW: SetTrits = [1, 2, 0, 2, 2, 1, 0, 2, 2, 0, 1, 2, 0, 0, 2, 1, 0, 2, 0, 0, 1, 2, 0, 0, 2, 1, 0, 2];

// ---- RS-FEC block (4.3.2.3, 4.3.2.4) and the De-skew Block (4.4.4) ----------------------------------------------------------------------------

/// One RS-FEC block as it leaves the encoder: 120 payload Sets then 6 redundancy Sets (each Set four Symbols, `bool` = control).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FecBlock {
    pub sets: Vec<[(u16, bool); 4]>,
}

/// Build the block from 480 payload Symbols (binary, control flag); the redundancy comes from RS(504,480).
pub fn fec_block(payload: &[(u16, bool)]) -> FecBlock {
    assert_eq!(payload.len(), 480);
    let rs = Rs::gen4();
    let msg: Vec<u32> = payload.iter().map(|&(v, _)| v as u32).collect();
    let par = rs.parity(&msg);
    let mut syms: Vec<(u16, bool)> = payload.to_vec();
    syms.extend(par.iter().map(|&p| (p as u16, false)));
    FecBlock { sets: syms.chunks(4).map(|c| [c[0], c[1], c[2], c[3]]).collect() }
}

impl FecBlock {
    /// The Sets each of `n` active transmitters sends (4.3.2.4): Set `j` goes to transmitter `j mod n`; ordered-set Sets are distributed the same way.
    pub fn distribute(&self, n: usize) -> Vec<Vec<[(u16, bool); 4]>> {
        let mut o = vec![Vec::new(); n];
        for (j, s) in self.sets.iter().enumerate() {
            o[j % n].push(*s);
        }
        o
    }
}

/// The De-skew Block payload (Table 4-70) for `n` transmitters: payload Set `j` is DESKEW.(j / n) for the first 18 n Sets, DESKEW.17 afterwards.
pub fn deskew_payload(n: usize) -> Vec<(u16, bool)> {
    let mut v = Vec::with_capacity(480);
    for j in 0..BLOCK_PAYLOAD_SETS {
        let x = if j < 18 * n { (j / n) as u8 } else { 17 };
        v.extend([(Ctl::Deskew(x).binary(), true); 4]);
    }
    v
}

pub fn deskew_block(n: usize) -> FecBlock {
    fec_block(&deskew_payload(n))
}

/// A block that carries `count` copies of the Ordered Set `c` at its start (count <= 24 for the block-start Ordered Sets of 4.3.2.6), the rest filled with
/// the IGNORE-free filler `fill` Symbols (data zeros): the receiver ignores the rest of the block.
pub fn os_block(c: Ctl, count: usize, fill: (u16, bool)) -> FecBlock {
    assert!(count <= BLOCK_PAYLOAD_SETS);
    let mut v = Vec::with_capacity(480);
    for j in 0..BLOCK_PAYLOAD_SETS {
        if j < count {
            v.extend([(c.binary(), true); 4]);
        } else {
            v.extend([fill; 4]);
        }
    }
    fec_block(&v)
}

/// Follows a pseudo-random pattern a receiver joined in the middle: finds the position of the first received body in the sequence of one transmitter
/// (the sequence of Table 4-66 repeats with its period) and then checks every following Training Sequence against it (448 values per Sequence).
#[derive(Clone, Debug)]
pub struct PnTrack {
    seq: Vec<u8>,
    pos: Option<usize>,
}

impl PnTrack {
    /// `prbs`: the PRBS11 of TS1 (values 0t / 2t), else the PRTS7 of TS2 .. TS4.
    pub fn new(prbs: bool, tx: usize) -> PnTrack {
        let mut seq = Vec::new();
        if prbs {
            let mut g = Prbs11::for_tx(tx);
            for _ in 0..2047 {
                seq.push(2 * g.next());
            }
        } else {
            let mut g = Prts::prts7(tx);
            let seed = g.clone();
            for i in 0..(3usize.pow(7)) {
                seq.push(g.next());
                if i > 0 && g.h == seed.h {
                    break;
                }
            }
        }
        PnTrack { seq, pos: None }
    }

    pub fn period(&self) -> usize {
        self.seq.len()
    }

    pub fn reset(&mut self) {
        self.pos = None;
    }

    /// Check a received Training Sequence body (trits 419:0, after the 28 header trits at positions 0..28 of the 448).
    pub fn check(&mut self, body: &[Trit]) -> bool {
        let n = self.seq.len();
        let at = |p: usize| (0..body.len()).all(|i| self.seq[(p + 28 + i) % n] == body[i]);
        match self.pos {
            Some(p) => {
                let q = (p + 448) % n;
                if at(q) {
                    self.pos = Some(q);
                    true
                } else {
                    self.pos = None;
                    false
                }
            }
            None => {
                for p in 0..n {
                    if at(p) {
                        self.pos = Some(p);
                        return true;
                    }
                }
                false
            }
        }
    }
}
