//! Port of V3Inst.cpp (Verilator 5.053 rev 1838b6ed0)
//!
//! Add temporaries, such as for inst nodes: every cell pin becomes an `AstAlias`, an
//! `AstAliasScope` or a continuous assignment. Ported: `markContinuousLhs`,
//! `markConnectionLhs`, `tryConnectionLhs`, `InstVisitor`, `InstStatic::pinReconnectSimple`,
//! `V3Inst::checkOutputShort` and `V3Inst::instAll` (V3Inst.cpp:30-421).
//!
//! Not ported (no counterpart in Carcilator yet):
//! * `V3Control::getFsmRegisterWrapper` is taken as false (no `fsm_register_wrapper` control
//!   comments are read), V3Inst.cpp:96.
//! * `FileLine::modifyStateInherit` (V3Inst.cpp:123): the per-FileLine warning-enable state is
//!   not modelled in `carc_util::FileLineTable`; it does not appear in tree dumps.
//! * `V3Width::streamAssignLowerEdit` (V3Inst.cpp:304): a stream-expression pin that needs a
//!   temporary panics.

use carc_ast::{
    Ast, DTypeTable, NodeId, NodeKind, UserGuard, V3Number as Number, VAccess, VAlwaysKwd,
    VDirection, VOptionBool, VVarType, Visitor,
};
use carc_util::{Code, FileLineId, Severity};

use crate::Ctx;
use crate::astutil::{add_child, child, exists, set_child};

/// `AstNodeVarRef::access()` / `varp()` of a VarRef or VarXRef.
fn var_ref_info(ast: &Ast, id: NodeId) -> Option<(Option<NodeId>, VAccess)> {
    match ast.kind(id) {
        NodeKind::VarRef => {
            let d = ast.var_ref_data(id);
            Some((d.varp, d.access))
        }
        NodeKind::VarXRef => {
            let d = ast.var_x_ref_data(id);
            Some((d.varp, d.access))
        }
        _ => None,
    }
}

fn set_access(ast: &mut Ast, id: NodeId, access: VAccess) {
    match ast.kind(id) {
        NodeKind::VarRef => ast.var_ref_data_mut(id).access = access,
        NodeKind::VarXRef => ast.var_x_ref_data_mut(id).access = access,
        k => panic!("set_access on {k:?}"),
    }
}

/// `markContinuousLhs` (V3Inst.cpp:30).
fn mark_continuous_lhs(ast: &mut Ast, nodep: NodeId) {
    let mut vars = Vec::new();
    exists(ast, nodep, &mut |a, n| {
        if let Some((varp, access)) = var_ref_info(a, n)
            && access.is_write_or_rw()
        {
            vars.push(varp.expect("varp"));
        }
        false
    });
    for v in vars {
        ast.var_data_mut(v).is_continuously = true;
    }
}

/// `markConnectionLhs` (V3Inst.cpp:44).
fn mark_connection_lhs(ast: &mut Ast, nodep: NodeId) -> bool {
    if let Some((_, access)) = var_ref_info(ast, nodep) {
        if !access.is_read_only() {
            return false;
        }
        set_access(ast, nodep, VAccess::WRITE);
        return true;
    }
    // Note AstSel (bit/part select) is not an AstNodeSel (array select);
    // both expose fromp() for the selected value.
    let k = ast.kind(nodep);
    if k == NodeKind::Sel || k.is_node_sel() {
        let fromp = ast.op(nodep, 1).expect("fromp");
        return mark_connection_lhs(ast, fromp);
    }
    if k == NodeKind::Concat {
        let (l, r) = (
            ast.op(nodep, 1).expect("lhsp"),
            ast.op(nodep, 2).expect("rhsp"),
        );
        return mark_connection_lhs(ast, l) && mark_connection_lhs(ast, r);
    }
    false
}

