// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Port of V3Order.cpp, V3OrderGraphBuilder.cpp, V3OrderProcessDomains.cpp,
//! V3OrderMoveGraph.{h,cpp}, V3OrderSerial.cpp and V3OrderCFuncEmitter.h
//! (Verilator 5.053 rev 1838b6ed0), plus the types of V3OrderGraph.h.
//!
//! Orders the logic of a set of `LogicByScope` into a new `_eval_body__<tag>` function.
//! Only the serial path is ported: parallel (MTask) ordering, `createParallel`, is not, nor
//! are the suspendable-process (V3Timing) properties of `emitLogic`, which are always false
//! here. Debug dumps (`dumpDotFilePrefixed`) are not ported.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};

use carc_ast::{Ast, NodeId, NodeKind, VAccess, VBasicDTypeKwd, VEdgeType};
use carc_passes::Ctx;
use carc_util::graph::{EdgeData, Graph, VertexData, VertexId};

use crate::astutil as au;
use crate::netlist_ext::top_scope_scopep;
use crate::sched_h::{CovergroupRefBindings, LogicByScope, has_clocked, has_combo, has_hybrid};
use crate::v3_sched_trigger::TriggerKit;
use crate::v3_sched_util::{VarScopeSet, collect_force_read_edge_ignores};

/// `V3Order::ExternalTriggersProvider`: adds the trigger indices of externally driven
/// (non-design) writers of a variable.
pub type ExternalTriggersProvider<'a> = dyn Fn(&Ast, NodeId, &mut BTreeSet<u32>) + 'a;

// ---------------------------------------------------------------------------------------
// V3OrderGraph.h types

// OrderWeights (V3OrderGraph.h:82)
/// Breakable combo logic
#[allow(dead_code)]
const WEIGHT_COMBO: i32 = 1;
/// Post-delayed used var
const WEIGHT_POST: i32 = 2;
/// Breakable pre-delayed used var
const WEIGHT_PRE: i32 = 3;
/// Medium weight just so dot graph looks nice
const WEIGHT_MEDIUM: i32 = 8;
/// High weight just so dot graph looks nice
const WEIGHT_NORMAL: i32 = 32;

/// Index of an interned `OrderDomain` (the set of trigger indices, any of which being set
/// means the logic needs to be executed). Equal ids are equal domains.
type DomainId = usize;

/// The interned `OrderDomain`s of an `OrderGraph` (V3OrderGraph.h:96/127 `domainp`).
#[derive(Default)]
struct Domains {
    sets: Vec<BTreeSet<u32>>,
    index: BTreeMap<BTreeSet<u32>, DomainId>,
}

impl Domains {
    /// `OrderGraph::domainp`: get the interned instance of the given domain.
    fn domainp(&mut self, triggers: &BTreeSet<u32>) -> DomainId {
        if let Some(&id) = self.index.get(triggers) {
            return id;
        }
        let id = self.sets.len();
        self.sets.push(triggers.clone());
        self.index.insert(triggers.clone(), id);
        id
    }
    /// `OrderDomain::triggers`.
    fn triggers(&self, id: DomainId) -> &BTreeSet<u32> {
        &self.sets[id]
    }
}

/// `OrderVarVertex` subtypes.
#[derive(Clone, Copy, PartialEq, Eq)]
enum VarVertexType {
    Std = 0,
    Pre = 1,
    Pord = 2,
    Post = 3,
}

enum OrderKind {
    /// `OrderLogicVertex`
    Logic {
        nodep: NodeId,
        scopep: NodeId,
        /// Additional sensitivities for hybrid combinational logic
        hybridp: Option<DomainId>,
        /// Is from combinational logic
        comb: bool,
    },
    /// `OrderVarVertex` (`OrderVarStdVertex`, `OrderVarPreVertex`, ...)
    Var { vscp: NodeId, ty: VarVertexType },
}

/// `OrderEitherVertex`.
struct OrderVertex {
    /// The sensitivity domain of this vertex, set once
    domainp: Option<DomainId>,
    kind: OrderKind,
}

impl OrderVertex {
    /// `OrderEitherVertex::domainMatters`
    fn domain_matters(&self) -> bool {
        match self.kind {
            OrderKind::Logic { .. } => true,
            OrderKind::Var { ty, .. } => ty == VarVertexType::Std,
        }
    }
}

impl VertexData for OrderVertex {
    fn dot_shape(&self) -> String {
        match self.kind {
            OrderKind::Logic { .. } => "rectangle".into(),
            OrderKind::Var { .. } => "ellipse".into(),
        }
    }
}

struct OrderEdge;
impl EdgeData for OrderEdge {}

/// `OrderGraph`.
struct OrderGraph<'a> {
    g: Graph<OrderVertex, OrderEdge>,
    domains: Domains,
    trig_kit: &'a TriggerKit,
    trig_vscp: Option<NodeId>,
}

impl OrderGraph<'_> {
    /// `OrderGraph::trigSenItemp`: the AstSenItem the given trigger index stands for.
    fn trig_sen_itemp(&self, index: u32) -> Option<NodeId> {
        self.trig_kit.trig_idx2_sen_item()[index as usize]
    }

    /// `OrderGraph::addHardEdge`
    fn add_hard_edge(&mut self, from: VertexId, to: VertexId, weight: i32) {
        self.g.add_edge(from, to, weight, false, OrderEdge);
    }
    /// `OrderGraph::addSoftEdge`
    fn add_soft_edge(&mut self, from: VertexId, to: VertexId, weight: i32) {
        self.g.add_edge(from, to, weight, true, OrderEdge);
    }
}

// ---------------------------------------------------------------------------------------
// V3OrderGraphBuilder.cpp

const VU_CON: u8 = 0x1;
const VU_GEN: u8 = 0x2;

/// `OrderGraphBuilder`: builds the ordering graph of the entire netlist.
struct OrderGraphBuilder<'a, 'b> {
    ast: &'a Ast,
    graph: OrderGraph<'b>,
    // AstVarScope::user1 -> OrderUser (the var vertices that exist for the variable)
    order_user: HashMap<NodeId, [Option<VertexId>; 4]>,
    // AstVarScope::user2 -> VarUsage within logic blocks
    user2: HashMap<NodeId, u8>,
    // AstVarScope::user3 -> bool: hybrid explicit sensitivity
    user3: HashSet<NodeId>,
    // Current logic block being analyzed
    logic_vxp: Option<VertexId>,
    // Current AstScope being processed
    scopep: Option<NodeId>,
    // Domain of the triggers of the current AstActive being processed
    active_domainp: Option<DomainId>,
    // Sensitivity list for clocked logic, None for combinational and hybrid logic
    domainp: Option<DomainId>,
    // Sensitivity list for hybrid logic, None for everything else
    hybridp: Option<DomainId>,
    in_clocked: bool,
    in_pre: bool,
    in_post: bool,
    // `m_readTriggersCombLogic`: false = always true, true = `!vscp->user3()`
    read_triggers_excludes_user3: bool,
    force_read_edge_ignores: VarScopeSet,
    parallel: bool,
    // Bindings reachable from the covergroup sample() being walked, None when not in one
    cg_ref_boundp: Option<Vec<NodeId>>,
}

