// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! `AstNode` accessor and predicate helpers that V3Const uses (V3Ast.h, V3AstInlines.h,
//! V3AstNodes.cpp), written as free functions so they cannot shadow inherent `Ast`
//! methods that other lanes add.

use carc_ast::{
    Ast, Group, NODE_INFO, NodeId, NodeKind, VAccess, VBasicDTypeKwd, VDirection, VLifetime,
    VSigning,
};

use crate::VWidthMinUsage;

// ---------------------------------------------------------------------------------------
// Operand accessors
// ---------------------------------------------------------------------------------------

/// Operand slot (1-based) of the C++ accessor `name` for `kind`, e.g. `thenp`.
pub fn op_slot(kind: NodeKind, name: &str) -> usize {
    match name {
        "lhsp" if kind.is_node_assign() => 2,
        "rhsp" if kind.is_node_assign() => 1,
        "lhsp" => 1,
        "rhsp" => 2,
        "thsp" => 3,
        "fhsp" => 4,
        _ => Ast::op_index(kind, name)
            .map(|i| i + 1)
            .unwrap_or_else(|| panic!("{} has no operand named {name}", kind.name())),
    }
}

/// Child by C++ accessor name (`None` if the slot is empty).
pub fn opt(ast: &Ast, id: NodeId, name: &str) -> Option<NodeId> {
    ast.op(id, op_slot(ast.kind(id), name))
}

/// Child by C++ accessor name; the slot must be populated.
pub fn req(ast: &Ast, id: NodeId, name: &str) -> NodeId {
    opt(ast, id, name).unwrap_or_else(|| panic!("{} has empty {name}", ast.kind(id).name()))
}

macro_rules! accessors {
    ($($f:ident / $fo:ident = $n:literal),+ $(,)?) => {
        $(
            #[doc = concat!("`->", $n, "()`")]
            pub fn $f(ast: &Ast, id: NodeId) -> NodeId { req(ast, id, $n) }
            #[doc = concat!("`->", $n, "()` that may be null")]
            pub fn $fo(ast: &Ast, id: NodeId) -> Option<NodeId> { opt(ast, id, $n) }
        )+
    };
}
accessors!(
    lhsp / lhsp_opt = "lhsp",
    rhsp / rhsp_opt = "rhsp",
    thsp / thsp_opt = "thsp",
    fhsp / fhsp_opt = "fhsp",
    condp / condp_opt = "condp",
    thenp / thenp_opt = "thenp",
    elsep / elsep_opt = "elsep",
    fromp / fromp_opt = "fromp",
    lsbp / lsbp_opt = "lsbp",
    srcp / srcp_opt = "srcp",
    countp / countp_opt = "countp",
    exprp / exprp_opt = "exprp",
);

/// `VN_IS(nodep, Kind)` for a concrete kind.
pub fn is_kind(ast: &Ast, id: NodeId, kind: NodeKind) -> bool {
    ast.kind(id) == kind
}

/// `VN_IS(nodep, Group)` for an abstract class.
pub fn is_group(ast: &Ast, id: NodeId, g: Group) -> bool {
    ast.kind(id).is_group(g)
}

// ---------------------------------------------------------------------------------------
// Data types
// ---------------------------------------------------------------------------------------

macro_rules! dtype_meta_match {
    ($ast:expr, $dt:expr, $($k:ident => $f:ident),+ $(,)?) => {
        match $ast.kind($dt) {
            $(NodeKind::$k => { let d = $ast.$f($dt); Some((d.width, d.width_min, d.numeric)) })+
            _ => None,
        }
    };
}

