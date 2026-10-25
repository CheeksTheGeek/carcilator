// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! AST construction and traversal helpers the scheduler needs.
//!
//! These mirror C++ constructors and `AstNode` methods that `carc-ast` does not (yet)
//! provide (`AstCFunc::AstCFunc`, `AstVar::AstVar`, `AstNode::foreach`, `nodeCount`,
//! `dtypeSetVoid`, ...). They are kept private to this crate so that the parallel lanes
//! editing `carc-ast` do not conflict; each cites the C++ it follows.

use carc_ast::{
    Ast, DTypeTable, V3Number, VCMethod, NodeId, NodeKind, VAccess, VBasicDTypeKwd, VBoolOrUnknown, VDirection,
    VSigning, VVarType,
};
use carc_options::options::Options;
use carc_util::FileLineId;

/// `VCMethod` ordinals (V3Ast `FOR_EACH_CMETHOD` order) that the scheduler uses.
pub mod cmethod {
    use carc_ast::VCMethod;
    pub const ARRAY_AT: VCMethod = VCMethod(1);
    pub const ARRAY_AT_BACK: VCMethod = VCMethod(2);
    pub const ARRAY_AT_WRITE: VCMethod = VCMethod(3);
    pub const DYN_AT_WRITE_APPEND: VCMethod = VCMethod(101);
    pub const DYN_AT_WRITE_APPEND_BACK: VCMethod = VCMethod(102);
    pub const EVENT_CLEAR_FIRED: VCMethod = VCMethod(120);
    pub const EVENT_IS_FIRED: VCMethod = VCMethod(123);
    pub const SCHED_TRIGGER: VCMethod = VCMethod(168);
    pub const UNPACKED_ASSIGN: VCMethod = VCMethod(170);
    pub const UNPACKED_NEQ: VCMethod = VCMethod(172);
}

/// `v3Global.rootp()->typeTablep()` handle.
pub fn type_table(ast: &Ast, netlist: NodeId) -> DTypeTable {
    DTypeTable::new(ast.netlist_data(netlist).type_tablep.expect("typeTablep"))
}

/// `dtypeSetVoid()` (V3Ast.h:862) via `AstTypeTable::findVoidDType` (V3AstNodes.cpp:4200).
pub fn dtype_set_void(ast: &mut Ast, netlist: NodeId, id: NodeId) {
    let tt = ast.netlist_data(netlist).type_tablep.expect("typeTablep");
    let voidp = match ast.type_table_data(tt).voidp {
        Some(v) => v,
        None => {
            let fl = ast.fileline(tt);
            let newp = ast.new_node(NodeKind::VoidDType, fl);
            ast.set_dtype(newp, Some(newp));
            ast.add_op(tt, 1, newp);
            ast.type_table_data_mut(tt).voidp = Some(newp);
            newp
        }
    };
    ast.set_dtype(id, Some(voidp));
}

/// `dtypeSetBit()` / `dtypeSetLogic()` (V3Ast.h:848-849).
pub fn dtype_set_basic(ast: &mut Ast, netlist: NodeId, id: NodeId, kwd: VBasicDTypeKwd) {
    let fl = ast.fileline(id);
    let mut tt = type_table(ast, netlist);
    let d = tt.find_basic(ast, fl, kwd);
    ast.set_dtype(id, Some(d));
}

/// `dtypeSetBitOrLogic(isFourstate)` (V3Ast.h:863).
pub fn dtype_set_bit_or_logic(ast: &mut Ast, netlist: NodeId, id: NodeId, four: bool) {
    dtype_set_basic(
        ast,
        netlist,
        id,
        if four {
            VBasicDTypeKwd::LOGIC
        } else {
            VBasicDTypeKwd::BIT
        },
    );
}

/// `dtypeSetBitOrLogicUnsized(width, widthMin, numeric, isFourstate)` (V3Ast.h:841).
pub fn dtype_set_bit_or_logic_unsized(
    ast: &mut Ast,
    netlist: NodeId,
    id: NodeId,
    width: i32,
    width_min: i32,
    numeric: VSigning,
    four: bool,
) {
    let fl = ast.fileline(id);
    let mut tt = type_table(ast, netlist);
    let kwd = if four {
        VBasicDTypeKwd::LOGIC
    } else {
        VBasicDTypeKwd::BIT
    };
    let d = tt.find_logic_bit(ast, fl, kwd, width, width_min, numeric);
    ast.set_dtype(id, Some(d));
}

