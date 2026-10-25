// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Port of V3Dead.cpp (Verilator 5.053 rev 1838b6ed0)
//!
//! Dead code elimination: unused modules, data types, typedefs, variables, scopes, cells,
//! classes, and (via a usage graph) unused functions/tasks and virtual-method demotion.
//!
//! Entry points mirror `V3Dead::deadifyModules/DTypes/DTypesScoped/All/AllScoped`.
//! Not ported: the `UINFO`/`dumpDotFilePrefixed` debug output, `VIsCached::clearCacheTree()`
//! and `V3ConstPool::invalidateCache()` (this port keeps no purity or const-pool caches).
//! The pushed deletes are flushed with [`Ast::do_deletes`] at the end of each entry point,
//! where the C++ relies on the global deleter being flushed before the next pass.

use std::collections::{BTreeMap, HashMap};

use carc_ast::{Ast, DTypeTable, NodeId, NodeKind, VVarType, Visitor};
use carc_util::graph::{Graph, VertexData, VertexId};

use crate::Ctx;
use crate::p3util::{child, children, is_pure, is_timing_control};

//######################################################################
// Dead tracking graph

/// V3Dead.cpp:52 `DeadVertex`
struct DeadVertex {
    nodep: NodeId,
    is_ftask: bool,   // `VN_IS(nodep, NodeFTask)`, captured at creation
    work_pos: u64,    // Position on DeadWorkList, 0 = not on list
    removable: bool,  // Subject to dead removal
    is_virtual: bool, // Virtual node, indirection
}

impl VertexData for DeadVertex {}

/// V3Dead.cpp:121 `DeadGraph` together with `DeadWorkList` (V3Dead.cpp:84).
struct DeadGraph {
    g: Graph<DeadVertex, ()>,
    /// `DeadWorkList::m_works`: work list by sequence (stable, arbitrary removal)
    works: BTreeMap<u64, VertexId>,
    /// `DeadWorkList::s_sequence`. Only the relative order matters, so it is per graph.
    sequence: u64,
    /// `AstNodeFTask::user2p()` -> DeadVertex*
    node_vtx: HashMap<NodeId, VertexId>,
    /// Each virtual vertex by the ftask name()
    virtual_vtxs: HashMap<String, VertexId>,
}

impl DeadGraph {
    fn new() -> DeadGraph {
        DeadGraph {
            g: Graph::new(),
            works: BTreeMap::new(),
            sequence: 0,
            node_vtx: HashMap::new(),
            virtual_vtxs: HashMap::new(),
        }
    }

    // DeadWorkList
    fn works_push(&mut self, v: VertexId) {
        if self.g.v(v).work_pos != 0 {
            return; // Already on list
        }
        self.sequence += 1;
        let id = self.sequence;
        self.g.v_mut(v).work_pos = id;
        self.works.insert(id, v);
    }
    fn works_erase(&mut self, v: VertexId) {
        let id = self.g.v(v).work_pos;
        if id == 0 {
            return;
        }
        self.works
            .remove(&id)
            .expect("vertex thought to be on work list but not");
        self.g.v_mut(v).work_pos = 0;
    }
    fn works_get_pop_front(&mut self) -> VertexId {
        let (_, v) = self.works.pop_first().expect("Front invalid on empty list");
        self.g.v_mut(v).work_pos = 0;
        v
    }

    fn new_edge(&mut self, from: VertexId, to: VertexId) {
        self.g.add_edge(from, to, 1, false, ());
        if self.g.v(to).removable {
            self.works_erase(to); // Now has an input edge
        }
    }
    fn push_work_maybe(&mut self, v: VertexId, allow_size1: bool) {
        let d = self.g.v(v);
        if d.removable && d.is_ftask && (self.g.in_empty(v) || (allow_size1 && self.g.in_size1(v)))
        {
            self.works_push(v);
        }
    }

