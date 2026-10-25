// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Port of V3SchedPartition.cpp (Verilator 5.053 rev 1838b6ed0)
//!
//! Partitions logic into 'act' and 'nba' (and 'pre') regions. The 'act' region contains all
//! logic that might compute a clock via an update event that falls into the SystemVerilog
//! Active scheduling region (blocking and continuous assignments in particular); all other
//! logic is assigned to the 'nba' region.
//!
//! A dependency graph of all logic is built, and every AstSenItem is traced back through all
//! logic that might (via an Active region update) feed into triggering it. Such logic is
//! assigned to the 'act' region. AstAlwaysPre logic that would be assigned to the 'act'
//! region is returned separately (but is still part of the 'act' region).

use std::collections::{HashMap, HashSet};

use carc_ast::{Ast, NodeId, NodeKind, VEdgeType};
use carc_passes::Ctx;
use carc_util::graph::{EdgeData, Graph, VertexData, VertexId};

use crate::astutil as au;
use crate::sched_h::{LogicByScope, LogicRegions, has_clocked, has_combo, has_hybrid};
use crate::v3_sched_util::{VarScopeSet, collect_force_read_edge_ignores};

/// `SchedSenVertex` / `SchedLogicVertex` / `SchedVarVertex`.
enum PartKind {
    Sen,
    Logic {
        scopep: NodeId,
        sen_treep: NodeId,
        logicp: NodeId,
    },
    Var {
        vscp: NodeId,
    },
}

struct PartVertex {
    kind: PartKind,
}

impl VertexData for PartVertex {
    fn dot_shape(&self) -> String {
        match self.kind {
            PartKind::Sen => "doubleoctagon".into(),
            PartKind::Logic { .. } => "rectangle".into(),
            PartKind::Var { .. } => "ellipse".into(),
        }
    }
    fn dot_color(&self) -> String {
        match self.kind {
            PartKind::Sen => "red".into(),
            _ => "black".into(),
        }
    }
}

struct PartEdge;
impl EdgeData for PartEdge {}

type PartGraph = Graph<PartVertex, PartEdge>;

/// `AstVar::isPrimaryIO`-style read of `Var` flags.
fn var_of(ast: &Ast, vscp: NodeId) -> NodeId {
    ast.var_scope_data(vscp).varp.expect("varp")
}

/// `SchedGraphBuilder` (V3SchedPartition.cpp:114)
struct SchedGraphBuilder<'a> {
    ast: &'a Ast,
    graphp: PartGraph,
    /// AstVarScope::user1p() -> SchedVarVertex
    var_vertices: HashMap<NodeId, VertexId>,
    /// AstSenItem::user1p() -> SchedSenVertex
    sen_item_user1: HashMap<NodeId, VertexId>,
    /// The vertices associated with a unique AstSenItem (`std::unordered_map<VNRef<AstSenItem>>`)
    sen_vertices: Vec<(NodeId, VertexId)>,
    /// AstVarScope::user2() -> bool: Read of this AstVarScope triggers this logic. Used only
    /// for hybrid logic.
    user2: HashSet<NodeId>,
    /// AstScope of the current AstActive
    scopep: Option<NodeId>,
    /// AstSenTree of the current AstActive
    sen_treep: Option<NodeId>,
    /// Predicate for whether a read of the given variable triggers this block:
    /// 0 clocked, 1 combinational, 2 hybrid
    read_triggers_mode: u8,
    /// The DPI export trigger variable, if any
    dpi_export_triggerp: Option<NodeId>,
}

impl<'a> SchedGraphBuilder<'a> {
    fn read_triggers_this_logic(&self, vscp: NodeId) -> bool {
        match self.read_triggers_mode {
            0 => false,
            1 => true,
            _ => !self.user2.contains(&vscp),
        }
    }

    fn get_var_vertex(&mut self, vscp: NodeId) -> VertexId {
        if let Some(&v) = self.var_vertices.get(&vscp) {
            return v;
        }
        let vtxp = self.graphp.add_vertex(PartVertex {
            kind: PartKind::Var { vscp },
        });
        // If this variable can be written via a DPI export, add a source edge from the
        // DPI export trigger vertex. This ensures calls to DPI exports that might write a
        // clock end up in the 'act' region.
        if self.ast.var_data(var_of(self.ast, vscp)).is_written_by_dpi {
            let trig = self
                .dpi_export_triggerp
                .expect("variable written by DPI export, but no DPI export trigger");
            let fromp = self.get_var_vertex(trig);
            self.graphp.add_edge(fromp, vtxp, 1, true, PartEdge);
        }
        self.var_vertices.insert(vscp, vtxp);
        vtxp
    }

