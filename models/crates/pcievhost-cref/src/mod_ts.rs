//! Wrappers of `mod_ts.h` (see `c/shims.c`, "A3"). Enums cross as `int`.
use std::os::raw::{c_int, c_uint};

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ModTs_t {
    pub is_ts2: c_int,
    pub link_num: c_int,
    pub lane_num: c_int,
    pub n_fts: c_int,
    pub rate_id: c_int,
    pub train_ctl: c_int,
    pub usage: c_uint,
    pub info1: c_uint,
    pub vendor_id: c_uint,
    pub info2: c_uint,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ModTsApCtx_t {
    pub is_downstream: c_int,
    pub local_vendor_id: c_uint,
    pub local_details: c_uint,
    pub supports_alt_proto: c_int,
    pub usage_selected: c_uint,
    pub consecutive_ts1: c_int,
    pub last_rx_vendor_id: c_uint,
    pub last_rx_details: c_uint,
    pub last_rx_status: c_uint,
    pub have_last_rx: c_int,
    pub tx_status: c_uint,
    pub up_answered_supported: c_int,
    pub dp_saw_supported: c_int,
    pub confirm_tx: c_int,
    pub confirm_rx: c_int,
    pub outcome: c_int,
}

unsafe extern "C" {
    pub fn cref_ModTsInfo1FromAltProto(status: c_uint, details: c_uint) -> c_uint;
    pub fn cref_ModTsApStatus(info1: c_uint) -> c_uint;
    pub fn cref_ModTsApDetails(info1: c_uint) -> c_uint;
    pub fn cref_ModTsParity(sym: *const c_int) -> c_int;
    pub fn cref_ModTsEncode(ts: *const ModTs_t, sym: *mut c_int);
    pub fn cref_ModTsDecode(sym: *const c_int, ts: *mut ModTs_t) -> c_int;
    pub fn cref_ModTsConsecutive(prev: *const c_int, curr: *const c_int) -> c_int;
    pub fn cref_ModTsSymbols8To14Identical(a: *const c_int, b: *const c_int) -> c_int;
    pub fn cref_TsElbcEncode(base_control: c_int, elbc: c_uint) -> c_int;
    pub fn cref_TsElbcField(control: c_int) -> c_uint;
    pub fn cref_TsElbcModifiedTsSupported(control: c_int) -> c_int;
    pub fn cref_ModTsApInit(ctx: *mut ModTsApCtx_t, is_downstream: c_int, supports: c_int, vendor_id: c_uint, details: c_uint);
    pub fn cref_ModTsApRespondUsage(ctx: *const ModTsApCtx_t, rx_usage: c_uint) -> c_uint;
    pub fn cref_ModTsApObserveTs1(ctx: *mut ModTsApCtx_t, ts: *const ModTs_t);
    pub fn cref_ModTsApBuildTs1(ctx: *const ModTsApCtx_t, ts: *mut ModTs_t);
    pub fn cref_ModTsApMayConfirm(ctx: *const ModTsApCtx_t) -> c_int;
    pub fn cref_ModTsApBuildTs2(ctx: *mut ModTsApCtx_t, ts: *mut ModTs_t) -> c_int;
    pub fn cref_ModTsApObserveTs2(ctx: *mut ModTsApCtx_t, ts: *const ModTs_t);
    pub fn cref_ModTsApResolve(ctx: *mut ModTsApCtx_t) -> c_int;
}
