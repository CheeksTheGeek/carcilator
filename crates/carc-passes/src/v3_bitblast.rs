// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Port of V3BitBlast.cpp (Verilator 5.053 rev 1838b6ed0)
//!
//! V3BitBlast replaces a packed variable with one variable per bit range, called a
//! fragment. A variable is split if all its references are constant bit selects or whole
//! references, and either it is marked `split_var`, or all its references are constant bit
//! selects which are disjoint or identical. A read selects from (or concatenates) the
//! fragments it overlaps; a write to multiple fragments must be an assignment LHS and is
//! expanded into assignments to each fragment (through a `__VbitblastTmp` temporary unless
//! the RHS can be selected from directly).
//!
//! The caller gates the pass on `--fno-bitblast` (Verilator.cpp:401, `fBitblast()`).
//!
//! Deviations: `FileLine::modifyWarnOff(SPLITVAR)` is emulated with a per-fileline set, and
//! `cloneTreePure`'s purity assertion is not checked.

use std::collections::{BTreeMap, HashMap, HashSet};

use carc_ast::{Ast, DTypeTable, NodeId, NodeKind, VAccess, VSigning, VVarType, Visitor};
use carc_util::{Code, FileLineId, Severity};

use crate::Ctx;
use crate::v3_shared_tmps::SharedTmps;

/// `AstNode::encodeName` (V3Ast.cpp:155)
fn encode_name(namein: &str) -> String {
    let b = namein.as_bytes();
    let mut out = String::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        let ok = if i == 0 {
            c.is_ascii_alphabetic()
        } else {
            c.is_ascii_alphanumeric()
        };
        if ok {
            out.push(c as char);
        } else if c == b'_' {
            out.push('_');
            if i + 1 == b.len() {
                break;
            }
            if b[i + 1] == b'_' {
                i += 1;
                out.push_str("__05F"); // hex(_) = 0x5F
            }
        } else {
            // Need the leading 0 so this will never collide with a user identifier
            out.push_str(&format!("__0{c:02x}"));
        }
        i += 1;
    }
    out
}

/// `AstNode::encodeNumber` (V3Ast.cpp:188)
pub(crate) fn encode_number(num: i64) -> String {
    if num < 0 {
        return format!("__02D{}", -num); // 2D=-
    }
    num.to_string()
}

/// A read of a variable: a constant bit select or a whole VarRef
#[derive(Clone, Copy)]
struct RdRef {
    exprp: NodeId, // Sel, or the VarRef if whole
    lsb: i32,      // First bit read
    msb: i32,      // Last bit read
}

/// A write of a variable: a constant bit select or a whole VarRef
#[derive(Clone, Copy)]
struct WrRef {
    exprp: NodeId,           // The Sel, or the VarRef if whole
    assignp: Option<NodeId>, // The assignment, if it can be expanded
    lsb: i32,                // The first bit written
    msb: i32,                // The last bit written
}

/// A fragment of a split AstVarScope
#[derive(Clone, Copy)]
struct Fragment {
    lsb: i32,     // The first bit in the variable
    msb: i32,     // The last bit in the variable
    vscp: NodeId, // The AstVarScope of the fragment
}

/// The information about an AstVarScope of an eligible variable
#[derive(Default)]
struct VscpInfo {
    rd_refs: Vec<RdRef>,
    wr_refs: Vec<WrRef>,
    fragments: Vec<Fragment>, // In LSB order, empty if not split
    blocked: bool,            // Referenced other than by an RdRef or WrRef
}

/// `AstVar::propagateSplitAttrFrom` (V3AstNodeOther.h): copy the attributes a component
/// variable inherits from the variable it was split from.
pub(crate) fn propagate_split_attr_from(ast: &mut Ast, to: NodeId, from: NodeId) {
    let (cont, fdescr, lifetime, func_local, no_reset, no_c_reset, split) = {
        let s = ast.var_data(from);
        (
            s.is_continuously,
            s.attr_file_descr,
            s.lifetime,
            s.func_local,
            s.no_reset,
            s.no_c_reset,
            s.attr_split_var,
        )
    };
    let d = ast.var_data_mut(to);
    if fdescr {
        d.attr_file_descr = true;
    }
    if cont {
        d.is_continuously = true;
    }
    d.lifetime = lifetime;
    d.func_local = func_local;
    d.no_reset = no_reset;
    d.no_c_reset = no_c_reset;
    d.attr_split_var = split;
}

