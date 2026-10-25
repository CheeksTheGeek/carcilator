// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! The hand-written `visit(...)` overrides of `ConstVisitor` (V3Const.cpp:2960-4311), as
//! inherent `v_*` methods.  `visitor.rs` forwards the `carc_ast::Visitor` entry points here.

use std::cmp::Ordering;

use carc_ast::{
    Ast, NodeId, NodeKind as K, VBranchPred, VDisplayType, VEdgeType, VVarType,
};
use carc_number::VFormatAttr;
use carc_util::Code;
use carc_util::Severity;

use super::astx as ax;
use super::purity::is_pure;
use super::ConstVisitor;

/// Stand-in for `V3Hasher::uncachedHash(nodep).toString()`: V3Hasher is not ported, so the
/// hash is a structural FNV-1a over node kinds, constants and names.  Only used to make
/// temporary names unique, so the digits differ from Verilator's.
pub(super) fn uncached_hash(ast: &Ast, nodep: NodeId) -> String {
    fn mix(h: &mut u32, v: u32) {
        *h ^= v;
        *h = h.wrapping_mul(0x0100_0193);
    }
    fn walk(ast: &Ast, id: NodeId, h: &mut u32) {
        mix(h, ast.kind(id) as u32);
        match ast.kind(id) {
            K::Const => {
                for b in ast.const_data(id).num.ascii().bytes() {
                    mix(h, u32::from(b));
                }
            }
            K::VarRef => {
                for b in ast.var_ref_data(id).name.bytes() {
                    mix(h, u32::from(b));
                }
            }
            _ => {}
        }
        mix(h, ax::width(ast, id) as u32);
        for n in 1..=4 {
            if let Some(c) = ast.op(id, n) {
                let mut cur = Some(c);
                while let Some(x) = cur {
                    walk(ast, x, h);
                    cur = ast.next(x);
                }
            }
        }
    }
    let mut h = 0x811c_9dc5u32;
    walk(ast, nodep, &mut h);
    format!("{h:08x}")
}

fn is_param(ast: &Ast, varp: NodeId) -> bool {
    let t = ast.var_data(varp).var_type;
    t == VVarType::GPARAM || t == VVarType::LPARAM
}

/// `VBranchPred::invert()`
fn invert_branch_pred(p: VBranchPred) -> VBranchPred {
    if p == VBranchPred::LIKELY {
        VBranchPred::UNLIKELY
    } else if p == VBranchPred::UNLIKELY {
        VBranchPred::LIKELY
    } else {
        p
    }
}

/// `VEdgeType::clockedStmt()`
fn edge_clocked(e: VEdgeType) -> bool {
    e.0 <= 6
}

/// `VEdgeType::invert()`
fn edge_invert(e: VEdgeType) -> VEdgeType {
    match e.0 {
        2 => VEdgeType(3),
        3 => VEdgeType(2),
        _ => e,
    }
}

const ET_CHANGED: VEdgeType = VEdgeType(0);
const ET_BOTHEDGE: VEdgeType = VEdgeType(1);
const ET_POSEDGE: VEdgeType = VEdgeType(2);
const ET_NEGEDGE: VEdgeType = VEdgeType(3);
const ET_COMBO: VEdgeType = VEdgeType(7);
const ET_INITIAL: VEdgeType = VEdgeType(11);
const ET_NEVER: VEdgeType = VEdgeType(13);

/// `AstBasicDType::isZeroInit()` (V3AstAttr.h:672)
fn keyword_is_zero_init(k: carc_ast::VBasicDTypeKwd) -> bool {
    use carc_ast::VBasicDTypeKwd as W;
    [
        W::BIT,
        W::BYTE,
        W::CHANDLE,
        W::NULLTYPE,
        W::EVENT,
        W::INT,
        W::LONGINT,
        W::SHORTINT,
        W::STRING,
        W::DOUBLE,
    ]
    .contains(&k)
}

/// A string as bytes of `std::string` (Latin-1 round trip of what the number code returns).
fn bytes_to_string(b: &[u8]) -> String {
    match std::str::from_utf8(b) {
        Ok(s) => s.to_string(),
        Err(_) => b.iter().map(|&c| char::from(c)).collect(),
    }
}

/// Map the AST payload (`VL_VFORMATATTR_*` character codes) onto the number-library enum.
/// Returns `None` for the enum attributes, which have no representation there.
fn format_attr_of(raw: u32) -> Option<VFormatAttr> {
    match raw as u8 {
        b'~' => Some(VFormatAttr::Signed),
        b'!' => Some(VFormatAttr::Complex),
        b'D' => Some(VFormatAttr::Double),
        b'S' => Some(VFormatAttr::String),
        b'E' | b'F' => None,
        _ => Some(VFormatAttr::Unsigned),
    }
}

