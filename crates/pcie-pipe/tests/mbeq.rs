// SPDX-License-Identifier: GPL-3.0-or-later
//! The PIPE message bus equalization flow (Rev 7.1 9.7 .. 9.10) between two nodes: the block-mode reference MAC (a Downstream Port that reads its
//! presets, FS and LF from the PHY with GetLocalPresetCoefficients, writes TxDeemph and evaluates the partner's settings with RxEqEval) and a PHY
//! with dynamic preset coefficients behind which sits the spec-mode Upstream Port. The PIPE checker (framing, the LocalFS / LF exemption of
//! `PIPE-MB-06`) and the register checker (`PIPE-REG-*`) watch every PCLK of every lane.

use pcie_pipe::blockmac::{BlockMac, BlockMacCfg};
use pcie_pipe::mbagent::MacBusFaults;
use pcie_pipe::mbhost::HostFaults;
use pcie_pipe::mbreg::{self, mac};
use pcie_pipe::phy::{Phy, PhyCfg};
use pcie_pipe::phyeq::{EqFaults, MbEqCfg};
use pcie_pipe::pipe::*;
use pcie_pipe::regrules::{RegCfg, RegChecker};
use pcie_pipe::rules::{CheckCfg, Checker};
use pcievhost::specphy::train::{coef_legal, preset_coef, Cfg, Coef, Role};
use pcievhost::specphy::trainnode::TrainNode;

pub struct Out {
    pub ok: bool,
    pub mac: BlockMac,
    pub phy: Phy,
    pub cycles: u64,
    pub pipe: Vec<Checker>,
    pub reg: Vec<RegChecker>,
}

pub struct Knobs {
    pub target: u8,
    pub lanes: usize,
    pub pclk: u32,
    pub eq: MbEqCfg,
    pub eqf: EqFaults,
    pub hf: HostFaults,
    pub bf: MacBusFaults,
    pub max: u64,
    pub extra: u64,
    /// Called every PCLK after the MAC stepped (a test's script for the margining commands).
    pub hook: Option<Hook>,
}

pub type Hook = Box<dyn FnMut(&mut BlockMac, u64)>;

impl Knobs {
    pub fn new(target: u8) -> Self {
        Knobs { target, lanes: 1, pclk: 1000, eq: MbEqCfg::default(), eqf: EqFaults::default(), hf: HostFaults::default(), bf: MacBusFaults::default(), max: 8_000_000, extra: 2000, hook: None }
    }
}

pub fn run(mut k: Knobs) -> Out {
    let lanes = k.lanes;
    let mut mc = BlockMacCfg::new(lanes);
    mc.pclk_mhz = k.pclk;
    mc.mb_eq = true;
    mc.host_faults = k.hf.clone();
    mc.bus_faults = k.bf.clone();
    let (cd, cu) = (Cfg::new(Role::Dsp, lanes, 4), Cfg::new(Role::Usp, lanes, 4));
    let mut up = TrainNode::new(cu);
    up.enable_check();
    let mut dn = TrainNode::new(cd);
    dn.request_speed(k.target);
    dn.enable_check();
    let mut pc = PhyCfg::new(lanes, k.pclk);
    pc.max_rate = 4;
    pc.mb_eq = Some(k.eq.clone());
    pc.eq_faults = k.eqf.clone();
    let mut phy = Phy::with_node(pc, up);
    let mut mac = BlockMac::new(mc, dn);
    let mut pipe: Vec<Checker> = (0..lanes).map(|l| Checker::new(CheckCfg { dynamic_presets: true, ..CheckCfg::new(k.pclk, 4, l) })).collect();
    let mut reg: Vec<RegChecker> = (0..lanes).map(|l| RegChecker::new(RegCfg::new(k.pclk, l, true))).collect();
    let mut ph = vec![PhySigs { phy_status: true, rx_elec_idle: true, rx_standby_status: true, ..Default::default() }; lanes];
    let mut cycles = 0;
    let mut ok = false;
    let mut left = k.extra;
    for _ in 0..k.max {
        cycles += 1;
        let m = mac.step(&ph);
        if let Some(h) = k.hook.as_mut() {
            h(&mut mac, cycles);
        }
        ph = phy.tick(&m);
        for l in 0..lanes {
            pipe[l].step(&m[l], &ph[l]);
            reg[l].step(&m[l], &ph[l]);
        }
        if mac.in_l0() && mac.rate() == k.target && mac.node.rate() == k.target {
            ok = true;
            if left == 0 {
                break;
            }
            left -= 1;
        }
    }
    Out { ok, mac, phy, cycles, pipe, reg }
}

