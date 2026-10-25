//! Port of the scoped stage of V3LinkDot.cpp (Verilator 5.053 rev 1838b6ed0)
//!
//! `V3LinkDot::linkDotScope` (V3LinkDot.cpp:6841) runs `linkDotGuts(LDS_SCOPED)`: it builds the
//! symbol table of the scoped (flat) design, resolves the `AstAlias` statements created by
//! V3Inst (`LinkDotScopeVisitor`, :2699-2985), then runs `LinkDotResolveVisitor` over the tree.
//!
//! Ported subset (the effects visible on the designs of `tests/fixtures/linkdot_scoped`):
//! * `LinkDotScopeVisitor::visit(AstAlias)` (:2889-2925), `setVarAlias`, `getAlias`
//!   (:2711-2765): the disjoint-set of aliased `AstVarScope`s in `user2p`. A `VarXRef` alias item
//!   `dotted.name` is looked up as variable `name` of the scope `<current scope>.<dotted>`
//!   instead of through the symbol table (`findDotted`).
//! * Resolve `visit(AstCellInline)` (:4126), `visit(AstVarRef)` alias replacement (:5263),
//!   `visit(AstVarXRef)` in scope mode (:5333-5374, simple scope-name lookup), `visit(AstVarScope)`
//!   alias assignments (:5489), `visit(AstAssignW)` (:6738), and the relinking of unlinked
//!   `AstNodeFTaskRef`s (:5703, by name in the module, trying the inlined-dots prefixes).
//!
//! * Interface aliases: `visit(AstAliasScope)` deferral and `processAliasScope` (:2927-2985),
//!   `setIfaceAlias` (:2726), and the `AstModportVarRef` deletion of `LinkDotIfaceVisitor`
//!   (:3162-3210). Symbol lookups are by scope name: the alias target of an interface-reference
//!   variable `m` gives the scope of the interface instance in which `m.name` is then found.
//!   AliasScope with a non-VarRef rhs (inlined dots) and modport expressions panic/are unhandled.
//!
//! Not ported: the symbol table (`LinkDotState`) and general `findDotted`, dotted FTaskRef relinking, all error diagnostics, hier-block checks
//! (`errorHierNonPort`), virtual-interface repair, `FileLine::modifyStateInherit`, typedef/enum/
//! class/package symbols, and the primary/paramed stages. `AstVar::isForced()` is not modelled
//! by `carc-ast` and is taken as false.

use std::collections::{HashMap, HashSet};

use carc_ast::{Ast, NodeId, NodeKind, UserGuard, VAccess, VDirection, Visitor};

use crate::Ctx;
use crate::astutil::{child, children, ftask_ref_inlined_dots, ftask_ref_taskp};
use crate::v3_inst::{new_always_assign, propagate_attr_from};

/// All scopes of the design by name.
#[derive(Default)]
struct ScopeCollector {
    scopes: HashMap<String, NodeId>,
}

impl Visitor for ScopeCollector {
    fn visit_scope(&mut self, ast: &mut Ast, nodep: NodeId) {
        self.scopes.insert(ast.name(nodep).to_string(), nodep);
        ast.iterate_children(self, nodep);
    }
    fn visit_cell(&mut self, _ast: &mut Ast, _nodep: NodeId) {}
    fn visit_var(&mut self, _ast: &mut Ast, _nodep: NodeId) {}
}

/// Find the `AstVarScope` named `name` in the scope `scope_name`.
fn find_var_scope(
    ast: &Ast,
    scopes: &HashMap<String, NodeId>,
    scope_name: &str,
    name: &str,
) -> Option<NodeId> {
    let scopep = *scopes.get(scope_name)?;
    children(ast, scopep, "varsp").into_iter().find(|&vscp| {
        ast.var_scope_data(vscp)
            .varp
            .is_some_and(|v| ast.name(v) == name)
    })
}

/// `LinkDotScopeVisitor::getAlias` (V3LinkDot.cpp:2713).
fn get_alias(user2: &mut UserGuard<2, Option<NodeId>>, vscp: NodeId) -> NodeId {
    match user2.get(vscp) {
        Some(a) if a != vscp => {
            let aliasp = get_alias(user2, a);
            user2.set(vscp, Some(aliasp));
            aliasp
        }
        _ => vscp,
    }
}

