// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Sparse four-state array: one cell per column beat (up to 16 bits), page per (bank, row). Uninitialised cells read X.

use std::collections::HashMap;

#[derive(Clone, Debug)]
struct Page {
    v: Vec<u16>,
    x: Vec<u16>,
}

#[derive(Clone, Debug, Default)]
pub struct Memory {
    pages: HashMap<(u32, u32), Page>,
    cols: usize,
    width_mask: u16,
}

impl Memory {
    pub fn new(cols: u32, width_bits: u32) -> Memory {
        Memory { pages: HashMap::new(), cols: cols as usize, width_mask: ((1u32 << width_bits) - 1) as u16 }
    }

    /// (value, unknown mask) of a beat; never-written cells are all-unknown.
    pub fn read(&self, bank: u32, row: u32, col: u32) -> (u16, u16) {
        match self.pages.get(&(bank, row)) {
            Some(p) => (p.v[col as usize], p.x[col as usize]),
            None => (0, self.width_mask),
        }
    }

    pub fn write(&mut self, bank: u32, row: u32, col: u32, v: u16, x: u16) {
        let (cols, m) = (self.cols, self.width_mask);
        let p = self.pages.entry((bank, row)).or_insert_with(|| Page { v: vec![0; cols], x: vec![m; cols] });
        p.v[col as usize] = v & m & !x;
        p.x[col as usize] = x & m;
    }

    /// Drop every page: all cells read unknown again.
    pub fn clear(&mut self) {
        self.pages.clear();
    }

    /// Backdoor write of one beat (no timing, no checks): used by image loads.
    pub fn backdoor(&mut self, bank: u32, row: u32, col: u32, v: u16, x: u16) {
        self.write(bank, row, col, v, x);
    }

    /// Number of materialised pages.
    pub fn pages(&self) -> usize {
        self.pages.len()
    }

    /// Columns per row (beats).
    pub fn cols(&self) -> usize {
        self.cols
    }

    /// Every materialised page (sorted by bank, row): (bank, row, values, unknown planes).
    pub fn rows(&self) -> Vec<(u32, u32, Vec<u16>, Vec<u16>)> {
        let mut keys: Vec<_> = self.pages.keys().copied().collect();
        keys.sort_unstable();
        keys.into_iter().map(|k| {
            let p = &self.pages[&k];
            (k.0, k.1, p.v.clone(), p.x.clone())
        }).collect()
    }
}