    fn get_sen_vertex(&mut self, sen_itemp: NodeId) -> VertexId {
        if let Some(&v) = self.sen_item_user1.get(&sen_itemp) {
            return v;
        }
        // There is a unique SchedSenVertex for each globally unique AstSenItem. Multiple
        // AstSenTree might use the same AstSenItem (e.g.: posedge clk1 or rst, posedge clk2 or
        // rst), so we use a map to get the unique SchedSenVertex. (Note: This creates
        // separate vertices for ET_CHANGED and ET_HYBRID over the same expression, but that is
        // OK for now).
        let existing = self
            .sen_vertices
            .iter()
            .find(|(n, _)| self.ast.same_tree(*n, sen_itemp))
            .map(|(_, v)| *v);
        let vtxp = match existing {
            Some(v) => v,
            None => {
                // Create the vertex
                let vtxp = self.graphp.add_vertex(PartVertex {
                    kind: PartKind::Sen,
                });
                // Connect up the variable references
                if let Some(sensp) = self.ast.op(sen_itemp, 1) {
                    let mut refs = Vec::new();
                    au::foreach(self.ast, sensp, &mut |n| {
                        if self.ast.kind(n) == NodeKind::VarRef {
                            refs.push(self.ast.var_ref_data(n).var_scopep.expect("varScopep"));
                        }
                    });
                    for vscp in refs {
                        let fromp = self.get_var_vertex(vscp);
                        self.graphp.add_edge(fromp, vtxp, 1, true, PartEdge);
                    }
                }
                // Store back to map so we can find it next time
                self.sen_vertices.push((sen_itemp, vtxp));
                vtxp
            }
        };
        // Cache sensitivity vertex
        self.sen_item_user1.insert(sen_itemp, vtxp);
        vtxp
    }

    fn visit_logic(&mut self, nodep: NodeId) {
        let ast = self.ast;
        let sen_treep = self.sen_treep.expect("Should be under AstActive");
        let logic_vtxp = self.graphp.add_vertex(PartVertex {
            kind: PartKind::Logic {
                scopep: self.scopep.expect("scopep"),
                sen_treep,
                logicp: nodep,
            },
        });

        // Clocked or hybrid logic has explicit sensitivity, so add edge from sensitivity vertex
        if !has_combo(ast, sen_treep) {
            let mut items = Vec::new();
            au::foreach(ast, sen_treep, &mut |n| {
                if ast.kind(n) == NodeKind::SenItem {
                    items.push(n);
                }
            });
            for sen_itemp in items {
                let et = ast.sen_item_data(sen_itemp).edge_type;
                assert!(
                    et.0 <= VEdgeType::INITIAL_NBA.0 || et == VEdgeType::HYBRID,
                    "Non-clocked SenItem under clocked SenTree"
                );
                let event_vtxp = self.get_sen_vertex(sen_itemp);
                self.graphp
                    .add_edge(event_vtxp, logic_vtxp, 10, true, PartEdge);
            }
        }

        // Add edges based on references
        let mut force_read_edge_ignores = VarScopeSet::new();
        collect_force_read_edge_ignores(ast, nodep, &mut force_read_edge_ignores);
        let mut refs = Vec::new();
        au::foreach(ast, nodep, &mut |n| {
            if ast.kind(n) == NodeKind::VarRef {
                refs.push(n);
            }
        });
        for vrefp in refs {
            let d = ast.var_ref_data(vrefp);
            let vscp = d.var_scopep.expect("varScopep");
            if d.access.is_read_or_rw()
                && self.read_triggers_this_logic(vscp)
                && !force_read_edge_ignores.contains(&vscp)
            {
                let fromp = self.get_var_vertex(vscp);
                self.graphp.add_edge(fromp, logic_vtxp, 10, true, PartEdge);
            }
            if d.access.is_write_or_rw() && !ast.var_data(d.varp.expect("varp")).ignore_sched_write
            {
                let top = self.get_var_vertex(vscp);
                self.graphp.add_edge(logic_vtxp, top, 10, true, PartEdge);
            }
        }

        // If the logic calls a 'context' DPI import, it might fire the DPI Export trigger
        if let Some(trig) = self.dpi_export_triggerp {
            let mut calls = Vec::new();
            au::foreach(ast, nodep, &mut |n| {
                if ast.kind(n) == NodeKind::CCall {
                    calls.push(n);
                }
            });
            for callp in calls {
                let funcp = ast.c_call_data(callp).funcp.expect("funcp");
                let fd = ast.c_func_data(funcp);
                if !fd.dpi_import_wrapper || !fd.dpi_context {
                    continue;
                }
                let top = self.get_var_vertex(trig);
                self.graphp.add_edge(logic_vtxp, top, 10, true, PartEdge);
            }
        }
    }

