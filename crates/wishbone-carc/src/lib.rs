// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The `wishbone` models as Carcilator foreign modules: [`WbMaster`], [`WbSlave`], [`WbMonitor`].
//!
//! Each is clocked by `clk_i` and evaluated at its rising edge: it reads the pre-edge values of its inputs (what the other side drove
//! during the cycle that ends here, the contract of `wishbone`), calls the model's `clock` and sets its outputs. `rst_i` HIGH (or X) is reset.
//! The shell (`tools/wishbone/gen_shell.py`) declares exactly the ports of the configured interface; a port the interface does not have
//! reads as its default. Port names are the lower-case Wishbone names; `dat_w` is the master's `DAT_O`, `dat_r` its `DAT_I`.

pub mod bridge;
pub mod ic;
pub use ic::{WbIcArb, WbIcMonitor, WbIcRoute};
pub use bridge::{AxiToWbF, WbToAxiF};

use carcilator_rt::foreign::{Foreign, Init, Io};
use wishbone::check::Checker;
use wishbone::master::{ErrWin, Master, MasterCfg};
use wishbone::slave::{Slave, SlaveCfg};
use wishbone::{CTI_EOB, CTI_INC, WbCfg, WbM, WbS, WbXf};

pub fn param(init: &Init<'_>, name: &str, default: i64) -> i64 {
    init.param_int(name).unwrap_or(default)
}

fn rd(io: &Io<'_>, p: Option<usize>) -> u64 {
    p.map_or(0, |i| io.input_u64(i))
}

fn rd_x(io: &Io<'_>, p: Option<usize>) -> bool {
    p.is_some_and(|i| io.input_has_x(i))
}

fn wr(io: &mut Io<'_>, p: Option<usize>, v: u64) {
    if let Some(i) = p {
        io.set_output(i, v);
    }
}

fn port_in(init: &Init<'_>, name: &str) -> usize {
    init.input_index(name).unwrap_or_else(|| panic!("wishbone: {}: no input port `{name}`", init.instance))
}

fn reset(io: &Io<'_>, i: usize) -> bool {
    io.input_u64(i) & 1 != 0 || io.input_has_x(i)
}

pub fn wb_cfg(init: &Init<'_>) -> WbCfg {
    let mut c = WbCfg::new(param(init, "DATA_BYTES", 4) as usize);
    c.adr_bits = param(init, "ADR_BITS", 16) as u32;
    c.pipelined = param(init, "PIPELINED", 0) != 0;
    c.err = param(init, "ERR", 1) != 0;
    c.rty = param(init, "RTY", 1) != 0;
    c.cti = param(init, "CTI", 1) != 0;
    c.tga_bits = param(init, "TGA", 0) as u32;
    c.tgd_bits = param(init, "TGD", 0) as u32;
    c.tgc_bits = param(init, "TGC", 0) as u32;
    c
}

fn err_win(init: &Init<'_>) -> Vec<ErrWin> {
    let (lo, hi) = (param(init, "ERR_LO", 0) as u64, param(init, "ERR_HI", 0) as u64);
    if hi <= lo { Vec::new() } else { vec![ErrWin { lo, hi }] }
}

/// Port indices (input, output) of the interface signals.
#[derive(Clone, Default)]
pub struct Pins {
    cyc: (Option<usize>, Option<usize>),
    stb: (Option<usize>, Option<usize>),
    we: (Option<usize>, Option<usize>),
    adr: (Option<usize>, Option<usize>),
    sel: (Option<usize>, Option<usize>),
    dat_w: (Option<usize>, Option<usize>),
    dat_r: (Option<usize>, Option<usize>),
    cti: (Option<usize>, Option<usize>),
    bte: (Option<usize>, Option<usize>),
    tga: (Option<usize>, Option<usize>),
    tgd_w: (Option<usize>, Option<usize>),
    tgd_r: (Option<usize>, Option<usize>),
    tgc: (Option<usize>, Option<usize>),
    lock: (Option<usize>, Option<usize>),
    ack: (Option<usize>, Option<usize>),
    err: (Option<usize>, Option<usize>),
    rty: (Option<usize>, Option<usize>),
    stall: (Option<usize>, Option<usize>),
}

