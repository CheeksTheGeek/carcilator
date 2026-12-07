//! `extern "C"` declarations of the C functions of the `flit` module (for differential tests).
use std::os::raw::c_int;
unsafe extern "C" {
    pub fn FlitPack(tlp_dllp_payload: *const u8, payload_len: c_int, flit: *mut u8) -> c_int;
    pub fn FlitUnpack(
        flit: *mut u8,
        payload_out: *mut u8,
        payload_len: *mut c_int,
        fec_corrected: *mut c_int,
        crc_ok: *mut c_int,
    ) -> c_int;
}
