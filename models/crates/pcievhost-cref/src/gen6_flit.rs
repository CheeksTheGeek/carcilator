//! `extern "C"` declarations of the C functions of the `gen6_flit` module (for differential tests).
use std::os::raw::{c_int, c_void};

/// C `Gen6FlitTx_t`.
#[repr(C)]
#[derive(Clone)]
pub struct Gen6FlitTx_t {
    pub buf: [u8; 234],
    pub fill: c_int,
    pub variant: c_int,
}

/// The `emit` callback of `Gen6FlitTxPush`/`Gen6FlitTxFlush`.
pub type EmitFn = unsafe extern "C" fn(flit: *const u8, u: *mut c_void);

unsafe extern "C" {
    pub fn Gen6FlitContentCap(v: c_int) -> c_int;
    pub fn Gen6FlitBuild(ty: c_int, variant: c_int, content: *const u8, content_len: c_int, flit: *mut u8) -> c_int;
    pub fn Gen6FlitParse(
        flit: *mut u8,
        ty: *mut c_int,
        variant: *mut c_int,
        content: *mut u8,
        content_len: *mut c_int,
    ) -> c_int;
    pub fn Gen6FlitTxInit(tx: *mut Gen6FlitTx_t, variant: c_int);
    pub fn Gen6FlitTxPush(tx: *mut Gen6FlitTx_t, data: *const u8, len: c_int, emit: Option<EmitFn>, u: *mut c_void) -> c_int;
    pub fn Gen6FlitTxFlush(tx: *mut Gen6FlitTx_t, emit: Option<EmitFn>, u: *mut c_void) -> c_int;
    pub fn Gen6FlitRx(flit: *mut u8, out: *mut u8, appended: *mut c_int) -> c_int;
    pub fn Gen6FlitStripe(flit: *const u8, n_active: c_int, lanebuf: *mut [u8; 256], counts: *mut c_int);
    pub fn Gen6FlitDestripe(flit: *mut u8, n_active: c_int, lanebuf: *const [u8; 256]);
}
