// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The P-tile's configuration intercept interface (guide 683059 4.11 Tbl 76): the shell side of the host-side queue of
//! `pcie4_carc::cii` (the host posts every configuration request before it sends it; this state machine shows it to the application as
//! `cii_req_o` with its fields, holds it while the application asserts `cii_halt_i`, and hands the application's override back).
//!
//! Timing (`[I]`, the guide's Fig. 41 is a waveform of `cii_req`, `cii_halt`, `cii_override_en` and `cii_override_din` with no numbers): `cii_req_o` rises
//! with the fields (valid while it is high, zero when it is low); it stays high at least [`CII_MIN`] cycles and falls once `cii_halt_i` has been low for
//! [`CII_LAT`] consecutive cycles ("due to the latency of the EMIB, `cii_req` can be deasserted many cycles after the deassertion of `cii_halt`"); the
//! override is what `cii_override_en_i` / `cii_override_din_i` show in the last cycle `cii_req_o` is high; at least [`CII_GAP`] cycles with `cii_req_o` low
//! separate two requests. The controller processes the request (the host sends it) only after the release.

use crate::conv::FnMap;
use pcie4_carc::cii::CiiReq;
use pcie4_carc::host::HostMail;
use std::cell::RefCell;
use std::rc::Rc;

pub use ptile_axis::check::{CII_GAP, CII_LAT, CII_MIN};

/// What the shell drives on `cii_*_o` in one cycle.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CiiOut {
    pub req: bool,
    pub poisoned: bool,
    pub first_be: u8,
    pub func: u8,
    pub vf_active: bool,
    pub vf_num: u16,
    pub wr: bool,
    pub addr: u16,
    pub dout: u32,
}

enum St {
    Idle { gap: u32 },
    Req { r: CiiReq, age: u32, halt_low: u32, last: (bool, u32) },
}

pub struct CiiPort {
    st: St,
    mail: Rc<RefCell<HostMail>>,
    fm: FnMap,
    /// Cycle-count multiplier of the interface timing: 1 on the P-tile (`coreclkout_hip`), 2 on the R-tile (the CII runs on `slow_clk` = `coreclkout_hip` / 2 `[I]`).
    scale: u32,
    /// Requests shown / overridden / cycles spent with the request held by the application's halt (statistics).
    pub requests: u64,
    pub overrides: u64,
    pub halted: u64,
}

impl CiiPort {
    pub fn new(mail: Rc<RefCell<HostMail>>, fm: FnMap) -> CiiPort {
        CiiPort::with_scale(mail, fm, 1)
    }

    /// [`CiiPort::new`] with the interface timing scaled by `scale` (R-tile: 2).
    pub fn with_scale(mail: Rc<RefCell<HostMail>>, fm: FnMap, scale: u32) -> CiiPort {
        mail.borrow_mut().cii.enabled = true;
        CiiPort { st: St::Idle { gap: 0 }, mail, fm, scale, requests: 0, overrides: 0, halted: 0 }
    }

    fn out_of(fm: &FnMap, r: &CiiReq) -> CiiOut {
        let (func, vf_active, vf_num) = fm.split(r.func);
        CiiOut { req: true, poisoned: false, first_be: r.be, func, vf_active, vf_num, wr: r.write, addr: (r.reg >> 2) as u16 & 0x3ff, dout: if r.write { r.data } else { 0 } }
    }

    /// One `coreclkout_hip` edge with what the application drives on `cii_halt_i` and `cii_override_*_i`.
    pub fn tick(&mut self, halt: bool, ov_en: bool, ov_din: u32) -> CiiOut {
        match &mut self.st {
            St::Idle { gap } => {
                if *gap > 0 {
                    *gap -= 1;
                    return CiiOut::default();
                }
                let next = self.mail.borrow_mut().cii.take();
                match next {
                    Some(r) => {
                        let o = Self::out_of(&self.fm, &r);
                        self.requests += 1;
                        self.st = St::Req { r, age: 0, halt_low: 0, last: (false, 0) };
                        o
                    }
                    None => CiiOut::default(),
                }
            }
            St::Req { r, age, halt_low, last } => {
                *age += 1;
                *halt_low = if halt { 0 } else { *halt_low + 1 };
                self.halted += u64::from(halt);
                *last = (ov_en, ov_din);
                if *age >= CII_MIN * self.scale && *halt_low >= CII_LAT * self.scale {
                    let over = last.0.then_some(last.1);
                    self.overrides += u64::from(over.is_some());
                    let id = r.id;
                    self.mail.borrow_mut().cii.answer(id, over);
                    self.st = St::Idle { gap: CII_GAP * self.scale };
                    return CiiOut::default();
                }
                Self::out_of(&self.fm, r)
            }
        }
    }
}
