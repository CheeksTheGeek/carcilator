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

/// An instance body or generate block reached by the hierarchy walk.
#[derive(Clone)]
pub struct ScopeInfo<'a> {
    pub scope: Symbol<'a>,
    /// Path of the enclosing instance (Verilator `someInstanceName`).
    pub inst: String,
    /// See [`ProcBlock::scope_note`].
    pub scope_note: Option<String>,
}

/// A syntax tree, its source file (when identified) and its printed text.
pub type TreeText = (sv_lang::SyntaxTree, Option<String>, Arc<str>);

pub struct Ctx<'a> {
    pub design: &'a Design,
    /// The slang analysis the front end already ran (drivers, procedures).
    pub analysis: Option<&'a sv_lang::Analysis<'a>>,
    pub opts: &'a Options,
    pub diag: &'a mut Diag,
    srcs: HashMap<String, Option<Arc<str>>>,
    /// Files whose text is already registered with `diag.files` (each is split into lines once).
    registered: HashSet<String>,
    pragmas: HashMap<String, LintPragmas>,
    seen: HashSet<(String, usize, usize, String)>,
    blocks: Option<Vec<ProcBlock<'a>>>,
    scopes: Vec<ScopeInfo<'a>>,
    /// Each syntax tree with its source file (when identified) and its printed text, printed
    /// once: `SyntaxTree::text` re-prints the whole tree on every call.
    trees: Option<Vec<TreeText>>,
    /// Byte offsets of line starts per file, for [`Self::line_col_of`].
    line_starts: HashMap<String, Arc<Vec<usize>>>,
    queue: Vec<Pending>,
    /// Pass (`PH_*`) and in-pass group (e.g. block index) stamped on queued warnings.
    pub phase: u8,
    pub group: usize,
}

/// Verilator pass order for the passes that emit lints (Verilator.cpp:150-420).
pub const PH_LINKDOT: u8 = 5;
pub const PH_BEGIN: u8 = 25;
pub const PH_WIDTHCOMMIT: u8 = 10;
pub const PH_CONST: u8 = 15;
pub const PH_UNDRIVEN: u8 = 20;
pub const PH_CASE: u8 = 30;
pub const PH_ACTIVE: u8 = 40;
pub const PH_ORDER: u8 = 50;
pub const PH_LATE: u8 = 60;
pub const PH_RANDOMIZE: u8 = 55;
pub const PH_TIMING: u8 = 45;

/// A continuation of a multi-location message, in output order.
pub enum Seg {
    /// `warnMore()` prefix plus this text, on its own line.
    More(String),
    /// `warnContextPrimary()` of a location: its source line and caret line.
    Context(Loc),
    /// `warnOther()` of a location plus this text, on its own line.
    Other(Loc, String),
}

/// A source position (1-based line/column) with the caret length.
#[derive(Clone)]
pub struct Loc {
    pub file: String,
    pub line: usize,
    pub col: usize,
    pub len: usize,
}

struct Pending {
    key: (u8, usize, usize),
    code: Code,
    file: String,
    line: usize,
    col: usize,
    len: usize,
    inst: Option<String>,
    first: String,
    more: Vec<Seg>,
    /// The message embeds its own source contexts (`warnContextNone()`).
    no_context: bool,
}

/// Line-start index of `file`, built on first use (a linear scan per query is quadratic on a
/// million-line file).
fn index_of(map: &mut HashMap<String, Arc<Vec<usize>>>, file: &str, src: &str) -> Arc<Vec<usize>> {
    map.entry(file.to_string())
        .or_insert_with(|| {
            let mut v = vec![0];
            v.extend(
                src.bytes()
                    .enumerate()
                    .filter(|&(_, b)| b == b'\n')
                    .map(|(i, _)| i + 1),
            );
            Arc::new(v)
        })
        .clone()
}

