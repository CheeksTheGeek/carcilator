// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! I2C foreign modules: [`I2cController`] (scripted traffic with a scoreboard against the `periph` register-block model),
//! [`I2cTarget`] (model target: register block or EEPROM) and [`I2cMonitor`] (the bus checker).
//!
//! Ports (all 1 bit unless noted): inputs `wake`, `scl`, `sda` (the resolved bus); outputs `scl_lo`, `sda_lo` (pull low, the testbench
//! wire-ANDs them), controller `done` `fail`, monitor `viol[31:0]`.
//!
//! Controller parameters: `MODE` 0 Standard / 1 Fast / 2 Fast-mode Plus / 3 Hs 100 pF / 4 Hs 400 pF, `HZ`, `SCRIPT` 0 register
//! block (`ADDR`, registers `REG_LO..=REG_HI`, `GC` general calls, `N` transactions, `SEED`), 1 EEPROM (24C02 or 24C256 by `BIG`),
//! `START_PS`, `WAKE_PS`, `TIME_UNIT_FS`. Plusargs: `+I2C_FAULT=<tlow|thigh|thdsta|tsusta|tsusto|tbuf|tsudat|thddat>` (move one
//! controller timing to its minimum minus 1 ps), `+I2C_SEED=n`, `+I2C_N=n`.
//!
//! Hs-mode (UM10204 5.3): parameter `HS` of the controller and of the monitor (0 none, 1 Hs-mode at 100 pF / 3.4 MHz, 2 at 400 pF /
//! 1.7 MHz; `HSHZ` overrides the SCLH frequency): every second transaction of the register script is run as `S code A Sr ... P`
//! (the code at the F/S speed of `MODE` / `HZ`, the rest at Hs timing, back to F/S at the STOP) and the monitor is a dual checker.
//! `HSBASE` (0, or 4 for the second controller of a two-controller bus): the controller codes used are `HSBASE + 0..3`, so the two never send the same code.
//! Hs faults: `+I2C_FAULT=hsratio` (SCLH HIGH = LOW instead of 1:2: I2C-T11), `hscode2` (a second controller code after the Sr:
//! I2C-P8), `hsstay` (Hs timing is kept after the STOP: the next F/S transfer breaks the F/S rules, I2C-T3).

use crate::common::{Reporter, TimeBase, bit, idx_in, idx_out, param};
use carcilator_rt::foreign::{Foreign, Init, Io};
use periph::i2c::controller::{Bus, Cmd, Controller, ControllerCfg, Txn, TxnResult};
use periph::i2c::target::{Behavior, Target, TargetCfg};
use periph::i2c::{Checker, Eeprom, Mode, RegBlock, Timing};
use periph::{Ps, Rng};
use std::sync::atomic::{AtomicU64, Ordering};

static LIVE_MON: AtomicU64 = AtomicU64::new(0);
static TOTAL_VIOLATIONS: AtomicU64 = AtomicU64::new(0);

fn mode_of(m: i64) -> Mode {
    match m {
        0 => Mode::Standard,
        1 => Mode::Fast,
        2 => Mode::FastPlus,
        3 => Mode::Hs100,
        4 => Mode::Hs400,
        _ => panic!("i2c: MODE {m} (want 0..4)"),
    }
}

// ---------------------------------------------------------------------------------------------------------------- controller

#[derive(Clone, Debug, Default)]
struct Expect {
    acks: Vec<bool>,
    data: Vec<u8>,
}

enum Script {
    /// Register-block traffic, expectations precomputed against the reference model; `hs[i]`: transaction i runs in Hs-mode.
    Regs { exp: Vec<Expect>, hs: Vec<bool> },
    Eeprom(EepromScript),
}

