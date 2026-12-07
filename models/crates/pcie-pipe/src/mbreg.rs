// SPDX-License-Identifier: GPL-3.0-or-later
//! PIPE Rev 7.1 message bus registers (chapter 7) for PCIe equalization and Rx margining: the PHY register space (Table 7-1) that a MAC
//! writes, the MAC register space (Table 7-25) that a PHY writes, the `LocalPresetIndex` encoding of Table 7-17, and the packing of the
//! transmitter coefficients (`TxDeemph`, `LocalTxPresetCoefficients`).
//!
//! Citations are to PIPE Rev 7.1 (Reference Number 643108): the section / table numbers of the specification, not of the extract.

use pcievhost::specphy::train::Coef;

/// PHY register addresses (Table 7-1), RX1 / TX1 / CMN1 regions. Written by the MAC.
pub mod phy {
    /// 7.1.1: Rx Margin Control0. Bit 0 Start Margin, bit 1 Margin Voltage (0) or Timing (1), bit 2 Error Count Reset (1-cycle), bit 3 Sample Count Reset (1-cycle).
    pub const RX_MARGIN_CTL0: u16 = 0x000;
    /// 7.1.2: Rx Margin Control1. Bit 7 Margin Direction, bits 6:0 Margin Offset.
    pub const RX_MARGIN_CTL1: u16 = 0x001;
    /// 7.1.7: PHY Rx Control3. Bit 0 RxEqEval, bit 1 RxEqInProgress, bit 2 InvalidRequest.
    pub const RX_CTL3: u16 = 0x006;
    /// 7.1.13..15: PHY Tx Control2 / 3 / 4: TxDeemph[5:0] (C-1), [11:6] (C0), [17:12] (C+1); at 64 GT/s and above Cminus1, Czero, Cplus1.
    pub const TX_CTL2: u16 = 0x402;
    pub const TX_CTL3: u16 = 0x403;
    pub const TX_CTL4: u16 = 0x404;
    /// 7.1.16: PHY Tx Control5. Bit 7 GetLocalPresetCoefficients (1-cycle), bits 5:0 LocalPresetIndex.
    pub const TX_CTL5: u16 = 0x405;
    /// 7.1.17 / 7.1.18: FS and LF advertised by the link partner.
    pub const TX_CTL6: u16 = 0x406;
    pub const TX_CTL7: u16 = 0x407;
    /// 7.1.20: TxDeemph_Cminus2 (64 GT/s and above).
    pub const TX_CTL9: u16 = 0x409;

    pub const RXEQ_EVAL: u8 = 0x01;
    pub const RXEQ_INPROGRESS: u8 = 0x02;
    pub const INVALID_REQUEST: u8 = 0x04;
    pub const GET_LOCAL_PRESET: u8 = 0x80;
}

/// MAC register addresses (Table 7-25). Written by the PHY.
pub mod mac {
    /// 7.2.1: Rx Margin Status0. Bit 0 Margin Status, bit 1 Margin Nak (both 1-cycle).
    pub const RX_MARGIN_ST0: u16 = 0x000;
    /// 7.2.2: Rx Margin Status1: Sample Count [6:0].
    pub const RX_MARGIN_ST1: u16 = 0x001;
    /// 7.2.3: Rx Margin Status2: Error Count [5:0] (PCIe).
    pub const RX_MARGIN_ST2: u16 = 0x002;
    /// 7.2.9: LinkEvaluationFeedbackFigureMerit [7:0].
    pub const LINK_EVAL0: u16 = 0x00A;
    /// 7.2.10: LinkEvaluationFeedbackDirectionChange [5:0] (8 / 16 / 32 GT/s).
    pub const LINK_EVAL1: u16 = 0x00B;
    /// 7.2.11 / 7.2.12: LocalG5FS / LocalG5LF (the 32 GT/s pair lives in the Rx region).
    pub const G5_FS: u16 = 0x00C;
    pub const G5_LF: u16 = 0x00D;
    /// 7.2.13 / 7.2.14: LinkEvalFeedbackDirectionChange Cminus2 / Cminus1 and Czero / Cplus1 (64 GT/s and above).
    pub const LINK_EVAL2: u16 = 0x00E;
    pub const LINK_EVAL3: u16 = 0x00F;
    /// 7.2.16..18: LocalTxPresetCoefficients[5:0] / Cminus1, [11:6] / Czero, [17:12] / Cplus1.
    pub const TX_ST0: u16 = 0x400;
    pub const TX_ST1: u16 = 0x401;
    pub const TX_ST2: u16 = 0x402;
    /// 7.2.19 / 7.2.20: LocalFS / LocalLF (8 GT/s).
    pub const LOCAL_FS: u16 = 0x403;
    pub const LOCAL_LF: u16 = 0x404;
    /// 7.2.21 / 7.2.22: LocalG4FS / LocalG4LF (16 GT/s).
    pub const G4_FS: u16 = 0x405;
    pub const G4_LF: u16 = 0x406;
    /// 7.2.23: LocalTxPresetCoefficients_Cminus2 (64 GT/s and above).
    pub const TX_ST7: u16 = 0x407;
    /// 7.2.24 / 7.2.25: LocalG6FS / LocalG6LF (64 GT/s).
    pub const G6_FS: u16 = 0x408;
    pub const G6_LF: u16 = 0x409;
    /// 7.2.27 / 7.2.28: LocalG7FS / LocalG7LF (128 GT/s).
    pub const G7_FS: u16 = 0x40B;
    pub const G7_LF: u16 = 0x40C;
}

