// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Port of V3Descope.cpp (Verilator 5.053 rev 1838b6ed0)
//!
//! Removes the scope hierarchy: variable-scope references become variable references carrying
//! a "self pointer" (`this`, `this->cell`, or `vlSymsp->vlInst.<scope>`), calls get self
//! pointers, VarScopes are deleted, and scope-resident functions are moved up into their module
//! (public ones get the scope name prefixed, with a dispatching wrapper when one module has
//! several scopes).
//!
//! C++-emission-motivated: the `VSelfPointerText` strings are fragments of C++ expressions
//! (`this->cell`, `(&vlSymsp->vlInst.x)`), the choice between relative and absolute
//! references exists so V3Combine can merge code across instances of one C++ class, and the
//! public-function wrapper (`this == &vlSymsp->vlInst...` dispatch) is the C++ DPI-scope
//! mechanism. The hierarchy removal itself (VarScope -> Var, CFunc hoisting) is semantic.
//!
//! Not ported: `V3ConstPool::setDescoped()` (V3Descope.cpp:316): carc-passes has no constant
//! pool object yet, so the SCOPED -> DESCOPED stage change is not recorded here. `VarXRef`
//! nodes are not given self pointers (they are gone by this stage).

use std::collections::{BTreeMap, HashMap};

use carc_ast::{Ast, NodeId, NodeKind, VSelfPointerText, VSigning, Visitor};

use crate::Ctx;
use crate::late_util::{
    dtype_set_void, dtype_table, new_ccall, new_text, new_var_ref, op_named, pretty_name,
};

/// V3Descope.cpp:35 `ScopeSelfPtr`.
#[derive(Default, Clone)]
struct ScopeSelfPtr {
    this_ptr: VSelfPointerText,
    vl_syms_ptr: VSelfPointerText,
}

/// `AstNode::shortName()` (V3Ast.cpp:196): name with `__PVT__` removed.
fn short_name(name: &str) -> String {
    name.replace("__PVT__", "")
}

/// `AstScope::nameDotless()` (V3AstNodes.cpp:3785).
fn name_dotless(ast: &Ast, scopep: NodeId) -> String {
    short_name(&ast.scope_data(scopep).name).replace('.', "__")
}

/// V3Descope.cpp:23 `DescopeVisitor`.
struct DescopeVisitor {
    netlist: NodeId,
    // NODE STATE
    //  Cleared entire netlist
    //   AstCFunc::user()               // bool.  Indicates processing completed
    user1: carc_ast::UserGuard<1, bool>,
    // STATE
    modp: Option<NodeId>,
    scopep: Option<NodeId>,
    funcp: Option<NodeId>,
    mod_singleton: bool,
    /// Name of public functions added (a `std::multimap`: ordered by name, insertion order
    /// within a name).
    mod_funcs: BTreeMap<String, Vec<NodeId>>,
    scope_to_self: HashMap<NodeId, ScopeSelfPtr>,
    protect_ids: bool,
    dtt: carc_ast::DTypeTable,
}

impl DescopeVisitor {
    /// V3Descope.cpp:56 `modIsSingleton`.
    fn mod_is_singleton(ast: &Ast, modp: NodeId) -> bool {
        // True iff there's exactly one instance of this module in the design (including top).
        if module_level(ast, modp) == 1 {
            return true; // isTop()
        }
        let mut instances = 0;
        let mut stmtp = op_named(ast, modp, "stmtsp");
        while let Some(s) = stmtp {
            if ast.kind(s) == NodeKind::Scope {
                instances += 1;
                if instances > 1 {
                    return false;
                }
            }
            stmtp = ast.next(s);
        }
        instances == 1
    }

    /// V3Descope.cpp:70 `scopeThis`: a 'this' self pointer for the given scope.
    fn scope_this(&mut self, ast: &Ast, scopep: NodeId) -> VSelfPointerText {
        let ret = self.scope_to_self.entry(scopep).or_default();
        if ret.this_ptr.0.is_empty() {
            let mut name = ast.scope_data(scopep).name.clone();
            if let Some(pos) = name.rfind('.') {
                name.drain(..=pos);
            }
            ret.this_ptr = VSelfPointerText::this_field(&name);
        }
        ret.this_ptr.clone()
    }

    /// V3Descope.cpp:82 `scopeVlSyms`: a 'vlSyms' self pointer for the given scope.
    fn scope_vl_syms(&mut self, ast: &Ast, scopep: NodeId) -> VSelfPointerText {
        let ret = self.scope_to_self.entry(scopep).or_default();
        if ret.vl_syms_ptr.0.is_empty() {
            ret.vl_syms_ptr = VSelfPointerText::vl_syms(&name_dotless(ast, scopep));
        }
        ret.vl_syms_ptr.clone()
    }

