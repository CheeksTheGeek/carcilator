// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Port of V3CCtors.cpp (Verilator 5.053 rev 1838b6ed0)
//!
//! Creates the `_ctor_var_reset` (and, with `--coverage`, `_configure_coverage`)
//! functions of every module and class, plus the `_eval_debug_assertions`
//! function that checks primary inputs for over-wide values.
//!
//! C++-emission-motivated: the whole pass is about C++ constructors. In
//! particular `_eval_debug_assertions` exists only to emit
//! `Verilated::overWidthError`, the `(void)vlSymsp;`/`(void)first;` prevent-
//! unused statements, `declPrivate`/`isLoose` placement flags, and the splitting
//! of long functions by `--output-split-cfuncs` (a C++ compile-time concern).
//! The `CReset` assignments themselves (power-up value of each variable) are
//! semantic.
//!
//! Not ported: `` `systemc_ctor/`systemc_dtor `` sections (`insertSc`) are only
//! supported when the module has none; otherwise the pass panics, since their
//! text assembly needs `EmitCBaseVisitorConst::scSection` (V3EmitCBase.cpp:379)
//! and `EmitCUtil::prefixNameProtect`.

use std::collections::BTreeMap;

use carc_ast::{
    Ast, NodeId, NodeKind, VAccess, VBranchPred, VCStmtType, VSelfPointerText, VSystemCSectionType,
    Visitor,
};
use carc_util::FileLineId;

use crate::Ctx;
use crate::late_util::{
    dtype_set_void, dtype_table, make_stmt, new_assign, new_ccall, new_cfunc, new_const_u32,
    new_const_widthed, new_cstmt, new_if, new_var_ref, op_named,
};

/// V3CCtors.cpp:31 `VCtorType`.
#[derive(Clone, Copy, PartialEq, Eq)]
enum VCtorType {
    Module,
    Class,
    Coverage,
}

/// V3CCtors.cpp:49 `V3CCtorsBuilder`. C++ finishes the work in the destructor;
/// here `finish` must be called when the builder goes out of scope.
struct V3CCtorsBuilder {
    modp: NodeId,
    basename: String,
    ty: VCtorType,
    /// Created functions, latest is at back.
    new_functions: Vec<NodeId>,
    /// Number of statements output.
    num_stmts: i32,
    opts: CtorOpts,
}

/// The option values the pass needs, snapshotted so the visitor need not borrow `Ctx`.
#[derive(Clone, Copy)]
struct CtorOpts {
    /// `opt.outputSplitCFuncs()`
    output_split_cfuncs: i32,
    /// `opt.instrCountDpi()`
    instr_count_dpi: i32,
}

impl V3CCtorsBuilder {
    fn new(
        ast: &mut Ast,
        netlist: NodeId,
        modp: NodeId,
        basename: &str,
        ty: VCtorType,
        opts: CtorOpts,
    ) -> V3CCtorsBuilder {
        let mut b = V3CCtorsBuilder {
            modp,
            basename: basename.to_string(),
            ty,
            new_functions: Vec::new(),
            num_stmts: 0,
            opts,
        };
        // Expect coverage function to always exist, so must always create at least one.
        if ty == VCtorType::Coverage {
            let f = b.make_new_func(ast, netlist);
            b.new_functions.push(f);
        }
        b
    }

    // V3CCtors.cpp:57
    fn make_new_func(&mut self, ast: &mut Ast, _netlist: NodeId) -> NodeId {
        let func_num = self.new_functions.len();
        let func_name = format!("{}_{}", self.basename, func_num);
        let fl = ast.fileline(self.modp);
        let funcp = new_cfunc_with(ast, self.opts, fl, &func_name, "void");
        {
            let d = ast.c_func_data_mut(funcp);
            d.is_static = false;
            d.is_loose = self.ty != VCtorType::Class;
            d.keep_if_empty = true; // TODO relax
            d.decl_private = true;
            d.slow = self.ty != VCtorType::Class; // Only classes construct on fast path
        }
        if self.ty != VCtorType::Coverage {
            ast.module_data_mut(self.modp).ctor_var_reset = true;
        }
        let mut prevent_unused_stmt = "";
        if self.ty == VCtorType::Class {
            // EmitCUtil::symClassVar() (V3EmitCBase.h): "<prefix>__Syms* __restrict vlSymsp"
            ast.c_func_data_mut(funcp).arg_types = sym_class_var();
            prevent_unused_stmt = "(void)vlSymsp;  // Prevent unused variable warning";
        } else if self.ty == VCtorType::Coverage {
            ast.c_func_data_mut(funcp).arg_types = "bool first".to_string();
            prevent_unused_stmt = "(void)first;  // Prevent unused variable warning";
        }
        if !prevent_unused_stmt.is_empty() {
            let s = new_cstmt(ast, fl, prevent_unused_stmt);
            ast.add_op(funcp, 3, s);
        }
        ast.add_op(self.modp, 1, funcp);
        self.num_stmts = 0;
        funcp
    }

