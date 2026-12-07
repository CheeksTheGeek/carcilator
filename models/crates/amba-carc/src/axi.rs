// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Foreign modules for the memory-mapped AXI models: [`AxiManager`], [`AxiSubordinate`], [`AxiMonitor`], [`AxiLiteManager`].
//!
//! Each is clocked by `aclk` and evaluated at its rising edge: it reads the pre-edge values of its inputs (what the other side drove
//! during the cycle that ends here, the same contract as `amba::types`), calls the model's `clock` and sets its outputs, which
//! Carcilator applies like non-blocking assignments. `aresetn` low (or X) is reset.

use amba::check::Checker;
use amba::lite::{LiteDriver, LiteRegs};
use amba::mgr::{Manager, MgrCfg};
use amba::sub::{ErrRange, SubCfg, Subordinate};
use amba::{Cfg, MgrSig, SubSig, Xf, DECERR, SLVERR};
use carcilator_rt::foreign::{Foreign, Init, Io};

use crate::pins::{Axi, Role, axi_cfg, param, rd, rd_x, wr};

fn port_in(init: &Init<'_>, name: &str) -> usize {
    init.input_index(name).unwrap_or_else(|| panic!("amba: {}: no input port `{name}`", init.instance))
}

fn reset_n(io: &Io<'_>, i: usize) -> bool {
    io.input_u64(i) & 1 != 0 && !io.input_has_x(i)
}

fn err_ranges(init: &Init<'_>) -> Vec<ErrRange> {
    let (lo, hi) = (param(init, "ERR_LO", 0) as u64, param(init, "ERR_HI", 0) as u64);
    if hi <= lo {
        return Vec::new();
    }
    let resp = param(init, "ERR_RESP", i64::from(SLVERR)) as u8;
    let resp = if resp == DECERR { DECERR } else { SLVERR };
    vec![ErrRange { lo, hi, resp, read: param(init, "ERR_RD", 1) != 0, write: param(init, "ERR_WR", 1) != 0, beat: None }]
}

/// The address window and error ranges shared by Manager (expectations) and Subordinate (behaviour).
fn mem_window(init: &Init<'_>) -> (u64, u64) {
    let size = param(init, "MEM_SIZE", 0);
    (param(init, "MEM_BASE", 0) as u64, if size <= 0 { 1u64 << 32 } else { size as u64 })
}

fn mgr_cfg(init: &Init<'_>, cfg: &Cfg) -> MgrCfg {
    let seed = init.plusarg("AMBA_SEED=").and_then(|v| v.parse::<u64>().ok()).unwrap_or(param(init, "SEED", 1) as u64);
    let mut m = if param(init, "STRESS", 0) != 0 { MgrCfg::stress(cfg.clone(), seed) } else { MgrCfg::new(cfg.clone()) };
    m.seed = seed;
    m.n_txns = init.plusarg("AMBA_TXNS=").and_then(|v| v.parse::<u32>().ok()).unwrap_or(param(init, "N_TXNS", i64::from(m.n_txns)) as u32);
    m.addr_lo = param(init, "ADDR_LO", m.addr_lo as i64) as u64;
    m.addr_hi = param(init, "ADDR_HI", m.addr_hi as i64) as u64;
    let f = param(init, "FEATURES", 0x3f);
    if !cfg.proto.lite() {
        m.fixed = f & 1 != 0;
        m.wrap = f & 2 != 0;
        m.narrow = f & 4 != 0;
        m.unaligned = f & 8 != 0;
        if f & 16 == 0 {
            m.excl_pct = 0;
        }
        if f & 32 == 0 {
            m.atomic_pct = 0;
        }
    }
    m.expect_excl = param(init, "EXPECT_EXCL", 1) != 0;
    m.max_len = param(init, "MAX_LEN", i64::from(m.max_len)) as u32;
    m.n_ids = param(init, "N_IDS", i64::from(m.n_ids)) as u32;
    m.w_lead_pct = param(init, "W_LEAD", i64::from(m.w_lead_pct)) as u32;
    m.aw_lag_max = param(init, "AW_LAG", i64::from(m.aw_lag_max)) as u32;
    m.valid_pct = param(init, "VALID_PCT", i64::from(m.valid_pct)) as u32;
    m.bready_pct = param(init, "BREADY_PCT", i64::from(m.bready_pct)) as u32;
    m.rready_pct = param(init, "RREADY_PCT", i64::from(m.rready_pct)) as u32;
    m.max_out_w = param(init, "MAX_OUT", m.max_out_w as i64) as usize;
    m.max_out_r = m.max_out_w;
    m.w_interleave = param(init, "W_INTERLEAVE", i64::from(m.w_interleave)) != 0;
    let (b, s) = mem_window(init);
    m.mem_base = b;
    m.mem_size = s;
    m.err = err_ranges(init);
    m
}

