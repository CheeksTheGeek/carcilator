//! `extern "C"` declarations of the C functions of the `si_stateye` module (for differential tests).
use std::ffi::{c_double, c_int};

/// `SI_SE_MAX_PHASE` = `SI_DEFAULT_SAMPLES_PER_UI`.
pub const SI_SE_MAX_PHASE: usize = 32;

/// C `SiStatEyeResult_t`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct SiStatEyeResult_t {
    pub spui: c_int,
    pub nphase: c_int,
    pub applyEq: c_int,
    pub targetBer: c_double,
    pub ncursors: c_int,
    pub cursorUI: c_int,
    pub bestPhase: c_int,
    pub centrePhase: c_int,
    pub aSignal: c_double,
    pub sumIsiAbs: c_double,
    pub eyeHeightBer: c_double,
    pub eyeWidthBer: c_double,
    pub berAtCentre: c_double,
    pub bathtub: [c_double; SI_SE_MAX_PHASE],
    pub contourHi: [c_double; SI_SE_MAX_PHASE],
    pub phaseUi: [c_double; SI_SE_MAX_PHASE],
}

impl Default for SiStatEyeResult_t {
    fn default() -> Self {
        // SAFETY: a plain-old-data struct of ints and doubles; all-zero is valid.
        unsafe { std::mem::zeroed() }
    }
}

/// C `SiJitterResult_t`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct SiJitterResult_t {
    pub nsamples: c_int,
    pub targetBer: c_double,
    pub qTarget: c_double,
    pub rjSigmaUi: c_double,
    pub djPkPkUi: c_double,
    pub tjAtBerUi: c_double,
    pub sigmaLeftUi: c_double,
    pub sigmaRightUi: c_double,
}

/// C `SiCdrParams_t`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct SiCdrParams_t {
    pub fnHz: c_double,
    pub zeta: c_double,
}

locked_externs! {
    pub fn SiQfromBer(ber: c_double) -> c_double;
    pub fn SiStatEye(lane: c_int, node: c_int, targetBer: c_double, applyEq: c_int, out: *mut SiStatEyeResult_t) -> c_double;
    pub fn SiJitterGenerate(djPkUi: c_double, rjRmsUi: c_double, n: c_int, seed: u32, out: *mut c_double);
    pub fn SiJitterDecompose(samples: *const c_double, n: c_int, targetBer: c_double, out: *mut SiJitterResult_t) -> c_double;
    pub fn SiCdrJitterTransfer(p: *const SiCdrParams_t, fHz: c_double) -> c_double;
    pub fn SiCdrJitterError(p: *const SiCdrParams_t, fHz: c_double) -> c_double;
    pub fn SiCdr3dBHz(p: *const SiCdrParams_t) -> c_double;
    pub fn SiCdrResidualUi(p: *const SiCdrParams_t, fHz: c_double, appliedUi: c_double) -> c_double;
    pub fn SiCdrJtolUi(p: *const SiCdrParams_t, fHz: c_double, budgetUi: c_double) -> c_double;
    pub fn SiCdrJtolPass(p: *const SiCdrParams_t, fHz: c_double, appliedUi: c_double, budgetUi: c_double) -> c_int;
}