struct LinkDotScopeVisitor<'a> {
    user2: &'a mut UserGuard<2, Option<NodeId>>,
    scopes: &'a HashMap<String, NodeId>,
    /// The current scope
    scopep: Option<NodeId>,
    /// Deferred AliasScope processing - must be done outer-to-inner for correct alias resolution
    deferred_alias_scopes: Vec<(NodeId, NodeId)>,
    /// Interfaces having a Scope (their modports are resolved, then their ModportVarRefs deleted)
    iface_mods: Vec<NodeId>,
}

impl LinkDotScopeVisitor<'_> {
    /// `setIfaceAlias` (V3LinkDot.cpp:2726)
    fn set_iface_alias(&mut self, ast: &Ast, vscp: NodeId, aliasp: NodeId) {
        let is_iface = |v: NodeId| {
            let varp = ast.var_scope_data(v).varp.expect("varp");
            ast.var_data(varp).is_iface_ref()
        };
        assert!(is_iface(vscp), "Interface alias of non-interface");
        assert!(is_iface(aliasp), "Interface alias of non-interface");
        let a = get_alias(self.user2, vscp);
        let b = get_alias(self.user2, aliasp);
        self.user2.set(a, Some(b));
    }

    /// `processAliasScope` (V3LinkDot.cpp:2951); the symbol lookups are by scope name.
    fn process_alias_scope(&mut self, ast: &mut Ast, nodep: NodeId, scopep: NodeId) {
        let cur_name = ast.name(scopep).to_string();
        let rhsp = child(ast, nodep, "rhsp").expect("rhsp");
        let lhsp = child(ast, nodep, "lhsp").expect("lhsp");
        assert!(
            ast.kind(rhsp) == NodeKind::VarRef,
            "Unsupported: Non VarRef attached to interface pin (VarXRef/inlined rhs not ported)"
        );
        let rhs_vscp = ast.var_ref_data(rhsp).var_scopep.expect("rhs VarScope");
        let lhs_vscp = if ast.kind(lhsp) == NodeKind::VarXRef {
            let d = ast.var_x_ref_data(lhsp);
            let scope_name = format!("{cur_name}.{}", d.dotted);
            let name = d.name.clone();
            find_var_scope(ast, self.scopes, &scope_name, &name)
                .unwrap_or_else(|| panic!("No symbol for interface alias lhs: {scope_name}.{name}"))
        } else {
            assert_eq!(ast.kind(lhsp), NodeKind::VarRef);
            ast.var_ref_data(lhsp).var_scopep.expect("lhs VarScope")
        };
        self.set_iface_alias(ast, lhs_vscp, rhs_vscp);
        // We have stored the link, we don't need these any more
        ast.unlink_fr_back_nolink(nodep);
        ast.delete_tree(nodep);
    }

    /// `processDeferredAliasScopes` (V3LinkDot.cpp:2972): shallower scopes first.
    fn process_deferred_alias_scopes(&mut self, ast: &mut Ast) {
        let depth = |ast: &Ast, mut s: NodeId| {
            let mut d = 0;
            while let Some(a) = ast.scope_data(s).above_scopep {
                d += 1;
                s = a;
            }
            d
        };
        let mut list = std::mem::take(&mut self.deferred_alias_scopes);
        list.sort_by_key(|&(_, s)| depth(ast, s));
        for (nodep, scopep) in list {
            self.process_alias_scope(ast, nodep, scopep);
        }
    }

    /// `LinkDotIfaceVisitor::visit(AstModportVarRef)` end (V3LinkDot.cpp:3205): "Done with
    /// AstModportVarRef", deleted to prevent problems if the pointed-to variable is dead-deleted.
    fn delete_modport_var_refs(&mut self, ast: &mut Ast) {
        let mods = std::mem::take(&mut self.iface_mods);
        for modp in mods {
            for mp in children(ast, modp, "stmtsp") {
                if ast.kind(mp) != NodeKind::Modport {
                    continue;
                }
                for item in children(ast, mp, "varsp") {
                    if ast.kind(item) == NodeKind::ModportVarRef {
                        ast.unlink_fr_back_nolink(item);
                        ast.push_deletep(item);
                    }
                }
            }
        }
    }
}

