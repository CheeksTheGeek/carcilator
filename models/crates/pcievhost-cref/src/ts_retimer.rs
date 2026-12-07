//! Wrappers of `ts_retimer.h` (see `c/shims.c`, "A3").
use std::os::raw::c_int;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TsRetimerLatch_t {
    pub rp_last: [u8; 16],
    pub rp_run: [u8; 16],
    pub rp_qual: [u8; 16],
    pub two_last: [u8; 16],
    pub two_run: [u8; 16],
    pub two_qual: [u8; 16],
}

unsafe extern "C" {
    pub fn cref_TsRetimerEncodeControl(base: c_int, rp: c_int, two: c_int, r2p5: c_int) -> c_int;
    pub fn cref_TsRetimerIsRate2p5(rate_sym: c_int) -> c_int;
    pub fn cref_TsRetimerPresentFromControl(control: c_int, r2p5: c_int) -> c_int;
    pub fn cref_TsTwoRetimersFromControl(control: c_int, r2p5: c_int) -> c_int;
    pub fn cref_TsRetimerLatchReset(l: *mut TsRetimerLatch_t);
    pub fn cref_TsRetimerLatchObserveTs2(l: *mut TsRetimerLatch_t, lane: c_int, control: c_int, r2p5: c_int);
    pub fn cref_TsRetimerLinkStatus2(l: *const TsRetimerLatch_t, caps2: u32, lanes: c_int) -> u16;
}
