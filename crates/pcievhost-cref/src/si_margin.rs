//! `extern "C"` declarations of the C functions of the `si_margin` module (for differential tests).
use std::ffi::{c_double, c_int, c_long};

/// C `SiMarginResp_t`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct SiMarginResp_t {
    pub valid: c_int,
    pub cmd: c_int,
    pub timingStep: c_int,
    pub voltageStep: c_int,
    pub timeOffsetUi: c_double,
    pub voltOffsetV: c_double,
    pub errorCount: c_long,
    pub bitCount: c_long,
    pub ber: c_double,
    pub errorLimitExceeded: c_int,
    pub numTimingSteps: c_int,
    pub numVoltageSteps: c_int,
    pub maxTimingOffsetUi: c_double,
    pub maxVoltageOffsetV: c_double,
    pub stepTimingUi: c_double,
    pub stepVoltageV: c_double,
}

locked_externs! {
    pub fn SiMarginSetParams(berTarget: c_double, nsym: c_long, warmup: c_int);
    pub fn SiMarginMeasureAt(
        lane: c_int,
        node: c_int,
        timeOffUi: c_double,
        voltOffV: c_double,
        bits_out: *mut c_long,
        err_out: *mut c_long,
    ) -> c_double;
    pub fn SiMarginScanTime(
        lane: c_int,
        node: c_int,
        maxOffsetUi: c_double,
        steps: c_int,
        offsets: *mut c_double,
        ber_out: *mut c_double,
    ) -> c_double;
    pub fn SiMarginScanVoltage(
        lane: c_int,
        node: c_int,
        maxOffsetV: c_double,
        steps: c_int,
        offsets: *mut c_double,
        ber_out: *mut c_double,
    ) -> c_double;
    pub fn SiMarginCommand(lane: c_int, node: c_int, cmd: c_int, payload: c_int) -> SiMarginResp_t;
    pub fn SiMarginTimingStepToUi(step: c_int) -> c_double;
    pub fn SiMarginVoltageStepToV(step: c_int) -> c_double;
}
