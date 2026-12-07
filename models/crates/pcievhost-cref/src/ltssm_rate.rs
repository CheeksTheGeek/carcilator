//! Wrappers of `ltssm_rate.h` and the `pci_express.h` rate helpers (see `c/shims.c`, "A3").
use std::os::raw::c_int;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TsEqPayload_t {
    pub preset: c_int,
    pub coeff_cm1: c_int,
    pub coeff_c0: c_int,
    pub coeff_cp1: c_int,
    pub fs: c_int,
    pub lf: c_int,
    pub eq_phase: c_int,
    pub precode: c_int,
}

unsafe extern "C" {
    pub fn cref_GenToTsRate(g: c_int) -> c_int;
    pub fn cref_TsRateToGen(rate: c_int) -> c_int;
    pub fn cref_IsGen6Plus(g: c_int) -> c_int;
    pub fn cref_TsRateSymbol(g: c_int, change_speed: c_int, change_auto: c_int) -> c_int;
    pub fn cref_NegotiateRate(local_rate: c_int, remote_rate: c_int) -> c_int;
    pub fn cref_TsEqPack(eq: *const TsEqPayload_t, sym: *mut u8);
    pub fn cref_TsEqUnpack(sym: *const u8, eq: *mut TsEqPayload_t);
    pub fn cref_TsEqSymbolValue(eq: *const TsEqPayload_t, sym_index: c_int) -> c_int;
}
