//! Port of V3Scope.cpp (Verilator 5.053 rev 1838b6ed0)
//!
//! Scope creation: every module instantiation gets an `AstScope`; logic blocks are cloned
//! (moved for the last instantiation) under it, variables get `AstVarScope`s and variable
//! references are pointed at them. Ported: `ScopeVisitor`, `ScopeCleanupVisitor` and
//! `V3Scope::scopeAll` (V3Scope.cpp:35-420).
//!
//! Not ported: `V3ConstPool::setScoped()` (V3Scope.cpp:416), which only changes where later
//! passes create constant-pool variables, and `VIsCached::clearCacheTree()` (V3Scope.cpp:394),
//! the purity cache is not consulted by any pass ported so far.

use std::collections::HashMap;

use carc_ast::{Ast, NodeId, NodeKind, UserGuard, Visitor};
use carc_util::{FileLineId, Severity};

use crate::Ctx;
use crate::astutil::{add_child, child, children, set_child};

/// `AstNodeFTaskRef` payload fields used here.
fn ftask_ref_class_or_packagep(ast: &Ast, id: NodeId) -> Option<NodeId> {
    match ast.kind(id) {
        NodeKind::FuncRef => ast.func_ref_data(id).class_or_packagep,
        NodeKind::TaskRef => ast.task_ref_data(id).class_or_packagep,
        NodeKind::MethodCall => ast.method_call_data(id).class_or_packagep,
        NodeKind::New => ast.new_data(id).class_or_packagep,
        k => panic!("ftask_ref_class_or_packagep on {k:?}"),
    }
}

fn set_ftask_ref_taskp(ast: &mut Ast, id: NodeId, v: Option<NodeId>) {
    match ast.kind(id) {
        NodeKind::FuncRef => ast.func_ref_data_mut(id).taskp = v,
        NodeKind::TaskRef => ast.task_ref_data_mut(id).taskp = v,
        NodeKind::MethodCall => ast.method_call_data_mut(id).taskp = v,
        NodeKind::New => ast.new_data_mut(id).taskp = v,
        k => panic!("set_ftask_ref_taskp on {k:?}"),
    }
}

/// `AstNodeFTask::classMethod()`.
fn ftask_class_method(ast: &Ast, id: NodeId) -> bool {
    match ast.kind(id) {
        NodeKind::Task => ast.task_data(id).class_method,
        NodeKind::Func => ast.func_data(id).class_method,
        k => panic!("ftask_class_method on {k:?}"),
    }
}

//######################################################################
// Scope class functions

struct ScopeVisitor<'a> {
    ctx: &'a mut Ctx,
    netlist: NodeId,
    // NODE STATE
    // AstVar::user1p           -> AstVarScope*.  Replacement for this variable
    // AstCell::user2p          -> AstScope*.  The scope created inside the cell
    // AstTask::user2p          -> AstTask*.  Replacement task
    // AstNodeModule::user3()   -> uint64_t.  Pending instantiations of this module
    user1: UserGuard<1, Option<NodeId>>,
    user2: UserGuard<2, Option<NodeId>>,
    user3: UserGuard<3, u64>,

    // STATE, inside processing a single module
    modp: Option<NodeId>,       // Current module
    procedurep: Option<NodeId>, // Current procedure
    scopep: Option<NodeId>,     // Current scope we are building
    // STATE, for passing down one level of hierarchy (may need save/restore)
    above_cellp: Option<NodeId>,  // Cell that instantiates this module
    above_scopep: Option<NodeId>, // Scope that instantiates this scope
    last: bool,                   // Scoping the last instantiation of the current module

    class_or_package_scopes: HashMap<NodeId, NodeId>, // Scopes for each class or package
    var_scopes: HashMap<(NodeId, NodeId), NodeId>,    // Varscopes created for each scope and var
    // Varrefs-in-scopes needing fixup when done
    var_ref_scopes: Vec<(NodeId, NodeId)>,
    scopes: Vec<NodeId>, // Scopes awaiting attachment to their modules
}