/// `AstVar::cannotSplitKindReason` (V3AstNodes.cpp:4374)
pub(crate) fn cannot_split_kind_reason(
    ast: &Ast,
    all_public: bool,
    varp: NodeId,
) -> Option<&'static str> {
    let d = ast.var_data(varp);
    let is_iface_ref = d.var_type == VVarType::IFACEREF;
    let sig_public = (d.sig_public
        || (all_public && !d.var_type.is_temp() && d.var_type != VVarType::GENVAR))
        && !is_iface_ref;
    if !d.var_type.is_signal() && !d.var_type.is_temp() {
        return Some("it is not a regular signal or temporary");
    }
    if d.is_const {
        return Some("it is a constant");
    }
    if d.primary_io {
        return Some("it is a primary input or output");
    }
    if d.func_local && d.direction.is_any() {
        return Some("it is a function argument");
    }
    if d.direction.is_ref() {
        return Some("it is a ref port");
    }
    if sig_public {
        return Some("it is public");
    }
    if d.is_forceable || d.is_forced_by_code {
        return Some("it is forceable");
    }
    if d.is_read_by_dpi {
        return Some("it is read via DPI");
    }
    if d.is_written_by_dpi {
        return Some("it is written via DPI");
    }
    if ast.op2p(varp).is_some() {
        return Some("it has a net delay"); // delayp
    }
    None
}

struct BitBlastVisitor<'a> {
    ctx: &'a mut Ctx,
    dt: DTypeTable,
    // NODE STATE
    //  AstVar::user1()      -> int: bit 0: eligible, bit 1: evaluated, see is_eligible
    //  AstVarScope::user1() -> VscpInfo, via vscp_infos
    //  AstVar::user2()      -> Fragment AstVars by LSB and MSB, via fragment_varps
    //  AstScope::user2p()   -> AstActive*: combinational active, see combo_active
    var_user1: HashMap<NodeId, i32>,
    fragment_varps: HashMap<NodeId, BTreeMap<(i32, i32), NodeId>>,
    vscp_infos: HashMap<NodeId, VscpInfo>,
    scope_combo: HashMap<NodeId, NodeId>,

    // STATE
    vscps: Vec<NodeId>, // AstVarScopes of eligible variables, in encounter order
    assignp: Option<NodeId>, // The enclosing assignment, if it can be expanded
    tmps: SharedTmps,   // Temporaries of RHSs
    split_warn_off: HashSet<FileLineId>, // FileLine::modifyWarnOff(SPLITVAR)
    stat_split_attr: f64, // AstVarScopes split only due to split_var
    stat_split_auto: f64, // AstVarScopes split automatically
    stat_fragments: f64, // Fragment AstVarScopes created
    stat_tmps: f64,     // Assignments to multiple fragments through a temporary
}

