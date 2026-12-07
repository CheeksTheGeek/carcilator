// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The Frame Information Structures of clause 10.5: builders, parsers and the layout checks (type values of Figure 274, lengths, reserved
//! fields, direction).

/// FIS type values (Figure 274).
pub const T_REG_H2D: u8 = 0x27;
pub const T_REG_D2H: u8 = 0x34;
pub const T_DMA_ACT: u8 = 0x39;
pub const T_DMA_SETUP: u8 = 0x41;
pub const T_DATA: u8 = 0x46;
pub const T_BIST: u8 = 0x58;
pub const T_PIO_SETUP: u8 = 0x5F;
pub const T_SDB: u8 = 0xA1;
/// Reserved (A6h, B8h, BFh, D9h) and vendor specific (C7h, D4h) values of Figure 274.
pub const T_RESERVED: [u8; 4] = [0xA6, 0xB8, 0xBF, 0xD9];
pub const T_VENDOR: [u8; 2] = [0xC7, 0xD4];
/// 10.5.12.2: a Data FIS carries 1 to 2 048 Dwords.
pub const DATA_MAX_DWORDS: usize = 2048;

/// Status register bits.
pub mod st {
    pub const ERR: u8 = 0x01;
    pub const IDX: u8 = 0x02;
    pub const CORR: u8 = 0x04;
    pub const DRQ: u8 = 0x08;
    pub const DSC: u8 = 0x10;
    pub const DF: u8 = 0x20;
    pub const DRDY: u8 = 0x40;
    pub const BSY: u8 = 0x80;
}

/// Register Host to Device FIS (10.5.5).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RegH2D {
    pub pm: u8,
    /// The C bit: the FIS carries a command (true) or the Device Control register (false).
    pub c: bool,
    pub command: u8,
    pub features: u16,
    pub lba: u64,
    pub device: u8,
    pub count: u16,
    pub icc: u8,
    pub control: u8,
    pub aux: u32,
}

/// Register Device to Host FIS (10.5.6).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RegD2H {
    pub pm: u8,
    pub i: bool,
    pub status: u8,
    pub error: u8,
    pub lba: u64,
    pub device: u8,
    pub count: u16,
}

/// Set Device Bits FIS (10.5.7).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Sdb {
    pub pm: u8,
    pub n: bool,
    pub i: bool,
    /// Status-Hi (bits 6:4 of Status) and Status-Lo (bits 2:0), as the 3-bit field values.
    pub status_hi: u8,
    pub status_lo: u8,
    pub error: u8,
    /// The second Dword: SActive bits (ACT) for native queued commands (13.6.4.2).
    pub act: u32,
}

/// DMA Setup FIS (10.5.9).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DmaSetup {
    pub pm: u8,
    pub a: bool,
    pub i: bool,
    pub d: bool,
    pub buf_id: u64,
    pub offset: u32,
    pub count: u32,
}

/// PIO Setup FIS (10.5.11).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PioSetup {
    pub pm: u8,
    pub i: bool,
    pub d: bool,
    pub status: u8,
    pub error: u8,
    pub lba: u64,
    pub device: u8,
    pub count: u16,
    pub e_status: u8,
    pub transfer_count: u16,
}

/// BIST Activate FIS (10.5.10).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Bist {
    pub pm: u8,
    /// Pattern definition byte: T A S L F P R V (bit 7 .. 0).
    pub pattern: u8,
    pub data1: u32,
    pub data2: u32,
}

impl Bist {
    pub const V: u8 = 1;
    pub const P: u8 = 4;
    pub const F: u8 = 8;
    pub const L: u8 = 16;
    pub const S: u8 = 32;
    pub const A: u8 = 64;
    pub const T: u8 = 128;
}

/// A decoded FIS.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fis {
    RegH2D(RegH2D),
    RegD2H(RegD2H),
    DmaActivate { pm: u8 },
    DmaSetup(DmaSetup),
    Bist(Bist),
    PioSetup(PioSetup),
    Sdb(Sdb),
    Data { pm: u8, data: Vec<u32> },
}

