//! `extern "C"` declarations of the C functions of the `fec` module (for differential tests).
//!
//! The C module builds its Galois-field tables lazily, without synchronisation (`if (!gf_ready) gf_init();`, `gf_init` rewrites the
//! shared generator polynomial in place). Rust test threads that make their first `FecEncode` / `FecDecode` call at the same time
//! race in `gf_init` and the C side then encodes with a corrupted generator (captured: `diff_encode_decode_random` failed 2 / 100
//! runs, always at case 0, with C parity bytes that differ from the Rust port). The wrappers below run the first call to completion
//! under a `Once` before any thread may use the C functions, so the oracle itself is deterministic.
use std::os::raw::c_int;
use std::sync::Once;

mod raw {
    use std::os::raw::c_int;
    unsafe extern "C" {
        pub fn FecEncode(flit: *mut u8, len: c_int);
        pub fn FecDecode(flit: *mut u8, len: c_int, corrected: *mut c_int) -> c_int;
    }
}

static INIT: Once = Once::new();

fn init() {
    INIT.call_once(|| {
        let mut buf = [0u8; 256];
        // SAFETY: a 256-byte block; the C encoder writes the parity inside the first `len` bytes.
        unsafe { raw::FecEncode(buf.as_mut_ptr(), 256) };
    });
}

/// # Safety
/// `flit` must point to at least `len` valid bytes (as for the C function).
#[allow(non_snake_case)]
pub unsafe fn FecEncode(flit: *mut u8, len: c_int) {
    init();
    unsafe { raw::FecEncode(flit, len) }
}

/// # Safety
/// `flit` must point to at least `len` valid bytes; `corrected` is NULL or a valid `c_int`.
#[allow(non_snake_case)]
pub unsafe fn FecDecode(flit: *mut u8, len: c_int, corrected: *mut c_int) -> c_int {
    init();
    unsafe { raw::FecDecode(flit, len, corrected) }
}
