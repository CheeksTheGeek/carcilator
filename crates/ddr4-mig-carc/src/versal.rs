// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The Versal Soft DDR4 shell (PG353) as a Carcilator foreign module: the AXI4 slave (FIXED mapped to INCR), the AXI4-Lite ECC control port and the
//! `interrupt` output around the controller (crate `versal-ddr4`), with the port monitor on the pins.
//! Plusargs: `+V4_FAULT=<n>` (a model fault, `versal_ddr4::fault::Fault::ALL`, for the fault isolation runs), `+V4_SETTLE=<cycles>` (register compare settle time,
//! default 300), `+V4_QUIET`. Prints `V4: VIOLATION <id> ...` per violation and `V4: PASS` / `V4: FAIL` with the counts at the end.

use super::*;
use versal_ddr4::chk::{Monitor, Snap};
use versal_ddr4::{LiteIn, LiteOut, VersalCfg, VersalCore, fault};

static V4_VIOL: AtomicU64 = AtomicU64::new(0);
static V4_COMPARES: AtomicU64 = AtomicU64::new(0);
static V4_SKIPPED: AtomicU64 = AtomicU64::new(0);
static V4_LIVE: AtomicU64 = AtomicU64::new(0);

struct LitePorts {
    awvalid: usize,
    awaddr: usize,
    wvalid: usize,
    wdata: usize,
    bready: usize,
    arvalid: usize,
    araddr: usize,
    rready: usize,
}

struct LiteOutPorts {
    awready: usize,
    wready: usize,
    bvalid: usize,
    bresp: usize,
    arready: usize,
    rvalid: usize,
    rdata: usize,
    rresp: usize,
    irq: usize,
}

pub struct VersalMc {
    cfg: MigCfg,
    vcfg: VersalCfg,
    core: VersalCore,
    mon: Monitor,
    settle: u64,
    a: AxiPorts,
    o: AxiOutPorts,
    l: LitePorts,
    lo: LiteOutPorts,
    rst: usize,
    ctl: Idx,
    rsp: Idx,
    name: String,
    quiet: bool,
    printed: u64,
    last_axo: AxiOut,
    last_lite: LiteOut,
    last_irq: bool,
    reported: usize,
}

fn set_lite_out(io: &mut Io<'_>, o: &LiteOutPorts, x: &LiteOut, irq: bool) {
    io.set_output(o.awready, x.awready as u64);
    io.set_output(o.wready, x.wready as u64);
    io.set_output(o.bvalid, x.bvalid as u64);
    io.set_output(o.bresp, x.bresp as u64);
    io.set_output(o.arready, x.arready as u64);
    io.set_output(o.rvalid, x.rvalid as u64);
    io.set_output(o.rdata, x.rdata as u64);
    io.set_output(o.rresp, x.rresp as u64);
    io.set_output(o.irq, irq as u64);
}

impl Foreign for VersalMc {
    const CLOCKED: bool = true;

