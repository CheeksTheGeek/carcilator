// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! DDR5 SPD contents (JESD400-5D.01, release 1.4): the base block (bytes 0~191), the common module block (192~235) and the end of the
//! module-specific area, the CRC (bytes 510 / 511 over 0~509), a part-description builder for reference RDIMM / UDIMM / CUDIMM images and
//! the validity rules with a negative image per rule.
//!
//! Scope (documented gap): the module-specific annex bytes 240~447 are not field-validated (the annex layouts are not transcribed); the
//! base-block rules cover the key bytes, density / width codes, the clock and core timing bytes (20~39) and the CL mask (24~28).

use crate::rules;

rules! { SpdRule;
    S1 => ("SPD5-S1", "byte 0 bits 6~4 (SPD bytes total) must be 001~100 (256 / 512 / 1024 / 2048) and at least 512", "JESD400-5D 8.1.1 Table 18, 7 (address map up to byte 511)"),
    S2 => ("SPD5-S2", "byte 1 (SPD revision) has encoding level 1 or higher (production) and is not 0xFF", "JESD400-5D 8.1.2 Table 19"),
    S3 => ("SPD5-S3", "key byte 2 is 0x12 (DDR5 SDRAM)", "JESD400-5D 8.1.3 Table 20"),
    S4 => ("SPD5-S4", "key byte 3 bits 3~0 (base module type) is a defined code 0001~1011", "JESD400-5D 8.1.4 Table 21"),
    S5 => ("SPD5-S5", "key byte 3 bit 7 = 0 requires bits 6~4 = 000 (not hybrid)", "JESD400-5D 8.1.4 Table 21"),
    S6 => ("SPD5-S6", "bytes 448~509 are programmed 0", "JESD400-5D 7 (Block 7)"),
    S7 => ("SPD5-S7", "bytes 510 / 511 hold the CRC-16 (0x1021) of bytes 0~509, LSB first", "JESD400-5D 7 (CRC)"),
    S8 => ("SPD5-S8", "tCKAVGmin (bytes 20~21) is nonzero and not above tCKAVGmax (bytes 22~23)", "JESD400-5D 8.1.21, 8.1.22"),
    S9 => ("SPD5-S9", "tAA, tRCD, tRP, tRAS, tRC minimum (bytes 30~39) are nonzero", "JESD400-5D 8.1 (bytes 30~39)"),
    S10 => ("SPD5-S10", "tRC(min) = tRAS(min) + tRP(min) (consistency of bytes 34~39)", "defined here: consistency of JESD400-5D bytes 34~39 with JESD79-5 tRC = tRAS + tRP"),
    S11 => ("SPD5-S11", "CAS latency mask (bytes 24~28) has at least one supported CL", "JESD400-5D 8.1 (bytes 24~28)"),
    S12 => ("SPD5-S12", "byte 4 bits 4~0 (first SDRAM density) is a defined code 00001~01000", "JESD400-5D 8.1.5"),
    S13 => ("SPD5-S13", "byte 6 bits 7~5 (first SDRAM I/O width) is a defined code 000~011", "JESD400-5D 8.1.7"),
    S14 => ("SPD5-S14", "byte 192 (SPD revision for the module block) has encoding level 1 or higher", "JESD400-5D 11.1"),
    S15 => ("SPD5-S15", "byte 193 (hashing sequence) bits 7~3 are 0", "JESD400-5D 11.2 Table 92"),
    S16 => ("SPD5-S16", "module manufacturer ID (bytes 512 / 513) is programmed (nonzero)", "JESD400-5D Table 14 (bytes 512~513)"),
    P1 => ("SPD5-P1", "SPD NVM blocks 0~8 are write protected after programming (MR12 bits 7~0 and MR13 bit 0)", "JESD400-5D 7 (write protect blocks 0 through 8 from revision 1.1)"),
}

pub const LEN: usize = 1024;

/// CRC-16 as in JESD400-5D 7: crc ^= byte << 8; 8 x (crc = crc & 0x8000 ? crc << 1 ^ 0x1021 : crc << 1).
pub fn crc16(data: &[u8]) -> u16 {
    let mut crc = 0u16;
    for &b in data {
        crc ^= u16::from(b) << 8;
        for _ in 0..8 {
            crc = if crc & 0x8000 != 0 { (crc << 1) ^ 0x1021 } else { crc << 1 };
        }
    }
    crc
}

/// Module types of key byte 3 bits 3~0.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModType {
    Rdimm = 1,
    Udimm = 2,
    Sodimm = 3,
    Lrdimm = 4,
    Cudimm = 5,
    Csodimm = 6,
    Mrdimm = 7,
}

#[derive(Clone, Debug)]
pub struct Spd5(pub [u8; LEN]);

fn put16(b: &mut [u8], at: usize, v: u16) {
    b[at] = v as u8;
    b[at + 1] = (v >> 8) as u8;
}

impl Spd5 {
    pub fn seal(&mut self) {
        let c = crc16(&self.0[..510]);
        put16(&mut self.0, 510, c);
    }

