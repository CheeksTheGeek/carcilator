// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Open arrays: [`OpenArray`] (what an `svOpenArrayHandle` points at) and the query and
//! element-access functions of `svdpi.h` (`verilated_dpi.cpp:185-775`,
//! `verilated_sym_props.h:72-300`, `verilated.cpp:4263-4273`).
//!
//! Element storage follows the model's C layout: an element of up to 8 / 16 / 32 / 64 bits
//! is one `u8` / `u16` / `u32` / `u64`; wider elements are `ceil(bits/32)` little-endian
//! `u32` words. Unpacked dimensions are row-major in index order from `low` to `high`
//! (`datapAdjustIndex`), whichever way the declared range runs.

use crate::{fatal, svBit, svBitVecVal, svLogic, svLogicVecVal, svOpenArrayHandle, warn_print};
use std::ffi::c_void;

/// `VerilatedVarType` subset valid for array elements.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ElemType {
    /// `VLVT_UINT8`.
    U8 = 1,
    /// `VLVT_UINT16`.
    U16 = 2,
    /// `VLVT_UINT32`.
    U32 = 3,
    /// `VLVT_UINT64`.
    U64 = 4,
    /// `VLVT_WDATA`.
    Wide = 5,
    /// `VLVT_REAL`: `real` elements, which no element accessor supports.
    Real = 8,
}

const MAGIC: u32 = 0xa5a5_d9d1;

/// Descriptor behind an `svOpenArrayHandle` (`VerilatedDpiOpenVar` + `VerilatedVarProps`).
///
/// The descriptor must outlive every C call it is passed to; the pointer from
/// [`OpenArray::handle`] is only valid while the descriptor is not moved.
#[derive(Debug)]
pub struct OpenArray {
    magic: u32,
    elem: ElemType,
    ent_bits: u32,
    std_layout: bool,
    /// `(left, right)` of each unpacked dimension, outermost first.
    dims: Vec<(i32, i32)>,
    data: *mut c_void,
}

impl OpenArray {
    /// Describe an array of `ent_bits`-wide elements at `data` with the given unpacked
    /// dimension ranges. The element type is derived from `ent_bits` like the model's
    /// storage: <=8 -> `u8`, <=16 -> `u16`, <=32 -> `u32`, <=64 -> `u64`, else wide words.
    pub fn new(data: *mut c_void, ent_bits: u32, dims: &[(i32, i32)]) -> Self {
        let elem = match ent_bits {
            0..=8 => ElemType::U8,
            9..=16 => ElemType::U16,
            17..=32 => ElemType::U32,
            33..=64 => ElemType::U64,
            _ => ElemType::Wide,
        };
        Self {
            magic: MAGIC,
            elem,
            ent_bits,
            std_layout: true,
            dims: dims.to_vec(),
            data,
        }
    }

    /// Describe an array of `real` elements (8 bytes each); every element accessor then reports an
    /// unsupported data type, as Verilator does.
    pub fn new_real(data: *mut c_void, dims: &[(i32, i32)]) -> Self {
        let mut a = Self::new(data, 64, dims);
        a.elem = ElemType::Real;
        a
    }

    /// The element type.
    pub fn elem(&self) -> ElemType {
        self.elem
    }

    /// Mark the array as not being in IEEE standard C layout (`svGetArrayPtr` -> null).
    pub fn non_std_layout(mut self) -> Self {
        self.std_layout = false;
        self
    }

    /// The `svOpenArrayHandle` for this descriptor.
    pub fn handle(&self) -> svOpenArrayHandle {
        self as *const Self as svOpenArrayHandle
    }

