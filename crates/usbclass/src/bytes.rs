// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Bounds-checked byte access for data seen on the bus: nothing in this crate indexes observed data with `[]` (the crate denies
//! `clippy::indexing_slicing`). A read past the end yields 0; every parser checks the length it needs first and reports a rule when
//! the data is too short, so the zero is never taken for a field.

/// A read-only view of a byte string.
#[derive(Clone, Copy, Debug)]
pub struct B<'a>(pub &'a [u8]);

impl<'a> B<'a> {
    pub fn len(&self) -> usize {
        self.0.len()
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    pub fn u8(&self, i: usize) -> u8 {
        self.0.get(i).copied().unwrap_or(0)
    }
    pub fn u16(&self, i: usize) -> u16 {
        u16::from(self.u8(i)) | (u16::from(self.u8(i + 1)) << 8)
    }
    pub fn u32(&self, i: usize) -> u32 {
        u32::from(self.u16(i)) | (u32::from(self.u16(i + 2)) << 16)
    }
    pub fn u64(&self, i: usize) -> u64 {
        u64::from(self.u32(i)) | (u64::from(self.u32(i + 4)) << 32)
    }
    /// `n` bytes from `i`, clamped to the data.
    pub fn sub(&self, i: usize, n: usize) -> B<'a> {
        let s = self.0.get(i..).unwrap_or(&[]);
        B(s.get(..n).unwrap_or(s))
    }
    pub fn from(&self, i: usize) -> B<'a> {
        B(self.0.get(i..).unwrap_or(&[]))
    }
    pub fn bytes(&self) -> &'a [u8] {
        self.0
    }
}

/// A deterministic byte stream for test data (xorshift64*): the seed shows in the data.
pub struct Prng(pub u64);

impl Prng {
    pub fn new(seed: u64) -> Prng {
        Prng(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1)
    }
    pub fn next_u64(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }
    pub fn below(&mut self, n: u64) -> u64 {
        if n == 0 { 0 } else { self.next_u64() % n }
    }
    /// Inclusive range.
    pub fn range(&mut self, lo: u64, hi: u64) -> u64 {
        lo + self.below(hi.saturating_sub(lo) + 1)
    }
    /// One element of `s` (the default of the type when `s` is empty).
    pub fn pick<T: Copy + Default>(&mut self, s: &[T]) -> T {
        let i = self.below(s.len() as u64) as usize;
        s.get(i).copied().unwrap_or_default()
    }
    pub fn bytes(&mut self, n: usize) -> Vec<u8> {
        (0..n).map(|_| (self.next_u64() >> 32) as u8).collect()
    }
}
