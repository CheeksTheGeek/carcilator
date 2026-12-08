// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The Agilex 5 / Agilex 7 M-Series EMIF user port over the LPDDR5 controller (crate `agilex-emif`: AXI4 front end + `Lpddr5Back` over `lpddr5-mc`) as a Carcilator
//! foreign module (`rtl/agilex_emif/agilex_lpddr5_core.sv: agilex_lpddr5_mc`), with the port monitor on the AXI4 pins. DFI side as `Lpddr5McCore`. Clock = the DFI
//! clock (the user clock is synchronous to the PHY clock). The controller is the bank group architecture at 1:4 (a 32-byte beat is one BL16 burst). Parameters:
//! `RC` / `RD`, `TCK_PS`, `GRADE`, `ORG` (as `Lpddr5McCore`; 16B at 1:2 is allowed, 8B is not: its burst is 64 bytes), `DW`, `FAMILY`, `NARROW`, `DFI_PS` (clock
//! period for the monitor's time stamps); plusargs of `carc_pins.rs.inc`; `+MCFAULT` is not honoured here (the shell faults are the monitor's).

use super::*;
use agilex_emif::back::Lpddr5Back;
use agilex_emif::front::Front;
use std::sync::atomic::{AtomicU64, Ordering};

include!("../../agilex-emif/carc_pins.rs.inc");

pub struct AgxLpddr5Core {
    p: Ports,
    pins: AxiPins,
    dw: usize,
    front: Front,
    back: Lpddr5Back,
    mon: AgxMon,
    last_out: AxiOut,
    last: DfiOut,
}

impl Foreign for AgxLpddr5Core {
    const CLOCKED: bool = true;

    fn new(init: &Init<'_>) -> Self {
        let acfg = agx_cfg(init);
        AgxLpddr5Core {
            p: ports(init, false),
            pins: AxiPins::new(init),
            dw: init.param_int("DW").unwrap_or(32) as usize,
            front: Front::new(acfg),
            back: Lpddr5Back::new(build_mc(init, lpddr5_mc::Fault::None)),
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

impl AgxLpddr5Core {
    fn drive_idle(&mut self, io: &mut Io<'_>) {
        drive_dfi(io, &self.p, self.dw, &DfiIn::default());
        self.pins.write(io, &AxiOut::default());
    }
}