    fn ent_size(&self) -> usize {
        match self.elem {
            ElemType::U8 => 1,
            ElemType::U16 => 2,
            ElemType::U32 => 4,
            ElemType::U64 => 8,
            ElemType::Wide => self.ent_bits.div_ceil(32) as usize * 4,
            ElemType::Real => 8,
        }
    }
    fn udims(&self) -> i32 {
        self.dims.len() as i32
    }
    fn range(&self, dim: i32) -> Option<(i32, i32)> {
        (dim >= 1 && dim <= self.udims()).then(|| self.dims[dim as usize - 1])
    }
    /// `VerilatedVarProps::left` (dimension 0 is the flattened packed dimension).
    fn left(&self, dim: i32) -> i32 {
        if dim == 0 {
            self.ent_bits as i32 - 1
        } else {
            self.range(dim).map_or(0, |r| r.0)
        }
    }
    fn right(&self, dim: i32) -> i32 {
        if dim == 0 {
            0
        } else {
            self.range(dim).map_or(0, |r| r.1)
        }
    }
    fn low(&self, dim: i32) -> i32 {
        self.left(dim).min(self.right(dim))
    }
    fn high(&self, dim: i32) -> i32 {
        self.left(dim).max(self.right(dim))
    }
    fn increment(&self, dim: i32) -> i32 {
        if dim == 0 || self.range(dim).is_some() {
            if self.left(dim) >= self.right(dim) {
                1
            } else {
                -1
            }
        } else {
            0
        }
    }
    fn elements(&self, dim: i32) -> i32 {
        if dim == 0 {
            self.ent_bits as i32
        } else if self.range(dim).is_some() {
            self.high(dim) - self.low(dim) + 1
        } else {
            0
        }
    }
    fn total_size(&self) -> usize {
        self.ent_size()
            * (1..=self.udims())
                .map(|d| self.elements(d) as usize)
                .product::<usize>()
    }

    /// `datapAdjustIndex`: byte pointer of the slice at `indx` of dimension `dim`.
    fn adjust(&self, datap: *mut u8, dim: i32, indx: i32) -> Option<*mut u8> {
        if dim <= 0 || dim > self.udims() || indx < self.low(dim) || indx > self.high(dim) {
            return None;
        }
        let mut slice = self.ent_size();
        for d in dim + 1..=self.udims() {
            slice *= self.elements(d) as usize;
        }
        // SAFETY: caller of the C API guarantees the data covers every in-range index.
        Some(unsafe { datap.add((indx - self.low(dim)) as usize * slice) })
    }
}

/// `_vl_openhandle_varp`.
unsafe fn varp<'a>(h: svOpenArrayHandle) -> &'a OpenArray {
    if h.is_null() {
        fatal(
            file!(),
            line!() as i32,
            "%Error: DPI svOpenArrayHandle function called with nullptr handle",
        );
    }
    // SAFETY: the handle is a non-null pointer to something starting with a u32 magic word.
    let p = unsafe { &*(h as *const OpenArray) };
    if p.magic != MAGIC {
        fatal(
            file!(),
            line!() as i32,
            "%Error: DPI svOpenArrayHandle function called with non-Verilator handle",
        );
    }
    p
}

/// `_vl_sv_adjusted_datap`; `nargs` must equal the number of unpacked dimensions.
fn adjusted(v: &OpenArray, nargs: i32, idx: [i32; 3]) -> Option<*mut u8> {
    let mut datap = v.data as *mut u8;
    if nargs != v.udims() {
        warn_print(&format!(
            "%Warning: DPI svOpenArrayHandle function called on {} dimensional array using {nargs} dimensional function.\n",
            v.udims()
        ));
        return None;
    }
    for dim in 1..=nargs.min(3) {
        match v.adjust(datap, dim, idx[dim as usize - 1]) {
            Some(p) => datap = p,
            None => {
                // Verilator reports the first index for dimension 3 (verilated_dpi.cpp
                // `_vl_sv_adjusted_datap`); the golden output of t_dpi_open_oob_bad has it.
                warn_print(&format!(
                    "%Warning: DPI svOpenArrayHandle function index {dim} out of bounds; {} outside [{}:{}].\n",
                    idx[if dim == 3 { 0 } else { dim as usize - 1 }],
                    v.left(dim),
                    v.right(dim)
                ));
                return None;
            }
        }
    }
    Some(datap)
}

