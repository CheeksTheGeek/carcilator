// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Port of V3Inline.cpp (Verilator 5.053 rev 1838b6ed0)
//!
//! Module inlining on the scoped netlist: builds the bipartite module/cell instantiation
//! graph, decides which instances to inline, then merges the inlined modules' declarations
//! into the parent module and each inlined `AstScope` into the scope above it.
//!
//! Differences from the C++:
//! * `UINFO`, the `dumpGraphLevel() >= 6/9` dot dumps and the `VL_DEBUG`-only vertex check
//!   are not ported.
//! * `InlineModEitherVertex` is one enum (`IV`); the `as<>()` downcasts are the `mod_*` and
//!   `cell_*` accessors, which panic on the wrong variant.
//! * `AstNode::user4p()` holding the vertex of a module/cell is the pair of `HashMap`s in
//!   [`InlineModGraph`]. The reset after `cloneTree` (V3Inline.cpp:604) is `remove`.
//! * `VNDeleter` is a vector of nodes deleted when `inline_cell` returns.
//! * Gating on `-fno-inline` (`v3Global.opt.fInline()`, Verilator.cpp:353) is the caller's.
//! * Modules containing classes are marked "Contains class" and never inlined, as in C++,
//!   but the class path is untested because the loader does not yet read class designs.

use std::collections::HashMap;

use carc_ast::{Ast, NodeId, NodeKind, VDirection, VPragmaType, VVarType, Visitor};
use carc_util::graph::{Graph, VertexData, VertexId};
use carc_util::{FileLineId, Severity};

use crate::Ctx;
use crate::p3util::{add_child, child, children, exists, pretty_name};

/// V3Inline.cpp:42 `INLINE_MODS_SMALLER`: if a module is smaller than this many nodes it can
/// always be inlined.
const INLINE_MODS_SMALLER: usize = 100;

// ---------------------------------------------------------------------------------------
// Bipartite module instantiation graph containing module and cell vertices (:44-246)
// ---------------------------------------------------------------------------------------

/// V3Inline.cpp:79 `InlineModModuleVertex`
struct ModV {
    modp: NodeId,
    fl: FileLineId,
    label: String,
    /// First reason the module can never be inlined
    no_inline_hard: Option<&'static str>,
    /// First reason not to inline unless forced
    no_inline_soft: Option<&'static str>,
    /// First reason why this module should be inlined
    should_inline: Option<&'static str>,
    /// The size (statement count) of the module
    size: usize,
    /// The size of the module if flattened (`None` while not yet valid)
    flattened_size: Option<usize>,
    /// The number of total instances of this module (`None` while not yet valid)
    instance_count: Option<usize>,
}

/// V3Inline.cpp:174 `InlineModCellVertex`
struct CellV {
    cellp: NodeId,
    fl: FileLineId,
    label: String,
    /// First reason this instance should be inlined
    do_inline: Option<&'static str>,
    /// Whether this cell and below already flattened (avoid O(n^2))
    flatten: bool,
}

/// `InlineModEitherVertex`
enum IV {
    Module(ModV),
    Cell(CellV),
}

impl VertexData for IV {
    fn name(&self) -> String {
        match self {
            IV::Module(m) => m.label.clone(),
            IV::Cell(c) => c.label.clone(),
        }
    }
    fn fileline(&self) -> Option<FileLineId> {
        Some(match self {
            IV::Module(m) => m.fl,
            IV::Cell(c) => c.fl,
        })
    }
    fn dot_shape(&self) -> String {
        match self {
            IV::Module(_) => "box",
            IV::Cell(_) => "ellipse",
        }
        .into()
    }
    fn dot_color(&self) -> String {
        match self {
            IV::Module(m) => {
                if m.no_inline_hard.is_some() {
                    "red"
                } else if m.should_inline.is_some() {
                    "blue"
                } else if m.no_inline_soft.is_some() {
                    "orange"
                } else {
                    "black"
                }
            }
            IV::Cell(c) => {
                if c.do_inline.is_some() {
                    "green"
                } else {
                    "black"
                }
            }
        }
        .into()
    }
}

/// V3Inline.cpp:50 `InlineModGraph`
struct InlineModGraph {
    g: Graph<IV, ()>,
    /// `AstNodeModule::user4p()`
    mod_vtx: HashMap<NodeId, VertexId>,
    /// `AstCell::user4p()`
    cell_vtx: HashMap<NodeId, VertexId>,
}

impl InlineModGraph {
    fn new() -> Self {
        let mut g = Graph::new();
        g.dot_rank_dir = "LR".into();
        InlineModGraph {
            g,
            mod_vtx: HashMap::new(),
            cell_vtx: HashMap::new(),
        }
    }