impl BitBlastVisitor<'_> {
    // METHODS

    /// Warn that splitting requested via split_var cannot be done, because of `reason`
    fn warn_no_split(&mut self, ast: &Ast, varp: NodeId, wherep: NodeId, reason: &str) {
        // Only warn if user requested splitting
        if !ast.var_data(varp).attr_split_var {
            return;
        }
        let fl = ast.fileline(wherep);
        if !self.split_warn_off.contains(&fl) {
            let name = ast.var_data(varp).name.replace("__DOT__", ".");
            let name = format!("'{}'", name.replace("__PVT__", ""));
            self.ctx.diag.emit(
                Severity::Warning,
                Some(Code::SPLITVAR),
                fl,
                &format!("{name} marked split_var but will not be split because {reason}"),
            );
        }
        self.split_warn_off.insert(fl); // Warn only once
    }

    /// `AstVar::cannotSplitKindReason` (V3AstNodes.cpp:4374)
    fn cannot_split_kind_reason(&self, ast: &Ast, varp: NodeId) -> Option<&'static str> {
        cannot_split_kind_reason(ast, self.ctx.opts.flag("public"), varp)
    }

    /// Is the variable eligible for splitting by its type and properties. Note this might be
    /// overridden by a visit to an unsupported construct, so it is not completely determined
    /// until the whole netlist is visited.
    fn is_eligible(&mut self, ast: &Ast, varp: NodeId) -> bool {
        // Compute and cache eligibility on first encounter
        if self.var_user1.get(&varp).copied().unwrap_or(0) == 0 {
            let eligible = (|| {
                let dtypep = ast.skip_refp(ast.dtype(varp).expect("Var without dtype"));
                // Packed types only
                if !ast.is_integral_or_packed_dtype(dtypep) {
                    return false;
                }
                // Wider than one bit
                if ast.width(dtypep) <= 1 {
                    return false;
                }
                // Check properties
                let reason = self.cannot_split_kind_reason(ast, varp);
                // Warn that it cannot be split if user explicitly requested splitting
                if let Some(r) = reason {
                    self.warn_no_split(ast, varp, varp, r);
                }
                // Eligible if no refusal reason returned
                reason.is_none()
            })();
            self.var_user1.insert(varp, 2 | i32::from(eligible));
        }
        // Return the cached result
        self.var_user1[&varp] & 1 != 0
    }

    /// The VscpInfo of the AstVarScope of an eligible variable
    fn vscp_info_of(&mut self, vscp: NodeId) -> &mut VscpInfo {
        if !self.vscp_infos.contains_key(&vscp) {
            // Also record on first encounter
            self.vscps.push(vscp);
        }
        self.vscp_infos.entry(vscp).or_default()
    }

    // Record step methods

    /// Block splitting of the AstVarScope, due to the construct in `wherep`
    fn block(&mut self, ast: &Ast, varp: NodeId, vscp: NodeId, wherep: NodeId) {
        self.warn_no_split(ast, varp, wherep, "it is referenced in an unsupported way");
        let info = self.vscp_info_of(vscp);
        if info.blocked {
            return;
        }
        info.blocked = true;
        info.rd_refs.clear();
        info.wr_refs.clear();
    }

    /// Record the reference `exprp` of bits `lsb` to `msb` through `refp`
    fn record(&mut self, ast: &Ast, exprp: NodeId, refp: NodeId, lsb: i32, msb: i32) {
        let varp = ast.var_ref_data(refp).varp.expect("VarRef without Var");
        if !self.is_eligible(ast, varp) {
            return;
        }
        let vscp = ast
            .var_ref_data(refp)
            .var_scopep
            .expect("VarRef without VarScope");
        self.vscp_info_of(vscp);
        let access = ast.var_ref_data(refp).access;
        // RW reference blocks splitting
        if access.is_rw() {
            self.block(ast, varp, vscp, exprp);
        }
        // Don't record if blocked (due to RW above, or any other reason from elsewhere)
        if self.vscp_infos[&vscp].blocked {
            return;
        }
        // Record reference
        if access.is_read_only() {
            self.vscp_infos
                .get_mut(&vscp)
                .unwrap()
                .rd_refs
                .push(RdRef { exprp, lsb, msb });
            return;
        }
        // A write as an assignment LHS can be expanded into assignments to multiple fragments
        let can_expand = self.assignp.is_some_and(|a| ast.op2p(a) == Some(exprp));
        self.vscp_infos.get_mut(&vscp).unwrap().wr_refs.push(WrRef {
            exprp,
            assignp: if can_expand { self.assignp } else { None },
            lsb,
            msb,
        });
    }

    /// Assignment visitor, shared by the assignment types that can be expanded
    fn visit_assignment(&mut self, ast: &mut Ast, nodep: NodeId) {
        let saved = self.assignp;
        // Not with timing control, but always needs visiting
        self.assignp = if ast.op3p(nodep).is_some() {
            None
        } else {
            Some(nodep)
        };
        ast.iterate_children(self, nodep);
        self.assignp = saved;
    }

    // Decision step methods

    /// The AstVar of the fragment of `varp` of bits `lsb` to `msb`, created on first use
    fn fragment_varp(&mut self, ast: &mut Ast, varp: NodeId, lsb: i32, msb: i32) -> NodeId {
        if let Some(&f) = self
            .fragment_varps
            .get(&varp)
            .and_then(|m| m.get(&(lsb, msb)))
        {
            return f;
        }
        let width = msb - lsb + 1;
        let mut name = format!(
            "{}__BRA__{}",
            ast.var_data(varp).name,
            encode_number(i64::from(msb))
        );
        if width > 1 {
            name += &encode_name(":");
            name += &encode_number(i64::from(lsb));
        }
        name += "__KET__";
        let fl = ast.fileline(varp);
        let dtypep = if ast.is_fourstate(varp) {
            self.dt
                .find_logic(ast, fl, width, width, VSigning::UNSIGNED)
        } else {
            self.dt.find_bit(ast, fl, width, width, VSigning::UNSIGNED)
        };
        let var_type = ast.var_data(varp).var_type;
        let frag = ast.new_var(fl, var_type, &name, dtypep);
        propagate_split_attr_from(ast, frag, varp);
        ast.add_here_this_as_next(varp, frag);
        self.fragment_varps
            .entry(varp)
            .or_default()
            .insert((lsb, msb), frag);
        frag
    }

    /// Decide whether to split the AstVarScope, and if so, create its fragments
    fn decide(&mut self, ast: &mut Ast, vscp: NodeId) {
        if self.vscp_infos[&vscp].blocked {
            return;
        }
        let varp = ast.var_scope_data(vscp).varp.expect("VarScope without Var");
        let var_width = ast.width(varp);
        let attr_split = ast.var_data(varp).attr_split_var;
        let (rd_refs, wr_refs) = {
            let info = &self.vscp_infos[&vscp];
            (info.rd_refs.clone(), info.wr_refs.clone())
        };
        // Split automatically if all references are disjoint or identical bit selects
        let is_auto = (|| {
            let mut ranges: Vec<(i32, i32)> = Vec::new(); // [lsb, msb] inclusive
            for r in &rd_refs {
                if ast.kind(r.exprp) == NodeKind::VarRef {
                    return false;
                }
                ranges.push((r.lsb, r.msb));
            }
            for r in &wr_refs {
                if ast.kind(r.exprp) == NodeKind::VarRef {
                    return false;
                }
                ranges.push((r.lsb, r.msb));
            }
            ranges.sort_unstable();
            for w in ranges.windows(2) {
                let (a, b) = (w[0], w[1]);
                if a != b && a.1 >= b.0 {
                    return false;
                }
            }
            true
        })();
        // Otherwise only if requested
        if !is_auto && !attr_split {
            return;
        }
        // The fragment boundaries are the boundaries of the ranges written,
        // and of the range referenced, as bits outside of it are not used
        let mut lsb = var_width;
        let mut msb = -1;
        for r in &rd_refs {
            lsb = lsb.min(r.lsb);
            msb = msb.max(r.msb);
        }
        let mut bounds: Vec<i32> = Vec::new();
        for r in &wr_refs {
            lsb = lsb.min(r.lsb);
            msb = msb.max(r.msb);
            bounds.push(r.lsb);
            bounds.push(r.msb + 1);
        }
        bounds.push(lsb);
        bounds.push(msb + 1);
        bounds.sort_unstable();
        bounds.dedup();
        // Nothing to do if the only fragment is the whole variable
        if bounds.len() == 2 && lsb == 0 && msb == var_width - 1 {
            return;
        }
        // Writes that cannot be expanded must write one fragment
        for r in &wr_refs {
            // On the LHS of assignment it can be expanded
            if r.assignp.is_some() {
                continue;
            }
            // If write is to a whole fragment, it can be replaced
            let ub = bounds.partition_point(|&b| b <= r.lsb); // std::upper_bound
            if bounds[ub] == r.msb + 1 {
                continue;
            }
            // Otherwise can't split
            self.warn_no_split(ast, varp, r.exprp, "it is written in an unsupported way");
            return;
        }

        // Splitting this variable
        if is_auto {
            self.stat_split_auto += 1.0;
        } else {
            self.stat_split_attr += 1.0;
        }

        // Create the fragment AstVarScopes
        for i in 0..bounds.len() - 1 {
            let lsb = bounds[i];
            let msb = bounds[i + 1] - 1;
            let frag_varp = self.fragment_varp(ast, varp, lsb, msb);
            let fl = ast.fileline(vscp);
            let scopep = ast
                .var_scope_data(vscp)
                .scopep
                .expect("VarScope without Scope");
            let newp = ast.new_var_scope(fl, scopep, frag_varp);
            ast.add_here_this_as_next(vscp, newp);
            self.vscp_infos
                .get_mut(&vscp)
                .unwrap()
                .fragments
                .push(Fragment {
                    lsb,
                    msb,
                    vscp: newp,
                });
            self.stat_fragments += 1.0;
        }
    }

    // Rewrite step methods

    /// Index of the fragment containing bit `bit`
    fn fragment_index(fragments: &[Fragment], bit: i32) -> usize {
        fragments.partition_point(|f| bit > f.msb)
    }

    /// Replace the read `r` with the bits of the fragments it overlaps
    fn rewrite_read(&mut self, ast: &mut Ast, r: RdRef, fragments: &[Fragment]) {
        let flp = ast.fileline(r.exprp);
        let mut resultp: Option<NodeId> = None;
        let first = Self::fragment_index(fragments, r.lsb);
        for fragment in &fragments[first..] {
            if fragment.lsb > r.msb {
                break;
            }
            let part_lsb = r.lsb.max(fragment.lsb);
            let part_msb = r.msb.min(fragment.msb);
            let mut bitsp = ast.new_var_ref_vscp(flp, fragment.vscp, VAccess::READ);
            if part_lsb != fragment.lsb || part_msb != fragment.msb {
                bitsp = ast.new_sel_const(
                    &mut self.dt,
                    flp,
                    bitsp,
                    part_lsb - fragment.lsb,
                    part_msb - part_lsb + 1,
                    0,
                );
            }
            // Higher bits go to the left
            resultp = Some(match resultp {
                Some(rp) => ast.new_concat(&mut self.dt, flp, bitsp, rp),
                None => bitsp,
            });
        }
        let resultp = resultp.expect("Read overlaps no fragment");
        ast.replace_with(r.exprp, resultp);
        ast.push_deletep(r.exprp);
    }

    /// Can the bits of the RHS of an assignment to multiple fragments be selected directly for
    /// each fragment. It must be pure and cheap, and must not read a fragment being written,
    /// which it cannot, as it is wider than one fragment, and its reads were rewritten into
    /// fragments.
    fn is_selectable(ast: &Ast, mut nodep: NodeId) -> bool {
        if ast.kind(nodep) == NodeKind::Const {
            return true;
        }
        if ast.kind(nodep) == NodeKind::Sel {
            if ast.kind(ast.op2p(nodep).expect("Sel lsbp")) != NodeKind::Const {
                return false;
            }
            nodep = ast.op1p(nodep).expect("Sel fromp");
        }
        if ast.kind(nodep) != NodeKind::VarRef {
            return false;
        }
        let varp = ast.var_ref_data(nodep).varp.expect("VarRef without Var");
        let d = ast.var_data(varp);
        // Not a forced variable (trips several bugs in V3Force)
        if d.is_forceable || d.is_forced_by_code {
            return false;
        }
        // Not a SystemC variable, which can only be accessed whole, not selected from.
        !d.sc
    }

    /// Replace the write `r` with the fragments it covers
    fn rewrite_write(&mut self, ast: &mut Ast, scopep: NodeId, r: WrRef, fragments: &[Fragment]) {
        let flp = ast.fileline(r.exprp);
        let first = Self::fragment_index(fragments, r.lsb);
        let last = Self::fragment_index(fragments, r.msb);
        assert!(
            fragments[first].lsb == r.lsb,
            "Write not at fragment boundary"
        );
        // If one fragment, write it instead
        if first == last {
            let newp = ast.new_var_ref_vscp(flp, fragments[first].vscp, VAccess::WRITE);
            ast.replace_with(r.exprp, newp);
            ast.push_deletep(r.exprp);
            return;
        }
        // Otherwise it must be an assignment LHS: expand the assignment into
        // an assignment to each fragment
        let origp = r
            .assignp
            .expect("Multi-fragment write not an assignment LHS");
        let orig_rhs = ast.op1p(origp).expect("Assign rhsp");
        let mut rhsp = ast.unlink_fr_back_nolink(orig_rhs);
        // Unless its bits can be selected directly, assign the RHS to a temporary first, so it
        // is evaluated once, and reads the fragments before any of them is written
        if !Self::is_selectable(ast, rhsp) {
            self.stat_tmps += 1.0;
            let rdt = ast.dtype(rhsp).expect("RHS without dtype");
            let tmpp = self.tmps.make(ast, flp, scopep, rdt, "");
            let tmp_refp = ast.new_var_ref_vscp(flp, tmpp, VAccess::WRITE);
            let asgn = ast.new_node_assign(NodeKind::Assign, flp, tmp_refp, rhsp);
            ast.add_here_this_as_next(origp, asgn);
            rhsp = ast.new_var_ref_vscp(flp, tmpp, VAccess::READ);
        }
        // Assign each fragment its bits of the RHS
        let orig_kind = ast.kind(origp);
        let orig_fl = ast.fileline(origp);
        for fragment in &fragments[first..=last] {
            let lsb = fragment.lsb - r.lsb; // LSB of the fragment's bits in the RHS
            let width = fragment.msb - fragment.lsb + 1;
            let lhsp = ast.new_var_ref_vscp(flp, fragment.vscp, VAccess::WRITE);
            let rclone = ast.clone_tree(rhsp, false); // cloneTreePure(false)
            let selp = ast.new_sel_const(&mut self.dt, flp, rclone, lsb, width, 0);
            // cloneType
            let newp = ast.new_node_assign(orig_kind, orig_fl, lhsp, selp);
            ast.add_here_this_as_next(origp, newp);
        }
        ast.push_deletep(rhsp);
        let un = ast.unlink_fr_back_nolink(origp);
        ast.push_deletep(un);
    }

    /// The combinational AstActive of the scope, cached
    fn combo_active(&mut self, ast: &mut Ast, scopep: NodeId) -> NodeId {
        if let Some(&a) = self.scope_combo.get(&scopep) {
            return a;
        }
        let a = ast
            .scope_combo_activep(scopep, true)
            .expect("comboActivep(true)");
        self.scope_combo.insert(scopep, a);
        a
    }
}

