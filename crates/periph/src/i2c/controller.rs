// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The I2C controller model (UM10204 section 3.1): START / repeated START / STOP, 7- and 10-bit addressing, bytes with
//! acknowledge, clock synchronisation and stretching (it counts tHIGH only from the instant SCL is seen HIGH), arbitration against
//! other controllers (a lost arbitration releases both lines, waits for the winner's STOP and, by default, restarts the
//! transaction), NACK handling, and the Hs-mode sequence of UM10204 5.3 (S, controller code 0000 1XXX at F/S speed, not-acknowledge,
//! switch to the Hs timing at tH, Sr, Hs transfer, STOP back to F/S; the SCLH current source is modelled as timing only: a flag
//! with the instants it is enabled and disabled). Time-driven: see the crate documentation.

use super::timing::{Mode, Timing};
use crate::{NS, Ps};
use std::collections::VecDeque;

/// Resolved bus levels (wired-AND of every pull-low output).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bus {
    pub scl: bool,
    pub sda: bool,
}

impl Default for Bus {
    fn default() -> Bus {
        Bus { scl: true, sda: true }
    }
}

/// A device's pull-low outputs (false = released).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Drive {
    pub scl_lo: bool,
    pub sda_lo: bool,
}

/// One bus command of a transaction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cmd {
    /// START, or a repeated START when a transaction is already running.
    Start,
    Stop,
    /// Write a byte and read the acknowledge.
    Write(u8),
    /// Write an Hs-mode controller code (0000 1XXX, UM10204 5.3.2) at F/S speed: no device may acknowledge it. When the controller
    /// has Hs timing ([`ControllerCfg::hs`]) the not-acknowledge is followed by the switch to Hs at tH (the next `Start` is then
    /// generated with the Hs timing and the following bytes run at SCLH speed until the STOP). The acknowledge is not in
    /// [`TxnResult::acks`]; an acknowledged code is [`TxnResult::hs_code_acked`].
    HsCode(u8),
    /// Read a byte; `ack` is the acknowledge the controller sends (false = NACK, the last byte of a read).
    Read { ack: bool },
}

/// A transaction: a command list, executed in order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Txn {
    pub cmds: Vec<Cmd>,
    /// On a NACK from a `Write`, skip to the next `Stop` (or send one).
    pub stop_on_nack: bool,
}