/// `(width, widthMin-as-stored, numeric)` of a data-type node.
pub fn dtype_meta(ast: &Ast, dt: NodeId) -> (i32, i32, VSigning) {
    dtype_meta_match!(
        ast, dt,
        AssocArrayDType => assoc_array_d_type_data,
        BasicDType => basic_d_type_data,
        BracketArrayDType => bracket_array_d_type_data,
        CDType => cd_type_data,
        ClassRefDType => class_ref_d_type_data,
        ConstDType => const_d_type_data,
        ConstraintRefDType => constraint_ref_d_type_data,
        CoverCrossDType => cover_cross_d_type_data,
        CoverpointDType => coverpoint_d_type_data,
        DefImplicitDType => def_implicit_d_type_data,
        DynArrayDType => dyn_array_d_type_data,
        EmptyQueueDType => empty_queue_d_type_data,
        EnumDType => enum_d_type_data,
        IfaceGenericDType => iface_generic_d_type_data,
        IfaceRefDType => iface_ref_d_type_data,
        MemberDType => member_d_type_data,
        NBACommitQueueDType => nba_commit_queue_d_type_data,
        ParamTypeDType => param_type_d_type_data,
        ParseTypeDType => parse_type_d_type_data,
        QueueDType => queue_d_type_data,
        RefDType => ref_d_type_data,
        RequireDType => require_d_type_data,
        SampleQueueDType => sample_queue_d_type_data,
        StreamDType => stream_d_type_data,
        UnsizedArrayDType => unsized_array_d_type_data,
        VoidDType => void_d_type_data,
        WildcardArrayDType => wildcard_array_d_type_data,
        PackArrayDType => pack_array_d_type_data,
        UnpackArrayDType => unpack_array_d_type_data,
        StructDType => struct_d_type_data,
        UnionDType => union_d_type_data,
    )
    .unwrap_or((0, 0, VSigning::NOSIGN))
}

/// `AstNodeDType::width()`.
pub fn dtype_width(ast: &Ast, dt: NodeId) -> i32 {
    dtype_meta(ast, dt).0
}

/// `AstNodeDType::widthMin()` (`m_widthMin ? m_widthMin : m_width`).
pub fn dtype_width_min(ast: &Ast, dt: NodeId) -> i32 {
    let (w, wm, _) = dtype_meta(ast, dt);
    if wm != 0 { wm } else { w }
}

/// `AstNodeDType::refDTypep()` for the kinds that have one.
fn ref_d_typep(ast: &Ast, dt: NodeId) -> Option<NodeId> {
    match ast.kind(dt) {
        NodeKind::AssocArrayDType => ast.assoc_array_d_type_data(dt).ref_d_typep,
        NodeKind::ConstDType => ast.const_d_type_data(dt).ref_d_typep,
        NodeKind::DynArrayDType => ast.dyn_array_d_type_data(dt).ref_d_typep,
        NodeKind::EnumDType => ast.enum_d_type_data(dt).ref_d_typep,
        NodeKind::MemberDType => ast.member_d_type_data(dt).ref_d_typep,
        NodeKind::QueueDType => ast.queue_d_type_data(dt).ref_d_typep,
        NodeKind::RefDType => ast.ref_d_type_data(dt).ref_d_typep,
        NodeKind::SampleQueueDType => ast.sample_queue_d_type_data(dt).ref_d_typep,
        NodeKind::UnsizedArrayDType => ast.unsized_array_d_type_data(dt).ref_d_typep,
        NodeKind::WildcardArrayDType => ast.wildcard_array_d_type_data(dt).ref_d_typep,
        NodeKind::PackArrayDType => ast.pack_array_d_type_data(dt).ref_d_typep,
        NodeKind::UnpackArrayDType => ast.unpack_array_d_type_data(dt).ref_d_typep,
        _ => None,
    }
}

/// `AstNodeDType::subDTypep()`: the pointed-to type, else the `childDTypep()` operand.
pub fn sub_d_typep(ast: &Ast, dt: NodeId) -> Option<NodeId> {
    if let Some(r) = ref_d_typep(ast, dt) {
        return Some(r);
    }
    if matches!(ast.kind(dt), NodeKind::NBACommitQueueDType) {
        return ast.nba_commit_queue_d_type_data(dt).sub_d_typep;
    }
    Ast::op_index(ast.kind(dt), "childDTypep").and_then(|i| ast.op(dt, i + 1))
}