fn ids(o: &Out) -> Vec<&'static str> {
    // the 1 in N TxDataValid cadence of PIPE-DV-01 is the 8b/10b one; in block mode the gaps are PIPE-BLK-01's
    let mut v: Vec<&'static str> = o.pipe.iter().flat_map(|c| c.violations.iter().map(|x| x.rule)).filter(|r| !r.starts_with("PIPE-DV")).chain(o.reg.iter().flat_map(|c| c.ids())).chain(o.mac.pipe_ids()).collect();
    v.sort_unstable();
    v.dedup();
    v
}

#[test]
fn the_mac_reaches_l0_at_gen3_gen4_gen5_equalizing_over_the_message_bus() {
    for target in [2u8, 3, 4] {
        let mut o = run(Knobs::new(target));
        assert!(o.ok, "target {target}: node {:?} rate {} log {:?} host jobs get {} eval {}", o.mac.node.core.state(), o.mac.rate(), o.mac.log.iter().rev().take(8).collect::<Vec<_>>(), o.mac.hosts[0].n_get, o.mac.hosts[0].n_eval);
        assert!(o.mac.node.core.eq_done(target), "equalization at {target}");
        let h = &o.mac.hosts[0];
        // 11 presets at each of the rates 8.0 .. max (the node's own maximum is 32.0 GT/s)
        assert_eq!(h.n_get, 33, "every preset of every rate was read from the PHY");
        assert!(h.n_eval >= 2, "target {target}: the requester evaluated {} settings over RxEqEval", h.n_eval);
        assert!(h.n_deemph >= 2, "TxDeemph was written {} times", h.n_deemph);
        assert_eq!(h.timeouts, 0);
        let pl = o.phy.eq_lane(0);
        assert_eq!(pl.n_get, 33);
        assert!(pl.n_eval >= 2 && !pl.applied.is_empty());
        // the PHY applied the coefficients of the MAC's final setting
        let (_, _, last) = *pl.applied.last().unwrap();
        let (_, fin) = o.mac.node.core.tx_setting(0);
        assert_eq!(last, fin, "TxDeemph of the PHY is the MAC's final transmitter setting");
        assert_eq!(ids(&o), Vec::<&str>::new(), "target {target}: {:?}", o.reg[0].violations);
        for n in [&o.mac.node, o.phy.node().unwrap()] {
            let v = n.violations();
            assert!(v.is_empty(), "target {target}: {:?}", v.iter().take(4).collect::<Vec<_>>());
        }
        assert!(o.reg[0].groups_mac > 40 && o.reg[0].groups_phy > 5);
    }
}

/// The preset table and FS / LF of this PHY are not the model's: FS 20, LF 6 and a table whose rows sum to 20. The link still trains, and the
/// coefficients on the TS the MAC sends and the TxDeemph it writes come from the PHY (a MAC that used `train::preset_coef` would fail both).
#[test]
fn the_phys_own_presets_and_fs_lf_are_what_the_mac_uses() {
    let mut eq = MbEqCfg::default();
    let alt: [(u8, u8, u8); 11] = [(0, 14, 6), (0, 16, 4), (0, 15, 5), (0, 18, 2), (0, 20, 0), (2, 18, 0), (2, 16, 2), (2, 14, 4), (1, 17, 2), (1, 19, 0), (0, 12, 8)];
    for r in 2..6 {
        eq.fs[r] = 20;
        eq.lf[r] = 6;
        for (p, &(pre, cur, post)) in alt.iter().enumerate() {
            eq.presets[r][p] = Coef { pre, pre2: 0, cur, post };
            assert!(coef_legal(eq.presets[r][p], 20, 6) || p == 10 || p == 7, "alt preset {p} legal (p10 / p7 are rejected by rule c on purpose)");
        }
    }
    let o = run(Knobs { eq: eq.clone(), ..Knobs::new(2) });
    assert!(o.ok, "{:?}", o.mac.log.iter().rev().take(6).collect::<Vec<_>>());
    let h = &o.mac.hosts[0];
    assert_eq!(h.table(2).unwrap().fs, 20);
    assert_eq!(h.table(2).unwrap().lf, 6);
    assert_eq!(h.table(2).unwrap().presets[4], Coef { pre: 0, pre2: 0, cur: 20, post: 0 });
    assert_ne!(h.table(2).unwrap().presets[4], preset_coef(4).unwrap());
    // every TxDeemph the MAC wrote sums to the PHY's FS, which is not the model's 24
    assert!(!h.deemph_log.is_empty());
    for (_, r, c) in &h.deemph_log {
        if *r >= 2 {
            assert_eq!(u16::from(c.pre) + u16::from(c.cur) + u16::from(c.post), 20, "{c:?}");
        }
    }
    let (_, _, last) = *o.phy.eq_lane(0).applied.last().unwrap();
    assert_eq!(u16::from(last.pre) + u16::from(last.cur) + u16::from(last.post), 20);
    assert_eq!(ids(&o), Vec::<&str>::new(), "{:?}", o.reg[0].violations);
}

