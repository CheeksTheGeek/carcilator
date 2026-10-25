//! Port of V3ConstPool.cpp `V3ConstPool::find` (Verilator 5.053 rev 1838b6ed0)
//!
//! Ported subset: the `Stage::SCOPED` form of `find` for `AstConst` initializers (V3ConstPool.cpp
//! :86-170), the only one reachable from the passes after V3Scope. Not ported: `AstConsArray`
//! initializers, the UNSCOPED/DESCOPED stages, the hash cache (`rebuildCache` is replaced by a
//! linear scan of the pool package), and `V3ConstPool::setScoped`.
//!
//! Differences: `equalValue` (V3ConstPool.cpp:40) compares `cType` strings; here the dtype class
//! (string / double / packed width bucket of the C type) stands in. `m_nextNumber` is the static
//! per-type counter; here it is one past the highest existing `CONST_<n>` name in the pool.

use carc_ast::{Ast, DTypeTable, NodeId, NodeKind, VAccess, VLifetime, VVarType};

use crate::astutil::{add_child, children, new_var};

/// Class of the C type of a dtype (stand-in for `cType("", false, false)`).
fn c_type_class(ast: &Ast, dtypep: NodeId) -> (u8, i32) {
    if ast.is_string_dtype(dtypep) {
        return (1, 0);
    }
    if ast.is_double_dtype(dtypep) {
        return (2, 0);
    }
    let w = ast.width(dtypep);
    match w {
        ..=8 => (3, 8),
        9..=16 => (3, 16),
        17..=32 => (3, 32),
        33..=64 => (3, 64),
        _ => (4, (w as usize).div_ceil(32) as i32),
    }
}

/// `V3ConstPool::find(initp)` in the SCOPED stage: a read `AstVarRef` to the pooled
/// variable holding the constant `initp`. `initp` is not consumed (the caller deletes it).
pub fn find(ast: &mut Ast, netlist: NodeId, dt: &mut DTypeTable, initp: NodeId) -> NodeId {
    assert_eq!(
        ast.kind(initp),
        NodeKind::Const,
        "Const pool value is not a constant"
    );
    let _ = dt;
    let pkgp = ast
        .netlist_data(netlist)
        .const_pool_pkgp
        .expect("constPoolPkgp");
    let fl = ast.fileline(initp);
    let dtypep = ast.dtype(initp).expect("const dtype");

    // Look up/create the variable with this value, and find the pool's Scope
    let mut scopep = None;
    let mut found = None;
    let mut next_number = 0u32;
    for nodep in children(ast, pkgp, "stmtsp") {
        if ast.kind(nodep) == NodeKind::Scope {
            scopep = Some(nodep);
            continue;
        }
        assert_eq!(
            ast.kind(nodep),
            NodeKind::Var,
            "Unmarked variable in constant pool"
        );
        let name = ast.name(nodep);
        if let Some(n) = name
            .strip_prefix("CONST_")
            .and_then(|s| s.parse::<u32>().ok())
        {
            next_number = next_number.max(n + 1);
        }
        if found.is_some() {
            continue;
        }
        let Some(valp) = ast.op(nodep, 3) else {
            continue;
        };
        if ast.kind(valp) != NodeKind::Const {
            continue;
        }
        let vdt = ast.dtype(valp).expect("pool const dtype");
        if c_type_class(ast, vdt) == c_type_class(ast, dtypep)
            && ast
                .const_data(valp)
                .num
                .is_case_eq(&ast.const_data(initp).num)
        {
            found = Some(nodep);
        }
    }
    let varp = match found {
        Some(v) => v,
        None => {
            let name = format!("CONST_{next_number}");
            let varp = new_var(ast, fl, VVarType::MODULETEMP, &name, Some(dtypep));
            {
                let d = ast.var_data_mut(varp);
                d.const_pool_entry = true;
                d.lifetime = VLifetime::STATIC_EXPLICIT;
                d.is_const = true;
            }
            let valp = ast.clone_tree(initp, false);
            ast.add_op3p(varp, valp);
            add_child(ast, pkgp, "stmtsp", varp);
            varp
        }
    };

    // Reference the VarScope, creating it for a new entry
    let scopep = scopep.expect("constant pool has no Scope (V3Scope::setScoped)");
    let vscp = scope_vscp(ast, scopep, varp);
    let refp = ast.new_var_ref_vscp(fl, vscp, VAccess::READ);
    // The entry might have been created with a different, but compatible dtype
    ast.set_dtype(refp, Some(dtypep));
    refp
}

fn scope_vscp(ast: &mut Ast, scopep: NodeId, varp: NodeId) -> NodeId {
    for vscp in children(ast, scopep, "varsp") {
        if ast.var_scope_data(vscp).varp == Some(varp) {
            return vscp;
        }
    }
    let fl = ast.fileline(varp);
    let vscp = ast.new_node(NodeKind::VarScope, fl);
    {
        let d = ast.var_scope_data_mut(vscp);
        d.scopep = Some(scopep);
        d.varp = Some(varp);
        d.trace = true;
        d.optimize_life_post = false;
        d.fork_by_value = false;
    }
    ast.dtype_from(vscp, varp);
    add_child(ast, scopep, "varsp", vscp);
    vscp
}
