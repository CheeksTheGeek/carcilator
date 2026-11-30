// SPDX-License-Identifier: GPL-3.0-or-later
//! The PIPE checker driven signal by signal, no PHY model behind it: every bound (cycle counts, state sets, run lengths) is pinned from both sides.
//! Written after a mutation run (tools/mutate, docs/ref/pipe/mutation-report.md) showed the model-driven tests left them free.
use pcie_pipe::mbus::{CMD_READ_CPL, CMD_WR_COMMITTED};
use pcie_pipe::pipe::*;
use pcie_pipe::rules::{CheckCfg, Checker};

struct S {
    c: Checker,
    m: MacSigs,
    p: PhySigs,
    n: u64,
}

impl S {
    fn with(cfg: CheckCfg) -> S {
        S { c: Checker::new(cfg), m: MacSigs::default(), p: PhySigs { rx_elec_idle: true, rx_standby_status: true, ..Default::default() }, n: 0 }
    }
    /// 250 MHz PCLK, 8 bit, 2.5 GT/s: TxDataValid / RxDataValid constantly high (N = 1). Reset released, quiet in P1.
    fn up_cfg(cfg: CheckCfg) -> S {
        let mut s = S::with(cfg);
        s.run(3);
        s.m.reset_n = true;
        s.run(3);
        s
    }
    fn up() -> S {
        S::up_cfg(CheckCfg::new(250, 1, 0))
    }
    fn step(&mut self) {
        self.n += 1;
        self.c.step(&self.m, &self.p);
    }
    fn run(&mut self, k: u64) {
        for _ in 0..k {
            self.step();
        }
    }
    /// One PhyStatus pulse, then two quiet cycles.
    fn pulse(&mut self) {
        self.p.phy_status = true;
        self.step();
        self.p.phy_status = false;
        self.run(2);
    }
    /// A power request and its completion.
    fn power(&mut self, to: u8) {
        self.m.power_down = to;
        self.step();
        self.pulse();
    }
    /// The cycles at which `rule` was reported.
    fn at(&self, rule: &str) -> Vec<u64> {
        self.c.violations.iter().filter(|v| v.rule == rule).map(|v| v.cycle).collect()
    }
    fn msgs(&self, rule: &str) -> Vec<String> {
        self.c.violations.iter().filter(|v| v.rule == rule).map(|v| v.msg.clone()).collect()
    }
    fn has(&self, rule: &str) -> bool {
        !self.at(rule).is_empty()
    }
}

#[test]
fn the_bring_up_is_clean() {
    let s = S::up();
    assert!(s.c.violations.is_empty(), "{:?}", s.c.violations.iter().map(ToString::to_string).collect::<Vec<_>>());
}

/// Reset values: the rule re-arms when the reset values are right again (a good reset cycle) or when Reset# is released, so a second bad reset is
/// reported again.
#[test]
fn the_reset_value_rule_reports_every_episode() {
    let mut s = S::with(CheckCfg::new(250, 1, 0));
    s.m.tx_detect_rx = true;
    s.run(3);
    assert_eq!(s.at("PIPE-RST-01").len(), 1, "one report for the episode");
    // right values during reset, then bad again
    s.m.tx_detect_rx = false;
    s.run(2);
    s.m.tx_detect_rx = true;
    s.run(3);
    assert_eq!(s.at("PIPE-RST-01").len(), 2, "a new episode is reported again");
    // Reset# released with the bad value still driven, then asserted again with it
    s.m.reset_n = true;
    s.run(2);
    s.m.reset_n = false;
    s.run(3);
    assert_eq!(s.at("PIPE-RST-01").len(), 3, "a release between two resets ends the episode");
}

/// PHY status held after Reset# for more than the bound.
#[test]
fn phystatus_held_after_reset_is_bounded() {
    let mut cfg = CheckCfg::new(250, 1, 0);
    cfg.status_bound = 16;
    for (hold, flagged) in [(16u64, false), (17, false), (18, true)] {
        let mut s = S::with(cfg.clone());
        s.run(3);
        s.m.reset_n = true;
        s.p.phy_status = true;
        s.run(hold);
        s.p.phy_status = false;
        s.run(2);
        assert_eq!(s.has("PIPE-STA-03"), flagged, "PhyStatus held {hold} PCLK from the Reset# release");
    }
}