    /// V3Descope.cpp:94 `descopedSelfPointer`: the best self pointer to reference an object in
    /// `scopep` from a CFunc in `m_scopep`. Relative ("this->[...]") or absolute
    /// ("vlSyms->[...]"). Relative references allow V3Combine'ing code across multiple
    /// instances of the same module.
    fn descoped_self_pointer(&mut self, ast: &Ast, scopep: Option<NodeId>) -> VSelfPointerText {
        let scopep = scopep.expect("Var/Func not scoped");
        let funcp = self.funcp.expect("not under a function");
        // Static functions can't use relative references via 'this->'
        let relative_ref_ok = !ast.c_func_data(funcp).is_static;
        let sc_modp = ast.scope_data(scopep).modp.expect("scope without module");

        if ast.kind(sc_modp) == NodeKind::Class {
            // Direct reference to class members are from within the class itself, references
            // from outside the class must go via AstMemberSel
            VSelfPointerText::this()
        } else if relative_ref_ok && Some(scopep) == self.scopep {
            VSelfPointerText::this()
        } else if relative_ref_ok
            && !self.mod_singleton
            && ast.scope_data(scopep).above_scopep == self.scopep
            && ast.kind(sc_modp) == NodeKind::Module
        {
            // Reference to scope of instance directly under this module, can just "this->cell",
            // which can potentially be V3Combined, but note this requires one extra pointer
            // dereference which is slower, so we only use it if the source scope is not a
            // singleton.
            self.scope_this(ast, scopep)
        } else {
            // Reference to something elsewhere, or relative references are disabled. Use global
            // variable
            self.scope_vl_syms(ast, scopep)
        }
    }

    /// V3Descope.cpp:122 `makePublicFuncWrappers`.
    fn make_public_func_wrappers(&mut self, ast: &mut Ast) {
        // We recorded all public functions in m_modFuncs.
        // If for any given name only one function exists, we can use that function directly.
        // If multiple functions exist, we need to select the appropriate scope.
        let mod_funcs = std::mem::take(&mut self.mod_funcs);
        for (name, funcs) in &mod_funcs {
            let top_funcp = funcs[0];
            if funcs.len() > 1 {
                // Multiple functions under this name, need a wrapper function
                let newfuncp = ast.clone_tree(top_funcp, false);
                if let Some(v) = op_named(ast, newfuncp, "varsp") {
                    let n = ast.unlink_fr_back_with_next(v);
                    ast.delete_tree(n);
                }
                if let Some(s) = op_named(ast, newfuncp, "stmtsp") {
                    let n = ast.unlink_fr_back_with_next(s);
                    ast.delete_tree(n);
                }
                ast.c_func_data_mut(newfuncp).name = name.clone();
                ast.c_func_data_mut(newfuncp).is_static = false;
                ast.add_next_here(top_funcp, newfuncp);
                // In the body, call each function if it matches the given scope
                for (idx, &funcp) in funcs.iter().enumerate() {
                    let more_of_same = idx + 1 < funcs.len();
                    let fl = ast.fileline(funcp);
                    let fscope = ast.c_func_data(funcp).scopep.expect("Not scoped");

                    ast.c_func_data_mut(funcp).decl_private = true;
                    let mut argsp: Option<NodeId> = None;
                    let mut stmtp = op_named(ast, newfuncp, "argsp");
                    while let Some(s) = stmtp {
                        if ast.kind(s) == NodeKind::Var {
                            let d = ast.var_data(s);
                            if d.direction.is_any() && !d.func_return {
                                let access = d.direction.pin_access();
                                let newp = new_var_ref(ast, ast.fileline(s), s, access);
                                argsp = ast.add_next_null(argsp, Some(newp));
                            }
                        }
                        stmtp = ast.next(s);
                    }

                    let callp = new_ccall(ast, fl, funcp);
                    if let Some(a) = argsp {
                        ast.add_op(callp, 2, a);
                    }
                    if let Some(dt) = ast.dtype(funcp) {
                        ast.set_dtype(callp, Some(dt));
                    } else {
                        dtype_set_void(ast, self.netlist, callp);
                    }
                    let returnp = ast.new_node(NodeKind::CReturn, fl);
                    ast.set_op1p(returnp, callp);

                    if more_of_same {
                        let sym = self.scope_vl_syms(ast, fscope).0;
                        let l = new_cexpr64(ast, &mut self.dtt, fl, "this");
                        let r = new_cexpr64(ast, &mut self.dtt, fl, &sym);
                        let eqp = ast.new_node(NodeKind::Eq, fl);
                        ast.set_op1p(eqp, l);
                        ast.set_op2p(eqp, r);
                        // dtypeSetBitOrLogic(isFourstateOrNoDtype(lhsp, rhsp)): CExpr is bit
                        let bitp = self.dtt.find_basic(ast, fl, carc_ast::VBasicDTypeKwd::BIT);
                        ast.set_dtype(eqp, Some(bitp));
                        let ifp = ast.new_node(NodeKind::If, fl);
                        ast.set_op1p(ifp, eqp);
                        ast.set_op2p(ifp, returnp);
                        ast.add_op(newfuncp, 3, ifp);
                    } else {
                        ast.add_op(newfuncp, 3, returnp);
                    }
                }
                // Not really any way the user could do this, and we'd need
                // to come up with some return value
            } else {
                // Only a single function under this name, we can rename it
                ast.c_func_data_mut(top_funcp).name = name.clone();
            }
        }
    }
}

