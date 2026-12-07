// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The SCSI command subset a USB mass storage function carries (Bulk-Only Transport and UAS): command descriptor block parsing, the
//! data a device intends to move for a command ([`Intent`], what the thirteen cases of BOT 6.7 compare against), a RAM-disk target
//! ([`Disk`]) and the fixed-format sense data.
//!
//! Sources: the SCSI command standards (SPC / SBC) are not part of the specification set; the layouts below are "defined here" from the
//! command tables of `usbcts/MSC-compliance-1.1a.txt` (4.2: Inquiry 12h, Request Sense 03h, Test Unit Ready 00h, Mode Sense(10) 5Ah,
//! Read(10) 28h, Read Capacity(10) 25h, Read Capacity(16) 9Eh, Write(10) 2Ah, Mode Sense(6) 1Ah, Prevent/Allow 1Eh, Start/Stop 1Bh,
//! Synchronize Cache 35h, Verify 2Fh) and `usbclass/usbmass-ufi10.txt` (the UFI command set, same opcodes and the 12-byte layouts).

use crate::bytes::{B, Prng};
use std::collections::BTreeMap;

pub mod op {
    pub const TEST_UNIT_READY: u8 = 0x00;
    pub const REQUEST_SENSE: u8 = 0x03;
    pub const INQUIRY: u8 = 0x12;
    pub const MODE_SENSE6: u8 = 0x1A;
    pub const START_STOP: u8 = 0x1B;
    pub const PREVENT_ALLOW: u8 = 0x1E;
    pub const READ_CAPACITY10: u8 = 0x25;
    pub const READ10: u8 = 0x28;
    pub const WRITE10: u8 = 0x2A;
    pub const VERIFY10: u8 = 0x2F;
    pub const SYNC_CACHE10: u8 = 0x35;
    pub const MODE_SENSE10: u8 = 0x5A;
    pub const READ16: u8 = 0x88;
    pub const WRITE16: u8 = 0x8A;
    pub const SERVICE_ACTION_IN16: u8 = 0x9E;
    pub const REPORT_LUNS: u8 = 0xA0;
}

/// Sense keys.
pub const SK_NO_SENSE: u8 = 0;
pub const SK_NOT_READY: u8 = 2;
pub const SK_ILLEGAL_REQUEST: u8 = 5;

/// What a device intends to move for a command (BOT 6.7: Dn, Di, Do).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Intent {
    /// Dn: no data.
    None,
    /// Di with exactly this many bytes.
    In(usize),
    /// Di: at most this many (an allocation length; the device sends what it has).
    InMax(usize),
    /// Do with exactly this many bytes.
    Out(usize),
}

/// The length of the command block of an operation code (SCSI group code: bits 7..5 of the opcode), `None` for a group the subset does
/// not carry.
pub fn cdb_len(opcode: u8) -> Option<usize> {
    match opcode >> 5 {
        0 => Some(6),
        1 | 2 => Some(10),
        4 => Some(16),
        5 => Some(12),
        _ => None,
    }
}

/// Fixed block size and capacity defaults of the model target (defined here).
pub const BLOCK: u32 = 512;
pub const BLOCKS: u64 = 4096;

/// Standard INQUIRY data (36 bytes, defined here).
pub fn inquiry_data() -> Vec<u8> {
    let mut v = vec![0x00, 0x00, 0x05, 0x02, 31, 0, 0, 0];
    v.extend_from_slice(b"CARC    ");
    v.extend_from_slice(b"USB CLASS DISK  ");
    v.extend_from_slice(b"0001");
    v
}

/// The device's answer to a command.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Exec {
    /// 0 good, 1 check condition (command failed).
    pub status: u8,
    pub data_in: Vec<u8>,
}

/// A RAM disk with deterministic content (block `lba` reads as a function of `lba` until written).
pub struct Disk {
    pub blocks: u64,
    pub bs: u32,
    pub salt: u64,
    mem: BTreeMap<u64, Vec<u8>>,
    sense: (u8, u8, u8),
    pub writes: u64,
    pub reads: u64,
    /// Defect: READ CAPACITY(10) reports one block too many (a rule of the checker compares it with READ CAPACITY(16)).
    pub rc10_off_by_one: bool,
}

impl Disk {
    pub fn new(salt: u64) -> Disk {
        Disk { blocks: BLOCKS, bs: BLOCK, salt, mem: BTreeMap::new(), sense: (0, 0, 0), writes: 0, reads: 0, rc10_off_by_one: false }
    }

    /// The initial content of a block.
    pub fn pattern(&self, lba: u64) -> Vec<u8> {
        let mut p = Prng::new(self.salt ^ lba.wrapping_mul(0x1_0000_0001));
        p.bytes(self.bs as usize)
    }

    pub fn block(&self, lba: u64) -> Vec<u8> {
        self.mem.get(&lba).cloned().unwrap_or_else(|| self.pattern(lba))
    }

