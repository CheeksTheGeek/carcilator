// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The per-mode tables of PIPE 7.1: Rate[3:0], PCLK Rate[4:0] and Width[2:0] encodings (Table 6-5 sheets 9..13) and the sample PCLK / width rows of Tables 3-1..3-7.
//! The data are generated from the text of the specification by `tools/pipe/gen_tables.py` (`spec`), this file only looks them up and derives the "1 in N" strobe rate.

use crate::mode::{Arch, Mode};

/// Generated rows (`tools/pipe/gen_tables.py`); rates in kbit/s, clocks in Hz.
pub mod spec {
    include!("tables_gen.rs");
}

/// The result of decoding `Rate[3:0]`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RateEnc {
    /// A defined signalling rate, in kbit/s.
    Rate(u64),
    /// DisplayPort value 15: the rate comes from a vendor-specific register (Table 6-5 sheet 10).
    Override,
    /// A reserved encoding.
    Reserved,
}

/// `Rate[3:0]` decoded for a PHY mode (Table 6-5 sheets 9 and 10).
pub fn rate_enc(mode: Mode, enc: u8) -> RateEnc {
    let t = match mode {
        Mode::Pcie => spec::RATE_PCIE,
        Mode::Sata => spec::RATE_SATA,
        Mode::Usb => spec::RATE_USB,
        Mode::Dp => spec::RATE_DP,
        Mode::Usb4 => spec::RATE_USB4,
    };
    if mode == Mode::Dp && enc == 15 {
        return RateEnc::Override;
    }
    match t.iter().find(|r| r.0 == enc) {
        Some(r) => RateEnc::Rate(r.1),
        None => RateEnc::Reserved,
    }
}

/// `PCLK Rate[4:0]` in Hz; `None` for reserved encodings and for USB4 ("This signal is not used", Table 6-5 sheet 13).
pub fn pclk_hz(mode: Mode, enc: u8) -> Option<u64> {
    let t = match mode {
        Mode::Pcie => spec::PCLK_PCIE,
        Mode::Sata => spec::PCLK_SATA,
        Mode::Usb => spec::PCLK_USB,
        Mode::Dp => spec::PCLK_DP,
        Mode::Usb4 => return None,
    };
    t.iter().find(|r| r.0 == enc).map(|r| r.1)
}

/// `Width[2:0]` (and `RxWidth[2:0]`) decoded: the original PIPE encodings 0..2 are 8 / 16 / 32 bits; "If EncodeDecodeBypass is 1 or in SerDes architecture" the encodings
/// are 10 / 20 / 40 / 80 (PCIe) or 56 (USB4) / 160 (PCIe) bits (Table 6-5 sheet 11). SerDes values 3 and 4 are PCIe only (3 is USB4's 56 bits).
pub fn width_bits(mode: Mode, ten_bit: bool, enc: u8) -> Option<u16> {
    if !ten_bit {
        return match enc {
            0 => Some(8),
            1 => Some(16),
            2 => Some(32),
            _ => None,
        };
    }
    match (enc, mode) {
        (0, _) => Some(10),
        (1, _) => Some(20),
        (2, _) => Some(40),
        (3, Mode::Pcie) => Some(80),
        (3, Mode::Usb4) => Some(56),
        (4, Mode::Pcie) => Some(160),
        _ => None,
    }
}

/// Is the rate coded in blocks whose PIPE words use 8 of every 10 bits (Table 6-1 footnote 1: PCIe at 8 GT/s and above, USB 10 GT/s, USB4, DisplayPort 10 / 13.5 / 20 Gbps)?
pub fn block_coded(mode: Mode, rate_kbps: u64) -> bool {
    match mode {
        Mode::Pcie => rate_kbps >= 8_000_000,
        Mode::Usb => rate_kbps >= 10_000_000,
        Mode::Usb4 => true,
        Mode::Dp => rate_kbps >= 10_000_000,
        Mode::Sata => false,
    }
}

