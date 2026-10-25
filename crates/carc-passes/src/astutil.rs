// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Constructors and accessors shared by the elaboration passes. They mirror the C++
//! constructors in V3AstNodes*.h (`AstCell`, `AstPin`, `AstVarRef`, `AstVar`,
//! `AstModule`) and the generated named-operand accessors (`stmtsp()`, `pinsp()`, ...).

use carc_ast::{Ast, FileLineRef, NodeId, NodeKind, VAccess, VVarType};
use carc_util::FileLineId;

/// `FileLine*` as stored in payload fields.
pub fn fl_ref(fl: FileLineId) -> FileLineRef {
    FileLineRef(fl.0)
}

/// The generated named-operand accessor `nodep->NAMEp()` (e.g. `"stmtsp"`).
pub fn child(ast: &Ast, id: NodeId, name: &str) -> Option<NodeId> {
    let n = Ast::op_index(ast.kind(id), name)
        .unwrap_or_else(|| panic!("{:?} has no operand `{name}`", ast.kind(id)));
    ast.op(id, n)
}

/// The list in the named operand, in order.
pub fn children(ast: &Ast, id: NodeId, name: &str) -> Vec<NodeId> {
    match child(ast, id, name) {
        Some(f) => ast.op_list_from(f),
        None => Vec::new(),
    }
}

/// The generated `addNAMEp(newp)` (append to the list in the named operand).
pub fn add_child(ast: &mut Ast, id: NodeId, name: &str, newp: NodeId) {
    let n = Ast::op_index(ast.kind(id), name)
        .unwrap_or_else(|| panic!("{:?} has no operand `{name}`", ast.kind(id)));
    ast.add_op(id, n, newp);
}

/// The generated `NAMEp(newp)` setter for a single-node operand.
pub fn set_child(ast: &mut Ast, id: NodeId, name: &str, newp: NodeId) {
    let n = Ast::op_index(ast.kind(id), name)
        .unwrap_or_else(|| panic!("{:?} has no operand `{name}`", ast.kind(id)));
    ast.set_op(id, n, newp);
}

/// `new AstCell{fl, mfl, instName, modName, pinsp, paramsp, rangep}`. The
/// pin/param/range lists are attached by the caller.
pub fn new_cell(
    ast: &mut Ast,
    fl: FileLineId,
    mfl: FileLineId,
    inst_name: &str,
    mod_name: &str,
) -> NodeId {
    let id = ast.new_node(NodeKind::Cell, fl);
    let d = ast.cell_data_mut(id);
    d.mod_name_fileline = fl_ref(mfl);
    d.name = inst_name.to_string();
    d.orig_name = inst_name.to_string();
    d.mod_name = mod_name.to_string();
    d.has_iface_var = false;
    d.recursive = false;
    d.trace = true;
    d.array_idx = -1; // AstCell::m_arrayIdx = -1
    id
}

/// `new AstPin{fl, pinNum, name, exprp}`.
pub fn new_pin(
    ast: &mut Ast,
    fl: FileLineId,
    pin_num: i32,
    name: &str,
    exprp: Option<NodeId>,
) -> NodeId {
    let id = ast.new_node(NodeKind::Pin, fl);
    let d = ast.pin_data_mut(id);
    d.pin_num = pin_num;
    d.name = name.to_string();
    if let Some(e) = exprp {
        ast.set_op1p(id, e);
    }
    id
}

/// `new AstVarRef{fl, varp, access}`.
pub fn new_var_ref(ast: &mut Ast, fl: FileLineId, varp: NodeId, access: VAccess) -> NodeId {
    let id = ast.new_node(NodeKind::VarRef, fl);
    let name = ast.name(varp).to_string();
    let d = ast.var_ref_data_mut(id);
    d.varp = Some(varp);
    d.name = name;
    d.access = access;
    ast.dtype_from(id, varp);
    id
}

/// `new AstVar{fl, type, name, dtp}`.
pub fn new_var(
    ast: &mut Ast,
    fl: FileLineId,
    ty: VVarType,
    name: &str,
    dtp: Option<NodeId>,
) -> NodeId {
    let id = ast.new_node(NodeKind::Var, fl);
    let d = ast.var_data_mut(id);
    d.name = name.to_string();
    d.orig_name = name.to_string();
    d.combine_type(ty);
    ast.set_dtype(id, dtp);
    id
}

/// `new AstModule{fl, name, libname}`.
pub fn new_module(ast: &mut Ast, fl: FileLineId, name: &str, libname: &str) -> NodeId {
    let id = ast.new_node(NodeKind::Module, fl);
    let d = ast.module_data_mut(id);
    d.name = name.to_string();
    d.orig_name = name.to_string();
    d.libname = libname.to_string();
    id
}

