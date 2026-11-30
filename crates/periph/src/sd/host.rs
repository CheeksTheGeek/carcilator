// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The pin-level SD host: generates CLK, drives CMD / DAT (and DAT3 as chip select in SPI mode) and executes the steps of a
//! [`Script`] (`scripts.rs`): commands, block reads and block writes, in SD bus mode (1 or 4 bit) and in SPI mode.
//!
//! Like the card it works on rising clock edges: at edge k it samples CMD and DAT (what the card launched at k - 1) and launches the
//! next bit, which appears `skew` after the edge. Counting conventions are those of `docs/ref/sd/README.md`. The host can inject the
//! one-step faults of `fault.rs`.

use super::card::block_cycles;
use super::cmds::timing::*;
use super::cmds::{Resp, SpiResp, lookup};
use super::crc::{Crc16, crc16, crc16_wide, frame_crc7};
use super::fault::Fault;
use super::{Bus, Drive};
use crate::Ps;
use std::collections::VecDeque;

#[derive(Clone, Debug)]
pub struct HostCfg {
    /// Half period of the data transfer clock (20 ns: 25 MHz).
    pub half_ps: Ps,
    /// Half period of the identification clock (1.25 us: 400 kHz).
    pub ident_half_ps: Ps,
    /// Host output delay after the rising edge.
    pub skew: Ps,
    /// Time of the first clock edge.
    pub start_ps: Ps,
    pub powerup_clocks: u32,
    /// Clocks between a response end bit and the next command (NRC) and between commands without a response (NCC).
    pub nrc: u32,
    pub ncc: u32,
    /// Clocks between the write command's response and the first data bit (NWR) / bytes (SPI).
    pub nwr: u32,
    pub resp_timeout: u32,
    /// Clocks (SPI: bytes) to wait for read data and for busy to end.
    pub data_timeout: u32,
    pub busy_timeout: u32,
    /// Faults fire from the command with this number on (the init commands first run clean).
    pub fault_after: u32,
    /// Stimulus (not a fault under test): send the command with this number (0-based) with a wrong CRC7.
    pub bad_crc_at: Option<u32>,
    /// Stimulus: stop the clock this many clocks (+2) after every response (the clock-stop boundary of the 8 trailing clocks).
    pub clk_stop: Option<u32>,
    /// Stimulus: the clock's (high, low) time in ps while the data transfer clock (`true`) or the identification clock (`false`) runs.
    pub clk_override: Option<(Ps, Ps, bool)>,
}

impl Default for HostCfg {
    fn default() -> HostCfg {
        HostCfg {
            half_ps: 20_000,
            ident_half_ps: 1_250_000,
            skew: 8_000,
            start_ps: 1_000_000,
            powerup_clocks: 80,
            nrc: NRC_MIN,
            ncc: NCC_MIN,
            nwr: NWR_MIN,
            resp_timeout: NCR_MAX + 8,
            data_timeout: 200_000,
            busy_timeout: 2_000_000,
            fault_after: 8,
            bad_crc_at: None,
            clk_stop: None,
            clk_override: None,
        }
    }
}

/// What a script asks the host to do.
#[derive(Clone, Debug)]
pub enum Step {
    /// Idle clocks.
    Clocks(u32),
    /// Switch the clock: `true` the data transfer clock, `false` the identification clock.
    FastClock(bool),
    /// Set the DAT bus width the host expects (after ACMD6).
    Bus4(bool),
    /// A command; the response (and the busy signal of an R1b) is collected. `app`: an application command (sent as is, CMD55 is
    /// a step of its own). `cs`: chip select low during the command: selects SPI mode with CMD0 and from then on the host talks SPI.
    Cmd { idx: u8, arg: u32, app: bool, cs: bool },
    /// A command whose response is not collected (a deselecting CMD7: only the selected card answers it).
    Raw { idx: u8, arg: u32 },
    /// A read command followed by `blocks` data blocks of `len` bytes; `stop`: CMD12 follows (multiple block read).
    Read { idx: u8, arg: u32, app: bool, len: usize, blocks: u32, stop: bool },
    /// A write command followed by the blocks of `data` (512 bytes each, 16 for CMD27); `stop`: CMD12 or the stop tran token follows.
    Write { idx: u8, arg: u32, data: Vec<u8>, blk: usize, stop: bool },
}

/// A decoded response.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Outcome {
    pub idx: u8,
    /// Nothing answered within the time-out.
    pub timeout: bool,
    /// SD bus: the frame's CRC7 was right (R3 and R2 are checked against their own rules: `reg_ok`).
    pub crc_ok: bool,
    /// R1 / R6 / R7 / R3 argument field (R1: the status; R6: RCA and status bits; R3: the OCR).
    pub arg: u32,
    pub reg: u128,
    pub reg_ok: bool,
    /// SPI mode: the response bytes (R1, R2: two, R3 / R7: five).
    pub spi: Vec<u8>,
    /// Data read from the card, all blocks concatenated, and whether every CRC16 matched.
    pub data: Vec<u8>,
    pub data_ok: bool,
    /// SPI: an error token instead of a data block.
    pub err_token: Option<u8>,
    /// CRC status (SD: 3 bits 010 / 101, SPI: the data response token) of each written block.
    pub wr_status: Vec<u8>,
    /// SD bus mode: the busy period after the response was seen to end.
    pub busy_clks: u32,
}

impl Outcome {
    /// SPI R1 byte.
    pub fn r1(&self) -> u8 {
        self.spi.first().copied().unwrap_or(0xff)
    }
    /// SPI R3 / R7 32-bit field.
    pub fn spi_arg(&self) -> u32 {
        if self.spi.len() >= 5 { u32::from_be_bytes([self.spi[1], self.spi[2], self.spi[3], self.spi[4]]) } else { 0 }
    }
}