/// Payload bits per line bit as `(num, den)`: 8b/10b 8/10, 128b/130b 128/130 (PCIe 8, 16, 32), 128b/132b 128/132 (USB 10 GT/s, USB4, DisplayPort 128b/132b), 64b/66b (USB4 at
/// 10.3125 / 20.625 GT/s), 1/1 for PCIe at 64 and 128 GT/s (no line code), USB4 PAM3 at 40 GT/s (see [`bandwidth_ok`]).
pub fn payload_fraction(mode: Mode, rate_kbps: u64) -> (u64, u64) {
    match mode {
        Mode::Pcie => match rate_kbps {
            r if r >= 64_000_000 => (1, 1),
            r if r >= 8_000_000 => (128, 130),
            _ => (8, 10),
        },
        Mode::Usb => {
            if rate_kbps >= 10_000_000 {
                (128, 132)
            } else {
                (8, 10)
            }
        }
        Mode::Sata => (8, 10),
        Mode::Dp => {
            if rate_kbps >= 10_000_000 {
                (128, 132)
            } else {
                (8, 10)
            }
        }
        Mode::Usb4 => {
            if rate_kbps == 10_312_500 || rate_kbps == 20_625_000 {
                (64, 66)
            } else {
                (128, 132)
            }
        }
    }
}

/// Payload bits one PIPE word carries: all of an original-architecture word, 8 of every 10 bits of a SerDes word.
pub fn payload_bits(ten_bit: bool, width_bits: u16) -> u64 {
    if ten_bit { width_bits as u64 * 8 / 10 } else { width_bits as u64 }
}

/// The data path's payload capacity over the serial payload rate, in thousandths: PCLK x payload bits per word / (rate x payload fraction). 1000 means the PCLK strobe is
/// exactly one in one; 2000 one in two; the 128b/13x modes land a little above an integer because of the sync header bits.
pub fn capacity_milli(mode: Mode, ten_bit: bool, rate_kbps: u64, pclk: u64, width_bits: u16) -> u64 {
    let (num, den) = payload_fraction(mode, rate_kbps);
    let cap = pclk as u128 * payload_bits(ten_bit, width_bits) as u128;
    let need = rate_kbps as u128 * 1000 * num as u128 / den as u128;
    (cap * 1000 / need) as u64
}

/// `N` of "1 in N PCLKs" for an original-architecture combination: the capacity ratio rounded to the nearest integer; `None` when the ratio is below one or not within 3.5% (the 128b/132b header overhead is 3.125%) of an
/// integer (the combination cannot match the serial bandwidth with an integer strobe).
pub fn strobe_n(mode: Mode, rate_kbps: u64, pclk: u64, width_bits: u16) -> Option<u32> {
    let m = capacity_milli(mode, false, rate_kbps, pclk, width_bits);
    if m < 1000 {
        return None;
    }
    let n = (m + 500) / 1000;
    let dev = m.abs_diff(n * 1000);
    if n >= 1 && dev <= 35 * n {
        Some(n as u32)
    } else {
        None
    }
}

