// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Source locations.
//!
//! Ported from Verilator `V3FileLine.cpp` / `V3FileLine.h`: `FileLine::ascii()`
//! (V3FileLine.cpp:368), `asciiLineCol()` (:363), `warnContext()` (:469-492),
//! `prettySource()` (:461), `source()`/`sourcePrefix()` (:446-458), and the filename
//! interning of `FileLineSingleton::nameToNumber()` (:63). Verilator hands out
//! `FileLine*`; here a `FileLineId` indexes a [`FileLineTable`].

use std::collections::HashMap;

/// Handle for one interned location. Id 0 is always the "no location" entry
/// (Verilator's command-line FileLine: `lastLineno() == 0`, so no `file:line:col:` prefix).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct FileLineId(pub u32);

impl FileLineId {
    /// The "no location" entry.
    pub const NONE: FileLineId = FileLineId(0);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct Entry {
    file: u32,
    first_line: u32,
    first_col: u32,
    last_line: u32,
    last_col: u32,
}

/// Interning table for filenames and locations, plus optional file contents for
/// the source-context lines of a diagnostic.
#[derive(Debug)]
pub struct FileLineTable {
    names: Vec<String>,
    name_map: HashMap<String, u32>,
    entries: Vec<Entry>,
    entry_map: HashMap<Entry, u32>,
    /// Lines of each file whose contents were registered with [`Self::set_source`].
    sources: HashMap<u32, Vec<String>>,
}

impl Default for FileLineTable {
    fn default() -> Self {
        Self::new()
    }
}

impl FileLineTable {
    /// Maximum source line length shown as context. Verilator: V3FileLine.h:195.
    pub const SHOW_SOURCE_MAX_LENGTH: usize = 400;

    pub fn new() -> Self {
        let mut t = FileLineTable {
            names: Vec::new(),
            name_map: HashMap::new(),
            entries: Vec::new(),
            entry_map: HashMap::new(),
            sources: HashMap::new(),
        };
        // Id 0: no location.
        let none = t.intern("COMMAND_LINE", 0, 0, 0, 0);
        debug_assert_eq!(none, FileLineId::NONE);
        t
    }

    fn name_to_number(&mut self, file: &str) -> u32 {
        // Verilator: V3FileLine.cpp:63 nameToNumber()
        if let Some(&idx) = self.name_map.get(file) {
            return idx;
        }
        let idx = self.names.len() as u32;
        self.names.push(file.to_owned());
        self.name_map.insert(file.to_owned(), idx);
        idx
    }

    /// Intern a location. Equal arguments give equal ids.
    pub fn intern(
        &mut self,
        file: &str,
        first_line: u32,
        first_col: u32,
        last_line: u32,
        last_col: u32,
    ) -> FileLineId {
        let entry = Entry {
            file: self.name_to_number(file),
            first_line,
            first_col,
            last_line,
            last_col,
        };
        if let Some(&id) = self.entry_map.get(&entry) {
            return FileLineId(id);
        }
        let id = self.entries.len() as u32;
        self.entries.push(entry);
        self.entry_map.insert(entry, id);
        FileLineId(id)
    }

    /// Register the contents of `file` so diagnostics can show source context.
    pub fn set_source(&mut self, file: &str, contents: &str) {
        let idx = self.name_to_number(file);
        self.sources
            .insert(idx, contents.split('\n').map(str::to_owned).collect());
    }

    fn entry(&self, id: FileLineId) -> &Entry {
        &self.entries[id.0 as usize]
    }

    /// Index of the file name of `id` in intern order (Verilator `FileLine::filenameno()`,
    /// V3FileLine.h), used by `filenameLetters()` in tree dumps.
    pub fn file_number(&self, id: FileLineId) -> u32 {
        self.entry(id).file
    }
    pub fn filename(&self, id: FileLineId) -> &str {
        &self.names[self.entry(id).file as usize]
    }
    pub fn first_lineno(&self, id: FileLineId) -> u32 {
        self.entry(id).first_line
    }
    pub fn first_column(&self, id: FileLineId) -> u32 {
        self.entry(id).first_col
    }
    pub fn last_lineno(&self, id: FileLineId) -> u32 {
        self.entry(id).last_line
    }
    pub fn last_column(&self, id: FileLineId) -> u32 {
        self.entry(id).last_col
    }