impl Visitor for BitBlastVisitor<'_> {
    // VISITORS
    fn visit_node_d_type(&mut self, _ast: &mut Ast, _nodep: NodeId) {} // No references in data types
    fn visit_assign(&mut self, ast: &mut Ast, nodep: NodeId) {
        self.visit_assignment(ast, nodep);
    }
    fn visit_assign_w(&mut self, ast: &mut Ast, nodep: NodeId) {
        self.visit_assignment(ast, nodep);
    }
    fn visit_assign_dly(&mut self, ast: &mut Ast, nodep: NodeId) {
        self.visit_assignment(ast, nodep);
    }
    fn visit_sel(&mut self, ast: &mut Ast, nodep: NodeId) {
        let fromp = ast.op1p(nodep).expect("Sel fromp");
        let refp = (ast.kind(fromp) == NodeKind::VarRef).then_some(fromp);
        let varp = refp.and_then(|r| ast.var_ref_data(r).varp);
        let (Some(refp), Some(varp)) = (refp, varp) else {
            ast.iterate_children(self, nodep);
            return;
        };
        if !self.is_eligible(ast, varp) {
            ast.iterate_children(self, nodep);
            return;
        }
        // Must be constant and in range. V3Unknown only guards the LSB, so a select with
        // the LSB in range, but the MSB beyond the variable can reach here.
        let lsbp = ast.op2p(nodep).expect("Sel lsbp");
        let width_const = ast.sel_data(nodep).width_const;
        let vscp = ast
            .var_ref_data(refp)
            .var_scopep
            .expect("VarRef without VarScope");
        if ast.kind(lsbp) != NodeKind::Const || ast.const_i32(lsbp) + width_const > ast.width(varp)
        {
            self.block(ast, varp, vscp, refp);
            ast.accept(self, lsbp);
            return;
        }
        // Record partial access
        let lsb = ast.const_i32(lsbp);
        self.record(ast, nodep, refp, lsb, lsb + width_const - 1);
    }
    fn visit_var_ref(&mut self, ast: &mut Ast, nodep: NodeId) {
        // Record whole access
        let varp = ast.var_ref_data(nodep).varp.expect("VarRef without Var");
        let w = ast.width(varp);
        self.record(ast, nodep, nodep, 0, w - 1);
    }
    fn visit_member_sel(&mut self, ast: &mut Ast, nodep: NodeId) {
        ast.iterate_children(self, nodep);
        // The AstVarScope is not known, so all of them are blocked, by making it ineligible
        let Some(varp) = ast.member_sel_data(nodep).varp else {
            return;
        };
        if !self.is_eligible(ast, varp) {
            return;
        }
        self.var_user1.insert(varp, 2); // Mark not eligible
        self.warn_no_split(ast, varp, nodep, "it is referenced in an unsupported way");
    }
}