fn b(w: u32, i: u32) -> u8 {
    (w >> (8 * i)) as u8
}

fn pack(b0: u8, b1: u8, b2: u8, b3: u8) -> u32 {
    u32::from(b0) | u32::from(b1) << 8 | u32::from(b2) << 16 | u32::from(b3) << 24
}

impl Fis {
    /// The Dwords of the FIS (without CRC).
    pub fn dwords(&self) -> Vec<u32> {
        match self {
            Fis::RegH2D(r) => vec![
                pack(T_REG_H2D, u8::from(r.c) << 7 | (r.pm & 15), r.command, r.features as u8),
                pack(r.lba as u8, (r.lba >> 8) as u8, (r.lba >> 16) as u8, r.device),
                pack((r.lba >> 24) as u8, (r.lba >> 32) as u8, (r.lba >> 40) as u8, (r.features >> 8) as u8),
                pack(r.count as u8, (r.count >> 8) as u8, r.icc, r.control),
                r.aux,
            ],
            Fis::RegD2H(r) => vec![
                pack(T_REG_D2H, u8::from(r.i) << 6 | (r.pm & 15), r.status, r.error),
                pack(r.lba as u8, (r.lba >> 8) as u8, (r.lba >> 16) as u8, r.device),
                pack((r.lba >> 24) as u8, (r.lba >> 32) as u8, (r.lba >> 40) as u8, 0),
                pack(r.count as u8, (r.count >> 8) as u8, 0, 0),
                0,
            ],
            Fis::DmaActivate { pm } => vec![pack(T_DMA_ACT, pm & 15, 0, 0)],
            Fis::DmaSetup(d) => vec![
                pack(T_DMA_SETUP, u8::from(d.a) << 7 | u8::from(d.i) << 6 | u8::from(d.d) << 5 | (d.pm & 15), 0, 0),
                d.buf_id as u32,
                (d.buf_id >> 32) as u32,
                0,
                d.offset,
                d.count,
                0,
            ],
            Fis::Bist(x) => vec![pack(T_BIST, x.pm & 15, x.pattern, 0), x.data1, x.data2],
            Fis::PioSetup(p) => vec![
                pack(T_PIO_SETUP, u8::from(p.i) << 6 | u8::from(p.d) << 5 | (p.pm & 15), p.status, p.error),
                pack(p.lba as u8, (p.lba >> 8) as u8, (p.lba >> 16) as u8, p.device),
                pack((p.lba >> 24) as u8, (p.lba >> 32) as u8, (p.lba >> 40) as u8, 0),
                pack(p.count as u8, (p.count >> 8) as u8, 0, p.e_status),
                u32::from(p.transfer_count),
            ],
            Fis::Sdb(s) => vec![pack(T_SDB, u8::from(s.n) << 7 | u8::from(s.i) << 6 | (s.pm & 15), (s.status_hi & 7) << 4 | (s.status_lo & 7), s.error), s.act],
            Fis::Data { pm, data } => {
                let mut v = vec![pack(T_DATA, pm & 15, 0, 0)];
                v.extend_from_slice(data);
                v
            }
        }
    }

