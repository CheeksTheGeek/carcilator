// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Lanes: scrambler / pattern LFSR (UCIe 4.4.1), Per Lane ID pattern (4.5.3.3.5), lane reversal and repair (4.2, 4.3), Standard Package width degrade (4.5.3.3.6, Table 4-9).

use crate::pins::Geometry;

/// LFSR seeds of the lanes, modulo 8 of the logical lane number (Table 4-4).
pub const SEEDS: [u32; 8] = [0x1DBFBC, 0x0607BB, 0x1EC760, 0x18C0DB, 0x010F12, 0x19CFC9, 0x0277CE, 0x1BB807];
/// Seeds of the redundant lanes RD0..RD3 (Table 4-4: RD0, RD2 as lane 3, RD1, RD3 as lane 4).
pub const SEEDS_RD: [u32; 4] = [0x18C0DB, 0x010F12, 0x18C0DB, 0x010F12];

/// Seed of a Lane ID (0..63 data, 64..67 redundant, Tables 4-2 / 4-3).
pub fn seed_of_id(id: usize) -> u32 {
    if id < 64 { SEEDS[id % 8] } else { SEEDS_RD[(id - 64) % 4] }
}

/// The 23-bit LFSR `G(X) = X^23 + X^21 + X^16 + X^8 + X^5 + X^2 + 1` (Figure 4-30): Galois form, the output is D22, `D0 = D22`, and D22 feeds the inputs of D2, D5, D8, D16, D21.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lfsr(pub u32);

impl Lfsr {
    pub fn seeded(id: usize) -> Lfsr {
        Lfsr(seed_of_id(id))
    }

    /// The bit the LFSR outputs now (D22).
    pub fn out(&self) -> bool {
        (self.0 >> 22) & 1 != 0
    }

    /// Advance by one UI.
    pub fn step(&mut self) {
        let fb = (self.0 >> 22) & 1;
        let mut n = (self.0 << 1) & 0x7f_ffff;
        if fb != 0 {
            n ^= 1 | 1 << 2 | 1 << 5 | 1 << 8 | 1 << 16 | 1 << 21;
            // D(k) = D(k-1) ^ fb for the tapped k: the shift above moved D(k-1) into D(k); the XOR with the tap bit flips it, and bit 0 is D22 itself
        }
        self.0 = n;
    }

    /// Scramble (or descramble) one bit and advance.
    pub fn scramble(&mut self, b: bool) -> bool {
        let o = b ^ self.out();
        self.step();
        o
    }
}

/// The 16-UI Per Lane ID pattern of a Lane ID (Table 4-7: `0101`, the Lane ID LSB first, `0101`).
pub fn id_pattern(id: u8) -> u16 {
    let mut p: u16 = 0;
    // bits 0..3 = 0,1,0,1
    p |= 0b1010;
    p |= u16::from(id) << 4;
    p |= 0b1010 << 12;
    p
}

/// Lane ID of a logical lane number (Tables 4-2, 4-3: the number itself, redundant lanes 64..67).
pub fn lane_id(logical: usize) -> u8 {
    logical as u8
}

/// Lane mapping of the Transmitter of one module (4.2, 4.3): reversal, the failed physical lanes whose traffic is shifted onto the redundant lanes (Advanced Package), and the
/// functional logical lanes after a width degrade (Standard Package).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LaneMap {
    pub g: Geometry,
    /// Reversal applied by this Transmitter (4.2: the logical lane order of data lanes is reversed).
    pub reversed: bool,
    /// Failed physical Transmitter lanes that are repaired (at most two per group of 32).
    pub bad: Vec<usize>,
    /// Logical lanes that carry data, in byte order (all `n` lanes unless degraded).
    pub functional: Vec<usize>,
}

impl LaneMap {
    pub fn new(g: Geometry) -> LaneMap {
        LaneMap { g, reversed: false, bad: Vec::new(), functional: (0..g.n).collect() }
    }

    /// Logical lane the unrepaired physical data lane `p` carries.
    fn base(&self, p: usize) -> usize {
        if self.reversed { self.g.n - 1 - p } else { p }
    }

