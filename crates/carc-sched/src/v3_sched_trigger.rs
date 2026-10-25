// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Port of V3SchedTrigger.cpp (Verilator 5.053 rev 1838b6ed0), with the `TriggerKit` class
//! of V3Sched.h:264.
//!
//! Not ported: `addValueChangeTriggerAssignment` (virtual-interface triggers, V3SchedTrigger
//! .cpp:~455-545) and `AwaitBeforeTrigVisitor` / `beforeTrigVisitor` (V3SchedTrigger.cpp:
//! 810-1060): both only apply to designs using timing (`CAwait`) or virtual interfaces,
//! which the serial scheduler port excludes (`usesTiming` is assumed false).

use std::collections::{BTreeSet, HashMap};

use carc_ast::{
    Ast, NodeId, NodeKind, VAccess, VBasicDTypeKwd, VBranchPred, VDirection, VEdgeType, VVarType,
};
use carc_passes::Ctx;

use crate::astutil::{self as au};
use crate::netlist_ext as nl;
use crate::v3_sched_util::{self as util, SplitState};
use crate::v3_sen_expr_builder::SenExprBuilder;

pub const WORD_SIZE_LOG2: u32 = 6;
pub const WORD_SIZE: u32 = 1 << WORD_SIZE_LOG2;

/// V3Sched.h:331 `TriggerKit::ExtraTriggers`.
#[derive(Default, Debug, Clone)]
pub struct ExtraTriggers {
    descriptions: Vec<String>,
}

impl ExtraTriggers {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn allocate(&mut self, description: &str) -> u32 {
        self.descriptions.push(description.to_string());
        (self.descriptions.len() - 1) as u32
    }
    pub fn size(&self) -> u32 {
        self.descriptions.len() as u32
    }
}

/// `std::unordered_map<VNRef<const AstSenItem>, size_t>`: SenItems compare by `sameTree`.
#[derive(Default, Clone, Debug)]
pub struct SenItemMap {
    buckets: HashMap<String, Vec<(NodeId, usize)>>,
}

impl SenItemMap {
    pub fn get(&self, ast: &Ast, item: NodeId) -> Option<usize> {
        let key = au::uncached_hash(ast, item);
        self.buckets
            .get(&key)?
            .iter()
            .find(|(n, _)| au::same_tree(ast, Some(*n), Some(item)))
            .map(|(_, i)| *i)
    }
    /// `emplace`: true when newly inserted.
    pub fn emplace(&mut self, ast: &Ast, item: NodeId, idx: usize) -> bool {
        if self.get(ast, item).is_some() {
            return false;
        }
        let key = au::uncached_hash(ast, item);
        self.buckets.entry(key).or_default().push((item, idx));
        true
    }
}

fn rd(ast: &mut Ast, fl: carc_util::FileLineId, v: NodeId) -> NodeId {
    au::new_var_ref(ast, fl, v, VAccess::READ)
}
fn wr(ast: &mut Ast, fl: carc_util::FileLineId, v: NodeId) -> NodeId {
    au::new_var_ref(ast, fl, v, VAccess::WRITE)
}

/// V3SchedTrigger.cpp:36 `newLocal`.
fn new_local(ast: &mut Ast, funcp: NodeId, dtypep: NodeId, name: &str) -> NodeId {
    let flp = ast.fileline(funcp);
    let scopep = ast.c_func_data(funcp).scopep.expect("scopep");
    let varp = au::new_var(ast, flp, VVarType::BLOCKTEMP, name, dtypep);
    ast.var_data_mut(varp).func_local = true;
    ast.var_data_mut(varp).no_reset = true;
    ast.add_op(funcp, 2, varp);
    let vscp = au::new_var_scope(ast, flp, scopep, varp);
    au::scope_add_varsp(ast, scopep, vscp);
    vscp
}

/// `AstSenItem::isClocked()` (`edgeType().clockedStmt()`).
fn is_clocked(ast: &Ast, item: NodeId) -> bool {
    ast.sen_item_data(item).edge_type.0 <= VEdgeType::INITIAL_NBA.0
}

/// `AstSenItem::isHybrid()`.
fn is_hybrid(ast: &Ast, item: NodeId) -> bool {
    ast.sen_item_data(item).edge_type == VEdgeType::HYBRID
}

/// V3EmitV.cpp `visit(AstSenItem*)` and the node kinds a trigger can contain.
fn emit_v(ast: &Ast, id: NodeId, out: &mut String) {
    match ast.kind(id) {
        NodeKind::SenItem => {
            let et = ast.sen_item_data(id).edge_type;
            if et != VEdgeType::CHANGED {
                out.push_str(
                    [
                        "[changed]",
                        "edge",
                        "posedge",
                        "negedge",
                        "[event]",
                        "[true]",
                        "[initial_nba]",
                        "*",
                        "*",
                        "[hybrid]",
                        "[static]",
                        "[initial]",
                        "[final]",
                        "[never]",
                    ][et.0 as usize],
                );
            }
            if ast.op(id, 1).is_some() {
                out.push(' ');
            }
            for n in 1..=2 {
                if let Some(c) = ast.op(id, n) {
                    emit_v(ast, c, out);
                }
            }
        }
        NodeKind::VarRef => {
            let d = ast.var_ref_data(id);
            if let Some(vs) = d.var_scopep {
                out.push_str(&au::pretty_name(&au::node_name(ast, vs)));
            } else {
                out.push_str(&au::pretty_name(&au::node_name(ast, d.varp.expect("varp"))));
            }
        }
        NodeKind::Sel => {
            let fromp = ast.op(id, 1).expect("fromp");
            emit_v(ast, fromp, out);
            let offset = match ast.dtype(fromp) {
                Some(d) if ast.kind(d) == NodeKind::BasicDType => {
                    ast.basic_d_type_data(d).nrange.lo()
                }
                _ => 0,
            };
            let lsbp = ast.op(id, 2).expect("lsbp");
            let width = ast.sel_data(id).width_const;
            out.push('[');
            if ast.kind(lsbp) == NodeKind::Const {
                let lsb = ast.const_data(lsbp).num.to_sint();
                if width == 1 {
                    out.push_str(&(lsb + offset).to_string());
                } else {
                    out.push_str(&(lsb + width + offset - 1).to_string());
                    out.push(':');
                    out.push_str(&(lsb + offset).to_string());
                }
            } else {
                emit_v(ast, lsbp, out);
                if offset != 0 {
                    out.push_str(" + ");
                    out.push_str(&offset.to_string());
                }
                out.push_str("+:");
                out.push_str(&width.to_string());
            }
            out.push(']');
        }
        NodeKind::Const => out.push_str(&ast.const_data(id).num.ascii_with(true, true)),
        k => panic!("emit_v: node kind {k:?} not ported (only trigger expressions are supported)"),
    }
}

