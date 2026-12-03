// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Sparse memory array (DD7): one page (row) per (bank, row), allocated on first write. Each column holds
//! one DQ word (4, 8 or 16 bits) as value + unknown planes; never-written cells read as [`Uninit`].

use crate::config::Uninit;
use crate::pins::Bits;
use std::collections::HashMap;

/// A memory address (bank, row, column).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Addr {
    pub ba: u32,
    pub row: u32,
    pub col: u32,
}

/// One allocated row of a dump: (bank, row, values, unknown planes).
pub type RowView<'a> = (u32, u32, &'a [u16], &'a [u16]);

#[derive(Clone, Debug)]
struct Page {
    val: Vec<u16>,
    unk: Vec<u16>,
}

/// The cell array.
#[derive(Clone, Debug)]
pub struct Memory {
    pages: HashMap<(u32, u32), Page>,
    cols: u32,
    mask: u16,
    uninit: Uninit,
}

impl Memory {
    pub fn new(cols: u32, dq_bits: u32, uninit: Uninit) -> Memory {
        Memory {
            pages: HashMap::new(),
            cols,
            mask: ((1u32 << dq_bits) - 1) as u16,
            uninit,
        }
    }

    /// Retention lost everywhere (self refresh without retention): every allocated row reads X and so do never-written cells.
    pub fn lose_contents(&mut self) {
        self.pages.clear();
        self.uninit = Uninit::X;
    }

    /// Retention lost in bank `ba` (partial array self refresh): every allocated row of it reads X.
    pub fn poison_bank(&mut self, ba: u32) {
        let n = self.cols as usize;
        let mask = self.mask;
        for (k, p) in self.pages.iter_mut() {
            if k.0 == ba {
                *p = Page {
                    val: vec![0; n],
                    unk: vec![mask; n],
                };
            }
        }
    }

    fn fresh(&self) -> Page {
        let n = self.cols as usize;
        match self.uninit {
            Uninit::X => Page {
                val: vec![0; n],
                unk: vec![self.mask; n],
            },
            Uninit::Zero => Page {
                val: vec![0; n],
                unk: vec![0; n],
            },
            Uninit::Pattern(p) => Page {
                val: vec![p & self.mask; n],
                unk: vec![0; n],
            },
        }
    }

    /// Read one column.
    pub fn read(&self, a: Addr) -> Bits {
        match self.pages.get(&(a.ba, a.row)) {
            Some(p) => Bits::new(p.val[a.col as usize] as u32, p.unk[a.col as usize] as u32),
            None => match self.uninit {
                Uninit::X => Bits::x(16).masked(self.mask as u32),
                Uninit::Zero => Bits::known(0),
                Uninit::Pattern(p) => Bits::known((p & self.mask) as u32),
            },
        }
    }

    /// Write the bits of `mask` in one column (unknown bits of `d` store X).
    pub fn write(&mut self, a: Addr, d: Bits, mask: u16) {
        let m = mask & self.mask;
        if m == 0 {
            return;
        }
        let fresh = self.fresh();
        let p = self.pages.entry((a.ba, a.row)).or_insert(fresh);
        let c = a.col as usize;
        p.val[c] = (p.val[c] & !m) | (d.val as u16 & m);
        p.unk[c] = (p.unk[c] & !m) | (d.unk as u16 & m);
    }

    /// Make a whole row X (an access whose timing was violated, §3.6, §3.7 (data of an access whose timing was violated), DD4).
    pub fn poison_row(&mut self, ba: u32, row: u32) {
        let n = self.cols as usize;
        let mask = self.mask;
        self.pages.insert(
            (ba, row),
            Page {
                val: vec![0; n],
                unk: vec![mask; n],
            },
        );
    }

    /// Destructive reset: every cell reads X; allocated pages are dropped and the uninitialised value becomes X until [`Memory::clear`].
    pub fn destroy(&mut self) {
        self.pages.clear();
        self.uninit = Uninit::X;
    }

    /// Drop every page (cells read the configured uninitialised value again).
    pub fn clear(&mut self, uninit: Uninit) {
        self.pages.clear();
        self.uninit = uninit;
    }

    /// Backdoor: write consecutive columns starting at `a` (wrapping into the next row is not done).
    pub fn backdoor_write(&mut self, a: Addr, words: &[u16]) {
        for (i, w) in words.iter().enumerate() {
            let col = a.col + i as u32;
            assert!(col < self.cols, "backdoor write past the end of the row");
            self.write(Addr { col, ..a }, Bits::known(*w as u32), u16::MAX);
        }
    }

    /// Backdoor: read `n` consecutive columns.
    pub fn backdoor_read(&self, a: Addr, n: u32) -> Vec<Bits> {
        (0..n)
            .map(|i| {
                self.read(Addr {
                    col: a.col + i,
                    ..a
                })
            })
            .collect()
    }

    /// Every allocated row (sorted), for dumps: (ba, row, values, unknown planes).
    pub fn rows(&self) -> Vec<RowView<'_>> {
        let mut v: Vec<_> = self
            .pages
            .iter()
            .map(|(k, p)| (k.0, k.1, &p.val[..], &p.unk[..]))
            .collect();
        v.sort_by_key(|x| (x.0, x.1));
        v
    }
}
