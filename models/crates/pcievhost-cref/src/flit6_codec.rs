//! `extern "C"` declarations of the C functions of the `flit6_codec` module (for differential tests).
use std::os::raw::c_int;
unsafe extern "C" {
    pub fn Flit6CrcCalc(msg: *const u8, crc: *mut u8);
    pub fn Flit6EccEncode(flit: *mut u8);
    pub fn Flit6EccDecode(flit: *mut u8, corrected: *mut c_int) -> c_int;
    pub fn Flit6EccAlphaPower(i: c_int) -> u8;
    pub fn Flit6EccLog(v: u8) -> c_int;
}