    fn find_new_vertex(&mut self, ast: &Ast, nodep: NodeId) -> VertexId {
        if let Some(&v) = self.node_vtx.get(&nodep) {
            return v;
        }
        let v = self.g.add_vertex(DeadVertex {
            nodep,
            is_ftask: ast.kind(nodep).is_node_f_task(),
            work_pos: 0,
            removable: false,
            is_virtual: false,
        });
        self.node_vtx.insert(nodep, v);
        self.push_work_maybe(v, false);
        v
    }
    fn find_virtual_vertex(&mut self, ast: &Ast, nodep: NodeId) -> VertexId {
        let name = ast.name(nodep).to_string();
        if let Some(&v) = self.virtual_vtxs.get(&name) {
            return v;
        }
        let v = self.g.add_vertex(DeadVertex {
            nodep,
            is_ftask: ast.kind(nodep).is_node_f_task(),
            work_pos: 0,
            removable: true,
            is_virtual: true,
        });
        self.push_work_maybe(v, false);
        self.virtual_vtxs.insert(name, v);
        v
    }
    fn find_new_removable_vertex(&mut self, ast: &Ast, nodep: NodeId, removable: bool) {
        let v = self.find_new_vertex(ast, nodep);
        // Wasn't removable before (due to earlier insert), make removable now
        if removable && !self.g.v(v).removable {
            self.g.v_mut(v).removable = true;
            self.push_work_maybe(v, false);
        }
    }
    fn delete_node_vertex(&mut self, nodep: NodeId) {
        if let Some(&v) = self.node_vtx.get(&nodep) {
            self.delete_vertex(v);
        }
    }
    fn delete_vertex(&mut self, v: VertexId) {
        // Mark all about-to-empty downstream vertices onto worklist
        let tos: Vec<VertexId> = self.g.out_edges(v).map(|e| self.g.to(e)).collect();
        for to in tos {
            self.push_work_maybe(to, true); // size1 ok as about to delete below
        }
        // Node shouldn't be looking at user2p later as node being deleting, but in case
        if !self.g.v(v).is_virtual {
            let n = self.g.v(v).nodep;
            self.node_vtx.remove(&n);
        }
        if self.g.v(v).removable {
            self.works_erase(v);
        }
        self.g.unlink_delete_vertex(v);
    }
    /// This only tracks usage dependency, not "containership".
    /// When all needs disappear the related node is eligible for deletion.
    fn needs(&mut self, ast: &Ast, nodep: NodeId, parentp: NodeId) {
        if parentp == nodep {
            return; // No need for tracking needs itself (recursion)
        }
        let parent_vtx = self.find_new_vertex(ast, parentp);
        let node_vtx = self.find_new_vertex(ast, nodep);
        self.new_edge(parent_vtx, node_vtx);
    }
    fn needs_virtual(&mut self, ast: &Ast, nodep: NodeId, parentp: NodeId) {
        // Virtual call can be to any function in the call hierarchy: all virtual functions
        // of the same name can call any other virtual function of the same name.
        //  All calling parents' vertices -> Virtual Vertex -> all ftasks vertices
        if parentp == nodep {
            return;
        }
        let parent_vtx = self.find_new_vertex(ast, parentp);
        let virtual_vtx = self.find_virtual_vertex(ast, nodep);
        self.new_edge(parent_vtx, virtual_vtx);
    }
    fn func_virtual(&mut self, ast: &Ast, nodep: NodeId) {
        //  Virtual Vertex -> all ftasks vertices
        let virtual_vtx = self.find_virtual_vertex(ast, nodep);
        let node_vtx = self.find_new_vertex(ast, nodep);
        self.new_edge(virtual_vtx, node_vtx);
    }
    fn funcs_empty(&self) -> bool {
        self.works.is_empty()
    }
    fn funcs_get_pop_front(&mut self) -> Option<NodeId> {
        let v = self.works_get_pop_front();
        assert!(self.g.in_empty(v), "Non-empty node on work list");
        assert!(self.g.v(v).removable, "Non-removable node on work list");
        if self.g.v(v).is_virtual {
            // Emptied (no inbound edge) virtual wrapper; all destination vertices are now
            // unused too (e.g. all virtual functions of this name may be deleted)
            self.delete_vertex(v);
            return None; // Caller will search again
        }
        Some(self.g.v(v).nodep)
    }
}

//######################################################################
// Dead state, as a visitor of each AstNode

/// V3Dead.cpp:245 `DeadVisitor`
struct DeadVisitor {
    netlist: NodeId,
    // NODE STATE
    //  AstNodeModule::user1() -> int. Count of number of cells referencing this module.
    //  AstVar::user1()        -> int. Count of number of references
    //  AstVar::user2()        -> bool. Is a formal function argument
    //  AstVarScope::user1()   -> int. Count of number of references
    //  AstNodeDType::user1()  -> int. Count of number of references
    u1: carc_ast::UserGuard<1, i32>,
    u2: carc_ast::UserGuard<2, i32>,

    // STATE - across all visitors
    elim_user_vars: bool,
    elim_dtypes: bool,
    elim_cells: bool,
    /// `v3Global.opt.fDeadAssigns()`
    f_dead_assigns: bool,
    /// `v3Global.opt.fDeadCells()`
    f_dead_cells: bool,
    /// `v3Global.opt.fDeadMethods()`
    f_dead_methods: bool,
    /// `v3Global.opt.allPublic()`
    all_public: bool,

    graph: DeadGraph,

    // List of all encountered to avoid another loop through tree
    varsp: Vec<Option<NodeId>>,
    dtype_elimsp: Vec<NodeId>,
    dtype_pkgsp: BTreeMap<NodeId, NodeId>, // Data type's containing package
    vscsp: Vec<NodeId>,
    scopesp: Vec<Option<NodeId>>,
    cellsp: Vec<NodeId>,
    classesp: Vec<Option<NodeId>>,
    typedefsp: Vec<NodeId>,
    assign_map: HashMap<NodeId, Vec<NodeId>>, // simple assignments for each variable
    side_effect: bool,                        // Side effects discovered in assign RHS

    // STATE - for current visit position (use VL_RESTORER)
    in_assign: bool,
    cur_dtypep: Option<NodeId>,
    modp: Option<NodeId>,
    foreach_headerp: Option<NodeId>,
    containing_ftask_refp: NodeId,
    in_ftask: bool,

    // STATE - Statistic tracking
    stat_ftasks_demoted: f64,
    stat_ftasks_m_deadified: f64,
    stat_ftasks_nm_deadified: f64,
    stat_ftasks_virt_deadified: f64,
}

/// `AstNode::foreach<kind>`: every node of `kind` at or below `root` (children and their
/// `nextp()` lists, not `root`'s own `nextp()` list).
fn collect_kind(ast: &Ast, root: NodeId, kind: NodeKind, out: &mut Vec<NodeId>) {
    if ast.kind(root) == kind {
        out.push(root);
    }
    for n in 1..=4 {
        if let Some(first) = ast.op(root, n) {
            for c in ast.op_list_from(first) {
                collect_kind(ast, c, kind, out);
            }
        }
    }
}

