// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The MIG-shaped DDR4 memory interface as Carcilator foreign modules (docs/ref/mig_ddr4_ports.md, docs/ref/dfi):
//!
//! * `MigMc` / `MigAxiMc`: the controller (crate `ddr4-mig`) behind the native application interface or the AXI4 slave,
//!   clocked by `ui_clk`, emitting DFI. Run-time plusargs: `+MIG_STRICT` (the first application-protocol violation is fatal),
//!   `+MIG_QUIET`.
//! * `DfiPhyF`: the DFI PHY (crate `ddr4-dfi`): DFI in, DRAM pins out, combinational and evaluated on every input change
//!   (events: `ck`, `ck90`, `ui_clk` edges). `+DDR4_PATH=fast` replaces the pin-level path with the DFI-level memory (no pins,
//!   no `ck`).
//! * `DfiMon`: the DFI protocol checker, clocked on the falling edge of the DFI clock.
//!
//! Every violation prints `DFI VIOLATION ...` / `MIG VIOLATION ...`; the last instance to finish prints the totals.

pub mod dfi_io;
pub mod agilex;
pub mod agilex_fi;
pub mod uref;
pub mod versal;
pub use agilex::AgxDdr4Mc;
pub use agilex_fi::AgxFiDdr4Mc;
pub use uref::UrefMc;
pub use versal::VersalMc;

use carcilator_rt::foreign::{Foreign, Init, Io};
use ddr4::{Density, Uninit, Width};
use ddr4_dfi::dfi::{CtlCycle, DfiCfg};
use ddr4_dfi::fastmem::DfiMem;
use ddr4_dfi::phy::{Bus, DfiPhy, Edge};
use ddr4_dfi::{DfiChecker, DramParams, PhyCycle};
use ddr4_mig::app::{AppChecker, AppIn, AppOut, WORD};
use ddr4_mig::axi::{AxiAdapter, AxiIn, AxiOut};
use ddr4_mig::{Controller, MigCfg};
use dfi_io::{Idx, bytes_x, has_x, read_ctl, read_rsp, set_bytes_x, word, write_ctl, write_rsp};
use std::sync::atomic::{AtomicU64, Ordering};

static MIG_VIOL: AtomicU64 = AtomicU64::new(0);
static DFI_VIOL: AtomicU64 = AtomicU64::new(0);
static LIVE: AtomicU64 = AtomicU64::new(0);
static MON_LIVE: AtomicU64 = AtomicU64::new(0);
const PRINT_LIMIT: u64 = 40;

fn pin(init: &Init<'_>, n: &str) -> usize {
    init.input_index(n).unwrap_or_else(|| panic!("{}: no input `{n}`", init.instance))
}
fn pout(init: &Init<'_>, n: &str) -> usize {
    init.output_index(n).unwrap_or_else(|| panic!("{}: no output `{n}`", init.instance))
}

/// The configuration every instance derives from the same parameters, so the controller and the PHY agree on the DFI timing.
fn configs(init: &Init<'_>) -> (MigCfg, DfiCfg) {
    let inst = init.instance;
    let width = match init.param_int("WIDTH").unwrap_or(8) {
        8 => Width::X8,
        16 => Width::X16,
        4 => Width::X4,
        w => panic!("{inst}: WIDTH {w}"),
    };
    let density = match init.param_int("DENSITY_GB").unwrap_or(4) {
        2 => Density::Gb2,
        4 => Density::Gb4,
        8 => Density::Gb8,
        16 => Density::Gb16,
        d => panic!("{inst}: DENSITY_GB {d}"),
    };
    let grade = init.param_str("GRADE").unwrap_or("DDR4-2666U").to_string();
    let tck = init.param_int("TCK_PS").unwrap_or(750) as u32;
    let lanes = init.param_int("LANES").unwrap_or(8) as usize;
    let ecc = init.param_int("ECC").unwrap_or(0) != 0;
    let dm = init.param_int("DM").unwrap_or(if ecc { 0 } else { 1 }) != 0;
    let p = DramParams::new(width, density, &grade, tck, dm).unwrap_or_else(|e| panic!("{inst}: {e}"));
    let ranks = init.param_int("RANKS").unwrap_or(1) as usize;
    let dfi = DfiCfg::new(4, lanes, p.wl(), p.rl()).with_ranks(ranks);
    let reset_ps = init.param_int("RESET_PS").unwrap_or(2_000_000) as u64;
    let cke_ps = init.param_int("CKE_PS").unwrap_or(2_000_000) as u64;
    let cfg = MigCfg {
        p,
        dfi,
        ecc,
        // (two clocks of margin: RESET_n and CKE change at different phases of the DFI cycle, a clock period that does not divide the wait
        // exactly (DDR4-2400: 833 ps) otherwise ends up a fraction of a clock short of the device's minimum)
        reset_clks: reset_ps.div_ceil(tck as u64) + 2,
        cke_clks: cke_ps.div_ceil(tck as u64) + 2,
        neg: init
            .plusarg("MIG_NEG=")
            .and_then(|s| s.parse().ok())
            .unwrap_or(init.param_int("NEG").unwrap_or(0) as u32),
        zq_every: init.param_int("ZQ_EVERY").unwrap_or(3) as u32,
    };
    (cfg, dfi)
}