    fn m(&self, v: VertexId) -> &ModV {
        match self.g.v(v) {
            IV::Module(m) => m,
            IV::Cell(_) => panic!("vertex is not a module vertex"),
        }
    }
    fn m_mut(&mut self, v: VertexId) -> &mut ModV {
        match self.g.v_mut(v) {
            IV::Module(m) => m,
            IV::Cell(_) => panic!("vertex is not a module vertex"),
        }
    }
    fn c(&self, v: VertexId) -> &CellV {
        match self.g.v(v) {
            IV::Cell(c) => c,
            IV::Module(_) => panic!("vertex is not a cell vertex"),
        }
    }
    fn c_mut(&mut self, v: VertexId) -> &mut CellV {
        match self.g.v_mut(v) {
            IV::Cell(c) => c,
            IV::Module(_) => panic!("vertex is not a cell vertex"),
        }
    }
    fn is_cell(&self, v: VertexId) -> bool {
        matches!(self.g.v(v), IV::Cell(_))
    }

    /// V3Inline.cpp:219 `getInlineModModuleVertexp`
    fn get_module_vertex(&mut self, ast: &Ast, modp: NodeId) -> VertexId {
        if let Some(&v) = self.mod_vtx.get(&modp) {
            return v;
        }
        let v = self.g.add_vertex(IV::Module(ModV {
            modp,
            fl: ast.fileline(modp),
            label: format!("{:?} {}", ast.kind(modp), ast.name(modp)),
            no_inline_hard: None,
            no_inline_soft: None,
            should_inline: None,
            size: 0,
            flattened_size: None,
            instance_count: None,
        }));
        self.mod_vtx.insert(modp, v);
        v
    }
    /// V3Inline.cpp:223 `getInlineModCellVertexp`
    fn get_cell_vertex(&mut self, ast: &Ast, cellp: NodeId) -> VertexId {
        if let Some(&v) = self.cell_vtx.get(&cellp) {
            return v;
        }
        let v = self.g.add_vertex(IV::Cell(CellV {
            cellp,
            fl: ast.fileline(cellp),
            label: format!("{:?} {}", ast.kind(cellp), ast.name(cellp)),
            do_inline: None,
            flatten: false,
        }));
        self.cell_vtx.insert(cellp, v);
        v
    }

    /// V3Inline.cpp:228 `addEdge(module, cell)`
    fn add_edge_mod_cell(&mut self, parent: VertexId, cell: VertexId) {
        assert!(
            self.g.in_empty(cell),
            "Cell should have at most one incoming edge"
        );
        self.g.add_edge(parent, cell, 1, false, ());
    }
    /// V3Inline.cpp:232 `addEdge(cell, module)`
    fn add_edge_cell_mod(&mut self, cell: VertexId, submodule: VertexId) {
        assert!(
            self.g.out_empty(cell),
            "Cell should have at most one outgoing edge"
        );
        self.g.add_edge(cell, submodule, 1, false, ());
    }

    /// V3Inline.cpp:196 `InlineModCellVertex::instanceOf`: the module this cell instantiates
    fn instance_of(&self, cell: VertexId) -> VertexId {
        assert!(
            self.g.out_size1(cell),
            "Cell should have exactly one outgoing edge"
        );
        self.g.to(self.g.out_front(cell).unwrap())
    }
    /// V3Inline.cpp:201 `InlineModCellVertex::instanceIn`: the module this cell is in
    fn instance_in(&self, cell: VertexId) -> VertexId {
        assert!(
            self.g.in_size1(cell),
            "Cell should have exactly one incoming edge"
        );
        self.g.from(self.g.in_front(cell).unwrap())
    }

    /// V3Inline.cpp:118 `flattenedSize`: total size of module, with all hierarchy below
    /// flattened
    fn flattened_size(&mut self, v: VertexId) -> usize {
        if let Some(s) = self.m(v).flattened_size {
            return s;
        }
        // m_flattenedSizeValid is set before the recursion
        let size = self.m(v).size;
        self.m_mut(v).flattened_size = Some(size);
        let mut total = size;
        for e1 in self.g.out_edges(v).collect::<Vec<_>>() {
            let cell = self.g.to(e1);
            for e2 in self.g.out_edges(cell).collect::<Vec<_>>() {
                let mv = self.g.to(e2);
                total += self.flattened_size(mv);
            }
        }
        self.m_mut(v).flattened_size = Some(total);
        total
    }

    /// V3Inline.cpp:133 `instanceCount`: total number of instances of this module in the whole
    /// hierarchy of the design
    fn instance_count(&mut self, ast: &Ast, v: VertexId) -> usize {
        if let Some(n) = self.m(v).instance_count {
            return n;
        }
        self.m_mut(v).instance_count = Some(0);
        let mut count = 0;
        for e1 in self.g.in_edges(v).collect::<Vec<_>>() {
            let cell = self.g.from(e1);
            for e2 in self.g.in_edges(cell).collect::<Vec<_>>() {
                let mv = self.g.from(e2);
                count += self.instance_count(ast, mv);
            }
        }
        if count == 0 {
            assert!(
                ast.node_module_level(self.m(v).modp) == 1,
                "non-top level module should have instances"
            );
            count = 1;
        }
        self.m_mut(v).instance_count = Some(count);
        count
    }

