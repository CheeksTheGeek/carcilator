//! Port of V3Begin.cpp (Verilator 5.053 rev 1838b6ed0)
//!
//! Removal of named begin blocks. Ported: `BeginState`, `BeginVisitor`, `BeginRelinkVisitor`
//! and `V3Begin::debeginAll` (V3Begin.cpp:41-498).
//!
//! Not ported: `V3Begin::convertToWhile` and its helpers (V3Begin.cpp:500-746). Its only
//! caller besides `visit(AstForeach*)` is V3Width.cpp:6974 (lane p-width); every AstForeach
//! has already been converted by `width`, so `visit(AstForeach*)` can not be reached on
//! post-width trees (no FOREACH node survives in the `begin` stage inputs).

use std::collections::HashSet;

use carc_ast::{Ast, NodeId, NodeKind, UserGuard, VAccess, Visitor};
use carc_util::{Code, FileLineId, Severity};

use crate::Ctx;
use crate::astutil::{
    add_child, child, ftask_ref_inlined_dots, ftask_ref_taskp, new_assign,
    new_var_ref, prepend_child, set_ftask_ref_inlined_dots, vstring_dot,
};

/// `BeginState` (V3Begin.cpp:41). `user1` marks changed ftasks/vars.
struct BeginState {
    user1: UserGuard<1, bool>,
    any_func_in_begin: bool,
}

impl BeginState {
    /// `userMarkChanged`
    fn user_mark_changed(&mut self, nodep: NodeId) {
        self.user1.set(nodep, true);
        self.any_func_in_begin = true;
    }
}

fn dot(a: &str, b: &str) -> String {
    vstring_dot(a, "__DOT__", b)
}

/// `BeginVisitor` (V3Begin.cpp:60).
struct BeginVisitor<'a> {
    ctx: &'a mut Ctx,
    statep: &'a mut BeginState,
    modp: Option<NodeId>,
    inlinesp: Option<NodeId>,
    ftaskp: Option<NodeId>,
    procedurep: Option<NodeId>,
    liftedp: Option<NodeId>,
    display_scope: String,
    named_scope: String,
    ftask_named_scope: String,
    unnamed_scope: String,
    if_depth: i32,
    keep_begins: bool,
    /// Stands in for `fileline()->modifyWarnOff(IFDEPTH, true)` (V3Begin.cpp:426).
    ifdepth_warned: HashSet<FileLineId>,
}

