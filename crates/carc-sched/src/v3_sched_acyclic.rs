// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Port of V3SchedAcyclic.cpp (Verilator 5.053 rev 1838b6ed0)
//!
//! Combinational loops are broken by the introduction of instances of the 'hybrid' logic.
//! Hybrid logic is like combinational logic, but also has explicit sensitivities. Any
//! explicit sensitivity of hybrid logic suppresses the implicit sensitivity of the logic on
//! the same variable. This enables us to cut combinational logic loops and perform ordering
//! as if the logic is acyclic.
//!
//! To achieve this we build a dependency graph of all combinational logic in the design,
//! and then break all combinational cycles by converting all combinational logic that
//! consumes a variable driven via a 'back-edge' into hybrid logic. Variables driven via a
//! back-edge in the dependency graph are marked, and all combinational logic that depends on
//! such variables is converted into hybrid logic, with the back-edge driven variables listed
//! as explicit 'changed' sensitivities.
//!
//! Deviations: `dumpSccs` / `dumpDotFilePrefixed` debug dumps and the `unoptflat` dot-file
//! subgraph are not ported (debug-only output). `FileLine::modifyWarnOff` is per FileLine in
//! C++; the Rust diagnostics have no per-location warning state, so it is tracked here by
//! the location string.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use carc_ast::{Ast, NodeId, NodeKind, VAccess, VAlwaysKwd, VEdgeType};
use carc_passes::Ctx;
use carc_util::FileLineId;
use carc_util::code::Code;
use carc_util::error::{Severity, WARN_ADDITIONAL_INFO, WARN_MORE};
use carc_util::graph::stable_sort::stable_sort_by;
use carc_util::graph::{EdgeData, Graph, VertexData, VertexId};

use crate::astutil as au;
use crate::netlist_ext::top_scope;
use crate::sched_h::{LogicByScope, has_combo, has_initial};
use crate::v3_sched_util::{VarScopeSet, collect_force_read_edge_ignores};

// ##############################################################################
//  Data structures (graph types)

enum AcKind {
    /// `SchedAcyclicLogicVertex`
    Logic {
        /// The logic node this vertex represents
        logicp: NodeId,
        /// The enclosing AstScope of the logic node
        scopep: NodeId,
    },
    /// `SchedAcyclicVarVertex`
    Var {
        /// The AstVarScope this vertex represents
        vscp: NodeId,
    },
}

struct AcVertex {
    kind: AcKind,
    /// Text returned by `Graph::loopsVertexCb` for this vertex (needs AST and FileLine
    /// access, so it is computed when the vertex is built).
    loop_text: String,
    name: String,
}

impl VertexData for AcVertex {
    fn name(&self) -> String {
        self.name.clone()
    }
    fn dot_shape(&self) -> String {
        match self.kind {
            AcKind::Logic { .. } => "rectangle2".into(),
            AcKind::Var { .. } => "ellipse".into(),
        }
    }
    fn dot_color(&self) -> String {
        match self.kind {
            AcKind::Logic { .. } => "black".into(),
            AcKind::Var { .. } => "blue".into(),
        }
    }
}

struct AcEdge;
impl EdgeData for AcEdge {}

type AcGraph = Graph<AcVertex, AcEdge>;

fn new_graph() -> AcGraph {
    let mut g = AcGraph::new();
    // V3SchedAcyclic.cpp:80 `Graph::loopsVertexCb`
    g.loops_vertex_cb = Some(Rc::new(|g: &AcGraph, v: VertexId| g.v(v).loop_text.clone()));
    g
}

// ##############################################################################
// Algorithm implementation

/// `AstVarScope::name()` (V3AstNodeOther.h:2810): `scopep()->name() + "->" + varp()->name()`.
fn vscp_name(ast: &Ast, vscp: NodeId) -> String {
    let d = ast.var_scope_data(vscp);
    format!(
        "{}->{}",
        ast.scope_data(d.scopep.expect("scopep")).name,
        ast.name(d.varp.expect("varp"))
    )
}

