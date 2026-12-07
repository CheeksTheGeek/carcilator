// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Burst order (JESD209B §3.2.1.1 Table 4): the offsets of the accesses inside the BL-aligned block.

/// Offsets (within the block of `bl` columns) of the `bl` accesses of a burst that starts at column offset `start`:
/// sequential: (start + i) mod bl; interleaved: start XOR i. `bl` is 2, 4, 8 or 16.
pub fn order(bl: u32, start: u32, interleave: bool) -> Vec<u32> {
    debug_assert!(matches!(bl, 2 | 4 | 8 | 16));
    let s = start & (bl - 1);
    (0..bl).map(|i| if interleave { s ^ i } else { (s + i) % bl }).collect()
}
