// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The PHY-facing side of the data link layer (DL 2.0 section 2.8 lane multiplexing, 2.9 lane reversal, section 10 encoding and scrambling; the 25G / 32G PHY signaling
//! specifications for lane skew). The unit is one table "cycle": 16 bits per lane = 640 ps on a x8 link at 25.78125 Gbps (defined here: 66 UI = 2560 ps = one 64/66
//! block, a cycle is a quarter of it). A full flit is 4 cycles on x8 (Table 2-12), 8 cycles on four lanes (Tables 2-13, 2-14), a short idle flit 1 cycle (x8); every
//! fourth cycle of a lane starts a new 64/66 block with a 2-bit sync header. Bytes of a lane are sent in the order 0, 1, ..; the right most bit of a byte first (the
//! Engineering note under Table 2-2): a lane block is a little-endian `u64` whose bit 0 goes on the wire first. Cycle 0 of the tables is the first in time (defined
//! here: the tables number the cycles without saying which goes first).
//!
//! Scrambler (10.3): PRBS23 with the polynomial x^23 + x^21 + x^16 + x^8 + x^5 + x^2 + 1, running continuously over the payload of every 64/66 block after PHY training
//! (sync headers are not scrambled, the transmit scrambler is not reset when the link retrains). The seed of a lane is "defined here": the specification only says that
//! each lane may initialise differently; the receiver locks its descrambler on a TS1 block (known plaintext) and needs no seed.
//!
//! Patterns A / B / sync and zeros are PHY signalling, not 64/66 data: they are carried as one tagged event per block time (4 cycles) and are never scrambled.
//! Quarter-width modes (Table 2-15, truncated across a page in the extract) are not modelled.

use crate::flit::{FLIT, Flit};
use crate::train::Beat;
use periph::Ps;

pub const LANES: usize = 8;
pub const CYCLE_PS: Ps = 640;
pub const BLOCK_CYCLES: usize = 4;
/// 1 UI = 2560 / 66 ps (25.78125 Gbps): a skew of `n` UI is `n * 2560 / 66` ps, compared as `ps * 66 <= n * 2560`.
pub const UI_NUM: u64 = 2560;
pub const UI_DEN: u64 = 66;

/// Which lanes carry data (Tables 2-8, 2-12 .. 2-14): all eight, or half of them for a degraded / power managed / x4 OL link.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    X8,
    /// lanes 0, 2, 5, 7 (Table 2-13; also x4 OL full width)
    Outside,
    /// lanes 1, 3, 4, 6 (Table 2-14)
    Inside,
}

const OUTSIDE: [usize; 4] = [0, 2, 5, 7];
const INSIDE: [usize; 4] = [1, 3, 4, 6];

impl Mode {
    pub fn lanes(self) -> &'static [usize] {
        match self {
            Mode::X8 => &[0, 1, 2, 3, 4, 5, 6, 7],
            Mode::Outside => &OUTSIDE,
            Mode::Inside => &INSIDE,
        }
    }
    pub fn mask(self) -> u8 {
        self.lanes().iter().fold(0, |m, &l| m | 1 << l)
    }
    /// Cycles of a flit of `len` bytes.
    pub fn cycles(self, len: usize) -> usize {
        len / (2 * self.lanes().len())
    }
    /// The 16-bit word lane `lane` (table lane number, before reversal) sends in cycle `c` of the flit bytes `f`, or `None` when the lane is not used.
    pub fn word(self, lane: usize, c: usize, f: &[u8]) -> Option<u16> {
        let off = match self {
            Mode::X8 => 16 * c + 2 * lane,
            _ => {
                let j = self.lanes().iter().position(|&l| l == lane)?;
                16 * (c / 2) + 4 * j + 2 * (c % 2)
            }
        };
        Some(f[off] as u16 | (f[off + 1] as u16) << 8)
    }
}

/// Lane reversal (2.9, Table 2-21): lane `l` of the table is physical lane `7 - l`.
pub fn reversed(l: usize) -> usize {
    7 - l
}

// ---------------------------------------------------------------------------------------------------- scrambler

/// The shift register of Figure 10-1 (23 bits, shifted right, bit 0 is OUT, OUT feeds stage 22 and is XORed into the stages 20, 15, 7, 4, 1: the XOR boxes of the figure sit between 21|20, 16|15, 8|7, 5|4, 2|1).
#[derive(Clone, Copy, Debug)]
pub struct Galois(pub u32);

const GALOIS_MASK: u32 = 1 << 22 | 1 << 20 | 1 << 15 | 1 << 7 | 1 << 4 | 1 << 1;

