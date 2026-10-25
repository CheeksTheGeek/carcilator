// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Accessors mirroring `AstNode` / `AstNodeModule` methods that are shared by several
//! node kinds, whose payload structs are distinct generated types (V3Ast.h `name()`,
//! V3AstNodeOther.h:319 `AstNodeModule`).
//!
//! Helpers mirroring `AstNode` / `AstNodeDType` methods and node constructors that the
//! V3 passes call (V3Ast.h, V3AstNodeDType.h, V3AstNodes.cpp, V3AstNodeExpr.h).
//!
//! Constructors that C++ spells `new AstX{fl, ...}` and that derive their `dtypep()`

use crate::{
    Ast, DTypeTable, NodeData, NodeId, NodeKind, VEdgeType, VLifetime, VSigning, VTimescale,
};
use carc_util::FileLineId;

macro_rules! node_module_field {
    ($($get:ident, $set:ident, $field:ident: $ty:ty;)+) => {
        impl Ast {
            $(
                #[doc = concat!("`AstNodeModule::", stringify!($field), "`")]
                pub fn $get(&self, id: NodeId) -> $ty {
                    match self.kind(id) {
                        NodeKind::Class => self.class_data(id).$field.clone(),
                        NodeKind::ClassPackage => self.class_package_data(id).$field.clone(),
                        NodeKind::Iface => self.iface_data(id).$field.clone(),
                        NodeKind::Module => self.module_data(id).$field.clone(),
                        NodeKind::NotFoundModule => self.not_found_module_data(id).$field.clone(),
                        NodeKind::Package => self.package_data(id).$field.clone(),
                        NodeKind::Primitive => self.primitive_data(id).$field.clone(),
                        k => panic!("{} on non-NodeModule {:?}", stringify!($get), k),
                    }
                }
                #[doc = concat!("Setter for `AstNodeModule::", stringify!($field), "`")]
                pub fn $set(&mut self, id: NodeId, v: $ty) {
                    match self.kind(id) {
                        NodeKind::Class => self.class_data_mut(id).$field = v,
                        NodeKind::ClassPackage => self.class_package_data_mut(id).$field = v,
                        NodeKind::Iface => self.iface_data_mut(id).$field = v,
                        NodeKind::Module => self.module_data_mut(id).$field = v,
                        NodeKind::NotFoundModule => self.not_found_module_data_mut(id).$field = v,
                        NodeKind::Package => self.package_data_mut(id).$field = v,
                        NodeKind::Primitive => self.primitive_data_mut(id).$field = v,
                        k => panic!("{} on non-NodeModule {:?}", stringify!($set), k),
                    }
                }
            )+
        }
    };
}

node_module_field! {
    module_orig_name, set_module_orig_name, orig_name: String;
    module_libname, set_module_libname, libname: String;
    module_some_instance_name, set_module_some_instance_name, some_instance_name: String;
    module_depth, set_module_depth, depth: i32;
    module_level, set_module_level, level: i32;
    module_lifetime, set_module_lifetime, lifetime: VLifetime;
    module_timeunit, set_module_timeunit, timeunit: VTimescale;
    mod_public, set_mod_public, mod_public: bool;
    module_verilator_lib, set_module_verilator_lib, verilator_lib: bool;
    mod_trace, set_mod_trace, mod_trace: bool;
    module_dead, set_module_dead, dead: bool;
    module_recursive, set_module_recursive, recursive: bool;
    module_hier_block, set_module_hier_block, hier_block: bool;
    module_parameterized_template, set_module_parameterized_template, parameterized_template: bool;
}

impl Ast {
    /// `AstNode::name()` for kinds that carry a `name` member; panics otherwise.
    pub fn name(&self, id: NodeId) -> &str {
        // V3AstInlines.h:197 AstVarRef::name(): `varp() ? varp()->name() : nameThis()`
        if let NodeData::VarRef(d) = &self.data[id.index()]
            && let Some(v) = d.varp
        {
            return self.name(v);
        }
        self.data[id.index()]
            .name()
            .unwrap_or_else(|| panic!("name() on {:?}", self.kind(id)))
    }

