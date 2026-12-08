// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The numbers of `tables.rs` and `mbus.rs` pinned at their boundaries (each threshold from the specification's tables or defined here, tested one unit either side), the
//! survivors of the first mutation run of those two files.
use pipe71::mbus::{encode, Decoder, Txn};
use pipe71::tables::*;
use pipe71::{Arch, Mode};

#[test]
fn width_encodings_10_20_40_in_every_mode() {
    for m in Mode::ALL {
        assert_eq!(width_bits(m, true, 0), Some(10), "{m:?}");
        assert_eq!(width_bits(m, true, 1), Some(20), "{m:?}");
        assert_eq!(width_bits(m, true, 2), Some(40), "{m:?}");
        assert_eq!(width_bits(m, true, 7), None, "{m:?}");
        assert_eq!(width_bits(m, false, 1), Some(16), "{m:?}");
    }
    assert_eq!(width_bits(Mode::Pcie, true, 3), Some(80));
    assert_eq!(width_bits(Mode::Usb, true, 3), None);
    assert_eq!(width_bits(Mode::Pcie, true, 5), None);
}

#[test]
fn block_coding_starts_exactly_at_the_specification_rates() {
    assert!(!block_coded(Mode::Pcie, 7_999_999));
    assert!(block_coded(Mode::Pcie, 8_000_000));
    assert!(!block_coded(Mode::Usb, 9_999_999));
    assert!(block_coded(Mode::Usb, 10_000_000));
    assert!(!block_coded(Mode::Dp, 9_999_999));
    assert!(block_coded(Mode::Dp, 10_000_000));
    assert!(block_coded(Mode::Usb4, 1));
    assert!(!block_coded(Mode::Sata, 6_000_000));
}

#[test]
fn payload_fractions_per_mode_and_rate() {
    // PCIe: 8b/10b below 8 GT/s, 128b/130b from 8 up to 64, none from 64
    assert_eq!(payload_fraction(Mode::Pcie, 5_000_000), (8, 10));
    assert_eq!(payload_fraction(Mode::Pcie, 7_999_999), (8, 10));
    assert_eq!(payload_fraction(Mode::Pcie, 8_000_000), (128, 130));
    assert_eq!(payload_fraction(Mode::Pcie, 32_000_000), (128, 130));
    assert_eq!(payload_fraction(Mode::Pcie, 63_999_999), (128, 130));
    assert_eq!(payload_fraction(Mode::Pcie, 64_000_000), (1, 1));
    assert_eq!(payload_fraction(Mode::Pcie, 64_000_001), (1, 1));
    assert_eq!(payload_fraction(Mode::Pcie, 128_000_000), (1, 1));
    // USB and DisplayPort: 8b/10b below 10 Gb/s, 128b/132b from
    for m in [Mode::Usb, Mode::Dp] {
        assert_eq!(payload_fraction(m, 9_999_999), (8, 10), "{m:?}");
        assert_eq!(payload_fraction(m, 10_000_000), (128, 132), "{m:?}");
        assert_eq!(payload_fraction(m, 20_000_000), (128, 132), "{m:?}");
    }
    assert_eq!(payload_fraction(Mode::Sata, 6_000_000), (8, 10));
    // USB4: 64b/66b at exactly the two Thunderbolt 2 rates, 128b/132b otherwise
    assert_eq!(payload_fraction(Mode::Usb4, 10_312_500), (64, 66));
    assert_eq!(payload_fraction(Mode::Usb4, 20_625_000), (64, 66));
    for r in [10_312_499, 10_312_501, 20_624_999, 20_625_001, 10_000_000, 20_000_000, 40_000_000] {
        assert_eq!(payload_fraction(Mode::Usb4, r), (128, 132), "{r}");
    }
}

