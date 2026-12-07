// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The PIPE signals of one lane, USB mode, 5.0 GT/s, 8-bit interface, PCLK = symbol clock (500 MHz class, PIPE Table 3-3), original PIPE architecture
//! (Rev 7.1 Tables 6-1..6-22; USB columns).

/// PowerDown encodings, USB mode (Table 6-5 sheet 4).
pub mod pd {
    pub const P0: u8 = 0;
    pub const P1: u8 = 1;
    pub const P2: u8 = 2;
    pub const P3: u8 = 3;
}

/// RxStatus codes (Table 6-8).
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

/// What the MAC drives (PHY inputs).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MacSigs {
    pub reset_n: bool,
    pub power_down: u8,
    pub tx_data: u8,
    pub tx_data_k: bool,
    pub tx_elec_idle: bool,
    /// `TxDetectRx/Loopback`.
    pub tx_detect_rx: bool,
    pub rx_termination: bool,
    pub rx_polarity: bool,
    pub rx_eidetect_disable: bool,
    /// `Rate`: 0 = 5.0 GT/s (8b/10b), 1 = 10.0 GT/s (128b/132b block mode, PIPE Table 6-5).
    pub rate: u8,
    /// 10 GT/s: `TxStartBlock` (this byte is byte 0 of a block), `TxSyncHeader[3:0]` (0011b data block, 1100b control block, read at TxStartBlock), `TxDataValid`.
    pub tx_start_block: bool,
    pub tx_sync_header: u8,
    pub tx_data_valid: bool,
    /// `TxOnesZeros` (PHY Tx Control1 register 401h bit 0, a level; 8b/10b modes only): the transmitter sends alternating runs of ones and zeros (compliance patterns CP7 / CP8)
    /// whatever TxData says.
    pub tx_ones_zeros: bool,
    /// `SerDesArch` (PIPE 7.1 Table 6-5): the MAC encodes; `TxData[9:0]` carries one 10-bit code group per PCLK (5 GT/s, Table 3-3 SerDes widths) and TxDataK, the 8b/10b encoder and the
    /// polarity inversion are the MAC's. Changed only during reset.
    pub serdes_arch: bool,
    pub tx_data10: u16,
}

impl Default for MacSigs {
    /// What a MAC drives during reset (section 8.2): P2, electrical idle, no detect.
    fn default() -> Self {
        MacSigs { reset_n: false, power_down: pd::P2, tx_data: 0, tx_data_k: false, tx_elec_idle: true, tx_detect_rx: false, rx_termination: false, rx_polarity: false, rx_eidetect_disable: false, rate: 0, tx_start_block: false, tx_sync_header: 0, tx_data_valid: true, tx_ones_zeros: false, serdes_arch: false, tx_data10: 0 }
    }
}

/// What the PHY drives (PHY outputs).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PhySigs {
    pub phy_status: bool,
    pub rx_valid: bool,
    pub rx_data: u8,
    pub rx_data_k: bool,
    pub rx_elec_idle: bool,
    pub rx_status: u8,
    /// 10 GT/s: `RxStartBlock`, `RxSyncHeader[3:0]`, `RxDataValid`.
    pub rx_start_block: bool,
    pub rx_sync_header: u8,
    pub rx_data_valid: bool,
    /// Not a PIPE pin: the model's own knowledge for the checker (rule `U3-PIPE-12`): the symbol delivered with `RxValid` is the complement of the symbol the far end sent (the pair is
    /// swapped and `RxPolarity` has not undone it, or `RxPolarity` is asserted on a lane that is not swapped).
    pub rx_inverted: bool,
    /// Not a PIPE pin: this block's header was corrupted on the line (`Phy::bh_inject`); `RxSyncHeader` carries the raw bits, the block itself is a data block (rule `U3-PIPE-11` does not
    /// judge the header bits of such a block, the PHY passes them on, PIPE 8.15).
    pub rx_hdr_injected: bool,
    /// SerDes architecture: `RxData[9:0]`, one received code group per cycle, RxValid = the recovered clock is stable (Table 6-8), RxStatus only 011b at a receiver detect.
    pub rx_data10: u16,
}
