// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Port of V3VariableOrder.cpp (Verilator 5.053 rev 1838b6ed0)
//!
//! Orders the module-level variables: primary IO first (source order), then
//! trivially constructible model state, then non-trivially constructible model
//! state (each sorted by stratum, roughly alignment requirement), then the rest.
//!
//! C++-emission-motivated: the whole pass. The order only decides C++ class
//! member layout (padding, cache-line alignment); it changes no semantics.
//! Not ported: `GatherMTaskWriters` (V3VariableOrder.cpp:44-95) needs
//! `AstExecGraph`/`ExecMTask`, which the scheduling lanes do not produce yet. With
//! `--threads > 1` the writers map is therefore empty and `mtask_sort_vars` puts
//! every variable in the "no affinity" group (which is exactly what Verilator
//! does for variables no MTask accesses).

use std::collections::BTreeMap;

use carc_ast::{Ast, NodeId, NodeKind};

use crate::Ctx;
use crate::late_util::op_named;

/// `MTaskIdVec`: bit-set indexed by MTask id.
type MTaskIdVec = Vec<bool>;
/// `MTaskWritersMap`: writing MTasks of each variable accessed by any MTask.
type MTaskWritersMap = std::collections::HashMap<NodeId, MTaskIdVec>;

/// V3VariableOrder.cpp:98 `VariableOrder`.
struct VariableOrder<'a> {
    /// `AstVar::user1()`: stratum.
    stratum: Vec<u64>,
    m_mtask_writers: &'a MTaskWritersMap,
}

impl VariableOrder<'_> {
    fn user1(&self, varp: NodeId) -> u64 {
        self.stratum.get(varp.index()).copied().unwrap_or(0)
    }

    // V3VariableOrder.cpp:117 `simpleSortVars`
    fn simple_sort_vars(&self, varps: &mut [NodeId]) {
        varps.sort_by_key(|&v| self.user1(v)); // stable
    }

    // V3VariableOrder.cpp:124 `mtaskSortVars`
    fn mtask_sort_vars(&mut self, ast: &mut Ast, ctx: &mut Ctx, varps: &mut Vec<NodeId>) {
        // Map from "writing MTasks" -> "variable list", for variables accessed by MTasks
        let mut m2v: BTreeMap<MTaskIdVec, Vec<NodeId>> = BTreeMap::new();
        // Variables not accessed by any MTask
        let mut no_affinity_varps: Vec<NodeId> = Vec::new();
        for &varp in varps.iter() {
            match self.m_mtask_writers.get(&varp) {
                None => no_affinity_varps.push(varp),
                Some(w) => m2v.entry(w.clone()).or_default().push(varp),
            }
        }
        varps.clear();

        // Helper: sort given vector, then append to 'varps'
        let mut sort_and_append = |this: &Self, sub: &mut Vec<NodeId>, align_first: bool| {
            this.simple_sort_vars(sub);
            let mut aligned = !align_first;
            for &varp in sub.iter() {
                // Align the first variable with instance storage
                if !aligned && is_model_state(ast, varp) {
                    ast.var_data_mut(varp).mtask_cache_line_align = true;
                    ctx.diag
                        .stats
                        .add_sum("VariableOrder, MTask aligned group starts", 1.0);
                    aligned = true;
                }
                varps.push(varp);
            }
        };

        // Add the groups in the map's deterministic key order
        let groups = m2v.len();
        for (_, mut sub) in m2v {
            sort_and_append(self, &mut sub, true);
        }
        // Finally add the variables with no known MTask affinity
        let nafc = no_affinity_varps.len();
        sort_and_append(self, &mut no_affinity_varps, false);

        ctx.diag
            .stats
            .add_sum("VariableOrder, MTask affinity groups", groups as f64);
        ctx.diag
            .stats
            .add_sum("VariableOrder, no-affinity variables", nafc as f64);
    }

    // V3VariableOrder.cpp:163 `orderModuleVars`
    fn order_module_vars(&mut self, ast: &mut Ast, ctx: &mut Ctx, modp: NodeId) {
        // Top level ports stay first, in source order (--lib-create wrapper must match original)
        let mut portps: Vec<NodeId> = Vec::new();
        // Followed by trivially constructible variables
        let mut trivps: Vec<NodeId> = Vec::new();
        // Followed by not trivially constructible variables
        let mut nontps: Vec<NodeId> = Vec::new();
        // Followed by variables that are not model state, in source order
        let mut restps: Vec<NodeId> = Vec::new();

        // Gather variables, compute stratum
        let mut cur = op_named(ast, modp, "stmtsp");
        while let Some(nodep) = cur {
            cur = ast.next(nodep);
            if ast.kind(nodep) != NodeKind::Var {
                continue;
            }
            let varp = nodep;
            if ast.var_data(varp).primary_io {
                portps.push(varp);
                continue;
            }
            if !is_model_state(ast, varp) {
                restps.push(varp);
                continue;
            }
            let vdtp = ast.dtype(varp).expect("Var without dtype");
            if is_trivially_constructible(ast, varp, vdtp) {
                trivps.push(varp);
            } else {
                nontps.push(varp);
            }

            let dtypep = ast.skip_refp_opt(vdtp).expect("Var dtype cannot skip refs");
            let sigbytes = ast.width_align_bytes(dtypep);
            let basicp = ast.basicp(dtypep);
            let kwd = basicp.map(|b| ast.basic_d_type_data(b).keyword);
            let stratum: u64 = if ast.kind(dtypep) == NodeKind::UnpackArrayDType {
                9
            } else if kwd.is_some_and(|k| k.is_string()) {
                4
            } else if kwd.is_some_and(|k| k.is_opaque()) {
                8
            } else {
                match sigbytes {
                    8 => 3,
                    4 => 2,
                    2 => 1,
                    1 => 0,
                    _ => 10,
                }
            };
            if self.stratum.len() <= varp.index() {
                self.stratum.resize(varp.index() + 1, 0);
            }
            self.stratum[varp.index()] = stratum;
        }

        // Sort them
        for which in 0..2 {
            let mut v = std::mem::take(if which == 0 { &mut trivps } else { &mut nontps });
            if !v.is_empty() {
                if ctx.opts.threads <= 1 {
                    self.simple_sort_vars(&mut v);
                } else {
                    self.mtask_sort_vars(ast, ctx, &mut v);
                }
            }
            *(if which == 0 { &mut trivps } else { &mut nontps }) = v;
        }

        // Insert them back under the module, in the new order, but at
        // the front of the list so they come out first in dumps/JSON.
        let order: Vec<NodeId> = portps
            .iter()
            .chain(&trivps)
            .chain(&nontps)
            .chain(&restps)
            .copied()
            .collect();
        for &varp in &order {
            ast.unlink_fr_back_nolink(varp);
        }
        // `prependStmtsp(list)`: prepending one by one in reverse keeps the order.
        for &varp in order.iter().rev() {
            ast.prepend_op(modp, 1, varp);
        }
    }
}

