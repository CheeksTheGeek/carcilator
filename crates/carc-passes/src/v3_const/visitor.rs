// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! `ConstVisitor` state, construction, entry-point driver and the default visit
//! (V3Const.cpp:930-1000, 4658-4742).

use std::collections::{HashMap, HashSet};

use carc_ast::{AsVisitorDyn, Ast, Group, NodeId, NodeKind as K, V3Number};
use carc_util::{FileLineId, Severity};

use super::astx as ax;
use super::mk::Mk;
use crate::Ctx;

/// `ConstVisitor::ProcMode`
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ProcMode {
    ParamsNoWarn,
    Params,
    Generate,
    Live,
    VWarn,
    VNoWarn,
    VExpensive,
    Cpp,
}

/// `class ConstVisitor` (V3Const.cpp:930)
pub(super) struct ConstVisitor<'a> {
    pub(super) ctx: &'a mut Ctx,
    pub(super) mk: Mk,
    pub(super) params: bool,
    pub(super) required: bool,
    pub(super) wremove: bool,
    pub(super) warn: bool,
    pub(super) do_expensive: bool,
    pub(super) do_cpp: bool,
    pub(super) do_n_const: bool,
    pub(super) do_v: bool,
    pub(super) do_generate: bool,
    pub(super) convert_logic_to_bit: bool,
    pub(super) has_jump_delay: bool,
    pub(super) has_loop_test: bool,
    pub(super) under_rec_func: bool,
    pub(super) modp: Option<NodeId>,
    pub(super) selp: Option<NodeId>,
    pub(super) scopep: Option<NodeId>,
    pub(super) attrp: Option<NodeId>,
    pub(super) stat_bit_op_reduction: f64,
    pub(super) stat_concat_merge: f64,
    pub(super) stat_cond_expr_redundant: f64,
    pub(super) stat_if_cond_expr_redundant: f64,
    pub(super) stat_member_access_visits: f64,
    pub(super) global_pass: bool,
    pub(super) concswap_prefix: String,
    pub(super) concswap_count: u32,
    pub(super) concswap_mult: HashMap<String, u32>,
    pub(super) contains_member_access: HashMap<NodeId, bool>,
    pub(super) recursing_enum_items: HashSet<NodeId>,
    pub(super) used_jump_blocks: HashSet<NodeId>,
    /// Stand-in for `FileLine::modifyWarnOff(INFINITELOOP, true)`: no per-FileLine warning
    /// state exists in carc-util, so the visitor remembers which lines were silenced.
    pub(super) infinite_loop_off: HashSet<FileLineId>,
}

impl<'a> ConstVisitor<'a> {
    /// `ConstVisitor(pmode, globalPass)` (V3Const.cpp:4701)
    pub(super) fn new(
        ast: &Ast,
        start: NodeId,
        ctx: &'a mut Ctx,
        pmode: ProcMode,
        global_pass: bool,
    ) -> Self {
        let mut v = ConstVisitor {
            mk: Mk::new(ast, start),
            ctx,
            params: false,
            required: false,
            wremove: true,
            warn: false,
            do_expensive: false,
            do_cpp: false,
            do_n_const: false,
            do_v: false,
            do_generate: false,
            convert_logic_to_bit: false,
            has_jump_delay: false,
            has_loop_test: false,
            under_rec_func: false,
            modp: None,
            selp: None,
            scopep: None,
            attrp: None,
            stat_bit_op_reduction: 0.0,
            stat_concat_merge: 0.0,
            stat_cond_expr_redundant: 0.0,
            stat_if_cond_expr_redundant: 0.0,
            stat_member_access_visits: 0.0,
            global_pass,
            concswap_prefix: String::new(),
            concswap_count: 0,
            concswap_mult: HashMap::new(),
            contains_member_access: HashMap::new(),
            recursing_enum_items: HashSet::new(),
            used_jump_blocks: HashSet::new(),
            infinite_loop_off: HashSet::new(),
        };
        if global_pass {
            v.concswap_prefix = format!("__Vconcswap_{}", v.ctx.globals.global_pass_num);
            v.ctx.globals.global_pass_num += 1;
        }
        match pmode {
            ProcMode::ParamsNoWarn => {
                v.do_v = true;
                v.do_n_const = true;
                v.params = true;
                v.required = false;
            }
            ProcMode::Params => {
                v.do_v = true;
                v.do_n_const = true;
                v.params = true;
                v.required = true;
            }
            ProcMode::Generate => {
                v.do_v = true;
                v.do_n_const = true;
                v.params = true;
                v.required = true;
                v.do_generate = true;
            }
            ProcMode::Live => {}
            ProcMode::VWarn => {
                v.do_v = true;
                v.do_n_const = true;
                v.warn = true;
                v.convert_logic_to_bit = true;
            }
            ProcMode::VNoWarn => {
                v.do_v = true;
                v.do_n_const = true;
            }
            ProcMode::VExpensive => {
                v.do_v = true;
                v.do_n_const = true;
                v.do_expensive = true;
            }
            ProcMode::Cpp => {
                v.do_v = false;
                v.do_n_const = true;
                v.do_cpp = true;
            }
        }
        // Number ops consult the global `v3Global.constRemoveXs()`
        let mut o = carc_number::opts::get();
        o.const_remove_xs = v.ctx.globals.const_remove_xs;
        carc_number::opts::set(o);
        v
    }