    fn visit_active(&mut self, activep: NodeId) {
        let ast = self.ast;
        let sen_treep = ast.active_data(activep).sentreep.expect("sentreep");
        assert!(
            has_clocked(ast, sen_treep) || has_combo(ast, sen_treep) || has_hybrid(ast, sen_treep),
            "Unhandled"
        );
        assert!(self.sen_treep.is_none(), "Should not nest");

        // Mark explicit sensitivities as not triggering these blocks
        if has_hybrid(ast, sen_treep) {
            self.user2.clear();
            au::foreach(ast, sen_treep, &mut |n| {
                if ast.kind(n) == NodeKind::VarRef {
                    self.user2
                        .insert(ast.var_ref_data(n).var_scopep.expect("varScopep"));
                }
            });
        }

        self.sen_treep = Some(sen_treep);
        for nodep in ast.op_list(activep, 2) {
            let k = ast.kind(nodep);
            match k {
                // Pre and Post logic are handled separately
                NodeKind::AlwaysPre | NodeKind::AlwaysPost => {}
                NodeKind::InitialStatic | NodeKind::Initial | NodeKind::Final => {
                    panic!("Should not need ordering")
                }
                NodeKind::CoverToggle => self.visit_logic(nodep),
                _ if k.is_node_procedure() || k.is_node_assign() => self.visit_logic(nodep),
                _ => panic!("Should be handled above"),
            }
        }
        self.sen_treep = None;
    }

    fn build(
        ast: &'a Ast,
        netlist: NodeId,
        clocked_logic: &LogicByScope,
        combinational_logic: &LogicByScope,
        hybrid_logic: &LogicByScope,
    ) -> PartGraph {
        let mut b = SchedGraphBuilder {
            ast,
            graphp: PartGraph::new(),
            var_vertices: HashMap::new(),
            sen_item_user1: HashMap::new(),
            sen_vertices: Vec::new(),
            user2: HashSet::new(),
            scopep: None,
            sen_treep: None,
            read_triggers_mode: 0,
            dpi_export_triggerp: ast.netlist_data(netlist).dpi_export_triggerp,
        };
        // Build the data flow graph
        let iter = |b: &mut SchedGraphBuilder<'a>, lbs: &LogicByScope| {
            for entry in lbs.iter() {
                b.scopep = Some(entry.scopep);
                b.visit_active(entry.activep);
                b.scopep = None;
            }
        };
        // Clocked logic is never triggered by reads
        b.read_triggers_mode = 0;
        iter(&mut b, clocked_logic);
        // Combinational logic is always triggered by reads
        b.read_triggers_mode = 1;
        iter(&mut b, combinational_logic);
        // Hybrid logic is triggered by all reads, except for reads of the explicit sensitivities
        b.read_triggers_mode = 2;
        iter(&mut b, hybrid_logic);
        b.graphp
    }
}

/// V3SchedPartition.cpp:296 `colorActiveRegion`. `set_primary_clock` receives the
/// variables that drive a sensitivity list and are top level ports.
fn color_active_region(ast: &mut Ast, graph: &mut PartGraph) {
    // Work queue for depth first traversal
    let mut queue: Vec<VertexId> = Vec::new();

    // Trace from all SchedSenVertex
    for vtx in graph.vertex_ids() {
        if matches!(graph.v(vtx).kind, PartKind::Sen) {
            queue.push(vtx);
        }
    }

    // Depth first traversal
    while let Some(vtx) = queue.pop() {
        // If not first encounter, move on
        if graph.color(vtx) != 0 {
            continue;
        }

        // Mark vertex as being in active region
        graph.set_color(vtx, 1);

        // Enqueue all parent vertices that feed this vertex.
        let ins: Vec<VertexId> = graph.in_edges(vtx).map(|e| graph.from(e)).collect();
        queue.extend(ins);

        // Mark top level ports that drive a sensitivity list
        if let PartKind::Var { vscp } = graph.v(vtx).kind {
            let varp = var_of(ast, vscp);
            if ast.var_data(varp).primary_io {
                ast.var_data_mut(varp).primary_clock = true;
            }
        }

        // If this is a logic vertex, also enqueue all variable vertices that are driven from
        // this logic. This will ensure that if a variable is set in the active region, then
        // all settings of that variable will be in the active region.
        if matches!(graph.v(vtx).kind, PartKind::Logic { .. }) {
            let outs: Vec<VertexId> = graph.out_edges(vtx).map(|e| graph.to(e)).collect();
            for top in outs {
                assert!(
                    matches!(graph.v(top).kind, PartKind::Var { .. }),
                    "Should be var vertex"
                );
                queue.push(top);
            }
        }
    }
}

