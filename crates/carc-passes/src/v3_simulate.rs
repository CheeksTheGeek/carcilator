// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Port of V3Simulate.h (Verilator 5.053 rev 1838b6ed0)
//!
//! `SimulateVisitor` in its two table modes (`mainTableCheck`: scoped, check only;
//! `mainTableEmulate`: scoped, simulate), as used by V3Table.
//!
//! Ported: the node visitors (V3Simulate.h:500-1535), `checkNodeInfo`/`clearOptimizable`,
//! the jump handling, `handleAssignRecurse` for concatenation/replication/simple variables,
//! `AstNode::instrCount`, `isPure` and `isPredictOptimizable` (condensed from V3AstNode*.h).
//!
//! Not ported (they are reached only when `m_params`, i.e. `mainParamEmulate`, or on
//! aggregate values, neither of which V3Table can use): `handleAssignElement`,
//! `handleAssignSel*`, `AstFuncRef` and `AstLoop` simulation, `AstConsStruct`/`StructSel`
//! values, `handleAggregateCompare`, `AstSFormatF` formatting and `AstToStringN`
//! (`toStringRecurse`), `newInitValuep` (the value of a `CReset`, only ever stored on the
//! `AstVar`, which scoped simulation never reads). Values are `V3Number`s only: every
//! value a table-mode simulation creates is an `AstConst`. The `varRefCb` virtual is
//! replaced by the list `var_ref_events` of the varrefs it would have been called with.

use std::collections::{HashMap, HashSet};

use carc_ast::{Ast, DTypeTable, NodeId, NodeKind, V3Number as Number, Visitor};

mod numop;
use numop::{NumAux, number_operate};

const VU_LV: u8 = 1;
const VU_RV: u8 = 2;
const VU_LVDLY: u8 = 4;

// V3Ast.h:643
const IC_BRANCH: i32 = 4;
const IC_CALL: i32 = IC_BRANCH + 10;
const IC_LD: i32 = 2;
const IC_INT_MUL: i32 = 3;
const IC_INT_DIV: i32 = 10;
const IC_DBL: i32 = 8;
const IC_DBL_DIV: i32 = 40;
const IC_DBL_TRIG: i32 = 200;
const IC_STR: i32 = 100;
const IC_TIME: i32 = IC_CALL + 5;
const IC_PLI: i32 = 20;

/// `V3Number::log2b`.
fn log2b(w: i32) -> i32 {
    if w <= 0 {
        return 0;
    }
    31 - (w as u32).leading_zeros() as i32
}

/// `AstNode::width()`: 0 without a dtype.
fn node_width(ast: &Ast, id: NodeId) -> i32 {
    if ast.dtype(id).is_some() {
        ast.width(id)
    } else {
        0
    }
}

/// `AstNode::widthInstrs` (V3AstInlines.h:33).
fn width_instrs(ast: &Ast, id: NodeId) -> i32 {
    match ast.dtype(id) {
        None => 1,
        Some(_) => {
            if ast.is_wide(id) {
                ast.width_words(id)
            } else {
                1
            }
        }
    }
}

