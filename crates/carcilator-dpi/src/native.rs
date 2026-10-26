// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Marshalling between the native generator's values ([`BitVec`]) and the `svdpi.h` C layouts.
//!
//! The conversions are those of `carc-interp/src/dpi.rs` (`to_dpi_c` and `from_dpi`), which the
//! interpreter's DPI oracle uses: a value that holds X or Z is passed to a two-state C class as 0
//! in those bits, a four-state class carries `(aval, bval)` with `aval = val ^ unk`. They are
//! copied here (not shared) because `carc-interp` cannot be linked into a native binary.
//! Verilator reads: `V3Task.cpp` `dpiToSv`/`svToDpi` style conversions are done by the C++
//! compiler in Verilator (words of the model are `CData/SData/IData/QData/WData` and pass as the
//! DPI C type directly); the four-state vector layout is `svdpi.h:svLogicVecVal`.

use crate::svLogicVecVal;
use carcilator_rt::native::bitvec::{Bit, BitVec};

/// A SystemVerilog `chandle` as seen by a Rust DPI function: an opaque pointer-sized handle.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Chandle(pub u64);

impl Chandle {
    /// The null handle.
    pub const NULL: Chandle = Chandle(0);
    /// True for the null handle.
    pub fn is_null(self) -> bool {
        self.0 == 0
    }
}

/// An integral DPI value as `i64`: sign-extended, or zero-extended when `unsigned`. X/Z bits read
/// as 0.
pub fn to_int(b: &BitVec, unsigned: bool) -> i64 {
    if unsigned {
        b.to_u64().unwrap_or(0) as i64
    } else {
        b.to_i64(true).unwrap_or(0)
    }
}

/// `svBit` of a one-bit value.
pub fn to_bit(b: &BitVec) -> u8 {
    u8::from(b.val_plane()[0] & 1 == 1 && b.unk_plane()[0] & 1 == 0)
}

/// `svLogic` of a one-bit value (0, 1, 2 = z, 3 = x).
pub fn to_logic(b: &BitVec) -> u8 {
    let (v, u) = (b.val_plane()[0], b.unk_plane()[0]);
    (((v ^ u) & 1) as u8) | (((u & 1) as u8) << 1)
}

fn words32(n: usize, plane: impl Fn(usize) -> u64) -> Vec<u32> {
    (0..n)
        .map(|i| (plane(i / 2) >> (32 * (i % 2))) as u32)
        .collect()
}

/// `svBitVecVal[(w + 31) / 32]`: X/Z bits read as 0.
pub fn to_words(b: &BitVec) -> Vec<u32> {
    let (v, u) = (b.val_plane(), b.unk_plane());
    words32(b.width().div_ceil(32) as usize, |i| v[i] & !u[i])
}

/// `svLogicVecVal[(w + 31) / 32]`.
pub fn to_lwords(b: &BitVec) -> Vec<svLogicVecVal> {
    let (v, u) = (b.val_plane(), b.unk_plane());
    let n = b.width().div_ceil(32) as usize;
    let a = words32(n, |i| v[i] ^ u[i]);
    let bv = words32(n, |i| u[i]);
    a.into_iter()
        .zip(bv)
        .map(|(aval, bval)| svLogicVecVal { aval, bval })
        .collect()
}

/// A `w`-bit value from a C integer, sign-extended (`unsigned`: the caller passes the
/// zero-extended `i64`).
pub fn from_int(w: u32, v: i64) -> BitVec {
    BitVec::from_i64(w, v)
}

/// A `w`-bit value from an `svBit`.
pub fn from_bit(w: u32, x: u8) -> BitVec {
    BitVec::from_u64(w, u64::from(x & 1))
}

/// A `w`-bit value from an `svLogic`.
pub fn from_logic(w: u32, x: u8) -> BitVec {
    let (a, b) = (u64::from(x & 1), u64::from((x >> 1) & 1));
    BitVec::from_planes(w, &[a ^ b], &[b])
}

fn limb(f: &dyn Fn(usize) -> u32, i: usize) -> u64 {
    u64::from(f(2 * i)) | (u64::from(f(2 * i + 1)) << 32)
}

fn from_pairs(w: u32, a: &dyn Fn(usize) -> u32, b: &dyn Fn(usize) -> u32) -> BitVec {
    let n = w.div_ceil(64) as usize;
    let (mut v, mut u) = (Vec::new(), Vec::new());
    for i in 0..n {
        let (aa, bb) = (limb(a, i), limb(b, i));
        v.push(aa ^ bb);
        u.push(bb);
    }
    BitVec::from_planes(w, &v, &u)
}

/// A `w`-bit two-state value from `svBitVecVal` words.
pub fn from_words(w: u32, words: &[u32]) -> BitVec {
    from_pairs(w, &|i| words.get(i).copied().unwrap_or(0), &|_| 0)
}

/// A `w`-bit value from `svLogicVecVal` words.
pub fn from_lwords(w: u32, words: &[svLogicVecVal]) -> BitVec {
    from_pairs(
        w,
        &|i| words.get(i).map_or(0, |p| p.aval),
        &|i| words.get(i).map_or(0, |p| p.bval),
    )
}

/// The bytes of a SystemVerilog string up to its first NUL, as a C string.
pub fn to_cstring(s: &[u8]) -> std::ffi::CString {
    let end = s.iter().position(|&c| c == 0).unwrap_or(s.len());
    std::ffi::CString::new(&s[..end]).unwrap_or_default()
}

/// The bytes of a C string (empty for null).
///
/// # Safety
/// `p` is null or a valid NUL-terminated string.
pub unsafe fn from_cstr(p: *const std::ffi::c_char) -> Vec<u8> {
    if p.is_null() {
        Vec::new()
    } else {
        // SAFETY: by the contract above.
        unsafe { std::ffi::CStr::from_ptr(p) }.to_bytes().to_vec()
    }
}

/// An `svLogic` (0, 1, 2 = Z, 3 = X) as the runtime's four-state [`Bit`].
pub fn u8_to_logic(x: u8) -> Bit {
    match x & 3 {
        0 => Bit::Zero,
        1 => Bit::One,
        2 => Bit::Z,
        _ => Bit::X,
    }
}

/// A runtime [`Bit`] as an `svLogic` (0, 1, 2 = Z, 3 = X).
pub fn logic_to_u8(b: Bit) -> u8 {
    match b {
        Bit::Zero => 0,
        Bit::One => 1,
        Bit::Z => 2,
        Bit::X => 3,
    }
}

#[cfg(target_os = "linux")]
unsafe extern "C" {
    static stdout: *mut core::ffi::c_void;
    fn setvbuf(
        f: *mut core::ffi::c_void,
        buf: *mut core::ffi::c_char,
        mode: core::ffi::c_int,
        size: usize,
    ) -> core::ffi::c_int;
}

/// Make C's `stdout` line buffered. The simulator prints through Rust's line-buffered stdout;
/// a DPI library's `printf` goes through libc's, which is fully buffered when stdout is a file or
/// pipe, so without this the two streams reach the output in a different order than the calls
/// (Verilator prints both through libc, so its order is the call order).
pub fn line_buffer_stdout() {
    #[cfg(target_os = "linux")]
    // SAFETY: `stdout` is libc's standard stream and `setvbuf` with a null buffer only changes
    // its mode; it is called before the first output of the process.
    unsafe {
        const IOLBF: core::ffi::c_int = 1;
        setvbuf(stdout, core::ptr::null_mut(), IOLBF, 0);
    }
}
