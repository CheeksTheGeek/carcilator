//! `extern "C"` declarations of the C functions of the `flit_dlp` module (for differential tests). The C is header-only
//! (`static inline`), reached through the exported `a2_*` wrappers in `c/shims.c`.
use std::os::raw::c_int;

/// C `FlitDlp_t`.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct FlitDlp_t {
    pub usage: c_int,
    pub prior_payload: c_int,
    pub dllp_is_optfc: c_int,
    pub replay_cmd: c_int,
    pub seq: u32,
    pub dllp: u32,
}

/// C `FlitOptFc_t`.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct FlitOptFc_t {
    pub vc: u32,
    pub nprh: u32,
    pub prh: u32,
    pub prd: u32,
}

/// C `FlitMarker_t`.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct FlitMarker_t {
    pub flit_status: u32,
    pub ptm: c_int,
}

unsafe extern "C" {
    pub fn a2_FlitDlpEncode(d: *const FlitDlp_t, dlp: *mut u8);
    pub fn a2_FlitDlpDecode(dlp: *const u8, d: *mut FlitDlp_t);
    pub fn a2_FlitDlpIdle(dlp: *mut u8);
    pub fn a2_FlitDlpNop(next_tx_seq: u32, dlp: *mut u8);
    pub fn a2_FlitDlpPayload(seq: u32, dlp: *mut u8);
    pub fn a2_FlitDlpAckNak(replay_cmd: c_int, last_seq: u32, dlp: *mut u8);
    pub fn a2_FlitOptFcEncode(f: *const FlitOptFc_t) -> u32;
    pub fn a2_FlitOptFcDecode(payload: u32, out: *mut FlitOptFc_t) -> c_int;
    pub fn a2_FlitMarkerEncode(m: *const FlitMarker_t) -> u32;
    pub fn a2_FlitMarkerDecode(payload: u32, out: *mut FlitMarker_t) -> c_int;
}
