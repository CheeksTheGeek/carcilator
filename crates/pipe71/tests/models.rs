// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The PHY model and the scripted MAC against the checker, every mode: clean runs report nothing, and each single PHY or MAC fault is reported by exactly its own rule.
#![allow(clippy::field_reassign_with_default, clippy::identity_op, clippy::type_complexity)]
mod common;
use pipe71::checker::{Cfg, Checker};
use pipe71::mac::{MacFault, MacModel, Op};
use pipe71::phy::{Line, PhyFault, PhyModel, PhyParams};
use pipe71::pins::{MacPins, PhyPins};
use pipe71::time::{ns, us, Ps};
use pipe71::{Arch, Mode};

pub struct Bench {
    pub chk: Checker,
    pub phy: PhyModel,
    pub mac: MacModel,
    pub t: Ps,
    period: Ps,
    cycle: u64,
    line: fn(u64) -> Line,
    php: PhyPins,
}

fn idle_line(_: u64) -> Line {
    Line { far_end: true, rx_idle: true, rx_lfps: false }
}

pub fn bench(mode: Mode, arch: Arch, ops: Vec<Op>) -> Bench {
    let hz = common::base(mode).3;
    bench_p(mode, arch, ops, PhyParams::new(mode, arch, hz))
}

pub fn bench_p(mode: Mode, arch: Arch, ops: Vec<Op>, params: PhyParams) -> Bench {
    let (rate, width, pr, hz, pd) = common::base(mode);
    let mut init = MacPins::default();
    init.phy_mode = mode.code();
    init.serdes_arch = arch == Arch::SerDes;
    init.rate = rate;
    init.width = width;
    init.rx_width = width;
    init.pclk_rate = pr;
    init.power_down = pd;
    init.restore_n = true;
    let phy = PhyModel::new(params);
    let mut cfg = Cfg::new(mode, arch);
    cfg.pclk_input = true;
    Bench { chk: Checker::new(cfg), phy, mac: MacModel::new(init, ops), t: 0, period: 1_000_000_000_000 / hz, cycle: 0, line: idle_line, php: PhyPins { phy_status: true, ..PhyPins::default() } }
}

impl Bench {
    pub fn run(&mut self, cycles: u64) {
        for _ in 0..cycles {
            self.cycle += 1;
            let mp = self.mac.tick(self.t, &self.php);
            let line = (self.line)(self.cycle);
            let pp = self.phy.tick(self.t, &mp, &line);
            let env = self.phy.env;
            self.chk.cycle(self.t, &mp, &pp, &env);
            self.php = pp;
            self.t += self.period;
        }
    }

    /// Run until the script is done (and a little longer).
    pub fn finish(&mut self, limit: u64) {
        let mut n = 0;
        while !self.mac.done && n < limit {
            self.run(1);
            n += 1;
        }
        assert!(self.mac.done, "the MAC script did not finish within {limit} cycles");
        self.run(40);
    }

    pub fn clean(&self) {
        assert!(self.chk.v.is_empty(), "{:?}", self.chk.v.iter().map(|v| (v.rule.id(), v.t, v.msg.clone())).collect::<Vec<_>>());
    }

    pub fn only(&self, id: &str) {
        let got = self.chk.rule_set();
        assert!(got.len() == 1 && got[0] == id, "expected only {id}, got {got:?}: {:?}", self.chk.v.iter().map(|v| (v.rule.id(), v.t, v.msg.clone())).collect::<Vec<_>>());
    }
}

fn pcie_ops() -> Vec<Op> {
    vec![Op::Power(0), Op::Rate { rate: 1, width: 0, pclk_rate: 3 }, Op::Wait(5), Op::Power(2), Op::Detect, Op::Power(0), Op::Power(3), Op::Power(0), Op::Rate { rate: 0, width: 0, pclk_rate: 2 }, Op::Power(1), Op::Power(0)]
}

fn usb_ops() -> Vec<Op> {
    vec![Op::Power(0), Op::Rate { rate: 1, width: 2, pclk_rate: 2 }, Op::Rate { rate: 0, width: 0, pclk_rate: 3 }, Op::Power(1), Op::Power(2), Op::Detect, Op::Power(3), Op::Power(0)]
}

