// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The whole system in one process: host memory, the host controller, the link and the device on one picosecond clock. [`Sys`] is the
//! [`HostEnv`] of the driver; every UPIU that crosses the link and every register access is shown to the checkers.

use crate::chk::{ChkCfg, LinkChk, Rail};
use crate::dev::{DevCfg, DevFault, Device};
use crate::drv::{HostEnv, Inject};
use crate::hchk::HciChk;
use crate::hci::{Hci, HciFault};
use crate::mem::Mem;
use periph::Ps;
use std::collections::VecDeque;

/// One 32-bit word crosses the UniPro T_CO_SAP boundary per link clock of this period (defined here: the SAP has no signalling rate).
pub const WORD_PS: Ps = 10_000;

pub struct Sys {
    pub t: Ps,
    pub hci: Hci,
    pub dev: Device,
    pub mem: Mem,
    pub chk: LinkChk,
    pub hchk: HciChk,
    to_dev: VecDeque<(Ps, Vec<u8>)>,
    to_host: VecDeque<(Ps, Vec<u8>)>,
    free_h2d: Ps,
    free_d2h: Ps,
    rails: Vec<(Ps, Rail)>,
    irq_prev: bool,
    pub irq_rises: Vec<Ps>,
}

impl Sys {
    pub fn new(cfg: DevCfg) -> Sys {
        let chk = LinkChk::new(ChkCfg { rev: cfg.rev, lus: cfg.lus.clone(), rpmb_adv: cfg.rpmb_adv });
        Sys {
            t: 0,
            hci: Hci::new(),
            dev: Device::new(cfg),
            mem: Mem::new(),
            chk,
            hchk: HciChk::new(),
            to_dev: VecDeque::new(),
            to_host: VecDeque::new(),
            free_h2d: 0,
            free_d2h: 0,
            rails: Vec::new(),
            irq_prev: false,
            irq_rises: Vec::new(),
        }
    }

    pub fn set_dev_fault(&mut self, f: DevFault) {
        self.dev.fault = f;
    }
    pub fn set_hci_fault(&mut self, f: HciFault) {
        self.hci.fault = f;
    }

    fn next_time(&self) -> Option<Ps> {
        let mut m: Option<Ps> = None;
        let mut up = |t: Option<Ps>| {
            if let Some(t) = t {
                m = Some(m.map_or(t, |x: Ps| x.min(t)));
            }
        };
        up(self.hci.next_event());
        up(self.dev.next_event());
        up(self.to_dev.front().map(|x| x.0));
        up(self.to_host.front().map(|x| x.0));
        up(self.rails.iter().map(|r| r.0).min());
        if !self.hci.tx.is_empty() {
            up(Some(self.t));
        }
        m
    }

    fn words(b: &[u8]) -> u64 {
        (b.len() as u64).div_ceil(4)
    }

    fn process(&mut self, te: Ps) {
        self.t = te;
        self.hci.step(te, &mut self.mem);
        self.hchk.sync(te, &self.hci, &self.mem);
        for (ready, b) in self.hci.tx.drain(..).collect::<Vec<_>>() {
            let start = ready.max(self.free_h2d);
            let arrive = start + Self::words(&b) * WORD_PS;
            self.free_h2d = arrive;
            self.hchk.link(ready, true, &b, &self.mem, &self.hci);
            self.to_dev.push_back((arrive, b));
        }
        while self.to_dev.front().is_some_and(|x| x.0 <= te) {
            let (at, b) = self.to_dev.pop_front().unwrap();
            self.chk.upiu(at, true, &b);
            self.dev.rx(at, &b);
        }
        for (ready, b) in self.dev.poll(te) {
            let start = ready.max(self.free_d2h);
            let arrive = start + Self::words(&b) * WORD_PS;
            self.free_d2h = arrive;
            self.to_host.push_back((arrive, b));
        }
        while self.to_host.front().is_some_and(|x| x.0 <= te) {
            let (at, b) = self.to_host.pop_front().unwrap();
            self.chk.upiu(at, false, &b);
            self.hchk.link(at, false, &b, &self.mem, &self.hci);
            self.hci.rx(at, &b, &mut self.mem);
        }
        while let Some(i) = self.rails.iter().position(|r| r.0 <= te) {
            let (at, r) = self.rails.remove(i);
            self.chk.rail(at, r, false);
        }
        self.hchk.sync(te, &self.hci, &self.mem);
        self.chk.tick(te);
        let irq = self.hci.irq();
        if irq && !self.irq_prev {
            self.irq_rises.push(te);
        }
        self.irq_prev = irq;
    }

    pub fn advance(&mut self, target: Ps) {
        loop {
            match self.next_time() {
                Some(t) if t <= target => self.process(t.max(self.t)),
                _ => break,
            }
        }
        self.t = target.max(self.t);
        self.chk.tick(self.t);
        self.hchk.ah8_check(self.t, &self.hci);
    }

    pub fn idle(&mut self, ps: Ps) {
        self.advance(self.t + ps);
    }
}

impl HostEnv for Sys {
    fn now(&self) -> Ps {
        self.t
    }
    fn r32(&mut self, off: u32) -> u32 {
        let v = self.hci.mmio_read(self.t, off);
        self.hchk.mmio(self.t, false, off, v, &self.hci, &self.mem);
        self.advance(self.t + self.hci.lat.mmio);
        v
    }
    fn w32(&mut self, off: u32, v: u32) {
        self.hchk.mmio(self.t, true, off, v, &self.hci, &self.mem);
        self.hci.mmio_write(self.t, off, v);
        self.advance(self.t + self.hci.lat.mmio);
    }
    fn mw(&mut self, addr: u64, data: &[u8]) {
        self.mem.write(addr, data);
    }
    fn mr(&mut self, addr: u64, len: usize) -> Vec<u8> {
        self.mem.vec(addr, len)
    }
    fn wait(&mut self, ps: Ps) {
        self.advance(self.t + ps);
    }
    fn irq(&mut self) -> bool {
        self.hci.irq()
    }
    fn rst_n(&mut self, level: bool) {
        self.chk.rst(self.t, level);
        if self.dev.rst_pin(self.t, level) {
            self.to_dev.clear();
            self.to_host.clear();
            self.hci.link_reset(self.t);
        }
    }
    fn rail(&mut self, rail: Rail, ramp_ps: Ps) {
        self.chk.rail(self.t, rail, true);
        self.rails.push((self.t + ramp_ps, rail));
    }
    fn negative(&mut self, on: bool) {
        self.chk.negative(on);
    }
    fn inject(&mut self, i: Inject) {
        match i {
            Inject::HoldDataOut(true) => self.hci.hold_data_out = true,
            Inject::HoldDataOut(false) => self.hci.release_data_out(self.t, &mut self.mem),
            Inject::DataOutMismatch => self.hci.mismatch_next = true,
        }
    }
}
