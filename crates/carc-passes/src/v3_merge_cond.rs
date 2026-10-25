// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Port of V3MergeCond.cpp (Verilator 5.053 rev 1838b6ed0)
//!
//! Merges consecutive statements guarded by the same condition (`lhs = c ? a : b` and
//! `if (c) ...`) under a single `if`, after moving mergeable conditionals next to each other
//! with a dependency-checked code motion.
//!
//! C++-emission-motivated: the whole pass is a performance transformation for the generated
//! C++ (fewer repeated condition evaluations); in particular the `(1'b1 & x)` cleaning mask
//! (`maskLsb`) and `yieldsOneOrZero` reasoning exist because the pass runs after V3Clean, and
//! `CCast` is skipped when extracting the condition.
//!
//! Notes:
//! * NODE STATE `user1..user4` become hash maps/sets in the visitors (`user1`: variables
//!   referenced by the pending merge condition, `user2`: cheap nodes, `user3`: statement
//!   properties and last-conditional-with-condition, `user4`: processed marks), cleared at the
//!   points where the C++ clears the corresponding user storage.
//! * `V3Hasher` is the stand-in `crate::hasher` (equal trees hash equal; values differ), so
//!   `V3DupFinder` bucket sizes differ from Verilator but results do not.

use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};

use carc_ast::{Ast, NodeId, NodeKind, VBasicDTypeKwd, VBranchPred, VVarType, Visitor};

use crate::Ctx;
use crate::late_util::{ccall_funcp, dtype_table, is_pure, op_named};
use crate::v3_combine::{V3DupFinder, same_tree};

//######################################################################
// Utilities

fn as_stmt(ast: &Ast, n: Option<NodeId>) -> Option<NodeId> {
    n.filter(|x| ast.kind(*x).is_node_stmt())
}

/// `extractCondFromRhs` (V3MergeCond.cpp:98).
fn extract_cond_from_rhs(ast: &Ast, rhsp: NodeId) -> Option<NodeId> {
    if ast.kind(rhsp) == NodeKind::Cond {
        return Some(rhsp);
    }
    if ast.kind(rhsp) == NodeKind::And {
        let r = ast.op(rhsp, 2)?;
        if ast.kind(r) == NodeKind::Cond
            && ast
                .op(rhsp, 1)
                .is_some_and(|l| ast.kind(l) == NodeKind::Const)
        {
            return Some(r);
        }
    }
    None
}

//######################################################################
// Structure containing information required for code motion/merging

#[derive(Default, Clone)]
struct StmtProperties {
    condp: Option<NodeId>,     // The condition expression, if a conditional node
    rd_vars: BTreeSet<NodeId>, // Variables read by this statement
    wr_vars: BTreeSet<NodeId>, // Variables written by this statement
    is_fence: bool,            // Nothing should move across this statement, nor be merged
    side_effect: bool,         // Statement may have side effect, without access to model state
    impl_pub_rd: bool,         // Statement may implicitly read public state (without VarRef)
    impl_pub_wr: bool,         // Statement may implicitly write public state (without VarRef)
    expl_pub_ref: bool,        // Statement explicitly references public state via VarRef
    prev_with_same_condp: Option<NodeId>, // Previous node in same list, with same condition
}

impl StmtProperties {
    fn writes_condition_var(&self, user1: &HashSet<NodeId>, cond_pub_writable: bool) -> bool {
        // This relies on MarkVarsVisitor having been called on the condition node
        if self.wr_vars.iter().any(|v| user1.contains(v)) {
            return true;
        }
        // If the condition contains a public variable, check if it might be written
        cond_pub_writable && self.impl_pub_wr
    }
}

type PropMap = HashMap<NodeId, StmtProperties>;

/// Local re-implementation of `AstVar::isSigPublic()` (V3AstNodes.cpp:4610); `allPublic()` is
/// passed in because the option set is not reachable from the AST.
fn is_sig_public(ast: &Ast, varp: NodeId, all_public: bool) -> bool {
    let d = ast.var_data(varp);
    (d.sig_public || (all_public && !d.var_type.is_temp() && d.var_type != VVarType::GENVAR))
        && d.var_type != VVarType::IFACEREF
}

//######################################################################
// Code motion analysis and implementation

struct CodeMotionAnalysis<'a> {
    props: &'a mut PropMap,
    cond_user3: &'a mut HashMap<NodeId, NodeId>,
    all_public: bool,
    stack: Vec<V3DupFinder>,
    propsp: Option<NodeId>, // Statement whose StmtProperties is being filled
}