/// `AstNodeDType::skipRefp()`: strip typedef/const/ref wrappers (not enums).
pub fn skip_refp(ast: &Ast, dt: NodeId) -> NodeId {
    let mut cur = dt;
    for _ in 0..1000 {
        match ast.kind(cur) {
            NodeKind::MemberDType
            | NodeKind::ParamTypeDType
            | NodeKind::RefDType
            | NodeKind::RequireDType
            | NodeKind::ConstDType => match sub_d_typep(ast, cur) {
                Some(s) => cur = s,
                None => return cur,
            },
            _ => return cur,
        }
    }
    cur
}

/// `AstNodeDType::skipRefToEnump()`: like `skipRefp` but stops at an enum.
pub fn skip_ref_to_enump(ast: &Ast, dt: NodeId) -> NodeId {
    let mut cur = dt;
    for _ in 0..1000 {
        match ast.kind(cur) {
            NodeKind::MemberDType
            | NodeKind::ParamTypeDType
            | NodeKind::RefDType
            | NodeKind::RequireDType
            | NodeKind::ConstDType => match sub_d_typep(ast, cur) {
                Some(s) => cur = s,
                None => return cur,
            },
            _ => return cur,
        }
    }
    cur
}

/// `AstNodeDType::basicp()`.
pub fn dtype_basicp(ast: &Ast, dt: NodeId) -> Option<NodeId> {
    let mut cur = dt;
    for _ in 0..1000 {
        match ast.kind(cur) {
            NodeKind::BasicDType => return Some(cur),
            NodeKind::PackArrayDType
            | NodeKind::UnpackArrayDType
            | NodeKind::DynArrayDType
            | NodeKind::QueueDType
            | NodeKind::AssocArrayDType
            | NodeKind::WildcardArrayDType
            | NodeKind::UnsizedArrayDType
            | NodeKind::RefDType
            | NodeKind::ConstDType
            | NodeKind::EnumDType
            | NodeKind::MemberDType
            | NodeKind::ParamTypeDType
            | NodeKind::RequireDType => cur = sub_d_typep(ast, cur)?,
            _ => return None,
        }
    }
    None
}

/// `AstNodeDType::isFourstate()`.
pub fn dtype_is_fourstate(ast: &Ast, dt: NodeId) -> bool {
    match ast.kind(dt) {
        NodeKind::StructDType => ast.struct_d_type_data(dt).is_fourstate,
        NodeKind::UnionDType => ast.union_d_type_data(dt).is_fourstate,
        _ => match dtype_basicp(ast, dt) {
            Some(b) => ast.basic_d_type_data(b).keyword.is_fourstate(),
            None => false,
        },
    }
}

// ---------------------------------------------------------------------------------------
// Node-level width/sign queries (V3AstInlines.h)
// ---------------------------------------------------------------------------------------

/// `AstNode::width()`.
pub fn width(ast: &Ast, id: NodeId) -> i32 {
    ast.dtype(id).map_or(0, |d| dtype_width(ast, d))
}

/// `AstNode::widthMin()`.
pub fn width_min(ast: &Ast, id: NodeId) -> i32 {
    ast.dtype(id).map_or(0, |d| dtype_width_min(ast, d))
}

/// `AstNode::widthMinV()`.
pub fn width_min_v(ast: &Ast, usage: VWidthMinUsage, id: NodeId) -> i32 {
    if usage == VWidthMinUsage::VerilogWidth {
        width_min(ast, id)
    } else {
        width(ast, id)
    }
}

/// `AstNode::width1()`.
pub fn width1(ast: &Ast, id: NodeId) -> bool {
    ast.dtype(id).is_some_and(|d| dtype_width(ast, d) == 1)
}

/// `AstNode::isWide()`.
pub fn is_wide(ast: &Ast, id: NodeId) -> bool {
    width(ast, id) > 64
}

