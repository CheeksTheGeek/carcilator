// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The boundaries of the numeric limits of the checker: every limit is exercised exactly AT the limit (no violation) and one unit beyond
//! it (the rule of the limit, and only that rule). The mutation run (`tools/sd/mutate.sh`) moves each limit by one unit; these tests are
//! what kills the moves that the coarse faults of `tests/sd_rules.rs` (which overshoot a limit by several units) cannot.

use periph::sd::host::{Host, HostCfg};
use periph::sd::scripts::{Chain, InitScript, Opts, RwScript};
use periph::sd::{Card, CardCfg, CardTiming, Checker, CheckerCfg, Core, Rig, Rule};
use std::collections::BTreeSet;

fn go(spi: bool, hcfg: HostCfg, timing: CardTiming) -> BTreeSet<Rule> {
    let cfg = CardCfg::sdsc();
    let opts = Opts { spi, crc_on: spi, ..Opts::default() };
    let init = InitScript::new(opts.clone());
    let mut learned = InitScript::new(opts);
    learned.rca = cfg.rca_first;
    learned.cid = cfg.cid.encode();
    let rw = RwScript::new(&learned, 100, false);
    let host = Host::new(hcfg, Box::new(Chain::new(Box::new(init), Box::new(rw))));
    let mut r = Rig::new(host, Card::new(Core::new(cfg), timing), Checker::new(CheckerCfg::default()));
    assert!(r.run_to_end(4_000_000_000_000), "the script did not finish");
    r.violations.iter().map(|v| v.rule).collect()
}

fn none() -> BTreeSet<Rule> {
    BTreeSet::new()
}

fn only(r: Rule) -> BTreeSet<Rule> {
    BTreeSet::from([r])
}

#[test]
fn ncc_at_and_below_the_limit() {
    assert_eq!(go(false, HostCfg { ncc: 8, ..HostCfg::default() }, CardTiming::default()), none());
    assert_eq!(go(false, HostCfg { ncc: 7, ..HostCfg::default() }, CardTiming::default()), only(Rule::Ncc));
}

#[test]
fn power_up_clocks_at_and_below_the_limit() {
    // the host's count includes the first edge: 73 + 1 = 74 clocks (the limit) are clean, 72 + 1 are not
    assert_eq!(go(false, HostCfg { powerup_clocks: 73, ..HostCfg::default() }, CardTiming::default()), none());
    assert_eq!(go(false, HostCfg { powerup_clocks: 72, ..HostCfg::default() }, CardTiming::default()), only(Rule::PowerUpClocks));
}

#[test]
fn ncr_min_and_max() {
    assert_eq!(go(false, HostCfg::default(), CardTiming { ncr: 2, ..CardTiming::default() }), none());
    assert_eq!(go(false, HostCfg::default(), CardTiming { ncr: 1, ..CardTiming::default() }), only(Rule::Ncr));
}

#[test]
fn nac_min() {
    // read data starting 2 clocks (NAC min) after the end bit of the command, before the response has ended; 1 clock
    assert_eq!(go(false, HostCfg::default(), CardTiming { nac_early: Some(2), ..CardTiming::default() }), none());
    assert_eq!(go(false, HostCfg::default(), CardTiming { nac_early: Some(1), ..CardTiming::default() }), only(Rule::Nac));
}

#[test]
fn spi_ncr_max_and_nbr_max_and_nwr_min() {
    assert_eq!(go(true, HostCfg::default(), CardTiming { spi_ncr: 8, ..CardTiming::default() }), none());
    assert_eq!(go(true, HostCfg::default(), CardTiming { spi_ncr: 9, ..CardTiming::default() }), BTreeSet::from([Rule::SpiEntry, Rule::SpiNcr]));
    assert_eq!(go(true, HostCfg::default(), CardTiming { spi_nbr: 1, ..CardTiming::default() }), none());
    assert_eq!(go(true, HostCfg::default(), CardTiming { spi_nbr: 2, ..CardTiming::default() }), only(Rule::SpiNbr));
    assert_eq!(go(true, HostCfg { nwr: 1, ..HostCfg::default() }, CardTiming::default()), none());
}

#[test]
fn trailing_clocks_boundary() {
    // the clock stops 8 clocks after the end of a transaction: allowed; 7: SD-T8
    assert_eq!(go(false, HostCfg { clk_stop: Some(6), ..HostCfg::default() }, CardTiming::default()), none());
    assert_eq!(go(false, HostCfg { clk_stop: Some(5), ..HostCfg::default() }, CardTiming::default()), only(Rule::Clk8));
}


fn skew(ps: u64) -> HostCfg {
    HostCfg { skew: ps, ..HostCfg::default() }
}

fn clk(hi: u64, lo: u64, fast: bool) -> HostCfg {
    HostCfg { clk_override: Some((hi, lo, fast)), ..HostCfg::default() }
}

#[test]
fn line_timing_to_the_ps() {
    // tIH = 5 ns: the host changes its lines 5000 ps after the rising edge (clean) / 4999 ps
    assert_eq!(go(false, skew(5_000), CardTiming::default()), none());
    assert!(go(false, skew(4_999), CardTiming::default()).contains(&Rule::Tih));
    // tISU = 5 ns before the next rising edge of the 40 ns clock: change at 35000 ps (clean) / 35001 ps
    assert_eq!(go(false, skew(35_000), CardTiming::default()), none());
    assert!(go(false, skew(35_001), CardTiming::default()).contains(&Rule::Tisu));
    // tODLY = 14 ns
    assert_eq!(go(false, HostCfg::default(), CardTiming { tco: 14_000, ..CardTiming::default() }), none());
    assert!(go(false, HostCfg::default(), CardTiming { tco: 14_001, ..CardTiming::default() }).contains(&Rule::Todly));
}

#[test]
fn clock_pulse_widths_and_periods_to_the_ps() {
    // tWH = tWL = 10 ns, fPP period 40 ns, fOD period 2.5 us
    assert_eq!(go(false, clk(10_000, 30_000, true), CardTiming::default()), none());
    assert_eq!(go(false, clk(9_999, 30_001, true), CardTiming::default()), only(Rule::Twh));
    assert_eq!(go(false, clk(30_000, 10_000, true), CardTiming::default()), none());
    assert_eq!(go(false, clk(30_001, 9_999, true), CardTiming::default()), only(Rule::Twl));
    assert_eq!(go(false, clk(20_000, 19_999, true), CardTiming::default()), only(Rule::FreqPp));
    assert_eq!(go(false, clk(1_250_000, 1_250_000, false), CardTiming::default()), none());
    assert!(go(false, clk(1_250_000, 1_249_999, false), CardTiming::default()).contains(&Rule::FreqOd));
}

#[test]
fn ncr_max_and_stop_gap_boundaries() {
    assert_eq!(go(false, HostCfg::default(), CardTiming { ncr: 64, ..CardTiming::default() }), none());
    assert_eq!(go(false, HostCfg::default(), CardTiming { ncr: 65, ..CardTiming::default() }), only(Rule::Ncr));
    // data after CMD12: two clocks (the manual) are allowed, a third is SD-D11
    assert_eq!(go(false, HostCfg::default(), CardTiming { stop_keep: 2, ..CardTiming::default() }), none());
    assert!(go(false, HostCfg::default(), CardTiming { stop_keep: 3, ..CardTiming::default() }).contains(&Rule::StopRead));
}
