// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The SCSI side of UFS (JESD220 clause 11): the command table (Table 11.1), CDB builders and decoders for the subset the device models,
//! sense keys (Table 10.20) and the fixed format sense data (Table 10.19). ASC / ASCQ values the specification does not number are
//! "defined here" (the spec says implementations may leave them 0, 10.7.2.1 l).

pub mod op {
    pub const TEST_UNIT_READY: u8 = 0x00;
    pub const REQUEST_SENSE: u8 = 0x03;
    pub const FORMAT_UNIT: u8 = 0x04;
    pub const READ6: u8 = 0x08;
    pub const WRITE6: u8 = 0x0a;
    pub const INQUIRY: u8 = 0x12;
    pub const START_STOP_UNIT: u8 = 0x1b;
    pub const SEND_DIAGNOSTIC: u8 = 0x1d;
    pub const READ_CAPACITY10: u8 = 0x25;
    pub const READ10: u8 = 0x28;
    pub const WRITE10: u8 = 0x2a;
    pub const VERIFY10: u8 = 0x2f;
    pub const PREFETCH10: u8 = 0x34;
    pub const SYNC_CACHE10: u8 = 0x35;
    pub const WRITE_BUFFER: u8 = 0x3b;
    pub const READ_BUFFER: u8 = 0x3c;
    pub const UNMAP: u8 = 0x42;
    pub const MODE_SELECT10: u8 = 0x55;
    pub const MODE_SENSE10: u8 = 0x5a;
    pub const READ16: u8 = 0x88;
    pub const WRITE16: u8 = 0x8a;
    pub const PREFETCH16: u8 = 0x90;
    pub const SYNC_CACHE16: u8 = 0x91;
    pub const READ_CAPACITY16: u8 = 0x9e;
    pub const REPORT_LUNS: u8 = 0xa0;
    pub const SECURITY_IN: u8 = 0xa2;
    pub const SECURITY_OUT: u8 = 0xb5;

    /// Table 11.1: every opcode with its mandatory (true) / optional (false) marking.
    pub const TABLE: [(u8, bool); 27] = [
        (FORMAT_UNIT, true),
        (INQUIRY, true),
        (MODE_SELECT10, true),
        (MODE_SENSE10, true),
        (PREFETCH10, true),
        (PREFETCH16, false),
        (READ6, true),
        (READ10, true),
        (READ16, false),
        (READ_BUFFER, true),
        (READ_CAPACITY10, true),
        (READ_CAPACITY16, true),
        (REPORT_LUNS, true),
        (REQUEST_SENSE, true),
        (SECURITY_IN, true),
        (SECURITY_OUT, true),
        (SEND_DIAGNOSTIC, true),
        (START_STOP_UNIT, true),
        (SYNC_CACHE10, true),
        (SYNC_CACHE16, false),
        (TEST_UNIT_READY, true),
        (UNMAP, true),
        (VERIFY10, true),
        (WRITE6, true),
        (WRITE10, true),
        (WRITE16, false),
        (WRITE_BUFFER, true),
    ];
}

/// Sense keys (Table 10.20).
pub mod sk {
    pub const NO_SENSE: u8 = 0x0;
    pub const NOT_READY: u8 = 0x2;
    pub const MEDIUM_ERROR: u8 = 0x3;
    pub const HARDWARE_ERROR: u8 = 0x4;
    pub const ILLEGAL_REQUEST: u8 = 0x5;
    pub const UNIT_ATTENTION: u8 = 0x6;
    pub const DATA_PROTECT: u8 = 0x7;
    pub const ABORTED_COMMAND: u8 = 0xb;
}

/// Additional sense codes the model uses; the specification names them but the standard SPC numbers are not part of the texts on disk, so they
/// are "defined here" (the specification: "It is not required to implement the ASC or ASCQ values not described in this document").
pub mod asc {
    pub const NONE: (u8, u8) = (0, 0);
    pub const INVALID_OPCODE: (u8, u8) = (0x20, 0x00);
    pub const LBA_RANGE: (u8, u8) = (0x21, 0x00);
    pub const INVALID_FIELD_CDB: (u8, u8) = (0x24, 0x00);
    pub const POWER_ON_RESET: (u8, u8) = (0x29, 0x00);
    pub const WRITE_PROTECTED: (u8, u8) = (0x27, 0x00);
}

pub fn sense(key: u8, a: (u8, u8)) -> [u8; 18] {
    let mut s = [0u8; 18];
    s[0] = 0x70;
    s[2] = key;
    s[7] = 10;
    s[12] = a.0;
    s[13] = a.1;
    s
}

/// Number of bytes of a CDB by the group bits of the operation code (11.1.1 / 10.7.1.1 e).
pub fn cdb_len(opcode: u8) -> usize {
    match opcode >> 5 {
        0 => 6,
        1 | 2 => 10,
        4 => 16,
        5 => 12,
        _ => 6,
    }
}

pub fn is_known(opcode: u8) -> bool {
    op::TABLE.iter().any(|&(o, _)| o == opcode)
}