fn unsupported(v: &OpenArray) {
    warn_print(&format!(
        "%Warning: DPI svOpenArrayHandle function unsupported datatype ({}).\n",
        v.elem as i32
    ));
}

// ---- queries (verilated_dpi.cpp:201-224) ----

/// `svLeft`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn svLeft(h: svOpenArrayHandle, d: i32) -> i32 {
    unsafe { varp(h) }.left(d)
}
/// `svRight`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn svRight(h: svOpenArrayHandle, d: i32) -> i32 {
    unsafe { varp(h) }.right(d)
}
/// `svLow`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn svLow(h: svOpenArrayHandle, d: i32) -> i32 {
    unsafe { varp(h) }.low(d)
}
/// `svHigh`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn svHigh(h: svOpenArrayHandle, d: i32) -> i32 {
    unsafe { varp(h) }.high(d)
}
/// `svIncrement`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn svIncrement(h: svOpenArrayHandle, d: i32) -> i32 {
    unsafe { varp(h) }.increment(d)
}
/// `svSize`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn svSize(h: svOpenArrayHandle, d: i32) -> i32 {
    unsafe { varp(h) }.elements(d)
}
/// `svDimensions`: number of unpacked dimensions.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn svDimensions(h: svOpenArrayHandle) -> i32 {
    unsafe { varp(h) }.udims()
}
/// `svGetArrayPtr`: data pointer, or null when not in standard C layout.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn svGetArrayPtr(h: svOpenArrayHandle) -> *mut c_void {
    let v = unsafe { varp(h) };
    if v.std_layout {
        v.data
    } else {
        std::ptr::null_mut()
    }
}
/// `svSizeOfArray`: size in bytes, or 0 when not in standard C layout.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn svSizeOfArray(h: svOpenArrayHandle) -> i32 {
    let v = unsafe { varp(h) };
    if v.std_layout {
        v.total_size() as i32
    } else {
        0
    }
}

// ---- element access internals ----

fn arr_elem_ptr(h: svOpenArrayHandle, nargs: i32, idx: [i32; 3]) -> *mut c_void {
    let v = unsafe { varp(h) };
    if !v.std_layout {
        return std::ptr::null_mut();
    }
    adjusted(v, nargs, idx).map_or(std::ptr::null_mut(), |p| p as *mut c_void)
}

fn get_vec(d: *mut u32, stride: usize, h: svOpenArrayHandle, nargs: i32, idx: [i32; 3]) {
    // `stride` is 1 for bit vectors and 2 for logic (aval, bval interleaved; bval cleared).
    let v = unsafe { varp(h) };
    let Some(p) = adjusted(v, nargs, idx) else {
        return;
    };
    let put = |i: usize, w: u32| {
        // SAFETY: caller provides room for the element's words.
        unsafe {
            *d.add(i * stride) = w;
            if stride == 2 {
                *d.add(i * 2 + 1) = 0;
            }
        }
    };
    // SAFETY: `p` addresses an in-range element of the array's element type.
    unsafe {
        match v.elem {
            ElemType::U8 => put(0, u32::from(*p)),
            ElemType::U16 => put(0, u32::from((p as *const u16).read_unaligned())),
            ElemType::U32 => put(0, (p as *const u32).read_unaligned()),
            ElemType::U64 => {
                let q = (p as *const u64).read_unaligned();
                put(0, q as u32);
                put(1, (q >> 32) as u32);
            }
            ElemType::Wide => {
                for i in 0..v.ent_bits.div_ceil(32) as usize {
                    put(i, (p as *const u32).add(i).read_unaligned());
                }
            }
            ElemType::Real => unsupported(v),
        }
    }
}

