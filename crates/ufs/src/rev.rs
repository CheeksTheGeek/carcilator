// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Version history of the rules: the revision whose text first states a rule and the places where UFS 3.1 (JESD220E, January 2020) and UFS 4.0
//! (JESD220F, August 2022) differ. Sources of the differences: JESD220F Annex E ("Differences Between Revisions": E.1.1 new features,
//! E.1.3 changes to features of 3.1), JESD223G Annex A for the UFSHCI revisions (223C = 2.1, 223D = 3.0, 223E = 4.0, 223F = 4.1, 223G = 5.0),
//! and a search of both texts for each clause the rules cite (`docs/ref/ufs/versions.md`). UFSHCI 3.0 / 4.0 / 4.1 texts are not on disk: what
//! changed in them is taken from Annex A of the 5.0 text only.

use crate::rules::Rule;

/// The first revision that states the rule ("UFS 3.1" is the oldest text on disk; UFSHCI: "UFSHCI 2.1" is the oldest).
pub fn since(r: Rule) -> &'static str {
    use Rule::*;
    match r {
        McqEnable | McqTail | McqMode | McqCqEntry | McqPointers | McqArb | McqMac | McqIrq => "UFSHCI 4.0",
        HceFirst | Ah8Write | Ah8Enter | Ah8Late | Ah8Exit | UicReady | RunStopReady | DoorbellRunning | ListBaseAlign | UcdbaAlign | UtrdCt | UtrdOcsInit | PrdtDirection | PrdtEntry | RespOffset | IaWrite | DoorbellSlot
        | HceReady | OcsReport | CompletionBits | IaTimer | IaCount | InterruptCmd | DispatchOrder | ResponseStored | DataInPlaced | DataOutBuilt | UicComplete | NoCountQuery
        | TmComplete => "UFSHCI 2.1",
        RpmbPurgeStatus | RpmbPurgeBusy | RpmbMode | RpmbAdvEhs => "UFS 4.0",
        _ => "UFS 3.1",
    }
}

/// What differs between the revisions for this rule, if anything (modelled: the device and checker take a `Rev`).
pub fn changes(r: Rule) -> Option<&'static str> {
    use Rule::*;
    Some(match r {
        EhsRules => "3.1: Total EHS Length is 0 in every UPIU (\"Extra Header Segments are not used in this standard\"); 4.0: 0 - 3 in COMMAND and RESPONSE UPIUs (Annex E.1.3)",
        ReservedZero => "3.1: byte 7 of a COMMAND UPIU and byte 5 of a RESPONSE UPIU are reserved; 4.0: bits 7:4 are EXT_IID (Annex E.1.1)",
        QueryIdn => "bEXTIIDEn (attribute 2Ah) exists in 4.0 only: in 3.1 it is an undefined IDN (FDh)",
        SpecVersion => "wSpecVersion 0310h (3.1) / 0400h (4.0); Interconnect Descriptor UniPro 0180h / 0200h and M-PHY 0410h / 0500h (Table 14.17)",
        ResetDefaults => "bRefClkFreq default 01h = 26 MHz (3.1) / 03h = 52 MHz (4.0) (Annex E.1.3)",
        VccRamp => "the 3.1 supply table also lists a 3.3 V VCC (tPRUH 35 ms); 4.0 dropped the 3.3 V option (Annex E.1.3); the limit is the same",
        RttShape | DataInShape => "4.0 adds the Hint fields (HintControl, HintIID, HintLUN, HintTaskTag, Hint Data Buffer Offset / Count) of out of order data transfer in bytes 12 - 27 of RTT and DATA IN; 3.1 reserves them (not modelled: HintControl is always 0)",
        TaskTagUnique => "4.0 extends the Initiator ID by EXT_IID (bEXTIIDEn); 3.1 has the 4 bit IID only",
        UtrdCt | PrdtEntry | RespOffset => "UFSHCI 4.0 (JESD223E) adds LDBC / CDS to DW2 of the UTRD and the 2DW PRDT format, used only when Config.2DWPRDTEN = 1 (not modelled: the 4DW format and DW2 bits 31:8 = 0)",
        DataOutBuilt | DataOutShape => "UFSHCI 4.0 adds out of order data delivery (CAP.OODDS) and EXT_IID in DATA OUT (not modelled)",
        RpmbSwpParam | RpmbSwpRead => "the Secure Write Protect Configuration Block exists in 3.1 (Normal RPMB, 256 byte block); 4.0 adds the Advanced RPMB form (4 KB block, Table 12.2)",
        RpmbMode => "4.0 adds Advanced RPMB mode, selected by bit 4 of bRPMBRegionEnable (12.4.1); 3.1 has Normal RPMB only",
        RpmbPurgeStatus | RpmbPurgeBusy => "RPMB Purge (request types 0008h / 0009h, result 000Ch) is new in 4.0 (Annex E.1.1; absent from the 3.1 text)",
        _ => return None,
    })
}
