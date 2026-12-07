//! `extern "C"` declarations of the C functions of the `si_eq` module (for differential tests).
use std::ffi::{c_double, c_int};

locked_externs! {
    pub fn SiEqInit(node: c_int);
    pub fn SiEqResetLane(lane: c_int, node: c_int);
    pub fn SiTxFfeSetCoeffs(lane: c_int, node: c_int, cm1: c_double, c0: c_double, cp1: c_double);
    pub fn SiCtleSetPeaking(lane: c_int, node: c_int, peak_db: c_double);
    pub fn SiDfeSetTaps(lane: c_int, node: c_int, ntaps: c_int, taps: *const c_double);
    pub fn SiTxFfeActive(lane: c_int, node: c_int) -> c_int;
    pub fn SiCtleActive(lane: c_int, node: c_int) -> c_int;
    pub fn SiDfeActive(lane: c_int, node: c_int) -> c_int;
    pub fn SiTxFfeApply(input: *const c_double, nsamples: c_int, out: *mut c_double, lane: c_int, node: c_int, spui: c_int);
    pub fn SiCtleApply(input: *const c_double, nsamples: c_int, out: *mut c_double, lane: c_int, node: c_int);
    pub fn SiDfeApply(input: *const c_double, nsamples: c_int, out: *mut c_double, lane: c_int, node: c_int, spui: c_int);
    pub fn SiTxFfeGetCoeffs(lane: c_int, node: c_int, cm1: *mut c_double, c0: *mut c_double, cp1: *mut c_double);
    pub fn SiCtleGain(lane: c_int, node: c_int, cycles_per_ui: c_double) -> c_double;
    pub fn SiEqOptimize(lane: c_int, node: c_int, best_cm1: *mut c_double, best_dfe: *mut c_double) -> c_double;
    pub fn SiEqConverge(live_lane: c_int, live_node: c_int) -> c_double;
}
