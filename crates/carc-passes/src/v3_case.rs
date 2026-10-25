//! Port of V3Case.cpp (Verilator 5.053 rev 1838b6ed0)
//!
//! Case statement lowering: lint (`CaseLintVisitor`, V3Case.cpp:49-128), analysis, lookup
//! tables, bit trees and generic if/else trees (`CaseVisitor`, :133-1283), `V3Case::caseAll`
//! (:1290).
//!
//! Not ported:
//! * `convertCaseDecoder` (:767-872, `AstConsArray` / `AstMatchMasked` / `AstArraySel`): only
//!   reached for decoder patterns whose table exceeds 64 Kbit (or with `-fno-case-table`); it
//!   panics with a clear message.
//! * `m_alwaysp->fileline()->warnOff(LATCH)` (:1218): no `modifyWarnOff` in carc-util yet.
//! * `AstInsideRange::newAndFromInside` `modifyWarnOff` calls (V3AstNodes.cpp:2008-2022).
//! * Source-context lines appended to the CASEOVERLAP messages (`warnContextPrimary`...).
//! * `caseLint(AstGenCase)` (:1295, called from V3Param/V3Gen paths, not the case stage).
//! * The `cloneTreePure` purity assertion.

use carc_ast::V3Number as Number;
use carc_ast::{
    Ast, DTypeTable, NodeId, NodeKind, UserGuard, VAccess, VCaseType, VSigning, VVarType, Visitor,
};
use carc_util::{Code, FileLineId, Severity};

use crate::Ctx;
use crate::astutil::{add_child, children, exists, is_pure, set_child};
use crate::v3_const_pool;
use crate::v3_shared_tmps::SharedTmps;

/// Maximum width for detailed analysis
const CASE_DETAILS_MAX_WIDTH: i32 = 16;
/// Levels of priority to be ORed together in top IF tree
const CASE_ENCODER_GROUP_DEPTH: i32 = 8;
/// Maximum size for tiny lookup tables - materialized in code
const CASE_TABLE_TINY_BITS: usize = 32;
/// Maximum size for normal lookup tables - stored in constant pool
const CASE_TABLE_MAX_BITS: usize = 1 << 16;
/// Minimum number of the branches a table must replace to be worth a load
const CASE_TABLE_MIN_BRANCHES: usize = 3;
/// `VL_EDATASIZE`
const VL_EDATASIZE: usize = 32;

fn vl_words_i(bits: usize) -> usize {
    bits.div_ceil(VL_EDATASIZE)
}

//######################################################################
// Lint (V3Case.cpp:49-128)

fn lint_case(ast: &Ast, ctx: &mut Ctx, nodep: NodeId) {
    let case_type = ast.case_data(nodep).case_type;
    let fl = ast.fileline(nodep);
    if case_type == VCaseType::CASEX {
        ctx.diag.emit(
            Severity::Warning,
            Some(Code::CASEX),
            fl,
            "Suggest casez (with ?'s) in place of casex (with X's)",
        );
    }
    // Detect multiple defaults
    let mut hit_default = false;
    let items = children(ast, nodep, "itemsp");
    for &itemp in &items {
        if !is_default(ast, itemp) {
            continue;
        }
        if hit_default {
            ctx.diag.emit(
                Severity::Error,
                None,
                ast.fileline(itemp),
                "Multiple default statements in case statement.",
            );
        }
        hit_default = true;
    }
    // Check for X/Z in non-casex statements
    if let Some(e) = ast.op(nodep, 1) {
        lint_walk(ast, ctx, case_type, e);
    }
    for &itemp in &items {
        for c in children(ast, itemp, "condsp") {
            lint_walk(ast, ctx, case_type, c);
        }
    }
}

fn lint_walk(ast: &Ast, ctx: &mut Ctx, case_type: VCaseType, nodep: NodeId) {
    if ast.kind(nodep) == NodeKind::Const {
        // visit(AstConst) :91
        let num = &ast.const_data(nodep).num;
        if !num.is_four_state() {
            return;
        }
        // Don't sweat it, we already complained about casex in general
        if case_type == VCaseType::CASEX {
            return;
        }
        let fl = ast.fileline(nodep);
        if case_type == VCaseType::CASEZ || case_type == VCaseType::CASEINSIDE {
            if num.is_any_x() {
                ctx.diag.emit(
                    Severity::Warning,
                    Some(Code::CASEWITHX),
                    fl,
                    "Use of x constant in casez statement, (perhaps intended ?/z in constant)",
                );
            }
            return;
        }
        ctx.diag.emit(
            Severity::Warning,
            Some(Code::CASEWITHX),
            fl,
            "Use of x/? constant in case statement, (perhaps intended casex/casez)",
        );
        return;
    }
    for n in 1..=4 {
        if let Some(first) = ast.op(nodep, n) {
            for c in ast.op_list_from(first) {
                lint_walk(ast, ctx, case_type, c);
            }
        }
    }
}

fn is_default(ast: &Ast, itemp: NodeId) -> bool {
    ast.op(itemp, 1).is_none()
}

//######################################################################
// Case state

/// Record for each case value
#[derive(Clone, Copy, Default)]
struct CaseRecord {
    /// Case item that covers value
    itemp: Option<NodeId>,
    /// Expression within `itemp` that covers value (None for default)
    constp: Option<NodeId>,
    /// Statements of `itemp` (might be None if case is empty)
    stmtsp: Option<NodeId>,
}

/// Record for each LHS of a decoder pattern
#[derive(Clone)]
struct LhsRecord {
    /// LHS of the assignment
    lhsp: NodeId,
    /// Default assignment *before the case statement*
    pre_defaultp: Option<NodeId>,
    /// Number of AstAssigns to this LHS in case clauses
    n_case_assigns: usize,
    /// Number of AstAssignDlys to this LHS in case clauses
    n_case_assign_dlys: usize,
    /// Offset in the table for this LHS
    offset: usize,
    /// Unique Id for sorting
    id: usize,
}

#[derive(Default)]
struct Stats {
    case_decoder: f64,
    case_table_normal: f64,
    case_table_tiny: f64,
    case_fast: f64,
    case_generic: f64,
    proven_assertions: f64,
}

#[derive(Default)]
struct CaseDetails {
    /// Proven exhaustive
    exhaustive: bool,
    /// Exhaustive over enum values only
    exhaustive_over_enum_only: bool,
    /// Proven no overlaps between cases
    no_overlaps: bool,
    /// Map from value (index) to the CaseRecord that covers this value
    records: Vec<CaseRecord>,
}

struct CaseVisitor<'a> {
    ctx: &'a mut Ctx,
    netlist: NodeId,
    dt: DTypeTable,
    stats: Stats,
    // Temporary variables, shared by instances
    /// For table lookup results
    table_out_tmps: SharedTmps,
    /// For decoder results
    decoder_out_tmps: SharedTmps,
    /// For item conditions with side effects
    cond_tmps: SharedTmps,
    /// Current scope
    scopep: Option<NodeId>,
    /// `LhsRecord::s_nextId`
    next_lhs_id: usize,

    // STATE - per AstCase. Update by `analyze_case`, treat as const otherwise
    /// Case statement is opaque (non-packed, or non-const conditions)
    case_opaque: bool,
    /// Indicates the case statement has a default case
    case_has_default: bool,
    /// Number of AstCaseItems in the case statement
    case_n_case_items: usize,
    /// Number of conditions in the case statement
    case_n_conditions: usize,
    /// Map from LHSs of decoder pattern to corresponding LhsRecord (creation order)
    case_lhs_records: Vec<LhsRecord>,
    /// Values of `case_lhs_records` in sorted order, if case statement is a decoder pattern
    case_decoder_records: Vec<LhsRecord>,
    /// Width of each entry in the decoder table
    case_decoder_entry_width: usize,
    /// Total width of the case table - 0 means can't optimize
    case_table_width: usize,
    /// Indicates `case_details` is valid
    case_details_valid: bool,
    case_details: CaseDetails,
}

