// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The DRAM array of one channel: a sparse store of 256-bit bursts addressed by (bank, row, column) (JESD239F §2.5 Table 2: 16 banks, column
//! C[5:0] = 64 bursts of 256 bit = the 2 KB page). Each burst carries the on-die ECC status of the model (docs/ref/gddr7/README.md
//! UNRESOLVED 2): the code itself is vendor specific, so a cell keeps the array bits plus the number of bit errors injected through the
//! backdoor; 1 is corrected on read, 2 or more are reported uncorrectable.

use crate::profile::Uninit;
use std::collections::HashMap;

/// One stored burst.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cell {
    /// 8 lanes x 32 bits (bit b of lane l = beat b of DQ l).
    pub data: [u32; 8],
    /// Unknown contents (never written, or written with a violation).
    pub x: bool,
    /// Poison flag stored with the burst (§7.2.4).
    pub psn: bool,
    /// Bit errors injected into the array bits (backdoor).
    pub flips: u8,
}

#[derive(Clone, Debug, Default)]
pub struct Memory {
    map: HashMap<u64, Cell>,
    pub uninit: Uninit,
}

fn key(bank: u8, row: u32, col: u8) -> u64 {
    ((bank as u64) << 40) | ((row as u64) << 8) | col as u64
}

impl Memory {
    pub fn new(uninit: Uninit) -> Memory {
        Memory { map: HashMap::new(), uninit }
    }
    pub fn clear(&mut self) {
        self.map.clear();
    }
    pub fn len(&self) -> usize {
        self.map.len()
    }
    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }
    fn blank(&self) -> Cell {
        match self.uninit {
            Uninit::X => Cell { data: [0; 8], x: true, psn: false, flips: 0 },
            Uninit::Zero => Cell { data: [0; 8], x: false, psn: false, flips: 0 },
            Uninit::Pattern(p) => Cell { data: [p; 8], x: false, psn: false, flips: 0 },
        }
    }
    /// Has the burst been written (or loaded) at least once?
    pub fn has(&self, bank: u8, row: u32, col: u8) -> bool {
        self.map.contains_key(&key(bank, row, col))
    }
    pub fn get(&self, bank: u8, row: u32, col: u8) -> Cell {
        self.map.get(&key(bank, row, col)).copied().unwrap_or_else(|| self.blank())
    }
    pub fn put(&mut self, bank: u8, row: u32, col: u8, c: Cell) {
        self.map.insert(key(bank, row, col), c);
    }
    /// Backdoor: write known data.
    pub fn load(&mut self, bank: u8, row: u32, col: u8, data: [u32; 8]) {
        self.put(bank, row, col, Cell { data, x: false, psn: false, flips: 0 });
    }
    /// Backdoor: add `n` bit errors to a stored burst (1 = correctable, >= 2 = uncorrectable on read).
    pub fn inject(&mut self, bank: u8, row: u32, col: u8, n: u8) {
        let mut c = self.get(bank, row, col);
        c.flips = c.flips.saturating_add(n);
        self.put(bank, row, col, c);
    }
    /// All stored bursts as (bank, row, col, cell), sorted.
    pub fn dump(&self) -> Vec<(u8, u32, u8, Cell)> {
        let mut v: Vec<_> = self.map.iter().map(|(k, c)| ((k >> 40) as u8, ((k >> 8) & 0xffff_ffff) as u32, (k & 0xff) as u8, *c)).collect();
        v.sort_by_key(|e| (e.0, e.1, e.2));
        v
    }
}