/// `AstNode::isQuad()`.
pub fn is_quad(ast: &Ast, id: NodeId) -> bool {
    let w = width(ast, id);
    w > 32 && w <= 64
}

/// `AstNode::isSigned()`.
pub fn is_signed(ast: &Ast, id: NodeId) -> bool {
    ast.dtype(id)
        .is_some_and(|d| dtype_meta(ast, d).2.is_signed())
}

/// Keyword of the node's basic dtype.
fn basic_kwd(ast: &Ast, id: NodeId) -> Option<VBasicDTypeKwd> {
    let d = ast.dtype(id)?;
    let b = dtype_basicp(ast, d)?;
    Some(ast.basic_d_type_data(b).keyword)
}

/// `AstNodeDType::isDouble()`.
pub fn dtype_is_double(ast: &Ast, dt: NodeId) -> bool {
    dtype_basicp(ast, dt).is_some_and(|b| ast.basic_d_type_data(b).keyword.is_double())
}

/// `AstNodeDType::isString()`.
pub fn dtype_is_string(ast: &Ast, dt: NodeId) -> bool {
    dtype_basicp(ast, dt).is_some_and(|b| ast.basic_d_type_data(b).keyword.is_string())
}

/// `AstNodeDType::widthSized()`.
pub fn dtype_width_sized(ast: &Ast, dt: NodeId) -> bool {
    let (w, wm, _) = dtype_meta(ast, dt);
    wm == 0 || wm == w
}

/// `AstNode::isDouble()`.
pub fn is_double(ast: &Ast, id: NodeId) -> bool {
    basic_kwd(ast, id).is_some_and(|k| k.is_double())
}

/// `AstNode::isString()`.
pub fn is_string(ast: &Ast, id: NodeId) -> bool {
    basic_kwd(ast, id).is_some_and(|k| k.is_string())
}

/// `AstNode::isFourstate()` through the dtype (`dtypep()->isFourstate()`).
pub fn is_fourstate(ast: &Ast, id: NodeId) -> bool {
    ast.dtype(id).is_some_and(|d| dtype_is_fourstate(ast, d))
}

/// `isFourstateOrNoDtype` helper of the binary-op constructors (V3AstNodeExpr.h:
/// `lhsp->dtypep() ? isFourstate : false` — a missing dtype counts as four-state).
pub fn is_fourstate_or_no_dtype(ast: &Ast, id: NodeId) -> bool {
    match ast.dtype(id) {
        Some(d) => dtype_is_fourstate(ast, d),
        None => true,
    }
}

// ---------------------------------------------------------------------------------------
// Constants
// ---------------------------------------------------------------------------------------

/// `VN_IS(nodep, Const)`.
pub fn is_const(ast: &Ast, id: NodeId) -> bool {
    ast.kind(id) == NodeKind::Const
}

/// `AstNode::isZero()`.
pub fn is_zero(ast: &Ast, id: NodeId) -> bool {
    is_const(ast, id) && ast.const_data(id).num.is_eq_zero()
}

/// `AstNode::isNeqZero()`.
pub fn is_neq_zero(ast: &Ast, id: NodeId) -> bool {
    is_const(ast, id) && ast.const_data(id).num.is_neq_zero()
}

/// `AstNode::isOne()`.
pub fn is_one(ast: &Ast, id: NodeId) -> bool {
    is_const(ast, id) && ast.const_data(id).num.is_eq_one()
}

/// `AstNode::isNull()`.
pub fn is_null(ast: &Ast, id: NodeId) -> bool {
    is_const(ast, id) && ast.const_data(id).num.is_null()
}

/// `AstNode::isAllOnes()` (`AstConst::isEqAllOnes`: all ones in `width()` bits).
pub fn is_all_ones(ast: &Ast, id: NodeId) -> bool {
    is_const(ast, id) && ast.const_data(id).num.is_eq_all_ones(width(ast, id))
}

