//! Port of V3LinkLevel.cpp (Verilator 5.053 rev 1838b6ed0)
//!
//! Ported: `wrapTop`, `wrapTopCell`, `nonWrapTop` (V3LinkLevel.cpp:165-389).
//! Not ported here: `modSortByLevel` / `timescaling` (V3LinkLevel.cpp:39-160), which
//! belong to the `cellsort` stage.

use carc_ast::names::{encode_name, pretty_name};
use carc_ast::{Ast, NodeId, NodeKind, VAccess, VVarType};
use carc_util::{Code, Severity};
use std::collections::HashSet;

use crate::Ctx;
use crate::astutil::{
    add_child, child, children, modules, new_cell, new_module, new_pin, new_var, new_var_ref,
};

/// `AstNodeModule::isTop()` (V3AstNodeOther.h:400).
fn is_top(ast: &Ast, modp: NodeId) -> bool {
    ast.module_level(modp) == 1
}

/// `AstVar::subDTypep()`: `dtypep() ? dtypep() : childDTypep()`.
fn sub_dtypep(ast: &Ast, varp: NodeId) -> Option<NodeId> {
    ast.dtype(varp).or_else(|| child(ast, varp, "childDTypep"))
}

fn ref_warning(ast: &Ast, ctx: &mut Ctx, varp: NodeId) {
    let d = ast.var_data(varp);
    if d.is_ref() || d.is_const_ref() {
        let msg = format!(
            "Unsupported: ref/const ref as primary input/output: '{}'",
            pretty_name(ast.name(varp))
        );
        ctx.diag.emit(
            Severity::Warning,
            Some(Code::E_UNSUPPORTED),
            ast.fileline(varp),
            &msg,
        );
    }
}

/// `V3LinkLevel::wrapTop` (V3LinkLevel.cpp:165).
pub fn wrap_top(ast: &mut Ast, rootp: NodeId, ctx: &mut Ctx) {
    // We do ONLY the top module
    let mods = modules(ast, rootp);
    let Some(&oldmodp) = mods.first() else {
        return; // Later V3LinkDot will warn
    };
    let old_name = ast.name(oldmodp).to_string();
    ast.netlist_data_mut(rootp).resolved_top_module_name = old_name;

    let libname = ast.module_libname(oldmodp);
    let newmodp = new_module(ast, ast.fileline(oldmodp), "$root", &libname);
    let enc = encode_name(ast.name(newmodp)); // so origName is nice
    ast.set_name(newmodp, enc);
    // Make the new module first in the list
    ast.unlink_fr_back_with_next(oldmodp);
    ast.add_next(Some(newmodp), oldmodp);
    ast.set_module_depth(newmodp, 1);
    ast.set_module_level(newmodp, 1);
    ast.set_mod_public(newmodp, true);
    // newmodp->protect(false): no `protect` member in the port (V3Options protect
    // is never enabled by the reference runs).
    let ts = ast.module_timeunit(oldmodp);
    ast.set_module_timeunit(newmodp, ts);
    add_child(ast, rootp, "modulesp", newmodp);

    // TODO the module creation above could be done after linkcells, but
    // the rest must be done after data type resolution
    wrap_top_cell(ast, rootp, ctx);

    // Instantiate all packages under the top wrapper
    // This way all later SCOPE based optimizations can ignore packages
    for modp in modules(ast, rootp) {
        if ast.kind(modp) == NodeKind::Package {
            let fl = ast.fileline(modp);
            let name = ast.name(modp).to_string();
            let cellp = new_cell(ast, fl, fl, &name, &name);
            ast.cell_data_mut(cellp).modp = Some(modp);
            add_child(ast, newmodp, "stmtsp", cellp);
        }
    }

    // All modules and hier-classes except one we created are now a level deeper
    for modp in all_node_modules(ast, rootp) {
        if modp != newmodp && ast.module_level(modp) != 0 {
            let l = ast.module_level(modp);
            ast.set_module_level(modp, 1 + l);
        }
    }
}

