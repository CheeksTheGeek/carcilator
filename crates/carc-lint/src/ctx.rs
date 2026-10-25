// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Shared state for the lint passes: source cache, block table, emission with waiver checks.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use carc_front::lint_pragmas::LintPragmas;
use carc_options::options::Options;
use carc_util::{Code, Diag, Severity};
use sv_lang::kinds::SymbolKind;
use sv_lang::{Design, ProceduralBlockKind, SourceLoc, Symbol};

/// A procedural block with the source positions the messages need.
#[derive(Clone)]
pub struct ProcBlock {
    pub kind: ProceduralBlockKind,
    pub file: String,
    /// Offset/line/column of the first token (`always_comb`, `always @`, ...).
    pub kw_off: usize,
    pub kw_line: usize,
    pub kw_col: usize,
    /// Byte range of the body statement in the same buffer.
    pub body_lo: usize,
    pub body_hi: usize,
}

pub struct Ctx<'a> {
    pub design: &'a Design,
    pub opts: &'a Options,
    pub diag: &'a mut Diag,
    srcs: HashMap<String, Option<Arc<str>>>,
    pragmas: HashMap<String, LintPragmas>,
    seen: HashSet<(String, usize, usize, String)>,
    blocks: Option<Vec<ProcBlock>>,
}

/// 1-based (line, column) of byte `off` in `src`.
pub fn line_col(src: &str, off: usize) -> (usize, usize) {
    let off = off.min(src.len());
    let before = &src.as_bytes()[..off];
    let line = before.iter().filter(|&&b| b == b'\n').count() + 1;
    let start = before
        .iter()
        .rposition(|&b| b == b'\n')
        .map_or(0, |p| p + 1);
    (line, off - start + 1)
}

impl<'a> Ctx<'a> {
    pub fn new(design: &'a Design, opts: &'a Options, diag: &'a mut Diag) -> Self {
        Ctx {
            design,
            opts,
            diag,
            srcs: HashMap::new(),
            pragmas: HashMap::new(),
            seen: HashSet::new(),
            blocks: None,
        }
    }

    /// The text of `file` as slang read it.
    pub fn source(&mut self, file: &str) -> Option<Arc<str>> {
        self.srcs
            .entry(file.to_string())
            .or_insert_with(|| std::fs::read_to_string(file).ok().map(Arc::from))
            .clone()
    }

    /// Resolve a slang location to (file, line, column).
    pub fn resolve(&self, loc: SourceLoc) -> Option<(String, usize, usize)> {
        let r = self.design.session().resolve_location(loc)?;
        Some((r.file, r.line, r.column))
    }

    /// Every procedural block of every instance body, once per module definition (blocks of a
    /// second instance of the same module resolve to the same source position and are dropped).
    pub fn blocks(&mut self) -> &[ProcBlock] {
        if self.blocks.is_none() {
            let mut out = Vec::new();
            let trees = self.design.syntax_trees();
            let mut seen = HashSet::new();
            let mut stack: Vec<Symbol<'_>> = self.design.top_instances().collect();
            let mut raw: Vec<(Symbol<'_>, Option<usize>)> = Vec::new();
            // iterative walk over scopes
            while let Some(s) = stack.pop() {
                let scope = if s.kind() == SymbolKind::Instance {
                    match s.instance_body() {
                        Some(b) => b,
                        None => continue,
                    }
                } else {
                    s
                };
                for m in scope.members() {
                    match m.kind() {
                        SymbolKind::Instance
                        | SymbolKind::InstanceArray
                        | SymbolKind::GenerateBlockArray => stack.push(m),
                        SymbolKind::GenerateBlock if !m.generate_block_is_uninstantiated() => {
                            stack.push(m)
                        }
                        SymbolKind::ProceduralBlock => raw.push((m, None)),
                        _ => {}
                    }
                }
            }
            for (b, _) in raw {
                let Some(body) = b.body() else { continue };
                let span = body.source_range();
                let Some((file, _, _)) = self.resolve(span.start) else {
                    continue;
                };
                let mut kw = None;
                for t in &trees {
                    if let Some(n) = b.syntax(t) {
                        kw = Some(n.byte_range().start);
                        break;
                    }
                }
                let Some(kw_off) = kw else { continue };
                let Some(src) = self.source(&file) else {
                    continue;
                };
                let (kw_line, kw_col) = line_col(&src, kw_off);
                if !seen.insert((file.clone(), kw_off)) {
                    continue;
                }
                out.push(ProcBlock {
                    kind: b.procedural_block_procedure_kind(),
                    file,
                    kw_off,
                    kw_line,
                    kw_col,
                    body_lo: span.start.offset as usize,
                    body_hi: span.end.offset as usize,
                });
            }
            out.sort_by(|a, b| (&a.file, a.kw_off).cmp(&(&b.file, b.kw_off)));
            self.blocks = Some(out);
        }
        self.blocks.as_deref().unwrap_or(&[])
    }

    /// Emit a warning unless waived by an in-source `lint_off` or already emitted.
    /// `msg` may carry `WARN_MORE` continuation lines; `extra` is the `... note:` text.
    pub fn warn(&mut self, code: Code, file: &str, line: usize, col: usize, len: usize, msg: &str) {
        if !self
            .seen
            .insert((file.to_string(), line, col, format!("{code:?}{msg}")))
        {
            return;
        }
        if let Some(src) = self.source(file) {
            let p = self
                .pragmas
                .entry(file.to_string())
                .or_insert_with(|| LintPragmas::scan(&src));
            if p.suppressed(line, code) {
                return;
            }
            self.diag.files.set_source(&display(file), &src);
        }
        let fl = self.diag.files.intern(
            &display(file),
            line as u32,
            col as u32,
            line as u32,
            (col + len.max(1)) as u32,
        );
        self.diag.emit(Severity::Warning, Some(code), fl, msg);
    }
}

/// Verilator prints include-search hits without the `./` that slang's `-I .` adds.
pub fn display(file: &str) -> String {
    carc_front::compile::display_name(file.strip_prefix("./").unwrap_or(file))
}
