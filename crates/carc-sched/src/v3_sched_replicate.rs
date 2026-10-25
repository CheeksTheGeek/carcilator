// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Port of V3SchedReplicate.cpp (Verilator 5.053 rev 1838b6ed0)
//!
//! Combinational logic driven from a top level input, or from logic in more than one region,
//! is replicated into every region that drives it (`ico`, `act`, `nba`, `obs`, `react`).
//! A dependency graph of all logic is built, the driving regions are propagated through it,
//! and logic is cloned into its additional driving regions.

use std::collections::{HashMap, HashSet};

use carc_ast::{Ast, NodeId, NodeKind};
use carc_passes::Ctx;
use carc_util::graph::{EdgeData, Graph, VertexData, VertexId};

use crate::astutil as au;
use crate::sched_h::{
    LogicByScope, LogicRegions, LogicReplicas, has_clocked, has_combo, has_hybrid,
};
use crate::v3_sched_util::{VarScopeSet, collect_force_read_edge_ignores};

// Driving region flags (V3SchedReplicate.cpp:39)
const NONE: u8 = 0x0;
/// Variable/logic is driven from top level input
const INPUT: u8 = 0x1;
/// Variable/logic is driven from 'act' region logic
const ACTIVE: u8 = 0x2;
/// Variable/logic is driven from 'nba' region logic
const NBA: u8 = 0x4;
/// Variable/logic is driven from 'obs' region logic
const OBSERVED: u8 = 0x8;
/// Variable/logic is driven from 're' region logic
const REACTIVE: u8 = 0x10;

// ---------------------------------------------------------------------------------------
// Data structures (graph types)

/// `SchedReplicateLogicVertex` / `SchedReplicateVarVertex` payload.
enum RepKind {
    Logic {
        scopep: NodeId,
        sen_treep: NodeId,
        logicp: NodeId,
        assigned_region: u8,
    },
    Var {
        #[allow(dead_code)]
        vscp: NodeId,
    },
}

/// `SchedReplicateVertex`.
struct RepVertex {
    /// The regions driving this vertex
    driving_regions: u8,
    kind: RepKind,
}

impl VertexData for RepVertex {
    fn dot_shape(&self) -> String {
        match self.kind {
            RepKind::Logic { .. } => "rectangle".into(),
            RepKind::Var { .. } => "ellipse".into(),
        }
    }
}

struct RepEdge;
impl EdgeData for RepEdge {}

type RepGraph = Graph<RepVertex, RepEdge>;

// ---------------------------------------------------------------------------------------
// Algorithm implementation

/// `AstVar::isPrimaryInish`.
fn is_primary_inish(ast: &Ast, varp: NodeId) -> bool {
    let d = ast.var_data(varp);
    d.primary_io && d.direction.is_non_output()
}

/// `AstVar::isSigUserRWPublic`.
fn is_sig_user_rw_public(ast: &Ast, varp: NodeId) -> bool {
    let d = ast.var_data(varp);
    d.sig_user_rw_public && d.var_type != carc_ast::VVarType::IFACEREF
}

/// `AstVar::isVirtIface`.
fn is_virt_iface(ast: &Ast, varp: NodeId) -> bool {
    match ast.dtype(varp) {
        Some(d) if ast.kind(d) == NodeKind::IfaceRefDType => ast.iface_ref_d_type_data(d).virtual_,
        _ => false,
    }
}

/// `SchedReplicateVarVertex::SchedReplicateVarVertex`.
fn new_var_vertex(ast: &Ast, vscp: NodeId) -> RepVertex {
    let varp = ast.var_scope_data(vscp).varp.expect("varp");
    let d = ast.var_data(varp);
    let mut driving_regions = NONE;
    // Top level inputs are
    if is_primary_inish(ast, varp)
        || is_sig_user_rw_public(ast, varp)
        || d.sampled
        || d.is_written_by_dpi
        || d.sens_ifacep.is_some()
        || is_virt_iface(ast, varp)
    {
        driving_regions |= INPUT;
    }
    // Currently we always execute suspendable processes at the beginning of
    // the act region, which means combinational logic driven from a suspendable
    // processes must be present in the 'act' region
    if d.is_written_by_suspendable {
        driving_regions |= ACTIVE;
    }
    RepVertex {
        driving_regions,
        kind: RepKind::Var { vscp },
    }
}

