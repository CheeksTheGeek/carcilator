//! `extern "C"` declarations of the C functions of the `si_gen7` module (for differential tests).
use std::ffi::{c_double, c_int};

/// C `SiGen7Result_t`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct SiGen7Result_t {
    pub nyquistLossDb: c_double,
    pub worstEyeV: c_double,
    pub rlm: c_double,
    pub ser: c_double,
    pub ber: c_double,
}

locked_externs! {
    pub fn SiGen7LossScale() -> c_double;
    pub fn SiGen7NyquistLossDb(gen6LossDb: c_double) -> c_double;
    pub fn SiGen7Eval(
        lane: c_int,
        node: c_int,
        gen6LossDb: c_double,
        dfeTap: c_double,
        samplesPerUi: c_int,
        noiseRmsV: c_double,
        out: *mut SiGen7Result_t,
    );
}
