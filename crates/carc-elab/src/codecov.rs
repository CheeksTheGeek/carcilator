// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Code coverage: line, branch, toggle (`--coverage-line`, `-branch`, `-toggle`, `--coverage`).
//!
//! Verilator (`V3Coverage.cpp`) walks its AST and inserts a `CoverInc` at the end of every
//! procedure, `if`/`else` leg, case item, loop and conditional-operator arm, with a declaration
//! (`CoverOtherDecl`) that carries the lines the point stands for. Here the same decisions are made
//! by a walk over the slang AST of one procedure ([`CovGen::procedure`]), run before the
//! procedure is lowered. The walk allocates the points and records, for each place that needs an
//! increment, a *site* (what kind of place and where it starts in the source); the lowering of
//! statements and expressions asks [`CovGen::site`] at those places and emits one
//! `SysFn::Cov(PT_HIT)` for each point of the site. With coverage off the table is empty and the
//! lowering is unchanged.
//!
//! The points of a definition are declared by one registration call (`PT_REG`) in the
//! initialiser of a hidden variable ([`CovGen::registration`]); counters belong to the
//! definition and the instances' hierarchy names are combined at write time
//! (`carcilator_rt::covpts`).
//!
//! Departures from Verilator:
//! * Verilator's node line numbers are the line of the node's first token (operators of a binary
//!   node, the `=` of an assignment); here every node counts at the first line of its slang
//!   source range, which differs only for a binary expression or assignment whose operator is on
//!   another line than its left operand.
//! * `// verilator coverage_off` pragmas and `.vlt` `coverage_off` are not read.
//! * Assertions and `cover` directives get no line/branch points (Verilator lowers them to `if`).

use crate::expr::Lower;
use carc_ir::{Arg, Const, ConstBits, Op, SysFn};
use carcilator_rt::covpts::{FLD, HIER, REC};
use std::collections::{BTreeSet, HashMap};
use sv_lang::{Expression, SemNode, SourceSpan, Statement};
use sv_lang_kinds::{ExpressionKind as EK, StatementKind as SK};

/// The code coverage kinds asked for.
#[derive(Clone, Copy, Debug, Default)]
pub struct CodeCov {
    pub line: bool,
    pub branch: bool,
    pub toggle: bool,
    pub expr: bool,
    pub user: bool,
    pub fsm: bool,
    pub underscore: bool,
    pub per_instance: bool,
    pub max_width: u32,
    pub expr_max: u32,
    /// `--coverage-fsm-expand`.
    pub fsm_expand: crate::fsmcov::Expand,
    /// `--coverage-fsm-max-arcs`.
    pub fsm_max_arcs: i64,
    /// `/*verilator fsm_state*/` and friends.
    pub fsm_attrs: &'static [crate::fsmcov::AttrEntry],
    /// `.vlt` `fsm_register_wrapper` descriptors.
    pub fsm_wrappers: &'static [carc_front::fsm_spec::Wrapper],
}

impl CodeCov {
    /// Any code coverage at all?
    pub fn any(&self) -> bool {
        self.line || self.branch || self.toggle || self.expr || self.user || self.fsm
    }
}

/// What kind of place needs an increment.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum SiteKind {
    /// End of a procedure body (key: the body's start).
    ProcEnd,
    /// End of the `then` leg of an `if` (key: the `if`).
    IfThen,
    /// End of the `else` leg of an `if`.
    IfElse,
    /// End of a case item (key: the `case`, index of the item; `u32::MAX` is `default`).
    CaseItem,
    /// End of a loop body (key: the body).
    LoopEnd,
    /// End of a subroutine body (key: the body).
    FuncEnd,
    /// A module variable's declaration initialiser (key: the initialiser).
    VarInit,
    /// The `then` arm of a `?:` (key: the expression).
    CondThen,
    /// The `else` arm of a `?:`.
    CondElse,
}

/// A site's key: kind, slang buffer, byte offset, index.
pub(crate) type SiteKey = (SiteKind, u32, u64, u32);

/// One declared point of the definition being lowered.
pub(crate) struct Rec {
    pub(crate) id: u64,
    pub(crate) page: String,
    pub(crate) file: String,
    pub(crate) line: u32,
    pub(crate) col: u32,
    pub(crate) comment: String,
    pub(crate) linescov: String,
    pub(crate) toggle: Option<(i64, i64, bool)>,
    /// FSM point: `(variable, from, to, tag)` and the one instance path it belongs to.
    pub(crate) fsm: Option<([String; 4], String)>,
    /// A user point's label: `<instance>.<label>` is its hierarchy name (empty: the instance).
    pub(crate) hier_suffix: String,
}

/// V3Coverage's `CheckState`.
#[derive(Clone, Copy, Default)]
struct St {
    on: bool,
    handle: u32,
}