/// Do PCLK and width carry the serial bandwidth? Original architecture: an integer strobe exists ([`strobe_n`]); SerDes: the word carries at least the payload rate (the 10-bit
/// slices of a block-coded word carry 8 bits), and for the 8b/10b rates exactly. USB4 PAM3 (40 GT/s, 56-bit words of four 7-trit symbols) is judged on the symbol rate: 28 trits
/// per PCLK against 25.6 GBd, within 0.1%.
pub fn bandwidth_ok(mode: Mode, arch: Arch, rate_kbps: u64, pclk: u64, width_bits: u16) -> bool {
    if mode == Mode::Usb4 && width_bits == 56 {
        let baud = pclk as u128 * 28;
        let want = 25_600_000_000u128;
        return baud.abs_diff(want) * 1000 <= want;
    }
    match arch {
        Arch::Original => strobe_n(mode, rate_kbps, pclk, width_bits).is_some(),
        Arch::SerDes => {
            let m = capacity_milli(mode, true, rate_kbps, pclk, width_bits);
            if block_coded(mode, rate_kbps) {
                (1000..=1035).contains(&m)
            } else {
                // 8b/10b: the 10-bit word is the code group: exactly the line rate
                let (num, den) = payload_fraction(mode, rate_kbps);
                pclk as u128 * payload_bits(true, width_bits) as u128 * den as u128 == rate_kbps as u128 * 1000 * num as u128
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn row_counts_match_the_extract() {
        assert_eq!(spec::TABLE_3_1.len(), 53);
        assert_eq!(spec::TABLE_3_2.len(), 26);
        assert_eq!(spec::TABLE_3_3.len(), 6);
        assert_eq!(spec::TABLE_3_4.len(), 12);
        assert_eq!(spec::TABLE_3_5.len(), 9);
        assert_eq!(spec::TABLE_3_6.len(), 27);
        assert_eq!(spec::TABLE_3_7.len(), 13);
    }

    /// Every original-architecture row of Table 3-1 names the strobe the capacity formula derives (an "N/A" strobe is one in one); the parenthesised SerDes width of the same
    /// row carries the same bandwidth through the optional TxDataValid; every row of Tables 3-2 .. 3-7 carries the serial bandwidth.
    #[test]
    fn every_table_row_matches_the_bandwidth_formula() {
        for r in spec::TABLE_3_1 {
            let (rate, pclk, ow, sw, st, named) = *r;
            let n = if named { st.unwrap() as u32 } else { 1 };
            if let Some(w) = ow {
                assert_eq!(strobe_n(Mode::Pcie, rate, pclk, w), Some(n), "Table 3-1 original row {r:?}");
            }
            if let Some(w) = sw {
                let m = capacity_milli(Mode::Pcie, true, rate, pclk, w) / n as u64;
                assert!((1000..=1035).contains(&m), "Table 3-1 SerDes width of row {r:?}: capacity {m}/1000 per strobe");
            }
        }
        for r in spec::TABLE_3_2 {
            assert!(bandwidth_ok(Mode::Pcie, Arch::SerDes, r.0, r.1, r.2), "Table 3-2 {r:?}");
        }
        for r in spec::TABLE_3_3 {
            assert!(bandwidth_ok(Mode::Usb, Arch::Original, r.0, r.1, r.2), "Table 3-3 original {r:?}");
            assert!(bandwidth_ok(Mode::Usb, Arch::SerDes, r.0, r.1, r.3), "Table 3-3 SerDes {r:?}");
        }
        for r in spec::TABLE_3_4 {
            assert!(bandwidth_ok(Mode::Sata, Arch::Original, r.0, r.1, r.2), "Table 3-4 {r:?}");
            let n = if r.4 { r.3.unwrap() as u32 } else { 1 };
            assert_eq!(strobe_n(Mode::Sata, r.0, r.1, r.2), Some(n), "Table 3-4 strobe {r:?}");
        }
        for r in spec::TABLE_3_5 {
            assert!(bandwidth_ok(Mode::Sata, Arch::SerDes, r.0, r.1, r.2), "Table 3-5 {r:?}");
        }
        for r in spec::TABLE_3_6 {
            assert!(bandwidth_ok(Mode::Dp, Arch::SerDes, r.0, r.1, r.2), "Table 3-6 {r:?}");
        }
        for r in spec::TABLE_3_7 {
            assert!(bandwidth_ok(Mode::Usb4, Arch::SerDes, r.0, r.1, r.2), "Table 3-7 {r:?}");
        }
    }

    #[test]
    fn a_combination_that_cannot_carry_the_bandwidth_is_rejected() {
        // 2.5 GT/s, 8 bits at 400 MHz: 3200 Mb/s of payload against 2000: ratio 1.6, no integer strobe
        assert_eq!(strobe_n(Mode::Pcie, 2_500_000, 400_000_000, 8), None);
        // 5 GT/s at 250 MHz x 8 bits: 2000 against 4000
        assert_eq!(strobe_n(Mode::Pcie, 5_000_000, 250_000_000, 8), None);
        assert!(!bandwidth_ok(Mode::Dp, Arch::SerDes, 1_620_000, 100_000_000, 10));
        assert!(!bandwidth_ok(Mode::Sata, Arch::SerDes, 3_000_000, 150_000_000, 10));
    }

    /// The tolerances are the only numbers in this file that are not the specification's: capacity below 1.000 never carries the rate; 1.035 (the 128b/132b header overhead is 3.125%)
    /// is the largest surplus a block-coded word may have, a little more is not an integer strobe.
    #[test]
    fn the_capacity_tolerances_are_exact() {
        // SATA 1.5 GT/s, 8-bit words: 150 MHz is exactly one in one
        assert_eq!(strobe_n(Mode::Sata, 1_500_000, 150_000_000, 8), Some(1));
        assert_eq!(strobe_n(Mode::Sata, 1_500_000, 149_999_999, 8), None);
        assert_eq!(strobe_n(Mode::Sata, 1_500_000, 155_250_000, 8), Some(1));
        assert_eq!(strobe_n(Mode::Sata, 1_500_000, 155_400_000, 8), None);
        // SerDes 8b/10b: exactly the line rate; one hertz off is not
        assert!(bandwidth_ok(Mode::Sata, Arch::SerDes, 1_500_000, 150_000_000, 10));
        assert!(!bandwidth_ok(Mode::Sata, Arch::SerDes, 1_500_000, 150_000_001, 10));
        assert!(!bandwidth_ok(Mode::Sata, Arch::SerDes, 1_500_000, 149_999_999, 10));
        // SerDes block-coded (DisplayPort 10 Gbps, 128b/132b): 312.5 MHz x 40 bits is 1.03125; more than 1.035 is over, less than 1.0 is short
        assert!(bandwidth_ok(Mode::Dp, Arch::SerDes, 10_000_000, 312_500_000, 40));
        assert!(!bandwidth_ok(Mode::Dp, Arch::SerDes, 10_000_000, 323_000_000, 40));
        assert!(!bandwidth_ok(Mode::Dp, Arch::SerDes, 10_000_000, 300_000_000, 40));
    }

    #[test]
    fn rate_encodings_decode_per_mode() {
        assert_eq!(rate_enc(Mode::Pcie, 5), RateEnc::Rate(64_000_000));
        assert_eq!(rate_enc(Mode::Pcie, 6), RateEnc::Rate(128_000_000));
        assert_eq!(rate_enc(Mode::Pcie, 7), RateEnc::Reserved);
        assert_eq!(rate_enc(Mode::Usb, 1), RateEnc::Rate(10_000_000));
        assert_eq!(rate_enc(Mode::Usb, 2), RateEnc::Reserved);
        assert_eq!(rate_enc(Mode::Sata, 2), RateEnc::Rate(6_000_000));
        assert_eq!(rate_enc(Mode::Dp, 4), RateEnc::Rate(2_160_000));
        assert_eq!(rate_enc(Mode::Dp, 10), RateEnc::Rate(20_000_000));
        assert_eq!(rate_enc(Mode::Dp, 11), RateEnc::Reserved);
        assert_eq!(rate_enc(Mode::Dp, 15), RateEnc::Override);
        assert_eq!(rate_enc(Mode::Usb4, 2), RateEnc::Rate(40_000_000));
        assert_eq!(rate_enc(Mode::Usb4, 14), RateEnc::Rate(10_312_500));
        assert_eq!(rate_enc(Mode::Usb4, 15), RateEnc::Rate(20_625_000));
        assert_eq!(rate_enc(Mode::Usb4, 3), RateEnc::Reserved);
        assert_eq!(pclk_hz(Mode::Dp, 20), Some(421_875_000));
        assert_eq!(pclk_hz(Mode::Sata, 0), Some(37_500_000));
        assert_eq!(pclk_hz(Mode::Usb, 4), Some(625_000_000));
        assert_eq!(pclk_hz(Mode::Usb4, 0), None);
        assert_eq!(pclk_hz(Mode::Pcie, 7), None);
    }

    #[test]
    fn width_encodings() {
        assert_eq!(width_bits(Mode::Pcie, false, 2), Some(32));
        assert_eq!(width_bits(Mode::Pcie, false, 3), None);
        assert_eq!(width_bits(Mode::Pcie, true, 4), Some(160));
        assert_eq!(width_bits(Mode::Pcie, true, 3), Some(80));
        assert_eq!(width_bits(Mode::Usb4, true, 3), Some(56));
        assert_eq!(width_bits(Mode::Usb4, true, 4), None);
        assert_eq!(width_bits(Mode::Sata, true, 3), None);
        assert_eq!(width_bits(Mode::Dp, true, 2), Some(40));
    }
}