    /// `AstNode::name()` or `None` for kinds without one.
    pub fn name_opt(&self, id: NodeId) -> Option<&str> {
        if let NodeData::VarRef(_) = &self.data[id.index()] {
            return Some(self.name(id));
        }
        self.data[id.index()].name()
    }

    /// `AstNode::name(const string&)`; panics for kinds without a `name` member.
    pub fn set_name(&mut self, id: NodeId, name: impl Into<String>) {
        let kind = self.kind(id);
        *self.data[id.index()]
            .name_mut()
            .unwrap_or_else(|| panic!("set_name() on {kind:?}")) = name.into();
    }

    /// The payload enum of `id`.
    pub fn node_data(&self, id: NodeId) -> &NodeData {
        &self.data[id.index()]
    }
}
pub use crate::props::{VL_EDATASIZE, VL_IDATASIZE, VL_QUADSIZE, vl_words_i};

// ---------------------------------------------------------------------------------
// Data type queries
// ---------------------------------------------------------------------------------
impl Ast {
    /// `AstNodeDType::isCompound()` (V3AstNodeDType.h per-class overrides) on a non-Ref dtype.
    pub fn is_compound_dtype(&self, dt: NodeId) -> bool {
        match self.kind(dt) {
            NodeKind::StructDType => !self.struct_d_type_data(dt).packed,
            NodeKind::UnionDType => !self.union_d_type_data(dt).packed,
            NodeKind::BasicDType => self.basic_d_type_data(dt).keyword.is_string(),
            NodeKind::UnpackArrayDType => self.unpack_array_d_type_data(dt).is_compound,
            NodeKind::ConstDType => self
                .sub_dtypep(dt)
                .is_some_and(|s| self.is_compound_dtype(self.skip_refp(s))),
            NodeKind::ConstraintRefDType
            | NodeKind::DefImplicitDType
            | NodeKind::EmptyQueueDType
            | NodeKind::EnumDType
            | NodeKind::StreamDType
            | NodeKind::VoidDType
            | NodeKind::PackArrayDType => false,
            _ => true,
        }
    }
    /// `AstNodeDType::isIntegralOrPacked()`.
    pub fn is_integral_or_packed_dtype(&self, dt: NodeId) -> bool {
        match self.kind(dt) {
            NodeKind::BasicDType => self.basic_d_type_data(dt).keyword.is_int_numeric(),
            NodeKind::UnpackArrayDType => false,
            _ => !self.is_compound_dtype(dt),
        }
    }
}

impl Ast {
    /// `AstNode::isEvent()`.
    pub fn is_event(&self, id: NodeId) -> bool {
        self.dtype(id).is_some_and(|d| self.is_event_dtype(d))
    }

    /// `new AstIf{fl, condp, thensp, elsesp}` (V3AstNodeStmt.h:1722).
    pub fn new_if(
        &mut self,
        fl: FileLineId,
        condp: NodeId,
        thensp: Option<NodeId>,
        elsesp: Option<NodeId>,
    ) -> NodeId {
        let id = self.new_node(NodeKind::If, fl);
        self.add_op1p(id, condp);
        if let Some(t) = thensp {
            self.add_op2p(id, t);
        }
        if let Some(e) = elsesp {
            self.add_op3p(id, e);
        }
        id
    }

    /// `new AstNeq{fl, lhsp, rhsp}` (V3AstNodeExpr.h:4549: `dtypeSetBitOrLogic(isFourstateOrNoDtype)`).
    pub fn new_neq(&mut self, dt: &mut DTypeTable, fl: FileLineId, l: NodeId, r: NodeId) -> NodeId {
        self.new_cmp(dt, NodeKind::Neq, fl, l, r)
    }

    /// `new AstEq{fl, lhsp, rhsp}`.
    pub fn new_eq(&mut self, dt: &mut DTypeTable, fl: FileLineId, l: NodeId, r: NodeId) -> NodeId {
        self.new_cmp(dt, NodeKind::Eq, fl, l, r)
    }