/// V3Sched.h:264 `class TriggerKit`.
pub struct TriggerKit {
    name: String,
    slow: bool,
    n_sense_words: u32,
    n_extra_words: u32,
    n_pre_words: u32,
    n_vec_words: u32,
    sen_item2_trig_idx: SenItemMap,
    trig_idx2_sen_item: Vec<Option<NodeId>>,
    word_dtypep: Option<NodeId>,
    trig_vec_dtypep: Option<NodeId>,
    trig_ext_dtypep: Option<NodeId>,
    vscp: Option<NodeId>,
    vsc_accp: Option<NodeId>,
    comp_vecp: Option<NodeId>,
    comp_extp: Option<NodeId>,
    dumpp: Option<NodeId>,
    dump_extp: Option<NodeId>,
    any_set_vecp: Option<NodeId>,
    any_set_extp: Option<NodeId>,
    or_into_vecps: [Option<NodeId>; 4],
    clearp: Option<NodeId>,
}

impl TriggerKit {
    // ACCESSORS
    pub fn vscp(&self) -> Option<NodeId> {
        self.vscp
    }
    pub fn vsc_accp(&self) -> Option<NodeId> {
        self.vsc_accp
    }
    pub fn sen_item2_trig_idx(&self, ast: &Ast, item: NodeId) -> usize {
        self.sen_item2_trig_idx
            .get(ast, item)
            .expect("SenItem has no trigger index")
    }
    pub fn trig_idx2_sen_item(&self) -> &[Option<NodeId>] {
        &self.trig_idx2_sen_item
    }
    pub fn comp_basep(&self) -> Option<NodeId> {
        self.comp_vecp
    }
    pub fn name(&self) -> &str {
        &self.name
    }
    pub fn n_vec_words(&self) -> u32 {
        self.n_vec_words
    }
    pub fn n_pre_words(&self) -> u32 {
        self.n_pre_words
    }
    pub fn trig_vec_dtypep(&self) -> Option<NodeId> {
        self.trig_vec_dtypep
    }

    // V3SchedTrigger.cpp:50
    fn create_dump_ext_func(&mut self, ast: &mut Ast, netlist: NodeId, ctx: &Ctx) -> NodeId {
        assert!(
            self.n_pre_words != 0,
            "Just call the regular dumping function if there are no pre triggers"
        );
        let flp = ast.fileline(nl::top_scope(ast, netlist));
        let u32_dtp = au::find_basic_dtype(ast, netlist, flp, VBasicDTypeKwd::UINT32);
        let str_dtp = au::find_basic_dtype(ast, netlist, flp, VBasicDTypeKwd::STRING);

        // Dumping function always slow
        let name = format!("_dump_triggers__{}_ext", self.name);
        let funcp = util::make_sub_function(ast, netlist, ctx, &name, true);
        ast.c_func_data_mut(funcp).is_static = true;
        ast.c_func_data_mut(funcp).ifdef = "VL_DEBUG".to_string();

        let e_vscp = util::new_argument(
            ast,
            funcp,
            self.trig_ext_dtypep.unwrap(),
            "ext",
            VDirection::CONSTREF,
        );
        let t_vscp = util::new_argument(ast, funcp, str_dtp, "tag", VDirection::CONSTREF);

        // Copy the vec part, dump it
        {
            let v_vscp = new_local(ast, funcp, self.trig_vec_dtypep.unwrap(), "vec");
            let i_vscp = new_local(ast, funcp, u32_dtp, "i");
            let s = util::set_var(ast, netlist, i_vscp, 0);
            au::cfunc_add_stmtsp(ast, funcp, s);
            let loopp = au::new_loop(ast, flp);
            au::cfunc_add_stmtsp(ast, funcp, loopp);
            let (a, b) = (wr(ast, flp, v_vscp), rd(ast, flp, i_vscp));
            let lhsp = au::new_array_sel(ast, flp, a, b);
            let (a, b) = (rd(ast, flp, e_vscp), rd(ast, flp, i_vscp));
            let rhsp = au::new_array_sel(ast, flp, a, b);
            let limp = au::new_const_widthed(ast, netlist, flp, 32, self.n_vec_words);
            let asn = au::new_assign(ast, flp, lhsp, rhsp);
            au::loop_add_stmtsp(ast, loopp, asn);
            let inc = util::increment_var(ast, netlist, i_vscp);
            au::loop_add_stmtsp(ast, loopp, inc);
            let ir = rd(ast, flp, i_vscp);
            let lt = au::new_cmp(ast, netlist, NodeKind::Lt, flp, ir, limp);
            let lt = au::new_loop_test(ast, flp, loopp, lt);
            au::loop_add_stmtsp(ast, loopp, lt);
            // Use the vec dumping function
            let callp = au::new_ccall(ast, flp, self.dumpp.unwrap());
            au::dtype_set_void(ast, netlist, callp);
            let a = rd(ast, flp, v_vscp);
            au::add_arg(ast, callp, a);
            let a = rd(ast, flp, t_vscp);
            au::add_arg(ast, callp, a);
            let st = au::make_stmt(ast, callp);
            au::cfunc_add_stmtsp(ast, funcp, st);
        }

        // Copy the pre part, zero top bits, dump it
        {
            let p_vscp = new_local(ast, funcp, self.trig_vec_dtypep.unwrap(), "pre");
            let j_vscp = new_local(ast, funcp, u32_dtp, "j");
            let s = util::set_var(ast, netlist, j_vscp, 0);
            au::cfunc_add_stmtsp(ast, funcp, s);
            // Copy pre words
            {
                let loopp = au::new_loop(ast, flp);
                au::cfunc_add_stmtsp(ast, funcp, loopp);
                let (a, b) = (wr(ast, flp, p_vscp), rd(ast, flp, j_vscp));
                let lhsp = au::new_array_sel(ast, flp, a, b);
                let (a, b) = (rd(ast, flp, e_vscp), rd(ast, flp, j_vscp));
                let rhsp = au::new_array_sel(ast, flp, a, b);
                let limp = au::new_const_widthed(ast, netlist, flp, 32, self.n_pre_words);
                let asn = au::new_assign(ast, flp, lhsp, rhsp);
                au::loop_add_stmtsp(ast, loopp, asn);
                let inc = util::increment_var(ast, netlist, j_vscp);
                au::loop_add_stmtsp(ast, loopp, inc);
                let jr = rd(ast, flp, j_vscp);
                let lt = au::new_cmp(ast, netlist, NodeKind::Lt, flp, jr, limp);
                let lt = au::new_loop_test(ast, flp, loopp, lt);
                au::loop_add_stmtsp(ast, loopp, lt);
            }
            // Zero the rest
            {
                let loopp = au::new_loop(ast, flp);
                au::cfunc_add_stmtsp(ast, funcp, loopp);
                let (a, b) = (wr(ast, flp, p_vscp), rd(ast, flp, j_vscp));
                let lhsp = au::new_array_sel(ast, flp, a, b);
                let rhsp = au::new_const_dtyped_zero(ast, flp, self.word_dtypep.unwrap());
                let limp = au::new_const_widthed(ast, netlist, flp, 32, self.n_vec_words);
                let asn = au::new_assign(ast, flp, lhsp, rhsp);
                au::loop_add_stmtsp(ast, loopp, asn);
                let inc = util::increment_var(ast, netlist, j_vscp);
                au::loop_add_stmtsp(ast, loopp, inc);
                let jr = rd(ast, flp, j_vscp);
                let lt = au::new_cmp(ast, netlist, NodeKind::Lt, flp, jr, limp);
                let lt = au::new_loop_test(ast, flp, loopp, lt);
                au::loop_add_stmtsp(ast, loopp, lt);
            }
            // Use the vec dumping function
            let callp = au::new_ccall(ast, flp, self.dumpp.unwrap());
            au::dtype_set_void(ast, netlist, callp);
            let a = rd(ast, flp, p_vscp);
            au::add_arg(ast, callp, a);
            let tr = rd(ast, flp, t_vscp);
            let pre = au::new_const_string(ast, netlist, flp, " pre");
            let cat = au::new_concat_n(ast, netlist, flp, tr, pre);
            au::add_arg(ast, callp, cat);
            let st = au::make_stmt(ast, callp);
            au::cfunc_add_stmtsp(ast, funcp, st);
        }
        funcp
    }