    /// A reference image: 16 Gb x8 DDR5-4800 (tCK 416 ps), CL mask CL 40, tAA 16 ns, tRCD / tRP 16 ns, tRAS 32 ns, tRC 48 ns.
    pub fn reference(t: ModType) -> Spd5 {
        let mut b = [0u8; LEN];
        b[0] = 0x30; // 1024 bytes (011), beta level 0
        b[1] = 0x12;
        b[2] = 0x12;
        b[3] = t as u8;
        b[4] = 0x04; // 16 Gb, 1 die
        b[5] = 0x00;
        b[6] = 0x20; // x8
        put16(&mut b, 20, 416);
        put16(&mut b, 22, 1010);
        b[24] = 0x40; // CL 40 supported (mask bit 10)
        b[25] = 0x00;
        put16(&mut b, 30, 16000);
        put16(&mut b, 32, 16000);
        put16(&mut b, 34, 16000);
        put16(&mut b, 36, 32000);
        put16(&mut b, 38, 48000);
        b[192] = 0x10;
        b[193] = 0x00;
        b[232] = 0x00;
        b[234] = 0x01;
        b[235] = 0x20; // 2 x 32-bit sub-channels, 0 ECC bits
        b[512] = 0x80;
        b[513] = 0xAD; // JEP-106 style manufacturer bytes (reference values, "defined here")
        let mut s = Spd5(b);
        s.seal();
        s
    }

    pub fn module_type(&self) -> u8 {
        self.0[3] & 0x0f
    }
}

/// Rule check of an image; returns the violated rules (each once).
pub fn check(img: &[u8; LEN]) -> Vec<SpdRule> {
    let mut v = Vec::new();
    let w = |a: usize| u16::from(img[a]) | (u16::from(img[a + 1]) << 8);
    let sz = (img[0] >> 4) & 7;
    if !(1..=4).contains(&sz) || sz < 2 {
        v.push(SpdRule::S1);
    }
    if img[1] >> 4 == 0 || img[1] == 0xFF {
        v.push(SpdRule::S2);
    }
    if img[2] != 0x12 {
        v.push(SpdRule::S3);
    }
    if !(1..=11).contains(&(img[3] & 0x0f)) {
        v.push(SpdRule::S4);
    }
    if img[3] & 0x80 == 0 && img[3] & 0x70 != 0 {
        v.push(SpdRule::S5);
    }
    if img[448..510].iter().any(|&b| b != 0) {
        v.push(SpdRule::S6);
    }
    if w(510) != crc16(&img[..510]) {
        v.push(SpdRule::S7);
    }
    if w(20) == 0 || w(20) > w(22) {
        v.push(SpdRule::S8);
    }
    if [30, 32, 34, 36, 38].iter().any(|&a| w(a) == 0) {
        v.push(SpdRule::S9);
    }
    if w(38) != w(36).wrapping_add(w(34)) {
        v.push(SpdRule::S10);
    }
    if img[24..29].iter().all(|&b| b == 0) {
        v.push(SpdRule::S11);
    }
    if !(1..=8).contains(&(img[4] & 0x1f)) {
        v.push(SpdRule::S12);
    }
    if (img[6] >> 5) > 3 {
        v.push(SpdRule::S13);
    }
    if img[192] >> 4 == 0 {
        v.push(SpdRule::S14);
    }
    if img[193] & 0xf8 != 0 {
        v.push(SpdRule::S15);
    }
    if img[512] == 0 && img[513] == 0 {
        v.push(SpdRule::S16);
    }
    v
}

/// The write-protect rule P1: judged from the hub's protect bits.
pub fn check_wp(wp: u16) -> Vec<SpdRule> {
    if wp & 0x1ff == 0x1ff { vec![] } else { vec![SpdRule::P1] }
}

/// The image that breaks exactly `rule` (the CRC is re-sealed unless the rule is S7); `None` for P1 (a device property).
pub fn negative(rule: SpdRule, t: ModType) -> Option<[u8; LEN]> {
    let mut s = Spd5::reference(t);
    let b = &mut s.0;
    match rule {
        SpdRule::S1 => b[0] = 0x10,
        SpdRule::S2 => b[1] = 0x05,
        SpdRule::S3 => b[2] = 0x11,
        SpdRule::S4 => b[3] = (b[3] & 0xf0) | 0x0f,
        SpdRule::S5 => b[3] |= 0x20,
        SpdRule::S6 => b[500] = 1,
        SpdRule::S7 => {
            s.0[100] ^= 0x01;
            return Some(s.0);
        }
        SpdRule::S8 => put16(b, 22, 400),
        SpdRule::S9 => put16(b, 32, 0),
        SpdRule::S10 => put16(b, 38, 47000),
        SpdRule::S11 => b[24] = 0,
        SpdRule::S12 => b[4] = 0x1f,
        SpdRule::S13 => b[6] = 0xe0,
        SpdRule::S14 => b[192] = 0x05,
        SpdRule::S15 => b[193] = 0x08,
        SpdRule::S16 => {
            b[512] = 0;
            b[513] = 0;
        }
        SpdRule::P1 => return None,
    }
    s.seal();
    Some(s.0)
}
