// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
mod common;
use common::*;
use carc_ir::*;

#[test]
fn comb_chain_smoke() {
    let mut m = module("t");
    let (a, ta) = m.var("a", 8);
    let (b, _) = m.var("b", 8);
    let (c, _) = m.var("c", 8);
    let p1 = m.comb(|bb| {
        let x = rd(bb, a, ta);
        bb.assign(Place::Var(b), x);
    });
    let p2 = m.comb(|bb| {
        let x = rd(bb, b, ta);
        bb.assign(Place::Var(c), x);
    });
    let (d, def) = m.finish();
    let da = analyze(&d, def);
    assert_eq!(da.units.len(), 2);
    let u1 = unit(&da, p1);
    let u2 = unit(&da, p2);
    assert_eq!(names(&da, &d, &da.units[u1].writes), vec![n("b", 0, 8)]);
    assert!(da.comb.cycles.is_empty());
    assert!(da.comb.level[u2.index()] > da.comb.level[u1.index()]);
}
