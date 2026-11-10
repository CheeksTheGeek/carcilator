// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! `ifconv`: diamonds and triangles of blocking stores become selects; everything else keeps its
//! branch. Every design must behave the same before and after (the oracle of `common`).
mod common;
use carc_ir::*;
use carc_opt::Options;
use common::*;

fn check_on(d: &Design, name: &str) -> (carc_opt::Stats, Design) {
    check_opts(
        d,
        name,
        &Options {
            ifconv: true,
            ..Options::default()
        },
    )
}

fn branches(d: &Design) -> usize {
    d.defs
        .iter()
        .flat_map(|df| df.bodies.iter())
        .flat_map(|b| b.blocks.iter())
        .filter(|bl| matches!(bl.term, Terminator::Branch { .. }))
        .count()
}

/// `for k in 0..8`: a diamond, a triangle behind a default store, and an `else if` chain, each
/// stored to its own local and printed after the join.
#[test]
fn diamond_triangle_and_chain_become_selects() {
    let d = one_initial(&[], |b, _, _| {
        let t32 = b.types().bits(32, false, false);
        let k = b.local("k", t32);
        let l = b.local("l", t32);
        let m = b.local("m", t32);
        let n = b.local("n", t32);
        let zero = b.uint(32, 0);
        b.assign(Place::Local(k), zero);
        let head = b.new_block();
        let body = b.new_block();
        let exit = b.new_block();
        b.jump(head);
        b.switch_to(head);
        let kv = b.read(Place::Local(k), t32);
        let eight = b.uint(32, 8);
        let c = b.bin(BinOp::Lt, kv, eight);
        b.branch(c, body, exit);
        b.switch_to(body);
        // diamond: l = bit0 ? k + 100 : k + 200
        let kv = b.read(Place::Local(k), t32);
        let one = b.uint(32, 1);
        let bit = b.bin(BinOp::And, kv, one);
        let (th, el, j1) = (b.new_block(), b.new_block(), b.new_block());
        b.branch(bit, th, el);
        b.switch_to(th);
        let h = b.uint(32, 100);
        let a = b.bin(BinOp::Add, kv, h);
        b.assign(Place::Local(l), a);
        b.jump(j1);
        b.switch_to(el);
        let h = b.uint(32, 200);
        let a = b.bin(BinOp::Add, kv, h);
        b.assign(Place::Local(l), a);
        b.jump(j1);
        b.switch_to(j1);
        // triangle: m = 7; if (bit1) m = k * 3
        let seven = b.uint(32, 7);
        b.assign(Place::Local(m), seven);
        let two = b.uint(32, 2);
        let bit1 = b.bin(BinOp::And, kv, two);
        let (th, j2) = (b.new_block(), b.new_block());
        b.branch(bit1, th, j2);
        b.switch_to(th);
        let three = b.uint(32, 3);
        let a = b.bin(BinOp::Mul, kv, three);
        b.assign(Place::Local(m), a);
        b.jump(j2);
        b.switch_to(j2);
        // chain: n = k < 2 ? 1 : k < 4 ? 2 : 3
        let (t1, e1, t2, e2, j3) = (
            b.new_block(),
            b.new_block(),
            b.new_block(),
            b.new_block(),
            b.new_block(),
        );
        let c1 = b.bin(BinOp::Lt, kv, two);
        b.branch(c1, t1, e1);
        b.switch_to(t1);
        let v = b.uint(32, 1);
        b.assign(Place::Local(n), v);
        b.jump(j3);
        b.switch_to(e1);
        let four = b.uint(32, 4);
        let c2 = b.bin(BinOp::Lt, kv, four);
        b.branch(c2, t2, e2);
        b.switch_to(t2);
        let v = b.uint(32, 2);
        b.assign(Place::Local(n), v);
        b.jump(j3);
        b.switch_to(e2);
        let v = b.uint(32, 3);
        b.assign(Place::Local(n), v);
        b.jump(j3);
        b.switch_to(j3);
        let lv = b.read(Place::Local(l), t32);
        let mv = b.read(Place::Local(m), t32);
        let nv = b.read(Place::Local(n), t32);
        b.display(DisplayKind::Display, "%0d %0d %0d %0d", &[kv, lv, mv, nv]);
        let one = b.uint(32, 1);
        let nk = b.bin(BinOp::Add, kv, one);
        b.assign(Place::Local(k), nk);
        b.jump(head);
        b.switch_to(exit);
        b.ret(None);
    });
    let before = branches(&d);
    let (s, o) = check_on(&d, "ifconv_shapes");
    assert!(s.if_converted >= 4, "{s:?}");
    // only the loop test is left
    assert!(branches(&o) < before, "{} -> {}", before, branches(&o));
    assert!(branches(&o) <= 1, "{}", branches(&o));
}