impl<'a> Ctx<'a> {
    pub fn new(
        design: &'a Design,
        analysis: Option<&'a sv_lang::Analysis<'a>>,
        opts: &'a Options,
        diag: &'a mut Diag,
    ) -> Self {
        Ctx {
            design,
            analysis,
            opts,
            diag,
            srcs: HashMap::new(),
            pragmas: HashMap::new(),
            seen: HashSet::new(),
            blocks: None,
            registered: HashSet::new(),
            scopes: Vec::new(),
            trees: None,
            line_starts: HashMap::new(),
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

    /// The [`Loc`] spanning `start..end` when both ends are on one line of one file.
    pub fn loc_of(&self, start: SourceLoc, end: SourceLoc) -> Option<Loc> {
        let (file, line, col) = self.resolve(start)?;
        let (_, eline, ecol) = self.resolve(end)?;
        let len = if eline == line {
            ecol.saturating_sub(col)
        } else {
            1
        };
        Some(Loc {
            file,
            line,
            col,
            len,
        })
    }

    /// Resolve a slang location to (file, line, column).
    pub fn resolve(&self, loc: SourceLoc) -> Option<(String, usize, usize)> {
        let r = self.design.session().resolve_location(loc)?;
        Some((r.file, r.line, r.column))
    }

    /// [`line_col`] of `off` in `file` (whose text is `src`), through a cached line index:
    /// a large file with thousands of blocks made the linear scan quadratic.
    pub fn line_col_of(&mut self, file: &str, src: &str, off: usize) -> (usize, usize) {
        let starts = self.line_index(file, src);
        let off = off.min(src.len());
        let line = starts.partition_point(|&s| s <= off);
        (line, off - starts[line - 1] + 1)
    }

    /// Byte offsets of every line start of `file` (text `src`), computed once per file.
    fn line_index(&mut self, file: &str, src: &str) -> Arc<Vec<usize>> {
        index_of(&mut self.line_starts, file, src)
    }

    /// Inverse of [`Ctx::line_col_of`]: the byte offset of 1-based `line`/`col`.
    pub fn offset_of_in(&mut self, file: &str, src: &str, line: usize, col: usize) -> usize {
        let starts = self.line_index(file, src);
        let start = starts.get(line.max(1) - 1).copied().unwrap_or(src.len());
        (start + col.saturating_sub(1)).min(src.len())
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
                self.scopes.push(ScopeInfo {
                    scope,
                    inst: path.clone(),
                    scope_note: note.clone(),
                });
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
                if !seen.insert((file.clone(), kw_off)) {
                    continue;
                }
                let (kw_line, kw_col) = self.line_col_of(&file, &src, kw_off);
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

    /// Every syntax tree with the file it came from (when known) and its text.
    pub fn trees(&mut self) -> &[TreeText] {
        self.ensure_trees();
        self.trees.as_deref().unwrap_or(&[])
    }

    /// Report an LRM rule violation slang does not check, as an error at byte offset `off` of
    /// `file` (`text` is the file's text).
    pub fn error_at(&mut self, file: &str, text: &str, off: usize, len: usize, msg: &str) {
        let (line, col) = self.line_col_of(file, text, off);
        self.register_source(file);
        let fl = self.diag.files.intern(
            &display(file),
            line as u32,
            col as u32,
            line as u32,
            (col + len.max(1)) as u32,
        );
        self.diag.emit(Severity::Error, None, fl, msg);
    }

    fn ensure_trees(&mut self) {
        if self.trees.is_none() {
            let files = carc_front::compile::resolved_files(self.opts);
            let texts: Vec<(String, Arc<str>)> = files
                .into_iter()
                .filter_map(|f| self.source(&f).map(|t| (f, t)))
                .collect();
            let v = self
                .design
                .syntax_trees()
                .into_iter()
                .map(|t| {
                    let text: Arc<str> = Arc::from(t.text());
                    let file = texts
                        .iter()
                        .find(|(_, s)| **s == *text)
                        .map(|(f, _)| f.clone());
                    (t, file, text)
                })
                .collect();
            self.trees = Some(v);
        }
    }

    /// The file and byte range of `sym`'s declaration syntax.
    pub fn syntax_span(&mut self, sym: Symbol<'a>) -> Option<(String, usize, usize)> {
        self.ensure_trees();
        for (t, file, _) in self.trees.as_ref()? {
            let Some(n) = sym.syntax(t) else { continue };
            let r = n.byte_range();
            return Some((file.clone()?, r.start, r.end));
        }
        None
    }

    /// The source text of `sym`'s declaration syntax.
    pub fn syntax_text(&mut self, sym: Symbol<'a>) -> Option<String> {
        self.ensure_trees();
        for (t, _, text) in self.trees.as_ref()? {
            let Some(n) = sym.syntax(t) else { continue };
            let r = n.byte_range();
            return text.get(r.start..r.end.min(text.len())).map(str::to_string);
        }
        None
    }

    /// Where `sym` is declared: the first whole-word occurrence of its name inside its syntax
    /// node. `None` for compiler-made symbols or when the file cannot be identified (the syntax
    /// trees carry no path, so each is matched to a source file by its text).
    pub fn decl_loc(&mut self, sym: Symbol<'a>) -> Option<Loc> {
        self.decl_loc_named(sym, sym.name())
    }

    /// [`Self::decl_loc`] searching `sym`'s syntax for `name`.
    pub fn decl_loc_named(&mut self, sym: Symbol<'a>, name: &str) -> Option<Loc> {
        self.ensure_trees();
        if name.is_empty() {
            return None;
        }
        let trees = self.trees.as_ref()?;
        for (t, file, text) in trees {
            let Some(n) = sym.syntax(t) else { continue };
            let file = file.clone()?;
            let r = n.byte_range();
            let hay = text.get(r.start..r.end.min(text.len()))?;
            let b = hay.as_bytes();
            let mut from = 0;
            while let Some(i) = hay[from..].find(name) {
                let at = from + i;
                let end = at + name.len();
                let ok_l = at == 0 || !crate::sem::is_ident(b[at - 1]);
                let ok_r = end >= b.len() || !crate::sem::is_ident(b[end]);
                if ok_l && ok_r {
                    let starts = index_of(&mut self.line_starts, &file, text);
                    let off = r.start + at;
                    let line = starts.partition_point(|&s| s <= off);
                    let col = off - starts[line - 1] + 1;
                    return Some(Loc {
                        file,
                        line,
                        col,
                        len: name.len(),
                    });
                }
                from = at + 1;
            }
            return None;
        }
        None
    }

    /// Whether an in-source `lint_off` for `code` covers `loc`.
    pub fn waived_at(&mut self, loc: &Loc, code: Code) -> bool {
        self.waived(&loc.file, loc.line, code)
    }

    /// Every instance body and generate block of the design (walks the hierarchy on first use).
    pub fn scopes(&mut self) -> Vec<ScopeInfo<'a>> {
        self.blocks();
        self.scopes.clone()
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
        if self.waived(file, line, code) {
            return;
        }
        let more = more.iter().map(|m| Seg::More(m.to_string())).collect();
        self.push(code, file, line, col, len, inst, first, more, false);
    }

    /// [`Ctx::warn`] for messages that interleave notes with the source context of several
    /// locations (the `warnContextPrimary()` / `warnOther()` layout of V3Undriven). The caller
    /// has already applied any waiver check it needs.
    #[allow(clippy::too_many_arguments)]
    pub fn warn_segs(
        &mut self,
        code: Code,
        file: &str,
        line: usize,
        col: usize,
        len: usize,
        inst: Option<&str>,
        first: &str,
        segs: Vec<Seg>,
    ) {
        if !self
            .seen
            .insert((file.to_string(), line, col, format!("{code:?}{first}")))
        {
            return;
        }
        if self.waived(file, line, code) {
            return;
        }
        self.push(code, file, line, col, len, inst, first, segs, true);
    }

    fn waived(&mut self, file: &str, line: usize, code: Code) -> bool {
        let Some(src) = self.source(file) else {
            return false;
        };
        self.pragmas
            .entry(file.to_string())
            .or_insert_with(|| LintPragmas::scan(&src))
            .suppressed(line, code)
    }

    #[allow(clippy::too_many_arguments)]
    fn push(
        &mut self,
        code: Code,
        file: &str,
        line: usize,
        col: usize,
        len: usize,
        inst: Option<&str>,
        first: &str,
        more: Vec<Seg>,
        no_context: bool,
    ) {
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
            more,
            no_context,
        });
    }