/// V3SchedAcyclic.cpp:117 `buildGraph`
fn build_graph(ast: &Ast, ctx: &Ctx, lbs: &LogicByScope) -> AcGraph {
    let mut graphp = new_graph();

    // AstVarScope::user1() -> VarVertx
    let mut var_vertices: HashMap<NodeId, VertexId> = HashMap::new();
    let mut get_var_vertex = |graphp: &mut AcGraph, vscp: NodeId| -> VertexId {
        *var_vertices.entry(vscp).or_insert_with(|| {
            let fl = ast.fileline(vscp);
            graphp.add_vertex(AcVertex {
                kind: AcKind::Var { vscp },
                loop_text: format!(
                    "{}     Example path: {}\n",
                    ctx.diag.files.warn_other(fl),
                    au::pretty_name(&vscp_name(ast, vscp))
                ),
                name: vscp_name(ast, vscp),
            })
        })
    };

    for entry in lbs.iter() {
        let scopep = entry.scopep;
        let activep = entry.activep;
        assert!(
            has_combo(ast, ast.active_data(activep).sentreep.expect("sentreep")),
            "Not combinational logic"
        );
        for nodep in ast.op_list(activep, 2) {
            // Can safely ignore Postponed as we generate them all
            if ast.kind(nodep) == NodeKind::AlwaysPostponed {
                continue;
            }

            let fl = ast.fileline(nodep);
            let mut logic_name = format!("{:?}", ast.kind(nodep)).to_uppercase();
            if ast.kind(nodep) == NodeKind::Always
                && ast.always_data(nodep).keyword == VAlwaysKwd::CONT_ASSIGN
            {
                logic_name = "ASSIGNW".into(); // Keep using historical name until we have better
            }
            let lvtxp = graphp.add_vertex(AcVertex {
                kind: AcKind::Logic {
                    logicp: nodep,
                    scopep,
                },
                loop_text: format!(
                    "{}     Example path: {}\n",
                    ctx.diag.files.warn_other(fl),
                    logic_name
                ),
                name: ctx.diag.files.ascii(fl),
            });
            // VNUser2InUse / VNUser3InUse (fresh per logic node)
            let mut user2: HashSet<NodeId> = HashSet::new();
            let mut user3: HashSet<NodeId> = HashSet::new();

            let mut force_read_edge_ignores = VarScopeSet::new();
            collect_force_read_edge_ignores(ast, nodep, &mut force_read_edge_ignores);

            let mut refs = Vec::new();
            au::foreach(ast, nodep, &mut |n| {
                if ast.kind(n) == NodeKind::VarRef {
                    refs.push(n);
                }
            });
            for refp in refs {
                let d = ast.var_ref_data(refp);
                let vscp = d.var_scopep.expect("varScopep");
                let vvtxp = get_var_vertex(&mut graphp, vscp);
                // We want to cut the narrowest signals
                let weight = ast.width(vscp) / 8 + 1;
                // If written, add logic -> var edge
                if d.access.is_write_or_rw()
                    && !ast.var_data(d.varp.expect("varp")).ignore_sched_write
                    && user2.insert(vscp)
                {
                    graphp.add_edge(lvtxp, vvtxp, weight, true, AcEdge);
                }
                // If read, add var -> logic edge
                // Note: Use same heuristic as ordering does to ignore written variables
                // TODO: Use live variable analysis.
                if d.access.is_read_or_rw()
                    && user3.insert(vscp)
                    && !user2.contains(&vscp)
                    && !force_read_edge_ignores.contains(&vscp)
                {
                    graphp.add_edge(vvtxp, lvtxp, weight, true, AcEdge);
                }
            }
        }
    }

    graphp
}

/// V3SchedAcyclic.cpp:179 `removeNonCyclic`
fn remove_non_cyclic(graphp: &mut AcGraph) {
    // Work queue
    let mut queue: Vec<VertexId> = Vec::new();

    fn enqueue(graphp: &mut AcGraph, queue: &mut Vec<VertexId>, vtxp: VertexId) {
        if graphp.user(vtxp) != 0 {
            return; // Already in queue
        }
        graphp.set_user(vtxp, 1);
        queue.push(vtxp);
    }

    // Start with vertices with no inputs or outputs
    for vtx in graphp.vertex_ids() {
        if graphp.in_empty(vtx) || graphp.out_empty(vtx) {
            enqueue(graphp, &mut queue, vtx);
        }
    }

    // Iterate while we still have candidates
    while let Some(vtxp) = queue.pop() {
        graphp.set_user(vtxp, 0); // No longer in queue

        if graphp.in_empty(vtxp) {
            // Enqueue children for consideration, remove out edges, and delete this vertex
            let outs: Vec<_> = graphp.out_edges(vtxp).collect();
            for edgep in outs {
                let top = graphp.to(edgep);
                enqueue(graphp, &mut queue, top);
                graphp.unlink_delete_edge(edgep);
            }
            graphp.unlink_delete_vertex(vtxp);
        } else if graphp.out_empty(vtxp) {
            // Enqueue parents for consideration, remove in edges, and delete this vertex
            let ins: Vec<_> = graphp.in_edges(vtxp).collect();
            for edgep in ins {
                let fromp = graphp.from(edgep);
                enqueue(graphp, &mut queue, fromp);
                graphp.unlink_delete_edge(edgep);
            }
            graphp.unlink_delete_vertex(vtxp);
        }
    }
}

