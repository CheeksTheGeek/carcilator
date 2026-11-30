// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Sparse four-state array: one cell per column beat (up to 16 bits), page per (bank, row). Uninitialised cells read X.
//!
//! On-die ECC (4.35, `ecc.rs`): every page also stores the 8 check bits of each 128-bit code word. A code word is 128 data bits of
//! one lane (x4: 32 beats x 4 bits, x8: 16 beats x 8 bits, x16: 16 beats x 8 bits per byte lane, two code words per beat group).
//! A code word whose cells are not all known (never written, X written) is unprotected (`None` check bits).
//! Writes read-modify-write the code word (correct a single error of the stored word, merge, recompute the check bits); reads correct
//! a single error before returning data and never write the correction back; ECS (scrub) writes it back.

use crate::ecc::{self, Outcome};
use std::collections::HashMap;

#[derive(Clone, Debug)]
struct Page {
    v: Vec<u16>,
    x: Vec<u16>,
    /// Check bits per code word (`None`: the code word holds unknown cells).
    chk: Vec<Option<u8>>,
}

/// What the ECC found at a read or a scrub of one code word.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EccEvent {
    /// No error, or an unprotected (partly unknown) code word.
    None,
    /// A single-bit error was corrected (data bit `n` of the code word, or check bit).
    Corrected(Outcome),
    /// A detected, uncorrectable error (the stored data is returned as is).
    Due,
}

#[derive(Clone, Debug, Default)]
pub struct Memory {
    pages: HashMap<(u32, u32), Page>,
    cols: usize,
    width_mask: u16,
    lanes: usize,
    lane_bits: usize,
    beats_per_cw: usize,
}

impl Memory {
    pub fn new(cols: u32, width_bits: u32) -> Memory {
        let lanes = if width_bits == 16 { 2 } else { 1 };
        let lane_bits = (width_bits as usize) / lanes;
        let beats_per_cw = ecc::DATA_BITS / lane_bits;
        Memory { pages: HashMap::new(), cols: cols as usize, width_mask: ((1u32 << width_bits) - 1) as u16, lanes, lane_bits, beats_per_cw }
    }

    /// Code words per row (all lanes).
    pub fn cws_per_row(&self) -> usize {
        self.cols / self.beats_per_cw * self.lanes
    }

    /// Beats per code word (32 on x4, 16 on x8 / x16).
    pub fn beats_per_cw(&self) -> usize {
        self.beats_per_cw
    }

    /// Code words per beat group of `beats_per_cw` beats (2 on x16: one per byte lane).
    pub fn lanes(&self) -> usize {
        self.lanes
    }

    fn new_page(&self) -> Page {
        Page { v: vec![0; self.cols], x: vec![self.width_mask; self.cols], chk: vec![None; self.cws_per_row()] }
    }

    fn lane_mask(&self, lane: usize) -> u16 {
        (((1u32 << self.lane_bits) - 1) as u16) << (lane * self.lane_bits)
    }

    /// (data, all cells known) of code word `cw` of a page.
    fn gather(&self, p: &Page, cw: usize) -> (u128, bool) {
        let (group, lane) = (cw / self.lanes, cw % self.lanes);
        let lm = self.lane_mask(lane);
        let (mut d, mut known) = (0u128, true);
        for k in 0..self.beats_per_cw {
            let col = group * self.beats_per_cw + k;
            let v = ((p.v[col] & lm) >> (lane * self.lane_bits)) as u128;
            if p.x[col] & lm != 0 {
                known = false;
            }
            d |= v << (k * self.lane_bits);
        }
        (d, known)
    }

    fn scatter(&self, p: &mut Page, cw: usize, d: u128) {
        let (group, lane) = (cw / self.lanes, cw % self.lanes);
        let lm = self.lane_mask(lane);
        let lb = (1u128 << self.lane_bits) - 1;
        for k in 0..self.beats_per_cw {
            let col = group * self.beats_per_cw + k;
            let v = (((d >> (k * self.lane_bits)) & lb) as u16) << (lane * self.lane_bits);
            p.v[col] = (p.v[col] & !lm) | v;
        }
    }

    /// The code word of lane `lane` that holds beat `col`.
    pub fn cw_index(&self, col: u32, lane: usize) -> usize {
        (col as usize / self.beats_per_cw) * self.lanes + lane
    }

    /// Raw (value, unknown mask) of a beat, no ECC; never-written cells are all-unknown.
    pub fn read_raw(&self, bank: u32, row: u32, col: u32) -> (u16, u16) {
        match self.pages.get(&(bank, row)) {
            Some(p) => (p.v[col as usize], p.x[col as usize]),
            None => (0, self.width_mask),
        }
    }

