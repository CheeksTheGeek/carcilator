// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The command tables: request commands (HMC 2.1 Table 23), response commands (Table 100) and flow commands (Table 101).
//! `since` is the protocol revision (1 = 1.x, 2 = 2.x) that introduced the command: the 2.1 text marks the arithmetic and bit-write atomics "identical to revision 1.x";
//! commands with CMD[6] set (256 B transfers, the return atomics, Boolean and comparison atomics, swap) exist only in 2.x because revision 1.x commands are 6 bits wide
//! (openHMC `hmc_field_functions.h`: `cmd = flit[5:0]`, at most 128 B).

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Kind {
    Request,
    Response,
    Flow,
}

/// How the cube answers a request.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Resp {
    None,
    /// WR_RS (1 FLIT)
    Wr,
    /// MD_WR_RS (1 FLIT)
    MdWr,
    /// RD_RS with the data FLITs of the request length (reads) or 1 data FLIT (atomics)
    Rd,
    /// MD_RD_RS (2 FLITs)
    MdRd,
}

#[derive(Clone, Copy, Debug)]
pub struct CmdInfo {
    pub name: &'static str,
    pub code: u8,
    pub kind: Kind,
    /// length of the packet in FLITs (requests, flow); 0 for responses (variable, see `resp_lng`)
    pub lng: u8,
    pub resp: Resp,
    /// data bytes read (reads) / written (writes) / operand bytes (atomics)
    pub data: u16,
    pub posted: bool,
    pub atomic: bool,
    pub since: u8,
}

macro_rules! c {
    ($n:literal, $code:expr, $kind:ident, $lng:expr, $resp:ident, $data:expr, $posted:expr, $atomic:expr, $since:expr) => {
        CmdInfo { name: $n, code: $code, kind: Kind::$kind, lng: $lng, resp: Resp::$resp, data: $data, posted: $posted, atomic: $atomic, since: $since }
    };
}

pub const CMDS: &[CmdInfo] = &[
    c!("WR16", 0x08, Request, 2, Wr, 16, false, false, 1),
    c!("WR32", 0x09, Request, 3, Wr, 32, false, false, 1),
    c!("WR48", 0x0A, Request, 4, Wr, 48, false, false, 1),
    c!("WR64", 0x0B, Request, 5, Wr, 64, false, false, 1),
    c!("WR80", 0x0C, Request, 6, Wr, 80, false, false, 1),
    c!("WR96", 0x0D, Request, 7, Wr, 96, false, false, 1),
    c!("WR112", 0x0E, Request, 8, Wr, 112, false, false, 1),
    c!("WR128", 0x0F, Request, 9, Wr, 128, false, false, 1),
    c!("WR256", 0x4F, Request, 17, Wr, 256, false, false, 2),
    c!("MD_WR", 0x10, Request, 2, MdWr, 16, false, false, 1),
    c!("P_WR16", 0x18, Request, 2, None, 16, true, false, 1),
    c!("P_WR32", 0x19, Request, 3, None, 32, true, false, 1),
    c!("P_WR48", 0x1A, Request, 4, None, 48, true, false, 1),
    c!("P_WR64", 0x1B, Request, 5, None, 64, true, false, 1),
    c!("P_WR80", 0x1C, Request, 6, None, 80, true, false, 1),
    c!("P_WR96", 0x1D, Request, 7, None, 96, true, false, 1),
    c!("P_WR112", 0x1E, Request, 8, None, 112, true, false, 1),
    c!("P_WR128", 0x1F, Request, 9, None, 128, true, false, 1),
    c!("P_WR256", 0x5F, Request, 17, None, 256, true, false, 2),
    c!("RD16", 0x30, Request, 1, Rd, 16, false, false, 1),
    c!("RD32", 0x31, Request, 1, Rd, 32, false, false, 1),
    c!("RD48", 0x32, Request, 1, Rd, 48, false, false, 1),
    c!("RD64", 0x33, Request, 1, Rd, 64, false, false, 1),
    c!("RD80", 0x34, Request, 1, Rd, 80, false, false, 1),
    c!("RD96", 0x35, Request, 1, Rd, 96, false, false, 1),
    c!("RD112", 0x36, Request, 1, Rd, 112, false, false, 1),
    c!("RD128", 0x37, Request, 1, Rd, 128, false, false, 1),
    c!("RD256", 0x77, Request, 1, Rd, 256, false, false, 2),
    c!("MD_RD", 0x28, Request, 1, MdRd, 4, false, false, 1),
    c!("2ADD8", 0x12, Request, 2, Wr, 16, false, true, 1),
    c!("ADD16", 0x13, Request, 2, Wr, 16, false, true, 1),
    c!("P_2ADD8", 0x22, Request, 2, None, 16, true, true, 1),
    c!("P_ADD16", 0x23, Request, 2, None, 16, true, true, 1),
    c!("2ADDS8R", 0x52, Request, 2, Rd, 16, false, true, 2),
    c!("ADDS16R", 0x53, Request, 2, Rd, 16, false, true, 2),
    c!("INC8", 0x50, Request, 1, Wr, 8, false, true, 2),
    c!("P_INC8", 0x54, Request, 1, None, 8, true, true, 2),
    c!("XOR16", 0x40, Request, 2, Rd, 16, false, true, 2),
    c!("OR16", 0x41, Request, 2, Rd, 16, false, true, 2),
    c!("NOR16", 0x42, Request, 2, Rd, 16, false, true, 2),
    c!("AND16", 0x43, Request, 2, Rd, 16, false, true, 2),
    c!("NAND16", 0x44, Request, 2, Rd, 16, false, true, 2),
    c!("CASGT8", 0x60, Request, 2, Rd, 8, false, true, 2),
    c!("CASLT8", 0x61, Request, 2, Rd, 8, false, true, 2),
    c!("CASGT16", 0x62, Request, 2, Rd, 16, false, true, 2),
    c!("CASLT16", 0x63, Request, 2, Rd, 16, false, true, 2),
    c!("CASEQ8", 0x64, Request, 2, Rd, 8, false, true, 2),
    c!("CASZERO16", 0x65, Request, 2, Rd, 16, false, true, 2),
    c!("EQ16", 0x68, Request, 2, Wr, 16, false, true, 2),
    c!("EQ8", 0x69, Request, 2, Wr, 8, false, true, 2),
    c!("BWR", 0x11, Request, 2, Wr, 8, false, true, 1),
    c!("P_BWR", 0x21, Request, 2, None, 8, true, true, 1),
    c!("BWR8R", 0x51, Request, 2, Rd, 8, false, true, 2),
    c!("SWAP16", 0x6A, Request, 2, Rd, 16, false, true, 2),
    c!("RD_RS", 0x38, Response, 0, None, 0, false, false, 1),
    c!("WR_RS", 0x39, Response, 1, None, 0, false, false, 1),
    c!("MD_RD_RS", 0x3A, Response, 2, None, 0, false, false, 1),
    c!("MD_WR_RS", 0x3B, Response, 1, None, 0, false, false, 1),
    c!("ERROR", 0x3E, Response, 1, None, 0, false, false, 1),
    c!("NULL", 0x00, Flow, 1, None, 0, false, false, 1),
    c!("PRET", 0x01, Flow, 1, None, 0, false, false, 1),
    c!("TRET", 0x02, Flow, 1, None, 0, false, false, 1),
    c!("IRTRY", 0x03, Flow, 1, None, 0, false, false, 1),
];

