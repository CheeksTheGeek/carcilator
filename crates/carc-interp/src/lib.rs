// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Reference interpreter for CIR: executable semantics of `docs/cir-spec.md` section 5.
#![forbid(unsafe_code)]

mod agg;
pub mod bitvec;
mod display;
pub mod dpi;
mod interp;
pub mod pure;
mod sched;
mod sys;
mod value;

pub use bitvec::{Bit, BitVec};
pub use dpi::{DpiArg, DpiExports, DpiHost, DpiSig};
pub use interp::{ExitStatus, Interp, RtOptions};
pub use display::{FmtArg, render};
pub use value::{
    Loc, Object, Root, Step, Value, XInitial, bits_to_string, cmp_keys, coerce, coerce_bits, from_const,
    get_steps, map_find, set_steps,
};