/// V3SchedAcyclic.cpp:220 `isCut`: has this VarVertex been cut? (any edges in or out has
/// been cut)
fn is_cut(graphp: &AcGraph, vtxp: VertexId) -> bool {
    graphp.in_edges(vtxp).any(|e| graphp.weight(e) == 0)
        || graphp.out_edges(vtxp).any(|e| graphp.weight(e) == 0)
}

/// V3SchedAcyclic.cpp:230 `findCutVertices`
fn find_cut_vertices(ast: &Ast, ctx: &mut Ctx, graphp: &AcGraph) -> Vec<VertexId> {
    // List of cut vertices being computed here
    let mut result: Vec<VertexId> = Vec::new();
    // AstVarScope::user1 -> bool: already added to result
    let mut added: HashSet<NodeId> = HashSet::new();
    let _ = ast;

    // Statistics
    let mut n_cyclic_vtxs = 0usize; // Number of vertices that are part of an SCC (cycle)
    let mut n_cyclic_vars = 0usize; // Number of variables that are part of an SCC (cycle)
    let mut sccs: HashSet<u32> = HashSet::new(); // Unique SCC colors

    for vtx in graphp.vertex_ids() {
        if graphp.color(vtx) == 0 {
            continue; // Not part of an SCC (cycle), can ignore
        }
        n_cyclic_vtxs += 1;
        if let AcKind::Var { vscp } = graphp.v(vtx).kind {
            n_cyclic_vars += 1;
            if added.insert(vscp) && is_cut(graphp, vtx) {
                result.push(vtx);
            }
        }
        // Don't bother counting if not dumping statistics
        if ctx.opts.flag("stats") {
            sccs.insert(graphp.color(vtx));
        }
    }

    let stats = &mut ctx.diag.stats;
    stats.add_sum("Scheduling, Cycles, cyclic variables", n_cyclic_vars as f64);
    stats.add_sum(
        "Scheduling, Cycles, cyclic logic blocks",
        (n_cyclic_vtxs - n_cyclic_vars) as f64,
    );
    stats.add_sum("Scheduling, Cycles, unique SCCs", sccs.len() as f64);
    stats.add_sum("Scheduling, Cycles, cut variables", result.len() as f64);

    result
}

/// V3SchedAcyclic.cpp:259 `resetEdgeWeights`
fn reset_edge_weights(graphp: &mut AcGraph, cut_vertices: &[VertexId]) {
    for &vvtxp in cut_vertices {
        let ins: Vec<_> = graphp.in_edges(vvtxp).collect();
        for e in ins {
            graphp.set_weight(e, 1);
        }
        let outs: Vec<_> = graphp.out_edges(vvtxp).collect();
        for e in outs {
            graphp.set_weight(e, 1);
        }
    }
}

/// A VarVertex together with its fanout
type Candidate = (VertexId, u32);

/// V3SchedAcyclic.cpp:270 `gatherSCCCandidates`: gather all splitting candidates that are in
/// the same SCC as the given vertex
fn gather_scc_candidates(
    ast: &Ast,
    graphp: &mut AcGraph,
    vtxp: VertexId,
    done_vars: &mut HashSet<NodeId>,
    candidates: &mut Vec<Candidate>,
) {
    if graphp.user(vtxp) != 0 {
        return; // Already done
    }
    graphp.set_user(vtxp, 1);

    if let AcKind::Var { vscp } = graphp.v(vtxp).kind {
        let varp = ast.var_scope_data(vscp).varp.expect("varp");
        let name = au::pretty_name(ast.name(varp));
        if done_vars.insert(varp) // Only consider each AstVar once
            && ast.width(varp) != 1 // Ignore 1-bit signals (they cannot be split further)
            && !name.contains("__Vdly") // Ignore internal signals
            && !name.contains("__Vcell")
        {
            // Also compute the fanout of this vertex
            let fanout = graphp.out_edges(vtxp).count() as u32;
            candidates.push((vtxp, fanout));
        }
    }

    // Iterate through all the vertices within the same strongly connected component (same color)
    let outs: Vec<VertexId> = graphp.out_edges(vtxp).map(|e| graphp.to(e)).collect();
    for top in outs {
        if graphp.color(top) == graphp.color(vtxp) {
            gather_scc_candidates(ast, graphp, top, done_vars, candidates);
        }
    }
    let ins: Vec<VertexId> = graphp.in_edges(vtxp).map(|e| graphp.from(e)).collect();
    for fromp in ins {
        if graphp.color(fromp) == graphp.color(vtxp) {
            gather_scc_candidates(ast, graphp, fromp, done_vars, candidates);
        }
    }
}

