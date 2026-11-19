// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! VPI objects of a concurrent assertion's property and sequence tree (`--vpi`, IEEE 1800-2023
//! 37.50 to 37.56): the property specification, its property and sequence expressions
//! (`vpiOperation` with `vpiOpType`, `vpiOperand`), the clocking event and the `disable iff`
//! condition.
//!
//! The tree is the engine's own (`sva_ast.rs`): named properties and sequences are already
//! expanded into their bodies and a few engine rewrites apply (a nested clocking event is not kept
//! as an expression), so what VPI sees is the property as the engine evaluates it.
use crate::defs::vpiexpr::{ExprBuilder, Frag, K_VALUE};
use sv_lang::Symbol as SSym;
use crate::sva_ast::{Bound, MatchItem, Prop, RepKind, Root, Seq, UntilKind};
use carc_ir::VpiObj;
use sv_lang::TimingControl;
use sv_lang_kinds::{AssertionExprKind as AK, TimingControlKind as TK};

const VPI_PROPERTY: i32 = 718;
const VPI_PROPERTY_SPEC: i32 = 656;
const VPI_PROPERTY_EXPR: i32 = 657;
const VPI_CLOCKED_SEQ: i32 = 659;
const VPI_CLOCKED_PROP: i32 = 902;
const VPI_MULTICLOCK_SEQ: i32 = 658;
const VPI_CASE_PROPERTY: i32 = 662;
const VPI_CASE_PROPERTY_ITEM: i32 = 905;
const VPI_CLOCKING_EVENT: i32 = 690;
const VPI_DISABLE_CONDITION: i32 = 689;
const VPI_IS_CLOCK_INFERRED: i32 = 649;
const VPI_OP_STRONG: i32 = 656;
const VPI_EXPR: i32 = 102;
const VPI_CONDITION: i32 = 71;
const VPI_MATCH_ITEM: i32 = 741;
const VPI_CONSTANT: i32 = 7;
const VPI_CONST_TYPE: i32 = 40;
const VPI_DEC_CONST: i32 = 1;
const VPI_UNBOUNDED_CONST: i32 = 10;
const VPI_SIZE: i32 = 4;
const VPI_ASSIGNMENT: i32 = 3;
const VPI_LHS: i32 = 77;
const VPI_RHS: i32 = 82;
// Operator types (`vpiOpType`).
const NOT_OP: i32 = 3;
const NEXTTIME_OP: i32 = 89;
const ALWAYS_OP: i32 = 90;
const EVENTUALLY_OP: i32 = 91;
const UNTIL_OP: i32 = 92;
const UNTIL_WITH_OP: i32 = 93;
const IMPLIES_OP: i32 = 94;
const IFF_OP: i32 = 68;
const IF_OP: i32 = 77;
const IF_ELSE_OP: i32 = 78;
const COMP_AND_OP: i32 = 79;
const COMP_OR_OP: i32 = 80;
const OVERLAP_IMPLY_OP: i32 = 52;
const NON_OVERLAP_IMPLY_OP: i32 = 51;
const OVERLAP_FOLLOWED_BY_OP: i32 = 87;
const NON_OVERLAP_FOLLOWED_BY_OP: i32 = 88;
const ACCEPT_ON_OP: i32 = 83;
const REJECT_ON_OP: i32 = 84;
const SYNC_ACCEPT_ON_OP: i32 = 85;
const SYNC_REJECT_ON_OP: i32 = 86;
const UNARY_CYCLE_DELAY_OP: i32 = 53;
const CYCLE_DELAY_OP: i32 = 54;
const INTERSECT_OP: i32 = 55;
const FIRST_MATCH_OP: i32 = 56;
const THROUGHOUT_OP: i32 = 57;
const WITHIN_OP: i32 = 58;
const REPEAT_OP: i32 = 59;
const CONSECUTIVE_REPEAT_OP: i32 = 60;
const GOTO_REPEAT_OP: i32 = 61;
const EVENT_OR_OP: i32 = 35;
const POSEDGE_OP: i32 = 39;
const NEGEDGE_OP: i32 = 40;

struct Tree<'b, 'd> {
    eb: ExprBuilder<'b, 'd>,
}

