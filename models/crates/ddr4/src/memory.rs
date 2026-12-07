// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Sparse memory array (DD7): one page (row) per (bank group, bank, row), allocated on first write. Each column holds
//! one DQ word (4, 8 or 16 bits) as value + unknown planes; never-written cells read as [`Uninit`].

use crate::config::Uninit;
use crate::pins::Bits;
use std::collections::HashMap;

/// A memory address (bank group, bank, row, column).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Addr {
    pub bg: u32,
    pub ba: u32,
    pub row: u32,
    pub col: u32,
}

/// One allocated row of a dump: (bank group, bank, row, values, unknown planes).
pub type RowView<'a> = (u32, u32, u32, &'a [u16], &'a [u16]);

#[derive(Clone, Debug)]
struct Page {
    val: Vec<u16>,
    unk: Vec<u16>,
}

/// Spare rows (post package repair, §4.32/§4.33) live under row numbers at and above this value, outside the row
/// address space of every density.
pub const SPARE_ROW_BASE: u32 = 0x8000_0000;

/// The cell array.
#[derive(Clone, Debug)]
pub struct Memory {
    pages: HashMap<(u32, u32, u32), Page>,
    cols: u32,
    mask: u16,
    uninit: Uninit,
    /// hPPR (permanent) and sPPR (volatile) row repairs: (bank group, bank, failed row) -> spare row number.
    hard: HashMap<(u32, u32, u32), u32>,
    soft: HashMap<(u32, u32, u32), u32>,
}

impl Memory {
    pub fn new(cols: u32, dq_bits: u32, uninit: Uninit) -> Memory {
        Memory {
            pages: HashMap::new(),
            cols,
            mask: ((1u32 << dq_bits) - 1) as u16,
            uninit,
            hard: HashMap::new(),
            soft: HashMap::new(),
        }
    }

    /// The storage key of an address: a repaired row resolves to its spare row.
    fn key(&self, bg: u32, ba: u32, row: u32) -> (u32, u32, u32) {
        let k = (bg, ba, row);
        match self.soft.get(&k).or_else(|| self.hard.get(&k)) {
            Some(&s) => (bg, ba, s),
            None => k,
        }
    }

    /// Repair row `row` of bank (bg, ba): every access to it now reaches the spare row `spare` (>=
    /// [`SPARE_ROW_BASE`]), which starts uninitialised. `hard` = hPPR (survives reset), else sPPR (lost at the next
    /// destructive reset, [`Memory::destroy`]). A second repair of the same row replaces the first.
    pub fn repair_row(&mut self, bg: u32, ba: u32, row: u32, spare: u32, hard: bool) {
        let t = if hard { &mut self.hard } else { &mut self.soft };
        t.insert((bg, ba, row), spare);
        self.pages.remove(&(bg, ba, spare));
    }

    /// Drop the repair of `row` (sPPR replaced by a later sPPR of the same bank group).
    pub fn unrepair_row(&mut self, bg: u32, ba: u32, row: u32, hard: bool) {
        let t = if hard { &mut self.hard } else { &mut self.soft };
        t.remove(&(bg, ba, row));
    }

    /// The spare row a repaired row resolves to.
    pub fn row_repair(&self, bg: u32, ba: u32, row: u32) -> Option<u32> {
        let k = (bg, ba, row);
        self.soft.get(&k).or_else(|| self.hard.get(&k)).copied()
    }

    /// Make row `row` X only if it holds written data (an sPPR associated row whose content is lost, §4.33).
    pub fn poison_row_if_written(&mut self, bg: u32, ba: u32, row: u32) {
        if self.pages.contains_key(&self.key(bg, ba, row)) {
            self.poison_row(bg, ba, row);
        }
    }

    /// Retention lost in bank (bg, ba): every allocated row reads X (hPPR WRA case, §4.32.1).
    pub fn poison_bank(&mut self, bg: u32, ba: u32) {
        let n = self.cols as usize;
        let mask = self.mask;
        for (k, p) in self.pages.iter_mut() {
            if k.0 == bg && k.1 == ba {
                *p = Page {
                    val: vec![0; n],
                    unk: vec![mask; n],
                };
            }
        }
    }

    /// Retention lost everywhere (hPPR WR case, MPSM, connectivity test): every allocated row reads X and so do
    /// never-written cells. Repairs are kept.
    pub fn lose_contents(&mut self) {
        self.pages.clear();
        self.uninit = Uninit::X;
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
        match self.pages.get(&self.key(a.bg, a.ba, a.row)) {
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
        let key = self.key(a.bg, a.ba, a.row);
        let p = self.pages.entry(key).or_insert(fresh);
        let c = a.col as usize;
        p.val[c] = (p.val[c] & !m) | (d.val as u16 & m);
        p.unk[c] = (p.unk[c] & !m) | (d.unk as u16 & m);
    }

    /// Make a whole row X (an access whose timing was violated, §4.25.7 / DD4).
    pub fn poison_row(&mut self, bg: u32, ba: u32, row: u32) {
        let n = self.cols as usize;
        let mask = self.mask;
        let key = self.key(bg, ba, row);
        self.pages.insert(
            key,
            Page {
                val: vec![0; n],
                unk: vec![mask; n],
            },
        );
    }

    /// Destructive reset (§8.6.1 Table 127 note 3): every cell reads X; allocated pages are dropped and the
    /// uninitialised value becomes X until [`Memory::clear`]. Soft repairs (sPPR) are lost, hard repairs (hPPR)
    /// stay.
    pub fn destroy(&mut self) {
        self.pages.clear();
        self.uninit = Uninit::X;
        self.soft.clear();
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

    /// Every allocated row (sorted), for dumps: (bg, ba, row, values, unknown planes).
    pub fn rows(&self) -> Vec<RowView<'_>> {
        let mut v: Vec<_> = self
            .pages
            .iter()
            .map(|(k, p)| (k.0, k.1, k.2, &p.val[..], &p.unk[..]))
            .collect();
        v.sort_by_key(|x| (x.0, x.1, x.2));
        v
    }
}