/// `AstVar::cannotSplitKindReason` (V3AstNodes.cpp:4374): is the variable unsplittable?
fn cannot_split_kind_reason(ast: &Ast, varp: NodeId) -> bool {
    let d = ast.var_data(varp);
    let is_sig_public = d.sig_public || d.sig_user_rd_public || d.sig_user_rw_public;
    (!d.is_signal() && !d.is_temp())
        || d.is_const
        || d.primary_io
        || (d.func_local && d.is_io())
        || d.is_ref()
        || is_sig_public
        || d.is_forceable
        || d.is_forced_by_code
        || d.is_read_by_dpi
        || d.is_written_by_dpi
        || ast.op(varp, 2).is_some()
}

/// V3SchedAcyclic.cpp:299 `reportLoopVars`
fn report_loop_vars(ast: &Ast, ctx: &mut Ctx, graphp: &mut AcGraph, vvtxp: VertexId) -> String {
    let mut ss = String::new();
    // Vector of variables in UNOPTFLAT loop that are candidates for splitting.
    let mut candidates: Vec<Candidate> = Vec::new();
    {
        // AstNode::user3 is used to mark if we have done a particular variable.
        // V3GraphVertex::user is used to mark if we have seen this vertex before.
        let mut done_vars: HashSet<NodeId> = HashSet::new();
        graphp.user_clear_vertices();
        gather_scc_candidates(ast, graphp, vvtxp, &mut done_vars, &mut candidates);
        graphp.user_clear_vertices();
    }

    // Possible we only have candidates the user cannot do anything about, so don't bother them.
    if candidates.is_empty() {
        return String::new();
    }

    let varp_of = |graphp: &AcGraph, c: &Candidate| -> NodeId {
        match graphp.v(c.0).kind {
            AcKind::Var { vscp } => ast.var_scope_data(vscp).varp.expect("varp"),
            AcKind::Logic { .. } => unreachable!("candidates are var vertices"),
        }
    };

    // There may be a very large number of candidates, so only report up to 10 of the "most
    // important" signals.
    let mut splittable = 0u32;
    let mut report_first10 = |candidates: &mut Vec<Candidate>,
                              less: &dyn Fn(&AcGraph, &Candidate, &Candidate) -> bool|
     -> String {
        stable_sort_by(candidates, |a, b| less(graphp, a, b));
        let mut ss2 = String::new();
        for candidate in candidates.iter().take(10) {
            let varp = varp_of(graphp, candidate);
            ss2 += &format!(
                "{WARN_MORE}    {} {}, width {}, circular fanout {}",
                ctx.diag.files.ascii(ast.fileline(varp)),
                au::pretty_name(ast.name(varp)),
                ast.width(varp),
                candidate.1
            );
            if !cannot_split_kind_reason(ast, varp) {
                ss2 += ", can split_var";
                splittable += 1;
            }
            ss2.push('\n');
        }
        ss2
    };

    // Widest variables
    ss += &format!("{WARN_MORE}... Widest variables candidate to splitting:\n");
    ss += &report_first10(&mut candidates, &|g, a, b| {
        ast.width(varp_of(g, a)) > ast.width(varp_of(g, b))
    });

    // Highest fanout
    ss += &format!("{WARN_MORE}... Candidates with the highest fanout:\n");
    ss += &report_first10(&mut candidates, &|_g, a, b| a.1 > b.1);

    if splittable != 0 {
        ss += &format!(
            "{WARN_MORE}... Suggest add /*verilator split_var*/ to appropriate variables above.\n"
        );
    }
    ctx.diag
        .stats
        .add_sum("Scheduling, split_var, candidates", f64::from(splittable));
    ss
}

