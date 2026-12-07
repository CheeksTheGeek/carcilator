// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The bit-level layout of the 1024-byte image: [`Field`] rows (generated, `fieldtab.rs`), module kinds and bit helpers.

/// Size of the image (16 blocks of 64 bytes, Table 1).
pub const IMAGE_LEN: usize = 1024;
/// Size of one write-protection block.
pub const BLOCK_LEN: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A defined field.
    D,
    /// Reserved: coded as 0.
    R,
    /// Free data (supplier or end user).
    F,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Applies {
    /// Every module type.
    A,
    /// Solder down.
    S,
    /// CAMM2.
    C,
    /// SOCAMM2.
    O,
    /// A module type that has no annex in this revision.
    N,
}

/// One row of the field table: bits `hi..=lo` of each byte of `first..=last`.
#[derive(Clone, Copy, Debug)]
pub struct Field {
    pub first: u16,
    pub last: u16,
    pub hi: u8,
    pub lo: u8,
    pub id: &'static str,
    pub name: &'static str,
    pub kind: Kind,
    pub applies: Applies,
    pub cite: &'static str,
}

impl Field {
    pub fn mask(&self) -> u8 {
        (((1u16 << (self.hi - self.lo + 1)) - 1) << self.lo) as u8
    }
    pub fn bytes(&self) -> usize {
        usize::from(self.last - self.first + 1)
    }
}

/// The module type of an image, from key byte 3 bits 3~0 (the overlay selector).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ModuleKind {
    /// 0xB, Annex A.1.
    SolderDown,
    /// 0x8, Annex A.8.
    Camm2,
    /// 0x9, Annex A.9.
    Socamm2,
    /// Any other code: no annex is defined in this revision.
    Other(u8),
}

impl ModuleKind {
    pub fn from_code(c: u8) -> ModuleKind {
        match c & 15 {
            0xB => ModuleKind::SolderDown,
            0x8 => ModuleKind::Camm2,
            0x9 => ModuleKind::Socamm2,
            o => ModuleKind::Other(o),
        }
    }
    pub fn code(self) -> u8 {
        match self {
            ModuleKind::SolderDown => 0xB,
            ModuleKind::Camm2 => 0x8,
            ModuleKind::Socamm2 => 0x9,
            ModuleKind::Other(c) => c & 15,
        }
    }
    /// The three kinds with an annex.
    pub const DEFINED: [ModuleKind; 3] = [ModuleKind::SolderDown, ModuleKind::Camm2, ModuleKind::Socamm2];
    /// Does a field that applies to `a` exist in an image of this kind?
    pub fn has(self, a: Applies) -> bool {
        matches!(
            (a, self),
            (Applies::A, _)
                | (Applies::S, ModuleKind::SolderDown)
                | (Applies::C, ModuleKind::Camm2)
                | (Applies::O, ModuleKind::Socamm2)
                | (Applies::N, ModuleKind::Other(_))
        )
    }
}

pub use crate::fieldtab::FIELDS;

/// The row with this id.
pub fn field(id: &str) -> &'static Field {
    static MAP: std::sync::OnceLock<std::collections::HashMap<&'static str, &'static Field>> = std::sync::OnceLock::new();
    MAP.get_or_init(|| FIELDS.iter().map(|f| (f.id, f)).collect()).get(id).unwrap_or_else(|| panic!("spd: no field `{id}`"))
}

/// Read a single-byte field.
pub fn get8(buf: &[u8], f: &Field) -> u8 {
    (buf[usize::from(f.first)] & f.mask()) >> f.lo
}

/// Write a single-byte field (the other bits of the byte are kept; a value wider than the field is masked).
pub fn put8(buf: &mut [u8], f: &Field, v: u8) {
    let i = usize::from(f.first);
    buf[i] = (buf[i] & !f.mask()) | ((v << f.lo) & f.mask());
}
