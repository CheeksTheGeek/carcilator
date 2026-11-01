// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! `Design::vl_order`: Verilator's order of same-region processes across instances, as the
//! reference prints it for `t_order_x` below (module `t` holds `m1 n2 m3 n4`; `mid` holds leaves
//! `l1 l2`; `nmid` is `no_inline`). Reference output of the same hierarchy:
//! `t, m3, m3.l2, m3.l1, m1, m1.l2, m1.l1, n2, n2.l2, n2.l1, n4, n4.l2, n4.l1`.

use carc_ir::*;

fn add(d: &mut Design, def: DefId, name: &str, parent: Option<InstId>) -> InstId {
    let i = d.insts.push(Instance {
        name: Symbol::new(name),
        def,
        parent,
        children: vec![],
        ports: vec![],
        loc: SrcLoc::NONE,
    });
    if let Some(p) = parent {
        d.insts[p].children.push(i);
    }
    i
}

#[test]
fn inlined_children_reversed_no_inline_scopes_follow_in_cell_order() {
    let mut d = Design::new();
    let dt = d.defs.push(Definition::new("t", DefKind::Module));
    let dm = d.defs.push(Definition::new("mid", DefKind::Module));
    let dn = d.defs.push(Definition::new("nmid", DefKind::Module));
    let dl = d.defs.push(Definition::new("leaf", DefKind::Module));
    d.no_inline.push("nmid".into());
    let t = add(&mut d, dt, "t", None);
    d.tops.push(t);
    let mut names = std::collections::HashMap::new();
    names.insert(t, "t".to_string());
    for (n, def) in [("m1", dm), ("n2", dn), ("m3", dm), ("n4", dn)] {
        let m = add(&mut d, def, n, Some(t));
        names.insert(m, n.to_string());
        for l in ["l1", "l2"] {
            let c = add(&mut d, dl, l, Some(m));
            names.insert(c, format!("{n}.{l}"));
        }
    }
    let got: Vec<&str> = d.vl_order().iter().map(|i| names[i].as_str()).collect();
    assert_eq!(
        got,
        [
            "t", "m3", "m3.l2", "m3.l1", "m1", "m1.l2", "m1.l1", "n2", "n2.l2", "n2.l1", "n4",
            "n4.l2", "n4.l1"
        ]
    );
}