    /// V3Inline.cpp:237 `InlineModModuleVertex::setFlatten`: mark every instance below this
    /// module for inlining
    fn set_flatten(&mut self, v: VertexId) {
        for edge in self.g.out_edges(v).collect::<Vec<_>>() {
            let cvtx = self.g.to(edge);
            if self.c(cvtx).flatten {
                continue;
            }
            self.c_mut(cvtx).flatten = true;
            let ivtx = self.instance_of(cvtx);
            if self.m(ivtx).no_inline_hard.is_none() && self.m(ivtx).no_inline_soft.is_none() {
                self.set_do_inline(cvtx, "flatten parent");
            }
            self.set_flatten(ivtx);
        }
    }

    /// V3Inline.cpp:189 `InlineModCellVertex::setDoInline`
    fn set_do_inline(&mut self, cell: VertexId, why: &'static str) {
        let c = self.c_mut(cell);
        if c.do_inline.is_none() {
            c.do_inline = Some(why);
        }
    }
}

impl ModV {
    /// V3Inline.cpp:103 `setNoInlineHard`
    fn set_no_inline_hard(&mut self, why: &'static str) {
        if self.no_inline_hard.is_none() {
            self.no_inline_hard = Some(why);
        }
    }
    /// V3Inline.cpp:107 `setNoInlineSoft`
    fn set_no_inline_soft(&mut self, why: &'static str) {
        if self.no_inline_soft.is_none() {
            self.no_inline_soft = Some(why);
        }
    }
    /// V3Inline.cpp:111 `setShouldInline`
    fn set_should_inline(&mut self, why: &'static str) {
        if self.should_inline.is_none() {
            self.should_inline = Some(why);
        }
    }
}

// ---------------------------------------------------------------------------------------
// Visitor that builds the bipartite module instantiation graph (:248-372)
// ---------------------------------------------------------------------------------------

struct InlineModGraphBuilder<'a> {
    graph: InlineModGraph,
    /// Vertex of module currently being iterated
    mod_vtxp: Option<VertexId>,
    /// The scope of current module measured for size
    sized_scopep: Option<NodeId>,
    ctx: &'a mut Ctx,
    netlist: NodeId,
}

impl InlineModGraphBuilder<'_> {
    fn size_inc(&mut self) {
        if let Some(v) = self.mod_vtxp {
            self.graph.m_mut(v).size += 1;
        }
    }
}