    /// `~ConstVisitor()` statistics (V3Const.cpp:4721)
    pub(super) fn finish(self) {
        let st = &mut self.ctx.diag.stats;
        if self.do_cpp {
            if self.global_pass {
                st.add(
                    "Optimizations, Const bit op reduction",
                    self.stat_bit_op_reduction,
                );
            } else {
                st.add_sum(
                    "Optimizations, Const bit op reduction",
                    self.stat_bit_op_reduction,
                );
            }
        }
        st.add_sum(
            "Optimizations, Cond redundant expressions",
            self.stat_cond_expr_redundant,
        );
        st.add_sum(
            "Optimizations, If cond redundant expressions",
            self.stat_if_cond_expr_redundant,
        );
        st.add_sum("Optimizations, Concat merges", self.stat_concat_merge);
        st.add_sum(
            "Optimizations, Member access predicate node visits",
            self.stat_member_access_visits,
        );
    }

    /// `mainAcceptEdit` (V3Const.cpp:4737) with `AstNode::iterateSubtreeReturnEdits`
    /// (V3Ast.cpp:1188).
    pub(super) fn main_accept_edit(&mut self, ast: &mut Ast, nodep: NodeId) -> NodeId {
        // VIsCached::clearCacheTree(): the purity cache is not stored, nothing to clear.
        let result = if ast.kind(nodep) == K::Netlist {
            ast.accept(self.as_visitor_dyn(), nodep);
            nodep
        } else if ast.back(nodep).is_none() {
            // Standalone tree: wrap in a shim so replacement can be tracked
            let fl = ast.fileline(nodep);
            let tempp = ast.new_node(K::Begin, fl);
            ast.begin_data_mut(tempp).name = "[EditWrapper]".into();
            ast.set_op(tempp, ax::op_slot(K::Begin, "stmtsp"), nodep);
            let first = ax::opt(ast, tempp, "stmtsp").expect("wrapped node");
            ast.accept(self.as_visitor_dyn(), first);
            let stmtsp = ax::opt(ast, tempp, "stmtsp").expect("edit wrapper emptied");
            let out = ast.unlink_fr_back_with_next(stmtsp);
            ast.delete_tree(tempp);
            out
        } else {
            // Remember where it sits
            let backp = ast.back(nodep).expect("has back");
            let via_next = ast.next(backp) == Some(nodep);
            let slot = (1..=4).find(|n| ast.op(backp, *n) == Some(nodep));
            ast.accept(self.as_visitor_dyn(), nodep);
            if via_next {
                ast.next(backp).expect("edit removed node")
            } else {
                ast.op(backp, slot.expect("op slot"))
                    .expect("edit removed node")
            }
        };
        ast.do_deletes();
        result
    }

    // ---- iteration helpers --------------------------------------------------------------

    /// `iterate(nodep)`
    pub(super) fn iterate(&mut self, ast: &mut Ast, nodep: NodeId) {
        ast.accept(self.as_visitor_dyn(), nodep);
    }

    /// `iterateChildren(nodep)`
    pub(super) fn iterate_children(&mut self, ast: &mut Ast, nodep: NodeId) {
        ast.iterate_children(self.as_visitor_dyn(), nodep);
    }

    /// `iterateAndNextNull(nodep)`
    pub(super) fn iterate_and_next_null(&mut self, ast: &mut Ast, nodep: Option<NodeId>) {
        if let Some(n) = nodep {
            ast.iterate_and_next(self.as_visitor_dyn(), n);
        }
    }

    /// `iterateChildrenBackwardsConst(nodep)`: visit every op list tail-to-head.
    pub(super) fn iterate_children_backwards(&mut self, ast: &mut Ast, nodep: NodeId) {
        for n in 1..=4 {
            let Some(first) = ast.op(nodep, n) else {
                continue;
            };
            let mut list = vec![first];
            while let Some(nx) = ast.next(*list.last().unwrap()) {
                list.push(nx);
            }
            for id in list.into_iter().rev() {
                if ast.is_live(id) && ast.back(id).is_some() {
                    ast.accept(self.as_visitor_dyn(), id);
                }
            }
        }
    }

