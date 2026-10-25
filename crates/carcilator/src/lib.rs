// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Library half of the `carcilator` driver. The command-line parser lives in the
//! `carc-options` crate (so `carc-front` can use it) and is re-exported here.

pub use carc_options::{options, optparse};
