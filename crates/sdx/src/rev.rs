// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Revisions of the SD Physical Layer Specification and the audit of what each revision added against what the models implement
//! (`crates/usb/src/rev.rs` has the same shape for USB 2.0). A checker applies the rules that exist in the revision it is told to hold the
//! bus to ([`SdRev`]); the default is the latest revision (9.10), because every sdx rule is a delta that the base model of `periph::sd`
//! (layer 1.01 plus the "defined here" 2.00 additions) does not hold. [`AUDIT`] lists every feature the 9.10 revision history and table of
//! contents name, with the revision that introduced it and what this crate does about it; `docs/ref/sdx/phys-audit.md` is generated from it
//! by `tests/catalogue.rs` and `tests/audit.rs` checks that every rule ID named here exists and every Physical Layer rule is in the audit.

use crate::rules::Rule;

/// Physical Layer Simplified Specification revisions (the archive set under `/root/hw-specs/sd-card/archive` plus 9.10).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SdRev {
    V1_01,
    V1_10,
    V2_00,
    V3_01,
    V4_10,
    V5_10,
    V6_00,
    V7_10,
    V8_00,
    V9_00,
    V9_10,
}

impl SdRev {
    pub const ALL: &'static [SdRev] = &[
        SdRev::V1_01,
        SdRev::V1_10,
        SdRev::V2_00,
        SdRev::V3_01,
        SdRev::V4_10,
        SdRev::V5_10,
        SdRev::V6_00,
        SdRev::V7_10,
        SdRev::V8_00,
        SdRev::V9_00,
        SdRev::V9_10,
    ];
    pub const LATEST: SdRev = SdRev::V9_10;
    pub fn name(self) -> &'static str {
        match self {
            SdRev::V1_01 => "1.01",
            SdRev::V1_10 => "1.10",
            SdRev::V2_00 => "2.00",
            SdRev::V3_01 => "3.01",
            SdRev::V4_10 => "4.10",
            SdRev::V5_10 => "5.10",
            SdRev::V6_00 => "6.00",
            SdRev::V7_10 => "7.10",
            SdRev::V8_00 => "8.00",
            SdRev::V9_00 => "9.00",
            SdRev::V9_10 => "9.10",
        }
    }
    pub fn parse(s: &str) -> Option<SdRev> {
        SdRev::ALL.iter().copied().find(|r| r.name() == s)
    }
}

impl Rule {
    /// The Physical Layer revision that introduced the rule (revision history of the 9.10 text); the rules of the other documents
    /// (`SDX-S*`, `SDX-L*`, `SDX-H*`) return the revision of their own document mapped to the first Physical Layer revision they need.
    pub fn since(self) -> SdRev {
        let id = self.id();
        match id.as_bytes().get(4) {
            // SDUC and SD Express (CMD8 bits): Physical Layer 7.10
            Some(b'U' | b'X') => SdRev::V7_10,
            // Function Extension (CMD48 / CMD49 / CMD58 / CMD59): 4.10
            Some(b'E') => SdRev::V4_10,
            // Video Speed Class: 5.00 (archived as 5.10); SD Status
            Some(b'V') => SdRev::V5_10,
            // Command Queue, Cache, Performance Enhancement: 6.00
            Some(b'Q' | b'P') => SdRev::V6_00,
            // SDIO / UHS-II / SDHC rules have their own documents
            _ => SdRev::V4_10,
        }
    }
}