struct EepromScript {
    mem: Vec<u8>,
    page: usize,
    big: bool,
    rng: Rng,
    ops_left: u32,
    state: EState,
    lo: usize,
    data: Vec<u8>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum EState {
    Start,
    Writing,
    Polling,
    Reading,
}

pub struct I2cController {
    ctrl: Controller,
    tb: TimeBase,
    rep: Reporter,
    script: Script,
    pushed: bool,
    processed: usize,
    start_ps: Ps,
    fails: Vec<String>,
    reported: bool,
    wake: usize,
    scl: usize,
    sda: usize,
    o_scl: usize,
    o_sda: usize,
    o_done: usize,
    o_fail: usize,
    addr: u8,
    total_txns: usize,
    polls: u64,
}

/// Move one controller timing below its minimum by `m` ps. A model driven through a `wake` clock runs up to one wake period late,
/// so a fault of 1 ps would be masked (and a late model never violates a minimum): the Carcilator runs use two wake periods.
fn apply_fault(cfg: &mut ControllerCfg, name: &str, m: Ps) {
    let t = cfg.timing;
    match name {
        "tlow" => cfg.scl_low = t.tlow - m,
        "thigh" => cfg.scl_high = t.thigh - m,
        "thdsta" => cfg.hd_sta = t.thd_sta - m,
        "tsusta" => cfg.su_sta = t.tsu_sta - m,
        "tsusto" => cfg.su_sto = t.tsu_sto - m,
        "tbuf" => cfg.bus_free = t.tbuf - m,
        // data change so late that fewer than tSU;DAT remain before the SCL rise (and later than tVD;DAT max: the run asserts
        // tSU;DAT is among the rules reported)
        "tsudat" => {
            cfg.hd_dat = cfg.scl_low - (t.tsu_dat - m);
            cfg.su_dat = 0;
        }
        "thddat" => cfg.hd_dat = t.thd_dat_max.or(t.tvd_dat_max).map_or(cfg.hd_dat, |x| x + m),
        "hsratio" => {
            if let Some(h) = cfg.hs.as_mut() {
                h.scl_high = h.scl_low;
            }
        }
        "hsstay" => cfg.hs_sticky = true,
        // a script fault: handled where the Hs transactions are built
        "hscode2" => {}
        other => panic!("i2c: unknown +I2C_FAULT={other}"),
    }
}

impl I2cController {
    fn regs_script(init: &Init<'_>, addr: u8) -> (Vec<Txn>, Vec<Expect>) {
        let seed = init.plusarg("I2C_SEED=").and_then(|v| v.parse().ok()).unwrap_or(param(init, "SEED", 1) as u64);
        let n = init.plusarg("I2C_N=").and_then(|v| v.parse().ok()).unwrap_or(param(init, "N", 40) as u32);
        let lo = param(init, "REG_LO", 0) as u8;
        let hi = param(init, "REG_HI", 15) as u8;
        let gc = param(init, "GC", 0) != 0;
        let mut rng = Rng::new(seed);
        let mut reference = RegBlock::new();
        let (mut txns, mut exp) = (Vec::new(), Vec::new());
        let push = |t: Txn, e: Expect, txns: &mut Vec<Txn>, exp: &mut Vec<Expect>| {
            txns.push(t);
            exp.push(e);
        };
        // first: the ID register, a known answer independent of the reference
        if lo == 0 {
            push(Txn::write_read(addr, &[0], 1), Expect { acks: vec![true, true, true], data: vec![RegBlock::ID] }, &mut txns, &mut exp);
            reference.select(0, 0, false);
            reference.write(0, 0);
            reference.select(0, 0, true);
            reference.read(0);
        }
        for i in 0..n {
            let span = (hi - lo + 1) as u64;
            let ptr = lo + rng.below(span) as u8;
            let room = (hi - ptr + 1) as usize;
            let kind = rng.below(10);
            if kind < 4 {
                let k = 1 + rng.below(room.min(4) as u64) as usize;
                let data: Vec<u8> = (0..k).map(|_| rng.byte()).collect();
                reference.select(0, 0, false);
                reference.write(0, ptr);
                for d in &data {
                    reference.write(0, *d);
                }
                let acks = vec![true; 2 + k];
                let mut w = vec![ptr];
                w.extend(&data);
                push(Txn::write(addr, &w), Expect { acks, data: vec![] }, &mut txns, &mut exp);
            } else if kind < 9 {
                let k = 1 + rng.below(room.min(5) as u64) as usize;
                reference.select(0, 0, false);
                reference.write(0, ptr);
                reference.select(0, 0, true);
                let data: Vec<u8> = (0..k).map(|_| reference.read(0)).collect();
                push(Txn::write_read(addr, &[ptr], k), Expect { acks: vec![true; 3], data }, &mut txns, &mut exp);
            } else if gc && i % 5 == 0 {
                // a general call reset (single-controller scripts only: it clears every register)
                reference.general_call(0, 0, 0x06);
                push(Txn::general_call(&[0x06]), Expect { acks: vec![true, true], data: vec![] }, &mut txns, &mut exp);
            } else {
                // an address nobody has: NACK, then the controller sends a STOP
                push(Txn::write(addr ^ 0x40, &[1, 2]), Expect { acks: vec![false], data: vec![] }, &mut txns, &mut exp);
            }
        }
        (txns, exp)
    }
}

impl Foreign for I2cController {
    const CLOCKED: bool = false;

