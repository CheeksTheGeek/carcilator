// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Sparse four-state memory (GD8): one 32-bit word per column address, allocated per (bank, row) on first write.

use crate::config::Uninit;
use crate::pins::Bits;
use std::collections::HashMap;

/// A memory word address.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Addr {
    pub bank: u32,
    pub row: u32,
    pub col: u32,
}

struct Row {
    val: Vec<u32>,
    unk: Vec<u32>,
}

pub struct Memory {
    cols: usize,
    uninit: Uninit,
    rows: HashMap<(u32, u32), Row>,
}

impl Memory {
    pub fn new(col_bits: u32, uninit: Uninit) -> Memory {
        Memory {
            cols: 1 << col_bits,
            uninit,
            rows: HashMap::new(),
        }
    }

    fn blank(&self) -> Row {
        match self.uninit {
            Uninit::X => Row {
                val: vec![0; self.cols],
                unk: vec![u32::MAX; self.cols],
            },
            Uninit::Zero => Row {
                val: vec![0; self.cols],
                unk: vec![0; self.cols],
            },
            Uninit::Pattern(p) => Row {
                val: vec![p; self.cols],
                unk: vec![0; self.cols],
            },
        }
    }

    /// Read a word.
    pub fn read(&self, a: Addr) -> Bits {
        match self.rows.get(&(a.bank, a.row)) {
            Some(r) => Bits::new(r.val[a.col as usize], r.unk[a.col as usize]),
            None => match self.uninit {
                Uninit::X => Bits::x(32),
                Uninit::Zero => Bits::known(0),
                Uninit::Pattern(p) => Bits::known(p),
            },
        }
    }

    /// Write the bits of `data` selected by `mask` (a bit set = written; unknown bits of `data` store X).
    pub fn write(&mut self, a: Addr, data: Bits, mask: u32) {
        if !self.rows.contains_key(&(a.bank, a.row)) {
            let b = self.blank();
            self.rows.insert((a.bank, a.row), b);
        }
        let r = self.rows.get_mut(&(a.bank, a.row)).unwrap();
        let i = a.col as usize;
        r.val[i] = (r.val[i] & !mask) | (data.val & mask);
        r.unk[i] = (r.unk[i] & !mask) | (data.unk & mask);
    }

    /// Set the bits of `mask` to X (a violated capture).
    pub fn poison(&mut self, a: Addr, mask: u32) {
        self.write(a, Bits::new(0, u32::MAX), mask);
    }

    /// Allocated rows (bank, row, values, unknown flags), sorted.
    pub fn rows(&self) -> Vec<(u32, u32, &[u32], &[u32])> {
        let mut v: Vec<_> = self
            .rows
            .iter()
            .map(|(k, r)| (k.0, k.1, &r.val[..], &r.unk[..]))
            .collect();
        v.sort_by_key(|x| (x.0, x.1));
        v
    }
}
