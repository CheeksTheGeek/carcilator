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

impl Limits {
    /// The Completion Timeout bounds `(lower, upper)` in microseconds for the Completion Timeout Value `value` of Device Control 2 (bits 3:0):
    /// the timer must not expire before the lower bound (Base 1.0: "10 ms", 2.0 on: 50 us for the default range; "strongly recommended" 10 ms) and must
    /// have expired by the upper bound. Base 1.0 has no Device Control 2: every value reads as the one range (10 ms .. 50 ms). From 2.0: 0000b the
    /// default range 50 us to 50 ms; Range A 0001b 50 us to 100 us, 0010b 1 ms to 10 ms; Range B 0101b 16 ms to 55 ms, 0110b 65 ms to 210 ms; Range C 1001b
    /// 260 ms to 900 ms, 1010b 1 s to 3.5 s; Range D 1101b 4 s to 13 s, 1110b 17 s to 64 s; every other value is reserved (`None`).
    pub fn cto_bounds_us(&self, value: u8) -> Option<(u64, u64)> {
        let dflt = (u64::from(self.cto_min_us), u64::from(self.cto_max_ms) * 1000);
        if !self.cto_ranges {
            return Some(dflt);
        }
        Some(match value & 0xF {
            0b0000 => dflt,
            0b0001 => (50, 100),
            0b0010 => (1_000, 10_000),
            0b0101 => (16_000, 55_000),
            0b0110 => (65_000, 210_000),
            0b1001 => (260_000, 900_000),
            0b1010 => (1_000_000, 3_500_000),
            0b1101 => (4_000_000, 13_000_000),
            0b1110 => (17_000_000, 64_000_000),
            _ => return None,
        })
    }
}

/// Is message `code` one of the fixed-definition codes that exist at `rev`?
pub fn msg_defined(code: u8, rev: SpecRev) -> bool {
    MSG_CODES.iter().any(|m| m.code == code && rev.index() >= crate::shift_rev("msg", &m.code.to_string(), m.intro.index()))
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
    let l = limits_raw(rev);
    let d = |k: &str, v: u32| (i64::from(v) + crate::lim_delta(k)).max(0) as u32;
    Limits {
        detect_quiet_ms: d("detect_quiet_ms", l.detect_quiet_ms),
        polling_active_ms: l.polling_active_ms.map(|v| d("polling_active_ms", v)),
        cto_min_us: d("cto_min_us", l.cto_min_us),
        cto_max_ms: d("cto_max_ms", l.cto_max_ms),
        max_tag_bits: d("max_tag_bits", l.max_tag_bits),
        pcie_cap_version: d("pcie_cap_version", u32::from(l.pcie_cap_version)) as u8,
        skp_8b10b: (d("skp_8b10b_lo", l.skp_8b10b.0), d("skp_8b10b_hi", l.skp_8b10b.1)),
        skp_128b130b: l.skp_128b130b.map(|(a, b)| (d("skp_128b130b_lo", a), b)),
        x12_x32_widths: l.x12_x32_widths ^ (crate::lim_delta("x12_x32_widths") != 0),
        ..l
    }
}