#[test]
fn four_lanes_equalize_over_four_buses() {
    let o = run(Knobs { lanes: 4, ..Knobs::new(2) });
    assert!(o.ok);
    for l in 0..4 {
        assert_eq!(o.mac.hosts[l].n_get, 33, "lane {l}");
        assert!(o.mac.hosts[l].n_eval >= 2, "lane {l}");
        assert!(!o.phy.eq_lane(l).applied.is_empty(), "lane {l}");
    }
    assert_eq!(ids(&o), Vec::<&str>::new());
}

/// The rate of the message bus of the PHY (PCLK 500 MHz, 128 ns = 64 PCLK) is within the bound at every rate.
#[test]
fn the_128_ns_bound_holds_at_500_mhz() {
    let o = run(Knobs { pclk: 500, ..Knobs::new(3) });
    assert!(o.ok);
    assert_eq!(ids(&o), Vec::<&str>::new(), "{:?}", o.reg[0].violations);
}

// ------------------------------------------------------------------ the fault runs: a run counts only if its own rule id is reported

fn only(rule: &str, o: &Out) {
    let got = ids(o);
    assert!(got.contains(&rule), "{rule} not reported: {got:?} {:?}", o.reg[0].violations.iter().take(3).collect::<Vec<_>>());
}

#[test]
fn neg_reg_01_phystatus_before_the_fs_lf_ack() {
    let o = run(Knobs { eqf: EqFaults { phystatus_before_ack: true, ..Default::default() }, max: 60_000, ..Knobs::new(2) });
    only("PIPE-REG-01", &o);
}

#[test]
fn neg_reg_02_rate_change_pulse_before_the_fs_lf_ack() {
    let o = run(Knobs { eqf: EqFaults { pulse_before_ack: true, ..Default::default() }, ..Knobs::new(3) });
    only("PIPE-REG-02", &o);
}

#[test]
fn neg_reg_03_coefficients_without_fs_lf() {
    let o = run(Knobs { eqf: EqFaults { no_fs_lf: true, ..Default::default() }, max: 200_000, ..Knobs::new(2) });
    only("PIPE-REG-03", &o);
}

#[test]
fn neg_reg_04_second_posted_to_posted_write() {
    let o = run(Knobs { bf: MacBusFaults { no_wait_response: true, ..Default::default() }, max: 200_000, ..Knobs::new(2) });
    only("PIPE-REG-04", &o);
}

#[test]
fn neg_reg_05_broken_register_group() {
    let o = run(Knobs { bf: MacBusFaults { split_groups: true, ..Default::default() }, max: 400_000, ..Knobs::new(2) });
    only("PIPE-REG-05", &o);
}

#[test]
fn neg_reg_06_late_get_local_preset_coefficients_answer() {
    // 1000 MHz PCLK: 128 ns are 128 PCLK; the PHY answers 200 PCLK after the request
    let o = run(Knobs { eqf: EqFaults { get_late: Some(200), ..Default::default() }, max: 200_000, ..Knobs::new(2) });
    only("PIPE-REG-06", &o);
}

#[test]
fn neg_reg_09_rxeqeval_without_rxeqinprogress() {
    let o = run(Knobs { hf: HostFaults { eval_without_inprogress: true, ..Default::default() }, ..Knobs::new(2) });
    only("PIPE-REG-09", &o);
}

#[test]
fn neg_reg_08_illegal_txdeemph() {
    let o = run(Knobs { hf: HostFaults { bad_deemph: true, ..Default::default() }, ..Knobs::new(2) });
    only("PIPE-REG-08", &o);
}

#[test]
fn neg_reg_10_unsolicited_link_evaluation_feedback() {
    let o = run(Knobs { eqf: EqFaults { unsolicited_eval: true, ..Default::default() }, max: 60_000, ..Knobs::new(2) });
    only("PIPE-REG-10", &o);
}

#[test]
fn neg_reg_11_rxeqinprogress_left_set() {
    let o = run(Knobs { hf: HostFaults { keep_inprogress: true, ..Default::default() }, ..Knobs::new(3) });
    only("PIPE-REG-11", &o);
}

#[test]
fn neg_reg_12_the_mac_never_acknowledges() {
    let o = run(Knobs { bf: MacBusFaults { no_ack: true, ..Default::default() }, max: 60_000, ..Knobs::new(2) });
    only("PIPE-REG-12", &o);
}

