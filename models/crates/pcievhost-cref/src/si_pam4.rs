//! `extern "C"` declarations of the C functions of the `si_pam4` module (for differential tests).
use std::ffi::{c_double, c_int, c_long};

locked_externs! {
    pub fn SiPam4Map(sym: c_int) -> c_double;
    pub fn SiPam4Slice(v: c_double) -> c_int;
    pub fn SiPam4LevelIndex(sym: c_int) -> c_int;
    pub fn SiPam4SymAtLevel(idx: c_int) -> c_int;
    pub fn SiPam4Configure(node: c_int, lossNyquistDb: c_double, samplesPerUi: c_int, noiseRmsV: c_double);
    pub fn SiPam4ResetLane(lane: c_int, node: c_int);
    pub fn SiPam4SetDfe(lane: c_int, node: c_int, tap: c_double);
    pub fn SiPam4ProcessBlock(syms: *const c_int, recovered: *mut c_int, lane: c_int, node: c_int);
    pub fn SiPam4EyeReset(lane: c_int, node: c_int);
    pub fn SiPam4BerReset(lane: c_int, node: c_int);
    pub fn SiPam4Eyes(lane: c_int, node: c_int, eyes: *mut c_double, rlm: *mut c_double);
    pub fn SiPam4Levels(lane: c_int, node: c_int, lev: *mut c_double);
    pub fn SiPam4GetBer(
        lane: c_int,
        node: c_int,
        ser: *mut c_double,
        ber: *mut c_double,
        symbols: *mut c_long,
        symErr: *mut c_long,
        bitErr: *mut c_long,
    );
    pub fn SiPam4Precode(input: *const c_int, n: c_int, out: *mut c_int);
    pub fn SiPam4Decode(input: *const c_int, n: c_int, out: *mut c_int);
}