    /// Physical Transmitter lane -> logical lane (Advanced Package pseudo code of 4.3.3.1 .. 4.3.3.4: `TD_P[p-1] = TD_L[..]` shifts, redundant lanes `TRD_P`); `None`: the lane is
    /// not driven (a repaired-away lane, or an unused redundant lane). Redundant lanes that carry no repair report `None`.
    pub fn tx_logical(&self) -> Vec<Option<usize>> {
        let n = self.g.n;
        let mut tx: Vec<Option<usize>> = (0..self.g.lanes()).map(|p| if p < n { Some(self.base(p)) } else { None }).collect();
        if !self.g.adv() {
            return tx;
        }
        for gi in 0..n / 32 {
            let (lo, hi) = (gi * 32, gi * 32 + 31);
            let (rd0, rd1) = (n + 2 * gi, n + 2 * gi + 1);
            let mut b: Vec<usize> = self.bad.iter().copied().filter(|x| (lo..=hi).contains(x)).collect();
            b.sort_unstable();
            if let Some(&x) = b.first() {
                for p in lo..x {
                    tx[p] = Some(self.base(p + 1));
                }
                tx[rd0] = Some(self.base(lo));
                tx[x] = None;
            }
            if let Some(&y) = b.get(1) {
                tx[y] = None;
                for p in y + 1..=hi {
                    tx[p] = Some(self.base(p - 1));
                }
                tx[rd1] = Some(self.base(hi));
            }
        }
        tx
    }

    /// The Lane ID a lane carries in the Per Lane ID pattern: its logical lane, or 64 + index for an unused redundant lane (Table 4-2).
    pub fn test_id(&self, p: usize) -> Option<usize> {
        match self.tx_logical()[p] {
            Some(l) => Some(l),
            None if p >= self.g.n && !self.bad_covers(p) => Some(64 + (p - self.g.n)),
            None => None,
        }
    }

    fn bad_covers(&self, p: usize) -> bool {
        let gi = (p - self.g.n) / 2;
        self.bad.iter().any(|&x| x / 32 == gi)
    }

    /// Physical Receiver lane that receives physical Transmitter lane `p` over a Link whose board wiring is reversed (TD_P[p] -> RD_P[n-1-p]; the redundant lanes are reversed too).
    pub fn rx_lane(&self, p: usize, board_reversed: bool) -> usize {
        if !board_reversed {
            p
        } else if p < self.g.n {
            self.g.n - 1 - p
        } else {
            self.g.n + (self.g.r - 1 - (p - self.g.n))
        }
    }
}

/// Standard Package logical lane map codes (Table 4-9).
pub const LM_NONE: u8 = 0b000;
pub const LM_LO8: u8 = 0b001;
pub const LM_HI8: u8 = 0b010;
pub const LM_ALL16: u8 = 0b011;
pub const LM_LO4: u8 = 0b100;
pub const LM_HI4: u8 = 0b101;

/// The lane map code for a set of failed lanes of a Standard Package module of `n` lanes (4.5.3.4.13: degrade to the half that has no error; `None` code: not possible).
pub fn std_map_code(n: usize, failed: &[usize]) -> u8 {
    if failed.is_empty() {
        return LM_ALL16;
    }
    let half = n / 2;
    let in_lo = failed.iter().all(|&p| p < half);
    let in_hi = failed.iter().all(|&p| p >= half);
    match (n, in_lo, in_hi) {
        (16, true, _) => LM_HI8,
        (16, _, true) => LM_LO8,
        (8, true, _) => LM_HI4,
        (8, _, true) => LM_LO4,
        _ => LM_NONE,
    }
}

/// Logical lanes `[first, first+count)` of a lane map code of an `n` lane module.
pub fn std_map_lanes(code: u8) -> Option<(usize, usize)> {
    match code {
        LM_LO8 => Some((0, 8)),
        LM_HI8 => Some((8, 8)),
        LM_ALL16 => Some((0, 16)),
        LM_LO4 => Some((0, 4)),
        LM_HI4 => Some((4, 4)),
        _ => None,
    }
}
