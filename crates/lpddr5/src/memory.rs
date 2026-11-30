// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Sparse four-state memory: one entry per (bank, row, 16-UI block); never written locations read X (or the configured pattern).

use crate::pins::Bits;
use crate::timing::Uninit;
use std::collections::HashMap;

/// One BL16 block: 16 UI x 16 bits (value and unknown planes).
pub type Block = [(u16, u16); 16];

#[derive(Clone, Debug, Default)]
pub struct Memory {
    blocks: HashMap<(u8, u32, u32), Block>,
    uninit: Option<Uninit>,
}

impl Memory {
    pub fn new(u: Uninit) -> Memory {
        Memory { blocks: HashMap::new(), uninit: Some(u) }
    }
    fn fill(&self) -> (u16, u16) {
        match self.uninit.unwrap_or(Uninit::X) {
            Uninit::X => (0, 0xffff),
            Uninit::Zero => (0, 0),
            Uninit::Pattern(p) => (p, 0),
        }
    }
    pub fn read(&self, bank: u8, row: u32, blk: u32, ui: usize) -> Bits {
        let f = self.fill();
        let (v, u) = self.blocks.get(&(bank, row, blk)).map_or(f, |b| b[ui]);
        Bits::new(v as u32, u as u32)
    }
    /// Write 16 bits at one UI; `lane_mask` selects bytes (bit0 = DQ[7:0], bit1 = DQ[15:8]).
    pub fn write(&mut self, bank: u8, row: u32, blk: u32, ui: usize, v: Bits, lane_mask: u8) {
        let f = self.fill();
        let e = self.blocks.entry((bank, row, blk)).or_insert([f; 16]);
        let mut m = 0u16;
        if lane_mask & 1 != 0 {
            m |= 0x00ff;
        }
        if lane_mask & 2 != 0 {
            m |= 0xff00;
        }
        e[ui].0 = (e[ui].0 & !m) | (v.val as u16 & m);
        e[ui].1 = (e[ui].1 & !m) | (v.unk as u16 & m);
    }
    /// Corrupt a whole block with X (an access that violated a timing rule has no defined data).
    pub fn poison(&mut self, bank: u8, row: u32, blk: u32) {
        self.blocks.insert((bank, row, blk), [(0, 0xffff); 16]);
    }
    pub fn clear(&mut self) {
        self.blocks.clear();
    }
    pub fn len(&self) -> usize {
        self.blocks.len()
    }
    pub fn is_empty(&self) -> bool {
        self.blocks.is_empty()
    }
}
