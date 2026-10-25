// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Reference interpreter for CIR: executable semantics of `docs/cir-spec.md` section 5.
#![forbid(unsafe_code)]

pub mod bitvec;
mod display;
mod interp;
pub mod pure;
mod sched;
mod sys;
mod value;

pub use bitvec::{Bit, BitVec};
pub use interp::{ExitStatus, Interp, RtOptions};
pub use value::{Value, XInitial, coerce, from_const};
