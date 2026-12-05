// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The tables and figures of the UHS-II Simplified Addendum 1.02 that the Addendum really carries, transcribed from the rendered pages (not from the
//! text extract alone; "PDF p." is the page of Part1_UHS-II_Simplified_Addendum_Ver1.02.pdf, the printed page number is PDF - 12):
//! `docs/ref/sdx/uhs2-figures.md` lists every table / figure of chapters 4 - 6 with its page and whether it is present or "a blank in the Simplified
//! Addendum".
//!
//! * Table 6-1 I/O Address Space Map (PDF p. 56), Table 6-6 CFG_REG Map (PDF p. 76), Table 6-20 Command Register (PDF p. 87), Figure 6-6 payload byte
//!   order (PDF p. 57).
//! * Figure 5-15 Data Link State Machine (PDF p. 51) and Figure 5-13 / Table 5-7 Physical Lane State Machine (PDF p. 50).
//!
//! What is NOT here because the Addendum leaves it blank: the link symbol set (Tables 5-1, 5-2: section 5.2.2), the framing figures (5.2.6, 5.2.7),
//! the 8b/10b coding (4.4, 4.5). Those stay "defined here" in [`crate::uhs2`].

/// IOADR of the CFG_REG window and of CMD_REG (Table 6-1: CFG_REG 000h .. 0FFh, INT_REG 100h .. 17Fh, ST_REG 180h .. 1FFh, CMD_REG 200h .. 2FFh,
/// reserved 300h .. EFFh, VU_REG F00h .. FFFh).
pub const CFG_BASE: u16 = 0x000;
pub const CMD_BASE: u16 = 0x200;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Region {
    Cfg,
    Int,
    St,
    Cmd,
    Reserved,
    Vu,
}

/// Table 6-1: (first IOADR, last IOADR, region).
pub const IOSPACE_MAP: &[(u16, u16, Region)] = &[
    (0x000, 0x0ff, Region::Cfg),
    (0x100, 0x17f, Region::Int),
    (0x180, 0x1ff, Region::St),
    (0x200, 0x2ff, Region::Cmd),
    (0x300, 0xeff, Region::Reserved),
    (0xf00, 0xfff, Region::Vu),
];

pub fn region(ioadr: u16) -> Option<Region> {
    IOSPACE_MAP.iter().find(|(a, b, _)| (*a..=*b).contains(&ioadr)).map(|x| x.2)
}

pub struct CfgReg {
    pub first: u16,
    pub last: u16,
    pub name: &'static str,
    /// The Attrib of the register fields: the Capabilities and Preset registers are RO / HwInit (6.2.9.2: a write is acknowledged and ignored), the
    /// Settings registers are RW.
    pub writable: bool,
}

/// Table 6-6: the CFG_REG map by IOADR (each 64-bit register is two IOADRs).
pub const CFG_MAP: &[CfgReg] = &[
    CfgReg { first: 0x000, last: 0x001, name: "Generic Capabilities", writable: false },
    CfgReg { first: 0x002, last: 0x003, name: "PHY Capabilities", writable: false },
    CfgReg { first: 0x004, last: 0x005, name: "LINK/TRAN Capabilities", writable: false },
    CfgReg { first: 0x006, last: 0x007, name: "Reserved (Capabilities)", writable: false },
    CfgReg { first: 0x008, last: 0x009, name: "Generic Settings", writable: true },
    CfgReg { first: 0x00a, last: 0x00b, name: "PHY Settings", writable: true },
    CfgReg { first: 0x00c, last: 0x00d, name: "LINK/TRAN Settings", writable: true },
    CfgReg { first: 0x00e, last: 0x03f, name: "Reserved", writable: false },
    CfgReg { first: 0x040, last: 0x041, name: "Preset", writable: false },
    CfgReg { first: 0x042, last: 0x0ff, name: "Reserved", writable: false },
];

pub fn cfg_reg(ioadr: u16) -> Option<&'static CfgReg> {
    CFG_MAP.iter().find(|r| (r.first..=r.last).contains(&ioadr))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cat {
    /// Broadcast and P2P.
    Both,
    Broadcast,
    P2p,
}

pub struct Native {
    pub name: &'static str,
    /// IOADR relative to CMD_BASE.
    pub ioadr: u16,
    /// PLEN field (00b: no payload, 01b: 4 bytes).
    pub plen: u8,
    pub cat: Cat,
}

