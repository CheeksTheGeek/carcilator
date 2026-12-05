// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Flags, attributes and descriptors of UFS (JESD220 clause 14): identification numbers, sizes, access properties and defaults taken from
//! Tables 14.1, 14.4, 14.13 - 14.17, 14.23, 14.26 and 14.28 of UFS 4.0; the values that differ in UFS 3.1 are named in [`Rev`].

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Rev {
    /// JESD220E, January 2020 (the 3.1 text).
    V31,
    /// JESD220F, August 2022.
    V40,
}

impl Rev {
    pub fn name(self) -> &'static str {
        match self {
            Rev::V31 => "3.1",
            Rev::V40 => "4.0",
        }
    }
    /// wSpecVersion default (Table 14.4: 0310h in 3.1, 0400h in 4.0).
    pub fn spec_version(self) -> u16 {
        match self {
            Rev::V31 => 0x0310,
            Rev::V40 => 0x0400,
        }
    }
}

// ---- flags (Table 14.25 access properties, Table 14.26)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FAcc {
    /// Read / Set only (fDeviceInit): host can set, only the device clears; cleared by a reset.
    SetOnly,
    /// Read / Persistent, host can set but not reset (fPhyResourceRemoval, Table 14.26): kept over a reset.
    SetOnlyPersistent,
    /// Read / Write once
    WriteOnce,
    /// Read / Power on reset
    PowerOnReset,
    /// Read / Volatile
    Volatile,
    /// Read only
    ReadOnly,
    /// Write only / Volatile (cannot be read)
    WriteOnlyVolatile,
}

#[derive(Clone, Copy, Debug)]
pub struct FlagDef {
    pub idn: u8,
    pub name: &'static str,
    pub acc: FAcc,
    pub default: bool,
}

pub const FLAGS: [FlagDef; 10] = [
    FlagDef { idn: 0x01, name: "fDeviceInit", acc: FAcc::SetOnly, default: false },
    FlagDef { idn: 0x02, name: "fPermanentWPEn", acc: FAcc::WriteOnce, default: false },
    FlagDef { idn: 0x03, name: "fPowerOnWPEn", acc: FAcc::PowerOnReset, default: false },
    FlagDef { idn: 0x04, name: "fBackgroundOpsEn", acc: FAcc::Volatile, default: true },
    FlagDef { idn: 0x05, name: "fDeviceLifeSpanModeEn", acc: FAcc::Volatile, default: false },
    FlagDef { idn: 0x06, name: "fPurgeEnable", acc: FAcc::WriteOnlyVolatile, default: false },
    FlagDef { idn: 0x07, name: "fRefreshEnable", acc: FAcc::WriteOnlyVolatile, default: false },
    FlagDef { idn: 0x09, name: "fBusyRTC", acc: FAcc::ReadOnly, default: false },
    FlagDef { idn: 0x0b, name: "fPermanentlyDisableFwUpdate", acc: FAcc::WriteOnce, default: false },
    FlagDef { idn: 0x08, name: "fPhyResourceRemoval", acc: FAcc::SetOnlyPersistent, default: false },
];

/// Flag IDNs Table 14.26 lists as Reserved (00h, 0Ah, 0Ch, 0Dh, 11h, 12h): a query for one fails with Invalid IDN. Defined flags the model does
/// not implement (the WriteBooster flags 0Eh - 10h) and vendor specific ones (FFh) are not constrained.
pub fn flag_reserved(idn: u8) -> bool {
    matches!(idn, 0x00 | 0x0a | 0x0c | 0x0d | 0x11 | 0x12)
}

/// Attribute IDNs Table 14.28 lists as Reserved or Obsolete (01h, 11h, 12h, 13h); bEXTIIDEn (2Ah) is undefined in UFS 3.1.
pub fn attr_reserved(rev: Rev, idn: u8) -> bool {
    matches!(idn, 0x01 | 0x11 | 0x12 | 0x13) || (rev == Rev::V31 && idn == ATTR_EXT_IID_EN)
}

/// Descriptor IDNs Table 14.1 lists as Reserved (03h, 06h, 0Bh - EFh); 0Ah (FBO) and F0h - FFh (vendor specific) are not constrained.
pub fn desc_reserved(idn: u8) -> bool {
    matches!(idn, 0x03 | 0x06 | 0x0b..=0xef)
}

pub fn flag_def(idn: u8) -> Option<FlagDef> {
    FLAGS.iter().copied().find(|f| f.idn == idn)
}

// ---- attributes (Table 14.27 access properties, Table 14.28)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AAcc {
    ReadOnly,
    /// Read / Persistent: kept over reset (not over a power cycle in the model's "power on" reset, which restores nothing persistent).
    Persistent,
    Volatile,
    WriteOnce,
    /// Write only (dSecondsPassed)
    WriteOnly,
}

