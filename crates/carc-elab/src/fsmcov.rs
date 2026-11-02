// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! FSM coverage (`--coverage-fsm`): finding the state machines of a definition and the state and
//! arc points that stand for them.
//!
//! Verilator (`V3FsmDetect.cpp`) matches a fixed set of shapes on its normalised tree: a clocked
//! `always` that commits a state register (optionally behind a reset `if`), a `case` (or `if`
//! chain) on the state that assigns constants to it, in the same block or in a combinational block
//! that computes the next state. It builds a graph (states, arcs from a state, from "any" for the
//! reset branch, from "default" for a `default:` item) and lowers it to a post-NBA comparison of
//! the previous and the new state (`V3FsmDetect.cpp:2057-2510`).
//!
//! Here the shapes are matched on the slang tree of each procedural block of a definition
//! ([`detect`]) and the graph is turned into the points and the lookup tables of the runtime
//! ([`Fsm::points`]); the counting itself is one comb process per FSM (`codecov::fsm_procs`) that
//! reports the sampled state to the runtime, which counts the entry into a state and the arc taken
//! (`carcilator_rt::covpts::Registry::fsm_hit`).
//!
//! Departures from Verilator:
//! * the previous state is the value at the last report, not the value when the clocked block
//!   started, so a state that changes twice between two reports counts once;
//! * Verilator reads the normalised tree (`if (!x) A else B` is already `if (x) B else A`, constants
//!   folded, `begin` blocks flattened); the same facts are recomputed from the slang tree here.

#[allow(unused_imports)]
use std::fmt::Write as _;
use sv_lang::{Expression, SourceSpan, Statement, Symbol};
use sv_lang_kinds::{ExpressionKind as EK, StatementKind as SK, SymbolKind as YK};

/// `--coverage-fsm-expand` / `fsm_state_expand`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Expand {
    #[default]
    Default,
    Auto,
    AutoExpand,
    Full,
}

/// Where an arc starts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum From {
    State(u128),
    /// The `if (rst)` branch (`ANY`).
    Reset,
    /// A `default:` item.
    Default,
}

#[derive(Clone, Debug)]
pub(crate) struct Edge {
    pub from: From,
    pub to: u128,
}

/// A warning of the detection (`COVERIGN`, `FSMMULTI`).
#[derive(Clone, Debug)]
pub(crate) struct Warn {
    pub code: &'static str,
    pub msg: String,
    pub at: Pos,
    /// `candidateConflictContext`: the location of the first candidate and the name of its state
    /// variable.
    pub other: Option<(Pos, String)>,
}

/// Where Verilator's node for a warning sits: a keyword (`case`, `if`), a token (a constant, a
/// name), the operator of an assignment (after its left side) or the `?` of a conditional (after
/// its condition).
#[derive(Clone, Copy, Debug)]
pub(crate) enum Pos {
    Kw(SourceSpan),
    Tok(SourceSpan),
    AssignOp(SourceSpan),
    CondOp(SourceSpan),
    /// A name at a known line and column of a file (an instance).
    Abs(u32, u32),
}

/// One detected state machine.
#[derive(Clone, Debug)]
pub(crate) struct Fsm {
    /// The state variable's name in the definition and its symbol.
    pub name: String,
    pub sym: sv_lang::SymbolId,
    pub width: u32,
    /// The statement the points are attached to (`case` / `if`).
    pub anchor: SourceSpan,
    pub states: Vec<(String, u128)>,
    pub edges: Vec<Edge>,
    pub expand: Expand,
}

/// A point to declare.
#[derive(Clone, Debug)]
pub(crate) struct Pt {
    pub state: bool,
    pub from: String,
    pub to: String,
    pub artificial: bool,
    /// State point: its value. Arc point: `(from, to)` values.
    pub value: u128,
    pub from_value: u128,
}

/// Attributes of a state variable (`/*verilator fsm_state*/` and friends).
#[derive(Clone, Copy, Debug, Default)]
pub struct VarAttr {
    pub state: bool,
    pub arc_incl_cond: bool,
    pub expand: Expand,
}

/// An instance of a module marked by `fsm_register_wrapper`, as the detector needs it.
pub(crate) struct Cell<'a> {
    pub desc: carc_front::fsm_spec::Wrapper,
    /// The line and column of the instance name.
    pub at: (u32, u32),
    /// Port name to the expression connected to it.
    pub conns: Vec<(String, Expression<'a>)>,
    /// Parameter name to its value in this instance.
    pub params: Vec<(String, Option<u128>)>,
    /// The edge events of the wrapper's own blocks: (signal name, negedge).
    pub events: Vec<(String, bool)>,
}

/// A marked variable: module, variable, attributes.
#[derive(Clone, Debug)]
pub struct AttrEntry {
    pub module: String,
    pub var: String,
    pub attr: VarAttr,
}

/// Name, width and signedness of a state variable.
type Resolve = dyn Fn(Symbol<'_>) -> Option<(String, u32, bool)>;

pub(crate) struct Opts<'a> {
    pub attr: &'a dyn Fn(&str) -> VarAttr,
    pub resolve: &'a Resolve,
}

type St<'a> = Statement<'a>;
type Ex<'a> = Expression<'a>;

/// The statements of `s` as a list: blocks and lists are flattened, empties dropped.
fn flat<'a>(s: St<'a>, out: &mut Vec<St<'a>>) {
    let s = unbad_stmt(s);
    match s.kind() {
        SK::List | SK::Block => {
            if s.kind() == SK::Block
                && s.block_kind() != Some(sv_lang::StatementBlockKind::Sequential)
            {
                out.push(s);
                return;
            }
            for c in s.as_sem_node().children_with_invalid() {
                if let Some(c) = c.as_statement() {
                    flat(c, out);
                }
            }
        }
        SK::Empty | SK::VariableDeclaration => {}
        _ => out.push(s),
    }
}

fn stmts<'a>(s: St<'a>) -> Vec<St<'a>> {
    let mut v = Vec::new();
    flat(s, &mut v);
    v
}

fn first<'a>(s: Option<St<'a>>) -> Option<St<'a>> {
    stmts(s?).into_iter().next()
}

/// A statement slang could not fully bind stands for its child.
fn unbad_stmt<'a>(mut s: St<'a>) -> St<'a> {
    while s.kind() == SK::Invalid {
        match s.invalid_child() {
            Some(c) => s = c,
            None => break,
        }
    }
    s
}

/// An expression slang could not bind (an implicit conversion to an enum it refuses, which
/// Verilator only warns about) stands for its child.
fn unbad<'a>(mut e: Ex<'a>) -> Ex<'a> {
    while e.kind() == EK::Invalid {
        match e.invalid_child() {
            Some(c) => e = c,
            None => break,
        }
    }
    e
}

/// Strip the implicit conversions slang adds around an expression, and the `x + 0` that
/// Verilator's constant folding removes.
fn strip<'a>(e: Ex<'a>) -> Ex<'a> {
    let mut e = unbad(e);
    loop {
        if e.kind() == EK::Conversion
            && let Some(o) = e.conversion_operand()
        {
            e = unbad(o);
            continue;
        }
        if e.kind() == EK::BinaryOp
            && e.binary_op() == Some(sv_lang::BinaryOp::Add)
            && let (Some(l), Some(r)) = (e.left(), e.right())
        {
            if konst(r).is_some_and(|k| k.0 == 0) {
                e = l;
                continue;
            }
            if konst(l).is_some_and(|k| k.0 == 0) {
                e = r;
                continue;
            }
        }
        return e;
    }
}

/// The variable a plain reference names.
fn var_ref<'a>(e: Ex<'a>) -> Option<Symbol<'a>> {
    let e = strip(e);
    if e.kind() != EK::NamedValue {
        return None;
    }
    let s = e.referenced_symbol()?;
    matches!(s.kind(), YK::Variable | YK::Net | YK::FormalArgument).then_some(s)
}

/// A folded constant: value and width.
fn konst(e: Ex<'_>) -> Option<(u128, u32, bool)> {
    let e = unbad(e);
    let cv = e.constant_value()?;
    let sv = cv.as_integer()?;
    if sv.has_unknown() || sv.bit_width() > 128 {
        return None;
    }
    let mut v = 0u128;
    for (i, b) in sv.bits().iter().enumerate() {
        if b.logic_t_value() == 1 {
            v |= 1u128 << i;
        }
    }
    Some((v, sv.bit_width(), sv.is_signed()))
}

fn mask(v: u128, w: u32) -> u128 {
    if w >= 128 { v } else { v & ((1u128 << w) - 1) }
}

/// `V3Number::ascii(true, true)` of a state value: `2'h1`.
pub(crate) fn const_text(v: u128, w: u32, signed: bool) -> String {
    format!("{w}'{}h{v:x}", if signed { "s" } else { "" })
}

/// `constValueStatus`.
enum KStatus {
    Ok(u128),
    NotConst,
    Xz,
}

fn konst_status(e: Ex<'_>) -> KStatus {
    if let Some((v, _, _)) = konst(e) {
        return KStatus::Ok(v);
    }
    match e
        .constant_value()
        .and_then(|c| c.as_integer().map(|i| i.has_unknown()))
    {
        Some(true) => KStatus::Xz,
        _ => KStatus::NotConst,
    }
}

/// The `?` of a conditional expression.
fn cond_op_pos(e: Ex<'_>) -> Pos {
    match e.conditions().first() {
        Some(c) => Pos::CondOp(c.expr().source_range()),
        None => Pos::Tok(e.source_range()),
    }
}

/// `x = CONST` / `x <= CONST` on a plain variable: `(statement expression, rhs)`.
fn assign_parts<'a>(s: St<'a>) -> Option<(Ex<'a>, Ex<'a>)> {
    if s.kind() != SK::ExpressionStatement {
        return None;
    }
    let e = unbad(s.expr()?);
    if e.kind() != EK::Assignment || e.is_compound_assignment() == Some(true) {
        return None;
    }
    let r = e.right().or_else(|| {
        // An implicit conversion slang refused (to an enum) leaves the right side invalid.
        e.children_with_invalid()
            .get(1)
            .and_then(|n| n.as_expression())
    })?;
    Some((e.left()?, unbad(r)))
}

