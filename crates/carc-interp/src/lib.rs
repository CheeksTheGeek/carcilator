// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Reference interpreter for CIR: executable semantics of `docs/cir-spec.md` section 5.
#![forbid(unsafe_code)]

mod agg;
pub mod bitvec;
mod display;
pub mod dpi;
mod drive;
mod interp;
mod lrm;
pub mod model;
pub mod native;
pub mod pure;
mod sched;
mod scheduled;
mod sys;
pub mod t0const;
mod value;

pub use bitvec::{Bit, BitVec};
pub use dpi::{DpiArg, DpiExports, DpiHost, DpiSig};
pub use drive::TopPort;
pub use interp::{ExitStatus, Interp, RtOptions};
pub use value::{Value, XInitial, coerce, from_const};