fn node_is_double(ast: &Ast, id: NodeId) -> bool {
    ast.dtype(id).is_some_and(|d| ast.is_double_dtype(d))
}
fn node_is_string(ast: &Ast, id: NodeId) -> bool {
    ast.dtype(id).is_some_and(|d| ast.is_string_dtype(d))
}

/// Xs in case or casez are impossible due to two state simulations.
/// Returns true if the item is never possible (V3Case.cpp:212)
fn never_item(ast: &Ast, case_type: VCaseType, item_exprp: NodeId) -> bool {
    if ast.kind(item_exprp) != NodeKind::Const {
        return false;
    }
    if case_type == VCaseType::CASEX || case_type == VCaseType::CASEINSIDE {
        return false;
    }
    let num = &ast.const_data(item_exprp).num;
    if case_type == VCaseType::CASEZ {
        return num.is_any_x();
    }
    num.is_four_state()
}

/// Returns the matching mask and bits for a case item constant condition (V3Case.cpp:223)
fn match_pattern(ast: &Ast, condp: NodeId) -> (Number, Number) {
    let w = ast.width(condp);
    let num = &ast.const_data(condp).num;
    let mut mask = Number::with_value(w, 0, true);
    let mut bits = Number::with_value(w, 0, true);
    mask.op_bits_non_xz(num);
    bits.op_bits_one(num);
    (mask, bits)
}

/// If the given statement is an assignment that fits the decoder pattern,
/// return it, otherwise return None (V3Case.cpp:237)
fn check_decoder_assign(ast: &Ast, stmtp: NodeId) -> Option<NodeId> {
    // Only Assign and AssignDly are supported
    if !matches!(ast.kind(stmtp), NodeKind::Assign | NodeKind::AssignDly) {
        return None;
    }
    // Only if no timing control
    if ast.op(stmtp, 3).is_some() {
        return None;
    }
    // Only if assigning a constant
    let rhsp = ast.op(stmtp, 1).expect("rhsp");
    if ast.kind(rhsp) != NodeKind::Const {
        return None;
    }
    // Only if it's a packed value
    if node_is_string(ast, rhsp) || node_is_double(ast, rhsp) {
        return None;
    }
    // Only if the LHS has no reads (can be relaxed, but need to prove there is no r/w hazard)
    let lhsp = ast.op(stmtp, 2).expect("lhsp");
    if exists(ast, lhsp, &mut |a, n| {
        a.kind(n) == NodeKind::VarRef && a.var_ref_data(n).access.is_read_or_rw()
    }) {
        return None;
    }
    // This is an assignment that fits the decoder pattern
    Some(stmtp)
}

/// True if any VarRef under `lhsp` writes a VarScope already marked in `user1` (marks it)
fn multiple_assignments(ast: &Ast, user1: &mut UserGuard<1, bool>, lhsp: NodeId) -> bool {
    exists(ast, lhsp, &mut |a, n| {
        if a.kind(n) != NodeKind::VarRef {
            return false;
        }
        let vscp = a.var_ref_data(n).var_scopep.expect("varScopep");
        let old = user1.get(vscp);
        user1.set(vscp, true);
        old
    })
}