struct AppPorts {
    en: usize,
    hi_pri: usize,
    cmd: usize,
    addr: usize,
    wren: usize,
    wend: usize,
    wdata: usize,
    wmask: usize,
    ref_req: usize,
    zq_req: usize,
    correct: usize,
}

struct AppOutPorts {
    rdy: usize,
    wdf_rdy: usize,
    rd_valid: usize,
    rd_end: usize,
    rd_data: usize,
    calib: usize,
    ref_ack: usize,
    zq_ack: usize,
    single: usize,
    multiple: usize,
    err_addr: usize,
}

fn set_app_out(io: &mut Io<'_>, o: &AppOutPorts, a: &AppOut) {
    io.set_output(o.rdy, a.rdy as u64);
    io.set_output(o.wdf_rdy, a.wdf_rdy as u64);
    io.set_output(o.rd_valid, a.rd_valid as u64);
    io.set_output(o.rd_end, a.rd_end as u64);
    set_bytes_x(io, o.rd_data, &a.rd_data, &a.rd_x);
    io.set_output(o.calib, a.calib_complete as u64);
    io.set_output(o.ref_ack, a.ref_ack as u64);
    io.set_output(o.zq_ack, a.zq_ack as u64);
    io.set_output(o.single, a.ecc_single as u64);
    io.set_output(o.multiple, a.ecc_multiple as u64);
    io.set_output(o.err_addr, a.ecc_err_addr);
}

fn report(io: &mut Io<'_>, inst: &str, printed: &mut u64, quiet: bool, strict: bool, vs: Vec<ddr4_mig::app::AppViolation>) {
    for v in vs {
        MIG_VIOL.fetch_add(1, Ordering::SeqCst);
        if !quiet && *printed < PRINT_LIMIT {
            *printed += 1;
            io.print(&format!("MIG VIOLATION [{inst}] {v}\n"));
        }
        if strict {
            io.fatal(&format!("MIG FATAL [{inst}] (+MIG_STRICT) {v}"));
        }
    }
}

fn summary() {
    println!("MIG VIOLATIONS: {}", MIG_VIOL.load(Ordering::SeqCst));
}

/// The controller behind the native application interface.
pub struct MigMc {
    cfg: MigCfg,
    mc: Controller,
    chk: AppChecker,
    a: AppPorts,
    o: AppOutPorts,
    rst: usize,
    ctl: Idx,
    rsp: Idx,
    name: String,
    quiet: bool,
    strict: bool,
    printed: u64,
    fault: Fault,
}

impl Foreign for MigMc {
    const CLOCKED: bool = true;