impl ScopeVisitor<'_> {
    // METHODS

    /// Count module instantiations, visiting cells the same way the traversal below does
    /// (V3Scope.cpp:62).
    fn count_instantiations(&mut self, ast: &Ast, modp: NodeId) {
        *self.user3.get_mut(modp) += 1;
        for stmtp in children(ast, modp, "stmtsp") {
            if ast.kind(stmtp) == NodeKind::Cell {
                let m = ast.cell_data(stmtp).modp.expect("modp");
                self.count_instantiations(ast, m);
            }
        }
    }

    /// Copy, or move (on the last instantiation), the given node under the current scope, and
    /// return the version now under the scope (V3Scope.cpp:74).
    fn clone_or_move(&mut self, ast: &mut Ast, nodep: NodeId) -> NodeId {
        let clonep = if self.last {
            ast.unlink_fr_back_nolink(nodep)
        } else {
            ast.clone_tree(nodep, false)
        };
        self.user2.set(nodep, Some(clonep));
        add_child(ast, self.scopep.expect("scopep"), "blocksp", clonep);
        clonep
    }

    /// V3Scope.cpp:87
    fn cleanup_var_refs(&mut self, ast: &mut Ast) {
        for &(nodep, mut scopep) in &self.var_ref_scopes {
            let cop = ast.var_ref_data(nodep).class_or_packagep;
            if let Some(cop) = cop
                && ast.kind(cop) != NodeKind::Module
            {
                // Module scopes are not in m_classOrPackageScopes
                scopep = *self
                    .class_or_package_scopes
                    .get(&cop)
                    .expect("Can't locate class or package scope");
            }
            ast.var_ref_data_mut(nodep).class_or_packagep = None; // No longer needed after V3Scope
            // Search up the scope hierarchy for the variable
            let varp = ast.var_ref_data(nodep).varp.expect("varp");
            let mut varscp = None;
            let mut search = Some(scopep);
            while let Some(s) = search {
                if let Some(&v) = self.var_scopes.get(&(varp, s)) {
                    varscp = Some(v);
                    break;
                }
                search = ast.scope_data(s).above_scopep;
            }
            ast.var_ref_data_mut(nodep).var_scopep =
                Some(varscp.expect("Can't locate varref scope"));
        }
    }

    /// `new AstScope{fl, modp, name, aboveScopep, aboveCellp}`.
    fn new_scope(
        ast: &mut Ast,
        fl: FileLineId,
        modp: NodeId,
        name: &str,
        above_scopep: Option<NodeId>,
        above_cellp: Option<NodeId>,
    ) -> NodeId {
        let id = ast.new_node(NodeKind::Scope, fl);
        let d = ast.scope_data_mut(id);
        d.name = name.to_string();
        d.above_scopep = above_scopep;
        d.above_cellp = above_cellp;
        d.modp = Some(modp);
        id
    }
}