impl CaseVisitor<'_> {
    fn find_record(&self, ast: &Ast, lhsp: NodeId) -> Option<usize> {
        self.case_lhs_records
            .iter()
            .position(|r| ast.same_tree(r.lhsp, lhsp))
    }

    /// Analyze if the given case item fits the decoder pattern, return true iff so.
    /// Updates `case_lhs_records`. (V3Case.cpp:258)
    fn analyze_decoder_case_item(&mut self, ast: &mut Ast, cip: NodeId) -> bool {
        // AstVarScope::user1() -> bool: true if written to
        let mut user1 = ast.user_in_use::<1, bool>();
        for stmtp in children(ast, cip, "stmtsp") {
            // Must be an assignment that fits the decoder pattern
            let Some(assp) = check_decoder_assign(ast, stmtp) else {
                return false;
            };
            // Must assign each LHS exactly once - RHS is Const
            let lhsp = ast.op(assp, 2).expect("lhsp");
            if multiple_assignments(ast, &mut user1, lhsp) {
                return false;
            }
            // Update LhsRecord
            let idx = match self.find_record(ast, lhsp) {
                Some(i) => i,
                None => {
                    self.next_lhs_id += 1;
                    self.case_lhs_records.push(LhsRecord {
                        lhsp,
                        pre_defaultp: None,
                        n_case_assigns: 0,
                        n_case_assign_dlys: 0,
                        offset: 0,
                        id: self.next_lhs_id,
                    });
                    self.case_lhs_records.len() - 1
                }
            };
            let rec = &mut self.case_lhs_records[idx];
            rec.n_case_assigns += usize::from(ast.kind(assp) == NodeKind::Assign);
            rec.n_case_assign_dlys += usize::from(ast.kind(assp) == NodeKind::AssignDly);
        }
        true
    }

    /// Determine whether we should check case items are complete.
    /// Returns enum's dtype if should check, None if shouldn't (V3Case.cpp:281)
    fn get_enum_completion_check_dtype(ast: &Ast, nodep: NodeId) -> Option<NodeId> {
        let d = ast.case_data(nodep);
        if !d.unique_pragma && !d.unique0_pragma {
            return None;
        }
        let exprp = ast.op(nodep, 1).expect("exprp");
        let dt = ast.dtype(exprp)?;
        let enum_dtp = ast.skip_ref_to_enump(dt);
        if ast.kind(enum_dtp) != NodeKind::EnumDType {
            return None; // Case isn't enum
        }
        let sub = ast.sub_dtypep(enum_dtp)?;
        ast.basicp(sub)?; // Not simple type (perhaps IEEE illegal)
        Some(enum_dtp)
    }

    /// Check and warn if case items are not complete over the given enum type.
    /// Returns true iff the case items cover all enum values/patterns. (V3Case.cpp:293)
    fn check_exhaustive_enum(&mut self, ast: &Ast, nodep: NodeId, enump: NodeId) -> bool {
        let exprp = ast.op(nodep, 1).expect("exprp");
        let num_cases = 1u32 << ast.width(exprp);
        let mut fully_covered = true;
        let mut missing_items = String::new();
        for eip in children(ast, enump, "itemsp") {
            let valuep = ast.op(eip, 2).expect("enum item value");
            let (m, b) = match_pattern(ast, valuep);
            let (mask, bits) = (m.to_uint(), b.to_uint());
            // Check all cases to see if they cover this enum value/pattern
            for i in 0..num_cases {
                if (i & mask) != bits {
                    continue; // This case is not for this enum value
                }
                if self.case_details.records[i as usize].itemp.is_some() {
                    continue; // Covered case
                }
                if !missing_items.is_empty() {
                    missing_items.push_str(", ");
                }
                missing_items.push_str(&ast.pretty_name_q(eip));
                fully_covered = false;
                break;
            }
        }
        if !missing_items.is_empty() && !ast.case_data(nodep).unique0_pragma {
            self.ctx.diag.emit(
                Severity::Warning,
                Some(Code::CASEINCOMPLETE),
                ast.fileline(nodep),
                &format!("Enum item(s) not covered by case: {missing_items}"),
            );
        }
        fully_covered // enum is fully covered
    }

    /// Check and warn if case items are not complete over all possible values.
    /// Returns true iff the case items cover all values of the case expression. (V3Case.cpp:320)
    fn check_exhaustive_packed(&mut self, ast: &Ast, nodep: NodeId) -> bool {
        let exprp = ast.op(nodep, 1).expect("exprp");
        let num_cases = 1u32 << ast.width(exprp);
        for i in 0..num_cases {
            if self.case_details.records[i as usize].itemp.is_some() {
                continue; // Covered case
            }
            if !ast.case_data(nodep).unique0_pragma {
                self.ctx.diag.emit(
                    Severity::Warning,
                    Some(Code::CASEINCOMPLETE),
                    ast.fileline(nodep),
                    &format!("Case values incompletely covered (example pattern 0x{i:x})"),
                );
            }
            // TODO: warn for more than one uncovered case, not just the first
            return false;
        }
        // It's an exhaustive case statement
        true
    }

    /// Analyze each value in the case statement. Updates `case_details` and issues warnings.
    /// (V3Case.cpp:338)
    fn analyze_case_details(&mut self, ast: &Ast, nodep: NodeId) {
        let case_type = ast.case_data(nodep).case_type;
        let exprp = ast.op(nodep, 1).expect("exprp");
        let num_values = 1u32 << ast.width(exprp);
        if self.case_details.records.len() < (1 << CASE_DETAILS_MAX_WIDTH) {
            self.case_details.records = vec![CaseRecord::default(); 1 << CASE_DETAILS_MAX_WIDTH];
        }
        // Clear case records
        for i in 0..num_values as usize {
            self.case_details.records[i] = CaseRecord::default();
        }
        // Now pick up the values for each assignment
        // We can cheat and use uint32_t's because we only support narrow case's
        let mut reported_overlap = false;
        let mut has_default = false;
        self.case_details.no_overlaps = true;
        for itemp in children(ast, nodep, "itemsp") {
            // Default case
            if is_default(ast, itemp) {
                // Default was moved to be the last item by V3LinkDot. Fill remaining cases
                let stmtsp = ast.op(itemp, 2);
                for i in 0..num_values as usize {
                    let rec = &mut self.case_details.records[i];
                    if rec.itemp.is_none() {
                        rec.itemp = Some(itemp);
                        rec.stmtsp = stmtsp;
                    }
                }
                has_default = true;
                continue;
            }

            let stmtsp = ast.op(itemp, 2);
            for iconstp in children(ast, itemp, "condsp") {
                // Some items can never match due to 2-state simulation
                if never_item(ast, case_type, iconstp) {
                    continue;
                }
                let (m, b) = match_pattern(ast, iconstp);
                let (mask, bits) = (m.to_uint(), b.to_uint());

                let mut found_new_case = false;
                let mut first_overlap_constp: Option<NodeId> = None;
                let mut first_overlap_value = 0u32;
                for i in 0..num_values {
                    if (i & mask) != bits {
                        continue;
                    }
                    let rec = &mut self.case_details.records[i as usize];

                    // If this is the first case that covers this value, record it
                    if rec.itemp.is_none() {
                        rec.itemp = Some(itemp);
                        rec.constp = Some(iconstp);
                        rec.stmtsp = stmtsp;
                        found_new_case = true;
                        continue;
                    }

                    // There is an overlap. If it's within the same CaseItem, it is legal
                    if rec.itemp == Some(itemp) {
                        continue;
                    }

                    // Otherwise record the first overlapping case
                    if first_overlap_constp.is_none() {
                        first_overlap_constp = rec.constp;
                        first_overlap_value = i;
                        self.case_details.no_overlaps = false;
                    }
                }

                // Only report first overlap
                if reported_overlap || first_overlap_constp.is_none() {
                    continue;
                }

                // Report first overlap
                let fl = ast.fileline(iconstp);
                if ast.case_data(nodep).priority_pragma {
                    // If this is a priority case, we only want to complain if every possible
                    // value for this item is already hit by some other item.
                    if !found_new_case {
                        self.ctx.diag.emit(
                            Severity::Warning,
                            Some(Code::CASEOVERLAP),
                            fl,
                            "Case item ignored: every matching value is covered by an earlier \
                             condition",
                        );
                        reported_overlap = true;
                    }
                } else {
                    // If this case statement doesn't have the priority keyword,
                    // we want to warn on any overlap.
                    let example = if ast.const_data(iconstp).num.is_any_xz() {
                        format!(" (example pattern 0x{first_overlap_value:x})")
                    } else {
                        String::new()
                    };
                    self.ctx.diag.emit(
                        Severity::Warning,
                        Some(Code::CASEOVERLAP),
                        fl,
                        &format!("Case conditions overlap{example}"),
                    );
                    reported_overlap = true;
                }
            }
        }

        // If there was no default, check exhaustiveness
        self.case_details.exhaustive_over_enum_only = false;
        self.case_details.exhaustive = has_default;
        if !has_default {
            if let Some(enump) = Self::get_enum_completion_check_dtype(ast, nodep) {
                // Only checks enum values are covered, not all bit patterns of the case expression
                let exhaustive_over_enum = self.check_exhaustive_enum(ast, nodep, enump);
                self.case_details.exhaustive_over_enum_only = exhaustive_over_enum;
                self.case_details.exhaustive = exhaustive_over_enum;
            } else {
                self.case_details.exhaustive = self.check_exhaustive_packed(ast, nodep);
            }
        }

        // Records now valid
        self.case_details_valid = true;
    }

    /// V3Case.cpp:463
    fn analyze_decoder_pattern(&mut self, ast: &Ast, nodep: NodeId) {
        // Check each LHS record
        // Delete records that have no assignments in any case item (only pre-defaults)
        self.case_lhs_records
            .retain(|r| r.n_case_assigns != 0 || r.n_case_assign_dlys != 0);
        for rec in &self.case_lhs_records {
            // If mixed assignments, it's not a decoder pattern
            if rec.n_case_assigns != 0 && rec.n_case_assign_dlys != 0 {
                return;
            }

            // If assigned in all branches, it's good - but only if every table entry will be
            // covered, i.e. the case has a default, or is exhaustive over all bit patterns.
            // Enum-only exhaustiveness is not enough: out-of-enum values leave entries
            // uncovered.
            if self.case_has_default
                || (self.case_details_valid
                    && self.case_details.exhaustive
                    && !self.case_details.exhaustive_over_enum_only)
            {
                if rec.n_case_assigns == self.case_n_case_items {
                    continue;
                }
                if rec.n_case_assign_dlys == self.case_n_case_items {
                    continue;
                }
            }

            // Otherwise it needs to have a pre-default assignment
            let Some(pre_defaultp) = rec.pre_defaultp else {
                return;
            };
            // And the pre-default needs to be the same type
            if rec.n_case_assigns != 0 && ast.kind(pre_defaultp) != NodeKind::Assign {
                return;
            }
            if rec.n_case_assign_dlys != 0 && ast.kind(pre_defaultp) != NodeKind::AssignDly {
                return;
            }
        }
        // All cases check out, can optimize if there are some entries left
        if self.case_lhs_records.is_empty() {
            return;
        }

        // Gather all the LhsRecords and sort them - there is a copy here, it's ok
        self.case_decoder_records = self.case_lhs_records.clone();
        self.case_decoder_records.sort_by(|a, b| {
            // Sort by width, then id
            ast.width(a.lhsp)
                .cmp(&ast.width(b.lhsp))
                .then(a.id.cmp(&b.id))
        });

        let case_width = ast.width(ast.op(nodep, 1).expect("exprp")) as usize;

        // Safely check if table with `entry_width` entries would fit within `max_width` bits
        let fits_limit = |entry_width: usize, max_width: usize| -> bool {
            let mut total = entry_width;
            // Multiply cases - iterative to avoid overflow
            for _ in 0..case_width {
                total <<= 1;
                if total > max_width {
                    return false;
                }
            }
            true
        };

        // Check if the whole table would fit in a tiny table packed tightly
        self.case_decoder_entry_width = 0;
        for rec in &mut self.case_decoder_records {
            rec.offset = self.case_decoder_entry_width;
            self.case_decoder_entry_width += ast.width(rec.lhsp) as usize;
        }
        // If it fits, we will pack it tightly
        if fits_limit(self.case_decoder_entry_width, CASE_TABLE_TINY_BITS) {
            self.case_table_width = self.case_decoder_entry_width << case_width; // Can optimize
            return;
        }

        // Table will be bigish. To avoid expensive bit swizzling, align each entry to a
        // word boundary if it would cross a word boundary.
        self.case_decoder_entry_width = 0;
        for rec in &mut self.case_decoder_records {
            let width = ast.width(rec.lhsp) as usize;
            let lsb_word = self.case_decoder_entry_width / VL_EDATASIZE;
            let msb_word = (self.case_decoder_entry_width + width - 1) / VL_EDATASIZE;
            if lsb_word != msb_word {
                self.case_decoder_entry_width =
                    vl_words_i(self.case_decoder_entry_width) * VL_EDATASIZE;
            }
            rec.offset = self.case_decoder_entry_width;
            self.case_decoder_entry_width += width;
        }
        // Check the table fits max size
        let aligned_entry_width = vl_words_i(self.case_decoder_entry_width) * VL_EDATASIZE;
        if fits_limit(aligned_entry_width, CASE_TABLE_MAX_BITS) {
            self.case_table_width = aligned_entry_width << case_width; // Can optimize
        }

        // Can optimize as AstMatchMasked, no other info needed
    }

    /// Analyze case statement. Updates `case_*` members. Reports warnings. (V3Case.cpp:565)
    fn analyze_case(&mut self, ast: &mut Ast, nodep: NodeId) {
        // Reset all analysis results
        self.case_opaque = false;
        self.case_has_default = false;
        self.case_n_case_items = 0;
        self.case_n_conditions = 0;
        self.case_decoder_records.clear();
        self.case_decoder_entry_width = 0;
        self.case_table_width = 0;
        self.case_lhs_records.clear();
        self.case_details_valid = false;

        let case_type = ast.case_data(nodep).case_type;
        let case_exprp = ast.op(nodep, 1).expect("exprp");

        // Mark opaque if not a packed value - TODO: can this be a class?
        if node_is_double(ast, case_exprp) || node_is_string(ast, case_exprp) {
            self.case_opaque = true;
        }

        // Gather pre-default assignments of decoder pattern
        {
            // AstVarScope::user1() -> bool: true if written to
            let mut user1 = ast.user_in_use::<1, bool>();
            let mut prevp = ast.prev(nodep);
            while let Some(p) = prevp {
                let Some(assp) = check_decoder_assign(ast, p) else {
                    break; // Stop if not a decoder assignment
                };
                // Stop if multiple assignments
                let lhsp = ast.op(assp, 2).expect("lhsp");
                if multiple_assignments(ast, &mut user1, lhsp) {
                    break;
                }
                // Store pre-default assignment
                let idx = match self.find_record(ast, lhsp) {
                    Some(i) => i,
                    None => {
                        self.next_lhs_id += 1;
                        self.case_lhs_records.push(LhsRecord {
                            lhsp,
                            pre_defaultp: None,
                            n_case_assigns: 0,
                            n_case_assign_dlys: 0,
                            offset: 0,
                            id: self.next_lhs_id,
                        });
                        self.case_lhs_records.len() - 1
                    }
                };
                let rec = &mut self.case_lhs_records[idx];
                rec.lhsp = lhsp;
                rec.pre_defaultp = Some(assp);
                prevp = ast.prev(p);
            }
        }

        // Check each case item
        let mut can_be_decoder = true;
        for cip in children(ast, nodep, "itemsp") {
            // Check conditions
            for condp in children(ast, cip, "condsp") {
                // Count conditions that can actually match.
                if !never_item(ast, case_type, condp) {
                    self.case_n_conditions += 1;
                }
                // Mark opaque if non-constant condition
                if ast.kind(condp) != NodeKind::Const {
                    self.case_opaque = true;
                    can_be_decoder = false; // Can't be a decoder if opaque
                }
            }
            // Check if it has a default case
            if is_default(ast, cip) {
                self.case_has_default = true;
            }
            // Count case items
            self.case_n_case_items += 1;
            // Check if it fits the decoder pattern, if still possible
            if can_be_decoder {
                can_be_decoder = self.analyze_decoder_case_item(ast, cip);
            }
        }

        // Nothing else to do if not a packed type, or non-const conditions
        if self.case_opaque {
            return;
        }

        // If small enough, analyse details
        if ast.width(case_exprp) <= CASE_DETAILS_MAX_WIDTH {
            self.analyze_case_details(ast, nodep);
        }

        // Check if it actually fits a full decoder pattern
        if can_be_decoder {
            self.analyze_decoder_pattern(ast, nodep);
        }
    }

    //------------------------------------------------------------------
    // Node construction (AstNode constructors with their dtype rules)

    fn dtype_set_bit_or_logic(&mut self, ast: &mut Ast, id: NodeId, four: bool) {
        let fl = ast.fileline(id);
        let d = if four {
            self.dt.find_logic_default(ast, fl)
        } else {
            self.dt.find_bit_default(ast, fl)
        };
        ast.set_dtype(id, Some(d));
    }

    fn new_biop(ast: &mut Ast, kind: NodeKind, fl: FileLineId, l: NodeId, r: NodeId) -> NodeId {
        let id = ast.new_node(kind, fl);
        ast.set_op(id, 1, l);
        ast.set_op(id, 2, r);
        id
    }

    /// `new AstEq/AstLte/AstGte/AstLogAnd/AstLogOr`: `dtypeSetBitOrLogic(isFourstateOrNoDtype)`.
    fn new_bit_biop(
        &mut self,
        ast: &mut Ast,
        kind: NodeKind,
        fl: FileLineId,
        l: NodeId,
        r: NodeId,
    ) -> NodeId {
        let four = ast.is_fourstate_or_no_dtype2(l, r);
        let id = Self::new_biop(ast, kind, fl, l, r);
        self.dtype_set_bit_or_logic(ast, id, four);
        id
    }

    /// `new AstAnd/AstOr/AstMul`: `dtypeFrom(lhsp)`.
    fn new_same_biop(
        ast: &mut Ast,
        kind: NodeKind,
        fl: FileLineId,
        l: NodeId,
        r: NodeId,
    ) -> NodeId {
        let id = Self::new_biop(ast, kind, fl, l, r);
        ast.dtype_from(id, l);
        id
    }

    /// `AstEq::newTyped` (V3AstNodes.cpp:1815)
    fn new_eq_typed(&mut self, ast: &mut Ast, fl: FileLineId, l: NodeId, r: NodeId) -> NodeId {
        if node_is_string(ast, l) && node_is_string(ast, r) {
            let id = Self::new_biop(ast, NodeKind::EqN, fl, l, r);
            let d = self.dt.find_bit_default(ast, fl);
            ast.set_dtype(id, Some(d));
            id
        } else if node_is_double(ast, l) && node_is_double(ast, r) {
            let id = Self::new_biop(ast, NodeKind::EqD, fl, l, r);
            let d = self.dt.find_bit_default(ast, fl);
            ast.set_dtype(id, Some(d));
            id
        } else {
            self.new_bit_biop(ast, NodeKind::Eq, fl, l, r)
        }
    }

    fn new_cond(ast: &mut Ast, fl: FileLineId, c: NodeId, t: NodeId, e: NodeId) -> NodeId {
        let id = ast.new_node(NodeKind::Cond, fl);
        ast.set_op(id, 1, c);
        ast.set_op(id, 2, t);
        ast.set_op(id, 3, e);
        ast.dtype_from(id, t);
        id
    }

    fn new_log_not(&mut self, ast: &mut Ast, fl: FileLineId, l: NodeId) -> NodeId {
        let four = ast.is_fourstate_or_no_dtype(l);
        let id = ast.new_node(NodeKind::LogNot, fl);
        ast.set_op(id, 1, l);
        self.dtype_set_bit_or_logic(ast, id, four);
        id
    }

    /// `new AstIf{fl, condp, thensp, elsesp}`
    fn new_if(
        ast: &mut Ast,
        fl: FileLineId,
        condp: NodeId,
        thensp: Option<NodeId>,
        elsesp: Option<NodeId>,
    ) -> NodeId {
        let id = ast.new_node(NodeKind::If, fl);
        ast.add_op1p(id, condp);
        if let Some(t) = thensp {
            ast.add_op2p(id, t);
        }
        if let Some(e) = elsesp {
            ast.add_op3p(id, e);
        }
        id
    }

    fn new_const_bit(&mut self, ast: &mut Ast, fl: FileLineId, on: bool) -> NodeId {
        ast.new_const_bit(&mut self.dt, fl, on)
    }

    /// `AstInsideRange::newAndFromInside` (V3AstNodes.cpp:1984)
    fn new_and_from_inside(
        &mut self,
        ast: &mut Ast,
        rangep: NodeId,
        exprp: NodeId,
        lhsp: NodeId,
        rhsp: NodeId,
    ) -> NodeId {
        let fl = ast.fileline(rangep);
        let lhs_unbounded = ast.kind(lhsp) == NodeKind::Unbounded;
        let rhs_unbounded = ast.kind(rhsp) == NodeKind::Unbounded;
        if lhs_unbounded && rhs_unbounded {
            self.ctx.diag.emit(
                Severity::Warning,
                Some(Code::INSIDETRUE),
                fl,
                "Unbounded on both sides of inside range [$:$] is always true",
            );
            ast.delete_tree(exprp);
            ast.delete_tree(lhsp);
            ast.delete_tree(rhsp);
            return self.new_const_bit(ast, fl, true);
        }
        if lhs_unbounded {
            // [$:N] - only check expr <= rhs
            ast.delete_tree(lhsp);
            return self.new_bit_biop(ast, NodeKind::Lte, fl, exprp, rhsp);
        } else if rhs_unbounded {
            // [N:$] - only check expr >= lhs
            ast.delete_tree(rhsp);
            return self.new_bit_biop(ast, NodeKind::Gte, fl, exprp, lhsp);
        }
        // Normal case: [N:M] - check expr >= lhs && expr <= rhs
        let lte_lhsp = if ast.kind(exprp) == NodeKind::ExprStmt {
            let r = ast.op(exprp, 2).expect("resultp");
            ast.clone_tree(r, true)
        } else {
            ast.clone_tree(exprp, true)
        };
        let ap = self.new_bit_biop(ast, NodeKind::Gte, fl, exprp, lhsp);
        let bp = self.new_bit_biop(ast, NodeKind::Lte, fl, lte_lhsp, rhsp);
        self.new_bit_biop(ast, NodeKind::LogAnd, fl, ap, bp)
    }

    //------------------------------------------------------------------
    /// V3Case.cpp:632
    fn connect_decoder_outputs(
        &mut self,
        ast: &mut Ast,
        nodep: NodeId,
        exprp: NodeId,
        which_tmps: u8,
    ) -> NodeId {
        let flp = ast.fileline(nodep);

        // If there is only one LHS, just use the result
        if self.case_decoder_records.len() == 1 {
            let rec = self.case_decoder_records[0].clone();
            let width = ast.width(rec.lhsp);
            let rhsp = if ast.width(exprp) == width {
                exprp
            } else {
                ast.new_sel_const(&mut self.dt, flp, exprp, 0, width, 0)
            };
            let lhsp = ast.clone_tree(rec.lhsp, false);
            if rec.n_case_assigns != 0 {
                return ast.new_node_assign(NodeKind::Assign, flp, lhsp, rhsp);
            } else if rec.n_case_assign_dlys != 0 {
                return ast.new_node_assign(NodeKind::AssignDly, flp, lhsp, rhsp);
            }
            panic!("Unknown assignment type");
        }

        // There are multiple LHSs, store the lookup result in a temporary
        let scopep = self.scopep.expect("case outside scope");
        let entry_width = self.case_decoder_entry_width as i32;
        let tmps = if which_tmps == 0 {
            &mut self.table_out_tmps
        } else {
            &mut self.decoder_out_tmps
        };
        let temp_vscp = tmps.make_width(ast, &mut self.dt, flp, scopep, entry_width, "");
        let temp_writep = ast.new_var_ref_vscp(flp, temp_vscp, VAccess::WRITE);
        let resultp = ast.new_node_assign(NodeKind::Assign, flp, temp_writep, exprp);

        // For each LHS, select out the result
        for rec in self.case_decoder_records.clone() {
            let width = ast.width(rec.lhsp);
            let lsb = rec.offset as i32;
            let temp_readp = ast.new_var_ref_vscp(flp, temp_vscp, VAccess::READ);
            let rhsp = ast.new_sel_const(&mut self.dt, flp, temp_readp, lsb, width, 0);
            let lhsp = ast.clone_tree(rec.lhsp, false);
            let kind = if rec.n_case_assigns != 0 {
                NodeKind::Assign
            } else if rec.n_case_assign_dlys != 0 {
                NodeKind::AssignDly
            } else {
                panic!("Unknown assignment type");
            };
            let a = ast.new_node_assign(kind, flp, lhsp, rhsp);
            ast.add_next(Some(resultp), a);
        }
        resultp
    }

    /// V3Case.cpp:674
    fn convert_case_table(&mut self, ast: &mut Ast, nodep: NodeId) -> NodeId {
        // Create the table constant
        let flp = ast.fileline(nodep);
        let case_exprp = ast.op(nodep, 1).expect("exprp");
        let case_type = ast.case_data(nodep).case_type;
        let mut table_num = Number::with_value(self.case_table_width as i32, 0, true);
        let table_entries = 1u32 << ast.width(case_exprp);

        let is_tiny_table = self.case_table_width <= CASE_TABLE_TINY_BITS;
        if is_tiny_table {
            self.stats.case_table_tiny += 1.0;
        } else {
            self.stats.case_table_normal += 1.0;
        }

        // Populate the table. Align entries to a word boundary to avoid bit swizzling at runtime.
        let entry_width = if is_tiny_table {
            self.case_decoder_entry_width as u32
        } else {
            (vl_words_i(self.case_decoder_entry_width) * VL_EDATASIZE) as u32
        };
        let items = children(ast, nodep, "itemsp");
        for rec in self.case_decoder_records.clone() {
            let lhs_width = ast.width(rec.lhsp);
            let lhs_offset = rec.offset as u32;
            let pre_default_rhs = rec
                .pre_defaultp
                .map(|p| ast.op(p, 1).expect("pre-default rhsp"));

            // Broadcast the pre-default assignment
            if let Some(rhsp) = pre_default_rhs {
                for index in 0..table_entries {
                    let table_offset = index * entry_width + lhs_offset;
                    table_num.op_sel_into(
                        &ast.const_data(rhsp).num,
                        table_offset as i32,
                        lhs_width,
                    );
                }
            }

            // Populate table based on each case item. In reverse order so earlier items win
            for &cip in items.iter().rev() {
                // Find the RHS in this case
                let mut rhsp = None;
                for stmtp in children(ast, cip, "stmtsp") {
                    let ap_lhs = ast.op(stmtp, 2).expect("lhsp");
                    if ast.same_tree(rec.lhsp, ap_lhs) {
                        rhsp = Some(ast.op(stmtp, 1).expect("rhsp"));
                        break;
                    }
                }
                // Not assigned in this case, use the pre-assigned default
                let rhsp = rhsp.unwrap_or_else(|| pre_default_rhs.expect("pre-default"));

                // If default, broadcast it
                if is_default(ast, cip) {
                    for index in 0..table_entries {
                        let table_offset = index * entry_width + lhs_offset;
                        table_num.op_sel_into(
                            &ast.const_data(rhsp).num,
                            table_offset as i32,
                            lhs_width,
                        );
                    }
                    continue;
                }

                // Iterate case conditions in reverse order
                for condp in children(ast, cip, "condsp").into_iter().rev() {
                    if never_item(ast, case_type, condp) {
                        continue; // If item never matches, ignore it
                    }
                    let (m, b) = match_pattern(ast, condp);
                    let (match_mask, match_bits) = (m.to_uint(), b.to_uint());
                    let inverse_mask = !match_mask & ((1u32 << ast.width(condp)) - 1);
                    // This iterates through all integers that are a subset of the inverse mask,
                    // i.e.: all don't care values masked out
                    let mut i = inverse_mask;
                    loop {
                        let index = i | match_bits;
                        let table_offset = index * entry_width + lhs_offset;
                        table_num.op_sel_into(
                            &ast.const_data(rhsp).num,
                            table_offset as i32,
                            lhs_width,
                        );
                        if i == 0 {
                            break;
                        }
                        i = i.wrapping_sub(1) & inverse_mask;
                    }
                }
            }
        }
        let tablep = ast.new_const_num(&mut self.dt, flp, table_num);

        // Create the lookup table reference, in the constant pool unless using an inline table
        let table_refp = if is_tiny_table {
            tablep
        } else {
            let refp = v3_const_pool::find(ast, self.netlist, &mut self.dt, tablep);
            ast.delete_tree(tablep);
            refp
        };

        // Create the lookup index
        let cexprp = ast.clone_tree(case_exprp, false);
        let case_expr_ext = {
            let four = ast.is_fourstate_or_no_dtype(cexprp);
            let id = ast.new_node(NodeKind::Extend, flp);
            ast.set_op(id, 1, cexprp);
            let d = self
                .dt
                .find_bit_or_logic(ast, flp, 32, 32, VSigning::UNSIGNED, four);
            ast.set_dtype(id, Some(d));
            id
        };
        let scalep = ast.new_const_u32(&mut self.dt, flp, entry_width);
        let table_lsbp = Self::new_same_biop(ast, NodeKind::Mul, flp, scalep, case_expr_ext);
        let table_selp = ast.new_sel(
            &mut self.dt,
            flp,
            table_refp,
            table_lsbp,
            self.case_decoder_entry_width as i32,
        );

        // Connect outputs
        self.connect_decoder_outputs(ast, nodep, table_selp, 0)
    }

    /// V3Case.cpp:767: not ported, see the module header.
    fn convert_case_decoder(&mut self, _ast: &mut Ast, _nodep: NodeId) -> NodeId {
        unimplemented!(
            "V3Case::convertCaseDecoder (AstConsArray/AstMatchMasked decoder for tables > 64Kbit) \
             is not ported"
        )
    }

    /// V3Case.cpp:875
    fn convert_case_fast_recurse(
        &mut self,
        ast: &mut Ast,
        cexprp: NodeId,
        msb: i32,
        upper_value: u32,
    ) -> Option<NodeId> {
        // Base case: If reached the last bit, upperValue equals an exact value, just return
        // the statements from that CaseItem. Note: Not cloning here as the caller will do
        // an identity check.
        if msb < 0 {
            return self.case_details.records[upper_value as usize].stmtsp;
        }

        // Recursive case:
        // Make left and right subtrees assuming cexpr[msb] is 0 and 1 respectively
        let upper_value0 = upper_value;
        let upper_value1 = upper_value | (1u32 << msb);
        let mut tree0p = self.convert_case_fast_recurse(ast, cexprp, msb - 1, upper_value0);
        let mut tree1p = self.convert_case_fast_recurse(ast, cexprp, msb - 1, upper_value1);

        // If same logic on both sides, we can just return one of them
        if tree0p == tree1p {
            return tree0p;
        }

        // We could have a "checkerboard" with A B A B, we can use the same IF on both edges
        {
            let mut same = true;
            let (mut a, mut b) = (upper_value0, upper_value1);
            while a < upper_value1 {
                if self.case_details.records[a as usize].stmtsp
                    != self.case_details.records[b as usize].stmtsp
                {
                    same = false;
                    break;
                }
                a += 1;
                b += 1;
            }
            if same {
                if let Some(t) = tree1p {
                    ast.delete_tree(t);
                }
                return tree0p;
            }
        }

        // Must have differing logic. Test the bit and convert to an If.

        // Clone if needed
        if let Some(t) = tree0p
            && ast.back(t).is_some()
        {
            tree0p = Some(ast.clone_tree(t, true));
        }
        if let Some(t) = tree1p
            && ast.back(t).is_some()
        {
            tree1p = Some(ast.clone_tree(t, true));
        }
        // Create the If statement
        let flp = ast.fileline(cexprp);
        let cclone = ast.clone_tree(cexprp, false);
        let condp = ast.new_sel_const(&mut self.dt, flp, cclone, msb, 1, 0);
        Some(Self::new_if(ast, flp, condp, tree1p, tree0p))
    }

    /// CASEx(cexpr,....
    /// ->  tree of IF(msb,  IF(msb-1, 11, 10)
    ///                      IF(msb-1, 01, 00))
    fn convert_case_fast(&mut self, ast: &mut Ast, nodep: NodeId) -> Option<NodeId> {
        self.stats.case_fast += 1.0;
        let exprp = ast.op(nodep, 1).expect("exprp");
        let case_width = ast.width(exprp);
        let ifrootp = self.convert_case_fast_recurse(ast, exprp, case_width - 1, 0);
        match ifrootp {
            Some(r) if ast.back(r).is_some() => Some(ast.clone_tree(r, true)),
            other => other,
        }
    }

    /// V3Case.cpp:929
    fn new_case_compare(&mut self, ast: &mut Ast, casep: NodeId, item_exprp: NodeId) -> NodeId {
        let flp = ast.fileline(item_exprp);
        let case_type = ast.case_data(casep).case_type;
        if never_item(ast, case_type, item_exprp) {
            ast.push_deletep(item_exprp);
            return self.new_const_bit(ast, flp, false);
        }

        if ast.kind(item_exprp) == NodeKind::Cond {
            // Bounds checks can leave X-valued branches in case items. Compare each
            // branch using case semantics before lowering to two-state expressions.
            let c = ast.op(item_exprp, 1).expect("condp");
            let t = ast.op(item_exprp, 2).expect("thenp");
            let e = ast.op(item_exprp, 3).expect("elsep");
            let testp = ast.unlink_fr_back_nolink(c);
            let t = ast.unlink_fr_back_nolink(t);
            let thenp = self.new_case_compare(ast, casep, t);
            let e = ast.unlink_fr_back_nolink(e);
            let elsep = self.new_case_compare(ast, casep, e);
            ast.push_deletep(item_exprp);
            return Self::new_cond(ast, flp, testp, thenp, elsep);
        }

        let exprp = ast.op(casep, 1).expect("exprp");
        let case_exprp = ast.clone_tree(exprp, false);
        // InsideRange: Similar logic in V3Width::visit(AstInside)
        if ast.kind(item_exprp) == NodeKind::InsideRange {
            let l = ast.op(item_exprp, 1).expect("lhsp");
            let l = ast.unlink_fr_back_nolink(l);
            let r = ast.op(item_exprp, 2).expect("rhsp");
            let r = ast.unlink_fr_back_nolink(r);
            let resultp = self.new_and_from_inside(ast, item_exprp, case_exprp, l, r);
            ast.push_deletep(item_exprp);
            return resultp;
        }

        if ast.kind(item_exprp) == NodeKind::Const && ast.const_data(item_exprp).num.is_four_state()
        {
            // neverItem has already rejected X/Z values that cannot match.
            let (mask, bits) = match_pattern(ast, item_exprp);
            ast.push_deletep(item_exprp);
            let bitsp = ast.new_const_num(&mut self.dt, flp, bits);
            let maskp = ast.new_const_num(&mut self.dt, flp, mask);
            let andp = Self::new_same_biop(ast, NodeKind::And, flp, case_exprp, maskp);
            return self.new_eq_typed(ast, flp, bitsp, andp);
        }

        self.new_eq_typed(ast, flp, case_exprp, item_exprp)
    }

    /// Return an AstExprStmt 'or'-ing the given terms, evaluating them in order until one is true:
    /// ExprStmt{s1; tmp = r1; if (!tmp) {s2; tmp = r2; if (!tmp) ...}; tmp}
    fn new_ordered_orp(&mut self, ast: &mut Ast, flp: FileLineId, termps: &[NodeId]) -> NodeId {
        let scopep = self.scopep.expect("case outside scope");
        let vscp = self
            .cond_tmps
            .make_width(ast, &mut self.dt, flp, scopep, 1, "");
        let mut stmtsp: Option<NodeId> = None;
        for &term in termps.iter().rev() {
            let mut termp = term;
            let mut term_stmtsp = None;
            if ast.kind(termp) == NodeKind::ExprStmt {
                let s = ast.op(termp, 1).expect("ExprStmt stmtsp");
                term_stmtsp = Some(ast.unlink_fr_back_with_next(s));
                let r = ast.op(termp, 2).expect("resultp");
                let r = ast.unlink_fr_back_nolink(r);
                ast.push_deletep(termp);
                termp = r;
            }
            let wr = ast.new_var_ref_vscp(flp, vscp, VAccess::WRITE);
            let asg = ast.new_node_assign(NodeKind::Assign, flp, wr, termp);
            let thisp = ast.add_next(term_stmtsp, asg);
            if let Some(s) = stmtsp {
                let rd = ast.new_var_ref_vscp(flp, vscp, VAccess::READ);
                let notp = self.new_log_not(ast, flp, rd);
                let ifp = Self::new_if(ast, flp, notp, Some(s), None);
                ast.add_next(Some(thisp), ifp);
            }
            stmtsp = Some(thisp);
        }
        let rd = ast.new_var_ref_vscp(flp, vscp, VAccess::READ);
        let id = ast.new_node(NodeKind::ExprStmt, flp);
        if let Some(s) = stmtsp {
            ast.add_op1p(id, s);
        }
        ast.add_op2p(id, rd);
        ast.dtype_from(id, rd);
        id
    }

    /// Convert case statement using generic if/else tree (V3Case.cpp:1000)
    /// CASEx(cexpr,ITEM(icond1,istmts1),ITEM(icond2,istmts2),ITEM(default,istmts3))
    /// ->  IF((cexpr==icond1),istmts1,
    ///                       IF((EQ (AND MASK cexpr) (AND MASK icond1)
    ///                              ,istmts2, istmts3
    fn convert_case_generic(&mut self, ast: &mut Ast, nodep: NodeId) -> Option<NodeId> {
        self.stats.case_generic += 1.0;
        let case_type = ast.case_data(nodep).case_type;
        // We'll do this in two stages.
        // First stage, convert the conditions to the appropriate IF AND terms.
        let mut has_default = false;
        let mut has_expr_stmt = false; // Some item condition is an AstExprStmt
        for itemp in children(ast, nodep, "itemsp") {
            let flp = ast.fileline(itemp);

            // Default clause. Just make true, we'll optimize it away later
            if is_default(ast, itemp) {
                let t = self.new_const_bit(ast, flp, true);
                add_child(ast, itemp, "condsp", t);
                has_default = true;
                continue;
            }

            // Regular clause. Construct the condition expression.
            let mut termps: Vec<NodeId> = Vec::new();
            let mut item_has_expr_stmt = false;
            for item_exprp in children(ast, itemp, "condsp") {
                let item_exprp = ast.unlink_fr_back_nolink(item_exprp);

                // If case never matches, ignore it
                if never_item(ast, case_type, item_exprp) {
                    ast.push_deletep(item_exprp);
                    continue;
                }

                // Compute the term to add to the condition expression. Keep the statements of
                // an AstExprStmt outermost, so they can be lifted before the AstIf.
                if ast.kind(item_exprp) == NodeKind::ExprStmt {
                    let r = ast.op(item_exprp, 2).expect("resultp");
                    let resultp = ast.unlink_fr_back_nolink(r);
                    let cmp = self.new_case_compare(ast, nodep, resultp);
                    set_child(ast, item_exprp, "resultp", cmp);
                    ast.dtype_from(item_exprp, cmp);
                    termps.push(item_exprp);
                    item_has_expr_stmt = true;
                    has_expr_stmt = true;
                } else {
                    let t = self.new_case_compare(ast, nodep, item_exprp);
                    termps.push(t);
                }
            }

            // 'Or' the terms. With side effects, evaluate them in order until one is true,
            // as a single AstExprStmt, so its statements can be lifted before the AstIf
            let mut new_condp: Option<NodeId> = None;
            if termps.len() > 1 && item_has_expr_stmt {
                new_condp = Some(self.new_ordered_orp(ast, flp, &termps));
            } else {
                for &termp in &termps {
                    new_condp = Some(match new_condp {
                        Some(c) => self.new_bit_biop(ast, NodeKind::LogOr, flp, c, termp),
                        None => termp,
                    });
                }
            }
            // Replace expression in tree. Needs to be non-null, so add a constant false if
            // needed
            let new_condp = match new_condp {
                Some(c) => c,
                None => self.new_const_bit(ast, flp, false),
            };
            add_child(ast, itemp, "condsp", new_condp);
        }

        // If there was no default, make one up, this greatly simplifies below code
        // and constant propagation will just eliminate it for us later.
        if !has_default {
            if self.case_details_valid
                && self.case_details.exhaustive
                && !self.case_details.exhaustive_over_enum_only
            {
                // Case is proven exhaustive, so the last is reached only when its test holds,
                // make it unconditional
                let lastp = *children(ast, nodep, "itemsp").last().expect("case item");
                let c = ast.op(lastp, 1).expect("condsp");
                let c = ast.unlink_fr_back_with_next(c);
                ast.push_deletep(c);
                let flp = ast.fileline(lastp);
                let t = self.new_const_bit(ast, flp, true);
                add_child(ast, lastp, "condsp", t);
            } else {
                // Otherwise needs an explicit empty default
                let flp = ast.fileline(nodep);
                let t = self.new_const_bit(ast, flp, true);
                let item = ast.new_node(NodeKind::CaseItem, flp);
                ast.add_op1p(item, t);
                add_child(ast, nodep, "itemsp", item);
            }
        }

        // Impure conditions must be evaluated in order, each at most once, so no grouping
        let mut dont_group = has_expr_stmt;
        for itemp in children(ast, nodep, "itemsp") {
            if dont_group {
                break;
            }
            let c = ast.op(itemp, 1).expect("condsp");
            dont_group = !is_pure(ast, c);
        }

        // Now build the IF statement tree
        // The tree can be quite huge.  Pull every group of 8 out, and make a OR tree.
        // This reduces the depth for the bottom elements, at the cost of
        // some of the top elements.  If we ever have profiling data, we
        // should pull out the most common item from here and instead make
        // it the first IF branch.
        let mut depth = 0;
        let mut grouproot: Option<NodeId> = None;
        let mut groupnext: Option<NodeId> = None;
        let mut itemnext: Option<NodeId> = None;
        for itemp in children(ast, nodep, "itemsp") {
            let ifl = ast.fileline(itemp);
            // Grab the statements from this item. May be empty.
            let istmtsp = ast.op(itemp, 2).map(|s| ast.unlink_fr_back_with_next(s));

            // Expressioned clause
            let c = ast.op(itemp, 1).expect("condsp");
            let ifexprp = ast.unlink_fr_back_nolink(c);
            if dont_group {
                // Lift the statements of an AstExprStmt condition before the AstIf
                let mut stmtsp = None;
                let mut condp = ifexprp;
                if ast.kind(ifexprp) == NodeKind::ExprStmt {
                    if let Some(s) = ast.op(ifexprp, 1) {
                        stmtsp = Some(ast.unlink_fr_back_with_next(s));
                    }
                    let r = ast.op(ifexprp, 2).expect("resultp");
                    condp = ast.unlink_fr_back_nolink(r);
                    ast.push_deletep(ifexprp);
                }
                let newp = Self::new_if(ast, ifl, condp, istmtsp, None);
                let stmtsp = ast.add_next(stmtsp, newp);
                if let Some(n) = itemnext {
                    add_child(ast, n, "elsesp", stmtsp);
                } else {
                    grouproot = Some(stmtsp);
                }
                itemnext = Some(newp);
                continue;
            }
            {
                // Prepare for next group
                depth += 1;
                if depth > CASE_ENCODER_GROUP_DEPTH {
                    depth = 1;
                }
                if depth == 1 {
                    // First group or starting new group
                    itemnext = None;
                    let cl = ast.clone_tree(ifexprp, true);
                    let newp = Self::new_if(ast, ifl, cl, None, None);
                    if let Some(g) = groupnext {
                        add_child(ast, g, "elsesp", newp);
                    } else {
                        grouproot = Some(newp);
                    }
                    groupnext = Some(newp);
                } else {
                    // Continue group, modify if condition to OR in this new condition
                    let g = groupnext.expect("group");
                    let c = ast.op(g, 1).expect("condp");
                    let condp = ast.unlink_fr_back_nolink(c);
                    let efl = ast.fileline(ifexprp);
                    let cl = ast.clone_tree(ifexprp, true);
                    let orp = Self::new_same_biop(ast, NodeKind::Or, efl, condp, cl);
                    set_child(ast, g, "condp", orp);
                }
            }
            {
                // Make the new lower IF and attach in the tree
                let mut itemexprp = ifexprp;
                if depth == CASE_ENCODER_GROUP_DEPTH {
                    // End of group - can skip the condition
                    ast.delete_tree(itemexprp);
                    itemexprp = self.new_const_bit(ast, ifl, true);
                }
                let newp = Self::new_if(ast, ifl, itemexprp, istmtsp, None);
                if let Some(n) = itemnext {
                    add_child(ast, n, "elsesp", newp);
                } else {
                    add_child(ast, groupnext.expect("group"), "thensp", newp); // First in a new group
                }
                itemnext = Some(newp);
            }
        }
        grouproot
    }

    /// Convert the given case statement to a representation not using AstCase (V3Case.cpp:1162)
    fn convert_case(&mut self, ast: &mut Ast, nodep: NodeId) -> Option<NodeId> {
        let exprp = ast.op(nodep, 1).expect("exprp");
        let expr_width = ast.width(exprp) as usize;
        // Determine if we should use the lookup table method
        let use_table = {
            if !self.ctx.opts.fopt("case-table") || self.case_table_width == 0 {
                false // Not if disabled, or if analysis tells us we can't
            } else if self.case_table_width <= CASE_TABLE_TINY_BITS {
                true // Always if tiny - it is materialized inline, so there is no load to amortize
            } else {
                // For a normal (constant-pool) table, weigh the indexed load against the branch
                // lowering it would replace (V3Case.cpp:1171-1179).
                let branches = expr_width.min(self.case_n_conditions);
                branches >= CASE_TABLE_MIN_BRANCHES
            }
        };
        if use_table {
            return Some(self.convert_case_table(ast, nodep));
        }

        // Determine if we should use the decoder method.
        let use_decoder = {
            if !self.ctx.opts.fopt("case-decoder") || self.case_decoder_records.is_empty() {
                false
            } else {
                let branches = expr_width.min(self.case_n_conditions);
                branches >= CASE_TABLE_MIN_BRANCHES
            }
        };
        if use_decoder {
            self.stats.case_decoder += 1.0;
            return Some(self.convert_case_decoder(ast, nodep));
        }

        // Determine if we should use the fast bitwise branching tree method
        let use_fast_bit_tree = {
            // Needs the detailed analysis, exhaustive, and worth doing (> 3 conditions)
            if !self.ctx.opts.fopt("case-tree")
                || !self.case_details_valid
                || !self.case_details.exhaustive
                || self.case_n_conditions <= 3
            {
                false
            } else {
                // Avoid e.g. priority expanders from going crazy in expansion
                !(expr_width >= 8 && self.case_n_conditions <= (expr_width + 1))
            }
        };
        if use_fast_bit_tree {
            return self.convert_case_fast(ast, nodep);
        }

        // Convert using the generic if/else tree method
        // (The LATCH warnOff of V3Case.cpp:1218 is not ported.)
        self.convert_case_generic(ast, nodep)
    }
}

