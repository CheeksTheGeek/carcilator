// SPDX-License-Identifier: GPL-3.0-or-later
//! What the PIPE PHY model puts on and takes from the serial line during one symbol time: the line abstraction of `usb3-pipe` (idle, LFPS, 8b/10b code groups, Gen 2 symbols of a
//! 128b/132b block stream, unencoded compliance patterns). Written for this crate; the proprietary `usb3-pipe-carc` converts it to and from its own link-layer type.

/// One symbol of a 128b/132b block stream (USB 3.2 6.3.2): the byte and whether it is a symbol of a control block's payload (`k`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sym {
    pub d: u8,
    pub k: bool,
}

/// What is on the line during one symbol time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineItem {
    Idle,
    Lfps,
    /// A 10-bit code group (Gen 1).
    Code(u16),
    /// Gen 2: one symbol of a 128b/132b block stream.
    Sym2(Sym),
    /// Gen 1x2: the code groups of lane 0 and lane 1 of one lane tick.
    Code2([u16; 2]),
    /// An LFPS burst on lane 1 only, and on both lanes.
    Lfps1,
    LfpsBoth,
    /// Gen 2x2: one symbol of each lane's block stream in one lane tick.
    Sym22(Sym, Sym),
    /// Gen 2x2: one lane carries a symbol, the other is in electrical idle.
    Sym22One(u8, Sym),
    /// Gen 2 compliance patterns CP10..CP16 ("not 128b132b encoded", Table 6-14): one symbol time of the unencoded pattern `n`.
    Pat(u8),
    /// The bits of one symbol time of the unencoded pattern CP`n` (8 or 9 of them, the first on the line in bit 0): `(n, bits, count)`.
    PatBits(u8, u16, u8),
    /// Gen 2x2: the two lanes' unencoded patterns of one symbol time, each as `PatBits`.
    PatBits22([(u8, u16, u8); 2]),
}