/// One clocked or combinational procedure.
struct Proc<'a> {
    kind: PKind,
    /// A plain `always` with an event control that is not a combinational sensitivity list.
    plain_event: bool,
    /// Statements of the body, without the event control.
    body: Vec<St<'a>>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PKind {
    /// `always @(posedge ...)`, `always_ff`.
    Edge,
    /// `always_comb`, `always @*`, `always @(a or b)`.
    Comb,
    Other,
}

struct Reg {
    state: SymId,
    next: SymId,
    reset_arcs: Vec<(u128, Pos)>,
    incl_cond: bool,
    has_reset: bool,
}

type SymId = usize;

struct Ctx<'a, 'o> {
    o: &'o Opts<'o>,
    procs: Vec<Proc<'a>>,
    regs: Vec<Reg>,
    fsms: Vec<(SymId, Fsm)>,
    warns: Vec<Warn>,
    paired: Vec<(SymId, Pos)>,
    cont_aliases: Vec<(SymId, SymId, Ex<'a>, u128)>,
    cont_ambiguous: Vec<SymId>,
    syms: Vec<Symbol<'a>>,
    ids: std::collections::HashMap<sv_lang::SymbolId, usize>,
}

#[derive(PartialEq, Eq)]
enum ResetStatus {
    Empty,
    None,
    Single,
    Multi,
}

/// Detect the FSMs of the procedural blocks of one definition body.
pub(crate) fn detect<'a>(
    procs: &[(Symbol<'a>, Statement<'a>)],
    conts: &[Expression<'a>],
    cells: &[Cell<'a>],
    o: &Opts<'_>,
) -> (Vec<Fsm>, Vec<Warn>) {
    let mut cx = Ctx {
        o,
        procs: Vec::new(),
        regs: Vec::new(),
        fsms: Vec::new(),
        warns: Vec::new(),
        paired: Vec::new(),
        cont_aliases: Vec::new(),
        cont_ambiguous: Vec::new(),
        syms: Vec::new(),
        ids: Default::default(),
    };
    for (sym, body) in procs {
        cx.add_proc(*sym, *body);
    }
    // Continuous aliases `assign x = (state == K)` hold at any point of any block.
    for a in conts {
        let (Some(l), Some(r)) = (a.left(), a.right()) else {
            continue;
        };
        let Some(lv) = var_ref(l) else { continue };
        let lid = cx.sym(lv);
        let Some((sv, k, val)) = cx.pure_cmp(r) else {
            continue;
        };
        let mut amb = std::mem::take(&mut cx.cont_ambiguous);
        let mut out = std::mem::take(&mut cx.cont_aliases);
        add_alias(&mut out, &mut amb, lid, sv, k, val);
        cx.cont_aliases = out;
        cx.cont_ambiguous = amb;
    }
    cx.run(cells);
    (cx.fsms.into_iter().map(|(_, f)| f).collect(), cx.warns)
}

impl<'a> Ctx<'a, '_> {
    fn add_proc(&mut self, sym: Symbol<'a>, body: St<'a>) {
        use sv_lang::ProceduralBlockKind as P;
        let body = unbad_stmt(body);
        let pk = sym.procedural_block_procedure_kind();
        let mut plain_event = false;
        let (kind, inner) = match pk {
            P::Initial | P::Final => return,
            P::AlwaysComb => (PKind::Comb, body),
            P::AlwaysLatch => (PKind::Other, body),
            P::Always | P::AlwaysFF => {
                if body.kind() == SK::Timed
                    && let (Some(tc), Some(inner)) = (body.timing_control(), body.body())
                {
                    use sv_lang_kinds::TimingControlKind as TK;
                    let mut edge = false;
                    let mut other = false;
                    let mut stack = vec![tc];
                    while let Some(t) = stack.pop() {
                        match t.kind() {
                            TK::ImplicitEvent => {}
                            TK::EventList => {
                                for c in t.children() {
                                    if let Some(c) = c.as_timing_control() {
                                        stack.push(c);
                                    }
                                }
                            }
                            TK::SignalEvent => {
                                if t.edge() == sv_lang::EdgeKind::None {
                                    other = false;
                                } else {
                                    edge = true;
                                }
                            }
                            _ => other = true,
                        }
                    }
                    plain_event = pk == P::Always && (edge || other);
                    let k = if edge {
                        PKind::Edge
                    } else if other {
                        PKind::Other
                    } else {
                        PKind::Comb
                    };
                    (k, inner)
                } else {
                    (PKind::Other, body)
                }
            }
        };
        self.procs.push(Proc {
            kind,
            plain_event,
            body: stmts(inner),
        });
    }

    fn sym(&mut self, s: Symbol<'a>) -> SymId {
        let key = s.id();
        if let Some(&i) = self.ids.get(&key) {
            return i;
        }
        self.syms.push(s);
        self.ids.insert(key, self.syms.len() - 1);
        self.syms.len() - 1
    }

    fn run(&mut self, cells: &[Cell<'a>]) {
        // Register candidates first, then the one-block FSMs, then the paired combinational ones.
        for i in 0..self.procs.len() {
            if self.procs[i].kind != PKind::Edge {
                continue;
            }
            if let Some(reg) = self.match_register(i)
                && !self.regs.iter().any(|r| r.state == reg.state)
            {
                self.regs.push(reg);
            }
        }
        for c in cells {
            if let Some(reg) = self.match_cell(c) {
                self.regs.push(reg);
            }
        }
        for i in 0..self.procs.len() {
            if self.procs[i].kind == PKind::Edge {
                self.one_block(i);
            }
        }
        for i in 0..self.procs.len() {
            if self.procs[i].kind == PKind::Comb {
                self.combo(i);
            }
        }
        for i in 0..self.procs.len() {
            if self.procs[i].plain_event {
                self.warn_noncombo(i);
            }
        }
    }

    /// `warnUnsupportedComboAlways`: a `case` on a register's state or next-state variable in a
    /// plain event-controlled `always`.
    fn warn_noncombo(&mut self, pi: usize) {
        let body = self.procs[pi].body.clone();
        for (idx, s) in body.iter().enumerate() {
            if s.kind() != SK::Case {
                continue;
            }
            let Some(sel) = s.expr().and_then(var_ref) else {
                continue;
            };
            let selid = self.sym(sel);
            let mut warn = false;
            for ri in 0..self.regs.len() {
                let (rs, rn, ric) = (
                    self.regs[ri].state,
                    self.regs[ri].next,
                    self.regs[ri].incl_cond,
                );
                let (m_next, m_state) = (selid == rn, selid == rs);
                if !m_next && !m_state {
                    continue;
                }
                if m_next && !self.canonical_default(&body, idx, rs, rn) {
                    continue;
                }
                if self.case_supported(*s, rn, ric).is_some() {
                    warn = true;
                    break;
                }
            }
            if warn {
                self.warns.push(Warn {
                    code: "COVERIGN",
                    msg: "Ignoring unsupported: FSM coverage on non-clocked always blocks requires a combinational sensitivity list or always_comb".into(),
                    at: Pos::Kw(s.source_range()),
                    other: None,
                });
                break;
            }
        }
    }

    fn is_simple_reset(&self, c: Ex<'a>) -> bool {
        var_ref(c).is_some()
    }

    /// `ifp->condp()` of a conditional (single condition, no pattern).
    fn cond_of(s: St<'a>) -> Option<Ex<'a>> {
        let c = s.conditions();
        (c.len() == 1).then(|| c[0].expr())
    }

    /// `directConstStateAssignNode`: `var <= CONST`.
    fn const_assign(&mut self, s: St<'a>) -> Option<(SymId, u128, Pos)> {
        let (l, r) = assign_parts(s)?;
        let v = var_ref(strip_sel(l))?;
        let (val, _, _) = konst(r)?;
        let id = self.sym(v);
        Some((id, val, Pos::AssignOp(l.source_range())))
    }

    fn collect_reset(
        &mut self,
        then: &[St<'a>],
        arcs: &mut Vec<(u128, Pos)>,
    ) -> (ResetStatus, Option<SymId>) {
        let mut state = None;
        if then.is_empty() {
            return (ResetStatus::Empty, None);
        }
        for s in then {
            let Some((id, val, sp)) = self.const_assign(*s) else {
                return (ResetStatus::None, state);
            };
            if state.is_none() {
                state = Some(id);
            }
            if state != Some(id) {
                return (ResetStatus::None, state);
            }
            if !arcs.is_empty() {
                self.warns.push(Warn {
                    code: "COVERIGN",
                    msg: "Ignoring unsupported: FSM coverage on reset branches with multiple assignments to the state variable".into(),
                    at: sp,
                    other: None,
                });
                arcs.clear();
                return (ResetStatus::Multi, state);
            }
            arcs.push((val, sp));
        }
        (ResetStatus::Single, state)
    }

    /// `matchFsmWrapperCell`: a register wrapper instance is a register whose next state is
    /// the variable on its `d` port and whose state is the variable on its `q` port.
    fn match_cell(&mut self, c: &Cell<'a>) -> Option<Reg> {
        let at = Pos::Abs(c.at.0, c.at.1);
        let conn = |name: &str| -> Option<Ex<'a>> {
            c.conns.iter().find(|(n, _)| n == name).map(|(_, e)| *e)
        };
        let simple = |e: Option<Ex<'a>>| -> Option<Symbol<'a>> {
            let e = strip(e?);
            // An output connection is an assignment of the port to the variable.
            if e.kind() == EK::Assignment {
                return var_ref(e.left()?);
            }
            // `x[W-1:0]` of the whole variable is `x` once Verilator's folding has run.
            if e.kind() == EK::RangeSelect
                && let (Some(v), Some(l), Some(r)) = (
                    e.operands().first().and_then(|o| var_ref(*o)),
                    e.range_left().and_then(konst),
                    e.range_right().and_then(konst),
                )
                && let Some(t) = v.declared_type().or_else(|| v.value_type())
                && u128::from(t.canonical().bit_width() as u32) == l.0.max(r.0) - l.0.min(r.0) + 1
                && l.0.min(r.0) == 0
            {
                return Some(v);
            }
            var_ref(e)
        };
        let reject = |cx: &mut Self, why: &str| -> Option<Reg> {
            cx.warn(format!("Ignoring unsupported: {why}"), at);
            None
        };
        let (next, state) = (simple(conn(&c.desc.d)), simple(conn(&c.desc.q)));
        let (Some(next), Some(state)) = (next, state) else {
            return reject(
                self,
                "fsm_register_wrapper d and q connections must be simple variables",
            );
        };
        if simple(conn(&c.desc.clock)).is_none() {
            return reject(
                self,
                "fsm_register_wrapper instance requires a simple clock connection",
            );
        }
        let reset = (!c.desc.reset.is_empty())
            .then(|| simple(conn(&c.desc.reset)))
            .flatten();
        // The polarity comes from the wrapper's own event control on the reset port.
        let polarity = c
            .events
            .iter()
            .any(|(n, _)| *n == c.desc.reset)
            .then_some(true);
        let value = (!c.desc.reset_value.is_empty())
            .then(|| {
                c.params
                    .iter()
                    .find(|(n, _)| *n == c.desc.reset_value)
                    .and_then(|(_, v)| *v)
            })
            .flatten();
        let mut arcs = Vec::new();
        let mut has_reset = false;
        if reset.is_some() && polarity.is_some() && value.is_some() {
            arcs.push((value.unwrap_or(0), at));
            has_reset = true;
        } else if !c.desc.reset.is_empty() || !c.desc.reset_value.is_empty() {
            let why = if c.desc.reset.is_empty() {
                "reset port is not configured"
            } else if reset.is_none() {
                "reset connection is missing or not a simple variable"
            } else if polarity.is_none() {
                "reset polarity could not be inferred from the wrapper"
            } else if c.desc.reset_value.is_empty() {
                "reset_value parameter is not configured"
            } else {
                "reset_value parameter is missing or not static"
            };
            self.warn(
                format!("Ignoring unsupported: fsm_register_wrapper reset arcs require both reset polarity and static reset value; {why}"),
                at,
            );
        }
        let state_id = self.sym(state);
        let next_id = self.sym(next);
        let a = (self.o.attr)(self.syms[state_id].name());
        Some(Reg {
            state: state_id,
            next: next_id,
            reset_arcs: arcs,
            incl_cond: a.arc_incl_cond,
            has_reset,
        })
    }

    /// `matchRegisterAlways`.
    fn match_register(&mut self, pi: usize) -> Option<Reg> {
        let body = self.procs[pi].body.clone();
        let [node] = body.as_slice() else {
            return None;
        };
        let node = *node;
        let mut arcs = Vec::new();
        let (state, next, has_reset);
        if node.kind() == SK::Conditional {
            let els = node.else_branch()?;
            let c = Self::cond_of(node)?;
            if !self.is_simple_reset(c) {
                return None;
            }
            let then = node.then_branch().map(stmts).unwrap_or_default();
            let (st, rs) = self.collect_reset(&then, &mut arcs);
            let mut reset_state = rs;
            let empty = st == ResetStatus::Empty;
            if empty {
                arcs.clear();
            } else if st == ResetStatus::None {
                arcs.clear();
                let (id, v, sp) = self.const_assign(*then.first()?)?;
                reset_state = Some(id);
                arcs.push((v, sp));
            } else if st == ResetStatus::Multi {
                arcs.clear();
            }
            let e = stmts(els);
            let (l, r) = assign_parts(*e.first()?)?;
            let sl = var_ref(strip_sel(l))?;
            let sr = var_ref(r)?;
            state = self.sym(sl);
            next = self.sym(sr);
            if !empty && reset_state != Some(state) {
                return None;
            }
            has_reset = true;
        } else if let Some((l, r)) = assign_parts(node) {
            let sl = var_ref(strip_sel(l))?;
            let r = strip(r);
            if r.kind() == EK::ConditionalOp {
                // `state <= rst ? CONST : next`
                let (tv, ev) = (r.true_value()?, r.false_value()?);
                let c = r.conditions().first().map(|c| c.expr())?;
                let sr = var_ref(ev)?;
                let (val, _, _) = konst(tv)?;
                if !self.is_simple_reset(c) {
                    // the reset condition only has to exist for `hasResetCond`
                }
                state = self.sym(sl);
                next = self.sym(sr);
                arcs.push((val, Pos::AssignOp(l.source_range())));
                has_reset = var_ref(c).is_some();
            } else {
                let sr = var_ref(r)?;
                state = self.sym(sl);
                next = self.sym(sr);
                has_reset = false;
            }
        } else {
            return None;
        }
        let name = self.syms[state].name().to_string();
        let a = (self.o.attr)(&name);
        Some(Reg {
            state,
            next,
            reset_arcs: arcs,
            incl_cond: a.arc_incl_cond,
            has_reset,
        })
    }

    fn one_block(&mut self, pi: usize) {
        let body = self.procs[pi].body.clone();
        // Candidate case statements: the `else` of a leading reset `if`, then every top-level case.
        let mut cands: Vec<(St<'a>, Option<Ex<'a>>)> = Vec::new();
        if let Some(f) = body.first()
            && f.kind() == SK::Conditional
            && let Some(els) = f.else_branch()
        {
            let es = stmts(els);
            if let Some(c) = es.first()
                && c.kind() == SK::Case
            {
                let rc = Self::cond_of(*f).filter(|c| self.is_simple_reset(*c));
                cands.push((*c, rc));
            }
        }
        for s in &body {
            if s.kind() == SK::Case {
                cands.push((*s, None));
            }
        }
        let mut first_state: Option<(SymId, Pos)> = None;
        for (casep, rc) in cands {
            let Some(sel) = casep.expr().and_then(var_ref) else {
                continue;
            };
            let vscp = self.sym(sel);
            match first_state {
                None => {
                    first_state = Some((vscp, Pos::Kw(casep.source_range())));
                    let reg = self.one_block_reg(&body, vscp, rc);
                    self.process_case(casep, vscp, &reg);
                }
                Some((fv, fsp)) if fv != vscp => self.warns.push(Warn {
                    code: "FSMMULTI",
                    msg: "FSM coverage: multiple enum-typed case statements found in the same always block. Only the first candidate will be instrumented.".into(),
                    at: Pos::Kw(casep.source_range()),
                    other: Some((fsp, self.syms[fv].name().to_string())),
                }),
                Some((_, fsp)) => self.warns.push(Warn {
                    code: "COVERIGN",
                    msg: "Ignoring unsupported: FSM coverage on multiple supported case statements found in the same always block. Only the first candidate will be instrumented.".into(),
                    at: Pos::Kw(casep.source_range()),
                    other: Some((fsp, self.syms[vscp].name().to_string())),
                }),
            }
        }
        if first_state.is_some() {
            return;
        }
        // If chains: the `else if` of a leading reset `if`, then every top-level `if`.
        let mut icands: Vec<(St<'a>, Option<Ex<'a>>)> = Vec::new();
        if let Some(f) = body.first()
            && f.kind() == SK::Conditional
            && let Some(els) = f.else_branch()
            && let Some(c) = first(Some(els))
            && c.kind() == SK::Conditional
        {
            let rc = Self::cond_of(*f).filter(|c| self.is_simple_reset(*c));
            icands.push((c, rc));
        }
        for s in &body {
            if s.kind() == SK::Conditional {
                icands.push((*s, None));
            }
        }
        for (ifp, rc) in icands {
            let aliases = self.local_aliases(&body, ifp);
            let Some(chain) = self.collect_chain(ifp, &aliases) else {
                continue;
            };
            let vscp = chain.var;
            if !self.chain_supported(&chain, vscp) {
                continue;
            }
            match first_state {
                None => {
                    first_state = Some((vscp, Pos::Kw(chain.span)));
                    let reg = self.one_block_reg(&body, vscp, rc);
                    self.process_chain(&chain, vscp, &reg);
                }
                Some((fv, fsp)) if fv != vscp => self.warns.push(Warn {
                    code: "FSMMULTI",
                    msg: "FSM coverage: multiple enum-typed transition candidates found in the same always block. Only the first candidate will be instrumented.".into(),
                    at: Pos::Kw(chain.span),
                    other: Some((fsp, self.syms[fv].name().to_string())),
                }),
                Some((_, fsp)) => self.warns.push(Warn {
                    code: "COVERIGN",
                    msg: "Ignoring unsupported: FSM coverage on multiple supported transition candidates found in the same always block. Only the first candidate will be instrumented.".into(),
                    at: Pos::Kw(chain.span),
                    other: Some((fsp, self.syms[vscp].name().to_string())),
                }),
            }
        }
    }

    /// `buildOneBlockCandidate`.
    fn one_block_reg(&mut self, body: &[St<'a>], vscp: SymId, rc: Option<Ex<'a>>) -> Reg {
        let name = self.syms[vscp].name().to_string();
        let a = (self.o.attr)(&name);
        let mut reg = Reg {
            state: vscp,
            next: vscp,
            reset_arcs: Vec::new(),
            incl_cond: a.arc_incl_cond,
            has_reset: rc.and_then(var_ref).is_some(),
        };
        if let Some(f) = body.first()
            && f.kind() == SK::Conditional
            && reg.has_reset
        {
            let then = f.then_branch().map(stmts).unwrap_or_default();
            let mut arcs = Vec::new();
            let (st, rs) = self.collect_reset(&then, &mut arcs);
            match st {
                ResetStatus::Empty | ResetStatus::Multi => {}
                ResetStatus::None => {
                    if let Some(t) = then.first()
                        && let Some((id, v, sp)) = self.const_assign(*t)
                        && id == vscp
                    {
                        reg.reset_arcs.push((v, sp));
                    }
                }
                ResetStatus::Single => {
                    if rs == Some(vscp) {
                        reg.reset_arcs = arcs;
                    }
                }
            }
        }
        reg
    }

    fn combo(&mut self, pi: usize) {
        let body = self.procs[pi].body.clone();
        let mut first: Option<(SymId, Pos)> = None;
        for (idx, s) in body.iter().enumerate() {
            if s.kind() != SK::Case {
                continue;
            }
            let Some(sel) = s.expr().and_then(var_ref) else {
                continue;
            };
            let selid = self.sym(sel);
            let mut matched: Option<(usize, Pos)> = None;
            for ri in 0..self.regs.len() {
                let (rs, rn, ric) = (
                    self.regs[ri].state,
                    self.regs[ri].next,
                    self.regs[ri].incl_cond,
                );
                if selid == rn {
                    if !self.canonical_default(&body, idx, rs, rn) {
                        continue;
                    }
                } else if selid != rs {
                    continue;
                }
                if let Some(pos) = self.case_supported(*s, rn, ric) {
                    matched = Some((ri, pos));
                }
            }
            let Some((ri, warn_at)) = matched else {
                continue;
            };
            let (rstate, rnext) = (self.regs[ri].state, self.regs[ri].next);
            match first {
                None => {
                    if let Some((_, fsp)) = self.paired.iter().find(|(v, _)| *v == rstate) {
                        let fsp = *fsp;
                        let nm = self.syms[rstate].name().to_string();
                        self.warns.push(Warn {
                            code: "FSMMULTI",
                            msg: "FSM coverage: multiple supported transition candidates found for the same FSM in combinational always blocks. Only the first candidate will be instrumented.".into(),
                            at: warn_at,
                            other: Some((fsp, nm)),
                        });
                        continue;
                    }
                    self.paired.push((rstate, warn_at));
                    first = Some((rstate, warn_at));
                    let reg = Reg {
                        state: rstate,
                        next: rnext,
                        reset_arcs: self.regs[ri].reset_arcs.clone(),
                        incl_cond: self.regs[ri].incl_cond,
                        has_reset: self.regs[ri].has_reset,
                    };
                    self.process_case(*s, rnext, &reg);
                }
                Some((fv, fsp)) => {
                    let nm = self.syms[fv].name().to_string();
                    if rstate != fv {
                        self.warns.push(Warn {
                            code: "FSMMULTI",
                            msg: "FSM coverage: multiple supported transition candidates found in the same combinational always block. Only the first candidate will be instrumented.".into(),
                            at: warn_at,
                            other: Some((fsp, nm)),
                        });
                    } else {
                        self.warns.push(Warn {
                            code: "COVERIGN",
                            msg: "Ignoring unsupported: FSM coverage on multiple supported case statements found in the same combinational always block. Only the first candidate will be instrumented.".into(),
                            at: warn_at,
                            other: Some((fsp, nm)),
                        });
                    }
                }
            }
        }
        self.combo_chains(&body, first);
    }

    fn combo_chains(&mut self, body: &[St<'a>], mut first: Option<(SymId, Pos)>) {
        if first.is_some() {
            return;
        }
        for (idx, s) in body.iter().enumerate() {
            if s.kind() != SK::Conditional {
                continue;
            }
            let aliases = self.local_aliases(body, *s);
            let Some(chain) = self.collect_chain(*s, &aliases) else {
                continue;
            };
            let mut matched: Option<usize> = None;
            for ri in 0..self.regs.len() {
                let (rs, rn) = (self.regs[ri].state, self.regs[ri].next);
                if chain.var == rn {
                    if !self.canonical_default(body, idx, rs, rn) {
                        continue;
                    }
                } else if chain.var != rs {
                    continue;
                }
                if self.chain_supported(&chain, rn) {
                    matched = Some(ri);
                }
            }
            let Some(ri) = matched else { continue };
            let (rstate, rnext) = (self.regs[ri].state, self.regs[ri].next);
            let warn_at = Pos::Kw(chain.span);
            match first {
                None => {
                    if let Some((_, fsp)) = self.paired.iter().find(|(v, _)| *v == rstate) {
                        let fsp = *fsp;
                        let nm = self.syms[rstate].name().to_string();
                        self.warns.push(Warn {
                            code: "FSMMULTI",
                            msg: "FSM coverage: multiple supported transition candidates found for the same FSM in combinational always blocks. Only the first candidate will be instrumented.".into(),
                            at: warn_at,
                            other: Some((fsp, nm)),
                        });
                        continue;
                    }
                    self.paired.push((rstate, warn_at));
                    first = Some((rstate, warn_at));
                    let reg = Reg {
                        state: rstate,
                        next: rnext,
                        reset_arcs: self.regs[ri].reset_arcs.clone(),
                        incl_cond: self.regs[ri].incl_cond,
                        has_reset: self.regs[ri].has_reset,
                    };
                    self.process_chain(&chain, rnext, &reg);
                }
                Some((fv, fsp)) => {
                    let nm = self.syms[fv].name().to_string();
                    if rstate != fv {
                        self.warns.push(Warn {
                            code: "FSMMULTI",
                            msg: "FSM coverage: multiple supported transition candidates found in the same combinational always block. Only the first candidate will be instrumented.".into(),
                            at: warn_at,
                            other: Some((fsp, nm)),
                        });
                    } else {
                        self.warns.push(Warn {
                            code: "COVERIGN",
                            msg: "Ignoring unsupported: FSM coverage on multiple supported if-chain statements found in the same combinational always block. Only the first candidate will be instrumented.".into(),
                            at: warn_at,
                            other: Some((fsp, nm)),
                        });
                    }
                }
            }
        }
    }

    /// `pureStateComparisonNoAlias`: `var == CONST` (either order).
    fn pure_cmp(&mut self, e: Ex<'a>) -> Option<(SymId, Ex<'a>, u128)> {
        let e = strip(e);
        if e.kind() != EK::BinaryOp || e.binary_op() != Some(sv_lang::BinaryOp::Equality) {
            return None;
        }
        let (l, r) = (e.left()?, e.right()?);
        let (v, k) = if let Some(v) = var_ref(l) {
            (v, r)
        } else {
            (var_ref(strip_sel(r))?, l)
        };
        let (val, _, _) = konst(k)?;
        Some((self.sym(v), k, val))
    }

    /// Procedural aliases `x = (state == K)` before `limit`, plus the continuous ones.
    fn local_aliases(
        &mut self,
        body: &[St<'a>],
        limit: St<'a>,
    ) -> Vec<(SymId, SymId, Ex<'a>, u128)> {
        let mut out: Vec<(SymId, SymId, Ex<'a>, u128)> = self.cont_aliases.clone();
        let mut ambiguous: Vec<SymId> = self.cont_ambiguous.clone();
        for s in body {
            if s.source_range().start == limit.source_range().start {
                break;
            }
            let Some((l, r)) = assign_parts(*s) else {
                continue;
            };
            let Some(lv) = var_ref(l) else { continue };
            let lid = self.sym(lv);
            let Some((sv, k, val)) = self.pure_cmp(r) else {
                continue;
            };
            add_alias(&mut out, &mut ambiguous, lid, sv, k, val);
        }
        out.retain(|a| !ambiguous.contains(&a.0));
        out
    }

    /// `resolveIfPredicate`.
    fn resolve_pred(
        &mut self,
        e: Ex<'a>,
        aliases: &[(SymId, SymId, Ex<'a>, u128)],
    ) -> Option<(SymId, Ex<'a>, u128, bool)> {
        let mut terms: Vec<Ex<'a>> = Vec::new();
        let mut pending = vec![strip(e)];
        while let Some(n) = pending.pop() {
            if n.kind() == EK::BinaryOp
                && matches!(
                    n.binary_op(),
                    Some(sv_lang::BinaryOp::LogicalAnd | sv_lang::BinaryOp::BinaryAnd)
                )
                && let (Some(l), Some(r)) = (n.left(), n.right())
            {
                pending.push(strip(r));
                pending.push(strip(l));
            } else {
                terms.push(n);
            }
        }
        let mut found: Option<(SymId, Ex<'a>, u128)> = None;
        let mut guard = false;
        for t in terms {
            let cmp = self.pure_cmp(t).or_else(|| {
                let v = var_ref(t)?;
                let id = self.sym(v);
                aliases.iter().find(|a| a.0 == id).map(|a| (a.1, a.2, a.3))
            });
            if let Some(c) = cmp {
                if found.is_some() {
                    return None;
                }
                found = Some(c);
                continue;
            }
            let bad = match t.kind() {
                EK::BinaryOp => matches!(
                    t.binary_op(),
                    Some(sv_lang::BinaryOp::LogicalOr | sv_lang::BinaryOp::BinaryOr)
                ),
                EK::UnaryOp => matches!(
                    t.unary_op(),
                    Some(
                        sv_lang::UnaryOp::BitwiseAnd
                            | sv_lang::UnaryOp::BitwiseOr
                            | sv_lang::UnaryOp::BitwiseXor
                    )
                ),
                _ => false,
            };
            if bad {
                return None;
            }
            guard = true;
        }
        let (v, k, val) = found?;
        Some((v, k, val, guard))
    }

    /// `collectIfChain`.
    fn collect_chain(
        &mut self,
        ifp: St<'a>,
        aliases: &[(SymId, SymId, Ex<'a>, u128)],
    ) -> Option<Chain<'a>> {
        let mut var: Option<SymId> = None;
        let mut seen: Vec<u128> = Vec::new();
        let mut branches = Vec::new();
        let mut cur = ifp;
        loop {
            // `if (c) x = A; else x = B;` is already `x = c ? A : B` in Verilator's tree.
            if self.foldable_if(cur) {
                if branches.is_empty() {
                    return None;
                }
                break;
            }
            let c = Self::cond_of(cur)?;
            let (v, k, val, guard) = self.resolve_pred(c, aliases)?;
            if var.is_some_and(|x| x != v) {
                return None;
            }
            if seen.contains(&val) {
                return None;
            }
            seen.push(val);
            var = Some(v);
            branches.push(Branch {
                span: cur.source_range(),
                value: k,
                body: cur.then_branch(),
                guard,
            });
            let Some(e) = first(cur.else_branch()) else {
                break;
            };
            if e.kind() == SK::Conditional {
                cur = e;
                continue;
            }
            break;
        }
        let var = var?;
        (branches.len() >= 2).then(|| Chain {
            span: ifp.source_range(),
            var,
            branches,
        })
    }

    /// An `if` whose two legs each assign (one statement) the same variable: `V3Const` turns it
    /// into one assignment of a conditional expression.
    fn foldable_if(&mut self, s: St<'a>) -> bool {
        if s.kind() != SK::Conditional {
            return false;
        }
        let (Some(t), Some(e)) = (s.then_branch(), s.else_branch()) else {
            return false;
        };
        let (tl, el) = (stmts(t), stmts(e));
        let ([t], [e]) = (tl.as_slice(), el.as_slice()) else {
            return false;
        };
        let (Some((tlhs, _)), Some((elhs, _))) = (assign_parts(*t), assign_parts(*e)) else {
            return false;
        };
        let (Some(tv), Some(ev)) = (var_ref(tlhs), var_ref(elhs)) else {
            return false;
        };
        self.sym(tv) == self.sym(ev)
    }

    /// `ifChainSupportedTransitionNode`: every branch assigns a constant (or a ternary of two).
    fn chain_supported(&mut self, chain: &Chain<'a>, var: SymId) -> bool {
        chain.branches.iter().all(|b| {
            if let Some((_, r)) = self.direct_assign(b.body, var) {
                konst(r).is_some()
                    || self.cond_const(b.body, var).is_some()
                    || self.if_const(b.body, var).is_some()
            } else {
                self.if_const(b.body, var).is_some()
            }
        })
    }

    /// `hasCanonicalNextStateDefaultBeforeCase`.
    fn canonical_default(
        &mut self,
        body: &[St<'a>],
        target: usize,
        state: SymId,
        next: SymId,
    ) -> bool {
        let mut saw = false;
        for s in &body[..target] {
            let Some((l, r)) = assign_parts(*s) else {
                continue;
            };
            let Some(lv) = var_ref(l) else { continue };
            if self.sym(lv) != next {
                continue;
            }
            if saw {
                let nn = format!("'{}'", self.syms[next].name());
                let sn = format!("'{}'", self.syms[state].name());
                self.warns.push(Warn {
                    code: "COVERIGN",
                    msg: format!("Ignoring unsupported: FSM coverage on case({nn}) when the canonical {nn} = {sn} default is overwritten before the case statement"),
                    at: Pos::AssignOp(l.source_range()),
                    other: None,
                });
                return false;
            }
            let ok = var_ref(r).map(|rv| self.sym(rv)) == Some(state);
            if !ok {
                return false;
            }
            saw = true;
        }
        saw
    }

    /// `directStateAssign`: the first statement of `s` is an assignment to `var`.
    fn direct_assign(&mut self, s: Option<St<'a>>, var: SymId) -> Option<(St<'a>, Ex<'a>)> {
        let f = first(s)?;
        let (l, r) = assign_parts(f)?;
        let lv = var_ref(l)?;
        (self.sym(lv) == var).then_some((f, r))
    }

    fn cond_const(&mut self, s: Option<St<'a>>, var: SymId) -> Option<(u128, u128)> {
        let (_, r) = self.direct_assign(s, var)?;
        let r = strip(r);
        if r.kind() != EK::ConditionalOp {
            return None;
        }
        let (t, e) = (konst(r.true_value()?)?, konst(r.false_value()?)?);
        Some((t.0, e.0))
    }

    /// `ifStateConstAssign`.
    fn if_const(&mut self, s: Option<St<'a>>, var: SymId) -> Option<(u128, u128)> {
        let list = stmts(s?);
        let f = *list.first()?;
        if f.kind() != SK::Conditional {
            return None;
        }
        let els = f.else_branch()?;
        let tl = f.then_branch().map(stmts).unwrap_or_default();
        let el = stmts(els);
        let (t, e) = (tl.first()?, el.first()?);
        let (tv, tval, _) = self.const_assign(*t)?;
        let (ev, eval, _) = self.const_assign(*e)?;
        if tv == var && ev == var {
            return Some((tval, eval));
        }
        if tv != ev {
            return None;
        }
        let follow = list.get(1)?;
        let (l, r) = assign_parts(*follow)?;
        let lv = self.sym(var_ref(l)?);
        let rv = self.sym(var_ref(r)?);
        (lv == var && rv == tv).then_some((tval, eval))
    }

    /// `caseItemSupportedArcNode` for one item body: the node a warning would name.
    fn item_supported(
        &mut self,
        body: Option<St<'a>>,
        var: SymId,
        is_default: bool,
        incl: bool,
    ) -> Option<Pos> {
        if is_default && !incl {
            return None;
        }
        if let Some((st, r)) = self.direct_assign(body, var) {
            let lhs = assign_parts(st).map(|(l, _)| l.source_range());
            if konst(r).is_some() || self.cond_const(body, var).is_some() {
                return lhs.map(Pos::AssignOp);
            }
        }
        if self.if_const(body, var).is_some() {
            return first(body).map(|f| Pos::Kw(f.source_range()));
        }
        None
    }

    fn case_supported(&mut self, c: St<'a>, var: SymId, incl: bool) -> Option<Pos> {
        for it in c.case_items() {
            if let Some(p) = self.item_supported(Some(it.stmt()), var, false, incl) {
                return Some(p);
            }
        }
        if let Some(d) = c.default_case() {
            return self.item_supported(Some(d), var, true, incl);
        }
        None
    }

    // ---- processing a case into a graph ----

    fn process_case(&mut self, casep: St<'a>, assign: SymId, reg: &Reg) {
        let mut items: Vec<ItemSpec<'a>> = Vec::new();
        for it in casep.case_items() {
            items.push(ItemSpec {
                at: Pos::Kw(it.stmt().source_range()),
                conds: it.expressions(),
                body: Some(it.stmt()),
                is_default: false,
                guard: false,
            });
        }
        if let Some(d) = casep.default_case() {
            items.push(ItemSpec {
                at: Pos::Kw(d.source_range()),
                conds: Vec::new(),
                body: Some(d),
                is_default: true,
                guard: false,
            });
        }
        self.process_items(casep.source_range(), items, assign, reg, false);
    }

    fn process_chain(&mut self, chain: &Chain<'a>, assign: SymId, reg: &Reg) {
        let items = chain
            .branches
            .iter()
            .map(|b| ItemSpec {
                at: Pos::Kw(b.span),
                conds: vec![b.value],
                body: b.body,
                is_default: false,
                guard: b.guard,
            })
            .collect();
        self.process_items(chain.span, items, assign, reg, true);
    }

    fn warn(&mut self, msg: String, at: Pos) {
        self.warns.push(Warn {
            code: "COVERIGN",
            msg,
            at,
            other: None,
        });
    }

    fn process_items(
        &mut self,
        anchor: SourceSpan,
        items: Vec<ItemSpec<'a>>,
        assign: SymId,
        reg: &Reg,
        chain: bool,
    ) {
        let state_sym = self.syms[reg.state];
        let name = state_sym.name().to_string();
        let attr = (self.o.attr)(&name);
        let Some((_, width, signed)) = (self.o.resolve)(state_sym) else {
            return;
        };
        let norm = |v: u128| mask(v, width);
        // `FsmStateValue::warnText`: decimal up to 32 bits, else the sized hex.
        let text = |v: u128, w: u32| {
            if w <= 32 {
                v.to_string()
            } else {
                const_text(v, w, false)
            }
        };
        // State space: (label, value, label came from a parameter).
        let mut space: Vec<(String, u128, bool)> = Vec::new();
        let mut enum_backed = false;
        if let Some(t) = state_sym.declared_type().or_else(|| state_sym.value_type()) {
            let t = t.canonical();
            if t.is_enum() {
                enum_backed = true;
                for m in t.enum_members() {
                    if let Some(cv) = m.constant_value()
                        && let Some(sv) = cv.as_integer()
                        && !sv.has_unknown()
                    {
                        let mut v = 0u128;
                        for (i, b) in sv.bits().iter().enumerate() {
                            if b.logic_t_value() == 1 && i < 128 {
                                v |= 1u128 << i;
                            }
                        }
                        space.push((m.name().to_string(), v, false));
                    }
                }
                if space.len() < 2 {
                    return;
                }
            }
        }
        if !enum_backed {
            // `addValueToStateSpace`
            let add_value = |cx: &mut Self,
                             space: &mut Vec<(String, u128, bool)>,
                             at: Pos,
                             v: u128,
                             e: Ex<'a>|
             -> bool {
                let v = norm(v);
                let (lab, from_param) = match strip(e).referenced_symbol() {
                    Some(s) if s.kind() == YK::Parameter => (s.name().to_string(), true),
                    _ => (const_text(v, width, signed), false),
                };
                if let Some(x) = space.iter_mut().find(|(_, sv, _)| *sv == v) {
                    if x.0 != lab && x.2 && from_param {
                        let msg = format!(
                            "Ignoring unsupported: FSM coverage on non-enum state variable '{name}' with multiple labels for the same value {}: {} and {}",
                            text(v, width),
                            x.0,
                            lab
                        );
                        cx.warn(msg, at);
                        return false;
                    }
                    if !x.2 && from_param {
                        x.0 = lab;
                        x.2 = true;
                    }
                } else {
                    space.push((lab, v, from_param));
                }
                true
            };
            // `addExprToStateSpace`
            let add_expr = |cx: &mut Self,
                            space: &mut Vec<(String, u128, bool)>,
                            e: Ex<'a>|
             -> bool {
                match konst_status(e) {
                    KStatus::Ok(v) => add_value(cx, space, Pos::Tok(e.source_range()), v, e),
                    KStatus::Xz => {
                        cx.warn(
                            format!("Ignoring unsupported: FSM coverage on non-enum state variable '{name}' with X/Z state encoding values"),
                            Pos::Tok(e.source_range()),
                        );
                        false
                    }
                    KStatus::NotConst => false,
                }
            };
            for (v, at) in &reg.reset_arcs {
                let v = norm(*v);
                if !space.iter().any(|(_, sv, _)| *sv == v) {
                    let _ = at;
                    space.push((const_text(v, width, signed), v, false));
                }
            }
            for it in &items {
                if !it.is_default {
                    for e in &it.conds {
                        if !add_expr(self, &mut space, *e) {
                            return;
                        }
                    }
                }
                // The target of a direct assignment (`collectStateSpace`).
                if let Some((_, r)) = self.direct_assign(it.body, assign) {
                    let rs = strip(r);
                    let both = rs.kind() == EK::ConditionalOp
                        && self.cond_const(it.body, assign).is_some();
                    if both {
                        for e in [rs.true_value(), rs.false_value()].into_iter().flatten() {
                            if !add_expr(self, &mut space, e) {
                                return;
                            }
                        }
                    } else {
                        match konst_status(r) {
                            KStatus::Ok(v) => {
                                if !add_value(self, &mut space, Pos::Tok(r.source_range()), v, r) {
                                    return;
                                }
                            }
                            _ => {
                                let at = if rs.kind() == EK::ConditionalOp {
                                    cond_op_pos(rs)
                                } else {
                                    Pos::Tok(r.source_range())
                                };
                                self.warn(
                                    format!("Ignoring unsupported: FSM coverage on non-enum state variable '{name}' with non-constant target state values"),
                                    at,
                                );
                                return;
                            }
                        }
                    }
                }
            }
            if space.len() < 2 {
                return;
            }
        }
        let find =
            |space: &[(String, u128, bool)], v: u128| space.iter().any(|(_, sv, _)| *sv == norm(v));
        // `validateKnownStateValue`
        let known = |cx: &mut Self,
                     space: &[(String, u128, bool)],
                     at: Pos,
                     v: u128,
                     w: u32,
                     role: &str|
         -> bool {
            if find(space, v) {
                return true;
            }
            let msg = if enum_backed {
                let r = if role == "source" {
                    "case item value"
                } else {
                    "assigned value"
                };
                format!(
                    "Ignoring unsupported: FSM coverage on enum state variable '{name}': {r} {} is not present in the declared enum",
                    text(v, w)
                )
            } else {
                format!(
                    "Ignoring unsupported: FSM coverage on non-enum state variable '{name}': {role} value {} is not present in the inferred state space",
                    text(v, w)
                )
            };
            cx.warn(msg, at);
            false
        };
        // Graph.
        let mut edges: Vec<Edge> = Vec::new();
        for (v, at) in &reg.reset_arcs {
            if known(self, &space, *at, *v, width, "target") {
                edges.push(Edge {
                    from: From::Reset,
                    to: norm(*v),
                });
            }
        }
        'items: for ItemSpec {
            conds,
            body,
            is_default,
            guard: _,
            at: item_at,
        } in items
        {
            let mut froms: Vec<From> = Vec::new();
            if is_default {
                if !reg.incl_cond && !attr.arc_incl_cond {
                    continue;
                }
                froms.push(From::Default);
            } else {
                for c in conds {
                    let Some((v, w, _)) = konst(c) else { continue };
                    let at = if chain {
                        item_at
                    } else {
                        Pos::Tok(c.source_range())
                    };
                    if !known(self, &space, at, v, w, "source") {
                        if chain {
                            break 'items;
                        }
                        continue 'items;
                    }
                    froms.push(From::State(norm(v)));
                }
                if froms.is_empty() {
                    continue;
                }
            }
            let mut tos: Vec<u128> = Vec::new();
            if let Some((st, r)) = self.direct_assign(body, assign)
                && let Some((v, w, _)) = konst(r)
            {
                let at = assign_parts(st).map_or(item_at, |(l, _)| Pos::AssignOp(l.source_range()));
                if !known(self, &space, at, v, w, "target") {
                    continue;
                }
                tos.push(norm(v));
            } else if let Some((t, e)) = self
                .cond_const(body, assign)
                .or_else(|| self.if_const(body, assign))
            {
                let at = match first(body) {
                    Some(f) if f.kind() == SK::Conditional => Pos::Kw(f.source_range()),
                    Some(f) => {
                        assign_parts(f).map_or(item_at, |(l, _)| Pos::AssignOp(l.source_range()))
                    }
                    None => item_at,
                };
                if !known(self, &space, at, t, width, "target")
                    || !known(self, &space, at, e, width, "target")
                {
                    continue;
                }
                tos.push(norm(t));
                tos.push(norm(e));
            } else {
                continue;
            }
            for to in tos {
                for f in &froms {
                    edges.push(Edge { from: *f, to });
                }
            }
        }
        let expand = attr.expand;
        // First graph for a state variable wins; later cases add their arcs.
        if let Some((_, f)) = self.fsms.iter_mut().find(|(s, _)| *s == reg.state) {
            f.edges.extend(edges);
            return;
        }
        let fsm = Fsm {
            name,
            sym: state_sym.id(),
            width,
            anchor,
            states: space
                .iter()
                .map(|(l, v, _)| (l.clone(), norm(*v)))
                .collect(),
            edges,
            expand,
        };
        self.fsms.push((reg.state, fsm));
    }
}

struct ItemSpec<'a> {
    /// Where a warning about the item as a whole sits (an if-chain branch's `if`).
    at: Pos,
    conds: Vec<Ex<'a>>,
    body: Option<St<'a>>,
    is_default: bool,
    /// An if-chain branch whose condition had extra guard terms.
    #[allow(dead_code)]
    guard: bool,
}

struct Branch<'a> {
    /// The branch's `if`.
    span: SourceSpan,
    value: Ex<'a>,
    body: Option<St<'a>>,
    guard: bool,
}

/// An `if (state == A) ... else if (state == B) ...` chain.
struct Chain<'a> {
    span: SourceSpan,
    var: SymId,
    branches: Vec<Branch<'a>>,
}

fn add_alias<'a>(
    out: &mut Vec<(SymId, SymId, Ex<'a>, u128)>,
    ambiguous: &mut Vec<SymId>,
    alias: SymId,
    state: SymId,
    k: Ex<'a>,
    val: u128,
) {
    if ambiguous.contains(&alias) {
        return;
    }
    if let Some(i) = out.iter().position(|a| a.0 == alias) {
        if out[i].1 == state && out[i].3 == val {
            return;
        }
        out.remove(i);
        ambiguous.push(alias);
        return;
    }
    out.push((alias, state, k, val));
}

/// `lhs` of an assignment with selects removed (`baseFromp`).
fn strip_sel<'a>(mut e: Ex<'a>) -> Ex<'a> {
    loop {
        match e.kind() {
            EK::ElementSelect | EK::RangeSelect | EK::MemberAccess => match e.operands().first() {
                Some(o) => e = *o,
                None => return e,
            },
            _ => return e,
        }
    }
}

impl Fsm {
    /// The points of the FSM, in declaration order, and the arc/state lookup (`FsmCoverIncBuilder`).
    pub(crate) fn points(&self, default_expand: Expand, max_arcs: i64) -> Result<Vec<Pt>, String> {
        let expand = if self.expand != Expand::Default {
            self.expand
        } else if default_expand != Expand::Default {
            default_expand
        } else {
            Expand::Auto
        };
        let n = self.states.len();
        let label = |v: u128| -> String {
            self.states
                .iter()
                .find(|(_, sv)| *sv == v)
                .map(|(l, _)| l.clone())
                .unwrap_or_else(|| bits_label(v, self.width))
        };
        let in_edges = |to: u128| self.edges.iter().filter(move |e| e.to == to);
        let out_edges = |from: u128| {
            self.edges
                .iter()
                .filter(move |e| e.from == From::State(from))
        };
        let width = self.width;
        let complete = width < 64 && n as u128 == 1u128 << width;
        // Arc count check (`getArcCountWithExpansion`).
        let reset_out = self.edges.iter().filter(|e| e.from == From::Reset).count();
        let default_out = self
            .edges
            .iter()
            .filter(|e| e.from == From::Default)
            .count();
        let has_default = self.edges.iter().any(|e| e.from == From::Default) || false;
        let _ = has_default;
        let count: Option<u128> = match expand {
            Expand::Auto | Expand::Default => {
                let mut c = self.edges.len() as i128;
                // The default vertex always exists in the graph; its edges are subtracted and
                // re-added for every state with no out edge.
                c -= default_out as i128;
                for (_, v) in &self.states {
                    if out_edges(*v).next().is_none() {
                        c += default_out as i128;
                    }
                }
                // The reset vertex always exists.
                c += n as i128 - reset_out as i128;
                Some(c.max(0) as u128)
            }
            Expand::AutoExpand => Some((n * n - n) as u128),
            Expand::Full => (width < 32).then(|| {
                let c = 1u128 << width;
                c * c - c
            }),
        };
        match count {
            Some(c) if max_arcs >= 0 && c <= max_arcs as u128 => {}
            Some(c) => {
                return Err(format!(
                    "Exceeded size of --coverage-fsm-max-arcs {max_arcs} with: {c}"
                ));
            }
            None => {
                return Err(format!(
                    "Exceeded size of --coverage-fsm-max-arcs {max_arcs} with: {}",
                    u64::MAX
                ));
            }
        }
        let expand_all = expand != Expand::Auto;
        let reset_targets: Vec<u128> = self
            .edges
            .iter()
            .filter(|e| e.from == From::Reset)
            .map(|e| e.to)
            .collect();
        let default_targets: Vec<u128> = self
            .edges
            .iter()
            .filter(|e| e.from == From::Default)
            .map(|e| e.to)
            .collect();
        let full = expand == Expand::Full;
        let undefined: Vec<u128> = if full && !complete {
            (0..1u128 << width)
                .filter(|v| !self.states.iter().any(|(_, sv)| sv == v))
                .collect()
        } else {
            Vec::new()
        };
        let mut pts: Vec<Pt> = Vec::new();
        let arc = |pts: &mut Vec<Pt>, from: u128, fl: String, to: u128, tl: String, art: bool| {
            pts.push(Pt {
                state: false,
                from: fl,
                to: tl,
                artificial: art,
                value: to,
                from_value: from,
            });
        };
        // `buildExpandedTransitionHandler`
        let expanded =
            |pts: &mut Vec<Pt>, to: u128, tl: &str, consider_undefs: bool, only_terminal: bool| {
                let mut handled: Vec<u128> = Vec::new();
                for e in in_edges(to) {
                    if let From::State(f) = e.from {
                        if handled.contains(&f) {
                            continue;
                        }
                        handled.push(f);
                        if f != to {
                            arc(pts, f, label(f), to, tl.to_string(), false);
                        }
                    }
                }
                for (fl, f) in &self.states {
                    if handled.contains(f) {
                        continue;
                    }
                    if *f != to && (!only_terminal || out_edges(*f).next().is_none()) {
                        arc(pts, *f, fl.clone(), to, tl.to_string(), true);
                    }
                }
                if !complete && consider_undefs {
                    for u in &undefined {
                        let l = bits_label(*u, width);
                        if l != tl {
                            arc(pts, *u, l, to, tl.to_string(), true);
                        }
                    }
                }
            };
        for (sl, sv) in &self.states {
            pts.push(Pt {
                state: true,
                from: String::new(),
                to: sl.clone(),
                artificial: false,
                value: *sv,
                from_value: 0,
            });
            let reset_t = expand_all || reset_targets.contains(sv);
            let default_t = !reset_t && default_targets.contains(sv);
            if reset_t || default_t {
                expanded(&mut pts, *sv, sl, full, default_t);
            } else {
                for e in in_edges(*sv) {
                    if let From::State(f) = e.from
                        && f != *sv
                    {
                        arc(&mut pts, f, label(f), *sv, sl.clone(), false);
                    }
                }
            }
        }
        for u in &undefined {
            let l = bits_label(*u, width);
            pts.push(Pt {
                state: true,
                from: String::new(),
                to: l.clone(),
                artificial: false,
                value: *u,
                from_value: 0,
            });
            expanded(&mut pts, *u, &l, true, false);
        }
        Ok(pts)
    }
}

/// `quadToBitStirngLabel`: `3'b110`.
fn bits_label(v: u128, w: u32) -> String {
    let mut s = format!("{w}'b");
    for i in (0..w).rev() {
        s.push(if (v >> i) & 1 == 1 { '1' } else { '0' });
    }
    s
}

/// Declare the FSM points of a finished definition, their per-instance tables and the process
/// that reports each state variable to the runtime.
pub(crate) fn finish_fsms(
    cx: &mut crate::expr::Cx<'_, '_>,
    types: &mut carc_ir::TypeTable,
    def: &mut carc_ir::Definition,
    me: usize,
    tree: &crate::defs::InstTree,
) {
    use crate::defs::Item;
    use carc_ir::{
        Arg, BodyBuilder, Const, ConstBits, Idx, Op, Place, ProcKind, Process, Sensitivity, SysFn,
        WriteKind,
    };
    use carcilator_rt::covpts::{FLD, REC};
    let info = cx.info();
    let procs: Vec<(Symbol<'_>, Statement<'_>)> = info
        .items
        .iter()
        .filter_map(|it| match it {
            Item::Proc(s) => s.body().map(|b| (*s, b)),
            _ => None,
        })
        .collect();
    let (attrs, module) = {
        let g = cx.cov.as_ref().expect("coverage generator");
        (g.o.fsm_attrs, g.module.clone())
    };
    let attr = |name: &str| -> VarAttr {
        // Several comments may mark one variable; their attributes add up.
        let mut a = VarAttr::default();
        for e in attrs.iter().filter(|e| e.module == module && e.var == name) {
            a.state |= e.attr.state;
            a.arc_incl_cond |= e.attr.arc_incl_cond;
            if e.attr.expand != Expand::Default {
                a.expand = e.attr.expand;
            }
        }
        a
    };
    let resolve = |s: Symbol<'_>| -> Option<(String, u32, bool)> {
        let t = s.declared_type().or_else(|| s.value_type())?;
        let t = t.canonical();
        Some((s.name().to_string(), t.bit_width() as u32, t.is_signed()))
    };
    let o = Opts {
        attr: &attr,
        resolve: &resolve,
    };
    let conts: Vec<Expression<'_>> = info
        .items
        .iter()
        .filter_map(|it| match it {
            Item::Cont(s) => s.continuous_assign_assignment(),
            _ => None,
        })
        .collect();
    let wrappers = cx.cov.as_ref().map_or(&[][..], |g| g.o.fsm_wrappers);
    let mut abs_file = String::new();
    let mut cells: Vec<Cell<'_>> = Vec::new();
    if !wrappers.is_empty() {
        let pos = crate::covergroup::Pos::new(cx.design);
        for child in &info.children {
            let sym = child.sym;
            if sym.kind() != YK::Instance {
                continue;
            }
            let Some(def) = sym.instance_definition() else {
                continue;
            };
            let Some(desc) = wrappers.iter().find(|w| w.module == def.name()) else {
                continue;
            };
            let conns: Vec<(String, Expression<'_>)> = sym
                .instance_port_connections()
                .filter_map(|pc| Some((pc.port().name().to_string(), pc.expression()?)))
                .collect();
            if let Some((_, e)) = conns.first()
                && let Some(l) = cx.design.session().resolve_location(e.source_range().start)
            {
                abs_file = l.file;
            }
            let body = sym.instance_body();
            let params = body
                .map(|b| {
                    b.members()
                        .filter(|m| m.kind() == YK::Parameter)
                        .map(|p| {
                            let v = p.constant_value().and_then(|c| {
                                let sv = c.as_integer()?;
                                if sv.has_unknown() || sv.bit_width() > 128 {
                                    return None;
                                }
                                let mut v = 0u128;
                                for (i, b) in sv.bits().iter().enumerate() {
                                    if b.logic_t_value() == 1 {
                                        v |= 1u128 << i;
                                    }
                                }
                                Some(v)
                            });
                            (p.name().to_string(), v)
                        })
                        .collect()
                })
                .unwrap_or_default();
            let mut events = Vec::new();
            if let Some(b) = body {
                for pb in b.members().filter(|m| m.kind() == YK::ProceduralBlock) {
                    if let Some(st) = pb.body()
                        && st.kind() == SK::Timed
                        && let Some(tc) = st.timing_control()
                    {
                        wrapper_events(tc, &mut events);
                    }
                }
            }
            cells.push(Cell {
                desc: desc.clone(),
                at: pos.of(sym),
                conns,
                params,
                events,
            });
        }
    }
    let (fsms, warns) = detect(&procs, &conts, &cells, &o);
    // The instances of this definition, with their paths.
    let mut insts: Vec<String> = Vec::new();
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
        insts.push(names.join("."));
    }
    // Warnings: one per instance (the diagnostics layer drops the repeats of one message).
    let mut srcs = SrcCache {
        abs_file,
        ..SrcCache::default()
    };
    for w in &warns {
        let Some((file, line, col, len)) = srcs.locate(cx.design, w.at) else {
            continue;
        };
        for path in &insts {
            let other = w.other.as_ref().and_then(|(p, var)| {
                let (f, l, c, n) = srcs.locate(cx.design, *p)?;
                Some((
                    f,
                    l,
                    c,
                    n,
                    format!("... Location of first supported candidate for '{path}.{var}'"),
                ))
            });
            cx.msgs.push(crate::Msg {
                file: file.clone(),
                line,
                col,
                text: w.msg.clone(),
                diag: Some(Box::new(crate::DiagInfo {
                    error: false,
                    code: w.code,
                    len,
                    inst: path.clone(),
                    other,
                })),
            });
        }
    }
    let (fsm_expand, max_arcs) = {
        let g = cx.cov.as_ref().expect("coverage generator");
        (g.o.fsm_expand, g.o.fsm_max_arcs)
    };
    let prefix = cx.mode.model_prefix;
    for (k, f) in fsms.iter().enumerate() {
        let Some(&vid) = info.var_of.get(&f.sym) else {
            continue;
        };
        let pts = match f.points(fsm_expand, max_arcs) {
            Ok(p) => p,
            Err(text) => {
                // `sampleVscp->v3error`: at the declaration of the state variable.
                let (line, col) = {
                    let g = cx.cov.as_mut().expect("coverage generator");
                    g.pos_of(
                        cx.design,
                        info.var_syms[vid.index()].expect("state variable"),
                    )
                };
                if let Some((file, line, col, len)) =
                    srcs.locate_lc(cx.design, f.anchor, line, col, &f.name)
                {
                    // The first instance names the error (one error per definition).
                    if let Some(path) = insts.first() {
                        cx.msgs.push(crate::Msg {
                            file,
                            line,
                            col,
                            text,
                            diag: Some(Box::new(crate::DiagInfo {
                                error: true,
                                code: "EC_ERROR",
                                len,
                                inst: path.clone(),
                                other: None,
                            })),
                        });
                    }
                }
                continue;
            }
        };
        let (file, line, col) = match cx.design.session().resolve_location(f.anchor.start) {
            Some(l) => (
                carc_front::compile::display_name(&l.file),
                l.line as u32,
                l.column as u32,
            ),
            None => (String::new(), 0, 0),
        };
        let key = {
            let g = cx.cov.as_ref().expect("coverage generator");
            g.def | k as u64
        };
        let g = cx.cov.as_mut().expect("coverage generator");
        let module = g.module.clone();
        for path in &insts {
            let var = format!("{path}.{}", f.name);
            let scope = path.clone();
            let hier = format!("{prefix}{path}");
            for p in &pts {
                let id = g.def | g.next;
                g.next += 1;
                let (page, comment, from, to) = if p.state {
                    (
                        format!("v_fsm_state/{module}"),
                        format!("{var}::{}", p.to),
                        String::new(),
                        p.to.clone(),
                    )
                } else {
                    (
                        format!("v_fsm_arc/{module}"),
                        format!("{var}::{}->{}", p.from, p.to),
                        p.from.clone(),
                        p.to.clone(),
                    )
                };
                let tag = if p.artificial { "artificial" } else { "" };
                g.recs.push(crate::codecov::Rec {
                    id,
                    page,
                    file: file.clone(),
                    line,
                    col,
                    comment,
                    linescov: String::new(),
                    toggle: None,
                    fsm: Some(([var.clone(), from, to, tag.to_string()], hier.clone())),
                    hier_suffix: String::new(),
                });
                let (kind, fv) = if p.state {
                    ("S", String::new())
                } else {
                    ("A", p.from_value.to_string())
                };
                g.fsm_tab.push_str(
                    &[
                        kind.to_string(),
                        key.to_string(),
                        scope.clone(),
                        fv,
                        p.value.to_string(),
                        id.to_string(),
                    ]
                    .join(&FLD.to_string()),
                );
                g.fsm_tab.push(REC);
            }
        }
        // The reporting process: state variable and a shadow of its previous value.
        let ty = info.var_ty[vid.index()];
        let u1 = types.bits(1, false, false);
        let prev = carc_ir::id::<carc_ir::VarId>(def.vars.len());
        for (name, t) in [("prev", ty), ("init", u1)] {
            def.vars.push(carc_ir::Var {
                name: carc_ir::Symbol::new(&format!("__Vfsm{name}__{}", f.name)),
                ty: t,
                kind: carc_ir::VarKind::Variable {
                    lifetime: carc_ir::Lifetime::Static,
                },
                init: None,
                attrs: carc_ir::VarAttrs::default(),
                loc: carc_ir::SrcLoc::NONE,
            });
        }
        let inited = carc_ir::id::<carc_ir::VarId>(prev.index() + 1);
        let b = BodyBuilder::new(types);
        let mut lw = crate::expr::Lower::new(cx, b);
        let cur = lw.b.read(Place::Var(vid), ty);
        let old = lw.b.read(Place::Var(prev), ty);
        let first = lw.b.read(Place::Var(inited), u1);
        let u128t = lw.b.types().bits(128, false, false);
        let void = lw.b.types().void();
        let cur128 = lw.fit(cur, u128t);
        let old128 = lw.fit(old, u128t);
        let first1 = lw.b.un(carc_ir::UnOp::Not, first);
        let first128 = lw.fit(first1, u128t);
        let kc = |lw: &mut crate::expr::Lower<'_, '_, '_, '_>, v: u64| {
            let mut c = ConstBits::zero(128);
            c.value[0] = v;
            lw.b.konst(u128t, Const::Bits(c))
        };
        let kv = kc(&mut lw, key);
        lw.b.emit(
            void,
            Op::SysCall(
                SysFn::Cov {
                    op: carcilator_rt::covpts::op::PT_FSM,
                    text: String::new(),
                },
                vec![
                    Arg::Val(kv),
                    Arg::Val(cur128),
                    Arg::Val(old128),
                    Arg::Val(first128),
                ],
            ),
        );
        let one = lw.b.uint(1, 1);
        lw.b.write(Place::Var(inited), one, WriteKind::Blocking);
        lw.b.write(Place::Var(prev), cur, WriteKind::Blocking);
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

/// Source files read to size a diagnostic's caret: the lines of each.
#[derive(Default)]
pub(crate) struct SrcCache {
    /// The file `Pos::Abs` positions refer to.
    pub(crate) abs_file: String,
    files: std::collections::HashMap<String, Option<Vec<String>>>,
}

impl SrcCache {
    pub(crate) fn line(&mut self, file: &str, line: u32) -> Option<String> {
        self.files
            .entry(file.to_string())
            .or_insert_with(|| {
                let t = std::fs::read_to_string(file).ok()?;
                Some(t.split('\n').map(str::to_string).collect())
            })
            .as_ref()?
            .get(line.checked_sub(1)? as usize)
            .cloned()
    }

    /// `(file, line, column, length)` of a position of Verilator's tree for `p`.
    pub(crate) fn locate(
        &mut self,
        d: &sv_lang::Design,
        p: Pos,
    ) -> Option<(String, u32, u32, u32)> {
        let at = |loc: sv_lang::SourceLoc| d.session().resolve_location(loc);
        match p {
            Pos::Abs(line, col) => {
                let file = self.abs_file.clone();
                let text = self.line(&file, line)?;
                let rest = text.get(col as usize - 1..)?;
                let ident = rest
                    .bytes()
                    .take_while(|&c| carc_front::src_text::is_ident_byte(c))
                    .count() as u32;
                Some((
                    carc_front::compile::display_name(&file),
                    line,
                    col,
                    ident.max(1),
                ))
            }
            Pos::Kw(sp) | Pos::Tok(sp) => {
                let l = at(sp.start)?;
                let (line, col) = (l.line as u32, l.column as u32);
                let text = self.line(&l.file, line)?;
                let rest = text.get(col as usize - 1..)?;
                let ident = rest
                    .bytes()
                    .take_while(|&c| carc_front::src_text::is_ident_byte(c))
                    .count() as u32;
                let len = match (matches!(p, Pos::Tok(_)), at(sp.end)) {
                    (true, Some(e)) if e.line == l.line && e.column > l.column => {
                        (e.column - l.column) as u32
                    }
                    _ => ident.max(1),
                };
                Some((carc_front::compile::display_name(&l.file), line, col, len))
            }
            Pos::AssignOp(sp) | Pos::CondOp(sp) => {
                let e = at(sp.end)?;
                let (line, col0) = (e.line as u32, e.column as u32);
                let text = self.line(&e.file, line)?;
                let rest = text.get(col0 as usize - 1..)?;
                let pats: &[&str] = if matches!(p, Pos::AssignOp(_)) {
                    &["<=", "="]
                } else {
                    &["?"]
                };
                let (off, pat) = pats
                    .iter()
                    .filter_map(|pat| rest.find(pat).map(|o| (o, *pat)))
                    .min_by_key(|(o, _)| *o)?;
                Some((
                    carc_front::compile::display_name(&e.file),
                    line,
                    col0 + off as u32,
                    pat.len() as u32,
                ))
            }
        }
    }

    /// The position of the declaration `name` found at `(line, col)` in the file of `p`.
    fn locate_lc(
        &mut self,
        d: &sv_lang::Design,
        p: SourceSpan,
        line: u32,
        col: u32,
        name: &str,
    ) -> Option<(String, u32, u32, u32)> {
        let l = d.session().resolve_location(p.start)?;
        let text = self.line(&l.file, line)?;
        // The declaration's name, at or after `col`.
        let from = text.get(col as usize - 1..)?;
        let off = from.find(name)?;
        Some((
            carc_front::compile::display_name(&l.file),
            line,
            col + off as u32,
            name.len() as u32,
        ))
    }
}

/// The edge events `tc` waits for: (signal name, negedge).
fn wrapper_events(tc: sv_lang::TimingControl<'_>, out: &mut Vec<(String, bool)>) {
    use sv_lang_kinds::TimingControlKind as TK;
    match tc.kind() {
        TK::EventList => {
            for c in tc.children() {
                if let Some(c) = c.as_timing_control() {
                    wrapper_events(c, out);
                }
            }
        }
        TK::SignalEvent => {
            let edge = tc.edge();
            if edge == sv_lang::EdgeKind::None {
                return;
            }
            if let Some(e) = tc.children().first().and_then(|c| c.as_expression())
                && let Some(s) = strip(e).referenced_symbol()
            {
                out.push((s.name().to_string(), edge == sv_lang::EdgeKind::NegEdge));
            }
        }
        _ => {}
    }
}

/// The `Coverage ignored for type X` warnings recorded by toggle coverage, once per instance.
pub(crate) fn emit_toggle_warns(
    cx: &mut crate::expr::Cx<'_, '_>,
    me: usize,
    tree: &crate::defs::InstTree,
) {
    let (warns, file) = match cx.cov.as_mut() {
        Some(g) if !g.toggle_warns.is_empty() => {
            (std::mem::take(&mut g.toggle_warns), g.file_hint.clone())
        }
        _ => return,
    };
    let mut srcs = SrcCache::default();
    for (name, line, col, ty) in warns {
        // The name of the declaration, at or after its first token.
        let (col, len) = match srcs.line(&file, line).and_then(|t| {
            let from = t.get(col as usize - 1..)?.to_string();
            from.find(name.as_str())
                .map(|o| (col + o as u32, name.len() as u32))
        }) {
            Some(x) => x,
            None => (col, name.len() as u32),
        };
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
            cx.msgs.push(crate::Msg {
                file: file.clone(),
                line,
                col,
                text: format!("Coverage ignored for type {ty}"),
                diag: Some(Box::new(crate::DiagInfo {
                    error: false,
                    code: "COVERIGN",
                    len,
                    inst: names.join("."),
                    other: None,
                })),
            });
        }
    }
}
