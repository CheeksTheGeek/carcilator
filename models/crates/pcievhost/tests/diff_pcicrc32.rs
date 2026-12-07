// SPDX-License-Identifier: GPL-3.0-or-later
//! Differential test (G2) of `pcicrc32` (and `codec::pci_crc`) against the C `PciCrc`.
//!
//! The C `PciCrc32`/`PciCrc16` of pcicrc32.c are VPI/PLI tasks that read their arguments through `getArgs`, which the
//! reference library stubs out, so they cannot be called with values. Their loops are literally `PciCrc` with the fixed
//! parameters `(poly 0x04c11db7, 32 bit)` and `(poly 0x100b, 16 bit, 32 data bits)`: the Rust ports are compared against
//! the C `PciCrc` called with those parameters (a differential test of the identical loop body).

mod common;
use common::Rng;
use pcievhost::codec::pci_crc;
use pcievhost::pcicrc32::{pci_crc16, pci_crc32};
use pcievhost_cref::codec::PciCrc;

fn c_crc(data: u32, crc: u32, bits: u32, poly: u32, size: u32) -> u32 {
    unsafe { PciCrc(data, crc, bits, poly, size) }
}

#[test]
fn pci_crc32_matches_c_over_random_data_crc_and_bits() {
    let mut r = Rng::new(0x32);
    for _ in 0..50_000 {
        let (data, crc, bits) = (r.u32(), r.u32(), r.below(33));
        assert_eq!(pci_crc32(data, crc, bits as i32), c_crc(data, crc, bits, 0x04c1_1db7, 32), "{data:x} {crc:x} {bits}");
    }
}

#[test]
fn pci_crc16_matches_c_over_random_data_and_crc() {
    let mut r = Rng::new(0x16);
    for _ in 0..50_000 {
        let (data, crc) = (r.u32(), r.u32());
        assert_eq!(pci_crc16(data, crc), c_crc(data, crc, 32, 0x100b, 16), "{data:x} {crc:x}");
    }
}

#[test]
fn pci_crc_matches_c_over_random_poly_and_size() {
    let mut r = Rng::new(0xC0DE);
    for _ in 0..100_000 {
        let (data, crc, poly) = (r.u32(), r.u32(), r.u32());
        let size = 1 + r.below(32);
        let bits = r.below(33);
        assert_eq!(pci_crc(data, crc, bits, poly, size), c_crc(data, crc, bits, poly, size), "{data:x} {crc:x} {bits} {poly:x} {size}");
    }
}

#[test]
fn pci_crc_engine_usage_matches_c() {
    // The two call shapes of pcie_utils.c: 8 data bits with the TLP and DLLP polynomials, chained over a packet.
    let mut r = Rng::new(0x71B);
    for _ in 0..2000 {
        let n = 1 + r.below(64) as usize;
        let (mut a32, mut c32, mut a16, mut c16) = (0xffff_ffffu32, 0xffff_ffffu32, 0xffffu32, 0xffffu32);
        for _ in 0..n {
            let d = r.byte() as u32;
            a32 = pci_crc(d, a32, 8, 0x04c1_1db7, 32);
            c32 = c_crc(d, c32, 8, 0x04c1_1db7, 32);
            a16 = pci_crc(d, a16, 8, 0x100b, 16);
            c16 = c_crc(d, c16, 8, 0x100b, 16);
        }
        assert_eq!((a32, a16), (c32, c16));
    }
}
