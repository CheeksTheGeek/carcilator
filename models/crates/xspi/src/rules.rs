// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The rule catalogue: every checker rule has a stable ID, its clause citation (or `defined here`) and a one-line statement.
//! `docs/ref/xspi/rules.md` is generated from this table and gated against it by `tests/catalogue.rs`.

use crate::Ps;
use std::fmt;

macro_rules! rule_enum {
    ($(#[$m:meta])* $vis:vis enum $En:ident { $($v:ident => ($id:literal, $kind:literal, $cite:literal, $txt:literal)),* $(,)? }) => {
        $(#[$m])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
        $vis enum $En { $($v),* }
        impl $En {
            pub const ALL: &'static [$En] = &[$($En::$v),*];
            /// Stable catalogue ID, e.g. `XSPI-K1`.
            pub fn id(self) -> &'static str { match self { $($En::$v => $id),* } }
            /// `T` timing (ps-exact limits), `P` protocol, `F` SFDP structure.
            pub fn kind(self) -> char { match self { $($En::$v => $kind.chars().next().unwrap()),* } }
            /// Clause the rule is taken from, or `defined here`.
            pub fn cite(self) -> &'static str { match self { $($En::$v => $cite),* } }
            pub fn text(self) -> &'static str { match self { $($En::$v => $txt),* } }
        }
    };
}

rule_enum! {
    pub enum Rule {
        // ---- clock (controller output)
        Period => ("XSPI-K1", "T", "JESD251D Table 23 tPERIOD", "CK cycle time (rising edge to rising edge) at least the grade's tPERIOD"),
        CkHigh => ("XSPI-K2", "T", "JESD251D Table 23 tCKMPW", "CK HIGH pulse at least tCKMPW"),
        CkLow => ("XSPI-K3", "T", "JESD251D Table 23 tCKMPW", "CK LOW pulse at least tCKMPW"),
        Dcd => ("XSPI-K4", "T", "JESD251D Table 23 tCKDCD", "CK duty-cycle distortion |high - low| / 2 of a cycle at most tCKDCD (measure defined here)"),
        CsEdgeCkHigh => ("XSPI-K5", "T", "JESD251D 6.1", "CS# changes only while CK is LOW"),
        // ---- CS# / CK / DS relative timing
        CkLCsL => ("XSPI-S1", "T", "JESD251D Table 25 tCKLCSL", "CK LOW to CS# LOW at least tCKLCSL"),
        CsLCkH => ("XSPI-S2", "T", "JESD251D Table 25 tCSLCKH", "CS# LOW to the first CK HIGH at least tCSLCKH"),
        CkLCsH => ("XSPI-S3", "T", "JESD251D Table 25 tCKLCSH", "CK LOW to CS# HIGH at least tCKLCSH"),
        CsHCkH => ("XSPI-S4", "T", "JESD251D Table 25 tCSHCKH", "CS# HIGH to the next CK HIGH at least tCSHCKH"),
        DsLCsH => ("XSPI-S5", "T", "JESD251D Table 25 tDSLCSH", "DS LOW to CS# HIGH at least 80 % of tPERIOD (grade minimum, defined here)"),
        CsHDsT => ("XSPI-S6", "T", "JESD251D Table 25 tCSHDST", "target DS tri-state within tPERIOD after CS# HIGH"),
        DsDrvCsHigh => ("XSPI-S7", "T", "JESD251D Table 25 tCSLDSL", "target does not drive DS before CS# is LOW"),
        DsTCsL => ("XSPI-S8", "T", "JESD251D Table 25 tDSTCSL", "DS is tri-stated by the target when CS# falls"),
        // ---- controller output to target input
        Setup => ("XSPI-D1", "T", "JESD251D Table 23 tISUddr", "IO valid at least tISU before a CK sampling edge (SDR phases use the same limit, defined here)"),
        Hold => ("XSPI-D2", "T", "JESD251D Table 23 tIHddr", "IO held at least tIH after a CK sampling edge (SDR phases use the same limit, defined here)"),
        // ---- bus contention
        IoContention => ("XSPI-B1", "T", "JESD251D 6.5 / Figure 12", "controller and target do not drive IO at the same time"),
        DsContention => ("XSPI-B2", "T", "JESD251D 6.10.3.3", "controller and target do not drive DS at the same time"),
        // ---- target output
        Rq => ("XSPI-O1", "T", "JESD251D Table 24 tRQ", "read IO is valid within tRQ after the DS edge"),
        Rqh => ("XSPI-O2", "T", "JESD251D Table 24 tRQH", "read IO is held to within tRQH before the next DS edge"),
        DsHigh => ("XSPI-O3", "T", "JESD251D Table 24 tDSMPW", "DS HIGH pulse at least tDSMPW"),
        DsLow => ("XSPI-O4", "T", "JESD251D Table 24 tDSMPW", "DS LOW pulse at least tDSMPW"),
        DsDcd => ("XSPI-O5", "T", "JESD251D Table 24 tDSDCD", "DS duty-cycle distortion at most tCKDCD + tDSDCD (measure defined here)"),
        // ---- protocol
        ExtMismatch => ("XSPI-P1", "P", "JESD251D 6.4; JESD216H 6.4.21 (cmd_ext)", "8D command extension byte is the repeat or the inverse of the command as the SFDP states"),
        NoData => ("XSPI-P2", "P", "JESD251D 6.6 (data bytes 1+ / 2+)", "a Profile 1.0 command whose data column is 1+ or 2+ (Program, Write Status, Write Register) transfers at least one data unit"),
        AddrLsb => ("XSPI-P3", "P", "JESD251D 6.10.2", "the address of a DDR Profile 1.0 command has address bit 0 equal to zero"),
        NoWren => ("XSPI-P4", "P", "JESD251D 6.9.2 Figure 2", "a Category 2 (WREN enabled) command is prefixed by a Write Enable CS# cycle"),
        P2ExtBits => ("XSPI-P5", "P", "JESD251D Table 9 bits 44-40", "Profile 2.0 command extension bits 44-40 are 11111b"),
        P2Reserved => ("XSPI-P6", "P", "JESD251D Table 9 bits 15-3", "Profile 2.0 reserved column address bits 15-3 should be zero"),
        SfdpAlign => ("XSPI-P7", "P", "JESD251D 6.9.4", "Profile 1.0 SFDP read addresses are 4-byte aligned"),
        TruncCmd => ("XSPI-P8", "P", "JESD251D 6.3, 6.4", "CS# is not raised before the command, extension and modifier phases are complete"),
        // ---- SFDP structure (JESD216H)
        SfdpSignature => ("XSPI-F1", "F", "JESD216H 6.2.1", "SFDP signature is 50444653h at address 0"),
        SfdpMajor => ("XSPI-F2", "F", "JESD216H 6.2.2", "SFDP major revision is 01h"),
        SfdpAccess => ("XSPI-F3", "F", "JESD216H 6.2.3", "SFDP access protocol is a defined value"),
        SfdpFirst => ("XSPI-F4", "F", "JESD216H 6.3", "the first parameter header is the Basic Flash Parameter Table header at 08h"),
        SfdpParamId => ("XSPI-F5", "F", "JESD216H 6.3.3", "parameter ID: FF00h only for the basic table, JEDEC function-specific LSBs have even parity"),
        SfdpPtpAlign => ("XSPI-F6", "F", "JESD216H 6.3.2", "the parameter table pointer is DWORD aligned"),
        SfdpBounds => ("XSPI-F7", "F", "JESD216H 6.3", "each parameter table lies inside the SFDP structure and does not overlap another table at a different start"),
        SfdpLength => ("XSPI-F8", "F", "JESD216H 6.4.1, 6.8.1, 6.9.1, 6.19.1", "the table length is the one the table's ID and revision define"),
        SfdpUnused => ("XSPI-F9", "F", "JESD216H 6.4.4", "BFPT DWORD 1 unused bits 31:23 and 7:5 hold their fixed values"),
        SfdpErase => ("XSPI-F10", "F", "JESD216H 6.4.11, 6.4.12", "an erase type has an instruction iff its size is non-zero; 4 KB erase type matches DWORD 1"),
        SfdpDensity => ("XSPI-F11", "F", "JESD216H 6.4.5", "memory density encoding: bit 31 set means 2^N bits with N >= 32"),
        SfdpCrc => ("XSPI-F12", "F", "JESD216H 6.19", "the CRC-32 table is last and holds the IEEE 802.3 CRC of all preceding bytes"),
        SfdpReserved => ("XSPI-F13", "F", "JESD216H 6.8.3-6.8.8, 6.9.3-6.9.5", "reserved bits of the xSPI tables are zero"),
        SfdpSupport => ("XSPI-F14", "F", "JESD216H 6.8.3-6.8.5", "a supported Profile 1.0 optional command has its command code in the table"),
    }
}

/// One rule violation at simulation time `t` (ps).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Violation {
    pub rule: Rule,
    pub t: Ps,
    pub msg: String,
}

impl fmt::Display for Violation {
    /// `<ID> <Name> t=<ps> ps: <message>`
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {:?} t={} ps: {}", self.rule.id(), self.rule, self.t, self.msg)
    }
}
