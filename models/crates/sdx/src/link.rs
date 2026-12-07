// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The host program interface and the synchronous bench. A host program is straight-line Rust against [`Link`]; the same program runs on
//! [`SyncLink`] (unit tests: host engine, card engine and monitor stepped at a 1 ns cadence) and, in `sdx-carc`, on a thread that the
//! Carcilator host module resumes when a transaction completes.

use crate::dec::Decoder;
use crate::eng::*;
use crate::wire::*;

/// What a host program can do.
pub trait Link {
    /// Run one transaction to completion.
    fn txn(&mut self, t: Txn) -> Done;
    /// Stop the clock for `ps` (the bus idles; a timeout counts from the last clock edge).
    fn idle(&mut self, ps: Ps);
    /// Select the bus width the host engine uses for data.
    fn set_wide(&mut self, wide: bool);
    /// Fast-forward step: while the host waits for read data or a busy period it stops the clock for this long at a time (0: off).
    fn set_ff(&mut self, ps: Ps);
    /// Take the blocks a background read ([`Dd::RdBg`]) has collected since the last call.
    fn bg_take(&mut self) -> Vec<Vec<u8>>;
    /// Is DAT1 low (an SDIO interrupt, outside a data block in 4-bit mode)?
    fn irq(&mut self) -> bool;
    /// Simulation time.
    fn now(&self) -> Ps;
}

/// A bus monitor: sees the resolved bus and both sides' drives at every evaluation.
pub trait Mon {
    fn eval(&mut self, t: Ps, bus: &Bus, h: &Drive, c: &Drive);
}

/// A bus monitor that reports rule violations.
pub trait BusMon: Mon + Send {
    fn take(&mut self) -> Vec<periph::Violation<crate::rules::Rule>>;
}

impl BusMon for crate::chk::PhysChecker {
    fn take(&mut self) -> Vec<periph::Violation<crate::rules::Rule>> {
        std::mem::take(&mut self.v)
    }
}

/// A monitor that does nothing.
pub struct NoMon;
impl Mon for NoMon {
    fn eval(&mut self, _: Ps, _: &Bus, _: &Drive, _: &Drive) {}
}

/// The decoder as a monitor that records its events.
#[derive(Default)]
pub struct EvRec {
    pub dec: Decoder,
    pub evs: Vec<crate::dec::Ev>,
}
impl Mon for EvRec {
    fn eval(&mut self, t: Ps, bus: &Bus, h: &Drive, c: &Drive) {
        let mut out = Vec::new();
        self.dec.eval(t, bus, h, c, &mut out);
        self.evs.extend(out);
    }
}

pub struct SyncLink<D: Dev, M: Mon> {
    pub host: HostEng,
    pub card: CardEng<D>,
    pub mon: M,
    pub t: Ps,
    bus: Bus,
    hd: Drive,
    cd: Drive,
}

impl<D: Dev, M: Mon> SyncLink<D, M> {
    pub fn new(dev: D, mon: M, half_ps: Ps) -> SyncLink<D, M> {
        SyncLink {
            host: HostEng::new(HostCfg::new(half_ps)),
            card: CardEng::new(dev),
            mon,
            t: 1000 * NS,
            bus: Bus::default(),
            hd: Drive { cmd: true, cmd_oe: false, dat: 0xf, dat_oe: 0 },
            cd: Drive { cmd: true, cmd_oe: false, dat: 0xf, dat_oe: 0 },
        }
    }

    /// One evaluation of every model at the current time, then advance by `dt`.
    pub fn step(&mut self, dt: Ps) {
        let (clk, hd) = self.host.eval(self.t, &self.bus);
        self.hd = hd;
        let b = self.resolve(clk);
        let cd = self.card.eval(self.t, &b);
        self.cd = cd;
        self.bus = self.resolve(clk);
        let (bus, h, c) = (self.bus, self.hd, self.cd);
        self.mon.eval(self.t, &bus, &h, &c);
        self.t += dt;
        if self.host.jump > 0 {
            self.t += self.host.jump;
            self.host.jump = 0;
        }
    }

    fn resolve(&self, clk: bool) -> Bus {
        let (cmd, dat) = periph::sd::resolve(&self.hd, &self.cd);
        Bus { clk, cmd, dat }
    }

    /// Run `n` evaluations of 1 ns.
    pub fn run_ns(&mut self, n: u64) {
        for _ in 0..n {
            self.step(NS);
        }
    }
}

impl<D: Dev, M: Mon> Link for SyncLink<D, M> {
    fn txn(&mut self, t: Txn) -> Done {
        let (idx, arg) = (t.idx, t.arg);
        self.host.submit(t);
        for _ in 0..200_000_000u64 {
            self.step(NS);
            if let Some(d) = self.host.done.pop_front() {
                if std::env::var_os("SDX_TRACE").is_some() {
                    eprintln!("t={} CMD{idx} {arg:#x} -> resp={} {:#x} timeout={:?} blocks={}", self.t, d.got_resp, d.arg, d.timeout, d.blocks.len());
                }
                return d;
            }
        }
        panic!("transaction CMD{idx} {arg:#x} did not complete");
    }

    fn idle(&mut self, ps: Ps) {
        self.host.stop_clock(ps);
        for _ in 0..100_000_000u64 {
            self.step(NS);
            if self.host.idle() {
                break;
            }
        }
        // a few clocks after the idle time
        self.run_ns(8 * self.host.cfg.half_ps / NS);
    }

    fn set_wide(&mut self, wide: bool) {
        self.host.cfg.wide = wide;
    }

    fn set_ff(&mut self, ps: Ps) {
        self.host.cfg.ff_ps = ps;
    }

    fn bg_take(&mut self) -> Vec<Vec<u8>> {
        self.host.bg_take()
    }

    fn irq(&mut self) -> bool {
        self.host.dat1_low
    }

    fn now(&self) -> Ps {
        self.t
    }
}
