// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Sparse four-state array: one 32-byte column of one row of one bank of one sub-channel, with its two system-meta bytes.

use crate::config::Uninit;
use std::collections::HashMap;

/// Address of a 32-byte column.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Addr {
    pub sc: u8,
    pub bank: u8,
    pub row: u32,
    pub col: u8,
}

/// A stored column: payload, meta, and masks of unknown (X) bits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Col {
    pub data: [u8; 32],
    pub unk: [u8; 32],
    pub meta: u16,
    pub meta_unk: u16,
}

#[derive(Debug, Default)]
pub struct Memory {
    cols: HashMap<Addr, Col>,
    pub uninit: Option<Uninit>,
}

impl Memory {
    pub fn new(uninit: Uninit) -> Memory {
        Memory { cols: HashMap::new(), uninit: Some(uninit) }
    }
    fn blank(&self) -> Col {
        match self.uninit.unwrap_or(Uninit::X) {
            Uninit::X => Col { data: [0; 32], unk: [0xff; 32], meta: 0, meta_unk: 0xffff },
            Uninit::Zero => Col { data: [0; 32], unk: [0; 32], meta: 0, meta_unk: 0 },
            Uninit::Pattern(p) => Col { data: [p; 32], unk: [0; 32], meta: u16::from(p) * 0x0101, meta_unk: 0 },
        }
    }
    pub fn read(&self, a: Addr) -> Col {
        self.cols.get(&a).copied().unwrap_or_else(|| self.blank())
    }
    pub fn write(&mut self, a: Addr, c: Col) {
        self.cols.insert(a, c);
    }
    /// Mark a column as unknown (a write that violated its timing has no defined result).
    pub fn poison(&mut self, a: Addr) {
        self.cols.insert(a, Col { data: [0; 32], unk: [0xff; 32], meta: 0, meta_unk: 0xffff });
    }
    pub fn len(&self) -> usize {
        self.cols.len()
    }
    pub fn is_empty(&self) -> bool {
        self.cols.is_empty()
    }
}
