// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Port of V3ConstPool.cpp `V3ConstPool::find` (Verilator 5.053 rev 1838b6ed0)
//!
//! Ported: the `Stage::SCOPED` form of `find` (V3ConstPool.cpp:86-149) for `AstConst` and
//! `AstConsArray` initializers, the forms reachable between V3Scope and V3Descope.
//! Not ported: the UNSCOPED/DESCOPED reference forms, the hash cache (`rebuildCache` is
//! replaced by a linear scan of the pool package on every call), `V3ConstPool::setScoped`.
//!
//! Differences: `equalValue` (V3ConstPool.cpp:40) compares `cType` strings; the class of the C
//! type (string / double / packed bucket of the C type, `VlUnpacked<elem, n>` for arrays)
//! stands in. `m_nextNumber` (a static per-node-type counter) is one past the highest existing
//! `<TYPENAME>_<n>` name in the pool.
//!
//! This is a superset of the `find` in lane p1-elab's `v3_const_pool.rs` (same signature),
//! which only handles `AstConst`; to be deduplicated at integration.

use carc_ast::{Ast, DTypeTable, NodeId, NodeKind, VAccess, VLifetime, VVarType};

/// Class of the C type of a dtype (stand-in for `cType("", false, false)`).
#[derive(PartialEq, Eq, Debug)]
enum CClass {
    Str,
    Double,
    /// Packed integral: `CData`/`SData`/`IData`/`QData` by width bucket.
    Scalar(i32),
    /// `VlWide<words>`
    Wide(usize),
    /// `VlUnpacked<elem, elements>`
    Unpacked(Box<CClass>, i32),
}

fn c_class(ast: &Ast, dtypep: NodeId) -> CClass {
    let dtypep = ast.skip_refp(dtypep);
    if ast.kind(dtypep) == NodeKind::UnpackArrayDType {
        let sub = ast.sub_dtypep(dtypep).expect("array sub dtype");
        return CClass::Unpacked(Box::new(c_class(ast, sub)), ast.elements_const(dtypep));
    }
    if ast.is_string_dtype(dtypep) {
        return CClass::Str;
    }
    if ast.is_double_dtype(dtypep) {
        return CClass::Double;
    }
    match ast.width(dtypep) {
        ..=8 => CClass::Scalar(8),
        9..=16 => CClass::Scalar(16),
        17..=32 => CClass::Scalar(32),
        33..=64 => CClass::Scalar(64),
        w => CClass::Wide((w as usize).div_ceil(32)),
    }
}

/// `V3ConstPool::equalValue` (V3ConstPool.cpp:40).
fn equal_value(ast: &Ast, ap: NodeId, bp: NodeId) -> bool {
    if ast.kind(ap) != ast.kind(bp) {
        return false;
    }
    let (adt, bdt) = (ast.dtype(ap).expect("dtype"), ast.dtype(bp).expect("dtype"));
    if c_class(ast, adt) != c_class(ast, bdt) {
        return false;
    }
    match ast.kind(ap) {
        // Compare constants by value, which also checks the width
        NodeKind::Const => ast.const_data(ap).num.is_case_eq(&ast.const_data(bp).num),
        // Compare unpacked arrays by element values, as equal arrays might differ in their
        // range, and in which elements are given or defaulted
        NodeKind::ConsArray => {
            let size = ast.elements_const(ast.skip_refp(adt)) as u64;
            (0..size).all(
                |n| match (ast.cons_array_valuep(ap, n), ast.cons_array_valuep(bp, n)) {
                    (Some(a), Some(b)) => equal_value(ast, a, b),
                    (None, None) => true,
                    _ => false,
                },
            )
        }
        _ => ast.same_tree(ap, bp),
    }
}

/// `AstNode::typeName()`: the upper-case class name.
fn type_name(kind: NodeKind) -> String {
    format!("{kind:?}").to_uppercase()
}

/// `V3ConstPool::find(initp)` in the SCOPED stage: a read `AstVarRef` to the pooled
/// variable holding the constant `initp`. `initp` is not consumed (the caller deletes it).
pub fn find(ast: &mut Ast, netlist: NodeId, dt: &mut DTypeTable, initp: NodeId) -> NodeId {
    let _ = dt;
    assert!(
        matches!(ast.kind(initp), NodeKind::Const | NodeKind::ConsArray),
        "Const pool value is not a constant"
    );
    // `initp->isConstantTree()` caches `m_knownConstantTree` on the cons nodes
    if ast.kind(initp) == NodeKind::ConsArray {
        ast.cons_array_data_mut(initp).known_constant_tree = true;
        let items: Vec<NodeId> = ast
            .cons_array_data(initp)
            .itemps
            .values()
            .copied()
            .collect();
        for it in items {
            ast.cons_array_item_data_mut(it).known_constant_tree = true;
        }
    }
    let pkgp = ast
        .netlist_data(netlist)
        .const_pool_pkgp
        .expect("constPoolPkgp");
    let fl = ast.fileline(initp);
    let dtypep = ast.dtype(initp).expect("const dtype");

    // rebuildCache: look up the variable with this value, and find the pool's Scope
    let tname = type_name(ast.kind(initp));
    let prefix = format!("{tname}_");
    let mut scopep = None;
    let mut found = None;
    let mut next_number = 0u32;
    let mut cur = ast.op(pkgp, 1);
    while let Some(nodep) = cur {
        cur = ast.next(nodep);
        if ast.kind(nodep) == NodeKind::Scope {
            scopep = Some(nodep);
            continue;
        }
        assert_eq!(
            ast.kind(nodep),
            NodeKind::Var,
            "Unmarked variable in constant pool"
        );
        assert!(
            ast.var_data(nodep).const_pool_entry,
            "Unmarked variable in constant pool"
        );
        if let Some(n) = ast
            .var_data(nodep)
            .name
            .strip_prefix(&prefix)
            .and_then(|s| s.parse::<u32>().ok())
        {
            next_number = next_number.max(n + 1);
        }
        if found.is_none()
            && let Some(valp) = ast.op(nodep, 3)
            && equal_value(ast, valp, initp)
        {
            found = Some(nodep);
        }
    }
    let varp = match found {
        Some(v) => v,
        None => {
            let name = format!("{prefix}{next_number}");
            let varp = ast.new_var(fl, VVarType::MODULETEMP, &name, dtypep);
            {
                let d = ast.var_data_mut(varp);
                d.const_pool_entry = true;
                d.lifetime = VLifetime::STATIC_EXPLICIT;
                d.is_const = true;
            }
            let valp = ast.clone_tree(initp, false);
            ast.add_op3p(varp, valp);
            ast.add_op1p(pkgp, varp); // addStmtsp
            varp
        }
    };

    // Reference the VarScope, creating it for a new entry
    let scopep = scopep.expect("constant pool has no Scope (V3Scope::setScoped)");
    let mut vscp = None;
    let mut cur = ast.op(scopep, 1);
    while let Some(v) = cur {
        if ast.var_scope_data(v).varp == Some(varp) {
            vscp = Some(v);
            break;
        }
        cur = ast.next(v);
    }
    let vscp = vscp.unwrap_or_else(|| {
        let vfl = ast.fileline(varp);
        let v = ast.new_var_scope(vfl, scopep, varp);
        ast.add_op1p(scopep, v); // addVarsp
        v
    });
    let refp = ast.new_var_ref_vscp(fl, vscp, VAccess::READ);
    // The entry might have been created with a different, but compatible dtype
    ast.set_dtype(refp, Some(dtypep));
    refp
}
