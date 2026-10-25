// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Port of V3Delayed.cpp (Verilator 5.053 rev 1838b6ed0)
//!
//! Convert AstAssignDlys (NBAs) in three steps:
//! 1. Gather all NBAs in the design and note the usage context of their target variables
//!    (the `visit_*` methods).
//! 2. Per target variable, decide on the conversion scheme (`choose_scheme`).
//! 3. Per NBA, convert it according to the scheme (`prepare_*` once per variable, then
//!    `convert_*` per NBA).
//!
//! Not ported (documented deviations):
//! - `V3ClassGraph::getCallPossibleCFuncs` (virtual call resolution): a call visits
//!   `funcp()` only, which is what the C++ falls back to when the set is empty.
//! - The `V3LinkLValue::linkLValueSet` call on the handle of a `MemberSel` LHS only
//!   re-marks a plain `VarRef` as a read.
//! - `AstNodeExpr::isPure()` assertion and `cloneTreePure`'s purity check (SIDEEFFECT).
//! - `warnOther()/warnContext*()` source context of the BLKANDNBLK/MULTIDRIVEN messages.
//! - `foreach` over an NBA LHS re-scans the result expression substituted for an `ExprStmt`
//!   (the C++ walk does not descend into the replacement).

use std::collections::{HashMap, HashSet};

use carc_ast::{
    Ast, DTypeTable, NodeId, NodeKind, VAccess, VCMethod, VEdgeType, VVarType, Visitor,
};
use carc_util::{Code, FileLineId, Severity};

use crate::Ctx;
use crate::v3_const;
use crate::v3_shared_tmps::SharedTmps;

/// The various NBA conversion schemes, including error cases (V3Delayed.cpp:139).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Scheme {
    Undecided,
    UnsupportedCompoundArrayInLoop,
    ShadowVar,
    ShadowVarMasked,
    FlagShared,
    FlagUnique,
    ValueQueueWhole,
    ValueQueuePartial,
}

/// All info associated with a variable that is the target of an NBA (V3Delayed.cpp:151).
struct VarScopeInfo {
    /// First write reference encountered to the VarScope as the target of an NBA
    first_nba_refp: Option<NodeId>,
    /// Active block `first_nba_refp` is under
    first_activep: Option<NodeId>,
    /// Used on LHS of NBA directly via VarRef
    whole: bool,
    /// Used on LHS of NBA under a Sel
    partial: bool,
    /// Used on LHS of NBA in a loop
    in_loop: bool,
    /// Used on LHS of NBA in suspendable process or fork
    in_susp_or_fork: bool,
    /// Conversion scheme to use for this variable
    scheme: Scheme,
    /// Combined sensitivities of all NBAs targeting this variable
    sentreep: Option<NodeId>,
    // Kit of Scheme::ShadowVar / ShadowVarMasked
    shadow_vscp: Option<NodeId>,
    mask_vscp: Option<NodeId>,
    // Kit of Scheme::FlagShared
    flag_activep: Option<NodeId>,
    flag_postp: Option<NodeId>,
    commit_flagp: Option<NodeId>,
    commit_ifp: Option<NodeId>,
    // Kit of Scheme::FlagUnique
    unique_postp: Option<NodeId>,
    // Kit of Scheme::ValueQueueWhole/Partial
    queue_vscp: Option<NodeId>,
}

impl VarScopeInfo {
    fn new() -> VarScopeInfo {
        VarScopeInfo {
            first_nba_refp: None,
            first_activep: None,
            whole: false,
            partial: false,
            in_loop: false,
            in_susp_or_fork: false,
            scheme: Scheme::Undecided,
            sentreep: None,
            shadow_vscp: None,
            mask_vscp: None,
            flag_activep: None,
            flag_postp: None,
            commit_flagp: None,
            commit_ifp: None,
            unique_postp: None,
            queue_vscp: None,
        }
    }

    /// `addSensitivity(AstSenItem*)` (V3Delayed.cpp:223): add a copy of each term of the
    /// SenItem list `nodep`.
    fn add_sensitivity_items(&mut self, ast: &mut Ast, ctx: &mut Ctx, nodep: NodeId) {
        let sentreep = match self.sentreep {
            Some(s) => s,
            None => {
                let fl = ast.fileline(nodep);
                let s = ast.new_node(NodeKind::SenTree, fl);
                self.sentreep = Some(s);
                s
            }
        };
        // Add a copy of each term
        let cp = ast.clone_tree(nodep, true);
        ast.sen_tree_add_sensesp(sentreep, cp);
        // Remove duplicates
        v3_const::constify_expensive_edit(ast, sentreep, ctx);
    }

    /// `addSensitivity(AstSenTree*)`.
    fn add_sensitivity_tree(&mut self, ast: &mut Ast, ctx: &mut Ctx, nodep: NodeId) {
        let first = ast.op1p(nodep).expect("SenTree without SenItems");
        self.add_sensitivity_items(ast, ctx, first);
    }
}

/// A write reference (V3Delayed.cpp:235).
#[derive(Clone, Copy)]
struct WriteReference {
    refp: NodeId,
    is_nba: bool,
    in_non_comb: bool,
}

/// Data required to lower an AstAssignDly later (V3Delayed.cpp:247).
struct Nba {
    nodep: NodeId,
    vscp: NodeId,
    /// `AstAssignDly::user2p()`: scope this AstAssignDly is under
    scopep: NodeId,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CFuncState {
    Uninitialized,
    Visiting,
    Initialized,
}

/// V3Delayed.cpp:265. `AstCFunc::user1()`.
struct CFuncCache {
    /// What shall be added to m_timingDomains
    timing_domains: Vec<NodeId>,
    /// CFuncs whose CFuncCache shall be included into this (breaks cycles)
    includes: Vec<NodeId>,
    state: CFuncState,
}

/// `VInsertionSet<AstSenTree*>`: insertion ordered set.
fn ins_insert(set: &mut Vec<NodeId>, n: NodeId) {
    if !set.contains(&n) {
        set.push(n);
    }
}

fn pretty_name_q(ast: &Ast, varp: NodeId) -> String {
    let n = ast.var_data(varp).name.replace("__DOT__", ".");
    format!("'{}'", n.replace("__PVT__", ""))
}

struct DelayedVisitor<'a> {
    ctx: &'a mut Ctx,
    dt: DTypeTable,
    // NODE STATE (HashMaps instead of user1/user2/user3)
    /// AstVar::user1(): already issued MULTIDRIVEN warning
    multidriven_warned: HashSet<NodeId>,
    /// AstAssignDly::user1(): already visited
    dly_visited: HashSet<NodeId>,
    cfuncs_cache: HashMap<NodeId, CFuncCache>,
    vscp_info: HashMap<NodeId, VarScopeInfo>,
    write_refs: HashMap<NodeId, Vec<WriteReference>>,

    // STATE - across all visitors
    timing_domains: Vec<NodeId>,
    dly_tmps: SharedTmps,
    /// Commit queue data types, by element type and partial flag
    cq_dtypeps: HashMap<(NodeId, bool), NodeId>,
    call_stack: Vec<NodeId>,

    // STATE - for current visit position
    activep: Option<NodeId>,
    cfuncp: Option<NodeId>,
    procp: Option<NodeId>,
    scopep: Option<NodeId>,
    in_loop: bool,
    in_suspendable_or_fork: bool,
    ignore_blk_and_nblk: bool,
    in_non_comb_logic: bool,
    needs_initial_trigger: bool,
    nba_event_sentreeps: Vec<NodeId>,
    curr_nba_lhs_refp: Option<NodeId>,
    netlistp: Option<NodeId>,

    // STATE - during NBA conversion (after visit)
    nbas: Vec<Nba>,
    vscps: Vec<NodeId>,
    next_dlyp: Option<NodeId>,
    prev_vscp: Option<NodeId>,

    // STATE - statistic tracking
    n_scheme_shadow_var: f64,
    n_scheme_shadow_var_masked: f64,
    n_scheme_flag_shared: f64,
    n_scheme_flag_unique: f64,
    n_scheme_value_queues_whole: f64,
    n_scheme_value_queues_partial: f64,
    n_shared_set_flags: f64,
    n_initial_nba: f64,
    non_inlined_cawaits_with_sentree: f64,
}