fn sata_ops() -> Vec<Op> {
    vec![
        Op::Power(0),
        Op::Rate { rate: 1, width: 0, pclk_rate: 3 },
        Op::Pins(|m| m.tx_detect_rx = true),
        Op::Wait(40),
        Op::Pins(|m| m.tx_detect_rx = false),
        Op::Wait(10),
        Op::Power(3),
        Op::Power(1),
        Op::Power(4),
        Op::Power(2),
        Op::Power(0),
    ]
}

fn dp_ops() -> Vec<Op> {
    vec![Op::Power(0), Op::Rate { rate: 1, width: 0, pclk_rate: 6 }, Op::Power(2), Op::Power(4), Op::Power(0), Op::Power(3), Op::Power(1)]
}

fn usb4_ops() -> Vec<Op> {
    vec![
        // NELB entry and exit in P1 (Tx and Rx off, PCLK on)
        Op::Write(0x801, 0x81),
        Op::WaitPhyWrite,
        Op::Write(0x801, 0x00),
        Op::WaitPhyWrite,
        Op::DeepPm(6),
        Op::MacClk(6),
        Op::Power(0),
        Op::Write(0x800, 0x02),
        Op::Wait(13_000),
        Op::Lfps { lead: ns(300), burst: us(1), tail: ns(300) },
        Op::Idle(1),
        Op::Power(5),
        Op::Power(0),
        Op::Power(4),
        Op::Power(0),
        // direction switch of a pair (section 8.35): transmitter off, receiver off, transmitter on (Rx -> Tx), then transmitter off, receiver on (Tx -> Rx)
        Op::Write(0x40a, 0),
        Op::WaitPhyWrite,
        Op::Write(0x009, 0),
        Op::WaitPhyWrite,
        Op::Write(0x40a, 1),
        Op::WaitPhyWrite,
        Op::Write(0x40a, 0),
        Op::WaitPhyWrite,
        Op::Write(0x009, 1),
        Op::WaitPhyWrite,
    ]
}

#[test]
fn clean_pcie_serdes() {
    let mut b = bench(Mode::Pcie, Arch::SerDes, pcie_ops());
    b.finish(5000);
    b.clean();
}

#[test]
fn clean_usb_serdes() {
    let mut b = bench(Mode::Usb, Arch::SerDes, usb_ops());
    b.finish(5000);
    b.clean();
}

#[test]
fn clean_sata_serdes() {
    let mut b = bench(Mode::Sata, Arch::SerDes, sata_ops());
    b.finish(5000);
    b.clean();
}

#[test]
fn clean_dp_serdes() {
    let mut b = bench(Mode::Dp, Arch::SerDes, dp_ops());
    b.finish(5000);
    b.clean();
}

#[test]
fn clean_usb4_serdes() {
    let mut b = bench(Mode::Usb4, Arch::SerDes, usb4_ops());
    b.finish(60_000);
    b.clean();
}

// ---------------------------------------------------------------- one PHY fault, one rule
fn phy_fault(mode: Mode, arch: Arch, ops: Vec<Op>, f: PhyFault, line: fn(u64) -> Line, id: &str) {
    let mut b = bench(mode, arch, ops);
    b.phy.faults = vec![f];
    b.line = line;
    b.finish(60_000);
    b.only(id);
}

fn lfps_line(c: u64) -> Line {
    // LFPS on the pair between cycles 20000 and 20500
    let lfps = (20_000..20_500).contains(&c);
    Line { far_end: true, rx_idle: !lfps, rx_lfps: lfps }
}

fn active_line(c: u64) -> Line {
    // the receive pair is active between cycles 200 and 400
    Line { far_end: true, rx_idle: !(200..400).contains(&c), rx_lfps: false }
}

