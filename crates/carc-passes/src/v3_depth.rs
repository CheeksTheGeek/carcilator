// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Port of V3Depth.cpp (Verilator 5.053 rev 1838b6ed0)
//!
//! Splits expressions nested more than `--comp-limit-parens` deep into
//! `__Vdeeptemp` statement temporaries, and marks functions containing user
//! C code as non-static.
//!
//! C++-emission-motivated: the deep-expression splitting (it only exists to keep
//! the host C++ compiler from choking on huge parenthesised expressions; with
//! the default limit of 240 it rarely fires). The non-static marking for
//! `CExprUser`/`CStmtUser` is semantic (they may reference `this`).

use carc_ast::{Ast, NodeId, VAccess, VVarType, Visitor};

use crate::Ctx;
use crate::late_util::{UniqueNames, new_assign, new_var, new_var_ref};

/// V3Depth.cpp:36 `DepthVisitor`.
struct DepthVisitor {
    comp_limit_parens: i64,
    /// Current block.
    cfuncp: Option<NodeId>,
    /// Current statement.
    stmtp: Option<NodeId>,
    /// How deep in an expression.
    depth: i32,
    /// Maximum depth in an expression.
    maxdepth: i32,
    /// For generating unique temporary variable names.
    temp_names: UniqueNames,
}

impl DepthVisitor {
    // V3Depth.cpp:47
    fn create_deep_temp(&mut self, ast: &mut Ast, nodep: NodeId) {
        let fl = ast.fileline(nodep);
        let name = self.temp_names.get_node(ast, Some(nodep));
        let dtypep = ast.dtype(nodep).expect("expression without dtype");
        let varp = new_var(ast, fl, VVarType::STMTTEMP, &name, dtypep);
        let cfuncp = self
            .cfuncp
            .expect("Deep expression not under a function");
        ast.add_op(cfuncp, 2, varp); // addVarsp
        // Replace node tree with reference to var
        let newp = new_var_ref(ast, fl, varp, VAccess::READ);
        ast.replace_with(nodep, newp);
        // Put assignment before the referencing statement
        let lhs = new_var_ref(ast, fl, varp, VAccess::WRITE);
        let assp = new_assign(ast, fl, lhs, nodep);
        ast.add_here_this_as_next(self.stmtp.expect("no statement"), assp);
    }

    // V3Depth.cpp:77 `visitStmt`
    fn visit_stmt(&mut self, ast: &mut Ast, nodep: NodeId) {
        let (s, d, m) = (self.stmtp, self.depth, self.maxdepth);
        self.stmtp = Some(nodep);
        self.depth = 0;
        self.maxdepth = 0;
        ast.iterate_children(self, nodep);
        self.stmtp = s;
        self.depth = d;
        self.maxdepth = m;
    }

    // V3Depth.cpp:105 `needNonStaticFunc`
    fn need_non_static_func(&mut self, ast: &mut Ast) {
        let cfuncp = self
            .cfuncp
            .expect("Non-static accessor not under a function");
        let d = ast.c_func_data(cfuncp);
        if d.is_static && !d.dpi_export_impl {
            ast.c_func_data_mut(cfuncp).is_static = false;
        }
    }
}

impl Visitor for DepthVisitor {
    // V3Depth.cpp:66
    fn visit_c_func(&mut self, ast: &mut Ast, nodep: NodeId) {
        let (c, d, m) = (self.cfuncp, self.depth, self.maxdepth);
        self.cfuncp = Some(nodep);
        self.depth = 0;
        self.maxdepth = 0;
        self.temp_names.reset();
        ast.iterate_children(self, nodep);
        self.cfuncp = c;
        self.depth = d;
        self.maxdepth = m;
    }
    // V3Depth.cpp:87
    fn visit_node_stmt(&mut self, ast: &mut Ast, nodep: NodeId) {
        self.visit_stmt(ast, nodep);
    }
    fn visit_s_format_arg(&mut self, ast: &mut Ast, nodep: NodeId) {
        ast.iterate_children(self, nodep); // Don't split
    }
    // Operators
    fn visit_node_termop(&mut self, _ast: &mut Ast, _nodep: NodeId) {}
    // V3Depth.cpp:90
    fn visit_node_expr(&mut self, ast: &mut Ast, nodep: NodeId) {
        // We have some operator defines that use 2 parens, so += 2.
        {
            let saved = self.depth;
            self.depth += 2;
            if self.depth > self.maxdepth {
                self.maxdepth = self.depth;
            }
            ast.iterate_children(self, nodep);
            self.depth = saved;
        }
        if self.stmtp.is_some()
            && self.comp_limit_parens >= 1 // Else compiler doesn't need it
            && i64::from(self.maxdepth - self.depth) > self.comp_limit_parens
            && !ast
                .back(nodep)
                .is_some_and(|b| ast.kind(b).is_node_stmt()) // Not much point if we're about to use it
        {
            self.maxdepth = self.depth;
            self.create_deep_temp(ast, nodep);
        }
    }
    // V3Depth.cpp:125
    fn visit_c_expr_user(&mut self, ast: &mut Ast, nodep: NodeId) {
        self.need_non_static_func(ast);
        ast.iterate_children(self, nodep);
    }
    fn visit_c_stmt_user(&mut self, ast: &mut Ast, nodep: NodeId) {
        self.need_non_static_func(ast);
        self.visit_stmt(ast, nodep);
    }
    // Default: Just iterate
    fn visit_var(&mut self, _ast: &mut Ast, _nodep: NodeId) {} // Don't hit varrefs under vars
    fn visit_node(&mut self, ast: &mut Ast, nodep: NodeId) {
        ast.iterate_children(self, nodep);
    }
}

/// `V3Depth::depthAll` (V3Depth.cpp:149).
pub fn depth_all(ast: &mut Ast, netlist: NodeId, ctx: &mut Ctx) {
    let mut v = DepthVisitor {
        comp_limit_parens: ctx.opts.int("comp-limit-parens"),
        cfuncp: None,
        stmtp: None,
        depth: 0,
        maxdepth: 0,
        temp_names: UniqueNames::new("__Vdeeptemp"),
    };
    ast.iterate_children(&mut v, netlist);
}