impl CodeMotionAnalysis<'_> {
    /// `extractCondition` (V3MergeCond.cpp:184).
    fn extract_condition(ast: &Ast, nodep: NodeId) -> Option<NodeId> {
        let mut conditionp = None;
        let k = ast.kind(nodep);
        if k.is_node_assign() {
            let rhsp = ast.op(nodep, 1)?;
            if let Some(c) = extract_cond_from_rhs(ast, rhsp) {
                conditionp = ast.op(c, 1);
            }
        } else if k.is_node_if() {
            conditionp = ast.op(nodep, 1);
        }
        while let Some(c) = conditionp {
            if ast.kind(c) != NodeKind::CCast {
                break;
            }
            conditionp = ast.op(c, 1);
        }
        conditionp
    }

    fn cur(&mut self) -> &mut StmtProperties {
        self.props
            .entry(self.propsp.expect("no current stmt"))
            .or_default()
    }

    fn analyze_stmt(&mut self, ast: &mut Ast, nodep: NodeId, try_cond_match: bool) {
        // VL_RESTORER(m_propsp); keep hold of props of enclosing statement
        let outer = self.propsp;
        self.propsp = Some(nodep);
        self.props.entry(nodep).or_default();

        // Extract condition from statement
        if let Some(condp) = Self::extract_condition(ast, nodep) {
            // Remember condition node. We always need this as it is used in the later traversal.
            self.cur().condp = Some(condp);
            // If this is a conditional statement, try to find an earlier one with the same
            // condition in the same list (unless we know this node is in a singleton list).
            if try_cond_match {
                let dup = self
                    .stack
                    .last()
                    .expect("dup finder stack")
                    .find_duplicate(ast, condp);
                match dup {
                    None => {
                        // First time seeing this condition in the current list
                        self.stack.last_mut().unwrap().insert(ast, condp);
                        // Remember last statement with this condition (which is this statement)
                        self.cond_user3.insert(condp, nodep);
                    }
                    Some(firstp) => {
                        // Seen a conditional with the same condition earlier in the current list
                        let prev = self.cond_user3.get(&firstp).copied();
                        self.cur().prev_with_same_condp = prev;
                        // Remember last statement with this condition (which is this statement)
                        self.cond_user3.insert(firstp, nodep);
                    }
                }
            }
        }

        // Analyze this statement
        self.analyze_node(ast, nodep);

        // If there is an enclosing statement, propagate properties upwards
        if let Some(o) = outer {
            let mine = self.props.get(&nodep).cloned().unwrap_or_default();
            let op = self.props.entry(o).or_default();
            op.rd_vars.extend(mine.rd_vars.iter().copied());
            op.wr_vars.extend(mine.wr_vars.iter().copied());
            op.is_fence |= mine.is_fence;
            op.side_effect |= mine.side_effect;
            op.impl_pub_rd |= mine.impl_pub_rd;
            op.impl_pub_wr |= mine.impl_pub_wr;
            op.expl_pub_ref |= mine.expl_pub_ref;
        }
        self.propsp = outer;
    }

    fn analyze_var_ref(&mut self, ast: &Ast, nodep: NodeId) {
        let d = ast.var_ref_data(nodep);
        let access = d.access;
        let varp = d.varp.expect("unlinked VarRef");
        let all_public = self.all_public;
        let vd = ast.var_data(varp);
        let public =
            is_sig_public(ast, varp, all_public) || vd.is_written_by_dpi || vd.is_read_by_dpi;
        let p = self.cur();
        // Gather read and written variables
        if access.is_read_or_rw() {
            p.rd_vars.insert(varp);
        }
        if access.is_write_or_rw() {
            p.wr_vars.insert(varp);
        }
        if public {
            p.expl_pub_ref = true;
        }
    }

    fn check_properties(&mut self, ast: &Ast, nodep: NodeId) {
        // Ignore StmtExpr. It interferes with special casing DPI calls below, and it only
        // checks if the child expr is impure, which is checked explicitly during the analysis.
        if ast.kind(nodep) == NodeKind::StmtExpr {
            return;
        }

        // Call to a DPI import
        if ast.kind(nodep).is_node_c_call()
            && let Some(funcp) = ccall_funcp(ast, nodep)
        {
            let fd = ast.c_func_data(funcp);
            if fd.dpi_import_wrapper {
                if !fd.dpi_pure {
                    // Assume has side effect and accesses public state
                    let p = self.cur();
                    p.side_effect = true;
                    p.impl_pub_rd = true;
                    p.impl_pub_wr = true;
                }
                return;
            }
        }

        // Side effect, but assume does not access public state
        if matches!(ast.kind(nodep), NodeKind::Display | NodeKind::Stop) {
            self.cur().side_effect = true;
            return;
        }

        // If impure, or branch, mark statement as fence
        if !is_pure(ast, nodep) || is_brancher(ast, nodep) {
            self.cur().is_fence = true;
        }
    }

    fn analyze_node(&mut self, ast: &mut Ast, nodep: NodeId) {
        // Check properties of this node if under a statement
        if self.propsp.is_some() {
            self.check_properties(ast, nodep);
        }
        // Analyze children (iterateChildrenConst)
        for n in 1..=4 {
            let mut cur = ast.op(nodep, n);
            while let Some(c) = cur {
                self.visit(ast, c);
                cur = ast.next(c);
            }
        }
    }

    fn visit(&mut self, ast: &mut Ast, nodep: NodeId) {
        // Push a new stack entry at the start of a list, but only if the list is not a
        // single element (this saves a lot of allocations in expressions)
        let mut singleton_list_start = false;
        let back = ast.back(nodep).expect("node without back");
        if ast.next(back) != Some(nodep) {
            // If at head of list
            singleton_list_start = ast.next(nodep).is_none();
            if !singleton_list_start {
                self.stack.push(V3DupFinder::new());
            }
        }

        // Analyze node
        if ast.kind(nodep).is_node_stmt() {
            self.analyze_stmt(ast, nodep, !singleton_list_start);
        } else if ast.kind(nodep) == NodeKind::VarRef {
            self.analyze_var_ref(ast, nodep);
        } else {
            self.analyze_node(ast, nodep);
        }

        // Pop the stack at the end of a list
        if !singleton_list_start && ast.next(nodep).is_none() {
            self.stack.pop();
        }
    }
}

/// `AstNode::isBrancher()`: true for `JumpGo` and `LoopTest` (V3AstNodeStmt.h:902, 956); the
/// other overrides are "not applicable, node removed early".
fn is_brancher(ast: &Ast, nodep: NodeId) -> bool {
    matches!(ast.kind(nodep), NodeKind::JumpGo | NodeKind::LoopTest)
}

