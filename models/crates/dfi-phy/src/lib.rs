// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! DFI-to-pins PHY models: one DFI clock of controller signals in, one DFI clock of PHY signals out, DRAM pin waveform to the device models.
//! The PHY runs the memory power-up and mode register programming itself before it raises `dfi_init_complete` (DFI 6.0.1 s4.2, PHY independent
//! boot sequence), so the controller starts from an initialized memory in 1N mode.

pub mod ddr5;
pub mod handshakes;
pub mod lpddr4;
pub mod lpddr5;
pub mod lpddr6;
pub use handshakes::Handshakes;

use dfi::{CmdKind, Classifier, LinkCfg, MAXP, McCycle, MemType, PhyCycle};

/// Everything the MC drives in one DFI clock, with the write data payload (`dfi_wrdata_pN`: two beats of `u16` per data clock).
#[derive(Clone, Copy, Debug, Default)]
pub struct DfiIn {
    pub mc: McCycle,
    pub wrdata: [[u16; 2]; MAXP],
}

/// Everything the PHY drives in one DFI clock, with the read data payload (`dfi_rddata_wN`).
#[derive(Clone, Copy, Debug, Default)]
pub struct DfiOut {
    pub phy: PhyCycle,
    pub rddata: [[u16; 2]; MAXP],
}

/// What a Carcilator foreign module (`crates/dfi-phy-carc`) needs of a PHY, whatever the memory behind it is.
pub trait DfiPhyModel {
    fn mem(&self) -> MemType;
    /// The link the DFI checker is configured with at the PHY's own outputs (same-clock view, as `step` returns them).
    fn link(&self) -> LinkCfg;
    /// The classifier of the memory's command encoding for the generic checker.
    fn classifier(&self) -> Box<dyn Classifier>;
    fn step(&mut self, i: &DfiIn) -> DfiOut;
    /// Raise one PHY initiated update request (`dfi_phyupd_req`) at the next DFI clock.
    fn request_phyupd(&mut self);
    /// Device checker violations so far: (rule name, text).
    fn device_violations(&self) -> Vec<(String, String)>;
    /// A mode register of the device (to show that a mode register write sent over the DFI arrived).
    fn mode_register(&self, ma: u8) -> u8;
}

/// `classify` result type re-exported for the glue.
pub type Kind = CmdKind;