impl Visitor for InlineModGraphBuilder<'_> {
    // V3Inline.cpp:258
    fn visit_node_module(&mut self, ast: &mut Ast, nodep: NodeId) {
        assert!(self.mod_vtxp.is_none(), "Unsupported: Nested modules");

        // Create the module vertex
        let vtxp = self.graph.get_module_vertex(ast, nodep);

        // Check if the module itself is not inlineable

        // TODO: All references are resolved by now, but AstIfaceRefDType::cellp and
        // the AstIntfRef records still name the interface instance, so keep it.
        if ast.kind(nodep) == NodeKind::Iface {
            self.graph.m_mut(vtxp).set_no_inline_hard("Interface");
        }
        // Never inline the constant pool, even if packages become inlineable
        if ast.netlist_data(self.netlist).const_pool_pkgp == Some(nodep) {
            self.graph.m_mut(vtxp).set_no_inline_hard("Constant pool");
        }
        // Never inline packages - TODO: conceptually fine, but why not?
        if ast.kind(nodep) == NodeKind::Package {
            self.graph.m_mut(vtxp).set_no_inline_hard("Package");
        }
        // Never inline the wrapper of a --lib-create library, its instances
        // create the library models at construction (see V3EmitCSyms)
        if ast.node_module_verilator_lib(nodep) {
            self.graph.m_mut(vtxp).set_no_inline_hard("verilatorLib");
        }

        // Don't inline public modules by default
        if ast.node_module_mod_public(nodep) {
            self.graph.m_mut(vtxp).set_no_inline_soft("Public module");
        }

        // Iterate children
        let saved_vtx = self.mod_vtxp;
        let saved_scope = self.sized_scopep;
        self.mod_vtxp = Some(vtxp);
        self.sized_scopep = None;
        ast.iterate_children(self, nodep);
        self.mod_vtxp = saved_vtx;
        self.sized_scopep = saved_scope;
    }

    // V3Inline.cpp:288
    fn visit_class(&mut self, _ast: &mut Ast, _nodep: NodeId) {
        // TODO allow inlining of modules that contain classes
        if let Some(v) = self.mod_vtxp {
            self.graph.m_mut(v).set_no_inline_hard("Contains class");
        }
    }

    // V3Inline.cpp:293
    fn visit_scope(&mut self, ast: &mut Ast, nodep: NodeId) {
        // Every instance of a module holds an identical copy of the module body under
        // its own AstScope, so only measure the size of one of them.
        if self.sized_scopep.is_none() {
            self.sized_scopep = Some(nodep);
        }
        if self.sized_scopep != Some(nodep) {
            return;
        }
        self.size_inc();
        ast.iterate_children(self, nodep);
    }

    // V3Inline.cpp:303 Cells instantiate modules
    fn visit_cell(&mut self, ast: &mut Ast, nodep: NodeId) {
        let mod_vtxp = self.mod_vtxp.expect("Cell should be under a module");

        // Create the cell vertex
        let vtxp = self.graph.get_cell_vertex(ast, nodep);

        // Add containing-module/instantiated-module edges
        self.graph.add_edge_mod_cell(mod_vtxp, vtxp);
        let target = ast.cell_data(nodep).modp.expect("Cell without modp");
        let target = self.graph.get_module_vertex(ast, target);
        self.graph.add_edge_cell_mod(vtxp, target);

        // Iterate children
        ast.iterate_children(self, nodep);
    }

    // V3Inline.cpp:317
    fn visit_pragma(&mut self, ast: &mut Ast, nodep: NodeId) {
        let ty = ast.pragma_data_mut(nodep).prag_type;
        if ty == VPragmaType::INLINE_MODULE {
            match self.mod_vtxp {
                None => self.ctx.diag.emit(
                    Severity::Error,
                    None,
                    ast.fileline(nodep),
                    "Inline pragma not under a module",
                ),
                Some(v) => self
                    .graph
                    .m_mut(v)
                    .set_should_inline("Pragma INLINE_MODULE"),
            }
            let p = ast.unlink_fr_back_nolink(nodep);
            ast.delete_tree(p);
            return;
        }

        if ty == VPragmaType::NO_INLINE_MODULE {
            match self.mod_vtxp {
                None => self.ctx.diag.emit(
                    Severity::Error,
                    None,
                    ast.fileline(nodep),
                    "Inline pragma not under a module",
                ),
                Some(v) => self
                    .graph
                    .m_mut(v)
                    .set_no_inline_soft("Pragma NO_INLINE_MODULE"),
            }
            let p = ast.unlink_fr_back_nolink(nodep);
            ast.delete_tree(p);
            return;
        }

        ast.iterate_children(self, nodep);
    }

    // V3Inline.cpp:342 Base node
    fn visit_node(&mut self, ast: &mut Ast, nodep: NodeId) {
        self.size_inc();
        ast.iterate_children(self, nodep);
    }
}

/// V3Inline.cpp:348 `InlineModGraphBuilder` constructor and `apply`
fn build_graph(ast: &mut Ast, netlist: NodeId, ctx: &mut Ctx) -> InlineModGraph {
    let mut b = InlineModGraphBuilder {
        graph: InlineModGraph::new(),
        mod_vtxp: None,
        sized_scopep: None,
        ctx,
        netlist,
    };
    // Build the module instantiation graph
    ast.accept(&mut b, netlist);
    let mut graph = b.graph;
    // Order vertices (any topological order is fine), can't be cyclic at this point
    graph.g.order();
    // Check that the first vertex is the top level module (everything, including packages,
    // have a corresponding AstCell under the top level at this point).
    let first = graph.g.first_vertex().expect("empty inline graph");
    assert!(
        graph.is_cell(first) || ast.node_module_level(graph.m(first).modp) == 1,
        "First vertex should be top level module"
    );
    assert!(
        !graph.is_cell(first) && ast.node_module_level(graph.m(first).modp) == 1,
        "First vertex should be top level module"
    );
    graph
}

// ---------------------------------------------------------------------------------------
// Module inliner (:374-686)
// ---------------------------------------------------------------------------------------

/// V3Inline.cpp:380 The scopes instantiated directly under each scope (that is parent ->
/// children links)
type ScopeChildren = HashMap<NodeId, Vec<NodeId>>;

/// `VString::dot`: `{a}{dot}{b}`, omitting dot if a or b are empty
fn vstring_dot(a: &str, dot: &str, b: &str) -> String {
    if a.is_empty() {
        b.to_string()
    } else if b.is_empty() {
        a.to_string()
    } else {
        format!("{a}{dot}{b}")
    }
}

/// V3Inline.cpp:383 Record downward links from parent scopes to their child scopes
fn gather_scopes(ast: &Ast, modp: NodeId, kids: &mut ScopeChildren) {
    for nodep in children(ast, modp, "stmtsp") {
        if ast.kind(nodep) == NodeKind::Scope {
            // Note the top scope is held under the AstTopScope, so is not seen here
            let above = ast
                .scope_data(nodep)
                .above_scopep
                .expect("Instance scope should have a scope above");
            kids.entry(above).or_default().push(nodep);
        } else if ast.kind(nodep).is_node_module() {
            // An AstClass holds its scopes under itself
            assert!(
                ast.kind(nodep) == NodeKind::Class,
                "Nested module should be a class"
            );
            gather_scopes(ast, nodep, kids);
        }
    }
}