#[test]
fn phy_faults_are_each_one_rule() {
    phy_fault(Mode::Sata, Arch::SerDes, vec![Op::Wait(10)], PhyFault::ResetPclkStopped, idle_line, "P71-RST-03");
    phy_fault(Mode::Usb, Arch::SerDes, vec![Op::Power(0), Op::Power(1)], PhyFault::StatusTwoCycles, idle_line, "P71-PWR-07");
    phy_fault(Mode::Usb, Arch::SerDes, vec![Op::Wait(200)], PhyFault::SpuriousStatus, idle_line, "P71-PWR-07");
    phy_fault(Mode::Sata, Arch::SerDes, vec![Op::Power(3)], PhyFault::PclkStopsEarly, idle_line, "P71-PWR-08");
    phy_fault(Mode::Pcie, Arch::SerDes, vec![Op::Power(0), Op::Rate { rate: 1, width: 0, pclk_rate: 3 }], PhyFault::NoOk, idle_line, "P71-RATE-05");
    phy_fault(Mode::Pcie, Arch::SerDes, vec![Op::Power(0), Op::Rate { rate: 1, width: 0, pclk_rate: 3 }], PhyFault::RateStatusTwoCycles, idle_line, "P71-RATE-07");
    phy_fault(Mode::Pcie, Arch::SerDes, vec![Op::Detect], PhyFault::DetectWrong, idle_line, "P71-DET-01");
    phy_fault(Mode::Pcie, Arch::SerDes, vec![Op::Wait(100)], PhyFault::SerdesRxStatus, idle_line, "P71-SDS-02");
    phy_fault(Mode::Pcie, Arch::SerDes, vec![Op::Power(0), Op::Wait(500)], PhyFault::RxClkStops, active_line, "P71-SDS-03");
    phy_fault(Mode::Usb, Arch::SerDes, vec![Op::Wait(100)], PhyFault::SpuriousDpmAck, idle_line, "P71-DPM-02");
    phy_fault(Mode::Pcie, Arch::SerDes, vec![Op::Pins(|m| m.mac_clk_reset_n = true), Op::Wait(100)], PhyFault::SpuriousMacClkAck, idle_line, "P71-MCLK-03");
    phy_fault(Mode::Pcie, Arch::SerDes, vec![Op::MacClk(8)], PhyFault::MacClkMoves, idle_line, "P71-MCLK-04");
    phy_fault(Mode::Usb4, Arch::SerDes, vec![Op::Power(0), Op::Wait(25_000)], PhyFault::LfpsNotReflected, lfps_line, "P71-LFPS-04");
    phy_fault(Mode::Pcie, Arch::SerDes, vec![Op::Write(0x801, 0x81), Op::WaitPhyWrite], PhyFault::NelbWrongState, idle_line, "P71-NELB-05");
    phy_fault(Mode::Pcie, Arch::SerDes, vec![Op::Write(0x801, 0x81), Op::WaitPhyWrite, Op::Pins(|m| m.rx_termination = false), Op::Detect], PhyFault::NelbDetectIgnoresTermination, |_| Line { far_end: true, rx_idle: true, rx_lfps: false }, "P71-NELB-04");
    phy_fault(Mode::Usb4, Arch::SerDes, vec![Op::Write(0x009, 0), Op::WaitPhyWrite], PhyFault::ReadyWrongValue, idle_line, "P71-PAIR-03");
    phy_fault(Mode::Pcie, Arch::SerDes, vec![Op::Wait(200)], PhyFault::SlowOutput, idle_line, "P71-CLK-03");
}

// ---------------------------------------------------------------- one MAC fault, one rule
fn mac_fault(mode: Mode, arch: Arch, ops: Vec<Op>, f: MacFault, id: &str) {
    let mut b = bench(mode, arch, ops);
    b.mac.faults = vec![f];
    b.finish(60_000);
    b.only(id);
}

#[test]
fn mac_faults_are_each_one_rule() {
    mac_fault(Mode::Pcie, Arch::SerDes, vec![Op::Power(0), Op::Rate { rate: 1, width: 0, pclk_rate: 3 }], MacFault::AckWithoutOk, "P71-RATE-06");
    mac_fault(Mode::Usb4, Arch::SerDes, vec![Op::Power(0), Op::Power(2)], MacFault::DoublePower, "P71-PWR-03");
    mac_fault(Mode::Pcie, Arch::SerDes, vec![Op::Power(0), Op::Rate { rate: 1, width: 0, pclk_rate: 3 }], MacFault::IdleDropInRate, "P71-RATE-03");
    let lfps = || vec![Op::Power(0), Op::Write(0x800, 0x02), Op::Wait(13_000), Op::Lfps { lead: ns(300), burst: us(1), tail: ns(300) }];
    mac_fault(Mode::Usb4, Arch::SerDes, lfps(), MacFault::LfpsLeadShort, "P71-LFPS-01");
    mac_fault(Mode::Usb4, Arch::SerDes, lfps(), MacFault::LfpsTailShort, "P71-LFPS-02");
    mac_fault(Mode::Pcie, Arch::SerDes, vec![Op::MacClk(8)], MacFault::MacClkRateWhileReq, "P71-MCLK-02");
}

// ---------------------------------------------------------------- 20 seeds: random PHY latencies and MAC pauses
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn range(&mut self, lo: u32, hi: u32) -> u32 {
        lo + (self.next() % (hi - lo + 1) as u64) as u32
    }
}