impl Txn {
    pub fn raw(cmds: Vec<Cmd>) -> Txn {
        Txn { cmds, stop_on_nack: true }
    }
    fn addr7(addr: u8, read: bool) -> Cmd {
        Cmd::Write((addr << 1) | u8::from(read))
    }
    /// S addr+W data... P
    pub fn write(addr: u8, data: &[u8]) -> Txn {
        let mut c = vec![Cmd::Start, Txn::addr7(addr, false)];
        c.extend(data.iter().map(|d| Cmd::Write(*d)));
        c.push(Cmd::Stop);
        Txn::raw(c)
    }
    /// S addr+R byte... P (the last byte is NACKed)
    pub fn read(addr: u8, n: usize) -> Txn {
        let mut c = vec![Cmd::Start, Txn::addr7(addr, true)];
        c.extend((0..n).map(|i| Cmd::Read { ack: i + 1 < n }));
        c.push(Cmd::Stop);
        Txn::raw(c)
    }
    /// S addr+W data... Sr addr+R byte... P
    pub fn write_read(addr: u8, wdata: &[u8], n: usize) -> Txn {
        let mut c = vec![Cmd::Start, Txn::addr7(addr, false)];
        c.extend(wdata.iter().map(|d| Cmd::Write(*d)));
        c.push(Cmd::Start);
        c.push(Txn::addr7(addr, true));
        c.extend((0..n).map(|i| Cmd::Read { ack: i + 1 < n }));
        c.push(Cmd::Stop);
        Txn::raw(c)
    }
    /// The same transaction in Hs-mode: `S code A Sr` replaces the first `S` (the controller code is `0000 1xxx`, `xxx` = `code & 7`).
    pub fn into_hs(mut self, code: u8) -> Txn {
        assert_eq!(self.cmds.first(), Some(&Cmd::Start), "an Hs transaction starts with S");
        self.cmds.splice(1..1, [Cmd::HsCode(0x08 | (code & 7)), Cmd::Start]);
        self
    }
    /// S code A Sr addr+W data... P in Hs-mode.
    pub fn hs_write(code: u8, addr: u8, data: &[u8]) -> Txn {
        Txn::write(addr, data).into_hs(code)
    }
    /// S code A Sr addr+R byte... P in Hs-mode.
    pub fn hs_read(code: u8, addr: u8, n: usize) -> Txn {
        Txn::read(addr, n).into_hs(code)
    }
    /// S code A Sr addr+W data... Sr addr+R byte... P in Hs-mode (the Sr stays in Hs-mode, UM10204 5.3.2).
    pub fn hs_write_read(code: u8, addr: u8, wdata: &[u8], n: usize) -> Txn {
        Txn::write_read(addr, wdata, n).into_hs(code)
    }
    fn hdr10(addr: u16, read: bool) -> Cmd {
        Cmd::Write(0xF0 | (((addr >> 8) as u8 & 3) << 1) | u8::from(read))
    }
    /// S 11110XX+W A1 A2 data... P (10-bit addressing)
    pub fn write10(addr: u16, data: &[u8]) -> Txn {
        let mut c = vec![Cmd::Start, Txn::hdr10(addr, false), Cmd::Write(addr as u8)];
        c.extend(data.iter().map(|d| Cmd::Write(*d)));
        c.push(Cmd::Stop);
        Txn::raw(c)
    }
    /// S 11110XX+W A1 A2 Sr 11110XX+R byte... P (UM10204 Figure 15)
    pub fn read10(addr: u16, n: usize) -> Txn {
        let mut c = vec![Cmd::Start, Txn::hdr10(addr, false), Cmd::Write(addr as u8), Cmd::Start, Txn::hdr10(addr, true)];
        c.extend((0..n).map(|i| Cmd::Read { ack: i + 1 < n }));
        c.push(Cmd::Stop);
        Txn::raw(c)
    }
    /// S 0x00 data... P (general call; the first data byte is the second byte of the general call)
    pub fn general_call(data: &[u8]) -> Txn {
        let mut c = vec![Cmd::Start, Cmd::Write(0x00)];
        c.extend(data.iter().map(|d| Cmd::Write(*d)));
        c.push(Cmd::Stop);
        Txn::raw(c)
    }
}

/// The outcome of one transaction.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TxnResult {
    /// The acknowledge of every `Write`, in order (true = ACK).
    pub acks: Vec<bool>,
    /// The bytes of every `Read`.
    pub data: Vec<u8>,
    /// How often arbitration was lost before the transaction completed.
    pub arb_lost: u32,
    /// A `Write` was NACKed.
    pub nacked: bool,
    /// An Hs-mode controller code was acknowledged (a device broke UM10204 5.3.2); no Hs-mode was entered.
    pub hs_code_acked: bool,
    /// tH: the instant the controller switched to Hs timing (SCL seen HIGH after the not-acknowledged controller code).
    pub hs_switch_at: Option<Ps>,
    pub done_at: Ps,
}

/// Controller timing: defaults from a [`Timing`] column; every field can be overridden (the negative tests do).
#[derive(Clone, Copy, Debug)]
pub struct ControllerCfg {
    pub timing: Timing,
    /// SCL LOW period generated (>= tLOW).
    pub scl_low: Ps,
    /// SCL HIGH period generated (>= tHIGH), counted from the instant SCL is seen HIGH.
    pub scl_high: Ps,
    /// SDA data change delay after the SCL fall (tHD;DAT is 0 at minimum; Hs-mode allows at most 70/150 ns).
    pub hd_dat: Ps,
    pub su_dat: Ps,
    pub hd_sta: Ps,
    pub su_sta: Ps,
    pub su_sto: Ps,
    /// Bus idle time required before a START.
    pub bus_free: Ps,
    /// Restart a transaction after losing arbitration.
    pub retry: bool,
    /// The Hs-mode timing set used after an Hs controller code (`None`: no Hs-mode, a `Cmd::HsCode` is only sent).
    pub hs: Option<HsParams>,
    /// Test hook: stay in Hs timing after the STOP (the defect "Hs-mode is not left at the STOP").
    pub hs_sticky: bool,
}

