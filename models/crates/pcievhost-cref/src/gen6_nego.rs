//! `gen6_nego.c` (real C, linked directly).
use std::os::raw::c_int;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Gen6LinkConfig_t {
    pub width: c_int,
    pub tsRate: c_int,
}

unsafe extern "C" {
    pub fn Gen6NegotiateRate(local: c_int, remote: c_int) -> c_int;
    pub fn Gen6IsFlitMode(ts_rate: c_int) -> c_int;
    pub fn Gen6LaneReverseMap(logical: c_int, width: c_int) -> c_int;
    pub fn Gen6LaneDeskew(inp: *const u8, out: *mut u8, width: c_int, reversed: c_int);
    pub fn Gen6BestWidth(lane_ok_mask: u32, desired: c_int) -> c_int;
    pub fn Gen6RateDownshift(ts_rate: c_int) -> c_int;
    pub fn Gen6Degrade(desired: Gen6LinkConfig_t, lane_ok_mask: u32, rate_sustainable: c_int) -> Gen6LinkConfig_t;
    pub fn Gen6AltProtoNegotiate(local: u8, remote: u8) -> u8;
    pub fn Gen6CxlEnabled(negotiated: u8) -> c_int;
}