/// `tryConnectionLhs` (V3Inst.cpp:70).
fn try_connection_lhs(ast: &mut Ast, nodep: NodeId) -> Option<NodeId> {
    let clonep = ast.clone_tree(nodep, false);
    if mark_connection_lhs(ast, clonep) {
        return Some(clonep);
    }
    ast.delete_tree(clonep);
    None
}

/// `new AstVarXRef{fl, varp, dotted, access}` (V3AstInlines.h:213).
fn new_var_x_ref(
    ast: &mut Ast,
    fl: FileLineId,
    varp: NodeId,
    dotted: &str,
    access: VAccess,
) -> NodeId {
    let id = ast.new_node(NodeKind::VarXRef, fl);
    let name = ast.name(varp).to_string();
    let d = ast.var_x_ref_data_mut(id);
    d.varp = Some(varp);
    d.access = access;
    d.name = name;
    d.dotted = dotted.to_string();
    ast.dtype_from(id, varp);
    id
}

/// `new AstAlways{assignp}` (V3AstInlines.h:155).
pub(crate) fn new_always_assign(ast: &mut Ast, assignp: NodeId) -> NodeId {
    let fl = ast.fileline(assignp);
    let id = ast.new_node(NodeKind::Always, fl);
    ast.always_data_mut(id).keyword = VAlwaysKwd::CONT_ASSIGN;
    add_child(ast, id, "stmtsp", assignp);
    id
}

/// `AstVar{fl, type, name, examplep}` (V3AstNodeOther.h:2475).
fn new_var_like(
    ast: &mut Ast,
    fl: FileLineId,
    ty: VVarType,
    name: &str,
    examplep: NodeId,
) -> NodeId {
    let id = ast.new_node(NodeKind::Var, fl);
    {
        let d = ast.var_data_mut(id);
        d.name = name.to_string();
        d.orig_name = name.to_string();
        d.combine_type(ty);
    }
    if let Some(c) = child(ast, examplep, "childDTypep") {
        let cl = ast.clone_tree(c, true);
        set_child(ast, id, "childDTypep", cl);
    }
    ast.dtype_from(id, examplep);
    id
}

/// `AstUnpackArrayDType::isReverseOf` (V3AstNodes.cpp:4272).
pub(crate) fn is_reverse_of(ast: &Ast, this: NodeId, otherp: NodeId) -> bool {
    let sub = |ast: &Ast, d: NodeId| -> Option<NodeId> {
        let s = ast.dtype(d).or_else(|| child(ast, d, "childDTypep"))?;
        let s = ast.skip_refp(s);
        (ast.kind(s) == NodeKind::UnpackArrayDType).then_some(s)
    };
    let ascending = |ast: &Ast, d: NodeId| {
        let r = child(ast, d, "rangep").expect("rangep");
        let l = ast.const_i32(ast.op(r, 1).expect("left"));
        let rr = ast.const_i32(ast.op(r, 2).expect("right"));
        l < rr
    };
    let mut reversed = false;
    let mut thisp = Some(this);
    let o = ast.skip_refp(otherp);
    let mut thatp = (ast.kind(o) == NodeKind::UnpackArrayDType).then_some(o);
    while let (Some(a), Some(b)) = (thisp, thatp) {
        if ast.elements_const(a) != ast.elements_const(b) {
            return false;
        }
        if ascending(ast, a) != ascending(ast, b) {
            reversed = true;
        }
        thisp = sub(ast, a);
        thatp = sub(ast, b);
    }
    // Same shape only with the same number of dimensions
    reversed && thisp.is_none() && thatp.is_none()
}

//######################################################################
// Inst state, as a visitor of each AstNode

struct InstVisitor<'a> {
    ctx: &'a mut Ctx,
    dt: DTypeTable,
    // NODE STATE
    // Cleared each Cell:
    //  AstPin::user1p()        -> bool.  True if created assignment already
    user1: UserGuard<1, bool>,
    // STATE
    cellp: Option<NodeId>, // Current cell
}

