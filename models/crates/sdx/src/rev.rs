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
    a!("UHS-II interface", V4_10, "PD 3.10, UHS-II Addendum 1.02", Status::Applied(&["SDX-L1", "SDX-L2", "SDX-L3", "SDX-L4", "SDX-L5", "SDX-L6", "SDX-L7", "SDX-L8", "SDX-L9", "SDX-L10", "SDX-L11", "SDX-L12", "SDX-L13"])),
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

/// SDIO Specification revisions (the CCCR 00h coding is 0, 1, 3, 4; 1.20 was never released).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SdioRev {
    V1_00,
    V1_10,
    V2_00,
    V3_00,
}

impl SdioRev {
    pub const ALL: &'static [SdioRev] = &[SdioRev::V1_00, SdioRev::V1_10, SdioRev::V2_00, SdioRev::V3_00];
    pub fn name(self) -> &'static str {
        match self {
            SdioRev::V1_00 => "1.00",
            SdioRev::V1_10 => "1.10",
            SdioRev::V2_00 => "2.00",
            SdioRev::V3_00 => "3.00",
        }
    }
    /// The code of CCCR 00h bits 7:4.
    pub fn code(self) -> u8 {
        match self {
            SdioRev::V1_00 => 0,
            SdioRev::V1_10 => 1,
            SdioRev::V2_00 => 3,
            SdioRev::V3_00 => 4,
        }
    }
}

impl Rule {
    /// The SDIO revision that introduced an `SDX-S*` rule (TPLFE_ENABLE_TIMEOUT_VAL was added in 1.10, the other rules exist since 1.00).
    pub fn sdio_since(self) -> SdioRev {
        if self == Rule::IorTimeout { SdioRev::V1_10 } else { SdioRev::V1_00 }
    }
}

/// The SDIO 3.00 table of contents against the models.
pub const SDIO_AUDIT: &[(&str, &str, Status)] = &[
    ("CMD5 / R4 initialisation, CMD3 / CMD7", "SDIO 3.1 - 3.3", Status::Applied(&["SDX-S12", "SDX-S13"])),
    ("Combo card: memory commands next to I/O commands, modified R6, SDIO reset (CMD0 / RES)", "SDIO 3.4, 4.2, 4.3, 4.4", Status::NotApplicable("the memory side of a combo card is the Physical Layer card (periph::sd, sdx::phys); the two are not combined in one model; the RES reset is SDX-S3")),
    ("Bus width, block sizes, data transfer abort", "SDIO 4.5, 4.8, 4.9", Status::Applied(&["SDX-S15", "SDX-S20"])),
    ("CMD52 (R5), CMD53 byte / block mode, fixed / incrementing address", "SDIO 5.1 - 5.3", Status::Applied(&["SDX-S9", "SDX-S10", "SDX-S11", "SDX-S14", "SDX-S15"])),
    ("Register access time (1 s)", "SDIO 6.2", Status::Applied(&["SDX-S8"])),
    ("Interrupts: enable, level sensitive hold, clear", "SDIO 6.3, 8.1.1, 8.1.2, 8.1.7", Status::Applied(&["SDX-S5", "SDX-S6", "SDX-S7"])),
    ("Interrupt Period definition, block gap interrupt, terminated transfer interrupt cycle, asynchronous interrupt", "SDIO 8.1.3 - 8.1.6, 8.2", Status::NotApplicable("'not included in the Simplified Specification': the period is defined here as the clock edges outside a data transfer (README); S4MI = 0")),
    ("Suspend / resume (bus release request, BS / BR)", "SDIO 6.4, 6.9 0Ch, 9", Status::Applied(&["SDX-S18", "SDX-S19"])),
    ("Resume sequence, read wait (DAT2), CMD52 during data transfer details", "SDIO 6.5, 9, 10", Status::NotApplicable("chapters 9 (rest) and 10 are not included in the Simplified Specification; resume and read wait are not modelled")),
    ("CCCR registers", "SDIO 6.9, Table 6-1", Status::Applied(&["SDX-S1", "SDX-S2", "SDX-S3", "SDX-S4"])),
    ("FBR registers, CIS pointers, block size registers", "SDIO 6.10", Status::Applied(&["SDX-S15", "SDX-S16"])),
    ("CIS: tuple chain, CISTPL_MANFID / FUNCID / FUNCE", "SDIO 6.11, 16", Status::Applied(&["SDX-S16", "SDX-S17"])),
    ("Code Storage Area (CSA)", "SDIO 7", Status::NotApplicable("optional per function; the function register map is defined here without a CSA")),
    ("Power control, high speed mode, UHS-I bus speed select registers", "SDIO 11, 12", Status::NotApplicable("analog power budgets and bus timing; the registers read 0 in the model")),
    ("Form factors, voltages, embedded SDIO", "SDIO 13, 14, 17", Status::NotApplicable("mechanical and electrical")),
    ("SPI mode of an SDIO card: mode selection, modified R1, R4 / R5 in SPI format, tokens, interrupt pin, CRC on", "SDIO 2.2.1, 3.3, 4.10, 5.2.2, 8.1.1, Table C-2; PD 7.2, 7.3", Status::Applied(&["SDX-I1", "SDX-I2", "SDX-I3", "SDX-I4", "SDX-I5", "SDX-I6", "SDX-I7", "SDX-I8", "SDX-I9", "SDX-I10"])),
    ("SPI timing (NCR / NAC in bytes), I/O abort of an SPI write, suspend / resume and read wait in SPI", "PD 7.5, SDIO 6.4, 6.5, 6.9 ASx", Status::NotApplicable("PD 7.5 timing diagrams are removed in the Simplified Specification (NCR = 8 bytes defined here); suspend / resume and read wait do not apply to SPI (SDIO 6.4, 6.5); the abort 'does not work for SPI write operations' (6.9)")),
    ("Standard function application specifications: Bluetooth Type-A, Wireless LAN, iSDIO, NFC interface, Extended Security, ASSD extension, SD Extensions API", "Parts E2, E7, A1, A5 and the Part 1 addenda", Status::NotApplicable("application layers above the SDIO function interface (and file-system / security APIs); the interface under them is this item")),
];

