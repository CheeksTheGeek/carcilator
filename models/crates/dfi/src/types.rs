// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Per-DFI-clock samples of the interface and the link configuration the checker needs.
//!
//! One [`McCycle`] and one [`PhyCycle`] describe the values of every signal in one DFI clock, with the `_pN` / `_wN` replicated signals as arrays
//! (`[0..cmd_ratio)` for the command interface, `[0..data_ratio)` for the data interface; Table 2). Chip selects are normalised to active high
//! (bit r set = rank r selected) whatever the polarity of the memory signal.

use crate::mem::MemType;
use crate::ratio::Ratio;

/// Largest number of phases of a DFI clock (ratio 1:8, Table 36).
pub const MAXP: usize = 8;

/// What a classifier says a command is: the checker needs only whether it moves data.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CmdKind {
    Other,
    Read,
    Write,
    /// A refresh command: the only command the MC may send while the PHY manages the bus (DFI 6.0.1 s3.8).
    Refresh,
}

/// One phase of the command interface.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CmdPhase {
    /// `dfi_cs_pN`, active high; 0 = no command starts in this phase.
    pub cs: u32,
    /// `dfi_cmdaddr_pN`.
    pub cmdaddr: u32,
}

/// One phase of the data interface (MC driven side).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DataPhase {
    pub wrdata_en: bool,
    pub wrdata_cs: u32,
    pub rddata_en: bool,
    pub rddata_cs: u32,
    pub wck_en: bool,
    pub wck_cs: u32,
    /// 'b00 static low, 'b01 static high, 'b10 half-rate toggle, 'b11 full-rate toggle (Table 34).
    pub wck_toggle: u8,
}

/// Everything the MC drives in one DFI clock.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct McCycle {
    pub cmd: [CmdPhase; MAXP],
    pub data: [DataPhase; MAXP],
    pub init_start: bool,
    /// `dfi_reset_n_pN` and `dfi_cke_pN` (DFI 4.0 / 5.x control interface; LPDDR4 only: the other memory types here have the PHY own reset and clock enables). Not checked.
    pub reset_n: [bool; MAXP],
    pub cke: [bool; MAXP],
    pub sleep: bool,
    pub cmd_freq_ratio: u8,
    pub data_freq_ratio: u8,
    pub frequency: u8,
    pub freq_fsp: u8,
    pub ctrlupd_req: bool,
    pub phyupd_ack: bool,
    /// `dfi_phymngd_ack` (Table 44).
    pub phymngd_ack: bool,
    /// `dfi_ctrlmsg_req` (Table 47); `dfi_ctrlmsg` / `dfi_ctrlmsg_data` carry no checked rule.
    pub ctrlmsg_req: bool,
    /// `dfi_cmd_en_pN` (Table 25).
    pub cmd_en: [bool; MAXP],
    pub lp_ctrl_req: bool,
    pub lp_ctrl_wakeup: u8,
    pub lp_data_req: bool,
    pub lp_data_wakeup: u8,
}

/// Everything the PHY drives in one DFI clock.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PhyCycle {
    pub init_complete: bool,
    /// `dfi_rddata_valid_wN`.
    pub rddata_valid: [bool; MAXP],
    pub ctrlupd_ack: bool,
    pub phyupd_req: bool,
    pub lp_ctrl_ack: bool,
    pub lp_data_ack: bool,
    /// `dfi_phymngd_req`, `dfi_phymngd_type`, `dfi_phymngd_state_sel`, `dfi_phymngd_cs_state` (Table 44).
    pub phymngd_req: bool,
    pub phymngd_type: u8,
    pub phymngd_state_sel: bool,
    pub phymngd_cs_state: u32,
    /// `dfi_ctrlmsg_ack` (Table 47).
    pub ctrlmsg_ack: bool,
}

