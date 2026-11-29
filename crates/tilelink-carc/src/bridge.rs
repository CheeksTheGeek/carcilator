// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The TileLink <-> AXI bridges of `tilelink::bridge` as Carcilator foreign modules.
//!
//! * [`TlToAxiF`]: TileLink slave pins (`a_*` in, `d_*` out; TL-UL or TL-UH) and AXI Manager pins (AXI4-Lite for `PROTO` 3, AXI4 for 1, AXI5
//!   with atomics for 2 + `ATOMICS` 1). `ATOMICS` 1 with an AXI5 interface carries TL-UH atomics as AXI5 atomic transactions; on an AXI4
//!   interface they are read-modify-write (see the module documentation of `tilelink::bridge`).
//! * [`AxiToTlF`]: AXI Subordinate pins and TileLink master pins.
//!
//! One clock (`clock`) and one active-HIGH reset (`reset`, TileLink convention; at least 100 cycles; the testbench drives `aresetn = ~reset`).
//! Parameters: those of `tl_cfg` and `amba_carc::pins::axi_cfg`; `FAULT` or `+BR_FAULT=n` injects a defect on the pins only. Faults, `TlToAxiF`:
//! 1 `WSTRB` lane 0 cleared, 2 `AWLEN` + 1 when bits 4:3 of the address are 3 (the AXI checker counts the `WLAST`); `AxiToTlF`: 1 the
//! `RLAST` of the last read beat negated, 2 the lowest set `a_mask` lane of every write operation cleared (mask rule or data scoreboard).

use amba::{MgrSig, SubSig};
use amba_carc::pins::{Axi, Role, axi_cfg};
use carcilator_rt::foreign::{Foreign, Init, Io};
use tilelink::bridge::{AxiToTl, TlToAxi};
use tilelink::{A_PUT_FULL, A_PUT_PARTIAL, MOut, SOut};

use crate::{LinkPins, param, port_in, reset, tl_cfg};

fn fault_of(init: &Init<'_>) -> i64 {
    init.plusarg("BR_FAULT=").and_then(|v| v.parse::<i64>().ok()).unwrap_or(param(init, "FAULT", 0))
}

fn lite_of(init: &Init<'_>) -> bool {
    matches!(param(init, "PROTO", 1), 3 | 4)
}

pub struct TlToAxiF {
    axi: Axi,
    tl: LinkPins,
    b: TlToAxi,
    rst: usize,
    fault: i64,
    w: usize,
}

impl Foreign for TlToAxiF {
    const CLOCKED: bool = true;

    fn new(init: &Init<'_>) -> Self {
        let tc = tl_cfg(init);
        let ac = axi_cfg(init);
        assert_eq!(ac.data_bytes, tc.data_bytes, "TlToAxiF {}: AXI and TileLink data widths differ", init.instance);
        let w = tc.data_bytes;
        let axi5 = param(init, "PROTO", 1) == 2 && param(init, "ATOMICS", 0) != 0;
        TlToAxiF { axi: Axi::new(init, Role::Manager, ac), tl: LinkPins::resolve(init, ""), b: TlToAxi::new(tc, lite_of(init)).with_axi5_atomics(axi5), rst: port_in(init, "reset"), fault: fault_of(init), w }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        self.axi.drive_mgr(io, &MgrSig::default());
        self.tl.drive_s(io, &SOut::default(), self.w);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        let rst = reset(io, self.rst);
        let m = self.tl.read_m(io, self.w);
        let s = self.axi.read_sub(io);
        self.b.clock(rst, &m, &s);
        let mut a = self.b.axi.clone();
        if self.fault != 0 && !rst {
            match self.fault {
                1 if a.wvalid => a.w.strb &= !1,
                2 if a.awvalid && (a.aw.addr >> 3) & 3 == 3 => a.aw.len += 1,
                _ => {}
            }
        }
        self.axi.drive_mgr(io, &a);
        self.tl.drive_s(io, &self.b.out, self.w);
    }
}

pub struct AxiToTlF {
    axi: Axi,
    tl: LinkPins,
    b: AxiToTl,
    rst: usize,
    fault: i64,
    w: usize,
}

impl Foreign for AxiToTlF {
    const CLOCKED: bool = true;

    fn new(init: &Init<'_>) -> Self {
        let tc = tl_cfg(init);
        let ac = axi_cfg(init);
        assert_eq!(ac.data_bytes, tc.data_bytes, "AxiToTlF {}: AXI and TileLink data widths differ", init.instance);
        let w = tc.data_bytes;
        AxiToTlF { axi: Axi::new(init, Role::Subordinate, ac), tl: LinkPins::resolve(init, ""), b: AxiToTl::new(tc, lite_of(init)), rst: port_in(init, "reset"), fault: fault_of(init), w }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        self.axi.drive_sub(io, &SubSig::default());
        self.tl.drive_m(io, &MOut::default(), self.w);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        let rst = reset(io, self.rst);
        let m = self.axi.read_mgr(io);
        let s = self.tl.read_s(io, self.w);
        self.b.clock(rst, &m, &s);
        let mut a = self.b.axi.clone();
        let mut t = self.b.master.out.clone();
        if self.fault != 0 && !rst {
            match self.fault {
                1 if a.rvalid && a.r.last => a.r.last = false,
                2 if t.a.valid && matches!(t.a.beat.opcode, A_PUT_FULL | A_PUT_PARTIAL) && t.a.beat.mask != 0 => t.a.beat.mask &= t.a.beat.mask - 1,
                _ => {}
            }
        }
        self.axi.drive_sub(io, &a);
        self.tl.drive_m(io, &t, self.w);
    }
}