/// The MAC address of LocalFS / LocalLF for the PIPE `Rate` encoding (2 = 8.0, 3 = 16.0, 4 = 32.0, 5 = 64.0 GT/s): Tx Status3/4, Tx Status5/6,
/// Rx Status4/5, Tx Status8/9 (7.2.19 .. 7.2.25).
pub fn fs_lf_addr(rate: u8) -> Option<(u16, u16)> {
    match rate {
        2 => Some((mac::LOCAL_FS, mac::LOCAL_LF)),
        3 => Some((mac::G4_FS, mac::G4_LF)),
        4 => Some((mac::G5_FS, mac::G5_LF)),
        5 => Some((mac::G6_FS, mac::G6_LF)),
        _ => None,
    }
}

/// `LocalPresetIndex[5:0]` of preset `p` (0..=10) at PIPE `Rate` 2..=6 (Table 7-17 as printed: 8 GT/s 000000b..001010b, 16 GT/s 001011b..010101b,
/// 32 GT/s 010110b..100000b, 64 GT/s P0 100001b, then P1..P10 100011b..101100b: the printed table skips 100010b, so 64 GT/s is not base + p;
/// 128 GT/s, Rate 6 "Use 128 GT/s signaling rate", P0..P10 101101b..110111b, the PCIe 7 preliminary support of PIPE 7.1).
pub fn preset_index(rate: u8, p: u8) -> Option<u8> {
    if p > 10 {
        return None;
    }
    match rate {
        2 => Some(p),
        3 => Some(11 + p),
        4 => Some(22 + p),
        5 => Some(if p == 0 { 0b10_0001 } else { 0b10_0010 + p }),
        6 => Some(0b10_1101 + p),
        _ => None,
    }
}

/// The inverse of [`preset_index`]: (Rate, preset). The reserved encodings give `None`. A PHY that has no 128 GT/s table (the model has none: the LTSSM stops
/// at 64 GT/s, PCIe 7.0 is not in the specifications at hand, and PIPE 7.1 gives LocalG7FS / LocalG7LF only in its revision history, no register) does not answer a
/// request for a Rate 6 preset.
pub fn index_preset(idx: u8) -> Option<(u8, u8)> {
    (2..=6u8).flat_map(|r| (0..=10u8).map(move |p| (r, p))).find(|&(r, p)| preset_index(r, p) == Some(idx))
}

/// Registers of the coefficient fields, in the order C-2, C-1, C0, C+1, for a PHY `TxDeemph` (7.1.13 .. 7.1.20).
pub const DEEMPH_REGS: [u16; 4] = [phy::TX_CTL9, phy::TX_CTL2, phy::TX_CTL3, phy::TX_CTL4];

/// `TxDeemph` register writes of a setting: C-1, C0, C+1 in Tx Control2 / 3 / 4 (6 bits each), and at 64 GT/s and above C-2 in Tx Control9.
pub fn deemph_writes(rate: u8, c: Coef) -> Vec<(u16, u8)> {
    let mut v = vec![(phy::TX_CTL2, c.pre & 0x3f), (phy::TX_CTL3, c.cur & 0x3f), (phy::TX_CTL4, c.post & 0x3f)];
    if rate >= 5 {
        v.insert(0, (phy::TX_CTL9, c.pre2 & 0x3f));
    }
    v
}