    /// Register `file`'s text with `diag.files` once: `set_source` splits the whole file.
    fn register_source(&mut self, file: &str) {
        if self.registered.contains(file) {
            return;
        }
        if let Some(src) = self.source(file) {
            self.diag.files.set_source(&display(file), &src);
        }
        self.registered.insert(file.to_string());
    }

    fn loc_id(&mut self, l: &Loc) -> carc_util::FileLineId {
        self.register_source(&l.file);
        self.diag.files.intern(
            &display(&l.file),
            l.line as u32,
            l.col as u32,
            l.line as u32,
            (l.col + l.len.max(1)) as u32,
        )
    }

    /// Emit the queued warnings in pass order.
    pub fn flush(&mut self) {
        let mut q = std::mem::take(&mut self.queue);
        q.sort_by_key(|p| p.key);
        for p in q {
            self.register_source(&p.file);
            let fl = self.diag.files.intern(
                &display(&p.file),
                p.line as u32,
                p.col as u32,
                p.line as u32,
                (p.col + p.len.max(1)) as u32,
            );
            let mut msg = p.first.clone();
            for m in &p.more {
                match m {
                    Seg::More(t) => {
                        msg.push('\n');
                        msg += &self.diag.files.warn_more(fl);
                        msg += t;
                    }
                    Seg::Context(l) => {
                        let id = self.loc_id(l);
                        msg.push('\n');
                        msg += self
                            .diag
                            .files
                            .warn_context_primary(id)
                            .trim_end_matches('\n');
                    }
                    Seg::Other(l, t) => {
                        let id = self.loc_id(l);
                        msg.push('\n');
                        msg += &self.diag.files.warn_other(id);
                        msg += t;
                    }
                }
            }
            let extra = p
                .inst
                .as_ref()
                .map_or_else(String::new, |i| format!("... note: In instance '{i}'"));
            self.diag.emit_ex(
                Severity::Warning,
                Some(p.code),
                fl,
                &msg,
                &extra,
                p.no_context,
            );
        }
    }
}

/// Verilator prints include-search hits without the `./` that slang's `-I .` adds.
pub fn display(file: &str) -> String {
    carc_front::compile::display_name(file.strip_prefix("./").unwrap_or(file))
}
