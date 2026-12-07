// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The `xspi` models as Carcilator foreign modules (all combinational: evaluated on every input change, time from the simulation).
//!
//! * [`XspiController`]: scripted traffic (`SCRIPT` 0: 1S then 8D-8D-8D Profile 1.0, 1: 1S then 4S-4D-4D, 2: Profile 2.0) with a
//!   scoreboard; ports `wake`, `io[7:0]` (the resolved bus), `ds`; outputs `cs_n`, `ck`, `io_o[7:0]`, `io_oe[7:0]`, `ds_o`, `ds_oe`, `xfer` (a
//!   transaction is running or about to start: the testbench runs the 125 ps wake clock while it is high), `done`, `fail`.
//! * [`XspiDevice`]: the NOR flash target; inputs `wake`, `cs_n`, `ck`, `io[7:0]`, `ds`; outputs `io_o`, `io_oe`, `ds_o`, `ds_oe`.
//! * [`XspiMonitor`]: the checker; inputs `wake`, `cs_n`, `ck`, `io`, `c_oe`, `t_oe`, `ds`, `c_ds_oe`, `t_ds_oe`; output `viol`.
//!
//! Output lines: `XSPI VIOLATION [<instance>] <rule id> <Name> t=<ps> ps: <message>` per violation, `XSPI VIOLATIONS: <n>` at the end,
//! `XSPI E2E PASS ...` / `XSPI E2E FAIL ...` from the controller.

#![allow(clippy::collapsible_if)]

use carcilator_rt::foreign::{Foreign, Init, Io};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use xspi::checker::{Checker, CheckerCfg, Sample};
use xspi::controller::{Controller, CtlCfg, Phase};
use xspi::device::{Device, DeviceCfg};
use xspi::generated::Grade;
use xspi::proto::*;
use xspi::script::{judge, retry, Script, Step};
use xspi::timing::Timing;
use xspi::{PinsIn, Ps, NS};

static LIVE_MON: AtomicU64 = AtomicU64::new(0);
static TOTAL_VIOLATIONS: AtomicU64 = AtomicU64::new(0);
const PRINT_LIMIT: u64 = 40;

fn idx_in(init: &Init<'_>, n: &str) -> usize {
    init.input_index(n).unwrap_or_else(|| panic!("xspi: instance {} has no input port `{n}`", init.instance))
}
fn idx_out(init: &Init<'_>, n: &str) -> usize {
    init.output_index(n).unwrap_or_else(|| panic!("xspi: instance {} has no output port `{n}`", init.instance))
}
fn param(init: &Init<'_>, n: &str, d: i64) -> i64 {
    init.param_int(n).unwrap_or(d)
}
fn bit(io: &Io<'_>, i: usize, x_as: bool) -> bool {
    if io.input_has_x(i) { x_as } else { io.input_u64(i) & 1 != 0 }
}
fn val(io: &Io<'_>, i: usize) -> u64 {
    io.input_u64(i)
}
fn grade(i: i64) -> Grade {
    Grade::ALL[(i.clamp(0, 3)) as usize]
}

/// Simulation time in ps (the design's `TIME_UNIT_FS`, default 1000 = 1 ps).
struct TimeBase {
    unit_fs: u64,
}
impl TimeBase {
    fn new(init: &Init<'_>) -> TimeBase {
        TimeBase { unit_fs: param(init, "TIME_UNIT_FS", 1000).max(1) as u64 }
    }
    fn ps(&self, io: &Io<'_>) -> u64 {
        let t = io.time();
        if self.unit_fs == 1000 { t } else { (t as u128 * self.unit_fs as u128 / 1000) as u64 }
    }
}

// ---------------------------------------------------------------------------------------------------------------- controller

pub struct XspiController {
    ctl: Controller,
    tb: TimeBase,
    name: String,
    steps: VecDeque<Step>,
    cur: Option<(Step, Ps)>,
    next_at: Ps,
    sfdp: Vec<u8>,
    fails: Vec<String>,
    reported: bool,
    executed: u64,
    polls: u64,
    nsteps: u64,
    started: bool,
    fault: Option<String>,
    // ports
    i_io: usize,
    i_ds: usize,
    o_cs: usize,
    o_ck: usize,
    o_io: usize,
    o_oe: usize,
    o_ds: usize,
    o_dsoe: usize,
    o_xfer: usize,
    o_done: usize,
    o_fail: usize,
    start_ps: Ps,
}

impl Foreign for XspiController {
    const CLOCKED: bool = false;