    fn new(init: &Init<'_>) -> Self {
        let (cfg, _) = configs(init);
        let cfg_ecc = cfg.ecc;
        LIVE.fetch_add(1, Ordering::SeqCst);
        MigMc {
            fault: Fault::new(init),
            mc: Controller::new(cfg.clone()),
            cfg,
            chk: AppChecker::new(cfg_ecc),
            a: AppPorts {
                en: pin(init, "app_en"),
                hi_pri: pin(init, "app_hi_pri"),
                cmd: pin(init, "app_cmd"),
                addr: pin(init, "app_addr"),
                wren: pin(init, "app_wdf_wren"),
                wend: pin(init, "app_wdf_end"),
                wdata: pin(init, "app_wdf_data"),
                wmask: pin(init, "app_wdf_mask"),
                ref_req: pin(init, "app_ref_req"),
                zq_req: pin(init, "app_zq_req"),
                correct: pin(init, "app_correct_en"),
            },
            o: AppOutPorts {
                rdy: pout(init, "app_rdy"),
                wdf_rdy: pout(init, "app_wdf_rdy"),
                rd_valid: pout(init, "app_rd_data_valid"),
                rd_end: pout(init, "app_rd_data_end"),
                rd_data: pout(init, "app_rd_data"),
                calib: pout(init, "init_calib_complete"),
                ref_ack: pout(init, "app_ref_ack"),
                zq_ack: pout(init, "app_zq_ack"),
                single: pout(init, "ecc_single"),
                multiple: pout(init, "ecc_multiple"),
                err_addr: pout(init, "ecc_err_addr"),
            },
            rst: pin(init, "sys_rst"),
            ctl: Idx::outputs(init, true),
            rsp: Idx::inputs(init, false),
            name: init.instance.to_string(),
            quiet: init.test_plusarg("MIG_QUIET"),
            strict: init.test_plusarg("MIG_STRICT"),
            printed: 0,
        }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        set_app_out(io, &self.o, &AppOut::default());
        write_ctl(io, &self.ctl, &CtlCycle::idle(false, false));
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        if word(io, self.rst, 1) == 1 {
            self.mc = Controller::new(self.cfg.clone());
            self.chk = AppChecker::new(self.cfg.ecc);
            self.reset(io);
            return;
        }
        // D4: an unknown on a control input is a reported error (MIG-X-1); the request is then not issued (never read as 0)
        let en_x = has_x(io, self.a.en);
        let en = !en_x && word(io, self.a.en, 1) == 1;
        let wr_x = has_x(io, self.a.wren) || has_x(io, self.a.wend);
        let wren = !wr_x && word(io, self.a.wren, 1) == 1;
        let ctl_x = en_x || wr_x || (en && (has_x(io, self.a.cmd) || has_x(io, self.a.addr)));
        let (wd, wx) = bytes_x(io, self.a.wdata, WORD);
        let (wd, wx): ([u8; WORD], [u8; WORD]) = (wd.try_into().unwrap(), wx.try_into().unwrap());
        let app = AppIn {
            x_ctrl: ctl_x,
            x_axi: false,
            en: en && !has_x(io, self.a.cmd) && !has_x(io, self.a.addr),
            cmd: word(io, self.a.cmd, 3) as u8,
            addr: word(io, self.a.addr, 32),
            hi_pri: word(io, self.a.hi_pri, 1) == 1,
            wdf_wren: wren,
            wdf_end: !wr_x && word(io, self.a.wend, 1) == 1,
            wdf_data: wd,
            wdf_x: wx,
            wdf_mask: word(io, self.a.wmask, 64),
            ref_req: word(io, self.a.ref_req, 1) == 1,
            zq_req: word(io, self.a.zq_req, 1) == 1,
            correct_en: word(io, self.a.correct, 1) == 1,
        };
        let rsp = read_rsp(io, &self.rsp);
        let vs = self.chk.check(&app, self.mc.out());
        report(io, &self.name, &mut self.printed, self.quiet, self.strict, vs);
        let (out, mut ctl) = self.mc.cycle(&app, &rsp);
        self.fault.apply(&mut ctl);
        set_app_out(io, &self.o, &out);
        write_ctl(io, &self.ctl, &ctl);
    }
}

impl Drop for MigMc {
    fn drop(&mut self) {
        if LIVE.fetch_sub(1, Ordering::SeqCst) == 1 {
            let s = self.mc.stats;
            println!(
                "MIG STATS [{}]: reads {} writes {} activates {} refreshes {} zqcs {} ecc corrected {} uncorrectable {}",
                self.name, s.reads, s.writes, s.activates, s.refreshes, s.zqcs, s.ecc_corrected, s.ecc_uncorrectable
            );
            summary();
        }
    }
}

struct AxiPorts {
    awvalid: usize,
    awid: usize,
    awaddr: usize,
    awlen: usize,
    awsize: usize,
    awburst: usize,
    wvalid: usize,
    wdata: usize,
    wstrb: usize,
    wlast: usize,
    bready: usize,
    arvalid: usize,
    arid: usize,
    araddr: usize,
    arlen: usize,
    arsize: usize,
    arburst: usize,
    rready: usize,
}

struct AxiOutPorts {
    awready: usize,
    wready: usize,
    bvalid: usize,
    bid: usize,
    bresp: usize,
    arready: usize,
    rvalid: usize,
    rid: usize,
    rdata: usize,
    rresp: usize,
    rlast: usize,
    calib: usize,
}

/// The controller behind the AXI4 slave interface (and the AXI4-Lite control stub).
pub struct MigAxiMc {
    cfg: MigCfg,
    mc: Controller,
    ad: AxiAdapter,
    app_prev: AppIn,
    chk: AppChecker,
    a: AxiPorts,
    o: AxiOutPorts,
    rst: usize,
    ctl: Idx,
    rsp: Idx,
    name: String,
    quiet: bool,
    printed: u64,
    fault: Fault,
}

