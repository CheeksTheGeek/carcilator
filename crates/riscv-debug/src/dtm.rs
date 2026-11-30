// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The JTAG Debug Transport Module (spec 6.1): a [`periph::jtag::Tap`] with a 5-bit instruction register (IDCODE selected after
//! reset, DTM Control and Status `dtmcs` 0x10, Debug Module Interface Access `dmi` 0x11, BYPASS 0x1f, every other code BYPASS)
//! whose `dtmcs` and `dmi` data registers are a [`periph::jtag::TapExt`].
//!
//! DMI scan semantics (spec 6.1.5): in Update-DR the DTM starts the operation in `op` unless the status is sticky; in Capture-DR it
//! returns the result of the previous operation and updates `op` unless sticky; an operation not complete at Capture-DR makes the
//! status 3 (busy, sticky) and the data is ignored; `dmireset` clears the sticky status, `dmihardreset` also forgets the operation.
//! "Defined here": an operation takes `latency` rising TCK edges after Update-DR (every TCK edge in any state counts, the DM is
//! clocked by TCK), `dmi` is `abits + 34` bits wide with `abits` at most 30 (the shift register of the TAP model is 64 bits), the
//! TAP reset does not touch the DTM state, and a DMI error response (op 2) is sticky like busy.

use crate::dm::{DebugModule, Dmi};
use crate::regs::{Dtmcs, ir};
use periph::Ps;
use periph::jtag::{State, Tap, TapCfg, TapExt, tap::idcode};
use std::sync::{Arc, Mutex};

/// One deliberate DTM defect for the negative tests of the checker rules.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DtmFault {
    None,
    /// A busy status is not sticky (the next scan returns op 0 again).
    BusyNotSticky,
    /// `idle` advertises 0 although an operation needs `latency` cycles.
    IdleLie,
    /// A nop scan can return busy.
    NopBusy,
    /// The status field reads 1 (reserved).
    OpReserved,
    /// dtmcs reserved bits read as 1.
    DtmcsReserved,
    /// dmireset does not clear the sticky status.
    DmiResetNoClear,
    /// Code 0x12 (reserved, must select BYPASS) selects a 5-bit register.
    ReservedNotBypass,
    /// abits = 3.
    AbitsSmall,
    /// No IDCODE register: the instruction register resets to BYPASS.
    NoIdcode,
    /// IDCODE bit 0 reads 0.
    IdcodeBit0Zero,
    /// dtmcs.dmistat always reads 0.
    DmistatMismatch,
    /// The data of a completed read is returned with bit 0 flipped.
    DataCorrupt,
    /// A DMI write is acknowledged but never reaches the DM.
    WriteLost,
}

#[derive(Clone, Copy, Debug)]
pub struct DtmCfg {
    pub abits: u32,
    /// The advertised `idle` hint (dtmcs.idle).
    pub idle: u32,
    /// TCK edges one DMI operation needs after Update-DR.
    pub latency: u32,
    pub idcode: u32,
    pub fault: DtmFault,
}

impl DtmCfg {
    /// 7 address bits, DM operations that need 3 TCK edges, hint of 4 idle cycles.
    pub fn reference() -> DtmCfg {
        DtmCfg { abits: 7, idle: 4, latency: 3, idcode: idcode(1, 0x5eed, 0x0d5), fault: DtmFault::None }
    }
}

#[derive(Clone, Copy, Debug)]
struct Pending {
    write: bool,
    addr: u32,
    data: u32,
    remaining: u32,
}

#[derive(Debug)]
pub struct JtagDtm {
    pub cfg: DtmCfg,
    pub dm: Arc<Mutex<DebugModule>>,
    /// Sticky status: 0 none, 2 failed, 3 busy.
    sticky: u32,
    pending: Option<Pending>,
    result: Option<Result<u32, ()>>,
    last_addr: u32,
    last_data: u32,
    nop_busy_armed: bool,
}

impl JtagDtm {
    pub fn new(cfg: DtmCfg, dm: Arc<Mutex<DebugModule>>) -> JtagDtm {
        assert!((7..=30).contains(&cfg.abits) || cfg.fault == DtmFault::AbitsSmall, "abits 7..=30 (defined here)");
        JtagDtm { cfg, dm, sticky: 0, pending: None, result: None, last_addr: 0, last_data: 0, nop_busy_armed: false }
    }

    fn abits(&self) -> u32 {
        if self.cfg.fault == DtmFault::AbitsSmall { 3 } else { self.cfg.abits }
    }