    fn new_cmp(
        &mut self,
        dt: &mut DTypeTable,
        kind: NodeKind,
        fl: FileLineId,
        l: NodeId,
        r: NodeId,
    ) -> NodeId {
        let four = self.is_fourstate_or_no_dtype2(l, r);
        let id = self.new_node(kind, fl);
        self.add_op1p(id, l);
        self.add_op2p(id, r);
        let nd = if four {
            dt.find_logic_default(self, fl)
        } else {
            dt.find_bit_default(self, fl)
        };
        self.set_dtype(id, Some(nd));
        id
    }

    /// `AstNeq::newTyped` (V3AstNodes.cpp:2244).
    pub fn new_neq_typed(
        &mut self,
        dt: &mut DTypeTable,
        fl: FileLineId,
        l: NodeId,
        r: NodeId,
    ) -> NodeId {
        let kind = if self.is_string(l) && self.is_string(r) {
            NodeKind::NeqN
        } else if self.is_double(l) && self.is_double(r) {
            NodeKind::NeqD
        } else {
            NodeKind::Neq
        };
        if kind == NodeKind::Neq {
            self.new_neq(dt, fl, l, r)
        } else {
            self.new_cmp(dt, kind, fl, l, r)
        }
    }

    /// `AstEq::newTyped` (V3AstNodes.cpp:1815).
    pub fn new_eq_typed(
        &mut self,
        dt: &mut DTypeTable,
        fl: FileLineId,
        l: NodeId,
        r: NodeId,
    ) -> NodeId {
        let kind = if self.is_string(l) && self.is_string(r) {
            NodeKind::EqN
        } else if self.is_double(l) && self.is_double(r) {
            NodeKind::EqD
        } else {
            NodeKind::Eq
        };
        self.new_cmp(dt, kind, fl, l, r)
    }

    /// A binary node whose dtype is copied from `lhsp` (`AstXor`, `AstAnd`, `AstOr`, ...:
    /// `dtypeFrom(lhsp)`).
    pub fn new_biop_from_lhs(
        &mut self,
        kind: NodeKind,
        fl: FileLineId,
        l: NodeId,
        r: NodeId,
    ) -> NodeId {
        let id = self.new_node(kind, fl);
        self.add_op1p(id, l);
        self.add_op2p(id, r);
        self.dtype_from(id, l);
        id
    }
}

// ---------------------------------------------------------------------------------
// AstSenItem / AstSenTree / AstActive helpers (V3AstNodeOther.h, V3AstNodes.cpp:3872)
// ---------------------------------------------------------------------------------
impl VEdgeType {
    /// `VEdgeType::clockedStmt`.
    pub fn clocked_stmt(self) -> bool {
        self.0 <= VEdgeType::INITIAL_NBA.0
    }
    /// `VEdgeType::anEdge`.
    pub fn an_edge(self) -> bool {
        self == VEdgeType::BOTHEDGE || self == VEdgeType::POSEDGE || self == VEdgeType::NEGEDGE
    }
}

impl Ast {
    /// `AstSenItem::isClocked()`.
    pub fn sen_item_is_clocked(&self, id: NodeId) -> bool {
        self.sen_item_data(id).edge_type.clocked_stmt()
    }
    /// `AstSenItem::isComboOrStar()`.
    pub fn sen_item_is_combo_or_star(&self, id: NodeId) -> bool {
        let e = self.sen_item_data(id).edge_type;
        e == VEdgeType::COMBO || e == VEdgeType::COMBO_STAR
    }
    /// `AstSenItem::isInitial()`.
    pub fn sen_item_is_initial(&self, id: NodeId) -> bool {
        self.sen_item_data(id).edge_type == VEdgeType::INITIAL
    }
    /// `AstSenItem::isNever()`.
    pub fn sen_item_is_never(&self, id: NodeId) -> bool {
        self.sen_item_data(id).edge_type == VEdgeType::NEVER
    }

