// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Port of V3Combine.cpp (Verilator 5.053 rev 1838b6ed0), with V3DupFinder.cpp and
//! `AstNode::sameTree` (V3Ast.cpp:1260 `sameTreeIter`).
//!
//! Removes empty `AstCFunc`s (and their call statements) and merges structurally identical
//! functions inside each module, redirecting call sites to the first equivalent function.
//!
//! C++-emission-motivated: the whole pass exists to shrink the generated C++ (fewer, smaller
//! functions); it has no effect on simulation semantics. The tree transform is faithful so
//! post-pass dumps match; a Rust emitter could skip it.
//!
//! Differences:
//! - `V3Hasher` is the stand-in `crate::hasher` (equal trees hash equal; values differ).
//!   Verilator's "Hash changed" sanity assertion after redirecting a call is omitted.
//! - `V3DupFinder` iteration order inside one hash bucket is insertion order here, as for a
//!   `std::multimap` equal range.
//! - `similarDType` is implemented for the data types that reach this stage (basic types
//!   compared by keyword/width/signedness, everything else by identity).
//! - `sameNode` is implemented for the node classes with a non-trivial override that can occur
//!   in post-scheduling C++ function bodies (CFunc, CCall, VarRef, Var, Const, Text, CCast,
//!   Sel, Case, Loop, CFuncHard, CMethodHard, CReset, AddrOfCFunc, Display, JumpGo, ...);
//!   all others use the default `true`.

use std::collections::HashMap;

use carc_ast::{Ast, NodeId, NodeKind, UserGuard, Visitor};

use crate::Ctx;
use crate::hasher::{V3Hash, uncached_hash};
use crate::late_util::op_named;

/// `AstNodeDType::similarDType` (V3AstNodeDType.h:136) for the dtypes seen here.
fn similar_d_type(ast: &Ast, a: NodeId, b: NodeId) -> bool {
    if a == b {
        return true;
    }
    if ast.kind(a) != ast.kind(b) {
        return false;
    }
    if ast.kind(a) == NodeKind::BasicDType {
        // Basic dtypes are uniqued by (keyword, range, signing); compare the observable parts.
        return ast.basic_d_type_data(a).keyword == ast.basic_d_type_data(b).keyword
            && ast.width(a) == ast.width(b)
            && ast.width_min(a) == ast.width_min(b)
            && ast.is_signed(a) == ast.is_signed(b);
    }
    false
}

/// `AstVar::sameNode` (V3AstInlines.h:165).
fn same_var(ast: &Ast, a: NodeId, b: NodeId) -> bool {
    let (x, y) = (ast.var_data(a), ast.var_data(b));
    x.name == y.name && x.var_type == y.var_type
}

/// `sameNode` virtual (both nodes already known to have the same type).
fn same_node(ast: &Ast, a: NodeId, b: NodeId) -> bool {
    match ast.kind(a) {
        // V3AstNodeOther.h:625
        NodeKind::CFunc => {
            let (x, y) = (ast.c_func_data(a), ast.c_func_data(b));
            let rtn = |s: &str| {
                if s.is_empty() {
                    "void".to_string()
                } else {
                    s.to_string()
                }
            };
            x.is_trace == y.is_trace
                && rtn(&x.rtn_type) == rtn(&y.rtn_type)
                && x.arg_types == y.arg_types
                && x.is_loose == y.is_loose
                && x.void_self == y.void_self
                && (!(x.dpi_import_prototype || x.dpi_export_impl) || x.name == y.name)
        }
        // V3AstNodeExpr.h:243 (+ AstCCall::sameNode selfPointer)
        NodeKind::CCall => {
            let (x, y) = (ast.c_call_data(a), ast.c_call_data(b));
            x.funcp == y.funcp
                && x.arg_types == y.arg_types
                && x.super_reference == y.super_reference
                && x.self_pointer == y.self_pointer
        }
        NodeKind::CMethodCall => {
            let (x, y) = (ast.c_method_call_data(a), ast.c_method_call_data(b));
            x.funcp == y.funcp
                && x.arg_types == y.arg_types
                && x.super_reference == y.super_reference
        }
        NodeKind::CNew => {
            let (x, y) = (ast.c_new_data(a), ast.c_new_data(b));
            x.funcp == y.funcp
                && x.arg_types == y.arg_types
                && x.super_reference == y.super_reference
        }
        NodeKind::AddrOfCFunc => {
            ast.addr_of_c_func_data(a).funcp == ast.addr_of_c_func_data(b).funcp
        }
        // V3AstInlines.h:199 AstVarRef::sameNode
        NodeKind::VarRef => {
            let (x, y) = (ast.var_ref_data(a), ast.var_ref_data(b));
            if x.var_scopep.is_some() {
                return x.var_scopep == y.var_scopep && x.access == y.access;
            }
            x.self_pointer == y.self_pointer
                && x.class_or_packagep == y.class_or_packagep
                && x.access == y.access
                && matches!((x.varp, y.varp), (Some(p), Some(q)) if same_var(ast, p, q))
        }
        NodeKind::Var => same_var(ast, a, b),
        NodeKind::Const => ast.const_data(a).num.is_case_eq(&ast.const_data(b).num),
        NodeKind::Text => ast.text_data(a).text == ast.text_data(b).text,
        NodeKind::CCast => ast.c_cast_data(a).size == ast.c_cast_data(b).size,
        _ => true,
    }
}