impl InstVisitor<'_> {
    // METHODS
    /// If appropriate, add an AstAlias to connect the given Cell pin to the given expression.
    /// Returns true if an alias was made, in which case there is nothing else to do for this
    /// pin. (V3Inst.cpp:82)
    fn try_alias_pin(&mut self, ast: &mut Ast, nodep: NodeId, exprp: NodeId) -> bool {
        let cellp = self.cellp.expect("cellp");
        let mod_varp = ast.pin_data(nodep).mod_varp.expect("modVarp");
        // An interface reference is aliased via AstAliasScope below, not as a variable
        if ast.var_data(mod_varp).is_iface_ref() {
            return false;
        }
        // Only a whole variable can be aliased, anything else needs the assignment
        if ast.kind(exprp) != NodeKind::VarRef {
            return false;
        }
        let refp = exprp;
        let expr_varp = ast.var_ref_data(refp).varp.expect("varp");
        // A virtual interface port connected to a real interface can't be an alias
        if ast.var_data(expr_varp).is_iface_ref() {
            return false;
        }
        // A ref port must become an alias
        if !ast.var_data(mod_varp).direction.is_ref() {
            // V3FsmDetect recognizes the registers of an fsm_register_wrapper instance via
            // the assignments of its pins: V3Control::getFsmRegisterWrapper is always false
            // here (see module docs).
            //
            // A virtual interface method call is dispatched at run time, so the body of an
            // interface reached that way must use the signals of the instance it is called
            // on, not those of whichever instance this connection happens to be made to
            if let Some(modp) = ast.cell_data(cellp).modp
                && ast.kind(modp) == NodeKind::Iface
                && ast.iface_data(modp).has_virtual_ref
            {
                return false;
            }
            // Forced signals must keep their own storage, the two sides can be forced
            // separately
            let is_forced = |ast: &Ast, v: NodeId| {
                let d = ast.var_data(v);
                d.is_forceable || d.is_forced_by_code
            };
            if is_forced(ast, mod_varp) || is_forced(ast, expr_varp) {
                return false;
            }
            // Same for public
            let rw_public = |ast: &Ast, v: NodeId| {
                let d = ast.var_data(v);
                d.sig_user_rw_public && !d.is_iface_ref()
            };
            if rw_public(ast, mod_varp) || rw_public(ast, expr_varp) {
                return false;
            }
            // V3Tristate resolved the connected net already, and drives it from the
            // resolution it built for it, so a port merged into it would be driven by
            // the resolution of the instance as well
            if ast.var_data(expr_varp).tristate {
                return false;
            }
        }
        // They will become the same variable, so propagate file-line and attributes
        // (FileLine::modifyStateInherit not modelled, see module docs)
        propagate_attr_from(ast, expr_varp, mod_varp);
        propagate_attr_from(ast, mod_varp, expr_varp);
        set_access(ast, refp, VAccess::READWRITE);
        let flp = ast.fileline(exprp);
        let cell_name = ast.name(cellp).to_string();
        let itemsp = new_var_x_ref(ast, flp, mod_varp, &cell_name, VAccess::READWRITE);
        ast.add_next(Some(itemsp), exprp);
        let alias = ast.new_node(NodeKind::Alias, flp);
        add_child(ast, alias, "itemsp", itemsp);
        ast.add_next_here(cellp, alias);
        true
    }
}

/// `AstVar::propagateAttrFrom` (V3AstNodeOther.h:2747): `this` is getting connected to `fromp`.
pub(crate) fn propagate_attr_from(ast: &mut Ast, this: NodeId, fromp: NodeId) {
    let (fd, cont) = {
        let f = ast.var_data(fromp);
        (f.attr_file_descr, f.is_continuously)
    };
    let d = ast.var_data_mut(this);
    if fd {
        d.attr_file_descr = true;
    }
    if cont {
        d.is_continuously = true;
    }
}

