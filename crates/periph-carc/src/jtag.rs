// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! JTAG foreign modules: [`JtagDriver`] (a scripted scan driver with a scoreboard), [`JtagTap`] (a model TAP, used as the second device
//! of a chain behind the RTL TAP) and [`JtagMonitor`] (the checker on the chain's pins).
//!
//! `JtagDriver` ports: inputs `wake`, `tdo` (the chain's TDO), `user_q[31:0]` and `bsr_out[7:0]` (the RTL TAP's registers, read after the
//! scans that update them); outputs `tck` `tms` `tdi` `trst_n` `done` `fail`. Parameters: `DEVICES` (1: the RTL TAP; 2: the RTL TAP next
//! to TDI, a model TAP next to TDO), `ID0`, `ID1`, `BSR_IN` (the value the testbench ties to the RTL's `bsr_in`), `HALF_PS`, `N`, `SEED`,
//! `START_PS`. Plusarg: `+JTAG_N=n`, `+JTAG_SEED=n`.
//!
//! `JtagTap` ports: `wake`, `tck` `tms` `tdi` `trst_n`; outputs `tdo` `tdo_oe`; parameters `IDCODE`, `TDO_DELAY_PS`.
//! `JtagMonitor` ports: `wake`, `tck` `tms` `tdi` `tdo` `tdo_oe`; output `viol[31:0]`; parameters `IR_TOTAL`, `DEVICES`.

use crate::common::{Reporter, TimeBase, bit, idx_in, idx_out, param, val};
use carcilator_rt::foreign::{Foreign, Init, Io};
use periph::jtag::driver::{Driver, DriverCfg};
use periph::jtag::tap::{Tap, TapCfg};
use periph::jtag::{Checker, CheckerCfg, Pins};
use periph::{Ps, Rng};
use std::sync::atomic::{AtomicU64, Ordering};

static LIVE_MON: AtomicU64 = AtomicU64::new(0);
static TOTAL_VIOLATIONS: AtomicU64 = AtomicU64::new(0);

/// What to check after one scan.
#[derive(Default)]
struct Check {
    /// The exact TDO bits of the scan.
    bits: Option<Vec<bool>>,
    /// IR scan: every device's low two captured bits are 01 (lengths per device).
    ir_lens: Option<Vec<usize>>,
    user_after: Option<u32>,
    bsr_after: Option<u8>,
    what: &'static str,
}

pub struct JtagDriver {
    drv: Driver,
    tb: TimeBase,
    rep: Reporter,
    checks: Vec<Check>,
    checked: usize,
    fails: Vec<String>,
    reported: bool,
    start_ps: Ps,
    started: bool,
    wake: usize,
    tdo: usize,
    user_q: usize,
    bsr_out: usize,
    o_tck: usize,
    o_tms: usize,
    o_tdi: usize,
    o_trst: usize,
    o_done: usize,
    o_fail: usize,
    pins: Pins,
}

fn lsb(v: u64, n: usize) -> Vec<bool> {
    Driver::bits(v, n)
}