    // V3CCtors.cpp:84
    fn add(&mut self, ast: &mut Ast, netlist: NodeId, nodep: NodeId) {
        if self.new_functions.is_empty() {
            let f = self.make_new_func(ast, netlist);
            self.new_functions.push(f);
        }
        if self.opts.output_split_cfuncs != 0 && self.num_stmts > self.opts.output_split_cfuncs {
            let f = self.make_new_func(ast, netlist);
            self.new_functions.push(f);
        }
        let back = *self.new_functions.last().expect("function exists");
        ast.add_op(back, 3, nodep);
        self.num_stmts += 1;
    }

    // V3CCtors.cpp:104 `~V3CCtorsBuilder`
    fn finish(mut self, ast: &mut Ast, netlist: NodeId) {
        if self.new_functions.is_empty() {
        } else if self.new_functions.len() == 1 {
            // No split was necessary, rename the one function to the basename
            ast.c_func_data_mut(self.new_functions[0]).name = self.basename.clone();
        } else {
            // Split was necessary, create root function and call all others from that
            let root_funcp = self.make_new_func(ast, netlist);
            ast.c_func_data_mut(root_funcp).name = self.basename.clone();
            let fl = ast.fileline(self.modp);
            for funcp in self.new_functions.clone() {
                let callp = new_ccall(ast, fl, funcp);
                dtype_set_void(ast, netlist, callp);
                if self.ty == VCtorType::Class {
                    ast.c_call_data_mut(callp).arg_types = "vlSymsp".to_string();
                } else {
                    if self.ty == VCtorType::Coverage {
                        ast.c_call_data_mut(callp).arg_types = "first".to_string();
                    }
                    ast.c_call_data_mut(callp).self_pointer = VSelfPointerText::this();
                }
                let stmt = make_stmt(ast, callp);
                ast.add_op(root_funcp, 3, stmt);
            }
        }
    }
}

fn new_cfunc_with(ast: &mut Ast, c: CtorOpts, fl: FileLineId, name: &str, rtn: &str) -> NodeId {
    let f = ast.new_node(NodeKind::CFunc, fl);
    let d = ast.c_func_data_mut(f);
    d.name = name.to_string();
    d.rtn_type = rtn.to_string();
    d.is_method = true;
    d.is_const = carc_ast::VBoolOrUnknown::UNKNOWN; // Unknown until analyzed
    d.cost = c.instr_count_dpi;
    f
}

/// `EmitCUtil::symClassVar()` (V3EmitCBase.h): `<prefix>__Syms* __restrict vlSymsp`.
fn sym_class_var() -> String {
    // The model prefix is not available to the late tree passes; classes are the only user.
    "VSyms* __restrict vlSymsp".to_string()
}

/// V3CCtors.cpp:147 `CCtorsVisitor`.
struct CCtorsVisitor {
    netlist: NodeId,
    /// Current module.
    modp: Option<NodeId>,
    /// Current function.
    cfuncp: Option<NodeId>,
    /// Builder of `_ctor_var_reset`. Index into `builders` stack, `None` inside functions.
    var_resetp: Option<V3CCtorsBuilder>,
    /// Calls to `_ctor_var_reset`.
    ctor_calls: BTreeMap<NodeId, NodeId>,
    coverage: bool,
    opts: CtorOpts,
}

impl CCtorsVisitor {
    // V3CCtors.cpp:155
    fn insert_sc(&self, ast: &Ast, modp: NodeId, ty: VSystemCSectionType) {
        let mut cur = op_named(ast, modp, "scSectionsp");
        while let Some(n) = cur {
            if ast.system_c_section_data(n).section_type == ty {
                unimplemented!(
                    "V3CCtors insertSc: `systemc_ctor/`systemc_dtor sections (see module doc)"
                );
            }
            cur = ast.next(n);
        }
    }
}

