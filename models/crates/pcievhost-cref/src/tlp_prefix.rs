//! `extern "C"` declarations of the C functions of the `tlp_prefix` module (for differential tests). The C is header-only
//! (`static inline`), reached through the exported `a2_*` wrapper in `c/shims.c`.
use std::os::raw::c_int;
unsafe extern "C" {
    pub fn a2_TlpPrefixSkip(hdr: *mut u16, maxelems: c_int, npfx: *mut c_int) -> c_int;
}