    // V3SchedTrigger.cpp:130
    fn create_any_set_func(
        &mut self,
        ast: &mut Ast,
        netlist: NodeId,
        ctx: &Ctx,
        dtypep: NodeId,
    ) -> NodeId {
        let flp = ast.fileline(nl::top_scope(ast, netlist));
        let u32_dtp = au::find_basic_dtype(ast, netlist, flp, VBasicDTypeKwd::UINT32);
        let mut name = format!("_trigger_anySet__{}", self.name);
        if Some(dtypep) != self.trig_vec_dtypep {
            name.push_str("_ext");
        }
        let funcp = util::make_sub_function(ast, netlist, ctx, &name, self.slow);
        ast.c_func_data_mut(funcp).is_static = true;
        ast.c_func_data_mut(funcp).rtn_type = "bool".to_string();
        let i_vscp = util::new_argument(ast, funcp, dtypep, "in", VDirection::CONSTREF);
        let n_vscp = new_local(ast, funcp, u32_dtp, "n");

        let loopp = au::new_loop(ast, flp);
        let s = util::set_var(ast, netlist, n_vscp, 0);
        au::cfunc_add_stmtsp(ast, funcp, s);
        au::cfunc_add_stmtsp(ast, funcp, loopp);
        let f = au::new_const_bit_false(ast, netlist, flp);
        let ret = au::new_creturn(ast, flp, f);
        au::cfunc_add_stmtsp(ast, funcp, ret);

        // Loop body
        let n_words = au::array_elements_const(ast, dtypep);
        let (a, b) = (rd(ast, flp, i_vscp), rd(ast, flp, n_vscp));
        let condp = au::new_array_sel(ast, flp, a, b);
        let t = au::new_const_bit_true(ast, netlist, flp);
        let thenp = au::new_creturn(ast, flp, t);
        let limp = au::new_const_widthed(ast, netlist, flp, 32, n_words);
        let ifp = au::new_if(ast, flp, condp, Some(thenp), None);
        au::loop_add_stmtsp(ast, loopp, ifp);
        let inc = util::increment_var(ast, netlist, n_vscp);
        au::loop_add_stmtsp(ast, loopp, inc);
        let nr = rd(ast, flp, n_vscp);
        let lt = au::new_cmp(ast, netlist, NodeKind::Lt, flp, nr, limp);
        let lt = au::new_loop_test(ast, flp, loopp, lt);
        au::loop_add_stmtsp(ast, loopp, lt);
        funcp
    }

    // V3SchedTrigger.cpp:168
    fn create_clear_func(&mut self, ast: &mut Ast, netlist: NodeId, ctx: &Ctx) -> NodeId {
        let flp = ast.fileline(nl::top_scope(ast, netlist));
        let u32_dtp = au::find_basic_dtype(ast, netlist, flp, VBasicDTypeKwd::UINT32);
        let funcp = util::make_sub_function(
            ast,
            netlist,
            ctx,
            &format!("_trigger_clear__{}", self.name),
            self.slow,
        );
        ast.c_func_data_mut(funcp).is_static = true;
        let o_vscp = util::new_argument(
            ast,
            funcp,
            self.trig_vec_dtypep.unwrap(),
            "out",
            VDirection::OUTPUT,
        );
        let n_vscp = new_local(ast, funcp, u32_dtp, "n");

        let loopp = au::new_loop(ast, flp);
        let s = util::set_var(ast, netlist, n_vscp, 0);
        au::cfunc_add_stmtsp(ast, funcp, s);
        au::cfunc_add_stmtsp(ast, funcp, loopp);

        let (a, b) = (wr(ast, flp, o_vscp), rd(ast, flp, n_vscp));
        let lhsp = au::new_array_sel(ast, flp, a, b);
        let rhsp = au::new_const_dtyped_zero(ast, flp, self.word_dtypep.unwrap());
        let limp = au::new_const_widthed(ast, netlist, flp, 32, self.n_vec_words);
        let asn = au::new_assign(ast, flp, lhsp, rhsp);
        au::loop_add_stmtsp(ast, loopp, asn);
        let inc = util::increment_var(ast, netlist, n_vscp);
        au::loop_add_stmtsp(ast, loopp, inc);
        let nr = rd(ast, flp, n_vscp);
        let lt = au::new_cmp(ast, netlist, NodeKind::Lt, flp, nr, limp);
        let lt = au::new_loop_test(ast, flp, loopp, lt);
        au::loop_add_stmtsp(ast, loopp, lt);
        funcp
    }

