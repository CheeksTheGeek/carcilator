// SPDX-License-Identifier: GPL-3.0-or-later
//! `pcieModelClass`'s signal-integrity read-backs (`resetSiBer`, `resetSiEye`, `getSiEye`, `getSiPam4Eye`, `getSiBer`): the Rust
//! SI module returns values instead of filling out-pointers.

use crate::model::PcieModel;
use pcievhost::si::codec_si as si;

impl PcieModel {
    /// C++ `resetSiBer(lane)` -> `SiBerReset`.
    pub fn reset_si_ber(&mut self, lane: i32) {
        si::si_ber_reset(&mut self.e.si, lane as usize)
    }
    /// C++ `resetSiEye(lane)` -> `SiEyeReset`.
    pub fn reset_si_eye(&mut self, lane: i32) {
        si::si_eye_reset(&mut self.e.si, lane as usize)
    }
    /// C++ `getSiEye(lane, &h, &w)` -> `SiGetEye`: (height, width).
    pub fn get_si_eye(&mut self, lane: i32) -> (f64, f64) {
        si::si_get_eye(&self.e.si, lane as usize)
    }
    /// C++ `getSiPam4Eye(lane)` -> `SiGetPam4Eye`.
    pub fn get_si_pam4_eye(&mut self, lane: i32) -> f64 {
        si::si_get_pam4_eye(&self.e.si, lane as usize)
    }
    /// C++ `getSiBer(lane, &ber, &bits, &errs)` -> `SiGetBer`: (ber, bits, errs).
    pub fn get_si_ber(&mut self, lane: i32) -> (f64, i64, i64) {
        si::si_get_ber(&self.e.si, lane as usize)
    }
}