/// The coefficients a `TxDeemph` register file holds (the inverse of [`deemph_writes`]).
pub fn deemph_of(get: impl Fn(u16) -> u8, rate: u8) -> Coef {
    Coef { pre: get(phy::TX_CTL2) & 0x3f, cur: get(phy::TX_CTL3) & 0x3f, post: get(phy::TX_CTL4) & 0x3f, pre2: if rate >= 5 { get(phy::TX_CTL9) & 0x3f } else { 0 } }
}

/// The coefficient status writes of a PHY answering GetLocalPresetCoefficients: Tx Status0 / 1 / 2 (7.2.16 .. 7.2.18) and, at 64 GT/s, Tx Status7 (C-2).
pub fn status_writes(rate: u8, c: Coef) -> Vec<(u16, u8)> {
    let mut v = vec![(mac::TX_ST0, c.pre & 0x3f), (mac::TX_ST1, c.cur & 0x3f), (mac::TX_ST2, c.post & 0x3f)];
    if rate >= 5 {
        v.insert(0, (mac::TX_ST7, c.pre2 & 0x3f));
    }
    v
}

/// Figure of Merit of the model's receiver evaluation of a transmitter setting (defined here: `train::score` plus 64, clamped to 0..=255).
pub fn fom_of(score: i32) -> u8 {
    (score + 64).clamp(0, 255) as u8
}

/// The inverse of [`fom_of`] for the equalization requester (a higher Figure of Merit is better).
pub fn score_of(fom: u8) -> i32 {
    i32::from(fom) - 64
}

/// Direction change feedback of the model (defined here, 7.2.10 format: C-1 bits 1:0, C0 bits 3:2, C+1 bits 5:4; 00 no change, 01 increment,
/// 10 decrement): more cursor is better in `train::score`, so a setting with post-cursor is told to decrement C+1.
pub fn direction_change(c: Coef) -> u8 {
    if c.post > 0 {
        0b10 << 4
    } else {
        0
    }
}

/// The 64 GT/s format (7.2.13 / 7.2.14: 3 bits each, 000 no change, 010 decrement by 1) of [`direction_change`]: (Link Eval Status2, Status3).
pub fn direction_change64(c: Coef) -> (u8, u8) {
    (0, if c.post > 0 { 0b010 << 4 } else { 0 })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preset_index_table_7_17() {
        assert_eq!(preset_index(2, 0), Some(0));
        assert_eq!(preset_index(2, 10), Some(0b00_1010));
        assert_eq!(preset_index(3, 0), Some(0b00_1011));
        assert_eq!(preset_index(3, 10), Some(0b01_0101));
        assert_eq!(preset_index(4, 0), Some(0b01_0110));
        assert_eq!(preset_index(4, 10), Some(0b10_0000));
        assert_eq!(preset_index(5, 0), Some(0b10_0001));
        assert_eq!(preset_index(5, 1), Some(0b10_0011));
        assert_eq!(preset_index(5, 2), Some(0b10_0100));
        assert_eq!(preset_index(5, 10), Some(0b10_1100));
        assert_eq!(preset_index(1, 0), None);
        assert_eq!(index_preset(0b10_0010), None, "100010b is not a defined 64 GT/s encoding");
        assert_eq!(index_preset(0b10_0011), Some((5, 1)));
        // 128 GT/s (PIPE 7.1 Table 7-17: 101101b P0 .. 110111b P10); 111000b and above are reserved
        assert_eq!(preset_index(6, 0), Some(0b10_1101));
        assert_eq!(preset_index(6, 10), Some(0b11_0111));
        assert_eq!(index_preset(0b11_1000), None);
        assert_eq!(index_preset(0b10_1101), Some((6, 0)));
        for r in 2..=6 {
            for p in 0..=10 {
                assert_eq!(index_preset(preset_index(r, p).unwrap()), Some((r, p)));
            }
        }
    }

    #[test]
    fn fom_round_trip() {
        for s in [-64, 0, 57, 96, 191] {
            assert_eq!(score_of(fom_of(s)), s);
        }
    }
}
