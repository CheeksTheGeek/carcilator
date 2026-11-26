// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! CIR, the Carcilator IR (`docs/cir-spec.md`).
//!
//! * [`types`]: names, locations, the interned type table and constants.
//! * [`design`]: design, definitions, instances, variables, processes.
//! * [`body`], [`ops`], [`place`]: SSA CFG bodies, operations and storage places.
//! * [`builder`]: construct bodies; [`print`]: stable text form; [`verify`]: well-formedness checks.
#![forbid(unsafe_code)]

#[doc(hidden)]
pub use serde;

pub mod body;
pub mod builder;
pub mod design;
pub mod foreign;
pub mod index;
pub mod infer;
pub mod lrmwalk;
pub mod ops;
pub mod place;
pub mod print;
pub mod types;
pub mod verify;

pub use body::*;
pub use builder::BodyBuilder;
pub use design::*;
pub use index::{Idx, IndexVec};
pub use lrmwalk::{LrmWalk, LrmWalkVar, design_dumps_lrm, lrm_walk};
pub use ops::*;
pub use place::*;
pub use print::print;
pub use types::*;
pub use verify::verify;
