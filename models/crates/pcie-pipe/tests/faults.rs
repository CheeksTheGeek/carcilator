// SPDX-License-Identifier: GPL-3.0-or-later
//! The link-level matrix: the reference MAC against the PHY with the checker on: clean runs report nothing; every injected fault is
//! caught by its own rule ID (the run is bounded; the rule fires, not a timeout).
use pcie_pipe::harness::Bench;
use pcie_pipe::mac::MacFaults;
use pcie_pipe::phy::PhyFaults;

fn clean(max_rate: u8, lanes: usize) {
    let mut b = Bench::new(max_rate, lanes, MacFaults::default(), PhyFaults::default(), 0);
    assert!(b.run(1_000_000), "link did not come up and finish: {:?}", b.mac.st);
    for v in b.violations() {
        println!("{v}");
    }
    assert!(b.violations().is_empty());
    assert_eq!(b.mac.final_rate, max_rate);
    assert_eq!(b.mac.mb_read_back, Some(0x15), "message-bus write/read round trip");
}

#[test]
fn clean_gen1_x1() {
    clean(0, 1);
}
#[test]
fn clean_gen2_x1() {
    clean(1, 1);
}
#[test]
fn clean_gen1_x4() {
    clean(0, 4);
}
#[test]
fn clean_gen1_x8() {
    clean(0, 8);
}
#[test]
fn clean_gen2_x4() {
    clean(1, 4);
}

fn caught(rule: &str, max_rate: u8, mf: MacFaults, pf: PhyFaults, skp: i8) {
    let mut b = Bench::new(max_rate, 1, mf, pf, skp);
    if skp != 0 {
        // let the link sit in L0 across several SKP ordered sets
        b.mac.cfg.mem_test = false;
        b.run(12_000);
    } else {
        b.run(400_000);
    }
    let r = b.rules();
    assert!(r.contains(&rule), "{rule} not reported; got {r:?}");
}

macro_rules! mac_fault {
    ($name:ident, $rule:expr, $rate:expr, $($f:ident),+) => {
        #[test]
        fn $name() {
            let mut mf = MacFaults::default();
            $(mf.$f = true;)+
            caught($rule, $rate, mf, PhyFaults::default(), 0);
        }
    };
}
macro_rules! phy_fault {
    ($name:ident, $rule:expr, $rate:expr, $skp:expr, $($f:ident = $v:expr),+) => {
        #[test]
        fn $name() {
            let mut pf = PhyFaults::default();
            $(pf.$f = $v;)+
            caught($rule, $rate, MacFaults::default(), pf, $skp);
        }
    };
}

mac_fault!(fault_bad_reset_values, "PIPE-RST-01", 0, bad_reset_values);
mac_fault!(fault_op_before_phystatus, "PIPE-RST-02", 0, op_before_phystatus);
mac_fault!(fault_illegal_power_step, "PIPE-PWR-01", 0, illegal_power_step);
mac_fault!(fault_power_while_pending, "PIPE-PWR-02", 0, power_while_pending);
mac_fault!(fault_rate_change_no_wait, "PIPE-PWR-02", 1, rate_change_no_wait);
mac_fault!(fault_idle_low_in_p1, "PIPE-PWR-03", 0, idle_low_in_p1);
mac_fault!(fault_compliance_in_p1, "PIPE-PWR-04", 0, compliance_in_p1);
mac_fault!(fault_rate_change_not_idle, "PIPE-RATE-01", 1, rate_change_not_idle);
mac_fault!(fault_reserved_rate, "PIPE-RATE-02", 1, reserved_rate);
mac_fault!(fault_idle_drop_before_status, "PIPE-RATE-03", 1, idle_drop_before_status);
mac_fault!(fault_detect_not_idle, "PIPE-DET-01", 0, detect_not_idle);
mac_fault!(fault_detect_early_drop, "PIPE-DET-02", 0, detect_early_drop);
mac_fault!(fault_idle_toggle_invalid, "PIPE-EI-01", 0, idle_toggle_invalid);
mac_fault!(fault_bad_cadence, "PIPE-DV-01", 0, bad_cadence);

phy_fault!(fault_phy_phystatus_two_cycles, "PIPE-STA-01", 0, 0, phystatus_two_cycles = true);
phy_fault!(fault_phy_spurious_phystatus, "PIPE-STA-02", 0, 0, spurious_phystatus_at = Some(1000));
phy_fault!(fault_phy_no_phystatus_rate, "PIPE-STA-03", 1, 0, no_phystatus_rate = true);
phy_fault!(fault_phy_detect_bad_rxstatus, "PIPE-DET-03", 0, 0, detect_bad_rxstatus = true);
phy_fault!(fault_phy_rxdv_without_rxvalid, "PIPE-DV-02", 0, 0, rxdv_without_rxvalid = true);
phy_fault!(fault_phy_rxdv_wrong_rate, "PIPE-DV-03", 0, 0, rxdv_wrong_rate = true);
phy_fault!(fault_phy_skp_status_two_cycles, "PIPE-RX-01", 0, 1, skp_status_two_cycles = true);
phy_fault!(fault_phy_rxvalid_in_idle, "PIPE-RX-02", 0, 0, rxvalid_in_idle = true);
phy_fault!(fault_phy_standby_status_stuck, "PIPE-RX-03", 0, 0, standby_status_stuck = true);
phy_fault!(fault_phy_no_write_ack, "PIPE-MB-07", 0, 0, no_write_ack = true);
phy_fault!(fault_phy_spurious_write_ack, "PIPE-MB-08", 0, 0, spurious_write_ack_at = Some(1000));

fn clean_eb(adj: i8) {
    let mut b = Bench::new(0, 1, MacFaults::default(), PhyFaults::default(), adj);
    b.mac.cfg.mem_test = false;
    b.run(9_000);
    assert!(b.mac.l0_cycle.is_some(), "no L0 with the elastic buffer adjusting");
    assert!(b.violations().is_empty(), "{:?}", b.violations());
    assert!(b.mac.dll.skps >= 2 && b.mac.dll.bad_dllp_crc == 0 && b.mac.dll.bad_lcrc == 0, "{:?}", b.mac.dll);
}

#[test]
fn clean_elastic_buffer_removes_skp() {
    clean_eb(-1);
}
#[test]
fn clean_elastic_buffer_adds_skp() {
    clean_eb(1);
}

#[test]
fn clean_gen2_with_pclk_as_phy_input_handshake() {
    let mut b = Bench::new(1, 1, MacFaults::default(), PhyFaults::default(), 0);
    b.phy.cfg.pclk_input = true;
    assert!(b.run(1_000_000));
    assert!(b.violations().is_empty(), "{:?}", b.violations());
    assert_eq!(b.mac.final_rate, 1);
}
