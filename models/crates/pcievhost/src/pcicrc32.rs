// SPDX-License-Identifier: GPL-3.0-or-later
//! C: pcicrc32.c (`PciCrc32`, `PciCrc16`). Port: group A1 (PORTING.md).
//!
//! The C file is the VPI/PLI glue of the `$pcicrc32` / `$pcicrc16` Verilog tasks: it fetches `Data`, `Crc` and `Bits` from
//! the task's argument list, runs the CRC loop, and writes `Crc` back. Only the CRC loops are ported; the argument
//! marshalling (`getArgs`, `updateArgs`, `vpi_handle`) has no meaning here, the caller passes and receives plain values.
//! `PciCrc` (the generic helper the engine uses, from `codec.c`) lives in [`crate::codec`] and is re-exported here.

pub use crate::codec::pci_crc;

/// `POLY`: the CRC-32 polynomial of `$pcicrc32`.
pub const POLY: u32 = 0x04c1_1db7;
/// `BIT31`.
pub const BIT31: u32 = 0x8000_0000;
/// `POLY16`: the CRC-16 polynomial of `$pcicrc16`.
pub const POLY16: u32 = 0x100b;
/// `BIT16`: the top bit of the 16-bit CRC (the C leaves the register unmasked).
pub const BIT16: u32 = 0x8000;

// C: pcicrc32.c:PciCrc32
/// `$pcicrc32`: shift `bits` bits of `data` (LSB first) into the 32-bit CRC `crc` and return the new CRC (C: `*Crc32`).
pub fn pci_crc32(data: u32, crc: u32, bits: i32) -> u32 {
    let mut crc = crc;
    let mut i = 0;
    // C: `for (i = 0; i < Bits; i++)`, `Data >> i` (shift counts are taken mod 32 as on the C target for i >= 32)
    while i < bits {
        let fb = (if crc & BIT31 != 0 { 1 } else { 0 }) ^ ((data.wrapping_shr(i as u32)) & 1);
        crc = (crc << 1) ^ (if fb != 0 { POLY } else { 0 });
        i += 1;
    }
    crc
}

// C: pcicrc32.c:PciCrc16
/// `$pcicrc16`: shift all 32 bits of `data` (LSB first) into the 16-bit CRC `crc` (the register is not masked to 16 bits, as
/// in C) and return the new CRC (C: `*Crc16`).
pub fn pci_crc16(data: u32, crc: u32) -> u32 {
    let mut crc = crc;
    for i in 0..32u32 {
        let fb = (if crc & BIT16 != 0 { 1 } else { 0 }) ^ ((data >> i) & 1);
        crc = (crc << 1) ^ (if fb != 0 { POLY16 } else { 0 });
    }
    crc
}