#[test]
fn neg_reg_14_unsolicited_margin_status() {
    let o = run(Knobs { eqf: EqFaults { unsolicited_margin: true, ..Default::default() }, max: 60_000, ..Knobs::new(2) });
    only("PIPE-REG-14", &o);
}

#[test]
fn neg_mb_02_the_mac_writes_before_the_ack() {
    let o = run(Knobs { bf: MacBusFaults { no_wait_for_ack: true, ..Default::default() }, max: 200_000, ..Knobs::new(2) });
    only("PIPE-MB-02", &o);
}

#[test]
fn the_local_preset_index_is_what_table_7_17_says() {
    assert_eq!(mbreg::preset_index(5, 1), Some(0b10_0011));
    let _ = mac::TX_ST0;
}

// ------------------------------------------------------------------ Rx margining (Table 8-10)

/// A margining session in L0 at 8.0 GT/s: start timing margining past the error threshold, errors accumulate, clear them, move the offset, stop;
/// then a voltage offset the PHY does not support gets Margin Nak and the stop sequence follows. The register checker is silent throughout.
#[test]
fn rx_margining_start_offset_clear_stop_and_nak() {
    let mut stage = 0u32;
    let mut t0 = 0u64;
    let hook = move |m: &mut BlockMac, cyc: u64| {
        if !m.in_l0() || m.rate() != 2 || !m.hosts[0].idle() {
            return;
        }
        match stage {
            0 => {
                m.hosts[0].margin_start(true, false, 0x30);
                t0 = cyc;
                stage = 1;
            }
            1 if cyc > t0 + 2500 => {
                m.hosts[0].margin_clear_error();
                stage = 2;
            }
            2 => {
                m.hosts[0].margin_offset(0x05);
                stage = 3;
            }
            3 => {
                m.hosts[0].margin_stop();
                stage = 4;
            }
            4 => {
                m.hosts[0].margin_start(false, false, 0x50);
                stage = 5;
            }
            5 => {
                m.hosts[0].margin_stop();
                stage = 6;
            }
            _ => {}
        }
    };
    let o = run(Knobs { extra: 12_000, hook: Some(Box::new(hook)), ..Knobs::new(2) });
    assert!(o.ok);
    let r = &o.mac.hosts[0].results;
    assert_eq!(r.len(), 6, "{r:?}");
    assert_eq!(r[0].1[0], 1, "Start: Margin Status {r:?}");
    // Clear Error is answered by a write to Rx Margin Status2, which the periodic count updates also use: a count update may overtake the answer
    assert!(r[1].1[1] > 0 && r[1].1[2] > 0, "the counts run: {r:?}");
    assert_eq!(r[2].1[0], 1, "Offset Change: Margin Status");
    assert_eq!(r[2].1[2], 0, "Offset Change with the count resets clears the Error Count {r:?}");
    assert_eq!(r[3].1[0], 1, "Stop: Margin Status");
    assert_eq!(r[4].1[0], 2, "Start with an unsupported voltage offset: Margin Nak {r:?}");
    assert_eq!(r[5].1[0], 1, "Stop after the Nak: Margin Status");
    let ec = o.mac.hosts[0].bus.reg(mac::RX_MARGIN_ST2);
    let _ = ec;
    assert_eq!(ids(&o), Vec::<&str>::new(), "{:?}", o.reg[0].violations);
    assert!(o.phy.eq_lane(0).n_margin_status >= 6);
    assert!(!o.phy.eq_lane(0).margin_on);
}

#[test]
fn rx_margining_errors_only_past_the_threshold_and_the_count_is_reported() {
    let mut stage = 0u32;
    let mut t0 = 0u64;
    let hook = move |m: &mut BlockMac, cyc: u64| {
        if !m.in_l0() || m.rate() != 2 || !m.hosts[0].idle() {
            return;
        }
        match stage {
            0 => {
                m.hosts[0].margin_start(true, true, 0x10); // below the error offset (0x20): no errors
                t0 = cyc;
                stage = 1;
            }
            1 if cyc > t0 + 2000 => {
                m.hosts[0].margin_stop();
                stage = 2;
            }
            2 => {
                m.hosts[0].margin_start(true, false, 0x40); // past it
                t0 = cyc;
                stage = 3;
            }
            3 if cyc > t0 + 2000 => {
                m.hosts[0].margin_stop();
                stage = 4;
            }
            _ => {}
        }
    };
    let o = run(Knobs { extra: 8000, hook: Some(Box::new(hook)), ..Knobs::new(2) });
    let r = &o.mac.hosts[0].results;
    assert_eq!(r.len(), 4, "{r:?}");
    assert_eq!(r[1].1[2], 0, "no errors below the threshold");
    assert!(r[3].1[2] >= 20, "errors past it: {:?}", r[3]);
    assert!(r[3].1[1] >= 12, "sample count 3 x log2(bits): {:?}", r[3]);
    assert_eq!(ids(&o), Vec::<&str>::new(), "{:?}", o.reg[0].violations);
}

