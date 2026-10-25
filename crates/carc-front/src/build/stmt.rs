// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Procedural blocks, continuous assignments and statements.

use carc_ast::{NodeId, NodeKind, VAlwaysKwd, VCaseType, VDisplayType, VEdgeType};
use carc_util::FileLineId;
use sv_lang::{EdgeKind, ProceduralBlockKind, Statement, Symbol, TimingControl};
use sv_lang_kinds::{ExpressionKind, StatementKind, TimingControlKind};

use super::Builder;

impl<'a, 'd> Builder<'a, 'd> {
    /// `ASSIGNW` inside an `ALWAYS [cont_assign]`.
    pub(crate) fn make_assign_w(&mut self, fl: FileLineId, rhs: NodeId, lhs: NodeId) -> NodeId {
        let a = self.ast.new_node(NodeKind::AssignW, fl);
        let dt = self.ast.dtype(lhs);
        self.ast.set_dtype(a, dt);
        self.ast.add_op1p(a, rhs);
        self.ast.add_op2p(a, lhs);
        let w = self.ast.new_node(NodeKind::Always, fl);
        self.ast.always_data_mut(w).keyword = VAlwaysKwd::CONT_ASSIGN;
        self.ast.add_op2p(w, a);
        w
    }

    /// A `ContinuousAssign` member.
    pub(crate) fn build_cont_assign(&mut self, m: Symbol<'d>) -> Option<NodeId> {
        let a = m.continuous_assign_assignment()?;
        let fl = self.fl(a.source_range());
        let ops = a.operands();
        let lhs = self.expr(*ops.first()?, true)?;
        let rhs = self.expr(*ops.get(1)?, false)?;
        Some(self.make_assign_w(fl, rhs, lhs))
    }

    /// An `initial`/`always*` block.
    pub(crate) fn build_procedural_block(&mut self, m: Symbol<'d>) -> Option<NodeId> {
        let fl = FileLineId::NONE;
        let body = m.body()?;
        let kind = m.procedural_block_procedure_kind();
        if kind == ProceduralBlockKind::Initial {
            let n = self.ast.new_node(NodeKind::Initial, fl);
            for s in self.stmts(body) {
                self.ast.add_op2p(n, s); // NodeProcedure::stmtsp
            }
            return Some(n);
        }
        let kwd = match kind {
            ProceduralBlockKind::Always => VAlwaysKwd::ALWAYS,
            ProceduralBlockKind::AlwaysFF => VAlwaysKwd::ALWAYS_FF,
            ProceduralBlockKind::AlwaysComb => VAlwaysKwd::ALWAYS_COMB,
            ProceduralBlockKind::AlwaysLatch => VAlwaysKwd::ALWAYS_LATCH,
            other => {
                self.unsupported(fl, &format!("{other:?} procedural block"));
                return None;
            }
        };
        let w = self.ast.new_node(NodeKind::Always, fl);
        self.ast.always_data_mut(w).keyword = kwd;
        let mut body = body;
        if body.kind() == StatementKind::Timed {
            let tc = body.timing_control()?;
            let st = self.sentree(tc)?;
            self.ast.add_op1p(w, st);
            body = body.body()?;
        } else if matches!(
            kind,
            ProceduralBlockKind::Always | ProceduralBlockKind::AlwaysFF
        ) {
            self.unsupported(fl, "always block without an event control");
            return None;
        }
        for s in self.stmts(body) {
            self.ast.add_op2p(w, s);
        }
        Some(w)
    }

    fn sentree(&mut self, tc: TimingControl<'d>) -> Option<NodeId> {
        let fl = FileLineId::NONE;
        let tree = self.ast.new_node(NodeKind::SenTree, fl);
        let mut events = Vec::new();
        match tc.kind() {
            TimingControlKind::SignalEvent => events.push(tc),
            TimingControlKind::EventList => {
                for c in tc.children() {
                    match c.as_timing_control() {
                        Some(t) if t.kind() == TimingControlKind::SignalEvent => events.push(t),
                        _ => {
                            self.unsupported(fl, "event list member");
                            return None;
                        }
                    }
                }
            }
            k => {
                self.unsupported(fl, &format!("{k:?} timing control"));
                return None;
            }
        }
        for ev in events {
            let edge = match ev.edge() {
                EdgeKind::None => VEdgeType::CHANGED,
                EdgeKind::PosEdge => VEdgeType::POSEDGE,
                EdgeKind::NegEdge => VEdgeType::NEGEDGE,
                EdgeKind::BothEdges => VEdgeType::BOTHEDGE,
            };
            let ex = ev.children().into_iter().find_map(|c| c.as_expression())?;
            let x = self.expr(ex, false)?;
            let item = self.ast.new_node(NodeKind::SenItem, fl);
            self.ast.sen_item_data_mut(item).edge_type = edge;
            self.ast.add_op1p(item, x);
            self.ast.add_op1p(tree, item);
        }
        Some(tree)
    }

    /// The nodes a statement lowers to (lists flatten, empty statements vanish).
    pub(crate) fn stmts(&mut self, s: Statement<'d>) -> Vec<NodeId> {
        let fl = self.fl(s.source_range());
        match s.kind() {
            StatementKind::Empty => Vec::new(),
            StatementKind::List => s
                .statements()
                .into_iter()
                .flat_map(|c| self.stmts(c))
                .collect(),
            StatementKind::Block => {
                let b = self.ast.new_node(NodeKind::Begin, fl);
                self.ast.begin_data_mut(b).unnamed = true;
                let kids = s.statements();
                for c in kids {
                    for n in self.stmts(c) {
                        self.ast.add_op2p(b, n);
                    }
                }
                vec![b]
            }
            StatementKind::ExpressionStatement => self.expr_stmt(s, fl).into_iter().collect(),
            StatementKind::Conditional => self.if_stmt(s, fl).into_iter().collect(),
            StatementKind::Case => self.case_stmt(s, fl).into_iter().collect(),
            k => {
                self.unsupported(fl, &format!("{k:?} statement"));
                Vec::new()
            }
        }
    }