/// V3Inline.cpp:399 Rename the given scope, and all scopes below it, after the scope named by
/// 'oldPrefix' (the original parent of 'scopep') has been inlined into the scope above it
fn rename_scopes(
    ast: &mut Ast,
    scopep: NodeId,
    old_prefix: &str,
    new_prefix: &str,
    kids: &ScopeChildren,
) {
    let name = ast.scope_data(scopep).name.clone();
    assert!(
        name.starts_with(old_prefix),
        "Scope name should start with the name of the scope above it"
    );
    ast.scope_data_mut(scopep).name = format!("{new_prefix}{}", &name[old_prefix.len()..]);
    let Some(list) = kids.get(&scopep) else {
        return;
    };
    for &childp in list {
        rename_scopes(ast, childp, old_prefix, new_prefix, kids);
    }
}

/// All nodes at or below `root` for which `pick` is true (`AstNode::foreach`).
fn collect(ast: &Ast, root: NodeId, pick: &dyn Fn(&Ast, NodeId) -> bool) -> Vec<NodeId> {
    let mut out = Vec::new();
    exists(ast, root, &mut |a, n| {
        if pick(a, n) {
            out.push(n);
        }
        false
    });
    out
}

/// V3Inline.cpp:411 Merge the given scope (instance) of the inlined cell into the scope above it
fn inline_scope(
    ast: &mut Ast,
    ctx: &Ctx,
    scopep: NodeId,
    cellp: NodeId,
    prefix: &str,
    kids: &mut ScopeChildren,
    user3: &carc_ast::UserGuard<3, Option<NodeId>>,
) {
    let parent_scopep = ast
        .scope_data(scopep)
        .above_scopep
        .expect("Inlined scope should have a scope above");
    let cell_is_trace = ast.cell_data(cellp).trace;

    // Move the variables of the inlined scope into the scope above
    for vscp in children(ast, scopep, "varsp") {
        // Note V3Scope attaches variables of non-virtual interface references to the
        // scope of the interface instance, so only update if it is this scope
        if ast.var_scope_data(vscp).scopep == Some(scopep) {
            ast.var_scope_data_mut(vscp).scopep = Some(parent_scopep);
        }
        // If the module was cloned, point to the cloned variable
        let varp = ast.var_scope_data(vscp).varp.expect("VarScope without var");
        if let Some(new_varp) = user3.get(varp) {
            ast.var_scope_data_mut(vscp).varp = Some(new_varp);
            ast.dtype_from(vscp, new_varp);
        }
        if !cell_is_trace {
            ast.var_scope_data_mut(vscp).trace = false;
        }
        let u = ast.unlink_fr_back_nolink(vscp);
        add_child(ast, parent_scopep, "varsp", u);
    }

    // Move the logic of the inlined scope into the scope above
    for nodep in children(ast, scopep, "blocksp") {
        let nodep = ast.unlink_fr_back_nolink(nodep);
        if ast.kind(nodep).is_node_f_task() {
            let n = format!("{prefix}{}", ast.name(nodep));
            ast.set_name(nodep, n);
        }
        // If the module was cloned, point coverage increments to the cloned declarations
        if ctx.opts.flag("coverage") {
            for incp in collect(ast, nodep, &|a, n| a.kind(n) == NodeKind::CoverInc) {
                let declp = ast
                    .cover_inc_data(incp)
                    .declp
                    .expect("CoverInc without decl");
                if ast.node_cover_decl_per_instance(declp) {
                    // Not cloned, fix up the path here, as only this scope refers to it
                    if !ast.cover_inc_data(incp).is_duplicate {
                        let hier = vstring_dot(
                            &pretty_name(ast.name(cellp)),
                            ".",
                            ast.node_cover_decl_hier(declp),
                        );
                        ast.set_node_cover_decl_hier(declp, hier);
                    }
                    continue;
                }
                if let Some(new_declp) = user3.get(declp) {
                    ast.cover_inc_data_mut(incp).declp = Some(new_declp);
                }
            }
        }
        add_child(ast, parent_scopep, "blocksp", nodep);
    }

    // Move the inline records of the inlined scope into the scope above
    for nodep in children(ast, scopep, "inlinesp") {
        let cisp = ast.unlink_fr_back_nolink(nodep);
        let n = format!("{prefix}{}", ast.name(cisp));
        ast.set_name(cisp, n);
        add_child(ast, parent_scopep, "inlinesp", cisp);
    }
    // ... and add one for the instance we are inlining now
    if ctx.opts.flag("vpi") {
        let fl = ast.fileline(cellp);
        let cisp = ast.new_node(NodeKind::CellInlineScope, fl);
        let target = ast.cell_data(cellp).modp.expect("Cell without modp");
        let orig = ast.node_module_orig_name(target).to_string();
        let name = ast.name(cellp).to_string();
        let d = ast.cell_inline_scope_data_mut(cisp);
        d.name = name;
        d.orig_mod_name = orig;
        add_child(ast, parent_scopep, "inlinesp", cisp);
    }

    // Reparent and rename the scopes instantiated under the inlined scope
    let scope_name = ast.scope_data(scopep).name.clone();
    let old_prefix = format!("{scope_name}.");
    let new_prefix = format!("{scope_name}__DOT__");
    let child_scopeps = kids.remove(&scopep).unwrap_or_default();
    for &child_scopep in &child_scopeps {
        // A class scope would hang off the scope of the module declaring it, but modules
        // containing classes are never inlined
        let cmod = ast
            .scope_data(child_scopep)
            .modp
            .expect("Scope without modp");
        assert!(
            ast.kind(cmod) != NodeKind::Class,
            "Inlined scope should not contain a class scope"
        );
        let above_cell = ast
            .scope_data(child_scopep)
            .above_cellp
            .expect("Scope without cell above");
        if let Some(new_cellp) = user3.get(above_cell) {
            // If the module was cloned, point to the cloned cell
            ast.scope_data_mut(child_scopep).above_cellp = Some(new_cellp);
        }
        ast.scope_data_mut(child_scopep).above_scopep = Some(parent_scopep);
        rename_scopes(ast, child_scopep, &old_prefix, &new_prefix, kids);
    }
    // Children of the inlined scope are now children of the scope above. Note this must
    // come after the erase above, as inserting into 'children' can invalidate 'it'.
    let parent_childps = kids.entry(parent_scopep).or_default();
    parent_childps.retain(|&s| s != scopep);
    parent_childps.extend(child_scopeps);

    assert!(
        child(ast, scopep, "varsp").is_none()
            && child(ast, scopep, "blocksp").is_none()
            && child(ast, scopep, "inlinesp").is_none(),
        "Inlined scope should be empty"
    );
}