    fn new(init: &Init<'_>) -> Self {
        let g = grade(param(init, "GRADE", 0));
        let script = param(init, "SCRIPT", 0);
        let n = param(init, "N", 10) as u32;
        let seed = param(init, "SEED", 1) as u64;
        let size = 1usize << param(init, "SIZE_LOG2", 20);
        let fault = init.plusarg("XSPI_FAULT=").map(str::to_string);
        let seed = init.plusarg("XSPI_SEED=").and_then(|v| v.parse().ok()).unwrap_or(seed);
        let n = init.plusarg("XSPI_N=").and_then(|v| v.parse().ok()).unwrap_or(n);
        // the SFDP image of the target is compared with the model's default image of the same geometry
        let prof = if script == 2 || script == 4 { Profile::P2 } else { Profile::P1 };
        let dev = Device::new({
            let mut c = DeviceCfg::new(prof);
            c.size_log2 = size.trailing_zeros();
            c
        });
        let sfdp = dev.sfdp_bytes().to_vec();
        let mut s = match script {
            1 => Script::p1(seed, n, Mode::Q4, size, sfdp.len()),
            2 => Script::p2(seed, n, size, sfdp.len(), param(init, "LAT", 6) as u32),
            4 => Script::p2_wl(seed, n, size, sfdp.len(), param(init, "LAT", 6) as u32),
            3 => Script::p1_core(seed, n, size, sfdp.len()),
            _ => Script::p1(seed, n, Mode::D8, size, sfdp.len()),
        };
        let mut cc = CtlCfg::new(g);
        let tm = Timing::new(g);
        match fault.as_deref() {
            Some("setup") => cc.hold = cc.period / 2 - tm.isu() + 125,
            Some("hold") => cc.hold = tm.ih() - 125,
            Some("period") => {
                cc.period -= 250;
                cc.high = cc.period / 2;
            }
            Some("ckl_csh") => cc.ck_csh_no_ds = Some(tm.ckl_csh() - 125),
            Some("csl_ckh") => cc.cs_ckh = tm.csl_ckh() - 125,
            Some("ext") => {
                for st in s.steps.iter_mut() {
                    if let Step::X(x, _, _) = st {
                        for ph in x.phases.iter_mut() {
                            if let Phase::Ext(e) = ph {
                                *e = !*e ^ 0x40;
                            }
                        }
                    }
                }
            }
            Some("nowren") => s.steps.retain(|st| !matches!(st, Step::X(x, _, w) if *w == "wren" && x.phases.len() <= 2)),
            Some("addrlsb") => {
                for st in s.steps.iter_mut() {
                    if let Step::X(x, _, "read") = st {
                        if x.mode != Mode::S1 {
                            if let Some(Phase::Out(a)) = x.phases.iter_mut().find(|p| matches!(p, Phase::Out(_))) {
                                *a.last_mut().unwrap() |= 1;
                            }
                        }
                    }
                }
            }
            _ => {}
        }
        XspiController {
            ctl: Controller::new(cc),
            tb: TimeBase::new(init),
            name: init.instance.to_string(),
            nsteps: s.steps.len() as u64,
            steps: s.steps,
            cur: None,
            next_at: 0,
            sfdp,
            fails: vec![],
            reported: false,
            executed: 0,
            polls: 0,
            started: false,
            fault,
            i_io: idx_in(init, "io"),
            i_ds: idx_in(init, "ds"),
            o_cs: idx_out(init, "cs_n"),
            o_ck: idx_out(init, "ck"),
            o_io: idx_out(init, "io_o"),
            o_oe: idx_out(init, "io_oe"),
            o_ds: idx_out(init, "ds_o"),
            o_dsoe: idx_out(init, "ds_oe"),
            o_xfer: idx_out(init, "xfer"),
            o_done: idx_out(init, "done"),
            o_fail: idx_out(init, "fail"),
            start_ps: param(init, "START_PS", 2_000_000) as Ps,
        }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        io.set_output(self.o_cs, 1);
        io.set_output(self.o_ck, 0);
        io.set_output(self.o_io, 0);
        io.set_output(self.o_oe, 0);
        io.set_output(self.o_ds, 0);
        io.set_output(self.o_dsoe, 0);
        io.set_output(self.o_xfer, 0);
        io.set_output(self.o_done, 0);
        io.set_output(self.o_fail, 0);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        let t = self.tb.ps(io);
        let bus = PinsIn { cs_n: true, ck: false, io: (val(io, self.i_io) & 0xFF) as u8, ds: bit(io, self.i_ds, false) };
        let o = self.ctl.eval(t, &bus);
        // a finished transaction: judge it
        if self.ctl.done {
            if let Some((st, _)) = self.cur.take() {
                self.executed += 1;
                if let Step::X(_, e, why) = &st {
                    match judge(e, &self.ctl.rd, &self.sfdp) {
                        Ok(true) => {}
                        Ok(false) => {
                            self.polls += 1;
                            if self.polls > 200_000 {
                                self.fails.push(format!("{why}: the device stays busy"));
                            } else {
                                for s in retry(st.clone()).into_iter().rev() {
                                    self.steps.push_front(s);
                                }
                            }
                            self.next_at = t + 200_000_000;
                        }
                        Err(m) => self.fails.push(format!("step {} ({why}): {m}", self.executed)),
                    }
                }
                if self.next_at < t + 20 * NS {
                    self.next_at = t + 20 * NS;
                }
            }
            if self.cur.is_none() && t >= self.next_at && t >= self.start_ps && self.fails.is_empty() {
                match self.steps.pop_front() {
                    Some(Step::Idle(d)) => self.next_at = t + d,
                    Some(Step::X(x, e, w)) => {
                        // start on the 125 ps grid of the testbench's fine wake clock, a few ticks ahead
                        let t0 = (t / 125 + 4) * 125;
                        self.ctl.start(&x, t0);
                        self.cur = Some((Step::X(x, e, w), t0));
                        self.started = true;
                    }
                    None => {}
                }
            }
        }
        let finished = self.steps.is_empty() && self.cur.is_none() && self.ctl.done && self.started && t >= self.next_at || !self.fails.is_empty();
        if finished && !self.reported {
            self.reported = true;
            if self.fails.is_empty() {
                io.print(&format!("XSPI E2E PASS [{}] steps={} polls={} t={} ps\n", self.name, self.executed, self.polls, t));
            } else {
                io.print(&format!("XSPI E2E FAIL [{}]: {} mismatches, first: {}\n", self.name, self.fails.len(), self.fails[0]));
            }
        }
        let _ = (self.nsteps, &self.fault);
        io.set_output(self.o_cs, u64::from(o.cs_n));
        io.set_output(self.o_ck, u64::from(o.ck));
        io.set_output(self.o_io, u64::from(o.io));
        io.set_output(self.o_oe, u64::from(o.io_oe));
        io.set_output(self.o_ds, u64::from(o.ds));
        io.set_output(self.o_dsoe, u64::from(o.ds_oe));
        io.set_output(self.o_xfer, u64::from(!finished && (self.cur.is_some() || !self.ctl.done || t + 2_000_000 >= self.next_at && self.started || !self.started && t + 2_000_000 >= self.start_ps)));
        io.set_output(self.o_done, u64::from(finished));
        io.set_output(self.o_fail, u64::from(!self.fails.is_empty()));
    }
}