impl DeadVisitor {
    fn user1_inc(&mut self, id: NodeId, n: i32) {
        let v = self.u1.get(id);
        self.u1.set(id, v + n);
    }
    fn inc(&mut self, id: NodeId) {
        self.user1_inc(id, 1);
    }
    fn inc_opt(&mut self, id: Option<NodeId>) {
        if let Some(id) = id {
            self.inc(id);
        }
    }

    // METHODS

    fn deleting(&mut self, ast: &mut Ast, nodep: NodeId) {
        self.graph.delete_node_vertex(nodep);
        let n = ast.unlink_fr_back_nolink(nodep);
        ast.push_deletep(n);
    }

    fn check_all(&mut self, ast: &Ast, nodep: NodeId) {
        if let Some(sub) = ast.dtype(nodep)
            && nodep != sub // Not NodeDTypes reference themselves
                && self.cur_dtypep != Some(sub)
        // Not EnumItem referencing parent Enum
        {
            self.inc(sub);
        }
        if let Some(sub) = ast.get_child_d_typep(nodep) {
            self.inc(sub);
        }
    }
    fn check_var_ref(&self, ast: &mut Ast, nodep: NodeId) {
        if ast.node_var_ref_class_or_packagep(nodep).is_some() && self.elim_cells {
            ast.set_node_var_ref_class_or_packagep(nodep, None);
        }
    }
    fn check_dtype(&mut self, ast: &Ast, nodep: NodeId) {
        if !ast.node_dtype_generic(nodep) // Don't remove generic types
            && self.elim_dtypes // dtypes stick around until post-widthing
            && ast.kind(nodep) != NodeKind::MemberDType // Keep member names iff upper type exists
            && !ast.undead(nodep)
        // VoidDType or something Netlist points to
        {
            self.dtype_elimsp.push(nodep);
        }
        if let Some(m) = self.modp
            && matches!(ast.kind(m), NodeKind::Package | NodeKind::Class)
        {
            self.dtype_pkgsp.entry(nodep).or_insert(m);
        }
        // A struct type moved to the type table refers to its package via classOrPackagep
        if ast.kind(nodep).is_node_u_or_struct_d_type()
            && let Some(cp) = ast.node_struct_class_or_packagep(nodep)
            && Some(cp) != self.modp
        {
            self.dtype_pkgsp.entry(nodep).or_insert(cp);
        }
        if let Some(sub) = ast.virt_ref_d_typep(nodep) {
            self.inc(sub);
        }
        if let Some(sub) = ast.virt_ref_d_type2p(nodep) {
            self.inc(sub);
        }
    }
    fn needs_task(&mut self, ast: &Ast, taskp: Option<NodeId>, containerp: NodeId) {
        let Some(taskp) = taskp else { return }; // Unlinked
        if ast.node_ftask_is_virtual(taskp) {
            self.graph.needs_virtual(ast, taskp, containerp);
        } else {
            self.graph.needs(ast, taskp, containerp);
        }
    }

    fn is_dollar_unit(&self, ast: &Ast, modp: NodeId) -> bool {
        ast.netlist_data(self.netlist).dollar_unit_pkgp == Some(modp)
    }
    fn is_const_pool(&self, ast: &Ast, modp: NodeId) -> bool {
        ast.netlist_data(self.netlist).const_pool_pkgp == Some(modp)
    }

    /// Set a `classOrPackagep` pointer to null when `elimCells`, else count the reference.
    fn class_or_package_ref(
        &mut self,
        ast: &mut Ast,
        cp: Option<NodeId>,
        clear: impl FnOnce(&mut Ast),
    ) {
        if let Some(cp) = cp {
            if self.elim_cells {
                clear(ast);
            } else {
                self.inc(cp);
            }
        }
    }

    // DEAD CHECKS
    fn dead_check_typedefs(&mut self, ast: &mut Ast) {
        for typedefp in std::mem::take(&mut self.typedefsp) {
            if self.should_delete_typedef(ast, typedefp) {
                self.deleting(ast, typedefp);
                continue;
            }
            self.check_all(ast, typedefp);
        }
    }
    fn should_delete_typedef(&self, ast: &Ast, typedefp: NodeId) -> bool {
        // AstTypedef::subDTypep(): dtypep() ? dtypep() : childDTypep()
        let sub = ast
            .dtype(typedefp)
            .or_else(|| ast.get_child_d_typep(typedefp));
        if let Some(s) = sub
            && ast.kind(s).is_node_u_or_struct_d_type()
            && self.u1.get(s) != 0
            && !ast.node_struct_packed(s)
        {
            return false;
        }
        self.elim_cells && !ast.typedef_data(typedefp).attr_public
    }

    fn dead_check_tasks(&mut self, ast: &mut Ast) {
        while !self.graph.funcs_empty() {
            let Some(nodep) = self.graph.funcs_get_pop_front() else {
                continue;
            };
            if ast.kind(nodep).is_node_f_task() {
                if ast.node_ftask_is_virtual(nodep) {
                    self.stat_ftasks_virt_deadified += 1.0;
                } else if ast.node_ftask_class_method(nodep) {
                    self.stat_ftasks_m_deadified += 1.0;
                } else {
                    self.stat_ftasks_nm_deadified += 1.0;
                }
            }
            self.deleting(ast, nodep);
        }
    }