impl Visitor for CCtorsVisitor {
    // V3CCtors.cpp:166
    fn visit_node_module(&mut self, ast: &mut Ast, nodep: NodeId) {
        let netlist = self.netlist;
        if Some(nodep) == ast.netlist_data(netlist).const_pool_pkgp {
            return; // Special emit rules
        }
        let is_class = ast.kind(nodep) == NodeKind::Class;
        if is_class && ast.class_data(nodep).interface_class {
            // Interface class may only have pure virtuals and params which do not need cctor reset
            return;
        }
        let saved_modp = self.modp.replace(nodep);
        let saved_var_reset = self.var_resetp.take();
        let var_reset = V3CCtorsBuilder::new(
            ast,
            netlist,
            nodep,
            "_ctor_var_reset",
            if is_class {
                VCtorType::Class
            } else {
                VCtorType::Module
            },
            self.opts,
        );
        self.var_resetp = Some(var_reset);
        ast.iterate_children(self, nodep);

        if self.coverage {
            let mut configure_coverage = V3CCtorsBuilder::new(
                ast,
                netlist,
                nodep,
                "_configure_coverage",
                VCtorType::Coverage,
                self.opts,
            );
            let mut cur = op_named(ast, nodep, "stmtsp");
            while let Some(np) = cur {
                let nextp = ast.next(np);
                if ast.kind(np).is_node_cover_decl() {
                    assert!(
                        !is_class,
                        "NodeCoverDecl should be in class's package, not class itself"
                    );
                    let coverp = ast.unlink_fr_back_nolink(np);
                    configure_coverage.add(ast, netlist, coverp);
                }
                cur = nextp;
            }
            configure_coverage.finish(ast, netlist);
        }
        if is_class {
            let fl = ast.fileline(nodep);
            let funcp = new_cfunc_with(ast, self.opts, fl, "~", "");
            let extended = ast.class_data(nodep).extended;
            {
                let d = ast.c_func_data_mut(funcp);
                d.is_destructor = true;
                d.is_static = false;
                // If can be referred to by base pointer, need virtual delete
                d.is_virtual = extended;
                d.slow = false;
            }
            self.insert_sc(ast, nodep, VSystemCSectionType::DTOR);
            ast.add_op(nodep, 1, funcp);
        }
        // ~V3CCtorsBuilder of var_reset
        if let Some(b) = self.var_resetp.take() {
            b.finish(ast, netlist);
        }
        self.var_resetp = saved_var_reset;
        self.modp = saved_modp;
    }

    // V3CCtors.cpp:206
    fn visit_c_func(&mut self, ast: &mut Ast, nodep: NodeId) {
        let saved_var_reset = self.var_resetp.take();
        let saved_cfunc = self.cfuncp.replace(nodep);
        ast.iterate_children(self, nodep);
        if ast.c_func_data(nodep).name == "new" {
            let modp = self.modp.expect("new not under module");
            self.insert_sc(ast, modp, VSystemCSectionType::CTOR);
        }
        self.cfuncp = saved_cfunc;
        self.var_resetp = saved_var_reset;
    }

    // V3CCtors.cpp:216
    fn visit_c_stmt(&mut self, ast: &mut Ast, nodep: NodeId) {
        if ast.c_stmt_data(nodep).stmt_type == VCStmtType::CTOR_VAR_RESET_CALL {
            let modp = self.modp.expect("ctor_var_reset call not under module");
            self.ctor_calls.insert(nodep, modp);
        }
        ast.iterate_children(self, nodep);
    }

    // V3CCtors.cpp:223
    fn visit_var(&mut self, ast: &mut Ast, nodep: NodeId) {
        if needs_c_reset(ast, nodep) {
            let fl = ast.fileline(nodep);
            let lhs = new_var_ref(ast, fl, nodep, VAccess::WRITE);
            let creset = ast.new_node(NodeKind::CReset, fl);
            ast.c_reset_data_mut(creset).constructing = true;
            ast.dtype_from(creset, nodep);
            let crstp = new_assign(ast, fl, lhs, creset);
            if self.var_resetp.is_some() {
                let netlist = self.netlist;
                let mut b = self.var_resetp.take().expect("checked");
                b.add(ast, netlist, crstp);
                self.var_resetp = Some(b);
            } else if self.cfuncp.is_some() {
                ast.add_next_here(nodep, crstp);
            } else {
                panic!("Var needs CReset but nowhere to place it");
            }
        }
    }

    // V3CCtors.cpp:238
    fn visit_node(&mut self, ast: &mut Ast, nodep: NodeId) {
        ast.iterate_children(self, nodep);
    }
}

/// `AstVar::needsCReset()` (V3AstNodeOther.h:2772).
fn needs_c_reset(ast: &Ast, varp: NodeId) -> bool {
    let d = ast.var_data(varp);
    let is_event = ast
        .basicp(varp)
        .is_some_and(|b| ast.basic_d_type_data(b).keyword == carc_ast::VBasicDTypeKwd::EVENT);
    !d.is_iface_parent
        && d.var_type != carc_ast::VVarType::IFACEREF
        && !d.no_reset
        && !d.var_type.is_param()
        && d.var_type != carc_ast::VVarType::STMTTEMP
        && !d.no_c_reset
        && !is_event
}

