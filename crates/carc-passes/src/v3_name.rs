//! Port of V3Name.cpp (Verilator 5.053 rev 1838b6ed0)
//!
//! Final pass of naming before emit: `__PVT__` prefixes for non-exposed names, renaming of
//! symbols that clash with C++ keywords, struct member renames and scope name recomputation.
//!
//! Differences: `v3warn(SYMRSVDWORD)` is emitted without source context lines;
//! `AstNode::editCountInc` is the public `Ast::edit_count_inc`.

use carc_ast::{Ast, NodeId, NodeKind, UserGuard, Visitor};
use carc_util::{Code, Severity};

use crate::Ctx;
use crate::astutil::UniqueNames;
use crate::v3_language_words::is_keyword;

struct NameVisitor<'a> {
    ctx: &'a mut Ctx,
    // NODE STATE
    //  AstCell::user1()        -> bool.  Set true if already processed
    //  AstScope::user1()       -> bool.  Set true if already processed
    //  AstVar::user1()         -> bool.  Set true if already processed
    user1: UserGuard<1, bool>,
    // STATE - for current visit position (use VL_RESTORER)
    /// Current module
    modp: Option<NodeId>,
    /// Hierarchy-based renames
    name_stack: Vec<UniqueNames>,
}

impl NameVisitor<'_> {
    // V3Name.cpp:50
    fn rename_keyword_check(&mut self, ast: &mut Ast, nodep: NodeId) {
        let rsvd = is_keyword(ast.name(nodep));
        if !rsvd.is_empty() {
            let msg = format!("Symbol matches {rsvd}: {}", ast.pretty_name_q(nodep));
            let fl = ast.fileline(nodep);
            self.ctx
                .diag
                .emit(Severity::Warning, Some(Code::SYMRSVDWORD), fl, &msg);
            let newname = format!("__SYM__{}", ast.name(nodep));
            ast.set_name(nodep, newname);
            ast.edit_count_inc(nodep);
        }
    }

    // V3Name.cpp:61
    fn rename(&mut self, ast: &mut Ast, nodep: NodeId, add_pvt: bool) {
        if !self.user1.get(nodep) {
            // Not already done
            if add_pvt {
                let newname = format!("__PVT__{}", ast.name(nodep));
                ast.set_name(nodep, newname);
                ast.edit_count_inc(nodep);
            } else if ast.kind(nodep) == NodeKind::CFunc && ast.c_func_data(nodep).is_constructor {
            } else if self.ctx.opts.flag("emit-accessors")
                && ast.kind(nodep) == NodeKind::Var
                && Self::is_sig_public(self.ctx, ast, nodep)
            {
                let newname = format!("__Vm_sig_{}", ast.name(nodep));
                ast.set_name(nodep, newname);
                ast.edit_count_inc(nodep);
            } else {
                self.rename_keyword_check(ast, nodep);
            }
            self.user1.set(nodep, true);
        }
    }

    /// `AstVar::isSigPublic` (V3AstNodes.cpp:4610)
    fn is_sig_public(ctx: &Ctx, ast: &Ast, varp: NodeId) -> bool {
        let vd = ast.var_data(varp);
        (vd.sig_public || (ctx.opts.flag("public") && !vd.is_temp() && !vd.is_gen_var()))
            && !vd.is_iface_ref()
    }
}