/// The `AstNodeModule` nodes of the netlist, in order (`rootp->modulesp()` list).
pub fn modules(ast: &Ast, netlist: NodeId) -> Vec<NodeId> {
    children(ast, netlist, "modulesp")
}

/// `VString::dot(a, sep, b)` (V3String.cpp:73).
pub fn vstring_dot(a: &str, sep: &str, b: &str) -> String {
    if b.is_empty() {
        return a.to_string();
    }
    if a.is_empty() {
        return b.to_string();
    }
    format!("{a}{sep}{b}")
}

/// The generated `prependNAMEp(newp)` (insert at the front of the named operand list).
pub fn prepend_child(ast: &mut Ast, id: NodeId, name: &str, newp: NodeId) {
    let n = Ast::op_index(ast.kind(id), name)
        .unwrap_or_else(|| panic!("{:?} has no operand `{name}`", ast.kind(id)));
    ast.prepend_op(id, n, newp);
}

/// `AstNodeFTaskRef::taskp()` (V3AstNodeExpr.h `AstNodeFTaskRef`).
pub fn ftask_ref_taskp(ast: &Ast, id: NodeId) -> Option<NodeId> {
    match ast.kind(id) {
        NodeKind::FuncRef => ast.func_ref_data(id).taskp,
        NodeKind::TaskRef => ast.task_ref_data(id).taskp,
        NodeKind::MethodCall => ast.method_call_data(id).taskp,
        NodeKind::New => ast.new_data(id).taskp,
        k => panic!("ftask_ref_taskp on {k:?}"),
    }
}

/// `AstNodeFTaskRef::inlinedDots()`.
pub fn ftask_ref_inlined_dots(ast: &Ast, id: NodeId) -> &str {
    match ast.kind(id) {
        NodeKind::FuncRef => &ast.func_ref_data(id).inlined_dots,
        NodeKind::TaskRef => &ast.task_ref_data(id).inlined_dots,
        NodeKind::MethodCall => &ast.method_call_data(id).inlined_dots,
        NodeKind::New => &ast.new_data(id).inlined_dots,
        k => panic!("ftask_ref_inlined_dots on {k:?}"),
    }
}

/// `AstNodeFTaskRef::inlinedDots(const string&)`.
pub fn set_ftask_ref_inlined_dots(ast: &mut Ast, id: NodeId, v: &str) {
    let v = v.to_string();
    match ast.kind(id) {
        NodeKind::FuncRef => ast.func_ref_data_mut(id).inlined_dots = v,
        NodeKind::TaskRef => ast.task_ref_data_mut(id).inlined_dots = v,
        NodeKind::MethodCall => ast.method_call_data_mut(id).inlined_dots = v,
        NodeKind::New => ast.new_data_mut(id).inlined_dots = v,
        k => panic!("set_ftask_ref_inlined_dots on {k:?}"),
    }
}

/// `new AstAssign{fl, lhsp, rhsp}` (AstNodeAssign ctor: `dtypeFrom(lhsp)`).
pub fn new_assign(ast: &mut Ast, fl: FileLineId, lhsp: NodeId, rhsp: NodeId) -> NodeId {
    let id = ast.new_node(NodeKind::Assign, fl);
    set_child(ast, id, "rhsp", rhsp);
    set_child(ast, id, "lhsp", lhsp);
    ast.dtype_from(id, lhsp);
    id
}

/// `AstNode::exists(pred)` (V3Ast.h:1297): true if `pred` holds for `id` or any node below it
/// (the `nextp()` chain of `id` itself is not visited, those of its children are).
pub fn exists(ast: &Ast, id: NodeId, pred: &mut dyn FnMut(&Ast, NodeId) -> bool) -> bool {
    if pred(ast, id) {
        return true;
    }
    for n in 1..=4 {
        if let Some(first) = ast.op(id, n) {
            for c in ast.op_list_from(first) {
                if exists(ast, c, pred) {
                    return true;
                }
            }
        }
    }
    false
}

/// `AstNodeExpr::baseFromp(overMembers)` (V3AstNodes.cpp:3015).
pub fn base_fromp(ast: &Ast, id: NodeId, over_members: bool) -> NodeId {
    let mut nodep = id;
    loop {
        let k = ast.kind(nodep);
        let from = match k {
            NodeKind::ArraySel
            | NodeKind::Sel
            | NodeKind::AssocSel
            | NodeKind::WildcardSel
            | NodeKind::CMethodHard => ast.op1p(nodep),
            NodeKind::MemberSel | NodeKind::StructSel if over_members => ast.op1p(nodep),
            _ if k.is_node_pre_sel() => ast.op1p(nodep),
            _ => None,
        };
        match from {
            Some(f) => nodep = f,
            None => return nodep,
        }
    }
}