/// `AstNode::isAllOnesV()` (`AstConst::isEqAllOnesV`: Verilog width rules).
pub fn is_all_ones_v(ast: &Ast, usage: VWidthMinUsage, id: NodeId) -> bool {
    is_const(ast, id)
        && ast
            .const_data(id)
            .num
            .is_eq_all_ones(width_min_v(ast, usage, id))
}

/// `AstNode::isClassHandleValue()`.
pub fn is_class_handle_value(ast: &Ast, id: NodeId) -> bool {
    is_null(ast, id)
        || ast.dtype(id).is_some_and(|d| {
            let s = skip_refp(ast, d);
            ast.kind(s) == NodeKind::ClassRefDType
        })
}

/// `AstConst::toUInt()`.
pub fn const_to_uint(ast: &Ast, id: NodeId) -> u32 {
    ast.const_data(id).num.to_uint()
}

/// `AstConst::toSInt()`.
pub fn const_to_sint(ast: &Ast, id: NodeId) -> i32 {
    ast.const_data(id).num.to_sint()
}

// ---------------------------------------------------------------------------------------
// Variables
// ---------------------------------------------------------------------------------------

/// `AstNodeVarRef::varp()`.
pub fn varref_varp(ast: &Ast, id: NodeId) -> Option<NodeId> {
    match ast.kind(id) {
        NodeKind::VarRef => ast.var_ref_data(id).varp,
        NodeKind::VarXRef => ast.var_x_ref_data(id).varp,
        k => panic!("{} is not a NodeVarRef", k.name()),
    }
}

/// `AstNodeVarRef::access()`.
pub fn varref_access(ast: &Ast, id: NodeId) -> VAccess {
    match ast.kind(id) {
        NodeKind::VarRef => ast.var_ref_data(id).access,
        NodeKind::VarXRef => ast.var_x_ref_data(id).access,
        k => panic!("{} is not a NodeVarRef", k.name()),
    }
}

/// `VAccess::isWriteOrRW()`.
pub fn access_is_write_or_rw(a: VAccess) -> bool {
    a == VAccess::WRITE || a == VAccess::READWRITE
}

/// `VAccess::isReadOrRW()`.
pub fn access_is_read_or_rw(a: VAccess) -> bool {
    a == VAccess::READ || a == VAccess::READWRITE
}

/// `VDirection::isInoutOrRef()`.
pub fn direction_is_inout_or_ref(d: VDirection) -> bool {
    d == VDirection::INOUT || d == VDirection::REF || d == VDirection::CONSTREF
}

/// `VLifetime::isStatic()`.
pub fn lifetime_is_static(l: VLifetime) -> bool {
    l == VLifetime::STATIC_EXPLICIT || l == VLifetime::STATIC_IMPLICIT
}

// ---------------------------------------------------------------------------------------
// Tree shape
// ---------------------------------------------------------------------------------------

/// `AstNode::exists`: does any node of the tree (children only, not `next`) satisfy `f`?
pub fn exists(ast: &Ast, id: NodeId, f: &mut dyn FnMut(&Ast, NodeId) -> bool) -> bool {
    if f(ast, id) {
        return true;
    }
    for n in 1..=4 {
        let mut cur = ast.op(id, n);
        while let Some(c) = cur {
            if exists(ast, c, f) {
                return true;
            }
            cur = ast.next(c);
        }
    }
    false
}

/// `AstNode::isLargerThan(limit)`.
pub fn is_larger_than(ast: &Ast, id: NodeId, limit: i32) -> bool {
    let mut count = 0;
    exists(ast, id, &mut |_, _| {
        count += 1;
        count > limit
    })
}

