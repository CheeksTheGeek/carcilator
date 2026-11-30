// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The transport between the host debugger and a target: the [`Jtag`] trait (blocking scans), and [`Bench`], a pin-level bench built
//! from the existing `periph` JTAG pieces: the scan [`periph::jtag::Driver`], a [`periph::jtag::Tap`] with the RISC-V DTM
//! ([`crate::dtm::dtm_tap`]) and the periph pin [`periph::jtag::Checker`], all run by [`periph::jtag::Rig`].

use crate::dm::{DebugModule, DmCfg};
use crate::dtm::{DtmCfg, dtm_tap, shared};
use periph::NS;
use periph::jtag::{Checker, CheckerCfg, Driver, DriverCfg, Rig};
use std::sync::{Arc, Mutex};

/// What the debugger needs from the JTAG side: blocking scans (the same trait is implemented by the pin-level bench and, in the
/// Carcilator foreign module, by a lockstep channel to the simulation).
pub trait Jtag {
    /// Test-Logic-Reset (five TMS-high clocks) then Run-Test/Idle.
    fn reset(&mut self);
    /// Shift `len` bits of `v` through the instruction register; the captured instruction register bits come back.
    fn ir_scan(&mut self, v: u32, len: usize) -> u64;
    /// Shift `len` (<= 64) bits of `v` through the selected data register; the captured bits come back (LSB first).
    fn dr_scan(&mut self, v: u64, len: usize) -> u64;
    /// `n` TCK clocks in Run-Test/Idle.
    fn idle(&mut self, n: usize);
}

/// The IR length of the DTM (spec 6.1.2: at least 5).
pub const IR_LEN: usize = 5;

pub struct Bench {
    pub rig: Rig,
    pub dm: Arc<Mutex<DebugModule>>,
    /// Number of scans already consumed.
    taken: usize,
}

impl Bench {
    /// A bench with one DTM + DM: TCK period 100 ns (the periph checker defaults use 10 ns minimum phases).
    pub fn new(dm_cfg: DmCfg, dtm_cfg: DtmCfg) -> Bench {
        let dm = shared(DebugModule::new(dm_cfg));
        let tap = dtm_tap(dtm_cfg, dm.clone());
        let drv = Driver::new(DriverCfg { half: 50 * NS });
        let chk = Checker::new(CheckerCfg::new(IR_LEN, 1));
        Bench { rig: Rig::new(drv, vec![tap], chk), dm, taken: 0 }
    }

    pub fn reference() -> Bench {
        Bench::new(DmCfg::reference(), DtmCfg::reference())
    }

    fn run(&mut self) -> u64 {
        self.rig.run(u64::MAX);
        let n = self.rig.drv.scans.len();
        let v = if n > self.taken { Some(self.rig.drv.scans[n - 1].clone()) } else { None };
        self.taken = n;
        v.map_or(0, |s| s.value(0, 64))
    }

    /// The violations the pin-level JTAG checker reported so far.
    pub fn pin_violations(&self) -> usize {
        self.rig.chk.violations.len()
    }
}

impl Jtag for Bench {
    fn reset(&mut self) {
        self.rig.drv.reset();
        self.run();
    }

    fn ir_scan(&mut self, v: u32, len: usize) -> u64 {
        self.rig.drv.ir_scan_value(u64::from(v), len);
        self.run()
    }

    fn dr_scan(&mut self, v: u64, len: usize) -> u64 {
        self.rig.drv.dr_scan_value(v, len);
        let r = self.run();
        if len >= 64 { r } else { r & ((1u64 << len) - 1) }
    }

    fn idle(&mut self, n: usize) {
        self.rig.drv.idle_clocks(n);
        self.run();
    }
}