/// Timing parameters. Units follow Tables 26 to 43: `tphy_wrlat`, `trddata_en`, `tphy_rdlat` and `dfirw_length` in DATA clock cycles
/// (a data phase of `dfi_*_pN` is one data clock); the status, update and low power windows are "Control clock" cycles in the tables, taken
/// here as DFI clock cycles (defined here: the specification does not tie the Control clock to the DFI clock when the ratios differ).
#[derive(Clone, Debug)]
pub struct Timing {
    /// Table 29: write command (reference point of Table 54) to `dfi_wrdata_en`.
    pub tphy_wrlat: u32,
    /// Table 32 and the `dfi_rddata_en` description of Table 31: read command to `dfi_rddata_en`.
    pub trddata_en: u32,
    /// Table 32: maximum, `dfi_rddata_en` to `dfi_rddata_valid`.
    pub tphy_rdlat: u32,
    /// Table 29 note c: data clocks one read or write command moves (BL/2, plus CRC clocks when the protocol adds them).
    pub dfirw_length: u32,
    /// Table 37.
    pub tinit_start: u32,
    pub tinit_complete: u32,
    pub tsleep_start: u32,
    pub tsleep_complete: u32,
    /// Table 40: the PHY acknowledge window and the least time a request is asserted, shared by the control and data interfaces.
    pub tlp_resp: u32,
    /// Table 40: the eight wakeup options (`dfi_lp_ctrl_wakeup` / `dfi_lp_data_wakeup` select one).
    pub tlp_ctrl_wakeup_option: [u32; 8],
    pub tlp_data_wakeup_option: [u32; 8],
    /// Table 43.
    pub tctrlupd_min: u32,
    pub tctrlupd_max: u32,
    pub tphyupd_resp: u32,
    /// Table 45: `dfi_phymngd_req` to `dfi_phymngd_ack`, and `dfi_phymngd_ack` to the end of the request for `dfi_phymngd_type` 0..3.
    pub tphymngd_resp: u32,
    pub tphymngd_type: [u32; 4],
    /// Table 48: `dfi_ctrlmsg_req` to `dfi_ctrlmsg_ack`, and the longest `dfi_ctrlmsg_ack`.
    pub tctrlmsg_resp: u32,
    pub tctrlmsg_max: u32,
    /// Defined here (DFI6-WCK-3): data clocks between an enabled data clock of `dfi_wrdata_en` / `dfi_rddata_en` and the same data at the DRAM pins, the clock in which
    /// the WCK must be on. 0 for a PHY that passes the data at once (the specification leaves the relation to the PHY: `tphy_wcklat` has no minimum, T35).
    pub wck_wr_lead: u32,
    pub wck_rd_lead: u32,
}

impl Timing {
    /// A configuration usable as a starting point (values are "defined here": the specification leaves them to the PHY / MC).
    pub fn typical() -> Timing {
        Timing {
            tphy_wrlat: 6,
            trddata_en: 8,
            tphy_rdlat: 20,
            dfirw_length: 8,
            tinit_start: 8,
            tinit_complete: 8,
            tsleep_start: 8,
            tsleep_complete: 8,
            tlp_resp: 7,
            tlp_ctrl_wakeup_option: [4, 8, 16, 32, 64, 128, 256, 512],
            tlp_data_wakeup_option: [4, 8, 16, 32, 64, 128, 256, 512],
            tctrlupd_min: 4,
            tctrlupd_max: 64,
            tphyupd_resp: 16,
            tphymngd_resp: 16,
            tphymngd_type: [16, 32, 64, 128],
            tctrlmsg_resp: 8,
            tctrlmsg_max: 8,
            wck_wr_lead: 0,
            wck_rd_lead: 0,
        }
    }
}

/// The link the checker watches.
#[derive(Clone, Debug)]
pub struct LinkCfg {
    pub mem: MemType,
    /// `dfi_2n_mode` operation (DDR5).
    pub two_n: bool,
    pub cmd_ratio: Ratio,
    pub data_ratio: Ratio,
    pub timing: Timing,
    /// `Some(tphy_cmd_en)` when the command bus enable feature is in use (Table 26, in command clocks): `dfi_cmd_en` must lead every command clock by that much.
    pub cmd_en: Option<u32>,
    /// The PHY returns read data in the rotating word order of s4.8.4 (checked as DFI6-RD-7).
    pub rolling_read: bool,
}

impl LinkCfg {
    pub fn new(mem: MemType, cmd_ratio: Ratio, data_ratio: Ratio) -> LinkCfg {
        LinkCfg { mem, two_n: false, cmd_ratio, data_ratio, timing: Timing::typical(), cmd_en: None, rolling_read: false }
    }

    /// Ticks per DFI clock: the common subdivision of the command and data phase grids.
    pub fn ticks(&self) -> u64 {
        crate::ratio::lcm(self.cmd_ratio.phases(), self.data_ratio.phases()) as u64
    }
}