fn sub_cfg(init: &Init<'_>, cfg: &Cfg) -> SubCfg {
    let seed = param(init, "SEED", 1) as u64;
    let mut s = if param(init, "STRESS", 0) != 0 { SubCfg::stress(cfg.clone(), seed) } else { SubCfg::new(cfg.clone()) };
    s.seed = seed;
    s.exclusive = param(init, "EXCLUSIVE", 1) != 0;
    let (b, sz) = mem_window(init);
    s.mem_base = b;
    s.mem_size = sz;
    s.err = err_ranges(init);
    s.read_lat = (param(init, "READ_LAT_MIN", i64::from(s.read_lat.0)) as u32, param(init, "READ_LAT_MAX", i64::from(s.read_lat.1)) as u32);
    s.write_lat = (param(init, "WRITE_LAT_MIN", i64::from(s.write_lat.0)) as u32, param(init, "WRITE_LAT_MAX", i64::from(s.write_lat.1)) as u32);
    s.awready_pct = param(init, "AWREADY_PCT", i64::from(s.awready_pct)) as u32;
    s.wready_pct = param(init, "WREADY_PCT", i64::from(s.wready_pct)) as u32;
    s.arready_pct = param(init, "ARREADY_PCT", i64::from(s.arready_pct)) as u32;
    s.reorder = param(init, "REORDER", i64::from(s.reorder)) != 0;
    s.interleave = param(init, "INTERLEAVE", i64::from(s.interleave)) != 0 && cfg.read_interleave;
    s
}

fn done_fail_pins(init: &Init<'_>) -> (Option<usize>, Option<usize>) {
    (init.output_index("done"), init.output_index("fail"))
}

// ---- Manager

pub struct AxiManager {
    axi: Axi,
    mgr: Manager,
    aresetn: usize,
    done: Option<usize>,
    fail: Option<usize>,
    name: String,
    reported: bool,
    max_cycles: u64,
    cycle: u64,
}

impl Foreign for AxiManager {
    const CLOCKED: bool = true;