    fn dtmcs(&self) -> u64 {
        let idle = if self.cfg.fault == DtmFault::IdleLie { 0 } else { self.cfg.idle };
        let st = if self.cfg.fault == DtmFault::DmistatMismatch { 0 } else { self.sticky };
        let mut v = idle << 12 | st << 10 | self.abits() << 4 | 1;
        if self.cfg.fault == DtmFault::DtmcsReserved {
            v |= 1 << 20;
        }
        u64::from(v)
    }

    fn perform(&mut self, p: Pending) {
        if p.write && self.cfg.fault == DtmFault::WriteLost {
            self.result = Some(Ok(0));
            return;
        }
        let mut dm = self.dm.lock().unwrap();
        self.result = Some(if p.write { dm.dmi_write(p.addr, p.data).map(|()| 0) } else { dm.dmi_read(p.addr) });
    }
}

impl TapExt for JtagDtm {
    fn claims(&self, i: u32) -> bool {
        i == ir::DTMCS || i == ir::DMI || (i == 0x12 && self.cfg.fault == DtmFault::ReservedNotBypass)
    }

    fn capture(&mut self, i: u32) -> (u32, u64) {
        match i {
            ir::DTMCS => (32, self.dtmcs()),
            ir::DMI => {
                let n = self.abits() + 34;
                if self.sticky == 0 {
                    if self.pending.is_some() {
                        self.sticky = 3;
                    } else if let Some(Err(())) = self.result {
                        self.sticky = 2;
                        self.result = None;
                    }
                }
                let mut op = self.sticky;
                if self.sticky == 0 {
                    if let Some(Ok(d)) = self.result.take() {
                        self.last_data = d;
                    }
                    if self.cfg.fault == DtmFault::NopBusy && self.nop_busy_armed {
                        op = 3;
                        self.sticky = 3;
                    }
                    if self.cfg.fault == DtmFault::OpReserved {
                        op = 1;
                    }
                } else if self.cfg.fault == DtmFault::BusyNotSticky && self.sticky == 3 {
                    self.sticky = 0;
                }
                let data = if op == 0 { self.last_data ^ u32::from(self.cfg.fault == DtmFault::DataCorrupt) } else { 0 };
                (n, u64::from(self.last_addr) << 34 | u64::from(data) << 2 | u64::from(op))
            }
            _ => (5, 0b00101),
        }
    }

    fn update(&mut self, i: u32, len: u32, v: u64) {
        match i {
            ir::DTMCS => {
                if v & u64::from(Dtmcs::DMIHARDRESET) != 0 {
                    self.sticky = 0;
                    self.pending = None;
                    self.result = None;
                }
                if v & u64::from(Dtmcs::DMIRESET) != 0 && self.cfg.fault != DtmFault::DmiResetNoClear {
                    self.sticky = 0;
                }
            }
            ir::DMI => {
                let op = (v & 3) as u32;
                let data = (v >> 2) as u32;
                let addr = (v >> 34) as u32 & ((1u32 << (len - 34).min(31)) - 1);
                self.nop_busy_armed = op == 0;
                if self.sticky != 0 || op == 0 || op == 3 {
                    return;
                }
                self.last_addr = addr;
                let p = Pending { write: op == 2, addr, data, remaining: self.cfg.latency };
                if p.remaining == 0 {
                    self.perform(p);
                } else {
                    self.pending = Some(p);
                    self.result = None;
                }
            }
            _ => {}
        }
    }

    fn tck(&mut self, t: Ps, _state: State) {
        if let Some(mut p) = self.pending.take() {
            p.remaining -= 1;
            if p.remaining == 0 {
                self.perform(p);
            } else {
                self.pending = Some(p);
            }
        }
        self.dm.lock().unwrap().tick(t);
    }
}

/// The TAP of the DTM: IR of 5 bits, IDCODE selected after reset (`01`), BYPASS = 0x1f, the boundary-scan and user registers of
/// the model TAP are moved onto the BYPASS code so that every code except IDCODE / `dtmcs` / `dmi` selects BYPASS (spec 6.1.2).
pub fn dtm_tap(cfg: DtmCfg, dm: Arc<Mutex<DebugModule>>) -> Tap {
    let id = match cfg.fault {
        DtmFault::NoIdcode => None,
        DtmFault::IdcodeBit0Zero => Some(cfg.idcode & !1),
        _ => Some(cfg.idcode),
    };
    let tc = TapCfg { ir_len: 5, idcode: id, bsr_len: 1, extest: ir::BYPASS, sample: ir::BYPASS, idcode_code: ir::IDCODE, user: ir::BYPASS, tdo_delay: 0 };
    Tap::with_ext(tc, Box::new(JtagDtm::new(cfg, dm)))
}

/// A DM wrapped for sharing with the DTM and the test.
pub fn shared(dm: DebugModule) -> Arc<Mutex<DebugModule>> {
    Arc::new(Mutex::new(dm))
}
