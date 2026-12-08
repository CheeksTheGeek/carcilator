// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The Agilex 7 F-Series / I-Series EMIF user port (Avalon-MM `ctrl_amm`, DDR4) over the DDR4 controller (crate `agilex-emif`: `avl_front::AvlFront` + `Ddr4Back` over
//! `ddr4-mig`) as a Carcilator foreign module (`rtl/agilex_emif/agilex_fi_core.sv: agilex_fi_ddr4_mc`) with the port monitor on the Avalon pins. Parameters as the MIG cores
//! (`configs`) plus `DATA_MASK`; the monitor stamps one user clock = 4 memory clocks. Plusargs of `carc_pins_avl.rs.inc`.

use super::*;
use agilex_emif::avl_front::AvlFront;
use agilex_emif::back::Ddr4Back;

include!("../../agilex-emif/carc_pins_avl.rs.inc");

pub struct AgxFiDdr4Mc {
    cfg: MigCfg,
    acfg: AvlCfg,
    pins: AvlPins,
    front: AvlFront,
    back: Ddr4Back,
    mon: AgxMon,
    rst: usize,
    ctl: Idx,
    rsp: Idx,
    last_out: AvlOut,
}

impl Foreign for AgxFiDdr4Mc {
    const CLOCKED: bool = true;

    fn new(init: &Init<'_>) -> Self {
        let (cfg, _) = configs(init);
        let acfg = avl_cfg(init);
        LIVE.fetch_add(1, Ordering::SeqCst);
        AgxFiDdr4Mc {
            back: Ddr4Back::new(Controller::new(cfg.clone())),
            front: AvlFront::new(acfg),
            mon: AgxMon::new(init, acfg, 4 * init.param_int("TCK_PS").unwrap_or(750) as u64),
            pins: AvlPins::new(init),
            cfg,
            acfg,
            rst: pin(init, "sys_rst"),
            ctl: Idx::outputs(init, true),
            rsp: Idx::inputs(init, false),
            last_out: AvlOut::default(),
        }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        self.pins.write(io, &AvlOut::default());
        write_ctl(io, &self.ctl, &CtlCycle::idle(false, false));
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        if word(io, self.rst, 1) == 1 {
            self.back = Ddr4Back::new(Controller::new(self.cfg.clone()));
            self.front = AvlFront::new(self.acfg);
            self.last_out = AvlOut::default();
            self.reset(io);
            return;
        }
        let avl = self.pins.read(io);
        let rsp = read_rsp(io, &self.rsp);
        self.mon.step(io, &avl, &self.last_out);
        let out = self.front.cycle(&avl, &mut self.back);
        let ctl = self.back.tick(&rsp);
        self.last_out = out;
        self.pins.write(io, &out);
        write_ctl(io, &self.ctl, &ctl);
    }
}

impl Drop for AgxFiDdr4Mc {
    fn drop(&mut self) {
        if LIVE.fetch_sub(1, Ordering::SeqCst) == 1 {
            summary();
        }
    }
}