/// `AstNode::isFourstate()` for a dtype-bearing node: basic dtype keyword is 4-state
/// (`AstNodeDType::isFourstate` -> `AstBasicDType::isFourstate`).
pub fn is_fourstate(ast: &Ast, id: NodeId) -> bool {
    match ast.dtype(id) {
        None => false,
        Some(d) => dtype_is_fourstate(ast, d),
    }
}

/// `AstNodeDType::isFourstate()` after `skipRefp()`.
pub fn dtype_is_fourstate(ast: &Ast, d: NodeId) -> bool {
    let d = skip_refp(ast, d);
    match ast.kind(d) {
        NodeKind::BasicDType => ast.basic_d_type_data(d).keyword.is_fourstate(),
        NodeKind::UnpackArrayDType | NodeKind::PackArrayDType | NodeKind::DynArrayDType
        | NodeKind::QueueDType | NodeKind::AssocArrayDType => ast
            .op(d, 1)
            .and_then(|c| ast.dtype(c))
            .or(ast.op(d, 1))
            .is_some_and(|c| dtype_is_fourstate(ast, c)),
        _ => false,
    }
}

/// `AstNodeDType::skipRefp()`: follow `RefDType`/`TypedefDType` links.
pub fn skip_refp(ast: &Ast, mut d: NodeId) -> NodeId {
    loop {
        match ast.kind(d) {
            NodeKind::RefDType => match ast.ref_d_type_data(d).ref_d_typep {
                Some(n) => d = n,
                None => return d,
            },
            _ => return d,
        }
    }
}

/// `AstNodeDType::width()` for the dtypes used by scheduler temporaries.
pub fn dtype_width(ast: &Ast, d: NodeId) -> i32 {
    let d = skip_refp(ast, d);
    match ast.kind(d) {
        NodeKind::BasicDType => ast.basic_d_type_data(d).width,
        k => panic!("dtype_width: unsupported dtype kind {k:?}"),
    }
}

/// `new AstCFunc{fl, name, scopep, rtnType}` (V3AstNodeOther.h `AstCFunc::AstCFunc`).
pub fn new_cfunc(
    ast: &mut Ast,
    opts: &Options,
    fl: FileLineId,
    name: &str,
    scopep: NodeId,
    rtn_type: &str,
) -> NodeId {
    let id = ast.new_node(NodeKind::CFunc, fl);
    let d = ast.c_func_data_mut(id);
    d.scopep = Some(scopep);
    d.name = name.to_string();
    d.rtn_type = rtn_type.to_string();
    d.is_const = VBoolOrUnknown::UNKNOWN;
    d.is_method = true;
    d.cost = opts.int("instr-count-dpi") as i32;
    id
}

/// `new AstVar{fl, type, name, dtp}`: `combineType` + dtype.
pub fn new_var(ast: &mut Ast, fl: FileLineId, ty: VVarType, name: &str, dtp: NodeId) -> NodeId {
    let id = ast.new_node(NodeKind::Var, fl);
    let d = ast.var_data_mut(id);
    d.name = name.to_string();
    d.orig_name = name.to_string();
    d.var_type = ty;
    ast.set_dtype(id, Some(dtp));
    id
}

/// `new AstVarScope{fl, scopep, varp}`: `trace = true`, dtype from `varp`.
pub fn new_var_scope(ast: &mut Ast, fl: FileLineId, scopep: NodeId, varp: NodeId) -> NodeId {
    let id = ast.new_node(NodeKind::VarScope, fl);
    let d = ast.var_scope_data_mut(id);
    d.scopep = Some(scopep);
    d.varp = Some(varp);
    d.trace = true;
    ast.dtype_from(id, varp);
    id
}