    fn sen_tree_any(&self, id: NodeId, f: impl Fn(&Ast, NodeId) -> bool) -> bool {
        let mut p = Some(
            self.op1p(id)
                .expect("SENTREE without any SENITEMs under it"),
        );
        while let Some(s) = p {
            if f(self, s) {
                return true;
            }
            p = self.next(s);
        }
        false
    }
    /// `AstSenTree::hasClocked`.
    pub fn sen_tree_has_clocked(&self, id: NodeId) -> bool {
        self.sen_tree_any(id, |a, s| a.sen_item_is_clocked(s))
    }
    /// `AstSenTree::hasCombo`.
    pub fn sen_tree_has_combo(&self, id: NodeId) -> bool {
        self.sen_tree_any(id, |a, s| a.sen_item_is_combo_or_star(s))
    }
    /// `AstSenTree::hasInitial`.
    pub fn sen_tree_has_initial(&self, id: NodeId) -> bool {
        self.sen_tree_any(id, |a, s| a.sen_item_is_initial(s))
    }
    /// `AstSenTree::hasEdge`.
    pub fn sen_tree_has_edge(&self, id: NodeId) -> bool {
        self.sen_tree_any(id, |a, s| a.sen_item_data(s).edge_type.an_edge())
    }

    /// `new AstSenItem{fl, edgeType}` for the `Combo`/`Initial`/... tag constructors.
    pub fn new_sen_item_kind(&mut self, fl: FileLineId, edge_type: VEdgeType) -> NodeId {
        let id = self.new_node(NodeKind::SenItem, fl);
        self.sen_item_data_mut(id).edge_type = edge_type;
        id
    }

    /// `new AstSenTree{fl, sensesp}`.
    pub fn new_sen_tree(&mut self, fl: FileLineId, sensesp: NodeId) -> NodeId {
        let id = self.new_node(NodeKind::SenTree, fl);
        self.add_op1p(id, sensesp);
        id
    }

    /// `new AstActive{fl, name, sentreep}`.
    pub fn new_active(&mut self, fl: FileLineId, name: &str, sentreep: NodeId) -> NodeId {
        let id = self.new_node(NodeKind::Active, fl);
        self.active_data_mut(id).name = name.to_string();
        self.active_data_mut(id).sentreep = Some(sentreep);
        id
    }

    /// `AstNode::forall` over `VarRef` nodes of a subtree: true when `f` holds for all.
    pub fn forall_var_refs(&self, nodep: NodeId, f: &mut dyn FnMut(&Ast, NodeId) -> bool) -> bool {
        if self.kind(nodep) == NodeKind::VarRef && !f(self, nodep) {
            return false;
        }
        for n in 1..=4 {
            let mut c = self.op(nodep, n);
            while let Some(x) = c {
                if !self.forall_var_refs(x, f) {
                    return false;
                }
                c = self.next(x);
            }
        }
        true
    }
}

// ---------------------------------------------------------------------------------
// Constructors used by V3Delayed / V3SharedTmps
// ---------------------------------------------------------------------------------
impl DTypeTable {
    /// `AstTypeTable::findVoidDType` (V3AstNodes.cpp:4200).
    pub fn find_void(&mut self, ast: &mut Ast, fl: FileLineId) -> NodeId {
        if let Some(p) = ast.type_table_data(self.typetable).voidp {
            return p;
        }
        let newp = ast.new_node(NodeKind::VoidDType, fl);
        ast.set_dtype(newp, Some(newp));
        ast.add_op1p(self.typetable, newp); // addTypesp
        ast.type_table_data_mut(self.typetable).voidp = Some(newp);
        newp
    }

    /// `new AstNBACommitQueueDType{fl, subDTypep, partial}` added to the type table
    /// (V3AstNodeDType.h:1156; `typeTablep()->addTypesp`).
    pub fn new_nba_commit_queue_dtype(
        &mut self,
        ast: &mut Ast,
        fl: FileLineId,
        sub_dtypep: NodeId,
        partial: bool,
    ) -> NodeId {
        let id = ast.new_node(NodeKind::NBACommitQueueDType, fl);
        {
            let d = ast.nba_commit_queue_d_type_data_mut(id);
            d.partial = partial;
            d.sub_d_typep = Some(sub_dtypep);
        }
        ast.set_dtype(id, Some(id));
        ast.add_op1p(self.typetable, id); // addTypesp
        id
    }
}