impl DelayedVisitor<'_> {
    fn void_dtype(&mut self, ast: &mut Ast, fl: FileLineId) -> NodeId {
        self.dt.find_void(ast, fl)
    }

    fn nba_assign(&mut self, ast: &mut Ast, fl: FileLineId, lhsp: NodeId, rhsp: NodeId) -> NodeId {
        ast.new_node_assign(NodeKind::Assign, fl, lhsp, rhsp)
    }

    fn vref(ast: &mut Ast, fl: FileLineId, vscp: NodeId, access: VAccess) -> NodeId {
        ast.new_var_ref_vscp(fl, vscp, access)
    }

    // METHODS

    /// Return true iff a variable is assigned by both blocking and nonblocking assignments.
    /// Issue BLKANDNBLK warning if we can't prove the mixed assignments are to independent
    /// bits and the blocking assignment can be in combinational logic (V3Delayed.cpp:333).
    fn check_mixed_usage(&mut self, ast: &Ast, vscp: NodeId, is_integral_or_packed: bool) -> bool {
        #[derive(Clone, Copy)]
        struct Ref {
            refp: NodeId,
            in_non_comb: bool,
            lsb: i32,
            msb: i32,
        }
        let mut blk_refs: Vec<Ref> = Vec::new(); // Blocking writes
        let mut nba_refs: Vec<Ref> = Vec::new(); // Non-blocking writes

        let width = if is_integral_or_packed {
            ast.width(vscp)
        } else {
            1
        };

        for write_ref in self.write_refs.get(&vscp).map(Vec::as_slice).unwrap_or(&[]) {
            let mut lsb = 0;
            let mut msb = width - 1;
            if let Some(selp) = ast.back(write_ref.refp) {
                if ast.kind(selp) == NodeKind::Sel
                    && ast.op1p(selp) == Some(write_ref.refp)
                    && ast
                        .op2p(selp)
                        .is_some_and(|l| ast.kind(l) == NodeKind::Const)
                {
                    lsb = ast.const_i32(ast.op2p(selp).unwrap());
                    msb = lsb + ast.sel_data(selp).width_const - 1;
                }
            }
            let r = Ref {
                refp: write_ref.refp,
                in_non_comb: write_ref.in_non_comb,
                lsb,
                msb,
            };
            if write_ref.is_nba {
                nba_refs.push(r);
            } else {
                blk_refs.push(r);
            }
        }
        // We only run this function on targets of NBAs, so there should be at least one...
        assert!(!nba_refs.is_empty(), "Did not record NBA write");
        // If no blocking update, then we are good
        if blk_refs.is_empty() {
            return false;
        }

        // If the blocking assignment is in non-combinational logic (i.e.: in logic that has an
        // explicit trigger), then we can safely implement it (there is no race between clocked
        // logic and post scheduled logic), so need not error
        blk_refs.retain(|r| !r.in_non_comb);

        // If nothing left, then we need not error
        if blk_refs.is_empty() {
            return true;
        }

        let varp = ast.var_scope_data(vscp).varp.expect("VarScope without Var");
        let fl = ast.fileline(vscp);

        // If not a packed variable, warn here as we can't prove independence
        if !is_integral_or_packed {
            self.ctx.diag.emit(
                Severity::Warning,
                Some(Code::BLKANDNBLK),
                fl,
                &format!(
                    "Unsupported: Blocking and non-blocking assignments to same non-packed \
                     variable: {}",
                    pretty_name_q(ast, varp)
                ),
            );
            return true;
        }

        // We need to error if we can't prove the written bits are independent

        // Sort refs by interval
        let less_than_ref = |a: &Ref, b: &Ref| {
            if a.lsb != b.lsb {
                return a.lsb < b.lsb;
            }
            a.msb < b.msb
        };
        blk_refs.sort_by(|a, b| (a.lsb, a.msb).cmp(&(b.lsb, b.msb)));
        nba_refs.sort_by(|a, b| (a.lsb, a.msb).cmp(&(b.lsb, b.msb)));
        // Iterate both vectors, checking for overlap
        let mut b_it = 0;
        let mut n_it = 0;
        while b_it < blk_refs.len() && n_it < nba_refs.len() {
            let (b, n) = (&blk_refs[b_it], &nba_refs[n_it]);
            if less_than_ref(b, n) {
                if n.lsb <= b.msb {
                    break; // Stop on Overlap
                }
                b_it += 1;
            } else {
                if b.lsb <= n.msb {
                    break; // Stop on Overlap
                }
                n_it += 1;
            }
        }

        // If we found an overlapping range that cannot be safely implemented, then warn...
        if b_it < blk_refs.len() && n_it < nba_refs.len() {
            let (b, n) = (blk_refs[b_it], nba_refs[n_it]);
            let _ = (b.refp, n.refp);
            self.ctx.diag.emit(
                Severity::Warning,
                Some(Code::BLKANDNBLK),
                fl,
                &format!(
                    "Unsupported: Blocking and non-blocking assignments to potentially \
                     overlapping bits of same packed variable: {}\n... Location of blocking \
                     assignment (bits [{}:{}])\n... Location of nonblocking assignment (bits \
                     [{}:{}])",
                    pretty_name_q(ast, varp),
                    b.msb,
                    b.lsb,
                    n.msb,
                    n.lsb
                ),
            );
        }

        true
    }

    /// Choose the NBA scheme used for the given variable (V3Delayed.cpp:443).
    fn choose_scheme(&mut self, ast: &Ast, vscp: NodeId) -> Scheme {
        let info = &self.vscp_info[&vscp];
        assert!(
            info.scheme == Scheme::Undecided,
            "NBA scheme already decided"
        );
        let (whole, partial, in_loop, in_susp_or_fork) =
            (info.whole, info.partial, info.in_loop, info.in_susp_or_fork);

        let dtypep = ast.skip_refp(ast.dtype(vscp).expect("VarScope without dtype"));
        // Unpacked arrays
        if ast.kind(dtypep) == NodeKind::UnpackArrayDType {
            // If whole array is target of NBA, use ShadowVar, but not in a suspendable process
            // or fork, which resume outside the 'nba' region, so its 'pre' logic would
            // overwrite the value they write in the shadow variable
            if whole {
                return if in_susp_or_fork {
                    Scheme::FlagUnique
                } else {
                    Scheme::ShadowVar
                };
            }
            // Basic underlying type of elements, if any.
            let basicp = ast.basicp(dtypep);
            // If used in a loop, we must have a dynamic commit queue. (Also works in
            // suspendables)
            if in_loop {
                // Arrays with compound element types are currently not supported in loops
                let ok = basicp.is_some_and(|b| {
                    ast.is_integral_or_packed_dtype(b)
                        || ast.is_double_dtype(b)
                        || ast.is_string_dtype(b)
                });
                if !ok {
                    return Scheme::UnsupportedCompoundArrayInLoop;
                }
                if partial {
                    return Scheme::ValueQueuePartial;
                }
                return Scheme::ValueQueueWhole;
            }
            // A suspendable process or fork can resume outside the 'nba' region, so the 'pre'
            // logic of the other schemes would undo its updates. The unique flag scheme has
            // none.
            if in_susp_or_fork {
                return Scheme::FlagUnique;
            }
            // Otherwise if an array of packed/basic elements, use the shared flag scheme
            if basicp.is_some() {
                return Scheme::FlagShared;
            }
            // Finally fall back on the shadow variable scheme, e.g. for arrays of unpacked
            // structs. This will be slow.
            return Scheme::ShadowVar;
        }

        // Likewise, the 'pre' logic of the shadow variable scheme would undo the updates of a
        // suspendable process or fork, so use the unique flag scheme
        if in_susp_or_fork {
            return Scheme::FlagUnique;
        }

        let is_integral_or_packed = ast.is_integral_or_packed_dtype(dtypep);
        // Check for mixed usage (this also warns if not OK)
        if self.check_mixed_usage(ast, vscp, is_integral_or_packed) {
            // If it's a variable updated by both blocking and non-blocking assignments, use
            // the ShadowVarMasked scheme if masked update is possible. This can handle
            // blocking and non-blocking updates to independent parts correctly at run-time,
            // and always works, even in loops or other dynamic context.
            if is_integral_or_packed {
                return Scheme::ShadowVarMasked;
            }
            // If it's inside a loop, use Scheme::ShadowVar, which is safe, but will generate
            // incorrect code if a partial update is used
            if in_loop {
                return Scheme::ShadowVar;
            }
            // Otherwise (for not packed variables), use the FlagUnique scheme, which at least
            // handles partial updates correctly, but might break in loops or other dynamic
            // context
            return Scheme::FlagUnique;
        }

        // Otherwise use the simple shadow variable scheme
        Scheme::ShadowVar
    }

    /// Given an expression `exprp`, return a new expression that always evaluates to the value
    /// of the given expression at this point in the program. A constant is returned as is;
    /// otherwise a new temporary is assigned (before `insertp`) and a read reference to it is
    /// returned (V3Delayed.cpp:513).
    fn capture_val(
        &mut self,
        ast: &mut Ast,
        scopep: NodeId,
        insertp: NodeId,
        exprp: NodeId,
        name: &str,
    ) -> NodeId {
        assert!(ast.back(exprp).is_none(), "Should have been unlinked");
        let flp = ast.fileline(exprp);
        if ast.kind(exprp) == NodeKind::Const {
            return exprp;
        }
        let dtypep = ast.dtype(exprp).expect("captured expression without dtype");
        let tmp_vscp = self.dly_tmps.make(ast, flp, scopep, dtypep, name);
        let wr = Self::vref(ast, flp, tmp_vscp, VAccess::WRITE);
        let asgn = self.nba_assign(ast, flp, wr, exprp);
        ast.add_here_this_as_next(insertp, asgn);
        Self::vref(ast, flp, tmp_vscp, VAccess::READ)
    }

    /// Similar to `capture_val`, but captures an LValue expression. The returned expression
    /// references the same location as the input expression, at this point in the program
    /// (V3Delayed.cpp:528).
    fn capture_lhs(
        &mut self,
        ast: &mut Ast,
        scopep: NodeId,
        insertp: NodeId,
        lhsp: NodeId,
        base_name: &str,
    ) -> NodeId {
        assert!(ast.back(lhsp).is_none(), "Should have been unlinked");
        // Running node pointer
        let mut nodep = lhsp;
        // Capture AstSel indices - there should be only one
        if ast.kind(nodep) == NodeKind::Sel {
            let selp = nodep;
            let tmp_name = format!("Lsb{base_name}");
            let l = ast.unlink_fr_back_nolink(ast.op2p(selp).expect("Sel lsbp"));
            let cap = self.capture_val(ast, scopep, insertp, l, &tmp_name);
            ast.set_op2p(selp, cap);
            // Continue with target
            nodep = ast.op1p(selp).expect("Sel fromp");
        }
        assert!(
            ast.kind(nodep) != NodeKind::Sel,
            "Multiple 'AstSel' applied to LHS reference"
        );
        // Capture the indices of selects - might be many, also below struct members. If a
        // handle selects the instance the target is a member of, capture the handle instead,
        // as it is only read, to select the target when the NBA is executed (IEEE 1800-2023
        // 10.4.2).
        let mut n_array_sels = 0usize;
        loop {
            let k = ast.kind(nodep);
            if k.is_node_sel() {
                let selp = nodep;
                let tmp_name = format!("Dim{n_array_sels}{base_name}");
                n_array_sels += 1;
                let b = ast.unlink_fr_back_nolink(ast.op2p(selp).expect("NodeSel bitp"));
                let cap = self.capture_val(ast, scopep, insertp, b, &tmp_name);
                ast.set_op2p(selp, cap);
                nodep = ast.op1p(selp).expect("NodeSel fromp");
            } else if k == NodeKind::StructSel {
                nodep = ast.op1p(nodep).expect("StructSel fromp");
            } else if k == NodeKind::MemberSel {
                let selp = nodep;
                let handlep = ast.unlink_fr_back_nolink(ast.op1p(selp).expect("MemberSel fromp"));
                // V3LinkLValue::linkLValueSet(handlep, READ): only plain refs are re-marked
                if ast.kind(handlep) == NodeKind::VarRef {
                    ast.var_ref_data_mut(handlep).access = VAccess::READ;
                }
                let r =
                    self.capture_val(ast, scopep, insertp, handlep, &format!("Handle{base_name}"));
                assert!(
                    ast.kind(r) == NodeKind::VarRef,
                    "Handle capture is not a VarRef"
                );
                let varp = ast.var_ref_data(r).varp.expect("VarRef without Var");
                ast.var_data_mut(varp).ignore_post_write = true;
                // Like the handle it replaces, mark it written, as is the member it selects
                ast.var_ref_data_mut(r).access = ast.member_sel_data(selp).access;
                ast.set_op1p(selp, r);
                return lhsp;
            } else {
                break;
            }
        }
        // What remains must be the variable, or some sort of select, we assume can reuse it
        // (the `isPure()` assertion of V3Delayed.cpp:567 is not ported)
        lhsp
    }

    /// `addCFuncCachedValues` (V3Delayed.cpp:572)
    fn add_cfunc_cached_values(&mut self, cfuncp: NodeId, visited: &mut HashSet<NodeId>) {
        if !visited.insert(cfuncp) {
            return;
        }
        let value = &self.cfuncs_cache[&cfuncp];
        let tds = value.timing_domains.clone();
        let includes = value.includes.clone();
        for t in &tds {
            ins_insert(&mut self.timing_domains, *t);
        }
        self.non_inlined_cawaits_with_sentree += tds.len() as f64;
        for includedp in includes {
            self.add_cfunc_cached_values(includedp, visited);
        }
    }

    /// Create a temporary variable in the given `scopep`, with the given `name`, and with
    /// `dtypep` type, with the bits selected by `s_lsbp`/`s_width` set to `valuep`, other bits
    /// set to zero. Insert new statements before `insertp`. Returns a read reference to the
    /// temporary variable (V3Delayed.cpp:587).
    #[allow(clippy::too_many_arguments)]
    fn create_widened(
        &mut self,
        ast: &mut Ast,
        flp: FileLineId,
        scopep: NodeId,
        dtypep: NodeId,
        s_lsbp: NodeId,
        s_width: i32,
        name: &str,
        valuep: NodeId,
        insertp: NodeId,
    ) -> NodeId {
        // Create temporary variable.
        let tp = self.dly_tmps.make(ast, flp, scopep, dtypep, name);
        // Zero it
        let zerop = ast.new_const_dtyped(&mut self.dt, flp, dtypep);
        ast.const_data_mut(zerop).num.set_all_bits0();
        let wr = Self::vref(ast, flp, tp, VAccess::WRITE);
        let a = self.nba_assign(ast, flp, wr, zerop);
        ast.add_here_this_as_next(insertp, a);
        // Set the selected bits to 'valuep'
        let wr = Self::vref(ast, flp, tp, VAccess::WRITE);
        let lsb_clone = ast.clone_tree(s_lsbp, true); // cloneTreePure
        let selp = ast.new_sel(&mut self.dt, flp, wr, lsb_clone, s_width);
        let a = self.nba_assign(ast, flp, selp, valuep);
        ast.add_here_this_as_next(insertp, a);
        // This is the expression to get the value of the temporary
        Self::vref(ast, flp, tp, VAccess::READ)
    }

    fn new_active_for(
        &mut self,
        ast: &mut Ast,
        flp: FileLineId,
        scopep: NodeId,
        name: &str,
        sentreep: NodeId,
    ) -> NodeId {
        let activep = ast.new_active(flp, name, sentreep);
        ast.add_op1p(activep, sentreep); // senTreeStorep
        ast.add_op2p(scopep, activep); // scopep->addBlocksp
        activep
    }

    fn bit_const(&mut self, ast: &mut Ast, flp: FileLineId, on: bool) -> NodeId {
        ast.new_const_bit(&mut self.dt, flp, on)
    }

    // Scheme::ShadowVar
    fn prepare_scheme_shadow_var(&mut self, ast: &mut Ast, vscp: NodeId) {
        let flp = ast.fileline(vscp);
        let scopep = ast
            .var_scope_data(vscp)
            .scopep
            .expect("VarScope without scope");
        // Create the shadow variable
        let varp = ast.var_scope_data(vscp).varp.unwrap();
        let name = format!("_{}", ast.var_short_name(varp));
        let dtypep = ast.dtype(vscp).unwrap();
        let shadow_vscp = self.dly_tmps.make(ast, flp, scopep, dtypep, &name);
        self.vscp_info.get_mut(&vscp).unwrap().shadow_vscp = Some(shadow_vscp);
        // Mark both for V3LifePost
        ast.var_scope_data_mut(vscp).optimize_life_post = true;
        ast.var_scope_data_mut(shadow_vscp).optimize_life_post = true;
        // Create the AstActive for the Pre/Post logic
        let sentreep = self.vscp_info[&vscp]
            .sentreep
            .expect("NBA target without SenTree");
        let activep = self.new_active_for(ast, flp, scopep, "nba-shadow-variable", sentreep);
        // Add 'Pre' scheduled 'shadowVariable = originalVariable' assignment
        let prep = ast.new_node(NodeKind::AlwaysPre, flp);
        ast.add_op2p(activep, prep);
        let w = Self::vref(ast, flp, shadow_vscp, VAccess::WRITE);
        let r = Self::vref(ast, flp, vscp, VAccess::READ);
        let a = self.nba_assign(ast, flp, w, r);
        ast.add_op2p(prep, a);
        // Add 'Post' scheduled 'originalVariable = shadowVariable' assignment
        let postp = ast.new_node(NodeKind::AlwaysPost, flp);
        ast.add_op2p(activep, postp);
        let w = Self::vref(ast, flp, vscp, VAccess::WRITE);
        let r = Self::vref(ast, flp, shadow_vscp, VAccess::READ);
        let a = self.nba_assign(ast, flp, w, r);
        ast.add_op2p(postp, a);
    }

    /// Retarget all write-only refs in the tree `rootp` from `vscp` to `to_vscp`.
    fn retarget_write_refs(ast: &mut Ast, rootp: NodeId, vscp: NodeId, to_vscp: NodeId) {
        let mut stack = vec![rootp];
        while let Some(p) = stack.pop() {
            if ast.kind(p) == NodeKind::VarRef && ast.var_ref_data(p).access.is_write_only() {
                assert!(
                    ast.var_ref_data(p).var_scopep == Some(vscp),
                    "NBA not setting expected variable"
                );
                let tv = ast.var_scope_data(to_vscp).varp;
                let name = tv.map(|v| ast.var_data(v).name.clone()).unwrap_or_default();
                let d = ast.var_ref_data_mut(p);
                d.var_scopep = Some(to_vscp);
                d.varp = tv;
                d.name = name;
                ast.dtype_from(p, to_vscp);
            }
            for n in (1..=4).rev() {
                let mut kids = ast.op_list(p, n);
                kids.reverse();
                stack.extend(kids);
            }
        }
    }

    fn convert_scheme_shadow_var(&mut self, ast: &mut Ast, nodep: NodeId, vscp: NodeId) {
        let shadow_vscp = self.vscp_info[&vscp].shadow_vscp.unwrap();
        // Replace the write ref on the LHS with the shadow variable
        let lhsp = ast.op2p(nodep).expect("AssignDly lhsp");
        Self::retarget_write_refs(ast, lhsp, vscp, shadow_vscp);
    }

    // Scheme::ShadowVarMasked
    fn prepare_scheme_shadow_var_masked(&mut self, ast: &mut Ast, vscp: NodeId) {
        let flp = ast.fileline(vscp);
        let scopep = ast
            .var_scope_data(vscp)
            .scopep
            .expect("VarScope without scope");
        let varp = ast.var_scope_data(vscp).varp.unwrap();
        let short = ast.var_short_name(varp);
        let dtypep = ast.dtype(vscp).unwrap();
        // Create the shadow variable
        let shadow_name = format!("_{short}");
        let shadow_vscp = self.dly_tmps.make(ast, flp, scopep, dtypep, &shadow_name);
        // Create the mask variable
        let mask_name = format!("Mask__{short}");
        let mask_vscp = self.dly_tmps.make(ast, flp, scopep, dtypep, &mask_name);
        let mvarp = ast.var_scope_data(mask_vscp).varp.unwrap();
        ast.var_data_mut(mvarp).ignore_post_write = true;
        {
            let info = self.vscp_info.get_mut(&vscp).unwrap();
            info.shadow_vscp = Some(shadow_vscp);
            info.mask_vscp = Some(mask_vscp);
        }
        // Create the AstActive for the Post logic
        let sentreep = self.vscp_info[&vscp]
            .sentreep
            .expect("NBA target without SenTree");
        let activep = self.new_active_for(ast, flp, scopep, "nba-shadow-var-masked", sentreep);
        // Add 'Post' scheduled process for the commit and mask clear
        let postp = ast.new_node(NodeKind::AlwaysPost, flp);
        ast.add_op2p(activep, postp);
        // Add the commit - vscp = (shadowVscp & maskVscp) | (vscp & ~maskVscp);
        let w = Self::vref(ast, flp, vscp, VAccess::WRITE);
        let sh = Self::vref(ast, flp, shadow_vscp, VAccess::READ);
        let mk = Self::vref(ast, flp, mask_vscp, VAccess::READ);
        let and1 = ast.new_biop_from_lhs(NodeKind::And, flp, sh, mk);
        let rd = Self::vref(ast, flp, vscp, VAccess::READ);
        let mk2 = Self::vref(ast, flp, mask_vscp, VAccess::READ);
        let not = ast.new_not(flp, mk2);
        let and2 = ast.new_biop_from_lhs(NodeKind::And, flp, rd, not);
        let or = ast.new_biop_from_lhs(NodeKind::Or, flp, and1, and2);
        let a = self.nba_assign(ast, flp, w, or);
        ast.add_op2p(postp, a);
        ast.var_data_mut(varp).ignore_post_read = true;
        // Clear the mask - maskVscp = '0;
        let w = Self::vref(ast, flp, mask_vscp, VAccess::WRITE);
        let mw = ast.width(mask_vscp);
        let z = ast.new_const_widthed(&mut self.dt, flp, mw, 0);
        let a = self.nba_assign(ast, flp, w, z);
        ast.add_op2p(postp, a);
    }

    fn convert_scheme_shadow_var_masked(&mut self, ast: &mut Ast, nodep: NodeId, vscp: NodeId) {
        let shadow_vscp = self.vscp_info[&vscp].shadow_vscp.unwrap();
        let mask_vscp = self.vscp_info[&vscp].mask_vscp.unwrap();

        let lhsp = ast.op2p(nodep).expect("AssignDly lhsp");
        let lhs_clonep = ast.clone_tree(lhsp, false);

        // Replace the write ref on the LHS with the shadow variable
        Self::retarget_write_refs(ast, lhsp, vscp, shadow_vscp);
        // Set the same bits in the mask to 1
        Self::retarget_write_refs(ast, lhs_clonep, vscp, mask_vscp);
        let flp = ast.fileline(nodep);
        let ldt = ast.dtype(lhs_clonep).expect("LHS without dtype");
        let onesp = ast.new_const_dtyped(&mut self.dt, flp, ldt);
        ast.const_data_mut(onesp).num.set_all_bits1();
        let a = self.nba_assign(ast, flp, lhs_clonep, onesp);
        ast.add_next_here(nodep, a);
    }

    // Scheme::FlagShared
    fn prepare_scheme_flag_shared(&mut self, ast: &mut Ast, vscp: NodeId) {
        let flp = ast.fileline(vscp);
        let scopep = ast
            .var_scope_data(vscp)
            .scopep
            .expect("VarScope without scope");
        // Create the AstActive for the Pre/Post logic
        let sentreep = self.vscp_info[&vscp]
            .sentreep
            .expect("NBA target without SenTree");
        let activep = self.new_active_for(ast, flp, scopep, "nba-flag-shared", sentreep);
        // Add 'Post' scheduled process to be populated later
        let postp = ast.new_node(NodeKind::AlwaysPost, flp);
        ast.add_op2p(activep, postp);
        let info = self.vscp_info.get_mut(&vscp).unwrap();
        info.flag_activep = Some(activep);
        info.flag_postp = Some(postp);
        info.commit_flagp = None;
        info.commit_ifp = None;
    }

    fn convert_scheme_flag_shared(&mut self, ast: &mut Ast, nba: &Nba) {
        let (nodep, vscp, scopep) = (nba.nodep, nba.vscp, nba.scopep);
        let flp = ast.fileline(vscp);

        // Base name suffix for signals constructed below
        let varp = ast.var_scope_data(vscp).varp.unwrap();
        let base_name = format!("__{}", ast.var_short_name(varp));

        // Unlink and capture the RHS value
        let rhsp = ast.unlink_fr_back_nolink(ast.op1p(nodep).expect("AssignDly rhsp"));
        let captured_rhsp = self.capture_val(ast, scopep, nodep, rhsp, &format!("Val{base_name}"));

        // Unlink and capture the LHS reference
        let lhsp = ast.unlink_fr_back_nolink(ast.op2p(nodep).expect("AssignDly lhsp"));
        let captured_lhsp = self.capture_lhs(ast, scopep, nodep, lhsp, &base_name);

        // Is this NBA adjacent after the previously processed NBA?
        let consecutive = Some(nodep) == self.next_dlyp;
        self.next_dlyp = ast
            .next(nodep)
            .filter(|n| ast.kind(*n) == NodeKind::AssignDly);

        let prev_vscp = if consecutive { self.prev_vscp } else { None };

        // We can reuse the flag of the previous assignment if:
        let reuse_the_flag = consecutive && {
            let prev = &self.vscp_info[&prev_vscp.unwrap()];
            let cur = &self.vscp_info[&vscp];
            // ... that use the same scheme
            prev.scheme == Scheme::FlagShared
                // ... and are in the same scope as the target variable
                && Some(scopep) == ast.var_scope_data(vscp).scopep
                // ... and share the same overall update domain
                && ast.same_tree(prev.sentreep.unwrap(), cur.sentreep.unwrap())
        };

        if !reuse_the_flag {
            // Create new flag
            let flag_vscp = self.make_bits(ast, flp, scopep, 1, &format!("Set{base_name}"));
            // Set the flag at the original NBA
            let w = Self::vref(ast, flp, flag_vscp, VAccess::WRITE);
            let t = self.bit_const(ast, flp, true);
            let a = self.nba_assign(ast, flp, w, t);
            ast.add_here_this_as_next(nodep, a);
            // Add the 'Pre' scheduled reset for the flag
            let prep = ast.new_node(NodeKind::AlwaysPre, flp);
            let activep = self.vscp_info[&vscp].flag_activep.unwrap();
            ast.add_op2p(activep, prep);
            let w = Self::vref(ast, flp, flag_vscp, VAccess::WRITE);
            let f = self.bit_const(ast, flp, false);
            let a = self.nba_assign(ast, flp, w, f);
            ast.add_op2p(prep, a);
            // Add the 'Post' scheduled commit
            let r = Self::vref(ast, flp, flag_vscp, VAccess::READ);
            let ifp = ast.new_if(flp, r, None, None);
            ast.add_op2p(self.vscp_info[&vscp].flag_postp.unwrap(), ifp);
            let info = self.vscp_info.get_mut(&vscp).unwrap();
            info.commit_flagp = Some(flag_vscp);
            info.commit_ifp = Some(ifp);
        } else {
            let prev_vscp = prev_vscp.unwrap();
            if vscp != prev_vscp {
                // Different variable, ensure the commit block exists for this variable, can
                // reuse existing one with the same flag, otherwise create a new one.
                let flag_vscp = self.vscp_info[&prev_vscp]
                    .commit_flagp
                    .expect("Commit flag of previous assignment should exist");
                if self.vscp_info[&vscp].commit_flagp != Some(flag_vscp) {
                    let r = Self::vref(ast, flp, flag_vscp, VAccess::READ);
                    let ifp = ast.new_if(flp, r, None, None);
                    ast.add_op2p(self.vscp_info[&vscp].flag_postp.unwrap(), ifp);
                    let info = self.vscp_info.get_mut(&vscp).unwrap();
                    info.commit_flagp = Some(flag_vscp);
                    info.commit_ifp = Some(ifp);
                }
            } else {
                // Same variable, reuse the commit block of the previous assignment
                let (cf, ci) = {
                    let p = &self.vscp_info[&prev_vscp];
                    (p.commit_flagp, p.commit_ifp)
                };
                let info = self.vscp_info.get_mut(&vscp).unwrap();
                info.commit_flagp = cf;
                info.commit_ifp = ci;
            }
            self.n_shared_set_flags += 1.0;
        }
        // Commit the captured value to the captured destination
        let a = self.nba_assign(ast, flp, captured_lhsp, captured_rhsp);
        ast.add_op2p(self.vscp_info[&vscp].commit_ifp.unwrap(), a); // addThensp

        // Remember the variable for the next NBA
        self.prev_vscp = Some(vscp);

        // Delete original NBA
        let p = ast.unlink_fr_back_nolink(nodep);
        ast.push_deletep(p);
    }

    // Scheme::FlagUnique
    fn prepare_scheme_flag_unique(&mut self, ast: &mut Ast, vscp: NodeId) {
        let flp = ast.fileline(vscp);
        let scopep = ast
            .var_scope_data(vscp)
            .scopep
            .expect("VarScope without scope");
        // Create the AstActive for the Pre/Post logic
        let sentreep = self.vscp_info[&vscp]
            .sentreep
            .expect("NBA target without SenTree");
        let activep = self.new_active_for(ast, flp, scopep, "nba-flag-unique", sentreep);
        // Add 'Post' scheduled process to be populated later
        let postp = ast.new_node(NodeKind::AlwaysPost, flp);
        ast.add_op2p(activep, postp);
        self.vscp_info.get_mut(&vscp).unwrap().unique_postp = Some(postp);
    }

    fn convert_scheme_flag_unique(&mut self, ast: &mut Ast, nba: &Nba) {
        let (nodep, vscp, scopep) = (nba.nodep, nba.vscp, nba.scopep);
        let flp = ast.fileline(vscp);
        let varp = ast.var_scope_data(vscp).varp.unwrap();
        let base_name = format!("__{}", ast.var_short_name(varp));

        // Unlink and capture the RHS value
        let rhsp = ast.unlink_fr_back_nolink(ast.op1p(nodep).expect("AssignDly rhsp"));
        let captured_rhsp = self.capture_val(ast, scopep, nodep, rhsp, &format!("Val{base_name}"));

        // Unlink and capture the LHS reference
        let lhsp = ast.unlink_fr_back_nolink(ast.op2p(nodep).expect("AssignDly lhsp"));
        let captured_lhsp = self.capture_lhs(ast, scopep, nodep, lhsp, &base_name);

        // Create new flag
        let flag_vscp = self.make_bits(ast, flp, scopep, 1, &format!("Set{base_name}"));
        let fvarp = ast.var_scope_data(flag_vscp).varp.unwrap();
        ast.var_data_mut(fvarp).ignore_post_write = true;
        // Set the flag at the original NBA
        let w = Self::vref(ast, flp, flag_vscp, VAccess::WRITE);
        let t = self.bit_const(ast, flp, true);
        let a = self.nba_assign(ast, flp, w, t);
        ast.add_here_this_as_next(nodep, a);
        // Add the 'Post' scheduled commit
        let r = Self::vref(ast, flp, flag_vscp, VAccess::READ);
        let ifp = ast.new_if(flp, r, None, None);
        ast.add_op2p(self.vscp_info[&vscp].unique_postp.unwrap(), ifp);
        // Immediately clear the flag
        let w = Self::vref(ast, flp, flag_vscp, VAccess::WRITE);
        let f = self.bit_const(ast, flp, false);
        let a = self.nba_assign(ast, flp, w, f);
        ast.add_op2p(ifp, a);
        // Commit the value
        let a = self.nba_assign(ast, flp, captured_lhsp, captured_rhsp);
        ast.add_op2p(ifp, a);

        // Delete original NBA
        let p = ast.unlink_fr_back_nolink(nodep);
        ast.push_deletep(p);
    }

    /// `m_dlyTmps.make(flp, scopep, width, name)`
    fn make_bits(
        &mut self,
        ast: &mut Ast,
        flp: FileLineId,
        scopep: NodeId,
        width: i32,
        name: &str,
    ) -> NodeId {
        self.dly_tmps
            .make_bits(ast, &mut self.dt, flp, scopep, width, name)
    }

    // Scheme::ValueQueuePartial/Scheme::ValueQueueWhole
    fn prepare_scheme_value_queue(&mut self, ast: &mut Ast, vscp: NodeId, partial: bool) {
        let flp = ast.fileline(vscp);
        let scopep = ast
            .var_scope_data(vscp)
            .scopep
            .expect("VarScope without scope");

        // Create the commit queue variable
        let elem_dtypep = ast.skip_refp(ast.dtype(vscp).unwrap());
        let cq_dtypep = match self.cq_dtypeps.get(&(elem_dtypep, partial)) {
            Some(d) => *d,
            None => {
                let d = self
                    .dt
                    .new_nba_commit_queue_dtype(ast, flp, elem_dtypep, partial);
                self.cq_dtypeps.insert((elem_dtypep, partial), d);
                d
            }
        };
        let varp = ast.var_scope_data(vscp).varp.unwrap();
        let name = format!("CommitQueue__{}", ast.var_short_name(varp));
        let queue_vscp = self.dly_tmps.make(ast, flp, scopep, cq_dtypep, &name);
        let qvarp = ast.var_scope_data(queue_vscp).varp.unwrap();
        ast.var_data_mut(qvarp).no_reset = true;
        ast.var_data_mut(qvarp).ignore_post_write = true;
        self.vscp_info.get_mut(&vscp).unwrap().queue_vscp = Some(queue_vscp);
        // Create the AstActive for the Post logic
        let sentreep = self.vscp_info[&vscp]
            .sentreep
            .expect("NBA target without SenTree");
        // (the name is "nba-value-queue-whole" for Partial too, V3Delayed.cpp:880)
        let activep = self.new_active_for(ast, flp, scopep, "nba-value-queue-whole", sentreep);
        // Add 'Post' scheduled process for the commit
        let postp = ast.new_node(NodeKind::AlwaysPost, flp);
        ast.add_op2p(activep, postp);
        // Add the commit
        let q = Self::vref(ast, flp, queue_vscp, VAccess::READWRITE);
        let callp = ast.new_cmethod_hard(flp, q, VCMethod::from_ascii("commit").unwrap());
        let vd = self.void_dtype(ast, flp);
        ast.set_dtype(callp, Some(vd));
        // TODO (upstream): this is a partial update, so must be READWRITE, but that breaks
        // scheduling
        let pin = Self::vref(ast, flp, vscp, VAccess::WRITE);
        ast.add_op2p(callp, pin); // addPinsp
        let st = ast.make_stmt(callp);
        ast.add_op2p(postp, st);
    }

    fn convert_scheme_value_queue(&mut self, ast: &mut Ast, nba: &Nba, partial: bool) {
        let (nodep, vscp, scopep) = (nba.nodep, nba.vscp, nba.scopep);
        let flp = ast.fileline(vscp);
        let varp = ast.var_scope_data(vscp).varp.unwrap();
        let base_name = format!("__{}", ast.var_short_name(varp));

        // Unlink and capture the RHS value
        let rhsp = ast.unlink_fr_back_nolink(ast.op1p(nodep).expect("AssignDly rhsp"));
        let captured_rhsp = self.capture_val(ast, scopep, nodep, rhsp, &format!("Val{base_name}"));

        // Unlink and capture the LHS reference
        let lhsp = ast.unlink_fr_back_nolink(ast.op2p(nodep).expect("AssignDly lhsp"));
        let captured_lhsp = self.capture_lhs(ast, scopep, nodep, lhsp, &base_name);

        // RHS value (can be widened/masked iff Partial)
        let mut valuep = captured_rhsp;
        // RHS mask (iff Partial)
        let mut maskp: Option<NodeId> = None;

        // Running node for LHS deconstruction
        let mut lhs_nodep = captured_lhsp;

        // If partial updates are required, construct the mask and the widened value
        if partial {
            // Type of array element
            let mut edtypep = ast.skip_refp(ast.dtype(vscp).unwrap());
            while ast.kind(edtypep) == NodeKind::UnpackArrayDType {
                edtypep = ast.skip_refp(ast.sub_dtypep(edtypep).expect("array without subDType"));
            }

            if ast.kind(lhs_nodep) == NodeKind::Sel {
                // This is a partial assignment. Need to create a mask and widen the value to
                // element size.
                let l_selp = lhs_nodep;
                lhs_nodep = ast.op1p(l_selp).unwrap();
                let s_lsbp = ast.op2p(l_selp).unwrap();
                let s_width = ast.sel_data(l_selp).width_const;

                // Create mask value
                maskp = Some(if ast.kind(s_lsbp) == NodeKind::Const {
                    // Constant mask we can compute here
                    let cp = ast.new_const_dtyped(&mut self.dt, flp, edtypep);
                    let lsb = ast.const_i32(s_lsbp);
                    ast.const_data_mut(cp).num.set_mask(s_width, lsb);
                    cp
                } else {
                    // A non-constant mask we must compute at run-time.
                    let onesp = ast.new_const_widthed(&mut self.dt, flp, s_width, 0);
                    ast.const_data_mut(onesp).num.set_all_bits1();
                    self.create_widened(
                        ast,
                        flp,
                        scopep,
                        edtypep,
                        s_lsbp,
                        s_width,
                        &format!("Mask{base_name}"),
                        onesp,
                        nodep,
                    )
                });

                // Adjust value to element size
                valuep =
                    if ast.kind(valuep) == NodeKind::Const && ast.kind(s_lsbp) == NodeKind::Const {
                        // Constant value with constant select we can compute here
                        let cp = ast.new_const_dtyped(&mut self.dt, flp, edtypep);
                        let lsb = ast.const_i32(s_lsbp);
                        let src = ast.const_data(valuep).num.clone();
                        let n = &mut ast.const_data_mut(cp).num;
                        n.set_all_bits0();
                        n.op_sel_into(&src, lsb, s_width);
                        ast.delete_tree(valuep);
                        cp
                    } else {
                        // A non-constant value we must adjust.
                        self.create_widened(
                            ast,
                            flp,
                            scopep,
                            edtypep,
                            s_lsbp,
                            s_width,
                            &format!("Elem{base_name}"),
                            valuep,
                            nodep,
                        )
                    };
            } else {
                // If this assignment is not partial, set mask to ones and we are done
                let ones = ast.new_const_dtyped(&mut self.dt, flp, edtypep);
                ast.const_data_mut(ones).num.set_all_bits1();
                maskp = Some(ones);
            }
        }

        // Extract array indices
        let mut idxps: Vec<NodeId> = Vec::new();
        {
            assert!(
                ast.kind(lhs_nodep) == NodeKind::ArraySel,
                "Unexpected LHS form"
            );
            while ast.kind(lhs_nodep) == NodeKind::ArraySel {
                let a_selp = lhs_nodep;
                idxps.push(ast.unlink_fr_back_nolink(ast.op2p(a_selp).unwrap()));
                lhs_nodep = ast.op1p(a_selp).unwrap();
            }
            assert!(
                ast.kind(lhs_nodep) == NodeKind::VarRef,
                "Unexpected LHS form"
            );
            idxps.reverse();
        }

        // Done with the LHS at this point
        ast.push_deletep(captured_lhsp);

        // Enqueue the update at the site of the original NBA
        let queue_vscp = self.vscp_info[&vscp].queue_vscp.unwrap();
        let q = Self::vref(ast, flp, queue_vscp, VAccess::READWRITE);
        let callp = ast.new_cmethod_hard(flp, q, VCMethod::from_ascii("enqueue").unwrap());
        let vd = self.void_dtype(ast, flp);
        ast.set_dtype(callp, Some(vd));
        ast.add_op2p(callp, valuep);
        if partial {
            ast.add_op2p(callp, maskp.unwrap());
        }
        for indexp in idxps {
            ast.add_op2p(callp, indexp);
        }
        let st = ast.make_stmt(callp);
        ast.add_here_this_as_next(nodep, st);

        // Delete original NBA
        let p = ast.unlink_fr_back_nolink(nodep);
        ast.push_deletep(p);
    }

    /// Record where a variable is assigned (V3Delayed.cpp:1011)
    fn record_write_ref(&mut self, ast: &Ast, nodep: NodeId, non_blocking: bool) {
        // Ignore references in certain contexts
        if self.ignore_blk_and_nblk {
            return;
        }
        // Ignore if it's an array
        let vscp = ast
            .var_ref_data(nodep)
            .var_scopep
            .expect("VarRef without VarScope");
        let dt = ast.skip_refp(ast.dtype(vscp).unwrap());
        if ast.kind(dt) == NodeKind::UnpackArrayDType {
            return;
        }
        self.write_refs
            .entry(vscp)
            .or_default()
            .push(WriteReference {
                refp: nodep,
                is_nba: non_blocking,
                in_non_comb: self.in_non_comb_logic,
            });
    }

    fn is_procedure_with_sentreep(ast: &Ast, nodep: NodeId, kind: NodeKind) -> bool {
        ast.kind(nodep) == kind && ast.op1p(nodep).is_some()
    }

    /// Visit AstCFunc from a AstNodeCCall (V3Delayed.cpp:1035)
    fn visit_called_cfunc(&mut self, ast: &mut Ast, nodep: NodeId) {
        let state = self
            .cfuncs_cache
            .entry(nodep)
            .or_insert_with(|| CFuncCache {
                timing_domains: Vec::new(),
                includes: Vec::new(),
                state: CFuncState::Uninitialized,
            })
            .state;
        match state {
            CFuncState::Uninitialized => {
                // Save current state
                let saved = std::mem::take(&mut self.timing_domains);

                // Visit
                self.cfuncs_cache.get_mut(&nodep).unwrap().state = CFuncState::Visiting;
                self.call_stack.push(nodep);
                {
                    let saved_cfuncp = self.cfuncp;
                    self.cfuncp = Some(nodep);
                    ast.iterate_children(self, nodep);
                    self.cfuncp = saved_cfuncp;
                }
                self.call_stack.pop();
                self.cfuncs_cache.get_mut(&nodep).unwrap().state = CFuncState::Initialized;

                // Save a cache
                let value = self.cfuncs_cache.get_mut(&nodep).unwrap();
                value.timing_domains = std::mem::take(&mut self.timing_domains);
                self.timing_domains = saved;
            }
            CFuncState::Visiting => {
                let mut i = self.call_stack.len() - 1;
                while self.call_stack[i] != nodep {
                    let f = self.call_stack[i];
                    let inc = &mut self.cfuncs_cache.get_mut(&f).unwrap().includes;
                    if !inc.contains(&nodep) {
                        inc.push(nodep);
                    }
                    i -= 1;
                }
                return; // Break recursion
            }
            CFuncState::Initialized => {}
        }
        let mut visited = HashSet::new();
        self.add_cfunc_cached_values(nodep, &mut visited);
    }

    fn tree_has_static(ast: &Ast, sentreep: NodeId) -> bool {
        let mut p = ast.op1p(sentreep);
        while let Some(s) = p {
            if ast.sen_item_data(s).edge_type == VEdgeType::STATIC {
                return true;
            }
            p = ast.next(s);
        }
        false
    }

    fn funcp_of_call(ast: &Ast, nodep: NodeId) -> Option<NodeId> {
        match ast.kind(nodep) {
            NodeKind::CCall => ast.c_call_data(nodep).funcp,
            NodeKind::CMethodCall => ast.c_method_call_data(nodep).funcp,
            NodeKind::CNew => ast.c_new_data(nodep).funcp,
            k => panic!("not a NodeCCall: {k:?}"),
        }
    }
}

