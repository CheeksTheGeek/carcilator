// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Port of V3LifePost.cpp (Verilator 5.053 rev 1838b6ed0)
//!
//! Replaces NBA shadow-variable pairs (`d`/`q` with `d = q` before and `q = d` after) by
//! the original variable when it is provably safe, and otherwise narrows the copies to the
//! words that are written. See the file header of V3LifePost.cpp for the four proof
//! obligations.
//!
//! Differences from the C++:
//! * `AstExecGraph` (output of V3Partition, only with `--threads > 1`) is not supported, as
//!   `ExecMTask`/`V3ExecGraph` are not ported. `Location::operator<` therefore reduces to the
//!   sequence-number comparison (V3LifePost.cpp:83-90, last line); meeting an `ExecGraph`
//!   panics instead of silently ordering wrongly.
//! * `netlistp->evalFuncp(VEval::NBA)` creates the eval functions on demand in V3Sched; the
//!   NBA entry point is found here by its name `_eval_nba` (`VEval::funcName`) among the
//!   top scope's entry-point `CFunc`s.
//! * The `debugCheck()`-only "first write is first" assertion (V3LifePost.cpp:253) is not ported.
//! * `Location` keeps no exec-graph or mtask pointers (see above).

use std::collections::HashMap;

use carc_ast::{Ast, DTypeTable, NodeId, NodeKind, Visitor};

use crate::Ctx;
use crate::p3util::{child, children, set_child};

/// `VL_EDATASIZE`
const VL_EDATASIZE: i32 = 32;

/// V3LifePost.cpp:72 `Location<T_Node>`; only the sequence number is needed without
/// `ExecGraph` (see module comment).
#[derive(Clone, Copy)]
struct Location {
    nodep: NodeId,
    seq_num: u32,
}

impl Location {
    /// V3LifePost.cpp:83 `operator<` ("is before")
    fn before(&self, that: &Location) -> bool {
        self.seq_num < that.seq_num
    }
}

type LocMap = HashMap<NodeId, Vec<Location>>;

/// V3LifePost.cpp:58 `LifePostDlyVisitor`
struct LifePostDlyVisitor {
    // NODE STATE
    // AstVarScope::user1()    -> bool: referenced outside _eval__nba
    // AstVarScope::user4p()   -> AstVarScope*: Replacement variable
    user1: carc_ast::UserGuard<1, bool>,
    user4: carc_ast::UserGuard<4, Option<NodeId>>,

    // STATE
    dt: DTypeTable,
    sequence: u32,
    stat_assn_del: f64,
    stat_words_saved: f64,
    reads: LocMap,
    writes: LocMap,
    assigns: Vec<Location>,
    nba_funcp: Option<NodeId>,
    in_eval_nba: bool,
}

fn vl_bitword_e(bit: i32) -> i32 {
    bit >> 5
}
fn vl_words_i(bits: i32) -> i32 {
    (bits + 31) >> 5
}

impl LifePostDlyVisitor {
    /// `AstVarRef::varScopep()`
    fn var_scopep(ast: &Ast, refp: NodeId) -> NodeId {
        ast.var_ref_data(refp)
            .var_scopep
            .expect("Scope not assigned")
    }

    // METHODS

    /// V3LifePost.cpp:127 `narrowCopies`
    fn narrow_copies(&mut self, ast: &mut Ast, postp: NodeId, d_vscp: NodeId, writes: &[Location]) {
        if !ast.is_wide(d_vscp) {
            return;
        }
        let prep = ast
            .back(writes[0].nodep)
            .filter(|b| ast.kind(*b).is_node_assign())
            .expect("write is not under an assignment");
        {
            let prep_l = child(ast, prep, "lhsp").unwrap();
            let prep_r = child(ast, prep, "rhsp").unwrap();
            let post_l = child(ast, postp, "lhsp").unwrap();
            let post_r = child(ast, postp, "rhsp").unwrap();
            assert!(
                Self::var_scopep(ast, prep_l) == Self::var_scopep(ast, post_r)
                    && Self::var_scopep(ast, prep_r) == Self::var_scopep(ast, post_l),
                "NBA shadow pre/post assignments are not reverse copies"
            );
        }

        let dwidth = ast.width(d_vscp);
        let mut lsb = dwidth;
        let mut end = 0;
        for w in &writes[1..] {
            let Some(selp) = ast.back(w.nodep).filter(|b| ast.kind(*b) == NodeKind::Sel) else {
                return;
            };
            let lsbp = child(ast, selp, "lsbp").unwrap();
            if ast.kind(lsbp) != NodeKind::Const {
                return;
            }
            let start = ast.const_i32(lsbp);
            let selw = ast.width(selp);
            if start > dwidth - selw {
                return;
            }
            lsb = lsb.min(start);
            end = end.max(start + selw);
        }
        // Copy one word-aligned range enclosing all writes, including any gaps.
        lsb = vl_bitword_e(lsb) * VL_EDATASIZE;
        end = (vl_words_i(end) * VL_EDATASIZE).min(dwidth);
        let width = end - lsb;
        if width == dwidth {
            return;
        }
        for assignp in [prep, postp] {
            let flp = ast.fileline(assignp);
            let l = child(ast, assignp, "lhsp").unwrap();
            let l = ast.unlink_fr_back_nolink(l);
            let nl = ast.new_sel_const(&mut self.dt, flp, l, lsb, width, 0);
            set_child(ast, assignp, "lhsp", nl);
            let r = child(ast, assignp, "rhsp").unwrap();
            let r = ast.unlink_fr_back_nolink(r);
            let nr = ast.new_sel_const(&mut self.dt, flp, r, lsb, width, 0);
            set_child(ast, assignp, "rhsp", nr);
            let l = child(ast, assignp, "lhsp").unwrap();
            ast.dtype_from(assignp, l);
        }
        self.stat_words_saved += f64::from(2 * (ast.width_words(d_vscp) - vl_words_i(width)));
    }