impl Visitor for InstVisitor<'_> {
    // V3Inst.cpp:150
    fn visit_cell(&mut self, ast: &mut Ast, nodep: NodeId) {
        let saved = self.cellp;
        self.cellp = Some(nodep);
        // VV*****  We reset user1p() on each cell!!!
        self.user1.clear();
        ast.iterate_children(self, nodep);
        self.cellp = saved;
    }

    // V3Inst.cpp:159
    fn visit_pin(&mut self, ast: &mut Ast, nodep: NodeId) {
        // PIN(p,expr) -> ASSIGNW(VARXREF(p),expr)    (if sub's input)
        //            or  ASSIGNW(expr,VARXREF(p))    (if sub's output)
        let cellp = self.cellp.expect("cellp");
        if !self.user1.get(nodep) {
            // Simplify it
            pin_reconnect_simple(ast, self.ctx, &mut self.dt, nodep, cellp, false, false);
        }
        if child(ast, nodep, "exprp").is_none() {
            return; // No-connect
        }
        check_output_short(ast, self.ctx, nodep);
        let Some(pin_exprp) = child(ast, nodep, "exprp") else {
            return; // Connection removed by checkOutputShort
        };
        // Use user1p on the PIN to indicate we created an assign for this pin
        let was_set = self.user1.get(nodep);
        *self.user1.get_mut(nodep) = true;
        if !was_set {
            // Make an ASSIGNW (expr, pin)
            let exprp = ast.clone_tree(pin_exprp, false);
            let mod_varp = ast.pin_data(nodep).mod_varp.expect("modVarp");
            assert_eq!(
                ast.width(exprp),
                ast.width(mod_varp),
                "Width mismatch, should have been handled in pinReconnectSimple"
            );
            let cell_name = ast.name(cellp).to_string();
            let efl = ast.fileline(exprp);
            if ast.var_data(mod_varp).is_inout() {
                panic!("Unsupported: Verilator is a 2-state simulator");
            } else if ast.var_data(mod_varp).is_writable() {
                if !self.try_alias_pin(ast, nodep, exprp) {
                    let rhsp = new_var_x_ref(ast, efl, mod_varp, &cell_name, VAccess::READ);
                    mark_continuous_lhs(ast, exprp);
                    let assp = ast.new_node_assign(NodeKind::AssignW, efl, exprp, rhsp);
                    let always = new_always_assign(ast, assp);
                    ast.add_next_here(cellp, always);
                }
            } else if ast.var_data(mod_varp).is_non_output() {
                if !self.try_alias_pin(ast, nodep, exprp) {
                    // Don't bother moving constants now,
                    // we'll be pushing the const down to the cell soon enough.
                    let lhsp = new_var_x_ref(ast, efl, mod_varp, &cell_name, VAccess::WRITE);
                    mark_continuous_lhs(ast, lhsp);
                    let assp = ast.new_node_assign(NodeKind::AssignW, efl, lhsp, exprp);
                    let always = new_always_assign(ast, assp);
                    ast.add_next_here(cellp, always);
                }
            } else if ast.var_data(mod_varp).is_iface_ref() {
                // Create an AstAliasScope for Vars to Cells so we can
                // link with their scope later
                let lhsp = new_var_x_ref(ast, efl, mod_varp, &cell_name, VAccess::READ);
                assert!(
                    matches!(ast.kind(exprp), NodeKind::VarRef | NodeKind::VarXRef),
                    "Interfaces: Pin is not connected to a VarRef or VarXRef"
                );
                let asc = ast.new_node(NodeKind::AliasScope, efl);
                set_child(ast, asc, "lhsp", lhsp);
                set_child(ast, asc, "rhsp", exprp);
                ast.add_next_here(cellp, asc);
            } else {
                let fl = ast.fileline(nodep);
                self.ctx.diag.emit(
                    Severity::Error,
                    None,
                    fl,
                    "Assigned pin is neither input nor output",
                );
            }
        }

        // We're done with the pin
        let p = ast.unlink_fr_back_nolink(nodep);
        ast.delete_tree(p);
    }

    // Save some time
    fn visit_node_expr(&mut self, _ast: &mut Ast, _id: NodeId) {}
    fn visit_node_assign(&mut self, _ast: &mut Ast, _id: NodeId) {}
    fn visit_always(&mut self, _ast: &mut Ast, _id: NodeId) {}
}