/// Per-definition code coverage generator.
pub(crate) struct CovGen {
    pub o: CodeCov,
    /// Definition index, in the upper bits of every point id.
    pub(crate) def: u64,
    pub(crate) next: u64,
    pub(crate) recs: Vec<Rec>,
    sites: HashMap<SiteKey, Vec<u64>>,
    st: St,
    next_handle: u32,
    lines: HashMap<u32, BTreeSet<u32>>,
    buffer_of_handle: HashMap<u32, u32>,
    if_cond: bool,
    /// Module name for the `page` key (`v_line/<module>`).
    pub(crate) module: String,
    /// `else if` statements already counted as the middle of a chain (`user1`).
    elsif: BTreeSet<(u32, u64)>,
    /// Line and column of the construct a declaration stands for, when its keyword is not the
    /// start of the span (a procedure's `initial`, `always`).
    pos_override: Option<(u32, u32)>,
    pos: Option<crate::covergroup::Pos>,
    /// File of the definition (the first location resolved), for declarations with no span.
    pub(crate) file_hint: String,
    /// Records of the FSM tables (`PT_FSMTAB`).
    pub(crate) fsm_tab: String,
    /// `Coverage ignored for type X` warnings of toggle coverage: variable, line, column, type.
    pub(crate) toggle_warns: Vec<(String, u32, u32, &'static str)>,
    /// Source files read for the position of a block's `begin`: masked text and line starts.
    src: HashMap<String, Option<(String, Vec<usize>)>>,
}

fn key_of(kind: SiteKind, sp: SourceSpan, idx: u32) -> SiteKey {
    (kind, sp.start.buffer, sp.start.offset, idx)
}

impl CovGen {
    pub(crate) fn new(o: CodeCov, def: usize, module: &str) -> Self {
        CovGen {
            o,
            def: (def as u64) << 32,
            next: 1,
            recs: Vec::new(),
            sites: HashMap::new(),
            st: St::default(),
            next_handle: 0,
            lines: HashMap::new(),
            buffer_of_handle: HashMap::new(),
            if_cond: false,
            module: module.to_string(),
            elsif: BTreeSet::new(),
            pos_override: None,
            pos: None,
            file_hint: String::new(),
            fsm_tab: String::new(),
            toggle_warns: Vec::new(),
            src: HashMap::new(),
        }
    }

    /// Line and column of the first token of a declaration (`initial`, `function`, ...).
    pub(crate) fn pos_of(&mut self, d: &sv_lang::Design, sym: sv_lang::Symbol<'_>) -> (u32, u32) {
        self.pos
            .get_or_insert_with(|| crate::covergroup::Pos::new(d))
            .of(sym)
    }

    /// The point ids to count at a site.
    pub(crate) fn site(&self, kind: SiteKind, sp: SourceSpan, idx: u32) -> Option<&[u64]> {
        self.sites.get(&key_of(kind, sp, idx)).map(Vec::as_slice)
    }

    fn line_on(&self) -> bool {
        self.st.on && self.o.line
    }

    fn branch_on(&self) -> bool {
        self.st.on && self.o.branch
    }

    fn create_handle(&mut self, buffer: u32) {
        self.st.on = true;
        self.next_handle += 1;
        self.st.handle = self.next_handle;
        self.buffer_of_handle.insert(self.st.handle, buffer);
    }

    fn line_track(&mut self, d: &sv_lang::Design, sp: SourceSpan) {
        self.line_track_at(d, sp, None);
    }

    /// [`Self::line_track`] counting `line` instead of the line of `sp` when given.
    fn line_track_at(&mut self, d: &sv_lang::Design, sp: SourceSpan, line: Option<u32>) {
        if !(self.line_on() || self.branch_on()) || self.if_cond {
            return;
        }
        if self.buffer_of_handle.get(&self.st.handle) != Some(&sp.start.buffer) {
            return;
        }
        let line = match line {
            Some(l) => Some(l),
            None => d
                .session()
                .resolve_location(sp.start)
                .map(|l| l.line as u32),
        };
        if let Some(l) = line {
            self.lines.entry(self.st.handle).or_default().insert(l);
        }
    }

    /// The line of the `begin` keyword that opens the block whose first statement starts at `sp`
    /// (slang's block range starts at its first statement; Verilator's `AstBegin` has the line of
    /// the keyword).
    fn begin_line(&mut self, d: &sv_lang::Design, sp: SourceSpan) -> Option<u32> {
        let l = d.session().resolve_location(sp.start)?;
        let entry = self.src.entry(l.file.clone()).or_insert_with(|| {
            let text = std::fs::read_to_string(&l.file).ok()?;
            let masked = carc_front::src_text::mask_comments(&text);
            let mut starts = vec![0usize];
            for (i, b) in masked.bytes().enumerate() {
                if b == b'\n' {
                    starts.push(i + 1);
                }
            }
            Some((masked, starts))
        });
        let (text, starts) = entry.as_ref()?;
        let off = starts.get(l.line.checked_sub(1)?)? + l.column.checked_sub(1)?;
        let b = text.as_bytes();
        let mut e = off.min(b.len());
        let skip_ws = |mut e: usize| {
            while e > 0 && b[e - 1].is_ascii_whitespace() {
                e -= 1;
            }
            e
        };
        e = skip_ws(e);
        // `begin : name`
        let mut w = e;
        while w > 0 && carc_front::src_text::is_ident_byte(b[w - 1]) {
            w -= 1;
        }
        let mut cand = e;
        if w < e {
            let c = skip_ws(w);
            if c > 0 && b[c - 1] == b':' {
                cand = skip_ws(c - 1);
            }
        }
        let end = cand;
        let mut st = end;
        while st > 0 && carc_front::src_text::is_ident_byte(b[st - 1]) {
            st -= 1;
        }
        if &text[st..end] != "begin" {
            return None;
        }
        // 1-based line of `st`.
        Some(starts.partition_point(|&s| s <= st) as u32)
    }

