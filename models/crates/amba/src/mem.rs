// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Sparse byte memory (4 KB pages, unwritten bytes read as zero).

use std::collections::HashMap;

#[derive(Clone, Debug, Default)]
pub struct Memory {
    pages: HashMap<u64, Box<[u8; 4096]>>,
}

impl Memory {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn read_byte(&self, addr: u64) -> u8 {
        self.pages.get(&(addr >> 12)).map_or(0, |p| p[(addr & 0xfff) as usize])
    }
    pub fn write_byte(&mut self, addr: u64, v: u8) {
        self.pages.entry(addr >> 12).or_insert_with(|| Box::new([0; 4096]))[(addr & 0xfff) as usize] = v;
    }
    pub fn read(&self, addr: u64, n: usize) -> Vec<u8> {
        (0..n as u64).map(|i| self.read_byte(addr.wrapping_add(i))).collect()
    }
    pub fn write(&mut self, addr: u64, data: &[u8]) {
        for (i, &b) in data.iter().enumerate() {
            self.write_byte(addr.wrapping_add(i as u64), b);
        }
    }
    /// Number of 4 KB pages touched.
    pub fn pages(&self) -> usize {
        self.pages.len()
    }
}