impl Visitor for DelayedVisitor<'_> {
    // VISITORS
    fn visit_netlist(&mut self, ast: &mut Ast, nodep: NodeId) {
        ast.iterate_children(self, nodep);
        // Decide which scheme to use for each variable and do the 'prepare' step
        for vscp in self.vscps.clone() {
            let scheme = self.choose_scheme(ast, vscp);
            self.vscp_info.get_mut(&vscp).unwrap().scheme = scheme;
            // Run 'prepare' step
            match scheme {
                Scheme::Undecided => panic!("Failed to choose NBA scheme"),
                Scheme::UnsupportedCompoundArrayInLoop => {
                    // Will report error at the site of the NBA
                }
                Scheme::ShadowVar => {
                    self.n_scheme_shadow_var += 1.0;
                    self.prepare_scheme_shadow_var(ast, vscp);
                }
                Scheme::ShadowVarMasked => {
                    self.n_scheme_shadow_var_masked += 1.0;
                    self.prepare_scheme_shadow_var_masked(ast, vscp);
                }
                Scheme::FlagShared => {
                    self.n_scheme_flag_shared += 1.0;
                    self.prepare_scheme_flag_shared(ast, vscp);
                }
                Scheme::FlagUnique => {
                    self.n_scheme_flag_unique += 1.0;
                    self.prepare_scheme_flag_unique(ast, vscp);
                }
                Scheme::ValueQueueWhole => {
                    self.n_scheme_value_queues_whole += 1.0;
                    self.prepare_scheme_value_queue(ast, vscp, false);
                }
                Scheme::ValueQueuePartial => {
                    self.n_scheme_value_queues_partial += 1.0;
                    self.prepare_scheme_value_queue(ast, vscp, true);
                }
            }
        }
        // Convert all NBAs
        let nbas = std::mem::take(&mut self.nbas);
        for nba in &nbas {
            let scheme = self.vscp_info[&nba.vscp].scheme;
            // Run 'convert' step
            match scheme {
                Scheme::Undecided => panic!("Unreachable"),
                Scheme::UnsupportedCompoundArrayInLoop => {
                    // TODO (upstream): make this an E_UNSUPPORTED...
                    let fl = ast.fileline(nba.nodep);
                    self.ctx.diag.emit(
                        Severity::Warning,
                        Some(Code::BLKLOOPINIT),
                        fl,
                        "Unsupported: Non-blocking assignment to array with compound element \
                         type inside loop",
                    );
                }
                Scheme::ShadowVar => self.convert_scheme_shadow_var(ast, nba.nodep, nba.vscp),
                Scheme::ShadowVarMasked => {
                    self.convert_scheme_shadow_var_masked(ast, nba.nodep, nba.vscp)
                }
                Scheme::FlagShared => self.convert_scheme_flag_shared(ast, nba),
                Scheme::FlagUnique => self.convert_scheme_flag_unique(ast, nba),
                Scheme::ValueQueueWhole => self.convert_scheme_value_queue(ast, nba, false),
                Scheme::ValueQueuePartial => self.convert_scheme_value_queue(ast, nba, true),
            }
        }
    }

    fn visit_scope(&mut self, ast: &mut Ast, nodep: NodeId) {
        let saved = self.scopep;
        self.scopep = Some(nodep);
        ast.iterate_children(self, nodep);
        self.scopep = saved;
    }

    fn visit_active(&mut self, ast: &mut Ast, nodep: NodeId) {
        assert!(self.activep.is_none(), "Should not nest");
        let (s_active, s_ignore, s_noncomb) = (
            self.activep,
            self.ignore_blk_and_nblk,
            self.in_non_comb_logic,
        );
        self.activep = Some(nodep);
        let sentreep = ast
            .active_data(nodep)
            .sentreep
            .expect("Active without sentreep");
        self.ignore_blk_and_nblk =
            Self::tree_has_static(ast, sentreep) || ast.sen_tree_has_initial(sentreep);
        self.in_non_comb_logic = ast.sen_tree_has_clocked(sentreep);
        ast.iterate_children(self, nodep);
        self.activep = s_active;
        self.ignore_blk_and_nblk = s_ignore;
        self.in_non_comb_logic = s_noncomb;
    }

    fn visit_node_procedure(&mut self, ast: &mut Ast, nodep: NodeId) {
        let s_needs_initial = self.needs_initial_trigger;
        let s_nba_event_sentreeps = std::mem::take(&mut self.nba_event_sentreeps);
        let first_nba_added_index = self.nbas.len();
        {
            let (s_susp, s_procp, s_ignore, s_noncomb) = (
                self.in_suspendable_or_fork,
                self.procp,
                self.ignore_blk_and_nblk,
                self.in_non_comb_logic,
            );
            // When we are dealing with initial block we need to treat it as suspendable when we
            // meet a NBA
            let suspendable = ast.node_procedure_suspendable(nodep);
            self.in_suspendable_or_fork = suspendable || ast.kind(nodep) == NodeKind::Initial;
            self.procp = Some(nodep);
            if suspendable {
                self.ignore_blk_and_nblk = false;
                self.in_non_comb_logic = true;
            }
            ast.iterate_children(self, nodep);
            self.in_suspendable_or_fork = s_susp;
            self.procp = s_procp;
            self.ignore_blk_and_nblk = s_ignore;
            self.in_non_comb_logic = s_noncomb;
        }
        let contains_clocked = |ast: &Ast, mut itemp: Option<NodeId>| {
            while let Some(i) = itemp {
                if ast.sen_item_data(i).edge_type.clocked_stmt() {
                    return true;
                }
                itemp = ast.next(i);
            }
            false
        };
        let activep = self.activep.expect("Procedure not under Active");
        let active_sentreep = ast.active_data(activep).sentreep.unwrap();
        let add_initial_trigger = self.needs_initial_trigger
            && !(Self::is_procedure_with_sentreep(ast, nodep, NodeKind::Always)
                || Self::is_procedure_with_sentreep(ast, nodep, NodeKind::AlwaysObserved)
                || Self::is_procedure_with_sentreep(ast, nodep, NodeKind::AlwaysReactive))
            && !contains_clocked(ast, ast.op1p(active_sentreep));
        let nba_event_sentreeps =
            std::mem::replace(&mut self.nba_event_sentreeps, s_nba_event_sentreeps);
        self.needs_initial_trigger = s_needs_initial;
        // (restorers run at function exit; the early-outs below are therefore after the
        // restore, like VL_RESTORER's destructor order)
        let _ = &nba_event_sentreeps;
        if self.timing_domains.is_empty() && !add_initial_trigger {
            return;
        }

        // There were some timing domains involved in the process. Add all of them as
        // sensitivities of all NBA targets in this process. Note this is a bit of a
        // sledgehammer, we should only need those that directly precede the NBA in control
        // flow, but that is hard to compute, so we will hammer away.

        // First gather all senItems
        let mut sen_itemp: Option<NodeId> = None;
        if add_initial_trigger {
            let fl = ast.fileline(nodep);
            sen_itemp = Some(ast.new_sen_item_kind(fl, VEdgeType::INITIAL_NBA));
            self.n_initial_nba += 1.0;
        }

        for domainp in std::mem::take(&mut self.timing_domains) {
            if let Some(senses) = ast.op1p(domainp) {
                let c = ast.clone_tree(senses, true);
                sen_itemp = Some(ast.add_next(sen_itemp, c));
            }
        }
        // Add them to all nba targets we gathered in this process
        let sen_itemp = sen_itemp.expect("No sensitivity items gathered");
        for i in first_nba_added_index..self.nbas.len() {
            let vscp = self.nbas[i].vscp;
            let mut info = self.vscp_info.remove(&vscp).unwrap();
            info.add_sensitivity_items(ast, self.ctx, sen_itemp);
            self.vscp_info.insert(vscp, info);
        }
        for sentreep in nba_event_sentreeps {
            let c = ast.clone_tree(sen_itemp, true);
            ast.sen_tree_add_sensesp(sentreep, c);
        }
        // Done with these
        ast.delete_tree(sen_itemp);
    }

    fn visit_fork(&mut self, ast: &mut Ast, nodep: NodeId) {
        let (s_susp, s_noncomb) = (self.in_suspendable_or_fork, self.in_non_comb_logic);
        self.in_suspendable_or_fork = true;
        // Each branch runs as a process of its own (V3SchedTiming transformForks), so its
        // blocking assignments are not combinational logic, like a suspendable process
        self.in_non_comb_logic = true;
        ast.iterate_children(self, nodep);
        self.in_suspendable_or_fork = s_susp;
        self.in_non_comb_logic = s_noncomb;
    }

    fn visit_c_await(&mut self, ast: &mut Ast, nodep: NodeId) {
        if let Some(s) = ast.c_await_data(nodep).sentreep {
            ins_insert(&mut self.timing_domains, s);
        }
        ast.iterate_children(self, nodep);
    }

    fn visit_fire_event(&mut self, ast: &mut Ast, nodep: NodeId) {
        let flp = ast.fileline(nodep);

        let eventp = ast.unlink_fr_back_nolink(ast.op1p(nodep).expect("FireEvent operandp"));

        // Enqueue for clearing 'triggered' state on next eval
        let cstmtp = ast.new_node(NodeKind::CStmt, flp);
        ast.cstmt_add_text(cstmtp, "vlSymsp->fireEvent(");
        ast.add_op1p(cstmtp, eventp);
        ast.cstmt_add_text(cstmtp, ");");

        let mut newp = cstmtp;
        let vrefp = (ast.kind(eventp) == NodeKind::VarRef).then_some(eventp);
        let delayed = ast.fire_event_data(nodep).delayed;
        if delayed && (self.cfuncp.is_some() || vrefp.is_none()) {
            // V3Timing converts these with --timing
            self.ctx.diag.emit(
                Severity::Error,
                Some(Code::E_NOTIMING),
                flp,
                &format!(
                    "Nonblocking event trigger {} requires --timing",
                    if self.cfuncp.is_some() {
                        "in a non-inlined function/task"
                    } else {
                        "of a class or interface member or array element"
                    }
                ),
            );
        } else if delayed {
            let vrefp = vrefp.unwrap();
            let evarp = ast.var_ref_data(vrefp).varp.unwrap();
            let newvarname = format!("_{}", ast.var_short_name(evarp));
            let ev_vscp = ast.var_ref_data(vrefp).var_scopep.unwrap();
            let ev_scopep = ast.var_scope_data(ev_vscp).scopep.unwrap();
            let dlyvscp = self.make_bits(ast, flp, ev_scopep, 1, &newvarname);

            let postp = ast.new_node(NodeKind::AlwaysPost, flp);
            let r = Self::vref(ast, flp, dlyvscp, VAccess::READ);
            let ifp = ast.new_if(flp, r, None, None);
            ast.add_op2p(postp, ifp);

            let m_activep = self.activep.expect("No active to handle FireEvent");
            let mut sentreep = ast.active_data(m_activep).sentreep.unwrap();
            let activep;
            if self.in_suspendable_or_fork
                && (ast.sen_tree_has_initial(sentreep) || ast.sen_tree_has_clocked(sentreep))
            {
                // Suspendable code can trigger whenever it resumes, so fire when its NBAs are
                // committed (see visit_node_procedure), clearing the flag like
                // Scheme::FlagUnique
                let has_clocked = ast.sen_tree_has_clocked(sentreep);
                let st = ast.new_node(NodeKind::SenTree, flp);
                if has_clocked {
                    let c = ast.clone_tree(ast.op1p(sentreep).unwrap(), true);
                    ast.add_op1p(st, c);
                }
                sentreep = st;
                self.nba_event_sentreeps.push(sentreep);
                self.needs_initial_trigger |= self.timing_domains.is_empty();
                let dvarp = ast.var_scope_data(dlyvscp).varp.unwrap();
                ast.var_data_mut(dvarp).ignore_post_write = true;
                let w = Self::vref(ast, flp, dlyvscp, VAccess::WRITE);
                let f = self.bit_const(ast, flp, false);
                let a = self.nba_assign(ast, flp, w, f);
                ast.add_op2p(ifp, a);
                activep = ast.new_active(flp, "nba-event", sentreep);
                ast.add_op1p(activep, sentreep); // senTreeStorep
            } else {
                activep = ast.new_active(flp, "nba-event", sentreep);
                let prep = ast.new_node(NodeKind::AlwaysPre, flp);
                let w = Self::vref(ast, flp, dlyvscp, VAccess::WRITE);
                let f = self.bit_const(ast, flp, false);
                let a = self.nba_assign(ast, flp, w, f);
                ast.add_op2p(prep, a);
                ast.add_op2p(activep, prep);
            }
            ast.add_op2p(ifp, newp);
            ast.add_next_here(m_activep, activep);
            ast.add_op2p(activep, postp);

            let w = Self::vref(ast, flp, dlyvscp, VAccess::WRITE);
            let t = self.bit_const(ast, flp, true);
            newp = self.nba_assign(ast, flp, w, t);
        }
        ast.replace_with(nodep, newp);
        ast.delete_tree(nodep);
    }

    fn visit_assign_dly(&mut self, ast: &mut Ast, nodep: NodeId) {
        // Prevent double processing due to AstExprStmt being moved before this node
        if !self.dly_visited.insert(nodep) {
            return;
        }

        if self.cfuncp.is_some() {
            if ast
                .netlist_data(self.netlistp.unwrap())
                .nba_eventp
                .is_none()
            {
                let fl = ast.fileline(nodep);
                self.ctx.diag.emit(
                    Severity::Error,
                    Some(Code::E_NOTIMING),
                    fl,
                    "Delayed assignment in a non-inlined function/task requires --timing",
                );
            }
            return;
        }
        assert!(self.procp.is_some(), "Delayed assignment not under process");
        let activep = self.activep.expect("<= not under sensitivity block");
        let scopep = self.scopep.expect("<= not under scope");
        let active_sentreep = ast.active_data(activep).sentreep.unwrap();
        assert!(
            self.in_suspendable_or_fork || ast.sen_tree_has_clocked(active_sentreep),
            "<= assignment in non-clocked block, should have been converted in V3Active"
        );

        self.needs_initial_trigger |= self.timing_domains.is_empty();

        // Grab the reference to the target of the NBA, also lift ExprStmt statements on the LHS
        let saved_curr = self.curr_nba_lhs_refp;
        assert!(saved_curr.is_none(), "NBAs should not nest");
        let mut stack = vec![ast.op2p(nodep).expect("AssignDly lhsp")];
        while let Some(currp) = stack.pop() {
            if ast.kind(currp) == NodeKind::ExprStmt {
                // Move statements before the NBA
                if let Some(stmts) = ast.op1p(currp) {
                    let s = ast.unlink_fr_back_with_next(stmts);
                    ast.add_here_this_as_next(nodep, s);
                }
                // Replace with result
                let res = ast.unlink_fr_back_nolink(ast.op2p(currp).expect("ExprStmt resultp"));
                ast.replace_with(currp, res);
                // Get rid of the AstExprStmt
                ast.push_deletep(currp);
                stack.push(res);
                continue;
            }
            if ast.kind(currp) == NodeKind::VarRef {
                let access = ast.var_ref_data(currp).access;
                // Ignore reads (e.g.: '_[*here*] <= _')
                if access == VAccess::READ {
                    continue;
                }
                // A RW ref on the LHS is asking for trouble at this point.
                assert!(!access.is_rw(), "RW ref on LHS of NBA");
                // Multiple target variables
                assert!(
                    self.curr_nba_lhs_refp.is_none(),
                    "Multiple Write refs on LHS of NBA"
                );
                // Hold on to it
                self.curr_nba_lhs_refp = Some(currp);
            }
            for n in (1..=4).rev() {
                let mut kids = ast.op_list(currp, n);
                kids.reverse();
                stack.extend(kids);
            }
        }
        let curr_ref = self.curr_nba_lhs_refp.expect("NBA without target variable");
        // The target variable of the NBA (there can only be one per NBA at this point)
        let vscp = ast.var_ref_data(curr_ref).var_scopep.unwrap();
        // Record it on first encounter
        let info = self.vscp_info.entry(vscp).or_insert_with(VarScopeInfo::new);
        if info.first_nba_refp.is_none() {
            info.first_nba_refp = Some(curr_ref);
            info.first_activep = Some(activep);
            self.vscps.push(vscp);
        }
        // Note usage context
        let lhsp = ast.op2p(nodep).unwrap();
        let in_loop = self.in_loop;
        let in_susp = self.in_suspendable_or_fork;
        let info = self.vscp_info.get_mut(&vscp).unwrap();
        info.whole |= ast.kind(lhsp) == NodeKind::VarRef;
        info.partial |= ast.kind(lhsp) == NodeKind::Sel;
        info.in_loop |= in_loop;
        info.in_susp_or_fork |= in_susp;
        // Sensitivity might be non-clocked, in a suspendable process, which are handled
        // elsewhere
        if ast.sen_tree_has_clocked(active_sentreep) {
            let first_activep = self.vscp_info[&vscp].first_activep;
            if first_activep != Some(activep) {
                let varp = ast.var_scope_data(vscp).varp.unwrap();
                if self.multidriven_warned.insert(varp)
                    && !self.ctx.diag.warn_is_off(Code::MULTIDRIVEN)
                {
                    let fl = ast.fileline(varp);
                    self.ctx.diag.emit(
                        Severity::Warning,
                        Some(Code::MULTIDRIVEN),
                        fl,
                        &format!(
                            "Signal has multiple driving blocks with different clocking: {}\n\
                             ... Location of first driving block\n\
                             ... Location of other driving block",
                            pretty_name_q(ast, varp)
                        ),
                    );
                }
            }
            // Add this sensitivity to the variable
            let mut info = self.vscp_info.remove(&vscp).unwrap();
            info.add_sensitivity_tree(ast, self.ctx, active_sentreep);
            self.vscp_info.insert(vscp, info);
        }

        // Record the NBA for later processing
        self.nbas.push(Nba {
            nodep,
            vscp,
            scopep,
        });

        // Record write reference
        self.record_write_ref(ast, curr_ref, true);

        ast.iterate_children(self, nodep);
        self.curr_nba_lhs_refp = saved_curr;
    }

    fn visit_var_ref(&mut self, ast: &mut Ast, nodep: NodeId) {
        // Already checked the NBA LHS ref, ignore here
        if Some(nodep) == self.curr_nba_lhs_refp {
            return;
        }
        // Only care about write refs
        if !ast.var_ref_data(nodep).access.is_write_or_rw() {
            return;
        }
        // Record write reference
        self.record_write_ref(ast, nodep, false);
    }

    fn visit_loop(&mut self, ast: &mut Ast, nodep: NodeId) {
        let saved = self.in_loop;
        self.in_loop = true;
        ast.iterate_children(self, nodep);
        self.in_loop = saved;
    }

    fn visit_node_c_call(&mut self, ast: &mut Ast, nodep: NodeId) {
        ast.iterate_children(self, nodep);
        // We need to visit bodies of non-inlined functions
        // (V3ClassGraph::getCallPossibleCFuncs is not ported, see module docs)
        if let Some(funcp) = Self::funcp_of_call(ast, nodep) {
            self.visit_called_cfunc(ast, funcp);
        }
    }

    fn visit_c_func(&mut self, ast: &mut Ast, nodep: NodeId) {
        // Check whether it was already visited by visit_called_cfunc()
        if self
            .cfuncs_cache
            .get(&nodep)
            .is_some_and(|v| v.state != CFuncState::Uninitialized)
        {
            return;
        }
        let saved_cfuncp = self.cfuncp;
        // Its timing domains are those of the processes calling it, see visit_called_cfunc()
        let saved_td = std::mem::take(&mut self.timing_domains);
        self.cfuncp = Some(nodep);
        ast.iterate_children(self, nodep);
        self.cfuncp = saved_cfuncp;
        self.timing_domains = saved_td;
    }

    // Pre/Post logic are created here and their content need no further changes, so ignore.
    fn visit_always_pre(&mut self, _ast: &mut Ast, _nodep: NodeId) {}
    fn visit_always_post(&mut self, _ast: &mut Ast, _nodep: NodeId) {}
}