    /// `V3Coverage::linesCov`: comma separated ranges of the lines of a handle.
    fn lines_cov(&self, st: St) -> String {
        let mut out = String::new();
        let Some(lines) = self.lines.get(&st.handle) else {
            return out;
        };
        let (mut first, mut last) = (0u32, 0u32);
        let flush = |out: &mut String, first: u32, last: u32| {
            if first == 0 {
                return;
            }
            if !out.is_empty() {
                out.push(',');
            }
            if first == last {
                out.push_str(&first.to_string());
            } else {
                out.push_str(&format!("{first}-{last}"));
            }
        };
        for &n in lines {
            if first == 0 {
                first = n;
                last = n;
            } else if n == last + 1 {
                last = n;
            } else {
                flush(&mut out, first, last);
                first = n;
                last = n;
            }
        }
        flush(&mut out, first, last);
        out
    }

    #[allow(clippy::too_many_arguments)]
    fn decl(
        &mut self,
        d: &sv_lang::Design,
        at: SourceSpan,
        col_off: u32,
        kind: &str,
        comment: &str,
        linescov: String,
        site: SiteKey,
    ) {
        let (file, line, col) = match d.session().resolve_location(at.start) {
            Some(l) => (
                carc_front::compile::display_name(&l.file),
                l.line as u32,
                l.column as u32,
            ),
            None => (String::new(), 0, 0),
        };
        let (line, col) = self.pos_override.unwrap_or((line, col));
        if self.file_hint.is_empty() {
            self.file_hint = file.clone();
        }
        let id = self.def | self.next;
        self.next += 1;
        self.recs.push(Rec {
            id,
            page: format!("v_{kind}/{}", self.module),
            file,
            line,
            col: col + col_off,
            comment: comment.to_string(),
            linescov,
            toggle: None,
            fsm: None,
            hier_suffix: String::new(),
        });
        self.sites.entry(site).or_default().push(id);
    }

    /// A `?:` arm point declared at the arm's own position.
    fn is_stop(s: Statement<'_>) -> bool {
        if s.kind() != SK::ExpressionStatement {
            return false;
        }
        s.expr().is_some_and(|e| {
            e.kind() == EK::Call
                && e.call_subroutine_name()
                    .is_some_and(|n| n == "$stop" || n == "$fatal")
        })
    }

    /// Walk one procedure (`initial`/`always*`/`final`) and declare its points.
    /// `at` is the position of the procedure's first token, `body` its statement.
    pub(crate) fn procedure(
        &mut self,
        d: &sv_lang::Design,
        pos: (u32, u32),
        body: Statement<'_>,
        site_kind: SiteKind,
    ) {
        let at = body.source_range();
        if self.file_hint.is_empty()
            && let Some(l) = d.session().resolve_location(at.start)
        {
            self.file_hint = carc_front::compile::display_name(&l.file);
        }
        if !self.o.line && !self.o.branch {
            return;
        }
        let saved = self.st;
        self.create_handle(at.start.buffer);
        self.stmt(d, body);
        if self.line_on() {
            self.lines.entry(self.st.handle).or_default().insert(pos.0);
            let lc = self.lines_cov(self.st);
            self.pos_override = Some(pos);
            self.decl(d, at, 0, "line", "block", lc, key_of(site_kind, at, 0));
            self.pos_override = None;
        }
        self.st = saved;
    }

    /// A variable declaration initialiser: Verilator turns `logic x = 0;` into an `initial` and
    /// counts it as a block of its own line (`visit(AstNodeProcedure)`).
    pub(crate) fn var_init(&mut self, d: &sv_lang::Design, init: SourceSpan) {
        if !self.o.line {
            return;
        }
        let Some(l) = d.session().resolve_location(init.start) else {
            return;
        };
        let mut set = BTreeSet::new();
        set.insert(l.line as u32);
        let handle = self.next_handle + 1;
        self.next_handle = handle;
        self.lines.insert(handle, set);
        let st = St { on: true, handle };
        let lc = self.lines_cov(st);
        self.decl(
            d,
            init,
            0,
            "line",
            "block",
            lc,
            key_of(SiteKind::VarInit, init, 0),
        );
    }

    /// Walk a continuous assignment's right-hand side for `?:` branch points.
    pub(crate) fn cont_assign(&mut self, d: &sv_lang::Design, rhs: Expression<'_>) {
        if !self.o.branch {
            return;
        }
        let saved = self.st;
        if self.file_hint.is_empty()
            && let Some(l) = d.session().resolve_location(rhs.source_range().start)
        {
            self.file_hint = carc_front::compile::display_name(&l.file);
        }
        self.create_handle(rhs.source_range().start.buffer);
        self.expr(d, rhs, true);
        self.st = saved;
    }