    /// Decode a FIS; `None` when the type is not one of Figure 274 or the length does not fit the type.
    pub fn parse(w: &[u32]) -> Option<Fis> {
        let t = *w.first()? as u8;
        let pm = b(w[0], 1) & 15;
        let want = |n: usize| (w.len() == n).then_some(());
        Some(match t {
            T_REG_H2D => {
                want(5)?;
                Fis::RegH2D(RegH2D {
                    pm,
                    c: b(w[0], 1) & 0x80 != 0,
                    command: b(w[0], 2),
                    features: u16::from(b(w[0], 3)) | u16::from(b(w[2], 3)) << 8,
                    lba: u64::from(b(w[1], 0)) | u64::from(b(w[1], 1)) << 8 | u64::from(b(w[1], 2)) << 16 | u64::from(b(w[2], 0)) << 24 | u64::from(b(w[2], 1)) << 32 | u64::from(b(w[2], 2)) << 40,
                    device: b(w[1], 3),
                    count: u16::from(b(w[3], 0)) | u16::from(b(w[3], 1)) << 8,
                    icc: b(w[3], 2),
                    control: b(w[3], 3),
                    aux: w[4],
                })
            }
            T_REG_D2H => {
                want(5)?;
                Fis::RegD2H(RegD2H {
                    pm,
                    i: b(w[0], 1) & 0x40 != 0,
                    status: b(w[0], 2),
                    error: b(w[0], 3),
                    lba: u64::from(b(w[1], 0)) | u64::from(b(w[1], 1)) << 8 | u64::from(b(w[1], 2)) << 16 | u64::from(b(w[2], 0)) << 24 | u64::from(b(w[2], 1)) << 32 | u64::from(b(w[2], 2)) << 40,
                    device: b(w[1], 3),
                    count: u16::from(b(w[3], 0)) | u16::from(b(w[3], 1)) << 8,
                })
            }
            T_DMA_ACT => {
                want(1)?;
                Fis::DmaActivate { pm }
            }
            T_DMA_SETUP => {
                want(7)?;
                Fis::DmaSetup(DmaSetup { pm, a: b(w[0], 1) & 0x80 != 0, i: b(w[0], 1) & 0x40 != 0, d: b(w[0], 1) & 0x20 != 0, buf_id: u64::from(w[1]) | u64::from(w[2]) << 32, offset: w[4], count: w[5] })
            }
            T_BIST => {
                want(3)?;
                Fis::Bist(Bist { pm, pattern: b(w[0], 2), data1: w[1], data2: w[2] })
            }
            T_PIO_SETUP => {
                want(5)?;
                Fis::PioSetup(PioSetup {
                    pm,
                    i: b(w[0], 1) & 0x40 != 0,
                    d: b(w[0], 1) & 0x20 != 0,
                    status: b(w[0], 2),
                    error: b(w[0], 3),
                    lba: u64::from(b(w[1], 0)) | u64::from(b(w[1], 1)) << 8 | u64::from(b(w[1], 2)) << 16 | u64::from(b(w[2], 0)) << 24 | u64::from(b(w[2], 1)) << 32 | u64::from(b(w[2], 2)) << 40,
                    device: b(w[1], 3),
                    count: u16::from(b(w[3], 0)) | u16::from(b(w[3], 1)) << 8,
                    e_status: b(w[3], 3),
                    transfer_count: w[4] as u16,
                })
            }
            T_SDB => {
                want(2)?;
                Fis::Sdb(Sdb { pm, n: b(w[0], 1) & 0x80 != 0, i: b(w[0], 1) & 0x40 != 0, status_hi: (b(w[0], 2) >> 4) & 7, status_lo: b(w[0], 2) & 7, error: b(w[0], 3), act: w[1] })
            }
            T_DATA => {
                if w.len() < 2 || w.len() > 1 + DATA_MAX_DWORDS {
                    return None;
                }
                Fis::Data { pm, data: w[1..].to_vec() }
            }
            _ => return None,
        })
    }
}

/// Which side transmits a FIS.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Dir {
    H2D,
    D2H,
}

/// Defects of a received / transmitted FIS found by the layout checks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Issue {
    /// The type is not defined, reserved or vendor specific in Figure 274.
    UnknownType(u8),
    /// The length (Dwords, without CRC) does not fit the type.
    Length { t: u8, n: usize },
    /// A reserved field is not zero.
    ReservedNonZero,
    /// The type is sent in a direction that Figure 274 does not give it.
    WrongDirection(u8),
    /// A D2H FIS carries a non-zero PM Port (endpoint device).
    PmPort,
    /// DMA Setup: bits 1:0 of the buffer offset or bit 0 of the transfer count set (10.5.9.1).
    DmaSetupAlign,
    /// BIST Activate: the F, L and T bits are not mutually exclusive, or A / S / P without T (Table 99).
    BistMode,
    /// Data FIS with 0 or more than 2 048 payload Dwords.
    DataLength,
}