    // V3SchedTrigger.cpp:200
    fn create_or_into_func(
        &mut self,
        ast: &mut Ast,
        netlist: NodeId,
        ctx: &Ctx,
        o_dtypep: NodeId,
        i_dtypep: NodeId,
    ) -> NodeId {
        let flp = ast.fileline(nl::top_scope(ast, netlist));
        let u32_dtp = au::find_basic_dtype(ast, netlist, flp, VBasicDTypeKwd::UINT32);
        let mut name = format!("_trigger_orInto__{}", self.name);
        name.push_str(if Some(i_dtypep) == self.trig_vec_dtypep {
            "_vec"
        } else {
            "_ext"
        });
        name.push_str(if Some(o_dtypep) == self.trig_vec_dtypep {
            "_vec"
        } else {
            "_ext"
        });
        let funcp = util::make_sub_function(ast, netlist, ctx, &name, self.slow);
        ast.c_func_data_mut(funcp).is_static = true;
        let o_vscp = util::new_argument(ast, funcp, o_dtypep, "out", VDirection::INOUT);
        let i_vscp = util::new_argument(ast, funcp, i_dtypep, "in", VDirection::CONSTREF);
        let n_vscp = new_local(ast, funcp, u32_dtp, "n");

        let loopp = au::new_loop(ast, flp);
        let s = util::set_var(ast, netlist, n_vscp, 0);
        au::cfunc_add_stmtsp(ast, funcp, s);
        au::cfunc_add_stmtsp(ast, funcp, loopp);

        let (a, b) = (wr(ast, flp, o_vscp), rd(ast, flp, n_vscp));
        let lhsp = au::new_array_sel(ast, flp, a, b);
        let (a, b) = (rd(ast, flp, o_vscp), rd(ast, flp, n_vscp));
        let o_wordp = au::new_array_sel(ast, flp, a, b);
        let (a, b) = (rd(ast, flp, i_vscp), rd(ast, flp, n_vscp));
        let i_wordp = au::new_array_sel(ast, flp, a, b);
        let rhsp = au::new_binary(ast, netlist, NodeKind::Or, flp, o_wordp, i_wordp);
        let o_left = ast.op(ast.op(o_dtypep, 2).unwrap(), 1).unwrap();
        let i_left = ast.op(ast.op(i_dtypep, 2).unwrap(), 1).unwrap();
        let lim_src = if au::const_sint(ast, o_left) < au::const_sint(ast, i_left) {
            o_left
        } else {
            i_left
        };
        let limp = ast.clone_tree(lim_src, false);
        let asn = au::new_assign(ast, flp, lhsp, rhsp);
        au::loop_add_stmtsp(ast, loopp, asn);
        let inc = util::increment_var(ast, netlist, n_vscp);
        au::loop_add_stmtsp(ast, loopp, inc);
        let nr = rd(ast, flp, n_vscp);
        let lte = au::new_cmp(ast, netlist, NodeKind::Lte, flp, nr, limp);
        let lte = au::new_loop_test(ast, flp, loopp, lte);
        au::loop_add_stmtsp(ast, loopp, lte);
        funcp
    }

    // V3SchedTrigger.cpp:250
    pub fn new_any_set_call(
        &mut self,
        ast: &mut Ast,
        netlist: NodeId,
        ctx: &Ctx,
        vscp: Option<NodeId>,
    ) -> NodeId {
        let flp = ast.fileline(nl::top_scope(ast, netlist));
        if self.n_vec_words == 0 {
            return au::new_const_bit_false(ast, netlist, flp);
        }
        let vscp = vscp.expect("trigger vector");
        let vd = ast.dtype(vscp);
        let funcp = if vd == self.trig_vec_dtypep {
            if self.any_set_vecp.is_none() {
                self.any_set_vecp = Some(self.create_any_set_func(
                    ast,
                    netlist,
                    ctx,
                    self.trig_vec_dtypep.unwrap(),
                ));
            }
            self.any_set_vecp.unwrap()
        } else if vd == self.trig_ext_dtypep {
            if self.any_set_extp.is_none() {
                self.any_set_extp = Some(self.create_any_set_func(
                    ast,
                    netlist,
                    ctx,
                    self.trig_ext_dtypep.unwrap(),
                ));
            }
            self.any_set_extp.unwrap()
        } else {
            panic!("Bad trigger vector type");
        };
        let callp = au::new_ccall(ast, flp, funcp);
        let a = wr(ast, flp, vscp);
        au::add_arg(ast, callp, a);
        au::dtype_set_basic(ast, netlist, callp, VBasicDTypeKwd::BIT);
        callp
    }

    // V3SchedTrigger.cpp:271
    pub fn new_clear_call(
        &mut self,
        ast: &mut Ast,
        netlist: NodeId,
        ctx: &Ctx,
        vscp: Option<NodeId>,
    ) -> Option<NodeId> {
        if self.n_vec_words == 0 {
            return None;
        }
        let vscp = vscp.expect("trigger vector");
        assert!(
            ast.dtype(vscp) == self.trig_vec_dtypep,
            "Bad trigger vector type"
        );
        if self.clearp.is_none() {
            self.clearp = Some(self.create_clear_func(ast, netlist, ctx));
        }
        let flp = ast.fileline(nl::top_scope(ast, netlist));
        let callp = au::new_ccall(ast, flp, self.clearp.unwrap());
        let a = wr(ast, flp, vscp);
        au::add_arg(ast, callp, a);
        au::dtype_set_void(ast, netlist, callp);
        Some(au::make_stmt(ast, callp))
    }

