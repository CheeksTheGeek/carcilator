// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Command-line options (stub, replaced in the implementation step).

#[derive(Debug, Default, Clone)]
pub struct Options {
    pub top_module: String,
}

impl Options {
    pub fn parse(_args: &[String]) -> Result<Options, String> {
        Err("unimplemented".to_string())
    }
}