struct CodeMotionOptimize<'a> {
    props: &'a PropMap,
    empty: StmtProperties,
    user4: HashSet<NodeId>, // Already processed this node
}

impl CodeMotionOptimize<'_> {
    // Do not move a node more than this many statements.
    // This bounds complexity at O(N), rather than O(N^2).
    const MAX_DISTANCE: u32 = 500;

    fn props_of(&self, n: NodeId) -> &StmtProperties {
        self.props.get(&n).unwrap_or(&self.empty)
    }

    /// Predicate that checks if the order of two statements can be swapped
    fn are_swappable(&self, ap: NodeId, bp: NodeId) -> bool {
        let a = self.props_of(ap);
        let b = self.props_of(bp);
        // Don't move across fences
        if a.is_fence || b.is_fence {
            return false;
        }
        // Don't swap side effecting statements, but can move others across them
        if a.side_effect && b.side_effect {
            return false;
        }
        // Don't swap if there is a hazard around public state - must observe ordering
        let b_pub_ref = b.impl_pub_wr || b.impl_pub_rd || b.expl_pub_ref;
        if a.impl_pub_wr && b_pub_ref {
            return false;
        }
        let a_pub_ref = a.impl_pub_wr || a.impl_pub_rd || a.expl_pub_ref;
        if a_pub_ref && b.impl_pub_wr {
            return false;
        }
        // If either statement writes a variable that the other reads, they are not swappable
        if !a.rd_vars.is_disjoint(&b.wr_vars) {
            return false;
        }
        if !b.rd_vars.is_disjoint(&a.wr_vars) {
            return false;
        }
        // If they both write to the same variable, they are not swappable
        if !a.wr_vars.is_disjoint(&b.wr_vars) {
            return false;
        }
        // Otherwise good to go
        true
    }

    /// `CodeMotionOptimizeVisitor::optimize`: move conditional statements as close together as
    /// possible; returns the (possibly new) head of the list.
    fn optimize(ast: &mut Ast, nodep: NodeId, props: &PropMap) -> NodeId {
        let mut v = CodeMotionOptimize {
            props,
            empty: StmtProperties::default(),
            user4: HashSet::new(),
        };
        // We assert the given node is at the head of the list otherwise we might move a node
        // before the given node.
        let back = ast.back(nodep).expect("node without back");
        assert!(ast.next(back) != Some(nodep), "Must be at head of list");
        ast.iterate_and_next(&mut v, nodep);
        // It is possible for the head of the list to be moved later such that it is no longer
        // in head position. If so, rewind the list and return the new head.
        let mut nodep = nodep;
        while let Some(b) = ast.back(nodep) {
            if ast.next(b) != Some(nodep) {
                break;
            }
            nodep = b;
        }
        nodep
    }
}

impl Visitor for CodeMotionOptimize<'_> {
    fn visit_node_stmt(&mut self, ast: &mut Ast, nodep: NodeId) {
        // Process only on first encounter
        if !self.user4.insert(nodep) {
            return;
        }
        // First re-order children
        ast.iterate_children(self, nodep);
        // Grab hold of previous node with same condition
        let mut prevp = self.props_of(nodep).prev_with_same_condp;
        // If no previous node with same condition, we are done
        let Some(first_prev) = prevp else {
            return;
        };
        // Otherwise try to move this node backwards, as close as we can to the previous node
        // with the same condition
        if let Some(mut predp) = as_stmt(ast, ast.back(nodep)) {
            // 'predp' is the newly computed predecessor node of 'nodep', which is initially
            // (without movement) the 'backp' of the node.
            for _ in 0..Self::MAX_DISTANCE {
                // If the predecessor is the previous node with the same condition, job done
                if predp == first_prev {
                    break;
                }
                // Don't move past a non-statement (e.g.: AstVar), or end of list
                let Some(backp) = as_stmt(ast, ast.back(predp)) else {
                    break;
                };
                // Don't swap statements if doing so would change program semantics
                if !self.are_swappable(predp, nodep) {
                    break;
                }
                // Otherwise move 'nodep' back
                predp = backp;
            }

            // If we decided that 'nodep' should be moved back
            if ast.back(nodep) != Some(predp) {
                // Move the current node to directly follow the computed predecessor
                ast.unlink_fr_back_nolink(nodep);
                ast.add_next_here(predp, nodep);
                // If the predecessor is the previous node with the same condition, job done
                if predp == first_prev {
                    return;
                }
            }
        }
        // If we reach here, it means we were unable to move the current node all the way back
        // such that it immediately follows the previous statement with the same condition. Now
        // try to move all previous statements with the same condition forward, in the hope of
        // compacting the list further.
        let mut currp = nodep;
        while let Some(pv) = prevp {
            // Move prevp (previous statement with same condition) towards currp
            if let Some(mut succp) = as_stmt(ast, ast.next(pv)) {
                // 'succp' is the newly computed successor node of 'prevp', which is initially
                // (without movement) the 'nextp' of the node.
                let mut i = Self::MAX_DISTANCE;
                loop {
                    i -= 1;
                    if i == 0 {
                        break;
                    }
                    // If the successor of the previous statement with same condition is the
                    // target node, we are done with this predecessor
                    if succp == currp {
                        break;
                    }
                    // Don't move past a non-statement (e.g.: AstVar), or end of list
                    let Some(nextp) = as_stmt(ast, ast.next(succp)) else {
                        break;
                    };
                    // Don't swap statements if doing so would change program semantics
                    if !self.are_swappable(pv, succp) {
                        break;
                    }
                    // Otherwise move further forward
                    succp = nextp;
                }

                // If we decided that 'prevp' should be moved forward
                if ast.next(pv) != Some(succp) {
                    // Move the current node to directly before the computed successor
                    ast.unlink_fr_back_nolink(pv);
                    ast.add_here_this_as_next(succp, pv);
                }
            }
            currp = pv;
            prevp = self.props_of(currp).prev_with_same_condp;
        }
    }

    fn visit_node(&mut self, _ast: &mut Ast, _nodep: NodeId) {} // Ignore all non-statements
}