impl Visitor for ScopeVisitor<'_> {
    // VISITORS
    // V3Scope.cpp:115
    fn visit_netlist(&mut self, ast: &mut Ast, nodep: NodeId) {
        let Some(modp) = child(ast, nodep, "modulesp") else {
            let fl = ast.fileline(nodep);
            self.ctx
                .diag
                .emit(Severity::Error, None, fl, "No top level module found");
            return;
        };
        // Operate starting at the top of the hierarchy
        self.above_cellp = None;
        self.above_scopep = None;
        self.count_instantiations(ast, modp);
        ast.accept(self, modp);
        // Defer attachment until all instances are visited so cell collection and child
        // iteration do not rescan a growing list of completed scopes.
        for scopep in std::mem::take(&mut self.scopes) {
            let m = ast.scope_data(scopep).modp.expect("modp");
            add_child(ast, m, "stmtsp", scopep);
        }
        self.cleanup_var_refs(ast);
    }

    // V3Scope.cpp:131
    fn visit_node_module(&mut self, ast: &mut Ast, nodep: NodeId) {
        // Create required blocks and add to module
        let scopename;
        if let Some(asp) = self.above_scopep {
            let acp = self.above_cellp.unwrap();
            scopename = format!("{}.{}", ast.name(asp), ast.name(acp));
            // The top modules are directly under 'TOP'
            if ast.scope_data(asp).above_scopep.is_none() && ast.kind(nodep) == NodeKind::Module {
                let pn = carc_ast::names::pretty_name(ast.name(acp));
                ast.netlist_data_mut(self.netlist).l2_names.push(pn);
            }
        } else {
            scopename = "TOP".to_string();
        }

        self.user1.clear(); // AstNode::user1ClearTree()

        let fl = ast.fileline(self.above_cellp.unwrap_or(nodep));
        let my_scopep = Self::new_scope(
            ast,
            fl,
            nodep,
            &scopename,
            self.above_scopep,
            self.above_cellp,
        );
        self.scopep = Some(my_scopep);
        if ast.kind(nodep) == NodeKind::Package {
            self.class_or_package_scopes
                .entry(nodep)
                .or_insert(my_scopep);
        }

        // Get list of cells before we edit, to avoid excess visits (issue #6059)
        let cells: Vec<NodeId> = children(ast, nodep, "stmtsp")
            .into_iter()
            .filter(|&c| ast.kind(c) == NodeKind::Cell)
            .collect();

        // Now for each child cell, iterate the module this cell points to
        for cellp in cells {
            // VL_RESTORER(m_scopep): protects m_scopep set in called module which is "above"
            // in this code, but later in code execution order
            let saved = (self.scopep, self.above_cellp, self.above_scopep);
            self.above_cellp = Some(cellp);
            self.above_scopep = self.scopep;
            let modp = ast.cell_data(cellp).modp.expect("Unlinked mod");
            ast.accept(self, modp); // Recursive call to visit(AstNodeModule)
            if ast.kind(modp) == NodeKind::Iface {
                // Remember newly created scope
                self.user2.set(cellp, self.scopep);
            }
            (self.scopep, self.above_cellp, self.above_scopep) = saved;
        }

        // Create scope for the current usage of this module
        self.user1.clear();
        self.modp = Some(nodep);
        let my_scopep = self.scopep.expect("scopep");
        if ast.module_level(nodep) == 1 {
            // m_modp->isTop(): AstNetlist::createTopScope (V3AstNodes.cpp:2319)
            assert!(
                ast.netlist_data(self.netlist).top_scopep.is_none(),
                "TopScope already exits"
            );
            let mfl = ast.fileline(nodep);
            let ts = ast.new_node(NodeKind::TopScope, mfl);
            set_child(ast, ts, "scopep", my_scopep);
            add_child(ast, nodep, "stmtsp", ts);
            ast.netlist_data_mut(self.netlist).top_scopep = Some(ts);
        } else {
            self.scopes.push(my_scopep);
        }

        // Copy blocks into this scope
        {
            let saved = self.last;
            let n_insts = self.user3.get(nodep);
            assert!(n_insts != 0, "Module scoped more times than instantiated");
            self.user3.set(nodep, n_insts - 1);
            self.last = n_insts == 1;
            ast.iterate_children(self, nodep);
            self.last = saved;
        }

        // ***Note m_scopep is passed back to the caller of the routine (above)
    }

    // V3Scope.cpp:223
    fn visit_class(&mut self, ast: &mut Ast, nodep: NodeId) {
        // Create required blocks and add to module
        let saved = (self.scopep, self.above_cellp, self.above_scopep, self.modp);
        self.above_scopep = self.scopep;
        self.modp = Some(nodep);

        let scopename = match self.above_scopep {
            None => "TOP".to_string(),
            Some(asp) => format!("{}.{}", ast.name(asp), ast.name(nodep)),
        };

        self.user1.clear();

        let fl = ast.fileline(self.above_cellp.unwrap_or(nodep));
        let sp = Self::new_scope(
            ast,
            fl,
            nodep,
            &scopename,
            self.above_scopep,
            self.above_cellp,
        );
        self.scopep = Some(sp);
        self.class_or_package_scopes.insert(nodep, sp);

        // Create scope for the current usage of this cell
        self.user1.clear();
        self.scopes.push(sp);

        ast.iterate_children(self, nodep);
        (self.scopep, self.above_cellp, self.above_scopep, self.modp) = saved;
    }

    // V3Scope.cpp:255
    fn visit_cell_inline(&mut self, ast: &mut Ast, nodep: NodeId) {
        if !self.ctx.opts.flag("vpi") {
            return;
        }
        let fl = ast.fileline(nodep);
        let (name, orig) = {
            let d = ast.cell_inline_data(nodep);
            (d.name.clone(), d.orig_mod_name.clone())
        };
        let n = ast.new_node(NodeKind::CellInlineScope, fl);
        {
            let d = ast.cell_inline_scope_data_mut(n);
            d.name = name;
            d.orig_mod_name = orig;
        }
        add_child(ast, self.scopep.expect("scopep"), "inlinesp", n);
    }

    // V3Scope.cpp:262
    fn visit_active(&mut self, ast: &mut Ast, nodep: NodeId) {
        let fl = ast.fileline(nodep);
        self.ctx.diag.emit(
            Severity::Fatal,
            None,
            fl,
            "Internal Error: Actives now made after scoping",
        );
    }

    // V3Scope.cpp:265
    fn visit_node_procedure(&mut self, ast: &mut Ast, nodep: NodeId) {
        // Add to list of blocks under this scope
        // Check don't miss varref scope assignments
        assert!(self.procedurep.is_none(), "prodedure in procedure");
        let saved = self.procedurep;
        self.procedurep = Some(nodep);
        // We iterate under the *clone*
        let c = self.clone_or_move(ast, nodep);
        ast.iterate_children(self, c);
        self.procedurep = saved;
    }

    // V3Scope.cpp:276
    fn visit_alias(&mut self, ast: &mut Ast, nodep: NodeId) {
        // Add to list of blocks under this scope; we iterate under the *clone*
        let c = self.clone_or_move(ast, nodep);
        ast.iterate_children(self, c);
    }

    // V3Scope.cpp:282
    fn visit_alias_scope(&mut self, ast: &mut Ast, nodep: NodeId) {
        // Copy under the scope but don't recurse
        let c = self.clone_or_move(ast, nodep);
        ast.iterate_children(self, c);
    }

    // V3Scope.cpp:288
    fn visit_cover_toggle(&mut self, ast: &mut Ast, nodep: NodeId) {
        let c = self.clone_or_move(ast, nodep);
        ast.iterate_children(self, c);
    }

    // V3Scope.cpp:294
    fn visit_c_func(&mut self, ast: &mut Ast, nodep: NodeId) {
        // Add to list of blocks under this scope
        let clonep = self.clone_or_move(ast, nodep);
        ast.c_func_data_mut(clonep).scopep = self.scopep;
        // We iterate under the *clone*
        ast.iterate_children(self, clonep);
    }

    // V3Scope.cpp:302
    fn visit_node_f_task(&mut self, ast: &mut Ast, nodep: NodeId) {
        // Add to list of blocks under this scope
        let saved = self.last;
        // Only one scope will be created, so avoid pointless cloning
        if ftask_class_method(ast, nodep) {
            self.last = true;
        }
        let clonep = self.clone_or_move(ast, nodep);
        self.last = saved;
        self.user2.set(clonep, Some(clonep)); // For recursive self-references after cloneTree
        // We iterate under the *clone*
        ast.iterate_children(self, clonep);
    }

    // V3Scope.cpp:317
    fn visit_var(&mut self, ast: &mut Ast, nodep: NodeId) {
        // Make new scope variable
        if self.user1.get(nodep).is_none() {
            let mut scopep = self.scopep.expect("No scope for var");
            if let Some(dt) = ast.dtype(nodep)
                && ast.kind(dt) == NodeKind::IfaceRefDType
            {
                // Attach every non-virtual interface variable its inner scope
                if let Some(cellp) = ast.iface_ref_d_type_data(dt).cellp {
                    scopep = self.user2.get(cellp).expect("iface cell scope");
                }
            }
            let fl = ast.fileline(nodep);
            let varscp = ast.new_node(NodeKind::VarScope, fl);
            {
                let d = ast.var_scope_data_mut(varscp);
                d.scopep = Some(scopep);
                d.varp = Some(nodep);
                d.trace = true;
                d.optimize_life_post = false;
                d.fork_by_value = false;
            }
            ast.dtype_from(varscp, nodep);
            if let Some(ac) = self.above_cellp
                && !ast.cell_data(ac).trace
            {
                ast.var_scope_data_mut(varscp).trace = false;
            }
            self.user1.set(nodep, Some(varscp));
            self.var_scopes
                .insert((nodep, self.scopep.unwrap()), varscp);
            add_child(ast, self.scopep.unwrap(), "varsp", varscp);
        }
        ast.iterate_children(self, nodep);
    }

    // V3Scope.cpp:343
    fn visit_var_ref(&mut self, ast: &mut Ast, nodep: NodeId) {
        // VarRef needs to point to VarScope
        // Make sure variable has made user1p.
        assert!(ast.var_ref_data(nodep).varp.is_some(), "Unlinked");
        // We may have not made the variable yet, and we can't make it now as the var's
        // referenced package etc might not be created yet. So push to a list and post-correct.
        self.var_ref_scopes
            .push((nodep, self.scopep.expect("scopep")));
    }

    // V3Scope.cpp:352
    fn visit_scope_name(&mut self, ast: &mut Ast, nodep: NodeId) {
        // If there's a %m in the display text, we add a special node that will contain the name()
        let prefix = format!("__DOT__{}", ast.name(self.scopep.expect("scopep")));
        // TOP and above will be the user's name(). Note 'TOP.' is stripped by scopePrettyName
        // To keep correct visual order, must add before existing
        let d = ast.scope_name_data_mut(nodep);
        d.scope_attr = format!("{prefix}{}", d.scope_attr);
        d.scope_entr = format!("{prefix}{}", d.scope_entr);
        ast.iterate_children(self, nodep);
    }

    // V3Scope.cpp:362
    fn visit_scope(&mut self, ast: &mut Ast, nodep: NodeId) {
        assert!(
            ast.scope_data(nodep).above_scopep.is_none(),
            "Non-top scopes must remain detached until all instances are scoped"
        );
    }
}