impl<'a, 'b> OrderGraphBuilder<'a, 'b> {
    fn read_triggers_comb_logic(&self, vscp: NodeId) -> bool {
        !self.read_triggers_excludes_user3 || !self.user3.contains(&vscp)
    }

    fn logic_vertex_scope(&self) -> NodeId {
        self.scopep.expect("AstActive not under AstScope")
    }

    /// V3OrderGraphBuilder.cpp:`iterateLogic`
    fn iterate_logic(&mut self, nodep: NodeId) {
        assert!(self.logic_vxp.is_none(), "Should not nest");
        // Reset VarUsage
        self.user2.clear();
        self.force_read_edge_ignores.clear();
        if !self.in_clocked {
            collect_force_read_edge_ignores(self.ast, nodep, &mut self.force_read_edge_ignores);
        }
        // Create LogicVertex for this logic node
        let scopep = self.logic_vertex_scope();
        assert!(
            !(self.domainp.is_some() && self.hybridp.is_some()),
            "Cannot have bot domainp and hybridp set"
        );
        let lvtx = self.graph.g.add_vertex(OrderVertex {
            domainp: self.domainp,
            kind: OrderKind::Logic {
                nodep,
                scopep,
                hybridp: self.hybridp,
                comb: self.domainp.is_none() && self.hybridp.is_none(),
            },
        });
        self.logic_vxp = Some(lvtx);
        // Gather variable dependencies based on usage
        self.iterate_children(nodep);
        // Finished with this logic
        // (Multi-threaded variable access records are not ported: `parallel` is unsupported)
        self.logic_vxp = None;
        self.force_read_edge_ignores.clear();
    }

    /// `OrderUser::getVarVertex`
    fn get_var_vertex(&mut self, vscp: NodeId, ty: VarVertexType) -> VertexId {
        let slot = self.order_user.entry(vscp).or_default();
        if let Some(v) = slot[ty as usize] {
            return v;
        }
        let v = self.graph.g.add_vertex(OrderVertex {
            domainp: None,
            kind: OrderKind::Var { vscp, ty },
        });
        // Re-borrow after the graph mutation (distinct fields, so this is only for clarity)
        self.order_user.get_mut(&vscp).expect("order user")[ty as usize] = Some(v);
        v
    }

    fn iterate_children(&mut self, nodep: NodeId) {
        for c in au::children(self.ast, nodep) {
            self.iterate(c);
        }
    }

    /// Dispatch on node type (the `visit` overloads).
    fn iterate(&mut self, nodep: NodeId) {
        match self.ast.kind(nodep) {
            NodeKind::Active => self.visit_active(nodep),
            NodeKind::VarRef => self.visit_var_ref(nodep),
            NodeKind::CMethodCall => self.visit_c_method_call(nodep),
            //--- Logic akin to SystemVerilog Processes (AstNodeProcedure)
            NodeKind::Initial => panic!("AstInitial should not need ordering"),
            NodeKind::InitialStatic => panic!("AstInitialStatic should not need ordering"),
            NodeKind::Final => panic!("AstFinal should not need ordering"),
            NodeKind::InitialAutomatic
            | NodeKind::Always
            | NodeKind::AlwaysObserved
            | NodeKind::AlwaysReactive
            | NodeKind::CoverToggle => self.iterate_logic(nodep),
            NodeKind::AlwaysPre => {
                assert!(!self.in_pre, "Should not nest");
                let saved = self.in_pre;
                self.in_pre = true;
                self.iterate_logic(nodep);
                self.in_pre = saved;
            }
            NodeKind::AlwaysPost => {
                assert!(!self.in_post, "Should not nest");
                let saved = self.in_post;
                self.in_post = true;
                self.iterate_logic(nodep);
                self.in_post = saved;
            }
            //--- Ignored nodes
            NodeKind::Var => {}
            NodeKind::VarScope | NodeKind::Cell | NodeKind::TypeTable | NodeKind::Class => {
                panic!("Should not reach V3Order")
            }
            // Calls to DPI exports handled with AstCCall. Every other impure function must
            // have been inlined in V3Task.
            NodeKind::CFunc => {}
            _ => self.iterate_children(nodep),
        }
    }

    /// V3OrderGraphBuilder.cpp `visit(AstActive*)`
    fn visit_active(&mut self, nodep: NodeId) {
        assert!(self.scopep.is_some(), "AstActive not under AstScope");
        assert!(self.logic_vxp.is_none(), "AstActive under logic");
        assert!(
            !self.in_clocked && self.domainp.is_none() && self.hybridp.is_none(),
            "Should not nest"
        );

        let saved_domainp = self.domainp;
        let saved_hybridp = self.hybridp;
        let saved_in_clocked = self.in_clocked;

        let sen_treep = self.ast.active_data(nodep).sentreep.expect("sentreep");

        self.in_clocked = has_clocked(self.ast, sen_treep);

        // Combinational and hybrid logic will have it's domain assigned based on the driver
        // domains. For clocked logic, we already know its domain. Hybrid logic also includes
        // additional sensitivities.
        if has_hybrid(self.ast, sen_treep) {
            self.hybridp = self.active_domainp;
            // Mark AstVarScopes that are explicit sensitivities
            self.user3.clear();
            let ast = self.ast;
            let user3 = &mut self.user3;
            au::foreach(ast, sen_treep, &mut |n| {
                if ast.kind(n) == NodeKind::VarRef {
                    user3.insert(ast.var_ref_data(n).var_scopep.expect("varScopep"));
                }
            });
            self.read_triggers_excludes_user3 = true;
        } else {
            if !has_combo(self.ast, sen_treep) {
                self.domainp = self.active_domainp;
            }
            // Always triggers
            self.read_triggers_excludes_user3 = false;
        }

        // Analyze logic underneath
        self.iterate_children(nodep);

        self.domainp = saved_domainp;
        self.hybridp = saved_hybridp;
        self.in_clocked = saved_in_clocked;
    }

