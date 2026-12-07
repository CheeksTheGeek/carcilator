// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The Avalon-MM <-> AXI4 bridges of `avalon::bridge` as Carcilator foreign modules.
//!
//! * [`AxiToAvmF`]: AXI4 Subordinate pins and Avalon-MM Host pins (`address`, `read`, `write`, ...): an AXI4 burst becomes Avalon
//!   commands (INCR; the bridge model does not bridge FIXED / WRAP / narrow / unaligned transfers, the testbench restricts the AXI
//!   Manager accordingly).
//! * [`AvmToAxiF`]: Avalon-MM Agent pins and AXI4 Manager pins: one AXI4 INCR burst per Avalon burst.
//!
//! One clock (`clk`) and one active-LOW reset (`reset_n`, Avalon convention; the testbench drives `aresetn = reset_n`). Parameters: those
//! of `avm_cfg` and of `amba_carc::pins::axi_cfg` (`PROTO`, `ID_BITS`; `AXI_ADDR_BITS` replaces `ADDR_BITS`, which is the Avalon word address width); `SEED`; `FAULT` or `+BR_FAULT=n` injects a defect on
//! the pins only. Faults, `AxiToAvmF`: 1 `byteenable` of every write forced full (a partial write overwrites its neighbours),
//! 2 `RLAST` negated on the last beat of every read burst. `AvmToAxiF`: 1 `WSTRB` lane 0 cleared, 2 `AWLEN` + 1 when bits 3:2 of the
//! address are 3 (the AXI checker counts the `WLAST`).

use amba::{MgrSig, SubSig};
use amba_carc::pins::{Axi, Role, axi_cfg};
use avalon::bridge::{AvmToAxi, AxiToAvm};
use avalon::mm::{AvM, AvS};
use carcilator_rt::foreign::{Foreign, Init, Io};

use crate::{MmPins, avm_cfg, param, port_in, reset_n};

fn fault_of(init: &Init<'_>) -> i64 {
    init.plusarg("BR_FAULT=").and_then(|v| v.parse::<i64>().ok()).unwrap_or(param(init, "FAULT", 0))
}

pub struct AxiToAvmF {
    axi: Axi,
    mm: MmPins,
    b: AxiToAvm,
    rst: usize,
    fault: i64,
    nb: usize,
    be_full: u128,
}

impl Foreign for AxiToAvmF {
    const CLOCKED: bool = true;

    fn new(init: &Init<'_>) -> Self {
        let vc = avm_cfg(init);
        let mut ac = axi_cfg(init);
        ac.addr_bits = param(init, "AXI_ADDR_BITS", 32) as u32;
        assert_eq!(ac.data_bytes, vc.data_bytes, "AxiToAvmF {}: AXI and Avalon data widths differ", init.instance);
        let (nb, be_full) = (vc.data_bytes, vc.be_mask());
        AxiToAvmF { axi: Axi::new(init, Role::Subordinate, ac), mm: MmPins::resolve(init), b: AxiToAvm::new(vc, param(init, "SEED", 1) as u64), rst: port_in(init, "reset_n"), fault: fault_of(init), nb, be_full }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        self.axi.drive_sub(io, &SubSig::default());
        self.mm.drive_m(io, &AvM::default(), self.nb);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        let rn = reset_n(io, self.rst);
        let m = self.axi.read_mgr(io);
        let s = self.mm.read_s(io, self.nb);
        self.b.clock(rn, &m, &s);
        let mut a = self.b.axi.clone();
        let mut h = self.b.host.sig.clone();
        if self.fault != 0 && rn {
            match self.fault {
                1 if h.write => h.byteenable = self.be_full,
                2 if a.rvalid && a.r.last => a.r.last = false,
                _ => {}
            }
        }
        self.axi.drive_sub(io, &a);
        self.mm.drive_m(io, &h, self.nb);
    }
}

pub struct AvmToAxiF {
    axi: Axi,
    mm: MmPins,
    b: AvmToAxi,
    rst: usize,
    fault: i64,
    nb: usize,
}

impl Foreign for AvmToAxiF {
    const CLOCKED: bool = true;

    fn new(init: &Init<'_>) -> Self {
        let vc = avm_cfg(init);
        let mut ac = axi_cfg(init);
        ac.addr_bits = param(init, "AXI_ADDR_BITS", 32) as u32;
        assert_eq!(ac.data_bytes, vc.data_bytes, "AvmToAxiF {}: AXI and Avalon data widths differ", init.instance);
        let nb = vc.data_bytes;
        AvmToAxiF { axi: Axi::new(init, Role::Manager, ac), mm: MmPins::resolve(init), b: AvmToAxi::new(vc), rst: port_in(init, "reset_n"), fault: fault_of(init), nb }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        self.axi.drive_mgr(io, &MgrSig::default());
        self.mm.drive_s(io, &AvS { waitrequest: true, readdata: vec![0; self.nb], ..Default::default() }, self.nb);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        let rn = reset_n(io, self.rst);
        let m = self.mm.read_m(io, self.nb);
        let s = self.axi.read_sub(io);
        self.b.clock(rn, &m, &s);
        let mut a = self.b.axi.clone();
        if self.fault != 0 && rn {
            match self.fault {
                1 if a.wvalid => a.w.strb &= !1,
                2 if a.awvalid && (a.aw.addr >> 2) & 3 == 3 => a.aw.len += 1,
                _ => {}
            }
        }
        self.axi.drive_mgr(io, &a);
        self.mm.drive_s(io, &self.b.avs, self.nb);
    }
}
