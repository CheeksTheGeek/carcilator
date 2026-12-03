//! `extern "C"` declarations of the C functions of the `si_codec_si` module (for differential tests).
use std::ffi::{c_double, c_int, c_long};

/// C `SiParams_t`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct SiParams_t {
    pub samplesPerUi: c_int,
    pub levels: c_int,
    pub rngSeed: u32,
    pub chLossNyquistDb: c_double,
    pub noiseRmsV: c_double,
    pub rjRmsUi: c_double,
    pub djPkUi: c_double,
}

locked_externs! {
    pub fn SiInit(node: c_int);
    pub fn SiConfigure(node: c_int, params: *const SiParams_t);
    pub fn SiResetLaneSignal(lane: c_int, node: c_int, dir: c_int);
    pub fn SiResetLaneState(lane: c_int, node: c_int, dir: c_int);
    pub fn SiProcessSymbolTx(symbol: u32, lane: c_int, node: c_int) -> u32;
    pub fn SiProcessSymbolRx(symbol: u32, lane: c_int, node: c_int) -> u32;
    pub fn SiLaneSeedValue(lane: c_int, node: c_int) -> u32;
    pub fn SiGetRngState(lane: c_int, node: c_int, dir: c_int) -> u32;
    pub fn SiGetParams(node: c_int, out: *mut SiParams_t);
    pub fn SiGetEye(lane: c_int, node: c_int, eye_height: *mut c_double, eye_width: *mut c_double);
    pub fn SiGetPam4Eye(lane: c_int, node: c_int) -> c_double;
    pub fn SiEyeReset(lane: c_int, node: c_int);
    pub fn SiGetBer(lane: c_int, node: c_int, ber: *mut c_double, bits: *mut c_long, errors: *mut c_long);
    pub fn SiBerReset(lane: c_int, node: c_int);
    pub fn SiSetMarginOffsets(lane: c_int, node: c_int, time_off_ui: c_double, volt_off_v: c_double);
    pub fn SiGetMarginOffsets(lane: c_int, node: c_int, time_off_ui: *mut c_double, volt_off_v: *mut c_double);
}