/// A script produces the steps, one at a time, looking at the outcome of the previous one.
pub trait Script: Send {
    fn next(&mut self, last: Option<&Outcome>) -> Option<Step>;
    /// What the script found wrong (mismatches against its expectations).
    fn problems(&self) -> Vec<String> {
        Vec::new()
    }
}

#[derive(Clone, Debug)]
enum Ph {
    Fetch,
    /// SPI: chip select low for this many clocks (a transaction that is not a whole number of bytes), then high.
    CsPartial(u32),
    Gap(u32, Box<Ph>),
    /// Idle clocks, then fetch.
    Clocks(u32),
    /// Command bits are being sent; the end bit was launched when the queue ran empty.
    SdSend(Cur),
    SdResp { cur: Cur, waited: u32, bits: Vec<bool>, need: usize },
    SdBusy { cur: Cur, waited: u32 },
    SdRdWait { cur: Cur, waited: u32 },
    SdRdData { cur: Cur, cyc: Vec<u8> },
    SdWrStart { cur: Cur },
    SdWrSend { cur: Cur },
    SdWrStatus { cur: Cur, waited: u32, bits: Vec<u8> },
    SdWrBusy { cur: Cur, waited: u32 },
    // ---- SPI: byte phases, advanced when a received byte completes
    SpiRun(Cur, Sp),
}

#[derive(Clone, Debug)]
enum Sp {
    /// Command bytes going out.
    Cmd { left: u32 },
    WaitR1 { n: u32 },
    Extra { left: u32 },
    WaitTok { n: u32 },
    RdData { buf: Vec<u8>, need: usize },
    WrFill { left: u32 },
    WrSend { left: u32 },
    WaitResp { n: u32 },
    WrBusy { n: u32 },
    StopFill,
    StopBusy { n: u32 },
    BusyPoll { n: u32 },
}

#[derive(Clone, Debug)]
struct Cur {
    step: Step,
    out: Outcome,
    blk: u32,
    internal: bool,
    /// Data cycles sampled while the response was still on the CMD line (a card that answers a read faster than NAC = response length).
    pre: Option<Vec<u8>>,
}

pub struct Host {
    pub cfg: HostCfg,
    script: Box<dyn Script>,
    pub fault: Fault,
    fired: bool,
    ph: Ph,
    inject: VecDeque<Step>,
    last: Option<Outcome>,
    pub outcomes: Vec<Outcome>,
    pub internal: Vec<Outcome>,
    // clock
    clk: bool,
    next_toggle: Ps,
    started: bool,
    fast: bool,
    // outputs
    cq: VecDeque<bool>,
    dq: VecDeque<(u8, u8)>,
    cs_low: bool,
    cur: Drive,
    pend: Option<(Ps, Drive)>,
    prev_clk: Option<bool>,
    pub spi: bool,
    pub bus4: bool,
    pub edges: u64,
    pub cmds_sent: u32,
    spi_n: u32,
    spi_rx: u8,
    done: bool,
    stopped: Option<Ps>,
    pub finished: bool,
    resp_edges_since: u32,
    spi_crc: bool,
    stop_in: Option<u32>,
    cs_glitch: Option<u32>,
    cs_force_high: bool,
}

impl Host {
    pub fn new(cfg: HostCfg, script: Box<dyn Script>) -> Host {
        let pu = cfg.powerup_clocks;
        let start = cfg.start_ps;
        Host {
            cfg,
            script,
            fault: Fault::None,
            fired: false,
            ph: Ph::Clocks(pu),
            inject: VecDeque::new(),
            last: None,
            outcomes: Vec::new(),
            internal: Vec::new(),
            clk: false,
            next_toggle: start,
            started: false,
            fast: false,
            cq: VecDeque::new(),
            dq: VecDeque::new(),
            cs_low: false,
            cur: Drive::default(),
            pend: None,
            prev_clk: None,
            spi: false,
            bus4: false,
            edges: 0,
            cmds_sent: 0,
            spi_n: 0,
            spi_rx: 0,
            done: false,
            stopped: None,
            finished: false,
            resp_edges_since: 0,
            spi_crc: false,
            stop_in: None,
            cs_glitch: None,
            cs_force_high: false,
        }
    }

    pub fn set_fault(&mut self, f: Fault) {
        self.fault = f;
        self.fired = false;
        if f == Fault::NoPowerUpClocks {
            self.ph = Ph::Clocks(10);
        }
        if f == Fault::FastIdentClk {
            self.fast = false;
        }
    }

    fn hit(&mut self, f: Fault) -> bool {
        if self.fault != f {
            return false;
        }
        if f.persistent() {
            return true;
        }
        if self.fired || self.cmds_sent < self.cfg.fault_after {
            return false;
        }
        self.fired = true;
        true
    }

    /// Fire a fault that is not tied to the command count (power-up, the first command).
    fn hit_now(&mut self, f: Fault) -> bool {
        if self.fault != f || self.fired {
            return false;
        }
        self.fired = true;
        true
    }

    /// What the script found wrong.
    pub fn problems(&self) -> Vec<String> {
        self.script.problems()
    }

    pub fn clk_high(&self) -> bool {
        self.clk
    }

    /// Evaluate at time `t` with the resolved bus; returns the clock level and what the host drives.
    pub fn eval(&mut self, t: Ps, bus: &Bus) -> (bool, Drive) {
        // clock toggles due
        let mut guard = 0;
        while !self.done_clock() && t >= self.next_toggle && guard < 8 {
            guard += 1;
            let at = self.next_toggle;
            if self.clk {
                self.clk = false;
                let low = self.low_ps();
                self.next_toggle = at + low;
            } else {
                self.clk = true;
                let high = self.high_ps();
                self.next_toggle = at + high;
                self.started = true;
                self.on_edge(at, bus);
            }
        }
        if let Some((due, d)) = self.pend
            && t >= due
        {
            self.cur = d;
            self.pend = None;
        }
        self.prev_clk = Some(self.clk);
        (self.clk, self.cur)
    }