    /// V3LifePost.cpp:169 `squashAssignposts`
    fn squash_assignposts(&mut self, ast: &mut Ast) {
        let assigns = self.assigns.clone();
        for assign in &assigns {
            let rhs = child(ast, assign.nodep, "rhsp").unwrap();
            let lhs = child(ast, assign.nodep, "lhsp").unwrap();
            let d_vscp = Self::var_scopep(ast, rhs);
            let q_vscp = Self::var_scopep(ast, lhs);

            // We are considering deleting 'y', don't do it if referenced external to _eval__nba
            if self.user1.get(d_vscp) {
                continue;
            }

            let d_writes: Vec<Location> = self.writes.get(&d_vscp).cloned().unwrap_or_default();
            assert!(
                !d_writes.is_empty(),
                "NBA shadow variable read but never written"
            );

            // *** See file header for requirements ***

            // Proof (1) - Only read is on the RHS of this assignment
            if self.reads.get(&d_vscp).map_or(0, Vec::len) > 1 {
                continue;
            }

            // Proof (2) - Only write is on the LHS of this assignment
            if self.writes.get(&q_vscp).map_or(0, Vec::len) > 1 {
                continue;
            }

            // Proof (3) - Should always hold
            assert!(
                ast.back(d_writes[0].nodep)
                    .is_some_and(|b| ast.kind(b).is_node_assign()),
                "Partial first write to NBA shadow variable"
            );

            // Proof (4)
            if d_writes.len() > 1 {
                // V3Order always serializes writes so they cannot be concurrent
                assert!(d_writes[0].before(&d_writes[1]), "Concurrent writes");
                let q_rd_ok = 'ok: {
                    for q_read in self.reads.get(&q_vscp).map_or(&[][..], Vec::as_slice) {
                        if assign.before(q_read) {
                            continue;
                        }
                        // Check from 2nd write of 'd'
                        for dw in &d_writes[1..] {
                            if q_read.before(dw) {
                                continue;
                            }
                            break 'ok false;
                        }
                    }
                    true
                };
                if !q_rd_ok {
                    self.narrow_copies(ast, assign.nodep, d_vscp, &d_writes);
                    continue;
                }
            }

            // Mark variable for replacement
            self.user4.set(d_vscp, Some(q_vscp));
            // Delete assignment
            let n = ast.unlink_fr_back_nolink(assign.nodep);
            ast.delete_tree(n);
            self.stat_assn_del += 1.0;
        }
    }

    /// V3LifePost.cpp:236 `trace`
    fn trace(&mut self, ast: &mut Ast, nodep: NodeId) {
        let saved = self.in_eval_nba;
        if Some(nodep) == self.nba_funcp {
            self.in_eval_nba = true;
        }
        ast.iterate_children(self, nodep);
        self.in_eval_nba = saved;
    }
}

/// Replaces each `AstVarRef` whose varscope has a replacement (V3LifePost.cpp:262).
struct ReplaceRefs<'a> {
    user4: &'a carc_ast::UserGuard<4, Option<NodeId>>,
}

impl Visitor for ReplaceRefs<'_> {
    fn visit_var_ref(&mut self, ast: &mut Ast, nodep: NodeId) {
        let vscp = ast
            .var_ref_data(nodep)
            .var_scopep
            .expect("Scope not assigned");
        let Some(replacementp) = self.user4.get(vscp) else {
            return;
        };
        let new_varp = ast.var_scope_data(replacementp).varp;
        let d = ast.var_ref_data_mut(nodep);
        d.var_scopep = Some(replacementp);
        d.varp = new_varp;
    }
}

