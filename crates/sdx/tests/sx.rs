// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! SD Express sideband (SDX-X3 .. SDX-X6): the clean handshake, every fault by exactly its rule, and the limits at the picosecond.

use periph::US;
use sdx::sx::*;

#[test]
fn clean_handshake_reports_nothing() {
    let m = run(SxFault::None, SxFault::None);
    assert!(m.v.is_empty(), "{:?}", m.v);
}

#[test]
fn every_fault_is_caught_by_exactly_its_rule() {
    for &f in SxFault::ALL {
        let (h, c) = if f.side() == "host" { (f, SxFault::None) } else { (SxFault::None, f) };
        let m = run(h, c);
        assert_eq!(m.ids(), vec![f.rule().unwrap().id()], "{}", f.name());
    }
}

fn pins(vdd: bool, perst: bool, clkreq_n: bool, refclk: bool) -> SxPins {
    SxPins { vdd23: vdd, perst_n: perst, clkreq_n, refclk_ok: refclk, sd_clk: false, card_drive: false }
}

#[test]
fn tpvcrl_limit_is_exactly_one_millisecond() {
    for (dt, bad) in [(1_000 * US, false), (1_000 * US + 1, true)] {
        let mut m = SxMon::new();
        m.eval(0, &pins(false, false, true, false));
        m.eval(10 * US, &pins(true, false, true, false));
        m.eval(10 * US + dt, &pins(true, false, true, false));
        assert_eq!(!m.v.is_empty(), bad, "dt={dt}");
    }
    // asserted exactly at the limit: no violation
    let mut m = SxMon::new();
    m.eval(10 * US, &pins(true, false, true, false));
    m.eval(10 * US + 1_000 * US, &pins(true, false, false, false));
    assert!(m.v.is_empty());
}

#[test]
fn tperst_clk_limit_is_exactly_one_hundred_microseconds() {
    for (dt, bad) in [(100 * US, false), (100 * US - 1, true)] {
        let mut m = SxMon::new();
        m.eval(0, &pins(true, false, false, false));
        m.eval(50 * US, &pins(true, false, false, true));
        m.eval(50 * US + dt, &pins(true, true, false, true));
        assert_eq!(m.ids() == vec!["SDX-X4"], bad, "dt={dt}");
    }
    // PERST# released with no REFCLK at all
    let mut m = SxMon::new();
    m.eval(0, &pins(true, false, false, false));
    m.eval(10 * US, &pins(true, true, false, false));
    assert_eq!(m.ids(), vec!["SDX-X4"]);
}