    /// `file:line:col`. Verilator: V3FileLine.cpp:368 `FileLine::ascii()`; the line is
    /// the *last* line (more accurate for parser errors), the column the first column.
    pub fn ascii(&self, id: FileLineId) -> String {
        let e = self.entry(id);
        format!(
            "{}:{}:{}",
            self.names[e.file as usize], e.last_line, e.first_col
        )
    }

    /// Verilator: V3FileLine.cpp:363 `asciiLineCol()` (the content index is not tracked: `ct0`).
    pub fn ascii_line_col(&self, id: FileLineId) -> String {
        let e = self.entry(id);
        format!(
            "{}-{}:{}-{}[ct0+{}]",
            e.first_line, e.last_line, e.first_col, e.last_col, 0
        )
    }

    /// Verilator: V3FileLine.cpp:461 `prettySource()`, over `source()` (:446).
    fn pretty_source(&self, id: FileLineId) -> String {
        let e = self.entry(id);
        let Some(lines) = self.sources.get(&e.file) else {
            return String::new();
        };
        let Some(line) = (e.first_line as usize)
            .checked_sub(1)
            .and_then(|i| lines.get(i))
        else {
            return String::new();
        };
        // VString::spaceUnprintable: anything not isprint() becomes a space
        line.chars()
            .map(|c| if (' '..='~').contains(&c) { c } else { ' ' })
            .collect()
    }

    /// `FileLine::warnContextPrimary()` (V3FileLine.h:444) for a message that embeds its own
    /// context (the context is then not auto-appended by the emitter). Include parents are
    /// not tracked, so `warnContextParent()` is empty.
    pub fn warn_context_primary(&self, id: FileLineId) -> String {
        self.warn_context(
            id,
            crate::error::WARN_CONTEXT_BEGIN,
            crate::error::WARN_CONTEXT_END,
        )
    }

    /// `FileLine::warnMore()` (V3FileLine.cpp:433): continuation-line prefix for a message
    /// about this location, aligned under the message text (`<spaces>: `).
    pub fn warn_more(&self, id: FileLineId) -> String {
        use crate::error::{WARN_CONTEXT_BEGIN, WARN_CONTEXT_END, WARN_MORE};
        if self.last_lineno(id) != 0 {
            format!(
                "{WARN_CONTEXT_BEGIN}{WARN_MORE}{}: {WARN_CONTEXT_END}",
                " ".repeat(self.ascii(id).len())
            )
        } else {
            WARN_MORE.to_string()
        }
    }

    /// `FileLine::warnOther()` (V3FileLine.cpp:441): prefix for secondary information
    /// located at a different FileLine.
    pub fn warn_other(&self, id: FileLineId) -> String {
        use crate::error::{WARN_CONTEXT_BEGIN, WARN_CONTEXT_END, WARN_MORE};
        if self.last_lineno(id) != 0 {
            format!(
                "{WARN_CONTEXT_BEGIN}{WARN_MORE}{}: {WARN_CONTEXT_END}",
                self.ascii(id)
            )
        } else {
            WARN_MORE.to_string()
        }
    }

    /// Source line plus caret line, wrapped in the `__WARNBEGIN__`/`__WARNEND__` markers.
    /// Empty (but still bracketed) when no context can be shown.
    /// Verilator: V3FileLine.cpp:469 `warnContext()` (assumes `opt.context()` is on).
    pub(crate) fn warn_context(&self, id: FileLineId, begin: &str, end: &str) -> String {
        let e = self.entry(id);
        if e.first_line == e.last_line && e.first_col != 0 {
            let source_line = self.pretty_source(id);
            let mut out = String::new();
            // Don't show super-long lines as can fill screen and unlikely to help user
            if !source_line.is_empty()
                && source_line.len() < Self::SHOW_SOURCE_MAX_LENGTH
                && source_line.len() >= (e.last_col as usize).saturating_sub(1)
            {
                let mut linestr = e.first_line.to_string();
                while linestr.len() < 5 {
                    linestr.insert(0, ' ');
                }
                out += &format!("{linestr} | {source_line}\n");
                out += &" ".repeat(linestr.len());
                out += " | ";
                out += &" ".repeat(e.first_col as usize - 1);
                out.push('^');
                // last_col can be <= first_col in some weird preproc expansions
                if e.last_col > e.first_col {
                    out += &"~".repeat((e.last_col - e.first_col - 1) as usize);
                }
                out.push('\n');
            }
            return format!("{begin}{out}{end}");
        }
        String::new()
    }
}