//######################################################################
// Conditional merging

struct MergeCondVisitor {
    dtt: carc_ast::DTypeTable,
    all_public: bool,
    motion: bool,
    // NODE STATE
    user1: HashSet<NodeId>, // AstVar::user1: variables referenced by mg_condp
    user2: HashSet<NodeId>, // AstNode::user2: included in merge because cheap to duplicate
    props: PropMap,         // AstNodeStmt::user3
    cond_user3: HashMap<NodeId, NodeId>, // AstNodeExpr::user3

    // STATE: statistics
    stat_merges: f64,
    stat_merged_items: f64,
    stat_candidate_items: f64,
    stat_longest_list: f64,

    mg_firstp: Option<NodeId>,  // First node in merged sequence
    mg_condp: Option<NodeId>,   // The condition of the first node
    mg_lastp: Option<NodeId>,   // Last node in merged sequence
    mg_nextp: Option<NodeId>,   // Next node in list being examined
    mg_cond_pub_writable: bool, // True if mg_condp contains a public writable variable
    list_length: u32,           // Length of current list

    work_queue: VecDeque<NodeId>, // Node lists (via nextp()) to merge
}

impl MergeCondVisitor {
    // METHODS

    /// Function that processes a whole sub-tree
    fn process(&mut self, ast: &mut Ast, nodep: NodeId) {
        // Set up work queue
        self.work_queue.clear();
        self.work_queue.push_back(nodep);

        loop {
            // Set up user* for this iteration
            self.user1.clear();
            self.user2.clear();
            self.cond_user3.clear();
            // Statement properties only preserved for this iteration
            self.props.clear();

            // Pop off current work item
            let mut currp = self.work_queue.pop_front().expect("work queue");

            // Analyze sub-tree list for code motion and conditional merging
            {
                let mut a = CodeMotionAnalysis {
                    props: &mut self.props,
                    cond_user3: &mut self.cond_user3,
                    all_public: self.all_public,
                    stack: Vec::new(),
                    propsp: None,
                };
                // iterateAndNextConstNull
                let mut cur = Some(currp);
                while let Some(c) = cur {
                    a.visit(ast, c);
                    cur = ast.next(c);
                }
            }
            // Perform the code motion within the whole sub-tree list
            if self.motion {
                currp = CodeMotionOptimize::optimize(ast, currp, &self.props);
            }

            // Merge conditionals in the whole sub-tree list (this might create new work items)
            ast.iterate_and_next(self, currp);

            // Close pending merge, if there is one at the end of the whole sub-tree list
            if self.mg_firstp.is_some() {
                self.merge_end(ast);
            }
            if self.work_queue.is_empty() {
                break;
            }
        }
        self.props.clear();
        self.cond_user3.clear();
    }

    fn props_of(&self, n: NodeId) -> StmtProperties {
        self.props.get(&n).cloned().unwrap_or_default()
    }

    /// Skip past AstArraySel and AstWordSel with const index
    fn skip_const_sels(ast: &Ast, nodep: NodeId) -> NodeId {
        let mut nodep = nodep;
        while ast.kind(nodep) == NodeKind::ArraySel {
            // ArraySel index is not constant, so might be expensive
            if !ast
                .op(nodep, 2)
                .is_some_and(|b| ast.kind(b) == NodeKind::Const)
            {
                return nodep;
            }
            nodep = ast.op(nodep, 1).expect("ArraySel fromp");
        }
        while ast.kind(nodep) == NodeKind::WordSel {
            // WordSel index is not constant, so might be expensive
            if !ast
                .op(nodep, 2)
                .is_some_and(|b| ast.kind(b) == NodeKind::Const)
            {
                return nodep;
            }
            nodep = ast.op(nodep, 1).expect("WordSel fromp");
        }
        nodep
    }

    /// Check if this node is cheap enough that duplicating it in two branches of an
    /// AstIf is not likely to cause a performance degradation.
    fn is_cheap_node(ast: &Ast, nodep: NodeId) -> bool {
        // Comments are cheap
        if ast.kind(nodep) == NodeKind::Comment {
            return true;
        }
        // So are some assignments
        if ast.kind(nodep).is_node_assign() {
            // Check LHS
            let lhsp = Self::skip_const_sels(ast, ast.op(nodep, 2).expect("assign lhs"));
            // LHS is not a VarRef, so might be expensive
            if ast.kind(lhsp) != NodeKind::VarRef {
                return false;
            }
            // Check RHS
            let rhsp = Self::skip_const_sels(ast, ast.op(nodep, 1).expect("assign rhs"));
            // RHS is not a VarRef or Constant so might be expensive
            if ast.kind(rhsp) != NodeKind::VarRef && ast.kind(rhsp) != NodeKind::Const {
                return false;
            }
            // Otherwise it is a cheap assignment
            return true;
        }
        // Others are not
        false
    }

