// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The array: a sparse store of bursts keyed by (bank, row, burst column). A burst is eight UI of 32 four-state bits.

use crate::config::Uninit;
use std::collections::HashMap;

/// One stored burst: per UI the 32 data bits and their unknown mask.
pub type Burst = [(u32, u32); 8];

/// Sparse array.
#[derive(Clone, Debug, Default)]
pub struct Memory {
    cells: HashMap<(u8, u32, u32), Burst>,
}

/// Address of a burst.
pub type Addr = (u8, u32, u32);

impl Memory {
    pub fn read(&self, a: Addr, uninit: Uninit) -> Burst {
        match self.cells.get(&a) {
            Some(b) => *b,
            None => match uninit {
                Uninit::X => [(0, u32::MAX); 8],
                Uninit::Zero => [(0, 0); 8],
                Uninit::Pattern(p) => [(u32::from_ne_bytes([p; 4]), 0); 8],
            },
        }
    }
    /// Write the bits of `mask[ui]` (a 32-bit lane mask per UI; 1 = write) of `data` into the burst.
    pub fn write(&mut self, a: Addr, data: &Burst, mask: &[u32; 8], uninit: Uninit) {
        let mut cur = self.read(a, uninit);
        for u in 0..8 {
            cur[u].0 = (cur[u].0 & !mask[u]) | (data[u].0 & mask[u]);
            cur[u].1 = (cur[u].1 & !mask[u]) | (data[u].1 & mask[u]);
        }
        self.cells.insert(a, cur);
    }
    /// Backdoor: store a whole burst.
    pub fn store(&mut self, a: Addr, b: Burst) {
        self.cells.insert(a, b);
    }
    /// Forget cells (PASR masked refresh): they read as never written.
    pub fn forget(&mut self, mut f: impl FnMut(Addr) -> bool) {
        self.cells.retain(|a, _| !f(*a));
    }
    pub fn len(&self) -> usize {
        self.cells.len()
    }
    pub fn is_empty(&self) -> bool {
        self.cells.is_empty()
    }
    pub fn iter(&self) -> impl Iterator<Item = (&Addr, &Burst)> {
        self.cells.iter()
    }
}