    /// V3OrderGraphBuilder.cpp `visit(AstNodeVarRef*)`
    fn visit_var_ref(&mut self, nodep: NodeId) {
        assert!(self.scopep.is_some(), "AstVarRef not under scope");
        assert!(self.logic_vxp.is_some(), "AstVarRef not under logic");
        let d = self.ast.var_ref_data(nodep);
        let varscp = d
            .var_scopep
            .expect("Var didn't get varscoped in V3Scope.cpp");
        let access = d.access;
        let varp = d.varp.expect("varp");
        // Reading a covergroup 'ref' formal reads whatever it was bound to at construction.
        if self.cg_ref_boundp.is_some() && self.ast.var_data(varp).covergroup_ref_member {
            // Covergroup params are considered const-ref
            assert!(access.is_read_only(), "covergroup ref argument is written");
            let bound = self.cg_ref_boundp.clone().unwrap_or_default();
            for boundp in bound {
                self.account_var_access(boundp, VAccess::READ);
            }
        } else {
            self.account_var_access(varscp, access);
        }
    }

    /// V3OrderGraphBuilder.cpp `visit(AstCMethodCall*)`: a covergroup sample() is not inlined
    /// and may read design signals through cross-scope references held by the covergroup.
    fn visit_c_method_call(&mut self, nodep: NodeId) {
        self.iterate_children(nodep);
        let Some(funcp) = self.ast.c_call_data(nodep).funcp else {
            return;
        };
        if !self.ast.c_func_data(funcp).is_covergroup_sample {
            return;
        }
        // Since sample is a built-in, we never expect recursion.
        assert!(
            self.cg_ref_boundp.is_none(),
            "Covergroup sample() calls another sample()"
        );
        // CovergroupRefBindings::forSample: only the empty (no bindings) state is ported.
        let saved = self.cg_ref_boundp.take();
        self.cg_ref_boundp = Some(Vec::new());
        self.iterate_children(funcp);
        self.cg_ref_boundp = saved;
    }

    /// V3OrderGraphBuilder.cpp `accountVarAccess`: add the graph edges for one access of one
    /// variable.
    fn account_var_access(&mut self, varscp: NodeId, access: VAccess) {
        let logic_vxp = self.logic_vxp.expect("logic");
        let varp = self.ast.var_scope_data(varscp).varp.expect("varp");

        // Check whether this variable was already generated/consumed in the same logic. We
        // don't want to add extra edges if the logic has many usages of the same variable,
        // so only proceed on first encounter.
        let usage = self.user2.get(&varscp).copied().unwrap_or(0);
        let prev_gen = usage & VU_GEN != 0;
        let prev_con = usage & VU_CON != 0;

        // Compute whether the variable is produced (written) here
        let gen_ =
            !prev_gen && access.is_write_or_rw() && !self.ast.var_data(varp).ignore_sched_write;

        // Compute whether the value is consumed (read) here
        let mut con = false;
        if !prev_con && access.is_read_or_rw() {
            con = true;
            if (prev_gen || gen_) && !self.in_clocked {
                // Dangerous assumption (V3OrderGraphBuilder.cpp):
                // If a variable is consumed in the same combinational process that produced it
                // earlier, consider it something like `foo = 1; foo = foo + 1` and still
                // optimize.
                con = false;
            }
            if !self.in_clocked {
                // Ignored reads and references from within covergroups do not
                // add to the combinational sensitivity of the block
                if self.force_read_edge_ignores.contains(&varscp) || self.cg_ref_boundp.is_some() {
                    con = false;
                }
            }
        }

        // Variable is produced
        if gen_ {
            *self.user2.entry(varscp).or_insert(0) |= VU_GEN;
            if self.in_post {
                if !self.ast.var_data(varp).ignore_post_write {
                    // Edge from producing LogicVertex -> produced VarStdVertex
                    let var_vxp = self.get_var_vertex(varscp, VarVertexType::Std);
                    self.graph.add_hard_edge(logic_vxp, var_vxp, WEIGHT_NORMAL);
                }
                let post_vxp = self.get_var_vertex(varscp, VarVertexType::Post);
                // Edge from produced VarPostVertex -> to producing LogicVertex
                self.graph.add_hard_edge(post_vxp, logic_vxp, WEIGHT_POST);
            } else if !self.in_clocked {
                // Combinational logic
                let var_vxp = self.get_var_vertex(varscp, VarVertexType::Std);
                self.graph.add_hard_edge(logic_vxp, var_vxp, WEIGHT_NORMAL);
                let post_vxp = self.get_var_vertex(varscp, VarVertexType::Post);
                self.graph.add_hard_edge(post_vxp, logic_vxp, WEIGHT_POST);
            } else if self.in_pre {
                // AstAlwaysPre
                let ord_vxp = self.get_var_vertex(varscp, VarVertexType::Pord);
                self.graph.add_hard_edge(logic_vxp, ord_vxp, WEIGHT_NORMAL);
                let var_vxp = self.get_var_vertex(varscp, VarVertexType::Std);
                self.graph.add_hard_edge(logic_vxp, var_vxp, WEIGHT_NORMAL);
            } else {
                // Sequential (clocked) logic
                let ord_vxp = self.get_var_vertex(varscp, VarVertexType::Pord);
                self.graph.add_hard_edge(ord_vxp, logic_vxp, WEIGHT_NORMAL);
                let var_vxp = self.get_var_vertex(varscp, VarVertexType::Std);
                self.graph.add_hard_edge(logic_vxp, var_vxp, WEIGHT_NORMAL);
            }
        }

        // Variable is consumed
        if con {
            *self.user2.entry(varscp).or_insert(0) |= VU_CON;
            if self.in_post {
                if !self.ast.var_data(varp).ignore_post_read
                    && self.read_triggers_comb_logic(varscp)
                {
                    // Ignore explicit sensitivities
                    let var_vxp = self.get_var_vertex(varscp, VarVertexType::Std);
                    self.graph.add_hard_edge(var_vxp, logic_vxp, WEIGHT_MEDIUM);
                }
            } else if !self.in_clocked {
                // Combinational logic
                if self.read_triggers_comb_logic(varscp) {
                    let var_vxp = self.get_var_vertex(varscp, VarVertexType::Std);
                    self.graph.add_hard_edge(var_vxp, logic_vxp, WEIGHT_MEDIUM);
                }
            } else if self.in_pre {
                // AstAlwaysPre logic. Cutable (vs the producer) as there's only one such
                // consumer, but may be many producers
                let pre_vxp = self.get_var_vertex(varscp, VarVertexType::Pre);
                self.graph.add_soft_edge(pre_vxp, logic_vxp, WEIGHT_PRE);
            } else {
                // Sequential (clocked) logic
                let pre_vxp = self.get_var_vertex(varscp, VarVertexType::Pre);
                self.graph.add_hard_edge(logic_vxp, pre_vxp, WEIGHT_NORMAL);
                let post_vxp = self.get_var_vertex(varscp, VarVertexType::Post);
                self.graph.add_hard_edge(logic_vxp, post_vxp, WEIGHT_POST);
            }
        }
    }
}