/// V3Inline.cpp:507 Inline 'cellp' into 'modp'. 'last' indicates this is the last instance of
/// the inlined module
fn inline_cell(
    ast: &mut Ast,
    ctx: &Ctx,
    modp: NodeId,
    cellp: NodeId,
    last: bool,
    graph: &mut InlineModGraph,
    kids: &mut ScopeChildren,
) {
    // NODE STATE
    //  AstNode::user3p()  -> AstNode*. The clone of this module level declaration
    let mut user3 = ast.user_in_use::<3, Option<NodeId>>();

    // VNDeleter
    let mut deleter: Vec<NodeId> = Vec::new();
    let cell_unlinked = ast.unlink_fr_back_nolink(cellp);
    deleter.push(cell_unlinked);

    let sub_modp = ast.cell_data(cellp).modp.expect("Cell without modp"); // The module being inlined

    // Unlink all scopes of the instantiated module, so they are not cloned with it
    let mut inline_scopeps: Vec<NodeId> = Vec::new(); // Scopes under 'cellp'
    let mut other_scopeps: Vec<NodeId> = Vec::new(); // Scopes under some other instance
    for nodep in children(ast, sub_modp, "stmtsp") {
        if ast.kind(nodep) != NodeKind::Scope {
            continue;
        }
        let scopep = ast.unlink_fr_back_nolink(nodep);
        if ast.scope_data(scopep).above_cellp == Some(cellp) {
            inline_scopeps.push(scopep);
            deleter.push(scopep);
        } else {
            other_scopeps.push(scopep);
        }
    }

    // Important: If this is the last cell, then don't clone the instantiated module but
    // inline the original directly (V3Inline.cpp:538-546).

    // The module we will yank the declarations out of and put into 'modp'
    let inlinedp;
    if last {
        inlinedp = ast.unlink_fr_back_nolink(sub_modp);
        // This is the only instantiation, so all scopes are being inlined
        assert!(
            other_scopeps.is_empty(),
            "Last instance, but has other scopes"
        );
    } else {
        inlinedp = ast.clone_tree(sub_modp, false);
        // Compute map from the original module items to their clones
        let a = children(ast, sub_modp, "stmtsp");
        let b = children(ast, inlinedp, "stmtsp");
        assert!(a.len() == b.len(), "Clone has different number of children");
        for (&ap, &bp) in a.iter().zip(b.iter()) {
            user3.set(ap, Some(bp));
        }
        // Per instance coverage declarations must not be duplicated, drop the clones
        if ctx.opts.flag("coverage-fsm") {
            for nodep in children(ast, inlinedp, "stmtsp") {
                if matches!(
                    ast.kind(nodep),
                    NodeKind::CoverOtherDecl | NodeKind::CoverToggleDecl
                ) && ast.node_cover_decl_per_instance(nodep)
                {
                    let u = ast.unlink_fr_back_nolink(nodep);
                    deleter.push(u);
                }
            }
        }
        // Put back the scopes of the instances we are not inlining this time
        for &scopep in &other_scopeps {
            add_child(ast, sub_modp, "stmtsp", scopep);
        }
    }
    deleter.push(inlinedp);

    // Prefix for renaming inlined declarations
    let prefix = format!("{}__DOT__", ast.name(cellp));
    let cell_is_trace = ast.cell_data(cellp).trace;

    // Move the `systemc_* blocks of the inlined module into 'modp'
    if let Some(sectionsp) = child(ast, inlinedp, "scSectionsp") {
        let l = ast.unlink_fr_back_with_next(sectionsp);
        add_child(ast, modp, "scSectionsp", l);
    }

    // Move the module level declarations of the inlined module into 'modp'
    let m_vtxp = graph.get_module_vertex(ast, modp);
    for nodep in children(ast, inlinedp, "stmtsp") {
        let nodep = ast.unlink_fr_back_nolink(nodep);
        assert!(
            ast.kind(nodep) != NodeKind::Class,
            "Module containing a class should not be inlined"
        );
        match ast.kind(nodep) {
            NodeKind::Var => {
                let n = format!("{prefix}{}", ast.name(nodep));
                ast.set_name(nodep, n);
                // Variable is now local to 'modp', rename to avoid conflicts and clear I/O bits
                let d = ast.var_data_mut(nodep);
                if d.direction == VDirection::INOUT && d.var_type == VVarType::WIRE {
                    d.var_type = VVarType::TRIWIRE;
                }
                d.direction = VDirection::NONE;
                if !cell_is_trace {
                    d.trace = false;
                }
            }
            NodeKind::Cell => {
                let n = format!("{prefix}{}", ast.name(nodep));
                ast.set_name(nodep, n);
                // Need to update graph. Note the vertex of the original cell was either
                // deleted (if 'last'), or user4p is a copy made by cloneTree, so reset it.
                graph.cell_vtx.remove(&nodep);
                let vtxp = graph.get_cell_vertex(ast, nodep);
                graph.add_edge_mod_cell(m_vtxp, vtxp);
                let target = ast.cell_data(nodep).modp.expect("Cell without modp");
                let target = graph.get_module_vertex(ast, target);
                graph.add_edge_cell_mod(vtxp, target);
            }
            NodeKind::Typedef => {
                let n = format!("{prefix}{}", ast.name(nodep));
                ast.set_name(nodep, n);
            }
            NodeKind::CoverOtherDecl | NodeKind::CoverToggleDecl => {
                // Fix path in coverage statements. Per instance ones are fixed in inlineScope.
                if !ast.node_cover_decl_per_instance(nodep) {
                    let hier = vstring_dot(
                        &pretty_name(ast.name(cellp)),
                        ".",
                        ast.node_cover_decl_hier(nodep),
                    );
                    ast.set_node_cover_decl_hier(nodep, hier);
                }
            }
            _ => {}
        }
        add_child(ast, modp, "stmtsp", nodep);
    }

    // Merge each scope (instance) of the inlined cell into the scope above it
    for &scopep in &inline_scopeps {
        inline_scope(ast, ctx, scopep, cellp, &prefix, kids, &user3);
    }

    drop(user3);
    for n in deleter {
        ast.delete_tree(n);
    }
}