    /// Predicate to check if an expression yields only 0 or 1 (i.e.: a 1-bit value)
    fn yields_one_or_zero(ast: &Ast, nodep: NodeId) -> bool {
        assert!(!ast.is_wide(nodep), "Cannot handle wide nodes");
        let k = ast.kind(nodep);
        if k == NodeKind::Const {
            return ast.const_data(nodep).num.to_uquad() <= 1;
        }
        if k == NodeKind::VarRef {
            let varp = ast.var_ref_data(nodep).varp.expect("unlinked VarRef");
            return ast.width_min(varp) == 1 && !ast.is_signed(varp);
        }
        if k == NodeKind::ShiftR {
            // Shift right by width - 1 or more
            let rhsp = ast.op(nodep, 2).expect("ShiftR rhs");
            if ast.kind(rhsp) == NodeKind::Const {
                let lhsp = ast.op(nodep, 1).expect("ShiftR lhs");
                let vref = (ast.kind(lhsp) == NodeKind::VarRef).then_some(lhsp);
                let width = match vref {
                    Some(v)
                        if !ast.is_signed(ast.var_ref_data(v).varp.expect("unlinked VarRef")) =>
                    {
                        ast.width_min(ast.var_ref_data(v).varp.expect("unlinked VarRef"))
                    }
                    _ => ast.width(nodep),
                };
                if ast.const_data(rhsp).num.to_sint() >= width - 1 {
                    return true;
                }
            }
            return false;
        }
        if matches!(
            k,
            NodeKind::Eq
                | NodeKind::Neq
                | NodeKind::Lt
                | NodeKind::Lte
                | NodeKind::Gt
                | NodeKind::Gte
        ) {
            return true;
        }
        if k.is_node_biop() {
            let (l, r) = (ast.op(nodep, 1).unwrap(), ast.op(nodep, 2).unwrap());
            if k == NodeKind::And {
                return Self::yields_one_or_zero(ast, l) || Self::yields_one_or_zero(ast, r);
            }
            if k == NodeKind::Or || k == NodeKind::Xor {
                return Self::yields_one_or_zero(ast, l) && Self::yields_one_or_zero(ast, r);
            }
            return false;
        }
        if k == NodeKind::Cond {
            let t = op_named(ast, nodep, "thenp").expect("Cond thenp");
            let e = op_named(ast, nodep, "elsep").expect("Cond elsep");
            return Self::yields_one_or_zero(ast, t) && Self::yields_one_or_zero(ast, e);
        }
        if k == NodeKind::CCast {
            // Cast never sign extends
            return Self::yields_one_or_zero(ast, ast.op(nodep, 1).expect("CCast lhs"));
        }
        false
    }

    /// `new AstConst{fl, AstConst::BitTrue{}, on}`
    fn new_bit_const(&mut self, ast: &mut Ast, fl: carc_util::FileLineId, on: bool) -> NodeId {
        let c = ast.new_node(NodeKind::Const, fl);
        ast.const_data_mut(c).num = carc_ast::V3Number::from_u64(1, u64::from(on));
        let dt = self.dtt.find_basic(ast, fl, VBasicDTypeKwd::BIT);
        ast.set_dtype(c, Some(dt));
        c
    }

    /// `new AstAnd{fl, lhsp, rhsp}`
    fn new_and(ast: &mut Ast, fl: carc_util::FileLineId, l: NodeId, r: NodeId) -> NodeId {
        let n = ast.new_node(NodeKind::And, fl);
        ast.set_op1p(n, l);
        ast.set_op2p(n, r);
        ast.dtype_from(n, l);
        n
    }

    /// Apply (1'b1 & _) cleaning mask if necessary. This is required because this pass is after
    /// V3Clean, and sometimes we have an AstAnd with a 1-bit condition on one side, but a more
    /// than 1-bit value on the other side, so we need to keep only the LSB.
    fn mask_lsb(&mut self, ast: &mut Ast, nodep: NodeId) -> NodeId {
        if Self::yields_one_or_zero(ast, nodep) {
            return nodep;
        }
        // Otherwise apply masking
        let fl = ast.fileline(nodep);
        let maskp = self.new_bit_const(ast, fl, true);
        // Mask on left, as conventional
        Self::new_and(ast, fl, maskp, nodep)
    }

    /// Fold the RHS expression of an assignment assuming the given condition state.
    /// Unlink bits from the RHS which is only used once, and can be reused (is an unmodified
    /// sub-tree). What remains of the RHS is expected to be deleted by the caller.
    fn fold_and_unlink(&mut self, ast: &mut Ast, rhsp: NodeId, cond_true: bool) -> NodeId {
        let mg_condp = self.mg_condp.expect("mg_condp");
        let fl = ast.fileline(rhsp);
        if same_tree(ast, rhsp, mg_condp) {
            return self.new_bit_const(ast, fl, cond_true);
        } else if let Some(condp) = extract_cond_from_rhs(ast, rhsp) {
            let sel = op_named(ast, condp, if cond_true { "thenp" } else { "elsep" })
                .expect("Cond branch");
            let resp = ast.unlink_fr_back_nolink(sel);
            if condp == rhsp {
                return resp;
            }
            if ast.kind(rhsp) == NodeKind::And {
                assert!(
                    ast.op(rhsp, 2) == Some(condp),
                    "Should not try to fold this"
                );
                let lhs_clone = ast.clone_tree(ast.op(rhsp, 1).unwrap(), false);
                return Self::new_and(ast, fl, lhs_clone, resp);
            }
        } else if ast.kind(rhsp) == NodeKind::And {
            // Operands are read lazily: the earlier `cond_true` fold unlinked the value side.
            let l = ast.op(rhsp, 1).unwrap();
            let other_idx = if same_tree(ast, l, mg_condp) {
                2
            } else {
                let r = ast.op(rhsp, 2).unwrap();
                assert!(
                    same_tree(ast, r, mg_condp),
                    "AstAnd doesn't hold condition expression"
                );
                1
            };
            return if cond_true {
                let o = ast.unlink_fr_back_nolink(ast.op(rhsp, other_idx).unwrap());
                self.mask_lsb(ast, o)
            } else {
                self.new_bit_const(ast, fl, false)
            };
        } else if matches!(
            ast.kind(rhsp),
            NodeKind::ArraySel | NodeKind::WordSel | NodeKind::VarRef | NodeKind::Const
        ) {
            return ast.clone_tree(rhsp, false);
        }
        panic!("Should not try to fold this during conditional merging");
    }