/// `V3Order::buildOrderGraph` (V3OrderGraphBuilder.cpp:429).
fn build_order_graph<'b>(
    ast: &Ast,
    trig_kit: &'b TriggerKit,
    trig_vscp: Option<NodeId>,
    coll: &[&mut LogicByScope],
    parallel: bool,
) -> OrderGraph<'b> {
    assert!(!parallel, "parallel (MTask) ordering is not ported");
    let mut b = OrderGraphBuilder {
        ast,
        graph: OrderGraph {
            g: Graph::new(),
            domains: Domains::default(),
            trig_kit,
            trig_vscp,
        },
        order_user: HashMap::new(),
        user2: HashMap::new(),
        user3: HashSet::new(),
        logic_vxp: None,
        scopep: None,
        active_domainp: None,
        domainp: None,
        hybridp: None,
        in_clocked: false,
        in_pre: false,
        in_post: false,
        read_triggers_excludes_user3: false,
        force_read_edge_ignores: VarScopeSet::new(),
        parallel,
        cg_ref_boundp: None,
    };
    let _ = b.parallel;
    // Build the graph
    for lbsp in coll {
        for entry in lbsp.iter() {
            b.scopep = Some(entry.scopep);
            b.active_domainp = Some(b.graph.domains.domainp(&entry.triggers));
            b.iterate(entry.activep);
            b.scopep = None;
            b.active_domainp = None;
        }
    }
    b.graph
}

// ---------------------------------------------------------------------------------------
// V3Order.cpp

/// `V3Order::orderOrderGraph`
fn order_order_graph(graph: &mut OrderGraph<'_>, ctx: &mut Ctx) {
    // Break cycles. Note that the OrderGraph only contains cuttable cycles (soft
    // constraints). Actual logic loops must have been eliminated by the introduction of
    // Hybid sensitivity expressions, before invoking ordering (e.g. in V3SchedAcyclic).
    let f_acyc_simp = ctx.opts.fopt("acyc-simp");
    let mut errors: Vec<String> = Vec::new();
    graph
        .g
        .acyclic(Graph::follow_always_true, f_acyc_simp, &mut |m| {
            errors.push(m)
        });
    for m in errors {
        ctx.diag.emit(
            carc_util::error::Severity::Error,
            None,
            carc_util::FileLineId::NONE,
            &m,
        );
    }

    // Assign ranks so we know what to follow, then sort vertices and edges by that ordering
    graph.g.order();
}

// ---------------------------------------------------------------------------------------
// V3OrderProcessDomains.cpp

/// `V3OrderProcessDomains::processDomains` + its constructor: assign vertices to their
/// sensitivity domains and delete logic that is never triggered.
fn process_domains(
    ast: &mut Ast,
    graph: &mut OrderGraph<'_>,
    external_triggers: &ExternalTriggersProvider<'_>,
) {
    // Logic never triggered and can be deleted
    let mut untriggered: Vec<VertexId> = Vec::new();

    // The graph is already in topological order, so can walk vertices once
    for vtx in graph.g.vertex_ids() {
        // Sequential logic already has its domain set
        if graph.g.v(vtx).domainp.is_some() {
            continue;
        }

        // The triggers of the current vertex
        let mut triggers: BTreeSet<u32> = BTreeSet::new();

        let is_logic = matches!(graph.g.v(vtx).kind, OrderKind::Logic { .. });

        // For logic vertices, start with the explicit hybrid sensitivities, if any
        if let OrderKind::Logic {
            hybridp: Some(hybridp),
            ..
        } = graph.g.v(vtx).kind
        {
            triggers.extend(graph.domains.triggers(hybridp).iter().copied());
        }

        // For each incoming edge, union the source vertex's domain into the current domain
        for edge in graph.g.in_edges(vtx).collect::<Vec<_>>() {
            let from_vtx = graph.g.from(edge);
            // Cut edge
            if graph.g.weight(edge) == 0 {
                continue;
            }
            // some edges can be ignored as they only encode ordering constraints
            if !graph.g.v(from_vtx).domain_matters() {
                continue;
            }

            // Add driver's domains
            let from_domainp = graph.g.v(from_vtx).domainp.expect("driver domain not set");
            triggers.extend(graph.domains.triggers(from_domainp).iter().copied());

            // Add in any external domains of variables
            if let OrderKind::Var { vscp, .. } = graph.g.v(from_vtx).kind {
                external_triggers(ast, vscp, &mut triggers);
            }
        }

        // Set the domain of the vertex
        let domainp = graph.domains.domainp(&triggers);
        graph.g.v_mut(vtx).domainp = Some(domainp);

        // If nothing triggers this vertex, we can delete the corresponding logic
        if graph.domains.triggers(domainp).is_empty() && is_logic {
            untriggered.push(vtx);
        }
    }

    // Delete logic that is never triggered
    for lvtx in untriggered {
        if let OrderKind::Logic { nodep, .. } = graph.g.v(lvtx).kind {
            let dom = graph.g.v(lvtx).domainp.expect("domain");
            assert!(
                graph.domains.triggers(dom).is_empty(),
                "Deleted logic should not be triggered"
            );
            ast.unlink_fr_back_nolink(nodep);
            ast.delete_tree(nodep);
        }
        graph.g.unlink_delete_vertex(lvtx);
    }
}

// ---------------------------------------------------------------------------------------
// V3OrderMoveGraph.{h,cpp}

/// `OrderMoveVertex`
struct MoveVertex {
    /// The corresponding logic vertex, or None if this MoveVertex stands for a variable vertex
    logicp: Option<VertexId>,
    /// DomScope this vertex is under (index into `MoveDomScopes::scopes`)
    dom_scope: usize,
}
impl VertexData for MoveVertex {}

struct MoveEdge;
impl EdgeData for MoveEdge {}

type MoveGraph = Graph<MoveVertex, MoveEdge>;