/// `AstNode::instrCount()` (V3AstNode*.h, `AstVarRef::instrCount` V3AstNodes.cpp:4820).
fn instr_count(ast: &Ast, id: NodeId) -> i32 {
    use NodeKind as K;
    let wi = width_instrs(ast, id);
    let w = node_width(ast, id);
    let k = ast.kind(id);
    if k == K::VarRef {
        // Account for the target of hard-coded method calls as just an address computation
        if let Some(b) = ast.back(id)
            && ast.kind(b) == K::CMethodHard
            && ast.op(b, 1) == Some(id)
        {
            return 1;
        }
        // Otherwise as a load/store
        return wi
            * if ast.var_ref_data(id).access.is_read_or_rw() {
                IC_LD
            } else {
                1
            };
    }
    // The per-class overrides, generated from the headers
    match k {
        K::CoverInc | K::CoverOtherDecl | K::CoverToggleDecl => 1 + 2 * IC_LD,
        K::RedXor => 1 + log2b(w),
        K::TraceInc => 10 + 2 * IC_LD,
        K::TraceDecl => 100,
        K::SliceSel => 10,
        K::NullCheck => 1,
        K::CoverToggle => 3 + IC_BRANCH + IC_LD,
        K::Case
        | K::Cond
        | K::ConstraintForeach
        | K::ConstraintIf
        | K::Foreach
        | K::If
        | K::JumpGo
        | K::Loop
        | K::RSProd
        | K::RSProdItem
        | K::RSProdList
        | K::RSRule
        | K::RandCase
        | K::RandSequence
        | K::Repeat => IC_BRANCH,
        K::CCall | K::CMethodCall | K::CNew => IC_CALL,
        K::AddD
        | K::BitsToRealD
        | K::EqD
        | K::GtD
        | K::GteD
        | K::ISToRD
        | K::IToRD
        | K::LtD
        | K::LteD
        | K::MulD
        | K::NegateD
        | K::NeqD
        | K::RToIRoundS
        | K::RToIS
        | K::RealToBits
        | K::SubD => IC_DBL,
        K::PowD => IC_DBL_DIV * 5,
        K::DivD => IC_DBL_DIV,
        K::AcosD
        | K::AcoshD
        | K::AsinD
        | K::AsinhD
        | K::Atan2D
        | K::AtanD
        | K::AtanhD
        | K::CeilD
        | K::CosD
        | K::CoshD
        | K::DistChiSquare
        | K::DistErlang
        | K::DistExponential
        | K::DistNormal
        | K::DistPoisson
        | K::DistT
        | K::DistUniform
        | K::ExpD
        | K::FloorD
        | K::HypotD
        | K::Log10D
        | K::LogD
        | K::SinD
        | K::SinhD
        | K::SqrtD
        | K::TanD
        | K::TanhD => IC_DBL_TRIG,
        K::Display
        | K::ElabDisplay
        | K::GetInitialRandomSeed
        | K::MonitorOff
        | K::PrintTimeScale
        | K::Rand
        | K::RandRNG
        | K::SFormat
        | K::SFormatF
        | K::SysIgnore
        | K::TimeFormat
        | K::URandomRange => IC_PLI,
        K::ConcatN | K::EqN | K::EqT | K::GtN | K::GteN | K::LtN | K::LteN | K::NeqN | K::NeqT => {
            IC_STR
        }
        K::Time | K::TimeD => IC_TIME,
        K::CLog2 | K::CountBits | K::CountOnes | K::FEof | K::MostSetBitP1 => wi * 16,
        K::CastDynamic => wi * 20,
        K::Concat | K::PatMember | K::Replicate | K::ReplicateN | K::StreamL | K::StreamR => wi * 2,
        K::OneHot0 => wi * 3,
        K::OneHot => wi * 4,
        K::FError | K::FGetC | K::FGetS | K::FUngetC => wi * 64,
        K::Div | K::DivS | K::ModDiv | K::ModDivS => wi * IC_INT_DIV,
        K::Pow | K::PowSS | K::PowSU | K::PowUS => wi * IC_INT_MUL * 10,
        K::Mul | K::MulS => wi * IC_INT_MUL,
        K::CaseItem
        | K::LogAnd
        | K::LogEq
        | K::LogIf
        | K::LogOr
        | K::SAnd
        | K::SIntersect
        | K::SOr => wi + IC_BRANCH,
        K::Add
        | K::And
        | K::ArraySel
        | K::Assign
        | K::AssignCompound
        | K::AssignCont
        | K::AssignDly
        | K::AssignForce
        | K::AssignW
        | K::AssocSel
        | K::AtoN
        | K::BufIf1
        | K::CCast
        | K::CReset
        | K::CReturn
        | K::CompareNN
        | K::ConsArray
        | K::ConsAssoc
        | K::ConsDynArray
        | K::ConsQueue
        | K::ConsStruct
        | K::ConsWildcard
        | K::Const
        | K::CvtPackString
        | K::Eq
        | K::EqCase
        | K::EqWild
        | K::Falling
        | K::Fell
        | K::Future
        | K::GetcN
        | K::GetcRefN
        | K::Gt
        | K::GtS
        | K::Gte
        | K::GteS
        | K::Implication
        | K::IsUnbounded
        | K::IsUnknown
        | K::LambdaArgRef
        | K::LenN
        | K::LogNot
        | K::Lt
        | K::LtS
        | K::Lte
        | K::LteS
        | K::MemberSel
        | K::NToI
        | K::Negate
        | K::Neq
        | K::NeqCase
        | K::NeqWild
        | K::New
        | K::NewCopy
        | K::NewDynamic
        | K::Not
        | K::Or
        | K::PExpr
        | K::Past
        | K::Pattern
        | K::PostDec
        | K::PostInc
        | K::PreDec
        | K::PreInc
        | K::PutcN
        | K::RedAnd
        | K::RedOr
        | K::Rising
        | K::Rose
        | K::SExpr
        | K::SThroughout
        | K::SWithin
        | K::Sel
        | K::ShiftL
        | K::ShiftLOvr
        | K::ShiftR
        | K::ShiftROvr
        | K::ShiftRS
        | K::ShiftRSOvr
        | K::Stable
        | K::Steady
        | K::StructSel
        | K::Sub
        | K::SubstrN
        | K::TimeImport
        | K::TimePrecision
        | K::TimeUnit
        | K::ToLowerN
        | K::ToStringN
        | K::ToUpperN
        | K::Until
        | K::VarXRef
        | K::WildcardSel
        | K::WordSel
        | K::Xor => wi,
        _ => 0,
    }
}

/// `AstNode::isTimingControl` (the kinds reachable here).
fn is_timing_control(ast: &Ast, id: NodeId) -> bool {
    use NodeKind as K;
    match ast.kind(id) {
        K::Delay | K::EventControl | K::Wait | K::WaitFork | K::CAwait => true,
        K::Fork => ast.fork_data(id).join_type.0 != 2,
        k if k.is_node_assign() => ast.op(id, 3).is_some(),
        _ => false,
    }
}