#[derive(Clone, Copy, Debug)]
pub struct AttrDef {
    pub idn: u8,
    pub name: &'static str,
    pub size: u8,
    pub acc: AAcc,
    pub default: u64,
    /// Highest valid value when the attribute has a bounded range (Table 14.28: bActiveICCLevel 00h..0Fh).
    pub max: u64,
}

pub const ATTR_CURRENT_POWER_MODE: u8 = 0x02;
pub const ATTR_MAX_NUM_RTT: u8 = 0x0c;
pub const ATTR_MAX_DATA_IN: u8 = 0x07;
pub const ATTR_MAX_DATA_OUT: u8 = 0x08;
pub const ATTR_OUT_OF_ORDER: u8 = 0x04;
pub const ATTR_CONFIG_LOCK: u8 = 0x0b;
pub const ATTR_ICC_LEVEL: u8 = 0x03;
pub const ATTR_REF_CLK: u8 = 0x0a;
pub const ATTR_EXT_IID_EN: u8 = 0x2a;

/// bMaxInBufferSize / bMaxOutBufferSize of the model's Geometry Descriptor (in 512 byte units): a single DATA IN / READY TO TRANSFER UPIU
/// carries at most 16 KiB. Defined here (the specification leaves the buffer sizes to the device).
pub const BUF_UNITS: u8 = 0x20;
/// bDeviceRTTCap of the model (defined here; Table 14.4 leaves it to the device).
pub const RTT_CAP: u8 = 4;

pub const ATTRS: [AttrDef; 15] = [
    AttrDef { idn: 0x00, name: "bBootLunEn", size: 1, acc: AAcc::Persistent, default: 0, max: 2 },
    AttrDef { idn: 0x02, name: "bCurrentPowerMode", size: 1, acc: AAcc::ReadOnly, default: 0x11, max: 0xff },
    AttrDef { idn: 0x03, name: "bActiveICCLevel", size: 1, acc: AAcc::Volatile, default: 0, max: 0x0f },
    AttrDef { idn: 0x04, name: "bOutOfOrderDataEn", size: 1, acc: AAcc::WriteOnce, default: 0, max: 3 },
    AttrDef { idn: 0x05, name: "bBackgroundOpStatus", size: 1, acc: AAcc::ReadOnly, default: 0, max: 0xff },
    AttrDef { idn: 0x06, name: "bPurgeStatus", size: 1, acc: AAcc::ReadOnly, default: 0, max: 0xff },
    AttrDef { idn: 0x07, name: "bMaxDataInSize", size: 1, acc: AAcc::Persistent, default: BUF_UNITS as u64, max: BUF_UNITS as u64 },
    AttrDef { idn: 0x08, name: "bMaxDataOutSize", size: 1, acc: AAcc::Persistent, default: BUF_UNITS as u64, max: BUF_UNITS as u64 },
    AttrDef { idn: 0x0a, name: "bRefClkFreq", size: 1, acc: AAcc::Persistent, default: 3, max: 3 },
    AttrDef { idn: 0x0b, name: "bConfigDescrLock", size: 1, acc: AAcc::WriteOnce, default: 0, max: 1 },
    AttrDef { idn: 0x0c, name: "bMaxNumOfRTT", size: 1, acc: AAcc::Persistent, default: 2, max: RTT_CAP as u64 },
    AttrDef { idn: 0x0d, name: "wExceptionEventControl", size: 2, acc: AAcc::Volatile, default: 0, max: 0xffff },
    AttrDef { idn: 0x0e, name: "wExceptionEventStatus", size: 2, acc: AAcc::ReadOnly, default: 0, max: 0xffff },
    AttrDef { idn: 0x0f, name: "dSecondsPassed", size: 4, acc: AAcc::WriteOnly, default: 0, max: 0xffff_ffff },
    AttrDef { idn: 0x2a, name: "bEXTIIDEn", size: 1, acc: AAcc::WriteOnce, default: 0, max: 1 },
];

pub fn attr_def(idn: u8) -> Option<AttrDef> {
    ATTRS.iter().copied().find(|a| a.idn == idn)
}

/// The attributes a revision defines: bEXTIIDEn (2Ah) was added by UFS 4.0 (Annex E.1.1: "EXT_IID added to extend Initiator ID"; the
/// UFS 3.1 text has no such attribute).
pub fn attr_def_rev(rev: Rev, idn: u8) -> Option<AttrDef> {
    attr_def(idn).filter(|a| !(a.idn == ATTR_EXT_IID_EN && rev == Rev::V31))
}

/// Power modes of bCurrentPowerMode (Table 7.10).
pub mod pm {
    pub const IDLE: u8 = 0x00;
    pub const PRE_ACTIVE: u8 = 0x10;
    pub const ACTIVE: u8 = 0x11;
    pub const PRE_SLEEP: u8 = 0x20;
    pub const SLEEP: u8 = 0x22;
    pub const PRE_POWERDOWN: u8 = 0x30;
    pub const POWERDOWN: u8 = 0x33;
    pub fn defined(v: u8) -> bool {
        matches!(v, IDLE | PRE_ACTIVE | ACTIVE | PRE_SLEEP | SLEEP | PRE_POWERDOWN | POWERDOWN)
    }
}

