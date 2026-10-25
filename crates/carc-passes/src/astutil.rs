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
