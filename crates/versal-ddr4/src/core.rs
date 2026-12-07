// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The shell core: AXI4 slave (FIXED / reserved bursts become INCR, uncorrectable errors answered SLVERR) + ECC register file behind the
//! AXI4-Lite control port + fault injection, around the controller of `ddr4-mig`.

use crate::fault::{self, Fault};
use ddr4_dfi::{CtlCycle, PhyCycle};
use ddr4_mig::app::{AppIn, AppOut};
use ddr4_mig::axi::{AxiAdapter, AxiIn, AxiOut};
use ddr4_mig::{Controller, MigCfg};
use versal_ddr4_ecc::{Cfg as EccCfg, DEAD, EccRegs, ErrEvent};

/// Parameters of the shell that are not the controller's: `C_ECC_ONOFF_RESET_VALUE` and `C_ECC_TEST` (PG353 Table 33).
#[derive(Clone, Copy, Debug)]
pub struct VersalCfg {
    pub onoff_reset: bool,
    pub ecc_test: bool,
}

impl Default for VersalCfg {
    fn default() -> VersalCfg {
        VersalCfg { onoff_reset: true, ecc_test: true }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct LiteIn {
    pub awvalid: bool,
    pub awaddr: u32,
    pub wvalid: bool,
    pub wdata: u32,
    pub bready: bool,
    pub arvalid: bool,
    pub araddr: u32,
    pub rready: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LiteOut {
    pub awready: bool,
    pub wready: bool,
    pub bvalid: bool,
    pub bresp: u8,
    pub arready: bool,
    pub rvalid: bool,
    pub rdata: u32,
    pub rresp: u8,
}

pub struct VersalOut {
    pub axi: AxiOut,
    pub lite: LiteOut,
    pub irq: bool,
    pub ctl: CtlCycle,
    pub app: AppOut,
}

pub struct VersalCore {
    pub mc: Controller,
    ad: AxiAdapter,
    pub regs: EccRegs,
    app_prev: AppIn,
    // AXI4-Lite control port
    aw: Option<u32>,
    w: Option<u32>,
    b: bool,
    early: bool,
    r: Option<(u32, u8)>,
    last: LiteOut,
    f: Fault,
}

impl VersalCore {
    pub fn new(cfg: MigCfg, v: VersalCfg) -> VersalCore {
        assert!(cfg.ecc, "the Versal Soft DDR4 shell with ECC is an x72 channel");
        let f = fault::current();
        let mut mc = Controller::new(cfg);
        match f {
            Fault::FiBeat1 => mc.fi_beat = 1,
            Fault::FiBeforeEncode => mc.fi_pre_encode = true,
            _ => {}
        }
        let mut ad = AxiAdapter::new(true);
        ad.ue_slverr = true;
        VersalCore {
            mc,
            ad,
            regs: EccRegs::new(EccCfg { dq_width: 72, onoff_reset: v.onoff_reset, ecc_test: v.ecc_test }),
            app_prev: AppIn::default(),
            aw: None,
            w: None,
            b: false,
            early: false,
            r: None,
            last: LiteOut::default(),
            f,
        }
    }

    /// One `ui_clk`: the AXI4 slave inputs, the control port inputs and the PHY's response of the previous DFI cycle.
    pub fn cycle(&mut self, axi: &AxiIn, lite: &LiteIn, rsp: &PhyCycle) -> VersalOut {
        let before = *self.mc.out();
        // ECC events of the outputs visible before this edge (PG353: the block "monitors the output of the native interface")
        let rmw_phase = !before.rd_valid;
        if (before.ecc_single != 0 || before.ecc_multiple != 0) && !(rmw_phase && self.f == Fault::RmwErrorDropped) {
            let byte_addr = if self.f == Fault::CapAddrWords { before.ecc_err_addr } else { before.ecc_err_addr << 3 };
            let ev = |mask: u8, beat: Option<(u64, u8)>| {
                let (d, c) = beat.unwrap_or((0, 0));
                ErrEvent { addr: byte_addr, burst_mask: if self.f == Fault::CapMaskDropped { 0 } else { mask }, data: if self.f == Fault::CapDataZero { [0; 4] } else { [d as u32, (d >> 32) as u32, 0, 0] }, ecc: c as u16 }
            };
            if before.ecc_single != 0 {
                self.regs.correctable(ev(before.ecc_single, before.ecc_ce));
            }
            if before.ecc_multiple != 0 {
                self.regs.uncorrectable(ev(before.ecc_multiple, before.ecc_ue));
            }
        }
        let lite_out = self.lite_step(lite);

        // the AXI4 slave: burst types FIXED and the reserved 3 are executed as INCR (Table 32)
        let map = |b: u8| match (b, self.f) {
            (0, Fault::FixedKept) => 0,
            (3, Fault::ReservedAsFixed) => 0,
            (0 | 3, _) => 1,
            (b, _) => b,
        };
        let mut axi = *axi;
        axi.awburst = map(axi.awburst);
        axi.arburst = map(axi.arburst);
        self.ad.correct_en = self.regs.checking() || self.f == Fault::DecodeIgnoresOnOff;
        self.ad.ue_slverr = self.regs.checking();
        let mut nat = before;
        let clean = nat.ecc_single == 0 && nat.ecc_multiple == 0;
        match self.f {
            Fault::DataFlip if nat.rd_valid && clean => nat.rd_data[0] ^= 1,
            Fault::UeOkay => nat.ecc_multiple = 0,
            Fault::CeAsSlverr if nat.ecc_single != 0 => nat.ecc_multiple = nat.ecc_single,
            _ => {}
        }
        let (axi_out, app) = self.ad.step(&axi, &nat);

        // fault injection: the register file's FI_D / FI_ECC XOR into the next write; they clear once it has been applied
        self.mc.fi = self.regs.injection().map(|(d, e)| (d, e));
        let (app_out, ctl) = self.mc.cycle(&self.app_prev, rsp);
        if self.mc.fi_done {
            self.mc.fi_done = false;
            if self.f != Fault::FiRepeats {
                self.regs.injected();
            }
        }
        self.app_prev = app;
        VersalOut { axi: axi_out, lite: lite_out, irq: self.regs.interrupt(), ctl, app: app_out }
    }

    fn lite_step(&mut self, i: &LiteIn) -> LiteOut {
        let l = self.last;
        if i.wvalid && l.wready {
            self.w = Some(i.wdata);
        }
        if i.awvalid && l.awready {
            self.aw = Some(i.awaddr);
            if self.f == Fault::LiteWriteOnAw && self.w.is_none() {
                // fault: the write takes effect at the AW handshake with whatever W data is there (none: zero); the later W only completes it
                self.regs.write(i.awaddr, 0);
                self.early = true;
            }
        }
        if l.bvalid && i.bready {
            self.b = false;
        }
        if i.arvalid && l.arready {
            let v = self.regs.read(i.araddr);
            let resp = if v == DEAD && self.f == Fault::LiteSlverrReserved { 2 } else { 0 };
            self.r = Some((v, resp));
        }
        if l.rvalid && i.rready {
            self.r = None;
        }
        if let (Some(a), Some(d)) = (self.aw, self.w) {
            if !self.early {
                self.regs.write(a, d);
            }
            self.early = false;
            self.aw = None;
            self.w = None;
            self.b = true;
        }
        if self.f == Fault::LiteBDrops && l.bvalid {
            self.b = false;
        }
        let o = LiteOut {
            awready: self.aw.is_none() && !self.b,
            wready: self.w.is_none() && !self.b,
            bvalid: self.b,
            bresp: 0,
            arready: self.r.is_none(),
            rvalid: self.r.is_some(),
            rdata: self.r.map_or(0, |r| r.0),
            rresp: self.r.map_or(0, |r| r.1),
        };
        self.last = o;
        o
    }
}

/// The fault-in-force helper for callers that build the core several times.
pub fn fault_in_force() -> Fault {
    fault::current()
}
