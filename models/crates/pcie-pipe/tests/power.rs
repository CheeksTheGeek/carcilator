// SPDX-License-Identifier: GPL-3.0-or-later
//! Loopback, beacon, P2 and the asynchronous power change of the L1-substate states (Rev 7.1 sections 8.16, 8.8, 8.11, 8.3.1): PHY model,
//! the checker's rules on them, and the faults the rules catch. What the specification leaves to the implementer is marked "defined
//! here" in docs/ref/pipe/rules.md (PowerDown 4 / 5 as L1.1 / L1.2, the bounds, the beacon stimulus).
use pcie_pipe::harness::Bench;
use pcie_pipe::mac::MacCfg;
use pcie_pipe::partner;
use pcie_pipe::phy::{Phy, PhyCfg, PhyFaults};
use pcie_pipe::pipe::*;
use pcie_pipe::rules::{CheckCfg, Checker};

#[test]
fn loopback_in_a_link_that_goes_on_to_move_memory() {
    // x1 and x4, Gen1 and Gen2, every width: the MAC enters loopback when the data link is up, the PHY sends back what it receives, the MAC
    // leaves it with a SKP ordered set, and the memory write / read that follows still works with the checker clean
    let mut n = 0;
    for lanes in [1usize, 4] {
        for rate in [0u8, 1] {
            for (width, pclk) in [(0u8, 500u32), (1, 500), (2, 500), (2, 125)] {
                let tag = format!("x{lanes} w{width} pclk {pclk} gen{}", rate + 1);
                let mut mc = MacCfg::new(lanes, rate).with_width(width, pclk);
                mc.loopback_test = true;
                let mut b = Bench::with_cfg(mc, PhyCfg::new(lanes, pclk));
                assert!(b.run(3_000_000), "{tag}: {:?}", b.mac.st);
                let v: Vec<String> = b.violations().iter().take(4).map(ToString::to_string).collect();
                assert!(v.is_empty(), "{tag}: {v:?}");
                assert!(b.mac.lb_done, "{tag}");
                // 400 PCLK of loopback on every lane: at least that many symbol times at 5.0 GT/s, half at 2.5 GT/s
                assert!(b.phy.loop_sent >= 150 * lanes as u64, "{tag}: only {} looped symbols", b.phy.loop_sent);
                let c = b.mac.completions.last().unwrap();
                assert_eq!(&c[c.len() - 4..], &[0xde, 0xad, 0xbe, 0xef], "{tag}");
                n += 1;
            }
        }
    }
    eprintln!("{n} loopback links clean");
}

/// A hand-driven PHY (x1, 8 bit, 500 MHz) with the partner training behind it, and the checker on it.
struct Rig {
    phy: Phy,
    chk: Checker,
    mac: MacSigs,
    out: PhySigs,
    cycle: u64,
}

impl Rig {
    fn new(cfg: PhyCfg) -> Rig {
        let async_power = cfg.async_power;
        let phy = Phy::new(cfg, partner::endpoint(1, 1, false));
        let mut r = Rig {
            phy,
            chk: Checker::new(CheckCfg { async_power, ..CheckCfg::new(500, 1, 0) }),
            mac: MacSigs::default(),
            out: PhySigs { phy_status: true, rx_elec_idle: true, rx_standby_status: true, ..Default::default() },
            cycle: 0,
        };
        r.ticks(6);
        r.mac.reset_n = true;
        r.ticks(30);
        r
    }

    fn tick(&mut self) {
        self.cycle += 1;
        // TxDataValid 1 in 2 at 2.5 GT/s, 8 bit, 500 MHz (Table 3-1)
        self.mac.tx_data_valid = self.cycle.is_multiple_of(2);
        self.chk.step(&self.mac, &self.out);
        self.out = self.phy.tick(&[self.mac])[0];
    }

    fn ticks(&mut self, n: u32) {
        for _ in 0..n {
            self.tick();
        }
    }

    /// A power request and the wait for its PhyStatus.
    fn power(&mut self, to: u8) {
        self.mac.power_down = to;
        self.ticks(40);
    }

    /// Up to P0 transmitting (TxElecIdle low, RxStandby low) with a data symbol pattern on TxData.
    fn go_p0(&mut self) {
        self.power(pd::P0);
        self.mac.rx_standby = false;
        while self.cycle.is_multiple_of(2) {
            self.tick();
        }
        self.mac.tx_elec_idle = false;
        self.ticks(80);
    }
}