/// `AstNode::sameNode` for the expression kinds (V3AstNodeExpr.h overrides); the C++
/// default is `true`.
pub fn same_node(ast: &Ast, a: NodeId, b: NodeId) -> bool {
    match ast.kind(a) {
        NodeKind::Const => ast.const_data(a).num.is_case_eq(&ast.const_data(b).num),
        NodeKind::VarRef => {
            let (x, y) = (ast.var_ref_data(a), ast.var_ref_data(b));
            if x.var_scopep.is_some() {
                x.var_scopep == y.var_scopep && x.access == y.access
            } else {
                x.class_or_packagep == y.class_or_packagep
                    && x.access == y.access
                    && match (x.varp, y.varp) {
                        (Some(p), Some(q)) => var_same_node(ast, p, q),
                        _ => false,
                    }
            }
        }
        NodeKind::VarXRef => {
            let (x, y) = (ast.var_x_ref_data(a), ast.var_x_ref_data(b));
            x.varp == y.varp && x.name == y.name && x.dotted == y.dotted
        }
        NodeKind::Sel => ast.sel_data(a).width_const == ast.sel_data(b).width_const,
        NodeKind::StructSel => ast.struct_sel_data(a).name == ast.struct_sel_data(b).name,
        NodeKind::EnumItemRef => {
            let (x, y) = (ast.enum_item_ref_data(a), ast.enum_item_ref_data(b));
            x.itemp == y.itemp
                && x.dotted == y.dotted
                && x.contains_gen_block == y.contains_gen_block
        }
        NodeKind::CCast => ast.c_cast_data(a).size == ast.c_cast_data(b).size,
        NodeKind::FuncRef | NodeKind::TaskRef | NodeKind::MethodCall => {
            let f = |n: NodeId| match ast.kind(n) {
                NodeKind::FuncRef => ast.func_ref_data(n).taskp,
                NodeKind::TaskRef => ast.task_ref_data(n).taskp,
                _ => ast.method_call_data(n).taskp,
            };
            f(a) == f(b)
        }
        // Never combinable.
        NodeKind::ExprStmt => true,
        _ => true,
    }
}

/// `AstVar::sameNode`.
fn var_same_node(ast: &Ast, p: NodeId, q: NodeId) -> bool {
    p == q || ast.var_data(p).name == ast.var_data(q).name
}

/// `AstNode::sameTreeIter` (V3Ast.cpp:1260).
pub fn same_tree_iter(
    ast: &Ast,
    node1p: Option<NodeId>,
    node2p: Option<NodeId>,
    ign_next: bool,
    gate_only: bool,
) -> bool {
    let (mut n1, mut n2) = (node1p, node2p);
    loop {
        let (a, b) = match (n1, n2) {
            (None, None) => return true,
            (Some(a), Some(b)) => (a, b),
            _ => return false,
        };
        if ast.kind(a) != ast.kind(b) {
            return false;
        }
        match (ast.dtype(a), ast.dtype(b)) {
            (Some(da), Some(db)) => {
                if !similar_dtype(ast, da, db) {
                    return false;
                }
            }
            (None, None) => {}
            _ => return false,
        }
        if !same_node(ast, a, b) || (gate_only && !is_gate_optimizable(ast, a)) {
            return false;
        }
        for n in 1..=4 {
            if !same_tree_iter(ast, ast.op(a, n), ast.op(b, n), false, gate_only) {
                return false;
            }
        }
        if ign_next {
            return true;
        }
        n1 = ast.next(a);
        n2 = ast.next(b);
    }
}

/// `AstNode::sameTree`.
pub fn same_tree(ast: &Ast, a: NodeId, b: NodeId) -> bool {
    same_tree_iter(ast, Some(a), Some(b), true, false)
}

/// `AstNode::sameGateTree`.
pub fn same_gate_tree(ast: &Ast, a: NodeId, b: NodeId) -> bool {
    same_tree_iter(ast, Some(a), Some(b), true, true)
}

/// `AstNode::gateTree()`: is the whole tree `isGateOptimizable`?
pub fn gate_tree(ast: &Ast, id: NodeId) -> bool {
    if !is_gate_optimizable(ast, id) {
        return false;
    }
    for n in 1..=4 {
        let mut cur = ast.op(id, n);
        while let Some(c) = cur {
            if !gate_tree(ast, c) {
                return false;
            }
            cur = ast.next(c);
        }
    }
    true
}

