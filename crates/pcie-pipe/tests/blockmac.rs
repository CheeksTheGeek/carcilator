// SPDX-License-Identifier: GPL-3.0-or-later
//! The block-mode reference MAC (`blockmac.rs`) against the PHY model with a spec-mode partner: Polling, Configuration, Recovery.Speed with
//! equalization and L0 at 8.0, 16.0 and 32.0 GT/s over PIPE words (`TxStartBlock` / `RxStartBlock`), with the PIPE block rules
//! (`PIPE-BLK-*`) on both directions and the lane checker of the spec layer on both lanes' transmit pins.

use pcie_pipe::blockmac::{BlockMac, BlockMacCfg};
use pcie_pipe::phy::{Phy, PhyCfg};
use pcie_pipe::pipe::*;
use pcievhost::specphy::checker::OsStats;
use pcievhost::specphy::train::{Cfg, Role};
use pcievhost::specphy::trainnode::TrainNode;

pub struct Out {
    pub ok: bool,
    pub mac: BlockMac,
    pub phy: Phy,
    pub cycles: u64,
}

pub fn run(target: u8, lanes: usize, pclk: u32, mut tweak: impl FnMut(&mut BlockMacCfg, &mut Cfg, &mut Cfg), max: u64, extra: u64) -> Out {
    let mut mc = BlockMacCfg::new(lanes);
    mc.pclk_mhz = pclk;
    let (mut cd, mut cu) = (Cfg::new(Role::Dsp, lanes, 4), Cfg::new(Role::Usp, lanes, 4));
    tweak(&mut mc, &mut cd, &mut cu);
    let mut up = TrainNode::new(cu);
    up.enable_check();
    let mut dn = TrainNode::new(cd);
    dn.request_speed(target);
    dn.enable_check();
    let mut pc = PhyCfg::new(lanes, pclk);
    pc.max_rate = 4;
    let mut phy = Phy::with_node(pc, up);
    let mut mac = BlockMac::new(mc, dn);
    let mut ph = vec![PhySigs { phy_status: true, rx_elec_idle: true, rx_standby_status: true, ..Default::default() }; lanes];
    let mut cycles = 0;
    let mut ok = false;
    let mut left = extra;
    for _ in 0..max {
        cycles += 1;
        let m = mac.step(&ph);
        ph = phy.tick(&m);
        if mac.in_l0() && mac.rate() == target && mac.node.rate() == target {
            ok = true;
            if left == 0 {
                break;
            }
            left -= 1;
        }
    }
    Out { ok, mac, phy, cycles }
}

fn stats(o: &Out) -> [OsStats; 2] {
    [o.mac.node.checked().0, o.phy.node().unwrap().checked().0]
}

#[test]
fn reference_mac_reaches_l0_at_gen3_gen4_gen5_over_pipe_blocks() {
    for (target, pclk) in [(2u8, 1000u32), (3, 1000), (4, 1000)] {
        let o = run(target, 4, pclk, |_, _, _| {}, 8_000_000, 3000);
        if !o.ok {
            let p = o.phy.node().unwrap();
            eprintln!("MAC core {:?}\nPHY core {:?}\nMAC eq {:?}\nPHY eq {:?}\n{:?}\n{:?}", o.mac.node.core.log.iter().rev().take(14).collect::<Vec<_>>(), p.core.log.iter().rev().take(14).collect::<Vec<_>>(), o.mac.node.core.eq_log.iter().rev().take(6).collect::<Vec<_>>(), p.core.eq_log.iter().rev().take(6).collect::<Vec<_>>(), o.mac.node.core.stats, p.core.stats);
        }
        assert!(o.ok, "target {target}: mac {:?} node {:?} rate {} log {:?}", o.mac.in_l0(), o.mac.node.core.state(), o.mac.rate(), o.mac.log.iter().rev().take(12).collect::<Vec<_>>());
        assert!(o.mac.node.core.eq_done(target), "equalization at {target}");
        let ids = o.mac.pipe_ids();
        assert!(ids.is_empty(), "target {target}: PIPE rules {ids:?}");
        for (who, n) in [("mac", &o.mac.node), ("phy partner", o.phy.node().unwrap())] {
            let v = n.violations();
            assert!(v.is_empty(), "target {target} {who}: {:?}", v.iter().take(6).collect::<Vec<_>>());
        }
        for s in stats(&o) {
            assert!(s.eieos > 5 && s.sds >= 1 && s.ts2 >= 16, "target {target}: {s:?}");
            assert!(s.ts1_ec[1] > 0 && s.ts1_ec[2] > 0 && s.ts1_ec[3] > 0, "target {target}: {s:?}");
        }
        assert!(o.mac.tx_words > 1000 && o.phy.blk_words_rx > 1000 && o.phy.blk_words_tx > 1000);
    }
}

