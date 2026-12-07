//! `extern "C"` declarations of the C functions of the `si_com` module (for differential tests).
use std::ffi::{c_double, c_int};

/// `SI_COM_MAX_CURSORS` = `SI_CH_DEFAULT_SPAN_UI + SI_COM_EXTRA_UI`.
pub const SI_COM_MAX_CURSORS: usize = 12;

/// C `SiComResult_t`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct SiComResult_t {
    pub applyEq: c_int,
    pub spui: c_int,
    pub ncursors: c_int,
    pub cursorIdx: c_int,
    pub p: [c_double; SI_COM_MAX_CURSORS],
    pub aSignal: c_double,
    pub sigmaIsi: c_double,
    pub sigmaNoise: c_double,
    pub sigmaXtalk: c_double,
    pub sigmaTotal: c_double,
    pub qTarget: c_double,
    pub comDb: c_double,
    pub eqCm1: c_double,
    pub eqDfe: c_double,
}

impl Default for SiComResult_t {
    fn default() -> Self {
        // SAFETY: a plain-old-data struct of ints and doubles; all-zero is valid.
        unsafe { std::mem::zeroed() }
    }
}

locked_externs! {
    pub fn SiComCompute(lane: c_int, node: c_int, applyEq: c_int) -> c_double;
    pub fn SiComComputeEx(lane: c_int, node: c_int, applyEq: c_int, out: *mut SiComResult_t) -> c_double;
}