//######################################################################
// Scope cleanup -- remove unused activates

struct ScopeCleanupVisitor<'a> {
    user2: &'a UserGuard<2, Option<NodeId>>,
    // STATE
    scopep: Option<NodeId>, // Current scope we are building
}

impl ScopeCleanupVisitor<'_> {
    // V3Scope.cpp:388
    fn moved_delete_or_iterate(&mut self, ast: &mut Ast, nodep: NodeId) {
        if self.scopep.is_some() {
            // The new block; repair varrefs
            ast.iterate_children(self, nodep);
        } else {
            // A block that was just moved under a scope, Kill it. Certain nodes can be
            // referenced later in this pass, notably an FTaskRef needs to access the FTask
            // to find the cloned task
            let p = ast.unlink_fr_back_nolink(nodep);
            ast.push_deletep(p);
        }
    }
}

impl Visitor for ScopeCleanupVisitor<'_> {
    // V3Scope.cpp:380
    fn visit_scope(&mut self, ast: &mut Ast, nodep: NodeId) {
        // Want to ignore blocks under it
        let saved = self.scopep;
        self.scopep = Some(nodep);
        ast.iterate_children(self, nodep);
        self.scopep = saved;
    }

    fn visit_node_procedure(&mut self, ast: &mut Ast, nodep: NodeId) {
        self.moved_delete_or_iterate(ast, nodep);
    }
    fn visit_alias(&mut self, ast: &mut Ast, nodep: NodeId) {
        self.moved_delete_or_iterate(ast, nodep);
    }
    fn visit_alias_scope(&mut self, ast: &mut Ast, nodep: NodeId) {
        self.moved_delete_or_iterate(ast, nodep);
    }
    fn visit_cover_toggle(&mut self, ast: &mut Ast, nodep: NodeId) {
        self.moved_delete_or_iterate(ast, nodep);
    }
    fn visit_node_f_task(&mut self, ast: &mut Ast, nodep: NodeId) {
        self.moved_delete_or_iterate(ast, nodep);
    }
    fn visit_c_func(&mut self, ast: &mut Ast, nodep: NodeId) {
        self.moved_delete_or_iterate(ast, nodep);
    }

    // V3Scope.cpp:410
    fn visit_var_x_ref(&mut self, ast: &mut Ast, nodep: NodeId) {
        // The crossrefs are dealt with in V3LinkDot
        ast.var_x_ref_data_mut(nodep).varp = None;
    }
    // V3Scope.cpp:414
    fn visit_node_f_task_ref(&mut self, ast: &mut Ast, nodep: NodeId) {
        // The crossrefs are dealt with in V3LinkDot
        if ftask_ref_class_or_packagep(ast, nodep).is_some() {
            // Point to the clone
            let taskp = crate::astutil::ftask_ref_taskp(ast, nodep).expect("Unlinked");
            let newp = self
                .user2
                .get(taskp)
                .expect("No clone for package function");
            set_ftask_ref_taskp(ast, nodep, Some(newp));
        } else if ast.kind(nodep) != NodeKind::MethodCall {
            set_ftask_ref_taskp(ast, nodep, None);
        }
        ast.iterate_children(self, nodep);
    }
    // V3Scope.cpp:431
    fn visit_modport_f_task_ref(&mut self, ast: &mut Ast, nodep: NodeId) {
        // The modport persists only for JSON dump
        // The crossrefs are dealt with in V3LinkDot
        ast.modport_f_task_ref_data_mut(nodep).ftaskp = None;
        ast.iterate_children(self, nodep);
    }
}

//######################################################################
// Scope class functions

/// `V3Scope::scopeAll` (V3Scope.cpp:451).
pub fn scope_all(ast: &mut Ast, netlist: NodeId, ctx: &mut Ctx) {
    let mut v = ScopeVisitor {
        ctx,
        netlist,
        user1: ast.user_in_use::<1, Option<NodeId>>(),
        user2: ast.user_in_use::<2, Option<NodeId>>(),
        user3: ast.user_in_use::<3, u64>(),
        modp: None,
        procedurep: None,
        scopep: None,
        above_cellp: None,
        above_scopep: None,
        last: false,
        class_or_package_scopes: HashMap::new(),
        var_scopes: HashMap::new(),
        var_ref_scopes: Vec::new(),
        scopes: Vec::new(),
    };
    ast.accept(&mut v, netlist);
    let mut c = ScopeCleanupVisitor {
        user2: &v.user2,
        scopep: None,
    };
    ast.accept(&mut c, netlist);
}
