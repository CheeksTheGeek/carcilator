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
pub struct ProcBlock<'a> {
    pub sym: Symbol<'a>,
    /// Hierarchical path of the first instance of the enclosing module (Verilator
    /// `someInstanceName`), and whether that instance is a top module.
    pub inst: String,
    /// The `... note: In instance` name post-V3Scope: the nearest enclosing instance that
    /// Verilator would not inline (an interface), `None` when that is the top module.
    pub scope_note: Option<String>,
    pub kind: ProceduralBlockKind,
    pub file: String,
    /// Offset/line/column of the first token (`always_comb`, `always @`, ...).
    pub kw_off: usize,
    pub kw_line: usize,
    pub kw_col: usize,
    /// Byte range of the body statement in the same buffer.
    pub body_lo: usize,
    pub body_hi: usize,
    /// Position in source order.
    pub index: usize,
}

pub struct Ctx<'a> {
    pub design: &'a Design,
    pub opts: &'a Options,
    pub diag: &'a mut Diag,
    srcs: HashMap<String, Option<Arc<str>>>,
    pragmas: HashMap<String, LintPragmas>,
    seen: HashSet<(String, usize, usize, String)>,
    blocks: Option<Vec<ProcBlock<'a>>>,
    queue: Vec<Pending>,
    /// Pass (`PH_*`) and in-pass group (e.g. block index) stamped on queued warnings.
    pub phase: u8,
    pub group: usize,
}

/// Verilator pass order for the passes that emit lints (Verilator.cpp:150-420).
pub const PH_BEGIN: u8 = 25;
pub const PH_WIDTHCOMMIT: u8 = 10;
pub const PH_CONST: u8 = 15;
pub const PH_UNDRIVEN: u8 = 20;
pub const PH_CASE: u8 = 30;
pub const PH_ACTIVE: u8 = 40;
pub const PH_ORDER: u8 = 50;

struct Pending {
    key: (u8, usize, usize),
    code: Code,
    file: String,
    line: usize,
    col: usize,
    len: usize,
    inst: Option<String>,
    first: String,
    more: Vec<String>,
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
            queue: Vec::new(),
            phase: 0,
            group: 0,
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
    pub fn blocks(&mut self) -> &[ProcBlock<'a>] {
        if self.blocks.is_none() {
            let mut out = Vec::new();
            let trees = self.design.syntax_trees();
            let mut seen = HashSet::new();
            let design: &'a Design = self.design;
            // (scope, path of the enclosing instance, is that instance a top)
            // (symbol, own path, scope note, is a root instance)
            type Entry<'x> = (Symbol<'x>, String, Option<String>, bool);
            let mut stack: Vec<Entry<'a>> = design
                .top_instances()
                .map(|t| (t, t.hierarchical_path(), None, true))
                .collect();
            stack.reverse();
            let mut raw: Vec<(Symbol<'a>, String, Option<String>)> = Vec::new();
            while let Some((s, path, note, root)) = stack.pop() {
                let (scope, path, note) = if s.kind() == SymbolKind::Instance {
                    match s.instance_body() {
                        Some(b) => {
                            let own = s.hierarchical_path();
                            // Everything but interfaces is inlined into its parent's scope.
                            let note = if root {
                                None
                            } else if s.instance_is_interface() {
                                Some(own.clone())
                            } else {
                                note
                            };
                            (b, own, note)
                        }
                        None => continue,
                    }
                } else {
                    (s, path, note)
                };
                let mut kids = Vec::new();
                for m in scope.members() {
                    match m.kind() {
                        SymbolKind::Instance | SymbolKind::InstanceArray => {
                            kids.push((m, path.clone(), note.clone(), false));
                        }
                        SymbolKind::GenerateBlockArray => {
                            kids.push((m, path.clone(), note.clone(), false));
                        }
                        SymbolKind::GenerateBlock if !m.generate_block_is_uninstantiated() => {
                            kids.push((m, path.clone(), note.clone(), false));
                        }
                        SymbolKind::ProceduralBlock => raw.push((m, path.clone(), note.clone())),
                        _ => {}
                    }
                }
                stack.extend(kids.into_iter().rev());
            }
            for (b, inst, scope_note) in raw {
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
                    sym: b,
                    inst,
                    scope_note,
                    kind: b.procedural_block_procedure_kind(),
                    file,
                    kw_off,
                    kw_line,
                    kw_col,
                    body_lo: span.start.offset as usize,
                    body_hi: span.end.offset as usize,
                    index: 0,
                });
            }
            out.sort_by(|a, b| (&a.file, a.kw_off).cmp(&(&b.file, b.kw_off)));
            for (i, b) in out.iter_mut().enumerate() {
                b.index = i;
            }
            self.blocks = Some(out);
        }
        self.blocks.as_deref().unwrap_or(&[])
    }

    /// Queue a warning (unless waived by an in-source `lint_off` or already queued). `first` is
    /// the message's first line, `more` its continuation lines (`FileLine::warnMore`), `inst`
    /// adds the `... note: In instance` line (`AstNode::instanceStr`, V3Ast.cpp:1589). Queued
    /// warnings are emitted by [`Ctx::flush`] in (phase, group, queue) order, which reproduces
    /// the order of Verilator's passes.
    #[allow(clippy::too_many_arguments)]
    pub fn warn(
        &mut self,
        code: Code,
        file: &str,
        line: usize,
        col: usize,
        len: usize,
        inst: Option<&str>,
        first: &str,
        more: &[&str],
    ) {
        if !self
            .seen
            .insert((file.to_string(), line, col, format!("{code:?}{first}")))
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
        }
        let seq = self.queue.len();
        self.queue.push(Pending {
            key: (self.phase, self.group, seq),
            code,
            file: file.to_string(),
            line,
            col,
            len,
            inst: inst.map(str::to_string),
            first: first.to_string(),
            more: more.iter().map(|m| m.to_string()).collect(),
        });
    }

    /// Emit the queued warnings in pass order.
    pub fn flush(&mut self) {
        let mut q = std::mem::take(&mut self.queue);
        q.sort_by_key(|p| p.key);
        for p in q {
            if let Some(src) = self.source(&p.file) {
                self.diag.files.set_source(&display(&p.file), &src);
            }
            let fl = self.diag.files.intern(
                &display(&p.file),
                p.line as u32,
                p.col as u32,
                p.line as u32,
                (p.col + p.len.max(1)) as u32,
            );
            let mut msg = p.first.clone();
            for m in &p.more {
                msg.push('\n');
                msg += &self.diag.files.warn_more(fl);
                msg += m;
            }
            let extra = p
                .inst
                .as_ref()
                .map_or_else(String::new, |i| format!("... note: In instance '{i}'"));
            self.diag
                .emit_ex(Severity::Warning, Some(p.code), fl, &msg, &extra, false);
        }
    }
}

/// Verilator prints include-search hits without the `./` that slang's `-I .` adds.
pub fn display(file: &str) -> String {
    carc_front::compile::display_name(file.strip_prefix("./").unwrap_or(file))
}
