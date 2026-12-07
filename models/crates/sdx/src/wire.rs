// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Wire formats of the SD bus shared by the pin-level engines and the decoder: command and response frames (CRC7), data blocks on 1 or
//! 4 DAT lines (CRC16 per line). The framing is the one of the Physical Layer Simplified Specification 9.10 (Section 4.7, Figures 4-4
//! to 4-6); the checksums are `periph::sd::crc`.

pub use periph::sd::card::block_cycles;
pub use periph::sd::crc::{crc7_bits, crc16, crc16_wide, frame_crc7};
pub use periph::sd::{Bus, Drive};
pub use periph::{MS, NS, Ps, US};

/// The response format of a command.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RespKind {
    None,
    R1,
    R1b,
    R2,
    R3,
    /// SDIO R4 (CMD5): index field 111111, no CRC (SDIO 3.00 Section 4.10.3).
    R4,
    /// SDIO R5 (CMD52, CMD53): index of the command, 16-bit data field, CRC7.
    R5,
    R6,
    R7,
}

impl RespKind {
    /// Number of bits of the frame on CMD.
    pub fn bits(self) -> usize {
        match self {
            RespKind::None => 0,
            RespKind::R2 => 136,
            _ => 48,
        }
    }
    /// The frame carries no CRC7 of its own (R3, R4: the CRC field is 1111111).
    pub fn fixed_crc(self) -> bool {
        matches!(self, RespKind::R3 | RespKind::R4)
    }
}

pub fn push(out: &mut Vec<bool>, v: u64, n: u32) {
    for i in (0..n).rev() {
        out.push((v >> i) & 1 != 0);
    }
}

/// A host command frame: start 0, transmitter 1, index, argument, CRC7, end 1 (48 bits).
pub fn cmd_bits(idx: u8, arg: u32) -> Vec<bool> {
    let mut v = Vec::with_capacity(48);
    push(&mut v, 0b01, 2);
    push(&mut v, u64::from(idx & 0x3f), 6);
    push(&mut v, u64::from(arg), 32);
    push(&mut v, u64::from(frame_crc7(true, idx, arg)), 7);
    v.push(true);
    v
}

/// A 48-bit card response: start 0, transmitter 0, index (111111 for R3 / R4), argument field, CRC7 (1111111 when `fixed`), end 1.
pub fn resp48(idx: u8, arg: u32, fixed: bool) -> Vec<bool> {
    let mut v = Vec::with_capacity(48);
    push(&mut v, 0b00, 2);
    let i = if fixed { 0x3f } else { idx & 0x3f };
    push(&mut v, u64::from(i), 6);
    push(&mut v, u64::from(arg), 32);
    push(&mut v, if fixed { 0x7f } else { u64::from(frame_crc7(false, i, arg)) }, 7);
    v.push(true);
    v
}

/// R2: start 0, transmitter 0, 111111, bits 127..1 of the CID / CSD register, end 1 (136 bits).
pub fn resp136(reg: u128) -> Vec<bool> {
    let mut v = Vec::with_capacity(136);
    push(&mut v, 0b00_111111, 8);
    for i in (1..128).rev() {
        v.push((reg >> i) & 1 != 0);
    }
    v.push(true);
    v
}

/// A parsed 48-bit frame (command or response).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Frame {
    pub tx: bool,
    pub idx: u8,
    pub arg: u32,
    pub crc: u8,
    pub end: bool,
    /// The CRC7 field matches the content.
    pub crc_ok: bool,
}

pub fn parse48(bits: &[bool]) -> Frame {
    let g = |lo: usize, n: usize| bits[lo..lo + n].iter().fold(0u64, |a, &b| a << 1 | u64::from(b));
    let tx = bits[1];
    let idx = g(2, 6) as u8;
    let arg = g(8, 32) as u32;
    let crc = g(40, 7) as u8;
    Frame { tx, idx, arg, crc, end: bits[47], crc_ok: crc == frame_crc7(tx, idx, arg) }
}

/// Bits 127..1 of an R2 frame as `reg` (bit 0 = 0).
pub fn parse136(bits: &[bool]) -> u128 {
    bits[8..135].iter().fold(0u128, |a, &b| a << 1 | u128::from(b)) << 1
}