impl Ast {
    /// `new AstVar{fl, type, name, dtypep}` (V3AstNodeOther.h:2450): `origName` is `name`.
    pub fn new_var(
        &mut self,
        fl: FileLineId,
        var_type: crate::VVarType,
        name: &str,
        dtypep: NodeId,
    ) -> NodeId {
        let id = self.new_node(NodeKind::Var, fl);
        {
            let d = self.var_data_mut(id);
            d.name = name.to_string();
            d.orig_name = name.to_string();
            d.var_type = var_type;
        }
        self.set_dtype(id, Some(dtypep));
        id
    }

    /// `new AstVarScope{fl, scopep, varp}` (V3AstNodeOther.h:2791): `trace` on, `dtypeFrom(varp)`.
    pub fn new_var_scope(&mut self, fl: FileLineId, scopep: NodeId, varp: NodeId) -> NodeId {
        let id = self.new_node(NodeKind::VarScope, fl);
        {
            let d = self.var_scope_data_mut(id);
            d.scopep = Some(scopep);
            d.varp = Some(varp);
            d.trace = true;
        }
        self.dtype_from(id, varp);
        id
    }

    /// `AstNode::shortName()` of a Var: the name with `__PVT__` removed (V3Ast.cpp:196).
    pub fn var_short_name(&self, varp: NodeId) -> String {
        self.var_data(varp).name.replace("__PVT__", "")
    }

    /// `new AstNot{fl, lhsp}` (`dtypeFrom(lhsp)`).
    pub fn new_not(&mut self, fl: FileLineId, lhsp: NodeId) -> NodeId {
        let id = self.new_node(NodeKind::Not, fl);
        self.add_op1p(id, lhsp);
        self.dtype_from(id, lhsp);
        id
    }

    /// `new AstCMethodHard{fl, fromp, method}` (V3AstNodeExpr.h:834); callers set the dtype.
    pub fn new_cmethod_hard(
        &mut self,
        fl: FileLineId,
        fromp: NodeId,
        method: crate::VCMethod,
    ) -> NodeId {
        let id = self.new_node(NodeKind::CMethodHard, fl);
        self.add_op1p(id, fromp);
        self.c_method_hard_data_mut(id).method = method;
        id
    }

    /// `AstNodeExpr::makeStmt()`: wrap an expression in an `AstStmtExpr`.
    pub fn make_stmt(&mut self, exprp: NodeId) -> NodeId {
        let fl = self.fileline(exprp);
        let id = self.new_node(NodeKind::StmtExpr, fl);
        self.add_op1p(id, exprp);
        id
    }

    /// `AstCStmt::add(const std::string&)`.
    pub fn cstmt_add_text(&mut self, cstmtp: NodeId, text: &str) {
        let fl = self.fileline(cstmtp);
        let t = self.new_node(NodeKind::Text, fl);
        self.text_data_mut(t).text = text.to_string();
        self.add_op1p(cstmtp, t);
    }

    /// `AstSenTree::addSensesp`.
    pub fn sen_tree_add_sensesp(&mut self, sentreep: NodeId, nodep: NodeId) {
        self.add_op1p(sentreep, nodep);
    }
}

impl Ast {
    /// `AstNodeProcedure::isSuspendable()`.
    pub fn node_procedure_suspendable(&self, id: NodeId) -> bool {
        match self.kind(id) {
            NodeKind::Always => self.always_data(id).suspendable,
            NodeKind::AlwaysObserved => self.always_observed_data(id).suspendable,
            NodeKind::AlwaysPost => self.always_post_data(id).suspendable,
            NodeKind::AlwaysPostponed => self.always_postponed_data(id).suspendable,
            NodeKind::AlwaysPre => self.always_pre_data(id).suspendable,
            NodeKind::AlwaysReactive => self.always_reactive_data(id).suspendable,
            NodeKind::Final => self.final_data(id).suspendable,
            NodeKind::Initial => self.initial_data(id).suspendable,
            NodeKind::InitialAutomatic => self.initial_automatic_data(id).suspendable,
            NodeKind::InitialStatic => self.initial_static_data(id).suspendable,
            k => panic!("node_procedure_suspendable on {k:?}"),
        }
    }
}

