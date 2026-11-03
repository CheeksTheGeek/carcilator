// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Copy forwarding decisions (`carc_schedule::fwd`, docs/skipping.md) on small Builder designs.
mod common;
use carc_ir::Idx;
use carc_schedule::fwd::copy_forwards;
use common::*;

fn fwd_of(spec: &Spec) -> (Built, std::collections::HashMap<usize, usize>) {
    let b = build(spec);
    let (a, s) = sched_of(&b.d);
    let m = copy_forwards(&s, &b.d, &a).map;
    (b, m)
}

fn vi(b: &Built, n: usize) -> usize {
    b.vars[n].index()
}

#[test]
fn a_copy_chain_forwards_to_the_root_source() {
    let mut s = Spec::new();
    let a = s.input("a");
    let b = s.net("b");
    let c = s.net("c");
    let d = s.net("d");
    s.proc_(P::Cont(b, v(a)));
    s.proc_(P::Cont(c, v(b)));
    s.proc_(P::Cont(d, inc(v(c))));
    let (bl, m) = fwd_of(&s);
    assert_eq!(m.get(&vi(&bl, b)), Some(&vi(&bl, a)), "{m:?}");
    assert_eq!(
        m.get(&vi(&bl, c)),
        Some(&vi(&bl, a)),
        "chains resolve to the root: {m:?}"
    );
    assert!(!m.contains_key(&vi(&bl, d)), "not a copy");
}

#[test]
fn a_reader_that_writes_the_source_blocks_the_forwarding() {
    let mut s = Spec::new();
    let src = s.var("src");
    let b = s.net("b");
    s.proc_(P::Cont(b, v(src)));
    // reads b and writes src: inside one body the old and the new value would differ
    s.proc_(P::Star(vec![St::Blk(src, inc(v(b)))]));
    let (bl, m) = fwd_of(&s);
    assert!(!m.contains_key(&vi(&bl, b)), "{m:?}");
}

#[test]
fn an_initial_reader_blocks_the_forwarding() {
    let mut s = Spec::new();
    let a = s.input("a");
    let b = s.net("b");
    s.proc_(P::Cont(b, v(a)));
    s.proc_(P::Initial(vec![St::Show("b", vec![b])]));
    let (bl, m) = fwd_of(&s);
    assert!(
        !m.contains_key(&vi(&bl, b)),
        "an initial body may read before the first settle: {m:?}"
    );
}

#[test]
fn observable_targets_and_two_driver_targets_are_not_forwarded() {
    let mut s = Spec::new();
    let a = s.input("a");
    let o = s.output("o");
    let two = s.net("two");
    let q = s.net("q");
    s.proc_(P::Cont(o, v(a)));
    s.proc_(P::Cont(two, v(a)));
    s.proc_(P::Cont(two, k(1)));
    s.proc_(P::Cont(q, inc(v(two))));
    let (bl, m) = fwd_of(&s);
    assert!(
        !m.contains_key(&vi(&bl, o)),
        "a top output is observed: {m:?}"
    );
    assert!(!m.contains_key(&vi(&bl, two)), "two writers: {m:?}");
}

#[test]
fn a_reader_that_writes_the_root_of_a_chain_blocks_the_forwarding() {
    let mut s = Spec::new();
    let a = s.var("a");
    let b = s.net("b");
    let c = s.net("c");
    s.proc_(P::Cont(b, v(a)));
    s.proc_(P::Cont(c, v(b)));
    // reads c, writes a: c would be forwarded to the root `a`
    s.proc_(P::Star(vec![St::Blk(a, inc(v(c)))]));
    let (bl, m) = fwd_of(&s);
    assert!(!m.contains_key(&vi(&bl, c)), "{m:?}");
}