/// The CRC7 inside a CID / CSD register (bits 7:1) matches bits 127:8.
pub fn reg_crc_ok(reg: u128) -> bool {
    let body: Vec<u8> = (0..15).map(|i| (reg >> (8 * (15 - i))) as u8).collect();
    let c = periph::sd::crc::crc7(&body);
    (reg >> 1) as u8 & 0x7f == c
}

/// Decode the cycles of one data block (start .. end) of `len` payload bytes. Returns the payload, whether every line's CRC16 is right and
/// whether the start and end bits are right. `None` when the cycle count is not the block's.
pub fn decode_block(cycles: &[u8], wide: bool, len: usize) -> Option<(Vec<u8>, bool, bool)> {
    let n = if wide { 2 * len } else { 8 * len };
    if cycles.len() != 1 + n + 16 + 1 {
        return None;
    }
    let se_ok = cycles[0] & if wide { 0xf } else { 1 } == 0 && cycles[n + 17] & if wide { 0xf } else { 1 } == if wide { 0xf } else { 1 };
    let body = &cycles[1..=n];
    let mut data = vec![0u8; len];
    for (i, &c) in body.iter().enumerate() {
        if wide {
            data[i / 2] |= (c & 0xf) << if i % 2 == 0 { 4 } else { 0 };
        } else {
            data[i / 8] |= (c & 1) << (7 - i % 8);
        }
    }
    let crc = &cycles[n + 1..n + 17];
    let ok = if wide {
        let want = crc16_wide(&data);
        (0..4).all(|l| (0..16).all(|i| (crc[i] >> l) & 1 == ((want[l] >> (15 - i)) & 1) as u8))
    } else {
        let want = crc16(&data);
        (0..16).all(|i| crc[i] & 1 == ((want >> (15 - i)) & 1) as u8)
    };
    Some((data, ok, se_ok))
}

/// Cycles of a data block whose CRC16 is wrong (the first CRC bit inverted) for fault injection.
pub fn block_cycles_bad_crc(data: &[u8], wide: bool) -> Vec<u8> {
    let mut v = block_cycles(data, wide);
    let n = if wide { 2 * data.len() } else { 8 * data.len() };
    v[n + 1] ^= if wide { 0xf } else { 1 };
    v
}

/// The CRC status token cycles on DAT0: start 0, three status bits, end 1.
pub fn crc_status_bits(status: u8) -> [bool; 5] {
    [false, status & 4 != 0, status & 2 != 0, status & 1 != 0, true]
}

/// CRC status codes (Physical Layer 4.7.2 / 4.11.3): 010 accepted, 101 CRC error, 110 programming error.
pub const CRCST_OK: u8 = 0b010;
pub const CRCST_CRC: u8 = 0b101;
pub const CRCST_WR: u8 = 0b110;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cmd_frame_round_trip() {
        let f = parse48(&cmd_bits(17, 0x1234_5678));
        assert_eq!((f.idx, f.arg, f.crc_ok, f.end, f.tx), (17, 0x1234_5678, true, true, true));
        // CMD0 with argument 0 has the well known CRC 0x4A (frame byte 0x95)
        assert_eq!(parse48(&cmd_bits(0, 0)).crc, 0x4a);
    }

    #[test]
    fn block_round_trip_narrow_and_wide() {
        let d: Vec<u8> = (0..16).map(|i| i * 17).collect();
        for wide in [false, true] {
            let (got, ok, se) = decode_block(&block_cycles(&d, wide), wide, 16).unwrap();
            assert_eq!((got, ok, se), (d.clone(), true, true));
            let (_, ok, _) = decode_block(&block_cycles_bad_crc(&d, wide), wide, 16).unwrap();
            assert!(!ok);
        }
    }

    #[test]
    fn r2_register_crc() {
        let mut reg: u128 = 0x1234_5678_9abc_def0_0fed_cba9_8765_4300;
        let body: Vec<u8> = (0..15).map(|i| (reg >> (8 * (15 - i))) as u8).collect();
        reg |= u128::from(periph::sd::crc::crc7(&body)) << 1 | 1;
        assert!(reg_crc_ok(reg));
        assert!(!reg_crc_ok(reg ^ (1 << 40)));
        assert_eq!(parse136(&resp136(reg)) | 1, reg);
    }
}