    fn done_clock(&self) -> bool {
        self.finished && self.cq.is_empty() && self.dq.is_empty() && self.done
    }

    pub fn wake(&self) -> Option<Ps> {
        if self.done_clock() {
            return None;
        }
        Some(self.pend.map_or(self.next_toggle, |p| p.0.min(self.next_toggle)))
    }

    fn half(&self) -> Ps {
        if self.fast { self.cfg.half_ps } else { self.cfg.ident_half_ps }
    }

    fn period(&self) -> Ps {
        let mut p = 2 * self.half();
        if self.fault == Fault::FastClk && self.fast {
            p = 30_000;
        }
        if self.fault == Fault::FastIdentClk && !self.fast {
            p = 2 * self.cfg.half_ps;
        }
        p
    }

    fn high_ps(&self) -> Ps {
        if let Some((hi, _, fast)) = self.cfg.clk_override
            && fast == self.fast
        {
            return hi;
        }
        let p = self.period();
        match self.fault {
            Fault::ClkHighShort => 8_000,
            Fault::ClkLowShort => p - 8_000,
            _ => p / 2,
        }
        .max(1)
    }

    fn low_ps(&self) -> Ps {
        if let Some((_, lo, fast)) = self.cfg.clk_override
            && fast == self.fast
        {
            return lo;
        }
        let p = self.period();
        let l = match self.fault {
            Fault::ClkHighShort => p - 8_000,
            Fault::ClkLowShort => 8_000,
            _ => p / 2,
        };
        // a clock stop (the Clk8 fault): the clock stays low for a long time right after a response
        if let Some(s) = self.stopped {
            return s.max(l);
        }
        l
    }

    // ------------------------------------------------------------------------------------------------------------- edge logic

    fn on_edge(&mut self, t: Ps, bus: &Bus) {
        self.edges += 1;
        self.stopped = None;
        if let Some(n) = self.stop_in {
            if n == 0 {
                self.stop_in = None;
                self.stopped = Some(50_000_000);
            } else {
                self.stop_in = Some(n - 1);
            }
        }
        self.cs_force_high = false;
        if let Some(n) = self.cs_glitch {
            if n == 0 {
                self.cs_glitch = None;
                self.cs_force_high = true;
            } else {
                self.cs_glitch = Some(n - 1);
            }
        }
        self.run_phase(bus);
        // launch
        let mut d = Drive::default();
        if let Some(b) = self.cq.pop_front() {
            d.cmd = b;
            d.cmd_oe = true;
        }
        if let Some((v, oe)) = self.dq.pop_front() {
            d.dat = v;
            d.dat_oe = oe;
        }
        // chip select: DAT3, driven low (SD mode: only around CMD0 that selects SPI mode), high between SPI transactions
        if self.cs_low && !self.cs_force_high {
            d.dat &= !8;
            d.dat_oe |= 8;
        } else if self.spi {
            d.dat |= 8;
            d.dat_oe |= 8;
        }
        if d != self.cur {
            let mut skew = self.cfg.skew;
            if self.fault == Fault::SetupShort {
                skew = self.period() - 3_000;
            } else if self.fault == Fault::HoldShort {
                skew = 2_000;
            }
            if skew == 0 {
                self.cur = d;
                self.pend = None;
            } else {
                if let Some((_, p)) = self.pend {
                    self.cur = p;
                }
                self.pend = Some((t + skew, d));
            }
        } else {
            self.pend = None;
        }
    }

    fn fetch(&mut self) -> Option<Cur> {
        if self.fault == Fault::SpiIdleCmd && self.spi && !self.fired && self.cmds_sent >= 1 {
            self.fired = true;
            self.inject.push_back(Step::Cmd { idx: 13, arg: 0, app: false, cs: false });
        }
        if self.hit(Fault::HostDatIdle) && !self.spi {
            self.dq.push_back((0, 1));
        }
        if self.hit(Fault::HostDat1Drive) && !self.spi && !self.bus4 {
            self.dq.push_back((2, 2));
        }
        let step = if let Some(s) = self.inject.pop_front() {
            Some((s, true))
        } else {
            let last = self.last.take();
            self.script.next(last.as_ref()).map(|s| (s, false))
        };
        step.map(|(step, internal)| Cur { step, out: Outcome::default(), blk: 0, internal, pre: None })
    }

    fn finish(&mut self, mut cur: Cur) {
        if let Step::Cmd { idx, .. } | Step::Read { idx, .. } | Step::Write { idx, .. } | Step::Raw { idx, .. } = cur.step {
            cur.out.idx = idx;
        }
        if cur.internal {
            self.internal.push(cur.out);
        } else {
            self.outcomes.push(cur.out.clone());
            self.last = Some(cur.out);
        }
    }