/// `AstNodeDType::similarDType`: two dtypes that are interchangeable for assignment.
pub fn similar_dtype(ast: &Ast, a: NodeId, b: NodeId) -> bool {
    if a == b {
        return true;
    }
    let (sa, sb) = (skip_refp(ast, a), skip_refp(ast, b));
    if sa == sb {
        return true;
    }
    if ast.kind(sa) != ast.kind(sb) {
        return false;
    }
    if ast.kind(sa) == NodeKind::BasicDType {
        let (x, y) = (ast.basic_d_type_data(sa), ast.basic_d_type_data(sb));
        // AstBasicDType::similarDTypeNode: same keyword, same width and sign.
        return x.keyword == y.keyword && x.width == y.width && x.numeric == y.numeric;
    }
    let (ca, cb) = (sub_d_typep(ast, sa), sub_d_typep(ast, sb));
    match (ca, cb) {
        (Some(p), Some(q)) => {
            dtype_width(ast, sa) == dtype_width(ast, sb) && similar_dtype(ast, p, q)
        }
        _ => false,
    }
}

/// `AstNode::isGateOptimizable` (default `!isTimingControl()`).
pub fn is_gate_optimizable(ast: &Ast, id: NodeId) -> bool {
    let k = ast.kind(id);
    if k.is_node_f_task_ref() {
        let taskp = match k {
            NodeKind::FuncRef => ast.func_ref_data(id).taskp,
            NodeKind::TaskRef => ast.task_ref_data(id).taskp,
            NodeKind::MethodCall => ast.method_call_data(id).taskp,
            _ => None,
        };
        return taskp.is_some_and(|t| !is_timing_control(ast, t));
    }
    if matches!(
        k,
        NodeKind::Display
            | NodeKind::Finish
            | NodeKind::Stop
            | NodeKind::Assert
            | NodeKind::Cover
            | NodeKind::CoverInc
            | NodeKind::TraceInc
            | NodeKind::CStmt
            | NodeKind::CStmtUser
            | NodeKind::SysIgnore
            | NodeKind::JumpGo
            | NodeKind::JumpBlock
            | NodeKind::Fork
    ) {
        return false;
    }
    !is_timing_control(ast, id)
}

/// `AstNode::isTimingControl`.
pub fn is_timing_control(ast: &Ast, id: NodeId) -> bool {
    match ast.kind(id) {
        NodeKind::Delay
        | NodeKind::EventControl
        | NodeKind::Wait
        | NodeKind::WaitFork
        | NodeKind::CAwait => true,
        NodeKind::Fork => !(ast.fork_data(id).join_type.0 == 2),
        k if k.is_node_assign() => {
            // AstNodeAssign: timingControlp(); AstAssignW also looks at lhs writes.
            opt(ast, id, "timingControlp").is_some()
                || (k == NodeKind::AssignW
                    && exists(ast, lhsp(ast, id), &mut |a, n| {
                        matches!(a.kind(n), NodeKind::VarRef | NodeKind::VarXRef)
                            && access_is_write_or_rw(varref_access(a, n))
                            && varref_varp(a, n).is_some_and(|v| var_is_timing_sensitive(a, v))
                    }))
        }
        _ => false,
    }
}

fn var_is_timing_sensitive(_ast: &Ast, _var: NodeId) -> bool {
    // AssignW::isTimingControl asks `refp->varp()->delayp()`-style continuous-assign
    // delays; those are gone by the time V3Const runs on a width-resolved tree.
    false
}

/// `VDirection` is stored as an opaque ordinal; helper for var data.
pub fn var_is_func_local(ast: &Ast, var: NodeId) -> bool {
    ast.var_data(var).func_local
}

/// Name of the node kind for messages (`prettyTypeName`-like: the C++ class name).
pub fn pretty_type_name(ast: &Ast, id: NodeId) -> String {
    NODE_INFO[ast.kind(id) as usize].name.to_string()
}