impl Galois {
    pub fn next_bit(&mut self) -> u32 {
        let out = self.0 & 1;
        self.0 >>= 1;
        if out == 1 {
            self.0 ^= GALOIS_MASK;
        }
        out
    }
}

/// The PRBS23 keystream of Figure 10-1 as a recurrence: k[n+23] = k[n+21] ^ k[n+18] ^ k[n+15] ^ k[n+7] ^ k[n+2] ^ k[n] (the circuit with the stage numbers as the exponents of the printed polynomial generates the sequence of its reciprocal in time order: tests/phy_codec.rs). The window holds the next 23 keystream bits
/// (bit 0 is the next one), so a keystream is fully determined by any 23 consecutive bits: this is what the receiver captures from a TS1 block (10.3 "captures the
/// state of the PRBS23").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ks(pub u32);

impl Ks {
    pub const MASK: u32 = 0x7F_FFFF;

    pub fn bit(&mut self) -> u64 {
        let w = self.0;
        let out = w & 1;
        let new = (w >> 21 ^ w >> 18 ^ w >> 15 ^ w >> 7 ^ w >> 2 ^ w) & 1;
        self.0 = w >> 1 | new << 22;
        out as u64
    }

    /// The next `n` (<= 64) keystream bits, the first one in bit 0.
    pub fn bits(&mut self, n: u32) -> u64 {
        let mut v = 0;
        for i in 0..n {
            v |= self.bit() << i;
        }
        v
    }

    /// The keystream a Galois register started in state `s` produces equals the window made of its first 23 output bits.
    pub fn from_galois(s: u32) -> Ks {
        let mut g = Galois(s);
        let mut w = 0;
        for i in 0..23 {
            w |= g.next_bit() << i;
        }
        Ks(w)
    }

    /// Lock on a block whose plaintext is known: `ks64` is the keystream of the whole block (payload ^ plaintext). The 23 first bits give the window; the other 41 must
    /// follow the recurrence or the capture is rejected. Returns the generator positioned after the block.
    pub fn lock(ks64: u64) -> Option<Ks> {
        let mut k = Ks((ks64 as u32) & Ks::MASK);
        if k.bits(64) != ks64 || ks64 as u32 & Ks::MASK == 0 {
            return None;
        }
        Some(k)
    }

    /// Lock on a scrambled training block of unknown kind (the first block after the sync pattern may be a TS1 or a deskew marker): bytes 0 .. 4 of every training set are
    /// known (Table 2-2: x'4B' then four times x'4A' / x'45' / x'41' / x'1E'), which is 40 bits for a 23 bit window. Returns the generator after the block and the
    /// descrambled block.
    pub fn lock_block(payload: u64) -> Option<(Ks, u64)> {
        for fill in [0x4Au64, 0x45, 0x41, 0x1E] {
            let known = 0x4B | fill << 8 | fill << 16 | fill << 24 | fill << 32;
            let ks40 = (payload ^ known) & 0xFF_FFFF_FFFF;
            let mut k = Ks((ks40 as u32) & Ks::MASK);
            if ks40 as u32 & Ks::MASK == 0 {
                continue;
            }
            let ks = k.bits(64);
            if ks & 0xFF_FFFF_FFFF == ks40 {
                return Some((k, payload ^ ks));
            }
        }
        None
    }
}

/// The seed of a lane (defined here): the first 23 keystream bits, non-zero and different on every lane.
pub fn lane_seed(lane: usize) -> u32 {
    (0x2D_5A5A + 0x1_1111 * lane as u32) & Ks::MASK
}

// ---------------------------------------------------------------------------------------------------- cycles

/// What the pins carry in one cycle (one direction): `raw` 0 zeros, 1 pattern A, 2 pattern B, 3 sync, 4 64/66 lane data. Lane arrays are in physical lane order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cycle {
    pub t: Ps,
    pub raw: u8,
    /// repeats of x'FF00' of pattern B
    pub bn: u8,
    pub w: [u16; LANES],
    /// the cycle starts a 64/66 block: `hdr` is valid
    pub first: bool,
    /// sync headers, left bit sent first: 1 = '01', 2 = '10', 0 = '00', 3 = '11'
    pub hdr: [u8; LANES],
    /// lane arrival offset in ps relative to the nominal cycle time (a lane skew)
    pub skew: [Ps; LANES],
    /// lanes that carry the data (physical)
    pub act: u8,
    /// framing sideband: this cycle starts a flit of that many bytes (0: no flit starts here). Flit framing is the data link layer's job (the replay prefix of 4.7.1
    /// exists because a receiver cannot always tell short from full flits); the model passes the length next to the lanes instead of re-deriving it.
    pub start: u8,
}

