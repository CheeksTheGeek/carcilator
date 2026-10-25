// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Diagnostics raised by [`crate::Number`] (stand-in for Verilator's `v3error` / `v3warn`).
//!
//! Verilator's `V3Number` reports problems through `V3Error` and keeps going; callers later
//! check whether any error was raised.  This module keeps the same shape: a thread-local log
//! that the number code appends to, and that callers (or the golden test) can inspect.

use std::cell::RefCell;

/// Kind of diagnostic (the subset of `V3ErrorCode` that `V3Number.cpp` raises).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Code {
    /// `v3error(...)`: a hard error (`EC_ERROR`).
    Error,
    /// `v3warn(WIDTHDIGITS, ...)`.
    WidthDigits,
    /// `v3warn(WIDTHTRUNC, ...)`.
    WidthTrunc,
    /// `v3warn(WIDTHCONCAT, ...)`.
    WidthConcat,
}

/// One recorded diagnostic.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diag {
    /// Which diagnostic.
    pub code: Code,
    /// Message text, as Verilator words it.
    pub message: String,
}

thread_local! {
    static LOG: RefCell<Vec<Diag>> = const { RefCell::new(Vec::new()) };
}

/// Forget every recorded diagnostic on this thread.
pub fn clear() {
    LOG.with(|l| l.borrow_mut().clear());
}

/// Number of hard errors (`Code::Error`) recorded since the last [`clear`].
pub fn error_count() -> usize {
    LOG.with(|l| l.borrow().iter().filter(|d| d.code == Code::Error).count())
}

/// Message of the first recorded hard error, if any.
pub fn first_error() -> Option<String> {
    LOG.with(|l| {
        l.borrow()
            .iter()
            .find(|d| d.code == Code::Error)
            .map(|d| d.message.clone())
    })
}

/// Remove and return every recorded diagnostic.
pub fn take() -> Vec<Diag> {
    LOG.with(|l| std::mem::take(&mut *l.borrow_mut()))
}

pub(crate) fn error(message: String) {
    LOG.with(|l| {
        l.borrow_mut().push(Diag {
            code: Code::Error,
            message,
        })
    });
}

pub(crate) fn warn(code: Code, message: String) {
    LOG.with(|l| l.borrow_mut().push(Diag { code, message }));
}
