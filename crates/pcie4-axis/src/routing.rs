// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! 16-bit Routing IDs of SR-IOV functions (PCIe Base 6.0, 9.2.1.2 "VF Discovery", Table 9-1 "VF Routing ID Algorithm").
//!
//! The pcie4 core numbers its functions with a **function offset** `f` from the Routing ID of function 0 (bus `B`, device 0, function 0):
//! the Routing ID of function `f` is `(B << 8) + f` in 16-bit arithmetic, "all arithmetic ... 16-bit unsigned dropping all carries" (Table 9-1).
//! `f` below 256 is the ARI function number on the captured bus; `f >= 256` is a VF on bus `B + f / 256` ("VFs may reside on different Bus
//! Number(s) than the associated PF ... First VF Offset ... 0100h", 9.2.1.2). The PG213 descriptors carry the function in 8 bits
//! (CQ `Target Function`, CC `Target Function` plus the 8-bit `Completer Bus` of the Completer ID form, RQ `Requester ID` 16 bits with
//! `Requester ID Enable`): a function offset of 256 or more is the byte of the descriptor plus a bus offset, [`split`] / [`join`].

/// Routing ID of function offset `f` given the device's base Routing ID (`bus << 8`): `(base + f) mod 2^16`.
pub fn routing_id(base: u16, f: u16) -> u16 {
    base.wrapping_add(f)
}

/// The function offset a Routing ID names for a device whose function 0 has Routing ID `base`: `(rid - base) mod 2^16`.
pub fn function_of(base: u16, rid: u16) -> u16 {
    rid.wrapping_sub(base)
}

/// Table 9-1: the Routing ID of VF `n` (1-based) of a PF with Routing ID `pf_rid`, `first_vf_offset` and `vf_stride`.
pub fn vf_routing_id(pf_rid: u16, first_vf_offset: u16, vf_stride: u16, n: u16) -> u16 {
    pf_rid.wrapping_add(first_vf_offset).wrapping_add(n.saturating_sub(1).wrapping_mul(vf_stride))
}

/// (bus offset, function byte) of a function offset: what a descriptor's `Completer Bus` / `Target Function` carry.
pub fn split(f: u16) -> (u8, u8) {
    ((f >> 8) as u8, f as u8)
}

/// Inverse of [`split`].
pub fn join(bus_off: u8, func: u8) -> u16 {
    u16::from(bus_off) << 8 | u16::from(func)
}

/// Bus numbers a device whose function offsets reach `last` consumes (1 for 0..=255, 9 for 2056 functions).
pub fn buses_used(last: u16) -> u16 {
    (last >> 8) + 1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_9_1_examples() {
        // 9.2.1.2 implementation note: First VF Offset 1, VF Stride 1: VF 1..255 on the captured bus, VF 256 on bus + 1, VF 512 on bus + 2
        let pf = 0x0100;
        assert_eq!(vf_routing_id(pf, 1, 1, 1), 0x0101);
        assert_eq!(vf_routing_id(pf, 1, 1, 255), 0x01ff);
        assert_eq!(vf_routing_id(pf, 1, 1, 256), 0x0200);
        assert_eq!(vf_routing_id(pf, 1, 1, 512), 0x0300);
        // "dropping all carries"
        assert_eq!(vf_routing_id(0xff00, 0x0100, 1, 1), 0x0000);
    }

    #[test]
    fn split_join_roundtrip() {
        for f in [0u16, 1, 255, 256, 257, 1023, 2055] {
            let (b, l) = split(f);
            assert_eq!(join(b, l), f);
            assert_eq!(function_of(0x0100, routing_id(0x0100, f)), f);
        }
        assert_eq!(buses_used(255), 1);
        assert_eq!(buses_used(2055), 9);
    }
}