/// The UHS-II Simplified Addendum 1.02 table of contents against the models.
pub const UHS2_AUDIT: &[(&str, &str, Status)] = &[
    ("Topologies (point to point, ring, hub), multi-device broadcast", "UHS2 3.2", Status::NotApplicable("one host and one device (point to point); the ring bypass / hub forwarding is not modelled; broadcast packets are checked (SDX-L2)")),
    ("UHS-II packet, transaction layers: CM-TRAN, SD-TRAN, aborting a transaction", "UHS2 3.3, 3.4, 6, 7", Status::Applied(&["SDX-L1", "SDX-L5", "SDX-L6", "SDX-L7", "SDX-L13"])),
    ("Initialisation flow: PHY wakeup, device initialisation, enumeration, configuration", "UHS2 3.5, 6.2.3, 6.2.6 - 6.2.9", Status::Applied(&["SDX-L10", "SDX-L12"])),
    ("Physical layer: lanes, range definition, electrical specification, eye mask, jitter, return loss, power supply", "UHS2 4.1 - 4.3", Status::NotApplicable("electrical (differential signalling, eye mask); the model works on decoded link symbols")),
    ("EIDL state and wakeup timing", "UHS2 4.4, 4.7 Time A", Status::Applied(&["SDX-L12"])),
    ("Symbol coding (8b/10b), loopback, PHY test mode", "UHS2 4.5 - 4.7", Status::NotApplicable("8b/10b coding (4.4, 4.5), the symbol tables 5-1 / 5-2 (5.2.2) and the test mode sequences are BLANK in the Simplified Addendum (checked on the rendered pages, docs/ref/sdx/uhs2-figures.md); the link symbols are defined here (uhs2.rs)")),
    ("Link layer: LSS, packet header, MSG (FCREQ / FCRDY / STAT, duplication), error identifiers, framing, CRC16", "UHS2 5.2.1 - 5.2.6", Status::Applied(&["SDX-L1", "SDX-L2", "SDX-L3", "SDX-L4", "SDX-L8", "SDX-L9"])),
    ("PLSM, DLSM (dormant, wakeup, config, active): Figure 5-13, Table 5-7, Figure 5-15", "UHS2 5.2.8, 5.2.9", Status::Applied(&["SDX-L11", "SDX-L12", "SDX-L17"])),
    ("I/O address space map, CFG_REG map, native command table (PLEN, category), RO register writes, Config Completion", "UHS2 6.2.1 Table 6-1, 6.2.9.1 Table 6-6, 6.2.9.2.4 Table 6-10, 6.2.12 Table 6-20", Status::Applied(&["SDX-L14", "SDX-L15", "SDX-L16", "SDX-L17"])),
    ("Dormant state, hibernate mode, reset (FULL_RESET)", "UHS2 6.2.4, 6.2.5", Status::Applied(&["SDX-L11"])),
    ("DATA burst retry, N_FCU, block / byte mode framing, fractional bursts", "UHS2 5.2.6 figures", Status::NotApplicable("sections 5.2.6 - 5.2.7 (framing figures, retry) are blank in the Simplified Addendum (docs/ref/sdx/uhs2-figures.md); the burst is a plain sequence of DATA packets after FCRDY")),
    ("CFG_REG, ST_REG, INT_REG, CMD_REG register content", "UHS2 6.2.9 - 6.2.12, Appendix D", Status::NotApplicable("only the CFG_REG window and the CMD_REG command addresses are modelled; register field semantics (capability bits, interrupts) are not checked")),
    ("SD-TRAN encapsulation of SD commands (CMD / RES / DATA over UHS-II)", "UHS2 7", Status::NotApplicable("the native DCMD / RES / DATA path is modelled; the SD-TRAN encapsulated command formats are not")),
    ("Boot code loading, UHS-II card interface selection and voltage switching, test mode", "UHS2 3.5.2, 7.2.3, 8, 9", Status::NotApplicable("sequences on the legacy SD pins and boot memory; outside the link model")),
];