/// V3Inline.cpp:624 Apply all inlining decisions
fn process(ast: &mut Ast, netlist: NodeId, ctx: &mut Ctx, graph: &mut InlineModGraph) {
    // Number of inlined instances, for statistics
    let mut n_inlined = 0.0_f64;

    // Record the scope hierarchy - we need the downward links
    let mut kids = ScopeChildren::new();
    for modp in children(ast, netlist, "modulesp") {
        gather_scopes(ast, modp, &mut kids);
    }

    // Gather all cells that need to be inlined (this is in topological order)
    let mut cvtxps: Vec<VertexId> = Vec::new();
    for vtx in graph.g.vertex_ids() {
        if !graph.is_cell(vtx) {
            continue;
        }
        if graph.c(vtx).do_inline.is_none() {
            continue;
        }
        cvtxps.push(vtx);
    }

    // Inline cells bottom up (leaves into roots)
    for &cvtxp in cvtxps.iter().rev() {
        // Pick up parts before deleting
        let m_vtx = graph.instance_in(cvtxp);
        let ivtxp = graph.instance_of(cvtxp);
        let cellp = graph.c(cvtxp).cellp;
        let last = graph.g.in_size1(ivtxp);
        assert!(
            graph.m(ivtxp).no_inline_hard.is_none(),
            "Should not be inlining if not possible"
        );

        // Update
        n_inlined += 1.0;
        let isz = graph.m(ivtxp).size;
        graph.m_mut(m_vtx).size += isz; // For debug dump only

        // Delete the cell we are inlining
        graph.cell_vtx.remove(&cellp);
        graph.g.unlink_delete_vertex(cvtxp);
        // Delete the module we are inlining if this is the last instance
        if last {
            while !graph.g.out_empty(ivtxp) {
                let tvtxp = graph.g.to(graph.g.out_front(ivtxp).unwrap());
                // Bottom up ordering ensures this
                assert!(
                    graph.c(tvtxp).do_inline.is_none(),
                    "Should have been inlined"
                );
                let tcell = graph.c(tvtxp).cellp;
                graph.cell_vtx.remove(&tcell);
                graph.g.unlink_delete_vertex(tvtxp);
            }
            let imod = graph.m(ivtxp).modp;
            graph.mod_vtx.remove(&imod);
            graph.g.unlink_delete_vertex(ivtxp);
        }

        // Do it
        let modp = graph.m(m_vtx).modp;
        inline_cell(ast, ctx, modp, cellp, last, graph, &mut kids);
    }

    // Restore varp() == varScopep()->varp() on all references, as cloning modules for
    // inlining repointed some AstVarScopes. Hierarchical references can be anywhere.
    for refp in collect(ast, netlist, &|a, n| {
        matches!(a.kind(n), NodeKind::VarRef | NodeKind::VarXRef)
    }) {
        if let Some(vscp) = ast.node_var_ref_var_scopep(refp) {
            let vp = ast.var_scope_data(vscp).varp;
            if ast.node_var_ref_varp(refp) != vp {
                ast.set_node_var_ref_varp(refp, vp);
            }
        }
    }

    ctx.diag
        .stats
        .add_sum("Optimizations, Inlined instances", n_inlined);
}

