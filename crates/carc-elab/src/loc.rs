// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Source locations: slang buffer id, line and column to `SrcLoc`.
//!
//! `SrcLoc::file` is the slang buffer id, so workers need no shared file table and the result is
//! deterministic; the design's `SourceMap` is filled in at the end (index = buffer id) from the
//! names the workers saw.

use carc_ir::SrcLoc;
use std::collections::BTreeMap;
use sv_lang::SourceSpan;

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
                self.names
                    .entry(start.buffer)
                    .or_insert_with(|| carc_front::compile::display_name(&l.file));
                SrcLoc {
                    file: start.buffer,
                    line: l.line as u32,
                    col: l.column as u32,
                }
            }
            None => SrcLoc::NONE,
        }
    }
}