impl Visitor for CaseVisitor<'_> {
    // V3Case.cpp:1225
    fn visit_case(&mut self, ast: &mut Ast, nodep: NodeId) {
        let exprp = ast.op(nodep, 1).expect("exprp");
        assert!(
            is_pure(ast, exprp),
            "Impure case expression should have been removed by V3LiftExpr"
        );

        lint_case(ast, self.ctx, nodep);

        // Convert any children first
        ast.iterate_children(self, nodep);

        // Analyze this case statement
        self.analyze_case(ast, nodep);

        // Take the 'notParallelp' statements under the case statement created by V3Assert.
        // If the statement was proven to have no overlaps and all cases covered,
        // it can be removed. Otherwise insert the assertion after the case statement.
        if let Some(stmtp) = ast.op(nodep, 3) {
            let stmtp = ast.unlink_fr_back_with_next(stmtp);
            if self.case_details_valid
                && self.case_details.exhaustive
                && self.case_details.no_overlaps
            {
                self.stats.proven_assertions += 1.0;
                ast.delete_tree(stmtp);
            } else {
                ast.add_next_here(nodep, stmtp);
            }
        }

        // Convert the case statement and replace the original
        if let Some(replacementp) = self.convert_case(ast, nodep) {
            ast.replace_with(nodep, replacementp);
        } else {
            ast.unlink_fr_back_nolink(nodep);
        }
        ast.delete_tree(nodep);
    }

    fn visit_scope(&mut self, ast: &mut Ast, nodep: NodeId) {
        let saved = self.scopep;
        self.scopep = Some(nodep);
        ast.iterate_children(self, nodep);
        self.scopep = saved;
    }
}