/// `OrderMoveDomScope`: information stored for each unique (domain, scope) pair.
struct MoveDomScope {
    /// Ready vertices in this domain/scope
    ready_vertices: VecDeque<VertexId>,
    /// True if DomScope is already on the global ready list
    is_on_list: bool,
    domainp: DomainId,
}

/// The `OrderMoveDomScope::s_dsMap` static, owned by one `order` invocation.
#[derive(Default)]
struct MoveDomScopes {
    scopes: Vec<MoveDomScope>,
    map: HashMap<(DomainId, Option<NodeId>), usize>,
}

impl MoveDomScopes {
    /// `OrderMoveDomScope::getOrCreate`
    fn get_or_create(&mut self, domainp: DomainId, scopep: Option<NodeId>) -> usize {
        if let Some(&i) = self.map.get(&(domainp, scopep)) {
            return i;
        }
        let i = self.scopes.len();
        self.scopes.push(MoveDomScope {
            ready_vertices: VecDeque::new(),
            is_on_list: false,
            domainp,
        });
        self.map.insert((domainp, scopep), i);
        i
    }
}

/// `VEdgeType::exclusiveEdge` (V3AstAttr.h:1670)
fn exclusive_edge(a: VEdgeType, b: VEdgeType) -> bool {
    (a == VEdgeType::POSEDGE && b == VEdgeType::NEGEDGE)
        || (a == VEdgeType::NEGEDGE && b == VEdgeType::POSEDGE)
}

/// `OrderMoveGraphBuilder`
struct OrderMoveGraphBuilder<'a, 'b, 'c> {
    ast: &'a Ast,
    order_graph: &'a OrderGraph<'b>,
    move_graph: MoveGraph,
    dom_scopes: &'c mut MoveDomScopes,
    /// OrderLogicVertex::userp -> its OrderMoveVertex
    logic_move: HashMap<VertexId, VertexId>,
    /// OrderVarVertex::userp -> DomainMap (domain -> move vertex of the (var, domain) pair)
    domain_maps: HashMap<VertexId, HashMap<DomainId, Option<VertexId>>>,
}

impl OrderMoveGraphBuilder<'_, '_, '_> {
    /// `OrderMoveVertex::OrderMoveVertex`
    fn new_move_vertex(&mut self, lvtx: Option<VertexId>, domainp: DomainId) -> VertexId {
        let scopep = lvtx.map(|l| match self.order_graph.g.v(l).kind {
            OrderKind::Logic { scopep, .. } => scopep,
            _ => unreachable!("logic vertex expected"),
        });
        if let Some(l) = lvtx {
            assert!(
                self.order_graph.g.v(l).domainp == Some(domainp),
                "Wrong domain for Move vertex"
            );
        }
        let dom_scope = self.dom_scopes.get_or_create(domainp, scopep);
        self.move_graph.add_vertex(MoveVertex {
            logicp: lvtx,
            dom_scope,
        })
    }

    /// `OrderMoveGraphBuilder::domainsExclusive`: true if we can prove that both 'from' and
    /// 'to' cannot both be active on the same evaluation (e.g. `posedge clk` vs `negedge clk`).
    fn domains_exclusive(&self, fromp: DomainId, top: DomainId) -> bool {
        let from_triggers = self.order_graph.domains.triggers(fromp);
        let to_triggers = self.order_graph.domains.triggers(top);
        if from_triggers.len() != 1 || to_triggers.len() != 1 {
            return false;
        }
        let Some(from_sen) = self
            .order_graph
            .trig_sen_itemp(*from_triggers.first().unwrap())
        else {
            return false;
        };
        let Some(to_sen) = self
            .order_graph
            .trig_sen_itemp(*to_triggers.first().unwrap())
        else {
            return false;
        };
        let varref_scope = |sen: NodeId| -> Option<Option<NodeId>> {
            let r = self.ast.op(sen, 1)?;
            match self.ast.kind(r) {
                NodeKind::VarRef => Some(self.ast.var_ref_data(r).var_scopep),
                _ => None,
            }
        };
        let Some(from_vscp) = varref_scope(from_sen) else {
            return false;
        };
        let Some(to_vscp) = varref_scope(to_sen) else {
            return false;
        };
        // We know nothing about the relationship between different clocks here,
        // so only proceed if strictly the same clock.
        if from_vscp != to_vscp {
            return false;
        }
        exclusive_edge(
            self.ast.sen_item_data(from_sen).edge_type,
            self.ast.sen_item_data(to_sen).edge_type,
        )
    }

    fn add_edge(&mut self, srcp: VertexId, dstp: VertexId) {
        self.move_graph.add_edge(srcp, dstp, 1, false, MoveEdge);
    }

    /// `OrderMoveGraphBuilder::iterateLogicVertex`
    fn iterate_logic_vertex(&mut self, lvtx: VertexId) {
        let domainp = self.order_graph.g.v(lvtx).domainp.expect("domain");
        let l_move = self.logic_move[&lvtx];
        // Search forward from lvtx, making new edges from l_move forward
        for edge in self.order_graph.g.out_edges(lvtx).collect::<Vec<_>>() {
            if self.order_graph.g.weight(edge) == 0 {
                continue; // Was cut
            }
            // OrderGraph is a bipartite graph, so we know it's an OrderVarVertex
            let vvtx = self.order_graph.g.to(edge);

            // Look up OrderMoveVertex for this domain on this variable
            let map = self.domain_maps.get_mut(&vvtx).expect("var domain map");
            let v_move = match map.get(&domainp) {
                Some(&m) => m,
                None => {
                    map.insert(domainp, None);
                    // On first encounter, visit downstream logic dependent on this (var, domain)
                    let m = self.iterate_var_vertex(vvtx, domainp);
                    self.domain_maps
                        .get_mut(&vvtx)
                        .expect("var domain map")
                        .insert(domainp, m);
                    m
                }
            };

            // If no downstream dependents from this variable, then there is no need to add
            // this variable as a dependent.
            let Some(v_move) = v_move else { continue };

            // Add this (variable, domain) as dependent of the logic that writes it.
            self.add_edge(l_move, v_move);
        }
    }

    /// `OrderMoveGraphBuilder::iterateVarVertex`: return the OrderMoveVertex for this
    /// (var, domain) pair, iff it has downstream dependencies, otherwise None.
    fn iterate_var_vertex(&mut self, vvtx: VertexId, domainp: DomainId) -> Option<VertexId> {
        let mut v_move: Option<VertexId> = None;
        // Search forward from vvtx, making new edges from v_move forward
        for edge in self.order_graph.g.out_edges(vvtx).collect::<Vec<_>>() {
            if self.order_graph.g.weight(edge) == 0 {
                continue; // Was cut
            }
            // OrderGraph is a bipartite graph, so we know it's an OrderLogicVertex
            let lvtx = self.order_graph.g.to(edge);
            let l_domain = self.order_graph.g.v(lvtx).domainp.expect("domain");

            // Do not construct dependencies across exclusive domains.
            if self.domains_exclusive(domainp, l_domain) {
                continue;
            }

            // there is a path from this vvtx to a logic vertex. Add the new edge.
            let vm = match v_move {
                Some(m) => m,
                None => {
                    let m = self.new_move_vertex(None, domainp);
                    v_move = Some(m);
                    m
                }
            };
            let l_move = self.logic_move[&lvtx];
            self.add_edge(vm, l_move);
        }
        v_move
    }
}