impl<'d> Tree<'_, 'd> {
    fn op(&mut self, op: i32, operands: Vec<u32>) -> u32 {
        self.eb.op_of(op, operands, 0)
    }

    fn num(&mut self, v: u32) -> u32 {
        self.eb.frag.push(VpiObj {
            ty: VPI_CONSTANT,
            ints: vec![(VPI_CONST_TYPE, VPI_DEC_CONST), (VPI_SIZE, 32)],
            strs: vec![(K_VALUE, v.to_string())],
            ..VpiObj::default()
        })
    }

    /// A repeat or delay bound: a number, or the unbounded constant (`$`).
    fn bound(&mut self, b: Bound) -> u32 {
        match b {
            Some(v) => self.num(v),
            None => self.eb.frag.push(VpiObj {
                ty: VPI_CONSTANT,
                ints: vec![(VPI_CONST_TYPE, VPI_UNBOUNDED_CONST)],
                ..VpiObj::default()
            }),
        }
    }

    /// `left` and, when different, `right`: the range operands of a delay or repetition.
    fn range(&mut self, min: u32, max: Bound, out: &mut Vec<u32>) {
        out.push(self.num(min));
        if max != Some(min) {
            out.push(self.bound(max));
        }
    }

    fn seq(&mut self, s: &Seq<'d>) -> u32 {
        match s {
            Seq::Bool(e) => self.eb.expr(*e),
            Seq::Cat { lhs, min, max, rhs } => {
                let mut ops = Vec::new();
                if let Some(l) = lhs {
                    ops.push(self.seq(l));
                }
                ops.push(self.seq(rhs));
                self.range(*min, *max, &mut ops);
                self.op(
                    if lhs.is_some() {
                        CYCLE_DELAY_OP
                    } else {
                        UNARY_CYCLE_DELAY_OP
                    },
                    ops,
                )
            }
            Seq::Rep { s, kind, min, max } => {
                let mut ops = vec![self.seq(s)];
                self.range(*min, *max, &mut ops);
                self.op(
                    match kind {
                        RepKind::Consec => CONSECUTIVE_REPEAT_OP,
                        RepKind::Goto => GOTO_REPEAT_OP,
                        RepKind::NonConsec => REPEAT_OP,
                    },
                    ops,
                )
            }
            Seq::And(a, b) => self.bin(COMP_AND_OP, a, b),
            Seq::Or(a, b) => self.bin(COMP_OR_OP, a, b),
            Seq::Intersect(a, b) => self.bin(INTERSECT_OP, a, b),
            Seq::Within(a, b) => self.bin(WITHIN_OP, a, b),
            Seq::Throughout(e, s) => {
                let c = self.eb.expr(*e);
                let s = self.seq(s);
                self.op(THROUGHOUT_OP, vec![c, s])
            }
            Seq::FirstMatch(s) => {
                let s = self.seq(s);
                self.op(FIRST_MATCH_OP, vec![s])
            }
            Seq::Match(s, items) => {
                let inner = self.seq(s);
                let items: Vec<u32> = items.iter().map(|i| self.item(i)).collect();
                // The match items hang off the sequence expression they follow (37.54).
                self.eb.frag.objs[inner as usize]
                    .iters
                    .push((VPI_MATCH_ITEM, items));
                inner
            }
            Seq::Clocked(_, s) => {
                let e = self.seq(s);
                self.eb.frag.push(VpiObj {
                    ty: VPI_CLOCKED_SEQ,
                    rels: vec![(VPI_EXPR, e)],
                    ..VpiObj::default()
                })
            }
        }
    }

    fn bin(&mut self, op: i32, a: &Seq<'d>, b: &Seq<'d>) -> u32 {
        let (a, b) = (self.seq(a), self.seq(b));
        self.op(op, vec![a, b])
    }

    /// A match item: `var = expr` (an assignment) or a subroutine call.
    fn item(&mut self, i: &MatchItem<'d>) -> u32 {
        let Some(var) = i.var else {
            return self.eb.expr(i.rhs);
        };
        let rhs = self.eb.expr(i.rhs);
        let lhs = match i.left {
            Some(l) => self.eb.expr(l),
            None => self.eb.frag.push(VpiObj {
                ty: 48,
                name: Some(var.name().to_string()),
                ..VpiObj::default()
            }),
        };
        self.eb.frag.push(VpiObj {
            ty: VPI_ASSIGNMENT,
            rels: vec![(VPI_LHS, lhs), (VPI_RHS, rhs)],
            ..VpiObj::default()
        })
    }

    fn strong(&mut self, o: u32, strong: bool) {
        if strong {
            self.eb.frag.objs[o as usize].ints.push((VPI_OP_STRONG, 1));
        }
    }

    fn prop(&mut self, p: &Prop<'d>) -> u32 {
        match p {
            Prop::Seq(s) => self.seq(s),
            Prop::Not(p) => {
                let p = self.prop(p);
                self.op(NOT_OP, vec![p])
            }
            Prop::And(a, b) => self.pbin(COMP_AND_OP, a, b),
            Prop::Or(a, b) => self.pbin(COMP_OR_OP, a, b),
            Prop::Iff(a, b) => self.pbin(IFF_OP, a, b),
            Prop::Implies(a, b) => self.pbin(IMPLIES_OP, a, b),
            Prop::Impl {
                ante,
                cons,
                overlap,
                followed,
            } => {
                let a = self.seq(ante);
                let c = self.prop(cons);
                let op = match (followed, overlap) {
                    (false, true) => OVERLAP_IMPLY_OP,
                    (false, false) => NON_OVERLAP_IMPLY_OP,
                    (true, true) => OVERLAP_FOLLOWED_BY_OP,
                    (true, false) => NON_OVERLAP_FOLLOWED_BY_OP,
                };
                self.op(op, vec![a, c])
            }
            Prop::If { cond, then, els } => {
                let c = self.eb.expr(*cond);
                let t = self.prop(then);
                match els {
                    Some(e) => {
                        let e = self.prop(e);
                        self.op(IF_ELSE_OP, vec![c, t, e])
                    }
                    None => self.op(IF_OP, vec![c, t]),
                }
            }
            Prop::Case {
                subject,
                items,
                default,
            } => {
                let cond = self.eb.expr(*subject);
                let mut its = Vec::new();
                for (exprs, body) in items {
                    let ex: Vec<u32> = exprs.iter().map(|e| self.eb.expr(*e)).collect();
                    let b = self.prop(body);
                    its.push(self.eb.frag.push(VpiObj {
                        ty: VPI_CASE_PROPERTY_ITEM,
                        rels: vec![(VPI_PROPERTY_EXPR, b)],
                        iters: vec![(VPI_EXPR, ex)],
                        ..VpiObj::default()
                    }));
                }
                if let Some(d) = default {
                    // The default item has no expression (37.52 detail 5).
                    let b = self.prop(d);
                    its.push(self.eb.frag.push(VpiObj {
                        ty: VPI_CASE_PROPERTY_ITEM,
                        rels: vec![(VPI_PROPERTY_EXPR, b)],
                        ..VpiObj::default()
                    }));
                }
                self.eb.frag.push(VpiObj {
                    ty: VPI_CASE_PROPERTY,
                    rels: vec![(VPI_CONDITION, cond)],
                    iters: vec![(VPI_CASE_PROPERTY_ITEM, its)],
                    ..VpiObj::default()
                })
            }
            Prop::Temporal { op, min, max, p } => {
                let body = self.prop(p);
                let mut ops = vec![body];
                // nexttime: the count only when it is not 1; always and eventually: the range.
                let (vop, strong) = match op {
                    1 | 2 => {
                        if *min != 1 {
                            ops.push(self.num(*min));
                        }
                        (NEXTTIME_OP, *op == 2)
                    }
                    3 | 4 => {
                        if *min != 0 || max.is_some() {
                            self.range(*min, *max, &mut ops);
                            if ops.len() == 2 {
                                ops.push(ops[1]);
                            }
                        }
                        (ALWAYS_OP, *op == 4)
                    }
                    _ => {
                        if *min != 0 || max.is_some() {
                            self.range(*min, *max, &mut ops);
                            if ops.len() == 2 {
                                ops.push(ops[1]);
                            }
                        }
                        (EVENTUALLY_OP, *op == 6)
                    }
                };
                let o = self.op(vop, ops);
                self.strong(o, strong);
                o
            }
            Prop::Until { kind, l, r } => {
                let (a, b) = (self.prop(l), self.prop(r));
                let (op, strong) = match kind {
                    UntilKind::Until => (UNTIL_OP, false),
                    UntilKind::SUntil => (UNTIL_OP, true),
                    UntilKind::UntilWith => (UNTIL_WITH_OP, false),
                    UntilKind::SUntilWith => (UNTIL_WITH_OP, true),
                };
                let o = self.op(op, vec![a, b]);
                self.strong(o, strong);
                o
            }
            Prop::Abort {
                cond,
                accept,
                sync,
                p,
            } => {
                let c = self.eb.expr(*cond);
                let p = self.prop(p);
                let op = match (accept, sync) {
                    (true, false) => ACCEPT_ON_OP,
                    (false, false) => REJECT_ON_OP,
                    (true, true) => SYNC_ACCEPT_ON_OP,
                    (false, true) => SYNC_REJECT_ON_OP,
                };
                self.op(op, vec![c, p])
            }
            Prop::Strength(s) => self.seq(s),
            Prop::Strong(s) => {
                let o = self.seq(s);
                self.strong(o, true);
                o
            }
            Prop::Clocked(_, p) => {
                let e = self.prop(p);
                self.eb.frag.push(VpiObj {
                    ty: VPI_CLOCKED_PROP,
                    rels: vec![(VPI_PROPERTY_EXPR, e)],
                    ..VpiObj::default()
                })
            }
            Prop::McSeq { head, tail, .. } => {
                let h = self.seq(head);
                let hc = self.eb.frag.push(VpiObj {
                    ty: VPI_CLOCKED_SEQ,
                    rels: vec![(VPI_EXPR, h)],
                    ..VpiObj::default()
                });
                let t = self.prop(tail);
                self.eb.frag.push(VpiObj {
                    ty: VPI_MULTICLOCK_SEQ,
                    iters: vec![(VPI_CLOCKED_SEQ, vec![hc, t])],
                    ..VpiObj::default()
                })
            }
        }
    }

    fn pbin(&mut self, op: i32, a: &Prop<'d>, b: &Prop<'d>) -> u32 {
        let (a, b) = (self.prop(a), self.prop(b));
        self.op(op, vec![a, b])
    }

    /// The expression of a clocking event: `posedge x`, `a or b`, `x`.
    fn event(&mut self, tc: TimingControl<'d>) -> Option<u32> {
        match tc.kind() {
            TK::SignalEvent => {
                let e = tc
                    .children()
                    .into_iter()
                    .find_map(|c| c.as_expression())?;
                let o = self.eb.expr(e);
                Some(match tc.edge() {
                    sv_lang::EdgeKind::PosEdge => self.op(POSEDGE_OP, vec![o]),
                    sv_lang::EdgeKind::NegEdge => self.op(NEGEDGE_OP, vec![o]),
                    _ => o,
                })
            }
            TK::EventList => {
                let ops: Vec<u32> = tc
                    .children()
                    .into_iter()
                    .filter_map(|c| c.as_timing_control())
                    .filter_map(|c| self.event(c))
                    .collect();
                (!ops.is_empty()).then(|| self.op(EVENT_OR_OP, ops))
            }
            _ => None,
        }
    }
}