/// `AstNode::sameTreeIter(node1p, node2p, ignNext, gateOnly=false)` (V3Ast.cpp:1260).
pub(crate) fn same_tree_iter(
    ast: &Ast,
    n1: Option<NodeId>,
    n2: Option<NodeId>,
    ign_next: bool,
) -> bool {
    let (mut n1, mut n2) = (n1, n2);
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
            (None, None) => {}
            (Some(da), Some(db)) => {
                if !similar_d_type(ast, da, db) {
                    return false;
                }
            }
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

/// `AstNode::sameTree`.
pub(crate) fn same_tree(ast: &Ast, a: NodeId, b: NodeId) -> bool {
    same_tree_iter(ast, Some(a), Some(b), true)
}

/// V3DupFinder.h: a multimap from node hash to node pointer.
pub(crate) struct V3DupFinder {
    map: HashMap<V3Hash, Vec<NodeId>>,
}

impl V3DupFinder {
    pub(crate) fn new() -> V3DupFinder {
        V3DupFinder {
            map: HashMap::new(),
        }
    }

    /// `insert`.
    pub(crate) fn insert(&mut self, ast: &Ast, nodep: NodeId) {
        self.map
            .entry(uncached_hash(ast, nodep))
            .or_default()
            .push(nodep);
    }

    /// `erase(AstNode*)` (V3DupFinder.cpp): number of entries removed.
    fn erase(&mut self, ast: &Ast, nodep: NodeId) -> usize {
        let h = uncached_hash(ast, nodep);
        let Some(v) = self.map.get_mut(&h) else {
            return 0;
        };
        let before = v.len();
        v.retain(|n| *n != nodep);
        before - v.len()
    }

    /// `findDuplicate` without a user check (V3DupFinder.cpp).
    pub(crate) fn find_duplicate(&self, ast: &Ast, nodep: NodeId) -> Option<NodeId> {
        let v = self.map.get(&uncached_hash(ast, nodep))?;
        v.iter()
            .copied()
            .find(|&n2| n2 != nodep && same_tree(ast, nodep, n2))
    }
}

#[derive(Default)]
struct CFuncs {
    /// Functions that are not slow
    fast: Vec<NodeId>,
    /// Functions marked for slow files
    slow: Vec<NodeId>,
}

/// `AstCFunc::dontCombine()` (V3AstNodeOther.h:648).
fn dont_combine(ast: &Ast, funcp: NodeId) -> bool {
    let d = ast.c_func_data(funcp);
    d.dont_combine || d.is_trace || d.entry_point
}

/// `AstCFunc::emptyBody()` (V3AstNodeOther.h:705).
fn empty_body(ast: &Ast, funcp: NodeId) -> bool {
    let d = ast.c_func_data(funcp);
    !d.keep_if_empty
        && op_named(ast, funcp, "argsp").is_none()
        && op_named(ast, funcp, "varsp").is_none()
        && op_named(ast, funcp, "stmtsp").is_none()
        && op_named(ast, funcp, "scopeNamep").is_none()
        && !d.is_virtual
        && !d.dpi_import_prototype
}

/// V3Combine.cpp:34 `CombineVisitor`.
struct CombineVisitor {
    /// `AstNodeModule::user1()`: AstCFuncs under module (module order preserved)
    cfuncs: HashMap<NodeId, CFuncs>,
    /// `AstCFunc::user1()`: call sites of the AstCFunc
    call_sites: HashMap<NodeId, Vec<NodeId>>,
    modp: Option<NodeId>,
    cfuncs_combined: f64,
}

impl CombineVisitor {
    // V3Combine.cpp:56
    fn remove_empty_functions(&mut self, ast: &mut Ast, funcps: &mut Vec<NodeId>) {
        let mut i = 0;
        while i < funcps.len() {
            let funcp = funcps[i];
            if empty_body(ast, funcp) {
                // Delete call sites
                for callp in self.call_sites.remove(&funcp).unwrap_or_default() {
                    let back = ast.back(callp).expect("call has parent");
                    assert!(
                        ast.kind(back) == NodeKind::StmtExpr,
                        "Deleting non-statement call"
                    );
                    let u = ast.unlink_fr_back_nolink(back);
                    ast.delete_tree(u);
                }
                // Remove from list
                funcps.remove(i);
                // Delete function
                let u = ast.unlink_fr_back_nolink(funcp);
                ast.delete_tree(u);
            } else {
                i += 1;
            }
        }
    }

    // V3Combine.cpp:82
    fn combine_pass(
        &mut self,
        ast: &mut Ast,
        funcps: &mut Vec<NodeId>,
        dup: &mut V3DupFinder,
        user2: &mut UserGuard<2, bool>,
    ) -> bool {
        let mut user3 = ast.user_in_use::<3, bool>();
        let mut replaced = false;

        // Replace all identical functions with the first function in the list
        let mut i = 0;
        while i < funcps.len() {
            let funcp = funcps[i];

            // Remove functions already replaced in the previous iteration
            if user2.get(funcp) {
                funcps.remove(i);
                let u = ast.unlink_fr_back_nolink(funcp);
                ast.delete_tree(u);
                continue;
            }
            i += 1;

            while let Some(dupp) = dup.find_duplicate(ast, funcp) {
                let mut oldp = dupp;
                let mut newp = funcp;
                assert!(!user2.get(oldp), "Should have been removed from dupFinder");

                // Swap them, if the duplicate is earlier in the list of functions.
                if user3.get(oldp) {
                    std::mem::swap(&mut oldp, &mut newp);
                }

                // Something is being replaced
                self.cfuncs_combined += 1.0;
                replaced = true;

                // Mark as replaced
                user2.set(oldp, true);

                // Redirect the calls
                for &callp in self.call_sites.get(&oldp).map(Vec::as_slice).unwrap_or(&[]) {
                    ast.c_call_data_mut(callp).funcp = Some(newp);
                }

                // Erase the replaced duplicate
                assert!(dup.erase(ast, oldp) == 1, "Replaced node not in dupFinder");

                // If we just replaced the function we are iterating, move on
                if oldp == funcp {
                    break;
                }
            }

            // Mark as function earlier in list of functions.
            user3.set(funcp, true);
        }
        replaced
    }

    // V3Combine.cpp:150
    fn process(&mut self, ast: &mut Ast, netlist: NodeId) {
        // First, remove empty functions.
        let mut modulep = op_named(ast, netlist, "modulesp");
        while let Some(m) = modulep {
            let mut c = self.cfuncs.remove(&m).unwrap_or_default();
            self.remove_empty_functions(ast, &mut c.fast);
            self.remove_empty_functions(ast, &mut c.slow);
            self.cfuncs.insert(m, c);
            modulep = ast.next(m);
        }

        // Combine functions within each module
        let mut modulep = op_named(ast, netlist, "modulesp");
        while let Some(m) = modulep {
            // Put fast functions first, so they are preferred over slow functions
            let c = self.cfuncs.remove(&m).unwrap_or_default();
            let mut funcps = c.fast;
            funcps.extend(c.slow);

            let mut dup = V3DupFinder::new();

            // First, hash all functions
            for &f in &funcps {
                dup.insert(ast, f);
            }

            // Iterate to fixed point
            {
                let mut user2 = ast.user_in_use::<2, bool>();
                while self.combine_pass(ast, &mut funcps, &mut dup, &mut user2) {}
            }
            modulep = ast.next(m);
        }
    }
}

impl Visitor for CombineVisitor {
    // V3Combine.cpp:187
    fn visit_node_module(&mut self, ast: &mut Ast, id: NodeId) {
        assert!(self.modp.is_none(), "Should not nest");
        let save = self.modp.replace(id);
        ast.iterate_children(self, id);
        self.modp = save;
    }
    fn visit_c_func(&mut self, ast: &mut Ast, id: NodeId) {
        ast.iterate_children(self, id);
        if dont_combine(ast, id) {
            return;
        }
        let slow = ast.c_func_data(id).slow;
        let coll = self
            .cfuncs
            .entry(self.modp.expect("in module"))
            .or_default();
        if slow {
            coll.slow.push(id);
        } else {
            coll.fast.push(id);
        }
    }
    fn visit_c_call(&mut self, ast: &mut Ast, id: NodeId) {
        ast.iterate_children(self, id);
        let funcp = ast.c_call_data(id).funcp.expect("CCall funcp");
        if dont_combine(ast, funcp) {
            return;
        }
        self.call_sites.entry(funcp).or_default().push(id);
    }
    fn visit_addr_of_c_func(&mut self, ast: &mut Ast, id: NodeId) {
        ast.iterate_children(self, id);
        let funcp = ast.addr_of_c_func_data(id).funcp.expect("funcp");
        if dont_combine(ast, funcp) {
            return;
        }
        panic!("Don't know how to combine functions that are referenced via AstAddrOfCFunc");
    }
    fn visit_node(&mut self, ast: &mut Ast, id: NodeId) {
        ast.iterate_children(self, id);
    }
}

/// V3Combine.cpp:233 `V3Combine::combineAll`.
pub fn combine_all(ast: &mut Ast, netlist: NodeId, ctx: &mut Ctx) {
    let mut v = CombineVisitor {
        cfuncs: HashMap::new(),
        call_sites: HashMap::new(),
        modp: None,
        cfuncs_combined: 0.0,
    };
    // visit(AstNetlist): gather functions and references, then combine
    ast.iterate_children(&mut v, netlist);
    v.process(ast, netlist);
    ctx.diag
        .stats
        .add_sum("Optimizations, Combined CFuncs", v.cfuncs_combined);
}
