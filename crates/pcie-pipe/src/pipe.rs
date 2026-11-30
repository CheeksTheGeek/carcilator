// SPDX-License-Identifier: GPL-3.0-or-later
//! The PIPE signals of one lane, PCIe mode, original PIPE architecture (Rev 7.1 Tables 6-1..6-22).

/// PowerDown encodings, PCIe mode (Table 6-5 sheet 3).
pub mod pd {
    pub const P0: u8 = 0;
    pub const P0S: u8 = 1;
    pub const P1: u8 = 2;
    pub const P2: u8 = 3;
}

/// RxStatus codes (Table 6-8 sheet 2).
pub mod rxs {
    pub const OK: u8 = 0;
    pub const SKP_ADDED: u8 = 1;
    pub const SKP_REMOVED: u8 = 2;
    pub const DETECTED: u8 = 3;
    pub const DECODE_ERR: u8 = 4;
    pub const EB_OVERFLOW: u8 = 5;
    pub const EB_UNDERFLOW: u8 = 6;
    pub const DISP_ERR: u8 = 7;
}

/// What the MAC drives (PHY inputs) for one lane.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MacSigs {
    pub reset_n: bool,
    pub power_down: u8,
    pub rate: u8,
    pub width: u8,
    pub pclk_rate: u8,
    /// Up to 4 symbols (32-bit interface), byte 0 first.
    pub tx_data: u32,
    pub tx_data_k: u8,
    pub tx_data_valid: bool,
    pub tx_elec_idle: bool,
    pub tx_detect_rx: bool,
    pub tx_compliance: bool,
    pub rx_standby: bool,
    pub rx_termination: bool,
    /// 128b/130b (not used at 8b/10b rates).
    pub tx_start_block: bool,
    pub tx_sync_header: u8,
    pub m2p: u8,
    /// PCLK-as-PHY-input mode: the MAC's acknowledge of PclkChangeOk (Table 6-7).
    pub pclk_change_ack: bool,
    /// AsyncPowerChangeAck (Table 6-7): the MAC's acknowledge of a power change between two states without PCLK.
    pub async_power_change_ack: bool,
}

impl Default for MacSigs {
    /// The values a MAC drives during reset (section 8.2): P1, 2.5 GT/s, electrical idle.
    fn default() -> Self {
        MacSigs {
            reset_n: false,
            power_down: pd::P1,
            rate: 0,
            width: 0,
            pclk_rate: 0,
            tx_data: 0,
            tx_data_k: 0,
            tx_data_valid: true,
            tx_elec_idle: true,
            tx_detect_rx: false,
            tx_compliance: false,
            rx_standby: true,
            rx_termination: true,
            tx_start_block: false,
            tx_sync_header: 0,
            m2p: 0,
            pclk_change_ack: false,
            async_power_change_ack: false,
        }
    }
}

/// What the PHY drives (PHY outputs) for one lane.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PhySigs {
    pub phy_status: bool,
    pub rx_data: u32,
    pub rx_data_k: u8,
    pub rx_valid: bool,
    pub rx_data_valid: bool,
    pub rx_status: u8,
    pub rx_elec_idle: bool,
    pub rx_standby_status: bool,
    pub rx_start_block: bool,
    pub rx_sync_header: u8,
    pub p2m: u8,
    /// PCLK-as-PHY-input mode: the PHY is ready for the PCLK / rate change (Table 6-8).
    pub pclk_change_ok: bool,
}

/// Number of symbols on the data path for a Width encoding (original PIPE: 0 = 8 bit, 1 = 16, 2 = 32).
pub fn width_bytes(width: u8) -> Option<u32> {
    match width {
        0 => Some(1),
        1 => Some(2),
        2 => Some(4),
        _ => None,
    }
}

/// Symbol rate in Msym/s (0 = 2.5 GT/s, 1 = 5.0 GT/s 8b/10b; 2 = 8.0, 3 = 16.0, 4 = 32.0 GT/s 128b/130b, where the PIPE data path moves
/// 8 bits per symbol time of the 128 payload bits and the PHY makes up the 2 header bits with the periodic TxDataValid / RxDataValid gap).
pub fn sym_rate_msps(rate: u8) -> Option<u32> {
    match rate {
        0 => Some(250),
        1 => Some(500),
        2 => Some(1000),
        3 => Some(2000),
        4 => Some(4000),
        _ => None,
    }
}

/// `N` of Table 3-1: PCLKs per data-path word (TxDataValid/RxDataValid strobe once every N PCLKs); `None` when the combination of
/// PCLK, width and rate is not one of the table's rows (not an integer N >= 1).
pub fn strobe_n(pclk_mhz: u32, width: u8, rate: u8) -> Option<u32> {
    let w = width_bytes(width)?;
    let s = sym_rate_msps(rate)?;
    let num = pclk_mhz * w;
    if num >= s && num % s == 0 { Some(num / s) } else { None }
}

/// Is `rate`/`width` a defined encoding in original PIPE PCIe mode (Table 6-5 sheets 9 and 11: Rate 0..6, Width 0..2)?
pub fn rate_width_defined(rate: u8, width: u8) -> bool {
    rate <= 6 && width <= 2
}

/// Strobe helper: `n` as derived by [`strobe_n`] with a fallback of 1.
pub fn n_or_1(pclk_mhz: u32, width: u8, rate: u8) -> u32 {
    strobe_n(pclk_mhz, width, rate).unwrap_or(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_3_1_rows() {
        // 2.5 GT/s, 500 MHz, 8 bit: 1 in 2; 5.0 GT/s, 500 MHz, 8 bit: every PCLK; 250 MHz x16 at 5 GT/s: every PCLK
        assert_eq!(strobe_n(500, 0, 0), Some(2));
        assert_eq!(strobe_n(500, 0, 1), Some(1));
        assert_eq!(strobe_n(250, 1, 1), Some(1));
        assert_eq!(strobe_n(250, 0, 0), Some(1));
        assert_eq!(strobe_n(125, 0, 1), None);
    }
}