    // V3SchedTrigger.cpp:281
    pub fn new_or_into_call(
        &mut self,
        ast: &mut Ast,
        netlist: NodeId,
        ctx: &Ctx,
        o_vscp: Option<NodeId>,
        i_vscp: Option<NodeId>,
    ) -> Option<NodeId> {
        if self.n_vec_words == 0 {
            return None;
        }
        let (o_vscp, i_vscp) = (
            o_vscp.expect("trigger vector"),
            i_vscp.expect("trigger vector"),
        );
        let (id, od) = (ast.dtype(i_vscp), ast.dtype(o_vscp));
        assert!(
            id == self.trig_vec_dtypep || id == self.trig_ext_dtypep,
            "Bad input trigger vector type"
        );
        assert!(
            od == self.trig_vec_dtypep || od == self.trig_ext_dtypep,
            "Bad output trigger vector type"
        );
        let mask = (usize::from(od == self.trig_ext_dtypep) << 1)
            | usize::from(id == self.trig_ext_dtypep);
        if self.or_into_vecps[mask].is_none() {
            let f = self.create_or_into_func(ast, netlist, ctx, od.unwrap(), id.unwrap());
            self.or_into_vecps[mask] = Some(f);
        }
        let flp = ast.fileline(nl::top_scope(ast, netlist));
        let callp = au::new_ccall(ast, flp, self.or_into_vecps[mask].unwrap());
        let a = wr(ast, flp, o_vscp);
        au::add_arg(ast, callp, a);
        let a = rd(ast, flp, i_vscp);
        au::add_arg(ast, callp, a);
        au::dtype_set_void(ast, netlist, callp);
        Some(au::make_stmt(ast, callp))
    }

    // V3SchedTrigger.cpp:303
    pub fn new_comp_base_call(&self, ast: &mut Ast, netlist: NodeId) -> Option<NodeId> {
        if self.n_vec_words == 0 {
            return None;
        }
        let flp = ast.fileline(nl::top_scope(ast, netlist));
        let callp = au::new_ccall(ast, flp, self.comp_vecp.unwrap());
        au::dtype_set_void(ast, netlist, callp);
        Some(au::make_stmt(ast, callp))
    }

    // V3SchedTrigger.cpp:311
    pub fn new_comp_ext_call(
        &self,
        ast: &mut Ast,
        netlist: NodeId,
        vscp: Option<NodeId>,
    ) -> Option<NodeId> {
        if self.n_pre_words == 0 {
            return None;
        }
        let vscp = vscp.expect("trigger vector");
        let flp = ast.fileline(nl::top_scope(ast, netlist));
        let callp = au::new_ccall(ast, flp, self.comp_extp.unwrap());
        let a = rd(ast, flp, vscp);
        au::add_arg(ast, callp, a);
        au::dtype_set_void(ast, netlist, callp);
        Some(au::make_stmt(ast, callp))
    }

    // V3SchedTrigger.cpp:322
    pub fn new_dump_call(
        &mut self,
        ast: &mut Ast,
        netlist: NodeId,
        ctx: &Ctx,
        vscp: Option<NodeId>,
        tag: &str,
        debug_only: bool,
    ) -> Option<NodeId> {
        if self.n_vec_words == 0 {
            return None;
        }
        let vscp = vscp.expect("trigger vector");
        let vd = ast.dtype(vscp);
        let funcp = if vd == self.trig_vec_dtypep {
            self.dumpp.unwrap()
        } else if vd == self.trig_ext_dtypep {
            if self.dump_extp.is_none() {
                self.dump_extp = Some(self.create_dump_ext_func(ast, netlist, ctx));
            }
            self.dump_extp.unwrap()
        } else {
            panic!("Bad trigger vector type");
        };
        let flp = ast.fileline(nl::top_scope(ast, netlist));
        let callp = au::new_ccall(ast, flp, funcp);
        let a = rd(ast, flp, vscp);
        au::add_arg(ast, callp, a);
        let s = au::new_const_string(ast, netlist, flp, tag);
        au::add_arg(ast, callp, s);
        au::dtype_set_void(ast, netlist, callp);
        let cstmtp = au::new_cstmt(ast, flp);
        au::cstmt_add_text(ast, cstmtp, "#ifdef VL_DEBUG\n");
        if debug_only {
            au::cstmt_add_text(
                ast,
                cstmtp,
                "if (VL_UNLIKELY(vlSymsp->_vm_contextp__->debug())) {\n",
            );
            let st = au::make_stmt(ast, callp);
            au::cstmt_add_node(ast, cstmtp, st);
            au::cstmt_add_text(ast, cstmtp, "}\n");
        } else {
            let st = au::make_stmt(ast, callp);
            au::cstmt_add_node(ast, cstmtp, st);
        }
        au::cstmt_add_text(ast, cstmtp, "#endif");
        Some(cstmtp)
    }

    // V3SchedTrigger.cpp:354
    pub fn new_trig_vec(&self, ast: &mut Ast, netlist: NodeId, name: &str) -> Option<NodeId> {
        if self.n_vec_words == 0 {
            return None;
        }
        Some(nl::create_temp(
            ast,
            netlist,
            &format!("__V{name}Triggered"),
            self.trig_vec_dtypep.unwrap(),
        ))
    }

    // V3SchedTrigger.cpp:359
    pub fn extra_trigger_index(&self, index: u32) -> u32 {
        assert!(
            index <= self.n_extra_words * WORD_SIZE,
            "Invalid external trigger index"
        );
        index + self.n_sense_words * WORD_SIZE
    }

    // V3SchedTrigger.cpp:364
    pub fn trigger_indices(&self, ast: &Ast, sen_treep: NodeId, pre: bool) -> BTreeSet<u32> {
        let mut indices = BTreeSet::new();
        let mut sip = ast.op(sen_treep, 1);
        while let Some(s) = sip {
            let mut index = self.sen_item2_trig_idx(ast, s) as u32;
            if pre {
                assert!(index < self.n_pre_words * WORD_SIZE, "Not a 'pre' trigger");
                index += self.n_vec_words * WORD_SIZE;
            }
            indices.insert(index);
            sip = ast.next(s);
        }
        indices
    }

    // V3SchedTrigger.cpp:378
    pub fn new_extra_trigger_assignment(
        &self,
        ast: &mut Ast,
        netlist: NodeId,
        vscp: NodeId,
        index: u32,
    ) -> NodeId {
        let index = self.extra_trigger_index(index);
        let word_index = index / WORD_SIZE;
        let bit_index = index % WORD_SIZE;
        let flp = ast.fileline(vscp);
        let refp = wr(ast, flp, self.vscp.unwrap());
        let wordp = au::new_array_sel_int(ast, netlist, flp, refp, word_index);
        let lhs = au::new_sel(ast, netlist, flp, wordp, bit_index, 1);
        let rhs = rd(ast, flp, vscp);
        au::new_assign(ast, flp, lhs, rhs)
    }

    // V3SchedTrigger.cpp:391
    pub fn add_extra_trigger_assignment(
        &self,
        ast: &mut Ast,
        netlist: NodeId,
        vscp: NodeId,
        index: u32,
    ) {
        let flp = ast.fileline(vscp);
        // Set the trigger bit, then clear the input variable
        let setp = self.new_extra_trigger_assignment(ast, netlist, vscp, index);
        let l = wr(ast, flp, vscp);
        let f = au::new_const_bit_false(ast, netlist, flp);
        let clr = au::new_assign(ast, flp, l, f);
        ast.add_next(Some(setp), clr);
        ast.prepend_op(self.comp_vecp.unwrap(), 3, setp);
    }