impl Ast {
    /// `new AstVar{fl, type, name, examplep}` (V3AstNodeOther.h:2475): a variable of the
    /// same data type as `examplep`.
    pub fn new_var_example(
        &mut self,
        fl: FileLineId,
        var_type: crate::VVarType,
        name: &str,
        examplep: NodeId,
    ) -> NodeId {
        let id = self.new_node(NodeKind::Var, fl);
        {
            let d = self.var_data_mut(id);
            d.name = name.to_string();
            d.orig_name = name.to_string();
            d.var_type = var_type;
        }
        if let Some(child) = self.op1p(examplep) {
            let c = self.clone_tree(child, true);
            self.set_op1p(id, c); // childDTypep
        }
        self.dtype_from(id, examplep);
        id
    }
}

impl Ast {
    /// `new AstConcat{fl, lhsp, rhsp}` (V3AstNodeExpr.h:3102).
    pub fn new_concat(
        &mut self,
        dt: &mut DTypeTable,
        fl: FileLineId,
        lhsp: NodeId,
        rhsp: NodeId,
    ) -> NodeId {
        let id = self.new_node(NodeKind::Concat, fl);
        self.add_op1p(id, lhsp);
        self.add_op2p(id, rhsp);
        if self.dtype(lhsp).is_some() && self.dtype(rhsp).is_some() {
            let w = self.width(lhsp) + self.width(rhsp);
            let four = self.is_fourstate_or_no_dtype2(lhsp, rhsp);
            let nd = dt.find_bit_or_logic(self, fl, w, w, VSigning::UNSIGNED, four);
            self.set_dtype(id, Some(nd));
        }
        id
    }

    /// `new AstAlways{assignp}` (V3AstInlines.h:155): a continuous assignment as a process.
    pub fn new_always_assignw(&mut self, assignp: NodeId) -> NodeId {
        let fl = self.fileline(assignp);
        let id = self.new_node(NodeKind::Always, fl);
        self.add_op2p(id, assignp); // NodeProcedure::stmtsp
        self.always_data_mut(id).keyword = crate::VAlwaysKwd::CONT_ASSIGN;
        id
    }

    /// `AstScope::comboActivep` (V3AstNodes.cpp:3762).
    pub fn scope_combo_activep(&mut self, scopep: NodeId, create: bool) -> Option<NodeId> {
        // Use an existing one
        let mut p = self.op2p(scopep);
        while let Some(n) = p {
            if self.kind(n) == NodeKind::Active {
                let st = self
                    .active_data(n)
                    .sentreep
                    .expect("Active without sentreep");
                if self.sen_tree_has_combo(st) {
                    return Some(n);
                }
            }
            p = self.next(n);
        }
        if !create {
            return None;
        }
        // Otherwise create a new one
        let flp = self.fileline(scopep);
        let senitemp = self.new_sen_item_kind(flp, crate::VEdgeType::COMBO);
        let sentreep = self.new_sen_tree(flp, senitemp);
        let activep = self.new_active(flp, "", sentreep);
        self.set_op1p(activep, sentreep); // senTreeStorep(sentreep())
        self.add_op2p(scopep, activep); // addBlocksp
        Some(activep)
    }
}

// ---------------------------------------------------------------------------------
// Unpacked array values (AstConsArray, AstUnpackArrayDType, AstArraySel)
// ---------------------------------------------------------------------------------
impl Ast {
    /// `new AstRange{fl, left, right}` (two unsized-32 constants).
    pub fn new_range_ints(
        &mut self,
        dt: &mut DTypeTable,
        fl: FileLineId,
        left: i32,
        right: i32,
    ) -> NodeId {
        let id = self.new_node(NodeKind::Range, fl);
        let l = self.new_const_u32(dt, fl, left as u32);
        let r = self.new_const_u32(dt, fl, right as u32);
        self.add_op1p(id, l);
        self.add_op2p(id, r);
        id
    }

