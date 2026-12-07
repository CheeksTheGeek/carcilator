// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Known-answer tests for the AHB address arithmetic: burst addresses (spec figures and closed form), the 1KB rule, the byte lanes
//! of C Tables 6-1 / 6-2 / 6-3, the HPROT memory types of Table 3-7 and the legacy mapping of Table 3-8.

use amba::ahb::addr::*;
use amba::ahb::*;

#[test]
fn spec_figure_examples() {
    // C Figure 3-8: WRAP4 of words from 0x38
    assert_eq!(burst_addrs(0x38, 2, WRAP4, 4), [0x38, 0x3c, 0x30, 0x34]);
    // C Figure 3-9: INCR4 of words from 0x38 does not wrap
    assert_eq!(burst_addrs(0x38, 2, INCR4, 4), [0x38, 0x3c, 0x40, 0x44]);
    // C Figure 3-10: WRAP8 of words from 0x34
    assert_eq!(burst_addrs(0x34, 2, WRAP8, 8), [0x34, 0x38, 0x3c, 0x20, 0x24, 0x28, 0x2c, 0x30]);
    // C Figure 3-11: INCR8 of halfwords from 0x34
    assert_eq!(burst_addrs(0x34, 1, INCR8, 8), [0x34, 0x36, 0x38, 0x3a, 0x3c, 0x3e, 0x40, 0x42]);
    // C Figure 3-12: undefined-length bursts
    assert_eq!(burst_addrs(0x20, 1, INCR, 2), [0x20, 0x22]);
    assert_eq!(burst_addrs(0x5c, 2, INCR, 3), [0x5c, 0x60, 0x64]);
    // C 3.6: "a four-beat wrapping burst of word accesses wraps at 16-byte boundaries"
    assert_eq!(burst_addrs(0x34, 2, WRAP4, 4), [0x34, 0x38, 0x3c, 0x30]);
}

#[test]
fn wrap_iteration_equals_closed_form_and_stays_in_the_container() {
    for kind in [WRAP4, WRAP8, WRAP16] {
        let n = beats(kind).unwrap();
        for size in 0..=6u8 {
            let sz = size_bytes(size);
            for k in 0..(4 * u64::from(n)) {
                let start = 0x1000 + k * sz;
                let it = burst_addrs(start, size, kind, n);
                let boundary = u64::from(n) * sz;
                for (i, &a) in it.iter().enumerate() {
                    assert_eq!(a, wrap_addr_closed(start, size, kind, i as u32), "{} size {size} start {start:#x} beat {i}", burst_name(kind));
                    assert_eq!(a & !(boundary - 1), start & !(boundary - 1), "left the {boundary}-byte container");
                }
                let mut sorted = it.clone();
                sorted.sort();
                sorted.dedup();
                assert_eq!(sorted.len(), n as usize, "wrap visits every beat of the container once");
            }
        }
    }
}

#[test]
fn incr_addresses_and_beat_counts() {
    assert_eq!([SINGLE, INCR, WRAP4, INCR4, WRAP8, INCR8, WRAP16, INCR16].map(beats), [Some(1), None, Some(4), Some(4), Some(8), Some(8), Some(16), Some(16)]);
    assert_eq!(burst_addrs(0x100, 3, INCR16, 16).last(), Some(&(0x100 + 15 * 8)));
    assert!(is_wrap(WRAP8) && !is_wrap(INCR8) && is_incr(INCR) && is_incr(INCR16) && !is_incr(SINGLE) && !is_incr(WRAP4));
}

#[test]
fn the_1kb_rule() {
    // a burst may end exactly at the boundary but not cross it
    assert!(!crosses_1k(0x3f0, 2, 4));
    assert!(crosses_1k(0x3f4, 2, 4));
    assert!(crosses_1k(0x3f8, 2, 4));
    assert!(!crosses_1k(0x3fc, 2, 1));
    assert!(crosses_1k(0x3fc, 2, 2));
    assert!(!crosses_1k(0x400, 2, 16));
    assert!(!crosses_1k(0x3c0, 2, 16) && crosses_1k(0x3c4, 2, 16));
    assert!(!crosses_1k(0x380, 3, 16) && crosses_1k(0x388, 3, 16));
    assert_eq!(beats_to_1k(0x3fc, 2), 1);
    assert_eq!(beats_to_1k(0x400, 2), 256);
    assert_eq!(beats_to_1k(0x3f9, 0), 7);
    for size in 0..=6u8 {
        for k in 0..1024u64 / size_bytes(size) {
            let a = 0x2000 + k * size_bytes(size);
            let room = beats_to_1k(a, size);
            assert!(!crosses_1k(a, size, room));
            assert!(room >= 1 && (a + u64::from(room) * size_bytes(size)).is_multiple_of(1024));
            assert!(crosses_1k(a, size, room + 1));
        }
    }
}