    fn run_phase(&mut self, bus: &Bus) {
        loop {
            let ph = std::mem::replace(&mut self.ph, Ph::Fetch);
            match ph {
                Ph::Fetch => {
                    if self.spi && self.hit(Fault::SpiCsMisaligned) {
                        self.ph = Ph::CsPartial(4);
                        continue;
                    }
                    let Some(cur) = self.fetch() else {
                        self.finished = true;
                        self.done = true;
                        self.ph = Ph::Fetch;
                        return;
                    };
                    match cur.step.clone() {
                        Step::Clocks(n) => {
                            self.finish(cur);
                            self.ph = Ph::Clocks(n);
                        }
                        Step::FastClock(f) => {
                            self.fast = f;
                            self.finish(cur);
                            self.ph = Ph::Fetch;
                            continue;
                        }
                        Step::Bus4(b) => {
                            self.bus4 = b;
                            self.finish(cur);
                            self.ph = Ph::Fetch;
                            continue;
                        }
                        Step::Cmd { idx, arg, app, cs } => self.start_cmd(cur, idx, arg, app, cs),
                        Step::Raw { idx, arg } => self.start_cmd(cur, idx, arg, false, false),
                        Step::Read { idx, arg, app, .. } => self.start_cmd(cur, idx, arg, app, false),
                        Step::Write { idx, arg, .. } => self.start_cmd(cur, idx, arg, false, false),
                    }
                    return;
                }
                Ph::CsPartial(n) => {
                    if n == 0 {
                        self.cs_low = false;
                        self.ph = Ph::Gap(TRAILING_CLOCKS, Box::new(Ph::Fetch));
                        continue;
                    }
                    self.cs_low = true;
                    self.ph = Ph::CsPartial(n - 1);
                    return;
                }
                Ph::Clocks(n) => {
                    if n == 0 {
                        self.ph = Ph::Fetch;
                        continue;
                    }
                    self.ph = Ph::Clocks(n - 1);
                    return;
                }
                Ph::Gap(n, next) => {
                    if n == 0 {
                        self.ph = *next;
                        continue;
                    }
                    self.ph = Ph::Gap(n - 1, next);
                    return;
                }
                Ph::SdSend(cur) => {
                    if !self.cq.is_empty() {
                        self.ph = Ph::SdSend(cur);
                        return;
                    }
                    // this edge samples the command's end bit
                    self.cs_low = false;
                    self.cmds_sent += 1;
                    let (idx, app, cs) = match cur.step {
                        Step::Cmd { idx, app, cs, .. } => (idx, app, cs),
                        Step::Raw { idx, .. } => (idx, false, false),
                        Step::Read { idx, app, .. } => (idx, app, false),
                        Step::Write { idx, .. } => (idx, false, false),
                        _ => unreachable!(),
                    };
                    if cs && idx == 0 {
                        // SPI entry: from here on the card speaks SPI
                        self.spi = true;
                        self.cs_low = true;
                        self.spi_n = 0;
                        self.ph = Ph::SpiRun(cur, Sp::WaitR1 { n: 0 });
                        return;
                    }
                    let def = lookup(idx, app, true);
                    let resp = if matches!(cur.step, Step::Raw { .. }) { Resp::None } else { def.map_or(Resp::None, |d| d.resp) };
                    match resp {
                        Resp::None => {
                            let gap = if self.hit_now(Fault::NccShort) && idx == 0 { self.cfg.ncc - 4 } else { self.cfg.ncc };
                            self.finish(cur);
                            self.ph = Ph::Gap(gap, Box::new(Ph::Fetch));
                        }
                        r => {
                            let need = if r == Resp::R2 { 136 } else { 48 };
                            self.resp_edges_since = 0;
                            self.ph = Ph::SdResp { cur, waited: 0, bits: Vec::new(), need };
                        }
                    }
                    continue;
                }
                Ph::SdResp { mut cur, mut waited, mut bits, need } => {
                    let b = bus.cmd;
                    if matches!(cur.step, Step::Read { .. }) {
                        let mask = if self.bus4 { 0xf } else { 1 };
                        if let Some(p) = cur.pre.as_mut() {
                            p.push(bus.dat & mask);
                        } else if bus.dat & 1 == 0 {
                            cur.pre = Some(vec![bus.dat & mask]);
                        }
                    }
                    if bits.is_empty() {
                        if !b {
                            bits.push(false);
                        } else {
                            waited += 1;
                            if waited > self.cfg.resp_timeout {
                                cur.out.timeout = true;
                                self.finish(cur);
                                self.ph = Ph::Gap(self.cfg.nrc, Box::new(Ph::Fetch));
                                return;
                            }
                        }
                        self.ph = Ph::SdResp { cur, waited, bits, need };
                        return;
                    }
                    bits.push(b);
                    if bits.len() < need {
                        self.ph = Ph::SdResp { cur, waited, bits, need };
                        return;
                    }
                    self.parse_resp(&mut cur, &bits);
                    let (idx, app) = match cur.step {
                        Step::Cmd { idx, app, .. } => (idx, app),
                        Step::Read { idx, app, .. } => (idx, app),
                        Step::Write { idx, .. } => (idx, false),
                        _ => (0, false),
                    };
                    let def = lookup(idx, app, true);
                    let is_busy = def.is_some_and(|d| d.resp == Resp::R1b);
                    if is_busy {
                        self.ph = Ph::SdBusy { cur, waited: 0 };
                        return;
                    }
                    self.after_resp(cur);
                    continue;
                }
                Ph::SdBusy { mut cur, waited } => {
                    if bus.dat & 1 != 0 {
                        self.after_resp(cur);
                        continue;
                    }
                    cur.out.busy_clks += 1;
                    if waited > self.cfg.busy_timeout {
                        cur.out.timeout = true;
                        self.finish(cur);
                        self.ph = Ph::Gap(self.cfg.nrc, Box::new(Ph::Fetch));
                        return;
                    }
                    self.ph = Ph::SdBusy { cur, waited: waited + 1 };
                    return;
                }
                Ph::SdRdWait { mut cur, waited } => {
                    if bus.dat & 1 == 0 {
                        self.ph = Ph::SdRdData { cur, cyc: Vec::new() };
                        // the start bit is this sample
                        if let Ph::SdRdData { cyc, .. } = &mut self.ph {
                            cyc.push(bus.dat & if self.bus4 { 0xf } else { 1 });
                        }
                        return;
                    }
                    if waited > self.cfg.data_timeout {
                        cur.out.timeout = true;
                        self.finish(cur);
                        self.ph = Ph::Gap(self.cfg.nrc, Box::new(Ph::Fetch));
                        return;
                    }
                    self.ph = Ph::SdRdWait { cur, waited: waited + 1 };
                    return;
                }
                Ph::SdRdData { mut cur, mut cyc } => {
                    let len = match cur.step {
                        Step::Read { len, .. } => len,
                        _ => 512,
                    };
                    let wide = self.bus4;
                    cyc.push(bus.dat & if wide { 0xf } else { 1 });
                    let need = 1 + if wide { len * 2 } else { len * 8 } + 16 + 1;
                    if cyc.len() < need {
                        self.ph = Ph::SdRdData { cur, cyc };
                        return;
                    }
                    let (data, ok) = decode_block(&cyc, len, wide);
                    cur.out.data.extend_from_slice(&data);
                    cur.out.data_ok = if cur.blk == 0 { ok } else { cur.out.data_ok && ok };
                    cur.blk += 1;
                    let (blocks, stop) = match cur.step {
                        Step::Read { blocks, stop, .. } => (blocks, stop),
                        _ => (1, false),
                    };
                    if cur.blk < blocks {
                        self.ph = Ph::SdRdWait { cur, waited: 0 };
                        return;
                    }
                    if stop {
                        self.inject.push_back(Step::Cmd { idx: 12, arg: 0, app: false, cs: false });
                    }
                    self.finish(cur);
                    // the next command: at least NRC after the end bit of the last block
                    self.ph = Ph::Gap(self.cfg.nrc, Box::new(Ph::Fetch));
                    return;
                }
                Ph::SdWrStart { mut cur } => {
                    self.send_block(&mut cur);
                    self.ph = Ph::SdWrSend { cur };
                    continue;
                }
                Ph::SdWrSend { cur } => {
                    if !self.dq.is_empty() {
                        self.ph = Ph::SdWrSend { cur };
                        return;
                    }
                    // the end bit was sampled at this edge: the CRC status follows two clocks later
                    self.ph = Ph::SdWrStatus { cur, waited: 0, bits: Vec::new() };
                    return;
                }
                Ph::SdWrStatus { mut cur, waited, mut bits } => {
                    let b = bus.dat & 1;
                    if bits.is_empty() {
                        if b == 0 {
                            bits.push(0);
                        } else if waited > 16 {
                            cur.out.timeout = true;
                            self.finish(cur);
                            self.ph = Ph::Gap(self.cfg.nrc, Box::new(Ph::Fetch));
                            return;
                        }
                        self.ph = Ph::SdWrStatus { cur, waited: waited + 1, bits };
                        return;
                    }
                    bits.push(b);
                    if bits.len() < 5 {
                        self.ph = Ph::SdWrStatus { cur, waited, bits };
                        return;
                    }
                    let st = (bits[1] << 2) | (bits[2] << 1) | bits[3];
                    cur.out.wr_status.push(st);
                    self.ph = Ph::SdWrBusy { cur, waited: 0 };
                    return;
                }
                Ph::SdWrBusy { mut cur, waited } => {
                    let more = cur.blk + 1 < wr_blocks(&cur.step) && cur.out.wr_status.last() == Some(&2);
                    if waited == 0 && more && self.hit(Fault::WriteWhileBusy) {
                        // the host does not wait for the end of the busy signal
                        self.next_block_or_end(cur);
                        return;
                    }
                    if bus.dat & 1 != 0 {
                        self.next_block_or_end(cur);
                        return;
                    }
                    if waited > self.cfg.busy_timeout {
                        cur.out.timeout = true;
                        self.finish(cur);
                        self.ph = Ph::Gap(self.cfg.nrc, Box::new(Ph::Fetch));
                        return;
                    }
                    cur.out.busy_clks += 1;
                    self.ph = Ph::SdWrBusy { cur, waited: waited + 1 };
                    return;
                }
                Ph::SpiRun(cur, sp) => {
                    self.spi_edge(cur, sp, bus);
                    return;
                }
            }
        }
    }

