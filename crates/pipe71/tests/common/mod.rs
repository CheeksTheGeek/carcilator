// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! A pin-level test bench for the checker: a clean, legal start state per mode and helpers to drive one cycle, a PhyStatus pulse, a message-bus write, and to read back the
//! exact set of rules reported.
#![allow(dead_code, clippy::field_reassign_with_default)]

use pipe71::checker::{Cfg, Checker};
use pipe71::mbus::{encode, Txn};
use pipe71::pins::{Env, MacPins, PhyPins};
use pipe71::time::Ps;
use pipe71::{Arch, Mode};

pub struct Tb {
    pub chk: Checker,
    pub m: MacPins,
    pub p: PhyPins,
    pub e: Env,
    pub t: Ps,
    pub period: Ps,
    pub mode: Mode,
    /// TxElecIdle the MAC drives once the reset handshake is done (all used bits asserted).
    pub idle_val: u8,
    /// Time of the cycle that carried the last byte of the last committed write the bench drove (M2P, P2M).
    pub commit_m2p: Ps,
    pub commit_p2m: Ps,
}

/// A legal (rate, width, pclk_rate, PCLK Hz) of the mode on the SerDes architecture at its lowest rate.
pub fn base(mode: Mode) -> (u8, u8, u8, u64, u8) {
    match mode {
        Mode::Pcie => (0, 0, 2, 250_000_000, 2),
        Mode::Usb => (0, 0, 3, 500_000_000, 2),
        Mode::Sata => (0, 0, 2, 150_000_000, 1),
        Mode::Dp => (0, 0, 4, 162_000_000, 1),
        Mode::Usb4 => (0, 0, 0, 1_250_000_000, 1),
    }
}

impl Tb {
    /// A bench in reset (Reset# asserted, the MAC driving what section 8.2 asks), not yet stepped.
    pub fn new(mode: Mode, arch: Arch) -> Tb {
        let (rate, width, pr, hz, pd) = base(mode);
        let mut m = MacPins::default();
        m.phy_mode = mode.code();
        m.serdes_arch = arch == Arch::SerDes;
        m.rate = rate;
        m.width = width;
        m.rx_width = width;
        m.pclk_rate = pr;
        m.power_down = pd;
        let mut cfg = Cfg::new(mode, arch);
        cfg.pclk_input = true;
        let e = Env { pclk_hz: hz, ..Env::default() };
        Tb { chk: Checker::new(cfg), m, p: PhyPins::default(), e, t: 0, period: 1_000_000_000_000 / hz, mode, idle_val: 1, commit_m2p: 0, commit_p2m: 0 }
    }

    /// Like [`Tb::up`] with the bench changed by `f` before reset is released.
    pub fn up_cfg(mode: Mode, arch: Arch, f: impl FnOnce(&mut Tb)) -> Tb {
        let mut tb = Tb::new(mode, arch);
        f(&mut tb);
        tb.p.phy_status = true;
        tb.run(3);
        tb.m.reset_n = true;
        tb.run(2);
        tb.p.phy_status = false;
        tb.m.tx_elec_idle = tb.idle_val;
        tb.m.deep_pm_req_n = true;
        tb.run(2);
        assert!(tb.chk.v.is_empty(), "clean start reported {:?}", tb.ids());
        tb
    }

    /// A rate / width / PCLK change with the full PclkChangeOk / PclkChangeAck handshake, ending the cycle after the MAC dropped the acknowledge.
    pub fn rate_change(&mut self, rate: u8, width: u8, pclk_rate: u8, hz: u64) {
        self.m.rate = rate;
        self.m.width = width;
        self.m.rx_width = width;
        self.m.pclk_rate = pclk_rate;
        self.step();
        self.run(1);
        self.p.pclk_change_ok = true;
        self.step();
        self.m.pclk_change_ack = true;
        self.e.pclk_hz = hz;
        self.period = 1_000_000_000_000 / hz;
        self.step();
        self.p.phy_status = true;
        self.p.pclk_change_ok = false;
        self.step();
        self.p.phy_status = false;
        self.step();
        self.m.pclk_change_ack = false;
        self.step();
    }

    /// Reset released, PhyStatus handshake done: the lane is idle in its reset power state, TxElecIdle asserted.
    pub fn up(mode: Mode, arch: Arch) -> Tb {
        let mut tb = Tb::new(mode, arch);
        tb.p.phy_status = true;
        tb.run(3);
        tb.m.reset_n = true;
        tb.run(2);
        tb.p.phy_status = false;
        tb.m.tx_elec_idle = tb.idle_val;
        tb.m.deep_pm_req_n = true;
        tb.run(2);
        assert!(tb.chk.v.is_empty(), "clean start reported {:?}", tb.ids());
        tb
    }

    pub fn step(&mut self) {
        self.chk.cycle(self.t, &self.m, &self.p, &self.e);
        self.t += self.period;
    }

    pub fn run(&mut self, n: u32) {
        for _ in 0..n {
            self.step();
        }
    }

    /// The next call happens at `t` ps.
    pub fn at(&mut self, t: Ps) {
        self.t = t;
    }

    /// PhyStatus for one cycle.
    pub fn pulse(&mut self) {
        self.p.phy_status = true;
        self.step();
        self.p.phy_status = false;
    }

    /// The MAC changes PowerDown, the PHY answers after `wait` cycles with a PhyStatus pulse, the MAC reacts one cycle later.
    pub fn power(&mut self, pd: u8, wait: u32) {
        self.m.power_down = pd;
        self.step();
        self.run(wait);
        self.pulse();
        self.step();
    }

    /// Drive a transaction on M2P (the PHY acks it) or P2M.
    pub fn m2p(&mut self, t: Txn) {
        for b in encode(t) {
            self.m.m2p = b;
            self.commit_m2p = self.t;
            self.step();
        }
        self.m.m2p = 0;
        self.step();
    }

    pub fn p2m(&mut self, t: Txn) {
        for b in encode(t) {
            self.p.p2m = b;
            self.commit_p2m = self.t;
            self.step();
        }
        self.p.p2m = 0;
        self.step();
    }

    /// A committed write the PHY acknowledges.
    pub fn write(&mut self, addr: u16, data: u8) {
        self.m2p(Txn::WriteCommitted { addr, data });
        self.p2m(Txn::WriteAck);
    }

    /// A committed write by the PHY into a MAC register, acknowledged by the MAC.
    pub fn phy_write(&mut self, addr: u16, data: u8) {
        self.p2m(Txn::WriteCommitted { addr, data });
        self.m2p(Txn::WriteAck);
    }

    pub fn ids(&self) -> Vec<&'static str> {
        self.chk.rule_set()
    }

    /// The only rule reported is `id` (one fault, one rule).
    pub fn only(&self, id: &str) {
        let got = self.ids();
        assert!(got.len() == 1 && got[0] == id, "expected only {id}, got {got:?}: {:?}", self.chk.v.iter().map(|v| (v.rule.id(), v.t, v.msg.clone())).collect::<Vec<_>>());
    }

    /// Nothing was reported.
    pub fn clean(&self) {
        assert!(self.chk.v.is_empty(), "expected a clean run, got {:?}", self.chk.v.iter().map(|v| (v.rule.id(), v.t, v.msg.clone())).collect::<Vec<_>>());
    }
}