/// `new AstVarRef{fl, vscp, access}` (V3AstInlines.h:192).
pub fn new_var_ref(ast: &mut Ast, fl: FileLineId, vscp: NodeId, access: VAccess) -> NodeId {
    let varp = ast.var_scope_data(vscp).varp;
    let id = ast.new_node(NodeKind::VarRef, fl);
    let d = ast.var_ref_data_mut(id);
    d.varp = varp;
    d.var_scopep = Some(vscp);
    d.access = access;
    ast.dtype_from(id, varp.expect("varp"));
    id
}

/// `new AstConst{fl, AstConst::DTyped{}, dtypep}` followed by `num().setLong(val)`.
pub fn new_const_dtyped(ast: &mut Ast, netlist: NodeId, fl: FileLineId, dtypep: NodeId, val: u32) -> NodeId {
    let id = ast.new_node(NodeKind::Const, fl);
    let width = dtype_width(ast, dtypep);
    let mut num = V3Number::new(width);
    num.set_long(val);
    let sized = num.sized();
    let four = num.is_any_xz();
    ast.const_data_mut(id).num = num;
    dtype_set_bit_or_logic_unsized(
        ast,
        netlist,
        id,
        width,
        if sized { 0 } else { width },
        VSigning::UNSIGNED,
        four,
    );
    id
}

/// `new AstAssign{fl, lhsp, rhsp}`: op1 rhsp, op2 lhsp, dtype from lhsp.
pub fn new_assign(ast: &mut Ast, fl: FileLineId, lhsp: NodeId, rhsp: NodeId) -> NodeId {
    let id = ast.new_node(NodeKind::Assign, fl);
    ast.set_op(id, 1, rhsp);
    ast.set_op(id, 2, lhsp);
    ast.dtype_from(id, lhsp);
    id
}

/// `new AstAdd{fl, lhsp, rhsp}`: dtype from lhsp.
pub fn new_add(ast: &mut Ast, fl: FileLineId, lhsp: NodeId, rhsp: NodeId) -> NodeId {
    let id = ast.new_node(NodeKind::Add, fl);
    ast.set_op(id, 1, lhsp);
    ast.set_op(id, 2, rhsp);
    ast.dtype_from(id, lhsp);
    id
}

/// `new AstCCall{fl, funcp}` (args appended with [`add_arg`]).
pub fn new_ccall(ast: &mut Ast, fl: FileLineId, funcp: NodeId) -> NodeId {
    let id = ast.new_node(NodeKind::CCall, fl);
    ast.c_call_data_mut(id).funcp = Some(funcp);
    id
}

/// `AstNodeCCall::addArgsp` (op2 list).
pub fn add_arg(ast: &mut Ast, callp: NodeId, argp: NodeId) {
    ast.add_op(callp, 2, argp);
}

/// `AstNodeExpr::makeStmt()` (V3AstInlines.h:220).
pub fn make_stmt(ast: &mut Ast, exprp: NodeId) -> NodeId {
    let fl = ast.fileline(exprp);
    let id = ast.new_node(NodeKind::StmtExpr, fl);
    ast.set_op(id, 1, exprp);
    id
}

/// `AstCFunc::addStmtsp` (op3 list).
pub fn cfunc_add_stmtsp(ast: &mut Ast, funcp: NodeId, stmtp: NodeId) {
    ast.add_op(funcp, 3, stmtp);
}

/// `AstCFunc::addArgsp` (op1 list).
pub fn cfunc_add_argsp(ast: &mut Ast, funcp: NodeId, argp: NodeId) {
    ast.add_op(funcp, 1, argp);
}

/// `AstScope::addBlocksp` (op2 list).
pub fn scope_add_blocksp(ast: &mut Ast, scopep: NodeId, nodep: NodeId) {
    ast.add_op(scopep, 2, nodep);
}

/// `AstScope::addVarsp` (op1 list).
pub fn scope_add_varsp(ast: &mut Ast, scopep: NodeId, vscp: NodeId) {
    ast.add_op(scopep, 1, vscp);
}

/// Direction setter shorthand.
pub fn set_direction(ast: &mut Ast, varp: NodeId, dir: VDirection) {
    ast.var_data_mut(varp).direction = dir;
}