/// The SD Host Controller Simplified Specification against the model. Revisions of the specification: 1.00, 2.00, 3.00 (archive, read) and **4.00 / 4.10 / 4.20**
/// (the 4.20 PDF of `/root/hw-specs/sd-card`, 13454 lines of text, read in round 3; its Table 1-1, the Host Controller Version register and the "from Version 4.xx"
/// sentences give the version of every feature, `sdx::sdhci::v4::rule_since`).
pub const SDHC_AUDIT: &[(&str, &str, Status)] = &[
    ("Register map (offsets 000h .. 0FEh), capabilities, version", "SDHC 3.00 2.1.1, Table 2-1, 2.2.25, 2.2.34", Status::Applied(&["SDX-H5", "SDX-H6"])),
    ("Command flow: Argument 1, Transfer Mode, Command, response registers, Present State inhibits", "SDHC 3.00 2.2.4 - 2.2.9, 3.7", Status::Applied(&["SDX-H1", "SDX-H8"])),
    ("Clock control: Internal Clock Enable / Stable, SD Clock Enable", "SDHC 3.00 2.2.14, 1.12", Status::Applied(&["SDX-H7"])),
    ("Software reset", "SDHC 3.00 2.2.16", Status::Applied(&["SDX-H6"])),
    ("Interrupt status, status enable, signal enable (RW1C)", "SDHC 3.00 2.2.17 - 2.2.22", Status::Applied(&["SDX-H5"])),
    ("PIO data transfer through the Buffer Data Port: writes (Buffer Write Enable / Ready, block fill, excess ignored)", "SDHC 3.00 1.7.1, 2.2.8, 2.2.9 bit 10, 3.7.2.1", Status::Applied(&["SDX-H9", "SDX-H10", "SDX-H11"])),
    ("PIO reads through the Buffer Data Port, SDMA (system address)", "SDHC 3.00 2.2.8, 1.13 / 3.7", Status::NotApplicable("modelled and exercised by the driver (scoreboard of the data); no rule beyond the register rules above")),
    ("ADMA2: descriptor table (Valid / End / Int / Act, Nop / Tran / Link), length field, alignment, ADMA Error", "SDHC 3.00 1.13", Status::Applied(&["SDX-H2", "SDX-H3", "SDX-H4"])),
    ("Auto CMD23 (Auto CMD Enable 10b), Argument 2, response in REP[127:96], Auto CMD Error Status", "SDHC 3.00 1.15, 2.2.1, 2.2.5, 2.2.7, 2.2.9, 2.2.17 / 2.2.18, 2.2.23", Status::Applied(&["SDX-H12", "SDX-H13", "SDX-H14", "SDX-H15", "SDX-H16", "SDX-H17", "SDX-H18"])),
    ("Auto CMD12 (Auto CMD Enable 01b)", "SDHC 3.00 1.11, 2.2.5, 2.2.7", Status::NotApplicable("modelled (Transfer Complete after its response, response in REP[127:96], Auto CMD Error Status bits of its response error); the register placement is SDX-H16, no further rule")),
    ("Host Control 2: Host Version 4 Enable, 64-bit Addressing, CMD23 Enable, ADMA2 Length Mode; Capabilities 64-bit System Address Support for V3 / V4; DMA Select in Version 4 mode", "SDHC 4.20 2.2.11, 2.2.25, 2.2.26, Table 2-35", Status::Applied(&["SDX-H19", "SDX-H20", "SDX-H21"])),
    ("32-bit Block Count (offset 000h) and the 16-bit / 32-bit selection; Auto CMD12 with the 32-bit count", "SDHC 4.20 1.15, 2.2.1, 2.2.3, 2.2.5", Status::Applied(&["SDX-H30", "SDX-H34"])),
    ("SDMA in Version 4 mode: the 64-bit ADMA System Address register", "SDHC 4.20 2.2.1 (2), 2.2.31 (1), Table 2-35", Status::Applied(&["SDX-H29"])),
    ("ADMA2 in Version 4 mode: 128-bit descriptor lines (64-bit addressing), 64-bit lines (32-bit addressing), 16-bit and 26-bit data length", "SDHC 4.20 1.13.2, 1.13.3.1 Figure 1-11, Tables 1-11 .. 1-13", Status::Applied(&["SDX-H31", "SDX-H32"])),
    ("Auto CMD Auto Select (Auto CMD Enable 11b) and CMD23 Enable", "SDHC 4.20 2.2.5 Auto CMD Enable (3), 2.2.25 bit 11", Status::Applied(&["SDX-H33"])),
    ("ADMA3: Integrated Descriptor, Command Descriptor (SD mode), the ST3 state machine, the trigger, Transfer Complete, CDEnd (4.20), the descriptor programming requirements", "SDHC 4.20 1.13.4, 2.2.33, 2.2.30", Status::Applied(&["SDX-H22", "SDX-H23", "SDX-H24", "SDX-H25", "SDX-H26", "SDX-H27", "SDX-H28", "SDX-H35", "SDX-H36", "SDX-H37", "SDX-H38", "SDX-H39", "SDX-H40"])),
    ("Response error check (Response Interrupt Disable, Response Error Check Enable, R1 / R5, Response Error D11)", "SDHC 4.20 2.2.5 bits 8 / 7 / 6, 2.2.19 D11, 1.13.4.4, 1.17.3", Status::Applied(&["SDX-H41", "SDX-H42"])),
    ("Command Inhibit (CMD) held while a response error is indicated; Software Reset For CMD Line; Sub Command Flag / Sub Command Status; Command Not Issued By Error", "SDHC 4.20 1.17.1, 1.17.2, 2.2.6 bit 2, 2.2.9 D28 / D27, 2.2.17 bit 1", Status::Applied(&["SDX-H43", "SDX-H44"])),
    ("Host Controller Version register: 03h / 04h / 05h for 4.00 / 4.10 / 4.20", "SDHC 4.20 2.3.16, Table 2-63", Status::NotApplicable("modelled (the model is configured as a 3.00, 4.00, 4.10 or 4.20 controller) and read by the driver program, which compares it with the version it was told: a scoreboard check, no rule")),
    ("Command issuing during data transfer: any command without the DAT line (CMD52) while data moves, from 4.20", "SDHC 4.20 2.2.6, 1.17.4, Table 1-17", Status::NotApplicable("not modelled: the host engine carries one SD transaction at a time (a command during a data transfer would need two concurrent transactions); the Sub Command Flag / Status and the hold of Command Inhibit (CMD) that make it usable are modelled (SDX-H43, SDX-H44)")),
    ("UHS-II Command Descriptor (Act = 011b), UHS-II registers 080h .. 0FFh and 100h .. 1FFh, UHS-II ADMA3", "SDHC 4.20 1.13.4.2 (2), 2.3, 2.4, 3.13", Status::NotApplicable("the UHS-II link of this crate is the symbol level model of sdx::uhs2 (no SD Host Controller register interface above it); a Command Descriptor of UHS-II type stops the model's ADMA3 with an ADMA Error")),
    ("Version 4.10 additions without bus protocol content: PLL Enable, Host Regulator Voltage Stable, FX Event, preset value for UHS-II, Embedded Control register", "SDHC 4.20 2.2.15 bit 3, 2.2.9 D25, 2.2.18 D13, 2.2.32, 2.4.4", Status::NotApplicable("clock generator / regulator / platform registers: the model's clock control is the Internal Clock Stable follow of 20 us (SDX-H7) and no regulator exists")),
    ("UHS-I: Host Control 2, tuning, preset values, driver strength, 1.8 V signalling", "SDHC 3.00 2.2.24, 2.2.31, 3.6", Status::NotApplicable("bus speed and signalling selection; the registers read 0 in the model")),
    ("Shared bus, slot interrupt status, wakeup, card detect / write protect, bus power, block gap, test registers", "SDHC 3.00 2.2.11 - 2.2.13, 2.2.32, 2.2.33", Status::NotApplicable("platform features without SD-bus protocol content (single slot, no card detect line in the model)")),
    ("Open RTL host controllers", "-", Status::NotApplicable("nbdd0121/sdhci (SystemVerilog, Apache-2.0, pinned) is run unmodified against the sdx card model by tools/oss/sdhci_nbdd.sh; findings in docs/ref/oss-sdhci-nbdd.md")),
];
