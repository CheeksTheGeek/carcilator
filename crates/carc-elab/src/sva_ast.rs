// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! The sequence and property tree of a concurrent assertion, read from slang's elaborated
//! `AssertionExpr` plus its syntax.
//!
//! slang's elaborated tree already expands named sequences and properties (an `AssertionInstance`
//! whose first child is the body, with the actual arguments substituted into the leaf
//! expressions), but it folds delay ranges (`##[m:n]`) and repetitions (`[*m:n]`, `[->n]`, `[=n]`)
//! into data the Rust bindings do not expose. Those are read from the syntax node instead, and
//! their bounds are evaluated here (integer literals, parameters of the enclosing instance,
//! actual arguments of the enclosing named sequence/property, and `+ - * / %` over them). This is
//! a departure from "slang is authoritative" forced by the binding surface; a binding for
//! `SequenceRange` would replace it.

use crate::expr::Lower;
use std::collections::HashMap;
use sv_lang::{Child, Expression, Node, SemNode, SourceSpan};
use sv_lang_kinds::{AssertionExprKind as AK, SyntaxKind as SynK, TokenKind as TK};

/// An upper bound that may be `$`.
pub(crate) type Bound = Option<u32>;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum RepKind {
    Consec,
    Goto,
    NonConsec,
}