/// `AstNode::isPure()` (V3Ast.h:1038 and the per-class overrides in V3AstNode*.h /
/// V3AstNodes.cpp). Purity caches (`VIsCached`) are not kept; the recursion guard of
/// `AstNodeFTaskRef::isPure` is a visited set.
pub fn is_pure(ast: &Ast, id: NodeId) -> bool {
    is_pure_rec(ast, id, &mut Vec::new())
}

fn is_pure_rec(ast: &Ast, id: NodeId, visiting: &mut Vec<NodeId>) -> bool {
    let k = ast.kind(id);
    let kids_pure = |ast: &Ast, visiting: &mut Vec<NodeId>, ops: &[usize]| {
        ops.iter()
            .all(|&n| ast.op(id, n).is_none_or(|c| is_pure_rec(ast, c, visiting)))
    };
    match k {
        NodeKind::ReadMem
        | NodeKind::WriteMem
        | NodeKind::AssertCtl
        | NodeKind::CStmt
        | NodeKind::CStmtUser
        | NodeKind::CoverInc
        | NodeKind::Display
        | NodeKind::DumpCtl
        | NodeKind::FClose
        | NodeKind::FFlush
        | NodeKind::Finish
        | NodeKind::FinishFork
        | NodeKind::MonitorOff
        | NodeKind::PrintTimeScale
        | NodeKind::StackTraceT
        | NodeKind::Stop
        | NodeKind::SystemT
        | NodeKind::TimeFormat
        | NodeKind::TraceInc
        | NodeKind::FError
        | NodeKind::FOpen
        | NodeKind::FOpenMcd
        | NodeKind::FRead
        | NodeKind::FRewind
        | NodeKind::FScanF
        | NodeKind::FSeek
        | NodeKind::FTell
        | NodeKind::SScanF
        | NodeKind::StackTraceF
        | NodeKind::SysIgnore
        | NodeKind::SystemF
        | NodeKind::CastDynamic
        | NodeKind::FGetS
        | NodeKind::FUngetC
        | NodeKind::URandomRange
        | NodeKind::New
        | NodeKind::FEof
        | NodeKind::FGetC
        | NodeKind::ElabDisplay
        | NodeKind::SystemCSection => false,
        NodeKind::Rand => ast.op(id, 1).is_none(),
        NodeKind::ValuePlusArgs => ast.op(id, 2).is_none(),
        _ if k.is_node_biop() => kids_pure(ast, visiting, &[1, 2]),
        _ if k.is_node_triop() => kids_pure(ast, visiting, &[1, 2, 3]),
        _ if k.is_node_quadop() => kids_pure(ast, visiting, &[1, 2, 3, 4]),
        _ if k.is_node_uniop() => kids_pure(ast, visiting, &[1]),
        _ if k.is_node_pre_sel() => kids_pure(ast, visiting, &[1, 2, 3]),
        NodeKind::StmtExpr => kids_pure(ast, visiting, &[1]),
        NodeKind::ExprStmt => {
            // V3AstNodeExpr.h:1462: any non-comment statement makes it impure
            let stmts = ast
                .op(id, 1)
                .map(|f| ast.op_list_from(f))
                .unwrap_or_default();
            if stmts.iter().any(|&s| ast.kind(s) != NodeKind::Comment) {
                return false;
            }
            ast.op(id, 2).is_none_or(|c| is_pure_rec(ast, c, visiting))
        }
        _ if k.is_node_f_task_ref() => {
            let Some(taskp) = ftask_ref_taskp(ast, id) else {
                return false; // not linked yet: assumed impure
            };
            if !kids_pure(ast, visiting, &[1, 2, 3, 4]) {
                return false;
            }
            if visiting.contains(&taskp) {
                return true;
            }
            visiting.push(taskp);
            let r = is_pure_ftask(ast, taskp, visiting);
            visiting.pop();
            r
        }
        _ if k.is_node_f_task() => is_pure_ftask(ast, id, visiting),
        NodeKind::JumpBlock => {
            let stmts = child(ast, id, "stmtsp")
                .map(|f| ast.op_list_from(f))
                .unwrap_or_default();
            stmts.iter().all(|&s| is_pure_rec(ast, s, visiting))
        }
        _ => true,
    }
}