/// `new AstCExpr{fl, text, 64}` (V3AstNodeExpr.h:735): text node plus a 64-bit unsigned bit
/// dtype.
fn new_cexpr64(
    ast: &mut Ast,
    dtt: &mut carc_ast::DTypeTable,
    fl: carc_util::FileLineId,
    text: &str,
) -> NodeId {
    let e = ast.new_node(NodeKind::CExpr, fl);
    if !text.is_empty() {
        let t = new_text(ast, fl, text);
        ast.add_op(e, 1, t);
    }
    let dt = dtt.find_bit(ast, fl, 64, 64, VSigning::UNSIGNED);
    ast.set_dtype(e, Some(dt));
    e
}

/// `AstNodeModule::level()` (the dump's `L<n>`).
fn module_level(ast: &Ast, modp: NodeId) -> i32 {
    match ast.kind(modp) {
        NodeKind::Class => ast.class_data(modp).level,
        NodeKind::Package => ast.package_data(modp).level,
        _ => ast.module_data(modp).level,
    }
}

impl Visitor for DescopeVisitor {
    // V3Descope.cpp:200
    fn visit_node_module(&mut self, ast: &mut Ast, nodep: NodeId) {
        let saved = self.modp;
        self.modp = Some(nodep);
        self.mod_funcs.clear();
        self.mod_singleton = Self::mod_is_singleton(ast, nodep);
        ast.iterate_children(self, nodep);
        self.make_public_func_wrappers(ast);
        self.modp = saved;
    }

    // V3Descope.cpp:208
    fn visit_scope(&mut self, ast: &mut Ast, nodep: NodeId) {
        let saved = self.scopep;
        self.scopep = Some(nodep);
        ast.iterate_children(self, nodep);
        self.scopep = saved;
    }

    // V3Descope.cpp:214
    fn visit_var_scope(&mut self, ast: &mut Ast, nodep: NodeId) {
        // Delete the varscope when we're finished
        let n = ast.unlink_fr_back_nolink(nodep);
        ast.push_deletep(n);
    }

    // V3Descope.cpp:218 `visit(AstNodeVarRef*)`
    fn visit_var_ref(&mut self, ast: &mut Ast, nodep: NodeId) {
        ast.iterate_children(self, nodep);
        let Some(vscp) = ast.var_ref_data(nodep).var_scopep else {
            let varp = ast.var_ref_data(nodep).varp.expect("VarRef without var");
            assert!(
                ast.var_data(varp).func_local,
                "unscoped reference can only appear to function locals at this point"
            );
            return;
        };
        // Convert the hierch name
        assert!(self.scopep.is_some(), "Node not under scope");
        let varp = ast.var_scope_data(vscp).varp.expect("VarScope without var");
        let scopep = ast.var_scope_data(vscp).scopep;
        let sc_modp = ast
            .scope_data(scopep.expect("VarScope without scope"))
            .modp
            .unwrap();
        let sp = if ast.var_data(varp).func_local {
            // Reference to function locals need no self pointer
            VSelfPointerText::empty()
        } else if ast.netlist_data(self.netlist).const_pool_pkgp == Some(sc_modp) {
            // Reference to constant pool value need no self pointer
            VSelfPointerText::empty()
        } else {
            self.descoped_self_pointer(ast, scopep)
        };
        let d = ast.var_ref_data_mut(nodep);
        d.self_pointer = sp;
        d.var_scopep = None;
    }

    // V3Descope.cpp:245
    fn visit_c_call(&mut self, ast: &mut Ast, nodep: NodeId) {
        ast.iterate_children(self, nodep);
        // Convert the hierch name
        assert!(self.scopep.is_some(), "Node not under scope");
        let funcp = ast.c_call_data(nodep).funcp.expect("CCall without func");
        let scopep = ast.c_func_data(funcp).scopep;
        let sp = self.descoped_self_pointer(ast, scopep);
        ast.c_call_data_mut(nodep).self_pointer = sp;
    }