    // V3SchedTrigger.cpp:~550 constructor
    #[allow(clippy::too_many_arguments)]
    fn construct(
        ast: &mut Ast,
        netlist: NodeId,
        ctx: &Ctx,
        name: &str,
        slow: bool,
        n_sense_words: u32,
        n_extra_words: u32,
        n_pre_words: u32,
        sen_item2_trig_idx: SenItemMap,
        sen_itemps: &[Option<NodeId>],
        use_acc: bool,
    ) -> TriggerKit {
        let n_vec_words = n_sense_words + n_extra_words;
        let mut kit = TriggerKit {
            name: name.to_string(),
            slow,
            n_sense_words,
            n_extra_words,
            n_pre_words,
            n_vec_words,
            sen_item2_trig_idx,
            trig_idx2_sen_item: sen_itemps.to_vec(),
            word_dtypep: None,
            trig_vec_dtypep: None,
            trig_ext_dtypep: None,
            vscp: None,
            vsc_accp: None,
            comp_vecp: None,
            comp_extp: None,
            dumpp: None,
            dump_extp: None,
            any_set_vecp: None,
            any_set_extp: None,
            or_into_vecps: [None; 4],
            clearp: None,
        };
        // If no triggers, we don't need to generate anything
        if n_vec_words == 0 {
            return kit;
        }
        // Map from bit index to SenItem, including the 'pre' copies in the extended vector
        kit.trig_idx2_sen_item
            .resize(((n_vec_words + n_pre_words) * WORD_SIZE) as usize, None);
        let pre_len = (n_pre_words * WORD_SIZE) as usize;
        for k in 0..pre_len {
            kit.trig_idx2_sen_item[(n_vec_words * WORD_SIZE) as usize + k] = sen_itemps[k];
        }
        let scopep = nl::top_scope_scopep(ast, netlist);
        let flp = ast.fileline(scopep);
        // Data type of a single trigger word
        let mut tt = au::type_table(ast, netlist);
        let word = tt.find_bit(
            ast,
            flp,
            WORD_SIZE as i32,
            WORD_SIZE as i32,
            carc_ast::VSigning::UNSIGNED,
        );
        kit.word_dtypep = Some(word);
        // Data type of trigger vector
        let rp = au::new_range(ast, netlist, flp, n_vec_words - 1, 0);
        let vecdt = au::new_unpack_array_dtype(ast, netlist, flp, word, rp);
        kit.trig_vec_dtypep = Some(vecdt);
        // Data type of extended trigger vector, which only differs if there are pre triggers
        if n_pre_words != 0 {
            let ep = au::new_range(ast, netlist, flp, n_vec_words + n_pre_words - 1, 0);
            let extdt = au::new_unpack_array_dtype(ast, netlist, flp, word, ep);
            kit.trig_ext_dtypep = Some(extdt);
            kit.comp_extp = Some(util::make_sub_function(
                ast,
                netlist,
                ctx,
                &format!("_eval_triggers_ext__{name}"),
                slow,
            ));
        } else {
            kit.trig_ext_dtypep = kit.trig_vec_dtypep;
        }
        // The AstVarScope representing the extended trigger vector
        let v = nl::create_temp(
            ast,
            netlist,
            &format!("__V{name}Triggered"),
            kit.trig_ext_dtypep.unwrap(),
        );
        let vp = ast.var_scope_data(v).varp.unwrap();
        ast.var_data_mut(vp).is_internal = true;
        kit.vscp = Some(v);
        // The trigger computation function
        kit.comp_vecp = Some(util::make_sub_function(
            ast,
            netlist,
            ctx,
            &format!("_eval_triggers_vec__{name}"),
            slow,
        ));
        // The debug dump function, always 'slow'
        let d =
            util::make_sub_function(ast, netlist, ctx, &format!("_dump_triggers__{name}"), true);
        ast.c_func_data_mut(d).is_static = true;
        ast.c_func_data_mut(d).ifdef = "VL_DEBUG".to_string();
        kit.dumpp = Some(d);
        if use_acc {
            let a = nl::create_temp(
                ast,
                netlist,
                &format!("__V{name}TriggeredAcc"),
                kit.trig_vec_dtypep.unwrap(),
            );
            let ap = ast.var_scope_data(a).varp.unwrap();
            ast.var_data_mut(ap).is_internal = true;
            kit.vsc_accp = Some(a);
        }
        kit
    }

    // V3SchedTrigger.cpp:~595
    pub fn create_sen_trig_vec_assignment(
        ast: &mut Ast,
        netlist: NodeId,
        target: NodeId,
        trigps: &mut [Option<NodeId>],
    ) -> Option<NodeId> {
        let flp = ast.fileline(target);
        let mut trig_stmtsp: Option<NodeId> = None;
        // Assign sense triggers vector one word at a time
        let mut i = 0usize;
        while i < trigps.len() {
            // Concatenate all bits in this trigger word using a balanced tree
            for level in 0..WORD_SIZE_LOG2 {
                let stride = 1usize << level;
                let mut j = 0usize;
                while j < WORD_SIZE as usize {
                    let lo = trigps[i + j].take().unwrap();
                    let hi = trigps[i + j + stride].take().unwrap();
                    let fl = ast.fileline(lo);
                    trigps[i + j] = Some(au::new_concat(ast, netlist, fl, hi, lo));
                    j += 2 * stride;
                }
            }
            // Set the whole word in the trigger vector
            let word_index = (i / WORD_SIZE as usize) as u32;
            let tref = wr(ast, flp, target);
            let asel = au::new_array_sel_int(ast, netlist, flp, tref, word_index);
            let asn = au::new_assign(ast, flp, asel, trigps[i].take().unwrap());
            trig_stmtsp = Some(ast.add_next(trig_stmtsp, asn));
            i += WORD_SIZE as usize;
        }
        trig_stmtsp
    }