impl Cycle {
    pub fn raw(t: Ps, raw: u8, bn: u8) -> Cycle {
        let w = match raw {
            1 | 2 => 0xFF00,
            3 => 0x00FF,
            _ => 0,
        };
        Cycle { t, raw, bn, w: [w; LANES], first: false, hdr: [0; LANES], skew: [0; LANES], act: 0xFF, start: 0 }
    }
}

pub const HDR_DATA: u8 = 1;
pub const HDR_CTL: u8 = 2;

#[derive(Clone, Debug)]
pub struct PhyCfg {
    pub mode: Mode,
    pub reverse: bool,
    /// error detection per lane (10.2): enabled by configuration (defined here, off by default)
    pub parity: bool,
    pub skew: [Ps; LANES],
}

impl Default for PhyCfg {
    fn default() -> Self {
        PhyCfg { mode: Mode::X8, reverse: false, parity: false, skew: [0; LANES] }
    }
}

/// Deliberate encoder defects (each broken rule of `phychk`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PhyFault {
    None,
    /// a data block of one lane gets the control header '10' (OC-DL-35)
    BadHeader,
    /// the parity header of one lane is wrong while its data are fine (OC-DL-36)
    BadParity,
    /// one lane of one block uses a different keystream (OC-DL-37)
    BadScramble,
    /// the scrambler of every lane is restarted at the first training set after the run state (OC-DL-37)
    ScramblerReset,
    /// two lanes swapped for one flit (OC-DL-38)
    BadMux,
    /// one lane is delayed by `skew_ps` (OC-DL-39)
    Skew,
}

pub struct PhyTx {
    pub cfg: PhyCfg,
    ks: [Ks; LANES],
    phase: usize,
    /// parity of the lane's previous block plaintext (after training: even), and the alternation of the odd headers
    prev_odd: [bool; LANES],
    flip: [bool; LANES],
    cur_par: [u32; LANES],
    pub fault: PhyFault,
    pub after: Ps,
    pub fired: bool,
    pub skew_ps: Ps,
    pub fault_lane: usize,
    seen_run: bool,
}

impl PhyTx {
    pub fn new(cfg: PhyCfg) -> PhyTx {
        PhyTx {
            cfg,
            ks: core::array::from_fn(|l| Ks::from_galois(lane_seed(l))),
            phase: 0,
            prev_odd: [false; LANES],
            flip: [false; LANES],
            cur_par: [0; LANES],
            fault: PhyFault::None,
            after: 0,
            fired: false,
            skew_ps: 0,
            fault_lane: 2,
            seen_run: false,
        }
    }

    fn phys(&self, l: usize) -> usize {
        if self.cfg.reverse { reversed(l) } else { l }
    }

    fn armed(&mut self, f: PhyFault, t: Ps) -> bool {
        if self.fault == f && t >= self.after && !self.fired {
            self.fired = true;
            return true;
        }
        false
    }

    /// Encode one beat that starts at `t` into its cycles.
    pub fn beat(&mut self, t: Ps, b: &Beat) -> Vec<Cycle> {
        match b {
            Beat::Zeros | Beat::A | Beat::B(_) | Beat::Sync => {
                self.phase = 0;
                let (raw, bn) = match b {
                    Beat::A => (1, 0),
                    Beat::B(n) => (2, *n),
                    Beat::Sync => (3, 0),
                    _ => (0, 0),
                };
                (0..BLOCK_CYCLES)
                    .map(|c| {
                        let mut cy = Cycle::raw(t + c as Ps * CYCLE_PS, raw, bn);
                        cy.start = if c == 0 { FLIT as u8 } else { 0 };
                        cy
                    })
                    .collect()
            }
            Beat::Block(p) => {
                if self.fault == PhyFault::ScramblerReset && self.seen_run && t >= self.after && !self.fired {
                    self.fired = true;
                    self.ks = core::array::from_fn(|l| Ks::from_galois(lane_seed(l)));
                }
                let words: Vec<[Option<u16>; LANES]> = (0..BLOCK_CYCLES)
                    .map(|c| {
                        let mut a = [None; LANES];
                        for &l in self.cfg.mode.lanes() {
                            a[l] = Some((*p >> (16 * c)) as u16);
                        }
                        a
                    })
                    .collect();
                self.emit(t, &words, true)
            }
            Beat::Flit(f) => {
                self.seen_run = true;
                let m = self.cfg.mode;
                let n = m.cycles(f.len as usize);
                let mut words: Vec<[Option<u16>; LANES]> = (0..n).map(|c| core::array::from_fn(|l| m.word(l, c, &f.b[..f.len as usize]))).collect();
                if f.len as usize == FLIT && self.armed(PhyFault::BadMux, t) {
                    for w in words.iter_mut() {
                        w.swap(1, 2);
                    }
                }
                let mut v = self.emit(t, &words, false);
                v[0].start = f.len;
                v
            }
        }
    }

