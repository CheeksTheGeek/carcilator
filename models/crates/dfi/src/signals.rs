// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The interface definitions: every signal of the interfaces this crate checks, with direction, group, phasing and the DFI 6.0.1 table
//! that defines it. Widths are given by the parameter that sets them in the specification (`DFI Data Width`, ...), not by a number.

use crate::mem::MemType;

/// Direction as in the "From" column of the signal tables.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dir {
    Mc,
    Phy,
}

/// Interface groups of Table 1 that this crate covers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    Command,
    WriteData,
    ReadData,
    Wck,
    Status,
    LowPower,
    Update,
    PhyManaged,
    Message,
    Error,
}

/// Which clock the `_pN` / `_wN` replication follows (Table 2): command clock phases, data clock phases or none (one signal per DFI clock).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phasing {
    Command,
    Data,
    None,
}

#[derive(Clone, Copy, Debug)]
pub struct SigDef {
    pub name: &'static str,
    pub dir: Dir,
    pub group: Group,
    pub phasing: Phasing,
    /// Width term of the specification ("1 bit", "3 bits", "DFI Data Width", ...).
    pub width: &'static str,
    /// The table of DFI 6.0.1 that defines the signal.
    pub table: u8,
    /// Memory types the signal is defined for; `None` = all of DDR5, LPDDR5, LPDDR6.
    pub only: Option<fn(MemType) -> bool>,
}

fn wck_only(m: MemType) -> bool {
    m.has_wck()
}

macro_rules! sig {
    ($n:expr, $d:ident, $g:ident, $p:ident, $w:expr, $t:expr) => {
        SigDef { name: $n, dir: Dir::$d, group: Group::$g, phasing: Phasing::$p, width: $w, table: $t, only: None }
    };
    ($n:expr, $d:ident, $g:ident, $p:ident, $w:expr, $t:expr, $only:expr) => {
        SigDef { name: $n, dir: Dir::$d, group: Group::$g, phasing: Phasing::$p, width: $w, table: $t, only: Some($only) }
    };
}