//######################################################################
// Inst static function

/// `InstStatic::extendOrSel` (V3Inst.cpp:231).
fn extend_or_sel(
    ast: &mut Ast,
    dt: &mut DTypeTable,
    fl: FileLineId,
    rhsp: NodeId,
    cmp_width_p: NodeId,
) -> NodeId {
    let (cw, rw) = (ast.width(cmp_width_p), ast.width(rhsp));
    if cw > rw {
        let kind = if ast.is_signed(rhsp) {
            NodeKind::ExtendS
        } else {
            NodeKind::Extend
        };
        let n = ast.new_node(kind, fl);
        ast.set_op(n, 1, rhsp);
        // Need proper widthMin, which may differ from AstSel created above
        ast.dtype_from(n, cmp_width_p);
        n
    } else if cw < rw {
        let n = ast.new_sel_const(dt, fl, rhsp, 0, cw, 0);
        // Need proper widthMin, which may differ from AstSel created above
        ast.dtype_from(n, cmp_width_p);
        n
    } else {
        // else don't change dtype, as might be e.g. array of something
        rhsp
    }
}

/// `InstStatic::pinReconnectSimple` (V3Inst.cpp:250). If a pin connection is "simple" leave
/// it as-is, else create an intermediate wire to perform the interconnect. Returns the new
/// assignment, if one was made.
pub fn pin_reconnect_simple(
    ast: &mut Ast,
    ctx: &mut Ctx,
    dt: &mut DTypeTable,
    pinp: NodeId,
    cellp: NodeId,
    for_tristate: bool,
    always_cvt: bool,
) -> Option<NodeId> {
    let pin_varp = ast.pin_data(pinp).mod_varp.expect("modVarp");
    if child(ast, pinp, "exprp").is_none() {
        // No-connect, perhaps promote based on `unconnected_drive,
        // otherwise done
        let dir_input = ast.var_data(pin_varp).direction == VDirection::INPUT;
        let drive = ast
            .module_data(ast.cell_data(cellp).modp.expect("modp"))
            .unconnected_drive;
        let fl = ast.fileline(pinp);
        if dir_input && drive == VOptionBool::TRUE {
            let c = ast.new_const_num(dt, fl, Number::from_verilog("'1").expect("literal"));
            set_child(ast, pinp, "exprp", c);
        } else if dir_input && drive == VOptionBool::FALSE {
            let c = ast.new_const_num(dt, fl, Number::from_verilog("'0").expect("literal"));
            set_child(ast, pinp, "exprp", c);
        } else {
            return None;
        }
    }
    let pin_exprp = child(ast, pinp, "exprp").expect("exprp");
    let connect_refp = (ast.kind(pin_exprp) == NodeKind::VarRef).then_some(pin_exprp);
    let connect_xrefp = (ast.kind(pin_exprp) == NodeKind::VarXRef).then_some(pin_exprp);
    let pin_dtypep = ast.skip_refp(ast.dtype(pin_varp).expect("dtype"));
    let basic = |ast: &Ast, d: NodeId| (ast.kind(d) == NodeKind::BasicDType).then_some(d);
    let pin_basicp = basic(ast, pin_dtypep);
    let conn_varp = connect_refp.map(|r| ast.var_ref_data(r).varp.expect("varp"));
    let conn_dtypep = conn_varp.map(|v| ast.skip_refp(ast.dtype(v).expect("dtype")));
    let conn_basicp = conn_dtypep.and_then(|d| basic(ast, d));
    let mut assignp = None;
    //
    let conn_is_sc = conn_varp.is_some_and(|v| ast.var_data(v).sc);
    let lo = |ast: &Ast, d: NodeId| {
        let r = ast.basic_d_type_data(d).nrange;
        r.left.min(r.right)
    };
    if !always_cvt
        && connect_refp.is_some()
        && ast.same_tree(conn_dtypep.expect("dtype"), pin_dtypep)
        && !conn_is_sc
    {
        // Done. Same data type
    } else if !always_cvt && conn_varp.is_some_and(|v| ast.var_data(v).is_iface_ref()) {
        // Done. Interface
    } else if !always_cvt
        && connect_xrefp
            .and_then(|x| ast.var_x_ref_data(x).varp)
            .is_some_and(|v| ast.var_data(v).is_iface_ref())
    {
    } else if !always_cvt
        && let (Some(cb), Some(pb)) = (conn_basicp, pin_basicp)
        && ast.width(cb) == ast.width(pb)
        && lo(ast, cb) == lo(ast, pb)
        && !conn_is_sc
        && ast.width(cb) == ast.width(pin_varp)
    {
        // Done. One to one interconnect won't need a temporary variable.
    } else if !always_cvt && !for_tristate && ast.kind(pin_exprp) == NodeKind::Const {
        // Done. Constant. Still check for driving an output, like below.
        check_output_short(ast, ctx, pinp);
        child(ast, pinp, "exprp")?;
    } else {
        // Make a new temp wire
        check_output_short(ast, ctx, pinp);
        let pin_exprp = child(ast, pinp, "exprp")?;
        // Simplify, so stuff like '{a[0], b[0]}[1]' produced during
        // instance array expansion are brought to normal 'a[0]'
        let unl = ast.unlink_fr_back_nolink(pin_exprp);
        let pinexprp = crate::v3_const::constify_edit(ast, unl, ctx);
        let pvd_writable = ast.var_data(pin_varp).is_writable();
        let newvarname = format!(
            "{}{}__{}__{}",
            if pvd_writable {
                "__Vcellout"
            } else {
                "__Vcellinp"
            },
            // Prevent name conflict if both tri & non-tri add signals
            if for_tristate { "t" } else { "" },
            ast.name(cellp),
            ast.name(pinp)
        );
        let pfl = ast.fileline(pin_varp);
        let newvarp = new_var_like(ast, pfl, VVarType::MODULETEMP, &newvarname, pin_varp);
        // Important to add statement next to cell, in case there is a
        // generate with same named cell
        ast.add_next_here(cellp, newvarp);
        let pinfl = ast.fileline(pinp);
        if ast.var_data(pin_varp).is_inout() {
            // V3Tristate should have cleared up before this point
            panic!(
                "Unsupported: Inout connections to pins must be direct one-to-one connection \
                 (without any expression)"
            );
        } else if pvd_writable {
            // See also V3Inst
            let rhsp = ast.new_var_ref_var(pinfl, newvarp, VAccess::READ);
            let rhsp = extend_or_sel(ast, dt, pinfl, rhsp, pin_varp);
            let nfl = ast.fileline(newvarp);
            let wr = ast.new_var_ref_var(nfl, newvarp, VAccess::WRITE);
            set_child(ast, pinp, "exprp", wr);
            mark_continuous_lhs(ast, pinexprp);
            if ast.kind(pinexprp).is_node_stream() {
                // V3Width::streamAssignLowerEdit
                panic!("Unsupported: stream expression on an output pin (streamAssignLowerEdit)");
            } else {
                let mut rhs_selp = extend_or_sel(ast, dt, pinfl, rhsp, pinexprp);
                // A reversed array is assigned by the left-to-right order of elements
                // (IEEE 1800-2023 7.6)
                let pdt = ast.dtype(pinexprp).expect("dtype");
                let arrayp = ast.skip_refp(pdt);
                if ast.kind(arrayp) == NodeKind::UnpackArrayDType
                    && is_reverse_of(ast, arrayp, ast.dtype(rhs_selp).expect("dtype"))
                {
                    let cv = ast.new_node(NodeKind::CvtUnpackToUnpack, pinfl);
                    ast.set_op(cv, 1, rhs_selp);
                    ast.set_dtype(cv, Some(pdt));
                    rhs_selp = cv;
                }
                assignp = Some(ast.new_node_assign(NodeKind::AssignW, pinfl, pinexprp, rhs_selp));
            }
        } else {
            // V3 width should have range/extended to make the widths correct
            ast.var_data_mut(newvarp).is_continuously = true;
            // An input port driven from inside the cell by a clocking block
            // output flows out through the connection; V3Tristate split
            // pins resolve separately.
            let (lhsp, rhsp);
            if for_tristate || !ast.var_data(pin_varp).is_clocking_driven {
                // Input-side wiring: temp fed from the connection
                lhsp = ast.new_var_ref_var(pinfl, newvarp, VAccess::WRITE);
                rhsp = pinexprp;
            } else if let Some(drivenp) = try_connection_lhs(ast, pinexprp) {
                // Reverse wiring: connection leaves fed from the temp.
                // The original connection is consumed by the clone above.
                ast.delete_tree(pinexprp);
                mark_continuous_lhs(ast, drivenp);
                lhsp = drivenp;
                let r = ast.new_var_ref_var(pinfl, newvarp, VAccess::READ);
                rhsp = extend_or_sel(ast, dt, pinfl, r, drivenp);
            } else {
                let msg = format!(
                    "Unsupported: Clocking block output driving input port through \
                     non-decomposable connection '{}'",
                    ast.name(pinp)
                );
                ctx.diag.emit(Severity::Error, None, pinfl, &msg);
                ast.delete_tree(pinexprp);
                return None;
            }
            let rd = ast.new_var_ref_var(pinfl, newvarp, VAccess::READ);
            set_child(ast, pinp, "exprp", rd);
            assignp = Some(ast.new_node_assign(NodeKind::AssignW, pinfl, lhsp, rhsp));
        }
        if let Some(a) = assignp {
            let always = new_always_assign(ast, a);
            ast.add_next_here(cellp, always);
        }
    }
    assignp
}