    fn merge_end(&mut self, ast: &mut Ast) {
        let mut first = self.mg_firstp.expect("mergeEnd without list");
        let mut last = self.mg_lastp.expect("mg_lastp");
        // Drop leading cheap nodes. These were only added in the hope of finding
        // an earlier reduced form, but we failed to do so.
        while self.user2.contains(&first) && first != last {
            let backp = first;
            first = ast
                .next(first)
                .expect("The list should have a non-cheap element");
            assert!(
                ast.back(first) == Some(backp),
                "The list should have a non-cheap element"
            );
            self.list_length -= 1;
        }
        // Drop trailing cheap nodes. These were only added in the hope of finding
        // a later conditional to merge, but we failed to do so.
        while self.user2.contains(&last) && first != last {
            let nextp = last;
            last = ast
                .back(last)
                .expect("Cheap statement should not be at the front");
            assert!(
                ast.next(last) == Some(nextp),
                "Cheap statement should not be at the front of the list"
            );
            self.list_length -= 1;
        }
        self.mg_firstp = Some(first);
        self.mg_lastp = Some(last);
        // If the list contains a single AstNodeIf, we will want to merge its branches.
        // If so, keep hold of the AstNodeIf in this variable.
        let mut recursivep = None;
        // Merge if list is longer than one node
        if first != last {
            self.stat_merges += 1.0;
            if f64::from(self.list_length) > self.stat_longest_list {
                self.stat_longest_list = f64::from(self.list_length);
            }

            // We need a copy of the condition in the new equivalent 'if' statement,
            // and we also need to keep track of it for comparisons later.
            let condp = ast.clone_tree(self.mg_condp.unwrap(), false);
            self.mg_condp = Some(condp);
            // Create equivalent 'if' statement and insert it before the first node
            let fl = ast.fileline(condp);
            let resultp = ast.new_node(NodeKind::If, fl);
            ast.set_op1p(resultp, condp);
            ast.add_here_this_as_next(first, resultp);
            // Try to preserve branch prediction if we can
            let mut n_likely = 0usize;
            let mut n_unlikely = 0usize;
            // Unzip the list and insert under branches
            let mut nextp = Some(first);
            while let Some(currp) = nextp {
                // Grab next pointer and unlink
                nextp = if currp != last { ast.next(currp) } else { None };
                ast.unlink_fr_back_nolink(currp);
                // Skip over comments
                if ast.kind(currp) == NodeKind::Comment {
                    ast.delete_tree(currp);
                    continue;
                }
                // Count
                self.stat_merged_items += 1.0;
                if ast.kind(currp).is_node_assign() {
                    // Unlink RHS and clone to get the 2 assignments (reusing assignp)
                    let rhsp = ast.unlink_fr_back_nolink(ast.op(currp, 1).unwrap());
                    let thenp = currp;
                    let elsep = ast.clone_tree(currp, false);
                    // Construct the new RHSs and add to branches
                    let t = self.fold_and_unlink(ast, rhsp, true);
                    ast.set_op1p(thenp, t);
                    let e = self.fold_and_unlink(ast, rhsp, false);
                    ast.set_op1p(elsep, e);
                    ast.add_op(resultp, 2, thenp);
                    ast.add_op(resultp, 3, elsep);
                    // Cleanup
                    ast.delete_tree(rhsp);
                } else {
                    assert!(ast.kind(currp).is_node_if(), "Must be AstNodeIf");
                    let ifp = currp;
                    // Move branch contents under new if
                    if let Some(listp) = op_named(ast, ifp, "thensp") {
                        let l = ast.unlink_fr_back_with_next(listp);
                        ast.add_op(resultp, 2, l);
                    }
                    if let Some(listp) = op_named(ast, ifp, "elsesp") {
                        let l = ast.unlink_fr_back_with_next(listp);
                        ast.add_op(resultp, 3, l);
                    }
                    // Record branch prediction
                    let bp = ast.if_data(ifp).branch_pred;
                    if bp == VBranchPred::LIKELY {
                        n_likely += 1;
                    }
                    if bp == VBranchPred::UNLIKELY {
                        n_unlikely += 1;
                    }
                    // Cleanup
                    ast.delete_tree(ifp);
                }
            }
            // If prediction is unanimous, assign it to the merged AstIf
            if n_likely > 0 && n_unlikely == 0 {
                ast.if_data_mut(resultp).branch_pred = VBranchPred::LIKELY;
            }
            if n_likely == 0 && n_unlikely > 0 {
                ast.if_data_mut(resultp).branch_pred = VBranchPred::UNLIKELY;
            }
            // Merge the branches of the resulting AstIf after re-analysis
            if let Some(t) = op_named(ast, resultp, "thensp") {
                self.work_queue.push_back(t);
            }
            if let Some(e) = op_named(ast, resultp, "elsesp") {
                self.work_queue.push_back(e);
            }
        } else if ast.kind(first).is_node_if() {
            // There was nothing to merge this AstNodeIf with, so try to merge its branches.
            // No re-analysis is required for this, so do it directly below
            recursivep = Some(first);
        }
        // Reset state
        self.mg_firstp = None;
        self.mg_condp = None;
        self.mg_lastp = None;
        self.mg_nextp = None;
        self.mg_cond_pub_writable = false;
        self.user1.clear(); // Clear marked variables
        self.user2.clear();
        // Merge recursively within the branches of an un-merged AstNodeIF
        if let Some(ifp) = recursivep {
            if let Some(t) = op_named(ast, ifp, "thensp") {
                ast.iterate_and_next(self, t);
            }
            if let Some(e) = op_named(ast, ifp, "elsesp") {
                ast.iterate_and_next(self, e);
            }
            // Close a pending merge to ensure merge state is
            // reset as expected at the end of this function
            if self.mg_firstp.is_some() {
                self.merge_end(ast);
            }
        }
    }