/// `V3CCtors::evalAsserts` (V3CCtors.cpp:253).
fn eval_asserts(ast: &mut Ast, netlist: NodeId, ctx: &Ctx) {
    let modp = op_named(ast, netlist, "modulesp").expect("netlist has no modules"); // Top module wrapper
    let fl = ast.fileline(modp);
    let funcp = new_cfunc(ast, ctx, fl, "_eval_debug_assertions", None, "void");
    {
        let d = ast.c_func_data_mut(funcp);
        d.decl_private = true;
        d.is_static = false;
        d.is_loose = true;
        d.keep_if_empty = true;
        d.slow = false;
        d.ifdef = "VL_DEBUG".to_string();
    }
    ast.add_op(modp, 1, funcp);
    let mut dtt = dtype_table(ast, netlist);
    let mut cur = op_named(ast, modp, "stmtsp");
    while let Some(np) = cur {
        cur = ast.next(np);
        if ast.kind(np) != NodeKind::Var {
            continue;
        }
        let varp = np;
        let (primary_io, direction, sc) = {
            let d = ast.var_data(varp);
            (d.primary_io, d.direction, d.sc)
        };
        let is_inish = primary_io && direction.is_non_output();
        if !(is_inish && !sc) {
            continue;
        }
        let Some(dt) = ast.dtype(varp).and_then(|d| ast.skip_refp_opt(d)) else {
            continue;
        };
        if ast.kind(dt) != NodeKind::BasicDType {
            continue;
        }
        let stored_width = ast.basic_width_align_bytes(dt) * 8;
        let last_word_width = ast.width(varp) % stored_width;
        if last_word_width == 0 {
            continue;
        }
        // if (signal & CONST(upper_non_clean_mask)) { fail; }
        let vfl = ast.fileline(varp);
        let vrefp = new_var_ref(ast, vfl, varp, VAccess::READ);
        ast.var_ref_data_mut(vrefp).self_pointer = VSelfPointerText::this();
        let mut newp = vrefp;
        if ast.is_wide(varp) {
            let c = new_const_u32(ast, &mut dtt, vfl, (ast.width_words(varp) - 1) as u32);
            let w = ast.new_node(NodeKind::WordSel, vfl);
            ast.set_op1p(w, newp);
            ast.set_op2p(w, c);
            // AstWordSel(fl, fromp, bitp): dtype is the 32-bit word type
            let word_dt = word_dtype(ast, &mut dtt, vfl);
            ast.set_dtype(w, Some(word_dt));
            newp = w;
        }
        let vl_mask = |w: i32| -> u64 { if w >= 64 { !0 } else { (1u64 << w) - 1 } };
        let value = vl_mask(stored_width) & !vl_mask(last_word_width);
        let mask = new_const_widthed(ast, &mut dtt, vfl, stored_width, value);
        let andp = ast.new_node(NodeKind::And, vfl);
        ast.set_op1p(andp, newp);
        ast.set_op2p(andp, mask);
        // AstAnd ctor: dtypeFrom(lhsp) (V3AstNodeExpr.h NodeBiComAsv)
        ast.dtype_from(andp, newp);
        let name = pretty_name(&ast.var_data(varp).name);
        let cs = new_cstmt(ast, vfl, &format!("Verilated::overWidthError(\"{name}\");"));
        let ifp = new_if(ast, vfl, andp, Some(cs), None);
        ast.if_data_mut(ifp).branch_pred = VBranchPred::UNLIKELY;
        ast.add_op(funcp, 3, ifp);
    }
}

/// `AstNode::prettyName()` for a plain name: `__DOT__` -> `.`.
fn pretty_name(name: &str) -> String {
    name.replace("__DOT__", ".")
}

fn word_dtype(ast: &mut Ast, dtt: &mut carc_ast::DTypeTable, fl: FileLineId) -> NodeId {
    // AstWordSel ctor: dtypeSetUInt32() (V3AstNodeExpr.h:4961)
    dtt.find_basic(ast, fl, carc_ast::VBasicDTypeKwd::UINT32)
}

/// `V3CCtors::cctorsAll` (V3CCtors.cpp:289).
pub fn cctors_all(ast: &mut Ast, netlist: NodeId, ctx: &mut Ctx) {
    eval_asserts(ast, netlist, ctx);
    let mut v = CCtorsVisitor {
        netlist,
        modp: None,
        cfuncp: None,
        var_resetp: None,
        ctor_calls: BTreeMap::new(),
        coverage: ctx.opts.flag("coverage"),
        opts: CtorOpts {
            output_split_cfuncs: ctx.opts.int("output-split-cfuncs").max(0) as i32,
            instr_count_dpi: ctx.opts.int("instr-count-dpi") as i32,
        },
    };
    ast.iterate_children(&mut v, netlist);
    // ~CCtorsVisitor: Remove CStmts to ctor_var_resets that are no longer needed
    for (&stmtp, &modp) in &v.ctor_calls {
        if !ast.module_data(modp).ctor_var_reset {
            let n = ast.unlink_fr_back_nolink(stmtp);
            ast.delete_tree(n);
        }
    }
}