    fn stmt(&mut self, d: &sv_lang::Design, s: Statement<'_>) {
        let sp = s.source_range();

        match s.kind() {
            // An empty statement leaves no node in Verilator's tree, so no line.
            SK::Empty => {}
            SK::VariableDeclaration => {
                self.line_track(d, sp);
            }
            SK::List => {
                for c in s.as_sem_node().children() {
                    if let Some(c) = c.as_statement() {
                        self.stmt(d, c);
                    }
                }
            }
            SK::Conditional => self.conditional(d, s),
            SK::Case => self.case(d, s),
            SK::WhileLoop
            | SK::DoWhileLoop
            | SK::ForeverLoop
            | SK::ForLoop
            | SK::RepeatLoop
            | SK::ForeachLoop => self.looped(d, s),
            SK::Block => {
                if Self::is_stop(s) {
                    self.st.on = false;
                }
                // A `begin` block counts at the line of its keyword (`visit(AstBegin)`).
                let bl = if s.block_kind() == Some(sv_lang::StatementBlockKind::Sequential) {
                    self.begin_line(d, sp)
                } else {
                    None
                };
                for c in s.as_sem_node().children() {
                    if let Some(c) = c.as_statement() {
                        self.stmt(d, c);
                    } else if let Some(e) = c.as_expression() {
                        self.expr(d, e, false);
                    }
                }
                self.line_track_at(d, sp, bl);
            }
            _ => {
                if Self::is_stop(s) {
                    self.st.on = false;
                }
                self.generic(d, s.as_sem_node(), sp);
            }
        }
    }

    /// `visit(AstNode)`: children first, then the node's own line.
    fn generic(&mut self, d: &sv_lang::Design, n: SemNode<'_>, sp: SourceSpan) {
        for c in n.children() {
            if let Some(c) = c.as_statement() {
                self.stmt(d, c);
            } else if let Some(e) = c.as_expression() {
                self.expr(d, e, false);
            }
        }
        self.line_track(d, sp);
    }

    fn expr(&mut self, d: &sv_lang::Design, e: Expression<'_>, rhs_ok: bool) {
        let sp = e.source_range();
        if e.kind() == EK::ConditionalOp {
            self.cond_op(d, e, rhs_ok);
            return;
        }
        // Only an assignment's right-hand side (through selects) reaches the `?:` rules.
        let is_assign = e.kind() == EK::Assignment;
        let through = matches!(e.kind(), EK::ElementSelect | EK::RangeSelect) && rhs_ok;
        for (i, c) in e.operands().into_iter().enumerate() {
            let ok = if is_assign { i == 1 } else { through && i == 0 };
            self.expr(d, c, ok);
        }
        self.line_track(d, sp);
    }

    fn cond_op(&mut self, d: &sv_lang::Design, e: Expression<'_>, rhs_ok: bool) {
        let sp = e.source_range();
        let conds = e.conditions();
        let (Some(a), Some(b)) = (e.true_value(), e.false_value()) else {
            return;
        };
        let _ = conds;
        if self.branch_on() && rhs_ok {
            let last = self.st;
            self.create_handle(sp.start.buffer);
            self.expr(d, a, true);
            self.line_track(d, sp);
            let lc = self.lines_cov(self.st);
            self.decl(
                d,
                a.source_range(),
                0,
                "branch",
                "cond_then",
                lc,
                key_of(SiteKind::CondThen, sp, 0),
            );
            self.st = last;
            self.create_handle(sp.start.buffer);
            self.expr(d, b, true);
            let lc = self.lines_cov(self.st);
            self.decl(
                d,
                a.source_range(),
                1,
                "branch",
                "cond_else",
                lc,
                key_of(SiteKind::CondElse, sp, 0),
            );
            self.st = last;
        } else {
            // `visit(AstCond)` counts the node's own line and does not look inside.
            self.line_track(d, sp);
        }
    }