fn set_axi_out(io: &mut Io<'_>, o: &AxiOutPorts, x: &AxiOut, calib: bool) {
    io.set_output(o.awready, x.awready as u64);
    io.set_output(o.wready, x.wready as u64);
    io.set_output(o.bvalid, x.bvalid as u64);
    io.set_output(o.bid, x.bid as u64);
    io.set_output(o.bresp, x.bresp as u64);
    io.set_output(o.arready, x.arready as u64);
    io.set_output(o.rvalid, x.rvalid as u64);
    io.set_output(o.rid, x.rid as u64);
    set_bytes_x(io, o.rdata, &x.rdata, &x.rdata_x);
    io.set_output(o.rresp, x.rresp as u64);
    io.set_output(o.rlast, x.rlast as u64);
    io.set_output(o.calib, calib as u64);
}

impl Foreign for MigAxiMc {
    const CLOCKED: bool = true;

    fn new(init: &Init<'_>) -> Self {
        let (cfg, _) = configs(init);
        let cfg_ecc = cfg.ecc;
        LIVE.fetch_add(1, Ordering::SeqCst);
        MigAxiMc {
            fault: Fault::new(init),
            mc: Controller::new(cfg.clone()),
            cfg,
            ad: AxiAdapter::new(cfg_ecc),
            app_prev: AppIn::default(),
            chk: AppChecker::new(cfg_ecc),
            a: AxiPorts {
                awvalid: pin(init, "s_axi_awvalid"),
                awid: pin(init, "s_axi_awid"),
                awaddr: pin(init, "s_axi_awaddr"),
                awlen: pin(init, "s_axi_awlen"),
                awsize: pin(init, "s_axi_awsize"),
                awburst: pin(init, "s_axi_awburst"),
                wvalid: pin(init, "s_axi_wvalid"),
                wdata: pin(init, "s_axi_wdata"),
                wstrb: pin(init, "s_axi_wstrb"),
                wlast: pin(init, "s_axi_wlast"),
                bready: pin(init, "s_axi_bready"),
                arvalid: pin(init, "s_axi_arvalid"),
                arid: pin(init, "s_axi_arid"),
                araddr: pin(init, "s_axi_araddr"),
                arlen: pin(init, "s_axi_arlen"),
                arsize: pin(init, "s_axi_arsize"),
                arburst: pin(init, "s_axi_arburst"),
                rready: pin(init, "s_axi_rready"),
            },
            o: AxiOutPorts {
                awready: pout(init, "s_axi_awready"),
                wready: pout(init, "s_axi_wready"),
                bvalid: pout(init, "s_axi_bvalid"),
                bid: pout(init, "s_axi_bid"),
                bresp: pout(init, "s_axi_bresp"),
                arready: pout(init, "s_axi_arready"),
                rvalid: pout(init, "s_axi_rvalid"),
                rid: pout(init, "s_axi_rid"),
                rdata: pout(init, "s_axi_rdata"),
                rresp: pout(init, "s_axi_rresp"),
                rlast: pout(init, "s_axi_rlast"),
                calib: pout(init, "init_calib_complete"),
            },
            rst: pin(init, "sys_rst"),
            ctl: Idx::outputs(init, true),
            rsp: Idx::inputs(init, false),
            name: init.instance.to_string(),
            quiet: init.test_plusarg("MIG_QUIET"),
            printed: 0,
        }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        set_axi_out(io, &self.o, &AxiOut::default(), false);
        write_ctl(io, &self.ctl, &CtlCycle::idle(false, false));
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        if word(io, self.rst, 1) == 1 {
            self.mc = Controller::new(self.cfg.clone());
            self.ad = AxiAdapter::new(self.cfg.ecc);
            self.app_prev = AppIn::default();
            self.reset(io);
            return;
        }
        let a = &self.a;
        // D4: an unknown bit on a valid / ready (or on the fields of a channel whose valid is set) is reported as MIG-X-2 and
        // the channel is treated as idle for the cycle; it is never read as 0. Unknown write data bits are carried.
        let flag = |p: usize| has_x(io, p);
        let (aw_vx, w_vx, ar_vx) = (flag(a.awvalid), flag(a.wvalid), flag(a.arvalid));
        let (b_rx, r_rx) = (flag(a.bready), flag(a.rready));
        let aw_v = !aw_vx && word(io, a.awvalid, 1) == 1;
        let w_v = !w_vx && word(io, a.wvalid, 1) == 1;
        let ar_v = !ar_vx && word(io, a.arvalid, 1) == 1;
        let aw_fx = aw_v && [a.awid, a.awaddr, a.awlen, a.awsize, a.awburst].into_iter().any(flag);
        let w_fx = w_v && (flag(a.wstrb) || flag(a.wlast));
        let ar_fx = ar_v && [a.arid, a.araddr, a.arlen, a.arsize, a.arburst].into_iter().any(flag);
        let x_ctrl = aw_vx || w_vx || ar_vx || b_rx || r_rx || aw_fx || w_fx || ar_fx;
        let (wd, wx) = bytes_x(io, a.wdata, WORD);
        let axi = AxiIn {
            awvalid: aw_v && !aw_fx,
            awid: word(io, a.awid, 4) as u32,
            awaddr: word(io, a.awaddr, 32),
            awlen: word(io, a.awlen, 8) as u8,
            awsize: word(io, a.awsize, 3) as u8,
            awburst: word(io, a.awburst, 2) as u8,
            wvalid: w_v && !w_fx,
            wdata: wd.try_into().unwrap(),
            wdata_x: wx.try_into().unwrap(),
            wstrb: word(io, a.wstrb, 64),
            wlast: word(io, a.wlast, 1) == 1,
            bready: !b_rx && word(io, a.bready, 1) == 1,
            arvalid: ar_v && !ar_fx,
            arid: word(io, a.arid, 4) as u32,
            araddr: word(io, a.araddr, 32),
            arlen: word(io, a.arlen, 8) as u8,
            arsize: word(io, a.arsize, 3) as u8,
            arburst: word(io, a.arburst, 2) as u8,
            rready: !r_rx && word(io, a.rready, 1) == 1,
            x_ctrl,
        };
        let rsp = read_rsp(io, &self.rsp);
        let before = *self.mc.out();
        let (xo, app) = self.ad.step(&axi, &before);
        // the adapter drives the native interface correctly by construction; the checker guards that
        let vs = self.chk.check(&self.app_prev, &before);
        report(io, &self.name, &mut self.printed, self.quiet, false, vs);
        let (out, mut ctl) = self.mc.cycle(&self.app_prev, &rsp);
        self.fault.apply(&mut ctl);
        self.app_prev = app;
        set_axi_out(io, &self.o, &xo, out.calib_complete);
        write_ctl(io, &self.ctl, &ctl);
    }
}