#[test]
fn power_down_transitions_are_legal_through_p0_and_free_for_phy_specific_states() {
    let legal = |o: u8, n: u8| (o == 0 && matches!(n, 1..=3)) || (n == 0 && matches!(o, 1..=3)) || o > 3 || n > 3;
    for o in 0..6u8 {
        for n in 0..6u8 {
            if o == n {
                continue;
            }
            let mut s = S::up();
            if o != pd::P1 {
                s.power(o);
            }
            let before = s.n;
            s.m.power_down = n;
            s.step();
            let bad = s.at("PIPE-PWR-01").iter().any(|&c| c > before);
            assert_eq!(bad, !legal(o, n), "PowerDown {o} -> {n}");
        }
    }
}

fn rate_case(max_rate: u8, rate: u8, width: u8) -> bool {
    let mut s = S::up_cfg(CheckCfg::new(500, max_rate, 0));
    s.m.rate = rate;
    s.m.width = width;
    s.step();
    s.has("PIPE-RATE-02")
}

#[test]
fn undefined_rate_and_width_are_reported() {
    assert!(!rate_case(1, 1, 0));
    assert!(!rate_case(1, 0, 1));
    assert!(rate_case(1, 2, 0), "rate above what the PHY supports");
    assert!(rate_case(1, 1, 3), "width 3 is not defined");
    assert!(rate_case(1, 0, 3));
    assert!(rate_case(1, 7, 0), "rate 7 is not defined");
    assert!(rate_case(7, 7, 0));
}

#[test]
fn rate_changes_need_idle_and_in_p0_the_receiver_in_standby() {
    // P1: RxStandby does not matter
    let mut s = S::up_cfg(CheckCfg::new(500, 1, 0));
    s.m.rx_standby = false;
    s.m.rate = 1;
    s.step();
    assert!(!s.has("PIPE-RATE-01"), "P1 with RxStandby low");
    // P1 with TxElecIdle low
    let mut s = S::up_cfg(CheckCfg::new(500, 1, 0));
    s.m.tx_elec_idle = false;
    s.m.rate = 1;
    s.step();
    assert!(s.has("PIPE-RATE-01"));
    // P0: RxStandby must be high
    for (standby, flagged) in [(true, false), (false, true)] {
        let mut s = S::up_cfg(CheckCfg::new(500, 1, 0));
        s.power(pd::P0);
        s.m.rx_standby = standby;
        s.step();
        s.m.rate = 1;
        s.step();
        assert_eq!(s.has("PIPE-RATE-01"), flagged, "P0 with RxStandby {standby}");
    }
    // P2 is not a state a rate change is allowed in
    let mut s = S::up_cfg(CheckCfg::new(500, 1, 0));
    s.power(pd::P2);
    s.m.rate = 1;
    s.step();
    assert!(s.has("PIPE-RATE-01"));
}

#[test]
fn a_receiver_detect_while_a_request_waits_is_reported() {
    let mut s = S::up_cfg(CheckCfg::new(500, 1, 0));
    s.m.rate = 1;
    s.step();
    s.m.tx_detect_rx = true;
    s.step();
    assert!(s.msgs("PIPE-PWR-02").iter().any(|m| m.contains("TxDetectRx asserted while")), "{:?}", s.msgs("PIPE-PWR-02"));
    // with nothing outstanding it is a plain detect request
    let mut s = S::up_cfg(CheckCfg::new(500, 1, 0));
    s.m.tx_detect_rx = true;
    s.step();
    assert!(!s.has("PIPE-PWR-02"));
}

#[test]
fn a_request_without_phystatus_is_reported_after_the_bound() {
    let mut cfg = CheckCfg::new(250, 1, 0);
    cfg.status_bound = 8;
    let mut s = S::up_cfg(cfg);
    s.m.power_down = pd::P0;
    s.step();
    let t0 = s.n;
    s.run(8);
    assert!(!s.has("PIPE-STA-03"), "{} PCLK after the request", s.n - t0);
    s.step();
    assert_eq!(s.at("PIPE-STA-03"), vec![t0 + 9]);
}