impl Pins {
    fn resolve(init: &Init<'_>) -> Self {
        let p = |n: &str| (init.input_index(n), init.output_index(n));
        Pins { cyc: p("cyc"), stb: p("stb"), we: p("we"), adr: p("adr"), sel: p("sel"), dat_w: p("dat_w"), dat_r: p("dat_r"), cti: p("cti"), bte: p("bte"), tga: p("tga"), tgd_w: p("tgd_w"), tgd_r: p("tgd_r"), tgc: p("tgc"), lock: p("lock"), ack: p("ack"), err: p("err"), rty: p("rty"), stall: p("stall") }
    }

    fn read_m(&self, io: &Io<'_>) -> WbM {
        WbM { cyc: rd(io, self.cyc.0) & 1 != 0, stb: rd(io, self.stb.0) & 1 != 0, we: rd(io, self.we.0) & 1 != 0, adr: rd(io, self.adr.0), sel: rd(io, self.sel.0) as u8, dat: rd(io, self.dat_w.0), cti: rd(io, self.cti.0) as u8, bte: rd(io, self.bte.0) as u8, tga: rd(io, self.tga.0), tgd: rd(io, self.tgd_w.0), tgc: rd(io, self.tgc.0), lock: rd(io, self.lock.0) & 1 != 0 }
    }

    fn read_s(&self, io: &Io<'_>) -> WbS {
        WbS { ack: rd(io, self.ack.0) & 1 != 0, err: rd(io, self.err.0) & 1 != 0, rty: rd(io, self.rty.0) & 1 != 0, stall: rd(io, self.stall.0) & 1 != 0, dat: rd(io, self.dat_r.0), tgd: rd(io, self.tgd_r.0) }
    }

    fn drive_m(&self, io: &mut Io<'_>, m: &WbM) {
        wr(io, self.cyc.1, u64::from(m.cyc));
        wr(io, self.stb.1, u64::from(m.stb));
        wr(io, self.we.1, u64::from(m.we));
        wr(io, self.adr.1, m.adr);
        wr(io, self.sel.1, u64::from(m.sel));
        wr(io, self.dat_w.1, m.dat);
        wr(io, self.cti.1, u64::from(m.cti));
        wr(io, self.bte.1, u64::from(m.bte));
        wr(io, self.tga.1, m.tga);
        wr(io, self.tgd_w.1, m.tgd);
        wr(io, self.tgc.1, m.tgc);
        wr(io, self.lock.1, u64::from(m.lock));
    }

    fn drive_s(&self, io: &mut Io<'_>, s: &WbS) {
        wr(io, self.ack.1, u64::from(s.ack));
        wr(io, self.err.1, u64::from(s.err));
        wr(io, self.rty.1, u64::from(s.rty));
        wr(io, self.stall.1, u64::from(s.stall));
        wr(io, self.dat_r.1, s.dat);
        wr(io, self.tgd_r.1, s.tgd);
    }

    fn xflags(&self, io: &Io<'_>, m: &WbM, s: &WbS) -> WbXf {
        let any = |ps: &[Option<usize>]| ps.iter().any(|&q| rd_x(io, q));
        WbXf {
            cyc: rd_x(io, self.cyc.0),
            stb: rd_x(io, self.stb.0),
            ctl: any(&[self.we.0, self.adr.0, self.sel.0, self.cti.0, self.bte.0, self.tga.0, self.tgc.0, self.lock.0]),
            wdat: m.we && any(&[self.dat_w.0, self.tgd_w.0]),
            term: any(&[self.ack.0, self.err.0, self.rty.0]),
            stall: rd_x(io, self.stall.0),
            rdat: !s.err && !s.rty && rd_x(io, self.dat_r.0),
        }
    }
}

// ---- Master

/// Master with optional fault injection (`FAULT` parameter or `+WB_FAULT=n`), applied to the pins only (the model's own state is
/// untouched, so the run still completes): 1 STB negated for a cycle while a beat waits (STB-1), 2 reserved `CTI` on every 5th request
/// (CTI-1), 3 the last beat of an incrementing burst has `ADR` + 1 (CTI-3), 4 `ADR` changes for a cycle while a beat waits (STB-2), 5 `LOCK_O` asserted
/// in every 4th idle cycle, with `CYC_O` negated (LCK-1; needs the `lock` port: the interconnect topologies).
pub struct WbMaster {
    pins: Pins,
    m: Master,
    rst: usize,
    done: Option<usize>,
    fail: Option<usize>,
    name: String,
    reported: bool,
    max_cycles: u64,
    cycle: u64,
    fault: i64,
    waiting: u32,
    nreq: u32,
    /// CTI of the last terminated request
    last_done: u8,
    faulted: u32,
    idle_n: u32,
}