/// What the models do about a feature.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    /// Implemented by sdx: rule IDs that check it.
    Applied(&'static [&'static str]),
    /// Already implemented by `periph::sd` (named); sdx adds nothing.
    Base(&'static str),
    /// Not a digital rule of the bus protocol (reason).
    NotApplicable(&'static str),
}

pub struct Audit {
    pub item: &'static str,
    pub rev: SdRev,
    pub cite: &'static str,
    pub status: Status,
}

macro_rules! a {
    ($item:literal, $rev:ident, $cite:literal, $st:expr) => {
        Audit { item: $item, rev: SdRev::$rev, cite: $cite, status: $st }
    };
}

pub const AUDIT: &[Audit] = &[
    a!("SDHC: CMD8 / R7, HCS / CCS, 512-byte block addressing", V2_00, "PD revision history (2.00), 4.3.13, 4.3.14", Status::Base("periph::sd::Core with CardCfg::sdhc (defined here, docs/ref/sd/README.md)")),
    a!("Speed Class 2 / 4 / 6, Class 10: measurement procedure (AU, RU, write performance)", V2_00, "PD 4.13.1", Status::NotApplicable("a throughput measurement, not a rule of the bus protocol; the SD Status fields it reports are SDX-V3")),
    a!("SDXC: CSD version 2.0 up to 2 TB, exFAT", V3_01, "PD revision history (3.01), 5.3.3", Status::Base("periph::sd::regs::Csd::high_capacity; the CSD of a card read by CMD9 is checked by SDX-U12 for SDUC")),
    a!("UHS-I: 1.8 V signalling (CMD11), SDR12 .. SDR104 / DDR50, tuning (CMD19), current limit", V3_01, "PD 3.9, 4.2.4", Status::NotApplicable("electrical signalling levels and sampling-point tuning; the tuning block is 64 bytes of a fixed pattern with no protocol rule beyond the data framing")),
    a!("Function Extension: extension register space, CMD48 / CMD49 (single block)", V4_10, "PD 5.7.1, 5.7.2.1, 5.7.2.2", Status::Applied(&["SDX-E1", "SDX-E2", "SDX-E3", "SDX-E4", "SDX-E5", "SDX-E6"])),
    a!("Function Extension: CMD58 / CMD59 (multi block), data port", V4_10, "PD 5.7.2.4, 5.7.2.5", Status::Applied(&["SDX-E2"])),
    a!("UHS-II interface", V4_10, "PD 3.10, UHS-II Addendum 1.02", Status::Applied(&[])),
    a!("UHS Speed Grade 3, Power Limit (XPC)", V4_10, "PD 4.13.3, 3.5", Status::NotApplicable("a measurement procedure and a current limit (analog)")),
    a!("Video Speed Class: CMD20 sub-commands, busy limits", V5_10, "PD 4.13.4.7", Status::Applied(&["SDX-V1", "SDX-V2"])),
    a!("SD Status (ACMD13): DAT_BUS_WIDTH, SPEED_CLASS", V5_10, "PD 4.10.2", Status::Applied(&["SDX-V3"])),
    a!("Cache and Self-Maintenance (performance enhancement function)", V6_00, "PD 4.17, 4.18, 5.8.2, Table 5-30", Status::Applied(&["SDX-P1", "SDX-P2"])),
    a!("Command Queue: CMD43 .. CMD47, Task Status, queue modes", V6_00, "PD 4.19", Status::Applied(&["SDX-Q1", "SDX-Q2", "SDX-Q3", "SDX-Q4", "SDX-Q5", "SDX-Q6", "SDX-Q7", "SDX-Q8", "SDX-Q9", "SDX-Q10", "SDX-Q11"])),
    a!("Discard / FULE (CMD38 arguments), Card Ownership Protection, Application Performance Class", V6_00, "PD 4.12, 4.3.7.6, 4.16", Status::NotApplicable("performance classes are measurements; COP and Discard change the content of existing commands (CMD42, CMD38) that periph::sd leaves 'not implemented'")),
    a!("SD Express (PCIe / NVMe): CMD8 PCIe bits, interface detection, PCIe training sideband (PERST#, CLKREQ#, REFCLK)", V7_10, "PD 3.7, 4.3.13, Table 3-13, Figure 3-25", Status::Applied(&["SDX-X1", "SDX-X2", "SDX-X3", "SDX-X4", "SDX-X5", "SDX-X6"])),
    a!("SD Express: the PCIe link itself (TLPs, NVMe)", V7_10, "PD 3.7, 8.3", Status::NotApplicable("the PCIe / NVMe protocols are not part of the SD specification (see crates/pcie*)")),
    a!("SDUC: ACMD41 HO2T / CO2T mutual recognition", V7_10, "PD 4.20.2", Status::Applied(&["SDX-U1", "SDX-U2", "SDX-U3"])),
    a!("SDUC: CSD version 3.0, 28-bit C_SIZE", V7_10, "PD 4.20.1, 5.3.4", Status::Applied(&["SDX-U12"])),
    a!("SDUC: CMD22 address extension, 38-bit addressing, CMD20 Set Free AU", V7_10, "PD 4.20.3, 4.20.5", Status::Applied(&["SDX-U4", "SDX-U5", "SDX-U6", "SDX-U7", "SDX-U8", "SDX-U13"])),
    a!("SDUC: ACMD22 64-bit count, no ACMD23, CMD12 in tran", V7_10, "PD 4.20.4, 4.20.6", Status::Applied(&["SDX-U9", "SDX-U10", "SDX-U11"])),
    a!("SDUC: SD Status SUS_ADDR extension, CMD44 upper address bits", V7_10, "PD 4.20.5.5, 4.19.5", Status::Applied(&["SDX-U6"])),
    a!("CPRM security optional", V7_10, "PD revision history (7.10)", Status::NotApplicable("security applications are a separate specification (Part 3)")),
    a!("Full-size SD Express interfaces (PCIe 4.0 x1, x2, PCIe 3.1 x2)", V8_00, "PD revision history (8.00), 3.7", Status::NotApplicable("PCIe link configuration, outside the SD pins; the SD-side sideband is SDX-X3 .. SDX-X6")),
    a!("Extension commands on a locked card (rule of the Security and Boot function)", V9_00, "PD 4.3.7.5.2", Status::NotApplicable("needs the lock / unlock state machine (CMD42), not modelled by periph::sd")),
    a!("Boot partitions, RPMB, TCG, Write Protect Until Power Cycle", V9_00, "PD 4.21, 4.3.9, 5.8.3", Status::NotApplicable("security and partition functions (ACMD53 / ACMD54 RPMB, TCG storage) are separate specifications")),
    a!("SD Express Speed Class", V9_10, "PD revision history (9.10), 4.13.5", Status::NotApplicable("a measurement over the PCIe interface")),
];