/// A decoded READ / WRITE style CDB: (lba, transfer length in blocks).
pub fn rw_params(cdb: &[u8; 16]) -> Option<(u64, u32)> {
    match cdb[0] {
        op::READ6 | op::WRITE6 => {
            let lba = (u32::from(cdb[1] & 0x1f) << 16 | u32::from(cdb[2]) << 8 | u32::from(cdb[3])) as u64;
            let len = if cdb[4] == 0 { 256 } else { u32::from(cdb[4]) };
            // WRITE (6) / READ (6): TRANSFER LENGTH 0 means 256 blocks in SBC; UFS: the value is taken as given (see model)
            Some((lba, len))
        }
        op::READ10 | op::WRITE10 | op::VERIFY10 | op::PREFETCH10 | op::SYNC_CACHE10 => {
            Some((u64::from(u32::from_be_bytes([cdb[2], cdb[3], cdb[4], cdb[5]])), u32::from(u16::from_be_bytes([cdb[7], cdb[8]]))))
        }
        op::READ16 | op::WRITE16 | op::PREFETCH16 | op::SYNC_CACHE16 => {
            Some((u64::from_be_bytes([cdb[2], cdb[3], cdb[4], cdb[5], cdb[6], cdb[7], cdb[8], cdb[9]]), u32::from_be_bytes([cdb[10], cdb[11], cdb[12], cdb[13]])))
        }
        _ => None,
    }
}

pub fn is_read(opcode: u8) -> bool {
    matches!(opcode, op::READ6 | op::READ10 | op::READ16)
}
pub fn is_write(opcode: u8) -> bool {
    matches!(opcode, op::WRITE6 | op::WRITE10 | op::WRITE16)
}

pub fn read10(lba: u32, blocks: u16) -> [u8; 10] {
    let mut c = [0u8; 10];
    c[0] = op::READ10;
    c[2..6].copy_from_slice(&lba.to_be_bytes());
    c[7..9].copy_from_slice(&blocks.to_be_bytes());
    c
}
pub fn write10(lba: u32, blocks: u16) -> [u8; 10] {
    let mut c = read10(lba, blocks);
    c[0] = op::WRITE10;
    c
}
pub fn read16(lba: u64, blocks: u32) -> [u8; 16] {
    let mut c = [0u8; 16];
    c[0] = op::READ16;
    c[2..10].copy_from_slice(&lba.to_be_bytes());
    c[10..14].copy_from_slice(&blocks.to_be_bytes());
    c
}
pub fn write16(lba: u64, blocks: u32) -> [u8; 16] {
    let mut c = read16(lba, blocks);
    c[0] = op::WRITE16;
    c
}
pub fn inquiry(alloc: u8) -> [u8; 6] {
    [op::INQUIRY, 0, 0, 0, alloc, 0]
}
pub fn tur() -> [u8; 6] {
    [op::TEST_UNIT_READY, 0, 0, 0, 0, 0]
}
pub fn read_capacity10() -> [u8; 10] {
    let mut c = [0u8; 10];
    c[0] = op::READ_CAPACITY10;
    c
}
pub fn request_sense(alloc: u8) -> [u8; 6] {
    [op::REQUEST_SENSE, 0, 0, 0, alloc, 0]
}
pub fn report_luns(select: u8, alloc: u32) -> [u8; 12] {
    let mut c = [0u8; 12];
    c[0] = op::REPORT_LUNS;
    c[2] = select;
    c[6..10].copy_from_slice(&alloc.to_be_bytes());
    c
}
/// SECURITY PROTOCOL IN / OUT for RPMB region 0 (Table 12.14, 12.15): protocol ECh, specific field 0001h.
pub fn security(opcode: u8, len: u32) -> [u8; 12] {
    let mut c = [0u8; 12];
    c[0] = opcode;
    c[1] = 0xec;
    c[3] = 1;
    c[6..10].copy_from_slice(&len.to_be_bytes());
    c
}

pub fn sync_cache10() -> [u8; 10] {
    let mut c = [0u8; 10];
    c[0] = op::SYNC_CACHE10;
    c
}
pub fn start_stop(pc: u8, start: bool, immed: bool) -> [u8; 6] {
    [op::START_STOP_UNIT, u8::from(immed), 0, 0, (pc << 4) | u8::from(start), 0]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cdb_groups() {
        assert_eq!(cdb_len(op::READ10), 10);
        assert_eq!(cdb_len(op::READ16), 16);
        assert_eq!(cdb_len(op::REPORT_LUNS), 12);
        assert_eq!(cdb_len(op::INQUIRY), 6);
    }

    #[test]
    fn rw_decode() {
        let mut c = [0u8; 16];
        c[..10].copy_from_slice(&write10(0x1234, 7));
        assert_eq!(rw_params(&c), Some((0x1234, 7)));
        assert_eq!(rw_params(&read16(1 << 40, 9)), Some((1 << 40, 9)));
    }
}
