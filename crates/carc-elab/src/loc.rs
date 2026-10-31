// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Source locations: slang buffer id, line and column to `SrcLoc`.
//!
//! `SrcLoc::file` is the slang buffer id, so workers need no shared file table and the result is
//! deterministic; the design's `SourceMap` is filled in at the end (index = buffer id) from the
//! names the workers saw.
//!
//! A slang buffer id above [`MAX_BUFFER`] (a macro-expansion location can carry one near 2^28) would
//! make that table hundreds of millions of entries long (6 GiB for `t_dpi_arg_input_unpack`), so
//! such a location takes a file id derived from the name of the file it resolves to.

use carc_ir::SrcLoc;
use std::collections::BTreeMap;
use sv_lang::SourceSpan;

/// Largest slang buffer id used as a file id as it is.
const MAX_BUFFER: u32 = 1 << 16;

/// File id of a location whose slang buffer id is too large to index the file table: `MAX_BUFFER`
/// plus a hash of the file name (FNV-1a), so every worker agrees without sharing state.
fn file_id(buffer: u32, name: &str) -> u32 {
    if buffer < MAX_BUFFER {
        return buffer;
    }
    let mut h: u32 = 0x811c_9dc5;
    for b in name.bytes() {
        h = (h ^ u32::from(b)).wrapping_mul(0x0100_0193);
    }
    MAX_BUFFER + (h & 0xfff)
}

/// Per-worker location resolver.
pub(crate) struct Locs<'d> {
    design: &'d sv_lang::Design,
    /// Buffer id to display name, for the buffers this worker saw.
    pub names: BTreeMap<u32, String>,
}

impl<'d> Locs<'d> {
    pub(crate) fn new(design: &'d sv_lang::Design) -> Self {
        Locs {
            design,
            names: BTreeMap::new(),
        }
    }

    /// Location of the start of `span`, or `SrcLoc::NONE`.
    pub(crate) fn of(&mut self, span: SourceSpan) -> SrcLoc {
        self.at(span.start)
    }

    pub(crate) fn at(&mut self, start: sv_lang::SourceLoc) -> SrcLoc {
        match self.design.session().resolve_location(start) {
            Some(l) => {
                let file = file_id(start.buffer, &l.file);
                self.names
                    .entry(file)
                    .or_insert_with(|| carc_front::compile::display_name(&l.file));
                SrcLoc {
                    file,
                    line: l.line as u32,
                    col: l.column as u32,
                }
            }
            None => SrcLoc::NONE,
        }
    }
}