#[test]
fn loopback_sends_back_the_received_code_groups_and_ends_with_three_bytes_of_the_ordered_set() {
    let mut r = Rig::new(PhyCfg::new(1, 500));
    r.go_p0();
    // normal transmission: the MAC's symbols (a recognisable one) go out
    r.mac.tx_data = 0x4a;
    r.mac.tx_data_k = 0;
    r.ticks(20);
    let (tx0, loop0) = (r.phy.tx_sym[0], r.phy.loop_sent);
    assert!(tx0 > 0 && loop0 == 0);
    // loopback: TxDetectRx/Loopback with TxElecIdle low. From now on every symbol the PHY sends is the code group the partner sent one
    // symbol time before, and none of the MAC's
    r.mac.tx_detect_rx = true;
    let mut checked = 0;
    for _ in 0..200 {
        let before = r.phy.partner_pins().link_out[0];
        let sent_before = r.phy.loop_sent;
        r.tick();
        if r.phy.loop_sent > sent_before {
            assert_eq!(r.phy.link_tx[0].0, before, "looped symbol is not the partner's previous code group");
            checked += 1;
        }
    }
    assert!(checked > 50, "{checked}");
    assert_eq!(r.phy.tx_sym[0], tx0, "MAC data went out during loopback");
    // the exit of section 8.16: the MAC deasserts the loopback signal and asserts TxElecIdle; three bytes of the received (ordered set)
    // symbols still go out, then the lane is idle
    r.mac.tx_detect_rx = false;
    r.mac.tx_elec_idle = true;
    r.ticks(40);
    assert_eq!(r.phy.loop_tail_sent, 3);
    assert!(r.phy.link_tx[0].1, "lane idle after the tail");
    assert!(r.chk.violations.is_empty(), "{:?}", r.chk.violations);
}

#[test]
fn loopback_fault_is_caught_and_a_mac_that_keeps_loopback_while_going_idle_is_caught() {
    let cfg = PhyCfg { faults: PhyFaults { loopback_drops_rxvalid: true, ..Default::default() }, ..PhyCfg::new(1, 500) };
    let mut r = Rig::new(cfg);
    r.go_p0();
    r.mac.tx_detect_rx = true;
    r.ticks(300);
    assert!(r.chk.violations.iter().any(|v| v.rule == "PIPE-LPB-01"), "{:?}", r.chk.violations);
    let mut r = Rig::new(PhyCfg::new(1, 500));
    r.go_p0();
    r.mac.tx_detect_rx = true;
    r.ticks(20);
    while r.cycle.is_multiple_of(2) {
        r.tick();
    }
    r.mac.tx_elec_idle = true; // idle first, loopback still asserted: the {1, 1} combination
    r.ticks(4);
    assert!(r.chk.violations.iter().any(|v| v.rule == "PIPE-LPB-02"), "{:?}", r.chk.violations);
}

#[test]
fn beacon_is_transmitted_in_p2_and_detected_as_a_deasserted_rx_elec_idle() {
    let mut cfg = PhyCfg::new(1, 500);
    cfg.beacon_rx = Some((700, 800));
    let mut r = Rig::new(cfg);
    r.go_p0();
    // idle, then P2 (P0 -> P2 is a legal request)
    while r.cycle.is_multiple_of(2) {
        r.tick();
    }
    r.mac.tx_elec_idle = true;
    r.mac.rx_standby = true;
    r.ticks(6);
    r.power(pd::P2);
    assert_eq!(r.phy.lane_power(0), pd::P2);
    // transmit a beacon: TxElecIdle deasserted in P2 (Table 8-5), TxDetectRx a don't care
    while r.cycle.is_multiple_of(2) {
        r.tick();
    }
    r.mac.tx_elec_idle = false;
    let mut rx_idle_low = 0;
    while r.cycle < 1000 {
        r.tick();
        if !r.out.rx_elec_idle {
            rx_idle_low += 1;
        }
        assert!(!r.out.rx_valid, "RxValid in P2");
    }
    assert!(r.phy.beacon_tx_cycles[0] > 300 || r.cycle > 1000, "{}", r.phy.beacon_tx_cycles[0]);
    assert_eq!(rx_idle_low, r.phy.beacon_rx_cycles[0] as u32);
    assert!((90..=100).contains(&rx_idle_low), "RxElecIdle low for {rx_idle_low} cycles, the beacon window is 100");
    // the MAC ends the beacon (TxElecIdle) and only then leaves P2
    while r.cycle.is_multiple_of(2) {
        r.tick();
    }
    r.mac.tx_elec_idle = true;
    r.ticks(4);
    r.power(pd::P0);
    assert_eq!(r.phy.lane_power(0), pd::P0);
    assert!(r.chk.violations.is_empty(), "{:?}", r.chk.violations);
}

