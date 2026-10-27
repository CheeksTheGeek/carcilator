// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! SystemVerilog DPI-C support: the `svdpi.h` C ABI, so hand-written C/C++ DPI code (and
//! `$dpi_*`-style imports in generated models) can call back into a running model.
//!
//! Port of `include/verilated_dpi.cpp` (Verilator 5.053 devel), read in full
//! (`verilated_dpi.cpp:1-816`), `include/vltstd/svdpi.h` (vendored unchanged as
//! `include/svdpi.h` for C users), `verilated_sym_props.h:72-300` (open-array properties),
//! `verilated.cpp:4263-4273` (`datapAdjustIndex`) and `verilated.h:1302-1313` (DPI context).
//!
//! # Layout of the crate
//! * [`bits`]: bit-select and part-select (`svGetBitsel*`, `svPutPartsel*`, ...).
//! * [`open_array`]: [`OpenArray`] descriptors (the `svOpenArrayHandle` target) and the
//!   query / element-access functions.
//! * [`scope`]: scopes, DPI call context, user data, time queries.
//!
//! # State model
//! Verilator keeps the DPI scope in a thread-local and finds the context with
//! `Verilated::threadContextp()`. Here the thread-local holds a
//! [`ContextRef`](carcilator_rt::ContextRef) installed with [`set_thread_context`] and the
//! current scope entered with [`scope::with_dpi_context`] (what the generated import
//! wrapper does before calling a `context` import). All of it is per thread.
//!
//! # Deliberate departures from Verilator
//! * Open arrays are described by Rust's [`OpenArray`] (own struct with a magic word), not
//!   `VerilatedDpiOpenVar`; the C side only sees an opaque pointer, as `svdpi.h` requires.
//! * The C-variadic functions (`svGetArrElemPtr`, `svGetBitArrElemVecVal`, ... without a
//!   `1/2/3` suffix) cannot be defined in stable Rust. They are exported with a fixed
//!   signature taking three indices; on the System V calling conventions (x86-64, AArch64
//!   Linux) the integer arguments of a variadic call arrive exactly as they would for the
//!   fixed prototype, and only as many indices as the array has dimensions are read. This
//!   is gated to those targets.
//! * A `svGetTime` result leaves `type` untouched, like Verilator.
//! * The index-3 out-of-bounds warning prints index 3 (Verilator prints index 1,
//!   `verilated_dpi.cpp:263-266`, an evident typo).
//! * The packed-array helpers of `svdpi.h` that Verilator declares but never defines
//!   (`svPutBitVec32`, `svGetBitVec32`, `svGetSelectBit`, `svGet32Bits`, `svGet64Bits`,
//!   `svGetPartSelectBit/Logic`, `svPutPartSelectBit/Logic`, `svSizeOfBitPackedArr`, the
//!   `*Vec32` array element accessors) are not provided either.
//! * Warnings and fatal errors go through the thread's `Context` (so tests can capture
//!   them); without an installed context they go to stdout / abort respectively.
#![forbid(unsafe_op_in_unsafe_fn)]
#![allow(non_snake_case, non_camel_case_types)]
// The exported functions follow `svdpi.h`, whose pointer contracts are the C ones.
#![allow(clippy::missing_safety_doc)]

pub mod bits;
pub mod native;
pub mod open_array;
pub mod scope;

use carcilator_rt::{ContextRef, FileLine};
use std::cell::RefCell;
use std::ffi::c_void;

/// `svScalar`.
pub type svScalar = u8;
/// `svBit`.
pub type svBit = svScalar;
/// `svLogic`: `sv_0`..`sv_x`.
pub type svLogic = svScalar;
/// `svBitVecVal`: one 32-bit chunk of a packed `bit` vector.
pub type svBitVecVal = u32;
/// `svScope`.
pub type svScope = *mut c_void;
/// `svOpenArrayHandle`.
pub type svOpenArrayHandle = *mut c_void;

/// `svLogicVecVal` (= `s_vpi_vecval`): one 32-bit chunk of a packed `logic` vector.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct svLogicVecVal {
    /// A-plane.
    pub aval: u32,
    /// B-plane.
    pub bval: u32,
}

/// `svTimeVal` (= `s_vpi_time`).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct svTimeVal {
    /// `type` (`sv_sim_time` / `sv_scaled_real_time`).
    pub type_: i32,
    /// High 32 bits.
    pub high: u32,
    /// Low 32 bits.
    pub low: u32,
    /// Scaled real time.
    pub real: f64,
}

/// `sv_0`.
pub const SV_0: svLogic = 0;
/// `sv_1`.
pub const SV_1: svLogic = 1;
/// `sv_z`.
pub const SV_Z: svLogic = 2;
/// `sv_x`.
pub const SV_X: svLogic = 3;

/// `SV_PACKED_DATA_NELEMS`.
pub const fn sv_packed_data_nelems(width: usize) -> usize {
    width.div_ceil(32)
}

thread_local! {
    static CONTEXT: RefCell<Option<ContextRef>> = const { RefCell::new(None) };
}

/// `Verilated::threadContextp(ctx)`: the context DPI calls on this thread refer to.
pub fn set_thread_context(ctx: Option<ContextRef>) {
    CONTEXT.with(|c| *c.borrow_mut() = ctx);
}

/// The installed context, if any.
pub fn thread_context() -> Option<ContextRef> {
    CONTEXT.with(|c| c.borrow().clone())
}

/// Run `f` on the context of the running model: the kernel's while it evaluates (the shared
/// context is lent to it for the step), else the installed thread context.
pub(crate) fn with_ctx<R>(f: impl FnOnce(&mut carcilator_rt::Context) -> R) -> Option<R> {
    if let Some(a) = carcilator_rt::native::vpi::access() {
        // SAFETY: `Access::ctx` points into the running kernel for as long as it is set.
        return Some(f(unsafe { &mut *a.ctx }));
    }
    thread_context().map(|c| c.with(f))
}

/// `VL_SVDPI_WARN_` / `VL_PRINTF_MT`: print through the context.
pub(crate) fn warn_print(msg: &str) {
    if with_ctx(|c| c.print(msg.as_bytes())).is_none() {
        print!("{msg}");
    }
}

/// `VL_FATAL_MT(__FILE__, __LINE__, "", msg)`.
pub(crate) fn fatal(file: &str, line: i32, msg: &str) -> ! {
    if with_ctx(|c| c.fatal(FileLine::new(file, line), msg)).is_none() {
        eprintln!("{msg}");
    }
    // `Context::fatal` exits or panics; reaching here means a hook returned.
    std::process::abort()
}

/// `svDpiVersion`.
#[unsafe(no_mangle)]
pub extern "C" fn svDpiVersion() -> *const std::ffi::c_char {
    c"1800-2005".as_ptr()
}

/// `svIsDisabledState`: disables are not implemented.
#[unsafe(no_mangle)]
pub extern "C" fn svIsDisabledState() -> i32 {
    0
}

/// `svAckDisabledState`: disables are not implemented.
#[unsafe(no_mangle)]
pub extern "C" fn svAckDisabledState() {}

/// Reference every exported symbol so a linker pulling this rlib for C users keeps them
/// (tests link C objects that call these).
#[doc(hidden)]
pub fn force_link() -> usize {
    let mut n = 0usize;
    n += svDpiVersion as *const () as usize;
    n += svIsDisabledState as *const () as usize;
    n += bits::force_link();
    n += open_array::force_link();
    n += scope::force_link();
    n
}