// ---------------------------------------------------------------------------------------------------------------- device

pub struct XspiDevice {
    dev: Device,
    tb: TimeBase,
    i_cs: usize,
    i_ck: usize,
    i_io: usize,
    i_ds: usize,
    o_io: usize,
    o_oe: usize,
    o_ds: usize,
    o_dsoe: usize,
}

impl Foreign for XspiDevice {
    const CLOCKED: bool = false;

    fn new(init: &Init<'_>) -> Self {
        let prof = if param(init, "PROFILE", 1) == 2 { Profile::P2 } else { Profile::P1 };
        let mut c = DeviceCfg::new(prof);
        c.grade = grade(param(init, "GRADE", 0));
        c.size_log2 = param(init, "SIZE_LOG2", 20) as u32;
        c.x4 = param(init, "X4", 0) != 0;
        c.ds_delay_rise = param(init, "DS_RISE_PS", 0) as Ps;
        c.ds_delay_fall = param(init, "DS_FALL_PS", param(init, "DS_RISE_PS", 0)) as Ps;
        c.io_delay = param(init, "IO_DELAY_PS", 0) as Ps;
        c.p2_write_latency = param(init, "P2_WLAT", 0) != 0;
        c.p2_double_latency = param(init, "P2_DBL", 0) != 0;
        // device-side faults the monitor must catch (docs/ref/xspi/README.md, fault catalogue)
        let tm = Timing::new(c.grade);
        match init.plusarg("XSPI_DEV_FAULT=") {
            Some("rq") => c.io_delay = tm.rq() + 125,
            Some("rqh") => {
                c.ds_delay_rise = tm.rqh() + 125;
                c.ds_delay_fall = tm.rqh() + 125;
            }
            Some("ds_hiz") => c.faults.ds_hiz_delay = tm.csh_dst() + 125,
            Some("ds_redrive") => c.faults.ds_redrive_after_cs = 1000,
            _ => {}
        }
        XspiDevice {
            dev: Device::new(c),
            tb: TimeBase::new(init),
            i_cs: idx_in(init, "cs_n"),
            i_ck: idx_in(init, "ck"),
            i_io: idx_in(init, "io"),
            i_ds: idx_in(init, "ds"),
            o_io: idx_out(init, "io_o"),
            o_oe: idx_out(init, "io_oe"),
            o_ds: idx_out(init, "ds_o"),
            o_dsoe: idx_out(init, "ds_oe"),
        }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        io.set_output(self.o_io, 0);
        io.set_output(self.o_oe, 0);
        io.set_output(self.o_ds, 0);
        io.set_output(self.o_dsoe, 0);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        let t = self.tb.ps(io);
        let p = PinsIn { cs_n: bit(io, self.i_cs, true), ck: bit(io, self.i_ck, false), io: (val(io, self.i_io) & 0xFF) as u8, ds: bit(io, self.i_ds, false) };
        let o = self.dev.eval(t, &p);
        io.set_output(self.o_io, u64::from(o.io));
        io.set_output(self.o_oe, u64::from(o.io_oe));
        io.set_output(self.o_ds, u64::from(o.ds));
        io.set_output(self.o_dsoe, u64::from(o.ds_oe));
    }
}

