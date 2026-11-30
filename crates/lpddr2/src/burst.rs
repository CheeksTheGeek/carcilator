// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Burst address sequences (JESD209-2F 3.5.1 Table 21) and the non-wrap restrictions (Table 22).

/// Column of beat `i` of a burst of length `bl` (4, 8, 16) starting at column `start` (C0 = bit 0, always 0).
/// `interleaved`: MR1 BT = 1 (BL8 only; BL4 is the same for both types, BL16 interleaved is not allowed). `wrap`: MR1 WC = 0.
pub fn column(start: u32, bl: u32, interleaved: bool, wrap: bool, i: u32) -> u32 {
    if !wrap {
        // no-wrap (BL4 only, Table 21): y, y+1, y+2, y+3
        return start + i;
    }
    let base = start & !(bl - 1);
    let off = if interleaved && bl == 8 { (start ^ i) & 7 } else { (start + i) & (bl - 1) };
    base | off
}

/// Sub-page size in columns for the no-wrap restriction of Table 22 (None for x32: only the page boundary applies).
pub fn subpage_cols(density_mb: u64, width_bits: u32) -> Option<u32> {
    if width_bits == 32 {
        return None;
    }
    Some(match density_mb {
        ..=64 => 0x80,
        65..=256 => 0x100,
        257..=2048 => 0x200,
        _ => 0x400,
    })
}

/// A no-wrap BL4 burst starting at `start` is legal when it crosses neither the page boundary (`page_cols` columns) nor a
/// sub-page boundary (Table 22: "not across full page boundary", "not across sub page boundary").
pub fn nowrap_legal(start: u32, page_cols: u32, subpage: Option<u32>) -> bool {
    let last = start + 3;
    if last / page_cols != start / page_cols {
        return false;
    }
    if let Some(s) = subpage
        && last / s != start / s
    {
        return false;
    }
    true
}