/// All signals, in table order (Tables 25, 28, 31, 34, 36, 39, 42, 44, 47, 49).
pub fn signal_defs() -> &'static [SigDef] {
    const DEFS: &[SigDef] = &[
        sig!("dfi_2n_mode", Mc, Command, Command, "1 bit", 25),
        sig!("dfi_alert", Phy, Command, Command, "DFI Alert Width", 25),
        sig!("dfi_cmdaddr", Mc, Command, Command, "DFI Address Width", 25),
        sig!("dfi_cmd_en", Mc, Command, Command, "1 bit", 25),
        sig!("dfi_cs", Mc, Command, Command, "DFI Chip Select Width", 25),
        sig!("dfi_cs_geardown", Mc, Command, Command, "1 bit", 25),
        sig!("dfi_dram_clk_disable", Mc, Command, Command, "DFI DRAM Clk Disable Width", 25),
        sig!("dfi_caparity", Mc, Command, Command, "1 bit", 25),
        sig!("dfi_reset", Mc, Command, Command, "DFI Reset Width", 25),
        sig!("dfi_data_alert", Phy, WriteData, Data, "DFI Data Alert Width", 28),
        sig!("dfi_wrdata", Mc, WriteData, Data, "DFI Data Width", 28),
        sig!("dfi_wrdata_crc", Mc, WriteData, Data, "DFI Data Width / 8", 28),
        sig!("dfi_wrdata_cs", Mc, WriteData, Data, "DFI Physical Rank Width", 28),
        sig!("dfi_wrdata_dbi_mask", Mc, WriteData, Data, "DFI Data Width / 8", 28),
        sig!("dfi_wrdata_ecc", Mc, WriteData, Data, "DFI ECC Width", 28),
        sig!("dfi_wrdata_en", Mc, WriteData, Data, "DFI Data Enable Width", 28),
        sig!("dfi_wrparity", Mc, WriteData, Data, "DFI Data Parity Width", 28),
        sig!("dfi_rddata", Phy, ReadData, Data, "DFI Data Width", 31),
        sig!("dfi_rddata_crc", Mc, ReadData, Data, "DFI Data Width / 8", 31),
        sig!("dfi_rddata_cs", Mc, ReadData, Data, "DFI Physical Rank Width", 31),
        sig!("dfi_rddata_dbi", Phy, ReadData, Data, "DFI DBI Width", 31),
        sig!("dfi_rddata_ecc", Phy, ReadData, Data, "DFI ECC Width", 31),
        sig!("dfi_rddata_en", Mc, ReadData, Data, "DFI Data Enable Width", 31),
        sig!("dfi_rddata_sev", Phy, ReadData, Data, "DFI Severity Width", 31),
        sig!("dfi_rddata_valid", Phy, ReadData, Data, "DFI Read Data Valid Width", 31),
        sig!("dfi_rdparity", Phy, ReadData, Data, "DFI Data Parity Width", 31),
        sig!("dfi_rdparity_valid", Phy, ReadData, Data, "DFI Read Parity Valid Width", 31),
        sig!("dfi_wck_cs", Mc, Wck, Data, "DFI WCK Width x DFI CS Width x DFI Data Slice Count", 34, wck_only),
        sig!("dfi_wck_en", Mc, Wck, Data, "DFI WCK Width x Data Slice Count", 34, wck_only),
        sig!("dfi_wck_toggle", Mc, Wck, Data, "DFI WCK Width x 2 x Data Slice Count", 34, wck_only),
        sig!("dfi_cmd_freq_ratio", Mc, Status, None, "3 bits", 36),
        sig!("dfi_data_freq_ratio", Mc, Status, None, "3 bits", 36),
        sig!("dfi_freq_fsp", Mc, Status, None, "DFI FSP Width", 36),
        sig!("dfi_frequency", Mc, Status, None, "up to 6 bits", 36),
        sig!("dfi_init_complete", Phy, Status, None, "1 bit", 36),
        sig!("dfi_init_start", Mc, Status, None, "1 bit", 36),
        sig!("dfi_sleep", Mc, Status, None, "1 bit", 36),
        sig!("dfi_lp_ctrl_ack", Phy, LowPower, None, "1 bit", 39),
        sig!("dfi_lp_ctrl_req", Mc, LowPower, None, "1 bit", 39),
        sig!("dfi_lp_ctrl_wakeup", Mc, LowPower, None, "3 bits", 39),
        sig!("dfi_lp_data_ack", Phy, LowPower, None, "1 bit", 39),
        sig!("dfi_lp_data_req", Mc, LowPower, None, "1 bit", 39),
        sig!("dfi_lp_data_wakeup", Mc, LowPower, None, "3 bits", 39),
        sig!("dfi_ctrlupd_ack", Phy, Update, None, "1 bit", 42),
        sig!("dfi_ctrlupd_req", Mc, Update, None, "1 bit", 42),
        sig!("dfi_phyupd_ack", Mc, Update, None, "1 bit", 42),
        sig!("dfi_phyupd_req", Phy, Update, None, "1 bit", 42),
        sig!("dfi_phyupd_type", Phy, Update, None, "2 bits", 42),
        sig!("dfi_phymngd_ack", Mc, PhyManaged, None, "1 bit", 44),
        sig!("dfi_phymngd_cs_state", Phy, PhyManaged, None, "DFI Chip Select Width", 44),
        sig!("dfi_phymngd_req", Phy, PhyManaged, None, "1 bit", 44),
        sig!("dfi_phymngd_state_sel", Phy, PhyManaged, None, "1 bit", 44),
        sig!("dfi_phymngd_type", Phy, PhyManaged, None, "2 bits", 44),
        sig!("dfi_ctrlmsg", Mc, Message, None, "8 bits", 47),
        sig!("dfi_ctrlmsg_ack", Phy, Message, None, "1 bit", 47),
        sig!("dfi_ctrlmsg_data", Mc, Message, None, "16 bits", 47),
        sig!("dfi_ctrlmsg_req", Mc, Message, None, "1 bit", 47),
        sig!("dfi_phy_error", Phy, Error, None, "DFI Error Width", 49),
        sig!("dfi_phy_error_info", Phy, Error, None, "DFI Error Width x 4", 49),
    ];
    DEFS
}

impl SigDef {
    /// Is the signal part of the interface of `m`?
    pub fn applies(&self, m: MemType) -> bool {
        self.only.is_none_or(|f| f(m))
    }
}