    fn dead_check_demote(&mut self, ast: &mut Ast) {
        for vtx in self.graph.g.vertex_ids() {
            // A isVirtual vertex with single out means there's only one target virtual
            // function that can be virtually called, so can make it non-virtual
            if !self.graph.g.out_size1(vtx) || !self.graph.g.v(vtx).is_virtual {
                continue;
            }
            let edges: Vec<_> = self.graph.g.out_edges(vtx).collect(); // Always a single one
            for e in edges {
                let funcp = self.graph.g.v(self.graph.g.to(e)).nodep;
                assert!(
                    ast.node_ftask_is_virtual(funcp),
                    "Only virtual ftasks should be under DeadVirtualVertex"
                );
                if self.f_dead_methods {
                    ast.set_node_ftask_is_virtual(funcp, false);
                    self.stat_ftasks_demoted += 1.0;
                }
            }
        }
    }

    fn dead_check_mod(&mut self, ast: &mut Ast) {
        // Kill any unused modules
        let mut retry = true;
        while retry {
            retry = false;
            for modp in ast.op_list(self.netlist, 1) {
                // Keep $unit until m_elimCells stages. The constant pool is always kept,
                // entries might be created later.
                let keep = (!self.elim_cells && self.is_dollar_unit(ast, modp))
                    || self.is_const_pool(ast, modp);
                let dead = ast.node_module_dead(modp);
                let is_top = ast.node_module_level(modp) == 1;
                if dead || (!is_top && self.u1.get(modp) == 0 && !keep) {
                    // And its children may now be killable too; correct counts
                    // Recurse, as cells may not be directly under the module but in a generate
                    if !dead {
                        // If was dead didn't increment user1's
                        let mut cells = Vec::new();
                        collect_kind(ast, modp, NodeKind::Cell, &mut cells);
                        for c in cells {
                            let m = ast.cell_data(c).modp.expect("Cell without modp");
                            self.user1_inc(m, -1);
                        }
                    }
                    if self.is_dollar_unit(ast, modp) {
                        ast.netlist_data_mut(self.netlist).dollar_unit_pkgp = None;
                    }
                    self.deleting(ast, modp);
                    retry = true;
                }
            }
        }
    }

    fn might_elim_var(&self, ast: &Ast, varp: NodeId) -> bool {
        let d = ast.var_data(varp);
        let vt = d.var_type;
        let is_temp = vt == VVarType::BLOCKTEMP
            || vt == VVarType::MODULETEMP
            || vt == VVarType::STMTTEMP
            || vt == VVarType::XTEMP;
        let is_iface_ref = vt == VVarType::IFACEREF;
        // AstVar::isSigPublic (V3AstNodes.cpp:4610)
        let is_sig_public = (d.sig_public
            || (self.all_public && !is_temp && vt != VVarType::GENVAR))
            && !is_iface_ref;
        if is_sig_public {
            return false; // Can't elim publics!
        }
        if d.primary_io || vt == VVarType::MEMBER || d.sens_ifacep.is_some() {
            return false;
        }
        if is_temp && !d.trace {
            return true;
        }
        self.elim_user_vars // Post-Trace can kill most anything
    }

    fn dead_check_scope(&mut self, ast: &mut Ast) {
        let mut retry = true;
        while retry {
            retry = false;
            for i in 0..self.scopesp.len() {
                let Some(scp) = self.scopesp[i] else { continue };
                if self.u1.get(scp) == 0 {
                    if let Some(above) = ast.scope_data(scp).above_scopep {
                        self.user1_inc(above, -1);
                    }
                    if let Some(dt) = ast.dtype(scp) {
                        self.user1_inc(dt, -1);
                    }
                    self.deleting(ast, scp);
                    self.scopesp[i] = None;
                    retry = true;
                }
            }
        }
    }

    fn dead_check_cells(&mut self, ast: &mut Ast) {
        for cellp in std::mem::take(&mut self.cellsp) {
            let modp = ast.cell_data(cellp).modp.expect("Cell without modp");
            if self.u1.get(cellp) == 0
                && self.f_dead_cells
                && child(ast, modp, "stmtsp").is_none()
                && child(ast, modp, "scSectionsp").is_none()
            {
                self.user1_inc(modp, -1);
                self.deleting(ast, cellp);
            }
        }
    }

    fn dead_check_classes(&mut self, ast: &mut Ast) {
        let mut retry = true;
        while retry {
            retry = false;
            for i in 0..self.classesp.len() {
                // None if deleted earlier
                let Some(nodep) = self.classesp[i] else {
                    continue;
                };
                if self.u1.get(nodep) == 0 {
                    if let Some(e) = child(ast, nodep, "extendsp") {
                        self.user1_inc(e, -1);
                    }
                    if let Some(c) = ast.class_data(nodep).class_or_packagep {
                        self.user1_inc(c, -1);
                    }
                    self.deleting(ast, nodep);
                    self.classesp[i] = None;
                    retry = true;
                }
            }
        }
    }

    fn dead_check_var(&mut self, ast: &mut Ast) {
        // Delete any unused varscopes
        for vscp in std::mem::take(&mut self.vscsp) {
            let varp = ast
                .var_scope_data(vscp)
                .varp
                .expect("VarScope without varp");
            // Keep formal arguments
            if self.u2.get(varp) != 0 {
                continue;
            }
            if self.u1.get(vscp) == 0 {
                for assp in self.assign_map.remove(&vscp).unwrap_or_default() {
                    if let Some(dt) = ast.dtype(assp) {
                        self.user1_inc(dt, -1);
                    }
                    self.deleting(ast, assp);
                }
                if let Some(s) = ast.var_scope_data(vscp).scopep {
                    self.user1_inc(s, -1);
                }
                if let Some(dt) = ast.dtype(vscp) {
                    self.user1_inc(dt, -1);
                }
                self.deleting(ast, vscp);
            }
        }
        let mut retry = true;
        while retry {
            retry = false;
            for i in 0..self.varsp.len() {
                let Some(varp) = self.varsp[i] else { continue };
                if self.u1.get(varp) == 0 {
                    if let Some(dt) = ast.dtype(varp) {
                        self.user1_inc(dt, -1);
                    }
                    self.deleting(ast, varp);
                    self.varsp[i] = None;
                    retry = true;
                }
            }
        }
        for nodep in std::mem::take(&mut self.dtype_elimsp) {
            if self.u1.get(nodep) == 0 {
                // It's possible that there is a reference to each individual member, but
                // not to the dtype itself.  Check and don't remove the parent dtype if
                // members are still alive.
                if ast.kind(nodep).is_node_u_or_struct_d_type() {
                    let alive = children(ast, nodep, "membersp")
                        .iter()
                        .any(|&m| self.u1.get(m) != 0);
                    if alive {
                        continue;
                    }
                }
                self.deleting(ast, nodep);
            }
        }
    }

