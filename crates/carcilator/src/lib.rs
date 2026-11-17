// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Library half of the `carcilator` driver. The command-line parser lives in the
//! `carc-options` crate (so `carc-front` can use it) and is re-exported here.

pub use carc_options::{options, optparse};

pub mod binary;
pub mod comb_nba;
pub mod depfile;
pub(crate) mod dpi_lib;
pub mod interp_run;
pub mod libcreate;
pub mod makejson;
pub mod pipeline;
pub mod rtpool;
pub mod rust_run;
pub mod sandbox;
pub mod selfpgo;
pub mod stats;

/// `V3Options::parseOptsList` tail: the default `--prefix` is `V<top-module>` or, without one,
/// `V` plus the encoded name of the first source file without directory and extension.
pub fn default_prefix(opts: &options::Options) -> String {
    if !opts.top_module.is_empty() {
        return format!("V{}", opts.top_module);
    }
    let first = opts.files.first().map(String::as_str).unwrap_or("");
    let base = first.rsplit('/').next().unwrap_or(first);
    let stem = base.split('.').next().unwrap_or(base);
    format!("V{}", carc_ast::names::encode_name(stem))
}