impl ConstVisitor<'_> {
    // ---- structure -----------------------------------------------------------------------

    pub(super) fn v_netlist(&mut self, ast: &mut Ast, nodep: NodeId) {
        // Iterate modules backwards, in bottom-up order.  That's faster
        self.iterate_children_backwards(ast, nodep);
    }

    pub(super) fn v_node_module(&mut self, ast: &mut Ast, nodep: NodeId) {
        let old = self.modp;
        self.modp = Some(nodep);
        self.concswap_mult.clear();
        self.iterate_children(ast, nodep);
        self.modp = old;
    }

    pub(super) fn v_c_func(&mut self, ast: &mut Ast, nodep: NodeId) {
        // No ASSIGNW removals under funcs, we've long eliminated INITIALs
        let old = self.wremove;
        self.wremove = false;
        self.iterate_children(ast, nodep);
        self.wremove = old;
    }

    pub(super) fn v_c_local_scope(&mut self, ast: &mut Ast, nodep: NodeId) {
        self.iterate_children(ast, nodep);
        if ax::opt(ast, nodep, "stmtsp").is_none() {
            let n = ast.unlink_fr_back_nolink(nodep);
            ast.push_deletep(n);
        }
    }

    pub(super) fn v_scope(&mut self, ast: &mut Ast, nodep: NodeId) {
        // No ASSIGNW removals under scope, we've long eliminated INITIALs
        let (old_w, old_s) = (self.wremove, self.scopep);
        self.wremove = false;
        self.scopep = Some(nodep);
        self.iterate_children(ast, nodep);
        self.wremove = old_w;
        self.scopep = old_s;
    }

    pub(super) fn v_cell(&mut self, ast: &mut Ast, nodep: NodeId) {
        if self.params {
            let p = ax::opt(ast, nodep, "paramsp");
            self.iterate_and_next_null(ast, p);
        } else {
            self.iterate_children(ast, nodep);
        }
    }

    pub(super) fn v_iterate_children_only(&mut self, ast: &mut Ast, nodep: NodeId) {
        self.iterate_children(ast, nodep);
    }

    pub(super) fn v_noop(&mut self, _ast: &mut Ast, _nodep: NodeId) {}

    /// `visit(AstMatchMasked*)` (V3Const.cpp:3146).  The table fold
    /// (`AstMatchMasked::fold`) is not ported, so the node is never replaced.
    pub(super) fn v_match_masked(&mut self, ast: &mut Ast, nodep: NodeId) {
        // Do not iterate the tables, they must be constant pool entries
        let l = ax::lhsp(ast, nodep);
        self.iterate(ast, l);
    }

    pub(super) fn v_attr_of(&mut self, ast: &mut Ast, nodep: NodeId) {
        let old = self.attrp;
        self.attrp = Some(nodep);
        self.iterate_children(ast, nodep);
        self.attrp = old;
    }

    // ---- selects -------------------------------------------------------------------------

    pub(super) fn v_array_sel(&mut self, ast: &mut Ast, nodep: NodeId) {
        let bitp = ax::opt(ast, nodep, "bitp");
        self.iterate_and_next_null(ast, bitp);
        // Revalidate: iterating may have replaced the child
        let bitp = ax::opt(ast, nodep, "bitp");
        let fromp = ax::fromp(ast, nodep);
        if bitp.is_some_and(|b| ax::is_const(ast, b))
            && ast.kind(fromp) == K::VarRef
            // Need to make sure it's an array object so don't mis-allow a constant (bug509.)
            && ax::varref_varp(ast, fromp).is_some_and(|v| {
                ax::opt(ast, v, "valuep").is_some_and(|vp| ast.kind(vp) == K::ConsArray)
            })
        {
            self.selp = Some(nodep); // Ask visit(AstVarRef) to replace varref with const
        }
        let fromp = ax::fromp(ast, nodep);
        self.iterate_and_next_null(ast, Some(fromp));
        let fromp = ax::fromp(ast, nodep);
        let bitp = ax::opt(ast, nodep, "bitp");
        if ax::is_const(ast, fromp) {
            // It did.
            if self.selp.is_none() {
                self.v3error(ast, nodep, "Illegal assignment of constant to unpacked array");
            } else {
                let f = ast.unlink_fr_back_nolink(fromp);
                ast.replace_with_keep_dtype(nodep, f);
                ast.push_deletep(nodep);
            }
        } else if bitp.is_some_and(|b| ax::is_const(ast, b)) && ast.kind(fromp) == K::ConsArray {
            // Handle ARRAYSEL directly on ConsArray (not through VarRef)
            let bit = ax::const_to_uint(ast, bitp.unwrap());
            let itemp = cons_array_value(ast, fromp, u64::from(bit));
            if let Some(it) = itemp.filter(|i| ax::is_const(ast, *i)) {
                let num = ast.const_data(it).num.clone();
                self.replace_num_v(ast, nodep, &num);
            } else if let (true, Some(it)) = (self.params, itemp) {
                // An aggregate element, e.g. a structure in an array parameter
                let c = ast.clone_tree(it, false);
                ast.replace_with_keep_dtype(nodep, c);
                ast.push_deletep(nodep);
            }
        }
        self.selp = None;
    }

    pub(super) fn v_slice_sel(&mut self, ast: &mut Ast, nodep: NodeId) {
        // First constify or width any child nodes
        self.iterate_children(ast, nodep);
        if !self.required {
            return; // Do nothing unless we are in parameter mode
        }
        // Fallback to simulation
        self.replace_with_simulation(ast, nodep);
    }

    pub(super) fn v_struct_sel(&mut self, ast: &mut Ast, nodep: NodeId) {
        self.iterate_children(ast, nodep);
        let fromp = ax::fromp(ast, nodep);
        if ast.kind(fromp) == K::ConsStruct {
            let name = ast.struct_sel_data(nodep).name.clone();
            let valuep = cons_struct_member_value(ast, fromp, &name);
            if ax::is_const(ast, valuep) {
                let num = ast.const_data(valuep).num.clone();
                self.replace_num_v(ast, nodep, &num);
            } else {
                let c = ast.clone_tree(valuep, false);
                ast.replace_with(nodep, c);
                ast.push_deletep(nodep);
            }
        }
    }

    pub(super) fn v_c_await(&mut self, ast: &mut Ast, nodep: NodeId) {
        self.has_jump_delay = true;
        self.iterate_children(ast, nodep);
    }

    // ---- references ----------------------------------------------------------------------

    pub(super) fn v_node_var_ref(&mut self, ast: &mut Ast, nodep: NodeId) {
        self.iterate_children(ast, nodep);
        let varp = ax::varref_varp(ast, nodep).expect("Not linked");
        let mut did = false;
        let value0 = ax::opt(ast, varp, "valuep");
        if self.do_v
            && (!ast.var_data(varp).const_pool_entry || self.selp.is_some())
            && value0.is_some()
            && self.attrp.is_none()
        {
            self.iterate_and_next_null(ast, value0); // May change varp->valuep()
            let valuep = ax::opt(ast, varp, "valuep");
            // The selected element, when under a constant select of an array
            let consp = valuep.filter(|v| ast.kind(*v) == K::ConsArray);
            let sel_item = match (self.selp, consp) {
                (Some(s), Some(c)) => {
                    let bit = sel_bit_const(ast, s);
                    cons_array_value(ast, c, bit)
                }
                _ => None,
            };
            let readonly = (ax::varref_access(ast, nodep) == carc_ast::VAccess::READ);
            if let (true, Some(valuep)) = (readonly, valuep) {
                let isconst = ast.var_data(varp).is_const;
                if (!self.params && self.do_n_const && self.ctx.opts.fopt("const") && isconst)
                    || is_param(ast, varp)
                {
                    if ax::is_const(ast, valuep) {
                        // origParamName is not representable on the number type
                        let num = ast.const_data(valuep).num.clone();
                        self.replace_num_v(ast, nodep, &num);
                        did = true;
                    } else if let Some(it) = sel_item.filter(|i| ax::is_const(ast, *i)) {
                        let num = ast.const_data(it).num.clone();
                        self.replace_num_v(ast, nodep, &num);
                        did = true;
                    } else if self.params && consp.is_some() {
                        // Allow parameters to pass arrays
                        let c = ast.clone_tree(valuep, false);
                        ast.replace_with_keep_dtype(nodep, c);
                        ast.push_deletep(nodep);
                        did = true;
                    } else if self.params && ast.kind(valuep) == K::ConsStruct {
                        let c = ast.clone_tree(valuep, false);
                        ast.replace_with_keep_dtype(nodep, c);
                        ast.push_deletep(nodep);
                        did = true;
                    } else if is_param(ast, varp) && ast.kind(valuep) == K::Unbounded {
                        let c = ast.clone_tree(valuep, false);
                        ast.replace_with_keep_dtype(nodep, c);
                        ast.push_deletep(nodep);
                        did = true;
                    }
                }
            }
        }
        if !did && self.required {
            let msg = format!(
                "Expecting expression to be constant, but variable isn't const: '{}'",
                ast.var_data(varp).name
            );
            self.v3error(ast, nodep, &msg);
        }
    }

    pub(super) fn v_expr_stmt(&mut self, ast: &mut Ast, nodep: NodeId) {
        if self.required {
            self.v3error(ast, nodep, "Expecting constant expression, but it has side effects");
            return;
        }
        self.iterate_children(ast, nodep);
        let stmtsp = ax::opt(ast, nodep, "stmtsp");
        if stmtsp.and_then(|s| self.after_commentp(ast, s)).is_none() {
            self.delete_var_scopes_under(ast, stmtsp);
            let res = ax::req(ast, nodep, "resultp");
            let res = ast.unlink_fr_back_nolink(res);
            ast.replace_with(nodep, res);
            ast.push_deletep(nodep);
            // Removing the ExprStmt might have made something impure above now pure
        }
    }

    pub(super) fn v_enum_item_ref(&mut self, ast: &mut Ast, nodep: NodeId) {
        self.iterate_children(ast, nodep);
        let itemp = ast.enum_item_ref_data(nodep).itemp.expect("Not linked");
        let mut did = false;
        if let Some(value) = ax::opt(ast, itemp, "valuep") {
            if self.recursing_enum_items.contains(&itemp) {
                let msg = format!(
                    "Recursive enum value: '{}'",
                    enum_item_name(ast, itemp)
                );
                self.v3error(ast, nodep, &msg);
            } else {
                self.recursing_enum_items.insert(itemp);
                self.iterate_and_next_null(ast, Some(value));
                self.recursing_enum_items.remove(&itemp);
            }
            if let Some(v) = ax::opt(ast, itemp, "valuep").filter(|v| ax::is_const(ast, *v)) {
                let num = ast.const_data(v).num.clone();
                self.replace_num_v(ast, nodep, &num);
                did = true;
            }
        }
        if !did && self.required {
            let msg = format!(
                "Expecting expression to be constant, but enum value isn't const: '{}'",
                enum_item_name(ast, itemp)
            );
            self.v3error(ast, nodep, &msg);
        }
    }

    // ---- sensitivity ---------------------------------------------------------------------

    fn only_sen_item_in_sen_tree(&self, ast: &Ast, nodep: NodeId) -> bool {
        // Only one if it's not in a list
        ast.next(nodep).is_none()
            && ast.back(nodep).is_some_and(|b| ast.next(b) != Some(nodep))
    }

    fn new_sen_item(&self, ast: &mut Ast, fl: carc_util::FileLineId, e: VEdgeType) -> NodeId {
        let id = ast.new_node(K::SenItem, fl);
        ast.sen_item_data_mut(id).edge_type = e;
        id
    }

    pub(super) fn v_sen_item(&mut self, ast: &mut Ast, nodep: NodeId) {
        self.iterate_children(ast, nodep);
        let sensp = ax::opt(ast, nodep, "sensp");
        let is_param_ref = sensp.is_some_and(|s| {
            ast.kind(s) == K::VarRef
                && ax::varref_varp(ast, s).is_some_and(|v| is_param(ast, v))
        });
        if self.do_n_const
            && self.ctx.opts.timing != Some(true) // If --timing, V3Sched would turn this into an infinite loop. See #5080
            && sensp.is_some_and(|s| {
                ast.kind(s) == K::Const || ast.kind(s) == K::EnumItemRef
            })
            || (self.do_n_const && self.ctx.opts.timing != Some(true) && is_param_ref)
        {
            let fl = ast.fileline(nodep);
            let et = ast.sen_item_data(nodep).edge_type;
            // Constants in sensitivity lists may be removed (we'll simplify later)
            if edge_clocked(et) {
                // A constant can never get a pos/negedge
                if self.only_sen_item_in_sen_tree(ast, nodep) {
                    let newp = if et == ET_CHANGED {
                        // TODO: This really is dodgy, as strictly compliant simulators will not
                        //       execute this block, but but t_func_check relies on it
                        self.new_sen_item(ast, fl, ET_INITIAL)
                    } else {
                        self.new_sen_item(ast, fl, ET_NEVER)
                    };
                    ast.replace_with(nodep, newp);
                    ast.push_deletep(nodep);
                } else {
                    let n = ast.unlink_fr_back_nolink(nodep);
                    ast.push_deletep(n);
                }
            } else {
                // Otherwise it may compute a result that needs to settle out
                let newp = self.new_sen_item(ast, fl, ET_COMBO);
                ast.replace_with(nodep, newp);
                ast.push_deletep(nodep);
            }
        } else if self.do_n_const && sensp.is_some_and(|s| ast.kind(s) == K::Not) {
            // V3Gate may propagate NOTs into clocks... Just deal with it
            let sensp = sensp.unwrap();
            let mut last = sensp;
            let mut invert = false;
            while ast.kind(last) == K::Not {
                last = ax::lhsp(ast, last);
                invert = !invert;
            }
            if invert {
                let et = ast.sen_item_data(nodep).edge_type;
                ast.sen_item_data_mut(nodep).edge_type = edge_invert(et);
            }
            let l = ast.unlink_fr_back_nolink(last);
            ast.replace_with(sensp, l);
            ast.push_deletep(sensp);
        }
    }

    /// `SenItemCmp::cmp` (V3Const.cpp:3540)
    fn sen_cmp(&self, ast: &Ast, ap: NodeId, bp: NodeId) -> i32 {
        let (at, bt) = (ast.kind(ap) as i32, ast.kind(bp) as i32);
        if at != bt {
            return bt - at;
        }
        let ord = |o: Ordering| match o {
            Ordering::Less => -1,
            Ordering::Equal => 0,
            Ordering::Greater => 1,
        };
        match ast.kind(ap) {
            K::VarRef => {
                let (a, b) = (ast.var_ref_data(ap), ast.var_ref_data(bp));
                // Looks visually better if we keep sorted by name
                let c = ord(a.name.cmp(&b.name));
                if c != 0 {
                    return c;
                }
                // But might be same name with different scopes
                let c = ord(a.var_scopep.cmp(&b.var_scopep));
                if c != 0 {
                    return c;
                }
                // Or rarely, different data types
                ord(ast.dtype(ap).cmp(&ast.dtype(bp)))
            }
            K::Const => {
                let (a, b) = (&ast.const_data(ap).num, &ast.const_data(bp).num);
                if a.is_lt_xz(b) {
                    -1
                } else if b.is_lt_xz(a) {
                    1
                } else {
                    0
                }
            }
            k if k.is_group(carc_ast::Group::NodeBiop) => {
                // Compare RHSs first, as LHS might be const
                let c = self.sen_cmp(ast, ax::rhsp(ast, ap), ax::rhsp(ast, bp));
                if c != 0 {
                    return c;
                }
                self.sen_cmp(ast, ax::lhsp(ast, ap), ax::lhsp(ast, bp))
            }
            K::CMethodHard => {
                let (a, b) = (
                    ast.c_method_hard_data(ap).method.0,
                    ast.c_method_hard_data(bp).method.0,
                );
                if a != b {
                    return if a < b { -1 } else { 1 };
                }
                let c = self.sen_cmp(ast, ax::fromp(ast, ap), ax::fromp(ast, bp));
                if c != 0 {
                    return c;
                }
                let (mut a, mut b) = (ax::opt(ast, ap, "pinsp"), ax::opt(ast, bp, "pinsp"));
                while let (Some(x), Some(y)) = (a, b) {
                    let c = self.sen_cmp(ast, x, y);
                    if c != 0 {
                        return c;
                    }
                    a = ast.next(x);
                    b = ast.next(y);
                }
                if a.is_some() {
                    -1
                } else if b.is_some() {
                    1
                } else {
                    0
                }
            }
            _ => 0,
        }
    }

    /// `SenItemCmp::operator()`: strict-weak "less"
    fn sen_item_less(&self, ast: &Ast, l: NodeId, r: NodeId) -> bool {
        let (ls, rs) = (ax::opt(ast, l, "sensp"), ax::opt(ast, r, "sensp"));
        match (ls, rs) {
            (Some(a), Some(b)) => {
                // If both terms have sensitivity expressions, recursively compare them
                let c = self.sen_cmp(ast, a, b);
                if c != 0 {
                    return c < 0;
                }
            }
            (Some(_), None) | (None, Some(_)) => {
                // Terms with sensitivity expressions come after those without
                return rs.is_some();
            }
            (None, None) => {}
        }
        // Finally sort by edge, AFTER variable, as we want multiple edges for same var
        // adjacent. note the SenTree optimizer requires this order (more general first,
        // less general last)
        ast.sen_item_data(l).edge_type < ast.sen_item_data(r).edge_type
    }

    pub(super) fn v_sen_tree(&mut self, ast: &mut Ast, nodep: NodeId) {
        self.iterate_children(ast, nodep);
        if !self.do_expensive {
            return;
        }
        // Pass 1: Sort the sensitivity items so "posedge a or b" and "posedge b or a" and
        // similar, optimizable expressions end up next to each other.
        let mut senp = ax::opt(ast, nodep, "sensesp");
        while let Some(s) = senp {
            let nextp = ast.next(s);
            if let Some(n) = nextp {
                if !self.sen_item_less(ast, s, n) {
                    // Something's out of order, sort it
                    let mut vec = Vec::new();
                    let mut cur = ax::opt(ast, nodep, "sensesp");
                    while let Some(c) = cur {
                        vec.push(c);
                        cur = ast.next(c);
                    }
                    let this: &Self = self;
                    vec.sort_by(|&a, &b| {
                        if this.sen_item_less(ast, a, b) {
                            Ordering::Less
                        } else if this.sen_item_less(ast, b, a) {
                            Ordering::Greater
                        } else {
                            Ordering::Equal
                        }
                    });
                    for &ip in &vec {
                        ast.unlink_fr_back_nolink(ip);
                    }
                    let slot = ax::op_slot(K::SenTree, "sensesp");
                    for &ip in &vec {
                        ast.add_op(nodep, slot, ip);
                    }
                    break;
                }
            }
            senp = nextp;
        }
        // Pass 2, remove duplicates and simplify adjacent terms if possible
        let mut senp = ax::opt(ast, nodep, "sensesp");
        while let Some(s) = senp {
            let Some(nextp) = ast.next(s) else { break };
            let (l_item, r_item) = (s, nextp);
            let mut following = Some(nextp);
            let (l_sen, r_sen) = (ax::opt(ast, l_item, "sensp"), ax::opt(ast, r_item, "sensp"));
            if let (Some(ls), Some(rs)) = (l_sen, r_sen) {
                if ax::same_gate_tree(ast, ls, rs) {
                    // POSEDGE or NEGEDGE -> BOTHEDGE. (We've sorted POSEDGE, before NEGEDGE,
                    // so we do not need to test for the opposite orders.)
                    if ast.sen_item_data(l_item).edge_type == ET_POSEDGE
                        && ast.sen_item_data(r_item).edge_type == ET_NEGEDGE
                    {
                        // Make both terms BOTHEDGE, the second will be removed below
                        ast.sen_item_data_mut(l_item).edge_type = ET_BOTHEDGE;
                        ast.sen_item_data_mut(r_item).edge_type = ET_BOTHEDGE;
                    }
                    // Remove identical expressions
                    if ast.sen_item_data(l_item).edge_type == ast.sen_item_data(r_item).edge_type
                    {
                        let n = ast.unlink_fr_back_nolink(r_item);
                        ast.push_deletep(n);
                        following = Some(l_item);
                    }
                }
            }
            senp = following;
        }
    }

    // ---- assignments ---------------------------------------------------------------------

    pub(super) fn v_node_assign(&mut self, ast: &mut Ast, nodep: NodeId) {
        self.iterate_children(ast, nodep);
        if ax::opt(ast, nodep, "timingControlp").is_some() {
            self.has_jump_delay = true;
        }
        if self.do_n_const && self.replace_node_assign(ast, nodep) {}
    }

    pub(super) fn v_assign_w(&mut self, ast: &mut Ast, nodep: NodeId) {
        self.iterate_children(ast, nodep);
        if self.do_n_const && self.replace_node_assign(ast, nodep) {
            return;
        }
        // Process containing this AssignW as single body statement
        let Some(procp) = ast.back(nodep).filter(|b| ast.kind(*b) == K::Always) else {
            return;
        };
        if ax::opt(ast, procp, "stmtsp") != Some(nodep) || ast.next(nodep).is_some() {
            return;
        }
        // Not VarXRef, as different refs may set different values to each hierarchy
        let lhsp = ax::lhsp(ast, nodep);
        let rhsp = ax::rhsp(ast, nodep);
        let varrefp = (ast.kind(lhsp) == K::VarRef).then_some(lhsp);
        if self.wremove
            && !self.params
            && self.do_n_const
            && self.modp.is_some()
            && ax::is_const(ast, rhsp)
            && !ast.const_data(rhsp).num.is_four_state()
        {
            let Some(varrefp) = varrefp else { return };
            let varp = ax::varref_varp(ast, varrefp).expect("Unlinked VarRef");
            let vd = ast.var_data(varp);
            if !vd.has_strength_assignment // Strengths are resolved in V3Tristate
                && ax::opt(ast, varp, "valuep").is_none() // Not already constified
                && ast.var_ref_data(varrefp).var_scopep.is_none() // Not scoped
                && !(vd.is_forceable || vd.is_forced_by_code) // Not forced
            {
                // ASSIGNW (VARREF, const) -> INITIAL ( ASSIGN (VARREF, const) )
                // Make a initial assignment
                let exprp = ast.unlink_fr_back_nolink(rhsp);
                ast.unlink_fr_back_nolink(varrefp);
                let flp = ast.fileline(nodep);
                let asn = ast.new_node(K::Assign, flp);
                ast.set_op(asn, ax::op_slot(K::Assign, "rhsp"), exprp);
                ast.set_op(asn, ax::op_slot(K::Assign, "lhsp"), varrefp);
                ast.dtype_from(asn, varrefp);
                let newinit = ast.new_node(K::Initial, flp);
                ast.set_op(newinit, ax::op_slot(K::Initial, "stmtsp"), asn);
                ast.replace_with(procp, newinit);
                ast.push_deletep(procp);
                // Set the initial value right in the variable so we can constant propagate
                let initvaluep = ast.clone_tree(exprp, false);
                ast.var_data_mut(varp).is_const = true;
                ast.set_op(varp, ax::op_slot(K::Var, "valuep"), initvaluep);
            }
        }
    }

    pub(super) fn v_c_reset(&mut self, ast: &mut Ast, nodep: NodeId) {
        self.iterate_children(ast, nodep);
        if !self.do_n_const {
            return;
        }
        let Some(dt) = ast.dtype(nodep) else { return };
        let skip = ax::skip_refp(ast, dt);
        if ast.kind(skip) != K::BasicDType {
            return;
        }
        if !keyword_is_zero_init(ast.basic_d_type_data(skip).keyword) {
            return;
        }
        let fl = ast.fileline(nodep);
        let newp = self.mk.const_dtyped(ast, fl, skip);
        ast.replace_with(nodep, newp);
        ast.push_deletep(nodep);
    }

    /// `visit(AstCvtUnpackToUnpack*)` (V3Const.cpp:3729): the ConsArray fold needs the
    /// unpacked-array dtype helpers (`isReverseOf`, `elementsConst`), which carc-ast does
    /// not expose; only the children are visited.
    pub(super) fn v_cvt_unpack_to_unpack(&mut self, ast: &mut Ast, nodep: NodeId) {
        self.iterate_children(ast, nodep);
    }

    /// `visit(AstCvtArrayToArray*)` (V3Const.cpp:3762): the stream-fold needs queue dtypes
    /// that carc-ast does not expose; only the children are visited.
    pub(super) fn v_cvt_array_to_array(&mut self, ast: &mut Ast, nodep: NodeId) {
        self.iterate_children(ast, nodep);
    }

    pub(super) fn v_release(&mut self, ast: &mut Ast, nodep: NodeId) {
        let lhsp = ax::lhsp(ast, nodep);
        if ast.kind(lhsp) == K::Concat {
            let flp = ast.fileline(nodep);
            let l = ast.unlink_fr_back_nolink(ax::lhsp(ast, lhsp));
            let r = ast.unlink_fr_back_nolink(ax::rhsp(ast, lhsp));
            let new_l = ast.new_node(K::Release, flp);
            ast.set_op(new_l, ax::op_slot(K::Release, "lhsp"), l);
            let new_r = ast.new_node(K::Release, flp);
            ast.set_op(new_r, ax::op_slot(K::Release, "lhsp"), r);
            ast.replace_with(nodep, new_l);
            ast.add_next_here(new_l, new_r);
            ast.push_deletep(nodep);
            self.v_release(ast, new_l);
            self.v_release(ast, new_r);
        }
    }

    // ---- if ------------------------------------------------------------------------------

    /// `deleteVarScopesUnder` (V3Const.cpp:986)
    pub(super) fn delete_var_scopes_under(&mut self, ast: &mut Ast, subtreep: Option<NodeId>) {
        let Some(subtreep) = subtreep else { return };
        let Some(scopep) = self.scopep else { return };
        let mut varps = std::collections::HashSet::new();
        // foreachAndNext
        let mut stack = vec![subtreep];
        while let Some(n) = stack.pop() {
            if ast.kind(n) == K::Var {
                varps.insert(n);
            }
            for i in 1..=4 {
                if let Some(c) = ast.op(n, i) {
                    stack.push(c);
                }
            }
            if let Some(x) = ast.next(n) {
                stack.push(x);
            }
        }
        if varps.is_empty() {
            return;
        }
        let mut cur = ax::opt(ast, scopep, "varsp");
        while let Some(vscp) = cur {
            let nextp = ast.next(vscp);
            if ast.var_scope_data(vscp).varp.is_some_and(|v| varps.contains(&v)) {
                let n = ast.unlink_fr_back_nolink(vscp);
                ast.push_deletep(n);
            }
            cur = nextp;
        }
    }

    fn is_pure_and_next(&self, ast: &Ast, first: Option<NodeId>) -> bool {
        let mut cur = first;
        while let Some(c) = cur {
            if !is_pure(ast, c) {
                return false;
            }
            cur = ast.next(c);
        }
        true
    }

    pub(super) fn v_node_if(&mut self, ast: &mut Ast, nodep: NodeId) {
        self.iterate_children(ast, nodep);
        if !self.do_n_const {
            return;
        }
        let condp = ax::condp(ast, nodep);
        let thensp = ax::opt(ast, nodep, "thensp");
        let elsesp = ax::opt(ast, nodep, "elsesp");
        if ax::is_const(ast, condp) {
            let (keepp, delp);
            if ax::is_zero(ast, condp) {
                keepp = elsesp;
                delp = thensp;
            } else if !self.do_v || ax::is_neq_zero(ast, condp) {
                // Might be X in Verilog
                keepp = thensp;
                delp = elsesp;
            } else {
                return; // IF condition is X, retaining
            }
            if !self.can_delete_statements() {
                return; // IF retained until statics lifted
            }
            // If we delete a branch that contains variable declarations, also delete the
            // corresponding varscopes so we don't leave dangling AstVarScope::m_varp pointers.
            self.delete_var_scopes_under(ast, delp);
            if let Some(k) = keepp {
                let k = ast.unlink_fr_back_with_next(k);
                ast.replace_with(nodep, k);
            } else {
                ast.unlink_fr_back_nolink(nodep);
                self.delete_var_scopes_under(ast, ax::opt(ast, nodep, "thensp"));
                self.delete_var_scopes_under(ast, ax::opt(ast, nodep, "elsesp"));
            }
            ast.push_deletep(nodep);
            // Removed branch could contain only impurity within a function and the
            // function could be purified (the purity cache is not stored)
        } else if thensp.and_then(|t| self.after_commentp(ast, t)).is_none()
            && elsesp.and_then(|t| self.after_commentp(ast, t)).is_none()
        {
            if !is_pure(ast, condp) {
                // Condition has side effect - leave, but don't need return value
                // (IGNOREDRETURN warnOff on the FileLine is not ported: no per-FileLine
                // warning state in carc-util)
                let fl = ast.fileline(nodep);
                let c = ast.unlink_fr_back_nolink(condp);
                let newp = ast.new_node(K::StmtExpr, fl);
                ast.set_op(newp, ax::op_slot(K::StmtExpr, "exprp"), c);
                ast.replace_with(nodep, newp);
                ast.push_deletep(nodep);
            } else {
                // Empty block, remove it
                let n = ast.unlink_fr_back_nolink(nodep);
                ast.push_deletep(n);
            }
        } else if thensp.and_then(|t| self.after_commentp(ast, t)).is_none() {
            // IF({x}) nullptr {...} => IF(NOT{x}})
            let condp = ast.unlink_fr_back_with_next(condp);
            let elsesp = ast.unlink_fr_back_with_next(elsesp.expect("else branch"));
            if let Some(t) = ax::opt(ast, nodep, "thensp") {
                // Must have been comment
                let t = ast.unlink_fr_back_with_next(t);
                ast.push_deletep(t);
            }
            let fl = ast.fileline(condp);
            // LogNot, as C++ optimization also possible
            let ln = self.mk.expr(ast, K::LogNot, fl, &[condp]);
            ast.set_op(nodep, ax::op_slot(ast.kind(nodep), "condp"), ln);
            ast.add_op(nodep, ax::op_slot(ast.kind(nodep), "thensp"), elsesp);
            let bp = ast.if_data(nodep).branch_pred;
            ast.if_data_mut(nodep).branch_pred = invert_branch_pred(bp);
        } else if ((ast.kind(condp) == K::Not && ax::width(ast, condp) == 1)
            || ast.kind(condp) == K::LogNot)
            && thensp.is_some()
            && elsesp.is_some()
        {
            // IF(NOT {x})  => IF(x) swapped if/else
            let inner = ax::lhsp(ast, condp);
            let c = ast.unlink_fr_back_with_next(inner);
            let t = ast.unlink_fr_back_with_next(thensp.unwrap());
            let e = ast.unlink_fr_back_with_next(elsesp.unwrap());
            let fl = ast.fileline(nodep);
            let ifp = ast.new_node(K::If, fl);
            ast.set_op(ifp, ax::op_slot(K::If, "condp"), c);
            ast.set_op(ifp, ax::op_slot(K::If, "thensp"), e);
            ast.set_op(ifp, ax::op_slot(K::If, "elsesp"), t);
            let old = ast.if_data(nodep).clone();
            ast.if_data_mut(ifp).is_bounds_check = old.is_bounds_check; // Copy bounds check info
            ast.if_data_mut(ifp).branch_pred = invert_branch_pred(old.branch_pred);
            ast.replace_with(nodep, ifp);
            ast.push_deletep(nodep);
        } else if self.if_same_assign(ast, nodep) {
            // IF({a}) ASSIGN({b},{c}) else ASSIGN({b},{d}) => ASSIGN({b}, {a}?{c}:{d})
            let thensp = thensp.unwrap();
            let elsesp = elsesp.unwrap();
            ast.unlink_fr_back_nolink(thensp);
            let condp = ast.unlink_fr_back_nolink(condp);
            let truep = ast.unlink_fr_back_nolink(ax::rhsp(ast, thensp));
            let falsep = ast.unlink_fr_back_nolink(ax::rhsp(ast, elsesp));
            let fl = ast.fileline(truep);
            let cond = self.mk.expr(ast, K::Cond, fl, &[condp, truep, falsep]);
            ast.set_op(thensp, ax::op_slot(ast.kind(thensp), "rhsp"), cond);
            ast.replace_with(nodep, thensp);
            ast.push_deletep(nodep);
        } else {
            // Optimizations that don't reform the IF itself
            if self.operand_bool_shift(ast, condp) {
                self.replace_bool_shift(ast, condp);
            }
            self.match_if_same_last(ast, nodep);
            self.match_if_cond_cond(ast, nodep);
        }
    }

    // ---- display / format ----------------------------------------------------------------

    pub(super) fn v_display(&mut self, ast: &mut Ast, nodep: NodeId) {
        // DISPLAY(SFORMAT(text1)),DISPLAY(SFORMAT(text2)) -> DISPLAY(SFORMAT(text1+text2))
        self.iterate_children(ast, nodep);
        self.stmt_display_display(ast, nodep);
    }

    fn display_add_newline(t: VDisplayType) -> bool {
        // VDisplayType::addNewline (V3AstAttr.h)
        matches!(t.0, 0 | 4..=7) // DISPLAY, INFO, ERROR, WARNING, FATAL
    }

    fn stmt_display_display(&mut self, ast: &mut Ast, nodep: NodeId) -> bool {
        if self.modp.is_none() {
            return false; // Don't optimize under single statement
        }
        let Some(prevp) = ast.back(nodep).filter(|b| ast.kind(*b) == K::Display) else {
            return false;
        };
        let (pt, nt) = (
            ast.display_data(prevp).display_type,
            ast.display_data(nodep).display_type,
        );
        if !(pt == nt
            || (pt == VDisplayType::WRITE && nt == VDisplayType::DISPLAY)
            || (pt == VDisplayType::DISPLAY && nt == VDisplayType::WRITE))
        {
            return false;
        }
        let (pfile, nfile) = (ax::opt(ast, prevp, "filep"), ax::opt(ast, nodep, "filep"));
        match (pfile, nfile) {
            (Some(_), None) | (None, Some(_)) => return false,
            (Some(a), Some(b)) if !ax::same_tree(ast, a, b) => return false,
            _ => {}
        }
        // fmtp()->nextp() checks
        let pformatp = ax::req(ast, prevp, "fmtp");
        let nformatp = ax::req(ast, nodep, "fmtp");
        if ast.next(pformatp).is_some() || ast.next(nformatp).is_some() {
            return false;
        }
        // We don't merge scopeNames as can have only one and might be different scopes (late in
        // process) Also rare for real code to print %m multiple times in same message
        let nscope = ax::opt(ast, nformatp, "scopeNamep");
        if nscope.is_some() && ax::opt(ast, pformatp, "scopeNamep").is_some() {
            return false;
        }
        // We don't early merge arguments as might need to later print warnings with
        // right line numbers, nor scopeNames as might be different scopes (late in process)
        let pexprs = ax::opt(ast, pformatp, "exprsp");
        let nexprs = ax::opt(ast, nformatp, "exprsp");
        if !self.do_cpp && pexprs.is_some() {
            return false;
        }
        if !self.do_cpp && nexprs.is_some() {
            return false;
        }
        if pexprs.is_some() && !self.is_pure_and_next(ast, pexprs) {
            return false;
        }
        if nexprs.is_some() && !self.is_pure_and_next(ast, nexprs) {
            return false;
        }
        // Avoid huge merges
        const DISPLAY_MAX_MERGE_LENGTH: usize = 500;
        let ptext = ast.s_format_f_data(pformatp).text.clone();
        let ntext = ast.s_format_f_data(nformatp).text.clone();
        if ptext.len() + ntext.len() > DISPLAY_MAX_MERGE_LENGTH {
            return false;
        }
        let mut text = ptext;
        // Convert DT_DISPLAY to DT_WRITE as may allow later optimizations
        if pt == VDisplayType::DISPLAY {
            ast.display_data_mut(prevp).display_type = VDisplayType::WRITE;
            text.push('\n');
        }
        // We can't replace prev() as the edit tracking iterators will get confused.
        // So instead we edit the prev note itself.
        let prev_newline = Self::display_add_newline(ast.display_data(prevp).display_type);
        if prev_newline {
            text.push('\n');
        }
        text.push_str(&ntext);
        if !prev_newline && Self::display_add_newline(nt) {
            text.push('\n');
        }
        ast.s_format_f_data_mut(pformatp).text = text;
        if let Some(n) = nexprs {
            let n = ast.unlink_fr_back_with_next(n);
            ast.add_op(pformatp, ax::op_slot(K::SFormatF, "exprsp"), n);
        }
        if let Some(sn) = nscope {
            let sn = ast.unlink_fr_back_with_next(sn);
            ast.set_op(pformatp, ax::op_slot(K::SFormatF, "scopeNamep"), sn);
        }
        let n = ast.unlink_fr_back_nolink(nodep);
        ast.push_deletep(n);
        true
    }

    pub(super) fn v_s_format_arg(&mut self, ast: &mut Ast, nodep: NodeId) {
        // Skip namep(): requiring its runtime lookup to be constant can reject valid
        // enum-valued constant-function calls in parameters.
        let e = ax::opt(ast, nodep, "exprp");
        self.iterate_and_next_null(ast, e);
    }

    pub(super) fn v_s_format_f(&mut self, ast: &mut Ast, nodep: NodeId) {
        // Substitute constants into displays.  The main point of this is to
        // simplify assertion methodologies which call functions with display's.
        self.iterate_children(ast, nodep);
        if ast.s_format_f_data(nodep).expr_format {
            // Upconvert to text-based format?
            assert!(
                ast.s_format_f_data(nodep).text.is_empty(),
                "Non-format $sformatf should have text format == \"\""
            );
            let first = ax::opt(ast, nodep, "exprsp");
            if let Some(f) = first.filter(|f| {
                ax::is_const(ast, *f) && ast.const_data(*f).num.is_from_string()
            }) {
                let f = ast.unlink_fr_back_nolink(f);
                let text = bytes_to_string(&ast.const_data(f).num.to_string_bytes());
                ast.s_format_f_data_mut(nodep).text = text;
                ast.s_format_f_data_mut(nodep).expr_format = false;
                ast.push_deletep(f);
            }
        }
        if ast.s_format_f_data(nodep).expr_format {
            return; // Runtime, unfortunately  (unless constify format later)
        }
        let mut anyconst = false;
        let mut argp = ax::opt(ast, nodep, "exprsp");
        while let Some(a) = argp {
            let sub = if ast.kind(a) == K::SFormatArg { ax::exprp(ast, a) } else { a };
            if ax::is_const(ast, sub) {
                anyconst = true;
                break;
            }
            argp = ast.next(a);
        }
        if self.do_n_const && anyconst {
            let mut new_format = String::new();
            let mut fmt = String::new();
            let mut in_pct = false;
            let mut argp = ax::opt(ast, nodep, "exprsp");
            let text = ast.s_format_f_data(nodep).text.clone();
            for ch0 in text.chars() {
                let mut ch = ch0;
                if !in_pct && ch == '%' {
                    in_pct = true;
                    fmt = ch.to_string();
                } else if in_pct && (ch.is_ascii_digit() || ch == '.' || ch == '-') {
                    fmt.push(ch);
                } else if in_pct {
                    in_pct = false;
                    fmt.push(ch);
                    ch = ch.to_ascii_lowercase();
                    match ch {
                        '%' | 'm' | 'l' => {}
                        't' => {
                            // %t - don't know $timeformat so can't constify
                            if let Some(a) = argp {
                                argp = ast.next(a);
                            }
                        }
                        _ => {
                            // Most operators, just move to next argument
                            if let Some(a) = argp {
                                let nextp = ast.next(a);
                                let is_arg = ast.kind(a) == K::SFormatArg;
                                let sub = if is_arg { ax::exprp(ast, a) } else { a };
                                let raw = if is_arg {
                                    ast.s_format_arg_data(a).format_attr.0
                                } else if ast.dtype(sub).is_some_and(|d| ax::dtype_is_double(ast, d)) {
                                    u32::from(b'D')
                                } else if ast.dtype(sub).is_some_and(|d| ax::dtype_is_string(ast, d)) {
                                    u32::from(b'S')
                                } else {
                                    u32::from(b'#')
                                };
                                if ax::is_const(ast, sub) {
                                    // Convert it (enum format attributes are not
                                    // representable: left unfolded)
                                    if let Some(attr) = format_attr_of(raw) {
                                        let num = self.const_num_v(ast, sub);
                                        let out =
                                            bytes_to_string(&num.displayed(&fmt, attr));
                                        // fmt = out w/ replace % with %% as it must later when
                                        // used as a format output as literal.
                                        fmt = out.replace('%', "%%");
                                        let n = ast.unlink_fr_back_nolink(a);
                                        ast.push_deletep(n);
                                    }
                                }
                                argp = nextp;
                            }
                        }
                    }
                    new_format.push_str(&fmt);
                } else {
                    new_format.push(ch);
                }
            }
            if new_format != text {
                ast.s_format_f_data_mut(nodep).text = new_format;
            }
        }
        let text = ast.s_format_f_data(nodep).text.clone();
        let exprsp = ax::opt(ast, nodep, "exprsp");
        if exprsp.is_none() && !text.contains('%') && !ast.s_format_f_data(nodep).hidden {
            // Just a simple constant string - the formatting is pointless
            self.replace_const_string(ast, nodep, text.as_bytes());
            return;
        }
        if ast
            .back(nodep)
            .is_some_and(|b| ast.kind(b).is_group(carc_ast::Group::NodeAssign))
            // Can't remove under Display etc
            && text == "%s"
        {
            if let Some(e) = exprsp {
                if ast.kind(e) == K::SFormatArg
                    && format_attr_of(ast.s_format_arg_data(e).format_attr.0)
                        == Some(VFormatAttr::String)
                    && ast.next(e).is_none()
                {
                    // Display(%p, expr) -> constant expr
                    let x = ast.unlink_fr_back_nolink(ax::exprp(ast, e));
                    ast.replace_with(nodep, x);
                    ast.push_deletep(nodep);
                }
            }
        }
    }

    pub(super) fn v_s_format(&mut self, ast: &mut Ast, nodep: NodeId) {
        self.iterate_children(ast, nodep);
        if !self.do_n_const {
            return;
        }
        // If it's a constant string written to a string variable, inline it as an assignment
        let fmtp = ax::req(ast, nodep, "fmtp");
        let lhsp = ax::lhsp(ast, nodep);
        let is_str = ast.dtype(lhsp).is_some_and(|d| ax::dtype_is_string(ast, d));
        if is_str
            && ax::opt(ast, fmtp, "exprsp").is_none()
            && !ast.s_format_f_data(fmtp).text.contains('%')
        {
            let fl = ast.fileline(fmtp);
            let text = ast.s_format_f_data(fmtp).text.clone();
            let num = carc_ast::V3Number::from_bytes_string(text.as_bytes());
            let strp = self.mk.const_num(ast, fl, &num);
            let lhsp = ast.unlink_fr_back_nolink(lhsp);
            let afl = ast.fileline(nodep);
            let asn = ast.new_node(K::Assign, afl);
            ast.set_op(asn, ax::op_slot(K::Assign, "rhsp"), strp);
            ast.set_op(asn, ax::op_slot(K::Assign, "lhsp"), lhsp);
            ast.dtype_from(asn, lhsp);
            ast.replace_with(nodep, asn);
            ast.push_deletep(nodep);
        }
    }

    // ---- tasks / calls -------------------------------------------------------------------

    pub(super) fn v_node_f_task(&mut self, ast: &mut Ast, nodep: NodeId) {
        let old = self.under_rec_func;
        if ast_ftask_recursive(ast, nodep) {
            self.under_rec_func = true;
        }
        self.iterate_children(ast, nodep);
        self.under_rec_func = old;
    }

    pub(super) fn v_node_c_call(&mut self, ast: &mut Ast, nodep: NodeId) {
        self.iterate_children(ast, nodep);
        self.has_jump_delay = true; // As don't analyze inside tasks for timing controls
    }

    pub(super) fn v_node_f_task_ref(&mut self, ast: &mut Ast, nodep: NodeId) {
        // Note excludes AstFuncRef as other visitor below
        self.iterate_children(ast, nodep);
        self.has_jump_delay = true; // As don't analyze inside tasks for timing controls
    }

    pub(super) fn v_func_ref(&mut self, ast: &mut Ast, nodep: NodeId) {
        self.v_node_f_task_ref(ast, nodep);
        if self.params {
            // Only parameters force us to do constant function call propagation
            self.replace_with_simulation(ast, nodep);
        }
    }

    // ---- loops ---------------------------------------------------------------------------

    pub(super) fn v_loop(&mut self, ast: &mut Ast, nodep: NodeId) {
        let old_has_loop_test = self.has_loop_test;
        let old_has_jump_delay = self.has_jump_delay;
        self.has_jump_delay = false;
        self.has_loop_test = false;
        self.iterate_children(ast, nodep);
        let this_loop_has_jump_delay = self.has_jump_delay;
        self.has_jump_delay = this_loop_has_jump_delay || old_has_jump_delay;
        self.v_loop_tail(ast, nodep, this_loop_has_jump_delay);
        self.has_loop_test = old_has_loop_test;
    }

    fn v_loop_tail(&mut self, ast: &mut Ast, nodep: NodeId, this_loop_has_jump_delay: bool) {
        // If the first statement always break, the loop is useless
        let stmtsp = ax::opt(ast, nodep, "stmtsp");
        if let Some(testp) = stmtsp.filter(|s| ast.kind(*s) == K::LoopTest) {
            if ax::is_zero(ast, ax::condp(ast, testp))
                && (ast.next(testp).is_none() || self.can_delete_statements())
            {
                let fl = ast.fileline(nodep);
                self.ctx.diag.emit(
                    Severity::Warning,
                    Some(Code::UNUSEDLOOP),
                    fl,
                    "Loop condition is always false",
                );
                let n = ast.unlink_fr_back_nolink(nodep);
                ast.push_deletep(n);
                return;
            }
        }
        // If last statement always breaks, repalce loop with body
        if let Some(first) = stmtsp {
            let lastp = self.list_last(ast, first);
            if ast.kind(lastp) == K::LoopTest && ax::is_zero(ast, ax::condp(ast, lastp)) {
                let t = ast.unlink_fr_back_nolink(lastp);
                ast.push_deletep(t);
                let body = ax::req(ast, nodep, "stmtsp");
                let body = ast.unlink_fr_back_with_next(body);
                ast.replace_with(nodep, body);
                ast.push_deletep(nodep);
                return;
            }
        }
        // Warn on infinite loop
        if !self.has_loop_test && !this_loop_has_jump_delay {
            let fl = ast.fileline(nodep);
            if !self.infinite_loop_off.contains(&fl) {
                self.ctx.diag.emit(
                    Severity::Warning,
                    Some(Code::INFINITELOOP),
                    fl,
                    "Infinite loop (condition always true)",
                );
                self.infinite_loop_off.insert(fl); // Complain once
            }
        }
    }

    pub(super) fn v_loop_test(&mut self, ast: &mut Ast, nodep: NodeId) {
        self.iterate_children(ast, nodep);
        let condp = ax::condp(ast, nodep);
        // If never breaks, remove
        if ax::is_neq_zero(ast, condp) {
            let n = ast.unlink_fr_back_nolink(nodep);
            ast.push_deletep(n);
            return;
        }
        self.has_loop_test = true;
        // If always breaks, subsequent statements are dead code, delete them
        if ax::is_zero(ast, condp) {
            if let Some(nextp) = ast.next(nodep) {
                if self.can_delete_statements() {
                    let n = ast.unlink_fr_back_with_next(nextp);
                    ast.push_deletep(n);
                }
            }
            return;
        }
        if self.operand_bool_shift(ast, condp) {
            self.replace_bool_shift(ast, condp);
        }
    }

    // ---- misc statements -----------------------------------------------------------------

    pub(super) fn v_sys_ignore(&mut self, ast: &mut Ast, nodep: NodeId) {
        self.iterate_children(ast, nodep);
        if self.do_n_const {
            let n = ast.unlink_fr_back_nolink(nodep);
            ast.push_deletep(n);
        }
    }

    pub(super) fn v_stmt_expr(&mut self, ast: &mut Ast, nodep: NodeId) {
        self.iterate_children(ast, nodep);
        // Malformed due to child being deleted, remove here
        let Some(exprp) = ax::opt(ast, nodep, "exprp") else {
            let n = ast.unlink_fr_back_nolink(nodep);
            ast.push_deletep(n);
            return;
        };
        // Remove if expression is trivially pure
        if matches!(ast.kind(exprp), K::Const | K::VarRef) {
            let n = ast.unlink_fr_back_nolink(nodep);
            ast.push_deletep(n);
            return;
        }
        // Remove calls to empty functions
        if ast.kind(exprp) == K::CCall {
            if let Some(funcp) = ast.c_call_data(exprp).funcp {
                if ax::opt(ast, exprp, "argsp").is_none() && cfunc_empty_body(ast, funcp) {
                    let n = ast.unlink_fr_back_nolink(nodep);
                    ast.push_deletep(n);
                }
            }
        }
    }

    pub(super) fn v_basic_d_type(&mut self, ast: &mut Ast, nodep: NodeId) {
        // cvtRangeConst() is not ported (ranges are not folded on the carc dtype table)
        self.iterate_children(ast, nodep);
    }

    pub(super) fn v_jump_go(&mut self, ast: &mut Ast, nodep: NodeId) {
        // Any statements following the JumpGo (at this statement level) never execute, delete
        if let Some(nextp) = ast.next(nodep) {
            if self.can_delete_statements() {
                let n = ast.unlink_fr_back_with_next(nextp);
                ast.push_deletep(n);
            }
        }
        let blockp = ast.jump_go_data(nodep).blockp.expect("JumpGo without block");
        // JumpGo as last statement in target JumpBlock (including last in a last sub-list),
        // is a no-op, remove it.
        if ast.next(nodep).is_none() {
            let mut cur = ast.above_opt(nodep);
            while let Some(abovep) = cur {
                if abovep == blockp {
                    let n = ast.unlink_fr_back_nolink(nodep);
                    ast.push_deletep(n);
                    return;
                }
                // Stop if not doing expensive, or if the above node is not the last in its
                // list, ... or if it's not an 'if'
                if !self.do_expensive || ast.next(abovep).is_some() || ast.kind(abovep) != K::If {
                    break;
                }
                cur = ast.above_opt(abovep);
            }
        }
        // Mark JumpBlock as used
        self.used_jump_blocks.insert(blockp);
        self.has_jump_delay = true;
    }

    pub(super) fn v_jump_block(&mut self, ast: &mut Ast, nodep: NodeId) {
        self.iterate_children(ast, nodep);
        // If first statement is an AstLoopTest, pull it before the jump block
        if let Some(testp) = ax::opt(ast, nodep, "stmtsp").filter(|s| ast.kind(*s) == K::LoopTest) {
            let t = ast.unlink_fr_back_nolink(testp);
            ast.add_here_this_as_next(nodep, t);
        }
        // Remove if empty
        let Some(stmtsp) = ax::opt(ast, nodep, "stmtsp") else {
            let n = ast.unlink_fr_back_nolink(nodep);
            ast.push_deletep(n);
            return;
        };
        // If no JumpGo points to this node, replace it with its body
        if !self.used_jump_blocks.contains(&nodep) {
            let body = ast.unlink_fr_back_with_next(stmtsp);
            ast.replace_with(nodep, body);
            ast.push_deletep(nodep);
        }
    }
}