/// Children in operand order: ops 1..4, each followed along its `next` list.
pub fn children(ast: &Ast, id: NodeId) -> Vec<NodeId> {
    let mut v = Vec::new();
    for n in 1..=4 {
        let mut cur = ast.op(id, n);
        while let Some(c) = cur {
            v.push(c);
            cur = ast.next(c);
        }
    }
    v
}

/// `AstNode::foreach` (V3Ast.h `foreachImpl`): pre-order over `id` and its operands
/// (not `id`'s own `next` list).
pub fn foreach(ast: &Ast, id: NodeId, f: &mut dyn FnMut(NodeId)) {
    f(id);
    for c in children(ast, id) {
        foreach(ast, c, f);
    }
}

/// `AstNode::nodeCount()` (V3Ast.cpp): `id`, its operands and the nodes after them in
/// their lists, but not `id`'s own `next`.
pub fn node_count(ast: &Ast, id: NodeId) -> usize {
    let mut n = 0;
    foreach(ast, id, &mut |_| n += 1);
    n
}

/// `AstNodeVarRef::varp()` (VarRef or VarXRef).
pub fn node_var_ref_varp(ast: &Ast, id: NodeId) -> Option<NodeId> {
    match ast.kind(id) {
        NodeKind::VarRef => ast.var_ref_data(id).varp,
        NodeKind::VarXRef => ast.var_x_ref_data(id).varp,
        _ => None,
    }
}

/// `AstNodeDType::similarDType` for the dtype kinds the scheduler compares: identical
/// nodes, or basic dtypes with the same type key.
pub fn similar_dtype(ast: &Ast, a: NodeId, b: NodeId) -> bool {
    if a == b {
        return true;
    }
    if ast.kind(a) != ast.kind(b) {
        return false;
    }
    match ast.kind(a) {
        NodeKind::BasicDType => ast.basic_type_key(a) == ast.basic_type_key(b),
        _ => false,
    }
}

/// `AstNode::sameNode` for the node kinds that can occur in sensitivity expressions
/// (V3AstInlines.h:199 `AstVarRef::sameNode`, `AstConst::sameNode`, `AstSel::sameNode`,
/// `AstCMethodHard::sameNode`); every other kind compares equal like the C++ default.
fn same_node(ast: &Ast, a: NodeId, b: NodeId) -> bool {
    match ast.kind(a) {
        NodeKind::VarRef => {
            let (x, y) = (ast.var_ref_data(a), ast.var_ref_data(b));
            if x.var_scopep.is_some() {
                x.var_scopep == y.var_scopep && x.access == y.access
            } else {
                x.class_or_packagep == y.class_or_packagep && x.access == y.access && x.varp == y.varp
            }
        }
        NodeKind::Const => ast.const_data(a).num == ast.const_data(b).num,
        NodeKind::Sel => ast.sel_data(a).width_const == ast.sel_data(b).width_const,
        NodeKind::CMethodHard => ast.c_method_hard_data(a).method == ast.c_method_hard_data(b).method,
        NodeKind::MemberSel => ast.member_sel_data(a).name == ast.member_sel_data(b).name,
        _ => true,
    }
}

/// `AstNode::sameTree` / `sameTreeIter` (V3Ast.cpp:1260) with `ignNext == false`.
pub fn same_tree(ast: &Ast, n1: Option<NodeId>, n2: Option<NodeId>) -> bool {
    same_tree_iter(ast, n1, n2, false)
}