impl Visitor for LifePostDlyVisitor {
    // V3LifePost.cpp:249
    fn visit_netlist(&mut self, ast: &mut Ast, nodep: NodeId) {
        // First, build maps of every location (mtask and sequence
        // within the mtask) where each varscope is read, and written.
        ast.iterate_children(self, nodep);

        // Find all assignposts. Determine which ones can be
        // eliminated. Remove those, and mark their dly vars' user4 field
        // to indicate we should replace these dly vars with their original
        // variables.
        self.squash_assignposts(ast);

        // Apply replacements
        let mut rep = ReplaceRefs { user4: &self.user4 };
        ast.iterate_children(&mut rep, nodep);
    }

    // V3LifePost.cpp:273
    fn visit_var_ref(&mut self, ast: &mut Ast, nodep: NodeId) {
        // We only try to optimize NBA shadow variables
        let vscp = ast
            .var_ref_data(nodep)
            .var_scopep
            .expect("Scope not assigned");
        if !ast.var_scope_data(vscp).optimize_life_post {
            return;
        }

        // Mark variables referenced outside the 'nba' region
        if !self.in_eval_nba {
            self.user1.set(vscp, true);
            return;
        }

        // Consumption/generation of a variable,
        self.sequence += 1;
        let access = ast.var_ref_data(nodep).access;
        let loc = Location {
            nodep,
            seq_num: self.sequence,
        };
        if access.is_write_or_rw() {
            self.writes.entry(vscp).or_default().push(loc);
        }
        if access.is_read_or_rw() {
            self.reads.entry(vscp).or_default().push(loc);
        }
    }

    // V3LifePost.cpp:295
    fn visit_node_assign(&mut self, ast: &mut Ast, nodep: NodeId) {
        // Record RHS before assignment
        let rhsp = child(ast, nodep, "rhsp").unwrap();
        ast.accept(self, rhsp);
        // If a straight assignment between NBA variables, consider for removal
        let lhsp = child(ast, nodep, "lhsp").unwrap();
        if ast.kind(lhsp) == NodeKind::VarRef && ast.kind(rhsp) == NodeKind::VarRef {
            let l = Self::var_scopep(ast, lhsp);
            let r = Self::var_scopep(ast, rhsp);
            if ast.var_scope_data(l).optimize_life_post && ast.var_scope_data(r).optimize_life_post
            {
                self.sequence += 1;
                self.assigns.push(Location {
                    nodep,
                    seq_num: self.sequence,
                });
            }
        }
        // Record LHS after assignment
        ast.accept(self, lhsp);
    }

    // V3LifePost.cpp:314
    fn visit_node_c_call(&mut self, ast: &mut Ast, nodep: NodeId) {
        ast.iterate_children(self, nodep);
        let funcp = ast
            .node_c_call_funcp(nodep)
            .expect("CCall without function");
        // Entry points are roots of the trace, no need to do it here
        if ast.c_func_data(funcp).entry_point {
            return;
        }
        // Trace cellee
        self.trace(ast, funcp);
    }

    // V3LifePost.cpp:322
    fn visit_exec_graph(&mut self, _ast: &mut Ast, _nodep: NodeId) {
        panic!("V3LifePost: AstExecGraph (multithreaded schedule) is not supported by this port");
    }

    // V3LifePost.cpp:351
    fn visit_c_func(&mut self, ast: &mut Ast, nodep: NodeId) {
        // Start a trace from each entry point
        if ast.c_func_data(nodep).entry_point {
            self.trace(ast, nodep);
        }
    }
}

/// `V3LifePost::lifepostAll` (V3LifePost.cpp:361)
pub fn lifepost_all(ast: &mut Ast, netlist: NodeId, ctx: &mut Ctx) {
    // `netlistp->evalFuncp(VEval::NBA)`: the entry point `_eval_nba` in the top scope
    let nba_funcp = ast
        .netlist_data(netlist)
        .top_scopep
        .and_then(|top| child(ast, top, "scopep"))
        .and_then(|scopep| {
            children(ast, scopep, "blocksp").into_iter().find(|f| {
                ast.kind(*f) == NodeKind::CFunc
                    && ast.c_func_data(*f).entry_point
                    && ast.name(*f) == "_eval_nba"
            })
        });
    let typetable = ast
        .netlist_data(netlist)
        .type_tablep
        .expect("Netlist without typeTable");
    let mut v = LifePostDlyVisitor {
        user1: ast.user_in_use::<1, bool>(),
        user4: ast.user_in_use::<4, Option<NodeId>>(),
        dt: DTypeTable::new(typetable),
        sequence: 0,
        stat_assn_del: 0.0,
        stat_words_saved: 0.0,
        reads: HashMap::new(),
        writes: HashMap::new(),
        assigns: Vec::new(),
        nba_funcp,
        in_eval_nba: false,
    };
    ast.accept(&mut v, netlist);
    // ~LifePostDlyVisitor
    ctx.diag.stats.add_sum(
        "Optimizations, Lifetime postassign deletions",
        v.stat_assn_del,
    );
    ctx.diag.stats.add_sum(
        "Optimizations, Lifetime NBA copy words removed",
        v.stat_words_saved,
    );
    drop(v);
}
