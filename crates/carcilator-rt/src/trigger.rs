// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Trigger vectors.
//!
//! Mirrors `VlTriggerVec` (`include/verilated_types.h` in Verilator 5.032, lines 167-211;
//! the 5.053 reference tree emits the same shape from `V3SchedTrigger.cpp`): a bit set
//! stored in 64-bit words. The const parameter `W` is the number of 64-bit words
//! (`VlTriggerVec<N>` has `roundUpToMultipleOf<64>(N) / 64` words), because stable Rust
//! cannot compute an array length from a second const parameter.

/// A fixed-size set of trigger flags, `W * 64` bits wide.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(C, align(16))]
pub struct TriggerVec<const W: usize> {
    flags: [u64; W],
}

impl<const W: usize> Default for TriggerVec<W> {
    #[inline]
    fn default() -> Self {
        Self::new()
    }
}

impl<const W: usize> TriggerVec<W> {
    /// Number of words needed for `bits` trigger flags.
    pub const fn words_for(bits: usize) -> usize {
        bits.div_ceil(64)
    }

    /// All flags false (`VlTriggerVec()` calls `clear()`).
    #[inline]
    pub const fn new() -> Self {
        Self { flags: [0; W] }
    }

    /// Set all elements to false.
    #[inline]
    pub fn clear(&mut self) {
        self.flags = [0; W];
    }

    /// Word at `word_index`.
    #[inline]
    pub fn word(&self, word_index: usize) -> u64 {
        self.flags[word_index]
    }

    /// Set the flag at `index` to `value`.
    #[inline]
    pub fn set(&mut self, index: usize, value: bool) {
        let w = &mut self.flags[index / 64];
        let bit = index % 64;
        *w &= !(1u64 << bit);
        *w |= u64::from(value) << bit;
    }

    /// Read the flag at `index`.
    #[inline]
    pub fn get(&self, index: usize) -> bool {
        (self.flags[index / 64] >> (index % 64)) & 1 != 0
    }

    /// True iff at least one element is set.
    #[inline]
    pub fn any(&self) -> bool {
        let mut i = 0;
        while i < W {
            if self.flags[i] != 0 {
                return true;
            }
            i += 1;
        }
        false
    }

    /// Set all elements true in `self` that are set in `other` (`thisOr`).
    #[inline]
    pub fn this_or(&mut self, other: &Self) {
        for i in 0..W {
            self.flags[i] |= other.flags[i];
        }
    }

    /// Set elements of `self` to `a & !b` element-wise (`andNot`).
    #[inline]
    pub fn and_not(&mut self, a: &Self, b: &Self) {
        for i in 0..W {
            self.flags[i] = a.flags[i] & !b.flags[i];
        }
    }
}