// ---- free helpers ------------------------------------------------------------------------

/// `AstConsArray::valuep(index)`: the item at `index`, else the default.
fn cons_array_value(ast: &Ast, consp: NodeId, index: u64) -> Option<NodeId> {
    let item = ast.cons_array_data(consp).itemps.get(&index).copied();
    match item {
        Some(i) => ax::opt(ast, i, "valuep"),
        None => ax::opt(ast, consp, "defaultp"),
    }
}

/// `AstConsStruct::memberValuep(name)`
fn cons_struct_member_value(ast: &Ast, consp: NodeId, name: &str) -> NodeId {
    let mut cur = ax::opt(ast, consp, "itemsp");
    while let Some(item) = cur {
        if let Some(m) = ast.cons_struct_item_data(item).memberp {
            if ast.member_d_type_data(m).name == name {
                return ax::req(ast, item, "valuep");
            }
        }
        cur = ast.next(item);
    }
    panic!("Structure value without member '{name}'");
}

/// `AstSel::bitConst()` of an `ArraySel`: the constant index.
fn sel_bit_const(ast: &Ast, selp: NodeId) -> u64 {
    let bitp = ax::req(ast, selp, "bitp");
    u64::from(ax::const_to_uint(ast, bitp))
}

fn enum_item_name(ast: &Ast, itemp: NodeId) -> String {
    ast.enum_item_data(itemp).name.clone()
}

fn ast_ftask_recursive(ast: &Ast, nodep: NodeId) -> bool {
    match ast.kind(nodep) {
        K::Func => ast.func_data(nodep).recursive,
        K::Task => ast.task_data(nodep).recursive,
        _ => false,
    }
}

/// `AstCFunc::emptyBody()`
fn cfunc_empty_body(ast: &Ast, funcp: NodeId) -> bool {
    let d = ast.c_func_data(funcp);
    !d.keep_if_empty
        && ax::opt(ast, funcp, "argsp").is_none()
        && ax::opt(ast, funcp, "varsp").is_none()
        && ax::opt(ast, funcp, "stmtsp").is_none()
        && ax::opt(ast, funcp, "scopeNamep").is_none()
        && !d.is_virtual
        && !d.dpi_import_prototype
}