impl JtagDriver {
    fn build(init: &Init<'_>) -> (Driver, Vec<Check>) {
        let devices = param(init, "DEVICES", 1) as usize;
        let ids = [param(init, "ID0", 0x1CA7_C14B) as u32, param(init, "ID1", 0x2B5F_3077) as u32];
        let bsr_in = param(init, "BSR_IN", 0xA6) as u8;
        let n = init.plusarg("JTAG_N=").and_then(|v| v.parse::<u32>().ok()).unwrap_or(param(init, "N", 8) as u32);
        let seed = init.plusarg("JTAG_SEED=").and_then(|v| v.parse::<u64>().ok()).unwrap_or(param(init, "SEED", 1) as u64);
        let mut rng = Rng::new(seed);
        let mut d = Driver::new(DriverCfg { half: param(init, "HALF_PS", 50_000) as Ps });
        let mut checks: Vec<Check> = Vec::new();
        let irs = vec![4usize; devices];

        // 1. reset, read the identification registers: the device next to TDO comes out first
        d.reset();
        d.dr_scan(&vec![false; 32 * devices]);
        let mut want = Vec::new();
        for dev in (0..devices).rev() {
            want.extend(lsb(u64::from(ids[dev]), 32));
        }
        checks.push(Check { bits: Some(want), what: "IDCODE read after reset", ..Check::default() });

        // 2. every device to BYPASS: the instruction registers capture 01, then a 1 reaches TDO after `devices` clocks
        let all_ones: Vec<(u64, usize)> = irs.iter().map(|l| (0xF, *l)).collect();
        d.ir_scan(&Driver::chain_bits(&all_ones));
        checks.push(Check { ir_lens: Some(irs.clone()), what: "IR capture", ..Check::default() });
        let mut pat = vec![false; devices + 8];
        pat[0] = true;
        pat[3] = true;
        d.dr_scan(&pat);
        let mut want = vec![false; devices + 8];
        for (i, p) in pat.iter().enumerate() {
            if i + devices < want.len() {
                want[i + devices] = *p;
            }
        }
        checks.push(Check { bits: Some(want), what: "BYPASS delay", ..Check::default() });

        // 3. the user register of each device in turn: write random values, read the previous ones back
        for dev in 0..devices {
            let mut ir: Vec<(u64, usize)> = irs.iter().map(|l| (0xF, *l)).collect();
            ir[dev] = (0x3, 4);
            d.ir_scan(&Driver::chain_bits(&ir));
            checks.push(Check { ir_lens: Some(irs.clone()), what: "IR capture", ..Check::default() });
            let mut prev = 0u32;
            for _ in 0..n {
                let v = (rng.next_u64() >> 16) as u32;
                let parts: Vec<(u64, usize)> = (0..devices).map(|k| if k == dev { (u64::from(v), 32) } else { (0, 1) }).collect();
                d.dr_scan(&Driver::chain_bits(&parts));
                let mut want = Vec::new();
                for k in (0..devices).rev() {
                    if k == dev {
                        want.extend(lsb(u64::from(prev), 32));
                    } else {
                        want.push(false);
                    }
                }
                checks.push(Check { bits: Some(want), user_after: (dev == 0).then_some(v), what: "USER register", ..Check::default() });
                prev = v;
            }
        }

        // 4. boundary-scan register of the RTL TAP: SAMPLE captures the pins and preloads, EXTEST drives the outputs
        for (ir_code, name) in [(0x1u64, "SAMPLE/PRELOAD"), (0x0, "EXTEST")] {
            let mut ir: Vec<(u64, usize)> = irs.iter().map(|l| (0xF, *l)).collect();
            ir[0] = (ir_code, 4);
            d.ir_scan(&Driver::chain_bits(&ir));
            checks.push(Check { ir_lens: Some(irs.clone()), what: "IR capture", ..Check::default() });
            for _ in 0..n.min(4) {
                let v = rng.byte();
                let parts: Vec<(u64, usize)> = (0..devices).map(|k| if k == 0 { (u64::from(v), 8) } else { (0, 1) }).collect();
                d.dr_scan(&Driver::chain_bits(&parts));
                let mut want = Vec::new();
                for k in (0..devices).rev() {
                    if k == 0 {
                        want.extend(lsb(u64::from(bsr_in), 8));
                    } else {
                        want.push(false);
                    }
                }
                checks.push(Check { bits: Some(want), bsr_after: Some(v), what: name, ..Check::default() });
            }
        }

        // 5. back to the identification register through Test-Logic-Reset
        d.reset();
        d.dr_scan(&vec![false; 32 * devices]);
        let mut want = Vec::new();
        for dev in (0..devices).rev() {
            want.extend(lsb(u64::from(ids[dev]), 32));
        }
        checks.push(Check { bits: Some(want), what: "IDCODE read after the second reset", ..Check::default() });
        (d, checks)
    }
}

impl Foreign for JtagDriver {
    const CLOCKED: bool = false;