    // V3Descope.cpp:255
    fn visit_scope_name(&mut self, ast: &mut Ast, nodep: NodeId) {
        // Print a %m under this instance as its vlNamep, which holds its pretty name, plus the
        // rest of the path, so the instances' code can be V3Combined. Not with --protect-ids,
        // as vlNamep then holds the protected name, while %m prints the original.
        let Some(funcp) = self.funcp else { return };
        let d = ast.scope_name_data(nodep);
        if !d.for_format
            || self.mod_singleton
            || ast.c_func_data(funcp).is_static
            || self.protect_ids
        {
            return;
        }
        let mut path = scope_pretty_name_formatter(&d.scope_attr);
        let scopep = self.scopep.expect("Node not under scope");
        let inst = pretty_name(&ast.scope_data(scopep).name);
        if path != inst && !path.starts_with(&format!("{inst}.")) {
            return;
        }
        path.drain(..(inst.len() + 1).min(path.len()));
        // The DPI scope table keeps the absolute name, via a copy outside any function
        let copy = ast.clone_tree(nodep, false);
        let slot = carc_ast::Ast::op_index(NodeKind::Scope, "blocksp").expect("Scope.blocksp");
        ast.add_op(scopep, slot, copy);
        let d = ast.scope_name_data_mut(nodep);
        d.scope_attr = path;
        d.scope_entr = String::new(); // Only used by the DPI scope table
        d.self_relative = true;
    }

    // V3Descope.cpp:275
    fn visit_c_method_call(&mut self, ast: &mut Ast, nodep: NodeId) {
        ast.iterate_children(self, nodep);
    }
    // V3Descope.cpp:276
    fn visit_c_new(&mut self, ast: &mut Ast, nodep: NodeId) {
        ast.iterate_children(self, nodep);
    }

    // V3Descope.cpp:277
    fn visit_c_func(&mut self, ast: &mut Ast, nodep: NodeId) {
        let saved = self.funcp;
        if !self.user1.get(nodep) {
            // Static functions should have been moved under the corresponding AstClassPackage
            assert!(
                !(ast.c_func_data(nodep).is_static
                    && self.modp.is_some_and(|m| ast.kind(m) == NodeKind::Class)),
                "Static function under AstClass"
            );
            self.funcp = Some(nodep);
            ast.iterate_children(self, nodep);
            self.user1.set(nodep, true);
            // If it's under a scope, move it up to the top
            if let Some(scopep) = self.scopep {
                let n = ast.unlink_fr_back_nolink(nodep);
                ast.add_op(self.modp.expect("no module"), 1, n);

                if ast.c_func_data(nodep).func_public {
                    // There may be multiple public functions by the same name;
                    // record for later correction or making of shells
                    let name = ast.c_func_data(nodep).name.clone();
                    self.mod_funcs.entry(name.clone()).or_default().push(nodep);
                    ast.c_func_data_mut(nodep).name =
                        format!("{}__{}", name_dotless(ast, scopep), name);
                }
            }
        }
        self.funcp = saved;
    }

    // V3Descope.cpp:306
    fn visit_var(&mut self, _ast: &mut Ast, _nodep: NodeId) {}
    // V3Descope.cpp:307
    fn visit_node(&mut self, ast: &mut Ast, nodep: NodeId) {
        ast.iterate_children(self, nodep);
    }
}

/// `AstScopeName::scopePrettyNameFormatter` (V3AstNodes.cpp:3832).
fn scope_pretty_name_formatter(text: &str) -> String {
    let mut out = text.to_string();
    // TOP will be replaced by top->name()
    if let Some(r) = out.strip_prefix("__DOT__TOP") {
        out = r.to_string();
    }
    if let Some(r) = out.strip_prefix("__DOT__") {
        out = r.to_string();
    }
    if let Some(r) = out.strip_prefix('.') {
        out = r.to_string();
    }
    pretty_name(&out)
}

/// `V3Descope::descopeAll` (V3Descope.cpp:312).
pub fn descope_all(ast: &mut Ast, netlist: NodeId, ctx: &mut Ctx) {
    {
        let user1 = ast.user_in_use::<1, bool>();
        let mut v = DescopeVisitor {
            netlist,
            user1,
            modp: None,
            scopep: None,
            funcp: None,
            mod_singleton: false,
            mod_funcs: BTreeMap::new(),
            scope_to_self: HashMap::new(),
            protect_ids: ctx.opts.flag("protect-ids"),
            dtt: dtype_table(ast, netlist),
        };
        ast.iterate_children(&mut v, netlist);
    } // Destruct before checking
    ast.do_deletes();
    // V3ConstPool::setDescoped(): not tracked, see module doc.
}