    fn new(init: &Init<'_>) -> Self {
        let mode = mode_of(param(init, "MODE", 1));
        let hz = param(init, "HZ", 400_000) as u64;
        let mut cfg = ControllerCfg::new(mode, hz);
        let hs = param(init, "HS", 0);
        if hs != 0 {
            let (hm, dhz) = if hs == 2 { (Mode::Hs400, 1_700_000) } else { (Mode::Hs100, 3_400_000) };
            let hshz = param(init, "HSHZ", 0);
            cfg = cfg.with_hs(hm, if hshz > 0 { hshz as u64 } else { dhz });
        }
        if let Some(f) = init.plusarg("I2C_FAULT=") {
            apply_fault(&mut cfg, f, 2 * param(init, "WAKE_PS", 1).max(1) as Ps);
        }
        let addr = param(init, "ADDR", 0x2A) as u8;
        let mut initial = Vec::new();
        let script = match param(init, "SCRIPT", 0) {
            0 => {
                let (mut txns, exp) = I2cController::regs_script(init, addr);
                let mut hs_flags = vec![false; txns.len()];
                if hs != 0 {
                    let code2 = init.plusarg("I2C_FAULT=") == Some("hscode2");
                    for (i, t) in txns.iter_mut().enumerate() {
                        // every second transaction in Hs-mode (not the general call: its second byte is a command)
                        if i % 2 == 0 && t.cmds.get(1) != Some(&Cmd::Write(0)) {
                            // two controllers on one bus use disjoint code ranges (UM10204 5.3.1: every controller has its own code, XXX, to arbitrate on)
                            *t = t.clone().into_hs(param(init, "HSBASE", 0) as u8 + ((i / 2) & 3) as u8);
                            if code2 {
                                t.cmds.splice(3..3, [Cmd::HsCode(0x0A), Cmd::Start]);
                            }
                            hs_flags[i] = true;
                        }
                    }
                }
                initial = txns;
                Script::Regs { exp, hs: hs_flags }
            }
            1 => {
                let big = param(init, "BIG", 0) != 0;
                Script::Eeprom(EepromScript {
                    mem: vec![0xFF; if big { 32 * 1024 } else { 256 }],
                    page: if big { 64 } else { 8 },
                    big,
                    rng: Rng::new(param(init, "SEED", 1) as u64),
                    ops_left: init.plusarg("I2C_N=").and_then(|v| v.parse().ok()).unwrap_or(param(init, "N", 12) as u32),
                    state: EState::Start,
                    lo: 0,
                    data: Vec::new(),
                })
            }
            s => panic!("i2c: SCRIPT {s}"),
        };
        let mut c = I2cController {
            ctrl: Controller::new(cfg),
            tb: TimeBase::new(init),
            rep: Reporter::new("I2C", init),
            script,
            pushed: false,
            processed: 0,
            start_ps: param(init, "START_PS", 2_000_000) as u64,
            fails: Vec::new(),
            reported: false,
            wake: idx_in(init, "wake"),
            scl: idx_in(init, "scl"),
            sda: idx_in(init, "sda"),
            o_scl: idx_out(init, "scl_lo"),
            o_sda: idx_out(init, "sda_lo"),
            o_done: idx_out(init, "done"),
            o_fail: idx_out(init, "fail"),
            addr,
            total_txns: 0,
            polls: 0,
        };
        c.total_txns = initial.len();
        for t in initial {
            c.ctrl.push(t);
        }
        c
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        io.set_output(self.o_scl, 0);
        io.set_output(self.o_sda, 0);
        io.set_output(self.o_done, 0);
        io.set_output(self.o_fail, 0);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        let w = bit(io, self.wake, false);
        let name = self.rep.name.clone();
        self.tb.guard(io, &format!("I2C controller {name}"), w);
        let t = self.tb.ps(io);
        let bus = Bus { scl: bit(io, self.scl, true), sda: bit(io, self.sda, true) };
        let drive = if t >= self.start_ps {
            if !self.pushed {
                self.pushed = true;
                self.kick_eeprom();
            }
            let d = self.ctrl.eval(t, bus);
            self.consume(t);
            d
        } else {
            Default::default()
        };
        let finished = self.pushed && self.ctrl.idle() && self.script_done();
        if finished && !self.reported {
            self.reported = true;
            if self.fails.is_empty() {
                io.print(&format!(
                    "I2C E2E PASS [{}] txns={} arb_lost={} polls={} t={} ps\n",
                    self.rep.name,
                    self.ctrl.results.len(),
                    self.ctrl.arb_lost_total,
                    self.polls,
                    t
                ));
            } else {
                io.print(&format!("I2C E2E FAIL [{}]: {} mismatches, first: {}\n", self.rep.name, self.fails.len(), self.fails[0]));
            }
        }
        io.set_output(self.o_scl, u64::from(drive.scl_lo));
        io.set_output(self.o_sda, u64::from(drive.sda_lo));
        io.set_output(self.o_done, u64::from(finished));
        io.set_output(self.o_fail, u64::from(!self.fails.is_empty()));
    }
}

impl I2cController {
    fn script_done(&self) -> bool {
        match &self.script {
            Script::Regs { exp, .. } => self.processed >= exp.len(),
            Script::Eeprom(e) => e.ops_left == 0 && e.state == EState::Start,
        }
    }

