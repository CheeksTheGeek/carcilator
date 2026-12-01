// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The LTTPR scenarios shared by the negative tests (`negatives.rs`) and the LTTPR suite (`lttpr.rs`).

#![allow(dead_code)]

use dp::Rule;
use dp::aux::Req;
use dp::link::Link;
use dp::lt::{LtFault, SrcCfg};
use dp::lttpr::*;
use dp::ml::SstCfg;
use dp::sink::SinkCfg;
use std::collections::BTreeSet;

pub const MS: u64 = 1_000_000_000;

pub fn chain(n: usize, fault: LttprFault, rd: u8) -> Link {
    let mut l = Link::new(SinkCfg::default(), SstCfg { lanes: 4, ..Default::default() });
    let mut t = Lttpr::new(n, SinkCfg::default());
    t.fault = fault;
    t.rd_interval = rd;
    l.lttpr = Some(t);
    l.plug(100 * MS);
    l
}

pub fn finish(mut l: Link) -> BTreeSet<Rule> {
    l.run_to(l.now + 3 * MS);
    l.finish();
    l.chk.rules()
}

fn plain(_: Option<usize>) -> SrcCfg {
    SrcCfg::default()
}

fn run(n: usize, lf: LttprFault, rd: u8, cf: ChainFault, cfg_of: &dyn Fn(Option<usize>) -> SrcCfg) -> BTreeSet<Rule> {
    let mut l = chain(n, lf, rd);
    train_chain_with(&mut l, cfg_of, cf);
    finish(l)
}

/// A two-repeater chain whose link into repeater 2 (the first one trained) is trained by a DPTX with the fault `f`: the link training rules judge the hop as they judge the DPRX link.
pub fn hop_fault(f: LtFault) -> BTreeSet<Rule> {
    run(2, LttprFault::None, 0, ChainFault::None, &|h| SrcCfg { fault: if h == Some(2) { f } else { LtFault::None }, ..Default::default() })
}

/// The rules reported for the scenario of an R-series rule.
pub fn neg(r: Rule) -> BTreeSet<Rule> {
    match r {
        Rule::LttprRecognition => run(2, LttprFault::None, 0, ChainFault::LongRecognition, &plain),
        Rule::LttprMode => run(2, LttprFault::None, 0, ChainFault::BadMode, &plain),
        Rule::LttprTransparent => run(2, LttprFault::None, 0, ChainFault::NoMode, &plain),
        Rule::LttprHopOrder => {
            // the second repeater's pattern is written while the first link is still in clock recovery
            let mut l = chain(2, LttprFault::None, 0);
            l.aux(&Req::native_read(CAP, 5));
            l.aux(&Req::native_read(0, 16));
            l.aux(&Req::native_write(CAP + 3, &[0x55]));
            l.aux(&Req::native_write(CAP + 3, &[0xAA]));
            for x in [2, 1] {
                l.aux(&Req::native_read(rep_reg(x, 0x10), 1));
                l.aux(&Req::native_read(rep_reg(x, 0x11), 1));
            }
            l.aux(&Req::native_write(rep_reg(2, 0), &[0x21, 0, 0, 0, 0]));
            l.aux(&Req::native_write(rep_reg(1, 0), &[0x21, 0, 0, 0, 0]));
            finish(l)
        }
        Rule::LttprDprxWait => run(2, LttprFault::None, 0, ChainFault::SkipLast, &plain),
        Rule::LttprPatterns => run(2, LttprFault::None, 0, ChainFault::None, &|h| SrcCfg { fault: if h == Some(2) { LtFault::Tps2Only } else { LtFault::None }, ..Default::default() }),
        Rule::LttprCapsFirst => run(2, LttprFault::None, 0, ChainFault::SkipCaps, &plain),
        Rule::LttprRdInterval => run(2, LttprFault::None, 1, ChainFault::None, &|h| SrcCfg { fault: if h == Some(2) { LtFault::SkipEqWait } else { LtFault::None }, ..Default::default() }),
        Rule::LttprCapValues => run(2, LttprFault::BadCnt, 0, ChainFault::None, &plain),
        Rule::LttprAck => run(2, LttprFault::NackWrite, 0, ChainFault::None, &plain),
        Rule::LttprHpdDelay => hpd_pulse(401_000_000),
        _ => unreachable!("not an LTTPR rule"),
    }
}

/// An IRQ_HPD pulse on the DFP of a two-repeater chain that reaches the DPTX `delay` ps late on both edges.
pub fn hpd_pulse(delay: u64) -> BTreeSet<Rule> {
    let mut l = chain(2, LttprFault::None, 0);
    l.aux(&Req::native_read(CAP, 5));
    let t = l.now + 10 * MS;
    l.run_to(t);
    l.chk.hpd_dfp(t, false);
    l.chk.hpd(t + delay, false);
    l.chk.hpd_dfp(t + 700_000_000, true);
    l.chk.hpd(t + 700_000_000 + delay, true);
    finish(l)
}
