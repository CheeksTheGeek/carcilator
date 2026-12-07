// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The register blocks of UCIe 4.0 chapter 9 that are reachable over the sideband (7.1.2.1): the UCIe Link DVSEC (block 0, configuration accesses), the D2D/PHY Register Block
//! (block 1, memory accesses with locator 0, 8 KB: the D2D Adapter registers at 0 .. FFFh, the PHY registers at 1000h ..) and the Test/Compliance Register Block (block 2, memory accesses
//! with locator 1 = address bits 23:20, 8 KB, 9.5.4). The field table `regs_table` is generated from the text of 9.5.1 and 9.5.3
//! by `tools/ucie/gen_regs.py`; this module gives it the access semantics of the attributes: RW bits store what is written, RW1C bits clear on a write of 1, RO bits read their
//! default (0 where the text gives none: "defined here"), reserved bits read 0 and ignore writes, a dword that no field covers reads 0.

use crate::regs_table::{Attr, FIELDS};
use std::collections::BTreeMap;
use std::sync::OnceLock;

/// Size of the D2D/PHY Register Block (9.5.3: "These registers occupy 8 KB").
pub const BLOCK1_BYTES: u32 = 0x2000;
/// Size of the Test/Compliance Register Block (9.5.4: "8 KB": the D2D Adapter registers in the first 4 KB, the PHY registers in the second).
pub const BLOCK2_BYTES: u32 = 0x2000;
/// Size of the window of the UCIe Link DVSEC the model serves over configuration accesses (defined here: the DVSEC registers of 9.5.1 end below 40h; the window is 256 bytes).
pub const BLOCK0_BYTES: u32 = 0x100;

/// What the fields say about one dword.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Dw {
    /// Reset value of the bits that are not reserved.
    pub reset: u32,
    /// Read / write bits and write-1-to-clear bits.
    pub rw: u32,
    pub w1c: u32,
    /// Bits covered by a field of any attribute (including reserved ones).
    pub def: u32,
    /// Reserved bits (RsvdP / RsvdZ).
    pub rsvd: u32,
}

fn table() -> &'static BTreeMap<(u8, u32), Dw> {
    static T: OnceLock<BTreeMap<(u8, u32), Dw>> = OnceLock::new();
    T.get_or_init(|| {
        let mut m: BTreeMap<(u8, u32), Dw> = BTreeMap::new();
        for f in FIELDS {
            for b in f.lo..=f.hi.min(127) {
                let ab = f.off * 8 + b;
                let e = m.entry((f.blk, (ab / 32) * 4)).or_default();
                let bit = 1u32 << (ab % 32);
                e.def |= bit;
                match f.attr {
                    Attr::Rw => e.rw |= bit,
                    Attr::W1c => e.w1c |= bit,
                    Attr::Rsvd => e.rsvd |= bit,
                    Attr::Ro => {}
                }
                if f.attr != Attr::Rsvd && b - f.lo < 64 && (f.default >> (b - f.lo)) & 1 == 1 {
                    e.reset |= bit;
                }
            }
        }
        m
    })
}

/// The field masks of the dword at byte offset `off` of block `blk` (`None` when no field covers it).
pub fn dword(blk: u8, off: u32) -> Option<Dw> {
    table().get(&(blk, off & !3)).copied()
}

/// Is the (blk, off) dword inside the block the model serves?
pub fn in_block(blk: u8, off: u32) -> bool {
    off < match blk {
        0 => BLOCK0_BYTES,
        1 => BLOCK1_BYTES,
        _ => BLOCK2_BYTES,
    }
}

/// The state of the register bits of one die.
#[derive(Clone, Debug, Default)]
pub struct RegFile {
    v: BTreeMap<(u8, u32), u32>,
    /// Values of read-only bits the hardware drives (status registers of the Test/Compliance Register Block).
    ro: BTreeMap<(u8, u32), u32>,
}

impl RegFile {
    pub fn new() -> RegFile {
        RegFile::default()
    }

    /// Read the dword at byte offset `off` (a multiple of 4) of block `blk`.
    pub fn read(&self, blk: u8, off: u32) -> u32 {
        let Some(d) = dword(blk, off) else { return 0 };
        let stored = self.v.get(&(blk, off)).copied().unwrap_or(d.reset);
        let live = d.rw | d.w1c;
        let ro_bits = !live & !d.rsvd & d.def;
        let hw = self.ro.get(&(blk, off)).copied().unwrap_or(0);
        (stored & live) | (d.reset & !live & !d.rsvd) | (hw & ro_bits)
    }

    /// The dword has been written (by software or by the harness in place of it): until then "default is same as the capability" applies to the Link Control enables (9.5.1.5).
    pub fn written(&self, blk: u8, off: u32) -> Option<u32> {
        self.v.get(&(blk, off)).copied()
    }

    /// The hardware drives read-only bits: the bits of `mask` (read-only ones only) read `val`.
    pub fn hw_ro(&mut self, blk: u8, off: u32, mask: u32, val: u32) {
        let e = self.ro.entry((blk, off)).or_insert(0);
        *e = (*e & !mask) | (val & mask);
    }

    /// A write by the hardware (a mailbox completion): the bits of `mask` take `val` whatever their attribute.
    pub fn hw_write(&mut self, blk: u8, off: u32, mask: u32, val: u32) {
        let cur = self.read(blk, off);
        self.v.insert((blk, off), (cur & !mask) | (val & mask));
    }

    /// Write the bytes of `data` selected by the byte enables `be` (bit k: byte k).
    pub fn write(&mut self, blk: u8, off: u32, data: u32, be: u8) {
        let Some(d) = dword(blk, off) else { return };
        let mut mask = 0u32;
        for b in 0..4 {
            if be >> b & 1 != 0 {
                mask |= 0xff << (8 * b);
            }
        }
        let cur = self.read(blk, off);
        let new = (cur & !(d.rw & mask)) | (data & d.rw & mask);
        let new = new & !(d.w1c & mask & data);
        self.v.insert((blk, off), new);
    }
}
