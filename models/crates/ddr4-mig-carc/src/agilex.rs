// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The Agilex 5 / Agilex 7 M-Series EMIF user port over the DDR4 controller (crate `agilex-emif`: AXI4 front end + `Ddr4Back` over `ddr4-mig`) as a Carcilator foreign
//! module (`rtl/agilex_emif/agilex_cores.sv: agilex_ddr4_mc`) with the port monitor on the AXI4 pins. Parameters as the MIG cores (`configs`) plus `FAMILY`, `NARROW`;
//! the monitor stamps one user clock = 4 memory clocks. Plusargs of `carc_pins.rs.inc`.

use super::*;
use agilex_emif::back::Ddr4Back;
use agilex_emif::front::Front;

include!("../../agilex-emif/carc_pins.rs.inc");

pub struct AgxDdr4Mc {
    cfg: MigCfg,
    acfg: Cfg,
    pins: AxiPins,
    front: Front,
    back: Ddr4Back,
    mon: AgxMon,
    rst: usize,
    ctl: Idx,
    rsp: Idx,
    last_out: AxiOut,
}

impl Foreign for AgxDdr4Mc {
    const CLOCKED: bool = true;

    fn new(init: &Init<'_>) -> Self {
        let (cfg, _) = configs(init);
        let acfg = agx_cfg(init);
        LIVE.fetch_add(1, Ordering::SeqCst);
        AgxDdr4Mc {
            back: Ddr4Back::new(Controller::new(cfg.clone())),
            front: Front::new(acfg),
            mon: AgxMon::new(init, acfg, 4 * init.param_int("TCK_PS").unwrap_or(750) as u64),
            pins: AxiPins::new(init),
            cfg,
            acfg,
            rst: pin(init, "sys_rst"),
            ctl: Idx::outputs(init, true),
            rsp: Idx::inputs(init, false),
            last_out: AxiOut::default(),
        }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        self.pins.write(io, &AxiOut::default());
        write_ctl(io, &self.ctl, &CtlCycle::idle(false, false));
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        if word(io, self.rst, 1) == 1 {
            self.back = Ddr4Back::new(Controller::new(self.cfg.clone()));
            self.front = Front::new(self.acfg);
            self.last_out = AxiOut::default();
            self.reset(io);
            return;
        }
        let axi = self.pins.read(io);
        let rsp = read_rsp(io, &self.rsp);
        self.mon.step(io, &axi, &self.last_out);
        let out = self.front.cycle(&axi, &mut self.back);
        let ctl = self.back.tick(&rsp);
        self.last_out = out;
        self.pins.write(io, &out);
        write_ctl(io, &self.ctl, &ctl);
    }
}

impl Drop for AgxDdr4Mc {
    fn drop(&mut self) {
        if LIVE.fetch_sub(1, Ordering::SeqCst) == 1 {
            summary();
        }
    }
}