/// P0 loopback (TxDetectRx with TxElecIdle low): RxValid low for 16 PCLK while the line is active is a violation once the loopback has run for
/// more than 64 PCLK.
#[test]
fn loopback_rxvalid_rule_has_both_thresholds() {
    let lb = || {
        let mut s = S::up();
        s.power(pd::P0);
        s.m.tx_elec_idle = false;
        s.m.rx_standby = false;
        s.p.rx_standby_status = false;
        s.p.rx_elec_idle = false;
        s.run(10);
        s
    };
    // RxValid low from before the loopback: the 65th loopback cycle
    let mut s = lb();
    s.m.tx_detect_rx = true;
    s.step();
    let l = s.n;
    s.run(70);
    assert_eq!(s.at("PIPE-LPB-01"), vec![l + 64]);
    // RxValid high for 70 PCLK, then low: the 16th low cycle
    let mut s = lb();
    s.p.rx_valid = true;
    s.m.tx_detect_rx = true;
    s.run(70);
    s.p.rx_valid = false;
    s.step();
    let l = s.n;
    s.run(14);
    assert!(!s.has("PIPE-LPB-01"), "15 low cycles");
    s.step();
    assert_eq!(s.at("PIPE-LPB-01"), vec![l + 15]);
}

/// RxValid in P2 and in the PHY-specific states 4 and 5 (which lack PCLK like P2).
#[test]
fn rxvalid_in_the_low_power_states_is_reported() {
    for (state, flagged) in [(pd::P0, false), (pd::P0S, false), (pd::P1, false), (pd::P2, true), (4, true), (5, true)] {
        let mut s = S::up();
        if state != pd::P1 {
            s.power(state);
        }
        s.p.rx_valid = true;
        s.p.rx_elec_idle = false;
        s.step();
        assert_eq!(s.has("PIPE-BCN-02"), flagged, "RxValid in power state {state}");
    }
}

fn async_up() -> S {
    let mut cfg = CheckCfg::new(250, 1, 0);
    cfg.async_power = true;
    cfg.status_bound = 8;
    let mut s = S::up_cfg(cfg);
    s.power(pd::P2);
    // P2 -> state 4: both without PCLK, so the PhyStatus is answered by AsyncPowerChangeAck
    s.m.power_down = 4;
    s.step();
    s
}

/// The MAC acknowledges an asynchronous power change; the PHY lowers PhyStatus within 4 PCLK of that.
#[test]
fn asynchronous_power_change_handshake_bounds() {
    for (hold, flagged) in [(4u64, false), (5, true)] {
        let mut s = async_up();
        s.p.phy_status = true;
        s.step();
        s.m.async_power_change_ack = true;
        s.step();
        let t = s.n;
        s.run(hold);
        let v = s.at("PIPE-ASY-01");
        assert_eq!(v.is_empty(), !flagged, "PhyStatus still high {hold} PCLK after the acknowledge: {v:?} (ack at {t})");
        if flagged {
            assert_eq!(v, vec![t + 5]);
        }
    }
    // no acknowledge: reported after status_bound PCLK
    let mut s = async_up();
    s.p.phy_status = true;
    s.step();
    let t0 = s.n;
    s.run(8);
    assert!(!s.has("PIPE-ASY-02"), "{:?}", s.c.violations.iter().map(ToString::to_string).collect::<Vec<_>>());
    s.step();
    assert_eq!(s.at("PIPE-ASY-02"), vec![t0 + 9]);
}

/// AsyncPowerChangeAck without a PhyStatus of an asynchronous change: tolerated for two cycles, reported on the third.
#[test]
fn a_stray_acknowledge_is_reported_on_the_third_cycle() {
    for (n, flagged) in [(2u64, false), (3, true), (4, true)] {
        let mut s = S::up();
        s.m.async_power_change_ack = true;
        s.run(n);
        assert_eq!(s.has("PIPE-ASY-02"), flagged, "{n} cycles of AsyncPowerChangeAck");
    }
}

