// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! `TestCheck.h` for the Rust ports of the VPI tests: the `TEST_CHECK_*` macros print the
//! same `%Error: <file>:<line>: GOT = .. EXP = ..` text and count into `errors`.
//!
//! A `Check` is shared (`Rc`) between the port's `main` and its callbacks, so it owns a
//! handle to the context the output goes through (the C++ writes with `std::cout`, which is
//! the same stream as `$display`).

use carcilator_rt::ContextRef;
use std::cell::Cell;
use std::fmt::Display;

/// The `errors` counter and the output stream.
pub struct Check {
    ctx: ContextRef,
    errors: Cell<i32>,
}

impl Check {
    /// A checker printing through `ctx`.
    pub fn new(ctx: &ContextRef) -> Check {
        Check {
            ctx: ctx.clone(),
            errors: Cell::new(0),
        }
    }

    /// `errors`.
    pub fn errors(&self) -> i32 {
        self.errors.get()
    }

    fn fail(&self, file: &str, line: u32, got: &dyn Display, exp: &dyn Display, rel: &str) {
        self.ctx.print(&format!(
            "%Error: {file}:{line}: GOT = {got}   {rel} = {exp}\n"
        ));
        self.errors.set(self.errors.get() + 1);
    }

    /// `TEST_CHECK_EQ(got, exp)`.
    pub fn eq<T: PartialEq + Display>(&self, file: &str, line: u32, got: T, exp: T) {
        if got != exp {
            self.fail(file, line, &got, &exp, "EXP");
        }
    }

    /// `TEST_CHECK_NE(got, exp)`.
    pub fn ne<T: PartialEq + Display>(&self, file: &str, line: u32, got: T, exp: T) {
        if got == exp {
            self.fail(file, line, &got, &exp, "EXP");
        }
    }

    /// `TEST_CHECK_NZ(got)`: a handle / value that must be present.
    pub fn nz(&self, file: &str, line: u32, present: bool) {
        if !present {
            self.ctx.print(&format!(
                "%Error: {file}:{line}: GOT = NULL  EXP = !NULL\n"
            ));
            self.errors.set(self.errors.get() + 1);
        }
    }

    /// `CHECK_RESULT(got, exp)` of `TestVpi.h`: prints on a mismatch and returns whether it
    /// matched (the C++ macro `return`s the line; it does not count into `errors`).
    pub fn result<T: PartialEq + Display>(&self, file: &str, line: u32, got: T, exp: T) -> bool {
        if got == exp {
            return true;
        }
        self.ctx
            .print(&format!("%Error: {file}:{line}: GOT = {got}   EXP = {exp}\n"));
        false
    }

    /// `CHECK_RESULT_NZ(got)` of `TestVpi.h`: prints on a missing value, returns whether present.
    pub fn nz_result(&self, file: &str, line: u32, present: bool) -> bool {
        if !present {
            self.ctx
                .print(&format!("%Error: {file}:{line}: GOT = NULL  EXP = !NULL\n"));
        }
        present
    }

    /// `TEST_CHECK(got, exp, test)` with an arbitrary condition.
    pub fn check<T: Display, U: Display>(&self, file: &str, line: u32, got: T, exp: U, ok: bool) {
        if !ok {
            self.fail(file, line, &got, &exp, "EXP");
        }
    }
}
