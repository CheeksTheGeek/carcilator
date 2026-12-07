// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The sparse array of one channel (docs/design/gddr6.md G7): one cell = one burst of 16 beats x 16 bits (x16) or x 8 bits (x8 mode, the lane's byte).

use crate::config::Uninit;
use std::collections::HashMap;

/// Array address of one burst: bank, row, column (C[6:0], no sub-burst address).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Addr {
    pub bank: u8,
    pub row: u32,
    pub col: u16,
}

/// One stored burst: per beat 16 data bits with an unknown mask (bit n of `unk` set = X).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cell {
    pub val: [u16; 16],
    pub unk: [u16; 16],
}

#[derive(Clone, Debug)]
pub struct Memory {
    cells: HashMap<Addr, Cell>,
    pub uninit: Uninit,
}

impl Memory {
    pub fn new(uninit: Uninit) -> Memory {
        Memory { cells: HashMap::new(), uninit }
    }

    fn blank(&self) -> Cell {
        match self.uninit {
            Uninit::X => Cell { val: [0; 16], unk: [0xFFFF; 16] },
            Uninit::Zero => Cell { val: [0; 16], unk: [0; 16] },
            Uninit::Pattern(p) => Cell { val: [p; 16], unk: [0; 16] },
        }
    }

    pub fn read(&self, a: Addr) -> Cell {
        self.cells.get(&a).copied().unwrap_or_else(|| self.blank())
    }

    /// Write the bits of `lane_mask` (bit n = data bit n of the 16-bit beat) from `c`; other bits keep their value.
    pub fn write(&mut self, a: Addr, c: &Cell, lane_mask: u16, beat_mask: u16) {
        let mut cur = self.read(a);
        for beat in 0..16 {
            if (beat_mask >> beat) & 1 == 1 {
                cur.val[beat] = (cur.val[beat] & !lane_mask) | (c.val[beat] & lane_mask);
                cur.unk[beat] = (cur.unk[beat] & !lane_mask) | (c.unk[beat] & lane_mask);
            }
        }
        self.cells.insert(a, cur);
    }

    /// Backdoor write of a whole cell.
    pub fn backdoor_write(&mut self, a: Addr, c: Cell) {
        self.cells.insert(a, c);
    }

    pub fn backdoor_read(&self, a: Addr) -> Cell {
        self.read(a)
    }

    pub fn len(&self) -> usize {
        self.cells.len()
    }

    pub fn is_empty(&self) -> bool {
        self.cells.is_empty()
    }

    pub fn cells(&self) -> impl Iterator<Item = (&Addr, &Cell)> {
        self.cells.iter()
    }

    pub fn clear(&mut self) {
        self.cells.clear();
    }
}