    fn next_block_or_end(&mut self, mut cur: Cur) {
        cur.blk += 1;
        let (total, stop) = match &cur.step {
            Step::Write { data, blk, stop, .. } => (data.len() / blk, *stop),
            _ => (1, false),
        };
        let accepted = cur.out.wr_status.last() == Some(&2);
        if (cur.blk as usize) < total && accepted {
            // the next block follows at once: its start bit is launched on the edge after the busy signal ended
            self.send_block(&mut cur);
            self.ph = Ph::SdWrSend { cur };
            return;
        }
        if stop {
            self.inject.push_back(Step::Cmd { idx: 12, arg: 0, app: false, cs: false });
        }
        self.finish(cur);
        self.ph = Ph::Gap(self.cfg.nrc, Box::new(Ph::Fetch));
    }

    fn nrc_gap(&mut self) -> u32 {
        if self.hit(Fault::NrcShort) { self.cfg.nrc - 1 } else { self.cfg.nrc }
    }

    /// After a response (and its busy signal) of a read or write command: the data phase, else the end of the step.
    fn after_resp(&mut self, mut cur: Cur) {
        if self.hit(Fault::ClockStop) {
            self.stop_in = Some(3);
        } else if let Some(n) = self.cfg.clk_stop {
            self.stop_in = Some(n);
        }
        match cur.step.clone() {
            Step::Read { .. } if !cur.out.timeout => {
                if let Some(p) = cur.pre.take() {
                    self.ph = Ph::SdRdData { cur, cyc: p };
                } else {
                    self.ph = Ph::SdRdWait { cur, waited: 0 };
                }
            }
            Step::Write { .. } if !cur.out.timeout => {
                let gap = if self.hit(Fault::NwrShort) { self.cfg.nwr - 1 } else { self.cfg.nwr };
                self.ph = Ph::Gap(gap, Box::new(Ph::SdWrStart { cur }));
            }
            _ => {
                let g = self.nrc_gap();
                self.finish(cur);
                self.ph = Ph::Gap(g, Box::new(Ph::Fetch));
            }
        }
    }

