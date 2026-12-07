// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! RCD: clean init + traffic in both host modes on every generation at its top speed band (the rule negatives are in rcd_rules.rs).

use ddr5mod::rcd::bench::RcdBench;
use ddr5mod::rcd::scen::{self, TOP};
use ddr5mod::rcd::RcdCfg;

fn run(g: ddr5mod::rcd::Gen, tck: i64, ddr: bool) -> RcdBench {
    let mut h = scen::setup(tck, ddr);
    scen::traffic(&mut h);
    let mut b = RcdBench::new(RcdCfg::new(g, tck));
    b.run_host(&h);
    b
}

#[test]
fn clean_every_generation_both_modes() {
    for (g, tck) in TOP {
        for ddr in [true, false] {
            let b = run(g, tck, ddr);
            assert!(b.rules().is_empty(), "{} ddr={ddr}: {}", g.name(), b.summary(6));
            assert!(b.mon.checks() > 100 && b.mon.commands() >= 7, "{}: monitor ran {} checks {} commands", g.name(), b.mon.checks(), b.mon.commands());
        }
    }
}

#[test]
fn control_words_read_back_through_mr63() {
    // write RW11 = 3, point RW5E at it, MRW to MR63: the substituted byte on the second frame is the value (judged by the monitor, O13)
    let mut h = scen::setup(416, true);
    h.write_cw_sp(0, 0x11, 3, 0);
    h.write_cw_sp(0, 0x5E, 0x11, 0);
    h.dram_mrw(0, 1, 0x3f, 0xFF);
    h.idle(40);
    let mut b = RcdBench::new(RcdCfg::new(ddr5mod::rcd::Gen::R03, 416));
    b.run_host(&h);
    assert!(b.rules().is_empty(), "{}", b.summary(4));
    // the QCA second frame of the MRW carries 0x03 in CA[7:0]
    let seen = b.core_log.iter().any(|(_, o)| o.ch[0].qca[0].val & 0xff == 3 && o.ch[0].qca[0].val >> 10 & 1 == 0 && o.ch[0].qcs[0].val == 3);
    assert!(seen, "no frame with the substituted control word value");
}
