// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! A wired-bus simulation of one controller engine and several target engines with the pin monitor (the Rust-level reference of what the
//! Carcilator testbench `rtl/ddr5mod_ref/tb_sb.sv` does with foreign modules and a tri-state net). Time advances in `step` ps ticks.

use super::ctl::{Ctl, Op};
use super::mon::{Fnd, I3cMon};
use super::tgt::Tgt;
use super::{Drv, Pins, Timing, resolve};
use crate::sb::SbDev;
use super::Ps;

pub trait TgtDyn {
    fn eval(&mut self, t: Ps, p: Pins) -> Drv;
    fn stim(&mut self, t: Ps, v: u64);
    fn pins(&self, t: Ps) -> u64;
    fn take_findings(&mut self) -> Vec<(&'static str, Ps, String)>;
    fn name(&self) -> &'static str;
}

impl<D: SbDev> TgtDyn for Tgt<D> {
    fn eval(&mut self, t: Ps, p: Pins) -> Drv {
        Tgt::eval(self, t, p)
    }
    fn name(&self) -> &'static str {
        self.dev.name()
    }
    fn stim(&mut self, t: Ps, v: u64) {
        Tgt::stim(self, t, v)
    }
    fn pins(&self, t: Ps) -> u64 {
        Tgt::pins(self, t)
    }
    fn take_findings(&mut self) -> Vec<(&'static str, Ps, String)> {
        Tgt::take_findings(self)
    }
}

pub struct Sim {
    pub ctl: Ctl,
    pub tgts: Vec<Box<dyn TgtDyn>>,
    pub mon: I3cMon,
    pub t: Ps,
    pub step: Ps,
    pub pins: Pins,
    pub contention: u64,
    tdrv: Vec<Drv>,
}

impl Sim {
    pub fn new(tm: Timing, step: Ps) -> Sim {
        Sim { ctl: Ctl::new(tm, step), tgts: Vec::new(), mon: I3cMon::new(), t: 0, step, pins: Pins::IDLE, contention: 0, tdrv: Vec::new() }
    }
    pub fn add<D: SbDev + 'static>(&mut self, t: Tgt<D>) {
        self.tgts.push(Box::new(t));
    }

    fn tick(&mut self) {
        let mut hd = Drv::Z;
        let mut dd = Drv::Z;
        let mut scl = true;
        if self.tdrv.len() != self.tgts.len() {
            self.tdrv = vec![Drv::Z; self.tgts.len()];
        }
        let ext = self.tgts.iter().fold(0u64, |a, tg| a | tg.pins(self.t));
        self.ctl.set_ext(ext);
        for _ in 0..4 {
            let (s, h) = self.ctl.eval(self.t, self.pins);
            let sv = self.ctl.stim;
            for tg in &mut self.tgts {
                tg.stim(self.t, sv);
            }
            scl = s;
            hd = h;
            // every target sees the line as driven by the controller and by the targets' previous drives
            let mut all = vec![h];
            all.extend(self.tdrv.iter().copied());
            let p0 = Pins { scl, sda: resolve(&all).0 };
            dd = Drv::Z;
            for (i, tg) in self.tgts.iter_mut().enumerate() {
                let d = tg.eval(self.t, p0);
                self.tdrv[i] = d;
                if d.high_pp() {
                    dd = Drv::HIGH;
                } else if d.low() && !dd.high_pp() {
                    dd = Drv::LOW;
                }
            }
            let mut all = vec![h];
            all.extend(self.tdrv.iter().copied());
            let (sda, cont) = resolve(&all);
            if cont {
                self.contention += 1;
            }
            let np = Pins { scl, sda };
            let stable = np == self.pins;
            self.pins = np;
            if stable {
                break;
            }
        }
        self.mon.observe(self.t, scl, self.pins.sda, hd, dd);
    }

    /// Run until every operation is done and the bus has been idle for `settle` ps (or `max` ps passed).
    pub fn run(&mut self, max: Ps) {
        let end = self.t + max;
        let mut idle_for = 0;
        while self.t < end {
            self.tick();
            // a controller that is not due within 3 us and has nothing in flight: the bus is idle, skip ahead (the testbench's slow clock)
            self.t += if self.ctl.fast(self.t) { self.step } else { 500_000 };
            if self.ctl.pending() == 0 && self.ctl.done {
                idle_for += self.step;
                if idle_for > 4_000_000 {
                    break;
                }
            } else {
                idle_for = 0;
            }
        }
    }

    pub fn findings(&mut self) -> Vec<Fnd> {
        self.mon.take_findings()
    }

    /// The devices' own host-rule findings (PMIC-I1 / I2).
    pub fn device_findings(&mut self) -> Vec<(&'static str, Ps, String)> {
        self.tgts.iter_mut().flat_map(|t| t.take_findings()).collect()
    }

    pub fn ops(&mut self, ops: impl IntoIterator<Item = Op>) {
        self.ctl.extend(ops);
    }
}