    fn parse_resp(&mut self, cur: &mut Cur, bits: &[bool]) {
        let v = |lo: usize, n: usize| bits[lo..lo + n].iter().fold(0u64, |a, &b| (a << 1) | u64::from(b));
        if bits.len() == 136 {
            let mut reg = 0u128;
            for &b in &bits[8..135] {
                reg = (reg << 1) | u128::from(b);
            }
            reg = (reg << 1) | 1;
            cur.out.reg = reg;
            cur.out.reg_ok = super::regs::crc_ok(reg);
            cur.out.crc_ok = cur.out.reg_ok;
            return;
        }
        cur.out.arg = v(8, 32) as u32;
        let idx = v(2, 6) as u8;
        let crc = v(40, 7) as u8;
        cur.out.crc_ok = frame_crc7(false, idx, cur.out.arg) == crc || crc == 0x7f && idx == 0x3f;
    }

    fn start_cmd(&mut self, mut cur: Cur, idx: u8, arg: u32, app: bool, cs: bool) {
        if self.spi {
            self.start_spi_cmd(cur, idx, arg, app);
            return;
        }
        let mut frame_crc = frame_crc7(true, idx, arg);
        if self.cfg.bad_crc_at == Some(self.cmds_sent) {
            frame_crc ^= 1;
        }
        if self.hit(Fault::CmdBadCrc) {
            frame_crc ^= 1;
        }
        let tx = !self.hit(Fault::CmdTxBit0);
        let end = !self.hit(Fault::CmdEndBit0);
        let mut bits = vec![false, tx];
        for i in (0..6).rev() {
            bits.push((idx >> i) & 1 != 0);
        }
        for i in (0..32).rev() {
            bits.push((arg >> i) & 1 != 0);
        }
        for i in (0..7).rev() {
            bits.push((frame_crc >> i) & 1 != 0);
        }
        bits.push(end);
        self.cq.extend(bits);
        self.cs_low = cs;
        cur.out.idx = idx;
        let _ = app;
        self.ph = Ph::SdSend(cur);
    }

    fn send_block(&mut self, cur: &mut Cur) {
        let (data, blk) = match &cur.step {
            Step::Write { data, blk, .. } => (data.clone(), *blk),
            _ => return,
        };
        let i = cur.blk as usize;
        let chunk = &data[i * blk..(i + 1) * blk];
        let wide = self.bus4;
        let mut cyc = block_cycles(chunk, wide);
        let n = cyc.len();
        if wide && self.hit(Fault::HostDatStartSkew) {
            cyc[0] = 0xe;
        }
        if self.hit(Fault::HostDatEndBit0) {
            cyc[n - 1] = if wide { 0xe } else { 0 };
        }
        if self.hit(Fault::HostDatBadCrc) {
            cyc[n - 5] ^= 1;
        }
        let oe = if wide { 0xf } else { 1 };
        for c in cyc {
            self.dq.push_back((c, oe));
        }
    }

    // ------------------------------------------------------------------------------------------------------------- SPI mode

    fn spi_push(&mut self, b: u8) {
        for i in (0..8).rev() {
            self.cq.push_back((b >> i) & 1 != 0);
        }
    }

    fn start_spi_cmd(&mut self, mut cur: Cur, idx: u8, arg: u32, _app: bool) {
        self.cs_low = true;
        self.spi_n = 0;
        let crc_needed = idx == 0 || idx == 8 || self.spi_crc;
        let mut crc = frame_crc7(true, idx, arg);
        if self.cfg.bad_crc_at == Some(self.cmds_sent) {
            crc ^= 1;
        }
        if crc_needed && self.hit(Fault::SpiCmdBadCrc) {
            crc ^= 1;
        }
        if idx == 59 {
            self.spi_crc = arg & 1 != 0;
        }
        let mut b0 = 0x40 | idx;
        if self.hit(Fault::SpiCmdStart0) {
            b0 = 0x80 | idx;
        }
        let mut b5 = (crc << 1) | 1;
        if self.hit(Fault::SpiCmdEnd0) {
            b5 &= !1;
        }
        self.spi_push(b0);
        for b in arg.to_be_bytes() {
            self.spi_push(b);
        }
        self.spi_push(b5);
        cur.out.idx = idx;
        self.ph = Ph::SpiRun(cur, Sp::Cmd { left: 6 });
    }

    /// Advance the SPI byte machine on every edge: collect eight samples into a byte, then act.
    fn spi_edge(&mut self, cur: Cur, sp: Sp, bus: &Bus) {
        self.spi_rx = (self.spi_rx << 1) | (bus.dat & 1);
        self.spi_n += 1;
        if self.spi_n < 8 {
            self.ph = Ph::SpiRun(cur, sp);
            return;
        }
        self.spi_n = 0;
        let rx = self.spi_rx;
        self.spi_byte(cur, sp, rx);
    }