/// `AstNode::isPure()` (V3AstNode*.h overrides). `AstCMethodHard`, task calls and
/// `AstNodeCCall` of non-pure functions are conservatively impure.
pub(crate) fn is_pure(ast: &Ast, id: NodeId) -> bool {
    use NodeKind as K;
    match ast.kind(id) {
        K::ReadMem
        | K::WriteMem
        | K::AssertCtl
        | K::CStmt
        | K::CStmtUser
        | K::CoverInc
        | K::Display
        | K::DumpCtl
        | K::FClose
        | K::FFlush
        | K::Finish
        | K::FinishFork
        | K::MonitorOff
        | K::PrintTimeScale
        | K::StackTraceT
        | K::Stop
        | K::SystemT
        | K::TimeFormat
        | K::TraceInc
        | K::ElabDisplay
        | K::SystemCSection
        | K::FError
        | K::FOpen
        | K::FOpenMcd
        | K::FRead
        | K::FRewind
        | K::FScanF
        | K::FSeek
        | K::FTell
        | K::SScanF
        | K::StackTraceF
        | K::SysIgnore
        | K::SystemF
        | K::CastDynamic
        | K::FGetS
        | K::FUngetC
        | K::URandomRange
        | K::New
        | K::FEof
        | K::FGetC
        | K::CMethodHard => false,
        K::StmtExpr => ast.op(id, 1).is_none_or(|e| is_pure(ast, e)),
        K::ExprStmt => {
            let mut s = ast.op(id, 1);
            while let Some(c) = s {
                if ast.kind(c) != K::Comment {
                    return false;
                }
                s = ast.next(c);
            }
            ast.op(id, 2).is_none_or(|r| is_pure(ast, r))
        }
        K::CExpr => ast.c_expr_data(id).pure,
        K::CExprUser => ast.c_expr_user_data(id).pure,
        K::Rand => ast.op(id, 1).is_none(),          // seedp
        K::ValuePlusArgs => ast.op(id, 2).is_none(), // outp
        k if k.is_node_c_call() => ast
            .c_call_data(id)
            .funcp
            .is_some_and(|f| ast.c_func_data(f).dpi_pure),
        k if k.is_node_f_task_ref() => false,
        k if k.is_node_biop() || k.is_node_uniop() || k.is_node_triop() || k.is_node_quadop() => {
            (1..=4).all(|n| ast.op(id, n).is_none_or(|c| is_pure(ast, c)))
        }
        _ => true,
    }
}

/// `AstNode::isPredictOptimizable()`.
fn is_predict_optimizable(ast: &Ast, id: NodeId) -> bool {
    use NodeKind as K;
    match ast.kind(id) {
        K::ReadMem
        | K::WriteMem
        | K::AssertCtl
        | K::CStmt
        | K::CStmtUser
        | K::ConstraintBefore
        | K::ConstraintExpr
        | K::ConstraintUnique
        | K::CoverInc
        | K::Display
        | K::DumpCtl
        | K::FClose
        | K::FFlush
        | K::Finish
        | K::FinishFork
        | K::MonitorOff
        | K::PrintTimeScale
        | K::StackTraceT
        | K::Stop
        | K::SystemT
        | K::TimeFormat
        | K::TraceInc
        | K::Constraint
        | K::ElabDisplay
        | K::Pragma
        | K::FError
        | K::FOpen
        | K::FOpenMcd
        | K::FRead
        | K::FRewind
        | K::FScanF
        | K::FSeek
        | K::FTell
        | K::Rand
        | K::RandRNG
        | K::SScanF
        | K::StackTraceF
        | K::SysIgnore
        | K::SystemF
        | K::TestPlusArgs
        | K::ValuePlusArgs
        | K::FUngetC
        | K::URandomRange
        | K::AssocSel
        | K::WildcardSel
        | K::Time
        | K::TimeD
        | K::FEof
        | K::FGetC => false,
        K::SFormat | K::GetInitialRandomSeed | K::CoverToggle | K::ArraySel => true,
        K::CExpr => ast.c_expr_data(id).pure,
        K::CExprUser => ast.c_expr_user_data(id).pure,
        k if k.is_node_c_call() || k.is_node_cover_decl() => false,
        _ => !is_timing_control(ast, id),
    }
}

/// A zero `AstConst{DTyped{}, dtypep}` value for a node (`allocConst`).
fn dtyped_number(ast: &Ast, id: NodeId) -> Number {
    match ast.dtype(id) {
        Some(dt) if ast.is_double_dtype(dt) => Number::from_f64(0.0),
        Some(dt) if ast.is_string_dtype(dt) => Number::from_str(""),
        Some(dt) => Number::with_value(ast.width(dt), 0, ast.width_sized(dt)),
        None => Number::with_value(1, 0, true),
    }
}

/// V3Simulate.h `SimulateVisitor` (table modes).
pub struct SimulateVisitor {
    // Major mode
    scoped: bool,
    check_only: bool,
    params: bool,

    // NODE STATE: AuxAstVar (`m_varAux`, cleared on each always)
    usage: HashMap<NodeId, u8>,
    value: HashMap<NodeId, Number>,
    out_value: HashMap<NodeId, Number>,

    // Checking
    why_not_optimizable: String,
    why_not_nodep: Option<NodeId>,
    any_assign_comb: bool,
    any_assign_dly: bool,
    in_dly_assign: bool,
    is_impure: bool,
    is_coverage: bool,
    instr_count: i32,
    data_count: i32,
    /// `varRefCb` calls (check mode), in call order.
    pub var_ref_events: Vec<NodeId>,

    // Simulating
    jumptargetp: Option<NodeId>,

    /// Dtypes that already have a pooled `AstConst` (`ConstAllocator`, V3Simulate.h:104): the
    /// first allocation per dtype creates `AstConst{DTyped}`, which can add a bit/logic
    /// dtype to the type table (`initWithNumber`).
    dt: DTypeTable,
    const_dtypes: HashSet<NodeId>,
}

impl SimulateVisitor {
    pub fn new(type_tablep: NodeId) -> SimulateVisitor {
        let mut v = SimulateVisitor {
            scoped: false,
            check_only: false,
            params: false,
            usage: HashMap::new(),
            value: HashMap::new(),
            out_value: HashMap::new(),
            why_not_optimizable: String::new(),
            why_not_nodep: None,
            any_assign_comb: false,
            any_assign_dly: false,
            in_dly_assign: false,
            is_impure: false,
            is_coverage: false,
            instr_count: 0,
            data_count: 0,
            var_ref_events: Vec::new(),
            jumptargetp: None,
            dt: DTypeTable::new(type_tablep),
            const_dtypes: HashSet::new(),
        };
        v.clear();
        v
    }