/// Mask of the reserved bits of each Dword of each FIS type (a set bit is a bit that shall be zero).
fn reserved_mask(t: u8) -> &'static [u32] {
    match t {
        // byte 1 bits 6:4 (R R R after the C bit)
        T_REG_H2D => &[0x0000_7000, 0, 0, 0, 0],
        // byte 1 bits 7, 5, 4; Dword 2 byte 3; Dword 3 bytes 3, 2; Dword 4
        T_REG_D2H => &[0x0000_B000, 0, 0xFF00_0000, 0xFFFF_0000, 0xFFFF_FFFF],
        T_DMA_ACT => &[0xFFFF_F000],
        T_DMA_SETUP => &[0xFFFF_1000, 0, 0, 0xFFFF_FFFF, 0x0000_0003, 0x0000_0001, 0xFFFF_FFFF],
        T_BIST => &[0xFF02_F000, 0, 0],
        T_PIO_SETUP => &[0x0000_9000, 0, 0xFF00_0000, 0x00FF_0000, 0xFFFF_0000],
        // Status byte bits 7 and 3, byte 1 bits 5:4
        T_SDB => &[0x0088_3000, 0],
        T_DATA => &[0xFFFF_F000],
        _ => &[],
    }
}

/// The layout checks of a FIS (without CRC) sent by `dir`.
pub fn check(w: &[u32], dir: Dir) -> Vec<Issue> {
    let mut v = vec![];
    let Some(&w0) = w.first() else { return v };
    let t = w0 as u8;
    let expect_len = match t {
        T_REG_H2D | T_REG_D2H | T_PIO_SETUP => Some(5),
        T_DMA_ACT => Some(1),
        T_DMA_SETUP => Some(7),
        T_BIST => Some(3),
        T_SDB => Some(2),
        T_DATA => None,
        // vendor specific types (Figure 274) have no layout here
        x if T_VENDOR.contains(&x) => return v,
        _ => {
            v.push(Issue::UnknownType(t));
            return v;
        }
    };
    if let Some(n) = expect_len {
        if w.len() != n {
            v.push(Issue::Length { t, n: w.len() });
        }
    } else if w.len() < 2 || w.len() > 1 + DATA_MAX_DWORDS {
        v.push(Issue::DataLength);
    }
    let ok_dir = match t {
        T_REG_H2D => dir == Dir::H2D,
        T_REG_D2H | T_DMA_ACT | T_PIO_SETUP | T_SDB => dir == Dir::D2H,
        _ => true,
    };
    if !ok_dir {
        v.push(Issue::WrongDirection(t));
    }
    let masks = reserved_mask(t);
    let mut res = false;
    for (i, m) in masks.iter().enumerate() {
        if let Some(x) = w.get(i) {
            if x & m != 0 {
                res = true;
            }
        }
    }
    if res {
        v.push(Issue::ReservedNonZero);
    }
    if dir == Dir::D2H && t != T_REG_H2D && (w0 >> 8) & 15 != 0 {
        v.push(Issue::PmPort);
    }
    if t == T_DMA_SETUP && w.len() == 7 && (w[4] & 3 != 0 || w[5] & 1 != 0) {
        v.push(Issue::DmaSetupAlign);
    }
    if t == T_BIST && w.len() == 3 {
        let p = b(w0, 2);
        let mode = u8::from(p & Bist::F != 0) + u8::from(p & Bist::L != 0) + u8::from(p & Bist::T != 0);
        let vendor = p & Bist::V != 0;
        if !vendor && (mode > 1 || (p & (Bist::A | Bist::S | Bist::P) != 0 && p & Bist::T == 0)) {
            v.push(Issue::BistMode);
        }
    }
    v
}