impl WbMaster {
    /// The pins to drive for the coming cycle: the model's drive with the fault applied. `prev` is the drive of the cycle that ends now.
    fn faulted_out(&mut self, prev: &WbM, s: &WbS) -> WbM {
        let mut o = self.m.sig.clone();
        if self.fault == 5 {
            if !o.cyc {
                self.idle_n += 1;
                if self.idle_n.is_multiple_of(4) {
                    o.lock = true;
                    self.faulted += 1;
                }
            }
            return o;
        }
        let req = o.cyc && o.stb;
        let prev_req = prev.cyc && prev.stb;
        let prev_done = prev_req && (self.m.cfg.cfg.pipelined || s.term());
        if prev_done {
            self.last_done = prev.cti;
            self.nreq += 1;
        }
        let first = req && !(prev_req && !prev_done);
        self.waiting = if !req {
            0
        } else if first {
            1
        } else {
            self.waiting + 1
        };
        if !req {
            return o;
        }
        match self.fault {
            1 if self.waiting == 2 && self.nreq.is_multiple_of(3) => {
                o.stb = false;
                self.faulted += 1;
            }
            2 if first && self.nreq.is_multiple_of(5) && o.cti == 0 => {
                o.cti = 3;
                self.faulted += 1;
            }
            3 if first && o.cti == CTI_EOB && self.last_done == CTI_INC => {
                o.adr += 1;
                self.faulted += 1;
            }
            4 if self.waiting == 2 && self.nreq.is_multiple_of(3) => {
                o.adr ^= 1;
                self.faulted += 1;
            }
            _ => {}
        }
        o
    }
}

impl Foreign for WbMaster {
    const CLOCKED: bool = true;

    fn new(init: &Init<'_>) -> Self {
        let cfg = wb_cfg(init);
        let mut c = MasterCfg::new(cfg);
        c.seed = init.plusarg("WB_SEED=").and_then(|v| v.parse::<u64>().ok()).unwrap_or(param(init, "SEED", 1) as u64);
        c.n_cycles = init.plusarg("WB_CYCLES=").and_then(|v| v.parse::<u32>().ok()).unwrap_or(param(init, "N_CYCLES", 200) as u32);
        c.adr_lo = param(init, "ADR_LO", 0) as u64;
        c.adr_hi = param(init, "ADR_HI", 0x400) as u64;
        c.write_pct = param(init, "WRITE_PCT", 50) as u32;
        c.block_pct = param(init, "BLOCK_PCT", 15) as u32;
        c.rmw_pct = param(init, "RMW_PCT", 10) as u32;
        c.burst_pct = param(init, "BURST_PCT", if c.cfg.cti { 25 } else { 0 }) as u32;
        c.stb_gap_pct = param(init, "STB_GAP_PCT", 20) as u32;
        c.idle_max = param(init, "IDLE_MAX", 2) as u32;
        c.max_out = param(init, "MAX_OUT", 4) as usize;
        c.lock_pct = param(init, "LOCK_PCT", 0) as u32;
        c.err = err_win(init);
        let fault = init.plusarg("WB_FAULT=").and_then(|v| v.parse::<i64>().ok()).unwrap_or(param(init, "FAULT", 0));
        WbMaster { pins: Pins::resolve(init), m: Master::new(c), rst: port_in(init, "rst_i"), done: init.output_index("done"), fail: init.output_index("fail"), name: init.instance.to_string(), reported: false, max_cycles: param(init, "MAX_CYCLES", 2_000_000) as u64, cycle: 0, fault, waiting: 0, nreq: 0, last_done: 0, faulted: 0, idle_n: 0 }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        self.pins.drive_m(io, &WbM::default());
        wr(io, self.done, 0);
        wr(io, self.fail, 0);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        let rst = reset(io, self.rst);
        let s = self.pins.read_s(io);
        let prev = self.m.sig.clone();
        self.m.clock(rst, &s);
        let out = if self.fault != 0 && !rst { self.faulted_out(&prev, &s) } else { self.m.sig.clone() };
        self.pins.drive_m(io, &out);
        if rst {
            return;
        }
        self.cycle += 1;
        let done = self.m.done();
        let failed = !self.m.errors.is_empty() || (!done && self.cycle > self.max_cycles);
        wr(io, self.done, u64::from(done));
        wr(io, self.fail, u64::from(failed));
        if (done || failed) && !self.reported {
            self.reported = true;
            if failed {
                for e in self.m.errors.iter().take(10) {
                    io.print(&format!("WB-MST {}: SCOREBOARD {e}\n", self.name));
                }
                io.print(&format!("WB-MST {}: FAIL ({} scoreboard errors, done={done}, cycle {}, pin faults injected {})\n", self.name, self.m.errors.len(), self.cycle, self.faulted));
            } else {
                let st = &self.m.stats;
                io.print(&format!("WB-MST {}: PASS writes={} reads={} errors={} retries={} single={} block={} rmw={} burst={} wrap={} burst_beats={} cycles={} pin_faults={}\n", self.name, st.writes, st.reads, st.errors, st.retries, st.cycles_single, st.cycles_block, st.cycles_rmw, st.cycles_burst, st.wrap_bursts, st.burst_beats, self.cycle, self.faulted));
            }
        }
    }
}