impl LinkDotScopeVisitor<'_> {
    /// `setVarAlias` (V3LinkDot.cpp:2740)
    fn set_var_alias(&mut self, ast: &Ast, ap: NodeId, bp: NodeId) {
        let ap = get_alias(self.user2, ap);
        let bp = get_alias(self.user2, bp);
        if ap == bp {
            return;
        }
        let a_wins = {
            let a_varp = ast.var_scope_data(ap).varp.expect("varp");
            let b_varp = ast.var_scope_data(bp).varp.expect("varp");
            let (a, b) = (ast.var_data(a_varp), ast.var_data(b_varp));
            assert!(
                !a.is_iface_ref() && !b.is_iface_ref(),
                "Variable alias of interface"
            );
            assert!(!a.primary_io || !b.primary_io, "Alias of two primary IOs");
            if b.primary_io {
                false
            } else if a.primary_io {
                true
            } else {
                // isForced() is not modelled (both false); isSigPublic
                let a_pub = a.sig_public && !a.is_iface_ref();
                let b_pub = b.sig_public && !b.is_iface_ref();
                if a_pub != b_pub {
                    a_pub
                } else if a.direction != VDirection::OUTPUT {
                    false
                } else {
                    // Is 'ap' strictly below 'bp' in the hierarchy
                    let target = ast.var_scope_data(bp).scopep;
                    let mut scopep = ast
                        .var_scope_data(ap)
                        .scopep
                        .and_then(|s| ast.scope_data(s).above_scopep);
                    let mut found = false;
                    while let Some(s) = scopep {
                        if Some(s) == target {
                            found = true;
                            break;
                        }
                        scopep = ast.scope_data(s).above_scopep;
                    }
                    found
                }
            }
        };
        if a_wins {
            self.user2.set(bp, Some(ap));
        } else {
            self.user2.set(ap, Some(bp));
        }
    }
}

impl Visitor for LinkDotScopeVisitor<'_> {
    // V3LinkDot.cpp:2769 (backwards, as packages must come before their users)
    fn visit_netlist(&mut self, ast: &mut Ast, nodep: NodeId) {
        let mut mods = children(ast, nodep, "modulesp");
        mods.reverse();
        for m in mods {
            ast.accept(self, m);
        }
    }
    // V3LinkDot.cpp:2773
    fn visit_scope(&mut self, ast: &mut Ast, nodep: NodeId) {
        let saved = self.scopep;
        if let Some(m) = ast.scope_data(nodep).modp
            && ast.kind(m) == NodeKind::Iface
            && !self.iface_mods.contains(&m)
        {
            self.iface_mods.push(m);
        }
        self.scopep = Some(nodep);
        ast.iterate_children(self, nodep);
        self.scopep = saved;
    }
    // V3LinkDot.cpp:2889
    fn visit_alias(&mut self, ast: &mut Ast, nodep: NodeId) {
        let cur_name = ast
            .name(self.scopep.expect("Alias outside Scope"))
            .to_string();
        let mut alias_vscp: Option<NodeId> = None;
        for itemp in children(ast, nodep, "itemsp") {
            let vscp = if ast.kind(itemp) == NodeKind::VarRef {
                ast.var_ref_data(itemp).var_scopep
            } else {
                // Reaches into the scope of an instance, look it up by name
                let d = ast.var_x_ref_data(itemp);
                let scope_name = format!("{cur_name}.{}", d.dotted);
                let name = d.name.clone();
                find_var_scope(ast, self.scopes, &scope_name, &name)
                    .or_else(|| panic!("No symbol for alias item: {scope_name}.{name}"))
            };
            let vscp = vscp.expect("VarScope unset");
            match alias_vscp {
                Some(a) => self.set_var_alias(ast, a, vscp),
                None => alias_vscp = Some(vscp),
            }
        }
        ast.iterate_children(self, nodep);
        ast.unlink_fr_back_nolink(nodep);
        ast.push_deletep(nodep);
    }
    // V3LinkDot.cpp:2927
    fn visit_alias_scope(&mut self, _ast: &mut Ast, nodep: NodeId) {
        // Defer AliasScope processing - must process outer scopes before inner ones
        let scopep = self.scopep.expect("AliasScope outside Scope");
        self.deferred_alias_scopes.push((nodep, scopep));
    }
    fn visit_cell(&mut self, _ast: &mut Ast, _nodep: NodeId) {}
    fn visit_var(&mut self, _ast: &mut Ast, _nodep: NodeId) {}
}

struct LinkDotResolveVisitor<'a> {
    user2: &'a mut UserGuard<2, Option<NodeId>>,
    scopes: &'a HashMap<String, NodeId>,
    /// `AstAssignW::user2()`: created for alias handling
    alias_assignws: HashSet<NodeId>,
    /// Replace VarScope with an alias. Used in the handling of AstAlias
    replace_with_alias: bool,
    /// The current module
    modp: Option<NodeId>,
    /// The current scope
    scopep: Option<NodeId>,
}