    fn run(&mut self, ast: &mut Ast, elim_scopes: bool, elim_tasks: bool) {
        // Prepare to remove some datatypes
        let typetable = ast
            .netlist_data(self.netlist)
            .type_tablep
            .expect("Netlist without typeTable");
        DTypeTable::new(typetable).clear_cache(ast);

        // Operate on whole netlist
        ast_visit_root(self, ast);

        if let Some(vscp) = ast.netlist_data(self.netlist).dpi_export_triggerp {
            self.inc(vscp);
            let varp = ast.var_scope_data(vscp).varp;
            self.inc_opt(varp);
        }

        // If data type has a reference in another package, then keep defining package around
        for (k, pkg) in self.dtype_pkgsp.clone() {
            if self.u1.get(k) != 0 {
                self.inc(pkg);
            }
        }

        // Simplify redundant edges (e.g. function calls another function many times)
        self.graph
            .g
            .remove_redundant_edges_max(Graph::<DeadVertex, ()>::follow_always_true);

        if elim_tasks {
            self.dead_check_tasks(ast);
        }
        self.dead_check_typedefs(ast);
        self.dead_check_var(ast);
        // We only eliminate scopes when in a flattened structure
        // Otherwise we have no easy way to know if a scope is used
        if elim_scopes {
            self.dead_check_scope(ast);
        }
        if self.elim_cells {
            self.dead_check_cells(ast);
        }
        self.dead_check_classes(ast);
        // Modules after vars, because might be vars we delete inside a mod we delete
        self.dead_check_mod(ast);

        // After deleting as much as can, demote some virtual functions
        if elim_tasks {
            self.dead_check_demote(ast);
        }

        // We may have removed some datatypes, cleanup
        DTypeTable::new(typetable).repair_cache(ast);
    }
}

fn ast_visit_root(v: &mut DeadVisitor, ast: &mut Ast) {
    let nl = v.netlist;
    ast.accept(v, nl);
}