    fn conditional(&mut self, d: &sv_lang::Design, s: Statement<'_>) {
        let sp = s.source_range();
        let conds = s.conditions();
        let then = s.then_branch();
        let els = s.else_branch();
        let on = self.st.on;
        let key = (sp.start.buffer, sp.start.offset);
        if on {
            let then_nonempty = then.is_some_and(|t| t.kind() != SK::Empty);
            let elsif = then_nonempty && els.is_some_and(|e| e.kind() == SK::Conditional);
            if let Some(e) = els.filter(|_| elsif) {
                let es = e.source_range();
                self.elsif.insert((es.start.buffer, es.start.offset));
            }
            let marked = self.elsif.contains(&key);
            let first_elsif = !marked && elsif;
            let cont_elsif = marked && elsif;
            let final_elsif = marked && !elsif && els.is_some_and(|e| e.kind() != SK::Empty);
            let last = self.st;
            self.create_handle(sp.start.buffer);
            if let Some(t) = then {
                self.stmt(d, t);
            }
            self.line_track(d, sp);
            let if_state = self.st;
            self.st = last;
            self.create_handle(sp.start.buffer);
            if let Some(e) = els {
                self.stmt(d, e);
            }
            let else_state = self.st;
            self.st = last;
            let branch_on = |s: St, o: &CodeCov| s.on && o.branch;
            let line_on = |s: St, o: &CodeCov| s.on && o.line;
            if !(first_elsif || cont_elsif || final_elsif)
                && branch_on(if_state, &self.o)
                && branch_on(else_state, &self.o)
            {
                let lc = self.lines_cov(if_state);
                self.decl(
                    d,
                    sp,
                    0,
                    "branch",
                    "if",
                    lc,
                    key_of(SiteKind::IfThen, sp, 0),
                );
                let lc = self.lines_cov(else_state);
                self.decl(
                    d,
                    sp,
                    1,
                    "branch",
                    "else",
                    lc,
                    key_of(SiteKind::IfElse, sp, 0),
                );
            } else if first_elsif || cont_elsif {
                if line_on(if_state, &self.o) {
                    let lc = self.lines_cov(if_state);
                    self.decl(
                        d,
                        sp,
                        0,
                        "line",
                        "elsif",
                        lc,
                        key_of(SiteKind::IfThen, sp, 0),
                    );
                }
            } else {
                if line_on(if_state, &self.o) {
                    let lc = self.lines_cov(if_state);
                    self.decl(d, sp, 0, "line", "if", lc, key_of(SiteKind::IfThen, sp, 0));
                }
                if line_on(else_state, &self.o) {
                    let lc = self.lines_cov(else_state);
                    self.decl(
                        d,
                        sp,
                        1,
                        "line",
                        "else",
                        lc,
                        key_of(SiteKind::IfElse, sp, 0),
                    );
                }
            }
        }
        let was = std::mem::replace(&mut self.if_cond, true);
        for c in conds {
            self.expr(d, c.expr(), false);
        }
        self.if_cond = was;
    }

    fn case(&mut self, d: &sv_lang::Design, s: Statement<'_>) {
        let sp = s.source_range();
        if let Some(e) = s.expr() {
            self.expr(d, e, false);
        }
        let mut arms: Vec<(u32, SourceSpan, Option<Statement<'_>>)> = Vec::new();
        for (i, it) in s.case_items().into_iter().enumerate() {
            let at = it
                .expressions()
                .first()
                .map_or_else(|| it.stmt().source_range(), |e| e.source_range());
            arms.push((i as u32, at, Some(it.stmt())));
        }
        if let Some(df) = s.default_case() {
            arms.push((u32::MAX, df.source_range(), Some(df)));
        }
        for (idx, at, body) in arms {
            if !self.line_on() {
                continue;
            }
            let saved = self.st;
            self.create_handle(sp.start.buffer);
            if let Some(b) = body {
                self.stmt(d, b);
            }
            if self.line_on() {
                self.line_track(d, at);
                let lc = self.lines_cov(self.st);
                self.decl(
                    d,
                    at,
                    0,
                    "line",
                    "case",
                    lc,
                    key_of(SiteKind::CaseItem, sp, idx),
                );
            }
            self.st = saved;
        }
        self.line_track(d, sp);
    }

    fn looped(&mut self, d: &sv_lang::Design, s: Statement<'_>) {
        let sp = s.source_range();
        let saved = self.st;
        self.create_handle(sp.start.buffer);
        let body = s.body();
        for c in s.as_sem_node().children() {
            if let Some(c) = c.as_statement() {
                self.stmt(d, c);
            } else if let Some(e) = c.as_expression() {
                self.expr(d, e, false);
            }
        }
        if self.line_on()
            && let Some(b) = body
        {
            self.line_track(d, sp);
            let lc = self.lines_cov(self.st);
            self.decl(
                d,
                sp,
                0,
                "line",
                "block",
                lc,
                key_of(SiteKind::LoopEnd, b.source_range(), 0),
            );
        }
        self.st = saved;
        self.line_track(d, sp);
    }

    /// A user coverage point for the `cover` directive starting at `at`, named `label` (empty:
    /// unnamed, `cover`): page `v_user/<module>`, the label as the comment and as the last
    /// component of the hierarchy name (`V3Assert` `AstCover` -> `CoverDecl "user"`).
    pub(crate) fn user_point(&mut self, d: &sv_lang::Design, at: SourceSpan, label: &str) -> u64 {
        let (file, line, col) = match d.session().resolve_location(at.start) {
            Some(l) => (
                carc_front::compile::display_name(&l.file),
                l.line as u32,
                l.column as u32,
            ),
            None => (String::new(), 0, 0),
        };
        if self.file_hint.is_empty() {
            self.file_hint = file.clone();
        }
        let id = self.def | self.next;
        self.next += 1;
        self.recs.push(Rec {
            id,
            page: format!("v_user/{}", self.module),
            file,
            line,
            col,
            comment: if label.is_empty() { "cover" } else { label }.to_string(),
            linescov: String::new(),
            toggle: None,
            fsm: None,
            hier_suffix: label.to_string(),
        });
        id
    }

    /// The record text for the registration call, with the instance paths of the definition.
    pub(crate) fn registration(&self, hier_paths: &[String]) -> String {
        let hier = hier_paths.join(&HIER.to_string());
        let mut out = String::new();
        for r in &self.recs {
            let tog = r
                .toggle
                .map(|(b, e, rg)| format!("{b},{e},{}", u8::from(rg)))
                .unwrap_or_default();
            let [fv, ff, ft, fg] = r.fsm.as_ref().map(|f| f.0.clone()).unwrap_or_default();
            let fields = [
                r.id.to_string(),
                r.page.clone(),
                r.file.clone(),
                r.line.to_string(),
                r.col.to_string(),
                r.comment.clone(),
                r.linescov.clone(),
                fv,
                ff,
                ft,
                fg,
                if r.fsm.is_some() {
                    "0".to_string()
                } else {
                    u8::from(self.o.per_instance).to_string()
                },
                match (&r.fsm, r.hier_suffix.is_empty()) {
                    (Some(f), _) => f.1.clone(),
                    (None, true) => hier.clone(),
                    // A user point's hierarchy name ends with its label.
                    (None, false) => hier_paths
                        .iter()
                        .map(|p| format!("{p}.{}", r.hier_suffix))
                        .collect::<Vec<_>>()
                        .join(&HIER.to_string()),
                },
                tog,
            ];
            out.push_str(&fields.join(&FLD.to_string()));
            out.push(REC);
        }
        out
    }
}

impl Lower<'_, '_, '_, '_> {
    /// Count the points of a site (`V3Coverage` inserts a `CoverInc` at the end of the list).
    pub(crate) fn cov_site(&mut self, kind: SiteKind, sp: SourceSpan, idx: u32) {
        let Some(g) = &self.cx.cov else { return };
        let Some(ids) = g.site(kind, sp, idx) else {
            return;
        };
        let ids: Vec<u64> = ids.into();
        for id in ids {
            self.cov_hit(id);
        }
    }

