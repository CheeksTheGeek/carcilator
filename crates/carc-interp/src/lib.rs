// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Reference interpreter for CIR: executable semantics of `docs/cir-spec.md` section 5.
#![forbid(unsafe_code)]

mod agg;
pub mod bitvec;
mod display;
mod drive;
pub mod dpi;
mod interp;
pub mod model;
pub mod native;
pub mod pure;
mod sched;
mod scheduled;
mod sys;
mod value;

pub use bitvec::{Bit, BitVec};
pub use drive::TopPort;
pub use dpi::{DpiArg, DpiExports, DpiHost, DpiSig};
pub use interp::{ExitStatus, Interp, RtOptions};
pub use value::{Value, XInitial, coerce, from_const};
