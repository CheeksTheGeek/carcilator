// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The revision history of the rules. Only the 2.1 specification is on disk: "1.x" means "present in protocol revision 1.x", established by the 2.1 text ("identical to revision 1.x
//! Protocol", the revision 1.x scrambler of Table 6, the compatibility-mode remarks) and by the openHMC controller (a revision 1.1 implementation, field layout of
//! `hmc_field_functions.h`). "2.1" entries come from the 2.1 "Revision History" section (changes against 2.0). Revisions 1.0, 1.1 and 2.0 themselves are not available.

use crate::rules::Rule;

impl Rule {
    /// The first protocol revision that has the rule: "1.x", "2.0" (introduced with 2.0) or "2.1" (introduced by the 2.1 text).
    pub fn since(self) -> &'static str {
        match self {
            Rule::TxAtomic | Rule::PkDinv | Rule::PwTlrp => "2.1",
            Rule::PwTtxd => "2.0",
            _ => "1.x",
        }
    }

    /// What changed against an earlier revision (empty when nothing is recorded).
    pub fn changed(self) -> &'static str {
        match self {
            Rule::PkLength => "2.0: LNG is 5 bits (17 FLIT packets, 256 B); 1.x: LNG[3:0] and DLN[3:0] (openHMC), at most 128 B",
            Rule::PkCrc => "2.0 / 1.x: same polynomial; 2.1 adds the poison bit (Pb) to the request tail",
            Rule::PkCmdDir => "2.0: CMD is 7 bits; the commands with CMD[6] set (256 B, return atomics, Boolean, compare, swap) are 2.x only",
            Rule::LkFrp => "2.0: 9-bit retry pointers (512 FLITs); 1.x: 8-bit (openHMC)",
            Rule::LkRrp => "2.0: 9-bit retry pointers; 1.x: 8-bit",
            Rule::FcOverReturn | Rule::FcOverdraw => "2.0: RTC is 3 bits with the 0,1,2,4,8,16,32,64 encoding (Table 16); 1.x: 5-bit count (openHMC)",
            Rule::TxAtomic => "2.0: Boolean, comparison, swap and return atomics added; the add and bit-write atomics are \"identical to revision 1.x\"; 2.1 corrected 8-byte bit write with return and the comparison flag text",
            Rule::PkDinv => "2.1: Valid Field Command Summary note 7 added",
            Rule::TxErrstat => "2.1: ERRSTAT 0x07 (cube attention) added",
            Rule::PwTpst | Rule::PwTsme => "2.1: tPST max and tSME updated",
            Rule::PwTrst | Rule::InTiming => "2.1: Initialization Timing Parameters table updated",
            Rule::PwTlrp => "2.1: link retraining timing parameters added; Link Retraining section rewritten for HMC-30G-VSR",
            Rule::InOrder => "2.0: PRBS31 scrambler (Table 6); 1.x: PRBS15",
            Rule::PhyScramble => "2.0: PRBS31 (1 + x-28 + x-31) default for protocol 2.x; 1.x: PRBS15 (1 + x-14 + x-15), Table 6",
            Rule::PhyTs1 => "2.x (HMC-30G-VSR): programmable sequence increment every 1, 2 or 4 TS1 characters of the HMC transmitter",
            _ => "",
        }
    }
}