/// `OrderMoveGraph::build`: slightly coarsened representation of the dependencies in the
/// OrderGraph, used to drive serialization.
fn build_move_graph(
    ast: &Ast,
    order_graph: &OrderGraph<'_>,
    dom_scopes: &mut MoveDomScopes,
) -> MoveGraph {
    let mut b = OrderMoveGraphBuilder {
        ast,
        order_graph,
        move_graph: MoveGraph::new(),
        dom_scopes,
        logic_move: HashMap::new(),
        domain_maps: HashMap::new(),
    };
    // For each logic vertex, make a OrderMoveVertex, for each variable vertex, allocate
    // storage
    for vtx in order_graph.g.vertex_ids() {
        if matches!(order_graph.g.v(vtx).kind, OrderKind::Logic { .. }) {
            let domainp = order_graph.g.v(vtx).domainp.expect("domain");
            let m = b.new_move_vertex(Some(vtx), domainp);
            b.logic_move.insert(vtx, m);
        } else {
            // This is an OrderVarVertex
            b.domain_maps.insert(vtx, HashMap::new());
        }
    }
    // Build edges between logic vertices
    for vtx in order_graph.g.vertex_ids() {
        if matches!(order_graph.g.v(vtx).kind, OrderKind::Logic { .. }) {
            b.iterate_logic_vertex(vtx);
        }
    }
    b.move_graph
        .remove_redundant_edges_sum(Graph::follow_always_true);
    b.move_graph.user_clear_vertices();
    b.move_graph
}

/// `OrderMoveGraphSerializer`
struct OrderMoveGraphSerializer<'a> {
    dom_scopes: &'a mut MoveDomScopes,
    /// List of DomScopes which have ready vertices
    ready_dom_scopes: Vec<usize>,
    /// Next DomScope to yield from
    next_dom_scope: Option<usize>,
}

impl<'a> OrderMoveGraphSerializer<'a> {
    fn new(move_graph: &mut MoveGraph, dom_scopes: &'a mut MoveDomScopes) -> Self {
        // Set V3GraphVertex::user() to the number of incoming edges (upstream dependencies)
        for vtx in move_graph.vertex_ids() {
            let n_deps = move_graph.in_edges(vtx).count() as u32;
            move_graph.set_user(vtx, n_deps);
        }
        Self {
            dom_scopes,
            ready_dom_scopes: Vec::new(),
            next_dom_scope: None,
        }
    }

    fn ready(&mut self, g: &mut MoveGraph, vtx: VertexId) {
        assert!(
            g.user(vtx) == 0,
            "'ready' called on vertex with pending dependencies"
        );
        if g.v(vtx).logicp.is_some() {
            // Add this vertex to the ready list of its DomScope
            let ds = g.v(vtx).dom_scope;
            let dom_scope = &mut self.dom_scopes.scopes[ds];
            dom_scope.ready_vertices.push_back(vtx);
            // Add the DomScope to the global ready list if not there yet
            if !dom_scope.is_on_list {
                dom_scope.is_on_list = true;
                self.ready_dom_scopes.push(ds);
            }
        } else {
            // This is a bit nonsense at this point, but equivalent to the old version.
            // Remove dependency on vertex we are returning.
            for edge in g.out_edges(vtx).collect::<Vec<_>>() {
                let d_vtx = g.to(edge);
                let n_deps = g.user(d_vtx) - 1;
                g.set_user(d_vtx, n_deps);
                if n_deps == 0 {
                    self.ready(g, d_vtx);
                }
            }
        }
    }

    /// Add a seed vertex to the ready lists
    fn add_seed(&mut self, g: &mut MoveGraph, vtx: VertexId) {
        self.ready(g, vtx);
    }

    fn get_next(&mut self, g: &mut MoveGraph) -> Option<VertexId> {
        if self.next_dom_scope.is_none() {
            self.next_dom_scope = self.ready_dom_scopes.first().copied();
        }
        // If nothing is ready, we are done
        let curr = self.next_dom_scope?;

        // Remove vertex from ready list under the DomScope. This is the vertex we are
        // returning.
        let m_vtx = self.dom_scopes.scopes[curr]
            .ready_vertices
            .pop_front()
            .expect("DomScope on ready list, but has no ready vertices");

        // Nonsense, but what we used to do
        if self.dom_scopes.scopes[curr].ready_vertices.is_empty() {
            self.dom_scopes.scopes[curr].is_on_list = false;
            let pos = self
                .ready_dom_scopes
                .iter()
                .position(|&d| d == curr)
                .expect("DomScope on list");
            self.ready_dom_scopes.remove(pos);
        }

        // Remove dependency on vertex we are returning. This might add vertices to the
        // current ready list.
        for edge in g.out_edges(m_vtx).collect::<Vec<_>>() {
            let d_vtx = g.to(edge);
            let n_deps = g.user(d_vtx) - 1;
            g.set_user(d_vtx, n_deps);
            if n_deps == 0 {
                self.ready(g, d_vtx);
            }
        }

        // If no more ready vertices in the current DomScope, prefer to continue with a new
        // scope under the same domain.
        if self.dom_scopes.scopes[curr].ready_vertices.is_empty() {
            self.next_dom_scope = None;
            let curr_domain = self.dom_scopes.scopes[curr].domainp;
            for &ds in &self.ready_dom_scopes {
                if self.dom_scopes.scopes[ds].domainp == curr_domain {
                    self.next_dom_scope = Some(ds);
                    break;
                }
            }
        }

        // Finally yield the selected vertex
        Some(m_vtx)
    }
}

// ---------------------------------------------------------------------------------------
// V3OrderCFuncEmitter.h

