// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Foreign modules for the APB models: [`ApbRequester`], [`ApbCompleter`], [`ApbMonitor`].
//!
//! Each is clocked by `aclk` (the testbench ties it to `PCLK`) and evaluated at its rising edge: it reads the pre-edge values of its
//! inputs, calls the model's `clock` and sets its outputs. `aresetn` (= `PRESETn`) low or X is reset. Ports are resolved by name; a
//! signal the configured version does not have is simply not declared by the generated shell (`tools/amba/gen_shell.py`) and reads as
//! its default.

use amba::apb::{ApbCfg, ApbM, ApbS, ApbXf, Checker, CmpCfg, Completer, ErrWin, ReqCfg, Requester, Version};
use carcilator_rt::foreign::{Foreign, Init, Io};

use crate::pins::{param, rd, rd_x, wr};

fn port_in(init: &Init<'_>, name: &str) -> usize {
    init.input_index(name).unwrap_or_else(|| panic!("amba: {}: no input port `{name}`", init.instance))
}

fn reset_n(io: &Io<'_>, i: usize) -> bool {
    io.input_u64(i) & 1 != 0 && !io.input_has_x(i)
}

/// Pins of the APB interface, as input and as output index (a port is one or the other, per module).
#[derive(Clone, Default)]
pub struct ApbPins {
    pub psel: (Option<usize>, Option<usize>),
    pub penable: (Option<usize>, Option<usize>),
    pub pwrite: (Option<usize>, Option<usize>),
    pub paddr: (Option<usize>, Option<usize>),
    pub pwdata: (Option<usize>, Option<usize>),
    pub pstrb: (Option<usize>, Option<usize>),
    pub pprot: (Option<usize>, Option<usize>),
    pub pnse: (Option<usize>, Option<usize>),
    pub pwakeup: (Option<usize>, Option<usize>),
    pub pauser: (Option<usize>, Option<usize>),
    pub pwuser: (Option<usize>, Option<usize>),
    pub pready: (Option<usize>, Option<usize>),
    pub prdata: (Option<usize>, Option<usize>),
    pub pslverr: (Option<usize>, Option<usize>),
    pub pruser: (Option<usize>, Option<usize>),
    pub pbuser: (Option<usize>, Option<usize>),
}

impl ApbPins {
    fn resolve(init: &Init<'_>) -> Self {
        let p = |n: &str| (init.input_index(n), init.output_index(n));
        ApbPins {
            psel: p("psel"),
            penable: p("penable"),
            pwrite: p("pwrite"),
            paddr: p("paddr"),
            pwdata: p("pwdata"),
            pstrb: p("pstrb"),
            pprot: p("pprot"),
            pnse: p("pnse"),
            pwakeup: p("pwakeup"),
            pauser: p("pauser"),
            pwuser: p("pwuser"),
            pready: p("pready"),
            prdata: p("prdata"),
            pslverr: p("pslverr"),
            pruser: p("pruser"),
            pbuser: p("pbuser"),
        }
    }
}

pub fn apb_cfg(init: &Init<'_>) -> ApbCfg {
    let version = match param(init, "VERSION", 4) {
        2 => Version::Apb2,
        3 => Version::Apb3,
        4 => Version::Apb4,
        5 => Version::Apb5,
        v => panic!("amba: {}: VERSION {v} is not 2..=5", init.instance),
    };
    let mut c = ApbCfg::new(version, param(init, "DATA_BYTES", 4) as usize);
    c.addr_bits = param(init, "ADDR_BITS", 32) as u32;
    c.wakeup = param(init, "WAKEUP", 0) != 0;
    c.pnse = param(init, "PNSE", 0) != 0;
    c.pprot = version >= Version::Apb4 && param(init, "PPROT", 1) != 0;
    c.user_req_bits = param(init, "USER_REQ", 0) as u32;
    c.user_data_bits = param(init, "USER_DATA", 0) as u32;
    c.user_resp_bits = param(init, "USER_RESP", 0) as u32;
    c
}

pub struct Apb {
    pins: ApbPins,
    pub cfg: ApbCfg,
}

impl Apb {
    pub fn new(init: &Init<'_>, cfg: ApbCfg) -> Self {
        Apb { pins: ApbPins::resolve(init), cfg }
    }

    pub fn read_m(&self, io: &Io<'_>) -> ApbM {
        let p = &self.pins;
        ApbM {
            psel: rd(io, p.psel.0) & 1 != 0,
            penable: rd(io, p.penable.0) & 1 != 0,
            pwrite: rd(io, p.pwrite.0) & 1 != 0,
            paddr: rd(io, p.paddr.0),
            pwdata: rd(io, p.pwdata.0) as u32,
            pstrb: rd(io, p.pstrb.0) as u8,
            pprot: rd(io, p.pprot.0) as u8,
            pnse: rd(io, p.pnse.0) & 1 != 0,
            pwakeup: rd(io, p.pwakeup.0) & 1 != 0,
            pauser: rd(io, p.pauser.0),
            pwuser: rd(io, p.pwuser.0),
        }
    }