/// The controller's Hs-mode timing (Table 13 column plus the choices of a controller). Defined here: SCLH HIGH to LOW = 1 to 2
/// (UM10204 5.3.1), SDA changes 20 ns after the SCL fall.
#[derive(Clone, Copy, Debug)]
pub struct HsParams {
    pub timing: Timing,
    pub scl_low: Ps,
    pub scl_high: Ps,
    pub hd_dat: Ps,
    pub su_dat: Ps,
    pub hd_sta: Ps,
    pub su_sta: Ps,
    pub su_sto: Ps,
}

impl HsParams {
    /// Hs timing at `hz` (at most the column's fSCL max) with HIGH:LOW = 1:2, kept above the column's tHIGH / tLOW minimums.
    pub fn at(mode: Mode, hz: u64) -> HsParams {
        let timing = Timing::for_mode(mode);
        let period = 1_000_000_000_000u64 / hz.min(timing.f_scl_max_hz).max(1);
        let scl_low = (period * 2 / 3).max(timing.tlow);
        let scl_high = (period / 3).max(timing.thigh);
        HsParams { timing, scl_low, scl_high, hd_dat: 20 * NS, su_dat: timing.tsu_dat, hd_sta: timing.thd_sta, su_sta: timing.tsu_sta, su_sto: timing.tsu_sto }
    }
}