#[test]
fn neg_reg_13_margin_type_changed_while_margining() {
    let mut stage = 0u32;
    let hook = move |m: &mut BlockMac, _c: u64| {
        if !m.in_l0() || m.rate() != 2 || !m.hosts[0].idle() {
            return;
        }
        match stage {
            0 => {
                m.hosts[0].margin_start(false, false, 5);
                stage = 1;
            }
            1 => {
                // voltage -> timing without stopping first
                m.hosts[0].raw(&[(mbreg::phy::RX_MARGIN_CTL0, 0x03)], Some(mac::RX_MARGIN_ST0));
                stage = 2;
            }
            _ => {}
        }
    };
    let o = run(Knobs { extra: 4000, hook: Some(Box::new(hook)), ..Knobs::new(2) });
    only("PIPE-REG-13", &o);
}

#[test]
fn neg_reg_07_reserved_local_preset_index() {
    let mut done = false;
    let hook = move |m: &mut BlockMac, _c: u64| {
        if !m.in_l0() || !m.hosts[0].idle() || done {
            return;
        }
        done = true;
        m.hosts[0].raw(&[(mbreg::phy::TX_CTL5, 0x80 | 0b10_0010)], None);
    };
    let o = run(Knobs { extra: 2000, hook: Some(Box::new(hook)), ..Knobs::new(2) });
    only("PIPE-REG-07", &o);
}

#[test]
fn neg_reg_16_invalid_request_without_a_second_evaluation() {
    let mut stage = 0u32;
    let hook = move |m: &mut BlockMac, _c: u64| {
        if !m.in_l0() || !m.hosts[0].idle() {
            return;
        }
        match stage {
            0 => {
                m.hosts[0].raw(&[(mbreg::phy::RX_CTL3, mbreg::phy::RXEQ_INPROGRESS | mbreg::phy::INVALID_REQUEST)], None);
                stage = 1;
            }
            1 => {
                m.hosts[0].raw(&[(mbreg::phy::RX_CTL3, 0)], None);
                stage = 2;
            }
            _ => {}
        }
    };
    let o = run(Knobs { extra: 2000, hook: Some(Box::new(hook)), ..Knobs::new(2) });
    only("PIPE-REG-16", &o);
}

/// GetLocalPresetCoefficients for a 64 GT/s preset (LocalPresetIndex 100100b = P2): the PHY answers with LocalG6FS / LF, then the four coefficients
/// (Tx Status7 carries C-2): six writes are split into two groups, so no group exceeds the minimum write buffer of five.
#[test]
fn get_local_preset_coefficients_at_64_gt_s_returns_four_coefficients() {
    let mut eq = MbEqCfg::default();
    eq.presets[5][2] = Coef { pre: 3, pre2: 2, cur: 17, post: 2 };
    eq.fs[5] = 24;
    eq.lf[5] = 8;
    let mut done = false;
    let hook = move |m: &mut BlockMac, _c: u64| {
        if !m.in_l0() || !m.hosts[0].idle() || done {
            return;
        }
        done = true;
        let idx = mbreg::preset_index(5, 2).unwrap();
        m.hosts[0].raw(&[(mbreg::phy::TX_CTL5, 0x80 | idx)], Some(mac::TX_ST2));
    };
    let o = run(Knobs { eq, extra: 2000, hook: Some(Box::new(hook)), ..Knobs::new(2) });
    assert!(o.ok);
    let b = &o.mac.hosts[0].bus;
    assert_eq!((b.reg(mac::TX_ST7), b.reg(mac::TX_ST0), b.reg(mac::TX_ST1), b.reg(mac::TX_ST2)), (2, 3, 17, 2));
    assert_eq!((b.reg(mac::G6_FS), b.reg(mac::G6_LF)), (24, 8));
    // no group of the PHY had more than five writes (4 write_uncommitted at most)
    assert!(b.commits.iter().all(|(_, w)| w.len() <= 5), "{:?}", b.commits.iter().filter(|(_, w)| w.len() > 5).collect::<Vec<_>>());
    assert_eq!(ids(&o), Vec::<&str>::new(), "{:?}", o.reg[0].violations);
}