    /// Check if the node can be simplified if included under the if
    fn is_simplifiable_node(&self, ast: &Ast, nodep: NodeId) -> bool {
        let mg_condp = self.mg_condp.expect("Cannot check with empty list");
        if ast.kind(nodep).is_node_assign() {
            // If it's an assignment to a 1-bit signal, try reduced forms
            let lhsp = ast.op(nodep, 2).unwrap();
            let rhsp = ast.op(nodep, 1).unwrap();
            if ast.width_min(lhsp) == 1 {
                // Is it a 'lhs = cond & value' or 'lhs = value & cond'?
                if ast.kind(rhsp) == NodeKind::And {
                    let (l, r) = (ast.op(rhsp, 1).unwrap(), ast.op(rhsp, 2).unwrap());
                    if same_tree(ast, l, mg_condp) || same_tree(ast, r, mg_condp) {
                        return true;
                    }
                }
                // Is it 'lhs = cond'?
                if same_tree(ast, rhsp, mg_condp) {
                    return true;
                }
            }
        }
        false
    }

    /// `condp->foreach([&](const AstVarRef*) ...)`
    fn foreach_var_ref(ast: &Ast, root: NodeId, f: &mut dyn FnMut(NodeId)) {
        if ast.kind(root) == NodeKind::VarRef {
            f(root);
        }
        for n in 1..=4 {
            let mut cur = ast.op(root, n);
            while let Some(c) = cur {
                Self::foreach_var_ref(ast, c, f);
                cur = ast.next(c);
            }
        }
    }

    fn add_to_list(&mut self, ast: &mut Ast, nodep: NodeId, condp: Option<NodeId>) -> bool {
        // Set up head of new list if node is first in list
        if self.mg_firstp.is_none() {
            let condp = condp.expect("Cannot start new list without condition");
            // Mark variable references in the condition, record if a public variable is involved
            let mut vars = Vec::new();
            Self::foreach_var_ref(ast, condp, &mut |r| vars.push(r));
            for r in vars {
                let varp = ast.var_ref_data(r).varp.expect("unlinked VarRef");
                self.user1.insert(varp);
                if is_sig_public(ast, varp, self.all_public) || ast.var_data(varp).is_written_by_dpi
                {
                    self.mg_cond_pub_writable = true;
                }
            }
            // Now check again if mergeable. We need this to pick up assignments to conditions,
            // e.g.: 'c = c ? a : b' at the beginning of the list, which is in fact not mergeable
            // because it updates the condition. We simply bail on these.
            if self
                .props_of(nodep)
                .writes_condition_var(&self.user1, self.mg_cond_pub_writable)
            {
                // Clear marked variables
                self.user1.clear();
                self.mg_cond_pub_writable = false;
                // We did not add to the list
                return false;
            }
            let mut first = nodep;
            self.mg_condp = Some(condp);
            self.list_length = 0;
            // Add any preceding nodes to the list that would allow us to extend the merge range
            while let Some(backp) = as_stmt(ast, ast.back(first)) {
                if ast.next(backp) != Some(first) {
                    break; // Don't move up the tree
                }
                let props = self.props_of(backp);
                if props.is_fence
                    || props.writes_condition_var(&self.user1, self.mg_cond_pub_writable)
                {
                    break;
                }
                if self.is_simplifiable_node(ast, backp) {
                    self.list_length += 1;
                    first = backp;
                } else if Self::is_cheap_node(ast, backp) {
                    self.user2.insert(backp);
                    self.list_length += 1;
                    first = backp;
                } else {
                    break;
                }
            }
            self.mg_firstp = Some(first);
        }
        // Add node
        self.list_length += 1;
        // Track end of list
        self.mg_lastp = Some(nodep);
        // Set up expected next node in list.
        self.mg_nextp = ast.next(nodep);
        // If last under parent, done with current list
        if self.mg_nextp.is_none() {
            self.merge_end(ast);
        }
        // Statistics
        self.stat_candidate_items += 1.0;
        // We did add to the list
        true
    }