    fn fail(&mut self, msg: String) {
        self.fails.push(msg);
    }

    fn consume(&mut self, t: Ps) {
        while self.processed < self.ctrl.results.len() {
            let r = self.ctrl.results[self.processed].clone();
            let idx = self.processed;
            self.processed += 1;
            match &mut self.script {
                Script::Regs { exp, hs } => {
                    let e = exp[idx].clone();
                    if hs[idx] && (r.hs_code_acked || r.hs_switch_at.is_none()) {
                        self.fails.push(format!("txn {idx}: the Hs-mode switch did not happen (code acknowledged: {})", r.hs_code_acked));
                    }
                    if r.acks != e.acks {
                        self.fail(format!("txn {idx}: acks {:?}, expected {:?}", r.acks, e.acks));
                    } else if r.data != e.data {
                        self.fail(format!("txn {idx}: read {:02x?}, expected {:02x?}", r.data, e.data));
                    }
                }
                Script::Eeprom(_) => self.eeprom_result(t, r),
            }
        }
    }

    fn kick_eeprom(&mut self) {
        if let Script::Eeprom(e) = &self.script
            && e.ops_left > 0
        {
            self.eeprom_next();
        }
    }

    fn eeprom_next(&mut self) {
        let Script::Eeprom(e) = &mut self.script else { return };
        let a = self.addr;
        let a = if a == 0x2A { 0x50 } else { a };
        match e.state {
            EState::Start => {
                let size = e.mem.len();
                let k = 1 + e.rng.below(e.page as u64 + 2) as usize; // sometimes more than a page: the wrap is part of the check
                let start = e.rng.below(size as u64) as usize;
                e.lo = start;
                e.data = (0..k).map(|_| e.rng.byte()).collect();
                let mut w = if e.big { vec![(start >> 8) as u8, start as u8] } else { vec![start as u8] };
                w.extend(&e.data);
                // the mirror: bytes wrap inside the page
                let mut p = start;
                for d in &e.data {
                    e.mem[p] = *d;
                    p = (p & !(e.page - 1)) | ((p + 1) & (e.page - 1));
                }
                e.state = EState::Writing;
                self.ctrl.push(Txn::write(a, &w));
            }
            EState::Writing | EState::Polling => {
                e.state = EState::Polling;
                let w = if e.big { vec![(e.lo >> 8) as u8, e.lo as u8] } else { vec![e.lo as u8] };
                self.ctrl.push(Txn::write(a, &w));
            }
            EState::Reading => {
                // read back the window the write touched, from its page start (covers the wrap)
                let start = e.lo & !(e.page - 1);
                let w = if e.big { vec![(start >> 8) as u8, start as u8] } else { vec![start as u8] };
                self.ctrl.push(Txn::write_read(a, &w, e.page));
            }
        }
    }