impl Visitor for DeadVisitor {
    // V3Dead.cpp:341
    fn visit_node_module(&mut self, ast: &mut Ast, nodep: NodeId) {
        if let Some(m) = self.modp {
            self.inc(m); // e.g. Class under Package
        }
        let saved_modp = self.modp;
        let saved_ftask = self.containing_ftask_refp;
        self.modp = Some(nodep);
        self.containing_ftask_refp = nodep;
        'body: {
            if ast.node_module_dead(nodep) {
                break 'body;
            }
            if ast.node_module_mod_public(nodep) {
                self.inc(nodep);
            }
            ast.iterate_children(self, nodep);
            self.check_all(ast, nodep);
            if ast.kind(nodep) == NodeKind::Class {
                let ext = child(ast, nodep, "extendsp");
                self.inc_opt(ext);
                let cp = ast.class_data(nodep).class_or_packagep;
                self.inc_opt(cp);
                self.classesp.push(Some(nodep));
                // TODO we don't reclaim dead classes yet - graph implementation instead?
                self.inc(nodep);
            }
        }
        self.modp = saved_modp;
        self.containing_ftask_refp = saved_ftask;
    }
    // V3Dead.cpp:359
    fn visit_c_func(&mut self, ast: &mut Ast, nodep: NodeId) {
        ast.iterate_children(self, nodep);
        self.check_all(ast, nodep);
        let sc = ast.c_func_data(nodep).scopep;
        self.inc_opt(sc);
        // Keep formal arguments
        for varp in children(ast, nodep, "argsp") {
            self.inc(varp);
            self.u2.set(varp, 1);
        }
    }
    // V3Dead.cpp:369
    fn visit_pin(&mut self, ast: &mut Ast, nodep: NodeId) {
        ast.iterate_children(self, nodep);
        self.check_all(ast, nodep);
        let mv = ast.pin_data(nodep).mod_varp;
        self.inc_opt(mv);
    }
    // V3Dead.cpp:374
    fn visit_scope(&mut self, ast: &mut Ast, nodep: NodeId) {
        ast.iterate_children(self, nodep);
        self.check_all(ast, nodep);
        let above = ast.scope_data(nodep).above_scopep;
        self.inc_opt(above);
        // Class packages might have no children, but need to remain as
        // long as the class they refer to is needed
        let modp = self.modp.expect("Scope outside module");
        if matches!(ast.kind(modp), NodeKind::Class | NodeKind::ClassPackage) {
            self.inc(nodep);
        }
        // The constant pool scope must remain for entries created later
        if self.is_const_pool(ast, modp) {
            self.inc(nodep);
        }
        let is_top = above.is_none();
        if !is_top && child(ast, nodep, "varsp").is_none() && child(ast, nodep, "blocksp").is_none()
        {
            self.scopesp.push(Some(nodep));
        }
    }
    // V3Dead.cpp:387
    fn visit_cell(&mut self, ast: &mut Ast, nodep: NodeId) {
        ast.iterate_children(self, nodep);
        self.check_all(ast, nodep);
        self.cellsp.push(nodep);
        let m = ast.cell_data(nodep).modp.expect("Cell without modp");
        self.inc(m);
    }

    // V3Dead.cpp:394
    fn visit_node_var_ref(&mut self, ast: &mut Ast, nodep: NodeId) {
        // Note NodeAssign skips calling this in some cases
        ast.iterate_children(self, nodep);
        self.check_all(ast, nodep);
        self.check_var_ref(ast, nodep);
        if let Some(vscp) = ast.node_var_ref_var_scopep(nodep) {
            self.inc(vscp);
            let v = ast.var_scope_data(vscp).varp;
            self.inc_opt(v);
        }
        let v = ast.node_var_ref_varp(nodep);
        self.inc_opt(v);
        let cp = ast.node_var_ref_class_or_packagep(nodep);
        self.inc_opt(cp);
    }
    // V3Dead.cpp:406
    fn visit_node_f_task_ref(&mut self, ast: &mut Ast, nodep: NodeId) {
        ast.iterate_children(self, nodep);
        if !self.side_effect && !is_pure(ast, nodep) {
            self.side_effect = true;
        }
        self.check_all(ast, nodep);
        let taskp = ast.node_ftask_ref_taskp(nodep);
        self.needs_task(ast, taskp, self.containing_ftask_refp);
        let cp = ast.node_ftask_ref_class_or_packagep(nodep);
        self.class_or_package_ref(ast, cp, |a| {
            a.set_node_ftask_ref_class_or_packagep(nodep, None)
        });
    }
    // V3Dead.cpp:419
    fn visit_modport_f_task_ref(&mut self, ast: &mut Ast, nodep: NodeId) {
        ast.iterate_children(self, nodep);
        self.check_all(ast, nodep);
        let t = ast.modport_f_task_ref_data(nodep).ftaskp;
        self.needs_task(ast, t, self.containing_ftask_refp);
    }
    // V3Dead.cpp:424
    fn visit_modport_var_ref(&mut self, ast: &mut Ast, nodep: NodeId) {
        ast.iterate_children(self, nodep);
        self.check_all(ast, nodep);
        let v = ast.modport_var_ref_data(nodep).varp;
        self.inc_opt(v);
    }
    // V3Dead.cpp:429
    fn visit_ref_d_type(&mut self, ast: &mut Ast, nodep: NodeId) {
        ast.iterate_children(self, nodep);
        self.check_dtype(ast, nodep);
        self.check_all(ast, nodep);
        let d = ast.ref_d_type_data(nodep);
        let (typedefp, cp) = (d.typedefp, d.class_or_packagep);
        assert!(
            !(self.elim_cells && typedefp.is_some()),
            "RefDType should point to data type before typedefs removed"
        );
        self.class_or_package_ref(ast, cp, |a| {
            a.ref_d_type_data_mut(nodep).class_or_packagep = None
        });
    }
    // V3Dead.cpp:443
    fn visit_class_ref_d_type(&mut self, ast: &mut Ast, nodep: NodeId) {
        ast.iterate_children(self, nodep);
        self.check_dtype(ast, nodep);
        self.check_all(ast, nodep);
        let d = ast.class_ref_d_type_data(nodep);
        let (classp, cp) = (d.classp, d.class_or_packagep);
        self.class_or_package_ref(ast, cp, |a| {
            a.class_ref_d_type_data_mut(nodep).class_or_packagep = None
        });
        self.inc_opt(classp);
    }
    // V3Dead.cpp:456
    fn visit_iface_ref_d_type(&mut self, ast: &mut Ast, nodep: NodeId) {
        ast.iterate_children(self, nodep);
        self.check_dtype(ast, nodep);
        self.check_all(ast, nodep);
        let d = ast.iface_ref_d_type_data(nodep);
        let (modportp, cellp, ifacep) = (d.modportp, d.cellp, d.ifacep);
        self.class_or_package_ref(ast, modportp, |a| {
            a.iface_ref_d_type_data_mut(nodep).modportp = None
        });
        // AstIfaceRefDType::ifaceViaCellp (V3AstNodes.cpp:1959)
        let via = match cellp.and_then(|c| ast.cell_data(c).modp) {
            Some(m) => Some(m),
            None => ifacep,
        };
        self.inc_opt(via);
    }
    // V3Dead.cpp:469
    fn visit_node_d_type(&mut self, ast: &mut Ast, nodep: NodeId) {
        let saved = self.cur_dtypep;
        self.cur_dtypep = Some(nodep);
        ast.iterate_children(self, nodep);
        self.check_dtype(ast, nodep);
        self.check_all(ast, nodep);
        self.cur_dtypep = saved;
    }
    // V3Dead.cpp:476
    fn visit_enum_item_ref(&mut self, ast: &mut Ast, nodep: NodeId) {
        ast.iterate_children(self, nodep);
        self.check_all(ast, nodep);
        let cp = ast.enum_item_ref_data(nodep).class_or_packagep;
        self.class_or_package_ref(ast, cp, |a| {
            a.enum_item_ref_data_mut(nodep).class_or_packagep = None
        });
        self.check_all(ast, nodep);
    }
    // V3Dead.cpp:488
    fn visit_member_sel(&mut self, ast: &mut Ast, nodep: NodeId) {
        ast.iterate_children(self, nodep);
        let v = ast.member_sel_data(nodep).varp;
        self.inc_opt(v);
        if let Some(from) = child(ast, nodep, "fromp")
            && let Some(dt) = ast.dtype(from)
        {
            self.inc(dt); // classref
        }
        self.check_all(ast, nodep);
    }
    // V3Dead.cpp:494
    fn visit_struct_sel(&mut self, ast: &mut Ast, nodep: NodeId) {
        ast.iterate_children(self, nodep);
        if let Some(from) = child(ast, nodep, "fromp")
            && let Some(dt) = ast.dtype(from)
        {
            self.inc(dt); // structdtype
        }
        self.check_all(ast, nodep);
    }
    // V3Dead.cpp:499
    fn visit_modport(&mut self, ast: &mut Ast, nodep: NodeId) {
        ast.iterate_children(self, nodep);
        if self.elim_cells && child(ast, nodep, "varsp").is_none() {
            self.deleting(ast, nodep);
            return;
        }
        self.check_all(ast, nodep);
    }
    // V3Dead.cpp:509
    fn visit_foreach_header(&mut self, ast: &mut Ast, nodep: NodeId) {
        // Var under a ForeachHeader means we haven't called V3Width to remove them yet
        let saved = self.foreach_headerp;
        self.foreach_headerp = Some(nodep);
        ast.iterate_children(self, nodep);
        self.check_all(ast, nodep);
        self.foreach_headerp = saved;
    }
    // V3Dead.cpp:516
    fn visit_typedef(&mut self, ast: &mut Ast, nodep: NodeId) {
        ast.iterate_children(self, nodep);
        self.typedefsp.push(nodep);

        // Don't let packages with only public variables disappear
        // Normal modules may disappear, e.g. if they are parameterized then removed
        if ast.typedef_data(nodep).attr_public
            && let Some(m) = self.modp
            && ast.kind(m) == NodeKind::Package
        {
            self.inc(m);
        }
    }
    // V3Dead.cpp:524
    fn visit_var_scope(&mut self, ast: &mut Ast, nodep: NodeId) {
        ast.iterate_children(self, nodep);
        self.check_all(ast, nodep);
        let d = ast.var_scope_data(nodep);
        let (scopep, varp) = (d.scopep, d.varp);
        self.inc_opt(scopep);
        if self.might_elim_var(ast, varp.expect("VarScope without varp")) {
            self.vscsp.push(nodep);
        }
    }
    // V3Dead.cpp:530
    fn visit_var(&mut self, ast: &mut Ast, nodep: NodeId) {
        ast.iterate_children(self, nodep);
        self.check_all(ast, nodep);
        if self.foreach_headerp.is_some() {
            self.inc(nodep);
        }
        // Keep formal arguments
        if self.in_ftask && ast.var_data(nodep).direction.is_any() {
            self.inc(nodep);
            self.u2.set(nodep, 1);
        }
        if self.might_elim_var(ast, nodep) {
            self.varsp.push(Some(nodep));
        } else if let Some(m) = self.modp
            && ast.kind(m) == NodeKind::Package
        {
            self.inc(m);
        }
    }
    // V3Dead.cpp:545
    fn visit_node_assign(&mut self, ast: &mut Ast, nodep: NodeId) {
        // See if simple assignments to variables may be eliminated because
        // that variable is never used.
        // Similar code in V3Life
        let assign_in_assign = self.in_assign; // Might be Assign(..., ExprStmt(Assign), ...)
        {
            let saved_in_assign = self.in_assign;
            let saved_side_effect = self.side_effect;
            self.in_assign = true;
            self.side_effect = is_timing_control(ast, nodep); // Can't remove the delay
            if let Some(rhs) = child(ast, nodep, "rhsp") {
                ast.iterate_and_next(self, rhs);
            }
            self.check_all(ast, nodep);
            // Has to be direct assignment without any EXTRACTing.
            let lhs = child(ast, nodep, "lhsp");
            let varrefp = lhs.filter(|&l| ast.kind(l) == NodeKind::VarRef);
            let vscp = varrefp.and_then(|v| ast.node_var_ref_var_scopep(v));
            if let (Some(varrefp), Some(vscp)) = (varrefp, vscp) {
                if !self.side_effect && self.f_dead_assigns {
                    // For simplicity, we only remove post-scoping
                    self.assign_map.entry(vscp).or_default().push(nodep);
                    self.check_all(ast, varrefp); // Must track reference to dtype()
                    self.check_var_ref(ast, varrefp);
                } else if let Some(l) = lhs {
                    // Track like any other statement
                    ast.iterate_and_next(self, l);
                }
            } else if let Some(l) = lhs {
                ast.iterate_and_next(self, l);
            }
            if let Some(t) = child(ast, nodep, "timingControlp") {
                ast.accept(self, t);
            }
            self.in_assign = saved_in_assign;
            self.side_effect = saved_side_effect;
        }
        if assign_in_assign {
            self.side_effect = true; // Parent assign shouldn't optimize
        }
    }
    // V3Dead.cpp:571
    fn visit_node_f_task(&mut self, ast: &mut Ast, nodep: NodeId) {
        let removable = !(ast.node_ftask_task_public(nodep)
            || ast.node_ftask_dpi_export(nodep)
            || ast.node_ftask_dpi_import(nodep)
            || ast.node_ftask_keep_alive(nodep)
            || ast.node_ftask_is_constructor(nodep)
            || (!self.f_dead_methods && ast.node_ftask_class_method(nodep)));
        self.graph.find_new_removable_vertex(ast, nodep, removable);
        //
        let saved_containing = self.containing_ftask_refp;
        let saved_in_ftask = self.in_ftask;
        self.containing_ftask_refp = nodep;
        self.in_ftask = true;
        ast.iterate_children(self, nodep);
        self.check_all(ast, nodep);
        if ast.node_ftask_is_virtual(nodep) {
            self.graph.func_virtual(ast, nodep);
        }
        if !removable
            && let Some(m) = self.modp
            && !ast.node_module_dead(m)
            && !ast.node_module_verilator_lib(m)
        {
            self.inc(m); // Keep container
        }
        // NodeFTask::classOrPackagep is an operand here (op2), not a pointer, so there is
        // nothing to null out under elimCells (the C++ setter is a no-op on the link).
        if !self.elim_cells
            && let Some(cp) = child(ast, nodep, "classOrPackagep")
        {
            self.inc(cp);
        }
        self.containing_ftask_refp = saved_containing;
        self.in_ftask = saved_in_ftask;
    }

    //-----
    // V3Dead.cpp:598
    fn visit_clocking_item(&mut self, _ast: &mut Ast, _nodep: NodeId) {
        // Prevent V3Dead from deleting clockvars that are seemingly dead before V3AssertPre.
        // Later the vars will be moved to the containing module so if they are actually dead
        // they will still get deleted.
    }
    // V3Dead.cpp:603
    fn visit_node(&mut self, ast: &mut Ast, nodep: NodeId) {
        if !self.side_effect && !is_pure(ast, nodep) {
            self.side_effect = true;
        }
        ast.iterate_children(self, nodep);
        self.check_all(ast, nodep);
    }
}