/// V3SchedAcyclic.cpp:359 `reportCycles`
fn report_cycles(ast: &Ast, ctx: &mut Ctx, graphp: &mut AcGraph, cut_vertices: &[VertexId]) {
    // `FileLine::modifyWarnOff(UNOPTFLAT, true)` state, keyed by location
    let mut warn_off_fls: HashSet<String> = HashSet::new();
    for &vvtxp in cut_vertices {
        let AcKind::Var { vscp } = graphp.v(vvtxp).kind else {
            unreachable!("cut vertices are var vertices")
        };
        let flp: FileLineId = ast.fileline(vscp);
        let flkey = ctx.diag.files.ascii(flp);
        let pretty_name_q = format!("'{}'", au::pretty_name(&vscp_name(ast, vscp)));

        // First v3warn not inside warnIsOff so we can see the suppressions with --debug
        if ctx.diag.warn_is_off(Code::UNOPTFLAT) || warn_off_fls.contains(&flkey) {
            let msg =
                format!("Signal unoptimizable: Circular combinational logic: {pretty_name_q}");
            if ctx.diag.warn_is_off(Code::UNOPTFLAT) {
                ctx.diag
                    .emit(Severity::Warning, Some(Code::UNOPTFLAT), flp, &msg);
            } else {
                // Suppressed by the FileLine-local modifyWarnOff (V3Error.cpp suppressThisWarning)
                ctx.diag.stats.add_sum(
                    format!("Warnings, Suppressed {}", Code::UNOPTFLAT.ascii()),
                    1.0,
                );
            }
        } else {
            // Calls Graph::loopsVertexCb
            let loops = graphp.report_loops(carc_util::graph::Graph::follow_always_true, vvtxp);
            let loop_vars = if ctx.opts.flag("report-unoptflat") {
                report_loop_vars(ast, ctx, graphp, vvtxp)
            } else {
                String::new()
            };
            let msg = format!(
                "Signal unoptimizable: Circular combinational logic: {pretty_name_q}\n{}{WARN_ADDITIONAL_INFO}{loops}{loop_vars}",
                ctx.diag.files.warn_context_primary(flp)
            );
            // The context is embedded in the message (errorContexted), so do not append it
            ctx.diag.emit_ex(
                Severity::Warning,
                Some(Code::UNOPTFLAT),
                flp,
                &msg,
                "",
                true,
            );
            // Complain just once
            warn_off_fls.insert(flkey);
            // (The `unoptflat` dot-file subgraph dump for --report-unoptflat is not ported.)
        }
    }
}

// ---------------------------------------------------------------------------------------
// V3SenTree.h `SenTreeFinder`

/// V3SenTree.h:36 `SenTreeFinder`: collect SenTrees under the entire top scope and provide
/// functions to find/add a new one.
struct SenTreeFinder {
    top_scopep: NodeId,
    trees: Vec<NodeId>,
}

impl SenTreeFinder {
    fn new(ast: &Ast, netlist: NodeId) -> Self {
        let top_scopep = top_scope(ast, netlist);
        // Gather existing global SenTrees
        let mut trees = Vec::new();
        for t in ast.op_list(top_scopep, 1) {
            trees.push(t);
        }
        SenTreeFinder { top_scopep, trees }
    }

    /// Return a global AstSenTree equivalent to the given senTreep. If no such global
    /// AstSenTree exists create one and add it to the stored AstTopScope.
    fn get_sen_tree(&mut self, ast: &mut Ast, sen_treep: NodeId) -> NodeId {
        // If match found, return it.
        if let Some(&t) = self.trees.iter().find(|&&t| ast.same_tree(t, sen_treep)) {
            return t;
        }
        // Not found, create a new one
        let new_sen_treep = ast.clone_tree(sen_treep, false);
        ast.add_op(self.top_scopep, 1, new_sen_treep);
        self.trees.push(new_sen_treep);
        new_sen_treep
    }
}