/// `AstNode::sameTreeIter` (V3Ast.cpp:1260).
pub fn same_tree_iter(ast: &Ast, mut n1: Option<NodeId>, mut n2: Option<NodeId>, ign_next: bool) -> bool {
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
            (Some(x), Some(y)) => {
                if !similar_dtype(ast, x, y) {
                    return false;
                }
            }
            (None, None) => {}
            _ => panic!("Comparison of a node with dtypep() with a node without dtypep()"),
        }
        if !same_node(ast, a, b) {
            return false;
        }
        for n in 1..=4 {
            if !same_tree_iter(ast, ast.op(a, n), ast.op(b, n), false) {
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

/// Stand-in for `V3Hasher::uncachedHash(nodep).toString()` (V3Hasher is not ported): a
/// structural string hash. Equal trees (per [`same_tree`]) give equal strings; the digits
/// differ from Verilator's, which only shows in `--strict` name comparisons (temporaries
/// named `__V*` are collapsed by the tree comparator anyway).
pub fn uncached_hash(ast: &Ast, id: NodeId) -> String {
    fn mix(h: &mut u64, v: u64) {
        *h = (*h ^ v).wrapping_mul(0x0000_0100_0000_01b3);
    }
    fn walk(ast: &Ast, id: NodeId, h: &mut u64) {
        mix(h, ast.kind(id) as u64 + 1);
        match ast.kind(id) {
            NodeKind::VarRef => {
                let d = ast.var_ref_data(id);
                if let Some(v) = d.var_scopep.or(d.varp) {
                    mix(h, u64::from(v.index() as u32));
                }
            }
            NodeKind::Const => {
                for b in format!("{:?}", ast.const_data(id).num).bytes() {
                    mix(h, u64::from(b));
                }
            }
            NodeKind::Sel => mix(h, ast.sel_data(id).width_const as u64),
            _ => {}
        }
        for n in 1..=4 {
            let mut cur = ast.op(id, n);
            mix(h, 0x100 + n as u64);
            while let Some(c) = cur {
                walk(ast, c, h);
                cur = ast.next(c);
            }
        }
    }
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    walk(ast, id, &mut h);
    format!("h{:08x}", (h ^ (h >> 32)) as u32)
}

/// `V3UniqueNames` (V3UniqueNames.h), normal (suffix-adding) mode.
#[derive(Debug, Default)]
pub struct UniqueNames {
    prefix: String,
    multiplicity: std::collections::BTreeMap<String, u32>,
}

impl UniqueNames {
    pub fn new(prefix: &str) -> UniqueNames {
        assert!(prefix.is_empty() || prefix.starts_with("__V"), "Prefix must start with '__V'");
        assert!(!prefix.ends_with('_'), "Prefix must not end with '_'");
        UniqueNames { prefix: prefix.to_string(), multiplicity: Default::default() }
    }

    /// `get(const std::string&)`.
    pub fn get(&mut self, name: &str) -> String {
        let num = {
            let e = self.multiplicity.entry(name.to_string()).or_insert(0);
            let n = *e;
            *e += 1;
            n
        };
        let mut result = String::new();
        if !self.prefix.is_empty() {
            result += &self.prefix;
            result += "_";
        }
        result += name;
        result += "__";
        result += &num.to_string();
        result
    }

    /// `get(const AstNode*)`.
    pub fn get_node(&mut self, ast: &Ast, id: Option<NodeId>) -> String {
        match id {
            None => self.get(""),
            Some(n) => self.get(&uncached_hash(ast, n)),
        }
    }
}

/// `AstNodeExpr::isFourstateOrNoDtype()` (V3AstNodeExpr.h:89).
pub fn is_fourstate_or_no_dtype(ast: &Ast, id: NodeId) -> bool {
    match ast.dtype(id) {
        None => true,
        Some(d) => dtype_is_fourstate(ast, d),
    }
}

/// Binary-expression constructors: `new AstXxx{fl, lhsp, rhsp}`. `And`/`Or`/`Xor` take
/// the dtype of `lhsp`; `Neq`/`LogAnd` are a bit, or a logic when either side is 4-state
/// or untyped (V3AstNodeExpr.h:3490-4554).
pub fn new_binary(ast: &mut Ast, netlist: NodeId, kind: NodeKind, fl: FileLineId, lhsp: NodeId, rhsp: NodeId) -> NodeId {
    let id = ast.new_node(kind, fl);
    ast.set_op(id, 1, lhsp);
    ast.set_op(id, 2, rhsp);
    match kind {
        NodeKind::And | NodeKind::Or | NodeKind::Xor => ast.dtype_from(id, lhsp),
        NodeKind::Neq | NodeKind::LogAnd => {
            let four = is_fourstate_or_no_dtype(ast, lhsp) || is_fourstate_or_no_dtype(ast, rhsp);
            dtype_set_bit_or_logic(ast, netlist, id, four);
        }
        _ => panic!("new_binary: unsupported kind {kind:?}"),
    }
    id
}

/// `new AstNot{fl, lhsp}`: dtype from `lhsp`.
pub fn new_not(ast: &mut Ast, fl: FileLineId, lhsp: NodeId) -> NodeId {
    let id = ast.new_node(NodeKind::Not, fl);
    ast.set_op(id, 1, lhsp);
    ast.dtype_from(id, lhsp);
    id
}

/// `new AstConst{fl, uint32_t}` (V3AstNodeExpr.h:1064): 32-bit sized, `dtypeSetBitUnsized(w, 0, UNSIGNED)`.
pub fn new_const_u32(ast: &mut Ast, netlist: NodeId, fl: FileLineId, val: u32) -> NodeId {
    let id = ast.new_node(NodeKind::Const, fl);
    let num = V3Number::with_value(32, val, true);
    ast.const_data_mut(id).num = num;
    dtype_set_bit_or_logic_unsized(ast, netlist, id, 32, 0, VSigning::UNSIGNED, false);
    id
}

/// `new AstConst{fl, AstConst::BitFalse{}}` (V3AstNodeExpr.h:1111).
pub fn new_const_bit_false(ast: &mut Ast, netlist: NodeId, fl: FileLineId) -> NodeId {
    let id = ast.new_node(NodeKind::Const, fl);
    ast.const_data_mut(id).num = V3Number::with_value(1, 0, true);
    dtype_set_basic(ast, netlist, id, VBasicDTypeKwd::BIT);
    id
}

/// `new AstConst{fl, AstConst::Null{}}` (V3AstNodeExpr.h:1147).
pub fn new_const_null(ast: &mut Ast, netlist: NodeId, fl: FileLineId) -> NodeId {
    let id = ast.new_node(NodeKind::Const, fl);
    ast.const_data_mut(id).num = V3Number::null();
    dtype_set_basic(ast, netlist, id, VBasicDTypeKwd::NULLTYPE);
    id
}

/// `new AstSel{fl, fromp, lsb, bitwidth}` (V3AstNodeExpr.h:4128, `bitwidthMin = 0`).
pub fn new_sel(ast: &mut Ast, netlist: NodeId, fl: FileLineId, fromp: NodeId, lsb: u32, bitwidth: i32) -> NodeId {
    let lsbp = new_const_u32(ast, netlist, fl, lsb);
    let id = ast.new_node(NodeKind::Sel, fl);
    ast.set_op(id, 1, fromp);
    ast.set_op(id, 2, lsbp);
    ast.sel_data_mut(id).decl_el_width = 1;
    ast.sel_data_mut(id).width_const = bitwidth;
    let four = is_fourstate_or_no_dtype(ast, fromp);
    dtype_set_bit_or_logic_unsized(ast, netlist, id, bitwidth, bitwidth, VSigning::UNSIGNED, four);
    id
}

/// `new AstCond{fl, condp, thenp, elsep}` (V3AstNodes.cpp:1289, non-class case).
pub fn new_cond(ast: &mut Ast, fl: FileLineId, condp: NodeId, thenp: NodeId, elsep: NodeId) -> NodeId {
    let id = ast.new_node(NodeKind::Cond, fl);
    ast.set_op(id, 1, condp);
    ast.set_op(id, 2, thenp);
    ast.set_op(id, 3, elsep);
    ast.dtype_from(id, thenp);
    id
}

/// `new AstIf{fl, condp, thensp}`.
pub fn new_if(ast: &mut Ast, fl: FileLineId, condp: NodeId, thensp: Option<NodeId>, elsesp: Option<NodeId>) -> NodeId {
    let id = ast.new_node(NodeKind::If, fl);
    ast.set_op(id, 1, condp);
    if let Some(t) = thensp {
        ast.set_op(id, 2, t);
    }
    if let Some(e) = elsesp {
        ast.set_op(id, 3, e);
    }
    id
}

/// `new AstCMethodHard{fl, fromp, method, pinsp}`.
pub fn new_cmethod_hard(ast: &mut Ast, fl: FileLineId, fromp: NodeId, method: VCMethod, pinsp: Option<NodeId>) -> NodeId {
    let id = ast.new_node(NodeKind::CMethodHard, fl);
    ast.set_op(id, 1, fromp);
    ast.c_method_hard_data_mut(id).method = method;
    if let Some(p) = pinsp {
        ast.add_op(id, 2, p);
    }
    id
}

/// `new AstCExpr{fl, text, setwidth}` (V3AstNodeExpr.h:735).
pub fn new_cexpr(ast: &mut Ast, netlist: NodeId, fl: FileLineId, text: &str, setwidth: i32) -> NodeId {
    let id = ast.new_node(NodeKind::CExpr, fl);
    if !text.is_empty() {
        let t = ast.new_node(NodeKind::Text, fl);
        ast.text_data_mut(t).text = text.to_string();
        ast.add_op(id, 1, t);
    }
    if setwidth != 0 {
        // dtypeSetBitSized(width, UNSIGNED)
        let fl2 = ast.fileline(id);
        let mut tt = type_table(ast, netlist);
        let d = tt.find_logic_bit(ast, fl2, VBasicDTypeKwd::BIT, setwidth, setwidth, VSigning::UNSIGNED);
        ast.set_dtype(id, Some(d));
    } else {
        dtype_set_void(ast, netlist, id);
    }
    id
}

/// `AstNodeExpr::getVAccessTargetRecurse()` (V3AstNodes.cpp:3063).
pub fn get_vaccess_target_recurse(ast: &Ast, id: NodeId) -> Option<NodeId> {
    let k = ast.kind(id);
    if k.is_node_var_ref() || k == NodeKind::MemberSel || k == NodeKind::SelBit {
        return Some(id);
    }
    if k.is_node_sel() || k == NodeKind::Sel || k == NodeKind::ArraySel || k == NodeKind::StructSel || k == NodeKind::Concat {
        return get_vaccess_target_recurse(ast, ast.op(id, 1)?);
    }
    if k == NodeKind::CMethodHard {
        let m = ast.c_method_hard_data(id).method;
        if [
            cmethod::ARRAY_AT,
            cmethod::ARRAY_AT_BACK,
            cmethod::ARRAY_AT_WRITE,
            cmethod::DYN_AT_WRITE_APPEND,
            cmethod::DYN_AT_WRITE_APPEND_BACK,
        ]
        .contains(&m)
        {
            return get_vaccess_target_recurse(ast, ast.op(id, 1)?);
        }
    }
    None
}

/// `AstNode::exists(pred)`: pre-order search of `id` and its operands.
pub fn exists(ast: &Ast, id: NodeId, pred: &mut dyn FnMut(NodeId) -> bool) -> bool {
    if pred(id) {
        return true;
    }
    children(ast, id).into_iter().any(|c| exists(ast, c, pred))
}

/// `AstNode::forall(pred)`: true when `pred` holds for every node of the tree.
pub fn forall(ast: &Ast, id: NodeId, pred: &mut dyn FnMut(NodeId) -> bool) -> bool {
    !exists(ast, id, &mut |n| !pred(n))
}

/// `AstNodeDType::subDTypep()` for the container dtypes used here (op1 childDTypep, else
/// the referenced dtype).
pub fn sub_dtype(ast: &Ast, d: NodeId) -> Option<NodeId> {
    match ast.kind(d) {
        NodeKind::UnpackArrayDType => ast
            .unpack_array_d_type_data(d)
            .ref_d_typep
            .or_else(|| ast.op(d, 1)),
        _ => None,
    }
}

/// `AstScope::nameDotless()` (V3AstNodes.cpp:3785): `shortName()` (`__PVT__` removed)
/// with '.' replaced by "__".
pub fn scope_name_dotless(ast: &Ast, scopep: NodeId) -> String {
    ast.scope_data(scopep).name.replace("__PVT__", "").replace('.', "__")
}

/// `prettyDTypeNameQ()` for the dtype kinds that reach the unsupported-type message.
pub fn pretty_dtype_name_q(ast: &Ast, d: NodeId) -> String {
    let name = match ast.kind(d) {
        NodeKind::BasicDType => ast.basic_d_type_data(d).keyword.ascii().to_lowercase(),
        k => format!("{k:?}"),
    };
    format!("'{name}'")
}