    /// `clear()`: forget all state between always blocks / table entries.
    pub fn clear(&mut self) {
        self.why_not_optimizable.clear();
        self.why_not_nodep = None;
        self.any_assign_comb = false;
        self.any_assign_dly = false;
        self.in_dly_assign = false;
        self.is_impure = false;
        self.is_coverage = false;
        self.instr_count = 0;
        self.data_count = 0;
        self.jumptargetp = None;
        self.var_ref_events.clear();
        self.usage.clear();
        self.value.clear();
        self.out_value.clear();
    }

    // Checking METHODS
    pub fn clear_optimizable(&mut self, nodep: Option<NodeId>, why: &str) {
        if self.why_not_nodep.is_none() {
            self.why_not_nodep = nodep;
            self.why_not_optimizable = why.to_string();
        }
    }
    pub fn optimizable(&self) -> bool {
        self.why_not_nodep.is_none()
    }
    pub fn why_not_message(&self) -> &str {
        &self.why_not_optimizable
    }
    pub fn why_not_nodep(&self) -> Option<NodeId> {
        self.why_not_nodep
    }
    pub fn is_assign_dly(&self) -> bool {
        self.any_assign_dly
    }
    pub fn is_impure(&self) -> bool {
        self.is_impure
    }
    pub fn is_coverage(&self) -> bool {
        self.is_coverage
    }
    pub fn instr_count(&self) -> i32 {
        self.instr_count
    }
    pub fn data_count(&self) -> i32 {
        self.data_count
    }

    // Simulation METHODS
    /// `newValue(nodep, constp)`: the value of the node is a copy of the number, in the
    /// width of the node's dtype.
    /// `allocConst(nodep)`: a zero number with the node's dtype, creating the pooled
    /// `AstConst{DTyped}` (and its dtype, as a side effect) on the first use of the dtype.
    fn alloc_number(&mut self, ast: &mut Ast, nodep: NodeId) -> Number {
        if let Some(dtp) = ast.dtype(nodep)
            && self.const_dtypes.insert(dtp)
        {
            let fl = ast.fileline(nodep);
            let c = ast.new_const_dtyped(&mut self.dt, fl, dtp);
            ast.delete_tree(c);
        }
        dtyped_number(ast, nodep)
    }

    pub fn new_value(&mut self, ast: &mut Ast, nodep: NodeId, num: &Number) {
        let mut out = self.alloc_number(ast, nodep);
        out.op_assign(num);
        self.value.insert(nodep, out);
    }
    fn new_out_value(&mut self, ast: &mut Ast, nodep: NodeId, num: &Number) {
        let mut out = self.alloc_number(ast, nodep);
        out.op_assign(num);
        self.out_value.insert(nodep, out);
    }
    pub fn fetch_number_null(&self, nodep: NodeId) -> Option<&Number> {
        self.value.get(&nodep)
    }
    pub fn fetch_out_number_null(&self, nodep: NodeId) -> Option<&Number> {
        self.out_value.get(&nodep)
    }
    fn fetch_const(&self, nodep: NodeId) -> Number {
        self.value
            .get(&nodep)
            .unwrap_or_else(|| panic!("No value found for node {nodep:?}"))
            .clone()
    }

    fn check_node_info(&mut self, ast: &Ast, nodep: NodeId, ignore_predict: bool) {
        if self.check_only {
            self.instr_count += instr_count(ast, nodep);
            self.data_count += node_width(ast, nodep);
        }
        if !ignore_predict && !is_predict_optimizable(ast, nodep) {
            self.clear_optimizable(Some(nodep), "Isn't predictable");
        }
        if !is_pure(ast, nodep) {
            self.is_impure = true;
        }
    }

    fn known_bad_node_type(&mut self, ast: &Ast, nodep: NodeId) {
        if self.jumping_over() {
            return;
        }
        self.check_node_info(ast, nodep, false);
        if self.optimizable() {
            let why = format!("Known unhandled node type {:?}", ast.kind(nodep));
            self.clear_optimizable(Some(nodep), &why);
        }
    }
    fn bad_node_type(&mut self, ast: &Ast, nodep: NodeId) {
        self.check_node_info(ast, nodep, false);
        if self.optimizable() {
            self.clear_optimizable(
                Some(nodep),
                "Unknown node type, perhaps missing visitor in SimulateVisitor",
            );
        }
    }

    fn var_or_scope(&self, ast: &Ast, nodep: NodeId) -> NodeId {
        let d = ast.var_ref_data(nodep);
        let vscp = if self.scoped { d.var_scopep } else { d.varp };
        vscp.expect("Not linked")
    }

    /// True if current node might be jumped over - all visitors must call this up front
    fn jumping_over(&self) -> bool {
        self.jumptargetp.is_some()
    }

    fn assign_out_value(&mut self, ast: &mut Ast, nodep: NodeId, vscp: NodeId, num: &Number) {
        if ast.kind(nodep) == NodeKind::AssignDly {
            // Don't do setValue, as value isn't yet visible to following statements
            self.new_out_value(ast, vscp, num);
        } else {
            self.new_value(ast, vscp, num);
            let v = self.fetch_const(vscp);
            self.out_value.insert(vscp, v);
        }
    }

    fn iterate_and_next_null(&mut self, ast: &mut Ast, nodep: Option<NodeId>) {
        if let Some(n) = nodep {
            ast.iterate_and_next(self, n);
        }
    }
    fn iterate_const(&mut self, ast: &mut Ast, nodep: NodeId) {
        ast.accept(self, nodep);
    }