fn put_vec(s: *const u32, stride: usize, h: svOpenArrayHandle, nargs: i32, idx: [i32; 3]) {
    let v = unsafe { varp(h) };
    let Some(p) = adjusted(v, nargs, idx) else {
        return;
    };
    // SAFETY: `s` has the element's words (aval plane first for logic); `p` is in range.
    let get = |i: usize| unsafe { *s.add(i * stride) };
    unsafe {
        match v.elem {
            ElemType::U8 => *p = get(0) as u8,
            ElemType::U16 => (p as *mut u16).write_unaligned(get(0) as u16),
            ElemType::U32 => (p as *mut u32).write_unaligned(get(0)),
            ElemType::U64 => {
                (p as *mut u64).write_unaligned((u64::from(get(1)) << 32) | u64::from(get(0)))
            }
            ElemType::Wide => {
                for i in 0..v.ent_bits.div_ceil(32) as usize {
                    (p as *mut u32).add(i).write_unaligned(get(i));
                }
            }
            ElemType::Real => unsupported(v),
        }
    }
}

fn get_bit(h: svOpenArrayHandle, nargs: i32, idx: [i32; 3]) -> svBit {
    let v = unsafe { varp(h) };
    let Some(p) = adjusted(v, nargs, idx) else {
        return 0;
    };
    if v.elem == ElemType::U8 {
        // SAFETY: in-range element.
        unsafe { *p & 1 }
    } else {
        unsupported(v);
        0
    }
}

fn put_bit(h: svOpenArrayHandle, value: svBit, nargs: i32, idx: [i32; 3]) {
    let value = value & 1;
    let v = unsafe { varp(h) };
    let Some(p) = adjusted(v, nargs, idx) else {
        return;
    };
    if v.elem == ElemType::U8 {
        // SAFETY: in-range element.
        unsafe { *p = value };
    } else {
        unsupported(v);
    }
}

// ---- exported element access: fixed-arity forms ----

