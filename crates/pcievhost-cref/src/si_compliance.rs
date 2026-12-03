//! `extern "C"` declarations of the C functions of the `si_compliance` module (for differential tests).
use std::ffi::{c_double, c_int};

/// C `SiComplianceLimits_t`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct SiComplianceLimits_t {
    pub minEyeHeightV: c_double,
    pub minComDb: c_double,
    pub minVoltMarginV: c_double,
    pub minTimeMarginUi: c_double,
}

/// C `SiComplianceResult_t`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct SiComplianceResult_t {
    pub eyeHeightV: c_double,
    pub comDb: c_double,
    pub voltMarginV: c_double,
    pub timeMarginUi: c_double,
    pub eyePass: c_int,
    pub comPass: c_int,
    pub voltPass: c_int,
    pub timePass: c_int,
    pub pass: c_int,
}

locked_externs! {
    pub fn SiComplianceDefaultLimits(out: *mut SiComplianceLimits_t);
    pub fn SiComplianceCheck(
        lane: c_int,
        node: c_int,
        applyEq: c_int,
        limits: *const SiComplianceLimits_t,
        out: *mut SiComplianceResult_t,
    ) -> c_int;
}