impl BeginVisitor<'_> {
    /// `dotNames` (V3Begin.cpp:84)
    fn dot_names(&mut self, ast: &mut Ast, name: &str, fl: FileLineId, block_name: &str) {
        // If unneeded unnamed block, whatever that means :)
        if name.is_empty() {
            return;
        }
        // Create data for dotted variable resolution
        let mut dottedname = format!("{name}__DOT__"); // So always found
        while let Some(pos) = dottedname.find("__DOT__") {
            let ident = dottedname[..pos].to_string();
            dottedname = dottedname[pos + "__DOT__".len()..].to_string();
            self.display_scope = dot(&self.display_scope, &ident);
            self.named_scope = dot(&self.named_scope, &ident);
            self.unnamed_scope = dot(&self.unnamed_scope, &ident);
            // Create CellInline for dotted var resolution
            if self.ftaskp.is_none() {
                let inlinep = ast.new_node(NodeKind::CellInline, fl);
                let d = ast.cell_inline_data_mut(inlinep);
                d.name = self.unnamed_scope.clone();
                d.orig_mod_name = block_name.to_string();
                self.inlinesp = Some(match self.inlinesp {
                    None => inlinep,
                    some => ast.add_next(some, inlinep),
                });
            }
        }
    }

    /// `liftNode` (V3Begin.cpp:108)
    fn lift_node(&mut self, ast: &mut Ast, nodep: NodeId) {
        ast.unlink_fr_back_nolink(nodep);
        if self.ftaskp.is_some() {
            // AstBegin under ftask, just move into the ftask
            match self.liftedp {
                None => self.liftedp = Some(nodep),
                Some(l) => {
                    ast.add_next(Some(l), nodep);
                }
            }
        } else {
            // Move to module
            add_child(ast, self.modp.expect("modp"), "stmtsp", nodep);
        }
    }

    /// The `declsp` then `stmtsp` of a block, unlinked and joined (V3Begin.cpp:242-250).
    fn take_block_body(ast: &mut Ast, nodep: NodeId) -> Option<NodeId> {
        let mut addsp: Option<NodeId> = None;
        if let Some(declsp) = child(ast, nodep, "declsp") {
            ast.unlink_fr_back_with_next(declsp);
            addsp = Some(ast.add_next(addsp, declsp));
        }
        if let Some(stmtsp) = child(ast, nodep, "stmtsp") {
            ast.unlink_fr_back_with_next(stmtsp);
            addsp = Some(ast.add_next(addsp, stmtsp));
        }
        addsp
    }

    /// Cleanup of `visit(AstBegin*)` / `visit(AstNodeBlock*)` (V3Begin.cpp:237-256).
    fn cleanup_block(&mut self, ast: &mut Ast, nodep: NodeId) {
        if self.keep_begins {
            ast.set_name(nodep, "");
            return;
        }
        let addsp = Self::take_block_body(ast, nodep);
        match addsp {
            Some(a) => ast.replace_with(nodep, a),
            None => {
                ast.unlink_fr_back_nolink(nodep);
            }
        }
        ast.push_deletep(nodep);
    }

    fn block_common(&mut self, ast: &mut Ast, nodep: NodeId, keep: bool, block_name: &str) {
        let display = self.display_scope.clone();
        let named = self.named_scope.clone();
        let unnamed = self.unnamed_scope.clone();
        {
            let keep_saved = self.keep_begins;
            self.keep_begins = keep;
            let name = ast.name(nodep).to_string();
            self.dot_names(ast, &name, ast.fileline(nodep), block_name);
            ast.iterate_children(self, nodep);
            self.keep_begins = keep_saved;
        }
        // Cleanup
        self.cleanup_block(ast, nodep);
        self.display_scope = display;
        self.named_scope = named;
        self.unnamed_scope = unnamed;
    }
}