/// Table 6-20.
pub const NATIVE: &[Native] = &[
    Native { name: "FULL_RESET", ioadr: 0x000, plen: 0, cat: Cat::Both },
    Native { name: "GO_DORMANT_STATE", ioadr: 0x001, plen: 1, cat: Cat::Both },
    Native { name: "DEVICE_INIT", ioadr: 0x002, plen: 1, cat: Cat::Broadcast },
    Native { name: "ENUMERATE", ioadr: 0x003, plen: 1, cat: Cat::Broadcast },
    Native { name: "TRANS_ABORT", ioadr: 0x004, plen: 0, cat: Cat::P2p },
];

pub fn native(ioadr: u16) -> Option<&'static Native> {
    NATIVE.iter().find(|n| CMD_BASE + n.ioadr == ioadr)
}

/// The data link states of Figure 5-15 (Inactive: Dormant; Initialize: Wakeup and Config; Active).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dlsm {
    Dormant,
    Wakeup,
    Config,
    Active,
}

/// The arcs of Figure 5-15 (Reset enters Dormant).
pub const DLSM_ARCS: &[(Dlsm, Dlsm)] = &[
    (Dlsm::Dormant, Dlsm::Wakeup),
    (Dlsm::Wakeup, Dlsm::Config),
    (Dlsm::Config, Dlsm::Dormant),
    (Dlsm::Config, Dlsm::Active),
    (Dlsm::Active, Dlsm::Config),
    (Dlsm::Active, Dlsm::Dormant),
];

/// Figure 6-15 / 3.5.2: a Device whose Config Completion is 1 goes from Wakeup straight to Active (the figure draws Wakeup -> Config -> Active in one step).
pub fn arc_allowed(from: Dlsm, to: Dlsm) -> bool {
    from == to || DLSM_ARCS.contains(&(from, to)) || (from == Dlsm::Wakeup && to == Dlsm::Active)
}

/// Table 5-7 (Figure 5-13): the Physical Lane State Machine states of a Lane.
pub const PLSM_STATES: &[(&str, &str)] = &[
    ("I/F Power Off", "the I/F power supply is off: both Tx and Rx go here from any state only when the supply is off"),
    ("OFF", "Tx or Rx is disabled (direction switch); the Lane is high impedance"),
    ("EIDL", "electrical idle with DIF-PD (pull-down): the Lane level power saving state"),
    ("STB", "Lane standby with DIF-L (STB.L) or DIF-H (STB.H): STB.L / STB.H are the prefix / postfix of a group of valid symbols"),
    ("VLD", "valid 8b/10b symbols: LSS sub-state and PKT sub-state"),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn io_space_map_covers_the_12_bit_space_without_gaps() {
        let mut next = 0u32;
        for (a, b, _) in IOSPACE_MAP {
            assert_eq!(u32::from(*a), next);
            next = u32::from(*b) + 1;
        }
        assert_eq!(next, 0x1000);
        assert_eq!(region(0x1ff), Some(Region::St));
        assert_eq!(region(0x200), Some(Region::Cmd));
        assert_eq!(region(0x100), Some(Region::Int));
    }

    #[test]
    fn cfg_map_covers_the_cfg_window_without_gaps() {
        let mut next = 0u16;
        for r in CFG_MAP {
            assert_eq!(r.first, next);
            next = r.last + 1;
        }
        assert_eq!(next, 0x100);
    }

    #[test]
    fn native_commands_follow_table_6_20() {
        assert_eq!(native(CMD_BASE + 1).map(|n| (n.name, n.plen)), Some(("GO_DORMANT_STATE", 1)));
        assert_eq!(native(CMD_BASE + 4).map(|n| n.cat), Some(Cat::P2p));
        assert!(native(CMD_BASE + 5).is_none());
    }

    #[test]
    fn dlsm_arcs_follow_figure_5_15() {
        assert!(arc_allowed(Dlsm::Dormant, Dlsm::Wakeup));
        assert!(arc_allowed(Dlsm::Active, Dlsm::Config));
        assert!(!arc_allowed(Dlsm::Dormant, Dlsm::Active));
        assert!(!arc_allowed(Dlsm::Wakeup, Dlsm::Dormant));
    }
}