    // VISITORS
    fn visit_var_ref_impl(&mut self, ast: &mut Ast, nodep: NodeId) {
        if self.jumping_over() {
            return;
        }
        if !self.optimizable() {
            return; // Accelerate
        }
        let varp = ast.var_ref_data(nodep).varp.expect("Unlinked");
        ast.iterate_children(self, varp);
        let vscp = self.var_or_scope(ast, nodep);

        // We can't have non-delayed assignments with same value on LHS and RHS
        // as we don't figure out variable ordering.
        // Delayed is OK though, as we'll decode the next state separately.
        let vdt = ast.skip_refp(ast.dtype(varp).expect("Var without dtype"));
        let vk = ast.kind(vdt);
        if !(vk == NodeKind::BasicDType
            || vk == NodeKind::PackArrayDType
            || vk == NodeKind::UnpackArrayDType
            || vk.is_node_u_or_struct_d_type())
        {
            self.clear_optimizable(Some(nodep), "Array references/not basic");
        }
        let access = ast.var_ref_data(nodep).access;
        if access.is_write_or_rw() {
            let usage = self.usage.get(&vscp).copied().unwrap_or(0);
            if self.in_dly_assign {
                if usage & VU_LVDLY == 0 {
                    *self.usage.entry(vscp).or_insert(0) |= VU_LVDLY;
                    if self.check_only {
                        self.var_ref_events.push(nodep);
                    }
                }
            } else if usage & VU_LV == 0 {
                // nondly asn
                if !self.params && usage & VU_RV != 0 {
                    self.clear_optimizable(Some(nodep), "Var read & write");
                }
                *self.usage.entry(vscp).or_insert(0) |= VU_LV;
                if self.check_only {
                    self.var_ref_events.push(nodep);
                }
            }
        }
        if access.is_read_or_rw() {
            let usage = self.usage.get(&vscp).copied().unwrap_or(0);
            if usage & VU_RV == 0 {
                if !self.params && usage & VU_LV != 0 {
                    self.clear_optimizable(Some(nodep), "Var write & read");
                }
                *self.usage.entry(vscp).or_insert(0) |= VU_RV;
                let vd = ast.var_data(varp);
                let var_is_const = (vd.is_const
                    || matches!(
                        vd.var_type,
                        carc_ast::VVarType::GPARAM | carc_ast::VVarType::LPARAM
                    ))
                    && ast.op(varp, 3).is_some();
                let valuep = if var_is_const {
                    ast.op(varp, 3).and_then(|v| self.value.get(&v).cloned())
                } else {
                    None
                };
                // Propagate PARAM constants for constant function analysis
                if var_is_const && valuep.is_some() {
                    if !self.check_only && self.optimizable() {
                        self.new_value(ast, vscp, &valuep.unwrap());
                    }
                } else if self.check_only {
                    self.var_ref_events.push(nodep);
                }
            }
        }
        if self.check_only || !self.optimizable() {
            return; // Not simulating
        }
        assert!(
            access.is_read_only(),
            "LHS varref should be handled in AstAssign visitor."
        );
        // Return simulation value
        match self.value.get(&vscp).cloned() {
            Some(v) => {
                self.value.insert(nodep, v);
            }
            None => panic!("Variable value should have been set before any visitor called."),
        }
    }

    fn visit_node_if_impl(&mut self, ast: &mut Ast, nodep: NodeId) {
        if self.jumping_over() {
            return;
        }
        self.check_node_info(ast, nodep, false);
        if self.check_only {
            ast.iterate_children(self, nodep);
        } else {
            let (condp, thensp, elsesp) = (ast.op(nodep, 1), ast.op(nodep, 2), ast.op(nodep, 3));
            self.iterate_and_next_null(ast, condp);
            if self.optimizable() {
                if self.fetch_const(condp.unwrap()).is_neq_zero() {
                    self.iterate_and_next_null(ast, thensp);
                } else {
                    self.iterate_and_next_null(ast, elsesp);
                }
            }
        }
    }

    /// `NumAux` of `numberOperate` for a node.
    fn num_aux(ast: &Ast, nodep: NodeId) -> NumAux {
        let mut aux = NumAux::default();
        if let Some(l) = ast.op(nodep, 1)
            && ast.dtype(l).is_some()
        {
            aux.lhs_width_min_v = ast.width_min(l);
        }
        if ast.kind(nodep) == NodeKind::Sel {
            aux.width_const = ast.sel_data(nodep).width_const;
        }
        aux
    }

    fn visit_op_impl(&mut self, ast: &mut Ast, nodep: NodeId) {
        if !self.optimizable() {
            return; // Accelerate
        }
        self.check_node_info(ast, nodep, false);
        ast.iterate_children(self, nodep);
        if self.check_only || !self.optimizable() {
            return;
        }
        let kind = ast.kind(nodep);
        let mut args: Vec<Number> = Vec::new();
        for n in 1..=4 {
            // numberOperate takes the operands of the class (lhs..fhs); AstSel's width is
            // given through `NumAux::width_const`
            if let Some(c) = ast.op(nodep, n) {
                args.push(self.fetch_const(c));
            }
        }
        let refs: Vec<&Number> = args.iter().collect();
        let mut out = self.alloc_number(ast, nodep);
        let ok = number_operate(kind, &mut out, &refs, &Self::num_aux(ast, nodep));
        assert!(ok, "numberOperate not applicable to {kind:?}");
        // See #5490. 'numberOperate' on partially out of range select yields 'x' bits,
        // but in reality it would yield '0's without V3Table, so force 'x' bits to '0',
        // to ensure the result is the same with and without V3Table.
        if !self.params && kind == NodeKind::Sel && out.is_any_x() {
            let copy = out.clone();
            out.op_bits_one(&copy);
        }
        self.value.insert(nodep, out);
    }