macro_rules! exports {
    ($($(#[$m:meta])* fn $name:ident($($a:ident: $t:ty),*) $(-> $r:ty)? $body:block)*) => {
        $(
            $(#[$m])*
            #[unsafe(no_mangle)]
            pub unsafe extern "C" fn $name($($a: $t),*) $(-> $r)? $body
        )*
    };
}

exports! {
    /// `svGetArrElemPtr1`.
    fn svGetArrElemPtr1(h: svOpenArrayHandle, i1: i32) -> *mut c_void { arr_elem_ptr(h, 1, [i1, 0, 0]) }
    /// `svGetArrElemPtr2`.
    fn svGetArrElemPtr2(h: svOpenArrayHandle, i1: i32, i2: i32) -> *mut c_void { arr_elem_ptr(h, 2, [i1, i2, 0]) }
    /// `svGetArrElemPtr3`.
    fn svGetArrElemPtr3(h: svOpenArrayHandle, i1: i32, i2: i32, i3: i32) -> *mut c_void { arr_elem_ptr(h, 3, [i1, i2, i3]) }

    /// `svPutBitArrElem1VecVal`.
    fn svPutBitArrElem1VecVal(d: svOpenArrayHandle, s: *const svBitVecVal, i1: i32) { put_vec(s, 1, d, 1, [i1, 0, 0]) }
    /// `svPutBitArrElem2VecVal`.
    fn svPutBitArrElem2VecVal(d: svOpenArrayHandle, s: *const svBitVecVal, i1: i32, i2: i32) { put_vec(s, 1, d, 2, [i1, i2, 0]) }
    /// `svPutBitArrElem3VecVal`.
    fn svPutBitArrElem3VecVal(d: svOpenArrayHandle, s: *const svBitVecVal, i1: i32, i2: i32, i3: i32) { put_vec(s, 1, d, 3, [i1, i2, i3]) }
    /// `svPutLogicArrElem1VecVal`: only the `aval` plane is stored.
    fn svPutLogicArrElem1VecVal(d: svOpenArrayHandle, s: *const svLogicVecVal, i1: i32) { put_vec(s as *const u32, 2, d, 1, [i1, 0, 0]) }
    /// `svPutLogicArrElem2VecVal`.
    fn svPutLogicArrElem2VecVal(d: svOpenArrayHandle, s: *const svLogicVecVal, i1: i32, i2: i32) { put_vec(s as *const u32, 2, d, 2, [i1, i2, 0]) }
    /// `svPutLogicArrElem3VecVal`.
    fn svPutLogicArrElem3VecVal(d: svOpenArrayHandle, s: *const svLogicVecVal, i1: i32, i2: i32, i3: i32) { put_vec(s as *const u32, 2, d, 3, [i1, i2, i3]) }

    /// `svGetBitArrElem1VecVal`.
    fn svGetBitArrElem1VecVal(d: *mut svBitVecVal, s: svOpenArrayHandle, i1: i32) { get_vec(d, 1, s, 1, [i1, 0, 0]) }
    /// `svGetBitArrElem2VecVal`.
    fn svGetBitArrElem2VecVal(d: *mut svBitVecVal, s: svOpenArrayHandle, i1: i32, i2: i32) { get_vec(d, 1, s, 2, [i1, i2, 0]) }
    /// `svGetBitArrElem3VecVal`.
    fn svGetBitArrElem3VecVal(d: *mut svBitVecVal, s: svOpenArrayHandle, i1: i32, i2: i32, i3: i32) { get_vec(d, 1, s, 3, [i1, i2, i3]) }
    /// `svGetLogicArrElem1VecVal`: `bval` is zero.
    fn svGetLogicArrElem1VecVal(d: *mut svLogicVecVal, s: svOpenArrayHandle, i1: i32) { get_vec(d as *mut u32, 2, s, 1, [i1, 0, 0]) }
    /// `svGetLogicArrElem2VecVal`.
    fn svGetLogicArrElem2VecVal(d: *mut svLogicVecVal, s: svOpenArrayHandle, i1: i32, i2: i32) { get_vec(d as *mut u32, 2, s, 2, [i1, i2, 0]) }
    /// `svGetLogicArrElem3VecVal`.
    fn svGetLogicArrElem3VecVal(d: *mut svLogicVecVal, s: svOpenArrayHandle, i1: i32, i2: i32, i3: i32) { get_vec(d as *mut u32, 2, s, 3, [i1, i2, i3]) }

    /// `svGetBitArrElem1`.
    fn svGetBitArrElem1(s: svOpenArrayHandle, i1: i32) -> svBit { get_bit(s, 1, [i1, 0, 0]) }
    /// `svGetBitArrElem2`.
    fn svGetBitArrElem2(s: svOpenArrayHandle, i1: i32, i2: i32) -> svBit { get_bit(s, 2, [i1, i2, 0]) }
    /// `svGetBitArrElem3`.
    fn svGetBitArrElem3(s: svOpenArrayHandle, i1: i32, i2: i32, i3: i32) -> svBit { get_bit(s, 3, [i1, i2, i3]) }
    /// `svGetLogicArrElem1`.
    fn svGetLogicArrElem1(s: svOpenArrayHandle, i1: i32) -> svLogic { get_bit(s, 1, [i1, 0, 0]) }
    /// `svGetLogicArrElem2`.
    fn svGetLogicArrElem2(s: svOpenArrayHandle, i1: i32, i2: i32) -> svLogic { get_bit(s, 2, [i1, i2, 0]) }
    /// `svGetLogicArrElem3`.
    fn svGetLogicArrElem3(s: svOpenArrayHandle, i1: i32, i2: i32, i3: i32) -> svLogic { get_bit(s, 3, [i1, i2, i3]) }
    /// `svPutBitArrElem1`.
    fn svPutBitArrElem1(d: svOpenArrayHandle, value: svBit, i1: i32) { put_bit(d, value, 1, [i1, 0, 0]) }
    /// `svPutBitArrElem2`.
    fn svPutBitArrElem2(d: svOpenArrayHandle, value: svBit, i1: i32, i2: i32) { put_bit(d, value, 2, [i1, i2, 0]) }
    /// `svPutBitArrElem3`.
    fn svPutBitArrElem3(d: svOpenArrayHandle, value: svBit, i1: i32, i2: i32, i3: i32) { put_bit(d, value, 3, [i1, i2, i3]) }
    /// `svPutLogicArrElem1`.
    fn svPutLogicArrElem1(d: svOpenArrayHandle, value: svLogic, i1: i32) { put_bit(d, value, 1, [i1, 0, 0]) }
    /// `svPutLogicArrElem2`.
    fn svPutLogicArrElem2(d: svOpenArrayHandle, value: svLogic, i1: i32, i2: i32) { put_bit(d, value, 2, [i1, i2, 0]) }
    /// `svPutLogicArrElem3`.
    fn svPutLogicArrElem3(d: svOpenArrayHandle, value: svLogic, i1: i32, i2: i32, i3: i32) { put_bit(d, value, 3, [i1, i2, i3]) }
}

// ---- exported element access: the C-variadic forms (see crate docs) ----
//
// The number of indices actually read is the array's dimension count, as in Verilator
// (`va_arg` per dimension); the unread parameters carry whatever the caller left in the
// argument registers.

#[cfg(any(
    all(target_arch = "x86_64", unix),
    all(target_arch = "aarch64", target_os = "linux")
))]
mod variadic {
    use super::*;

