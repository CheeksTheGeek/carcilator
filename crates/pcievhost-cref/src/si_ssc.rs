//! `extern "C"` declarations of the C functions of the `si_ssc` module (for differential tests).
use super::si_stateye::SiCdrParams_t;
use std::ffi::c_double;

locked_externs! {
    pub fn SiSscFreqDeviation(depthPct: c_double, modFreqHz: c_double, t: c_double) -> c_double;
    pub fn SiSscPhaseAmplitudeUi(depthPct: c_double, modFreqHz: c_double, baudHz: c_double) -> c_double;
    pub fn SiSscUntrackedFraction(cdr: *const SiCdrParams_t, modFreqHz: c_double) -> c_double;
    pub fn SiSscResidualUi(cdr: *const SiCdrParams_t, depthPct: c_double, modFreqHz: c_double, baudHz: c_double) -> c_double;
    pub fn SiSrisStaticResidualUi(cdr: *const SiCdrParams_t) -> c_double;
}
