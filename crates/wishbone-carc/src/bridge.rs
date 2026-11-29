// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The Wishbone <-> AXI4 bridges of `wishbone::bridge` as Carcilator foreign modules.
//!
//! * [`AxiToWbF`]: AXI4 Subordinate pins (`aw*`, `w*`, `b*`, `ar*`, `r*`; the shell declares the AXI4 interface of `amba-carc`) and
//!   Wishbone Master pins (`cyc`, `stb`, ..., `dat_w`, `dat_r`, ...). Any AXI4 burst (INCR, FIXED, WRAP, narrow, unaligned) becomes one
//!   Wishbone bus cycle.
//! * [`WbToAxiF`]: Wishbone Slave pins and AXI4 Manager pins; pipelined or CTI-less: one single-beat AXI transfer per Wishbone beat, standard
//!   mode with CTI: Wishbone bursts merged into AXI INCR / FIXED / WRAP bursts (see `wishbone::bridge`).
//!
//! One clock (`clk_i`) and one reset (`rst_i`, active HIGH, Wishbone convention; a testbench drives `aresetn = ~rst_i` for the AXI
//! monitors). Parameters: those of `wb_cfg` (`DATA_BYTES`, `ADR_BITS`, `PIPELINED`, `ERR`, `RTY`, `CTI`, tags) and of
//! `amba_carc::pins::axi_cfg` (`PROTO`, `ID_BITS`, `ADDR_BITS`); `SEED`; `FAULT` or `+BR_FAULT=n` injects a defect on the pins only
//! (the models' state is untouched, so the run completes and the checkers or scoreboards report it).
//!
//! Faults, `AxiToWbF`: 1 `SEL` of every write beat forced full (a narrow or partial write overwrites its neighbours), 2 the
//! end-of-burst beat of an incrementing burst keeps `CTI` = 010 when its word address is a multiple of 3 (CTI-4), 3 `RLAST` negated
//! on the last beat of every read burst. `WbToAxiF`: 1 `WSTRB` lane 0 cleared, 2 `AWLEN` + 1 when bit 3:2 of the address are 3 (the
//! AXI checker counts the `WLAST`), 3 `AWBURST` WRAP sent as INCR (a merged wrap burst lands at the wrong addresses: read-back scoreboard).

use amba::{MgrSig, SubSig};
use amba_carc::pins::{Axi, Role, axi_cfg};
use carcilator_rt::foreign::{Foreign, Init, Io};
use wishbone::bridge::{AxiToWb, WbToAxi};
use wishbone::{CTI_EOB, CTI_INC, WbM, WbS};

use crate::{Pins, param, port_in, reset, wb_cfg};

fn fault_of(init: &Init<'_>) -> i64 {
    init.plusarg("BR_FAULT=").and_then(|v| v.parse::<i64>().ok()).unwrap_or(param(init, "FAULT", 0))
}

pub struct AxiToWbF {
    axi: Axi,
    wb: Pins,
    b: AxiToWb,
    rst: usize,
    fault: i64,
    full_sel: u8,
    prev_inc: bool,
}

impl Foreign for AxiToWbF {
    const CLOCKED: bool = true;

    fn new(init: &Init<'_>) -> Self {
        let wc = wb_cfg(init);
        let ac = axi_cfg(init);
        assert_eq!(ac.data_bytes, wc.data_bytes, "AxiToWbF {}: AXI and Wishbone data widths differ", init.instance);
        let full_sel = wc.sel_mask();
        AxiToWbF { axi: Axi::new(init, Role::Subordinate, ac), wb: Pins::resolve(init), b: AxiToWb::new(wc, param(init, "SEED", 1) as u64), rst: port_in(init, "rst_i"), fault: fault_of(init), full_sel, prev_inc: false }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        self.axi.drive_sub(io, &SubSig::default());
        self.wb.drive_m(io, &WbM::default());
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        let rst = reset(io, self.rst);
        let m = self.axi.read_mgr(io);
        let s = self.wb.read_s(io);
        self.b.clock(rst, &m, &s);
        let mut a = self.b.axi.clone();
        let mut w = self.b.master.sig.clone();
        if self.fault != 0 && !rst {
            match self.fault {
                1 if w.cyc && w.stb && w.we => w.sel = self.full_sel,
                2 if w.cyc && w.stb && w.cti == CTI_EOB && self.prev_inc && w.adr.is_multiple_of(3) => w.cti = CTI_INC,
                3 if a.rvalid && a.r.last => a.r.last = false,
                _ => {}
            }
        }
        self.prev_inc = self.b.master.sig.cyc && self.b.master.sig.stb && self.b.master.sig.cti == CTI_INC;
        self.axi.drive_sub(io, &a);
        self.wb.drive_m(io, &w);
    }
}

pub struct WbToAxiF {
    axi: Axi,
    wb: Pins,
    b: WbToAxi,
    rst: usize,
    fault: i64,
}

impl Foreign for WbToAxiF {
    const CLOCKED: bool = true;

    fn new(init: &Init<'_>) -> Self {
        let wc = wb_cfg(init);
        let ac = axi_cfg(init);
        assert_eq!(ac.data_bytes, wc.data_bytes, "WbToAxiF {}: AXI and Wishbone data widths differ", init.instance);
        WbToAxiF { axi: Axi::new(init, Role::Manager, ac), wb: Pins::resolve(init), b: WbToAxi::new(wc), rst: port_in(init, "rst_i"), fault: fault_of(init) }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        self.axi.drive_mgr(io, &MgrSig::default());
        self.wb.drive_s(io, &WbS::default());
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        let rst = reset(io, self.rst);
        let m = self.wb.read_m(io);
        let s = self.axi.read_sub(io);
        self.b.clock(rst, &m, &s);
        let mut a = self.b.axi.clone();
        if self.fault != 0 && !rst {
            match self.fault {
                1 if a.wvalid => a.w.strb &= !1,
                2 if a.awvalid && (a.aw.addr >> 2) & 3 == 3 => a.aw.len += 1,
                3 if a.awvalid && a.aw.burst == amba::types::WRAP => a.aw.burst = amba::types::INCR,
                _ => {}
            }
        }
        self.axi.drive_mgr(io, &a);
        self.wb.drive_s(io, &self.b.wb);
    }
}