/// V3SchedReplicate.cpp:170 `buildGraph`.
fn build_graph(ast: &Ast, logic_regions: &LogicRegions) -> RepGraph {
    let mut graphp = RepGraph::new();
    // AstVarScope::user1() -> VarVertx
    let mut var_vertices: HashMap<NodeId, VertexId> = HashMap::new();

    let mut add_logic = |graphp: &mut RepGraph, region: u8, scopep: NodeId, activep: NodeId| {
        let sen_treep = ast.active_data(activep).sentreep.expect("sentreep");

        // Predicate for whether a read of the given variable triggers this block
        // (`VNUser4InUse`: explicit sensitivity of hybrid logic)
        let mut user4: HashSet<NodeId> = HashSet::new();
        let read_triggers_this_logic: u8 = if has_clocked(ast, sen_treep) {
            // Clocked logic is never triggered by reads
            0
        } else if has_combo(ast, sen_treep) {
            // Combinational logic is always triggered by reads
            1
        } else {
            assert!(has_hybrid(ast, sen_treep), "unexpected");
            // Hybrid logic is triggered by all reads, except for reads of the explicit
            // sensitivities
            au::foreach(ast, sen_treep, &mut |n| {
                if ast.kind(n) == NodeKind::VarRef {
                    user4.insert(ast.var_ref_data(n).var_scopep.expect("varScopep"));
                }
            });
            2
        };

        let mut stmtp = ast.op(activep, 2);
        while let Some(nodep) = stmtp {
            let lvtxp = graphp.add_vertex(RepVertex {
                driving_regions: region,
                kind: RepKind::Logic {
                    scopep,
                    sen_treep,
                    logicp: nodep,
                    assigned_region: region,
                },
            });
            // VNUser2InUse / VNUser3InUse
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
            let is_always_postponed = ast.kind(nodep) == NodeKind::AlwaysPostponed;
            for refp in refs {
                let d = ast.var_ref_data(refp);
                let vscp = d.var_scopep.expect("varScopep");
                let varp = d.varp.expect("varp");
                let vvtxp = *var_vertices
                    .entry(vscp)
                    .or_insert_with(|| graphp.add_vertex(new_var_vertex(ast, vscp)));
                // If written, add logic -> var edge
                // Note: See V3Order for why AlwaysPostponed is safe to be ignored. We ignore it
                // as otherwise we would end up with a false cycle.
                if d.access.is_write_or_rw()
                    && !ast.var_data(varp).ignore_sched_write
                    && user2.insert(vscp)
                    && !is_always_postponed
                {
                    graphp.add_edge(lvtxp, vvtxp, 1, true, RepEdge);
                }
                // If read, add var -> logic edge. Checked after the write, as in V3SchedAcyclic,
                // so a read-write reference counts only as a write
                let read_triggers = match read_triggers_this_logic {
                    0 => false,
                    1 => true,
                    _ => !user4.contains(&vscp),
                };
                if d.access.is_read_or_rw()
                    && user3.insert(vscp)
                    && read_triggers
                    && !user2.contains(&vscp)
                    && !force_read_edge_ignores.contains(&vscp)
                {
                    graphp.add_edge(vvtxp, lvtxp, 1, true, RepEdge);
                }
            }
            stmtp = ast.next(nodep);
        }
    };

    for (regions, flag) in [
        (&logic_regions.pre, ACTIVE),
        (&logic_regions.act, ACTIVE),
        (&logic_regions.nba, NBA),
        (&logic_regions.obs, OBSERVED),
        (&logic_regions.react, REACTIVE),
    ] {
        for entry in regions.iter() {
            add_logic(&mut graphp, flag, entry.scopep, entry.activep);
        }
    }

    graphp
}

/// V3SchedReplicate.cpp:246 `propagateDrivingRegions`.
fn propagate_driving_regions(graphp: &mut RepGraph, vtxp: VertexId) {
    // Note: The graph is always acyclic, so the recursion will terminate

    // Nothing to do if already visited
    if graphp.user(vtxp) != 0 {
        return;
    }

    // Compute union of driving regions of all inputs
    let mut driving_regions = 0u8;
    let srcs: Vec<VertexId> = graphp.in_edges(vtxp).map(|e| graphp.from(e)).collect();
    for srcp in srcs {
        propagate_driving_regions(graphp, srcp);
        driving_regions |= graphp.v(srcp).driving_regions;
    }

    // Add any new driving regions
    graphp.v_mut(vtxp).driving_regions |= driving_regions;

    // Mark as visited
    graphp.set_user(vtxp, 1);
}

/// V3SchedReplicate.cpp:268 `replicate`.
fn replicate(ast: &mut Ast, graphp: &RepGraph) -> LogicReplicas {
    let mut result = LogicReplicas::default();
    for vtx in graphp.vertex_ids() {
        let v = graphp.v(vtx);
        let RepKind::Logic {
            scopep,
            sen_treep,
            logicp,
            assigned_region,
        } = v.kind
        else {
            continue;
        };
        let target_regions = v.driving_regions & !assigned_region;
        assert!(
            !has_clocked(ast, sen_treep) || target_regions == 0,
            "replicating clocked logic"
        );
        let replicate_to = |ast: &mut Ast, lbs: &mut LogicByScope| {
            let c = ast.clone_tree(logicp, false);
            lbs.add_logic(ast, scopep, sen_treep, c);
        };
        if target_regions & INPUT != 0 {
            replicate_to(ast, &mut result.ico);
        }
        if target_regions & ACTIVE != 0 {
            replicate_to(ast, &mut result.act);
        }
        if target_regions & NBA != 0 {
            replicate_to(ast, &mut result.nba);
        }
        if target_regions & OBSERVED != 0 {
            replicate_to(ast, &mut result.obs);
        }
        if target_regions & REACTIVE != 0 {
            replicate_to(ast, &mut result.react);
        }
    }
    result
}

/// V3SchedReplicate.cpp:297 `V3Sched::replicateLogic`.
pub fn replicate_logic(
    ast: &mut Ast,
    _netlist: NodeId,
    _ctx: &mut Ctx,
    regions: &mut LogicRegions,
) -> LogicReplicas {
    // Build the dataflow (dependency) graph
    let mut graphp = build_graph(ast, regions);
    // Propagate driving region flags
    for vtx in graphp.vertex_ids() {
        propagate_driving_regions(&mut graphp, vtx);
    }
    // Replicate the necessary logic
    replicate(ast, &graphp)
}