/// `V3OrderCFuncEmitter`: constructs AstCFuncs from a sequence of OrderLogicVertex's.
struct OrderCFuncEmitter {
    /// The trigger vector the ordered logic is sensitive to
    trig_vscp: Option<NodeId>,
    /// Name component to add to function - must be unique
    tag: String,
    /// True if creating slow functions
    slow: bool,
    /// Whether to split functions
    split: bool,
    /// Size of code emitted so far in the current function - for splitting
    size: usize,
    /// Maximum size of code per function
    split_size: usize,
    prof_cfuncs: bool,
    /// Current function being populated
    funcp: Option<NodeId>,
    /// Function ordinals to ensure unique names
    func_nums: HashMap<(NodeId, String), u32>,
    /// The resulting ordered CFuncs with the trigger conditions needed to call them
    result: Vec<(NodeId, DomainId)>,
}

/// `FileLine::profileFuncname` (FileLine.cpp:350)
fn profile_funcname(ctx: &Ctx, fl: carc_util::FileLineId) -> String {
    let file = ctx.diag.files.filename(fl);
    let base = file.rsplit('/').next().unwrap_or(file);
    let no_ext = base.split('.').next().unwrap_or(base);
    let mut name: String = no_ext
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    name.push_str(&format!("__l{}", ctx.diag.files.last_lineno(fl)));
    name
}

impl OrderCFuncEmitter {
    fn new(ctx: &Ctx, trig_vscp: Option<NodeId>, tag: &str, slow: bool) -> Self {
        let prof_cfuncs = ctx.opts.flag("prof-cfuncs");
        let limit = ctx.opts.int("output-split-cfuncs");
        Self {
            trig_vscp,
            tag: tag.to_string(),
            slow,
            split: limit != 0,
            size: 0,
            split_size: if prof_cfuncs {
                // Don't want to split with procCFuncs
                usize::MAX
            } else if limit != 0 {
                // Otherwise split at the specified size (- 1, so we can do >= comparison)
                (limit as usize).wrapping_sub(1)
            } else {
                usize::MAX
            },
            prof_cfuncs,
            funcp: None,
            func_nums: HashMap::new(),
            result: Vec::new(),
        }
    }

    /// Create a unique name for a new function
    fn cfunc_name(
        &mut self,
        ast: &Ast,
        ctx: &Ctx,
        flp: carc_util::FileLineId,
        scopep: NodeId,
        modp: NodeId,
        hybrid: bool,
        comb: bool,
    ) -> String {
        let mut name = format!("_{}", self.tag);
        name += if hybrid {
            "_hybrid"
        } else if comb {
            "_comb"
        } else {
            "_sequent"
        };
        name += &format!("__{}", au::scope_name_dotless(ast, scopep));
        let n = self.func_nums.entry((modp, name.clone())).or_insert(0);
        name += &format!("__{}", *n);
        *n += 1;
        if self.prof_cfuncs {
            name += &format!("__PROF__{}", profile_funcname(ctx, flp));
        }
        name
    }

    /// Force the creation of a new function
    fn force_new_function(&mut self) {
        self.size = 0;
        self.funcp = None;
    }

    /// Retrieve list of statements which when executed will call the constructed functions
    fn get_stmts(&mut self, ast: &mut Ast, netlist: NodeId, domains: &Domains) -> Option<NodeId> {
        // The resulting list of statements we are constructing here
        let mut stmtsp: Option<NodeId> = None;
        // Current AstIf doing the trigger condition check
        let mut currp: Option<NodeId> = None;
        // The domain of the previously emitted logic
        let mut prev_domainp: Option<DomainId> = None;
        // Call each function under an AstIf that checks for the trigger condition
        for (cfuncp, domainp) in std::mem::take(&mut self.result) {
            // Create a new AstIf if the trigger is different
            if prev_domainp != Some(domainp) {
                prev_domainp = Some(domainp);
                let trig_vscp = self.trig_vscp.expect("trigger vector");
                let flp = ast.fileline(trig_vscp);
                let indices: Vec<u32> = domains.triggers(domainp).iter().copied().collect();
                // new AstTriggered{flp, trigVscp, indices} (V3AstNodes.cpp:4071)
                assert!(
                    !indices.is_empty(),
                    "AstTriggered requires at least one trigger index"
                );
                let condp = ast.new_node(NodeKind::Triggered, flp);
                ast.triggered_data_mut(condp).indices = indices;
                let refp = au::new_var_ref(ast, flp, trig_vscp, VAccess::READ);
                ast.set_op(condp, 1, refp);
                au::dtype_set_basic(ast, netlist, condp, VBasicDTypeKwd::BIT);
                let ifp = au::new_if(ast, flp, condp, None, None);
                stmtsp = Some(ast.add_next(stmtsp, ifp));
                currp = Some(ifp);
            }
            // Call function when triggered
            let fl = ast.fileline(cfuncp);
            let callp = au::new_ccall(ast, fl, cfuncp);
            au::dtype_set_void(ast, netlist, callp);
            let stmt = au::make_stmt(ast, callp);
            ast.add_op(currp.expect("current if"), 2, stmt);
        }
        // Result is now spent, reset the emitter state
        self.force_new_function();
        // Return the list of statements
        stmtsp
    }