/// V3SchedPartition.cpp:333 `V3Sched::partition`.
pub fn partition(
    ast: &mut Ast,
    netlist: NodeId,
    _ctx: &mut Ctx,
    clocked_logic: &mut LogicByScope,
    combinational_logic: &mut LogicByScope,
    hybrid_logic: &mut LogicByScope,
) -> LogicRegions {
    // Build the graph
    let mut graphp = SchedGraphBuilder::build(
        ast,
        netlist,
        clocked_logic,
        combinational_logic,
        hybrid_logic,
    );

    // Partition into Active and NBA regions
    color_active_region(ast, &mut graphp);

    let mut result = LogicRegions::default();

    // v3Global.usesZeroDelay() is only set by V3Timing, which is not ported: always false.
    let uses_zero_delay = false;
    for vtx in graphp.vertex_ids() {
        if let PartKind::Logic {
            scopep,
            sen_treep,
            logicp,
        } = graphp.v(vtx).kind
        {
            // Move to 'act'/'nba' based on coloring by default ...
            let mut to_act = graphp.color(vtx) != 0;
            // ... however, if a #0 delay is possible, then the 'inact' region is required,
            // in which case **EVERYTHING** that is not a Post block needs to go to 'act'.
            // This severely limits downstream optimizations (e.g. V3LifePost), and severely
            // reduces available parallelism in 'nba' for multi-threaded execution.
            if uses_zero_delay && ast.kind(logicp) != NodeKind::AlwaysPost {
                to_act = true;
            }
            let lbs = if to_act {
                &mut result.act
            } else {
                &mut result.nba
            };
            ast.unlink_fr_back(logicp).1.discard();
            lbs.add_logic(ast, scopep, sen_treep, logicp);
        }
    }

    // Partition the Pre logic
    {
        // AstVarScope::user1() -> bool: read in Active region
        let mut user1: HashSet<NodeId> = HashSet::new();
        // AstVarScope::user2() -> bool: written in Active region
        let mut user2: HashSet<NodeId> = HashSet::new();

        let mark_vars =
            |ast: &Ast, nodep: NodeId, user1: &mut HashSet<NodeId>, user2: &mut HashSet<NodeId>| {
                au::foreach(ast, nodep, &mut |n| {
                    if ast.kind(n) != NodeKind::VarRef {
                        return;
                    }
                    let d = ast.var_ref_data(n);
                    let vscp = d.var_scopep.expect("varScopep");
                    if d.access.is_read_or_rw() {
                        user1.insert(vscp);
                    }
                    if d.access.is_write_or_rw()
                        && !ast.var_data(d.varp.expect("varp")).ignore_sched_write
                    {
                        user2.insert(vscp);
                    }
                });
            };

        for entry in result.act.iter() {
            let activep = entry.activep;
            mark_vars(
                ast,
                ast.active_data(activep).sentreep.expect("sentreep"),
                &mut user1,
                &mut user2,
            );
            mark_vars(ast, activep, &mut user1, &mut user2);
        }

        // AstAlwaysPre and AstAlwaysPost should only appear under a clocked
        // AstActive, and should be the only thing left at this point.
        for entry in clocked_logic.iter() {
            let scopep = entry.scopep;
            let activep = entry.activep;
            let sen_treep = ast.active_data(activep).sentreep.expect("sentreep");
            for nodep in ast.op_list(activep, 2) {
                if ast.kind(nodep) == NodeKind::AlwaysPre {
                    let mut to_active_region = false;
                    au::foreach(ast, nodep, &mut |n| {
                        if ast.kind(n) != NodeKind::VarRef {
                            return;
                        }
                        let d = ast.var_ref_data(n);
                        let vscp = d.var_scopep.expect("varScopep");
                        if d.access.is_read_only() {
                            // Variable only read in Pre, and is written in active region
                            if user2.contains(&vscp) {
                                to_active_region = true;
                            }
                        } else {
                            // Variable written in Pre, and referenced in active region
                            if user1.contains(&vscp) || user2.contains(&vscp) {
                                to_active_region = true;
                            }
                        }
                    });
                    let lbs = if to_active_region {
                        &mut result.pre
                    } else {
                        &mut result.nba
                    };
                    ast.unlink_fr_back(nodep).1.discard();
                    lbs.add_logic(ast, scopep, sen_treep, nodep);
                } else {
                    assert!(
                        ast.kind(nodep) == NodeKind::AlwaysPost,
                        "Unexpected node type {:?}",
                        ast.kind(nodep)
                    );
                    ast.unlink_fr_back(nodep).1.discard();
                    result.nba.add_logic(ast, scopep, sen_treep, nodep);
                }
            }
        }
    }

    // Clean up remains of inputs
    clocked_logic.delete_actives(ast, false);
    combinational_logic.delete_actives(ast, false);
    hybrid_logic.delete_actives(ast, false);

    result
}