    /// `new AstArraySel{fl, fromp, bitp}` (V3AstNodeExpr.h:4875): dtype is the array's sub dtype.
    pub fn new_array_sel(&mut self, fl: FileLineId, fromp: NodeId, bitp: NodeId) -> NodeId {
        let id = self.new_node(NodeKind::ArraySel, fl);
        let fdt = self.dtype(fromp).map(|d| self.skip_refp(d));
        self.add_op1p(id, fromp);
        self.add_op2p(id, bitp);
        if let Some(a) = fdt
            && matches!(
                self.kind(a),
                NodeKind::PackArrayDType | NodeKind::UnpackArrayDType
            )
        {
            let sub = self.sub_dtypep(a);
            self.set_dtype(id, sub);
        }
        id
    }

    /// `new AstConsArray{fl, dtypep, defaultp}`.
    pub fn new_cons_array(
        &mut self,
        fl: FileLineId,
        dtypep: NodeId,
        defaultp: Option<NodeId>,
    ) -> NodeId {
        let id = self.new_node(NodeKind::ConsArray, fl);
        self.set_dtype(id, Some(dtypep));
        if let Some(d) = defaultp {
            self.add_op1p(id, d);
        }
        id
    }

    /// `AstConsArray::valuep(index)`: the value at the index, or the default if not given.
    pub fn cons_array_valuep(&self, id: NodeId, index: u64) -> Option<NodeId> {
        match self.cons_array_data(id).itemps.get(&index) {
            Some(&item) => self.op2p(item),
            None => self.op1p(id),
        }
    }

    /// `AstConsArray::valuep(index, newp)` (V3AstNodes.cpp:1377): add the value of an element
    /// that must not be given yet.
    pub fn cons_array_set_value(&mut self, id: NodeId, index: u64, newp: NodeId) {
        let fl = self.fileline(id);
        let next = self
            .cons_array_data(id)
            .itemps
            .range(index..)
            .next()
            .map(|(k, v)| (*k, *v));
        assert!(
            next.is_none_or(|(k, _)| k != index),
            "Array value element already given {index}"
        );
        let item = self.new_node(NodeKind::ConsArrayItem, fl);
        self.cons_array_item_data_mut(item).index = index;
        self.add_op2p(item, newp);
        match next {
            None => self.add_op2p(id, item),
            Some((_, nextp)) => self.add_here_this_as_next(nextp, item),
        }
        self.cons_array_data_mut(id).itemps.insert(index, item);
    }
}

impl DTypeTable {
    /// `new AstUnpackArrayDType{fl, subDTypep, rangep}` added to the type table
    /// (`typeTablep()->addTypesp`). Width, widthMin and signing come from the sub type.
    pub fn new_unpack_array_dtype(
        &mut self,
        ast: &mut Ast,
        fl: FileLineId,
        sub_dtypep: NodeId,
        rangep: NodeId,
    ) -> NodeId {
        let id = ast.new_node(NodeKind::UnpackArrayDType, fl);
        let (w, wm, nm) = {
            let (w, wm) = (ast.width(sub_dtypep), {
                // raw m_widthMin (widthFromSub copies the raw field)
                crate::dump::dtype_info(&ast.data[sub_dtypep.index()]).map_or(0, |i| i.1)
            });
            (w, wm, ast.numeric(sub_dtypep))
        };
        ast.add_op2p(id, rangep);
        {
            let d = ast.unpack_array_d_type_data_mut(id);
            d.ref_d_typep = Some(sub_dtypep);
            d.width = w;
            d.width_min = wm;
            d.numeric = nm;
        }
        ast.set_dtype(id, Some(id));
        ast.add_op1p(self.typetable, id);
        id
    }
}