impl Drop for MigAxiMc {
    fn drop(&mut self) {
        if LIVE.fetch_sub(1, Ordering::SeqCst) == 1 {
            let s = self.mc.stats;
            println!(
                "MIG STATS [{}]: reads {} writes {} activates {} refreshes {} zqcs {} ecc corrected {} uncorrectable {}",
                self.name, s.reads, s.writes, s.activates, s.refreshes, s.zqcs, s.ecc_corrected, s.ecc_uncorrectable
            );
            summary();
        }
    }
}

enum Back {
    Pins(Box<DfiPhy>),
    Fast(Box<DfiMem>),
}

struct PinOutPorts {
    ck: usize,
    reset_n: usize,
    cke: usize,
    cs_n: usize,
    act_n: usize,
    a: usize,
    bg: usize,
    ba: usize,
    odt: usize,
    dq: usize,
    dq_oe: usize,
    dm: usize,
    dqs: usize,
    dqs_oe: usize,
    /// The per bit write path: the early waveform, the flag that the per bit delays are in use, the delays (16 bits per (lane, bit): DQ0..7 and
    /// DM_n of lane l at (l * 9 + b)) and the read data delays (l * 8 + b), picoseconds.
    dq_e: usize,
    dq_oe_e: usize,
    dm_e: usize,
    bit_wr: usize,
    wr_dly: usize,
    rd_dly: usize,
}

/// The DFI PHY (pin-level) or, with `+DDR4_PATH=fast`, the DFI-level memory.
pub struct DfiPhyF {
    back: Back,
    lanes: usize,
    ranks: usize,
    ck: usize,
    ck90: usize,
    ui: usize,
    dq_in: usize,
    ctl: Idx,
    rsp_out: Idx,
    o: PinOutPorts,
    prev: (bool, bool, bool),
    rsp: PhyCycle,
    started: bool,
}

impl Foreign for DfiPhyF {
    const CLOCKED: bool = false;

