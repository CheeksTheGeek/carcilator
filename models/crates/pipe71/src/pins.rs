// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The PIPE 7.1 pins of one lane for every mode (Tables 6-1..6-24), sampled once per PCLK, plus the environment the checker needs and the message-bus register map used by
//! the mode rules.

use crate::time::Ps;

/// 160 bits of `TxData` / `RxData` (the widest SerDes interface; USB4 uses 56, PCIe 80 / 160).
pub type Bits = [u64; 3];

/// Message-bus register addresses used by the mode rules (PIPE 7.1 section 7). `MAC` registers are written by the PHY (P2M), `PHY` registers by the MAC (M2P).
pub mod reg {
    /// PHY Rx Control5 (Table 7-11): bit 0 RxLaneEnable.
    pub const PHY_RX_CONTROL5: u16 = 0x009;
    /// PHY Tx Control10 (Table 7-22): bit 0 TxLaneEnable.
    pub const PHY_TX_CONTROL10: u16 = 0x40A;
    /// PHY Common Control0 (Table 7-23): bit 1 MacTransmitLFPS, bit 0 EncodeDecodeBypass.
    pub const PHY_COMMON_CONTROL0: u16 = 0x800;
    /// PHY Near End Loopback Control (Table 7-24): bit 7 NELB Enable, bits 2:0 loopback position.
    pub const PHY_NELB_CONTROL: u16 = 0x801;
    /// MAC Rx Status6 (Table 7-42): bit 0 RxLaneReady.
    pub const MAC_RX_STATUS6: u16 = 0x010;
    /// MAC Tx Status10 (Table 7-53): bit 0 TxLaneReady.
    pub const MAC_TX_STATUS10: u16 = 0x40A;
    /// MAC Near End Loopback Status (Table 7-56): bit 1 NELB Error, bit 0 NELB State.
    pub const MAC_NELB_STATUS: u16 = 0x800;
}

/// What the MAC drives (PHY inputs) in one lane.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MacPins {
    pub reset_n: bool,
    /// `PHY mode[3:0]`, `SerDesArch`, `DP_mode_Tx_Rx`.
    pub phy_mode: u8,
    pub serdes_arch: bool,
    pub dp_tx_rx: bool,
    pub power_down: u8,
    pub rate: u8,
    pub width: u8,
    pub rx_width: u8,
    pub pclk_rate: u8,
    pub tx_elec_idle: u8,
    pub tx_elec_idle2: bool,
    /// `TxDetectRx/Loopback`.
    pub tx_detect_rx: bool,
    pub rx_standby: bool,
    pub rx_termination: bool,
    pub rx_ei_detect_disable: bool,
    pub tx_common_mode_disable: bool,
    pub tx_data_valid: bool,
    /// Original PIPE, USB 10 GT/s: `TxStartBlock` (byte 0 of a block).
    pub tx_start_block: bool,
    pub tx_data: Bits,
    pub pclk_change_ack: bool,
    pub async_power_change_ack: bool,
    /// `DeepPMReq#`, `Restore#` (active low).
    pub deep_pm_req_n: bool,
    pub restore_n: bool,
    /// The MacCLK lane (Table 6-17).
    pub mac_clk_reset_n: bool,
    pub mac_clk_phy_mode: u8,
    pub mac_clk_rate: u8,
    pub mac_clk_req: bool,
    pub mac_clk_ssc_enable: bool,
    pub m2p: u8,
}

impl Default for MacPins {
    /// What a MAC drives while it holds the PHY in reset: electrical idle, no detect, the deep-power request permitted (default 0), no restore window.
    fn default() -> Self {
        MacPins {
            reset_n: false,
            phy_mode: 0,
            serdes_arch: true,
            dp_tx_rx: false,
            power_down: 2,
            rate: 0,
            width: 0,
            rx_width: 0,
            pclk_rate: 0,
            tx_elec_idle: 0xf,
            tx_elec_idle2: true,
            tx_detect_rx: false,
            rx_standby: true,
            rx_termination: true,
            rx_ei_detect_disable: false,
            tx_common_mode_disable: false,
            tx_data_valid: true,
            tx_start_block: false,
            tx_data: [0; 3],
            pclk_change_ack: false,
            async_power_change_ack: false,
            deep_pm_req_n: false,
            restore_n: true,
            mac_clk_reset_n: false,
            mac_clk_phy_mode: 0,
            mac_clk_rate: 0,
            mac_clk_req: false,
            mac_clk_ssc_enable: false,
            m2p: 0,
        }
    }
}

/// What the PHY drives (PHY outputs) in one lane.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PhyPins {
    pub phy_status: bool,
    pub rx_valid: bool,
    pub rx_valid2: bool,
    pub rx_elec_idle: bool,
    pub rx_elec_idle2: bool,
    pub rx_status: u8,
    pub rx_standby_status: bool,
    pub rx_data_valid: bool,
    /// Original PIPE, USB 10 GT/s: `RxStartBlock`.
    pub rx_start_block: bool,
    pub rx_data: Bits,
    pub pclk_change_ok: bool,
    /// `DeepPMAck#` (active low), `PowerPresent`, `RefClkRequired#`.
    pub deep_pm_ack_n: bool,
    pub power_present: bool,
    pub mac_clk_ack: bool,
    pub p2m: u8,
}

impl Default for PhyPins {
    fn default() -> Self {
        PhyPins {
            phy_status: false,
            rx_valid: false,
            rx_valid2: false,
            rx_elec_idle: true,
            rx_elec_idle2: true,
            rx_status: 0,
            rx_standby_status: true,
            rx_data_valid: true,
            rx_start_block: false,
            rx_data: [0; 3],
            pclk_change_ok: false,
            deep_pm_ack_n: true,
            power_present: false,
            mac_clk_ack: false,
            p2m: 0,
        }
    }
}

/// What the checker knows besides the pins: the state of the PCLK and of the line, and the sub-cycle timing of the pins (picoseconds after the PCLK edge at which the
/// signal last changed). The models fill it; a unit test sets it by hand.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Env {
    /// PCLK frequency right now in Hz; 0 while PCLK is stopped.
    pub pclk_hz: u64,
    /// The line towards the receiver is carrying electrical idle (receiver view), LFPS, or an OOB burst, per the analog side of the PHY.
    pub line_rx_idle: bool,
    pub line_rx_lfps: bool,
    /// The analog transmitter is sending an OOB / LFPS burst.
    pub line_tx_oob: bool,
    /// A terminated receiver is present at the far end of the line (what a receiver detect measures).
    pub far_end: bool,
    /// Offset after the PCLK edge at which a PHY output changed in this cycle (clock to data valid), and at which a MAC input changed (data arrival).
    pub out_change_ps: Ps,
    pub in_change_ps: Ps,
    /// Frequency of MacCLK in Hz (0 = stopped).
    pub mac_clk_hz: u64,
    /// RxCLK rising edges seen since RxValid last fell (SerDes), and whether RxCLK has stopped.
    pub rx_clk_edges_since_fall: u32,
    pub rx_clk_stopped: bool,
}

impl Default for Env {
    fn default() -> Self {
        Env {
            pclk_hz: 250_000_000,
            line_rx_idle: true,
            line_rx_lfps: false,
            line_tx_oob: false,
            far_end: true,
            out_change_ps: 0,
            in_change_ps: 0,
            mac_clk_hz: 0,
            rx_clk_edges_since_fall: 0,
            rx_clk_stopped: false,
        }
    }
}
