// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Elaboration: slang design to CIR (`docs/cir-spec.md` section 7).
#![forbid(unsafe_code)]

use carc_util::Diag;

/// Elaboration options.
#[derive(Clone, Copy, Debug)]
pub struct ElabOptions {
    /// Build the definitions on the rayon pool.
    pub parallel: bool,
}

impl Default for ElabOptions {
    fn default() -> Self {
        ElabOptions { parallel: true }
    }
}

/// Elaborate `design` into CIR.
pub fn elaborate(design: &sv_lang::Design, diag: &mut Diag) -> carc_ir::Design {
    elaborate_with(design, diag, ElabOptions::default())
}

/// [`elaborate`] with explicit options.
pub fn elaborate_with(
    _design: &sv_lang::Design,
    _diag: &mut Diag,
    _opts: ElabOptions,
) -> carc_ir::Design {
    carc_ir::Design::new()
}