// ---------------------------------------------------------------------------------------------------------------- monitor

pub struct XspiMonitor {
    ck: Checker,
    name: String,
    tb: TimeBase,
    total: u64,
    printed: u64,
    per_rule: Option<u64>,
    by_id: std::collections::BTreeMap<&'static str, u64>,
    pending: Option<Sample>,
    i: [usize; 9],
    o_viol: usize,
    done: bool,
}

impl XspiMonitor {
    fn report(&mut self, io: &mut Io<'_>) {
        for v in self.ck.take_violations() {
            self.total += 1;
            let n = self.by_id.entry(v.rule.id()).or_insert(0);
            *n += 1;
            let shown = match self.per_rule {
                Some(k) => *n <= k,
                None => self.printed < PRINT_LIMIT,
            };
            if shown {
                self.printed += 1;
                io.print(&format!("XSPI VIOLATION [{}] {}\n", self.name, v));
            }
        }
    }
}

impl Foreign for XspiMonitor {
    const CLOCKED: bool = false;

    fn new(init: &Init<'_>) -> Self {
        let g = grade(param(init, "GRADE", 0));
        let mode = match param(init, "MODE", 0) {
            2 => Mode::D8,
            3 => Mode::Q4,
            _ => Mode::S1,
        };
        let mut cc = CheckerCfg::new(g, mode);
        cc.proto.profile = if param(init, "PROFILE", 1) == 2 { Profile::P2 } else { Profile::P1 };
        cc.x4 = param(init, "X4", 0) != 0;
        LIVE_MON.fetch_add(1, Ordering::SeqCst);
        let names = ["cs_n", "ck", "io", "c_oe", "t_oe", "ds", "c_ds_oe", "t_ds_oe", "wake"];
        let mut i = [0usize; 9];
        for (k, n) in names.iter().enumerate() {
            i[k] = idx_in(init, n);
        }
        XspiMonitor {
            ck: Checker::new(cc),
            name: init.instance.to_string(),
            tb: TimeBase::new(init),
            total: 0,
            printed: 0,
            per_rule: init.plusarg("XSPI_PER_RULE=").and_then(|v| v.parse().ok()),
            by_id: Default::default(),
            pending: None,
            i,
            o_viol: idx_out(init, "viol"),
            done: false,
        }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        io.set_output(self.o_viol, 0);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        if io.input_has_x(self.i[0]) || io.input_has_x(self.i[1]) {
            io.set_output(self.o_viol, self.total);
            return;
        }
        let t = self.tb.ps(io);
        let s = Sample {
            t,
            cs_n: bit(io, self.i[0], true),
            ck: bit(io, self.i[1], false),
            io: (val(io, self.i[2]) & 0xFF) as u8,
            c_oe: (val(io, self.i[3]) & 0xFF) as u8,
            t_oe: (val(io, self.i[4]) & 0xFF) as u8,
            ds: bit(io, self.i[5], false),
            c_ds_oe: bit(io, self.i[6], false),
            t_ds_oe: bit(io, self.i[7], false),
        };
        // the settled state of a time step is the last one seen in it: a state is judged when time moves on
        if let Some(p) = self.pending {
            if p.t < t {
                self.ck.eval(&p);
                self.report(io);
            }
        }
        self.pending = Some(s);
        io.set_output(self.o_viol, self.total);
    }
}

impl Drop for XspiMonitor {
    fn drop(&mut self) {
        if self.done {
            return;
        }
        self.done = true;
        if let Some(p) = self.pending.take() {
            self.ck.eval(&p);
            self.ck.finish(p.t);
        }
        for v in self.ck.take_violations() {
            self.total += 1;
            if self.printed < PRINT_LIMIT {
                self.printed += 1;
                println!("XSPI VIOLATION [{}] {}", self.name, v);
            }
        }
        TOTAL_VIOLATIONS.fetch_add(self.total, Ordering::SeqCst);
        if LIVE_MON.fetch_sub(1, Ordering::SeqCst) == 1 {
            println!("XSPI VIOLATIONS: {}", TOTAL_VIOLATIONS.load(Ordering::SeqCst));
        }
    }
}