    fn visit_logic_impl(&mut self, ast: &mut Ast, nodep: NodeId) {
        // Need to short circuit
        if !self.optimizable() {
            return; // Accelerate
        }
        self.check_node_info(ast, nodep, false);
        if self.check_only {
            ast.iterate_children(self, nodep);
            return;
        }
        let kind = ast.kind(nodep);
        let (a, b, c) = (ast.op(nodep, 1), ast.op(nodep, 2), ast.op(nodep, 3));
        let a = a.unwrap();
        self.iterate_const(ast, a);
        if !self.optimizable() {
            return;
        }
        let av = self.fetch_const(a);
        // Which operand's value becomes the node's value, if any
        let take = |s: &mut Self, ast: &mut Ast, from: NodeId| {
            s.iterate_const(ast, from);
            if !s.optimizable() {
                return;
            }
            let v = s.fetch_const(from);
            s.new_value(ast, nodep, &v);
        };
        match kind {
            NodeKind::LogAnd => {
                if av.is_neq_zero() {
                    take(self, ast, b.unwrap());
                } else {
                    self.new_value(ast, nodep, &av); // a zero
                }
            }
            NodeKind::LogOr => {
                if av.is_neq_zero() {
                    self.new_value(ast, nodep, &av); // a one
                } else {
                    take(self, ast, b.unwrap());
                }
            }
            NodeKind::LogIf => {
                if av.is_eq_zero() {
                    let one = Number::with_value(1, 1, true);
                    self.new_value(ast, nodep, &one);
                } else {
                    take(self, ast, b.unwrap());
                }
            }
            NodeKind::Cond => {
                if av.is_neq_zero() {
                    take(self, ast, b.unwrap());
                } else {
                    take(self, ast, c.unwrap());
                }
            }
            _ => unreachable!(),
        }
    }

    fn handle_assign_recurse(
        &mut self,
        ast: &mut Ast,
        nodep: NodeId,
        lhsp: NodeId,
        value_fromp: NodeId,
    ) {
        use NodeKind as K;
        if !self.optimizable() {
            return;
        }
        let lk = ast.kind(lhsp);
        if lk == K::ArraySel || lk == K::StructSel {
            if !self.params {
                self.clear_optimizable(Some(lhsp), "Assign LHS has select");
                return;
            }
            unimplemented!("handleAssignElement (parameter simulation) is not ported");
        } else if lk == K::Concat {
            let (l, r) = (ast.op(lhsp, 1).unwrap(), ast.op(lhsp, 2).unwrap());
            self.check_node_info(ast, lhsp, false);
            let rdt = ast.skip_refp(ast.dtype(r).expect("dtype"));
            if ast.kind(rdt) != K::BasicDType {
                self.clear_optimizable(Some(lhsp), "Assign LHS concat of non-basic type");
                return;
            }
            // Split value into left and right concat values
            if !self.check_only {
                let (lw, rw) = (ast.width(l), ast.width(r));
                let valnum = self.fetch_const(value_fromp);
                {
                    let mut outc = Number::with_value(lw, 0, true);
                    outc.op_sel(&valnum, (lw + rw + 1) as u32, rw as u32);
                    self.new_value(ast, l, &outc);
                }
                {
                    let mut outc = Number::with_value(ast.width_min(r), 0, true);
                    outc.op_sel(&valnum, (rw - 1) as u32, 0);
                    self.new_value(ast, r, &outc);
                }
            }
            self.handle_assign_recurse(ast, nodep, l, l);
            self.handle_assign_recurse(ast, nodep, r, r);
        } else if lk == K::Replicate {
            self.check_node_info(ast, lhsp, false);
            let (srcp, countp) = (ast.op(lhsp, 1).unwrap(), ast.op(lhsp, 2));
            self.iterate_and_next_null(ast, countp);
            let ok = countp
                .is_some_and(|c| ast.kind(c) == K::Const && ast.const_data(c).num.is_eq_one());
            if !ok {
                self.clear_optimizable(Some(lhsp), "Replicate LHS count isn't one");
                return;
            }
            self.handle_assign_recurse(ast, nodep, srcp, value_fromp);
        } else if lk == K::Sel {
            if !self.params {
                self.clear_optimizable(Some(lhsp), "Assign LHS has select");
                return;
            }
            unimplemented!("handleAssignSel (parameter simulation) is not ported");
        } else if lk == K::VarRef {
            if self.check_only {
                self.iterate_and_next_null(ast, Some(lhsp));
            } else {
                let vscp = self.var_or_scope(ast, lhsp);
                let v = self.fetch_const(value_fromp);
                self.assign_out_value(ast, nodep, vscp, &v);
            }
        } else {
            self.clear_optimizable(Some(lhsp), "Assign LHS isn't simple variable");
        }
    }

