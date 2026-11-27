// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Device features built on the `Feature` hooks of the core (`crate::feature`).
//!
//! This set: CS-to-CA latency ([`cal`]), gear-down ([`gear_down`]), maximum power saving mode ([`mpsm`]),
//! connectivity test ([`connectivity_test`]), hPPR/sPPR ([`ppr`]), DLL off and DLL on/off switching ([`dll`]), input
//! clock frequency change ([`freq_change`]), temperature-controlled refresh / LP ASR ([`temperature`]), read
//! preamble training ([`read_preamble_training`]), equalization mode registers ([`equalization`]) and TDQS
//! ([`tdqs`]). JESD79-4C §4.19 (key core timing) is figures only and is the core's tCCD/tRRD/tFAW/tWTR/tRTP/tWR
//! checks; there is nothing further to add for it.
//!
//! **Registration order.** Hooks of one stage run in registration order and every feature sees a frame another
//! one consumed. [`device_features`] returns the required order: [`gear_down::GearDown`] before
//! [`cal::Cal`] (gear-down decides which edges sample CS_n/CKE, CAL then delays the sampled CS_n by tCAL), both
//! before any frame consumer or checker that needs the final frame (CA parity, MPSM, connectivity test). Features
//! of the other feature set (CRC, CA parity, MPR, write leveling, VrefDQ, PDA, ODT) go after these, in the order
//! the lead's merged `mod.rs` states: CA parity checks PAR on the frame CAL has aligned with its command.

use crate::device::Device;
use crate::feature::Feature;
use crate::timing::{Time, Timings};

pub mod cal;
pub mod connectivity_test;
pub mod dll;
pub mod equalization;
pub mod freq_change;
pub mod gear_down;
pub mod mpsm;
pub mod ppr;
pub mod read_preamble_training;
pub mod tdqs;
pub mod temperature;

/// Every feature of this set with default options, in the required hook order.
pub fn device_features() -> Vec<Box<dyn Feature>> {
    vec![
        Box::new(gear_down::GearDown::default()),
        Box::new(cal::Cal::default()),
        Box::new(mpsm::Mpsm::default()),
        Box::new(connectivity_test::ConnectivityTest::default()),
        Box::new(ppr::Ppr::default()),
        Box::new(dll::Dll::default()),
        Box::new(freq_change::FreqChange::default()),
        Box::new(temperature::Temperature::default()),
        Box::new(read_preamble_training::ReadPreambleTraining::default()),
        Box::new(equalization::Equalization::default()),
        Box::new(tdqs::Tdqs::default()),
    ]
}

/// Add [`device_features`] to a device.
pub fn install(dev: &mut Device) {
    for f in device_features() {
        dev.add_feature(f);
    }
}

/// A resolved `timing.toml` minimum as a [`Time`], `None` when the row is absent in the grade's column or blank
/// (tGEAR_setup/tGEAR_hold at DDR4-2933, rows that exist only from DDR4-2666 up).
pub(crate) fn tmin(t: &Timings, name: &str) -> Option<Time> {
    t.param(name).and_then(|p| p.min.time())
}

/// Like [`tmin`] with a fallback in clocks.
pub(crate) fn tmin_or(t: &Timings, name: &str, nck: i64) -> Time {
    tmin(t, name).unwrap_or(Time {
        nck,
        ps: nck * t.tck_ps,
    })
}