// ---------------------------------------------------------------------------------------
// V3Inline class functions (:688)
// ---------------------------------------------------------------------------------------

/// V3Inline.cpp:691 `V3Inline::inlineAll`
pub fn inline_all(ast: &mut Ast, netlist: NodeId, ctx: &mut Ctx) {
    // Build the bipartite module instantiation graph
    let mut graph = build_graph(ast, netlist, ctx);

    // Decide which instances to inline
    let first = graph.g.first_vertex().unwrap();
    let design_size = graph.flattened_size(first);
    let inline_mult = ctx.opts.int("inline-mult");
    for vtx in graph.g.vertex_ids() {
        if !graph.is_cell(vtx) {
            let mvtxp = vtx;
            // If this module is less than 10% of the design, flatten this module
            if graph.flattened_size(mvtxp) * 10 < design_size {
                graph.set_flatten(mvtxp);
            }
            // Don't inline if can't inline
            if graph.m(mvtxp).no_inline_hard.is_some() {
                continue;
            }
            // Don't inline if soft off
            if graph.m(mvtxp).no_inline_soft.is_some() {
                continue;
            }
            // If all instances of this module combined are less than 20% of the design, inline all
            let total_size = graph.flattened_size(mvtxp) * graph.instance_count(ast, mvtxp);
            if total_size * 5 < design_size {
                for edge in graph.g.in_edges(mvtxp).collect::<Vec<_>>() {
                    let cvtxp = graph.g.from(edge);
                    graph.set_do_inline(cvtxp, "< 20% of design");
                }
            }
            // No more decisions based on module vertex
            continue;
        }

        // The instantiation
        let cvtx = vtx;
        // The module instantiated by this cell
        let mvtx = graph.instance_of(cvtx);

        // Don't inline if can't inline, duh!
        if graph.m(mvtx).no_inline_hard.is_some() {
            continue;
        }

        // If it should be inlined, inlined it
        if graph.m(mvtx).should_inline.is_some() {
            graph.set_do_inline(cvtx, "should inline");
        }
        // If --flatten, inline it
        if ctx.opts.flag("flatten") {
            graph.set_do_inline(cvtx, "--flatten");
        }

        // Don't inline for other reasons if soft off
        if graph.m(mvtx).no_inline_soft.is_some() {
            continue;
        }

        // If instatiated in exactly one static site, inline it
        if graph.g.in_size1(mvtx) {
            graph.set_do_inline(cvtx, "Single static instance");
        }
        // If small, inline it
        if graph.m(mvtx).size < INLINE_MODS_SMALLER {
            graph.set_do_inline(cvtx, "Small");
        }
        // If inlineMult is 0, inline it
        if inline_mult < 1 {
            graph.set_do_inline(cvtx, "inlineMult < 1");
        }
        // If it would yield less than the given number of ops, inline it
        let inlined_size = graph.g.in_size(mvtx) * graph.m(mvtx).size;
        let limit = inline_mult as usize;
        if inlined_size < limit {
            graph.set_do_inline(cvtx, "inlinedSize < inlineMult");
        }
    }

    // Inline the modules we decided to inline
    process(ast, netlist, ctx, &mut graph);
}