    /// Does the site have points?
    pub(crate) fn cov_has_site(&self, kind: SiteKind, sp: SourceSpan, idx: u32) -> bool {
        self.cx
            .cov
            .as_ref()
            .is_some_and(|g| g.site(kind, sp, idx).is_some())
    }

    /// Declare the user point of a `cover` directive at `at` (the enclosing label, if any, names
    /// it) and return its id; `None` unless `--coverage-user`.
    pub(crate) fn cov_user_point(&mut self, at: SourceSpan) -> Option<u64> {
        if !self.cx.mode.coverage_user || !self.cx.cov.as_ref().is_some_and(|g| g.o.user) {
            return None;
        }
        let label = self.cover_label.take().unwrap_or_default();
        let d = self.cx.design;
        let g = self.cx.cov.as_mut()?;
        Some(g.user_point(d, at, &label))
    }

    /// Count one hit of point `id`.
    pub(crate) fn cov_hit_id(&mut self, id: u64) {
        self.cov_hit(id);
    }

    fn cov_hit(&mut self, id: u64) {
        let ty = self.b.types().bits(128, false, false);
        let mut c = ConstBits::zero(128);
        c.value[0] = id;
        let k = self.b.konst(ty, Const::Bits(c));
        let void = self.b.types().void();
        self.b.emit(
            void,
            Op::SysCall(
                SysFn::Cov {
                    op: carcilator_rt::covpts::op::PT_HIT,
                    text: String::new(),
                },
                vec![Arg::Val(k)],
            ),
        );
    }
}

/// Declare the points of a finished definition: a hidden variable whose initialiser registers
/// them with the runtime (so a point that never ran is still written, with a zero count).
pub(crate) fn finish(
    cx: &mut crate::expr::Cx<'_, '_>,
    types: &mut carc_ir::TypeTable,
    def: &mut carc_ir::Definition,
    me: usize,
    tree: &crate::defs::InstTree,
) {
    if cx.cov.as_ref().is_some_and(|g| g.o.toggle) {
        toggles(cx, types, def);
    }
    if cx.cov.as_ref().is_some_and(|g| g.o.fsm) {
        crate::fsmcov::finish_fsms(cx, types, def, me, tree);
    }
    crate::fsmcov::emit_toggle_warns(cx, me, tree);
    // Even with no point the run writes the (empty) file, as Verilator does with coverage on.
    let Some(g) = cx.cov.as_ref() else {
        return;
    };
    let mut hier = Vec::new();
    for i in 0..tree.def.len() {
        if tree.def[i] != me {
            continue;
        }
        let mut names = vec![tree.name[i].as_str()];
        let mut p = tree.parent[i];
        while let Some(q) = p {
            names.push(tree.name[q].as_str());
            p = tree.parent[q];
        }
        names.reverse();
        hier.push(format!("{}{}", cx.mode.model_prefix, names.join(".")));
    }
    let text = g.registration(&hier);
    let tab = g.fsm_tab.clone();
    let u1 = types.bits(1, false, false);
    let mut b = carc_ir::BodyBuilder::new(types);
    let void = b.types().void();
    if !tab.is_empty() {
        b.emit(
            void,
            Op::SysCall(
                SysFn::Cov {
                    op: carcilator_rt::covpts::op::PT_FSMTAB,
                    text: tab,
                },
                Vec::new(),
            ),
        );
    }
    b.emit(
        void,
        Op::SysCall(
            SysFn::Cov {
                op: carcilator_rt::covpts::op::PT_REG,
                text,
            },
            Vec::new(),
        ),
    );
    let z = b.konst(u1, Const::Bits(ConstBits::zero(1)));
    b.ret(Some(z));
    let body = def.bodies.push(b.finish());
    def.vars.push(carc_ir::Var {
        name: carc_ir::Symbol::new("__Vcov_reg"),
        ty: u1,
        kind: carc_ir::VarKind::Variable {
            lifetime: carc_ir::Lifetime::Static,
        },
        init: Some(body),
        attrs: carc_ir::VarAttrs::default(),
        loc: carc_ir::SrcLoc::NONE,
    });
}

/// Names of the types `toggleVarRecurse` skips with `COVERIGN` below `t`, in field order.
fn unsupported_toggle_types(t: &sv_lang::Type<'_>, out: &mut Vec<&'static str>) {
    let t = t.canonical();
    let mut push = |n: &'static str| {
        if !out.contains(&n) {
            out.push(n);
        }
    };
    if t.is_queue() {
        push("QUEUEDTYPE");
    } else if t.is_associative_array() {
        push(if t.associative_index_type().is_some() {
            "ASSOCARRAYDTYPE"
        } else {
            "WILDCARDARRAYDTYPE"
        });
    } else if t.is_unpacked_struct() {
        for f in t.fields() {
            if let Some(ft) = f.declared_type().or_else(|| f.value_type()) {
                unsupported_toggle_types(&ft, out);
            }
        }
    } else if t.is_unpacked_union() {
        if let Some(f) = t.fields().next()
            && let Some(ft) = f.declared_type().or_else(|| f.value_type())
        {
            unsupported_toggle_types(&ft, out);
        }
    } else if t.is_unpacked_array()
        && let Some(e) = t.element_type()
    {
        unsupported_toggle_types(&e, out);
    }
}

/// A toggle leaf: a packed vector of a variable (`V3Coverage::toggleVarRecurse`).
struct Leaf {
    comment: String,
    /// Bit offset in the variable.
    off: u32,
    width: u32,
    /// `(right, left, ranged)` of the vector's declared range.
    range: (i32, i32, bool),
}

fn leaves(t: &sv_lang::Type<'_>, off: u32, comment: &str, out: &mut Vec<Leaf>) {
    let t = t.canonical();
    if t.is_enum()
        && let Some(b) = t.enum_base()
    {
        leaves(&b, off, comment, out);
        return;
    }
    if t.is_packed_union() {
        if let Some(f) = t.fields().next()
            && let Some(ft) = f.declared_type().or_else(|| f.value_type())
        {
            leaves(&ft, off, &format!("{comment}.{}", f.name()), out);
        }
        return;
    }
    if t.is_packed_array()
        && let Some(e) = t.element_type()
    {
        let ec = e.canonical();
        let composite =
            ec.is_packed_array() || ec.is_enum() || ec.is_packed_union() || is_struct(&ec);
        let r = t.packed_array_range();
        if composite {
            let w = ec.bit_width() as u32;
            let (lo, hi) = (r.left.min(r.right), r.left.max(r.right));
            for idx in lo..=hi {
                let pos = if r.left >= r.right {
                    idx - r.right
                } else {
                    r.right - idx
                };
                leaves(&e, off + pos as u32 * w, &format!("{comment}[{idx}]"), out);
            }
            return;
        }
        out.push(Leaf {
            comment: comment.to_string(),
            off,
            width: t.bit_width() as u32,
            range: (r.right, r.left, true),
        });
        return;
    }
    if is_struct(&t) {
        for f in t.fields() {
            let Some(ft) = f.declared_type().or_else(|| f.value_type()) else {
                continue;
            };
            leaves(
                &ft,
                off + f.field_bit_offset() as u32,
                &format!("{comment}.{}", f.name()),
                out,
            );
        }
        return;
    }
    out.push(Leaf {
        comment: comment.to_string(),
        off,
        width: t.bit_width().max(1) as u32,
        range: (0, 0, false),
    });
}

fn is_struct(t: &sv_lang::Type<'_>) -> bool {
    t.is_integral()
        && !t.is_packed_array()
        && !t.is_enum()
        && !t.is_scalar()
        && !t.is_predefined_integer()
        && t.fields().next().is_some()
}

/// Is the type one `V3Coverage::varIgnoreToggle` accepts (`isBitLogic`): packed `bit`/`logic`
/// data, not the integer atoms (`int`, `integer`, `byte`, ...), reals or strings?
fn bit_logic(t: &sv_lang::Type<'_>) -> bool {
    let t = t.canonical();
    if t.is_floating() || t.is_string() || !t.is_integral() {
        return false;
    }
    if t.is_enum() {
        return t.enum_base().is_some_and(|b| bit_logic(&b));
    }
    !t.is_predefined_integer()
}

/// One comb process and a shadow variable per variable with toggle points: the process compares
/// the variable with the shadow, counts the changed bits and updates the shadow.
fn toggles(
    cx: &mut crate::expr::Cx<'_, '_>,
    types: &mut carc_ir::TypeTable,
    def: &mut carc_ir::Definition,
) {
    use carc_ir::{BodyBuilder, Place, ProcKind, Process, Sensitivity, WriteKind};
    let info = cx.info();
    let (max_w, under) = {
        let g = cx.cov.as_ref().expect("coverage generator");
        (g.o.max_width, g.o.underscore)
    };
    for vi in 0..info.var_syms.len() {
        let Some(sym) = info.var_syms[vi] else {
            continue;
        };
        let vid = carc_ir::id::<carc_ir::VarId>(vi);
        let Some(t) = sym.declared_type().or_else(|| sym.value_type()) else {
            continue;
        };
        let is_io = info.ports.contains(&vid);
        let name = def.vars[vid].name.as_str().to_string();
        let c = t.canonical();
        let ok = is_io
            || (!sym.variable_flags().contains(sv_lang::VariableFlags::CONST) && bit_logic(&t));
        // `toggleVarRecurse`: queues and associative arrays below an unpacked aggregate are not
        // covered and Verilator says so.
        if ok && !c.is_floating() && !c.is_string() && !c.is_integral() {
            let mut tys: Vec<&'static str> = Vec::new();
            unsupported_toggle_types(&t, &mut tys);
            if !tys.is_empty() {
                let (line, col) = {
                    let g = cx.cov.as_mut().expect("coverage generator");
                    g.pos_of(cx.design, sym)
                };
                let g = cx.cov.as_mut().expect("coverage generator");
                for ty in tys {
                    g.toggle_warns.push((name.clone(), line, col, ty));
                }
            }
        }
        if !ok
            || sym.variable_flags().contains(sv_lang::VariableFlags::CONST)
            || c.is_floating()
            || c.is_string()
            || !c.is_integral()
            || c.is_unpacked_array()
            || (!under && (name.starts_with('_') || name.contains("._")))
            || c.bit_width() as u32 > max_w
        {
            continue;
        }
        let mut ls = Vec::new();
        leaves(&t, 0, &name, &mut ls);
        if ls.is_empty() {
            continue;
        }
        let (line, col) = {
            let g = cx.cov.as_mut().expect("coverage generator");
            g.pos_of(cx.design, sym)
        };
        let file = cx
            .cov
            .as_ref()
            .map(|g| g.file_hint.clone())
            .unwrap_or_default();
        let ty = info.var_ty[vi];
        let old = carc_ir::id::<carc_ir::VarId>(def.vars.len());
        def.vars.push(carc_ir::Var {
            name: carc_ir::Symbol::new(&format!("__Vtogcov__{name}")),
            ty,
            kind: carc_ir::VarKind::Variable {
                lifetime: carc_ir::Lifetime::Static,
            },
            init: None,
            attrs: carc_ir::VarAttrs::default(),
            loc: carc_ir::SrcLoc::NONE,
        });
        let mut calls: Vec<(u64, u32, u32)> = Vec::new();
        {
            let g = cx.cov.as_mut().expect("coverage generator");
            for l in &ls {
                let id = g.def | g.next;
                g.next += 2 * u64::from(l.width);
                g.recs.push(Rec {
                    id,
                    page: format!("v_toggle/{}", g.module),
                    file: file.clone(),
                    line,
                    col,
                    comment: l.comment.clone(),
                    linescov: String::new(),
                    toggle: Some((i64::from(l.range.0), i64::from(l.range.1), l.range.2)),
                    fsm: None,
                    hier_suffix: String::new(),
                });
                calls.push((id, l.off, l.width));
            }
        }
        let b = BodyBuilder::new(types);
        let mut lw = crate::expr::Lower::new(cx, b);
        let new = lw.b.read(Place::Var(vid), ty);
        let prev = lw.b.read(Place::Var(old), ty);
        let u128t = lw.b.types().bits(128, false, false);
        let void = lw.b.types().void();
        for (id, off, width) in calls {
            let mut done = 0;
            while done < width {
                let w = (width - done).min(128);
                let lsb = lw.b.uint(32, u64::from(off + done));
                let n = lw.b.extract(new, lsb, w);
                let o = lw.b.extract(prev, lsb, w);
                let n = lw.fit(n, u128t);
                let o = lw.fit(o, u128t);
                let k = |lw: &mut crate::expr::Lower<'_, '_, '_, '_>, v: u128| {
                    let mut c = ConstBits::zero(128);
                    c.value[0] = v as u64;
                    c.value[1] = (v >> 64) as u64;
                    lw.b.konst(u128t, Const::Bits(c))
                };
                let idv = k(&mut lw, u128::from(id + 2 * u64::from(done)));
                let bits = k(&mut lw, u128::from(w));
                lw.b.emit(
                    void,
                    Op::SysCall(
                        SysFn::Cov {
                            op: carcilator_rt::covpts::op::PT_TOG,
                            text: String::new(),
                        },
                        vec![Arg::Val(idv), Arg::Val(n), Arg::Val(o), Arg::Val(bits)],
                    ),
                );
                done += w;
            }
        }
        lw.b.write(Place::Var(old), new, WriteKind::Blocking);
        lw.b.ret(None);
        let body = def.bodies.push(lw.b.finish());
        def.procs.push(Process {
            kind: ProcKind::AlwaysComb,
            sens: Sensitivity::Implicit,
            body,
            loc: carc_ir::SrcLoc::NONE,
        });
    }
}