    /// Emit one logic vertex
    fn emit_logic(&mut self, ast: &mut Ast, ctx: &Ctx, graph: &OrderGraph<'_>, lvtx: VertexId) {
        let v = graph.g.v(lvtx);
        // Sensitivity domain of logic we are emitting
        let domainp = v.domainp.expect("domain");
        let OrderKind::Logic {
            nodep: logicp,
            scopep,
            hybridp,
            comb,
        } = v.kind
        else {
            unreachable!("logic vertex expected")
        };
        // If the logic is a procedure, we need to do a few special things
        let is_proc = ast.kind(logicp).is_node_procedure();

        // Some properties to consider. Suspendable processes (V3Timing) are not ported.
        let suspendable = false;
        let need_process = false;
        let slow = self.slow;

        // Put suspendable processes into individual functions on their own
        if suspendable {
            self.force_new_function();
        }
        // When profCFuncs, create a new function for each logic vertex
        if self.prof_cfuncs {
            self.force_new_function();
        }
        // If the new domain is different, force a new function as it needs to
        // be called under different trigger conditions
        if self.result.last().is_some_and(|r| r.1 != domainp) {
            self.force_new_function();
        }

        // Process procedures per statement, so we can split CFuncs within procedures.
        // Everything else is handled as a unit.
        let headp: NodeId = if !is_proc {
            // Not a procedure, handle as a unit
            ast.unlink_fr_back_nolink(logicp)
        } else {
            let stmtsp = ast
                .op(logicp, 2)
                .expect("Empty process should have been deleted earlier");
            // 'procp' is no longer needed but the OrderGraph still references it. It will
            // get deleted when deleting the AstActives in V3Order.
            ast.unlink_fr_back_with_next(stmtsp)
        };
        // Process each statement in the list starting at headp
        let mut cur = Some(headp);
        while let Some(currp) = cur {
            let nextp = ast.next(currp);
            // Unlink the current statement from the next statement (if any)
            if let Some(n) = nextp {
                ast.unlink_fr_back_with_next(n);
            }
            // Split the function if too large, but don't split suspendable processes
            if !suspendable && self.size >= self.split_size {
                self.force_new_function();
            }
            // Create a new function if we don't have a current one
            if self.funcp.is_none() {
                assert!(self.size == 0, "Should have used forceNewFunction");
                let flp = ast.fileline(currp);
                let modp = ast.scope_data(scopep).modp.expect("scope modp");
                let name = self.cfunc_name(ast, ctx, flp, scopep, modp, hybridp.is_some(), comb);
                let funcp = au::new_cfunc(
                    ast,
                    &ctx.opts,
                    flp,
                    &name,
                    scopep,
                    if suspendable { "VlCoroutine" } else { "" },
                );
                let d = ast.c_func_data_mut(funcp);
                if need_process {
                    d.need_process = true;
                }
                d.is_static = false;
                d.is_loose = true;
                d.slow = slow;
                au::scope_add_blocksp(ast, scopep, funcp);
                // Record function and sensitivity to call it with
                self.result.push((funcp, domainp));
                self.funcp = Some(funcp);
            }
            // Add the code to the current function
            au::cfunc_add_stmtsp(ast, self.funcp.expect("funcp"), currp);
            // If splitting, add in the size of the code we just added
            if self.split {
                self.size += au::node_count(ast, currp);
            }
            cur = nextp;
        }
        // Put suspendable processes into individual functions on their own
        if suspendable {
            self.force_new_function();
        }
    }
}

// ---------------------------------------------------------------------------------------
// V3OrderSerial.cpp

/// `V3Order::createSerial`
fn create_serial(
    ast: &mut Ast,
    netlist: NodeId,
    ctx: &Ctx,
    graph: &OrderGraph<'_>,
    move_graph: &mut MoveGraph,
    dom_scopes: &mut MoveDomScopes,
    tag: &str,
    slow: bool,
) -> Option<NodeId> {
    // Serializer
    let mut serializer = OrderMoveGraphSerializer::new(move_graph, dom_scopes);

    // Add initially ready vertices (those with no dependencies) to the serializer as seeds
    for vtx in move_graph.vertex_ids() {
        if move_graph.in_empty(vtx) {
            serializer.add_seed(move_graph, vtx);
        }
    }

    // Emit all logic as they become ready
    let mut emitter = OrderCFuncEmitter::new(ctx, graph.trig_vscp, tag, slow);
    let mut prev_dom_scope: Option<usize> = None;
    while let Some(m_vtx) = serializer.get_next(move_graph) {
        // We only really care about logic vertices
        if let Some(logicp) = move_graph.v(m_vtx).logicp {
            // Force a new function if the domain or scope changed, for better combining.
            let dom_scope = move_graph.v(m_vtx).dom_scope;
            if Some(dom_scope) != prev_dom_scope {
                emitter.force_new_function();
            }
            prev_dom_scope = Some(dom_scope);
            // Emit the logic under this vertex
            emitter.emit_logic(ast, ctx, graph, logicp);
        }
        // Can delete the vertex now
        move_graph.unlink_delete_vertex(m_vtx);
    }

    // Delete the remaining variable vertices
    for vtx in move_graph.vertex_ids() {
        if move_graph.v(vtx).logicp.is_none() {
            move_graph.unlink_delete_vertex(vtx);
        }
    }

    emitter.get_stmts(ast, netlist, &graph.domains)
}

// ---------------------------------------------------------------------------------------
// V3Order.cpp `V3Order::order`

/// `V3Order::order` (V3Order.cpp:77). Orders the given logic into a new function and returns
/// it, or `None` if there is no resulting logic. `parallel` (MTask) ordering is not ported.
#[allow(clippy::too_many_arguments)]
pub fn order(
    ast: &mut Ast,
    netlist: NodeId,
    ctx: &mut Ctx,
    lbsps: &mut [&mut LogicByScope],
    trig_kit: &TriggerKit,
    trig_vscp: Option<NodeId>,
    _cg_ref_bindings: &CovergroupRefBindings,
    tag: &str,
    parallel: bool,
    slow: bool,
    external_triggers: &ExternalTriggersProvider<'_>,
) -> Option<NodeId> {
    assert!(!parallel, "V3Order::createParallel is not ported");
    // Build the OrderGraph
    let mut graph = build_order_graph(ast, trig_kit, trig_vscp, lbsps, parallel);
    // Order it
    order_order_graph(&mut graph, ctx);
    // Assign sensitivity domains to combinational logic
    process_domains(ast, &mut graph, external_triggers);
    // Build the move graph
    let mut dom_scopes = MoveDomScopes::default();
    let mut move_graph = build_move_graph(ast, &graph, &mut dom_scopes);

    // The ordered statements, if there are any
    let mut stmtsp: Option<NodeId> = None;
    if !move_graph.empty() {
        stmtsp = create_serial(
            ast,
            netlist,
            ctx,
            &graph,
            &mut move_graph,
            &mut dom_scopes,
            tag,
            slow,
        );
        // Should have consumed all vertices
        assert!(
            move_graph.empty(),
            "Unconsumed vertices remain in OrderMoveGraph"
        );
    }

    // Dispose of the remnants of the inputs
    for lbsp in lbsps.iter_mut() {
        lbsp.delete_actives(ast, false);
    }

    // If there is no resulting logic, then don't create an empty function
    let stmtsp = stmtsp?;

    // Create the result function
    let flp = ast.fileline(netlist);
    let scope_topp = top_scope_scopep(ast, netlist);
    let funcp = au::new_cfunc(
        ast,
        &ctx.opts,
        flp,
        &format!("_eval_body__{tag}"),
        scope_topp,
        "",
    );
    let d = ast.c_func_data_mut(funcp);
    d.dont_combine = true;
    d.is_static = false;
    d.is_loose = true;
    d.slow = slow;
    d.is_const = carc_ast::VBoolOrUnknown::FALSE;
    d.decl_private = true;
    au::scope_add_blocksp(ast, scope_topp, funcp);

    // Assemble the body
    au::cfunc_add_stmtsp(ast, funcp, stmtsp);

    // Done
    Some(funcp)
}
