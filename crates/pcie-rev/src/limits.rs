// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Numeric limits that differ between Base revisions, the data rates and message codes each revision defines, and the list of places where
//! the 6.0-based model contradicts an older revision. Every value cites the revision's clause and a short quote of its text.

use crate::SpecRev::{self, *};

/// Data rates (0.1 GT/s) and the revision that defines them (Table of supported rates: 4.2.4.7 in 1.0, 4.2.5.10 in 6.0).
pub const SPEC_RATES: &[(u32, SpecRev)] = &[(25, V1_0), (50, V2_0), (80, V3_0), (160, V4_0), (320, V5_0), (640, V6_0)];

/// A message code the Transaction Layer checkers know and the revision that defines it (Tables 2-xx "Message Codes").
#[derive(Clone, Copy, Debug)]
pub struct MsgCode {
    pub code: u8,
    pub name: &'static str,
    pub intro: SpecRev,
}

/// The fixed-definition message codes of `tlprules::msg_rule`. LTR and OBFF are in the table of 3.0 and not in 1.0 or 2.0.
pub const MSG_CODES: &[MsgCode] = &[
    MsgCode { code: 0x00, name: "Unlock", intro: V1_0 },
    MsgCode { code: 0x10, name: "LTR", intro: V3_0 },
    MsgCode { code: 0x12, name: "OBFF", intro: V3_0 },
    MsgCode { code: 0x14, name: "PM_Active_State_Nak", intro: V1_0 },
    MsgCode { code: 0x18, name: "PM_PME", intro: V1_0 },
    MsgCode { code: 0x19, name: "PME_Turn_Off", intro: V1_0 },
    MsgCode { code: 0x1b, name: "PME_TO_Ack", intro: V1_0 },
    MsgCode { code: 0x20, name: "Assert_INTA", intro: V1_0 },
    MsgCode { code: 0x21, name: "Assert_INTB", intro: V1_0 },
    MsgCode { code: 0x22, name: "Assert_INTC", intro: V1_0 },
    MsgCode { code: 0x23, name: "Assert_INTD", intro: V1_0 },
    MsgCode { code: 0x24, name: "Deassert_INTA", intro: V1_0 },
    MsgCode { code: 0x25, name: "Deassert_INTB", intro: V1_0 },
    MsgCode { code: 0x26, name: "Deassert_INTC", intro: V1_0 },
    MsgCode { code: 0x27, name: "Deassert_INTD", intro: V1_0 },
    MsgCode { code: 0x30, name: "ERR_COR", intro: V1_0 },
    MsgCode { code: 0x31, name: "ERR_NONFATAL", intro: V1_0 },
    MsgCode { code: 0x33, name: "ERR_FATAL", intro: V1_0 },
    MsgCode { code: 0x50, name: "Set_Slot_Power_Limit", intro: V1_0 },
];

/// Is message `code` one of the fixed-definition codes that exist at `rev`?
pub fn msg_defined(code: u8, rev: SpecRev) -> bool {
    MSG_CODES.iter().any(|m| m.code == code && rev >= m.intro)
}

/// The numeric limits of one revision.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// Highest data rate (0.1 GT/s).
    pub max_rate_x10: u32,
    /// Detect.Quiet timeout (ms): 64 in 1.0, 12 from 2.0.
    pub detect_quiet_ms: u32,
    /// Polling.Active timeout (ms): none in 1.0 (the state leaves after 1024 TS1), 24 from 2.0.
    pub polling_active_ms: Option<u32>,
    /// Completion Timeout: the timer must not expire in less than this many microseconds (10 000 in 1.0, 50 from 2.0).
    pub cto_min_us: u32,
    /// Completion Timeout: the timer must have expired by this many milliseconds (50 in every revision).
    pub cto_max_ms: u32,
    /// Device Control 2 makes the Completion Timeout programmable in ranges A to D (2.0 on).
    pub cto_ranges: bool,
    /// Width of the Tag field a Requester can use (8 bit Extended Tag; 10 bit from 4.0).
    pub max_tag_bits: u32,
    /// Capability Version of the PCI Express Capability structure (1 in 1.0, 2 from 2.0).
    pub pcie_cap_version: u8,
    /// A SKP Ordered Set interval at 8b/10b, in Symbol Times (1180 to 1538 in every revision).
    pub skp_8b10b: (u32, u32),
    /// A SKP Ordered Set interval at 128b/130b, in blocks (370 to 375 from 3.0).
    pub skp_128b130b: Option<(u32, u32)>,
    /// x12 and x32 are Link widths (1.0 to 5.0; 6.0 lists x1, x2, x4, x8, x16).
    pub x12_x32_widths: bool,
}

