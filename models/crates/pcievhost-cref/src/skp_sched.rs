//! Wrappers of `skp_sched.h` (see `c/shims.c`, "A3"). Enums cross as `int`.
use std::os::raw::c_int;

unsafe extern "C" {
    pub fn cref_SkpEncodingForRate(rate: c_int) -> c_int;
    pub fn cref_SkpOsAlternates(rate: c_int, flit: c_int) -> c_int;
    pub fn cref_SkpOsKind(rate: c_int, flit: c_int, index: c_int) -> c_int;
    pub fn cref_SkpSchedIntervalSymbols(rate: c_int, sris: c_int) -> c_int;
    pub fn cref_SkpSchedIntervalLegal(rate: c_int, sris: c_int, interval: c_int) -> c_int;
    pub fn cref_SkpFlitIntervalFlits(mode: c_int, width: c_int) -> c_int;
    pub fn cref_SkpClockModeFor(rate: c_int, sris: c_int) -> c_int;
}