/// `V3BitBlast::bitBlastAll`
pub fn bitblast_all(ast: &mut Ast, netlist: NodeId, ctx: &mut Ctx) {
    let tt = ast
        .netlist_data(netlist)
        .type_tablep
        .expect("Netlist without TypeTable");
    let mut v = BitBlastVisitor {
        ctx,
        dt: DTypeTable::new(tt),
        var_user1: HashMap::new(),
        fragment_varps: HashMap::new(),
        vscp_infos: HashMap::new(),
        scope_combo: HashMap::new(),
        vscps: Vec::new(),
        assignp: None,
        tmps: SharedTmps::new("__VbitblastTmp", VVarType::MODULETEMP),
        split_warn_off: HashSet::new(),
        stat_split_attr: 0.0,
        stat_split_auto: 0.0,
        stat_fragments: 0.0,
        stat_tmps: 0.0,
    };
    // Record the references
    ast.accept(&mut v, netlist);

    // Decide which AstVarScopes are split, unless the variable became ineligible
    for vscp in v.vscps.clone() {
        let varp = ast.var_scope_data(vscp).varp.expect("VarScope without Var");
        if v.is_eligible(ast, varp) {
            v.decide(ast, vscp);
        }
    }

    // Rewrite the reads, then the writes, which might move the reads in their RHS
    for &vscp in &v.vscps.clone() {
        let info = &v.vscp_infos[&vscp];
        if info.fragments.is_empty() {
            continue;
        }
        let (rds, frags) = (info.rd_refs.clone(), info.fragments.clone());
        for r in rds {
            v.rewrite_read(ast, r, &frags);
        }
    }
    for &vscp in &v.vscps.clone() {
        let info = &v.vscp_infos[&vscp];
        if info.fragments.is_empty() {
            continue;
        }
        let (wrs, frags) = (info.wr_refs.clone(), info.fragments.clone());
        let scopep = ast
            .var_scope_data(vscp)
            .scopep
            .expect("VarScope without Scope");
        for r in wrs {
            v.rewrite_write(ast, scopep, r, &frags);
        }
    }

    // Drive variables that must be kept from their fragments
    for &vscp in &v.vscps.clone() {
        let info = &v.vscp_infos[&vscp];
        if info.fragments.is_empty() {
            continue;
        }
        let varp = ast.var_scope_data(vscp).varp.expect("VarScope without Var");
        if !(ast.var_data(varp).trace && ast.var_scope_data(vscp).trace) {
            continue;
        }
        let frags = info.fragments.clone();
        let scopep = ast
            .var_scope_data(vscp)
            .scopep
            .expect("VarScope without Scope");
        let activep = v.combo_active(ast, scopep);
        let flp = ast.fileline(vscp);
        for fragment in frags {
            let lhs_refp = ast.new_var_ref_vscp(flp, vscp, VAccess::WRITE);
            let width = fragment.msb - fragment.lsb + 1;
            let lhsp = ast.new_sel_const(&mut v.dt, flp, lhs_refp, fragment.lsb, width, 0);
            let rhsp = ast.new_var_ref_vscp(flp, fragment.vscp, VAccess::READ);
            let asgn = ast.new_node_assign(NodeKind::AssignW, flp, lhsp, rhsp);
            let always = ast.new_always_assignw(asgn);
            ast.add_op2p(activep, always); // addStmtsp
        }
    }

    let st = &mut v.ctx.diag.stats;
    st.add(
        "Optimizations, Bitblast, variables split due to attribute",
        v.stat_split_attr,
    );
    st.add(
        "Optimizations, Bitblast, variables split automatically",
        v.stat_split_auto,
    );
    st.add(
        "Optimizations, Bitblast, fragments created",
        v.stat_fragments,
    );
    st.add(
        "Optimizations, Bitblast, assignments through temporary",
        v.stat_tmps,
    );
    ast.do_deletes(); // ~BitBlastVisitor (VNDeleter)
}