impl LinkDotResolveVisitor<'_> {
    /// Relink an `AstNodeFTaskRef` that has no task yet (V3LinkDot.cpp:5703, no dotted refs).
    fn link_ftask_ref(&mut self, ast: &mut Ast, nodep: NodeId) {
        if ftask_ref_taskp(ast, nodep).is_some() {
            return;
        }
        let dotted_empty = match ast.kind(nodep) {
            NodeKind::FuncRef => ast.func_ref_data(nodep).dotted.is_empty(),
            NodeKind::TaskRef => ast.task_ref_data(nodep).dotted.is_empty(),
            _ => return,
        };
        let Some(modp) = self.modp else { return };
        if !dotted_empty {
            return;
        }
        let name = ast.name(nodep).to_string();
        let mut prefix = ftask_ref_inlined_dots(ast, nodep).to_string();
        // V3Scope moves the tasks/functions into the Scope's blocksp
        let mut stmts = match self.scopep {
            Some(scopep) => children(ast, scopep, "blocksp"),
            None => Vec::new(),
        };
        stmts.extend(children(ast, modp, "stmtsp"));
        let find = |ast: &Ast, n: &str| {
            stmts
                .iter()
                .copied()
                .find(|&s| ast.kind(s).is_node_f_task() && ast.name(s) == n)
        };
        // findSymPrefixed: try the inlined prefix, then strip trailing components
        let taskp = loop {
            let cand = if prefix.is_empty() {
                name.clone()
            } else {
                format!("{prefix}__DOT__{name}")
            };
            if let Some(t) = find(ast, &cand) {
                break Some(t);
            }
            if prefix.is_empty() {
                break None;
            }
            prefix = match prefix.rfind("__DOT__") {
                Some(p) => prefix[..p].to_string(),
                None => String::new(),
            };
        };
        if let Some(taskp) = taskp {
            match ast.kind(nodep) {
                NodeKind::FuncRef => ast.func_ref_data_mut(nodep).taskp = Some(taskp),
                _ => ast.task_ref_data_mut(nodep).taskp = Some(taskp),
            }
        }
    }
}