/// `V3Inst::checkOutputShort` (V3Inst.cpp:430).
pub fn check_output_short(ast: &mut Ast, ctx: &mut Ctx, nodep: NodeId) {
    let mod_varp = ast.pin_data(nodep).mod_varp.expect("modVarp");
    if ast.var_data(mod_varp).direction == VDirection::OUTPUT {
        let exprp = child(ast, nodep, "exprp").expect("exprp");
        let k = ast.kind(exprp);
        let concat_const = k == NodeKind::Concat
            && ast
                .op(exprp, 1)
                .is_some_and(|l| ast.kind(l) == NodeKind::Const);
        if k == NodeKind::Const || k == NodeKind::Extend || concat_const {
            // Uses v3warn for error, as might be found multiple times
            let fl = ast.fileline(nodep);
            ctx.diag.emit(
                Severity::Warning,
                Some(Code::E_PORTSHORT),
                fl,
                "Output port is connected to a constant pin, electrical short",
            );
            // Delete so we don't create a 'CONST = ...' assignment
            let e = ast.unlink_fr_back_nolink(exprp);
            ast.delete_tree(e);
        }
    }
}

//######################################################################
// Inst class visitor

/// `V3Inst::instAll` (V3Inst.cpp:455).
pub fn inst_all(ast: &mut Ast, netlist: NodeId, ctx: &mut Ctx) {
    let dt = DTypeTable::new(ast.netlist_data(netlist).type_tablep.expect("typeTablep"));
    let mut v = InstVisitor {
        ctx,
        dt,
        user1: ast.user_in_use::<1, bool>(),
        cellp: None,
    };
    ast.accept(&mut v, netlist);
}