/// Ops of common transactions.
pub mod seq {
    use super::Op;

    /// I2C-mode write: S, address W, bytes, P.
    pub fn i2c_write(a7: u8, bytes: &[u8]) -> Vec<Op> {
        let mut v = vec![Op::Start, Op::Addr(a7, false)];
        v.extend(bytes.iter().map(|&b| Op::Wr(b)));
        v.push(Op::Stop);
        v
    }
    /// I2C-mode write of the pointer then a read of `n` bytes (repeated START).
    pub fn i2c_read(a7: u8, ptr: &[u8], n: usize) -> Vec<Op> {
        let mut v = vec![Op::Start, Op::Addr(a7, false)];
        v.extend(ptr.iter().map(|&b| Op::Wr(b)));
        v.push(Op::Start);
        v.push(Op::Addr(a7, true));
        for i in 0..n {
            v.push(Op::RdI2c(i + 1 < n));
        }
        v.push(Op::Stop);
        v
    }
    /// Broadcast CCC: S, 7E W, code, payload, [PEC], P.
    pub fn bcast(code: u8, payload: &[u8], pec: bool) -> Vec<Op> {
        let mut v = vec![Op::Start, Op::Addr(0x7E, false), Op::WrSdr(code)];
        v.extend(payload.iter().map(|&b| Op::WrSdr(b)));
        if pec {
            v.push(Op::WrPec);
        }
        v.push(Op::Stop);
        v
    }
    /// SDR private write (device in I3C mode): S, address W, bytes, [PEC], P.
    pub fn sdr_write(a7: u8, bytes: &[u8], pec: bool) -> Vec<Op> {
        let mut v = vec![Op::Start, Op::Addr(a7, false)];
        v.extend(bytes.iter().map(|&b| Op::WrSdr(b)));
        if pec {
            v.push(Op::WrPec);
        }
        v.push(Op::Stop);
        v
    }
    /// SDR read: write the pointer bytes, repeated START, read `n` bytes (PEC mode: `n` data bytes then the PEC byte; open read: the last
    /// byte ends the read).
    pub fn sdr_read(a7: u8, ptr: &[u8], n: usize, pec: bool) -> Vec<Op> {
        let mut v = vec![Op::Start, Op::Addr(a7, false)];
        v.extend(ptr.iter().map(|&b| Op::WrSdr(b)));
        if pec {
            v.push(Op::WrPec);
        }
        v.push(Op::Start);
        v.push(Op::Addr(a7, true));
        if pec {
            for _ in 0..=n {
                v.push(Op::RdSdr(false));
            }
        } else {
            for i in 0..n {
                v.push(Op::RdSdr(i + 1 == n));
            }
        }
        v.push(Op::Stop);
        v
    }
    /// Direct GET CCC: S, 7E W, code, Sr, address R, `n` response bytes (+ PEC), P.
    pub fn direct_get(code: u8, a7: u8, n: usize, pec: bool) -> Vec<Op> {
        let mut v = vec![Op::Start, Op::Addr(0x7E, false), Op::WrSdr(code), Op::Start, Op::Addr(a7, true)];
        let total = if pec { n + 1 } else { n };
        for _ in 0..total {
            v.push(Op::RdSdr(false));
        }
        v.push(Op::Stop);
        v
    }
}