impl Visitor for LinkDotResolveVisitor<'_> {
    // V3LinkDot.cpp:4090
    fn visit_netlist(&mut self, ast: &mut Ast, nodep: NodeId) {
        let mut mods = children(ast, nodep, "modulesp");
        mods.reverse();
        for m in mods {
            ast.accept(self, m);
        }
    }
    fn visit_type_table(&mut self, _ast: &mut Ast, _nodep: NodeId) {}
    // V3LinkDot.cpp:4095
    fn visit_node_module(&mut self, ast: &mut Ast, nodep: NodeId) {
        let saved = self.modp;
        self.modp = Some(nodep);
        ast.iterate_children(self, nodep);
        self.modp = saved;
    }
    // V3LinkDot.cpp:4116
    fn visit_scope(&mut self, ast: &mut Ast, nodep: NodeId) {
        let (saved_s, saved_m) = (self.scopep, self.modp);
        self.scopep = Some(nodep);
        if let Some(m) = ast.scope_data(nodep).modp {
            self.modp = Some(m);
        }
        ast.iterate_children(self, nodep);
        self.scopep = saved_s;
        self.modp = saved_m;
    }
    // V3LinkDot.cpp:4126
    fn visit_cell_inline(&mut self, ast: &mut Ast, nodep: NodeId) {
        ast.unlink_fr_back_nolink(nodep);
        ast.push_deletep(nodep);
    }
    // V3LinkDot.cpp:5230
    fn visit_var_ref(&mut self, ast: &mut Ast, nodep: NodeId) {
        ast.iterate_children(self, nodep);
        let vscp = ast.var_ref_data(nodep).var_scopep;
        if let Some(vscp) = vscp
            && self.user2.get(vscp) != Some(vscp)
            && self.replace_with_alias
        {
            let vscp = get_alias(self.user2, vscp);
            let varp = ast.var_scope_data(vscp).varp;
            let d = ast.var_ref_data_mut(nodep);
            d.varp = varp;
            d.var_scopep = Some(vscp);
            // AstVarRef::varp(AstVar*) does dtypeFrom(varp)
            ast.dtype_from(nodep, varp.expect("varp"));
        }
    }
    // V3LinkDot.cpp:5271 (scope mode)
    fn visit_var_x_ref(&mut self, ast: &mut Ast, nodep: NodeId) {
        let Some(scopep) = self.scopep else { return };
        let d = ast.var_x_ref_data(nodep);
        let scope_name = format!("{}.{}", ast.name(scopep), d.dotted);
        let name = d.name.clone();
        let access: VAccess = d.access;
        // A dotted name that is an interface-reference variable of this scope: continue in the
        // scope of the interface instance it is aliased to (SAMN_IFTOP alias).
        let via_iface = if d.dotted.contains('.') || d.dotted.is_empty() {
            None
        } else {
            find_var_scope(ast, self.scopes, ast.name(scopep), &d.dotted)
                .filter(|&m| {
                    let v = ast.var_scope_data(m).varp.expect("varp");
                    ast.var_data(v).is_iface_ref()
                })
                .map(|m| get_alias(self.user2, m))
                .and_then(|t| ast.var_scope_data(t).scopep)
                .and_then(|sc| find_var_scope(ast, self.scopes, ast.name(sc), &name))
        };
        let Some(mut vscp) =
            via_iface.or_else(|| find_var_scope(ast, self.scopes, &scope_name, &name))
        else {
            // Unresolved here (needs the symbol table); left as is.
            return;
        };
        if self.user2.get(vscp).is_some() && self.replace_with_alias {
            vscp = get_alias(self.user2, vscp);
        }
        let fl = ast.fileline(nodep);
        let newp = ast.new_var_ref_vscp(fl, vscp, access);
        ast.replace_with(nodep, newp);
        ast.push_deletep(nodep);
    }
    // V3LinkDot.cpp:5489
    fn visit_var_scope(&mut self, ast: &mut Ast, nodep: NodeId) {
        ast.iterate_children(self, nodep);
        let aliasp = get_alias(self.user2, nodep);
        let varp = ast.var_scope_data(nodep).varp.expect("varp");
        if aliasp != nodep && !ast.var_data(varp).is_iface_ref() {
            // Aliased variable might still be references from outside, eg through the VPI,
            // and is traced, so we need the value to propagate.
            let fl = ast.fileline(nodep);
            let lhs = ast.new_var_ref_vscp(fl, nodep, VAccess::WRITE);
            let rhs = ast.new_var_ref_vscp(fl, aliasp, VAccess::READ);
            let assignp = ast.new_node_assign(NodeKind::AssignW, fl, lhs, rhs);
            self.alias_assignws.insert(assignp);
            let alwaysp = new_always_assign(ast, assignp);
            let scopep = ast.var_scope_data(nodep).scopep.expect("scopep");
            crate::astutil::add_child(ast, scopep, "blocksp", alwaysp);
            // Propagate attributes of the replaced variable (modifyStateInherit not ported)
            let alias_varp = ast.var_scope_data(aliasp).varp.expect("varp");
            propagate_attr_from(ast, alias_varp, varp);
        }
    }
    // V3LinkDot.cpp:5515
    fn visit_func_ref(&mut self, ast: &mut Ast, nodep: NodeId) {
        ast.iterate_children(self, nodep);
        self.link_ftask_ref(ast, nodep);
    }
    fn visit_task_ref(&mut self, ast: &mut Ast, nodep: NodeId) {
        ast.iterate_children(self, nodep);
        self.link_ftask_ref(ast, nodep);
    }
    // V3LinkDot.cpp:6738
    fn visit_assign_w(&mut self, ast: &mut Ast, nodep: NodeId) {
        let saved = self.replace_with_alias;
        if self.alias_assignws.contains(&nodep) {
            self.replace_with_alias = false;
        }
        ast.iterate_children(self, nodep);
        self.replace_with_alias = saved;
    }
}

/// `V3LinkDot::linkDotScope` (V3LinkDot.cpp:6841).
pub fn link_dot_scope(ast: &mut Ast, netlist: NodeId, _ctx: &mut Ctx) {
    let mut collector = ScopeCollector::default();
    ast.accept(&mut collector, netlist);
    let mut user2 = ast.user_in_use::<2, Option<NodeId>>();
    {
        let mut v = LinkDotScopeVisitor {
            user2: &mut user2,
            scopes: &collector.scopes,
            scopep: None,
            deferred_alias_scopes: Vec::new(),
            iface_mods: Vec::new(),
        };
        ast.accept(&mut v, netlist);
        // Process deferred AliasScopes in outer-to-inner order
        v.process_deferred_alias_scopes(ast);
        v.delete_modport_var_refs(ast);
    }
    let mut v = LinkDotResolveVisitor {
        user2: &mut user2,
        scopes: &collector.scopes,
        alias_assignws: HashSet::new(),
        replace_with_alias: true,
        modp: None,
        scopep: None,
    };
    ast.accept(&mut v, netlist);
}