    fn new(init: &Init<'_>) -> Self {
        let cfg = axi_cfg(init);
        let m = mgr_cfg(init, &cfg);
        let (done, fail) = done_fail_pins(init);
        AxiManager { axi: Axi::new(init, Role::Manager, cfg), mgr: Manager::new(m), aresetn: port_in(init, "aresetn"), done, fail, name: init.instance.to_string(), reported: false, max_cycles: param(init, "MAX_CYCLES", 2_000_000) as u64, cycle: 0 }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        self.axi.drive_mgr(io, &MgrSig::default());
        wr(io, self.done, 0);
        wr(io, self.fail, 0);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        let rn = reset_n(io, self.aresetn);
        let s = self.axi.read_sub(io);
        self.mgr.clock(rn, &s);
        self.axi.drive_mgr(io, &self.mgr.sig);
        if !rn {
            return;
        }
        self.cycle += 1;
        let done = self.mgr.done();
        let failed = !self.mgr.errors.is_empty() || (!done && self.cycle > self.max_cycles);
        wr(io, self.done, u64::from(done));
        wr(io, self.fail, u64::from(failed));
        if (done || failed) && !self.reported {
            self.reported = true;
            let st = &self.mgr.stats;
            if failed {
                for e in self.mgr.errors.iter().take(10) {
                    io.print(&format!("AMBA-MGR {}: SCOREBOARD {e}\n", self.name));
                }
                io.print(&format!("AMBA-MGR {}: FAIL ({} scoreboard errors, done={done}, cycle {})\n", self.name, self.mgr.errors.len(), self.cycle));
            } else {
                io.print(&format!(
                    "AMBA-MGR {}: PASS writes={} reads={} atomics={} excl_seqs={} (ok {}, failed {}) narrow={} unaligned={} bursts[F/I/W]={:?} err_resp={} bytes_w={} bytes_r={} w_before_aw={} cycles={}\n",
                    self.name, st.writes, st.reads, st.atomics, st.excl_seqs, st.excl_ok, st.excl_failed, st.narrow, st.unaligned, st.bursts, st.err_resp, st.bytes_written, st.bytes_read, st.w_before_aw, self.cycle
                ));
            }
        }
    }
}

// ---- Subordinate

pub struct AxiSubordinate {
    axi: Axi,
    sub: Subordinate,
    aresetn: usize,
}

impl Foreign for AxiSubordinate {
    const CLOCKED: bool = true;

    fn new(init: &Init<'_>) -> Self {
        let cfg = axi_cfg(init);
        let s = sub_cfg(init, &cfg);
        AxiSubordinate { axi: Axi::new(init, Role::Subordinate, cfg), sub: Subordinate::new(s), aresetn: port_in(init, "aresetn") }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        self.axi.drive_sub(io, &SubSig::default());
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        let rn = reset_n(io, self.aresetn);
        let m = self.axi.read_mgr(io);
        self.sub.clock(rn, &m);
        self.axi.drive_sub(io, &self.sub.sig);
    }
}

// ---- Monitor (protocol checker)

pub struct AxiMonitor {
    axi: Axi,
    ck: Checker,
    aresetn: usize,
    flush: Option<usize>,
    violations_out: Option<usize>,
    name: String,
    fatal: bool,
    reported: usize,
    flushed: bool,
}

impl Foreign for AxiMonitor {
    const CLOCKED: bool = true;

    fn new(init: &Init<'_>) -> Self {
        let mut cfg = axi_cfg(init);
        cfg.timeout = param(init, "TIMEOUT", 20000) as u32;
        cfg.max_txn_bytes = param(init, "MAX_TXN_BYTES", 4096) as u32;
        AxiMonitor { axi: Axi::new(init, Role::Monitor, cfg.clone()), ck: Checker::new(cfg), aresetn: port_in(init, "aresetn"), flush: init.input_index("flush"), violations_out: init.output_index("violations"), name: init.instance.to_string(), fatal: param(init, "FATAL", 0) != 0, reported: 0, flushed: false }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        wr(io, self.violations_out, 0);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        let rn = reset_n(io, self.aresetn);
        let m = self.axi.read_mgr(io);
        let s = self.axi.read_sub(io);
        let x: Xf = self.axi.xflags(io, &m);
        self.ck.sample(rn, &m, &s, &x);
        if let Some(f) = self.flush
            && rd(io, Some(f)) & 1 != 0
            && !rd_x(io, Some(f))
            && !self.flushed
        {
            self.flushed = true;
            self.ck.finish();
            let st = &self.ck.stats;
            if self.ck.violations.is_empty() {
                io.print(&format!("AMBA-MON {}: CLEAN handshakes AW/W/B/AR/R = {:?} stalls = {:?} samples={}\n", self.name, st.hs, st.valid_stall, st.samples));
            }
        }
        for v in &self.ck.violations[self.reported..] {
            io.print(&format!("AMBA-MON {}: VIOLATION {v}\n", self.name));
        }
        if self.ck.violations.len() > self.reported {
            self.reported = self.ck.violations.len();
            if self.fatal {
                io.fatal(&format!("AMBA-MON {}: protocol violation(s), see above", self.name));
            }
        }
        wr(io, self.violations_out, self.ck.violations.len() as u64);
    }
}

