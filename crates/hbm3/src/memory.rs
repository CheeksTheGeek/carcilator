// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The cell array (sparse, four-state) and the on-die ECC classification (JESD238B.01 §6.9; docs/design/hbm3.md HD6).
//!
//! A column access is one 272-bit word: 256 data bits (32 DQ x 8 UI, bit `k*32 + j` = UI k, DQ j) and 16 meta data bits (2 ECC pins x
//! 8 UI, bit `k*2 + e`). The ECC symbol size and H matrix are implementation specific (§6.9.2); defined here: 16-bit symbols, symbol s =
//! bits `16s..16s+15` of the 272-bit word (data symbols 0-15, meta data symbol 16). A stored fault pattern (set through the fault
//! injection API) is classified as NE (none), CEs (one bit), CEm (several bits in one symbol) or UE (anything else).

use std::collections::BTreeMap;

/// A stored word: data and meta data with per-bit unknown masks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Word {
    pub d: [u64; 4],
    pub dx: [u64; 4],
    pub m: u16,
    pub mx: u16,
}

impl Word {
    pub fn known(d: [u64; 4], m: u16) -> Word {
        Word { d, dx: [0; 4], m, mx: 0 }
    }
    pub fn all_x() -> Word {
        Word { d: [0; 4], dx: [u64::MAX; 4], m: 0, mx: 0xffff }
    }
    pub fn has_x(&self) -> bool {
        self.dx.iter().any(|x| *x != 0) || self.mx != 0
    }
    /// DQ[31:0] of UI `k` (value, unknown).
    pub fn ui(&self, k: usize) -> (u32, u32) {
        let sh = (k % 2) * 32;
        (((self.d[k / 2] >> sh) & 0xffff_ffff) as u32, ((self.dx[k / 2] >> sh) & 0xffff_ffff) as u32)
    }
    pub fn set_ui(&mut self, k: usize, v: u32, x: u32) {
        let sh = (k % 2) * 32;
        self.d[k / 2] = (self.d[k / 2] & !(0xffff_ffffu64 << sh)) | (v as u64) << sh;
        self.dx[k / 2] = (self.dx[k / 2] & !(0xffff_ffffu64 << sh)) | (x as u64) << sh;
    }
    /// ECC[1:0] of UI `k` (value, unknown).
    pub fn meta_ui(&self, k: usize) -> (u8, u8) {
        (((self.m >> (2 * k)) & 3) as u8, ((self.mx >> (2 * k)) & 3) as u8)
    }
    pub fn set_meta_ui(&mut self, k: usize, v: u8, x: u8) {
        self.m = (self.m & !(3 << (2 * k))) | (v as u16 & 3) << (2 * k);
        self.mx = (self.mx & !(3 << (2 * k))) | (x as u16 & 3) << (2 * k);
    }
}

/// Error severity of one on-die ECC decode (§6.9.5 Table 59).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Severity {
    /// No error.
    Ne,
    /// Corrected single-bit error.
    Ces,
    /// Corrected multi-bit error (within one symbol).
    Cem,
    /// Uncorrectable error.
    Ue,
}

impl Severity {
    /// SEV[1:0] pattern in UI 4..=7 (Table 59): bit 0 = SEV0, bit 1 = SEV1.
    pub fn sev_bits(self) -> u8 {
        match self {
            Severity::Ne => 0b00,
            Severity::Ces => 0b01,
            Severity::Cem => 0b11,
            Severity::Ue => 0b10,
        }
    }
}

/// A 272-bit fault pattern: 4 data words and the 16 meta data bits.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Fault {
    pub d: [u64; 4],
    pub m: u16,
}

impl Fault {
    pub fn is_none(&self) -> bool {
        self.d == [0; 4] && self.m == 0
    }
    /// Classify the pattern with 16-bit symbols.
    pub fn classify(&self) -> Severity {
        let weight: u32 = self.d.iter().map(|w| w.count_ones()).sum::<u32>() + self.m.count_ones();
        if weight == 0 {
            return Severity::Ne;
        }
        if weight == 1 {
            return Severity::Ces;
        }
        let mut symbols = 0;
        for i in 0..4 {
            for q in 0..4 {
                if (self.d[i] >> (16 * q)) & 0xffff != 0 {
                    symbols += 1;
                }
            }
        }
        if self.m != 0 {
            symbols += 1;
        }
        if symbols == 1 { Severity::Cem } else { Severity::Ue }
    }
    /// Apply the fault to a word (the bits as the array would return them uncorrected).
    pub fn apply(&self, w: &Word) -> Word {
        let mut o = *w;
        for i in 0..4 {
            o.d[i] ^= self.d[i];
        }
        o.m ^= self.m;
        o
    }
}

/// An address inside one channel: (pseudo channel, bank index {SID, BA}, row, column).
pub type CellAddr = (u8, u16, u32, u8);

#[derive(Clone, Debug, Default)]
pub struct Memory {
    cells: BTreeMap<CellAddr, Word>,
    faults: BTreeMap<CellAddr, Fault>,
}

impl Memory {
    pub fn get(&self, a: CellAddr) -> Option<&Word> {
        self.cells.get(&a)
    }
    pub fn put(&mut self, a: CellAddr, w: Word) {
        self.cells.insert(a, w);
        // a write refreshes the check bits: stored faults at this address are overwritten
        self.faults.remove(&a);
    }
    pub fn fault(&self, a: CellAddr) -> Fault {
        self.faults.get(&a).copied().unwrap_or_default()
    }
    pub fn set_fault(&mut self, a: CellAddr, f: Fault) {
        if f.is_none() {
            self.faults.remove(&a);
        } else {
            self.faults.insert(a, f);
        }
    }
    /// Stored addresses at or after `from` in address order (ECS scan order).
    pub fn next_after(&self, from: Option<CellAddr>) -> Option<CellAddr> {
        match from {
            None => self.cells.keys().next().copied(),
            Some(a) => self.cells.range((std::ops::Bound::Excluded(a), std::ops::Bound::Unbounded)).next().map(|(k, _)| *k).or_else(|| self.cells.keys().next().copied()),
        }
    }
    /// Drop everything stored in one row of a bank (a repaired row is replaced by an empty spare row).
    pub fn erase_row(&mut self, pc: u8, bank: u16, row: u32) {
        self.cells.retain(|k, _| !(k.0 == pc && k.1 == bank && k.2 == row));
        self.faults.retain(|k, _| !(k.0 == pc && k.1 == bank && k.2 == row));
    }
    pub fn len(&self) -> usize {
        self.cells.len()
    }
    pub fn is_empty(&self) -> bool {
        self.cells.is_empty()
    }
}