    pub fn read_s(&self, io: &Io<'_>) -> ApbS {
        let p = &self.pins;
        ApbS { pready: if p.pready.0.is_some() { rd(io, p.pready.0) & 1 != 0 } else { true }, prdata: rd(io, p.prdata.0) as u32, pslverr: rd(io, p.pslverr.0) & 1 != 0, pruser: rd(io, p.pruser.0), pbuser: rd(io, p.pbuser.0) }
    }

    pub fn drive_m(&self, io: &mut Io<'_>, m: &ApbM) {
        let p = &self.pins;
        wr(io, p.psel.1, u64::from(m.psel));
        wr(io, p.penable.1, u64::from(m.penable));
        wr(io, p.pwrite.1, u64::from(m.pwrite));
        wr(io, p.paddr.1, m.paddr);
        wr(io, p.pwdata.1, u64::from(m.pwdata));
        wr(io, p.pstrb.1, u64::from(m.pstrb));
        wr(io, p.pprot.1, u64::from(m.pprot));
        wr(io, p.pnse.1, u64::from(m.pnse));
        wr(io, p.pwakeup.1, u64::from(m.pwakeup));
        wr(io, p.pauser.1, m.pauser);
        wr(io, p.pwuser.1, m.pwuser);
    }

    pub fn drive_s(&self, io: &mut Io<'_>, s: &ApbS) {
        let p = &self.pins;
        wr(io, p.pready.1, u64::from(s.pready));
        wr(io, p.prdata.1, u64::from(s.prdata));
        wr(io, p.pslverr.1, u64::from(s.pslverr));
        wr(io, p.pruser.1, s.pruser);
        wr(io, p.pbuser.1, s.pbuser);
    }

    pub fn xflags(&self, io: &Io<'_>, m: &ApbM) -> ApbXf {
        let p = &self.pins;
        let any = |ps: &[Option<usize>]| ps.iter().any(|&q| rd_x(io, q));
        ApbXf {
            sel: rd_x(io, p.psel.0),
            enable: rd_x(io, p.penable.0),
            ready: rd_x(io, p.pready.0),
            ctl: any(&[p.paddr.0, p.pwrite.0, p.pprot.0, p.pnse.0, p.pstrb.0]),
            wdata: m.pwrite && rd_x(io, p.pwdata.0),
            rdata: rd_x(io, p.prdata.0),
            err: rd_x(io, p.pslverr.0),
        }
    }
}

fn err_win(init: &Init<'_>) -> Vec<ErrWin> {
    let (lo, hi) = (param(init, "ERR_LO", 0) as u64, param(init, "ERR_HI", 0) as u64);
    if hi <= lo {
        return Vec::new();
    }
    vec![ErrWin { lo, hi, read: param(init, "ERR_RD", 1) != 0, write: param(init, "ERR_WR", 1) != 0 }]
}

// ---- Requester

pub struct ApbRequester {
    apb: Apb,
    req: Requester,
    aresetn: usize,
    done: Option<usize>,
    fail: Option<usize>,
    name: String,
    reported: bool,
    max_cycles: u64,
    cycle: u64,
}

impl Foreign for ApbRequester {
    const CLOCKED: bool = true;