    // ---- misc state helpers -------------------------------------------------------------

    /// `canDeleteStatements()` (V3Const.cpp:984)
    pub(super) fn can_delete_statements(&self) -> bool {
        self.ctx.globals.statics_lifted
    }

    /// `constNumV` (V3Const.cpp:1000)
    pub(super) fn const_num_v(&self, ast: &Ast, nodep: NodeId) -> V3Number {
        let numc = &ast.const_data(nodep).num;
        if numc.is_number() {
            V3Number::with_width_of(
                ax::width_min_v(ast, self.ctx.globals.width_min_usage, nodep),
                numc,
            )
        } else {
            numc.clone()
        }
    }

    /// `toNumC` (V3Const.cpp:1007)
    pub(super) fn to_num_c(&self, ast: &Ast, nodep: NodeId, numv: V3Number) -> V3Number {
        if numv.is_number() {
            V3Number::with_width_of(ax::width(ast, nodep), &numv)
        } else {
            numv
        }
    }

    /// `v3error` at the node's FileLine
    pub(super) fn v3error(&mut self, ast: &Ast, nodep: NodeId, msg: &str) {
        let fl = ast.fileline(nodep);
        self.ctx.diag.emit(Severity::Error, None, fl, msg);
    }
}

impl carc_ast::Visitor for ConstVisitor<'_> {
    super::rules_gen::treeop_visit_overrides!();

    /// Default `visit(AstNode*)` (V3Const.cpp:4659)
    fn visit_node(&mut self, ast: &mut Ast, nodep: NodeId) {
        if self.required {
            let k = ast.kind(nodep);
            if k.is_group(Group::NodeDType)
                || matches!(k, K::Range | K::SliceSel | K::Dot | K::Text)
            {
                // ignore
            } else if matches!(k, K::Pattern | K::PatMember) {
                // A parameter override pattern is typed later, so only fold its members
                self.iterate_children(ast, nodep);
            } else if k == K::CellRef {
                let exprp = ax::opt(ast, nodep, "exprp");
                if let Some(e) = exprp {
                    self.iterate(ast, e);
                }
                if let Some(newp) = ax::opt(ast, nodep, "exprp") {
                    let newp = ast.unlink_fr_back_nolink(newp);
                    ast.replace_with_keep_dtype(nodep, newp);
                    ast.push_deletep(nodep);
                }
            } else {
                let msg = format!(
                    "Expecting expression to be constant, but can't convert a {} to constant.",
                    ax::pretty_type_name(ast, nodep)
                );
                self.v3error(ast, nodep, &msg);
            }
        } else {
            if ax::is_timing_control(ast, nodep) {
                self.has_jump_delay = true;
            }
            // Calculate the width of this operation
            // (m_params && !width: V3Width::widthParamsEdit is provided by the elaboration
            // lane; nodes reaching here are already widthed.)
            self.iterate_children(ast, nodep);
        }
    }

    fn visit_netlist(&mut self, ast: &mut Ast, id: NodeId) {
        self.v_netlist(ast, id)
    }
    fn visit_node_module(&mut self, ast: &mut Ast, id: NodeId) {
        self.v_node_module(ast, id)
    }
    fn visit_c_func(&mut self, ast: &mut Ast, id: NodeId) {
        self.v_c_func(ast, id)
    }
    fn visit_c_local_scope(&mut self, ast: &mut Ast, id: NodeId) {
        self.v_c_local_scope(ast, id)
    }
    fn visit_scope(&mut self, ast: &mut Ast, id: NodeId) {
        self.v_scope(ast, id)
    }
    fn visit_cell(&mut self, ast: &mut Ast, id: NodeId) {
        self.v_cell(ast, id)
    }
    fn visit_const(&mut self, ast: &mut Ast, id: NodeId) {
        self.v_noop(ast, id)
    }
    fn visit_pin(&mut self, ast: &mut Ast, id: NodeId) {
        self.v_iterate_children_only(ast, id)
    }
    fn visit_class_or_package_ref(&mut self, ast: &mut Ast, id: NodeId) {
        self.v_iterate_children_only(ast, id)
    }
    fn visit_match_masked(&mut self, ast: &mut Ast, id: NodeId) {
        self.v_match_masked(ast, id)
    }
    fn visit_attr_of(&mut self, ast: &mut Ast, id: NodeId) {
        self.v_attr_of(ast, id)
    }
    fn visit_array_sel(&mut self, ast: &mut Ast, id: NodeId) {
        self.v_array_sel(ast, id)
    }
    fn visit_slice_sel(&mut self, ast: &mut Ast, id: NodeId) {
        self.v_slice_sel(ast, id)
    }
    fn visit_struct_sel(&mut self, ast: &mut Ast, id: NodeId) {
        self.v_struct_sel(ast, id)
    }
    fn visit_c_await(&mut self, ast: &mut Ast, id: NodeId) {
        self.v_c_await(ast, id)
    }
    fn visit_node_var_ref(&mut self, ast: &mut Ast, id: NodeId) {
        self.v_node_var_ref(ast, id)
    }
    fn visit_expr_stmt(&mut self, ast: &mut Ast, id: NodeId) {
        self.v_expr_stmt(ast, id)
    }
    fn visit_enum_item_ref(&mut self, ast: &mut Ast, id: NodeId) {
        self.v_enum_item_ref(ast, id)
    }
    fn visit_sen_item(&mut self, ast: &mut Ast, id: NodeId) {
        self.v_sen_item(ast, id)
    }
    fn visit_sen_tree(&mut self, ast: &mut Ast, id: NodeId) {
        self.v_sen_tree(ast, id)
    }
    fn visit_node_assign(&mut self, ast: &mut Ast, id: NodeId) {
        self.v_node_assign(ast, id)
    }
    fn visit_alias(&mut self, ast: &mut Ast, id: NodeId) {
        self.v_noop(ast, id)
    }
    fn visit_alias_scope(&mut self, ast: &mut Ast, id: NodeId) {
        self.v_noop(ast, id)
    }
    fn visit_assign_w(&mut self, ast: &mut Ast, id: NodeId) {
        self.v_assign_w(ast, id)
    }
    fn visit_c_reset(&mut self, ast: &mut Ast, id: NodeId) {
        self.v_c_reset(ast, id)
    }
    fn visit_cvt_unpack_to_unpack(&mut self, ast: &mut Ast, id: NodeId) {
        self.v_cvt_unpack_to_unpack(ast, id)
    }
    fn visit_cvt_array_to_array(&mut self, ast: &mut Ast, id: NodeId) {
        self.v_cvt_array_to_array(ast, id)
    }
    fn visit_release(&mut self, ast: &mut Ast, id: NodeId) {
        self.v_release(ast, id)
    }
    fn visit_node_if(&mut self, ast: &mut Ast, id: NodeId) {
        self.v_node_if(ast, id)
    }
    fn visit_display(&mut self, ast: &mut Ast, id: NodeId) {
        self.v_display(ast, id)
    }
    fn visit_s_format_arg(&mut self, ast: &mut Ast, id: NodeId) {
        self.v_s_format_arg(ast, id)
    }
    fn visit_s_format_f(&mut self, ast: &mut Ast, id: NodeId) {
        self.v_s_format_f(ast, id)
    }
    fn visit_s_format(&mut self, ast: &mut Ast, id: NodeId) {
        self.v_s_format(ast, id)
    }
    fn visit_node_f_task(&mut self, ast: &mut Ast, id: NodeId) {
        self.v_node_f_task(ast, id)
    }
    fn visit_node_c_call(&mut self, ast: &mut Ast, id: NodeId) {
        self.v_node_c_call(ast, id)
    }
    fn visit_node_f_task_ref(&mut self, ast: &mut Ast, id: NodeId) {
        self.v_node_f_task_ref(ast, id)
    }
    fn visit_func_ref(&mut self, ast: &mut Ast, id: NodeId) {
        self.v_func_ref(ast, id)
    }
    fn visit_arg(&mut self, ast: &mut Ast, id: NodeId) {
        self.v_iterate_children_only(ast, id)
    }
    fn visit_loop(&mut self, ast: &mut Ast, id: NodeId) {
        self.v_loop(ast, id)
    }
    fn visit_loop_test(&mut self, ast: &mut Ast, id: NodeId) {
        self.v_loop_test(ast, id)
    }
    fn visit_unbounded(&mut self, ast: &mut Ast, id: NodeId) {
        self.v_iterate_children_only(ast, id)
    }
    fn visit_node_pre_sel(&mut self, ast: &mut Ast, id: NodeId) {
        self.v_noop(ast, id)
    }
    fn visit_sys_ignore(&mut self, ast: &mut Ast, id: NodeId) {
        self.v_sys_ignore(ast, id)
    }
    fn visit_stmt_expr(&mut self, ast: &mut Ast, id: NodeId) {
        self.v_stmt_expr(ast, id)
    }
    fn visit_basic_d_type(&mut self, ast: &mut Ast, id: NodeId) {
        self.v_basic_d_type(ast, id)
    }
    fn visit_jump_go(&mut self, ast: &mut Ast, id: NodeId) {
        self.v_jump_go(ast, id)
    }
    fn visit_jump_block(&mut self, ast: &mut Ast, id: NodeId) {
        self.v_jump_block(ast, id)
    }
    // MANUAL_VISITS
}