/// `AstNodeFTask::getPurityRecurse` (V3AstNodes.cpp:3170).
fn is_pure_ftask(ast: &Ast, id: NodeId, visiting: &mut Vec<NodeId>) -> bool {
    let (dpi_import, dpi_pure) = match ast.kind(id) {
        NodeKind::Func => {
            let d = ast.func_data(id);
            (d.dpi_import, d.dpi_pure)
        }
        _ => {
            let d = ast.task_data(id);
            (d.dpi_import, d.dpi_pure)
        }
    };
    if dpi_import {
        return dpi_pure;
    }
    for stmtp in children(ast, id, "stmtsp") {
        if ast.kind(stmtp) == NodeKind::Var && ast.var_data(stmtp).direction.is_inout_or_ref() {
            return false;
        }
        if !is_pure_rec(ast, stmtp, visiting) {
            return false;
        }
        let impure = exists(ast, stmtp, &mut |a, n| {
            if a.kind(n).is_node_var_ref() {
                let varp = a.var_ref_data(n).varp.expect("unlinked VarRef");
                let vd = a.var_data(varp);
                return (!vd.func_local || vd.lifetime.is_static())
                    && a.var_ref_data(n).access.is_write_or_rw();
            }
            !is_pure_rec(a, n, &mut Vec::new())
        });
        if impure {
            return false;
        }
    }
    true
}

/// `AstNode::isTimingControl()` (V3AstNodeStmt.h:69, 305, 592, 711, 1469, 1477, 1578, 1627).
pub fn is_timing_control(ast: &Ast, id: NodeId) -> bool {
    match ast.kind(id) {
        NodeKind::CAwait | NodeKind::Delay | NodeKind::EventControl | NodeKind::Wait => true,
        NodeKind::WaitFork => true,
        NodeKind::AssignW => {
            child(ast, id, "timingControlp").is_some()
                || child(ast, id, "lhsp").is_some_and(|lhsp| {
                    exists(ast, lhsp, &mut |a, n| {
                        a.kind(n).is_node_var_ref()
                            && a.var_ref_data(n).access.is_write_or_rw()
                            && a.var_ref_data(n)
                                .varp
                                .is_some_and(|v| child(a, v, "delayp").is_some())
                    })
                })
        }
        k if k.is_node_assign() => child(ast, id, "timingControlp").is_some(),
        NodeKind::Fork => ast.fork_data(id).join_type != carc_ast::VJoinType::JOIN_NONE,
        _ => false,
    }
}

/// `V3UniqueNames` (V3UniqueNames.h).
#[derive(Debug, Clone)]
pub struct UniqueNames {
    prefix: String,
    multiplicity: std::collections::BTreeMap<String, u32>,
    /// `m_addSuffix`: false = names are unique, only a clash gets a suffix
    add_suffix: bool,
}

impl UniqueNames {
    pub fn new(prefix: &str) -> UniqueNames {
        assert!(
            prefix.is_empty() || prefix.starts_with("__V"),
            "Prefix must start with '__V'"
        );
        assert!(!prefix.ends_with('_'), "Prefix must not end with '_'");
        UniqueNames {
            prefix: prefix.to_string(),
            multiplicity: Default::default(),
            add_suffix: true,
        }
    }

    /// `V3UniqueNames{prefix, addSuffix}`.
    pub fn with_add_suffix(prefix: &str, add_suffix: bool) -> UniqueNames {
        UniqueNames {
            add_suffix,
            ..UniqueNames::new(prefix)
        }
    }

    /// `get(const string&)`.
    pub fn get(&mut self, name: &str) -> String {
        if !self.add_suffix {
            if !self.multiplicity.contains_key(name) {
                self.multiplicity.insert(name.to_string(), 0);
                return name.to_string();
            }
            let m = self.multiplicity.get_mut(name).unwrap();
            let num = *m;
            *m += 1;
            return self.get(&format!("{name}__{num}"));
        }
        let m = self.multiplicity.entry(name.to_string()).or_insert(0);
        let num = *m;
        *m += 1;
        let mut r = String::new();
        if !self.prefix.is_empty() {
            r.push_str(&self.prefix);
            r.push('_');
        }
        format!("{r}{name}__{num}")
    }

    /// `get(const AstNode*)`. `V3Hasher::uncachedHash` is not ported; the stand-in key is the
    /// node kind and width. Callers only produce `__V*` names, which the dump comparator
    /// collapses, and the per-key counter keeps the names unique.
    pub fn get_node(&mut self, ast: &Ast, nodep: Option<NodeId>) -> String {
        match nodep {
            None => self.get(""),
            Some(n) => {
                let key = format!(
                    "{:?}{}",
                    ast.kind(n),
                    ast.dtype(n).map_or(0, |_| ast.width(n))
                );
                self.get(&key)
            }
        }
    }

    /// `reset()`.
    pub fn reset(&mut self) {
        self.multiplicity.clear();
    }
}