#[test]
fn strobe_rounds_to_the_nearest_integer_up_to_large_n() {
    // 1.5 GT/s SATA, 8-bit words: PCLK / 150 MHz = N
    for n in [1u64, 2, 3, 4, 16, 64, 600] {
        assert_eq!(strobe_n(Mode::Sata, 1_500_000, 150_000_000 * n, 8), Some(n as u32), "N = {n}");
    }
    assert_eq!(strobe_n(Mode::Sata, 1_500_000, 299_850_000, 8), Some(2));
    assert_eq!(strobe_n(Mode::Sata, 1_500_000, 300_150_000, 8), Some(2));
    // a ratio of 1.500 is as far from 1 as from 2
    assert_eq!(strobe_n(Mode::Sata, 1_500_000, 225_000_000, 8), None);
    // large N: the tolerance (3.5% of N) exceeds half a unit from N = 15, where rounding half up decides (15.500 is 16, 15.499 is 15)
    assert_eq!(strobe_n(Mode::Sata, 1_500_000, 2_325_000_000, 8), Some(16));
    assert_eq!(strobe_n(Mode::Sata, 1_500_000, 2_324_850_000, 8), Some(15));
}

/// A PCLK whose capacity ratio is `target` thousandths, searched from the formula's own output.
fn pclk_for(mode: Mode, rate_kbps: u64, width: u16, ten_bit: bool, lo: u64, hi: u64, target: u64) -> u64 {
    let mut p = lo;
    while p < hi {
        if capacity_milli(mode, ten_bit, rate_kbps, p, width) == target {
            return p;
        }
        p += 1_000;
    }
    panic!("no PCLK with capacity {target}/1000 in {lo}..{hi}");
}

#[test]
fn the_block_coded_serdes_band_is_1_000_to_1_035() {
    // DisplayPort 10 Gbps, 40-bit words (128b/132b: 1.03125 at 312.5 MHz)
    let ok = |m: u64| {
        let p = pclk_for(Mode::Dp, 10_000_000, 40, true, 290_000_000, 330_000_000, m);
        bandwidth_ok(Mode::Dp, Arch::SerDes, 10_000_000, p, 40)
    };
    assert!(!ok(999));
    assert!(ok(1000));
    assert!(ok(1034));
    assert!(ok(1035));
    assert!(!ok(1036));
}

#[test]
fn the_usb4_pam3_symbol_rate_band_is_one_tenth_of_a_percent() {
    // 28 trits per PCLK against 25.6 GBd: +-0.1% is 25.6 MBd; 915.2 MHz is exactly the upper edge
    assert!(bandwidth_ok(Mode::Usb4, Arch::SerDes, 40_000_000, 914_000_000, 56));
    assert!(bandwidth_ok(Mode::Usb4, Arch::SerDes, 40_000_000, 915_200_000, 56));
    assert!(!bandwidth_ok(Mode::Usb4, Arch::SerDes, 40_000_000, 915_200_001, 56));
    assert!(bandwidth_ok(Mode::Usb4, Arch::SerDes, 40_000_000, 913_371_429, 56));
    assert!(!bandwidth_ok(Mode::Usb4, Arch::SerDes, 40_000_000, 913_371_428, 56));
}

#[test]
fn the_message_bus_encodes_the_documented_bytes() {
    // Table 6-10..6-14: command in the high nibble, a 12-bit address spread over a nibble and a byte
    assert_eq!(encode(Txn::WriteUncommitted { addr: 0x1a5, data: 0x5a }), vec![0x11, 0xa5, 0x5a]);
    assert_eq!(encode(Txn::WriteCommitted { addr: 0x1a5, data: 0x5a }), vec![0x21, 0xa5, 0x5a]);
    assert_eq!(encode(Txn::Read { addr: 0xe3c }), vec![0x3e, 0x3c]);
    assert_eq!(encode(Txn::ReadCompletion { data: 0xaa }), vec![0x40, 0xaa]);
    assert_eq!(encode(Txn::WriteAck), vec![0x50]);
    assert_eq!(encode(Txn::Nop), vec![0x00]);
    assert_eq!(encode(Txn::Reserved(6)), vec![0x60]);
    assert_eq!(encode(Txn::Reserved(15)), vec![0xf0]);
    // and back: the address bits survive
    for a in [0x000u16, 0x1a5, 0x400, 0x80f, 0xfff] {
        let mut d = Decoder::new();
        let mut got = None;
        for b in encode(Txn::WriteCommitted { addr: a, data: 7 }) {
            got = d.push(b);
        }
        assert_eq!(got, Some(Txn::WriteCommitted { addr: a, data: 7 }));
        let mut d = Decoder::new();
        let mut got = None;
        for b in encode(Txn::Read { addr: a }) {
            got = d.push(b);
        }
        assert_eq!(got, Some(Txn::Read { addr: a }));
    }
}
