// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Runtime support for natively generated models (`carc-codegen-native`): the four-state bit
//! vector, the pure-op evaluation shared by every generated function, and the event kernel.
//!
//! `bitvec` is a copy of `carc-interp`'s `BitVec` (this crate cannot depend on the interpreter);
//! `carc-codegen-native/tests/bitvec_diff.rs` keeps the two equal.

pub mod bitvec;
pub mod coro;
pub mod display;
pub mod dynv;
pub mod fileio;
pub mod kernel;
pub mod memio;
pub mod net;
pub mod ops;
pub mod qp;
pub mod quad;
pub mod scanio;
pub mod strength;
pub mod strops;
pub mod trace;
pub mod track;
pub mod vpi;

pub use bitvec::{Bit, BitVec};
