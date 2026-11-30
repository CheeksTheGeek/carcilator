// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Sparse four-state byte memory shared by the SDRAM array and the NVM array (docs/design/lpddr2.md LP6).

use crate::config::Uninit;
use std::collections::HashMap;

const PAGE: usize = 4096;

struct Page {
    val: Box<[u8; PAGE]>,
    unk: Box<[u8; PAGE]>,
}

/// Byte-addressed sparse memory with an unknown plane. Never-written bytes read as `uninit`.
pub struct Memory {
    pages: HashMap<u64, Page>,
    pub uninit: Uninit,
}

impl Memory {
    pub fn new(uninit: Uninit) -> Memory {
        Memory { pages: HashMap::new(), uninit }
    }

    fn default_byte(&self) -> (u8, u8) {
        match self.uninit {
            Uninit::X => (0, 0xFF),
            Uninit::Zero => (0, 0),
            Uninit::Pattern(p) => (p, 0),
        }
    }

    /// (value, unknown mask) of the byte at `addr`.
    pub fn read(&self, addr: u64) -> (u8, u8) {
        match self.pages.get(&(addr / PAGE as u64)) {
            Some(p) => {
                let o = (addr % PAGE as u64) as usize;
                (p.val[o], p.unk[o])
            }
            None => self.default_byte(),
        }
    }

    fn page_mut(&mut self, idx: u64) -> &mut Page {
        let (dv, du) = match self.uninit {
            Uninit::X => (0, 0xFF),
            Uninit::Zero => (0, 0),
            Uninit::Pattern(p) => (p, 0),
        };
        self.pages.entry(idx).or_insert_with(|| Page { val: Box::new([dv; PAGE]), unk: Box::new([du; PAGE]) })
    }

    /// Write `val` where `unk` is clear (unknown bits stay unknown).
    pub fn write(&mut self, addr: u64, val: u8, unk: u8) {
        let p = self.page_mut(addr / PAGE as u64);
        let o = (addr % PAGE as u64) as usize;
        p.val[o] = val & !unk;
        p.unk[o] = unk;
    }

    /// Mark one byte unknown (data lost).
    pub fn lose(&mut self, addr: u64) {
        self.write(addr, 0, 0xFF);
    }

    /// Make every byte of the existing pages satisfying `pred(byte address)` unknown.
    pub fn lose_where(&mut self, mut pred: impl FnMut(u64) -> bool) {
        for (idx, p) in self.pages.iter_mut() {
            for o in 0..PAGE {
                if pred(idx * PAGE as u64 + o as u64) {
                    p.val[o] = 0;
                    p.unk[o] = 0xFF;
                }
            }
        }
    }

    /// Make everything unknown (Deep Power Down, MRW Reset of an SDRAM).
    pub fn lose_all(&mut self) {
        self.pages.clear();
        self.uninit = Uninit::X;
    }

    /// All bytes written so far as (address, value, unknown), sorted (backdoor dump).
    pub fn dump(&self) -> Vec<(u64, u8, u8)> {
        let mut v: Vec<(u64, u8, u8)> = Vec::new();
        for (idx, p) in &self.pages {
            for o in 0..PAGE {
                v.push((idx * PAGE as u64 + o as u64, p.val[o], p.unk[o]));
            }
        }
        v.sort();
        v
    }

    pub fn pages(&self) -> usize {
        self.pages.len()
    }
}