//######################################################################
// Dead class functions

/// `DeadVisitor{nodep, elimUserVars, elimDTypes, elimScopes, elimCells, elimTasks}`
#[allow(clippy::too_many_arguments)] // mirrors the DeadVisitor constructor
fn dead_visitor(
    ast: &mut Ast,
    netlist: NodeId,
    ctx: &mut Ctx,
    elim_user_vars: bool,
    elim_dtypes: bool,
    elim_scopes: bool,
    elim_cells: bool,
    elim_tasks: bool,
) {
    let mut v = DeadVisitor {
        netlist,
        u1: ast.user_in_use::<1, i32>(),
        u2: ast.user_in_use::<2, i32>(),
        elim_user_vars,
        elim_dtypes,
        elim_cells,
        f_dead_assigns: ctx.opts.fopt("dead-assigns"),
        f_dead_cells: ctx.opts.fopt("dead-cells"),
        f_dead_methods: ctx.opts.fopt("dead-methods"),
        all_public: ctx.opts.flag("public"),
        graph: DeadGraph::new(),
        varsp: Vec::new(),
        dtype_elimsp: Vec::new(),
        dtype_pkgsp: BTreeMap::new(),
        vscsp: Vec::new(),
        scopesp: Vec::new(),
        cellsp: Vec::new(),
        classesp: Vec::new(),
        typedefsp: Vec::new(),
        assign_map: HashMap::new(),
        side_effect: false,
        in_assign: false,
        cur_dtypep: None,
        modp: None,
        foreach_headerp: None,
        containing_ftask_refp: netlist,
        in_ftask: false,
        stat_ftasks_demoted: 0.0,
        stat_ftasks_m_deadified: 0.0,
        stat_ftasks_nm_deadified: 0.0,
        stat_ftasks_virt_deadified: 0.0,
    };
    v.run(ast, elim_scopes, elim_tasks);
    // ~DeadVisitor
    let stats = &mut ctx.diag.stats;
    stats.add_sum(
        "Optimizations, FTasks, virtual-to-nonvirtual demotion",
        v.stat_ftasks_demoted,
    );
    stats.add_sum(
        "Optimizations, FTasks, deadified, methods",
        v.stat_ftasks_m_deadified,
    );
    stats.add_sum(
        "Optimizations, FTasks, deadified, non-methods",
        v.stat_ftasks_nm_deadified,
    );
    stats.add_sum(
        "Optimizations, FTasks, deadified, virtual",
        v.stat_ftasks_virt_deadified,
    );
    drop(v);
    ast.do_deletes();
}