    fn emit(&mut self, t: Ps, words: &[[Option<u16>; LANES]], control: bool) -> Vec<Cycle> {
        let mut out = vec![];
        let reverse = self.cfg.reverse;
        let bad_scr = !control && self.fault == PhyFault::BadScramble && t >= self.after && !self.fired;
        let mut bad_hdr = !control && self.fault == PhyFault::BadHeader && t >= self.after && !self.fired;
        let mut bad_par = !control && self.cfg.parity && self.fault == PhyFault::BadParity && t >= self.after && !self.fired;
        let skewed = self.fault == PhyFault::Skew && t >= self.after && !self.fired;
        let mut did = false;
        for (c, row) in words.iter().enumerate() {
            let mut cy = Cycle::raw(t + c as Ps * CYCLE_PS, 4, 0);
            cy.act = 0;
            for l in 0..LANES {
                let Some(w) = row[l] else { continue };
                let p = self.phys(l);
                cy.act |= 1 << p;
                let mut k = self.ks[l].bits(16) as u16;
                if bad_scr && l == self.fault_lane {
                    k ^= 0x00F0;
                    did = true;
                }
                cy.w[p] = w ^ k;
                cy.skew[p] = self.cfg.skew[p];
                if skewed && p == self.fault_lane {
                    cy.skew[p] += self.skew_ps;
                    did = true;
                }
                self.cur_par[l] ^= w.count_ones() & 1;
            }
            if self.phase == 0 {
                cy.first = true;
                for l in 0..LANES {
                    if row[l].is_none() {
                        continue;
                    }
                    let p = self.phys(l);
                    cy.hdr[p] = if control {
                        HDR_CTL
                    } else if self.cfg.parity && self.prev_odd[l] {
                        let h = if self.flip[l] { 3 } else { 0 };
                        self.flip[l] = !self.flip[l];
                        h
                    } else {
                        HDR_DATA
                    };
                    if bad_hdr && l == self.fault_lane {
                        cy.hdr[p] = HDR_CTL;
                        bad_hdr = false;
                        did = true;
                    }
                    if bad_par && l == self.fault_lane {
                        cy.hdr[p] = if cy.hdr[p] == HDR_DATA { 0 } else { HDR_DATA };
                        bad_par = false;
                        did = true;
                    }
                }
            }
            self.phase += 1;
            if self.phase == BLOCK_CYCLES {
                self.phase = 0;
                for l in 0..LANES {
                    // header of the next block: parity of this block's plaintext; after a control block (training) it is always '01' (10.2)
                    self.prev_odd[l] = !control && self.cur_par[l] == 1;
                    if control {
                        self.flip[l] = false;
                    }
                    self.cur_par[l] = 0;
                }
            }
            out.push(cy);
        }
        if did {
            self.fired = true;
        }
        let _ = reverse;
        out
    }
}

// ---------------------------------------------------------------------------------------------------- receiver

/// The receive side: descrambles, demultiplexes and assembles beats. Skew between lanes is absorbed up to `RX_SKEW_UI` (the receiver deskews on the deskew markers;
/// in the pin level model all lanes of a cycle arrive together and the skew is an annotation: beyond the limit the block is counted in `deskew_err` and delivered
/// corrupted).
pub struct PhyRx {
    pub cfg: PhyCfg,
    ks: [Option<Ks>; LANES],
    phase: usize,
    ctl: bool,
    blk: [u64; LANES],
    rawc: usize,
    acc: Vec<[u16; LANES]>,
    acc_t: Ps,
    acc_len: usize,
    skewed: bool,
    pub bad_hdr: u64,
    pub deskew_err: u64,
}

/// Receiver deskew capability: TCH_SKEW_Host_RX, 132 UI (25G PHY signaling specification Table 4-1; the 32G one says the same).
pub const RX_SKEW_UI: u64 = 132;

/// True when `skew_ps` is within `ui` unit intervals (compared exactly: skew * 66 <= ui * 2560).
pub fn within_ui(skew_ps: Ps, ui: u64) -> bool {
    skew_ps * UI_DEN <= ui * UI_NUM
}

impl PhyRx {
    pub fn new(cfg: PhyCfg) -> PhyRx {
        PhyRx { cfg, ks: [None; LANES], phase: 0, ctl: false, blk: [0; LANES], rawc: 0, acc: vec![], acc_t: 0, acc_len: FLIT, skewed: false, bad_hdr: 0, deskew_err: 0 }
    }

