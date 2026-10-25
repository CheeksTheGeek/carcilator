// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Port of V3Sched.h (Verilator 5.053 rev 1838b6ed0): `LogicByScope`, `LogicClasses`,
//! `LogicRegions`, `LogicReplicas`, `TimingKit`, `VirtIfaceTriggers`,
//! `CovergroupRefBindings`, plus the `AstSenTree` / `AstSenItem` predicates and
//! `AstActive` constructor the scheduler uses.
//!
//! `TriggerKit` lives in [`crate::v3_sched_trigger`].

use std::collections::{BTreeSet, HashMap};

use carc_ast::{Ast, NodeId, NodeKind, VEdgeType};
use carc_util::FileLineId;

// ---------------------------------------------------------------------------------------
// AstSenTree / AstSenItem predicates (V3AstNodeOther.h:1976, V3AstNodes.cpp:3872)

fn sen_items(ast: &Ast, sen_treep: NodeId) -> Vec<NodeId> {
    assert!(
        ast.op(sen_treep, 1).is_some(),
        "SENTREE without any SENITEMs under it"
    );
    ast.op_list(sen_treep, 1)
}

fn any_item(ast: &Ast, sen_treep: NodeId, f: impl Fn(VEdgeType) -> bool) -> bool {
    sen_items(ast, sen_treep)
        .into_iter()
        .any(|s| f(ast.sen_item_data(s).edge_type))
}

/// `AstSenTree::hasClocked` (`VEdgeType::clockedStmt`: ordinals CHANGED..INITIAL_NBA).
pub fn has_clocked(ast: &Ast, sen_treep: NodeId) -> bool {
    any_item(ast, sen_treep, |e| e.0 <= VEdgeType::INITIAL_NBA.0)
}
/// `AstSenTree::hasCombo` (`isComboOrStar`).
pub fn has_combo(ast: &Ast, sen_treep: NodeId) -> bool {
    any_item(ast, sen_treep, |e| {
        e == VEdgeType::COMBO || e == VEdgeType::COMBO_STAR
    })
}
pub fn has_hybrid(ast: &Ast, sen_treep: NodeId) -> bool {
    any_item(ast, sen_treep, |e| e == VEdgeType::HYBRID)
}
pub fn has_static(ast: &Ast, sen_treep: NodeId) -> bool {
    any_item(ast, sen_treep, |e| e == VEdgeType::STATIC)
}
pub fn has_initial(ast: &Ast, sen_treep: NodeId) -> bool {
    any_item(ast, sen_treep, |e| e == VEdgeType::INITIAL)
}
pub fn has_final(ast: &Ast, sen_treep: NodeId) -> bool {
    any_item(ast, sen_treep, |e| e == VEdgeType::FINAL)
}

/// `new AstActive{fl, name, sentreep}` (V3AstNodeOther.h:481).
pub fn new_active(ast: &mut Ast, fl: FileLineId, name: &str, sen_treep: NodeId) -> NodeId {
    let id = ast.new_node(NodeKind::Active, fl);
    let d = ast.active_data_mut(id);
    d.name = name.to_string();
    d.sentreep = Some(sen_treep);
    id
}

/// `AstActive::stmtsp()` (op2).
pub fn active_stmtsp(ast: &Ast, activep: NodeId) -> Option<NodeId> {
    ast.op(activep, 2)
}

// ---------------------------------------------------------------------------------------
// LogicByScope (V3Sched.h:86)

/// An AstActive and the AstScope it is under.
#[derive(Clone, Debug)]
pub struct Entry {
    /// The scope the AstActive is under
    pub scopep: NodeId,
    /// The AstActive holding the logic
    pub activep: NodeId,
    /// Trigger indices `activep` is sensitive to
    pub triggers: BTreeSet<u32>,
}

#[derive(Default, Debug)]
pub struct LogicByScope {
    entries: Vec<Entry>,
}