// ---- Slave

pub struct WbSlave {
    pins: Pins,
    s: Slave,
    rst: usize,
}

impl Foreign for WbSlave {
    const CLOCKED: bool = true;

    fn new(init: &Init<'_>) -> Self {
        let cfg = wb_cfg(init);
        let mut c = SlaveCfg::new(cfg);
        c.seed = param(init, "SEED", 1) as u64;
        c.waits = (param(init, "WAITS_LO", 0) as u32, param(init, "WAITS_HI", 2) as u32);
        c.depth = param(init, "DEPTH", 4) as usize;
        c.stall_pct = param(init, "STALL_PCT", 20) as u32;
        c.anticipate = param(init, "ANTICIPATE", 1) != 0;
        c.antic_skip_pct = param(init, "ANTIC_SKIP_PCT", 20) as u32;
        c.err = err_win(init);
        c.rty_pct = param(init, "RTY_PCT", 0) as u32;
        WbSlave { pins: Pins::resolve(init), s: Slave::new(c), rst: port_in(init, "rst_i") }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        self.pins.drive_s(io, &WbS::default());
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        let rst = reset(io, self.rst);
        let m = self.pins.read_m(io);
        self.s.clock(rst, &m);
        self.pins.drive_s(io, &self.s.sig);
    }
}

// ---- Monitor

pub struct WbMonitor {
    pins: Pins,
    ck: Checker,
    rst: usize,
    flush: Option<usize>,
    violations_out: Option<usize>,
    name: String,
    reported: usize,
    flushed: bool,
}

impl Foreign for WbMonitor {
    const CLOCKED: bool = true;

    fn new(init: &Init<'_>) -> Self {
        let mut cfg = wb_cfg(init);
        cfg.timeout = param(init, "TIMEOUT", 20000) as u32;
        WbMonitor { pins: Pins::resolve(init), ck: Checker::new(cfg), rst: port_in(init, "rst_i"), flush: init.input_index("flush"), violations_out: init.output_index("violations"), name: init.instance.to_string(), reported: 0, flushed: false }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        wr(io, self.violations_out, 0);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        let rst = reset(io, self.rst);
        let m = self.pins.read_m(io);
        let s = self.pins.read_s(io);
        let x = self.pins.xflags(io, &m, &s);
        self.ck.sample(rst, &m, &s, &x);
        if let Some(f) = self.flush
            && rd(io, Some(f)) & 1 != 0
            && !rd_x(io, Some(f))
            && !self.flushed
        {
            self.flushed = true;
            self.ck.finish();
            if self.ck.violations.is_empty() {
                let st = &self.ck.stats;
                io.print(&format!("WB-MON {}: CLEAN writes={} reads={} errors={} retries={} wait_cycles={} burst_beats={} anticipated={} max_outstanding={} samples={}\n", self.name, st.writes, st.reads, st.errors, st.retries, st.wait_cycles, st.burst_beats, st.anticipated, st.max_outstanding, st.samples));
            }
        }
        for v in &self.ck.violations[self.reported..] {
            io.print(&format!("WB-MON {}: VIOLATION {v}\n", self.name));
        }
        self.reported = self.ck.violations.len();
        wr(io, self.violations_out, self.ck.violations.len() as u64);
    }
}