/// `first_match(s)` keeps the earliest match of each attempt (IEEE 1800-2023 16.9.8). Where `s`
/// waits for an unbounded time, the earliest match is the first occurrence: `b[->n:m]` and
/// `b[=n:m]` match first at the `n`th `b`, `b[*n:m]` first after `n` cycles, and `x ##[k:$] b`
/// first at the first `b` from `k` ticks after `x` (`x ##k b[->1]`). Only the final element of the
/// sequence is rewritten (the earliest end of a suffix does not depend on the thread it follows).
fn first_norm(s: Seq<'_>) -> Seq<'_> {
    match s {
        Seq::Rep {
            s: inner,
            kind,
            min,
            ..
        } if min >= 1 && matches!(*inner, Seq::Bool(_)) => Seq::Rep {
            s: inner,
            kind: if kind == RepKind::NonConsec {
                RepKind::Goto
            } else {
                kind
            },
            min,
            max: Some(min),
        },
        Seq::Cat {
            lhs,
            min,
            max: None,
            rhs,
        } if matches!(*rhs, Seq::Bool(_)) => Seq::Cat {
            lhs,
            min,
            max: Some(min),
            rhs: Box::new(Seq::Rep {
                s: rhs,
                kind: RepKind::Goto,
                min: 1,
                max: Some(1),
            }),
        },
        Seq::Cat { lhs, min, max, rhs } => Seq::Cat {
            lhs,
            min,
            max,
            rhs: Box::new(first_norm(*rhs)),
        },
        Seq::Or(a, b) => Seq::Or(Box::new(first_norm(*a)), Box::new(first_norm(*b))),
        Seq::Match(s, items) => Seq::Match(Box::new(first_norm(*s)), items),
        other => other,
    }
}

/// A top-level `first_match(s)` of a sequence that waits without a bound and matches at most
/// once per attempt is just `s`: the merged (counting) engine then reports one match per attempt.
pub(crate) fn unwrap_first<'a, 'd>(s: &'a Seq<'d>) -> &'a Seq<'d> {
    match s {
        Seq::FirstMatch(inner) if crate::sva::latency(inner).is_none() && at_most_one(inner) => {
            inner
        }
        _ => s,
    }
}

/// Does every attempt match `s` at most once?
fn at_most_one(s: &Seq<'_>) -> bool {
    match s {
        Seq::Bool(_) => true,
        Seq::Cat { lhs, min, max, rhs } => {
            *max == Some(*min) && lhs.as_ref().is_none_or(|l| at_most_one(l)) && at_most_one(rhs)
        }
        Seq::Rep { s, kind, min, max } => {
            matches!(**s, Seq::Bool(_))
                && *kind != RepKind::NonConsec
                && *max == Some(*min)
                && *min >= 1
        }
        Seq::FirstMatch(_) => true,
        Seq::Match(s, _) => at_most_one(s),
        _ => false,
    }
}

/// Does the sequence assign an assertion local variable in a match item?
fn assigns_local(s: &Seq<'_>) -> bool {
    match s {
        Seq::Bool(_) => false,
        Seq::Match(inner, items) => items.iter().any(|i| i.var.is_some()) || assigns_local(inner),
        Seq::Clocked(_, s) | Seq::FirstMatch(s) | Seq::Throughout(_, s) | Seq::Rep { s, .. } => {
            assigns_local(s)
        }
        Seq::Cat { lhs, rhs, .. } => {
            lhs.as_ref().is_some_and(|l| assigns_local(l)) || assigns_local(rhs)
        }
        Seq::And(a, b) | Seq::Or(a, b) | Seq::Intersect(a, b) | Seq::Within(a, b) => {
            assigns_local(a) || assigns_local(b)
        }
    }
}

fn ends_in_local_or(s: &Seq<'_>) -> bool {
    match s {
        Seq::Or(a, b) => assigns_local(a) || assigns_local(b),
        Seq::Cat { rhs, .. } => ends_in_local_or(rhs),
        _ => false,
    }
}

/// `lhs ##[min:max] rhs`. Where `lhs` ends in an `or` whose branches assign local variables, the
/// continuation is copied into each branch: `(A or B) ##1 C` is `(A ##1 C) or (B ##1 C)`, so every
/// thread reads its own branch's values (IEEE 1800-2023 16.10: each thread keeps its own copy).
fn cat_into<'d>(lhs: Seq<'d>, min: u32, max: Bound, rhs: Seq<'d>) -> Seq<'d> {
    match lhs {
        Seq::Or(a, b) if assigns_local(&a) || assigns_local(&b) => Seq::Or(
            Box::new(cat_into(*a, min, max, rhs.clone())),
            Box::new(cat_into(*b, min, max, rhs)),
        ),
        Seq::Cat {
            lhs: l2,
            min: m2,
            max: x2,
            rhs: r2,
        } if ends_in_local_or(&r2) => Seq::Cat {
            lhs: l2,
            min: m2,
            max: x2,
            rhs: Box::new(cat_into(*r2, min, max, rhs)),
        },
        l => Seq::Cat {
            lhs: Some(Box::new(l)),
            min,
            max,
            rhs: Box::new(rhs),
        },
    }
}

/// Does the sequence hold a match item that assigns a local variable (`v = e`, `v++`, ...)?
pub(crate) fn has_local_assign(s: &Seq<'_>) -> bool {
    match s {
        Seq::Bool(_) | Seq::Clocked(..) => false,
        Seq::Match(inner, items) => {
            items.iter().any(|i| i.var.is_some()) || has_local_assign(inner)
        }
        Seq::Cat { lhs, rhs, .. } => {
            lhs.as_ref().is_some_and(|l| has_local_assign(l)) || has_local_assign(rhs)
        }
        Seq::Rep { s, .. } | Seq::FirstMatch(s) | Seq::Throughout(_, s) => has_local_assign(s),
        Seq::And(a, b) | Seq::Or(a, b) | Seq::Intersect(a, b) | Seq::Within(a, b) => {
            has_local_assign(a) || has_local_assign(b)
        }
    }
}

/// Does the sequence contain a clock change?
pub(crate) fn has_clocked(s: &Seq<'_>) -> bool {
    match s {
        Seq::Bool(_) => false,
        Seq::Clocked(..) => true,
        Seq::Cat { lhs, rhs, .. } => {
            lhs.as_ref().is_some_and(|l| has_clocked(l)) || has_clocked(rhs)
        }
        Seq::Rep { s, .. } | Seq::FirstMatch(s) | Seq::Match(s, _) | Seq::Throughout(_, s) => {
            has_clocked(s)
        }
        Seq::And(a, b) | Seq::Or(a, b) | Seq::Intersect(a, b) | Seq::Within(a, b) => {
            has_clocked(a) || has_clocked(b)
        }
    }
}

#[derive(Clone)]
pub(crate) enum Seq<'d> {
    /// A boolean at one tick.
    Bool(Expression<'d>),
    /// `lhs ##[min:max] rhs`; `lhs == None` is a leading delay `##[min:max] rhs`.
    Cat {
        lhs: Option<Box<Seq<'d>>>,
        min: u32,
        max: Bound,
        rhs: Box<Seq<'d>>,
    },
    Rep {
        s: Box<Seq<'d>>,
        kind: RepKind,
        min: u32,
        max: Bound,
    },
    And(Box<Seq<'d>>, Box<Seq<'d>>),
    Or(Box<Seq<'d>>, Box<Seq<'d>>),
    Intersect(Box<Seq<'d>>, Box<Seq<'d>>),
    Within(Box<Seq<'d>>, Box<Seq<'d>>),
    Throughout(Expression<'d>, Box<Seq<'d>>),
    FirstMatch(Box<Seq<'d>>),
    /// `(s, x = e, ...)`: the match items run at each match of `s` (IEEE 1800-2023 16.10).
    Match(Box<Seq<'d>>, Vec<MatchItem<'d>>),
    /// `@(c) s`: the sequence runs on clock `c` (an index into `Root::clocks`, IEEE 1800-2023
    /// 16.13.1). Only meaningful as the right operand of a delay, where `mc_split` turns it into
    /// a hand-off between stages.
    Clocked(usize, Box<Seq<'d>>),
}

/// A sequence match item: an assertion local variable assignment `var = rhs`, or (`var` is `None`)
/// a subroutine call `rhs` that runs at each match (IEEE 1800-2023 16.11).
#[derive(Clone)]
pub(crate) struct MatchItem<'d> {
    pub var: Option<sv_lang::Symbol<'d>>,
    pub rhs: Expression<'d>,
    pub left: Option<Expression<'d>>,
    pub kind: MatchKind,
}

/// How a match item changes its local variable.
#[derive(Clone, PartialEq, Eq)]
pub(crate) enum MatchKind {
    /// An `inout` local formal argument's initialisation (16.8.2): `var = rhs`, run where the
    /// instance is entered, before its body.
    Pre,
    /// The match of an instance copies the local formal (the symbol) back to the actual `var`.
    Copy(sv_lang::SymbolId),
    /// `v = e` (or a subroutine call, `var` is `None`).
    Assign,
    /// `v op= e`: `rhs` is `v op e` with `v` as an lvalue reference.
    Compound,
    /// `v++` / `++v`
    Inc,
    /// `v--` / `--v`
    Dec,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum UntilKind {
    Until,
    SUntil,
    UntilWith,
    SUntilWith,
}

pub(crate) enum Prop<'d> {
    Seq(Seq<'d>),
    Not(Box<Prop<'d>>),
    And(Box<Prop<'d>>, Box<Prop<'d>>),
    Or(Box<Prop<'d>>, Box<Prop<'d>>),
    Iff(Box<Prop<'d>>, Box<Prop<'d>>),
    Implies(Box<Prop<'d>>, Box<Prop<'d>>),
    /// `ante |-> cons` / `|=>` (and `#-#` / `#=#` when `followed`).
    Impl {
        ante: Seq<'d>,
        cons: Box<Prop<'d>>,
        overlap: bool,
        followed: bool,
    },
    If {
        cond: Expression<'d>,
        then: Box<Prop<'d>>,
        els: Option<Box<Prop<'d>>>,
    },
    Case {
        subject: Expression<'d>,
        items: Vec<(Vec<Expression<'d>>, Prop<'d>)>,
        default: Option<Box<Prop<'d>>>,
    },
    /// `always`, `s_always`, `eventually`, `s_eventually`, `nexttime`, `s_nexttime` with their
    /// optional range.
    Temporal {
        op: i32,
        min: u32,
        max: Bound,
        p: Box<Prop<'d>>,
    },
    Until {
        kind: UntilKind,
        l: Box<Prop<'d>>,
        r: Box<Prop<'d>>,
    },
    /// `accept_on` / `reject_on`; `sync` for the `sync_` forms (16.12.14).
    Abort {
        cond: Expression<'d>,
        accept: bool,
        sync: bool,
        p: Box<Prop<'d>>,
    },
    /// `strong(s)` / `weak(s)`.
    Strength(Seq<'d>),
    /// `strong(s)`: a match is required; an attempt still open at the end of the simulation fails
    /// (16.12.2).
    Strong(Seq<'d>),
    /// `@(c) p`: the property is evaluated on clock `c`, started at the nearest tick of `c` at or
    /// after the point the enclosing operator reaches it (16.13.2-16.13.3).
    Clocked(usize, Box<Prop<'d>>),
    /// A multiclocked sequence used as a property: `head ##d @(clock) tail` (`overlap`: `##0`).
    /// `tail` is a `Seq` or another `McSeq` (16.13.1).
    McSeq {
        head: Seq<'d>,
        overlap: bool,
        clock: usize,
        tail: Box<Prop<'d>>,
    },
}

/// What a property was wrapped in: clock, `disable iff`.
pub(crate) struct Root<'d> {
    pub disable: Vec<Expression<'d>>,
    pub prop: Prop<'d>,
    /// Local variables with a declaration initializer, set at the start of every attempt.
    pub local_inits: Vec<(sv_lang::Symbol<'d>, Expression<'d>)>,
    /// The distinct clocking events of the assertion; clock 0 is the leading clock.
    pub clocks: Vec<carc_ir::EventExpr>,
}

pub(crate) struct Parser<'x, 'a, 'b, 'd, 't, 's> {
    pub lw: &'x mut Lower<'a, 'b, 'd, 't>,
    trees: &'s [sv_lang::SyntaxTree],
    pub span: SourceSpan,
    /// Frames of actual arguments of the enclosing named sequence/property instances.
    frames: Vec<HashMap<String, Expression<'d>>>,
    /// The formal ports of the enclosing instances (parallel to `frames`): a call whose ports are
    /// these is a recursive call of the property being expanded (16.12.17).
    port_ids: Vec<Vec<sv_lang::SymbolId>>,
    pub failed: bool,
    local_inits: Vec<(sv_lang::Symbol<'d>, Expression<'d>)>,
    clocks: Vec<carc_ir::EventExpr>,
    /// The clock in scope at the node being parsed (clock flow, 16.13.3).
    cur_clock: usize,
}

fn tok_text(n: Node<'_>) -> String {
    n.text().trim().to_string()
}

impl<'x, 'a, 'b, 'd, 't, 's> Parser<'x, 'a, 'b, 'd, 't, 's> {
    pub(crate) fn new(
        lw: &'x mut Lower<'a, 'b, 'd, 't>,
        trees: &'s [sv_lang::SyntaxTree],
        span: SourceSpan,
    ) -> Self {
        let clocks = lw.clock.iter().cloned().collect();
        Parser {
            lw,
            trees,
            span,
            frames: Vec::new(),
            port_ids: Vec::new(),
            failed: false,
            local_inits: Vec::new(),
            clocks,
            cur_clock: 0,
        }
    }

    /// The id of the clocking event `tc` among the assertion's clocks.
    fn clock_id(&mut self, tc: sv_lang::TimingControl<'d>) -> Option<usize> {
        let ev = self.lw.event_expr(tc, self.span)?;
        if let Some(i) = self.clocks.iter().position(|c| *c == ev) {
            return Some(i);
        }
        self.clocks.push(ev);
        Some(self.clocks.len() - 1)
    }

    /// `@(c) x` inside a sequence or property: parse `x` with `c` as the current clock.
    fn under_clock<T>(
        &mut self,
        kids: &[SemNode<'d>],
        f: impl FnOnce(&mut Self, SemNode<'d>) -> Option<T>,
    ) -> Option<(usize, T)> {
        let tc = kids.first()?.as_timing_control()?;
        let c = self.clock_id(tc)?;
        let saved = std::mem::replace(&mut self.cur_clock, c);
        let r = f(self, *kids.get(1)?);
        self.cur_clock = saved;
        Some((c, r?))
    }

    pub(crate) fn fail(&mut self, what: &str) {
        if !self.failed {
            self.failed = true;
            self.lw.unsup(self.span, what);
        }
    }

    fn syntax(&self, n: SemNode<'d>) -> Option<Node<'s>> {
        let a = n.as_assertion_expr()?;
        self.trees.iter().find_map(|t| a.syntax(t))
    }

    /// The syntax of a property operator node, looking through the property spec slang leaves
    /// as the syntax of a node it did not elaborate from source of its own.
    fn op_syntax(&self, n: SemNode<'d>) -> Option<Node<'s>> {
        let mut s = self.syntax(n)?;
        loop {
            s = match s.kind() {
                SynK::PropertySpec => s.children().last()?,
                // `(s_always [1:3] p) or q`: the operator is inside the parentheses.
                SynK::ParenthesizedPropertyExpr | SynK::SimplePropertyExpr => {
                    s.children().next()?
                }
                _ => return Some(s),
            };
        }
    }

    // ---- constants ----------------------------------------------------------------------

    /// The integer value of an actual argument or other bound expression.
    fn actual_value(e: Expression<'d>) -> Option<i64> {
        use sv_lang_kinds::ExpressionKind as EK;
        if let Some(v) = e.constant_value().and_then(|c| c.as_integer()?.as_i64()) {
            return Some(v);
        }
        match e.kind() {
            EK::IntegerLiteral => e.integer_literal_value()?.as_integer()?.as_i64(),
            EK::Conversion => Self::actual_value(e.conversion_operand()?),
            EK::NamedValue => e.referenced_symbol()?.constant_value()?.as_i64(),
            _ => None,
        }
    }

    fn ident_value(&mut self, name: &str) -> Option<Bound> {
        for f in self.frames.iter().rev() {
            if let Some(e) = f.get(name) {
                // IEEE 1800-2023 16.8: `$` as the actual of an untyped formal used as an upper bound.
                if e.kind() == sv_lang_kinds::ExpressionKind::UnboundedLiteral
                    || matches!(e.constant_value(), Some(sv_lang::ConstantValue::Unbounded))
                {
                    return Some(None);
                }
                let v = Self::actual_value(*e)?;
                return u32::try_from(v).ok().map(Some);
            }
        }
        let sym = self.lw.cx.info().body.find(name)?;
        let v = sym.constant_value()?.as_i64()?;
        u32::try_from(v).ok().map(Some)
    }

    /// Evaluate a delay/repetition bound; `None` when it is not a constant this module can
    /// evaluate, `Some(None)` for `$`.
    fn bound_of(&mut self, n: Node<'s>) -> Option<Bound> {
        let kids: Vec<Node<'s>> = n.children().collect();
        match n.kind() {
            SynK::IntegerLiteralExpression => {
                let t = n.first_token()?;
                let s: String = t.text().chars().filter(|c| *c != '_').collect();
                s.parse::<u32>().ok().map(Some)
            }
            SynK::IdentifierName => {
                let name = tok_text(n);
                self.ident_value(&name)
            }
            SynK::ParenthesizedExpression | SynK::BitSelect => self.bound_of(*kids.first()?),
            SynK::AddExpression
            | SynK::SubtractExpression
            | SynK::MultiplyExpression
            | SynK::DivideExpression
            | SynK::ModExpression => {
                let a = self.bound_of(*kids.first()?)??;
                let b = self.bound_of(*kids.get(1)?)??;
                let r = match n.kind() {
                    SynK::AddExpression => a.checked_add(b),
                    SynK::SubtractExpression => a.checked_sub(b),
                    SynK::MultiplyExpression => a.checked_mul(b),
                    SynK::DivideExpression => a.checked_div(b),
                    _ => a.checked_rem(b),
                };
                r.map(Some)
            }
            _ => {
                if tok_text(n) == "$" {
                    Some(None)
                } else {
                    None
                }
            }
        }
    }

    fn range(&mut self, n: Node<'s>) -> Option<(u32, Bound)> {
        if n.kind() == SynK::SimpleRangeSelect {
            let k: Vec<Node<'s>> = n.children().collect();
            let lo = self.bound_of(*k.first()?)??;
            let hi = self.bound_of(*k.get(1)?)?;
            Some((lo, hi))
        } else {
            let v = self.bound_of(n)??;
            Some((v, Some(v)))
        }
    }

    // ---- sequences ----------------------------------------------------------------------

    /// The repetition suffix of a syntax node, if any.
    fn repetition(&mut self, n: Node<'s>) -> Option<Option<(RepKind, u32, Bound)>> {
        let Some(rep) = n.children().find(|c| c.kind() == SynK::SequenceRepetition) else {
            return Some(None);
        };
        let mut kind = RepKind::Consec;
        let mut sel: Option<Node<'s>> = None;
        let mut plus = false;
        let mut star_only = false;
        for c in rep.children_with_tokens() {
            match c {
                Child::Token(t) => match t.kind() {
                    TK::Star => star_only = true,
                    TK::Plus => plus = true,
                    TK::MinusArrow => kind = RepKind::Goto,
                    TK::Equals => kind = RepKind::NonConsec,
                    _ => {}
                },
                Child::Node(x) => sel = Some(x),
            }
        }
        let _ = star_only;
        if plus {
            return Some(Some((RepKind::Consec, 1, None)));
        }
        match sel {
            None => Some(Some((kind, 0, None))),
            Some(s) => {
                let (lo, hi) = self.range(s)?;
                Some(Some((kind, lo, hi)))
            }
        }
    }

    fn delay_of(&mut self, el: Node<'s>) -> Option<(u32, Bound)> {
        let mut in_brk = false;
        let mut star = false;
        let mut plus = false;
        let mut sel: Option<Node<'s>> = None;
        for c in el.children_with_tokens() {
            match c {
                Child::Token(t) => match t.kind() {
                    TK::OpenBracket => in_brk = true,
                    TK::Star => star = true,
                    TK::Plus => plus = true,
                    _ => {}
                },
                Child::Node(x) => {
                    if sel.is_none()
                        && !matches!(
                            x.kind(),
                            SynK::SimpleSequenceExpr
                                | SynK::DelayedSequenceExpr
                                | SynK::ParenthesizedSequenceExpr
                                | SynK::DelayedSequenceElement
                        )
                        && !x.kind().is_sequence_like()
                    {
                        sel = Some(x);
                    }
                }
            }
        }
        let _ = in_brk;
        if star {
            return Some((0, None));
        }
        if plus {
            return Some((1, None));
        }
        let s = sel?;
        self.range(s)
    }

    pub(crate) fn seq(&mut self, n: SemNode<'d>) -> Option<Seq<'d>> {
        let a = n.as_assertion_expr()?;
        let syn = self.syntax(n);
        let kids = a.children();
        match a.kind() {
            AK::Simple => {
                let e = kids.first()?.as_expression()?;
                let base = if e.kind() == sv_lang_kinds::ExpressionKind::AssertionInstance {
                    self.instance_seq(e)?
                } else {
                    Seq::Bool(e)
                };
                match syn.map(|s| self.repetition(s)) {
                    Some(Some(Some((kind, min, max)))) => Some(Seq::Rep {
                        s: Box::new(base),
                        kind,
                        min,
                        max,
                    }),
                    Some(None) => {
                        self.fail("sequence repetition bound that is not a constant");
                        None
                    }
                    _ => Some(base),
                }
            }
            AK::SequenceWithMatch => {
                let mut inner = self.seq(*kids.first()?)?;
                let mut items = Vec::new();
                for k in kids.iter().skip(1) {
                    let item = k.as_expression().and_then(|x| self.match_item(x));
                    match item {
                        Some(i) => items.push(i),
                        None => {
                            self.fail("this sequence match item (only `local = expression`)");
                            return None;
                        }
                    }
                }
                if !items.is_empty() {
                    inner = Seq::Match(Box::new(inner), items);
                }
                match syn.map(|s| self.repetition(s)) {
                    Some(Some(Some((kind, min, max)))) => Some(Seq::Rep {
                        s: Box::new(inner),
                        kind,
                        min,
                        max,
                    }),
                    Some(None) => {
                        self.fail("sequence repetition bound that is not a constant");
                        None
                    }
                    _ => Some(inner),
                }
            }
            AK::SequenceConcat => {
                let mut syn = syn?;
                // An inferred clock leaves the property spec as the node's syntax.
                loop {
                    syn = match syn.kind() {
                        SynK::ParenthesizedSequenceExpr
                        | SynK::ParenthesizedPropertyExpr
                        | SynK::SimplePropertyExpr => syn.children().next()?,
                        SynK::PropertySpec => syn.children().last()?,
                        _ => break,
                    }
                }
                let elems: Vec<Node<'s>> = syn.children().collect();
                if elems.len() != kids.len() {
                    self.fail("sequence concatenation shape");
                    return None;
                }
                let mut acc: Option<Seq<'d>> = None;
                for (kid, el) in kids.iter().zip(elems) {
                    let sub = self.seq(*kid)?;
                    if el.kind() == SynK::DelayedSequenceElement {
                        let Some((min, max)) = self.delay_of(el) else {
                            self.fail("sequence delay that is not a constant");
                            return None;
                        };
                        acc = Some(match acc {
                            Some(l) => cat_into(l, min, max, sub),
                            None => Seq::Cat {
                                lhs: None,
                                min,
                                max,
                                rhs: Box::new(sub),
                            },
                        });
                    } else if acc.is_none() {
                        acc = Some(sub);
                    } else {
                        self.fail("sequence concatenation shape");
                        return None;
                    }
                }
                acc
            }
            AK::Binary => {
                let op = a.op()?;
                if op == 3 {
                    let g = self.guard(*kids.first()?)?;
                    let s = self.seq(*kids.get(1)?)?;
                    return Some(Seq::Throughout(g, Box::new(s)));
                }
                let l = Box::new(self.seq(*kids.first()?)?);
                let r = Box::new(self.seq(*kids.get(1)?)?);
                match op {
                    0 => Some(Seq::And(l, r)),
                    1 => Some(Seq::Or(l, r)),
                    2 => Some(Seq::Intersect(l, r)),
                    4 => Some(Seq::Within(l, r)),
                    _ => {
                        self.fail("binary sequence operator");
                        None
                    }
                }
            }
            AK::Clocking if kids.len() == 2 => {
                let (c, s) = self.under_clock(&kids, |p, n| p.seq(n))?;
                if c == self.cur_clock {
                    Some(s)
                } else {
                    Some(Seq::Clocked(c, Box::new(s)))
                }
            }
            AK::FirstMatch => {
                let inner = first_norm(self.seq(*kids.first()?)?);
                // A sequence with an unbounded wait keeps one thread per attempt only when it can
                // match at most once (the engine does not tell the attempts apart then).
                if crate::sva::latency(&inner).is_none() && !at_most_one(&inner) {
                    self.fail("first_match over a sequence with unbounded alternative matches");
                    return None;
                }
                Some(Seq::FirstMatch(Box::new(inner)))
            }
            k => {
                self.fail(&format!("{k:?} sequence expression"));
                None
            }
        }
    }

    /// A match item `local = expression` (IEEE 1800-2023 16.10); `None` for anything else.
    fn match_item(&mut self, x: Expression<'d>) -> Option<MatchItem<'d>> {
        use sv_lang::UnaryOp as U;
        if x.kind() == sv_lang_kinds::ExpressionKind::Call {
            return Some(MatchItem {
                var: None,
                rhs: x,
                left: None,
                kind: MatchKind::Assign,
            });
        }
        if x.kind() == sv_lang_kinds::ExpressionKind::UnaryOp
            && let Some(
                op @ (U::Preincrement | U::Postincrement | U::Predecrement | U::Postdecrement),
            ) = x.unary_op()
        {
            let operand = x.operand()?;
            let var = operand.referenced_symbol()?;
            return (var.kind() == sv_lang_kinds::SymbolKind::LocalAssertionVar).then_some(
                MatchItem {
                    var: Some(var),
                    rhs: x,
                    left: Some(operand),
                    kind: if matches!(op, U::Preincrement | U::Postincrement) {
                        MatchKind::Inc
                    } else {
                        MatchKind::Dec
                    },
                },
            );
        }
        if x.kind() != sv_lang_kinds::ExpressionKind::Assignment {
            return None;
        }
        let (left, rhs) = (x.left()?, x.right()?);
        let var = left.referenced_symbol()?;
        (var.kind() == sv_lang_kinds::SymbolKind::LocalAssertionVar).then_some(MatchItem {
            var: Some(var),
            rhs,
            left: Some(left),
            kind: if x.is_compound_assignment() == Some(true) {
                MatchKind::Compound
            } else {
                MatchKind::Assign
            },
        })
    }

    /// The boolean left operand of `throughout`.
    fn guard(&mut self, n: SemNode<'d>) -> Option<Expression<'d>> {
        let a = n.as_assertion_expr()?;
        if a.kind() == AK::Simple {
            let e = a.children().first()?.as_expression()?;
            if e.kind() != sv_lang_kinds::ExpressionKind::AssertionInstance {
                return Some(e);
            }
        }
        self.fail("throughout guard that is not a boolean expression");
        None
    }

    fn instance_frame(&mut self, e: Expression<'d>) -> Vec<MatchItem<'d>> {
        let args = e.assertion_arguments();
        let mut items = Vec::new();
        for v in e.assertion_local_vars() {
            // `local inout` / `local output` formals (16.8.2): initialised from the actual (inout)
            // where the instance starts, copied back to it when the instance matches.
            let formal = args.iter().find(|a| a.port.name() == v.name());
            if let Some(a) = formal
                && a.port.assertion_port_is_local_var()
                && matches!(
                    a.port.assertion_port_direction(),
                    Some(sv_lang::ArgumentDirection::Out | sv_lang::ArgumentDirection::InOut)
                )
                && let Some(x) = a.actual.as_expression()
            {
                let Some(caller) = x
                    .referenced_symbol()
                    .filter(|s| s.kind() == sv_lang_kinds::SymbolKind::LocalAssertionVar)
                else {
                    self.fail("an inout/output local formal argument bound to something but a local variable");
                    continue;
                };
                if a.port.assertion_port_direction() == Some(sv_lang::ArgumentDirection::InOut) {
                    items.push(MatchItem {
                        var: Some(v),
                        rhs: x,
                        left: None,
                        kind: MatchKind::Pre,
                    });
                }
                items.push(MatchItem {
                    var: Some(caller),
                    rhs: x,
                    left: Some(x),
                    kind: MatchKind::Copy(v.id()),
                });
                continue;
            }
            if let Some(init) = v.initializer() {
                self.local_inits.push((v, init));
            } else if let Some(x) = args
                .iter()
                .find(|a| a.port.name() == v.name())
                .and_then(|a| a.actual.as_expression())
            {
                // A `local input` formal: bound to its actual, sampled when the attempt starts
                // (16.8.2). Only an instance at the start of the attempt is exact.
                self.local_inits.push((v, x));
            }
        }
        let mut f = HashMap::new();
        for arg in args {
            if let Some(x) = arg.actual.as_expression() {
                f.insert(arg.port.name().to_string(), x);
            }
        }
        self.frames.push(f);
        self.port_ids.push(
            e.assertion_arguments()
                .iter()
                .map(|a| a.port.id())
                .collect(),
        );
        items
    }

    fn instance_seq(&mut self, e: Expression<'d>) -> Option<Seq<'d>> {
        if e.is_recursive_property() == Some(true) {
            self.fail("recursive property");
            return None;
        }
        let body = *e.children().first()?;
        let items = self.instance_frame(e);
        let r = self.seq(body);
        self.frames.pop();
        self.port_ids.pop();
        match r {
            Some(s) if !items.is_empty() => Some(Seq::Match(Box::new(s), items)),
            r => r,
        }
    }

    // ---- properties ---------------------------------------------------------------------

    fn is_seq_node(&self, n: SemNode<'d>) -> bool {
        let Some(a) = n.as_assertion_expr() else {
            return false;
        };
        let kids = a.children();
        match a.kind() {
            AK::Simple => {
                let Some(e) = kids.first().and_then(|k| k.as_expression()) else {
                    return false;
                };
                if e.kind() == sv_lang_kinds::ExpressionKind::AssertionInstance {
                    return e.children().first().is_some_and(|b| self.is_seq_node(*b));
                }
                true
            }
            AK::SequenceConcat | AK::SequenceWithMatch | AK::FirstMatch => true,
            AK::Binary => {
                matches!(a.op(), Some(0..=4)) && kids.iter().all(|k| self.is_seq_node(*k))
            }
            _ => false,
        }
    }

    /// The tail recursions of 16.12.17 are rewritten to the operator they define: `p and (1 |=> self)`
    /// is `always p`, `q or (p and (1 |=> self))` is `p until q`. Finite unrolling is impossible, so
    /// any other recursion is reported unsupported where the recursive call is reached.
    fn recursive_tail(&mut self, op: i32, kids: &[SemNode<'d>]) -> Option<Option<Prop<'d>>> {
        if op == 0 && self.is_next_self(kids[1]) {
            let p = self.prop(kids[0]);
            return Some(p.map(|p| Prop::Temporal {
                op: 3,
                min: 0,
                max: None,
                p: Box::new(p),
            }));
        }
        if op == 1
            && let Some(ra) = kids[1].as_assertion_expr()
        {
            let rk = ra.children();
            if ra.kind() == AK::Binary
                && ra.op() == Some(0)
                && rk.len() == 2
                && self.is_next_self(rk[1])
            {
                let p = self.prop(rk[0]);
                let q = self.prop(kids[0]);
                return Some(match (p, q) {
                    (Some(p), Some(q)) => Some(Prop::Until {
                        kind: UntilKind::Until,
                        l: Box::new(p),
                        r: Box::new(q),
                    }),
                    _ => None,
                });
            }
        }
        None
    }

    /// `1 |=> self(args)`: the recursive call is made at the next tick with the arguments the property
    /// was called with.
    fn is_next_self(&mut self, n: SemNode<'d>) -> bool {
        let Some(a) = n.as_assertion_expr() else {
            return false;
        };
        let kids = a.children();
        if a.kind() != AK::Binary || a.op() != Some(12) || kids.len() != 2 {
            return false;
        }
        let one =
            matches!(self.seq(kids[0]), Some(Seq::Bool(b)) if Self::actual_value(b) == Some(1));
        let Some(call) = kids[1]
            .as_assertion_expr()
            .and_then(|c| c.children().first().copied())
            .and_then(|k| k.as_expression())
        else {
            return false;
        };
        let ports = self.port_ids.last().cloned().unwrap_or_default();
        let outer = self.frames.last();
        // The call passes each formal on unchanged: its actual is the formal itself (deeper levels)
        // or the very symbol the enclosing instance was given for that formal.
        let same_args = call.kind() == sv_lang_kinds::ExpressionKind::AssertionInstance
            && !ports.is_empty()
            && call.assertion_arguments().iter().all(|arg| {
                let Some(sym) = arg
                    .actual
                    .as_expression()
                    .and_then(|x| x.referenced_symbol())
                else {
                    return false;
                };
                ports.contains(&arg.port.id())
                    && (sym.name() == arg.port.name()
                        || outer
                            .and_then(|f| f.get(&arg.port.name().to_string()))
                            .and_then(|x| x.referenced_symbol())
                            .is_some_and(|o| o.id() == sym.id()))
            });
        one && same_args
    }

    pub(crate) fn prop(&mut self, n: SemNode<'d>) -> Option<Prop<'d>> {
        let a = n.as_assertion_expr()?;
        let kids = a.children();
        if self.is_seq_node(n) {
            let s = self.seq(n)?;
            return if has_clocked(&s) {
                self.mc_split(s)
            } else {
                Some(Prop::Seq(s))
            };
        }
        match a.kind() {
            AK::Simple => {
                // A property instance.
                let e = kids.first()?.as_expression()?;
                if e.kind() != sv_lang_kinds::ExpressionKind::AssertionInstance {
                    return Some(Prop::Seq(self.seq(n)?));
                }
                if e.is_recursive_property() == Some(true) {
                    self.fail(
                        "recursive property other than `p and (1 |=> self)` / `q or (p and (1 |=> self))` with the arguments unchanged (16.12.17)",
                    );
                    return None;
                }
                let body = *e.children().first()?;
                let _ = self.instance_frame(e);
                let r = self.prop(body);
                self.frames.pop();
                self.port_ids.pop();
                r
            }
            AK::Binary => {
                let op = a.op()?;
                match op {
                    11..=14 => {
                        let ante = self.seq(*kids.first()?)?;
                        let cons = Box::new(self.prop(*kids.get(1)?)?);
                        Some(Prop::Impl {
                            ante,
                            cons,
                            overlap: op == 11 || op == 13,
                            followed: op >= 13,
                        })
                    }
                    0 | 1 | 5 | 10 => {
                        if kids.len() == 2
                            && let Some(r) = self.recursive_tail(op, &kids)
                        {
                            return r;
                        }
                        let l = Box::new(self.prop(*kids.first()?)?);
                        let r = Box::new(self.prop(*kids.get(1)?)?);
                        Some(match op {
                            0 => Prop::And(l, r),
                            1 => Prop::Or(l, r),
                            5 => Prop::Iff(l, r),
                            _ => Prop::Implies(l, r),
                        })
                    }
                    6..=9 => {
                        let l = Box::new(self.prop(*kids.first()?)?);
                        let r = Box::new(self.prop(*kids.get(1)?)?);
                        let kind = match op {
                            6 => UntilKind::Until,
                            7 => UntilKind::SUntil,
                            8 => UntilKind::UntilWith,
                            _ => UntilKind::SUntilWith,
                        };
                        Some(Prop::Until { kind, l, r })
                    }
                    _ => {
                        self.fail("binary property operator");
                        None
                    }
                }
            }
            AK::Unary => {
                let op = a.op()?;
                let p = Box::new(self.prop(*kids.first()?)?);
                if op == 0 {
                    return Some(Prop::Not(p));
                }
                let (min, max) = self.temporal_range(n, op)?;
                Some(Prop::Temporal { op, min, max, p })
            }
            AK::StrongWeak => {
                let strong = self
                    .op_syntax(n)
                    .and_then(|s| s.first_token())
                    .is_some_and(|t| t.text() == "strong");
                let s = self.seq(*kids.first()?)?;
                Some(if strong {
                    Prop::Strong(s)
                } else {
                    Prop::Strength(s)
                })
            }
            AK::Abort => {
                let cond = kids.first()?.as_expression()?;
                let p = Box::new(self.prop(*kids.get(1)?)?);
                let tok = self
                    .op_syntax(n)
                    .and_then(|s| s.first_token())
                    .map(|t| t.text().to_string())
                    .unwrap_or_default();
                let accept = tok.contains("accept");
                let sync = tok.starts_with("sync_");
                Some(Prop::Abort {
                    cond,
                    accept,
                    sync,
                    p,
                })
            }
            AK::Conditional => {
                let cond = kids.first()?.as_expression()?;
                let then = Box::new(self.prop(*kids.get(1)?)?);
                let els = match kids.get(2) {
                    Some(k) => Some(Box::new(self.prop(*k)?)),
                    None => None,
                };
                Some(Prop::If { cond, then, els })
            }
            AK::Clocking if kids.len() == 2 => {
                // Clock flow (16.13.3): an event equal to the clock in scope changes nothing.
                let (c, p) = self.under_clock(&kids, |p, n| p.prop(n))?;
                if c == self.cur_clock {
                    Some(p)
                } else {
                    Some(Prop::Clocked(c, Box::new(p)))
                }
            }
            AK::DisableIff => {
                // `disable iff ($inferred_disable)`: the condition slang could not bind is the
                // (absent) default disable, so only the property is left.
                if kids.len() == 1 {
                    return self.prop(kids[0]);
                }
                self.fail("nested disable iff");
                None
            }
            AK::Case => {
                let mut syn = self.syntax(n)?;
                loop {
                    syn = match syn.kind() {
                        SynK::ParenthesizedPropertyExpr | SynK::SimplePropertyExpr => {
                            syn.children().next()?
                        }
                        SynK::PropertySpec => syn.children().last()?,
                        _ => break,
                    }
                }
                let subject = kids.first()?.as_expression()?;
                let mut pos = 1;
                let mut items = Vec::new();
                let mut has_default = false;
                for item in syn.children().skip(1) {
                    let parts = item.children().count();
                    if item.kind() == SynK::DefaultPropertyCaseItem {
                        // slang lists the default branch after all the items, wherever it was
                        // written.
                        has_default = true;
                    } else {
                        let n_exprs = parts.checked_sub(1)?;
                        let mut es = Vec::new();
                        for k in 0..n_exprs {
                            es.push(kids.get(pos + k)?.as_expression()?);
                        }
                        pos += n_exprs;
                        let body = self.prop(*kids.get(pos)?)?;
                        pos += 1;
                        items.push((es, body));
                    }
                }
                let default = if has_default {
                    Some(Box::new(self.prop(*kids.get(pos)?)?))
                } else {
                    None
                };
                Some(Prop::Case {
                    subject,
                    items,
                    default,
                })
            }
            k => {
                self.fail(&format!("{k:?} property expression"));
                None
            }
        }
    }

    /// The `[m:n]` of `nexttime[n]`, `always[m:n]`, `s_eventually[m:n]` (and the unranged forms).
    /// A sequence with clock changes as a property: `head ##d @(c) tail` becomes an `McSeq`
    /// chain (16.13.1). A clock change is legal only as the right operand of `##0` / `##1`.
    fn mc_split(&mut self, s: Seq<'d>) -> Option<Prop<'d>> {
        if !has_clocked(&s) {
            return Some(Prop::Seq(s));
        }
        match s {
            Seq::Clocked(c, r) => Some(Prop::Clocked(c, Box::new(self.mc_split(*r)?))),
            Seq::Cat {
                lhs: Some(l),
                min,
                max,
                rhs,
            } if max == Some(min) && min <= 1 && !has_clocked(&l) => match *rhs {
                Seq::Clocked(c, r) => Some(Prop::McSeq {
                    head: *l,
                    overlap: min == 0,
                    clock: c,
                    tail: Box::new(self.mc_split(*r)?),
                }),
                _ => {
                    self.fail("multiclocked sequence shape");
                    None
                }
            },
            _ => {
                self.fail(
                    "multiclocked sequence shape (differently clocked operands combine only with ##0 and ##1)",
                );
                None
            }
        }
    }

    fn temporal_range(&mut self, n: SemNode<'d>, op: i32) -> Option<(u32, Bound)> {
        let syn = self.op_syntax(n);
        let sel = syn.and_then(|s| {
            s.children().find(|c| {
                matches!(c.kind(), SynK::SimpleRangeSelect | SynK::BitSelect)
                    || matches!(c.kind(), SynK::IntegerLiteralExpression)
            })
        });
        match sel {
            Some(s) => {
                let r = self.range(s);
                if r.is_none() {
                    self.fail("temporal operator range that is not a constant");
                }
                r
            }
            // nexttime/s_nexttime without a range: one tick. always/eventually: unbounded.
            None if op == 1 || op == 2 => Some((1, Some(1))),
            None => Some((0, None)),
        }
    }

    /// Strip the clocking and `disable iff` wrappers and parse the property.
    pub(crate) fn root(&mut self, top: SemNode<'d>) -> Option<Root<'d>> {
        let mut node = top;
        let mut disable = Vec::new();
        loop {
            let a = node.as_assertion_expr()?;
            let kids = a.children();
            match a.kind() {
                // The clocking event itself is read by `assertion_clock`.
                AK::Clocking if kids.len() == 2 => node = kids[1],
                AK::DisableIff if kids.len() == 2 => {
                    disable.extend(kids[0].as_expression());
                    node = kids[1];
                }
                AK::DisableIff if kids.len() == 1 => node = kids[0],
                // A named property/sequence whose body carries the clocking or `disable iff`.
                AK::Simple if kids.len() == 1 => {
                    let Some(e) = kids[0].as_expression() else {
                        break;
                    };
                    if e.kind() != sv_lang_kinds::ExpressionKind::AssertionInstance {
                        break;
                    }
                    let Some(body) = e.children().first().copied() else {
                        break;
                    };
                    let wraps = body
                        .as_assertion_expr()
                        .is_some_and(|b| matches!(b.kind(), AK::Clocking | AK::DisableIff));
                    if !wraps {
                        break;
                    }
                    let _ = self.instance_frame(e);
                    node = body;
                }
                _ => break,
            }
        }
        let prop = self.prop(node)?;
        let local_inits = std::mem::take(&mut self.local_inits);
        Some(Root {
            disable,
            prop,
            local_inits,
            clocks: std::mem::take(&mut self.clocks),
        })
    }
}

trait SeqLike {
    fn is_sequence_like(&self) -> bool;
}

impl SeqLike for SynK {
    fn is_sequence_like(&self) -> bool {
        matches!(
            self,
            SynK::SimpleSequenceExpr
                | SynK::DelayedSequenceExpr
                | SynK::ParenthesizedSequenceExpr
                | SynK::IntersectSequenceExpr
                | SynK::WithinSequenceExpr
                | SynK::AndSequenceExpr
                | SynK::OrSequenceExpr
                | SynK::ThroughoutSequenceExpr
                | SynK::FirstMatchSequenceExpr
                | SynK::ClockingSequenceExpr
        )
    }
}