    fn visit_node_assign_impl(&mut self, ast: &mut Ast, nodep: NodeId) {
        if self.jumping_over() {
            return;
        }
        if !self.optimizable() {
            return; // Accelerate
        }
        self.check_node_info(ast, nodep, false);

        let saved = self.in_dly_assign;
        match ast.kind(nodep) {
            NodeKind::AssignForce => self.clear_optimizable(Some(nodep), "Force"),
            NodeKind::AssignDly => {
                if self.any_assign_comb {
                    self.clear_optimizable(Some(nodep), "Mix of dly/non-dly assigns");
                }
                self.any_assign_dly = true;
                self.in_dly_assign = true;
            }
            _ => {
                if self.any_assign_dly {
                    self.clear_optimizable(Some(nodep), "Mix of dly/non-dly assigns");
                }
                self.any_assign_comb = true;
            }
        }

        let (rhsp, lhsp) = (ast.op(nodep, 1).unwrap(), ast.op(nodep, 2).unwrap());
        if ast.kind(rhsp) == NodeKind::CReset {
            // initVar(lhs varp): the value is only stored on the AstVar, which scoped
            // simulation never reads (not ported)
            self.in_dly_assign = saved;
            return;
        }

        self.iterate_and_next_null(ast, Some(rhsp)); // Value to assign
        self.handle_assign_recurse(ast, nodep, lhsp, rhsp);
        self.in_dly_assign = saved;
    }

    fn visit_case_impl(&mut self, ast: &mut Ast, nodep: NodeId) {
        if self.jumping_over() {
            return;
        }
        self.check_node_info(ast, nodep, false);
        if self.check_only {
            ast.iterate_children(self, nodep);
        } else if self.optimizable() {
            let exprp = ast.op(nodep, 1).unwrap();
            self.iterate_and_next_null(ast, Some(exprp));
            let mut items = Vec::new();
            let mut it = ast.op(nodep, 2);
            while let Some(i) = it {
                items.push(i);
                it = ast.next(i);
            }
            let mut hit = false;
            for &itemp in &items {
                let condsp = ast.op(itemp, 1);
                if condsp.is_some() {
                    let mut ep = condsp;
                    while let Some(e) = ep {
                        if hit {
                            break;
                        }
                        self.iterate_and_next_null(ast, Some(e));
                        if self.optimizable() {
                            let mut matchn = Number::new(1);
                            let ev = self.fetch_const(exprp);
                            let cv = self.fetch_const(e);
                            matchn.op_eq(&ev, &cv);
                            if matchn.is_neq_zero() {
                                let stmtsp = ast.op(itemp, 2);
                                self.iterate_and_next_null(ast, stmtsp);
                                hit = true;
                            }
                        }
                        ep = ast.next(e);
                    }
                }
            }
            // Else default match
            for &itemp in &items {
                if hit {
                    break;
                }
                if ast.op(itemp, 1).is_none() {
                    let stmtsp = ast.op(itemp, 2);
                    self.iterate_and_next_null(ast, stmtsp);
                    hit = true;
                }
            }
        }
    }

    // MEMBERS - called by constructor
    fn set_mode(&mut self, scoped: bool, check_only: bool, params: bool) {
        self.check_only = check_only;
        self.scoped = scoped;
        self.params = params;
    }
    fn main_guts(&mut self, ast: &mut Ast, nodep: NodeId) {
        self.iterate_const(ast, nodep);
        assert!(self.jumptargetp.is_none(), "Jump target was not found");
    }
    pub fn main_table_check(&mut self, ast: &mut Ast, nodep: NodeId) {
        self.set_mode(true, true, false);
        self.main_guts(ast, nodep);
    }
    pub fn main_table_emulate(&mut self, ast: &mut Ast, nodep: NodeId) {
        self.set_mode(true, false, false);
        self.main_guts(ast, nodep);
    }
}