/// `V3Delayed::delayedAll`
pub fn delayed_all(ast: &mut Ast, netlist: NodeId, ctx: &mut Ctx) {
    let tt = ast
        .netlist_data(netlist)
        .type_tablep
        .expect("Netlist without TypeTable");
    let mut v = DelayedVisitor {
        ctx,
        dt: DTypeTable::new(tt),
        multidriven_warned: HashSet::new(),
        dly_visited: HashSet::new(),
        cfuncs_cache: HashMap::new(),
        vscp_info: HashMap::new(),
        write_refs: HashMap::new(),
        timing_domains: Vec::new(),
        dly_tmps: SharedTmps::new("__Vdly", VVarType::BLOCKTEMP),
        cq_dtypeps: HashMap::new(),
        call_stack: Vec::new(),
        activep: None,
        cfuncp: None,
        procp: None,
        scopep: None,
        in_loop: false,
        in_suspendable_or_fork: false,
        ignore_blk_and_nblk: false,
        in_non_comb_logic: false,
        needs_initial_trigger: false,
        nba_event_sentreeps: Vec::new(),
        curr_nba_lhs_refp: None,
        netlistp: Some(netlist),
        nbas: Vec::new(),
        vscps: Vec::new(),
        next_dlyp: None,
        prev_vscp: None,
        n_scheme_shadow_var: 0.0,
        n_scheme_shadow_var_masked: 0.0,
        n_scheme_flag_shared: 0.0,
        n_scheme_flag_unique: 0.0,
        n_scheme_value_queues_whole: 0.0,
        n_scheme_value_queues_partial: 0.0,
        n_shared_set_flags: 0.0,
        n_initial_nba: 0.0,
        non_inlined_cawaits_with_sentree: 0.0,
    };
    ast.accept(&mut v, netlist);
    // ~VarScopeInfo: the SenTree might not be linked if there was an error
    for info in v.vscp_info.values() {
        if let Some(s) = info.sentreep {
            if ast.back(s).is_none() {
                ast.delete_tree(s);
            }
        }
    }
    // ~DelayedVisitor
    let st = &mut v.ctx.diag.stats;
    st.add(
        "NBA, variables using ShadowVar scheme",
        v.n_scheme_shadow_var,
    );
    st.add(
        "NBA, variables using ShadowVarMasked scheme",
        v.n_scheme_shadow_var_masked,
    );
    st.add(
        "NBA, variables using FlagShared scheme",
        v.n_scheme_flag_shared,
    );
    st.add(
        "NBA, variables using FlagUnique scheme",
        v.n_scheme_flag_unique,
    );
    st.add(
        "NBA, variables using ValueQueueWhole scheme",
        v.n_scheme_value_queues_whole,
    );
    st.add(
        "NBA, variables using ValueQueuePartial scheme",
        v.n_scheme_value_queues_partial,
    );
    st.add("Optimizations, NBA flags shared", v.n_shared_set_flags);
    st.add("Procedures needing initial NBA trigger", v.n_initial_nba);
    st.add(
        "Non-inlined co_awaits with SenTree",
        v.non_inlined_cawaits_with_sentree,
    );
    ast.do_deletes();
}
