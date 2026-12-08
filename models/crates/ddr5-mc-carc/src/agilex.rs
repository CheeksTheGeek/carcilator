// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The Agilex 5 / Agilex 7 M-Series EMIF user port over the DDR5 controller (crate `agilex-emif`: AXI4 front end + `Ddr5Back` over `ddr5-mc`) as a Carcilator
//! foreign module (`rtl/agilex_emif/agilex_cores.sv: agilex_ddr5_mc`), with the port monitor on the AXI4 pins. DFI side as `Ddr5McCore`. Clock = the DFI clock
//! (the user clock is synchronous to the PHY clock: Agilex 5 MAINBAND_ACCESS_MODE = SYNC). Parameters: `WIDTH` (16), `DENSITY_GB`, `GRADE`, `BIN`, `DW`,
//! `FAMILY`, `NARROW`, `DFI_PS` (clock period for the monitor's time stamps); plusargs of `carc_pins.rs.inc`.

use super::*;
use agilex_emif::back::Ddr5Back;
use agilex_emif::front::Front;
use std::sync::atomic::{AtomicU64, Ordering};

include!("../../agilex-emif/carc_pins.rs.inc");

pub struct AgxDdr5Core {
    p: Ports,
    pins: AxiPins,
    dw: usize,
    front: Front,
    back: Ddr5Back,
    mon: AgxMon,
    last_out: AxiOut,
    last: DfiOut,
}

impl Foreign for AgxDdr5Core {
    const CLOCKED: bool = true;

    fn new(init: &Init<'_>) -> Self {
        let inst = init.instance.to_string();
        let width = match init.param_int("WIDTH").unwrap_or(16) {
            16 => Width::X16,
            w => panic!("agilex_ddr5_mc: {inst}: WIDTH {w}: one BL16 burst must be one 256-bit beat, so x16"),
        };
        let cfg = Config::new(width, init.param_int("DENSITY_GB").unwrap_or(16) as u32, init.param_int("GRADE").unwrap_or(4800) as u32, init.param_int("BIN").unwrap_or('B' as i64) as u8 as char)
            .unwrap_or_else(|e| panic!("agilex_ddr5_mc: {inst}: {e:?}"));
        let mut link = Ddr5Phy::new(cfg).link();
        link.timing.tphy_rdlat += link.data_ratio.phases() as u32;
        link.timing.tphyupd_resp = link.timing.tphyupd_resp.saturating_sub(2);
        let mut mcfg = McConfig::new(cfg);
        mcfg.refresh = RefreshMode::AllBank;
        let acfg = agx_cfg(init);
        AgxDdr5Core {
            p: ports(init, false),
            pins: AxiPins::new(init),
            dw: init.param_int("DW").unwrap_or(32) as usize,
            front: Front::new(acfg),
            back: Ddr5Back::new(Ddr5Mc::new(mcfg, &link)),
            mon: AgxMon::new(init, acfg, init.param_int("DFI_PS").unwrap_or(2500) as u64),
            last_out: AxiOut::default(),
            last: DfiOut::default(),
        }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        self.drive_idle(io);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        let p = &self.p;
        let mut o = DfiOut::default();
        o.phy.init_complete = bit(io, p.init_complete);
        for q in 0..NP.min(MAXP) {
            o.phy.rddata_valid[q] = bits(io, p.rddata_valid, q, 1) == 1;
            let w = bits(io, p.rddata, q * self.dw, self.dw.min(32)) as u32;
            o.rddata[q] = [w as u16, (w >> 16) as u16];
        }
        o.phy.ctrlupd_ack = bit(io, p.ctrlupd_ack);
        o.phy.phyupd_req = bit(io, p.phyupd_req);
        o.phy.lp_ctrl_ack = bit(io, p.lp_ctrl_ack);
        o.phy.lp_data_ack = bit(io, p.lp_data_ack);
        self.last = o;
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

impl AgxDdr5Core {
    fn drive_idle(&mut self, io: &mut Io<'_>) {
        drive_dfi(io, &self.p, self.dw, &DfiIn::default());
        self.pins.write(io, &AxiOut::default());
    }
}
