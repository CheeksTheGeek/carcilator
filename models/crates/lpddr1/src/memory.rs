// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Sparse four-state memory (LP7): pages per (bank, row) of `cols` words of `width` bits. Never-written cells read the `Uninit` value
//! (X by default); content lost to deep power-down, PASR/TCSR or a missed refresh reads X.

use crate::config::Uninit;
use crate::pins::Bits;
use std::collections::HashMap;

/// A region of the array whose never-rewritten cells read X: (bank mask, bank value, row mask, row value).
#[derive(Clone, Copy, Debug)]
struct Lost {
    bank_mask: u32,
    bank_val: u32,
    row_mask: u32,
    row_val: u32,
}

impl Lost {
    fn hits(&self, bank: u32, row: u32) -> bool {
        bank & self.bank_mask == self.bank_val && row & self.row_mask == self.row_val
    }
}

#[derive(Clone, Debug)]
pub struct Memory {
    width: u32,
    cols: usize,
    uninit: Uninit,
    pages: HashMap<(u32, u32), Vec<Bits>>,
    lost: Vec<Lost>,
}

impl Memory {
    pub fn new(width: u32, cols: u32, uninit: Uninit) -> Memory {
        Memory { width, cols: cols as usize, uninit, pages: HashMap::new(), lost: Vec::new() }
    }

    fn wmask(&self) -> u32 {
        if self.width >= 32 { u32::MAX } else { (1u32 << self.width) - 1 }
    }

    fn default_cell(&self, bank: u32, row: u32) -> Bits {
        if self.lost.iter().any(|l| l.hits(bank, row)) {
            return Bits::x(self.width);
        }
        match self.uninit {
            Uninit::X => Bits::x(self.width),
            Uninit::Zero => Bits::known(0),
            Uninit::Pattern(p) => Bits::known(p & self.wmask()),
        }
    }

    pub fn read(&self, bank: u32, row: u32, col: u32) -> Bits {
        match self.pages.get(&(bank, row)) {
            Some(p) => p[col as usize % self.cols],
            None => self.default_cell(bank, row),
        }
    }

    /// Write the bits of `mask` (a bit set = write that bit) of one word.
    pub fn write(&mut self, bank: u32, row: u32, col: u32, data: Bits, mask: u32) {
        let def = self.default_cell(bank, row);
        let cols = self.cols;
        let p = self.pages.entry((bank, row)).or_insert_with(|| vec![def; cols]);
        let c = &mut p[col as usize % cols];
        c.val = (c.val & !mask) | (data.val & mask & !data.unk);
        c.unk = (c.unk & !mask) | (data.unk & mask);
    }

    /// Backdoor access (images, snapshots): whole words.
    pub fn backdoor_write(&mut self, bank: u32, row: u32, col: u32, data: Bits) {
        let m = self.wmask();
        self.write(bank, row, col, data, m);
    }

    pub fn backdoor_read(&self, bank: u32, row: u32, col: u32) -> Bits {
        self.read(bank, row, col)
    }

    /// Mark one row unknown (an access that violated its timing).
    pub fn poison_row(&mut self, bank: u32, row: u32) {
        let x = Bits::x(self.width);
        let cols = self.cols;
        self.pages.insert((bank, row), vec![x; cols]);
    }

    /// Lose everything (deep power-down, missed refresh): every cell reads X until rewritten.
    pub fn destroy(&mut self) {
        self.pages.clear();
        self.lost.clear();
        self.lost.push(Lost { bank_mask: 0, bank_val: 0, row_mask: 0, row_val: 0 });
    }

    /// Lose the cells with `bank & bank_mask == bank_val && row & row_mask == row_val` (PASR: the unrefreshed part).
    pub fn destroy_region(&mut self, bank_mask: u32, bank_val: u32, row_mask: u32, row_val: u32) {
        let l = Lost { bank_mask, bank_val, row_mask, row_val };
        let x = Bits::x(self.width);
        for ((b, r), p) in self.pages.iter_mut() {
            if l.hits(*b, *r) {
                p.iter_mut().for_each(|c| *c = x);
            }
        }
        self.lost.push(l);
    }

    /// The pages written so far, sorted, for dumps: ((bank, row), words).
    pub fn rows(&self) -> Vec<((u32, u32), &Vec<Bits>)> {
        let mut v: Vec<_> = self.pages.iter().map(|(k, p)| (*k, p)).collect();
        v.sort_by_key(|(k, _)| *k);
        v
    }

    pub fn cols(&self) -> usize {
        self.cols
    }

    pub fn width(&self) -> u32 {
        self.width
    }
}