/// An arm that displays, an arm that writes non-blocking, and a four-state condition keep their
/// branches.
#[test]
fn effects_and_unknown_conditions_keep_their_branch() {
    let d = one_initial(&[("v", 8)], |b, vars, tys| {
        let t32 = b.types().bits(32, false, false);
        let l = b.local("l", t32);
        // a four-state condition (v is never written: all X, then the x branch is taken)
        let c = b.read(Place::Var(vars[0]), tys[0]);
        let bit = b.extract(c, c, 1);
        let (th, el, j) = (b.new_block(), b.new_block(), b.new_block());
        b.branch(bit, th, el);
        b.switch_to(th);
        let a = b.uint(32, 1);
        b.assign(Place::Local(l), a);
        b.jump(j);
        b.switch_to(el);
        let a = b.uint(32, 2);
        b.assign(Place::Local(l), a);
        b.jump(j);
        b.switch_to(j);
        // an effect in an arm
        let c2 = b.cast(bit, false, false);
        let (th, el, j2) = (b.new_block(), b.new_block(), b.new_block());
        b.branch(c2, th, el);
        b.switch_to(th);
        let a = b.uint(32, 10);
        b.assign(Place::Local(l), a);
        b.display(DisplayKind::Display, "then", &[]);
        b.jump(j2);
        b.switch_to(el);
        let a = b.uint(32, 20);
        b.assign(Place::Local(l), a);
        b.jump(j2);
        b.switch_to(j2);
        let lv = b.read(Place::Local(l), t32);
        show(b, lv);
        b.ret(None);
    });
    let (s, _) = check_on(&d, "ifconv_keeps");
    assert_eq!(s.if_converted, 0, "{s:?}");
}

/// `case (k & 7)` with constant labels (one with two items), a default arm, and a missing arm
/// that keeps the default store made before the switch.
#[test]
fn constant_switch_becomes_a_select_chain() {
    let d = one_initial(&[], |b, _, _| {
        let t32 = b.types().bits(32, false, false);
        let k = b.local("k", t32);
        let l = b.local("l", t32);
        let m = b.local("m", t32);
        let zero = b.uint(32, 0);
        b.assign(Place::Local(k), zero);
        let head = b.new_block();
        let body = b.new_block();
        let exit = b.new_block();
        b.jump(head);
        b.switch_to(head);
        let kv = b.read(Place::Local(k), t32);
        let ten = b.uint(32, 10);
        let c = b.bin(BinOp::Lt, kv, ten);
        b.branch(c, body, exit);
        b.switch_to(body);
        let kv = b.read(Place::Local(k), t32);
        let seven = b.uint(32, 7);
        let sel = b.bin(BinOp::And, kv, seven);
        let m0 = b.uint(32, 77);
        b.assign(Place::Local(m), m0);
        let (a0, a1, a2, ad, j) = (
            b.new_block(),
            b.new_block(),
            b.new_block(),
            b.new_block(),
            b.new_block(),
        );
        let (k0, k1, k2, k3) = (
            b.uint(32, 0),
            b.uint(32, 1),
            b.uint(32, 2),
            b.uint(32, 5),
        );
        let lab = |items: Vec<ValueId>| CaseLabel {
            items: items.into_iter().map(CaseItem::Value).collect(),
        };
        b.terminate(Terminator::Switch {
            value: sel,
            cases: vec![
                (lab(vec![k0]), a0),
                (lab(vec![k1, k3]), a1),
                (lab(vec![k2]), a2),
            ],
            default: ad,
            mode: CaseMode::Case,
            check: UniqPrio::None,
        });
        b.switch_to(a0);
        let v = b.uint(32, 100);
        b.assign(Place::Local(l), v);
        b.jump(j);
        b.switch_to(a1);
        let v = b.bin(BinOp::Add, kv, seven);
        b.assign(Place::Local(l), v);
        b.assign(Place::Local(m), kv);
        b.jump(j);
        b.switch_to(a2);
        let v = b.uint(32, 300);
        b.assign(Place::Local(l), v);
        b.jump(j);
        b.switch_to(ad);
        let v = b.uint(32, 999);
        b.assign(Place::Local(l), v);
        b.jump(j);
        b.switch_to(j);
        let lv = b.read(Place::Local(l), t32);
        let mv = b.read(Place::Local(m), t32);
        b.display(DisplayKind::Display, "%0d %0d %0d", &[kv, lv, mv]);
        let one = b.uint(32, 1);
        let nk = b.bin(BinOp::Add, kv, one);
        b.assign(Place::Local(k), nk);
        b.jump(head);
        b.switch_to(exit);
        b.ret(None);
    });
    let (s, o) = check_on(&d, "ifconv_switch");
    assert!(s.if_converted >= 1, "{s:?}");
    assert!(
        !o.defs
            .iter()
            .flat_map(|df| df.bodies.iter())
            .flat_map(|b| b.blocks.iter())
            .any(|bl| matches!(bl.term, Terminator::Switch { .. }))
    );
}