    fn new(init: &Init<'_>) -> Self {
        let (drv, checks) = JtagDriver::build(init);
        JtagDriver {
            drv,
            tb: TimeBase::new(init),
            rep: Reporter::new("JTAG", init),
            checks,
            checked: 0,
            fails: Vec::new(),
            reported: false,
            start_ps: param(init, "START_PS", 2_000_000) as Ps,
            started: false,
            wake: idx_in(init, "wake"),
            tdo: idx_in(init, "tdo"),
            user_q: idx_in(init, "user_q"),
            bsr_out: idx_in(init, "bsr_out"),
            o_tck: idx_out(init, "tck"),
            o_tms: idx_out(init, "tms"),
            o_tdi: idx_out(init, "tdi"),
            o_trst: idx_out(init, "trst_n"),
            o_done: idx_out(init, "done"),
            o_fail: idx_out(init, "fail"),
            pins: Pins::default(),
        }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        io.set_output(self.o_tck, 0);
        io.set_output(self.o_tms, 1);
        io.set_output(self.o_tdi, 0);
        io.set_output(self.o_trst, 1);
        io.set_output(self.o_done, 0);
        io.set_output(self.o_fail, 0);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        let w = bit(io, self.wake, false);
        self.tb.guard(io, "JTAG driver", w);
        let t = self.tb.ps(io);
        if t >= self.start_ps {
            self.started = true;
            let tdo = bit(io, self.tdo, false);
            self.pins = self.drv.eval(t, tdo);
            while self.checked < self.drv.scans.len() {
                let i = self.checked;
                self.checked += 1;
                let scan = self.drv.scans[i].clone();
                let (user, bsr) = (val(io, self.user_q) as u32, val(io, self.bsr_out) as u8);
                let c = &self.checks[i];
                if let Some(want) = &c.bits
                    && &scan.bits != want
                {
                    self.fails.push(format!("scan {i} ({}): TDO bits {:?}, expected {:?}", c.what, scan.bits.iter().map(|b| u8::from(*b)).collect::<Vec<_>>(), want.iter().map(|b| u8::from(*b)).collect::<Vec<_>>()));
                }
                if let Some(lens) = &c.ir_lens {
                    let caps = Driver::split_chain(&scan, lens);
                    if caps.iter().any(|v| v & 3 != 1) {
                        self.fails.push(format!("scan {i} ({}): the instruction registers captured {caps:x?}, their low bits must be 01", c.what));
                    }
                }
                if let Some(u) = c.user_after
                    && user != u
                {
                    self.fails.push(format!("scan {i} ({}): the RTL user register holds {user:#010x}, expected {u:#010x}", c.what));
                }
                if let Some(b) = c.bsr_after
                    && bsr != b
                {
                    self.fails.push(format!("scan {i} ({}): the RTL bsr_out is {bsr:#04x}, expected {b:#04x}", c.what));
                }
            }
        }
        let finished = self.started && self.drv.idle() && self.checked == self.checks.len();
        if finished && !self.reported {
            self.reported = true;
            if self.fails.is_empty() {
                io.print(&format!("JTAG E2E PASS [{}] scans={} cycles={} t={} ps\n", self.rep.name, self.checks.len(), self.drv.cycles, t));
            } else {
                io.print(&format!("JTAG E2E FAIL [{}]: {} mismatches, first: {}\n", self.rep.name, self.fails.len(), self.fails[0]));
            }
        }
        io.set_output(self.o_tck, u64::from(self.pins.tck));
        io.set_output(self.o_tms, u64::from(self.pins.tms));
        io.set_output(self.o_tdi, u64::from(self.pins.tdi));
        io.set_output(self.o_trst, 1);
        io.set_output(self.o_done, u64::from(self.reported));
        io.set_output(self.o_fail, u64::from(!self.fails.is_empty()));
    }
}

// ---------------------------------------------------------------------------------------------------------------- model TAP

pub struct JtagTap {
    tap: Tap,
    tb: TimeBase,
    wake: usize,
    tck: usize,
    tms: usize,
    tdi: usize,
    trst: usize,
    o_tdo: usize,
    o_oe: usize,
}