    fn new(init: &Init<'_>) -> Self {
        let (mcfg, dfi) = configs(init);
        let mut train = mcfg.p.train_cfg(dfi.ranks);
        // +DDR4_NOBIT: the lane level stages only (write leveling, read gate, read centring): the negative run of the per bit training
        train.bit_stages = !init.test_plusarg("DDR4_NOBIT");
        let fast = init.plusarg("DDR4_PATH=") == Some("fast");
        let uninit = match init.plusarg("DDR4_UNINIT=") {
            Some("x") | Some("X") => Uninit::X,
            Some("zero") | Some("0") => Uninit::Zero,
            Some(h) => Uninit::Pattern(u16::from_str_radix(h.trim_start_matches("0x"), 16).unwrap_or(0)),
            // as the device model: never-written cells read X
            None => Uninit::X,
        };
        DfiPhyF {
            back: if fast { Back::Fast(Box::new(DfiMem::new(dfi, uninit))) } else { Back::Pins(Box::new(DfiPhy::with_training(dfi, train))) },
            lanes: dfi.lanes,
            ranks: dfi.ranks,
            ck: pin(init, "ck"),
            ck90: pin(init, "ck90"),
            ui: pin(init, "ui_clk"),
            dq_in: pin(init, "dq_i"),
            ctl: Idx::inputs(init, true),
            rsp_out: Idx::outputs(init, false),
            o: PinOutPorts {
                ck: pout(init, "ck_o"),
                reset_n: pout(init, "reset_n_o"),
                cke: pout(init, "cke_o"),
                cs_n: pout(init, "cs_n_o"),
                act_n: pout(init, "act_n_o"),
                a: pout(init, "a_o"),
                bg: pout(init, "bg_o"),
                ba: pout(init, "ba_o"),
                odt: pout(init, "odt_o"),
                dq: pout(init, "dq_o"),
                dq_oe: pout(init, "dq_oe"),
                dm: pout(init, "dm_o"),
                dqs: pout(init, "dqs_o"),
                dqs_oe: pout(init, "dqs_oe"),
                dq_e: pout(init, "dq_e_o"),
                dq_oe_e: pout(init, "dq_oe_e"),
                dm_e: pout(init, "dm_e_o"),
                bit_wr: pout(init, "bit_wr_o"),
                wr_dly: pout(init, "wr_dly_o"),
                rd_dly: pout(init, "rd_dly_o"),
            },
            prev: (false, false, false),
            rsp: PhyCycle::default(),
            started: false,
        }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        self.drive_pins(io, None);
        write_rsp(io, &self.rsp_out, &PhyCycle::default());
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        let ck = word(io, self.ck, 1) == 1;
        let ck90 = word(io, self.ck90, 1) == 1;
        let ui = word(io, self.ui, 1) == 1;
        let (pck, pck90, pui) = self.prev;
        let first = !self.started;
        self.started = true;
        // the DQ net as seen by the PHY (four-state)
        let mut bus = Bus::default();
        {
            let b = io.input(self.dq_in);
            let (v, u) = (b.val_plane(), b.unk_plane());
            for l in 0..self.lanes {
                let (w, s) = ((8 * l) / 64, (8 * l) % 64);
                let vv = (v.get(w).copied().unwrap_or(0) >> s) as u8;
                let uu = (u.get(w).copied().unwrap_or(0) >> s) as u8;
                bus.dq[l] = vv & !uu;
                bus.dq_x[l] = uu;
            }
        }
        let rising = |now: bool, was: bool| now && !was && !first;
        let falling = |now: bool, was: bool| !now && was && !first;
        match &mut self.back {
            Back::Pins(phy) => {
                if rising(ck, pck) {
                    phy.edge(Edge::Rise, &bus);
                }
                if rising(ui, pui) {
                    self.rsp = phy.cycle_begin();
                }
                if rising(ck90, pck90) {
                    phy.edge(Edge::Q1, &bus);
                }
                if falling(ck, pck) {
                    phy.edge(Edge::Fall, &bus);
                }
                if falling(ui, pui) {
                    phy.latch(&read_ctl(io, &self.ctl));
                }
                if falling(ck90, pck90) {
                    phy.edge(Edge::Q3, &bus);
                }
            }
            Back::Fast(mem) => {
                if rising(ui, pui) {
                    self.rsp = mem.cycle_begin();
                }
                if falling(ui, pui) {
                    mem.latch(&read_ctl(io, &self.ctl));
                }
            }
        }
        self.prev = (ck, ck90, ui);
        // the calibration engine's results (the trained delays) and its failure (a named reason: the run ends, it does not hang)
        if let Back::Pins(phy) = &mut self.back
            && let Some(t) = phy.trainer_mut()
        {
            for l in t.take_log() {
                io.print(&format!("{l}\n"));
            }
            if t.failed() {
                io.fatal("DDR4 CAL: calibration failed (see the reason above); init_calib_complete stays low");
            }
        }
        let d = match &self.back {
            Back::Pins(phy) => Some(phy.pins()),
            Back::Fast(_) => None,
        };
        self.drive_pins(io, d);
        write_rsp(io, &self.rsp_out, &self.rsp);
    }
}

