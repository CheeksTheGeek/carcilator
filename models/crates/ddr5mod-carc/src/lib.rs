// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The `ddr5mod` models as Carcilator foreign modules (combinational: evaluated on every input change, `io.time()` is the time).
//!
//! * [`rcd::RcdDev`] (`rcd_dev`) / [`rcd::RcdMonitor`] (`rcd_mon`): the RCD pin model and the independent output monitor.
//! * [`db::DbDev`] (`db_dev`) / [`db::DbMonitor`] (`db_mon`): the data buffer and its monitor.
//! * [`sbpin::SbTarget`] / [`sbpin::SbController`] / [`sbpin::SbMonitor`]: the sideband bus at pin level (I2C and I3C Basic SDR).
//! * [`spd::Spd5Dev`] (`spd5_dev`) / [`spd::Spd5Host`] (`spd5_host`): the SPD5118 hub on periph's I2C target engine and a host that reads
//!   and judges the SPD5 contents.
//!
//! Four-state pins: inputs are read as value and unknown planes; outputs are packed value / unknown bit pairs that the shell turns into
//! `x` (`tools/ddr5mod/gen_shell.py`). Output lines: `MOD VIOLATION [<instance>] <rule id> t=<ps>ps: <message>` per finding and
//! `MOD SUMMARY [<instance>] violations=<n> checks=<k>` when the instance ends.

pub mod ckdmr;
pub mod db;
pub mod pack;
pub mod rcd;
pub mod sbpin;
pub mod spd;

pub use ckdmr::{CkdDev, CkdMonitor, MrCheck};
pub use db::{DbDev, DbMonitor};
pub use rcd::{RcdDev, RcdMonitor};
pub use sbpin::{SbController, SbMonitor, SbTarget};
pub use spd::{Spd5Dev, Spd5Host};

use carcilator_rt::foreign::{Init, Io};
use ddr5::Bits;

pub fn idx_in(init: &Init<'_>, n: &str) -> usize {
    init.input_index(n).unwrap_or_else(|| panic!("ddr5mod: instance {} has no input port `{n}`", init.instance))
}

pub fn idx_out(init: &Init<'_>, n: &str) -> usize {
    init.output_index(n).unwrap_or_else(|| panic!("ddr5mod: instance {} has no output port `{n}`", init.instance))
}

/// A four-state input as `Bits` (value plane, unknown plane).
pub fn plane(io: &Io<'_>, i: usize) -> Bits {
    let b = io.input(i);
    let v = b.val_plane().first().copied().unwrap_or(0) as u32;
    let u = b.unk_plane().first().copied().unwrap_or(0) as u32;
    Bits::new(v, u)
}

pub fn raw(io: &Io<'_>, i: usize) -> u64 {
    io.input(i).val_plane().first().copied().unwrap_or(0)
}

/// Simulation time in ps (`TIME_UNIT_FS` = the design's time precision in fs).
pub fn time_ps(io: &Io<'_>, unit_fs: u64) -> i64 {
    let t = io.time();
    (if unit_fs == 1000 { t } else { (t as u128 * u128::from(unit_fs) / 1000) as u64 }) as i64
}

pub fn param(init: &Init<'_>, n: &str, d: i64) -> i64 {
    init.param_int(n).unwrap_or(d)
}

/// Print at most this many findings per instance (all are counted).
pub const PRINT_LIMIT: u64 = 60;

pub struct Report {
    pub name: String,
    pub total: u64,
    printed: u64,
}

impl Report {
    pub fn new(init: &Init<'_>) -> Report {
        Report { name: init.instance.to_string(), total: 0, printed: 0 }
    }
    pub fn found(&mut self, io: &mut Io<'_>, id: &str, t_ps: i64, msg: &str) {
        self.total += 1;
        if self.printed < PRINT_LIMIT {
            self.printed += 1;
            io.print(&format!("MOD VIOLATION [{}] {id} t={t_ps}ps: {msg}\n", self.name));
        }
    }
}