fn limits_raw(rev: SpecRev) -> Limits {
    Limits {
        max_rate_x10: SPEC_RATES.iter().rev().find(|&&(r, i)| rev.index() >= crate::shift_rev("rate", &r.to_string(), i.index())).map_or(25, |&(r, _)| r),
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
        contradiction: "the LTSSM models count scaled slots and use the 6.0 timeouts: Detect.Quiet 12 ms, Polling.Active 24 ms; Base 1.0 has 64 ms and no Polling.Active timeout",
        older_ip: "a Base 1.0 Gen1 core waits up to 64 ms in Detect.Quiet",
        decision: "PIPE-DET-04 (new, observed on the PIPE pins: TxDetectRx within the Detect.Quiet timeout of the revision) enforces the limit: 30 ms is legal at 1.0 and flagged from 2.0 (Carcilator fault 30). PIPE-POL-01 (new, observed on the PIPE pins: the stretch of TS1 with PAD Link and Lane numbers at 2.5 GT/s ends with the first TS2 within the Polling.Active timeout of the revision) enforces the Polling.Active limit: 30 ms is legal at 1.0 (no timeout) and flagged from 2.0 (24 ms; Carcilator fault 31)",
    },
    Decision {
        topic: "Completion Timeout",
        contradiction: "Base 1.0: the timer must not expire in less than 10 ms; 2.0 on: default range 50 us to 50 ms, programmable ranges A to D; 6.0 Flit Mode Functions 40 to 50 ms",
        older_ip: "a Base 1.0 core never reports a Completion Timeout before 10 ms",
        decision: "`Limits::cto_min_us` / `cto_max_ms` / `cto_ranges` carry the revision's values and `Limits::cto_bounds_us` the bounds of each Device Control 2 Completion Timeout Value (2.0 on: ranges A to D; 1.0: the one range 10 ms to 50 ms). CHK-TL:CplTimeout (`pcie4_axis::check::Checker::set_cto`, Carcilator `+PCIE4_CTO_CHECK`: the Completion Timeout Value and Disable bit are read from the endpoint's Device Control 2, RW where Device Capabilities 2 advertises a range, `+PCIE4_DEVCAP2_CTO`) reports a Non-Posted request of the application that no Completion has answered by the upper bound of the programmed range; the lower bound (the timer must not expire early) is not observable on the AXI4-Stream interface (the core terminates the request) and is not enforced. The pcieVhost requester has the same rule (`pcievhost::cto`, `b2b --cto V`: the engine keeps the issue time of its Non-Posted Requests, the harness reports a request outstanding for longer than the upper bound of the revision's range for the programmed Completion Timeout Value; the table is `pcievhost::specrev::SpecRev::cto_bounds_us`, pinned to `Limits::cto_bounds_us` by the test `pcievhost_limits_agree`; the fault run is `usercodeCtoFault`, tools/pcie-rev/run_flit_rev.sh)",
    },
    Decision {
        topic: "Base 1.1 and the point releases",
        contradiction: "the evidence set is the 1.0 text (2002 layout: parameter R, 64 ms Detect.Quiet), 2.0, 3.0, 4.0, 5.0 and 6.0; real Gen1 IP targets 1.1",
        older_ip: "Gen1 cores (Base 1.1)",
        decision: "`spec_rev 1.1` is rejected; the Gen1 runs are labelled 1.0. A difference between 1.0 and 1.1 is not modelled",
    },
    Decision {
        topic: "SR-IOV before Base 4.0",
        contradiction: "the Base text carries SR-IOV from 4.0; the SR-IOV 1.0 specification (2007) is a companion of 2.0 / 2.1 that cores built to 3.0 implement",
        older_ip: "PG023-era (Base 3.0) cores with SR-IOV",
        decision: "CS-SRIOV-*, PT/RT-VF-* and the VF FLR rules are applied from 3.0 (`eff`), though their text is 4.0",
    },
    Decision {
        topic: "PIPE and interface-guide rules",
        contradiction: "PIPE-* (PIPE 7.1), CHK-TL AXI4-Stream, PT-* / RT-* Avalon-ST interface rules have no Base revision",
        older_ip: "any",
        decision: "never switched by `spec_rev` (the revision in the table is the one that first needs the feature, informational); the only revision-dependent PIPE behaviour is PIPE-RATE-02 (rates the revision defines) and PIPE-DET-04",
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

/// The `spec_rev` setting of each checker: (checker, how it is set, what the revision changes beyond switching rules off).
pub const SETTINGS: &[(&str, &str, &str)] = &[
    ("CHK-TL (PG213 AXI4-Stream)", "`pcie4_axis::check::Checker::set_spec_rev`; Carcilator `+PCIE4_SPEC_REV=`", "AtomicOp types from 3.0, LTR / OBFF message codes from 3.0, I/O and Configuration restrictions from 2.0, contiguous Byte Enables from 2.0; CHK-TL:CplTimeout (opt-in, `+PCIE4_CTO_CHECK`): the Completion Timeout bounds of the revision for the Completion Timeout Value of Device Control 2"),
    ("P-tile / R-tile Avalon-ST", "`CheckCfg::spec_rev` (`ptile_axis`, `rtile_axis`); the shared `tlprules::check_request_at`", "as CHK-TL; 10-bit tag rules from 4.0, SR-IOV rules from 3.0, FLR from 2.0"),
    ("Lane checker (128b/130b, 1b/1b, 8b/10b)", "`Checker128/64/8::with_spec_rev(RevFilter)` (`pcievhost::specrev`); `ids()`, `reported()`, `ids_at()`", "PHY-WID-01 accepts x12 below 6.0; 128b/130b rules from 3.0, Control SKP / Retimer from 4.0, precoding from 5.0, Flit / 1b/1b / L0p at 6.0"),
    ("Retimer forwarding / Execution checks", "`RevFilter::keep_found` over the `Found` lists of `retfwd`, `retltssm`, `l0plink`", "Retimer rules from 4.0, Enhanced Link Behavior Control from 5.0"),
    ("Flit Mode checker", "`pcie_flit::check::CheckerConfig::spec_rev`; `rules_hit`, `count`, `reported`", "Flit rules at 6.0, the byte enable / ECRC / INTx rules from 1.0, Data Link Feature rules from 4.0"),
    ("PIPE protocol checker", "`pcie_pipe::rules::CheckCfg::rev`; Carcilator `+PIPE_SPEC_REV=`", "PIPE-RATE-02 flags Rate encodings the revision does not define; PIPE-DET-04 (Detect.Quiet 64 ms at 1.0, 12 ms from 2.0); PIPE-POL-01 (Polling.Active: no timeout at 1.0, 24 ms from 2.0)"),
    ("pcieVhost back-to-back harness (Flit environment)", "`crates/pcie-rev/examples/b2b_rev.rs` (`b2b_rev --spec-rev R <scenario> --spec --check [--fault crc@K|seq0@K]`, over `pcievhost_scenarios::b2b::run` and `SpecNode::enable_check_rev`); `tools/pcie-rev/run_flit_rev.sh`", "the lane checkers of both nodes report only the rules that exist at the revision: PHY6-FLT-01 / PHY6-DLP-02 (Flit Mode) from 6.0"),
    ("Configuration space rules", "`pcie4_carc::cfgrules::check_at`", "Capability Version 1 at 1.0, Link Capabilities speeds up to the revision's highest rate, ASPM Optionality Compliance from 3.0"),
];

/// The Carcilator runs of the era table and the result of each (`tools/pcie4/run_spec_rev.sh`, `tools/pipe/run_spec_rev.sh`).
pub const RUNS: &[(&str, &str)] = &[
    ("pcie4 Gen1 (2.5 GT/s) @ 1.0, Gen2 @ 2.0, Gen3 @ 3.0, Gen4 @ 4.0, Gen5 @ 5.0", "dma_e2e on the width-64 reference endpoint: `PCIE4: PASS`, `CHK-TL: PASS`, 0 violations in all five"),
    ("pcie4 fault: FetchAdd of 3 DW (`tl_fault_atomic`) at 1.0 .. 6.0", "`CHK-TL:AtomicLength` not reported at 1.0 and 2.0, reported at 3.0, 4.0, 5.0 and 6.0"),
    ("pipe Gen1 @ 1.0, Gen2 @ 2.0, Gen3 @ 3.0, Gen4 @ 4.0, Gen5 @ 5.0", "`PIPE E2E PASS` / `BLK E2E PASS`, no violation"),
    ("pipe fault 1.0: Gen2 build at 1.0", "PIPE-RATE-02 reported (Rate 5.0 GT/s is not defined by 1.0), absent at 2.0"),
    ("pipe fault 2.0: Detect.Quiet of 30 ms (`+PIPE_MAC_FAULT=30`)", "PIPE-DET-04 reported at 2.0 (dwell 12000 us, limit 12 ms), absent at 1.0 (limit 64 ms)"),
    ("pipe fault 2.0: Polling.Active of 30 ms (`+PIPE_MAC_FAULT=31`)", "PIPE-POL-01 reported at 2.0 (dwell over the 24 ms limit), absent at 1.0 (Base 1.0 has no Polling.Active timeout)"),
    ("pipe fault 3.0: Equalization Control step skipped (r2, `+BLK_FAULT=1`)", "PHY-EQ-01 reported at 3.0, absent at 2.0"),
    ("pipe fault 4.0: bad Control SKP OS (r3, `+BLK_FAULT=11`)", "PHY-SKP-05 reported at 4.0, absent at 3.0"),
    ("pipe fault 5.0: Transmitter Precoding On below 32 GT/s (r2, `+BLK_FAULT=3`)", "PHY-TS-04 reported at 5.0, absent at 4.0"),
    ("mutation of the version data (`tools/pcie-rev/mutate.py`)", "506 mutants (rule intro / eff, limits, rate and message tables), 506 killed by checker sweeps or the hand-written oracle, 0 survived; report and per-mutant results in `docs/ref/pcie-rev/`"),
    ("pcieVhost back-to-back, Gen3 @ 3.0, Gen4 @ 4.0, Gen5 @ 5.0, Gen6 / Gen6Pam4 / Flit / Gen7 @ 6.0 (`tools/pcie-rev/run_flit_rev.sh`)", "the lane checkers of both nodes at the era's revision: no violation, blocks or flits decoded (`usercodeGen6`: 29 flits at 64 GT/s)"),
    ("pcie4 fault: a completer that never completes (`cto_fault`: Device Capabilities 2 advertises Range A, the host writes Completion Timeout Value 0010b, 1 ms to 10 ms, into Device Control 2) at 1.0 .. 6.0", "`CHK-TL:CplTimeout` reported at 2.0 .. 6.0 (the programmed range ends at 10 ms), not at 1.0 (50 ms, not reached by the 12 ms run)"),
    ("fault 6.0: Flit CRC (`b2b_rev --fault crc@0`: one TL bit of a Payload flit flipped under a consistent FEC) on `usercodeGen6` and `usercodeGen6Pam4`", "`PHY6-FLT-01` reported at 6.0, not reported at 1.0 .. 5.0 (Flit Mode does not exist there; the raw findings still hold it)"),
    ("fault 6.0: Flit Sequence Number 0 on a Payload flit (`--fault seq0@0`) on `usercodeGen6`", "`PHY6-DLP-02` reported at 6.0, not reported at 1.0 .. 5.0"),
];
