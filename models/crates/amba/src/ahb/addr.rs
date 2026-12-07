// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! AHB burst addresses, the 1KB rule, byte lanes for little-endian / BE8 / BE32, HPROT memory types (`docs/ref/ahb/transfers.md`).

use super::*;

/// Bytes per beat for `HSIZE`.
pub fn size_bytes(hsize: u8) -> u64 {
    1u64 << hsize.min(7)
}

/// Number of beats of a fixed-length burst; `None` for the undefined-length `INCR`.
pub fn beats(hburst: u8) -> Option<u32> {
    match hburst & 7 {
        SINGLE => Some(1),
        INCR => None,
        WRAP4 | INCR4 => Some(4),
        WRAP8 | INCR8 => Some(8),
        _ => Some(16),
    }
}

pub fn is_wrap(hburst: u8) -> bool {
    matches!(hburst & 7, WRAP4 | WRAP8 | WRAP16)
}

/// `INCR`, `INCR4`, `INCR8`, `INCR16` (the "incrementing bursts" of the 1KB rule; `SINGLE` is not one).
pub fn is_incr(hburst: u8) -> bool {
    matches!(hburst & 7, INCR | INCR4 | INCR8 | INCR16)
}

pub fn burst_name(hburst: u8) -> &'static str {
    ["SINGLE", "INCR", "WRAP4", "INCR4", "WRAP8", "INCR8", "WRAP16", "INCR16"][(hburst & 7) as usize]
}

/// The address of the beat after `addr` (C 3.2, 3.6): `addr + size`, wrapping at `beats x size` for WRAP bursts.
pub fn next_addr(addr: u64, hsize: u8, hburst: u8) -> u64 {
    let sz = size_bytes(hsize);
    let n = addr.wrapping_add(sz);
    if is_wrap(hburst) {
        let boundary = beats(hburst).expect("a WRAP burst has a fixed length") as u64 * sz;
        let base = addr & !(boundary - 1);
        base + (n & (boundary - 1))
    } else {
        n
    }
}

/// The `n` beat addresses of a burst starting at `start` (iterated through [`next_addr`]).
pub fn burst_addrs(start: u64, hsize: u8, hburst: u8, n: u32) -> Vec<u64> {
    let mut v = Vec::with_capacity(n as usize);
    let mut a = start;
    for _ in 0..n {
        v.push(a);
        a = next_addr(a, hsize, hburst);
    }
    v
}

/// Closed form of the WRAP address of beat `i` (cross-check of the iteration): `base + ((start + i x size) mod (beats x size))`.
pub fn wrap_addr_closed(start: u64, hsize: u8, hburst: u8, i: u32) -> u64 {
    let sz = size_bytes(hsize);
    let boundary = beats(hburst).expect("a WRAP burst has a fixed length") as u64 * sz;
    let base = start & !(boundary - 1);
    base + ((start + u64::from(i) * sz) & (boundary - 1))
}

/// True when `n` beats of `size` starting at `start` cross a 1KB boundary (C 3.6: an incrementing burst must not).
pub fn crosses_1k(start: u64, hsize: u8, n: u32) -> bool {
    let last = start + u64::from(n.max(1) - 1) * size_bytes(hsize) + size_bytes(hsize) - 1;
    start >> 10 != last >> 10
}

/// The most beats of `size` an incrementing burst starting at `addr` can have before the 1KB boundary.
pub fn beats_to_1k(addr: u64, hsize: u8) -> u32 {
    ((1024 - (addr & 1023)) / size_bytes(hsize)) as u32
}

/// The data bus lane that carries the byte at address `a` (C 6.2): little-endian and BE8 `a mod bus`; BE32 reverses the bytes of each word.
pub fn lane_of_byte(a: u64, bus: usize, e: Endian) -> usize {
    let off = (a % bus as u64) as usize;
    match e {
        Endian::Le | Endian::Be8 => off,
        Endian::Be32 if bus >= 4 => (off & !3) | (3 - (off & 3)),
        Endian::Be32 => off,
    }
}

/// The active byte lanes `(lowest, highest)` of an aligned transfer (C Tables 6-1 to 6-3).
pub fn lanes(addr: u64, hsize: u8, bus: usize, e: Endian) -> (usize, usize) {
    let sz = size_bytes(hsize).min(bus as u64);
    let lo = addr & !(sz - 1);
    let ls: Vec<usize> = (0..sz).map(|i| lane_of_byte(lo + i, bus, e)).collect();
    (*ls.iter().min().expect("a transfer covers at least one byte"), *ls.iter().max().expect("a transfer covers at least one byte"))
}

/// Bit mask of the active lanes.
pub fn lane_mask(addr: u64, hsize: u8, bus: usize, e: Endian) -> u128 {
    let (lo, hi) = lanes(addr, hsize, bus, e);
    ((1u128 << (hi + 1)) - 1) & !((1u128 << lo) - 1)
}

/// Memory type of HPROT[6:2] (C Table 3-7).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MemType {
    DeviceNE,
    DeviceE,
    NormalNonCacheable,
    NormalNonCacheableShareable,
    WriteThrough,
    WriteThroughShareable,
    WriteBack,
    WriteBackShareable,
}

/// The memory type of an HPROT value, `None` for a combination Table 3-7 does not permit.
pub fn mem_type(hprot: u8) -> Option<MemType> {
    let (b, m, l, a, s) = (hprot >> 2 & 1, hprot >> 3 & 1, hprot >> 4 & 1, hprot >> 5 & 1, hprot >> 6 & 1);
    match (m, l) {
        (0, _) => {
            // Device: Lookup, Allocate and Shareable must be zero
            if l == 0 && a == 0 && s == 0 { Some(if b == 1 { MemType::DeviceE } else { MemType::DeviceNE }) } else { None }
        }
        (1, 0) => {
            if a == 0 && b == 0 { Some(if s == 1 { MemType::NormalNonCacheableShareable } else { MemType::NormalNonCacheable }) } else { None }
        }
        _ => Some(match (b, s) {
            (0, 0) => MemType::WriteThrough,
            (0, _) => MemType::WriteThroughShareable,
            (_, 0) => MemType::WriteBack,
            (_, _) => MemType::WriteBackShareable,
        }),
    }
}

/// True when `hprot` is legal for the interface: with `Extended_Memory_Types` a Table 3-7 combination, otherwise only HPROT[3:0].
pub fn hprot_valid(hprot: u8, ext_mem: bool) -> bool {
    if ext_mem { hprot < 128 && mem_type(hprot).is_some() } else { hprot < 16 }
}

/// Table 3-8: the HPROT[6:0] a component with only HPROT[3:0] maps to (bits [3:2] select the memory type).
pub fn legacy_to_ext(hprot4: u8) -> u8 {
    let base = hprot4 & 3;
    match hprot4 >> 2 & 3 {
        0 => base,
        1 => base | 0x04,
        2 => base | 0x08 | 0x10 | 0x40,
        _ => base | 0x0c | 0x10 | 0x40,
    }
}