impl Visitor for BeginVisitor<'_> {
    // V3Begin.cpp:124
    fn visit_foreach(&mut self, ast: &mut Ast, id: NodeId) {
        let _ = ast;
        panic!(
            "V3Begin::convertToWhile not ported (foreach {id:?} survived width; see module docs)"
        );
    }

    // V3Begin.cpp:127
    fn visit_node_assign(&mut self, ast: &mut Ast, id: NodeId) {
        // Keep begin under assignment (in nodep->timingControlp())
        let saved = self.keep_begins;
        self.keep_begins = true;
        ast.iterate_children(self, id);
        self.keep_begins = saved;
    }

    // V3Begin.cpp:133
    fn visit_node_module(&mut self, ast: &mut Ast, id: NodeId) {
        let saved_modp = self.modp;
        self.modp = Some(id);
        // Rename it (e.g. class under a generate)
        if !self.unnamed_scope.is_empty() {
            let n = dot(&self.unnamed_scope, ast.name(id));
            ast.set_name(id, n);
            self.statep.user_mark_changed(id);
        }
        let display = std::mem::take(&mut self.display_scope);
        let named = std::mem::take(&mut self.named_scope);
        let unnamed = std::mem::take(&mut self.unnamed_scope);
        let saved_inlines = self.inlinesp.take();
        ast.iterate_children(self, id);
        // Must be parsed before any AstCells, so put them first
        if let Some(inl) = self.inlinesp {
            prepend_child(ast, id, "stmtsp", inl);
        }
        self.inlinesp = saved_inlines;
        self.display_scope = display;
        self.named_scope = named;
        self.unnamed_scope = unnamed;
        self.modp = saved_modp;
    }

    // V3Begin.cpp:151
    fn visit_node_procedure(&mut self, ast: &mut Ast, id: NodeId) {
        let saved = self.procedurep;
        self.procedurep = Some(id);
        ast.iterate_children(self, id);
        self.procedurep = saved;
    }

    // V3Begin.cpp:156
    fn visit_node_f_task(&mut self, ast: &mut Ast, id: NodeId) {
        // Rename it
        if !self.unnamed_scope.is_empty() {
            let n = dot(&self.unnamed_scope, ast.name(id));
            ast.set_name(id, n);
            self.statep.user_mark_changed(id);
        }
        // BEGIN wrapping a function rename that function, but don't affect
        // the inside function's variables.  We then restart with empty
        // naming; so that any begin's inside the function will rename
        // inside the function.
        let saved_display = self.display_scope.clone();
        let saved_ftaskp = self.ftaskp;
        let saved_liftedp = self.liftedp;
        let saved_ftask_named = std::mem::take(&mut self.ftask_named_scope);
        self.ftask_named_scope = self.named_scope.clone();
        let saved_named = std::mem::take(&mut self.named_scope);
        let saved_unnamed = std::mem::take(&mut self.unnamed_scope);
        self.display_scope = dot(&self.display_scope, ast.name(id));

        self.ftaskp = Some(id);
        self.liftedp = None;
        ast.iterate_children(self, id);
        // nodep->foreach(InitialStatic): move before the ftask
        let mut inits = Vec::new();
        collect_kind(ast, id, NodeKind::InitialStatic, &mut inits);
        for initp in inits {
            ast.unlink_fr_back_nolink(initp);
            ast.add_here_this_as_next(self.ftaskp.expect("ftaskp"), initp);
        }
        // Place lifted nodes at beginning of stmtsp, so Var nodes appear before referenced
        if let Some(l) = self.liftedp {
            prepend_child(ast, id, "stmtsp", l);
        }

        self.display_scope = saved_display;
        self.ftaskp = saved_ftaskp;
        self.liftedp = saved_liftedp;
        self.ftask_named_scope = saved_ftask_named;
        self.named_scope = saved_named;
        self.unnamed_scope = saved_unnamed;
    }

    // V3Begin.cpp:188
    fn visit_gen_block(&mut self, ast: &mut Ast, id: NodeId) {
        // GenBlocks were only useful in variable creation, change names and delete
        let display = self.display_scope.clone();
        let named = self.named_scope.clone();
        let unnamed = self.unnamed_scope.clone();
        assert!(
            !self.keep_begins,
            "Should be able to eliminate all AstGenBlock"
        );
        let name = ast.name(id).to_string();
        self.dot_names(ast, &name, ast.fileline(id), "__BEGIN__");
        if let Some(first) = child(ast, id, "itemsp") {
            ast.iterate_and_next(self, first);
        }
        // Replace node with body then delete
        if let Some(itemsp) = child(ast, id, "itemsp") {
            ast.unlink_fr_back_with_next(itemsp);
            ast.add_next_here(id, itemsp);
        }
        ast.unlink_fr_back_nolink(id);
        ast.push_deletep(id);
        self.display_scope = display;
        self.named_scope = named;
        self.unnamed_scope = unnamed;
    }

    // V3Begin.cpp:203
    fn visit_fork(&mut self, ast: &mut Ast, id: NodeId) {
        let name = ast.name(id).to_string();
        self.dot_names(ast, &name, ast.fileline(id), "__FORK__");
        if let Some(first) = child(ast, id, "stmtsp") {
            ast.iterate_and_next(self, first);
        }
        {
            // Keep begins in forks to group their statements together
            let saved = self.keep_begins;
            self.keep_begins = true;
            if let Some(first) = child(ast, id, "forksp") {
                ast.iterate_and_next(self, first);
            }
            self.keep_begins = saved;
        }
        let mut addsp: Option<NodeId> = None;
        if let Some(declsp) = child(ast, id, "declsp") {
            ast.unlink_fr_back_with_next(declsp);
            addsp = Some(ast.add_next(addsp, declsp));
        }
        if let Some(stmtsp) = child(ast, id, "stmtsp") {
            ast.unlink_fr_back_with_next(stmtsp);
            addsp = Some(ast.add_next(addsp, stmtsp));
        }
        if let Some(a) = addsp {
            ast.add_here_this_as_next(id, a);
        }
        ast.set_name(id, "");
    }

    // V3Begin.cpp:224
    fn visit_begin(&mut self, ast: &mut Ast, id: NodeId) {
        // Begin blocks were only useful in variable creation, change names and delete
        self.block_common(ast, id, false, "__BEGIN__");
    }

    // V3Begin.cpp:258
    fn visit_node_block(&mut self, ast: &mut Ast, id: NodeId) {
        let is_fork = ast.kind(id) == NodeKind::Fork;
        self.block_common(
            ast,
            id,
            is_fork,
            if is_fork { "__FORK__" } else { "__BEGIN__" },
        );
    }

    // V3Begin.cpp:293
    fn visit_var(&mut self, ast: &mut Ast, id: NodeId) {
        if self.statep.user1.get(id) {
            return;
        }
        self.statep.user1.set(id, true);
        // If static variable, move it outside a function.
        if ast.var_data(id).lifetime.is_static() && self.ftaskp.is_some() {
            let ftaskp = self.ftaskp.expect("ftaskp");
            let new_name = format!(
                "{}__Vstatic__{}",
                ast.name(ftaskp),
                dot(&self.unnamed_scope, ast.name(id))
            );
            if ast.var_data(id).is_io() {
                if ast.var_data(id).direction.is_ref() {
                    self.ctx.diag.emit(
                        Severity::Error,
                        None,
                        ast.fileline(id),
                        "It is illegal to use argument passing by reference for subroutines \
                         with a lifetime of static (IEEE 1800-2023 13.5.2)",
                    );
                }
                // Create a port that is used for passing value between argument and static
                // variable
                let portp = ast.clone_tree(id, false);
                ast.replace_with(id, portp);

                let fl = ast.fileline(id);
                if ast.var_data(id).is_input() || ast.var_data(id).is_inout() {
                    let l = new_var_ref(ast, fl, id, VAccess::WRITE);
                    let r = new_var_ref(ast, ast.fileline(portp), portp, VAccess::READ);
                    let init_assignp = new_assign(ast, fl, l, r);
                    ast.add_next_here(portp, init_assignp);
                }
                if ast.var_data(id).is_writable() {
                    let l = new_var_ref(ast, ast.fileline(portp), portp, VAccess::WRITE);
                    let r = new_var_ref(ast, fl, id, VAccess::READ);
                    let end_assignp = new_assign(ast, fl, l, r);
                    add_child(ast, ftaskp, "stmtsp", end_assignp);
                }
            } else {
                ast.unlink_fr_back_nolink(id);
            }
            ast.set_name(id, new_name);
            ast.add_here_this_as_next(ftaskp, id);
            ast.var_data_mut(id).func_local = false;
        } else if !self.unnamed_scope.is_empty() {
            // Rename it
            let n = dot(&self.unnamed_scope, ast.name(id));
            ast.set_name(id, n);
            self.statep.user_mark_changed(id);
            // Move it under enclosing tree
            self.lift_node(ast, id);
        }
    }

    // V3Begin.cpp:337
    fn visit_initial_automatic_stmt(&mut self, ast: &mut Ast, id: NodeId) {
        // Automatic sets go at the current location
        let stmtsp = child(ast, id, "stmtsp").expect("stmtsp");
        ast.unlink_fr_back_with_next(stmtsp);
        ast.replace_with(id, stmtsp);
        ast.push_deletep(id);
    }

    // V3Begin.cpp:342
    fn visit_initial_static_stmt(&mut self, ast: &mut Ast, id: NodeId) {
        // As we moved static variables, move static initializers too
        if self.statep.user1.get(id) {
            return; // Don't double-add text's
        }
        self.statep.user1.set(id, true);
        let was_underp = self.ftaskp.or(self.procedurep);
        if let Some(wasp) = was_underp {
            if let Some(stmtsp) = child(ast, id, "stmtsp") {
                ast.unlink_fr_back_with_next(stmtsp);
                let newp = ast.new_node(NodeKind::InitialStatic, ast.fileline(id));
                add_child(ast, newp, "stmtsp", stmtsp);
                ast.add_here_this_as_next(wasp, newp);
                ast.iterate_children(self, newp);
            }
            ast.unlink_fr_back_nolink(id);
            ast.push_deletep(id);
        } else {
            panic!("InitialStaticStmt under unexpected grand-parent");
        }
    }

    // V3Begin.cpp:359
    fn visit_typedef(&mut self, ast: &mut Ast, id: NodeId) {
        if !self.unnamed_scope.is_empty() {
            // Rename it
            let n = dot(&self.unnamed_scope, ast.name(id));
            ast.set_name(id, n);
            self.statep.user_mark_changed(id);
            // Move it under enclosing tree
            self.lift_node(ast, id);
        }
    }

    // V3Begin.cpp:368
    fn visit_cell(&mut self, ast: &mut Ast, id: NodeId) {
        if !self.named_scope.is_empty() {
            self.statep.user_mark_changed(id);
            // Rename it
            let n = dot(&self.named_scope, ast.name(id));
            ast.set_name(id, n);
            // Move to module
            ast.unlink_fr_back_nolink(id);
            add_child(ast, self.modp.expect("modp"), "stmtsp", id);
        }
        ast.iterate_children(self, id);
    }

    // V3Begin.cpp:381
    fn visit_var_x_ref(&mut self, ast: &mut Ast, id: NodeId) {
        let scope = if self.ftaskp.is_some() {
            &self.ftask_named_scope
        } else {
            &self.named_scope
        };
        if !scope.is_empty() && ast.var_x_ref_data(id).inlined_dots.is_empty() {
            ast.var_x_ref_data_mut(id).inlined_dots = scope.clone();
        }
    }

    // V3Begin.cpp:389
    fn visit_node_f_task_ref(&mut self, ast: &mut Ast, id: NodeId) {
        let scope = if self.ftaskp.is_some() {
            self.ftask_named_scope.clone()
        } else {
            self.named_scope.clone()
        };
        if !scope.is_empty() && ftask_ref_inlined_dots(ast, id).is_empty() {
            set_ftask_ref_inlined_dots(ast, id, &scope);
        }
        ast.iterate_children(self, id);
    }

    // V3Begin.cpp:398
    fn visit_scope_name(&mut self, ast: &mut Ast, id: NodeId) {
        // If there's a %m in the display text, we add a special node that will contain the name()
        // Similar code in V3Inline
        if self.statep.user1.get(id) {
            return; // Don't double-add text's
        }
        self.statep.user1.set(id, true);
        // DPI svGetScope doesn't include function name, but %m does
        let scname = if ast.scope_name_data(id).for_format {
            self.display_scope.clone()
        } else {
            self.named_scope.clone()
        };
        // To keep correct visual order, must add before exising
        if !scname.is_empty() {
            let d = ast.scope_name_data_mut(id);
            d.scope_attr = format!("__DOT__{}{}", scname, d.scope_attr);
        }
        ast.iterate_children(self, id);
    }

    // V3Begin.cpp:408
    fn visit_node_cover_decl(&mut self, ast: &mut Ast, id: NodeId) {
        // Don't need to fix path in coverage statements, they're not under
        // any BEGINs, but V3Coverage adds them all under the module itself.
        ast.iterate_children(self, id);
    }

    // V3Begin.cpp:413
    fn visit_case(&mut self, ast: &mut Ast, id: NodeId) {
        ast.iterate_children(self, id);
    }

    // V3Begin.cpp:415 - LINT CHECK
    fn visit_if(&mut self, ast: &mut Ast, id: NodeId) {
        // not AstNodeIf; other types not covered
        let saved_keep = self.keep_begins;
        self.keep_begins = false;
        // Check IFDEPTH warning - could be in other transform files if desire
        let saved_depth = self.if_depth;
        let opt_depth = self.ctx.opts.int("if-depth");
        let d = ast.if_data(id);
        let pragma = d.unique_pragma || d.unique0_pragma || d.priority_pragma;
        if self.if_depth == -1 || opt_depth < 1 {
            // Turned off
        } else if pragma {
            self.if_depth = -1;
        } else {
            self.if_depth += 1;
            if i64::from(self.if_depth) > opt_depth {
                let fl = ast.fileline(id);
                if self.ifdepth_warned.insert(fl) {
                    self.ctx.diag.emit(
                        Severity::Warning,
                        Some(Code::IFDEPTH),
                        fl,
                        "Deep 'if' statement; suggest unique/priority to avoid slow logic",
                    );
                }
                self.if_depth = -1;
            }
        }
        ast.iterate_children(self, id);
        self.if_depth = saved_depth;
        self.keep_begins = saved_keep;
    }

    // V3Begin.cpp:431
    fn visit_node(&mut self, ast: &mut Ast, id: NodeId) {
        let saved = self.keep_begins;
        self.keep_begins = false;
        ast.iterate_children(self, id);
        self.keep_begins = saved;
    }
}

