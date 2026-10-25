// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! `Cargo.toml` of the emitted crate (recon04 section 4).

use crate::EmitOptions;

/// Manifest text: package `v<top>`, path dependency on the runtime, release profile.
pub(crate) fn cargo_toml(opts: &EmitOptions) -> String {
    format!(
        "[package]\nname = \"v{top}\"\nversion = \"0.0.0\"\nedition = \"2021\"\npublish = false\n\n\
         [dependencies]\ncarcilator-rt = {{ path = {rt:?} }}\n\n\
         [profile.release]\nopt-level = 3\ncodegen-units = 16\npanic = \"abort\"\n\n\
         [workspace]\n",
        top = opts.top_name,
        rt = opts.runtime_path
    )
}