/// `AstVar::isModelState()` (V3AstNodeOther.h:2696).
fn is_model_state(ast: &Ast, varp: NodeId) -> bool {
    let d = ast.var_data(varp);
    let vt = d.var_type;
    d.direction != carc_ast::VDirection::NONE
        || vt.is_signal()
        || vt == carc_ast::VVarType::MEMBER
        || vt.is_temp()
        || vt == carc_ast::VVarType::GENVAR
}

/// `AstVar::isTriviallyConstructible()` (V3AstNodeOther.h:2700).
fn is_trivially_constructible(ast: &Ast, varp: NodeId, dtypep: NodeId) -> bool {
    !ast.var_data(varp).sc && ast.is_trivially_constructible(dtypep)
}

/// `V3VariableOrder::orderAll` (V3VariableOrder.cpp:234).
pub fn order_all(ast: &mut Ast, netlist: NodeId, ctx: &mut Ctx) {
    // Gather writing MTasks: needs AstExecGraph (not produced yet), see module doc.
    let mtask_writers = MTaskWritersMap::new();

    // Sort variables of each module
    let const_pool = ast.netlist_data(netlist).const_pool_pkgp;
    let mut cur = op_named(ast, netlist, "modulesp");
    while let Some(modp) = cur {
        cur = ast.next(modp);
        if Some(modp) == const_pool {
            continue;
        }
        let mut vo = VariableOrder {
            stratum: Vec::new(),
            m_mtask_writers: &mtask_writers,
        };
        vo.order_module_vars(ast, ctx, modp);
    }
}