#[test]
fn neg_pipe_blk_01_missing_txdatavalid_gap() {
    // the MAC never deasserts TxDataValid for the block backlog: only PIPE-BLK-01 is raised, the lanes stay clean
    let o = run(2, 2, 1000, |m, _, _| m.skip_gap = true, 3_000_000, 2000);
    assert!(o.ok, "{:?}", o.mac.log.iter().rev().take(6).collect::<Vec<_>>());
    assert_eq!(o.mac.pipe_ids(), vec!["PIPE-BLK-01"]);
}

#[test]
fn neg_pipe_blk_02a_start_block_inside_a_block() {
    let o = run(2, 2, 1000, |m, _, _| m.bad_start = true, 1_500_000, 0);
    assert!(o.mac.pipe_ids().contains(&"PIPE-BLK-02a"), "{:?}", o.mac.pipe_ids());
}

#[test]
fn the_gap_checker_demands_a_gap_every_16_blocks_and_only_then() {
    use pcie_pipe::blockmac::GapChecker;
    let mut g = GapChecker::new(2);
    let run = |g: &mut GapChecker, words: usize, gap_after: bool| {
        for _ in 0..words {
            g.clock(true, false);
            g.clock(false, false);
        }
        if gap_after {
            g.clock(false, false);
            g.clock(false, false);
        }
    };
    run(&mut g, 64, true);
    run(&mut g, 64, true);
    assert!(g.violations.is_empty(), "{:?}", g.violations);
    run(&mut g, 64, false);
    run(&mut g, 4, false);
    assert_eq!(g.ids(), vec!["PIPE-BLK-01"]);
}

/// 5.0 GT/s on the PIPE words (8b/10b at the second rate, PIPE `Rate` 1): the MAC goes 2.5 -> 5.0 GT/s through Recovery.Speed (a Link that is directed to 8.0 GT/s
/// takes no 5.0 hop on the way, 4.2.7.4.1, so the speed change is directed to 5.0 GT/s itself), is in L0 at 5.0 GT/s with the PIPE rules and the lane checkers clean,
/// then goes on to 16.0 GT/s from there (the rates the MAC saw: 2.5, 5.0, 8.0, 16.0: the hop through 8.0 GT/s is the equalization the 16.0 GT/s rate needs first).
#[test]
fn reference_mac_reaches_l0_at_5_0_gts_and_goes_on_from_there() {
    let lanes = 4;
    let (mut mc, cd, cu) = (BlockMacCfg::new(lanes), Cfg::new(Role::Dsp, lanes, 4), Cfg::new(Role::Usp, lanes, 4));
    mc.pclk_mhz = 1000;
    let mut up = TrainNode::new(cu);
    up.enable_check();
    let mut dn = TrainNode::new(cd);
    dn.request_speed(1);
    dn.enable_check();
    let mut pc = PhyCfg::new(lanes, 1000);
    pc.max_rate = 4;
    let mut phy = Phy::with_node(pc, up);
    let mut mac = BlockMac::new(mc, dn);
    let mut ph = vec![PhySigs { phy_status: true, rx_elec_idle: true, rx_standby_status: true, ..Default::default() }; lanes];
    let (mut seen, mut asked) = (vec![0u8], false);
    let mut l0_at_5 = false;
    for c in 0..16_000_000u64 {
        let m = mac.step(&ph);
        ph = phy.tick(&m);
        if mac.rate() != *seen.last().unwrap() {
            seen.push(mac.rate());
        }
        if mac.in_l0() && mac.rate() == 1 && mac.node.rate() == 1 && !asked && c > 1000 {
            l0_at_5 = true;
            // 5.0 GT/s is a rate of the 8b/10b words: the lane checkers have seen the Link run at it for a while before the next change
            for _ in 0..4000 {
                let m = mac.step(&ph);
                ph = phy.tick(&m);
            }
            mac.node.request_speed(3);
            asked = true;
        }
        if asked && mac.in_l0() && mac.rate() == 3 && mac.node.rate() == 3 {
            break;
        }
    }
    assert!(l0_at_5, "no L0 at 5.0 GT/s: {:?} {:?}", mac.node.core.state(), mac.log.iter().rev().take(10).collect::<Vec<_>>());
    assert_eq!(seen, vec![0, 1, 2, 3], "the rates the MAC ran at");
    assert!(mac.in_l0() && mac.rate() == 3);
    let ids = mac.pipe_ids();
    assert!(ids.is_empty(), "PIPE rules {ids:?}");
    for (who, n) in [("mac", &mac.node), ("phy partner", phy.node().unwrap())] {
        let v = n.violations();
        assert!(v.is_empty(), "{who}: {:?}", v.iter().take(6).collect::<Vec<_>>());
    }
}
