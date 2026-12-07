//! `extern "C"` declarations of the C functions of the `si_noise` module (for differential tests).
use std::ffi::c_double;

locked_externs! {
    pub fn SiNoiseRandU32(state: *mut u32) -> u32;
    pub fn SiNoiseUniform(state: *mut u32) -> c_double;
    pub fn SiNoiseGaussian(state: *mut u32) -> c_double;
}
