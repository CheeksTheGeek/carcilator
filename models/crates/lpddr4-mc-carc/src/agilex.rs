// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The Agilex 5 EMIF user port over the LPDDR4 controller (crate `agilex-emif`: AXI4 front end + `Lpddr4DfiBack` over `lpddr4-mc`) as a Carcilator foreign module
//! (`rtl/agilex_emif/agilex_lpddr4_core.sv: agilex_lpddr4_mc`), with the port monitor on the AXI4 pins. DFI side as `Lpddr4McCore` (DFI 4.0 / 5.2 LPDDR4 link behind the
//! PHY module of `crates/dfi-phy-carc`, MEM 3). Clock = the DFI clock (the user clock is synchronous to the PHY clock). One 32-byte beat is one BL16 burst.
//! Parameters: `RATE`, `DENSITY`, `TCK_PS`, `R` (as `Lpddr4McCore`), `DW`, `FAMILY`, `NARROW`, `DFI_PS` (clock period for the monitor's time stamps); plusargs of
//! `carc_pins.rs.inc`; `+MCFAULT` is not honoured here (the shell faults are the monitor's).

use super::*;
use agilex_emif::back::Lpddr4DfiBack;
use agilex_emif::front::Front;
use std::sync::atomic::{AtomicU64, Ordering};

include!("../../agilex-emif/carc_pins.rs.inc");

pub struct AgxLpddr4Core {
    p: Ports,
    pins: AxiPins,
    dw: usize,
    front: Front,
    back: Lpddr4DfiBack,
    mon: AgxMon,
    last_out: AxiOut,
    last: DfiOut,
}

impl Foreign for AgxLpddr4Core {
    const CLOCKED: bool = true;

    fn new(init: &Init<'_>) -> Self {
        let acfg = agx_cfg(init);
        AgxLpddr4Core {
            p: ports(init, false),
            pins: AxiPins::new(init),
            dw: init.param_int("DW").unwrap_or(32) as usize,
            front: Front::new(acfg),
            back: Lpddr4DfiBack::new(build_mc(init, lpddr4_mc::Fault::None)),
            mon: AgxMon::new(init, acfg, init.param_int("DFI_PS").unwrap_or(1250) as u64),
            last_out: AxiOut::default(),
            last: DfiOut::default(),
        }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        self.drive_idle(io);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        self.last = read_phy(io, &self.p, self.dw);
        let axi = self.pins.read(io);
        self.mon.step(io, &axi, &self.last_out);
        let out = self.front.cycle(&axi, &mut self.back);
        self.last_out = out;
        let d = self.back.tick(&self.last);
        drive_dfi(io, &self.p, self.dw, &d);
        self.pins.write(io, &out);
        io.set_output(self.p.init_done, self.back.mc.init_done as u64);
    }
}

impl AgxLpddr4Core {
    fn drive_idle(&mut self, io: &mut Io<'_>) {
        drive_dfi(io, &self.p, self.dw, &DfiIn::default());
        self.pins.write(io, &AxiOut::default());
    }
}
