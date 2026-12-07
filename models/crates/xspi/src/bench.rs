// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! A controller + device + checker rig on an ideal bus (used by the tests, the examples and the Carcilator-free scenarios).

use crate::checker::{Checker, CheckerCfg, Sample};
use crate::controller::{Controller, CtlCfg, CtlOut, Xfer};
use crate::device::{Device, DeviceCfg};
use crate::proto::*;
use crate::{PinsIn, PinsOut, Ps, NS};

pub struct Rig {
    pub t: Ps,
    pub ctl: Controller,
    pub dev: Device,
    pub chk: Checker,
    pub gap: Ps,
    last: Option<Sample>,
    co: CtlOut,
    dout: PinsOut,
}

pub fn resolve(c: &CtlOut, d: &PinsOut) -> PinsIn {
    PinsIn { cs_n: c.cs_n, ck: c.ck, io: (c.io & c.io_oe) | (d.io & d.io_oe), ds: (c.ds && c.ds_oe) || (d.ds && d.ds_oe) }
}

impl Rig {
    pub fn new(dcfg: DeviceCfg) -> Rig {
        let grade = dcfg.grade;
        let mut cc = CheckerCfg::new(grade, dcfg.boot_mode);
        cc.proto.profile = dcfg.profile;
        cc.proto.ext = dcfg.ext;
        cc.proto.codes = dcfg.codes;
        cc.boot_mode = dcfg.boot_mode;
        cc.x4 = dcfg.x4;
        let dev = Device::new(dcfg);
        let mut r = Rig { t: 100 * NS, ctl: Controller::new(CtlCfg::new(grade)), dev, chk: Checker::new(cc), gap: 20 * NS, last: None, co: CtlOut { cs_n: true, ..Default::default() }, dout: PinsOut::default() };
        r.step(0);
        r
    }

    fn sample(&self, t: Ps) -> Sample {
        let b = resolve(&self.co, &self.dout);
        Sample { t, cs_n: self.co.cs_n, ck: self.co.ck, io: b.io, c_oe: self.co.io_oe, t_oe: self.dout.io_oe, ds: b.ds, c_ds_oe: self.co.ds_oe, t_ds_oe: self.dout.ds_oe }
    }

    fn step(&mut self, t: Ps) {
        for _ in 0..3 {
            let bus = resolve(&self.co, &self.dout);
            self.co = self.ctl.eval(t, &bus);
            let bus = resolve(&self.co, &self.dout);
            self.dout = self.dev.eval(t, &bus);
        }
        let s = self.sample(t);
        let same = self.last.map(|l| Sample { t, ..l } == s).unwrap_or(false);
        if !same {
            self.chk.eval(&s);
            self.last = Some(s);
        }
    }

    /// Run one transaction; returns the bytes read.
    pub fn run(&mut self, x: &Xfer) -> Vec<u8> {
        let t0 = self.t + self.gap;
        self.ctl.start(x, t0);
        self.t = t0;
        self.advance_until_done();
        self.t += self.gap;
        let t = self.t;
        self.step(t);
        self.ctl.rd.clone()
    }

    /// Advance the bus to `t` evaluating every scheduled event on the way (idle time, busy timers).
    pub fn idle_until(&mut self, t: Ps) {
        loop {
            let nx = [self.ctl.wake(), self.dev.wake()].into_iter().flatten().filter(|&w| w > self.t).min();
            match nx {
                Some(w) if w <= t => {
                    self.t = w;
                    self.step(w);
                }
                _ => break,
            }
        }
        self.t = t;
        self.step(t);
    }

    fn advance_until_done(&mut self) {
        let t = self.t;
        self.step(t);
        let mut guard = 0u64;
        while !self.ctl.done {
            guard += 1;
            assert!(guard < 5_000_000, "rig runaway");
            let nx = [self.ctl.wake(), self.dev.wake()].into_iter().flatten().filter(|&w| w > self.t).min();
            match nx {
                Some(w) => {
                    self.t = w;
                    self.step(w);
                }
                None => break,
            }
        }
        // settle the device's scheduled outputs (DS tri-state after CS# HIGH)
        let mut g = 0;
        while let Some(w) = self.dev.wake().filter(|&w| w > self.t && w < self.t + 100 * NS) {
            g += 1;
            if g > 1000 {
                break;
            }
            self.t = w;
            self.step(w);
        }
    }

    /// Wait for the device to finish its operation (poll the status register in the current mode).
    pub fn wait_idle(&mut self, cfg: &ProtoCfg) {
        for _ in 0..100_000 {
            let st = self.run(&Xfer::op(cfg, Op::Rdsr, 0, &[], 2));
            if st.first().map(|s| s & 1 == 0).unwrap_or(false) {
                return;
            }
            self.idle_until(self.t + 20_000 * NS);
        }
        panic!("device stays busy");
    }

    pub fn violations(&self) -> Vec<String> {
        self.chk.violations().iter().map(|v| v.to_string()).collect()
    }
}