    fn expr_stmt(&mut self, s: Statement<'d>, fl: FileLineId) -> Option<NodeId> {
        let e = s.expr()?;
        match e.kind() {
            ExpressionKind::Assignment => {
                if e.assignment_op().is_some() {
                    self.unsupported(fl, "compound assignment");
                    return None;
                }
                let ops = e.operands();
                let lhs = self.expr(*ops.first()?, true)?;
                let rhs = self.expr(*ops.get(1)?, false)?;
                let kind = if e.is_nonblocking() == Some(true) {
                    NodeKind::AssignDly
                } else {
                    NodeKind::Assign
                };
                let n = self.ast.new_node(kind, fl);
                let dt = self.ast.dtype(lhs);
                self.ast.set_dtype(n, dt);
                self.ast.add_op1p(n, rhs);
                self.ast.add_op2p(n, lhs);
                Some(n)
            }
            ExpressionKind::Call => self.system_task(e, fl),
            k => {
                self.unsupported(fl, &format!("{k:?} statement expression"));
                None
            }
        }
    }

    fn system_task(&mut self, e: sv_lang::Expression<'d>, fl: FileLineId) -> Option<NodeId> {
        let name = e.call_subroutine_name().unwrap_or_default();
        match name.as_str() {
            "$display" | "$write" => {
                let args = e.operands();
                let mut text = String::new();
                let mut rest = &args[..];
                if let Some(first) = args.first() {
                    let mut f = *first;
                    while f.kind() == ExpressionKind::Conversion {
                        f = *f.operands().first()?;
                    }
                    if f.kind() == ExpressionKind::StringLiteral {
                        text = f.string_literal_value().unwrap_or_default();
                        rest = &args[1..];
                    }
                }
                // `$display` newline is carried by the DISPLAY type (V3Const addNewline), not the
                // format text.
                let fmt = self.ast.new_node(NodeKind::SFormatF, fl);
                let sdt = self
                    .dtt
                    .find_basic(self.ast, fl, carc_ast::VBasicDTypeKwd::STRING);
                self.ast.set_dtype(fmt, Some(sdt));
                self.ast.s_format_f_data_mut(fmt).text = text;
                self.ast.s_format_f_data_mut(fmt).hidden = true; // $display's format is [HID]
                for a in rest {
                    let mut x = self.expr(*a, false)?;
                    if self.ast.is_signed(x) {
                        // V3Width visit(SFormatF): record the signedness at elaboration time.
                        let arg = self.ast.new_node(NodeKind::SFormatArg, fl);
                        self.ast.s_format_arg_data_mut(arg).format_attr =
                            carc_ast::VFormatAttr(u32::from(b'~'));
                        self.ast.dtype_from(arg, x);
                        self.ast.add_op1p(arg, x);
                        x = arg;
                    }
                    self.ast.add_op1p(fmt, x);
                }
                let d = self.ast.new_node(NodeKind::Display, fl);
                self.ast.display_data_mut(d).display_type =
                    VDisplayType(u32::from(name == "$write"));
                self.ast.add_op1p(d, fmt);
                Some(d)
            }
            "$finish" => Some(self.ast.new_node(NodeKind::Finish, fl)),
            "$stop" => Some(self.ast.new_node(NodeKind::Stop, fl)),
            _ => {
                self.unsupported(fl, &format!("call to '{name}'"));
                None
            }
        }
    }

    fn if_stmt(&mut self, s: Statement<'d>, fl: FileLineId) -> Option<NodeId> {
        let conds = s.conditions();
        if conds.len() != 1 {
            self.unsupported(fl, "multi-condition or pattern if");
            return None;
        }
        let c = self.expr(conds[0].expr(), false)?;
        let n = self.ast.new_node(NodeKind::If, fl);
        self.ast.add_op1p(n, c);
        if let Some(t) = s.then_branch() {
            for x in self.stmts(t) {
                self.ast.add_op2p(n, x);
            }
        }
        if let Some(t) = s.else_branch() {
            for x in self.stmts(t) {
                self.ast.add_op3p(n, x);
            }
        }
        Some(n)
    }

    fn case_stmt(&mut self, s: Statement<'d>, fl: FileLineId) -> Option<NodeId> {
        use sv_lang::CaseStatementCondition as C;
        let ct = match s.case_condition()? {
            C::Normal => VCaseType::CASE,
            C::WildcardXOrZ => VCaseType::CASEX,
            C::WildcardJustZ => VCaseType::CASEZ,
            C::Inside => {
                self.unsupported(fl, "case inside");
                return None;
            }
        };
        let sel = self.expr(s.expr()?, false)?;
        let n = self.ast.new_node(NodeKind::Case, fl);
        self.ast.case_data_mut(n).case_type = ct;
        self.ast.add_op1p(n, sel);
        for item in s.case_items() {
            let ci = self.ast.new_node(NodeKind::CaseItem, fl);
            for e in item.expressions() {
                let x = self.expr(e, false)?;
                self.ast.add_op1p(ci, x);
            }
            for x in self.stmts(item.stmt()) {
                self.ast.add_op2p(ci, x);
            }
            self.ast.add_op2p(n, ci);
        }
        if let Some(d) = s.default_case() {
            let ci = self.ast.new_node(NodeKind::CaseItem, fl);
            for x in self.stmts(d) {
                self.ast.add_op2p(ci, x);
            }
            self.ast.add_op2p(n, ci);
        }
        Some(n)
    }
}