    #[allow(clippy::too_many_lines)]
    fn spi_byte(&mut self, mut cur: Cur, sp: Sp, rx: u8) {
        let (idx, step) = (cur.out.idx, cur.step.clone());
        let spi_resp = lookup(idx, matches!(step, Step::Cmd { app: true, .. } | Step::Read { app: true, .. }), true).and_then(|d| d.spi);
        match sp {
            Sp::Cmd { left } => {
                if left > 1 {
                    self.ph = Ph::SpiRun(cur, Sp::Cmd { left: left - 1 });
                } else {
                    self.cmds_sent += 1;
                    self.ph = Ph::SpiRun(cur, Sp::WaitR1 { n: 0 });
                }
            }
            Sp::WaitR1 { n } => {
                if rx != 0xff {
                    cur.out.spi.push(rx);
                    let extra = match spi_resp {
                        Some(SpiResp::R2) => 1,
                        Some(SpiResp::R3 | SpiResp::R7) => 4,
                        _ => 0,
                    };
                    if idx == 0 && matches!(step, Step::Cmd { cs: true, .. }) {
                        // SPI entry: the card answered in SPI mode
                    }
                    if extra > 0 {
                        self.ph = Ph::SpiRun(cur, Sp::Extra { left: extra });
                    } else {
                        self.spi_after_resp(cur);
                    }
                } else if n >= 16 {
                    cur.out.timeout = true;
                    self.spi_finish(cur);
                } else {
                    self.ph = Ph::SpiRun(cur, Sp::WaitR1 { n: n + 1 });
                }
            }
            Sp::Extra { left } => {
                cur.out.spi.push(rx);
                if left > 1 {
                    self.ph = Ph::SpiRun(cur, Sp::Extra { left: left - 1 });
                } else {
                    self.spi_after_resp(cur);
                }
            }
            Sp::WaitTok { n } => {
                if rx == 0xfe {
                    let len = match step {
                        Step::Read { len, .. } => len,
                        _ => 512,
                    };
                    self.ph = Ph::SpiRun(cur, Sp::RdData { buf: Vec::new(), need: len + 2 });
                } else if rx != 0xff {
                    cur.out.err_token = Some(rx);
                    self.spi_finish(cur);
                } else if n >= self.cfg.data_timeout {
                    cur.out.timeout = true;
                    self.spi_finish(cur);
                } else {
                    self.ph = Ph::SpiRun(cur, Sp::WaitTok { n: n + 1 });
                }
            }
            Sp::RdData { mut buf, need } => {
                buf.push(rx);
                if buf.len() < need {
                    self.ph = Ph::SpiRun(cur, Sp::RdData { buf, need });
                    return;
                }
                let len = need - 2;
                let ok = crc16(&buf[..len]) == u16::from_be_bytes([buf[len], buf[len + 1]]);
                cur.out.data.extend_from_slice(&buf[..len]);
                cur.out.data_ok = if cur.blk == 0 { ok } else { cur.out.data_ok && ok };
                cur.blk += 1;
                let blocks = match step {
                    Step::Read { blocks, .. } => blocks,
                    _ => 1,
                };
                if cur.blk < blocks {
                    if self.hit(Fault::SpiCmdWhileRead) {
                        // a command in the middle of a multiple block read
                        self.spi_push(0x40 | 13);
                        for b in [0u8, 0, 0, 0] {
                            self.spi_push(b);
                        }
                        self.spi_push((frame_crc7(true, 13, 0) << 1) | 1);
                    }
                    self.ph = Ph::SpiRun(cur, Sp::WaitTok { n: 0 });
                } else {
                    if matches!(step, Step::Read { stop: true, .. }) {
                        self.inject.push_back(Step::Cmd { idx: 12, arg: 0, app: false, cs: false });
                    }
                    self.spi_finish(cur);
                }
            }
            Sp::WrFill { left } => {
                if left > 1 {
                    self.spi_push(0xff);
                    self.ph = Ph::SpiRun(cur, Sp::WrFill { left: left - 1 });
                } else {
                    self.spi_send_block(&mut cur);
                    self.ph = Ph::SpiRun(cur, Sp::WrSend { left: 0 });
                }
            }
            Sp::WrSend { left } => {
                let _ = left;
                // the bytes of the block were queued up front: wait until they are out
                if self.cq.is_empty() {
                    self.ph = Ph::SpiRun(cur, Sp::WaitResp { n: 0 });
                } else {
                    self.ph = Ph::SpiRun(cur, Sp::WrSend { left: 0 });
                }
            }
            Sp::WaitResp { n } => {
                if rx != 0xff {
                    cur.out.wr_status.push(rx);
                    self.ph = Ph::SpiRun(cur, Sp::WrBusy { n: 0 });
                } else if n > 16 {
                    cur.out.timeout = true;
                    self.spi_finish(cur);
                } else {
                    self.ph = Ph::SpiRun(cur, Sp::WaitResp { n: n + 1 });
                }
            }
            Sp::WrBusy { n } => {
                if rx != 0 {
                    cur.blk += 1;
                    let (total, stop) = match &step {
                        Step::Write { data, blk, stop, .. } => (data.len() / blk, *stop),
                        _ => (1, false),
                    };
                    let accepted = cur.out.wr_status.last().is_some_and(|s| s & 0x1f == 0x05);
                    if (cur.blk as usize) < total && accepted {
                        self.spi_send_block(&mut cur);
                        self.ph = Ph::SpiRun(cur, Sp::WrSend { left: 0 });
                    } else if stop && matches!(step, Step::Write { idx: 25, .. }) {
                        self.spi_push(0xfd);
                        self.ph = Ph::SpiRun(cur, Sp::StopFill);
                    } else {
                        self.spi_finish(cur);
                    }
                } else if n >= self.cfg.busy_timeout {
                    cur.out.timeout = true;
                    self.spi_finish(cur);
                } else {
                    if n == 0 && matches!(step, Step::Write { idx: 24, .. }) && self.hit(Fault::SpiCmdWhileBusy) {
                        // a command while the card holds DO low
                        self.spi_push(0x40 | 13);
                        for b in [0u8, 0, 0, 0] {
                            self.spi_push(b);
                        }
                        self.spi_push((frame_crc7(true, 13, 0) << 1) | 1);
                    }
                    cur.out.busy_clks += 8;
                    self.ph = Ph::SpiRun(cur, Sp::WrBusy { n: n + 1 });
                }
            }
            Sp::StopFill => {
                // the byte after the stop tran token (NBR): busy may start in it
                self.ph = Ph::SpiRun(cur, Sp::StopBusy { n: 0 });
            }
            Sp::StopBusy { n } => {
                if rx != 0 && n >= 2 {
                    self.spi_finish(cur);
                } else if n >= self.cfg.busy_timeout {
                    cur.out.timeout = true;
                    self.spi_finish(cur);
                } else {
                    if rx == 0 {
                        cur.out.busy_clks += 8;
                    }
                    self.ph = Ph::SpiRun(cur, Sp::StopBusy { n: n + 1 });
                }
            }
            Sp::BusyPoll { n } => {
                if rx != 0 {
                    self.spi_finish(cur);
                } else if n >= self.cfg.busy_timeout {
                    cur.out.timeout = true;
                    self.spi_finish(cur);
                } else {
                    cur.out.busy_clks += 8;
                    self.ph = Ph::SpiRun(cur, Sp::BusyPoll { n: n + 1 });
                }
            }
        }
    }