/// The objects of the assertion statement `s` whose property tree is `root`: the patch object
/// (index 0) carries `vpiProperty`, `vpiClockingEvent`, `vpiDisableCondition` and
/// `vpiIsClockInferred`.
pub(crate) fn build<'d>(body: SSym<'d>, root: &Root<'d>, s: sv_lang::Statement<'d>) -> Frag {
    let mut frag = Frag::new();
    let mut t = Tree {
        eb: ExprBuilder {
            frag: &mut frag,
            body,
        },
    };
    // The leading clocking event, as the engine finds it (`Lower::assertion_clock`).
    let mut clock = None;
    let mut node = s.as_sem_node().children().first().copied();
    while let Some(n) = node {
        let Some(a) = n.as_assertion_expr() else {
            break;
        };
        let kids = a.children();
        match a.kind() {
            AK::Clocking => {
                clock = kids.first().and_then(|k| k.as_timing_control());
                break;
            }
            AK::DisableIff if kids.len() == 2 => node = Some(kids[1]),
            AK::Simple => {
                let inst = kids
                    .first()
                    .and_then(|k| k.as_expression())
                    .filter(|e| e.kind() == sv_lang_kinds::ExpressionKind::AssertionInstance);
                node = inst.and_then(|e| e.children().first().copied());
            }
            _ => break,
        }
    }
    let ev = clock.and_then(|c| t.event(c));
    let dis = root.disable.first().map(|d| t.eb.expr(*d));
    let top = t.prop(&root.prop);
    let mut spec = VpiObj {
        ty: VPI_PROPERTY_SPEC,
        rels: vec![(VPI_PROPERTY_EXPR, top)],
        ..VpiObj::default()
    };
    if let Some(e) = ev {
        spec.rels.push((VPI_CLOCKING_EVENT, e));
    }
    if let Some(d) = dis {
        spec.rels.push((VPI_DISABLE_CONDITION, d));
    }
    let spec = frag.push(spec);
    let patch = &mut frag.objs[0];
    patch.rels.push((VPI_PROPERTY, spec));
    if let Some(e) = ev {
        patch.rels.push((VPI_CLOCKING_EVENT, e));
    }
    if let Some(d) = dis {
        patch.rels.push((VPI_DISABLE_CONDITION, d));
    }
    patch
        .ints
        .push((VPI_IS_CLOCK_INFERRED, i32::from(ev.is_none())));
    frag
}
