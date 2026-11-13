// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! VPI (IEEE 1800-2023 chapter 38) for natively generated Carcilator models.
//!
//! `include/vpi_user.h` and `include/sv_vpi_user.h` are the standard's Annex K headers. The
//! `#[no_mangle] extern "C"` functions of [`api`] are the `vpi_*` symbols a user library or a
//! linked C++ file calls; the executable exports them (`-Wl,--export-dynamic`, emitted by the
//! generator) so a `dlopen`ed `libvpi.so` resolves them against the running simulator.
//!
//! Port of `include/verilated_vpi.cpp` (Verilator 5.053 devel). What the port keeps from
//! Verilator: the handle protocol (a magic word in front, double release is fatal), the callback
//! lists and their one-shot semantics (`VerilatedVpiImp`, `verilated_vpi.cpp:1179-1437`), name
//! resolution (`vpi_handle_by_name`, `:2873-3036`), value formats (`vl_vpi_get_value`,
//! `:3580-3700`) and the `V3EmitCMain.cpp:106-157` main loop the runtime drives through
//! [`carcilator_rt::native::vpi::Hooks`].
//!
//! Departures: variables are reached through the generator's typed accessors
//! ([`carcilator_rt::native::vpi::VarInfo`]) instead of raw `void*` storage, so
//! `vpi_get_value` copies a [`BitVec`](carcilator_rt::native::bitvec::BitVec) and
//! `vpi_put_value` writes one back and notifies the kernel. Four-state values read as two-state
//! (X/Z as 0), as Verilator's storage is two-state. Handles are heap objects that are never
//! returned to the allocator (a freed handle keeps a dead magic word), so a double release is
//! always detected and a dangling handle never reads recycled memory.
#![allow(clippy::missing_safety_doc)]

pub mod api;
pub mod array;
mod assertion;
mod core;
pub mod ffi;
mod meta;
mod names;
pub mod shim;
pub mod sim;
mod systf;
pub mod value;

/// Install the callback hooks (`VM_VPI`). Called by the generated `main` before the command
/// line is parsed, so `+verilator+vpi+<lib>` finds them.
pub fn init() {
    core::install();
}

/// `Verilated::fatalOnVpiError(flag)`: whether a `vpiError` aborts the run (default: yes).
pub fn set_fatal_on_error(flag: bool) {
    core::set_fatal_on_error(flag);
}

/// A value to `black_box` from generated code so the linker keeps every exported `vpi_*`
/// symbol (including the C shim's variadic functions).
pub fn force_link() -> usize {
    api::force_link()
}

/// Re-export for generated drivers: install the context DPI/VPI calls of this thread use.
pub use carcilator_dpi::set_thread_context;
