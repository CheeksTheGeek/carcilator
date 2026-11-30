// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! DFI-to-pins PHY models: one DFI clock of controller signals in, one DFI clock of PHY signals out, DRAM pin waveform to the device models.
//! The PHY runs the memory power-up and mode register programming itself before it raises `dfi_init_complete` (DFI 6.0.1 s4.2, PHY independent
//! boot sequence), so the controller starts from an initialized memory in 1N mode.

pub mod ddr5;

use dfi::{MAXP, McCycle, PhyCycle};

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