impl LogicByScope {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn iter(&self) -> std::slice::Iter<'_, Entry> {
        self.entries.iter()
    }
    pub fn iter_mut(&mut self) -> std::slice::IterMut<'_, Entry> {
        self.entries.iter_mut()
    }
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
    pub fn len(&self) -> usize {
        self.entries.len()
    }
    pub fn get(&self, i: usize) -> &Entry {
        &self.entries[i]
    }

    /// `add(scopep, activep)`: add an AstActive under the given scope.
    pub fn add_active(&mut self, scopep: NodeId, activep: NodeId) {
        self.entries.push(Entry {
            scopep,
            activep,
            triggers: BTreeSet::new(),
        });
    }

    /// `add(scopep, senTreep, logicp)`: add logic, creating a new AstActive when the scope
    /// or sensitivity differ from the last entry.
    pub fn add_logic(&mut self, ast: &mut Ast, scopep: NodeId, sen_treep: NodeId, logicp: NodeId) {
        assert!(ast.back(logicp).is_none(), "Already linked");
        let need_new = match self.entries.last() {
            None => true,
            Some(e) => e.scopep != scopep || ast.active_data(e.activep).sentreep != Some(sen_treep),
        };
        if need_new {
            let fl = ast.fileline(logicp);
            let activep = new_active(ast, fl, "", sen_treep);
            self.add_active(scopep, activep);
        }
        let activep = self.entries.last().unwrap().activep;
        ast.add_op(activep, 2, logicp);
    }

    /// `clone()`: create copy, with the AstActives cloned.
    pub fn clone_lbs(&self, ast: &mut Ast) -> LogicByScope {
        let mut result = LogicByScope::new();
        for e in &self.entries {
            let c = ast.clone_tree(e.activep, false);
            result.add_active(e.scopep, c);
        }
        result
    }

    /// `deleteActives()`: delete actives (they should all be empty).
    pub fn delete_actives(&mut self, ast: &mut Ast, debug_check: bool) {
        for e in &self.entries {
            let activep = e.activep;
            if debug_check {
                for n in ast.op_list(activep, 2) {
                    assert!(
                        ast.kind(n).is_node_procedure() && ast.op(n, 2).is_none(),
                        "Leftover logic"
                    );
                }
            }
            if ast.back(activep).is_some() {
                ast.unlink_fr_back(activep).1.discard();
            }
            ast.delete_tree(activep);
        }
        self.entries.clear();
    }

    /// `foreachLogic`.
    pub fn foreach_logic(&self, ast: &Ast, f: &mut dyn FnMut(NodeId)) {
        for e in &self.entries {
            for n in ast.op_list(e.activep, 2) {
                f(n);
            }
        }
    }
}

/// Logic in the design is classified based on what can trigger its execution.
#[derive(Default, Debug)]
pub struct LogicClasses {
    pub static_: LogicByScope,
    pub initial: LogicByScope,
    pub final_: LogicByScope,
    pub comb: LogicByScope,
    pub clocked: LogicByScope,
    pub hybrid: LogicByScope,
    pub postponed: LogicByScope,
    pub observed: LogicByScope,
    pub reactive: LogicByScope,
}

/// Combinational (including hybrid) logic, and clocked logic partitioned to compute all
/// clock signals in the 'act' region.
#[derive(Default, Debug)]
pub struct LogicRegions {
    pub pre: LogicByScope,
    pub act: LogicByScope,
    pub nba: LogicByScope,
    pub obs: LogicByScope,
    pub react: LogicByScope,
}

/// Combinational (including hybrid) logic is replicated into the various scheduling regions.
#[derive(Default, Debug)]
pub struct LogicReplicas {
    pub ico: LogicByScope,
    pub act: LogicByScope,
    pub nba: LogicByScope,
    pub obs: LogicByScope,
    pub react: LogicByScope,
}

// ---------------------------------------------------------------------------------------
// TimingKit (V3Sched.h:403). V3SchedTiming is not ported, so only the "no timing" kit exists.

#[derive(Default, Debug)]
pub struct TimingKit {
    /// Actives that resume timing schedulers
    pub lbs: LogicByScope,
    /// Post updates for the trigger eval function
    pub post_updates: Option<NodeId>,
}

// ---------------------------------------------------------------------------------------
// VirtIfaceTriggers (V3Sched.h:435)

#[derive(Clone, Debug)]
pub struct VirtTriggerEntry {
    /// Interface type
    pub ifacep: NodeId,
    /// Member variable in the interface definition
    pub memberp: NodeId,
    /// VarScope to monitor
    pub vscp: NodeId,
}

#[derive(Default, Debug)]
pub struct VirtIfaceTriggers {
    pub triggers: Vec<VirtTriggerEntry>,
}

pub type VscpTrigMap = HashMap<NodeId, u32>;

// ---------------------------------------------------------------------------------------
// CovergroupRefBindings (V3Sched.h:469). Only the empty (no covergroup) state is ported.

#[derive(Default, Debug)]
pub struct CovergroupRefBindings {
    pub num_exact_calls: u32,
    pub num_union_calls: u32,
}