fn seeded_params(mode: Mode, arch: Arch, r: &mut Rng) -> PhyParams {
    let hz = common::base(mode).3;
    let mut p = PhyParams::new(mode, arch, hz);
    p.reset_cycles = r.range(2, 12);
    for n in 0..16 {
        p.power_cycles[n] = r.range(1, 20);
    }
    p.rate_cycles = r.range(1, 15);
    p.detect_cycles = r.range(1, 15);
    p.ok_cycles = r.range(0, 8);
    p.ack_cycles = r.range(0, 6);
    p.reflect_cycles = r.range(0, 8);
    p.tx_latency = r.range(1, 8);
    p.deep_pm_cycles = r.range(1, 6);
    p.mac_clk_cycles = r.range(1, 8);
    p.mb_ack_cycles = r.range(1, 6);
    p.mb_resp_cycles = r.range(1, 8);
    p
}

fn with_pauses(ops: Vec<Op>, r: &mut Rng) -> Vec<Op> {
    let mut out = vec![];
    for op in ops {
        let wait = matches!(op, Op::Wait(_));
        out.push(op);
        if !wait && r.next().is_multiple_of(3) {
            out.push(Op::Wait(r.range(1, 6)));
        }
    }
    out
}

#[test]
fn twenty_seeds_clean_and_every_fault_one_rule() {
    let scenarios: Vec<(Mode, fn() -> Vec<Op>)> = vec![(Mode::Pcie, pcie_ops), (Mode::Usb, usb_ops), (Mode::Sata, sata_ops), (Mode::Dp, dp_ops), (Mode::Usb4, usb4_ops)];
    let mut runs = 0;
    let mut faults = 0;
    for seed in 1..=20u64 {
        let mut r = Rng(0x9e37_79b9_7f4a_7c15 ^ (seed * 0x1234_5679));
        for (mode, ops) in &scenarios {
            let p = seeded_params(*mode, Arch::SerDes, &mut r);
            let ops = with_pauses(ops(), &mut r);
            let mut b = bench_p(*mode, Arch::SerDes, ops, p);
            b.finish(80_000);
            b.clean();
            runs += 1;
        }
        // the fault matrix under the same random latencies (deterministic per seed)
        let hz = common::base(Mode::Pcie).3;
        let p = |mode: Mode, r: &mut Rng| {
            let mut p = seeded_params(mode, Arch::SerDes, r);
            p.pclk_hz = if mode == Mode::Pcie { hz } else { common::base(mode).3 };
            p
        };
        let cases: Vec<(Mode, Vec<Op>, PhyFault, fn(u64) -> Line, &str)> = vec![
            (Mode::Usb, vec![Op::Power(0), Op::Power(1)], PhyFault::StatusTwoCycles, idle_line, "P71-PWR-07"),
            (Mode::Sata, vec![Op::Power(3)], PhyFault::PclkStopsEarly, idle_line, "P71-PWR-08"),
            (Mode::Pcie, vec![Op::Power(0), Op::Rate { rate: 1, width: 0, pclk_rate: 3 }], PhyFault::NoOk, idle_line, "P71-RATE-05"),
            (Mode::Pcie, vec![Op::Power(0), Op::Rate { rate: 1, width: 0, pclk_rate: 3 }], PhyFault::RateStatusTwoCycles, idle_line, "P71-RATE-07"),
            (Mode::Pcie, vec![Op::Detect], PhyFault::DetectWrong, idle_line, "P71-DET-01"),
            (Mode::Pcie, vec![Op::MacClk(8)], PhyFault::MacClkMoves, idle_line, "P71-MCLK-04"),
            (Mode::Usb4, vec![Op::Write(0x009, 0), Op::WaitPhyWrite], PhyFault::ReadyWrongValue, idle_line, "P71-PAIR-03"),
            (Mode::Pcie, vec![Op::Write(0x801, 0x81), Op::WaitPhyWrite], PhyFault::NelbWrongState, idle_line, "P71-NELB-05"),
        ];
        for (mode, ops, f, line, id) in cases {
            let params = p(mode, &mut r);
            let mut b = bench_p(mode, Arch::SerDes, ops, params);
            b.phy.faults = vec![f];
            b.line = line;
            b.finish(80_000);
            b.only(id);
            faults += 1;
        }
    }
    assert_eq!(runs, 100);
    assert_eq!(faults, 160);
}