/// V3SchedAcyclic.cpp:448 `fixCuts`
fn fix_cuts(
    ast: &mut Ast,
    netlist: NodeId,
    graphp: &AcGraph,
    cut_vertices: &[VertexId],
) -> LogicByScope {
    // For all logic that reads a cut vertex, build a map from logic -> list of cut AstVarScope
    // they read. Also build a vector of the involved logic for deterministic results.
    let mut lvtx2_cuts: HashMap<VertexId, Vec<NodeId>> = HashMap::new();
    let mut lvtxps: Vec<VertexId> = Vec::new();
    {
        // AstNode::user1 -> bool: already added to 'lvtxps'
        let mut added: HashSet<NodeId> = HashSet::new();
        for &vvtxp in cut_vertices {
            let AcKind::Var { vscp } = graphp.v(vvtxp).kind else {
                unreachable!()
            };
            for edge in graphp.out_edges(vvtxp) {
                let lvtxp = graphp.to(edge);
                let AcKind::Logic { logicp, .. } = graphp.v(lvtxp).kind else {
                    unreachable!()
                };
                if added.insert(logicp) {
                    lvtxps.push(lvtxp);
                }
                lvtx2_cuts.entry(lvtxp).or_default().push(vscp);
            }
        }
    }

    // Make the logic reading cut vertices use a hybrid sensitivity (combinational, but with
    // some explicit additional triggers on the cut variables)
    let mut result = LogicByScope::default();
    let mut finder = SenTreeFinder::new(ast, netlist);
    for lvtxp in lvtxps {
        let AcKind::Logic { logicp, scopep } = graphp.v(lvtxp).kind else {
            unreachable!()
        };
        ast.unlink_fr_back(logicp).1.discard();
        let flp = ast.fileline(logicp);
        // Build the hybrid sensitivity list
        let mut sen_itemsp: Option<NodeId> = None;
        for &vscp in &lvtx2_cuts[&lvtxp] {
            let refp = au::new_var_ref(ast, flp, vscp, VAccess::READ);
            let nextp = ast.new_node(NodeKind::SenItem, flp);
            ast.sen_item_data_mut(nextp).edge_type = VEdgeType::HYBRID;
            ast.set_op(nextp, 1, refp);
            sen_itemsp = Some(ast.add_next(sen_itemsp, nextp));
        }
        let sen_tree = ast.new_node(NodeKind::SenTree, flp);
        ast.set_op(sen_tree, 1, sen_itemsp.expect("cut var read"));
        // Add logic to result with new sensitivity
        let found = finder.get_sen_tree(ast, sen_tree);
        result.add_logic(ast, scopep, found, logicp);
        // SenTreeFinder::getSenTree clones, so clean up
        ast.delete_tree(sen_tree);
    }
    let _ = has_initial;
    result
}

/// V3Sched.h:80 `V3Sched::breakCycles` (V3SchedAcyclic.cpp:492): removes the cyclic
/// combinational logic from `comb` and returns it as hybrid logic.
///
/// The C++ takes `const LogicByScope&` and the logic is moved (unlinked) out of its actives;
/// the caller (V3Sched.cpp:schedule) then operates on both.
pub fn break_cycles(
    ast: &mut Ast,
    netlist: NodeId,
    ctx: &mut Ctx,
    comb: &mut LogicByScope,
) -> LogicByScope {
    // Build the dataflow (dependency) graph
    let mut graphp = build_graph(ast, ctx, comb);

    // Remove nodes that don't form part of a cycle
    remove_non_cyclic(&mut graphp);

    // Nothing to do if no cycles, yay!
    if graphp.empty() {
        return LogicByScope::default();
    }

    // Make graph acyclic by cutting some edges. Note: This also colors strongly connected
    // components which reportCycles uses to print each SCCs separately.
    // TODO: A more optimal algorithm that cuts by removing/marking VarVertex vertices is
    //       possible. Search for "Feedback vertex set" (current algorithm is "Feedback arc set")
    let f_acyc_simp = ctx.opts.fopt("acyc-simp");
    let mut acyc_errors: Vec<String> = Vec::new();
    graphp.acyclic(Graph::follow_always_true, f_acyc_simp, &mut |m| {
        acyc_errors.push(m)
    });
    for m in acyc_errors {
        ctx.diag.emit(Severity::Error, None, FileLineId::NONE, &m);
    }

    // Find all cut vertices
    let cut_vertices = find_cut_vertices(ast, ctx, &graphp);

    // Reset edge weights for reporting
    reset_edge_weights(&mut graphp, &cut_vertices);

    // Report warnings/diagnostics
    report_cycles(ast, ctx, &mut graphp, &cut_vertices);

    // Fix cuts by converting dependent logic to use hybrid sensitivities
    fix_cuts(ast, netlist, &graphp, &cut_vertices)
}