impl Foreign for JtagTap {
    const CLOCKED: bool = false;

    fn new(init: &Init<'_>) -> Self {
        let mut c = TapCfg::reference(param(init, "IDCODE", 0x2B5F_3077) as u32);
        c.tdo_delay = param(init, "TDO_DELAY_PS", 0) as Ps;
        JtagTap {
            tap: Tap::new(c),
            tb: TimeBase::new(init),
            wake: idx_in(init, "wake"),
            tck: idx_in(init, "tck"),
            tms: idx_in(init, "tms"),
            tdi: idx_in(init, "tdi"),
            trst: idx_in(init, "trst_n"),
            o_tdo: idx_out(init, "tdo"),
            o_oe: idx_out(init, "tdo_oe"),
        }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        io.set_output(self.o_tdo, 0);
        io.set_output(self.o_oe, 0);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        let w = bit(io, self.wake, false);
        self.tb.guard(io, "JTAG TAP", w);
        let t = self.tb.ps(io);
        let p = Pins { tck: bit(io, self.tck, false), tms: bit(io, self.tms, true), tdi: bit(io, self.tdi, false), trst_n: bit(io, self.trst, true) };
        let o = self.tap.eval(t, p);
        io.set_output(self.o_tdo, u64::from(o.tdo));
        io.set_output(self.o_oe, u64::from(o.oe));
    }
}

// ---------------------------------------------------------------------------------------------------------------- monitor

pub struct JtagMonitor {
    ck: Checker,
    rep: Reporter,
    tb: TimeBase,
    wake: usize,
    tck: usize,
    tms: usize,
    tdi: usize,
    tdo: usize,
    oe: usize,
    o_viol: usize,
    done: bool,
}

impl Foreign for JtagMonitor {
    const CLOCKED: bool = false;

    fn new(init: &Init<'_>) -> Self {
        LIVE_MON.fetch_add(1, Ordering::SeqCst);
        let mut cfg = CheckerCfg::new(param(init, "IR_TOTAL", 4) as usize, param(init, "DEVICES", 1) as usize);
        // the foreign model sees every pin at the granularity of the wake clock: a TDO change that follows TCK by one evaluation is
        // not a violation of the 10 ns tCO of the checker defaults when the wake period is 10 ns
        cfg.tco_max = param(init, "TCO_MAX_PS", 10_000) as Ps;
        JtagMonitor {
            ck: Checker::new(cfg),
            rep: Reporter::new("JTAG", init),
            tb: TimeBase::new(init),
            wake: idx_in(init, "wake"),
            tck: idx_in(init, "tck"),
            tms: idx_in(init, "tms"),
            tdi: idx_in(init, "tdi"),
            tdo: idx_in(init, "tdo"),
            oe: idx_in(init, "tdo_oe"),
            o_viol: idx_out(init, "viol"),
            done: false,
        }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        io.set_output(self.o_viol, 0);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        let w = bit(io, self.wake, false);
        self.tb.guard(io, "JTAG monitor", w);
        let unknown = io.input_has_x(self.tck) || io.input_has_x(self.tms);
        if !unknown {
            let t = self.tb.ps(io);
            self.ck.eval(t, bit(io, self.tck, false), bit(io, self.tms, true), bit(io, self.tdi, false), bit(io, self.tdo, false), bit(io, self.oe, false));
            for v in self.ck.take_violations() {
                self.rep.violation(io, &v);
            }
        }
        io.set_output(self.o_viol, self.rep.total);
    }
}

impl Drop for JtagMonitor {
    fn drop(&mut self) {
        if self.done {
            return;
        }
        self.done = true;
        TOTAL_VIOLATIONS.fetch_add(self.rep.total, Ordering::SeqCst);
        if LIVE_MON.fetch_sub(1, Ordering::SeqCst) == 1 {
            println!("JTAG VIOLATIONS: {}", TOTAL_VIOLATIONS.load(Ordering::SeqCst));
        }
    }
}