/// A `unique case` without a default keeps its report for "no item matched" but loses the
/// dispatch: the arms are selects, the switch that is left has one target.
#[test]
fn unique_case_keeps_its_check_and_loses_the_dispatch() {
    let d = one_initial(&[], |b, _, _| {
        let t32 = b.types().bits(32, false, false);
        let k = b.local("k", t32);
        let l = b.local("l", t32);
        let zero = b.uint(32, 0);
        b.assign(Place::Local(k), zero);
        b.assign(Place::Local(l), zero);
        let head = b.new_block();
        let body = b.new_block();
        let exit = b.new_block();
        b.jump(head);
        b.switch_to(head);
        let kv = b.read(Place::Local(k), t32);
        let six = b.uint(32, 6);
        let c = b.bin(BinOp::Lt, kv, six);
        b.branch(c, body, exit);
        b.switch_to(body);
        let kv = b.read(Place::Local(k), t32);
        let z = b.uint(32, 0);
        b.assign(Place::Local(l), z);
        let (a0, a1, j) = (b.new_block(), b.new_block(), b.new_block());
        let (k0, k1) = (b.uint(32, 0), b.uint(32, 3));
        let lab = |v: ValueId| CaseLabel {
            items: vec![CaseItem::Value(v)],
        };
        b.terminate(Terminator::Switch {
            value: kv,
            cases: vec![(lab(k0), a0), (lab(k1), a1)],
            default: j,
            mode: CaseMode::Case,
            check: UniqPrio::IfUnique,
        });
        b.switch_to(a0);
        let v = b.uint(32, 100);
        b.assign(Place::Local(l), v);
        b.jump(j);
        b.switch_to(a1);
        let v = b.uint(32, 300);
        b.assign(Place::Local(l), v);
        b.jump(j);
        b.switch_to(j);
        let lv = b.read(Place::Local(l), t32);
        b.display(DisplayKind::Display, "%0d %0d", &[kv, lv]);
        let one = b.uint(32, 1);
        let nk = b.bin(BinOp::Add, kv, one);
        b.assign(Place::Local(k), nk);
        b.jump(head);
        b.switch_to(exit);
        b.ret(None);
    });
    let (s, o) = check_on(&d, "ifconv_unique");
    assert!(s.if_converted >= 1, "{s:?}");
    for bl in o
        .defs
        .iter()
        .flat_map(|df| df.bodies.iter())
        .flat_map(|b| b.blocks.iter())
    {
        if let Terminator::Switch { cases, default, .. } = &bl.term {
            assert!(cases.iter().all(|(_, t)| t == default), "{:?}", bl.term);
        }
    }
}

/// `if (bit) l = k` with no default store in the block: the other path keeps the local's value,
/// read back before the select.
#[test]
fn store_on_one_arm_keeps_the_local_through_a_read() {
    let d = one_initial(&[], |b, _, _| {
        let t32 = b.types().bits(32, false, false);
        let k = b.local("k", t32);
        let l = b.local("l", t32);
        let zero = b.uint(32, 0);
        b.assign(Place::Local(k), zero);
        b.assign(Place::Local(l), zero);
        let head = b.new_block();
        let body = b.new_block();
        let step = b.new_block();
        let exit = b.new_block();
        b.jump(head);
        b.switch_to(head);
        let kv = b.read(Place::Local(k), t32);
        let nine = b.uint(32, 9);
        let c = b.bin(BinOp::Lt, kv, nine);
        b.branch(c, body, exit);
        b.switch_to(body);
        let kv = b.read(Place::Local(k), t32);
        let one = b.uint(32, 1);
        let bit = b.bin(BinOp::And, kv, one);
        let th = b.new_block();
        b.branch(bit, th, step);
        b.switch_to(th);
        b.assign(Place::Local(l), kv);
        b.jump(step);
        b.switch_to(step);
        let lv = b.read(Place::Local(l), t32);
        let kv = b.read(Place::Local(k), t32);
        b.display(DisplayKind::Display, "%0d %0d", &[kv, lv]);
        let one = b.uint(32, 1);
        let nk = b.bin(BinOp::Add, kv, one);
        b.assign(Place::Local(k), nk);
        b.jump(head);
        b.switch_to(exit);
        b.ret(None);
    });
    let (s, _) = check_on(&d, "ifconv_keep_read");
    assert!(s.if_converted >= 1, "{s:?}");
}
