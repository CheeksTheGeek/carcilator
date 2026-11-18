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
pub mod trigv;
pub mod xres;
pub mod vpi;

pub use bitvec::{Bit, BitVec};

/// A vector of `n` copies of `x` for the initial value of a large array field (a four-state memory starts as X: every
/// element is the same non-zero planes pattern). The vector is allocated zeroed (the allocator hands out untouched pages
/// for a large request, no instructions) and filled with a slice fill, which vectorises; `vec![x; n]` of a non-zero
/// integer is `Vec::extend_with`, one element at a time (XuanTie-C906: 33.5 M elements, 0.8 G instructions at start-up).
/// `CARC_NO_FILLED_VEC=1` (generation time) emits `vec![x; n]` again.
pub fn filled_vec<T: Copy + Default + PartialEq>(x: T, n: usize) -> Vec<T> {
    let mut v = vec![T::default(); n];
    if x != T::default() {
        v.fill(x);
    }
    v
}
