// SPDX-License-Identifier: GPL-3.0-or-later
//! Rate and Width are "per-lane or shared" inputs (Rev 7.1 Table 10-1): a MAC drives them alike on every lane. A reference MAC that
//! drives them differently on one lane of a x4 link is caught by PIPE-LNK-01 on exactly that lane, with a clean run beside it; PHY
//! faults restricted to one lane (`PhyFaults::lane`) are caught on that lane only.
use pcie_pipe::harness::Bench;
use pcie_pipe::mac::{MacCfg, MacFaults};
use pcie_pipe::phy::{PhyCfg, PhyFaults};

fn bench(mf: MacFaults, pf: PhyFaults) -> Bench {
    let mut mc = MacCfg::new(4, 0);
    mc.faults = mf;
    mc.mem_test = false;
    let mut pc = PhyCfg::new(4, 500);
    pc.faults = pf;
    Bench::with_cfg(mc, pc)
}

#[test]
fn a_clean_x4_link_has_no_link_level_violation() {
    let mut b = bench(MacFaults::default(), PhyFaults::default());
    b.run(6_000);
    assert!(b.violations().is_empty(), "{:?}", b.violations().iter().take(3).map(ToString::to_string).collect::<Vec<_>>());
}

#[test]
fn rate_driven_differently_on_lane_2_is_flagged_on_lane_2() {
    let mut b = bench(MacFaults { lane_rate: Some(2), ..Default::default() }, PhyFaults::default());
    b.run(6_000);
    let v: Vec<_> = b.link.violations.iter().collect();
    assert!(!v.is_empty() && v.iter().all(|x| (x.rule, x.lane) == ("PIPE-LNK-01", 2)), "{v:?}");
    assert!(v[0].msg.contains("Rate"), "{}", v[0].msg);
}

#[test]
fn width_driven_differently_on_lane_3_is_flagged_on_lane_3() {
    let mut b = bench(MacFaults { lane_width: Some(3), ..Default::default() }, PhyFaults::default());
    b.run(6_000);
    let v: Vec<_> = b.link.violations.iter().collect();
    assert!(!v.is_empty() && v.iter().all(|x| (x.rule, x.lane) == ("PIPE-LNK-01", 3)), "{v:?}");
    assert!(v[0].msg.contains("Width"), "{}", v[0].msg);
}

#[test]
fn phy_faults_hit_the_lane_they_name() {
    for (name, rule) in [("phystatus", "PIPE-STA-01"), ("standby", "PIPE-RX-03"), ("rxdv", "PIPE-DV-02"), ("rxvalid_idle", "PIPE-RX-02")] {
        for lane in [1usize, 3] {
            let mut pf = PhyFaults { lane: Some(lane), ..Default::default() };
            match name {
                "phystatus" => pf.phystatus_two_cycles = true,
                "standby" => pf.standby_status_stuck = true,
                "rxdv" => pf.rxdv_without_rxvalid = true,
                _ => pf.rxvalid_in_idle = true,
            }
            let mut b = bench(MacFaults::default(), pf);
            b.run(8_000);
            let hits: Vec<(usize, &str)> = b.violations().iter().map(|v| (v.lane, v.rule)).collect();
            assert!(hits.contains(&(lane, rule)), "{name} on lane {lane}: {hits:?}");
            assert!(hits.iter().all(|&(l, _)| l == lane), "{name} on lane {lane} leaked to other lanes: {hits:?}");
        }
    }
}