    fn new(init: &Init<'_>) -> Self {
        let (cfg, _) = configs(init);
        if let Some(n) = init.plusarg("V4_FAULT=").and_then(|s| s.parse::<usize>().ok()) {
            fault::set(fault::from_index(n));
        }
        let vcfg = VersalCfg { onoff_reset: init.param_int("ONOFF_RESET").unwrap_or(1) != 0, ecc_test: init.param_int("ECC_TEST").unwrap_or(1) != 0 };
        let settle = init.plusarg("V4_SETTLE=").and_then(|s| s.parse().ok()).unwrap_or(300);
        LIVE.fetch_add(1, Ordering::SeqCst);
        V4_LIVE.fetch_add(1, Ordering::SeqCst);
        VersalMc {
            core: VersalCore::new(cfg.clone(), vcfg),
            mon: Monitor::new(vcfg.onoff_reset, vcfg.ecc_test, settle),
            settle,
            cfg,
            vcfg,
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
            l: LitePorts {
                awvalid: pin(init, "s_axi_ctrl_awvalid"),
                awaddr: pin(init, "s_axi_ctrl_awaddr"),
                wvalid: pin(init, "s_axi_ctrl_wvalid"),
                wdata: pin(init, "s_axi_ctrl_wdata"),
                bready: pin(init, "s_axi_ctrl_bready"),
                arvalid: pin(init, "s_axi_ctrl_arvalid"),
                araddr: pin(init, "s_axi_ctrl_araddr"),
                rready: pin(init, "s_axi_ctrl_rready"),
            },
            lo: LiteOutPorts {
                awready: pout(init, "s_axi_ctrl_awready"),
                wready: pout(init, "s_axi_ctrl_wready"),
                bvalid: pout(init, "s_axi_ctrl_bvalid"),
                bresp: pout(init, "s_axi_ctrl_bresp"),
                arready: pout(init, "s_axi_ctrl_arready"),
                rvalid: pout(init, "s_axi_ctrl_rvalid"),
                rdata: pout(init, "s_axi_ctrl_rdata"),
                rresp: pout(init, "s_axi_ctrl_rresp"),
                irq: pout(init, "interrupt"),
            },
            rst: pin(init, "sys_rst"),
            ctl: Idx::outputs(init, true),
            rsp: Idx::inputs(init, false),
            name: init.instance.to_string(),
            quiet: init.test_plusarg("V4_QUIET"),
            printed: 0,
            last_axo: AxiOut::default(),
            last_lite: LiteOut::default(),
            last_irq: false,
            reported: 0,
        }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        set_axi_out(io, &self.o, &AxiOut::default(), false);
        set_lite_out(io, &self.lo, &LiteOut::default(), false);
        write_ctl(io, &self.ctl, &CtlCycle::idle(false, false));
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        if word(io, self.rst, 1) == 1 {
            self.core = VersalCore::new(self.cfg.clone(), self.vcfg);
            self.last_axo = AxiOut::default();
            self.last_lite = LiteOut::default();
            self.last_irq = false;
            self.reset(io);
            return;
        }
        let a = &self.a;
        let flag = |p: usize| has_x(io, p);
        // an unknown bit on a valid / ready, or on the fields of a channel whose valid is set, is treated as an idle channel (never read as 0)
        let (aw_vx, w_vx, ar_vx) = (flag(a.awvalid), flag(a.wvalid), flag(a.arvalid));
        let (b_rx, r_rx) = (flag(a.bready), flag(a.rready));
        let aw_v = !aw_vx && word(io, a.awvalid, 1) == 1;
        let w_v = !w_vx && word(io, a.wvalid, 1) == 1;
        let ar_v = !ar_vx && word(io, a.arvalid, 1) == 1;
        let aw_fx = aw_v && [a.awid, a.awaddr, a.awlen, a.awsize, a.awburst].into_iter().any(flag);
        let w_fx = w_v && (flag(a.wstrb) || flag(a.wlast));
        let ar_fx = ar_v && [a.arid, a.araddr, a.arlen, a.arsize, a.arburst].into_iter().any(flag);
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
            x_ctrl: false,
        };
        let l = &self.l;
        let lx = |p: usize| has_x(io, p);
        let lite = LiteIn {
            awvalid: !lx(l.awvalid) && word(io, l.awvalid, 1) == 1 && !lx(l.awaddr),
            awaddr: word(io, l.awaddr, 32) as u32,
            wvalid: !lx(l.wvalid) && word(io, l.wvalid, 1) == 1 && !lx(l.wdata),
            wdata: word(io, l.wdata, 32) as u32,
            bready: !lx(l.bready) && word(io, l.bready, 1) == 1,
            arvalid: !lx(l.arvalid) && word(io, l.arvalid, 1) == 1 && !lx(l.araddr),
            araddr: word(io, l.araddr, 32) as u32,
            rready: !lx(l.rready) && word(io, l.rready, 1) == 1,
        };
        let rsp = read_rsp(io, &self.rsp);
        self.mon.step(&Snap { axi, axo: self.last_axo, lite, lout: self.last_lite, irq: self.last_irq });
        while self.reported < self.mon.violations.len() {
            let v = &self.mon.violations[self.reported];
            self.reported += 1;
            V4_VIOL.fetch_add(1, Ordering::SeqCst);
            if !self.quiet && self.printed < PRINT_LIMIT {
                self.printed += 1;
                io.print(&format!("V4: VIOLATION {} [{}] cycle {}: {}\n", v.id, self.name, v.cycle, v.what));
            }
        }
        let out = self.core.cycle(&axi, &lite, &rsp);
        self.last_axo = out.axi;
        self.last_lite = out.lite;
        self.last_irq = out.irq;
        set_axi_out(io, &self.o, &out.axi, out.app.calib_complete);
        set_lite_out(io, &self.lo, &out.lite, out.irq);
        write_ctl(io, &self.ctl, &out.ctl);
    }
}

impl Drop for VersalMc {
    fn drop(&mut self) {
        V4_COMPARES.fetch_add(self.mon.compares, Ordering::SeqCst);
        V4_SKIPPED.fetch_add(self.mon.skipped, Ordering::SeqCst);
        if V4_LIVE.fetch_sub(1, Ordering::SeqCst) == 1 {
            let n = V4_VIOL.load(Ordering::SeqCst);
            let s = self.core.mc.stats;
            println!("V4 STATS [{}]: reads {} writes {} ecc corrected {} uncorrectable {} register compares {} skipped {} (settle {})", self.name, s.reads, s.writes, s.ecc_corrected, s.ecc_uncorrectable, V4_COMPARES.load(Ordering::SeqCst), V4_SKIPPED.load(Ordering::SeqCst), self.settle);
            println!("V4: {} ({n} violations)", if n == 0 { "PASS" } else { "FAIL" });
        }
        if LIVE.fetch_sub(1, Ordering::SeqCst) == 1 {
            summary();
        }
    }
}