    fn eeprom_result(&mut self, _t: Ps, r: TxnResult) {
        let state = match &self.script {
            Script::Eeprom(e) => e.state,
            Script::Regs { .. } => return,
        };
        match state {
            EState::Writing => {
                if r.acks.iter().any(|a| !*a) {
                    self.fail(format!("EEPROM write NACKed: {:?}", r.acks));
                }
                self.eeprom_next();
            }
            EState::Polling => {
                self.polls += 1;
                if r.nacked {
                    // still in the write cycle (the address poll was NACKed): poll again
                    self.eeprom_next();
                } else {
                    if let Script::Eeprom(e) = &mut self.script {
                        e.state = EState::Reading;
                    }
                    self.eeprom_next();
                }
            }
            EState::Reading => {
                let Script::Eeprom(e) = &mut self.script else { return };
                let start = e.lo & !(e.page - 1);
                let want: Vec<u8> = e.mem[start..start + e.page].to_vec();
                e.ops_left -= 1;
                e.state = EState::Start;
                let more = e.ops_left > 0;
                if r.data != want {
                    self.fail(format!("EEPROM page at {start:#x}: read {:02x?}, expected {want:02x?}", r.data));
                }
                if more {
                    self.eeprom_next();
                }
            }
            EState::Start => {}
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------- target

enum AnyTarget {
    Regs(Target<RegBlock>),
    Eeprom(Target<Eeprom>),
}

pub struct I2cTarget {
    t: AnyTarget,
    tb: TimeBase,
    wake: usize,
    scl: usize,
    sda: usize,
    o_scl: usize,
    o_sda: usize,
}

impl Foreign for I2cTarget {
    const CLOCKED: bool = false;

    fn new(init: &Init<'_>) -> Self {
        let addr = param(init, "ADDR", 0x2A) as u8;
        let mut cfg = TargetCfg::seven(addr);
        cfg.sda_delay = param(init, "SDA_DELAY_PS", 0) as Ps;
        cfg.general_call = param(init, "GC", 0) != 0;
        let stretch = param(init, "STRETCH_PS", 0) as Ps;
        let t = match param(init, "KIND", 0) {
            0 => {
                let mut r = RegBlock::new();
                r.stretch = stretch;
                AnyTarget::Regs(Target::new(cfg, r))
            }
            k => {
                let mut e = if k == 2 { Eeprom::c256() } else { Eeprom::c02() };
                e.twc = param(init, "TWC_PS", 200_000_000) as Ps;
                AnyTarget::Eeprom(Target::new(cfg, e))
            }
        };
        I2cTarget {
            t,
            tb: TimeBase::new(init),
            wake: idx_in(init, "wake"),
            scl: idx_in(init, "scl"),
            sda: idx_in(init, "sda"),
            o_scl: idx_out(init, "scl_lo"),
            o_sda: idx_out(init, "sda_lo"),
        }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        io.set_output(self.o_scl, 0);
        io.set_output(self.o_sda, 0);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        let w = bit(io, self.wake, false);
        self.tb.guard(io, "I2C target", w);
        let t = self.tb.ps(io);
        let bus = Bus { scl: bit(io, self.scl, true), sda: bit(io, self.sda, true) };
        let d = match &mut self.t {
            AnyTarget::Regs(x) => x.eval(t, bus),
            AnyTarget::Eeprom(x) => x.eval(t, bus),
        };
        io.set_output(self.o_scl, u64::from(d.scl_lo));
        io.set_output(self.o_sda, u64::from(d.sda_lo));
    }
}

// ---------------------------------------------------------------------------------------------------------------- monitor

pub struct I2cMonitor {
    ck: Checker,
    rep: Reporter,
    tb: TimeBase,
    wake: usize,
    scl: usize,
    sda: usize,
    o_viol: usize,
    done: bool,
    quiet_stats: bool,
}

impl Foreign for I2cMonitor {
    const CLOCKED: bool = false;

    fn new(init: &Init<'_>) -> Self {
        let fs = Timing::for_mode(mode_of(param(init, "MODE", 1)));
        let mut ck = match param(init, "HS", 0) {
            0 => Checker::new(fs),
            h => Checker::new_dual(fs, Timing::for_mode(if h == 2 { Mode::Hs400 } else { Mode::Hs100 })),
        };
        ck.assume_no_stretch = param(init, "ASSUME_NO_STRETCH", 1) != 0;
        LIVE_MON.fetch_add(1, Ordering::SeqCst);
        I2cMonitor {
            ck,
            rep: Reporter::new("I2C", init),
            tb: TimeBase::new(init),
            wake: idx_in(init, "wake"),
            scl: idx_in(init, "scl"),
            sda: idx_in(init, "sda"),
            o_viol: idx_out(init, "viol"),
            done: false,
            quiet_stats: init.test_plusarg("I2C_STATS"),
        }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        io.set_output(self.o_viol, 0);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        let w = bit(io, self.wake, false);
        self.tb.guard(io, "I2C monitor", w);
        let t = self.tb.ps(io);
        self.ck.eval(t, bit(io, self.scl, true), bit(io, self.sda, true));
        for v in self.ck.take_violations() {
            self.rep.violation(io, &v);
        }
        self.ck.events.clear();
        io.set_output(self.o_viol, self.rep.total);
    }
}

impl Drop for I2cMonitor {
    fn drop(&mut self) {
        if self.done {
            return;
        }
        self.done = true;
        TOTAL_VIOLATIONS.fetch_add(self.rep.total, Ordering::SeqCst);
        if self.quiet_stats {
            println!("I2C STATS [{}] violations {}", self.rep.name, self.rep.total);
        }
        if LIVE_MON.fetch_sub(1, Ordering::SeqCst) == 1 {
            println!("I2C VIOLATIONS: {}", TOTAL_VIOLATIONS.load(Ordering::SeqCst));
        }
    }
}