/// Collect nodes of `kind` in the tree under (and including) `id`, not following `id`'s
/// own `nextp` (`AstNode::foreach`).
fn collect_kind(ast: &Ast, id: NodeId, kind: NodeKind, out: &mut Vec<NodeId>) {
    if ast.kind(id) == kind {
        out.push(id);
    }
    for n in 1..=4 {
        if let Some(first) = ast.op(id, n) {
            for c in ast.op_list_from(first) {
                collect_kind(ast, c, kind, out);
            }
        }
    }
}

/// `BeginRelinkVisitor` (V3Begin.cpp:448): replace tasks with new pointer.
struct BeginRelinkVisitor<'a> {
    statep: &'a BeginState,
}

impl Visitor for BeginRelinkVisitor<'_> {
    // V3Begin.cpp:456
    fn visit_node_f_task_ref(&mut self, ast: &mut Ast, id: NodeId) {
        let taskp = ftask_ref_taskp(ast, id).expect("unlinked");
        if self.statep.user1.get(taskp) {
            // It was converted
            let n = ast.name(taskp).to_string();
            ast.set_name(id, n);
        }
        ast.iterate_children(self, id);
    }

    // V3Begin.cpp:464
    fn visit_var_ref(&mut self, ast: &mut Ast, id: NodeId) {
        ast.iterate_children(self, id);
    }

    // V3Begin.cpp:470
    fn visit_iface_ref_d_type(&mut self, ast: &mut Ast, id: NodeId) {
        // May have changed cell names
        // TypeTable is always after all modules, so names are stable
        if let Some(cellp) = ast.iface_ref_d_type_data(id).cellp {
            let n = ast.name(cellp).to_string();
            ast.iface_ref_d_type_data_mut(id).cell_name = n;
        }
        ast.iterate_children(self, id);
    }
}

/// `V3Begin::debeginAll` (V3Begin.cpp:490).
pub fn debegin_all(ast: &mut Ast, netlist: NodeId, ctx: &mut Ctx) {
    let mut state = BeginState {
        user1: ast.user_in_use::<1, bool>(),
        any_func_in_begin: false,
    };
    {
        let mut v = BeginVisitor {
            ctx,
            statep: &mut state,
            modp: None,
            inlinesp: None,
            ftaskp: None,
            procedurep: None,
            liftedp: None,
            display_scope: String::new(),
            named_scope: String::new(),
            ftask_named_scope: String::new(),
            unnamed_scope: String::new(),
            if_depth: 0,
            keep_begins: false,
            ifdepth_warned: HashSet::new(),
        };
        ast.accept(&mut v, netlist);
    }
    if state.any_func_in_begin {
        let mut v = BeginRelinkVisitor { statep: &state };
        ast.accept(&mut v, netlist);
    }
    drop(state);
    ast.do_deletes();
}