pub const NULL: u8 = 0x00;
pub const PRET: u8 = 0x01;
pub const TRET: u8 = 0x02;
pub const IRTRY: u8 = 0x03;
pub const RD_RS: u8 = 0x38;
pub const WR_RS: u8 = 0x39;
pub const MD_RD_RS: u8 = 0x3A;
pub const MD_WR_RS: u8 = 0x3B;
pub const ERROR: u8 = 0x3E;

pub fn by_code(code: u8) -> Option<&'static CmdInfo> {
    CMDS.iter().find(|c| c.code == code)
}

pub fn by_name(name: &str) -> &'static CmdInfo {
    CMDS.iter().find(|c| c.name == name).unwrap_or_else(|| panic!("no HMC command {name}"))
}

/// Is `code` a command of protocol revision `rev` (1 or 2)?
pub fn valid_in(code: u8, rev: u8) -> bool {
    by_code(code).is_some_and(|c| c.since <= rev)
}

/// ERRSTAT codes (Tables 17 .. 22).
pub mod errstat {
    pub const NONE: u8 = 0x00;
    pub const TEMP_WARN: u8 = 0x01;
    pub const HOST_TOKEN_OVERFLOW: u8 = 0x02;
    pub const POISONED_DATA: u8 = 0x03;
    pub const REPAIR_WARN: u8 = 0x05;
    pub const REPAIR_ALARM: u8 = 0x06;
    pub const CUBE_ATTENTION: u8 = 0x07;
    pub const SBE: u8 = 0x10;
    pub const MUE: u8 = 0x1F;
    pub const LINK_RETRY: u8 = 0x20; // + link 0..3
    pub const INVALID_CMD: u8 = 0x30;
    pub const INVALID_LENGTH: u8 = 0x31;
    pub const NONEXISTENT_CUBE: u8 = 0x32;
    pub const LINK_RETRY_FAILED: u8 = 0x70; // + link 0..3
    pub const INPUT_OVERRUN: u8 = 0x78; // + link 0..3
    pub const LENGTH_FATAL: u8 = 0x7E;
    pub const INTERNAL_FATAL: u8 = 0x7F;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_unique_and_lengths_follow_table_23() {
        let mut seen = std::collections::HashSet::new();
        for c in CMDS {
            assert!(seen.insert(c.code), "duplicate code {:#x} ({})", c.code, c.name);
        }
        assert_eq!(by_name("WR256").lng, 17);
        assert_eq!(by_name("WR16").lng, 2);
        assert_eq!(by_name("RD256").code, 0b1110111);
        assert_eq!(by_name("MD_RD").code, 0b0101000);
        assert_eq!(by_name("SWAP16").code, 0b1101010);
        assert_eq!(by_name("TRET").code, 0b000010);
        // every write request carries 16 * (LNG - 1) data bytes
        for c in CMDS.iter().filter(|c| c.kind == Kind::Request && c.name.contains("WR") && !c.atomic) {
            assert_eq!(c.data, 16 * (c.lng as u16 - 1), "{}", c.name);
        }
        assert!(!valid_in(by_name("WR256").code, 1) && valid_in(by_name("WR128").code, 1));
    }
}