/// `rootp->foreach([&](AstNodeModule*) ...)`: every NodeModule in the tree, including
/// classes nested in modules/packages.
fn all_node_modules(ast: &Ast, rootp: NodeId) -> Vec<NodeId> {
    fn is_mod(k: NodeKind) -> bool {
        matches!(
            k,
            NodeKind::Class
                | NodeKind::ClassPackage
                | NodeKind::Iface
                | NodeKind::Module
                | NodeKind::NotFoundModule
                | NodeKind::Package
                | NodeKind::Primitive
        )
    }
    let mut out = Vec::new();
    let mut stack = vec![rootp];
    while let Some(n) = stack.pop() {
        if is_mod(ast.kind(n)) {
            out.push(n);
        }
        for i in (1..=4).rev() {
            for c in ast.op_list(n, i).into_iter().rev() {
                stack.push(c);
            }
        }
    }
    out
}

/// `V3LinkLevel::wrapTopCell` (V3LinkLevel.cpp:213).
fn wrap_top_cell(ast: &mut Ast, rootp: NodeId, ctx: &mut Ctx) {
    let mods = modules(ast, rootp);
    let newmodp = mods[0];
    assert!(is_top(ast, newmodp), "No TOP module found to insert under");
    let top_ifaces_supported = ctx.opts.lint_only && !ctx.opts.hierarchical;

    // Find all duplicate signal names (if multitop)
    let mut io_names: HashSet<String> = HashSet::new();
    let mut dup_names: HashSet<String> = HashSet::new();
    // For all modules, skipping over new top
    let tops: Vec<NodeId> = mods[1..]
        .iter()
        .copied()
        .take_while(|&m| is_top(ast, m))
        .collect();
    for &oldmodp in &tops {
        for subnodep in children(ast, oldmodp, "stmtsp") {
            if ast.kind(subnodep) != NodeKind::Var {
                continue;
            }
            let vd = ast.var_data(subnodep);
            if vd.is_io() {
                if !io_names.insert(ast.name(subnodep).to_string()) {
                    dup_names.insert(ast.name(subnodep).to_string());
                }
            } else if top_ifaces_supported && vd.is_iface_ref() {
                if let Some(st) = sub_dtypep(ast, subnodep) {
                    if ast.kind(st) == NodeKind::IfaceRefDType
                        && ast.iface_ref_d_type_data(st).cellp.is_none()
                        && !io_names.insert(ast.name(subnodep).to_string())
                    {
                        dup_names.insert(ast.name(subnodep).to_string());
                    }
                }
            }
        }
    }

    // For all modules, skipping over new top
    for &oldmodp in &tops {
        if ast.kind(oldmodp) == NodeKind::Package {
            continue;
        }
        // Add instance
        let nfl = ast.fileline(newmodp);
        let cell_name = if !ctx.opts.l2_name.is_empty() {
            ctx.opts.l2_name.clone()
        } else {
            ast.name(oldmodp).to_string()
        };
        let old_name = ast.name(oldmodp).to_string();
        let cellp = new_cell(ast, nfl, nfl, &cell_name, &old_name);
        ast.cell_data_mut(cellp).modp = Some(oldmodp);
        add_child(ast, newmodp, "stmtsp", cellp);

        // Add pins
        for oldvarp in children(ast, oldmodp, "stmtsp") {
            if ast.kind(oldvarp) != NodeKind::Var {
                continue;
            }
            let (is_io, is_iface_ref, is_writable) = {
                let vd = ast.var_data(oldvarp);
                (vd.is_io(), vd.is_iface_ref(), vd.is_writable())
            };
            let access = if is_writable {
                VAccess::WRITE
            } else {
                VAccess::READ
            };
            if is_io {
                let mut name = ast.name(oldvarp).to_string();
                if dup_names.contains(&name) {
                    // __02E=. while __DOT__ looks nicer but will break V3LinkDot
                    name = format!("{old_name}__02E{name}");
                }

                let varp = ast.clone_tree(oldvarp, false);
                ast.set_name(varp, name);
                add_child(ast, newmodp, "stmtsp", varp);
                ast.var_data_mut(varp).sig_public = true; // User needs to be able to get to it...
                ast.var_data_mut(oldvarp).primary_io = false;
                ast.var_data_mut(varp).primary_io = true;
                let icomw = ast.var_data(oldvarp).ico_maybe_written;
                ast.var_data_mut(varp).ico_maybe_written = icomw;
                ref_warning(ast, ctx, varp);
                if ctx.opts.sc {
                    ast.var_data_mut(varp).sc = true;
                    // User can see trace one level down from the wrapper
                    // Avoids packing & unpacking SC signals a second time
                    ast.var_data_mut(varp).trace = false;
                }
                if ctx.opts.flag("no-trace-top") {
                    ast.var_data_mut(varp).trace = false;
                }

                let vfl = ast.fileline(varp);
                let vname = ast.name(varp).to_string();
                let refp = new_var_ref(ast, vfl, varp, access);
                let pinp = new_pin(ast, ast.fileline(oldvarp), 0, &vname, Some(refp));
                // Skip length and width comp; we know it's a direct assignment
                ast.pin_data_mut(pinp).mod_varp = Some(oldvarp);
                add_child(ast, cellp, "pinsp", pinp);
            } else if top_ifaces_supported && is_iface_ref {
                // for each interface port on oldmodp instantiate a corresponding interface
                // cell in $root
                let Some(subtypep) = sub_dtypep(ast, oldvarp) else {
                    continue;
                };
                if ast.kind(subtypep) != NodeKind::IfaceRefDType {
                    continue;
                }
                let ifd = ast.iface_ref_d_type_data(subtypep).clone();
                if ifd.cellp.is_some() {
                    continue;
                }
                let mut name = ast.name(oldvarp).to_string();
                if dup_names.contains(&name) {
                    name = format!("{old_name}__02E{name}");
                }
                let ifacecellp = new_cell(ast, nfl, nfl, &name, &ifd.iface_name);
                ast.cell_data_mut(ifacecellp).modp = ifd.ifacep;
                add_child(ast, newmodp, "stmtsp", ifacecellp);

                let idtypep = ast.new_node(NodeKind::IfaceRefDType, nfl);
                {
                    let d = ast.iface_ref_d_type_data_mut(idtypep);
                    d.cell_name = name.clone();
                    d.iface_name = ifd.iface_name.clone();
                    d.ifacep = None;
                    d.cellp = Some(ifacecellp);
                }
                ast.set_dtype(idtypep, Some(idtypep));
                let ttp = ast.netlist_data(rootp).type_tablep;
                add_child(ast, ttp.expect("typeTablep"), "typesp", idtypep);

                let varp = new_var(
                    ast,
                    nfl,
                    VVarType::IFACEREF,
                    &format!("{name}__Viftop"),
                    Some(idtypep),
                );
                ast.var_data_mut(varp).is_iface_parent = true;
                ast.add_next_here(ifacecellp, varp);
                ast.cell_data_mut(ifacecellp).has_iface_var = true;

                let vname = ast.name(varp).to_string();
                let refp = new_var_ref(ast, ast.fileline(varp), varp, access);
                let pinp = new_pin(ast, ast.fileline(oldvarp), 0, &vname, Some(refp));
                ast.pin_data_mut(pinp).mod_varp = Some(oldvarp);
                add_child(ast, cellp, "pinsp", pinp);
            }
        }
    }
}

/// `V3LinkLevel::nonWrapTop` (V3LinkLevel.cpp:356).
pub fn non_wrap_top(ast: &mut Ast, rootp: NodeId, ctx: &mut Ctx) {
    // Perform variable setting step for top modules to prevent
    // optimizing away primary ports when only serializing input
    let mods = modules(ast, rootp);
    if mods.is_empty() {
        return; // Later V3LinkDot will warn
    }
    // For all top modules
    let tops: Vec<NodeId> = mods.into_iter().take_while(|&m| is_top(ast, m)).collect();
    for modp in tops {
        if ast.kind(modp) == NodeKind::Package {
            continue;
        }
        for varp in children(ast, modp, "stmtsp") {
            if ast.kind(varp) != NodeKind::Var || !ast.var_data(varp).is_io() {
                continue;
            }
            let d = ast.var_data_mut(varp);
            d.sig_public = true;
            d.primary_io = true;
            ref_warning(ast, ctx, varp);
            if ctx.opts.sc {
                ast.var_data_mut(varp).sc = true;
            }
            if ctx.opts.flag("no-trace-top") {
                ast.var_data_mut(varp).trace = false;
            }
        }
    }
}
