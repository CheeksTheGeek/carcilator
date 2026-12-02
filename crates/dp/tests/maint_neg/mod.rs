// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Link maintenance (CTS-LL 4.3.2, rules DP-H5 and DP-H6): an IRQ_HPD pulse, the status read and the re-training, shared by the negative tests and the exact-limit suite.

#![allow(dead_code)]

use dp::Rule;
use dp::aux::Req;
use dp::link::Link;
use dp::lt::SrcCfg;
use dp::ml::SstCfg;
use dp::sink::SinkCfg;
use std::collections::BTreeSet;

pub const US: u64 = 1_000_000;
pub const MS: u64 = 1_000_000_000;

/// A trained link; returns the link.
pub fn up() -> Link {
    let mut l = Link::new(SinkCfg::default(), SstCfg::default());
    l.plug(100 * MS);
    l.aux(&Req::native_read(0, 16));
    let r = l.train(SrcCfg::default());
    assert!(r.ok, "{:?}", r.log);
    l.run_to(l.now + 5 * MS);
    l
}

/// An IRQ_HPD pulse with the lost lock `lost` (0: none), the status read `read_after` ps after the rising edge, then `then` runs, then the run is `tail` ps longer.
pub fn run(lost: u8, read_after: u64, then: &dyn Fn(&mut Link), tail: u64) -> (BTreeSet<Rule>, Link) {
    let mut l = up();
    l.sink.lost = lost;
    let t = l.now + 3 * MS;
    l.irq(t, 600 * US);
    let rise = l.now;
    l.run_to(rise + read_after);
    l.aux(&Req::native_read(0x200, 6));
    then(&mut l);
    l.run_to(l.now + tail);
    l.finish();
    (l.chk.rules(), l)
}

pub fn retrain(l: &mut Link) {
    let r = l.train(SrcCfg::default());
    assert!(r.ok, "{:?}", r.log);
}

pub fn neg(r: Rule) -> BTreeSet<Rule> {
    match r {
        Rule::StatusReadTime => run(0, 101 * MS, &|_| {}, 20 * MS).0,
        Rule::LinkMaintenance => run(1, 5 * MS, &|_| {}, 150 * MS).0,
        _ => unreachable!("not a maintenance rule"),
    }
}