/// TxDataValid: constantly high where N = 1, every N-th PCLK otherwise; not judged from 8.0 GT/s on (the block gap rule takes over).
#[test]
fn txdatavalid_cadence() {
    // N = 1 at 2.5 GT/s: low is a violation at once
    let mut s = S::up();
    s.m.tx_data_valid = false;
    s.step();
    assert!(s.msgs("PIPE-DV-01").iter().any(|m| m.contains("constantly high")), "{:?}", s.msgs("PIPE-DV-01"));
    assert_eq!(s.at("PIPE-DV-01"), vec![s.n]);
    // N = 1 at 5.0 GT/s (500 MHz, 8 bit)
    let mut s = S::up_cfg(CheckCfg::new(500, 2, 0));
    s.m.rate = 1;
    s.step();
    s.pulse();
    s.c.violations.clear(); // the constantly high TxDataValid of the bring-up is not the N = 2 cadence of the 2.5 GT/s mode before it
    s.run(2);
    assert!(!s.has("PIPE-DV-01"));
    s.m.tx_data_valid = false;
    s.step();
    assert!(s.has("PIPE-DV-01"), "rate 1 is judged");
    // 8.0 GT/s at 1 GHz: N = 1 numerically, but not judged
    let mut s = S::up_cfg(CheckCfg::new(1000, 2, 0));
    s.m.rate = 2;
    s.step();
    s.pulse();
    s.c.violations.clear();
    s.m.tx_data_valid = false;
    s.run(3);
    assert!(!s.has("PIPE-DV-01"), "rate 2 is not judged by this rule");
    // N = 2 (500 MHz, 2.5 GT/s): a gap of more than N PCLK is reported on the cycle after it was due
    let mut s = S::with(CheckCfg::new(500, 1, 0));
    s.m.tx_data_valid = false;
    s.run(3);
    s.m.reset_n = true;
    s.run(5);
    s.m.tx_data_valid = true;
    s.step();
    let v0 = s.n;
    s.m.tx_data_valid = false;
    s.run(2);
    assert!(!s.has("PIPE-DV-01"), "gap of {} is still within N", 2);
    s.step();
    assert_eq!(s.at("PIPE-DV-01"), vec![v0 + 3]);
    // an early valid is a spacing violation
    let mut s = S::with(CheckCfg::new(500, 1, 0));
    s.m.tx_data_valid = false;
    s.run(3);
    s.m.reset_n = true;
    s.run(5);
    s.m.tx_data_valid = true;
    s.step();
    s.step();
    assert!(s.msgs("PIPE-DV-01").iter().any(|m| m.contains("spaced 1")), "{:?}", s.msgs("PIPE-DV-01"));
}

/// RxDataValid must be constantly high where N = 1 once the receive path has delivered 5 consecutive RxValid words.
#[test]
fn rxdatavalid_rule_starts_after_five_valid_words() {
    let mut s = S::with(CheckCfg::new(250, 1, 0));
    s.m.reset_n = true;
    s.m.power_down = pd::P0;
    s.m.rx_standby = false;
    s.p.rx_standby_status = false;
    s.p.rx_valid = true;
    s.p.rx_elec_idle = false;
    s.p.rx_data_valid = false;
    s.run(8);
    assert_eq!(s.at("PIPE-DV-03"), vec![5]);
}

/// RxStandbyStatus follows RxStandby within 8 PCLK in P0 and P0s.
#[test]
fn rx_standby_status_must_follow_within_eight_cycles() {
    for (state, flagged) in [(pd::P0, true), (pd::P0S, true), (pd::P1, false)] {
        let mut s = S::up();
        if state != pd::P1 {
            s.power(state);
        }
        s.m.rx_standby = false;
        s.step();
        let c = s.n;
        s.run(6);
        assert!(!s.has("PIPE-RX-03"), "state {state}: {} cycles after the change", s.n - c);
        s.run(2);
        assert_eq!(s.at("PIPE-RX-03"), if flagged { vec![c + 8] } else { vec![] }, "power state {state}");
    }
}

#[test]
fn message_bus_response_rules() {
    // a read completion with no read outstanding
    let mut s = S::up();
    for b in [CMD_READ_CPL << 4, 0x5a] {
        s.p.p2m = b;
        s.step();
    }
    s.p.p2m = 0;
    s.step();
    assert!(s.msgs("PIPE-MB-08").iter().any(|m| m.contains("read completion")), "{:?}", s.msgs("PIPE-MB-08"));
    // a write_committed that is never acknowledged: reported once the bound has passed
    let mut cfg = CheckCfg::new(250, 1, 0);
    cfg.mb_bound = 8;
    let mut s = S::up_cfg(cfg);
    for b in [CMD_WR_COMMITTED << 4, 0x01, 0x02] {
        s.m.m2p = b;
        s.step();
    }
    s.m.m2p = 0;
    let t = s.n;
    s.run(8);
    assert!(!s.has("PIPE-MB-07"), "{} PCLK after the command", s.n - t);
    s.step();
    assert_eq!(s.at("PIPE-MB-07"), vec![t + 9]);
}