    fn dims(h: svOpenArrayHandle, i1: i32, i2: i32, i3: i32) -> (i32, [i32; 3]) {
        let n = unsafe { varp(h) }.udims();
        // Verilator: other dimension counts call the helper with nargs -1, which warns.
        match n {
            1 => (1, [i1, 0, 0]),
            2 => (2, [i1, i2, 0]),
            3 => (3, [i1, i2, i3]),
            _ => (-1, [0; 3]),
        }
    }

    exports! {
        /// `svGetArrElemPtr` (variadic in C).
        fn svGetArrElemPtr(h: svOpenArrayHandle, i1: i32, i2: i32, i3: i32) -> *mut c_void {
            let (n, idx) = dims(h, i1, i2, i3);
            arr_elem_ptr(h, n, idx)
        }
        /// `svPutBitArrElemVecVal` (variadic in C).
        fn svPutBitArrElemVecVal(d: svOpenArrayHandle, s: *const svBitVecVal, i1: i32, i2: i32, i3: i32) {
            let (n, idx) = dims(d, i1, i2, i3);
            put_vec(s, 1, d, n, idx)
        }
        /// `svPutLogicArrElemVecVal` (variadic in C).
        fn svPutLogicArrElemVecVal(d: svOpenArrayHandle, s: *const svLogicVecVal, i1: i32, i2: i32, i3: i32) {
            let (n, idx) = dims(d, i1, i2, i3);
            put_vec(s as *const u32, 2, d, n, idx)
        }
        /// `svGetBitArrElemVecVal` (variadic in C).
        fn svGetBitArrElemVecVal(d: *mut svBitVecVal, s: svOpenArrayHandle, i1: i32, i2: i32, i3: i32) {
            let (n, idx) = dims(s, i1, i2, i3);
            get_vec(d, 1, s, n, idx)
        }
        /// `svGetLogicArrElemVecVal` (variadic in C).
        fn svGetLogicArrElemVecVal(d: *mut svLogicVecVal, s: svOpenArrayHandle, i1: i32, i2: i32, i3: i32) {
            let (n, idx) = dims(s, i1, i2, i3);
            get_vec(d as *mut u32, 2, s, n, idx)
        }
        /// `svGetBitArrElem` (variadic in C).
        fn svGetBitArrElem(s: svOpenArrayHandle, i1: i32, i2: i32, i3: i32) -> svBit {
            let (n, idx) = dims(s, i1, i2, i3);
            get_bit(s, n, idx)
        }
        /// `svGetLogicArrElem` (variadic in C).
        fn svGetLogicArrElem(s: svOpenArrayHandle, i1: i32, i2: i32, i3: i32) -> svLogic {
            let (n, idx) = dims(s, i1, i2, i3);
            get_bit(s, n, idx)
        }
        /// `svPutBitArrElem` (variadic in C).
        fn svPutBitArrElem(d: svOpenArrayHandle, value: svBit, i1: i32, i2: i32, i3: i32) {
            let (n, idx) = dims(d, i1, i2, i3);
            put_bit(d, value, n, idx)
        }
        /// `svPutLogicArrElem` (variadic in C).
        fn svPutLogicArrElem(d: svOpenArrayHandle, value: svLogic, i1: i32, i2: i32, i3: i32) {
            let (n, idx) = dims(d, i1, i2, i3);
            put_bit(d, value, n, idx)
        }
    }