    /// (value, unknown mask) of a beat after the on-die ECC single-error correction (4.35): the stored array is not modified.
    /// The event is the worst of the beat's code words (a DUE beats a correction).
    pub fn read_ecc(&self, bank: u32, row: u32, col: u32) -> (u16, u16, EccEvent) {
        let Some(p) = self.pages.get(&(bank, row)) else { return (0, self.width_mask, EccEvent::None) };
        let (mut v, x) = (p.v[col as usize], p.x[col as usize]);
        let mut ev = EccEvent::None;
        for lane in 0..self.lanes {
            let cw = self.cw_index(col, lane);
            let Some(c) = p.chk[cw] else { continue };
            let (mut d, known) = self.gather(p, cw);
            if !known {
                continue;
            }
            let mut c2 = c;
            match ecc::correct(&mut d, &mut c2) {
                Outcome::Clean => {}
                Outcome::Due => ev = EccEvent::Due,
                o => {
                    if ev == EccEvent::None {
                        ev = EccEvent::Corrected(o);
                    }
                    let k = (col as usize) % self.beats_per_cw;
                    let lb = (1u128 << self.lane_bits) - 1;
                    let beat = (((d >> (k * self.lane_bits)) & lb) as u16) << (lane * self.lane_bits);
                    let lm = self.lane_mask(lane);
                    v = (v & !lm) | beat;
                }
            }
        }
        (v, x, ev)
    }

    /// Back-compat name of [`Memory::read_raw`].
    pub fn read(&self, bank: u32, row: u32, col: u32) -> (u16, u16) {
        self.read_raw(bank, row, col)
    }

    fn put(&mut self, bank: u32, row: u32, col: u32, v: u16, x: u16, pre_correct: bool) {
        let m = self.width_mask;
        let mut p = match self.pages.remove(&(bank, row)) {
            Some(p) => p,
            None => self.new_page(),
        };
        for lane in 0..self.lanes {
            let cw = self.cw_index(col, lane);
            if pre_correct && let Some(mut c) = p.chk[cw] {
                // the internal read of the read-modify-write corrects a single error of the stored word (4.35)
                let (mut d, known) = self.gather(&p, cw);
                if known && ecc::correct(&mut d, &mut c) != Outcome::Due {
                    self.scatter(&mut p, cw, d);
                    p.chk[cw] = Some(c);
                }
            }
        }
        p.v[col as usize] = v & m & !x;
        p.x[col as usize] = x & m;
        for lane in 0..self.lanes {
            let cw = self.cw_index(col, lane);
            let (d, known) = self.gather(&p, cw);
            p.chk[cw] = if known { Some(ecc::check_bits(d)) } else { None };
        }
        self.pages.insert((bank, row), p);
    }

    /// Write one beat (value, unknown mask): read-modify-write of its code word(s).
    pub fn write(&mut self, bank: u32, row: u32, col: u32, v: u16, x: u16) {
        self.put(bank, row, col, v, x, true);
    }

    /// Drop every page: all cells read unknown again.
    pub fn clear(&mut self) {
        self.pages.clear();
    }

    /// Backdoor write of one beat (no timing, no checks, no correction of the old contents): used by image loads.
    pub fn backdoor(&mut self, bank: u32, row: u32, col: u32, v: u16, x: u16) {
        self.put(bank, row, col, v, x, false);
    }

    /// Error injection: flip data bit `bit` of beat `col` in the array without touching the check bits (a cell upset).
    /// Returns false when the cell is unknown or the page does not exist.
    pub fn inject_data_flip(&mut self, bank: u32, row: u32, col: u32, bit: u32) -> bool {
        let Some(p) = self.pages.get_mut(&(bank, row)) else { return false };
        if p.x[col as usize] >> bit & 1 != 0 {
            return false;
        }
        p.v[col as usize] ^= 1 << bit;
        true
    }

    /// Like [`Memory::inject_data_flip`], but only into a protected code word (all cells known): used by armed faults, which must not
    /// disappear into a code word that is still being filled (its check bits are computed when it completes).
    pub fn inject_protected_flip(&mut self, bank: u32, row: u32, col: u32, bit: u32) -> bool {
        let lane = bit as usize / self.lane_bits;
        let cw = self.cw_index(col, lane);
        match self.pages.get(&(bank, row)) {
            Some(p) if p.chk.get(cw).copied().flatten().is_some() => self.inject_data_flip(bank, row, col, bit),
            _ => false,
        }
    }

    /// Error injection: flip check bit `bit` of code word `cw` of a row. Returns false when the code word is unprotected.
    pub fn inject_check_flip(&mut self, bank: u32, row: u32, cw: usize, bit: u32) -> bool {
        let Some(p) = self.pages.get_mut(&(bank, row)) else { return false };
        match p.chk.get_mut(cw) {
            Some(Some(c)) => {
                *c ^= 1 << bit;
                true
            }
            _ => false,
        }
    }

    /// ECS scrub of one code word (4.36.2): read the 128 + 8 bits, correct a single error and write the result back.
    /// A DUE is reported and left in the array; an unprotected code word is skipped.
    pub fn scrub(&mut self, bank: u32, row: u32, cw: usize) -> EccEvent {
        let Some(mut p) = self.pages.remove(&(bank, row)) else { return EccEvent::None };
        let mut ev = EccEvent::None;
        if let Some(mut c) = p.chk[cw] {
            let (mut d, known) = self.gather(&p, cw);
            if known {
                match ecc::correct(&mut d, &mut c) {
                    Outcome::Clean => {}
                    Outcome::Due => ev = EccEvent::Due,
                    o => {
                        self.scatter(&mut p, cw, d);
                        p.chk[cw] = Some(c);
                        ev = EccEvent::Corrected(o);
                    }
                }
            }
        }
        self.pages.insert((bank, row), p);
        ev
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
        keys.into_iter()
            .map(|k| {
                let p = &self.pages[&k];
                (k.0, k.1, p.v.clone(), p.x.clone())
            })
            .collect()
    }
}