fn lane_set(addr: u64, size: u8, e: Endian) -> (usize, usize) {
    lanes(addr, size, 4, e)
}

#[test]
fn lanes_table_6_1_little_endian_and_6_2_be8() {
    for e in [Endian::Le, Endian::Be8] {
        assert_eq!(lane_set(0, 2, e), (0, 3));
        assert_eq!(lane_set(0, 1, e), (0, 1));
        assert_eq!(lane_set(2, 1, e), (2, 3));
        for b in 0..4 {
            assert_eq!(lane_set(b, 0, e), (b as usize, b as usize));
        }
    }
}

#[test]
fn lanes_table_6_3_be32() {
    let e = Endian::Be32;
    assert_eq!(lane_set(0, 2, e), (0, 3));
    assert_eq!(lane_set(0, 1, e), (2, 3));
    assert_eq!(lane_set(2, 1, e), (0, 1));
    assert_eq!([0, 1, 2, 3].map(|b| lane_set(b, 0, e).0), [3, 2, 1, 0]);
    // the C 6.2.3 equation on a 64-bit bus: lane = Word_Offset + 3 - Byte_Offset
    for a in 0..8u64 {
        let word_off = (a % 8) / 4 * 4;
        let byte_off = a % 8 - word_off;
        assert_eq!(lane_of_byte(a, 8, e) as u64, word_off + 3 - byte_off);
    }
    // a doubleword uses every lane of a 64-bit bus
    assert_eq!(lanes(0, 3, 8, e), (0, 7));
    assert_eq!(lane_mask(4, 1, 8, Endian::Le), 0b0011_0000);
    assert_eq!(lane_mask(4, 1, 8, e), 0b1100_0000, "halfword at offset 4: the most significant halfword of the upper word, lanes 7..6");
}

#[test]
fn little_endian_equation() {
    // Byte_Lane = Address - INT(Address / Data_bus_Bytes) x Data_Bus_Bytes
    for bus in [4usize, 8, 16] {
        for a in 0..64u64 {
            assert_eq!(lane_of_byte(a, bus, Endian::Le), (a - (a / bus as u64) * bus as u64) as usize);
        }
    }
}

#[test]
fn memory_types_table_3_7() {
    use MemType::*;
    assert_eq!(mem_type(0b0000000), Some(DeviceNE));
    assert_eq!(mem_type(0b0000100), Some(DeviceE));
    assert_eq!(mem_type(0b0001000), Some(NormalNonCacheable));
    assert_eq!(mem_type(0b1001000), Some(NormalNonCacheableShareable));
    for a in [0, 1] {
        let a = a << 5;
        assert_eq!(mem_type(a | 0b0011000), Some(WriteThrough));
        assert_eq!(mem_type(a | 0b0011100), Some(WriteBack));
        assert_eq!(mem_type(a | 0b1011000), Some(WriteThroughShareable));
        assert_eq!(mem_type(a | 0b1011100), Some(WriteBackShareable));
    }
    // Table 3-7 lists 2 Device + 2 Normal non-cacheable + 4 write-through/back rows each with Allocate 0 or 1 = 12 of 32 combinations
    let valid = (0..32u8).filter(|&v| mem_type(v << 2).is_some()).count();
    assert_eq!(valid, 2 + 2 + 8, "Table 3-7 permits 12 of the 32 HPROT[6:2] combinations");
    // Device with Shareable / Allocate / Lookup set, and Normal non-cacheable bufferable or allocating, are not permitted
    assert!(mem_type(0b1000000).is_none() && mem_type(0b0100000).is_none() && mem_type(0b0010000).is_none());
    assert!(mem_type(0b0001100).is_none() && mem_type(0b0101000).is_none());
    assert!(hprot_valid(0x0f & !0x04, false) && hprot_valid(0x0f, false) && !hprot_valid(0x10, false) && !hprot_valid(0x0f, true) && hprot_valid(0x03, true));
}

#[test]
fn legacy_mapping_table_3_8() {
    use MemType::*;
    assert_eq!(mem_type(legacy_to_ext(0b0000)), Some(DeviceNE));
    assert_eq!(mem_type(legacy_to_ext(0b0100)), Some(DeviceE));
    assert_eq!(mem_type(legacy_to_ext(0b1000)), Some(WriteThroughShareable));
    assert_eq!(mem_type(legacy_to_ext(0b1100)), Some(WriteBackShareable));
    assert_eq!(legacy_to_ext(0b1111) & 3, 3);
}
