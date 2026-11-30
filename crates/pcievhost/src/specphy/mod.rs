// SPDX-License-Identifier: GPL-3.0-or-later
//! Spec-correct physical layer for 8.0 / 16.0 / 32.0 GT/s (128b/130b) and 64.0 GT/s (1b/1b, PAM4, flit mode), written from the
//! PCI Express Base Specification 6.0 chapter 4.2 (see `docs/ref/pcie-phy/README.md` for the extraction and the KAT sources).
//!
//! This is an opt-in layer: the C-exact default path (`codec_gen3`, `framing_gen3`) is untouched. The lane-level interface is
//! PIPE shaped: per lane and symbol time a byte, with the 2-bit sync header presented on the first symbol of a block
//! ([`pins`]).

pub mod block;
pub mod flit;
pub mod os;
pub mod pam4;
pub mod scrambler;
pub mod stream;
pub mod tokens;

/// Pin encoding of the spec-mode lane interface (10 bits per lane and symbol time, like the legacy `LinkIn`/`LinkOut`): bits 7:0
/// the byte, bits 9:8 the sync header on the first byte of a block (`10b` Data, `01b` Ordered Set, `00b` = not a block start).
pub mod pins {
    /// Pack a byte and the sync header.
    pub fn pack(sync: u8, byte: u8) -> u16 {
        ((sync as u16 & 3) << 8) | byte as u16
    }

    /// Split a pin value.
    pub fn unpack(v: u16) -> (u8, u8) {
        (((v >> 8) & 3) as u8, v as u8)
    }
}
