// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Burst order (JESD79-3F §3.4.2.1 Table 3 (p.25)).

/// Column offsets (within the 8-column group) of each read beat; `None` = high impedance ("T", BC4 beats 4-7).
/// `start` = CA[2:0], `interleave` = MR0 A3.
pub fn read_order(start: u32, interleave: bool, bc4: bool) -> [Option<u32>; 8] {
    let s = start & 7;
    let mut o = [None; 8];
    for (i, slot) in o.iter_mut().enumerate() {
        let i = i as u32;
        if bc4 && i >= 4 {
            break;
        }
        *slot = Some(if interleave {
            s ^ i
        } else {
            // Sequential: rotate within the 4-group starting at A1:A0; the second 4 beats visit the other group.
            let group = (s & 4) ^ (i & 4);
            group | ((s + i) & 3)
        });
    }
    o
}

/// Column offsets of each write beat (Table 3 BC4/BL8 write rows: A1:A0 ignored ("V"), BC4 half selected by A2,
/// BL8 start bits ignored). `None` = don't care beats of BC4.
pub fn write_order(start: u32, bc4: bool) -> [Option<u32>; 8] {
    let mut o = [None; 8];
    if bc4 {
        let half = start & 4;
        for (i, slot) in o.iter_mut().take(4).enumerate() {
            *slot = Some(half | i as u32);
        }
    } else {
        for (i, slot) in o.iter_mut().enumerate() {
            *slot = Some(i as u32);
        }
    }
    o
}