impl Visitor for SimulateVisitor {
    fn visit_node(&mut self, ast: &mut Ast, nodep: NodeId) {
        use NodeKind as K;
        let k = ast.kind(nodep);
        match k {
            K::Always => {
                if self.jumping_over() {
                    return;
                }
                self.check_node_info(ast, nodep, false);
                ast.iterate_children(self, nodep);
            }
            // Sensitivities aren't inputs per se; we'll keep our tree under the same sens.
            K::SenTree => {}
            K::VarRef => self.visit_var_ref_impl(ast, nodep),
            K::VarXRef => {
                if self.jumping_over() {
                    return;
                }
                if self.scoped {
                    self.bad_node_type(ast, nodep);
                    return;
                }
                self.clear_optimizable(
                    Some(nodep),
                    "Language violation: Dotted hierarchical references not allowed in constant functions",
                );
            }
            k if k.is_node_f_task() => {
                if self.jumping_over() {
                    return;
                }
                assert!(!self.params, "Constant function simulation is not ported");
                self.bad_node_type(ast, nodep);
            }
            K::InitialAutomaticStmt | K::InitialStaticStmt => {
                self.check_node_info(ast, nodep, false);
                ast.iterate_children(self, nodep);
            }
            K::InitialStatic => {
                if self.jumping_over() {
                    return;
                }
                assert!(!self.params, "Constant function simulation is not ported");
                self.bad_node_type(ast, nodep);
            }
            k if k.is_node_if() => self.visit_node_if_impl(ast, nodep),
            K::Const => {
                self.check_node_info(ast, nodep, false);
                if self.check_only || !self.optimizable() {
                    return;
                }
                let n = ast.const_data(nodep).num.clone();
                self.new_value(ast, nodep, &n);
            }
            // Aggregate values are only built when simulating
            K::ConsArray | K::ConsArrayItem | K::CvtUnpackToUnpack => {
                self.check_node_info(ast, nodep, false);
                ast.iterate_children(self, nodep);
                if !self.check_only && self.optimizable() {
                    // The table modes never reach here: the aggregate's reader (ArraySel,
                    // or a variable of unpacked array type read as a value) is rejected
                    // during checking
                    self.clear_optimizable(Some(nodep), "Aggregate values are not ported");
                }
            }
            K::ConsStruct => {
                assert!(!self.params, "Constant function simulation is not ported");
                self.bad_node_type(ast, nodep);
            }
            K::EnumItemRef => {
                self.check_node_info(ast, nodep, false);
                if self.check_only || !self.optimizable() {
                    return;
                }
                let itemp = ast.enum_item_ref_data(nodep).itemp.expect("Not linked");
                match ast.op(itemp, 1) {
                    Some(valuep) => {
                        self.iterate_and_next_null(ast, Some(valuep));
                        if !self.optimizable() {
                            return;
                        }
                        let v = self.fetch_const(valuep);
                        self.new_value(ast, nodep, &v);
                    }
                    None => self.clear_optimizable(Some(nodep), "No value found for enum item"),
                }
            }
            K::LogAnd | K::LogOr | K::LogIf | K::Cond => self.visit_logic_impl(ast, nodep),
            k if k.is_node_uniop()
                || k.is_node_biop()
                || k.is_node_triop()
                || k.is_node_quadop() =>
            {
                self.visit_op_impl(ast, nodep)
            }
            k if k.is_node_assign() => self.visit_node_assign_impl(ast, nodep),
            K::ArraySel => {
                self.check_node_info(ast, nodep, false);
                ast.iterate_children(self, nodep);
                // fetchValueNull(fromp) is a ConsArray only for aggregate values, which are
                // not ported: never in table mode
                self.clear_optimizable(Some(nodep), "Array select of non-array");
            }
            K::StructSel => {
                assert!(!self.params, "Constant function simulation is not ported");
                self.bad_node_type(ast, nodep);
            }
            K::SliceSel => {
                self.check_node_info(ast, nodep, false);
                ast.iterate_children(self, nodep);
                if self.check_only || !self.optimizable() {
                    return;
                }
                self.clear_optimizable(Some(nodep), "Slice select of non-array");
            }
            K::Begin => {
                self.check_node_info(ast, nodep, false);
                ast.iterate_children(self, nodep);
            }
            K::Case => self.visit_case_impl(ast, nodep),
            K::CaseItem => {
                // Real handling is in AstNodeCase
                if self.jumping_over() {
                    return;
                }
                self.check_node_info(ast, nodep, false);
                ast.iterate_children(self, nodep);
            }
            K::Comment => {}
            K::StmtExpr => {
                if self.jumping_over() {
                    return;
                }
                self.check_node_info(ast, nodep, false);
                ast.iterate_children(self, nodep);
            }
            K::ExprStmt => {
                if self.jumping_over() {
                    return;
                }
                self.check_node_info(ast, nodep, false);
                let (stmtsp, resultp) = (ast.op(nodep, 1), ast.op(nodep, 2));
                self.iterate_and_next_null(ast, stmtsp);
                if !self.optimizable() {
                    return;
                }
                self.iterate_and_next_null(ast, resultp);
                if self.check_only || !self.optimizable() {
                    return;
                }
                let v = self.fetch_const(resultp.unwrap());
                self.new_value(ast, nodep, &v);
            }
            K::JumpBlock => {
                if self.jumping_over() {
                    return;
                }
                ast.iterate_children(self, nodep);
                if self.jumptargetp == Some(nodep) {
                    self.jumptargetp = None;
                }
            }
            K::JumpGo => {
                if self.jumping_over() {
                    return;
                }
                self.check_node_info(ast, nodep, false);
                if !self.check_only {
                    assert!(self.jumptargetp.is_none(), "Jump inside jump");
                    self.jumptargetp = ast.jump_go_data(nodep).blockp;
                }
            }
            K::Loop => {
                if self.jumping_over() {
                    return;
                }
                // Doing lots of loops is slow, so only for parameters
                assert!(!self.params, "Constant function simulation is not ported");
                self.bad_node_type(ast, nodep);
            }
            K::Stop => {
                if self.jumping_over() {
                    return;
                }
                self.check_node_info(ast, nodep, false);
            }
            K::FuncRef => {
                if self.jumping_over() {
                    return;
                }
                if !self.optimizable() {
                    return; // Accelerate
                }
                self.check_node_info(ast, nodep, false);
                assert!(!self.params, "Constant function simulation is not ported");
                self.bad_node_type(ast, nodep);
            }
            K::Var => {
                if self.jumping_over() {
                    return;
                }
                assert!(!self.params, "Constant function simulation is not ported");
                self.bad_node_type(ast, nodep);
            }
            K::ScopeName => {}
            K::SFormatArg => {
                self.check_node_info(ast, nodep, false);
                let e = ast.op(nodep, 1);
                self.iterate_and_next_null(ast, e);
            }
            K::SFormatF | K::ToStringN => {
                if self.jumping_over() {
                    return;
                }
                if !self.optimizable() {
                    return; // Accelerate
                }
                self.check_node_info(ast, nodep, false);
                ast.iterate_children(self, nodep);
                if self.check_only || !self.optimizable() {
                    return;
                }
                self.clear_optimizable(Some(nodep), "Formatting values is not ported");
            }
            K::Display => {
                if self.jumping_over() {
                    return;
                }
                if !self.optimizable() {
                    return; // Accelerate
                }
                // We ignore isPredictOptimizable as $display is often in constant
                // functions and we want them to work if used with parameters
                self.check_node_info(ast, nodep, true);
                ast.iterate_children(self, nodep);
                assert!(!self.params, "Constant function simulation is not ported");
            }
            K::CoverInc => self.is_coverage = true,
            // Known Bad
            K::CMethodHard | K::GetInitialRandomSeed | K::MemberSel | K::Sampled => {
                self.known_bad_node_type(ast, nodep)
            }
            // default
            _ => {
                if self.jumping_over() {
                    return;
                }
                self.bad_node_type(ast, nodep);
            }
        }
    }
}