    pub(super) fn force_link() -> usize {
        svGetArrElemPtr as *const () as usize
            + svPutBitArrElemVecVal as *const () as usize
            + svPutLogicArrElemVecVal as *const () as usize
            + svGetBitArrElemVecVal as *const () as usize
            + svGetLogicArrElemVecVal as *const () as usize
            + svGetBitArrElem as *const () as usize
            + svGetLogicArrElem as *const () as usize
            + svPutBitArrElem as *const () as usize
            + svPutLogicArrElem as *const () as usize
    }
}

pub(crate) fn force_link() -> usize {
    let mut n = svLeft as *const () as usize
        + svRight as *const () as usize
        + svLow as *const () as usize
        + svHigh as *const () as usize
        + svIncrement as *const () as usize
        + svSize as *const () as usize
        + svDimensions as *const () as usize
        + svGetArrayPtr as *const () as usize
        + svSizeOfArray as *const () as usize
        + svGetArrElemPtr1 as *const () as usize
        + svGetArrElemPtr2 as *const () as usize
        + svGetArrElemPtr3 as *const () as usize
        + svPutBitArrElem1VecVal as *const () as usize
        + svPutBitArrElem2VecVal as *const () as usize
        + svPutBitArrElem3VecVal as *const () as usize
        + svPutLogicArrElem1VecVal as *const () as usize
        + svPutLogicArrElem2VecVal as *const () as usize
        + svPutLogicArrElem3VecVal as *const () as usize
        + svGetBitArrElem1VecVal as *const () as usize
        + svGetBitArrElem2VecVal as *const () as usize
        + svGetBitArrElem3VecVal as *const () as usize
        + svGetLogicArrElem1VecVal as *const () as usize
        + svGetLogicArrElem2VecVal as *const () as usize
        + svGetLogicArrElem3VecVal as *const () as usize
        + svGetBitArrElem1 as *const () as usize
        + svGetBitArrElem2 as *const () as usize
        + svGetBitArrElem3 as *const () as usize
        + svGetLogicArrElem1 as *const () as usize
        + svGetLogicArrElem2 as *const () as usize
        + svGetLogicArrElem3 as *const () as usize
        + svPutBitArrElem1 as *const () as usize
        + svPutBitArrElem2 as *const () as usize
        + svPutBitArrElem3 as *const () as usize
        + svPutLogicArrElem1 as *const () as usize
        + svPutLogicArrElem2 as *const () as usize
        + svPutLogicArrElem3 as *const () as usize;
    #[cfg(any(
        all(target_arch = "x86_64", unix),
        all(target_arch = "aarch64", target_os = "linux")
    ))]
    {
        n += variadic::force_link();
    }
    n
}