impl DfiPhyF {
    fn drive_pins(&self, io: &mut Io<'_>, d: Option<ddr4_dfi::PinDrive>) {
        let o = &self.o;
        match d {
            Some(d) => {
                io.set_output(o.ck, d.ck as u64);
                io.set_output(o.reset_n, d.cmd.reset_n as u64);
                io.set_output(o.cke, if d.cmd.cke { (1u64 << self.ranks) - 1 } else { 0 });
                io.set_output(o.cs_n, !(d.cmd.cs as u64) & ((1u64 << self.ranks) - 1));
                io.set_output(o.act_n, d.cmd.act_n as u64);
                io.set_output(o.a, d.cmd.address as u64 & 0x3ffff);
                io.set_output(o.bg, d.cmd.bg as u64 & 3);
                io.set_output(o.ba, d.cmd.ba as u64 & 3);
                io.set_output(o.odt, d.cmd.odt as u64);
                let mut v = [0u64; 2];
                let mut u = [0u64; 2];
                let mut dm = 0u64;
                for l in 0..9 {
                    v[(8 * l) / 64] |= (d.dq.dq[l] as u64) << ((8 * l) % 64);
                    u[(8 * l) / 64] |= (d.dq.dq_x[l] as u64) << ((8 * l) % 64);
                    dm |= (d.dm_n[l] as u64) << l;
                }
                io.set_output_planes(o.dq, &v, &u);
                let lanes_of = |a: &[bool]| a.iter().enumerate().fold(0u64, |m, (l, b)| m | ((*b as u64) << l));
                io.set_output(o.dq_oe, lanes_of(&d.dq_oe));
                io.set_output(o.dm, dm);
                io.set_output(o.dqs, lanes_of(&d.dqs));
                io.set_output(o.dqs_oe, lanes_of(&d.dqs_oe));
                // the per bit write waveform and delays
                let mut ev = [0u64; 2];
                let mut eu = [0u64; 2];
                let mut dme = 0u64;
                for l in 0..9 {
                    ev[(8 * l) / 64] |= (d.dq_e.dq[l] as u64) << ((8 * l) % 64);
                    eu[(8 * l) / 64] |= (d.dq_e.dq_x[l] as u64) << ((8 * l) % 64);
                    dme |= (d.dm_n_e[l] as u64) << l;
                }
                io.set_output_planes(o.dq_e, &ev, &eu);
                io.set_output(o.dq_oe_e, lanes_of(&d.dq_oe_e));
                io.set_output(o.dm_e, dme);
                io.set_output(o.bit_wr, d.bit_wr as u64);
                let mut wd = [0u64; 21];
                let mut rdw = [0u64; 18];
                for l in 0..9 {
                    for b in 0..9 {
                        let k = (l * 9 + b) * 16;
                        wd[k / 64] |= (d.wr_dly_ps[l][b] as u64) << (k % 64);
                    }
                    for b in 0..8 {
                        let k = (l * 8 + b) * 16;
                        rdw[k / 64] |= (d.rd_dly_ps[l][b] as u64) << (k % 64);
                    }
                }
                io.set_output_planes(o.wr_dly, &wd, &[0u64; 21]);
                io.set_output_planes(o.rd_dly, &rdw, &[0u64; 18]);
            }
            None => {
                // power-on / fast path: the pins are idle (RESET_n low, CKE low), nothing driven on the data bus
                io.set_output(o.ck, 0);
                io.set_output(o.reset_n, 0);
                io.set_output(o.cke, 0);
                io.set_output(o.cs_n, (1u64 << self.ranks) - 1);
                io.set_output(o.act_n, 1);
                io.set_output(o.a, 0x1c000);
                io.set_output(o.bg, 0);
                io.set_output(o.ba, 0);
                io.set_output(o.odt, 0);
                io.set_output_planes(o.dq, &[0, 0], &[0, 0]);
                io.set_output(o.dq_oe, 0);
                io.set_output(o.dm, 0x1ff);
                io.set_output(o.dqs, 0);
                io.set_output(o.dqs_oe, 0);
                io.set_output_planes(o.dq_e, &[0, 0], &[0, 0]);
                io.set_output(o.dq_oe_e, 0);
                io.set_output(o.dm_e, 0x1ff);
                io.set_output(o.bit_wr, 0);
                io.set_output_planes(o.wr_dly, &[0u64; 21], &[0u64; 21]);
                io.set_output_planes(o.rd_dly, &[0u64; 18], &[0u64; 18]);
            }
        }
    }
}