    fn phys(&self, l: usize) -> usize {
        if self.cfg.reverse { reversed(l) } else { l }
    }

    /// Feed one cycle; returns a beat when one completed (with its start time).
    pub fn cycle(&mut self, cy: &Cycle) -> Option<(Ps, Beat)> {
        if cy.raw != 4 {
            self.ks = [None; LANES];
            self.phase = 0;
            self.acc.clear();
            if cy.start != 0 {
                self.rawc = 0;
            }
            self.rawc += 1;
            if self.rawc == BLOCK_CYCLES {
                let b = match cy.raw {
                    1 => Beat::A,
                    2 => Beat::B(cy.bn),
                    3 => Beat::Sync,
                    _ => Beat::Zeros,
                };
                self.rawc = 0;
                return Some((cy.t - (BLOCK_CYCLES as Ps - 1) * CYCLE_PS, b));
            }
            return None;
        }
        self.rawc = 0;
        let lanes = self.cfg.mode.lanes();
        if cy.first {
            self.phase = 0;
            self.ctl = lanes.iter().any(|&l| cy.hdr[self.phys(l)] == HDR_CTL);
            let sk: Vec<Ps> = lanes.iter().map(|&l| cy.skew[self.phys(l)]).collect();
            let (mx, mn) = (*sk.iter().max().unwrap(), *sk.iter().min().unwrap());
            self.skewed = !within_ui(mx - mn, RX_SKEW_UI);
            if self.skewed {
                self.deskew_err += 1;
            }
            if !self.ctl && !self.cfg.parity && lanes.iter().any(|&l| cy.hdr[self.phys(l)] != HDR_DATA) {
                self.bad_hdr += 1;
            }
        }
        let ph = self.phase;
        self.phase = (ph + 1) % BLOCK_CYCLES;
        for &l in lanes {
            let mut w = cy.w[self.phys(l)];
            if let Some(k) = self.ks[l].as_mut() {
                w ^= k.bits(16) as u16;
            }
            if self.skewed {
                w = !w;
            }
            self.blk[l] &= !(0xFFFFu64 << (16 * ph));
            self.blk[l] |= (w as u64) << (16 * ph);
        }
        if self.ctl {
            if ph != BLOCK_CYCLES - 1 {
                return None;
            }
            // control block complete: a lane that is not locked locks on the TS1 plaintext
            for &l in lanes {
                if self.ks[l].is_none()
                    && let Some((k, plain)) = Ks::lock_block(self.blk[l])
                {
                    self.ks[l] = Some(k);
                    self.blk[l] = plain;
                }
            }
            return Some((cy.t - 3 * CYCLE_PS, Beat::Block(self.blk[lanes[0]])));
        }
        if cy.start != 0 {
            self.acc.clear();
            self.acc_len = cy.start as usize;
        }
        if self.acc.is_empty() {
            self.acc_t = cy.t;
        }
        let mut r = [0u16; LANES];
        for &l in lanes {
            r[l] = (self.blk[l] >> (16 * ph)) as u16;
        }
        self.acc.push(r);
        let len = self.acc_len;
        let m = self.cfg.mode;
        if self.acc.len() < m.cycles(len) {
            return None;
        }
        let mut f = Flit::zero(len);
        for (c, row) in self.acc.iter().enumerate() {
            for (j, &l) in lanes.iter().enumerate() {
                let off = match m {
                    Mode::X8 => 16 * c + 2 * l,
                    _ => 16 * (c / 2) + 4 * j + 2 * (c % 2),
                };
                f.b[off] = row[l] as u8;
                f.b[off + 1] = (row[l] >> 8) as u8;
            }
        }
        self.acc.clear();
        Some((self.acc_t, Beat::Flit(f)))
    }
}

/// The flit bytes of a beat per table lane and cycle (logical lane order): what the lane layer should carry, used by the checker.
pub fn expected(mode: Mode, b: &Beat) -> Vec<[Option<u16>; LANES]> {
    match b {
        Beat::Block(p) => (0..BLOCK_CYCLES)
            .map(|c| {
                let mut a = [None; LANES];
                for &l in mode.lanes() {
                    a[l] = Some((*p >> (16 * c)) as u16);
                }
                a
            })
            .collect(),
        Beat::Flit(f) => (0..mode.cycles(f.len as usize)).map(|c| core::array::from_fn(|l| mode.word(l, c, &f.b[..f.len as usize]))).collect(),
        _ => vec![],
    }
}
