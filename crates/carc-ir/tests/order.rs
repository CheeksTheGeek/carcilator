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

#[test]
fn deeper_sub_hierarchies_go_first() {
    // Reference (`--binary`) for `t: wrap w (mid m (sub s)); sub direct; sub dir2;`:
    // `t.w.m.s t.dir2 t.direct`; with the cells declared the other way round it is the same.
    for w_first in [true, false] {
        let mut d = Design::new();
        let dt = d.defs.push(Definition::new("t", DefKind::Module));
        let dw = d.defs.push(Definition::new("wrap", DefKind::Module));
        let dm = d.defs.push(Definition::new("mid", DefKind::Module));
        let ds = d.defs.push(Definition::new("sub", DefKind::Module));
        let t = add(&mut d, dt, "t", None);
        d.tops.push(t);
        let mut names = std::collections::HashMap::new();
        names.insert(t, "t".to_string());
        let wrap = |d: &mut Design, names: &mut std::collections::HashMap<InstId, String>| {
            let w = add(d, dw, "w", Some(t));
            let m = add(d, dm, "m", Some(w));
            let s = add(d, ds, "s", Some(m));
            for (i, n) in [(w, "w"), (m, "w.m"), (s, "w.m.s")] {
                names.insert(i, n.to_string());
            }
        };
        let direct = |d: &mut Design, names: &mut std::collections::HashMap<InstId, String>| {
            for n in ["direct", "dir2"] {
                let i = add(d, ds, n, Some(t));
                names.insert(i, n.to_string());
            }
        };
        if w_first {
            wrap(&mut d, &mut names);
            direct(&mut d, &mut names);
        } else {
            direct(&mut d, &mut names);
            wrap(&mut d, &mut names);
        }
        let got: Vec<&str> = d.vl_order().iter().map(|i| names[i].as_str()).collect();
        assert_eq!(
            got,
            ["t", "w", "w.m", "w.m.s", "dir2", "direct"],
            "w_first={w_first}"
        );
    }
}

/// The fanout of a module counts the *cells* that instantiate it (`V3Graph::orderDFSIterate`
/// counts in-edges of the module vertex), not its elaborated instances. Reference (Verilator
/// 5.053, `%m` in an `initial` of each module) for `t: p1..p4 (P: a (A: l (L))), q (Q: l1 l2 l3
/// (L2))`: `t t.q t.q.l3 t.q.l2 t.q.l1 t.p4 t.p4.a t.p4.a.l t.p3 ...`. Counting instances made `P`
/// (4 instances, 4 `L`) outweigh `Q` and put `p4` first.
#[test]
fn fanout_counts_instantiating_cells_not_instances() {
    let mut d = Design::new();
    let dt = d.defs.push(Definition::new("t", DefKind::Module));
    let dp = d.defs.push(Definition::new("P", DefKind::Module));
    let da = d.defs.push(Definition::new("A", DefKind::Module));
    let dl = d.defs.push(Definition::new("L", DefKind::Module));
    let dq = d.defs.push(Definition::new("Q", DefKind::Module));
    let dl2 = d.defs.push(Definition::new("L2", DefKind::Module));
    let t = add(&mut d, dt, "t", None);
    d.tops.push(t);
    let mut names = std::collections::HashMap::new();
    names.insert(t, "t".to_string());
    for p in ["p1", "p2", "p3", "p4"] {
        let pi = add(&mut d, dp, p, Some(t));
        let ai = add(&mut d, da, "a", Some(pi));
        let li = add(&mut d, dl, "l", Some(ai));
        names.insert(pi, format!("t.{p}"));
        names.insert(ai, format!("t.{p}.a"));
        names.insert(li, format!("t.{p}.a.l"));
    }
    let q = add(&mut d, dq, "q", Some(t));
    names.insert(q, "t.q".to_string());
    for l in ["l1", "l2", "l3"] {
        let li = add(&mut d, dl2, l, Some(q));
        names.insert(li, format!("t.q.{l}"));
    }
    let got: Vec<&str> = d.vl_order().iter().map(|i| names[i].as_str()).collect();
    assert_eq!(
        got,
        [
            "t", "t.q", "t.q.l3", "t.q.l2", "t.q.l1", "t.p4", "t.p4.a", "t.p4.a.l", "t.p3",
            "t.p3.a", "t.p3.a.l", "t.p2", "t.p2.a", "t.p2.a.l", "t.p1", "t.p1.a", "t.p1.a.l"
        ]
    );
}