impl Visitor for NameVisitor<'_> {
    // V3Name.cpp:78
    fn visit_node_module(&mut self, ast: &mut Ast, nodep: NodeId) {
        let saved = self.modp;
        self.modp = Some(nodep);
        ast.iterate_children(self, nodep);
        self.rename(ast, nodep, false);
        // Avoid clashing with the classes of the library model itself
        if ast.module_verilator_lib(nodep) {
            let n = format!("{}__Vlibstub", ast.name(nodep));
            ast.set_name(nodep, n);
        }
        self.modp = saved;
    }

    // Add __PVT__ to names of local signals
    // V3Name.cpp:88
    fn visit_var(&mut self, ast: &mut Ast, nodep: NodeId) {
        // Don't iterate... Don't need temps for RANGES under the Var.
        let not_top = self.modp.is_none_or(|m| ast.module_level(m) != 1);
        let is_process_member = self
            .modp
            .is_some_and(|m| ast.name(m) == "std__03a__03aprocess")
            && ast.name(nodep) == "m_process";
        let add_pvt = not_top
            && !Self::is_sig_public(self.ctx, ast, nodep)
            && !ast.var_data(nodep).func_local // Isn't exposed, and would mess up dpi import wrappers
            && !ast.var_data(nodep).is_temp() // Don't bother to rename internal signals
            // Special case, hardcoded m_process references in verilated_std.h and elsewhere
            && !is_process_member;
        self.rename(ast, nodep, add_pvt);
        ast.iterate_children(self, nodep);
    }

    fn visit_c_func(&mut self, ast: &mut Ast, nodep: NodeId) {
        if !self.user1.get(nodep) {
            ast.iterate_children(self, nodep);
            self.rename(ast, nodep, false);
        }
    }

    fn visit_var_ref(&mut self, ast: &mut Ast, nodep: NodeId) {
        if let Some(varp) = ast.var_ref_data(nodep).varp {
            ast.accept(self, varp);
        }
    }

    fn visit_cell(&mut self, ast: &mut Ast, nodep: NodeId) {
        if !self.user1.get(nodep) {
            let modp = ast.cell_data(nodep).modp.expect("cell modp");
            let add_pvt = !ast.mod_public(modp) && ast.kind(modp) != NodeKind::ClassPackage;
            self.rename(ast, nodep, add_pvt);
            ast.iterate_children(self, nodep);
        }
    }

    fn visit_node_u_or_struct_d_type(&mut self, ast: &mut Ast, nodep: NodeId) {
        let packed = match ast.kind(nodep) {
            NodeKind::StructDType => ast.struct_d_type_data(nodep).packed,
            _ => ast.union_d_type_data(nodep).packed,
        };
        if packed {
            self.name_stack
                .push(UniqueNames::with_add_suffix("", false));
            let top = self.name_stack.last_mut().unwrap();
            top.get("get");
            top.get("set");
        }
        ast.iterate_children(self, nodep);
        if packed {
            self.name_stack.pop();
        }
    }

    fn visit_member_d_type(&mut self, ast: &mut Ast, nodep: NodeId) {
        if !self.user1.get(nodep) {
            if !self.name_stack.is_empty() {
                // Packed member field
                self.rename_keyword_check(ast, nodep);
                let n = ast.name(nodep).to_string();
                let newname = self.name_stack.last_mut().unwrap().get(&n);
                ast.set_name(nodep, newname);
                self.user1.set(nodep, true);
            } else {
                self.rename(ast, nodep, true);
            }
            ast.iterate_children(self, nodep);
        }
    }

    fn visit_member_sel(&mut self, ast: &mut Ast, nodep: NodeId) {
        if !self.user1.get(nodep) {
            self.rename(ast, nodep, true);
            ast.iterate_children(self, nodep);
        }
    }

    fn visit_struct_sel(&mut self, ast: &mut Ast, nodep: NodeId) {
        if !self.user1.get(nodep) {
            self.rename(ast, nodep, true);
            ast.iterate_children(self, nodep);
        }
    }

    // V3Name.cpp:149
    fn visit_scope(&mut self, ast: &mut Ast, nodep: NodeId) {
        let old = self.user1.get(nodep);
        self.user1.set(nodep, true);
        if !old {
            let above_scopep = ast.scope_data(nodep).above_scopep;
            let above_cellp = ast.scope_data(nodep).above_cellp;
            if let Some(a) = above_scopep {
                ast.accept(self, a);
            }
            if let Some(c) = above_cellp {
                ast.accept(self, c);
            }
            // Always recompute name (as many levels above scope may have changed)
            // Same formula as V3Scope
            let is_class = self
                .modp
                .is_some_and(|m| matches!(ast.kind(m), NodeKind::Class | NodeKind::ClassPackage));
            let name = if above_scopep.is_none() {
                "TOP".to_string()
            } else if is_class {
                format!("TOP.{}", ast.name(self.modp.unwrap()))
            } else {
                format!(
                    "{}.{}",
                    ast.name(above_scopep.unwrap()),
                    ast.name(above_cellp.expect("aboveCellp"))
                )
            };
            ast.set_name(nodep, name);
            ast.edit_count_inc(nodep);
            ast.iterate_children(self, nodep);
        }
    }
}

/// `V3Name::nameAll` (V3Name.cpp:176)
pub fn name_all(ast: &mut Ast, netlist: NodeId, ctx: &mut Ctx) {
    let user1 = ast.user_in_use::<1, bool>();
    let mut v = NameVisitor {
        ctx,
        user1,
        modp: None,
        name_stack: Vec::new(),
    };
    ast.accept(&mut v, netlist);
}