/// `V3Case::caseAll` (V3Case.cpp:1290)
pub fn case_all(ast: &mut Ast, netlist: NodeId, ctx: &mut Ctx) {
    let dt = DTypeTable::new(ast.netlist_data(netlist).type_tablep.expect("typeTablep"));
    let mut v = CaseVisitor {
        ctx,
        netlist,
        dt,
        stats: Stats::default(),
        table_out_tmps: SharedTmps::new("__VcaseTableOut", VVarType::MODULETEMP),
        decoder_out_tmps: SharedTmps::new("__VcaseDecoderOut", VVarType::MODULETEMP),
        cond_tmps: SharedTmps::new("__VcaseCond", VVarType::MODULETEMP),
        scopep: None,
        next_lhs_id: 0,
        case_opaque: false,
        case_has_default: false,
        case_n_case_items: 0,
        case_n_conditions: 0,
        case_lhs_records: Vec::new(),
        case_decoder_records: Vec::new(),
        case_decoder_entry_width: 0,
        case_table_width: 0,
        case_details_valid: false,
        case_details: CaseDetails::default(),
    };
    ast.accept(&mut v, netlist);
    let s = &v.stats;
    let stats = &mut v.ctx.diag.stats;
    stats.add("Optimizations, Cases decoder", s.case_decoder);
    stats.add("Optimizations, Cases table normal", s.case_table_normal);
    stats.add("Optimizations, Cases table tiny", s.case_table_tiny);
    stats.add("Optimizations, Cases parallelized", s.case_fast);
    stats.add("Optimizations, Cases complex", s.case_generic);
    stats.add(
        "Optimizations, Cases proven assertions",
        s.proven_assertions,
    );
}