    fn new(init: &Init<'_>) -> Self {
        let cfg = apb_cfg(init);
        let mut r = ReqCfg::new(cfg.clone());
        r.seed = init.plusarg("AMBA_SEED=").and_then(|v| v.parse::<u64>().ok()).unwrap_or(param(init, "SEED", 1) as u64);
        r.n_ops = init.plusarg("AMBA_TXNS=").and_then(|v| v.parse::<u32>().ok()).unwrap_or(param(init, "N_OPS", 200) as u32);
        r.addr_lo = param(init, "ADDR_LO", 0) as u64;
        r.addr_hi = param(init, "ADDR_HI", 0x1000) as u64;
        r.write_pct = param(init, "WRITE_PCT", 50) as u32;
        r.b2b_pct = param(init, "B2B_PCT", 30) as u32;
        r.gap_max = param(init, "GAP_MAX", 3) as u32;
        r.wake_lead = param(init, "WAKE_LEAD", 1) as u32;
        r.err = err_win(init);
        ApbRequester { apb: Apb::new(init, cfg), req: Requester::new(r), aresetn: port_in(init, "aresetn"), done: init.output_index("done"), fail: init.output_index("fail"), name: init.instance.to_string(), reported: false, max_cycles: param(init, "MAX_CYCLES", 2_000_000) as u64, cycle: 0 }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        self.apb.drive_m(io, &ApbM::default());
        wr(io, self.done, 0);
        wr(io, self.fail, 0);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        let rn = reset_n(io, self.aresetn);
        let s = self.apb.read_s(io);
        self.req.clock(rn, &s);
        self.apb.drive_m(io, &self.req.sig);
        if !rn {
            return;
        }
        self.cycle += 1;
        let done = self.req.done();
        let failed = !self.req.errors.is_empty() || (!done && self.cycle > self.max_cycles);
        wr(io, self.done, u64::from(done));
        wr(io, self.fail, u64::from(failed));
        if (done || failed) && !self.reported {
            self.reported = true;
            if failed {
                for e in self.req.errors.iter().take(10) {
                    io.print(&format!("AMBA-APB-REQ {}: SCOREBOARD {e}\n", self.name));
                }
                io.print(&format!("AMBA-APB-REQ {}: FAIL ({} scoreboard errors, done={done}, cycle {})\n", self.name, self.req.errors.len(), self.cycle));
            } else {
                let st = &self.req.stats;
                io.print(&format!("AMBA-APB-REQ {}: PASS writes={} reads={} sparse_writes={} errors={} back_to_back={} cycles={}\n", self.name, st.writes, st.reads, st.sparse_writes, st.errors, st.b2b, self.cycle));
            }
        }
    }
}

// ---- Completer

pub struct ApbCompleter {
    apb: Apb,
    cmp: Completer,
    aresetn: usize,
}

impl Foreign for ApbCompleter {
    const CLOCKED: bool = true;

    fn new(init: &Init<'_>) -> Self {
        let cfg = apb_cfg(init);
        let mut c = CmpCfg::new(cfg.clone());
        c.seed = param(init, "SEED", 1) as u64;
        c.waits = (param(init, "WAITS_LO", 0) as u32, param(init, "WAITS_HI", 0) as u32);
        c.err = err_win(init);
        c.noise = param(init, "NOISE", 0) != 0;
        c.wait_wakeup = param(init, "WAIT_WAKEUP", 0) != 0;
        c.mem_base = param(init, "MEM_BASE", 0) as u64;
        ApbCompleter { apb: Apb::new(init, cfg), cmp: Completer::new(c), aresetn: port_in(init, "aresetn") }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        self.apb.drive_s(io, &ApbS { pready: true, ..Default::default() });
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        let rn = reset_n(io, self.aresetn);
        let m = self.apb.read_m(io);
        self.cmp.clock(rn, &m);
        self.apb.drive_s(io, &self.cmp.sig);
    }
}

// ---- Monitor

pub struct ApbMonitor {
    apb: Apb,
    ck: Checker,
    aresetn: usize,
    flush: Option<usize>,
    violations_out: Option<usize>,
    name: String,
    reported: usize,
    flushed: bool,
}

impl Foreign for ApbMonitor {
    const CLOCKED: bool = true;

    fn new(init: &Init<'_>) -> Self {
        let mut cfg = apb_cfg(init);
        cfg.timeout = param(init, "TIMEOUT", 20000) as u32;
        ApbMonitor { apb: Apb::new(init, cfg.clone()), ck: Checker::new(cfg), aresetn: port_in(init, "aresetn"), flush: init.input_index("flush"), violations_out: init.output_index("violations"), name: init.instance.to_string(), reported: 0, flushed: false }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        wr(io, self.violations_out, 0);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        let rn = reset_n(io, self.aresetn);
        let m = self.apb.read_m(io);
        let s = self.apb.read_s(io);
        let x = self.apb.xflags(io, &m);
        self.ck.sample(rn, &m, &s, &x);
        if let Some(f) = self.flush
            && rd(io, Some(f)) & 1 != 0
            && !rd_x(io, Some(f))
            && !self.flushed
        {
            self.flushed = true;
            self.ck.finish();
            if self.ck.violations.is_empty() {
                let st = &self.ck.stats;
                io.print(&format!("AMBA-APB-MON {}: CLEAN writes={} reads={} errors={} wait_cycles={} back_to_back={} samples={}\n", self.name, st.writes, st.reads, st.errors, st.wait_cycles, st.back_to_back, st.samples));
            }
        }
        for v in &self.ck.violations[self.reported..] {
            io.print(&format!("AMBA-APB-MON {}: VIOLATION {v}\n", self.name));
        }
        self.reported = self.ck.violations.len();
        wr(io, self.violations_out, self.ck.violations.len() as u64);
    }
}