    /// If this node is the next expected node and is helpful to add to the list, do so,
    /// otherwise end the current merge. Return true if added, false if ended merge.
    fn add_if_helpful_else_end_merge(&mut self, ast: &mut Ast, nodep: NodeId) -> bool {
        assert!(self.mg_firstp.is_some(), "List must be open");
        if !self.check_or_make_mergeable(ast, nodep) {
            return false;
        }
        if self.mg_firstp.is_none() {
            return false; // If 'checkOrMakeMergeable' closed the list
        }
        if self.mg_nextp == Some(nodep) {
            if self.is_simplifiable_node(ast, nodep) {
                if self.add_to_list(ast, nodep, None) {
                    return true;
                }
            } else if Self::is_cheap_node(ast, nodep) {
                self.user2.insert(nodep);
                if self.add_to_list(ast, nodep, None) {
                    return true;
                }
            }
        }
        // Not added to list, so we are done with the current list
        self.merge_end(ast);
        false
    }

    fn check_or_make_mergeable(&mut self, ast: &mut Ast, nodep: NodeId) -> bool {
        let props = self.props_of(nodep);
        if props.is_fence {
            return false; // Fence node never mergeable
        }
        // If the statement writes a condition variable of a pending merge,
        // we must end the pending merge
        if self.mg_firstp.is_some()
            && props.writes_condition_var(&self.user1, self.mg_cond_pub_writable)
        {
            self.merge_end(ast);
        }
        true // Now surely mergeable
    }

    fn merge_end_if_incompatible(&mut self, ast: &mut Ast, nodep: NodeId, condp: NodeId) {
        if self.mg_firstp.is_some()
            && (self.mg_nextp != Some(nodep) || !same_tree(ast, condp, self.mg_condp.unwrap()))
        {
            // Node in different list, or has different condition. Finish current list.
            self.merge_end(ast);
        }
    }
}

impl Visitor for MergeCondVisitor {
    // VISITORS
    fn visit_node_assign(&mut self, ast: &mut Ast, nodep: NodeId) {
        if let Some(condp) = self.props_of(nodep).condp {
            // Check if mergeable
            if !self.check_or_make_mergeable(ast, nodep) {
                return;
            }
            // Close potentially incompatible pending merge
            self.merge_end_if_incompatible(ast, nodep, condp);
            // Add current node
            self.add_to_list(ast, nodep, Some(condp));
        } else if self.mg_firstp.is_some() {
            self.add_if_helpful_else_end_merge(ast, nodep);
        }
    }

    fn visit_node_if(&mut self, ast: &mut Ast, nodep: NodeId) {
        // Check if mergeable
        if !self.check_or_make_mergeable(ast, nodep) {
            // If not mergeable, try to merge the branches
            if let Some(t) = op_named(ast, nodep, "thensp") {
                ast.iterate_and_next(self, t);
            }
            if let Some(e) = op_named(ast, nodep, "elsesp") {
                ast.iterate_and_next(self, e);
            }
            return;
        }
        // Close potentially incompatible pending merge
        let condp = ast.op(nodep, 1).expect("If condp");
        self.merge_end_if_incompatible(ast, nodep, condp);
        // Add current node
        self.add_to_list(ast, nodep, Some(condp));
    }

    fn visit_node_stmt(&mut self, ast: &mut Ast, nodep: NodeId) {
        if self.mg_firstp.is_some() && self.add_if_helpful_else_end_merge(ast, nodep) {
            return;
        }
        ast.iterate_children(self, nodep);
    }

    fn visit_c_func(&mut self, ast: &mut Ast, nodep: NodeId) {
        // Merge function body
        if let Some(s) = op_named(ast, nodep, "stmtsp") {
            self.process(ast, s);
        }
    }

    // For speed, only iterate what is necessary.
    fn visit_netlist(&mut self, ast: &mut Ast, nodep: NodeId) {
        if let Some(m) = op_named(ast, nodep, "modulesp") {
            ast.iterate_and_next(self, m);
        }
    }
    fn visit_node_module(&mut self, ast: &mut Ast, nodep: NodeId) {
        if let Some(s) = op_named(ast, nodep, "stmtsp") {
            ast.iterate_and_next(self, s);
        }
    }
    fn visit_node(&mut self, _ast: &mut Ast, _nodep: NodeId) {}
}

//######################################################################
// MergeConditionals class functions

/// `V3MergeCond::mergeAll` (V3MergeCond.cpp:955).
pub fn merge_all(ast: &mut Ast, netlist: NodeId, ctx: &mut Ctx) {
    // Verilator.cpp:572 gates the call on `v3Global.opt.fMergeCond()`.
    if !ctx.opts.fopt("merge-cond") {
        return;
    }
    let dtt = dtype_table(ast, netlist);
    let all_public = ctx.opts.flag("public");
    let motion = ctx.opts.fopt("merge-cond-motion");
    let mut v = MergeCondVisitor {
        dtt,
        all_public,
        motion,
        user1: HashSet::new(),
        user2: HashSet::new(),
        props: HashMap::new(),
        cond_user3: HashMap::new(),
        stat_merges: 0.0,
        stat_merged_items: 0.0,
        stat_candidate_items: 0.0,
        stat_longest_list: 0.0,
        mg_firstp: None,
        mg_condp: None,
        mg_lastp: None,
        mg_nextp: None,
        mg_cond_pub_writable: false,
        list_length: 0,
        work_queue: VecDeque::new(),
    };
    ast.accept(&mut v, netlist);
    // ~MergeCondVisitor
    let s = [
        ("Optimizations, MergeCond merges", v.stat_merges),
        (
            "Optimizations, MergeCond candidate items",
            v.stat_candidate_items,
        ),
        ("Optimizations, MergeCond merged items", v.stat_merged_items),
        (
            "Optimizations, MergeCond longest merge",
            v.stat_longest_list,
        ),
    ];
    for (name, n) in s {
        ctx.diag.stats.add_sum(name, n);
    }
}