/// The DFI protocol checker as a monitor on the DFI bundle (clocked on the falling edge of the DFI clock: both directions are
/// stable then).
pub struct DfiMon {
    chk: DfiChecker,
    ctl: Idx,
    rsp: Idx,
    name: String,
    quiet: bool,
    printed: u64,
    total: u64,
    cycles: u64,
    cmds: u64,
    wr_en: u64,
    rd_en: u64,
    rd_valid: u64,
}

impl Foreign for DfiMon {
    const CLOCKED: bool = true;

    fn new(init: &Init<'_>) -> Self {
        let (_, dfi) = configs(init);
        MON_LIVE.fetch_add(1, Ordering::SeqCst);
        DfiMon {
            chk: DfiChecker::new(dfi),
            ctl: Idx::inputs(init, true),
            rsp: Idx::inputs(init, false),
            name: init.instance.to_string(),
            quiet: init.test_plusarg("DFI_QUIET"),
            printed: 0,
            total: 0,
            cycles: 0,
            cmds: 0,
            wr_en: 0,
            rd_en: 0,
            rd_valid: 0,
        }
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        let c = read_ctl(io, &self.ctl);
        let r = read_rsp(io, &self.rsp);
        self.cycles += 1;
        for p in 0..4 {
            self.cmds += (!matches!(c.ph[p].cmd.decode(), ddr4_dfi::DramCmd::Des)) as u64;
            self.wr_en += c.ph[p].wrdata_en as u64;
            self.rd_en += c.ph[p].rddata_en as u64;
            self.rd_valid += r.ph[p].rddata_valid as u64;
        }
        for v in self.chk.check(&c, &r) {
            self.total += 1;
            DFI_VIOL.fetch_add(1, Ordering::SeqCst);
            if !self.quiet && self.printed < PRINT_LIMIT {
                self.printed += 1;
                io.print(&format!("DFI VIOLATION [{}] {v}\n", self.name));
            }
        }
    }
}

impl Drop for DfiMon {
    fn drop(&mut self) {
        println!(
            "DFI STATS [{}]: {} cycles, {} commands, {} wrdata_en phases, {} rddata_en phases, {} rddata_valid phases",
            self.name, self.cycles, self.cmds, self.wr_en, self.rd_en, self.rd_valid
        );
        if MON_LIVE.fetch_sub(1, Ordering::SeqCst) == 1 {
            println!("DFI VIOLATIONS: {}", DFI_VIOL.load(Ordering::SeqCst));
        }
    }
}

/// `+MIG_DFI_FAULT=<n>` makes the controller break the DFI protocol on purpose (the monitor must name the rule):
/// 1 delays every write data enable (and its data) by one memory clock (DFI-WR-1), 2 drops the last clock of every read data
/// enable (DFI-RD-3).
struct Fault {
    kind: u32,
    carry: Option<ddr4_dfi::PhaseCtl>,
    run: u32,
}

impl Fault {
    fn new(init: &Init<'_>) -> Fault {
        Fault {
            kind: init.plusarg("MIG_DFI_FAULT=").and_then(|s| s.parse().ok()).unwrap_or(0),
            carry: None,
            run: 0,
        }
    }

    fn apply(&mut self, c: &mut CtlCycle) {
        match self.kind {
            1 => {
                let mut prev = self.carry.take();
                for p in 0..4 {
                    let cur = c.ph[p];
                    let had = prev.take();
                    let (en, cs, data, mask) = match had {
                        Some(h) if h.wrdata_en => (true, h.wrdata_cs, h.wrdata, h.wrdata_mask),
                        _ => (false, 0, cur.wrdata, 0),
                    };
                    c.ph[p].wrdata_en = en;
                    c.ph[p].wrdata_cs = cs;
                    c.ph[p].wrdata = data;
                    c.ph[p].wrdata_mask = mask;
                    prev = Some(cur);
                }
                self.carry = prev;
            }
            2 => {
                for p in 0..4 {
                    if c.ph[p].rddata_en {
                        self.run += 1;
                        if self.run == 4 {
                            c.ph[p].rddata_en = false;
                            self.run = 0;
                        }
                    } else {
                        self.run = 0;
                    }
                }
            }
            _ => {}
        }
    }
}
