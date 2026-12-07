// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The sparse cell store (H8): one 256-bit access granule (32 data bytes + 32 ECC bits, one ECC bit per data byte) per (pseudo channel, bank, row,
//! column), four-state (a per-bit unknown mask), never-written cells read per `Uninit`.

use crate::config::Uninit;
use std::collections::HashMap;

/// One 256-bit access (a BL4 burst of a pseudo channel, or a BL2 burst of the 128-bit legacy channel) with its ECC bits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Granule {
    pub d: [u8; 32],
    pub du: [u8; 32],
    /// ECC bit of data byte i = bit (i % 8) of `e[i / 8]`.
    pub e: [u8; 4],
    pub eu: [u8; 4],
}

impl Granule {
    pub const fn unknown() -> Granule {
        Granule { d: [0; 32], du: [0xff; 32], e: [0; 4], eu: [0xff; 4] }
    }
    pub fn fill(u: Uninit) -> Granule {
        match u {
            Uninit::X => Granule::unknown(),
            Uninit::Zero => Granule { d: [0; 32], du: [0; 32], e: [0; 4], eu: [0; 4] },
            Uninit::Pattern(p) => Granule { d: [p; 32], du: [0; 32], e: [0; 4], eu: [0; 4] },
        }
    }
    /// Data byte `i` as (value, unknown mask).
    pub fn byte(&self, i: usize) -> (u8, u8) {
        (self.d[i], self.du[i])
    }
    pub fn set_byte(&mut self, i: usize, v: u8, u: u8) {
        self.d[i] = v & !u;
        self.du[i] = u;
    }
    /// ECC bit of byte `i`: Some(level) / None unknown.
    pub fn ecc(&self, i: usize) -> Option<bool> {
        if self.eu[i / 8] >> (i % 8) & 1 == 1 { None } else { Some(self.e[i / 8] >> (i % 8) & 1 == 1) }
    }
    pub fn set_ecc(&mut self, i: usize, v: Option<bool>) {
        let (w, b) = (i / 8, i % 8);
        match v {
            Some(l) => {
                self.eu[w] &= !(1 << b);
                self.e[w] = (self.e[w] & !(1 << b)) | ((l as u8) << b);
            }
            None => {
                self.eu[w] |= 1 << b;
                self.e[w] &= !(1 << b);
            }
        }
    }
    pub fn all_unknown(&self) -> bool {
        self.du.iter().all(|&x| x == 0xff)
    }
}

/// Key of a granule.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Addr {
    pub pc: u8,
    pub bank: u16,
    pub row: u32,
    pub col: u16,
}

/// The sparse store.
#[derive(Clone, Debug)]
pub struct Memory {
    cells: HashMap<Addr, Granule>,
    uninit: Uninit,
}

impl Memory {
    pub fn new(uninit: Uninit) -> Memory {
        Memory { cells: HashMap::new(), uninit }
    }
    pub fn read(&self, a: Addr) -> Granule {
        self.cells.get(&a).copied().unwrap_or_else(|| Granule::fill(self.uninit))
    }
    pub fn write(&mut self, a: Addr, g: Granule) {
        self.cells.insert(a, g);
    }
    /// Mutable access, creating the granule if needed.
    pub fn entry(&mut self, a: Addr) -> &mut Granule {
        let u = self.uninit;
        self.cells.entry(a).or_insert_with(|| Granule::fill(u))
    }
    pub fn len(&self) -> usize {
        self.cells.len()
    }
    pub fn is_empty(&self) -> bool {
        self.cells.is_empty()
    }
    /// All written granules, ordered by address (backdoor dump).
    pub fn dump(&self) -> Vec<(Addr, Granule)> {
        let mut v: Vec<_> = self.cells.iter().map(|(a, g)| (*a, *g)).collect();
        v.sort_by_key(|(a, _)| (a.pc, a.bank, a.row, a.col));
        v
    }
    pub fn clear(&mut self) {
        self.cells.clear();
    }
}
