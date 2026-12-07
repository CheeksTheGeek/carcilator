// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The AHB address helpers (`amba::ahb::addr`, shared by the AHB bridges, the interconnect and the checker) against independent restatements of the specification tables over their whole
//! input space (AHB C 3.2, 3.6, 6.2, Tables 3-7, 3-8, 6-1 .. 6-3), so that no operator or constant of them can move unnoticed.

use amba::ahb::addr::*;
use amba::ahb::{Endian, INCR, INCR4, INCR8, INCR16, SINGLE, WRAP4, WRAP8, WRAP16};

#[test]
fn sizes_and_burst_kinds() {
    for h in 0..=8u8 {
        assert_eq!(size_bytes(h), 1u64 << h.min(7), "{h}");
    }
    assert_eq!(size_bytes(7), 128);
    assert_eq!(size_bytes(8), 128);
    let names = ["SINGLE", "INCR", "WRAP4", "INCR4", "WRAP8", "INCR8", "WRAP16", "INCR16"];
    for b in 0..16u8 {
        assert_eq!(burst_name(b), names[(b & 7) as usize]);
    }
    for b in [SINGLE, INCR, WRAP4, INCR4, WRAP8, INCR8, WRAP16, INCR16] {
        let beats_ref = match b {
            SINGLE => Some(1),
            INCR => None,
            WRAP4 | INCR4 => Some(4),
            WRAP8 | INCR8 => Some(8),
            _ => Some(16),
        };
        assert_eq!(beats(b), beats_ref);
        assert_eq!(is_wrap(b), matches!(b, WRAP4 | WRAP8 | WRAP16));
        assert_eq!(is_incr(b), matches!(b, INCR | INCR4 | INCR8 | INCR16));
    }
}

#[test]
fn burst_addresses_wrap_at_the_burst_size() {
    for hsize in 0..=4u8 {
        let sz = 1u64 << hsize;
        for hburst in [SINGLE, INCR, WRAP4, INCR4, WRAP8, INCR8, WRAP16, INCR16] {
            for k in 0..40u64 {
                let start = 0x1230 + k * sz;
                if !start.is_multiple_of(sz) {
                    continue;
                }
                let n = beats(hburst).unwrap_or(5);
                let a = burst_addrs(start, hsize, hburst, n);
                assert_eq!(a.len(), n as usize);
                for (i, &x) in a.iter().enumerate() {
                    let want = if is_wrap(hburst) {
                        let total = u64::from(beats(hburst).unwrap()) * sz;
                        (start & !(total - 1)) + ((start - (start & !(total - 1)) + i as u64 * sz) % total)
                    } else {
                        start + i as u64 * sz
                    };
                    assert_eq!(x, want, "size {sz} burst {} start {start:#x} beat {i}", burst_name(hburst));
                    if is_wrap(hburst) {
                        assert_eq!(wrap_addr_closed(start, hsize, hburst, i as u32), want);
                    }
                }
            }
        }
    }
}

#[test]
fn the_1kb_rule() {
    for hsize in 0..=4u8 {
        let sz = 1u64 << hsize;
        for start in (0u64..2048).step_by(sz as usize) {
            for n in [0u32, 1, 2, 3, 4, 8, 16, 100] {
                let last = start + u64::from(n.max(1) - 1) * sz + sz - 1;
                assert_eq!(crosses_1k(start, hsize, n), start / 1024 != last / 1024, "{start} {sz} {n}");
            }
            let room = (1024 - start % 1024) / sz;
            assert_eq!(u64::from(beats_to_1k(start, hsize)), room);
        }
    }
}

fn lane_ref(a: u64, bus: usize, e: Endian) -> usize {
    let off = (a % bus as u64) as usize;
    match e {
        Endian::Be32 if bus >= 4 => off / 4 * 4 + (3 - off % 4),
        _ => off,
    }
}

#[test]
fn byte_lanes_of_every_endianness_and_size() {
    for bus in [1usize, 2, 4, 8, 16, 32] {
        for e in [Endian::Le, Endian::Be8, Endian::Be32] {
            for a in 0..64u64 {
                assert_eq!(lane_of_byte(a, bus, e), lane_ref(a, bus, e));
            }
            for hsize in 0..=5u8 {
                let sz = (1u64 << hsize).min(bus as u64);
                for addr in 0..64u64 {
                    let lo = addr & !(sz - 1);
                    let ls: Vec<usize> = (0..sz).map(|i| lane_ref(lo + i, bus, e)).collect();
                    let (l, h) = (*ls.iter().min().unwrap(), *ls.iter().max().unwrap());
                    assert_eq!(lanes(addr, hsize, bus, e), (l, h), "bus {bus} {e:?} addr {addr} size {hsize}");
                    let mut mask = 0u128;
                    for b in l..=h {
                        mask |= 1 << b;
                    }
                    assert_eq!(lane_mask(addr, hsize, bus, e), mask);
                }
            }
        }
    }
}

#[test]
fn hprot_memory_types_and_the_legacy_mapping() {
    use MemType::*;
    for p in 0..=255u8 {
        let (b, m, l, a, s) = ((p >> 2) & 1, (p >> 3) & 1, (p >> 4) & 1, (p >> 5) & 1, (p >> 6) & 1);
        let want = if m == 0 {
            (l == 0 && a == 0 && s == 0).then_some(if b == 1 { DeviceE } else { DeviceNE })
        } else if l == 0 {
            (a == 0 && b == 0).then_some(if s == 1 { NormalNonCacheableShareable } else { NormalNonCacheable })
        } else {
            Some(match (b, s) {
                (0, 0) => WriteThrough,
                (0, 1) => WriteThroughShareable,
                (1, 0) => WriteBack,
                _ => WriteBackShareable,
            })
        };
        assert_eq!(mem_type(p), want, "{p:#x}");
        assert_eq!(hprot_valid(p, true), p < 128 && want.is_some(), "{p:#x}");
        assert_eq!(hprot_valid(p, false), p < 16, "{p:#x}");
    }
    // Table 3-8: HPROT[3:2] select the memory type of a component with only HPROT[3:0]
    for h in 0..16u8 {
        let base = h & 3;
        let want = match h >> 2 {
            0 => base,
            1 => base | 0x04,
            2 => base | 0x08 | 0x10 | 0x40,
            _ => base | 0x0c | 0x10 | 0x40,
        };
        assert_eq!(legacy_to_ext(h), want);
        assert!(mem_type(legacy_to_ext(h)).is_some(), "{h:#x}");
    }
}