// ---- AXI4-Lite / AXI5-Lite self-checking driver (and, optionally, a register block model)

pub struct AxiLiteManager {
    axi: Axi,
    drv: LiteDriver,
    aresetn: usize,
    done: Option<usize>,
    fail: Option<usize>,
    name: String,
    reported: bool,
}

impl Foreign for AxiLiteManager {
    const CLOCKED: bool = true;

    fn new(init: &Init<'_>) -> Self {
        let cfg = axi_cfg(init);
        let seed = init.plusarg("AMBA_SEED=").and_then(|v| v.parse::<u64>().ok()).unwrap_or(param(init, "SEED", 1) as u64);
        let mut drv = LiteDriver::new(cfg.clone(), seed, param(init, "BASE", 0) as u64, param(init, "N_REGS", 16) as usize, param(init, "RO_REGS", 0) as usize, param(init, "WRITES", 60) as usize);
        drv.mgr.valid_pct = param(init, "VALID_PCT", 100) as u32;
        drv.mgr.ready_pct = param(init, "READY_PCT", 100) as u32;
        drv.mgr.max_out = param(init, "MAX_OUT", 4) as usize;
        let (done, fail) = done_fail_pins(init);
        AxiLiteManager { axi: Axi::new(init, Role::Manager, cfg), drv, aresetn: port_in(init, "aresetn"), done, fail, name: init.instance.to_string(), reported: false }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        self.axi.drive_mgr(io, &MgrSig::default());
        wr(io, self.done, 0);
        wr(io, self.fail, 0);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        let rn = reset_n(io, self.aresetn);
        let s = self.axi.read_sub(io);
        self.drv.clock(rn, &s);
        self.axi.drive_mgr(io, &self.drv.mgr.sig);
        if !rn {
            return;
        }
        let done = self.drv.done();
        let errs = if done { self.drv.errors() } else { Vec::new() };
        wr(io, self.done, u64::from(done));
        wr(io, self.fail, u64::from(!errs.is_empty()));
        if done && !self.reported {
            self.reported = true;
            if errs.is_empty() {
                io.print(&format!("AMBA-LITE {}: PASS writes and read-back all matched\n", self.name));
            } else {
                for e in errs.iter().take(10) {
                    io.print(&format!("AMBA-LITE {}: SCOREBOARD {e}\n", self.name));
                }
                io.print(&format!("AMBA-LITE {}: FAIL\n", self.name));
            }
        }
    }
}

/// An AXI-Lite register block (the Rust twin of `rtl/amba_ref/axil_regs.sv`).
pub struct AxiLiteRegs {
    axi: Axi,
    regs: LiteRegs,
    aresetn: usize,
}

impl Foreign for AxiLiteRegs {
    const CLOCKED: bool = true;

    fn new(init: &Init<'_>) -> Self {
        let cfg = axi_cfg(init);
        let mut regs = LiteRegs::new(cfg.clone(), param(init, "BASE", 0) as u64, param(init, "N_REGS", 16) as usize, param(init, "SEED", 1) as u64);
        regs.ro_regs = param(init, "RO_REGS", 0) as usize;
        regs.ready_pct = param(init, "READY_PCT", 100) as u32;
        AxiLiteRegs { axi: Axi::new(init, Role::Subordinate, cfg), regs, aresetn: port_in(init, "aresetn") }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        self.axi.drive_sub(io, &SubSig::default());
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        let rn = reset_n(io, self.aresetn);
        let m = self.axi.read_mgr(io);
        self.regs.clock(rn, &m);
        self.axi.drive_sub(io, &self.regs.sig);
    }
}
