// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! The few global options `V3Number.cpp` reads (`v3Global.opt.*`, `v3Global.constRemoveXs()`).

use std::cell::RefCell;

/// Options consulted by number code.  Defaults match a stock Verilator run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Options {
    /// `--max-num-width` (`v3Global.opt.maxNumWidth()`), default 65536.
    pub max_num_width: i32,
    /// `--x-assign` (`v3Global.opt.xAssign()`), default `"unique"`.
    pub x_assign: String,
    /// `--replication-limit` (`v3Global.opt.replicationLimit()`), default 8192.
    pub replication_limit: i32,
    /// `v3Global.constRemoveXs()`: true once V3Unknown has removed Xs.
    pub const_remove_xs: bool,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            max_num_width: 65536,
            x_assign: "unique".to_string(),
            replication_limit: 8192,
            const_remove_xs: false,
        }
    }
}

thread_local! {
    static OPTIONS: RefCell<Options> = RefCell::new(Options::default());
}

/// Snapshot of the current options for this thread.
pub fn get() -> Options {
    OPTIONS.with(|o| o.borrow().clone())
}

/// Replace the options for this thread.
pub fn set(options: Options) {
    OPTIONS.with(|o| *o.borrow_mut() = options);
}

pub(crate) fn const_remove_xs() -> bool {
    OPTIONS.with(|o| o.borrow().const_remove_xs)
}