pub(crate) fn limits(rev: SpecRev) -> Limits {
    Limits {
        max_rate_x10: SPEC_RATES.iter().rev().find(|&&(_, i)| rev >= i).map_or(25, |&(r, _)| r),
        detect_quiet_ms: if rev >= V2_0 { 12 } else { 64 },
        polling_active_ms: if rev >= V2_0 { Some(24) } else { None },
        cto_min_us: if rev >= V2_0 { 50 } else { 10_000 },
        cto_max_ms: 50,
        cto_ranges: rev >= V2_0,
        max_tag_bits: if rev >= V4_0 { 10 } else { 8 },
        pcie_cap_version: if rev >= V2_0 { 2 } else { 1 },
        skp_8b10b: (1180, 1538),
        skp_128b130b: if rev >= V3_0 { Some((370, 375)) } else { None },
        x12_x32_widths: rev < V6_0,
    }
}

/// One place where the model (written to Base 6.0) contradicts an older revision, and what was decided.
#[derive(Clone, Copy, Debug)]
pub struct Decision {
    pub topic: &'static str,
    pub contradiction: &'static str,
    pub older_ip: &'static str,
    pub decision: &'static str,
}

/// The contradictions between the 6.0 model and older revisions that matter for real older IP (e.g. PG054 / PG023 / PG213-era cores).
pub const DECISIONS: &[Decision] = &[
    Decision {
        topic: "Capability Version of the PCI Express Capability",
        contradiction: "The model's configuration space rule CS-PCIE-01 demands Capability Version 2; Base 1.0 says \"Must be 1h for this specification\"",
        older_ip: "A Gen1 core built to Base 1.0 / 1.1 reports 1h; Gen2 cores built to 2.0 / 2.1 report 2h; UltraScale+ cores built to 3.0 report 2h",
        decision: "CS-PCIE-01 takes the version of the selected revision (1 at 1.0, 2 from 2.0); the default 6.0 check is unchanged",
    },
    Decision {
        topic: "I/O and Configuration request restrictions",
        contradiction: "CHK-TL IoCfgLength / IoCfgTcAttr (and PT-TL-03 / RT-TL-03) flag Length != 1, TC != 0, Attr != 0; Base 1.0 has no such list of restrictions",
        older_ip: "A Base 1.0 Root Complex or bridge may legally send an I/O request with a nonzero TC (the TC0-only rule is 2.0)",
        decision: "the rule exists from 2.0; at spec_rev 1.0 it is off (the request still has to fit the I/O format, which the descriptor checks)",
    },
    Decision {
        topic: "AtomicOp and TLP Prefix",
        contradiction: "AtomicOp length/alignment rules and the Prefix rules (PT-FR-08) exist only from Base 3.0; the 6.0 checker flags a malformed AtomicOp",
        older_ip: "Gen2 cores (PG054 era, Base 2.0) have no AtomicOp or Prefix support; the TLP type values are Reserved there",
        decision: "off below 3.0; a Reserved Fmt/Type is the descriptor checker's business, not an AtomicOp rule",
    },
    Decision {
        topic: "Message codes LTR and OBFF",
        contradiction: "CHK-TL MsgRule checks the TC0 / routing / no-payload rules of LTR (10h) and OBFF (12h); both codes are first in Base 3.0",
        older_ip: "A Base 2.0 / 2.1 core does not know 10h / 12h: a Receiver treats them as unsupported",
        decision: "the two codes are not fixed-definition messages below 3.0; MsgRule does not judge them",
    },
    Decision {
        topic: "10-bit Tags",
        contradiction: "PT-ID-05/06, PT-MP-01, RT-ID-04/05 (T9/T8) exist only from Base 4.0; Base 3.0 and earlier have Tag[7:0] (Extended Tag Field Enable: 8 bit, default 5 bit)",
        older_ip: "PG213 (Gen4, Base 4.0) cores offer 10-bit tags as an option; PG023 / PG054 / UltraScale cores built to 3.0 never set bits 23 and 19 of DW0",
        decision: "the T9/T8 rules are off below 4.0; at spec_rev < 4.0 a set T9 or T8 bit is a Reserved bit (the tag is Tag[7:0])",
    },
    Decision {
        topic: "Request Retry Status naming",
        contradiction: "6.0 names completion status 010b RRS; 1.0 to 5.0 call it Configuration Request Retry Status (CRS) and give it to Configuration requests only",
        older_ip: "every pre-6.0 core",
        decision: "the code point is the same; CplStatusReserved is unchanged at every revision (only the name differs, noted in the history)",
    },
    Decision {
        topic: "Link widths x12 and x32",
        contradiction: "the 6.0 lane checker flags x12 (and x32); Base 1.0 to 5.0 list x1, x2, x4, x8, x12, x16, x32",
        older_ip: "x12 Links exist in 1.0 to 5.0 era chipsets",
        decision: "PHY-WID-01 accepts x12 / x32 at spec_rev < 6.0 (the existing `allow_x12` is now `spec_rev`-driven)",
    },
    Decision {
        topic: "Detect.Quiet and Polling.Active timeouts",
        contradiction: "the LTSSM model and its checkers use the 6.0 timeouts: Detect.Quiet 12 ms, Polling.Active 24 ms; Base 1.0 has 64 ms and no Polling.Active timeout",
        older_ip: "a Base 1.0 Gen1 core waits 64 ms in Detect.Quiet",
        decision: "`Limits::detect_quiet_ms` / `polling_active_ms` carry the revision's value; the models count scaled slots, so the figure is a checker bound (LBK entry timeout), not a model constant, and the default is unchanged",
    },
    Decision {
        topic: "Completion Timeout",
        contradiction: "the model's Requester engines time out at the 6.0 default (50 us to 50 ms, Flit Mode 40 to 50 ms); Base 1.0 says the timer must not expire in less than 10 ms",
        older_ip: "a Base 1.0 core never reports a timeout before 10 ms; programmable ranges A to D are 2.0",
        decision: "`Limits::cto_min_us` / `cto_ranges` carry the figure; no checker enforces a minimum, so nothing is flagged and the default behaviour is unchanged",
    },
    Decision {
        topic: "Data rates and encoding",
        contradiction: "a 128b/130b wire (8.0 GT/s and above) is outside Base 1.0 and 2.0; 32.0 and 64.0 GT/s are outside 4.0",
        older_ip: "Gen2 cores (PG054) do not implement 128b/130b",
        decision: "PIPE-RATE-02 flags a Rate encoding the revision does not define; the 128b/130b lane rules are off below 3.0 (a lane checker is built for one rate: a rate the revision lacks is outside the revision, and the Rate that selects it is what PIPE-RATE-02 reports)",
    },
    Decision {
        topic: "Flit Mode",
        contradiction: "the Flit checker's rules (DL, FC, LP, NG, PL, TL) assume Flit Mode, which exists only in Base 6.0",
        older_ip: "every pre-6.0 core is Non-Flit",
        decision: "all Flit-specific rules are off below 6.0; the TL rules whose text is the same in the non-Flit TLP (byte enables, ECRC, INTx on TC0) are 1.0 rules",
    },
    Decision {
        topic: "Read Completion Boundary",
        contradiction: "the checker's Split Completion rule uses RCB 64 B as the smallest; Base 1.0 calls the boundary parameter R (64 B or 128 B for a Root Complex, 128 B for other elements)",
        older_ip: "a Base 1.0 Endpoint or Switch completes on 128 B boundaries",
        decision: "unchanged: 64 B is the smallest boundary that any revision allows, so no valid older stream is flagged",
    },
];