impl ControllerCfg {
    pub fn new(mode: Mode, hz: u64) -> ControllerCfg {
        let timing = Timing::for_mode(mode);
        let (scl_low, scl_high) = timing.scl_at(hz);
        let hd_dat = if timing.thd_dat_max.is_some() { 20 * NS } else { 100 * NS };
        ControllerCfg {
            timing,
            scl_low,
            scl_high,
            hd_dat,
            su_dat: timing.tsu_dat,
            hd_sta: timing.thd_sta,
            su_sta: timing.tsu_sta,
            su_sto: timing.tsu_sto,
            bus_free: timing.tbuf.max(timing.thigh),
            retry: true,
            hs: None,
            hs_sticky: false,
        }
    }
    /// An Hs-capable controller: F/S timing for the controller code and ordinary transfers, `hs_mode` timing (3.4 MHz at 100 pF,
    /// 1.7 MHz at 400 pF by default) after a controller code.
    pub fn with_hs(mut self, hs_mode: Mode, hz: u64) -> ControllerCfg {
        self.hs = Some(HsParams::at(hs_mode, hz));
        self
    }
    /// 100 kHz Standard-mode.
    pub fn standard() -> ControllerCfg {
        ControllerCfg::new(Mode::Standard, 100_000)
    }
    /// 400 kHz Fast-mode.
    pub fn fast() -> ControllerCfg {
        ControllerCfg::new(Mode::Fast, 400_000)
    }
    /// 1 MHz Fast-mode Plus.
    pub fn fast_plus() -> ControllerCfg {
        ControllerCfg::new(Mode::FastPlus, 1_000_000)
    }
    /// Hs-mode timing set used from the START (no controller-code sequence: for that use `ControllerCfg::fast().with_hs(..)` and
    /// `Txn::hs_write` etc.).
    pub fn hs(c400: bool) -> ControllerCfg {
        if c400 { ControllerCfg::new(Mode::Hs400, 1_700_000) } else { ControllerCfg::new(Mode::Hs100, 3_400_000) }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ph {
    Idle,
    WaitFree,
    StartHold { at: Ps },
    DataSet { at: Ps },
    LowWait { at: Ps },
    SclRise,
    HighWait { at: Ps },
    SrSda { at: Ps },
    SrLow { at: Ps },
    SrRise,
    SrSu { at: Ps },
    SrHold { at: Ps },
    StopSda { at: Ps },
    StopLow { at: Ps },
    StopRise,
    StopSu { at: Ps },
    Lost,
}

#[derive(Debug)]
pub struct Controller {
    pub cfg: ControllerCfg,
    queue: VecDeque<Txn>,
    cur: Option<Txn>,
    idx: usize,
    res: TxnResult,
    pub results: Vec<TxnResult>,
    ph: Ph,
    drive: Drive,
    in_txn: bool,
    t_low0: Ps,
    t_sda: Ps,
    idle_since: Option<Ps>,
    bit: u8,
    tx: u8,
    rx: u8,
    arb_since_start: u32,
    last_sda: bool,
    last_scl: bool,
    /// A START was seen on the bus and no STOP since.
    bus_busy: bool,
    start_seen_t: Option<Ps>,
    free_before_start: bool,
    stop_seen: bool,
    /// Counters of lost arbitrations over the run.
    pub arb_lost_total: u32,
    /// The not-acknowledged controller code was seen: the next repeated START switches to Hs timing at tH.
    hs_pending: bool,
    hs_on: bool,
    /// The SCLH current source is enabled (timing only: no rise time is simulated). Enabled at tH and whenever SCL is seen HIGH in
    /// Hs-mode, disabled after the repeated START, after each acknowledge bit and at the STOP (UM10204 5.3.2).
    cs: bool,
    /// Every change of the current-source flag: (time, enabled).
    pub cs_log: Vec<(Ps, bool)>,
}

impl Controller {
    pub fn new(cfg: ControllerCfg) -> Controller {
        Controller {
            cfg,
            queue: VecDeque::new(),
            cur: None,
            idx: 0,
            res: TxnResult::default(),
            results: Vec::new(),
            ph: Ph::Idle,
            drive: Drive::default(),
            in_txn: false,
            t_low0: 0,
            t_sda: 0,
            idle_since: None,
            bit: 0,
            tx: 0,
            rx: 0,
            arb_since_start: 0,
            last_sda: true,
            last_scl: true,
            bus_busy: false,
            start_seen_t: None,
            free_before_start: false,
            stop_seen: false,
            arb_lost_total: 0,
            hs_pending: false,
            hs_on: false,
            cs: false,
            cs_log: Vec::new(),
        }
    }

    /// The configuration in force: the F/S one, or with the Hs timing substituted between tH and the STOP.
    fn eff(&self) -> ControllerCfg {
        let mut c = self.cfg;
        if self.hs_on
            && let Some(h) = self.cfg.hs
        {
            c.timing = h.timing;
            c.scl_low = h.scl_low;
            c.scl_high = h.scl_high;
            c.hd_dat = h.hd_dat;
            c.su_dat = h.su_dat;
            c.hd_sta = h.hd_sta;
            c.su_sta = h.su_sta;
            c.su_sto = h.su_sto;
        }
        c
    }

    /// In Hs timing (between tH and the STOP).
    pub fn hs_active(&self) -> bool {
        self.hs_on
    }

    /// The SCLH current-source flag (timing only).
    pub fn current_source(&self) -> bool {
        self.cs
    }

    fn set_cs(&mut self, t: Ps, on: bool) {
        if self.cs != on {
            self.cs = on;
            self.cs_log.push((t, on));
        }
    }

    fn leave_hs(&mut self, t: Ps) {
        self.hs_pending = false;
        if !self.cfg.hs_sticky {
            self.hs_on = false;
        }
        self.set_cs(t, false);
    }

    pub fn push(&mut self, t: Txn) {
        self.queue.push_back(t);
    }

    /// No transaction is running or queued.
    pub fn idle(&self) -> bool {
        self.cur.is_none() && self.queue.is_empty() && self.ph == Ph::Idle
    }

    /// The earliest time the controller wants to run without a bus change.
    pub fn wake(&self) -> Option<Ps> {
        match self.ph {
            Ph::StartHold { at }
            | Ph::DataSet { at }
            | Ph::LowWait { at }
            | Ph::HighWait { at }
            | Ph::SrSda { at }
            | Ph::SrLow { at }
            | Ph::SrSu { at }
            | Ph::SrHold { at }
            | Ph::StopSda { at }
            | Ph::StopLow { at }
            | Ph::StopSu { at } => Some(at),
            Ph::Idle if self.cur.is_none() && !self.queue.is_empty() => Some(0),
            Ph::WaitFree | Ph::Lost => self.idle_since.map(|s| s + self.cfg.bus_free).filter(|_| !self.bus_busy),
            _ => None,
        }
    }

    fn cmd(&self) -> Option<Cmd> {
        self.cur.as_ref().and_then(|t| t.cmds.get(self.idx).copied())
    }

    fn finish_txn(&mut self, t: Ps) {
        let mut r = std::mem::take(&mut self.res);
        r.done_at = t;
        self.results.push(r);
        self.cur = None;
        self.in_txn = false;
        self.ph = Ph::Idle;
    }

    /// Move to the next command of the running transaction (SCL is LOW at `t_low0`, or the bus is idle for a first START).
    fn next_cmd(&mut self, t: Ps) {
        if self.cur.is_none() {
            let Some(txn) = self.queue.pop_front() else {
                self.ph = Ph::Idle;
                return;
            };
            self.cur = Some(txn);
            self.idx = 0;
            self.res = TxnResult::default();
            self.res.arb_lost = 0;
            self.arb_since_start = 0;
        }
        let Some(c) = self.cmd() else {
            // command list ended without a STOP: leave the bus as it is (SCL held LOW)
            self.finish_txn(t);
            self.in_txn = false;
            return;
        };
        self.bit = 0;
        match c {
            Cmd::Start if !self.in_txn => self.ph = Ph::WaitFree,
            Cmd::Start => self.ph = Ph::SrSda { at: self.t_low0 + self.eff().hd_dat },
            Cmd::Stop => self.ph = Ph::StopSda { at: self.t_low0 + self.eff().hd_dat },
            Cmd::Write(b) | Cmd::HsCode(b) => {
                self.tx = b;
                self.ph = Ph::DataSet { at: self.t_low0 + self.eff().hd_dat };
            }
            Cmd::Read { .. } => {
                self.rx = 0;
                self.ph = Ph::DataSet { at: self.t_low0 + self.eff().hd_dat };
            }
        }
    }

    fn lose_arbitration(&mut self) {
        self.drive = Drive::default();
        self.in_txn = false;
        self.hs_pending = false;
        self.hs_on = false;
        self.cs = false;
        self.res.arb_lost += 1;
        self.arb_lost_total += 1;
        self.ph = Ph::Lost;
        self.stop_seen = false;
        self.idle_since = None;
    }

    /// The SDA level this device wants to present in bit `bit` of the current command (true = released).
    fn bit_released(&self) -> bool {
        match self.cmd() {
            Some(Cmd::Write(_) | Cmd::HsCode(_)) => {
                if self.bit < 8 {
                    (self.tx >> (7 - self.bit)) & 1 == 1
                } else {
                    true
                }
            }
            Some(Cmd::Read { ack }) => !(self.bit == 8 && ack),
            _ => true,
        }
    }

    /// Run the controller at time `t` with the resolved bus levels; returns the pull-low outputs.
    pub fn eval(&mut self, t: Ps, bus: Bus) -> Drive {
        // START / STOP seen on the bus (SDA moving while SCL was and is HIGH)
        if bus.sda != self.last_sda && bus.scl && self.last_scl {
            if bus.sda {
                self.bus_busy = false;
                self.stop_seen = true;
            } else {
                self.free_before_start = !self.bus_busy && self.idle_since.is_some_and(|s| t >= s + self.cfg.bus_free);
                self.bus_busy = true;
                self.start_seen_t = Some(t);
            }
        }
        // bus-idle tracking (for tBUF and for waiting out another controller's transaction)
        if bus.scl && bus.sda {
            if self.idle_since.is_none() {
                self.idle_since = Some(t);
            }
        } else {
            self.idle_since = None;
        }
        for _ in 0..64 {
            let before = (self.ph, self.drive);
            self.step(t, bus);
            if (self.ph, self.drive) == before {
                break;
            }
        }
        self.last_sda = bus.sda;
        self.last_scl = bus.scl;
        self.drive
    }

    fn step(&mut self, t: Ps, bus: Bus) {
        let mut c = self.eff();
        match self.ph {
            Ph::Idle => {
                if self.cur.is_none() && !self.queue.is_empty() {
                    self.next_cmd(t);
                }
            }
            Ph::WaitFree => {
                let free = !self.bus_busy && self.idle_since.is_some_and(|s| t >= s + c.bus_free);
                // UM10204 3.1.8: two controllers may START within tHD;STA of each other; the later one joins and arbitrates
                let join = self.bus_busy && self.free_before_start && self.start_seen_t.is_some_and(|s| t < s + c.hd_sta);
                if free {
                    self.drive.sda_lo = true;
                    self.t_sda = t;
                    self.ph = Ph::StartHold { at: t + c.hd_sta };
                } else if join {
                    self.drive.sda_lo = true;
                    let s = self.start_seen_t.unwrap_or(t);
                    self.t_sda = t;
                    self.ph = Ph::StartHold { at: s + c.hd_sta };
                }
            }
            Ph::StartHold { at } => {
                if t >= at {
                    self.drive.scl_lo = true;
                    self.t_low0 = t;
                    self.in_txn = true;
                    self.idx += 1;
                    self.next_cmd(t);
                }
            }
            Ph::DataSet { at } => {
                if t >= at {
                    self.drive.sda_lo = !self.bit_released();
                    self.t_sda = t;
                    self.ph = Ph::LowWait { at: (self.t_low0 + c.scl_low).max(t + c.su_dat) };
                }
            }
            Ph::LowWait { at } => {
                if t >= at {
                    self.drive.scl_lo = false;
                    self.ph = Ph::SclRise;
                }
            }
            Ph::SclRise => {
                if bus.scl {
                    if self.hs_on {
                        self.set_cs(t, true);
                    }
                    self.ph = Ph::HighWait { at: t + c.scl_high };
                }
            }
            Ph::HighWait { at } => {
                // another controller with a shorter HIGH period may pull SCL low first: then our HIGH phase ends now
                let early = !bus.scl;
                if t >= at || early {
                    let sda = if early { self.last_sda } else { bus.sda };
                    if !self.bit_released() && sda {
                        // driving LOW but the line is HIGH cannot happen on a wired-AND bus
                    }
                    if self.bit_released() && !sda && self.drives_data() {
                        self.lose_arbitration();
                        return;
                    }
                    self.sample(sda);
                    self.drive.scl_lo = true;
                    self.t_low0 = t;
                    self.bit += 1;
                    if self.bit < 9 {
                        self.ph = Ph::DataSet { at: t + c.hd_dat };
                    } else {
                        if self.hs_on {
                            self.set_cs(t, false);
                        }
                        self.cmd_done(t);
                    }
                }
            }
            Ph::SrSda { at } => {
                if t >= at {
                    self.drive.sda_lo = false;
                    self.t_sda = t;
                    self.ph = Ph::SrLow { at: (self.t_low0 + c.scl_low).max(t + c.su_dat) };
                }
            }
            Ph::SrLow { at } => {
                if t >= at {
                    self.drive.scl_lo = false;
                    self.ph = Ph::SrRise;
                }
            }
            Ph::SrRise => {
                if bus.scl {
                    if self.hs_pending {
                        // tH: SCLH is HIGH after the not-acknowledged controller code: switch to Hs timing, enable the current source
                        self.hs_pending = false;
                        self.hs_on = true;
                        self.res.hs_switch_at = Some(t);
                        c = self.eff();
                        self.set_cs(t, true);
                    } else if self.hs_on {
                        self.set_cs(t, true);
                    }
                    self.ph = Ph::SrSu { at: t + c.su_sta };
                }
            }
            Ph::SrSu { at } => {
                if t >= at {
                    self.drive.sda_lo = true;
                    self.ph = Ph::SrHold { at: t + c.hd_sta };
                }
            }
            Ph::SrHold { at } => {
                if t >= at {
                    self.drive.scl_lo = true;
                    self.t_low0 = t;
                    if self.hs_on {
                        self.set_cs(t, false);
                    }
                    self.idx += 1;
                    self.next_cmd(t);
                }
            }
            Ph::StopSda { at } => {
                if t >= at {
                    self.drive.sda_lo = true;
                    self.t_sda = t;
                    self.ph = Ph::StopLow { at: (self.t_low0 + c.scl_low).max(t + c.su_dat) };
                }
            }
            Ph::StopLow { at } => {
                if t >= at {
                    self.drive.scl_lo = false;
                    self.ph = Ph::StopRise;
                }
            }
            Ph::StopRise => {
                if bus.scl {
                    if self.hs_on {
                        self.set_cs(t, true);
                    }
                    self.ph = Ph::StopSu { at: t + c.su_sto };
                }
            }
            Ph::StopSu { at } => {
                if t >= at {
                    self.drive.sda_lo = false;
                    self.idle_since = None;
                    // the STOP ends Hs-mode: back to the F/S timing (UM10204 5.3.3, tFS)
                    self.leave_hs(t);
                    self.finish_txn(t);
                    // the next transaction (if any) is started by Idle once the bus has been idle for tBUF
                    if !self.queue.is_empty() {
                        self.next_cmd(t);
                    }
                }
            }
            Ph::Lost => {
                if self.stop_seen
                    && !self.bus_busy
                    && let Some(s) = self.idle_since
                    && t >= s + c.bus_free
                {
                    if c.retry {
                        self.idx = 0;
                        self.in_txn = false;
                        let lost = self.res.arb_lost;
                        self.res = TxnResult { arb_lost: lost, ..TxnResult::default() };
                        self.next_cmd(t);
                    } else {
                        self.finish_txn(t);
                    }
                }
            }
        }
    }

    /// Does the current bit put data on SDA (so that a mismatch means a lost arbitration)?
    fn drives_data(&self) -> bool {
        match self.cmd() {
            Some(Cmd::Write(_) | Cmd::HsCode(_)) => self.bit < 8,
            Some(Cmd::Read { ack }) => self.bit == 8 && ack,
            _ => false,
        }
    }

    fn sample(&mut self, sda: bool) {
        match self.cmd() {
            Some(Cmd::Write(_)) => {
                if self.bit == 8 {
                    self.res.acks.push(!sda);
                }
            }
            Some(Cmd::HsCode(_)) => {
                if self.bit == 8 && !sda {
                    self.res.hs_code_acked = true;
                }
            }
            Some(Cmd::Read { .. }) if self.bit < 8 => self.rx = (self.rx << 1) | u8::from(sda),
            _ => {}
        }
    }

    /// After a NACK that ends the transaction: continue at the next `Stop`, or send one.
    fn skip_to_stop(&mut self) {
        if self.cur.as_ref().is_some_and(|x| x.stop_on_nack) {
            let idx = self.idx;
            let cmds = &mut self.cur.as_mut().expect("txn").cmds;
            let next = (idx + 1..cmds.len()).find(|i| cmds[*i] == Cmd::Stop);
            match next {
                Some(i) => self.idx = i - 1,
                None => {
                    cmds.push(Cmd::Stop);
                    self.idx = cmds.len() - 2;
                }
            }
        }
    }

    fn cmd_done(&mut self, t: Ps) {
        match self.cmd() {
            Some(Cmd::Read { .. }) => self.res.data.push(self.rx),
            Some(Cmd::Write(_)) => {
                let acked = self.res.acks.last().copied().unwrap_or(false);
                if !acked {
                    self.res.nacked = true;
                    self.skip_to_stop();
                }
            }
            Some(Cmd::HsCode(_)) => {
                if self.res.hs_code_acked {
                    // a device acknowledged the controller code: no Hs-mode, give up the transaction
                    self.res.nacked = true;
                    self.skip_to_stop();
                } else if self.cfg.hs.is_some() && !self.hs_on {
                    self.hs_pending = true;
                }
            }
            _ => {}
        }
        self.idx += 1;
        self.next_cmd(t);
    }
}