#[test]
fn beacon_rules_have_their_negatives_at_phy_level() {
    // leaving P2 with the beacon on
    let mut r = Rig::new(PhyCfg::new(1, 500));
    r.go_p0();
    while r.cycle.is_multiple_of(2) {
        r.tick();
    }
    r.mac.tx_elec_idle = true;
    r.mac.rx_standby = true;
    r.ticks(6);
    r.power(pd::P2);
    while r.cycle.is_multiple_of(2) {
        r.tick();
    }
    r.mac.tx_elec_idle = false;
    r.ticks(20);
    r.mac.power_down = pd::P0;
    r.ticks(20);
    assert!(r.chk.violations.iter().any(|v| v.rule == "PIPE-BCN-01"), "{:?}", r.chk.violations);
    // a PHY that raises RxValid in P2
    let cfg = PhyCfg { faults: PhyFaults { rxvalid_in_p2: true, ..Default::default() }, ..PhyCfg::new(1, 500) };
    let mut r = Rig::new(cfg);
    r.go_p0();
    while r.cycle.is_multiple_of(2) {
        r.tick();
    }
    r.mac.tx_elec_idle = true;
    r.mac.rx_standby = true;
    r.ticks(6);
    r.power(pd::P2);
    r.ticks(400);
    assert!(r.chk.violations.iter().any(|v| v.rule == "PIPE-BCN-02"), "{:?}", r.chk.violations);
}

#[test]
fn asynchronous_power_changes_between_states_without_pclk_use_the_acknowledge() {
    let mut cfg = PhyCfg::new(1, 500);
    cfg.async_power = true;
    let mut r = Rig::new(cfg);
    r.go_p0();
    while r.cycle.is_multiple_of(2) {
        r.tick();
    }
    r.mac.tx_elec_idle = true;
    r.mac.rx_standby = true;
    r.ticks(6);
    r.power(pd::P2);
    // P2 -> L1.1 (PowerDown 4, defined here) -> L1.2 (5) -> P2 -> P0: the three changes between PCLK-less states are acknowledged
    let mut high_cycles = Vec::new();
    for to in [4u8, 5, pd::P2] {
        r.mac.power_down = to;
        let mut seen = 0u32;
        let mut acked = false;
        for _ in 0..80 {
            r.tick();
            if r.out.phy_status {
                seen += 1;
                if seen == 12 && !acked {
                    // the MAC acknowledges after a while: PhyStatus has been held for all of that time
                    r.mac.async_power_change_ack = true;
                    acked = true;
                }
            } else if acked {
                r.mac.async_power_change_ack = false;
            }
        }
        assert!(acked, "PhyStatus never asserted for PowerDown {to}");
        assert!(!r.out.phy_status);
        assert_eq!(r.phy.lane_power(0), to);
        high_cycles.push(seen);
    }
    assert!(high_cycles.iter().all(|&n| (12..=14).contains(&n)), "{high_cycles:?}: PhyStatus is held until the acknowledge, then falls");
    // out of the PCLK-less states into P0: an ordinary one-cycle PhyStatus
    r.power(pd::P0);
    assert_eq!(r.phy.lane_power(0), pd::P0);
    assert!(r.chk.violations.is_empty(), "{:?}", r.chk.violations);
}

#[test]
fn a_phy_that_ignores_the_acknowledge_is_caught() {
    let cfg = PhyCfg { async_power: true, faults: PhyFaults { async_ack_ignored: true, ..Default::default() }, ..PhyCfg::new(1, 500) };
    let mut r = Rig::new(cfg);
    r.go_p0();
    while r.cycle.is_multiple_of(2) {
        r.tick();
    }
    r.mac.tx_elec_idle = true;
    r.mac.rx_standby = true;
    r.ticks(6);
    r.power(pd::P2);
    r.mac.power_down = 4;
    let mut acked = false;
    let mut seen = 0;
    for _ in 0..80 {
        r.tick();
        if r.out.phy_status {
            seen += 1;
            if seen == 6 && !acked {
                r.mac.async_power_change_ack = true;
                acked = true;
            }
        }
    }
    assert!(r.chk.violations.iter().any(|v| v.rule == "PIPE-ASY-01"), "{:?}", r.chk.violations);
}