// ---- descriptors (Table 14.1)
pub mod didn {
    pub const DEVICE: u8 = 0x00;
    pub const CONFIG: u8 = 0x01;
    pub const UNIT: u8 = 0x02;
    pub const INTERCONNECT: u8 = 0x04;
    pub const STRING: u8 = 0x05;
    pub const GEOMETRY: u8 = 0x07;
    pub const POWER: u8 = 0x08;
    pub const HEALTH: u8 = 0x09;
}

/// Descriptor sizes (bLength): Device 59h, Unit 2Dh, Interconnect 06h, Geometry 57h, Power 62h, Health 2Dh, String 12h for a 8 character name.
pub fn desc_len(idn: u8) -> Option<usize> {
    match idn {
        didn::DEVICE => Some(0x59),
        didn::UNIT => Some(0x2d),
        didn::INTERCONNECT => Some(0x06),
        didn::GEOMETRY => Some(0x57),
        didn::POWER => Some(0x62),
        didn::HEALTH => Some(0x2d),
        _ => None,
    }
}

#[derive(Clone, Debug)]
pub struct LuCfg {
    pub enabled: bool,
    pub blocks: u64,
}

pub const BLOCK_SHIFT: u8 = 12;
pub const BLOCK: u32 = 1 << BLOCK_SHIFT;
pub const NAME_MFR: &str = "CARCMDLS";
pub const NAME_PRODUCT: &str = "UFS MODEL";
pub const MAX_LU: usize = 8;

pub fn string_desc(s: &str) -> Vec<u8> {
    let mut d = vec![(2 + 2 * s.chars().count()) as u8, didn::STRING];
    for c in s.chars() {
        d.extend_from_slice(&(c as u16).to_be_bytes());
    }
    d
}

pub fn device_desc(rev: Rev, nlu: u8) -> Vec<u8> {
    let mut d = vec![0u8; 0x59];
    d[0] = 0x59;
    d[1] = didn::DEVICE;
    d[6] = nlu; // bNumberLU
    d[7] = 4; // bNumberWLU
    d[0x0a] = 1; // bInitPowerMode: Active
    d[0x0b] = 0x7f; // bHighPriorityLUN
    d[0x0d] = 1; // bSecurityLU
    d[0x10..0x12].copy_from_slice(&rev.spec_version().to_be_bytes());
    d[0x14] = 1; // iManufacturerName
    d[0x15] = 2; // iProductName
    d[0x1a] = 0x16; // bUD0BaseOffset
    d[0x1b] = 0x1a; // bUDConfigPLength
    d[0x1c] = RTT_CAP; // bDeviceRTTCap
    d[0x21] = 32; // bQueueDepth
    d
}

pub fn unit_desc(idx: u8, lu: &LuCfg) -> Vec<u8> {
    let mut d = vec![0u8; 0x2d];
    d[0] = 0x2d;
    d[1] = didn::UNIT;
    d[2] = idx;
    d[3] = u8::from(lu.enabled);
    d[0x0a] = BLOCK_SHIFT;
    d[0x0b..0x13].copy_from_slice(&lu.blocks.to_be_bytes());
    d
}

pub fn interconnect_desc(rev: Rev) -> Vec<u8> {
    // Table 14.17: bcdUniproVersion 0200h and bcdMphyVersion 0500h in 4.0; the 3.1 text names UniPro 1.8 and M-PHY 4.1 (clause 2)
    let (u, m): (u16, u16) = match rev {
        Rev::V40 => (0x0200, 0x0500),
        Rev::V31 => (0x0180, 0x0410),
    };
    let mut d = vec![6, didn::INTERCONNECT];
    d.extend_from_slice(&u.to_be_bytes());
    d.extend_from_slice(&m.to_be_bytes());
    d
}

pub fn geometry_desc(total_blocks: u64) -> Vec<u8> {
    let mut d = vec![0u8; 0x57];
    d[0] = 0x57;
    d[1] = didn::GEOMETRY;
    d[4..12].copy_from_slice(&(total_blocks * u64::from(BLOCK) / 512).to_be_bytes());
    d[0x0c] = MAX_LU as u8;
    d[0x15] = BUF_UNITS;
    d[0x16] = BUF_UNITS;
    d[0x17] = 1; // bRPMB_ReadWriteSize
    d
}

pub fn power_desc() -> Vec<u8> {
    let mut d = vec![0u8; 0x62];
    d[0] = 0x62;
    d[1] = didn::POWER;
    d
}

pub fn health_desc() -> Vec<u8> {
    let mut d = vec![0u8; 0x2d];
    d[0] = 0x2d;
    d[1] = didn::HEALTH;
    d
}