    /// After the response bytes of an SPI command: the data phase, a busy period, or the end.
    fn spi_after_resp(&mut self, cur: Cur) {
        let step = cur.step.clone();
        let err = cur.out.r1() & 0x7e != 0;
        let spi_resp = {
            let (idx, app) = match step {
                Step::Cmd { idx, app, .. } | Step::Read { idx, app, .. } => (idx, app),
                Step::Write { idx, .. } => (idx, false),
                _ => (0, false),
            };
            lookup(idx, app, true).and_then(|d| d.spi)
        };
        match step {
            Step::Read { .. } if !err => self.ph = Ph::SpiRun(cur, Sp::WaitTok { n: 0 }),
            Step::Write { .. } if !err => {
                let fill = if self.hit(Fault::SpiNwrShort) { 0 } else { self.cfg.nwr.max(1) };
                if fill == 0 {
                    let mut cur = cur;
                    self.spi_send_block(&mut cur);
                    self.ph = Ph::SpiRun(cur, Sp::WrSend { left: 0 });
                } else {
                    self.spi_push(0xff);
                    self.ph = Ph::SpiRun(cur, Sp::WrFill { left: fill });
                }
            }
            _ if spi_resp == Some(SpiResp::R1b) => self.ph = Ph::SpiRun(cur, Sp::BusyPoll { n: 0 }),
            _ => self.spi_finish(cur),
        }
    }

    fn spi_send_block(&mut self, cur: &mut Cur) {
        let (data, blk, multi) = match &cur.step {
            Step::Write { data, blk, idx, .. } => (data.clone(), *blk, *idx == 25),
            _ => return,
        };
        let i = cur.blk as usize;
        let chunk = &data[i * blk..(i + 1) * blk];
        let mut tok = if multi { 0xfc } else { 0xfe };
        if self.hit(Fault::SpiWrongToken) {
            tok = if multi { 0xfe } else { 0xfc };
        }
        self.spi_push(tok);
        for &b in chunk {
            self.spi_push(b);
        }
        let c = crc16(chunk);
        self.spi_push((c >> 8) as u8);
        self.spi_push(c as u8);
    }

    fn spi_finish(&mut self, cur: Cur) {
        // chip select rises and the card gets its eight trailing clocks (SD-PM 5.1.8)
        self.cs_low = false;
        self.finish(cur);
        self.ph = Ph::Gap(TRAILING_CLOCKS, Box::new(Ph::Fetch));
    }
}

fn wr_blocks(s: &Step) -> u32 {
    match s {
        Step::Write { data, blk, .. } => (data.len() / blk) as u32,
        _ => 1,
    }
}

/// Decode the cycle samples of a received block (start bit first): payload bytes and whether the CRC16 of every lane and the end bit match.
pub fn decode_block(cyc: &[u8], len: usize, wide: bool) -> (Vec<u8>, bool) {
    let n_data = if wide { len * 2 } else { len * 8 };
    let mut data = vec![0u8; len];
    let body = &cyc[1..];
    let mut lane = [Crc16::default(); 4];
    let mut got = [0u16; 4];
    if wide {
        for (i, &c) in body[..n_data].iter().enumerate() {
            data[i / 2] |= if i % 2 == 0 { c << 4 } else { c & 15 };
            for (l, lc) in lane.iter_mut().enumerate() {
                lc.bit((c >> l) & 1 != 0);
            }
        }
        for &c in &body[n_data..n_data + 16] {
            for (l, g) in got.iter_mut().enumerate() {
                *g = (*g << 1) | u16::from((c >> l) & 1);
            }
        }
    } else {
        for (i, &c) in body[..n_data].iter().enumerate() {
            data[i / 8] |= (c & 1) << (7 - i % 8);
            lane[0].bit(c & 1 != 0);
        }
        for &c in &body[n_data..n_data + 16] {
            got[0] = (got[0] << 1) | u16::from(c & 1);
        }
    }
    let lanes = if wide { 4 } else { 1 };
    let end_ok = body[n_data + 16] == if wide { 0xf } else { 1 };
    let _ = crc16_wide(&[]);
    (data, end_ok && (0..lanes).all(|l| lane[l].0 == got[l]))
}
