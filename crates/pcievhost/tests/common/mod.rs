// SPDX-License-Identifier: GPL-3.0-or-later
//! Deterministic pseudo-random inputs shared by the differential tests (splitmix64; no external crates). The inputs are
//! fed identically to the C and the Rust code, so the generator itself is arbitrary.
#![allow(dead_code)]

/// splitmix64 generator.
pub struct Rng(pub u64);

impl Rng {
    pub fn new(seed: u64) -> Rng {
        Rng(seed)
    }

    pub fn u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    pub fn next(&mut self) -> u64 {
        self.u64()
    }

    pub fn u32(&mut self) -> u32 {
        (self.u64() >> 32) as u32
    }

    pub fn i32(&mut self) -> i32 {
        self.u32() as i32
    }

    pub fn byte(&mut self) -> u8 {
        (self.u64() >> 56) as u8
    }

    /// Uniform in `0..n` (n > 0).
    pub fn below(&mut self, n: u32) -> u32 {
        ((self.u64() >> 32) % u64::from(n)) as u32
    }

    /// Uniform in `lo..hi` (hi exclusive).
    pub fn range(&mut self, lo: i32, hi: i32) -> i32 {
        lo + (self.u64() % ((hi - lo) as u64)) as i32
    }

    /// True with probability `num / den`.
    pub fn chance(&mut self, num: u64, den: u64) -> bool {
        self.u64() % den < num
    }

    /// One of `items`.
    pub fn pick<T: Copy>(&mut self, items: &[T]) -> T {
        items[(self.u64() % items.len() as u64) as usize]
    }
}

/// Gen8 (TS data-rate id 0x37) is defined by this model only: the C reference decodes it as an unknown encoding (Gen1), so
/// the differential tests against C skip every rate whose id bits are 0x37 (docs/design/pcie-gen8.md, "C reference").
#[allow(dead_code)]
pub fn is_gen8_rate(r: i32) -> bool {
    r & 0x3f == 0x37
}