    /// V3SchedTrigger.cpp:~620 `TriggerKit::create`.
    #[allow(clippy::too_many_arguments)]
    pub fn create(
        ast: &mut Ast,
        netlist: NodeId,
        ctx: &mut Ctx,
        split: &mut SplitState,
        init_funcp: NodeId,
        sen_expr_builder: &mut SenExprBuilder,
        pre_treeps: &[NodeId],
        sen_treeps: &[NodeId],
        name: &str,
        extra_triggers: &ExtraTriggers,
        slow: bool,
        use_acc: bool,
    ) -> TriggerKit {
        // List of unique SenItems used by all 'senTreeps'
        let mut sen_itemps: Vec<Option<NodeId>> = Vec::new();
        // Map from SenItem to trigger bit standing for that SenItem
        let mut sen_item2_trig_idx = SenItemMap::default();

        // Process the 'pre' trees first, so they are at the begining of the vector
        for &sen_treep in pre_treeps {
            let mut itemp = ast.op(sen_treep, 1);
            while let Some(it) = itemp {
                let nextp = ast.next(it);
                assert!(
                    is_clocked(ast, it) || is_hybrid(ast, it),
                    "Cannot create trigger expression for non-clocked sensitivity"
                );
                if sen_item2_trig_idx.emplace(ast, it, sen_itemps.len()) {
                    sen_itemps.push(Some(it));
                }
                itemp = nextp;
            }
        }
        let n_pre_sen_items = sen_itemps.len() as u32;
        ctx.diag.stats.add_stage(
            "*",
            &format!("Scheduling, '{name}' pre triggers"),
            f64::from(n_pre_sen_items),
            0,
        );
        // Number of pre triggers, rounded up to a full word.
        let n_pre_triggers = n_pre_sen_items.div_ceil(WORD_SIZE) * WORD_SIZE;
        sen_itemps.resize(n_pre_triggers as usize, None);
        let n_pre_words = n_pre_triggers / WORD_SIZE;

        // Process the rest of the trees
        for &sen_treep in sen_treeps {
            let mut itemp = ast.op(sen_treep, 1);
            while let Some(it) = itemp {
                let nextp = ast.next(it);
                assert!(
                    is_clocked(ast, it) || is_hybrid(ast, it),
                    "Cannot create trigger expression for non-clocked sensitivity"
                );
                if sen_item2_trig_idx.emplace(ast, it, sen_itemps.len()) {
                    sen_itemps.push(Some(it));
                }
                itemp = nextp;
            }
        }
        let n_sen_items = sen_itemps.len() as u32 - n_pre_triggers;
        ctx.diag.stats.add_stage(
            "*",
            &format!("Scheduling, '{name}' sense triggers"),
            f64::from(n_sen_items + n_pre_sen_items),
            0,
        );
        let n_sense_triggers = (sen_itemps.len() as u32).div_ceil(WORD_SIZE) * WORD_SIZE;
        sen_itemps.resize(n_sense_triggers as usize, None);
        let n_sense_words = n_sense_triggers / WORD_SIZE;

        // Allocate space for the extra triggers
        ctx.diag.stats.add_stage(
            "*",
            &format!("Scheduling, '{name}' extra triggers"),
            f64::from(extra_triggers.size()),
            0,
        );
        let n_extra_triggers = extra_triggers.size().div_ceil(WORD_SIZE) * WORD_SIZE;
        let n_extra_words = n_extra_triggers / WORD_SIZE;

        // Construct the trigger kit
        let mut kit = TriggerKit::construct(
            ast,
            netlist,
            ctx,
            name,
            slow,
            n_sense_words,
            n_extra_words,
            n_pre_words,
            sen_item2_trig_idx,
            &sen_itemps,
            use_acc,
        );
        // If there are no triggers we are done
        if kit.n_vec_words == 0 {
            return kit;
        }

        let flp = ast.fileline(nl::top_scope(ast, netlist));
        let kit_vscp = kit.vscp.unwrap();
        let dumpp = kit.dumpp.unwrap();
        let str_dtp = au::find_basic_dtype(ast, netlist, flp, VBasicDTypeKwd::STRING);

        // Add arguments to the dump function
        let dump_trgp = util::new_argument(
            ast,
            dumpp,
            kit.trig_vec_dtypep.unwrap(),
            "triggers",
            VDirection::CONSTREF,
        );
        let dump_tagp = util::new_argument(ast, dumpp, str_dtp, "tag", VDirection::CONSTREF);

        // Add a print to the dumping function if there are no triggers pending
        {
            let anyset = kit.new_any_set_call(ast, netlist, ctx, Some(dump_trgp));
            let cond = au::new_log_not(ast, netlist, flp, anyset);
            let ifp = au::new_if(ast, flp, cond, None, None);
            au::cfunc_add_stmtsp(ast, dumpp, ifp);
            let cstmtp = au::new_cstmt(ast, flp);
            ast.add_op(ifp, 2, cstmtp);
            au::cstmt_add_text(ast, cstmtp, "VL_DBG_MSGS(\"         No '\" + ");
            let r = rd(ast, flp, dump_tagp);
            au::cstmt_add_node(ast, cstmtp, r);
            au::cstmt_add_text(ast, cstmtp, " + \"\' region triggers active\\n\");");
        }

        // Adds a debug dumping statement for this trigger
        let add_debug = |ast: &mut Ast, netlist: NodeId, index: u32, text: &str| {
            let wrd_index = index / WORD_SIZE;
            let bit_index = index % WORD_SIZE;
            let a = rd(ast, flp, dump_trgp);
            let aselp = au::new_array_sel_int(ast, netlist, flp, a, wrd_index);
            let condp = au::new_sel(ast, netlist, flp, aselp, bit_index, 1);
            let ifp = au::new_if(ast, flp, condp, None, None);
            au::cfunc_add_stmtsp(ast, dumpp, ifp);
            let cstmtp = au::new_cstmt(ast, flp);
            ast.add_op(ifp, 2, cstmtp);
            au::cstmt_add_text(ast, cstmtp, "VL_DBG_MSGS(\"         '\" + ");
            let r = rd(ast, flp, dump_tagp);
            au::cstmt_add_node(ast, cstmtp, r);
            au::cstmt_add_text(
                ast,
                cstmtp,
                &format!(" + \"' region trigger index {index} is active: {text}\\n\");"),
            );
        };

        // Add sense trigger computation
        let mut trigps: Vec<Option<NodeId>> = Vec::with_capacity(n_sense_triggers as usize);
        // Statements to execute at initialization time to fire initial triggers
        let mut initial_trigsp: Option<NodeId> = None;
        let x_initial_edge = ctx.opts.flag("x-initial-edge");
        for (i, &sen_itemp) in sen_itemps.iter().enumerate() {
            // If this is just padding, use constant zero
            let Some(sen_itemp) = sen_itemp else {
                trigps.push(Some(au::new_const_bit_false(ast, netlist, flp)));
                continue;
            };
            // Create the trigger computation expression
            let pair = sen_expr_builder.build_item(ast, netlist, ctx, sen_itemp);
            trigps.push(pair.0);

            // Add initialization time trigger
            if pair.1 || x_initial_edge {
                let wrd_index = (i as u32) / WORD_SIZE;
                let bit_index = (i as u32) % WORD_SIZE;
                let r = wr(ast, flp, kit_vscp);
                let wordp = au::new_array_sel_int(ast, netlist, flp, r, wrd_index);
                let lhsp = au::new_sel(ast, netlist, flp, wordp, bit_index, 1);
                let rhsp = au::new_const_bit_true(ast, netlist, flp);
                let asn = au::new_assign(ast, flp, lhsp, rhsp);
                if use_acc {
                    au::cfunc_add_stmtsp(ast, init_funcp, asn);
                } else {
                    initial_trigsp = Some(ast.add_next(initial_trigsp, asn));
                }
            }

            // Add a debug statement for this trigger
            let mut ss = String::from("@(");
            emit_v(ast, sen_itemp, &mut ss);
            ss.push(')');
            // Names were hashed by V3Name; V3Name hashing is not ported so dehash is identity.
            let desc = ss
                .replace('\\', "\\\\")
                .replace('"', "\\\"")
                .replace('\n', "\\n");
            add_debug(ast, netlist, i as u32, &desc);
        }
        assert!(
            trigps.len() == n_sense_triggers as usize,
            "Inconsistent number of trigger expressions"
        );

        let trig_stmtsp =
            TriggerKit::create_sen_trig_vec_assignment(ast, netlist, kit_vscp, &mut trigps);

        // Add a print for each of the extra triggers
        for i in 0..extra_triggers.size() {
            add_debug(
                ast,
                netlist,
                n_sense_triggers + i,
                &format!(
                    "Internal '{}' trigger - {}",
                    name, extra_triggers.descriptions[i as usize]
                ),
            );
        }

        // Get the SenExprBuilder results
        let sen_results = sen_expr_builder.get_results_and_clear_updates();

        // Add the SenExprBuilder init statements to the static initialization function
        for &n in &sen_results.inits {
            au::cfunc_add_stmtsp(ast, init_funcp, n);
        }

        // Assemble the base trigger computation function
        {
            let fp = kit.comp_vecp.unwrap();
            for &n in &sen_results.pre_updates {
                au::cfunc_add_stmtsp(ast, fp, n);
            }
            if let Some(t) = trig_stmtsp {
                au::cfunc_add_stmtsp(ast, fp, t);
            }
            for &n in &sen_results.post_updates {
                au::cfunc_add_stmtsp(ast, fp, n);
            }
            // Add the initialization time triggers
            if let Some(initial) = initial_trigsp {
                let init_vscp =
                    nl::create_temp_width(ast, netlist, &format!("__V{name}DidInit"), 1);
                let r = rd(ast, flp, init_vscp);
                let cond = au::new_not(ast, flp, r);
                let ifp = au::new_if(ast, flp, cond, None, None);
                au::cfunc_add_stmtsp(ast, fp, ifp);
                ast.if_data_mut(ifp).branch_pred = VBranchPred::UNLIKELY;
                let s = util::set_var(ast, netlist, init_vscp, 1);
                ast.add_op(ifp, 2, s);
                ast.add_op(ifp, 2, initial);
            }
            util::split_check(ast, netlist, ctx, split, Some(fp));
        }
        // If there are 'pre' triggers, compute them
        if kit.n_pre_words != 0 {
            let fp = kit.comp_extp.unwrap();
            // Add an argument to the function that takes the latched values
            let latchedp = util::new_argument(
                ast,
                fp,
                kit.trig_vec_dtypep.unwrap(),
                "latched",
                VDirection::CONSTREF,
            );
            // Loop counter - can't be local because we call splitCheck
            let n_vscp =
                nl::create_temp_width(ast, netlist, &format!("__V{name}TrigPreLoopCounter"), 32);
            let nv = ast.var_scope_data(n_vscp).varp.unwrap();
            ast.var_data_mut(nv).no_reset = true;
            // Add a loop to compute the pre words
            let loopp = au::new_loop(ast, flp);
            let s = util::set_var(ast, netlist, n_vscp, 0);
            au::cfunc_add_stmtsp(ast, fp, s);
            au::cfunc_add_stmtsp(ast, fp, loopp);
            // Loop body
            let offsetp = au::new_const_u32(ast, netlist, flp, kit.n_vec_words);
            let nr = rd(ast, flp, n_vscp);
            let l_idxp = au::new_add(ast, flp, nr, offsetp);
            let r = wr(ast, flp, kit_vscp);
            let lhsp = au::new_array_sel(ast, flp, r, l_idxp);
            let (a, b) = (rd(ast, flp, kit_vscp), rd(ast, flp, n_vscp));
            let a_wordp = au::new_array_sel(ast, flp, a, b);
            let (a, b) = (rd(ast, flp, latchedp), rd(ast, flp, n_vscp));
            let b_wordp = au::new_array_sel(ast, flp, a, b);
            let notb = au::new_not(ast, flp, b_wordp);
            let rhsp = au::new_binary(ast, netlist, NodeKind::And, flp, a_wordp, notb);
            let limp = au::new_const_widthed(ast, netlist, flp, 32, n_pre_words);
            let asn = au::new_assign(ast, flp, lhsp, rhsp);
            au::loop_add_stmtsp(ast, loopp, asn);
            let inc = util::increment_var(ast, netlist, n_vscp);
            au::loop_add_stmtsp(ast, loopp, inc);
            let nr = rd(ast, flp, n_vscp);
            let lt = au::new_cmp(ast, netlist, NodeKind::Lt, flp, nr, limp);
            let lt = au::new_loop_test(ast, flp, loopp, lt);
            au::loop_add_stmtsp(ast, loopp, lt);
            util::split_check(ast, netlist, ctx, split, Some(fp));
        }

        // The debug code might leak signal names, so simply delete it when using --protect-ids
        if ctx.opts.flag("protect-ids") {
            let first = ast.op(dumpp, 3).expect("dump stmtsp");
            let t = ast.unlink_fr_back_with_next(first);
            ast.delete_tree(t);
        }
        // Done with the trigger dump function, split as might be large
        util::split_check(ast, netlist, ctx, split, Some(dumpp));

        kit
    }
}