    fn fail(&mut self, key: u8, asc: u8, ascq: u8) -> Exec {
        self.sense = (key, asc, ascq);
        Exec { status: 1, data_in: Vec::new() }
    }

    fn good(&mut self, data: Vec<u8>) -> Exec {
        Exec { status: 0, data_in: data }
    }

    /// (lba, block count) of a READ / WRITE / VERIFY command block.
    pub fn span(cdb: &[u8]) -> Option<(u64, u64)> {
        let b = B(cdb);
        match b.u8(0) {
            op::READ10 | op::WRITE10 | op::VERIFY10 => Some((u64::from(be32(&b, 2)), u64::from(b.u8(7)) << 8 | u64::from(b.u8(8)))),
            op::READ16 | op::WRITE16 => Some((be64(&b, 2), u64::from(be32(&b, 10)))),
            _ => None,
        }
    }

    /// What the device intends to move for `cdb` (assuming the command is valid and in range).
    pub fn intent(&self, cdb: &[u8]) -> Intent {
        intent(cdb, self.bs as usize)
    }

    /// Execute a command (`out` is the Data-Out data, complete).
    pub fn run(&mut self, cdb: &[u8], out: &[u8]) -> Exec {
        let b = B(cdb);
        match b.u8(0) {
            op::TEST_UNIT_READY | op::PREVENT_ALLOW | op::START_STOP | op::SYNC_CACHE10 => self.good(Vec::new()),
            op::VERIFY10 => match Disk::span(cdb) {
                Some((l, n)) if l + n <= self.blocks => self.good(Vec::new()),
                _ => self.fail(SK_ILLEGAL_REQUEST, 0x21, 0),
            },
            op::REQUEST_SENSE => {
                let (k, a, q) = std::mem::take(&mut self.sense);
                let mut v = vec![0x70, 0, k, 0, 0, 0, 0, 10, 0, 0, 0, 0, a, q, 0, 0, 0, 0];
                v.truncate(usize::from(b.u8(4)));
                self.good(v)
            }
            op::INQUIRY => {
                let alloc = usize::from(b.u16(3).swap_bytes());
                let mut v = if b.u8(1) & 1 == 0 {
                    if b.u8(2) != 0 {
                        return self.fail(SK_ILLEGAL_REQUEST, 0x24, 0);
                    }
                    inquiry_data()
                } else if b.u8(2) == 0 {
                    vec![0, 0, 0, 2, 0x00, 0x80]
                } else if b.u8(2) == 0x80 {
                    let s = b"0123456789AB";
                    let mut v = vec![0, 0x80, 0, s.len() as u8];
                    v.extend_from_slice(s);
                    v
                } else {
                    return self.fail(SK_ILLEGAL_REQUEST, 0x24, 0);
                };
                v.truncate(alloc);
                self.good(v)
            }
            op::MODE_SENSE6 => {
                let mut v = vec![3, 0, 0, 0];
                v.truncate(usize::from(b.u8(4)));
                self.good(v)
            }
            op::MODE_SENSE10 => {
                let mut v = vec![0, 6, 0, 0, 0, 0, 0, 0];
                v.truncate(usize::from(b.u16(7).swap_bytes()));
                self.good(v)
            }
            op::READ_CAPACITY10 => {
                let last = (self.blocks - 1 + u64::from(self.rc10_off_by_one)).min(0xFFFF_FFFF) as u32;
                let mut v = last.to_be_bytes().to_vec();
                v.extend_from_slice(&self.bs.to_be_bytes());
                self.good(v)
            }
            op::SERVICE_ACTION_IN16 if b.u8(1) & 0x1F == 0x10 => {
                let mut v = (self.blocks - 1).to_be_bytes().to_vec();
                v.extend_from_slice(&self.bs.to_be_bytes());
                v.resize(32, 0);
                v.truncate(be32(&b, 10) as usize);
                self.good(v)
            }
            op::REPORT_LUNS => {
                let mut v = vec![0, 0, 0, 8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
                v.truncate(be32(&b, 6) as usize);
                self.good(v)
            }
            op::READ10 | op::READ16 => match Disk::span(cdb) {
                Some((l, n)) if l.checked_add(n).is_some_and(|e| e <= self.blocks) => {
                    self.reads += n;
                    let mut v = Vec::new();
                    for i in 0..n {
                        v.extend(self.block(l + i));
                    }
                    self.good(v)
                }
                _ => self.fail(SK_ILLEGAL_REQUEST, 0x21, 0),
            },
            op::WRITE10 | op::WRITE16 => match Disk::span(cdb) {
                Some((l, n)) if l.checked_add(n).is_some_and(|e| e <= self.blocks) && out.len() as u64 >= n * u64::from(self.bs) => {
                    self.writes += n;
                    for i in 0..n {
                        let s = (i * u64::from(self.bs)) as usize;
                        self.mem.insert(l + i, out.get(s..s + self.bs as usize).unwrap_or(&[]).to_vec());
                    }
                    self.good(Vec::new())
                }
                Some((l, n)) if l.checked_add(n).is_some_and(|e| e <= self.blocks) => self.fail(SK_NOT_READY, 0x00, 0),
                _ => self.fail(SK_ILLEGAL_REQUEST, 0x21, 0),
            },
            _ => self.fail(SK_ILLEGAL_REQUEST, 0x20, 0),
        }
    }
}

/// What a device intends to move for `cdb` with block size `bs` (assuming the command is valid and in range).
pub fn intent(cdb: &[u8], bs: usize) -> Intent {
    let b = B(cdb);
    match b.u8(0) {
        op::REQUEST_SENSE => Intent::InMax(usize::from(b.u8(4)).min(18)),
        op::INQUIRY => {
            let alloc = usize::from(b.u16(3).swap_bytes());
            if b.u8(1) & 1 == 0 { Intent::InMax(alloc.min(36)) } else { Intent::InMax(alloc.min(6)) }
        }
        op::MODE_SENSE6 => Intent::InMax(usize::from(b.u8(4)).min(4)),
        op::MODE_SENSE10 => Intent::InMax(usize::from(b.u16(7).swap_bytes()).min(8)),
        op::READ_CAPACITY10 => Intent::In(8),
        op::SERVICE_ACTION_IN16 if b.u8(1) & 0x1F == 0x10 => Intent::InMax((be32(&b, 10) as usize).min(32)),
        op::REPORT_LUNS => Intent::InMax((be32(&b, 6) as usize).min(16)),
        op::READ10 | op::READ16 => Disk::span(cdb).map_or(Intent::None, |(_, n)| if n == 0 { Intent::None } else { Intent::In(n as usize * bs) }),
        op::WRITE10 | op::WRITE16 => Disk::span(cdb).map_or(Intent::None, |(_, n)| if n == 0 { Intent::None } else { Intent::Out(n as usize * bs) }),
        _ => Intent::None,
    }
}

pub fn be32(b: &B<'_>, i: usize) -> u32 {
    u32::from_be_bytes([b.u8(i), b.u8(i + 1), b.u8(i + 2), b.u8(i + 3)])
}

pub fn be64(b: &B<'_>, i: usize) -> u64 {
    (u64::from(be32(b, i)) << 32) | u64::from(be32(b, i + 4))
}

// ---------------------------------------------------------------------------------------------------------------------------------
// command block builders (host side)
// ---------------------------------------------------------------------------------------------------------------------------------

pub fn cdb_tur() -> Vec<u8> {
    vec![0; 6]
}
pub fn cdb_inquiry(alloc: u16) -> Vec<u8> {
    vec![op::INQUIRY, 0, 0, (alloc >> 8) as u8, alloc as u8, 0]
}
pub fn cdb_request_sense(alloc: u8) -> Vec<u8> {
    vec![op::REQUEST_SENSE, 0, 0, 0, alloc, 0]
}
pub fn cdb_read_capacity10() -> Vec<u8> {
    vec![op::READ_CAPACITY10, 0, 0, 0, 0, 0, 0, 0, 0, 0]
}
pub fn cdb_read_capacity16(alloc: u32) -> Vec<u8> {
    let mut v = vec![op::SERVICE_ACTION_IN16, 0x10, 0, 0, 0, 0, 0, 0, 0, 0];
    v.extend_from_slice(&alloc.to_be_bytes());
    v.extend_from_slice(&[0, 0]);
    v
}
pub fn cdb_rw10(write: bool, lba: u32, n: u16) -> Vec<u8> {
    let mut v = vec![if write { op::WRITE10 } else { op::READ10 }, 0];
    v.extend_from_slice(&lba.to_be_bytes());
    v.push(0);
    v.extend_from_slice(&n.to_be_bytes());
    v.push(0);
    v
}
pub fn cdb_rw16(write: bool, lba: u64, n: u32) -> Vec<u8> {
    let mut v = vec![if write { op::WRITE16 } else { op::READ16 }, 0];
    v.extend_from_slice(&lba.to_be_bytes());
    v.extend_from_slice(&n.to_be_bytes());
    v.extend_from_slice(&[0, 0]);
    v
}
pub fn cdb_mode_sense6(alloc: u8) -> Vec<u8> {
    vec![op::MODE_SENSE6, 0, 0x3F, 0, alloc, 0]
}
pub fn cdb_report_luns(alloc: u32) -> Vec<u8> {
    let mut v = vec![op::REPORT_LUNS, 0, 0, 0, 0, 0];
    v.extend_from_slice(&alloc.to_be_bytes());
    v.extend_from_slice(&[0, 0]);
    v
}
