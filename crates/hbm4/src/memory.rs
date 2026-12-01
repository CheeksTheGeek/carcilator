// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Sparse four-state memory (HD7): one 272-bit user word (256 data + 16 metadata bits) per pseudo channel access, plus injected bit faults.

use crate::config::Uninit;
use std::collections::BTreeMap;

pub const WORD_BITS: usize = 272;

/// A 272-bit four-state word: bits 0..255 data (beat k carries DQ[31:0] at bits 32k..32k+31), bits 256..271 metadata (beat k carries ECC[1:0] at 256 + 2k).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Word {
    pub v: [u64; 5],
    pub u: [u64; 5],
}

impl Word {
    pub fn x() -> Word {
        let mut w = Word { v: [0; 5], u: [u64::MAX; 5] };
        w.u[4] &= 0xffff;
        w
    }
    pub fn zero() -> Word {
        Word::default()
    }
    pub fn set_field(&mut self, lo: usize, n: usize, val: u64, unk: u64) {
        for i in 0..n {
            let (w, b) = ((lo + i) / 64, (lo + i) % 64);
            self.v[w] = (self.v[w] & !(1 << b)) | (((val >> i) & 1) << b);
            self.u[w] = (self.u[w] & !(1 << b)) | (((unk >> i) & 1) << b);
        }
    }
    pub fn field(&self, lo: usize, n: usize) -> (u64, u64) {
        let (mut v, mut u) = (0, 0);
        for i in 0..n {
            let (w, b) = ((lo + i) / 64, (lo + i) % 64);
            v |= ((self.v[w] >> b) & 1) << i;
            u |= ((self.u[w] >> b) & 1) << i;
        }
        (v, u)
    }
    pub fn has_x(&self) -> bool {
        self.u.iter().any(|x| *x != 0)
    }
    pub fn flip(&mut self, bit: usize) {
        self.v[bit / 64] ^= 1 << (bit % 64);
    }
    pub fn xor(&self, m: &[u64; 5]) -> Word {
        let mut w = *self;
        for (v, x) in w.v.iter_mut().zip(m) {
            *v ^= x;
        }
        w
    }
}

/// Key of a codeword: (pseudo channel, bank incl. SID, row, column).
pub type Addr = (u32, u32, u32, u32);

#[derive(Clone, Debug)]
pub struct Memory {
    pub words: BTreeMap<Addr, Word>,
    /// Injected bit-error masks (HD7): applied on reads, scrubbed by ECS.
    pub faults: BTreeMap<Addr, [u64; 5]>,
    pub uninit: Uninit,
}

impl Memory {
    pub fn new(uninit: Uninit) -> Memory {
        Memory { words: BTreeMap::new(), faults: BTreeMap::new(), uninit }
    }
    pub fn uninit_word(&self) -> Word {
        match self.uninit {
            Uninit::X => Word::x(),
            Uninit::Zero => Word::zero(),
            Uninit::Pattern(p) => {
                let mut w = Word::zero();
                for i in 0..17 {
                    w.set_field(16 * i, 16, p as u64, 0);
                }
                w
            }
        }
    }
    pub fn read(&self, a: Addr) -> Word {
        self.words.get(&a).copied().unwrap_or_else(|| self.uninit_word())
    }
    pub fn write(&mut self, a: Addr, w: Word) {
        self.words.insert(a, w);
        // a write re-encodes the codeword: stored faults of the old content are gone
        self.faults.remove(&a);
    }
    /// Drop everything stored in one row of a bank (a repaired row is replaced by an empty spare row).
    pub fn erase_row(&mut self, pc: u32, bank: u32, row: u32) {
        self.words.retain(|k, _| !(k.0 == pc && k.1 == bank && k.2 == row));
        self.faults.retain(|k, _| !(k.0 == pc && k.1 == bank && k.2 == row));
    }
    /// Backdoor: flip stored bit `bit` of codeword `a` (a fault the ECC engine sees on the next read / ECS).
    pub fn inject(&mut self, a: Addr, bit: usize) {
        assert!(bit < WORD_BITS);
        let m = self.faults.entry(a).or_insert([0; 5]);
        m[bit / 64] ^= 1 << (bit % 64);
        if m.iter().all(|x| *x == 0) {
            self.faults.remove(&a);
        }
    }
}

/// ECC severity of an error mask (HD7: 16-bit symbols over the 272 user bits).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Severity {
    Ne,
    Ces,
    Cem,
    Ue,
}

pub fn severity(mask: &[u64; 5]) -> Severity {
    let n: u32 = mask.iter().map(|x| x.count_ones()).sum();
    match n {
        0 => Severity::Ne,
        1 => Severity::Ces,
        _ => {
            let mut sym = None;
            for b in 0..WORD_BITS {
                if (mask[b / 64] >> (b % 64)) & 1 == 1 {
                    match sym {
                        None => sym = Some(b / 16),
                        Some(s) if s != b / 16 => return Severity::Ue,
                        _ => {}
                    }
                }
            }
            Severity::Cem
        }
    }
}