/// `V3Dead::deadifyModules` (V3Dead.cpp:867)
pub fn deadify_modules(ast: &mut Ast, netlist: NodeId, ctx: &mut Ctx) {
    // node, elimUserVars, elimDTypes, elimScopes, elimCells, elimTasks
    dead_visitor(ast, netlist, ctx, false, false, false, false, false);
}

/// `V3Dead::deadifyDTypes` (V3Dead.cpp:875)
pub fn deadify_d_types(ast: &mut Ast, netlist: NodeId, ctx: &mut Ctx) {
    dead_visitor(ast, netlist, ctx, false, true, false, false, true);
}

/// `V3Dead::deadifyDTypesScoped` (V3Dead.cpp:881)
pub fn deadify_d_types_scoped(ast: &mut Ast, netlist: NodeId, ctx: &mut Ctx) {
    dead_visitor(ast, netlist, ctx, false, true, true, false, false);
}

/// `V3Dead::deadifyAll` (V3Dead.cpp:887)
pub fn deadify_all(ast: &mut Ast, netlist: NodeId, ctx: &mut Ctx) {
    dead_visitor(ast, netlist, ctx, true, true, false, true, true);
}

/// `V3Dead::deadifyAllScoped` (V3Dead.cpp:893)
pub fn deadify_all_scoped(ast: &mut Ast, netlist: NodeId, ctx: &mut Ctx) {
    dead_visitor(ast, netlist, ctx, true, true, true, true, true);
}
