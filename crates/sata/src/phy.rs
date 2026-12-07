// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The host and device Phy initialization state machines (8.4.2 HP1 - HP11, 8.4.3 DP1 - DP11) with OOB transmission, speed negotiation
//! (7.7.1.3, 8.4.4) and the Partial / Slumber / DevSleep entry and exit (8.1, 8.4.4.3, 8.5). Both are polled: `poll(now, inputs)` where
//! `now` is the simulation time in ps and the outputs are what the transmitter does from `now` on.

use crate::oob::*;
use crate::Ps;

/// What a Phy transmitter drives.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tx {
    /// Idle bus (common mode, no signal).
    Idle,
    /// An OOB burst is on the line (the gaps of a signal are `Idle`).
    Burst,
    /// D10.2 characters (HP6) at a speed.
    D102(Speed),
    /// ALIGNP primitives at a speed.
    Align(Speed),
    /// Words from the Link layer at a speed (PHYRDY).
    Link(Speed),
}

/// Inputs of a Phy poll.
#[derive(Clone, Copy, Debug, Default)]
pub struct PhyIn {
    /// Host: explicit reset request (power-on reset or software COMRESET). Device: power-on reset.
    pub reset: bool,
    /// COMRESET (device) / COMINIT (host) signal of the OOB detector.
    pub rx_reset_init: bool,
    /// COMWAKE signal of the OOB detector.
    pub rx_wake: bool,
    /// The receiver is locked to ALIGNP primitives at this speed.
    pub rx_align: Option<Speed>,
    /// Consecutive non-ALIGNP primitives received (HP7).
    pub rx_prims: u32,
    /// Partial / Slumber signals from the Link layer (LPM5).
    pub partial: bool,
    pub slumber: bool,
    /// DEVSLP asserted (device) / the host asserts DEVSLP (host side, with its phy powered down).
    pub devslp: bool,
}

/// Outputs of a Phy poll.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PhyOut {
    pub tx: Tx,
    pub phyrdy: bool,
    /// The speed of the transmitter / receiver at present.
    pub speed: Speed,
}

/// Names of the states for traces.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum St {
    Reset,
    AwaitCominit,
    AwaitNoCominit,
    Calibrate,
    Comwake,
    AwaitComwake,
    AwaitNoComwake,
    AwaitAlign,
    SendAlign,
    Ready,
    Partial,
    Slumber,
    AdjustSpeed,
    ReduceSpeed,
    Error,
    DevSleep,
}

/// A planned OOB signal.
#[derive(Clone, Debug, Default)]
struct OobTx {
    sched: Vec<(Ps, Ps)>,
}

impl OobTx {
    fn level(&self, now: Ps) -> bool {
        self.sched.iter().any(|&(a, b)| now >= a && now < b)
    }
    fn end(&self) -> Ps {
        self.sched.last().map(|x| x.1).unwrap_or(0)
    }
    fn done(&self, now: Ps) -> bool {
        now >= self.end()
    }
}

/// Knobs a test or fault injection turns (the defaults are the specification's nominal behaviour).
#[derive(Clone, Copy, Debug)]
pub struct PhyCfg {
    /// Highest speed this end supports; the lowest is always Gen1.
    pub max: Speed,
    pub burst: Ps,
    pub reset_gap: Ps,
    pub wake_gap: Ps,
    pub bursts: usize,
    /// Host: delay between COMWAKE negated and the first D10.2 (HP6 b: at most 20 Gen1 Dwords). Device: idle after COMWAKE beyond the 175 ns.
    pub start_delay: Ps,
    /// Device: delay from COMRESET negated to COMINIT (DP2 b: at most 10 ms).
    pub cominit_delay: Ps,
    /// Device: dwell per speed in DR_SendAlign.
    pub align_dwell: Ps,
    /// Host: wait for the first ALIGNP in HR_AwaitAlign.
    pub align_wait: Ps,
    /// Time the Phy needs to move to a new speed (HR_AdjustSpeed, DR_ReduceSpeed).
    pub adjust: Ps,
    /// Time the Phy needs to leave Partial / Slumber before it signals COMWAKE (Table 78 exit latency, 10 us / 10 ms).
    pub exit_partial: Ps,
    pub exit_slumber: Ps,
    /// DevSleep exit time (device ready to detect OOB after DEVSLP negated; 8.5.1.2: at most 20 ms).
    pub exit_devsleep: Ps,
    /// Reset speed negotiation (RSN, 8.4.2 HP6 f): the host resets at once when it sees a lower speed than it expects.
    pub rsn: bool,
    /// Asynchronous signal recovery (8.2): the host answers an unsolicited COMINIT with a COMRESET.
    pub asr: bool,
    /// Defects: the host sends D10.2 right after its COMRESET (O5); the device starts ALIGNP 100 ns after COMWAKE (O6); the device skips a speed (O12).
    pub junk_after_reset: bool,
    pub early_align: bool,
    pub skip_speed: bool,
    /// Defect: the device restarts at its highest speed after Partial / Slumber instead of the negotiated one (O13).
    pub wake_speed_max: bool,
}

impl PhyCfg {
    pub fn new(max: Speed) -> PhyCfg {
        PhyCfg {
            max,
            burst: BURST_NOM,
            reset_gap: RESET_GAP_NOM,
            wake_gap: WAKE_GAP_NOM,
            bursts: SIGNAL_BURSTS,
            start_delay: 0,
            cominit_delay: 0,
            align_dwell: ALIGN_DWELL,
            align_wait: HOST_ALIGN_WAIT,
            adjust: TWO_DWORDS,
            exit_partial: 5_000_000,
            exit_slumber: 5_000_000_000,
            exit_devsleep: 15_000_000_000,
            rsn: false,
            asr: true,
            junk_after_reset: false,
            early_align: false,
            skip_speed: false,
            wake_speed_max: false,
        }
    }
}

/// The host Phy (HP1 - HP11).
#[derive(Clone, Debug)]
pub struct HostPhy {
    pub cfg: PhyCfg,
    pub st: St,
    t_enter: Ps,
    oob: OobTx,
    speed: Speed,
    resume_pending: bool,
    wake_seen: bool,
    /// The exit latency of Partial / Slumber runs from the wake request (own Link layer released, or COMWAKE detected), not from the entry.
    waking: bool,
    /// The speed negotiated at power-on (kept across Partial / Slumber).
    pub negotiated: Option<Speed>,
    /// The COMINIT answered a COMRESET of ours (HP1 .. HP2B), as opposed to an unsolicited one.
    solicited: bool,
    wake_idle_until: Ps,
}

impl HostPhy {
    pub fn new(cfg: PhyCfg) -> HostPhy {
        HostPhy { cfg, st: St::Reset, t_enter: 0, oob: OobTx::default(), speed: Speed::G1, resume_pending: false, wake_seen: false, waking: false, negotiated: None, solicited: true, wake_idle_until: 0 }
    }

    fn enter(&mut self, st: St, now: Ps) {
        self.st = st;
        self.t_enter = now;
        self.waking = false;
        match st {
            St::Reset => {
                self.oob.sched = signal_bursts(Oob::ResetInit, now, self.cfg.bursts, self.cfg.burst, self.cfg.reset_gap);
                self.resume_pending = false;
            }
            St::Comwake => {
                self.oob.sched = signal_bursts(Oob::ComWake, now, self.cfg.bursts, self.cfg.burst, self.cfg.wake_gap);
            }
            St::AwaitAlign => self.speed = Speed::G1,
            _ => {}
        }
    }

    pub fn poll(&mut self, now: Ps, i: &PhyIn) -> PhyOut {
        if self.t_enter == 0 && self.st == St::Reset && self.oob.sched.is_empty() {
            self.enter(St::Reset, now);
        }
        // reception of COMINIT forces a re-initialization from every state but HP1 (8.4.2); an unsolicited one is answered with COMRESET when the host
        // supports asynchronous signal recovery
        if i.rx_reset_init && !matches!(self.st, St::Reset | St::AwaitCominit | St::AwaitNoCominit) {
            if self.cfg.asr {
                self.solicited = false;
                self.enter(St::Reset, now);
            } else {
                self.enter(St::AwaitNoCominit, now);
            }
        }
        match self.st {
            St::Reset => {
                // a reset that is still requested repeats the six bursts
                if self.oob.done(now) && i.reset {
                    let t = self.oob.end() + self.cfg.reset_gap;
                    self.oob.sched = signal_bursts(Oob::ResetInit, t, self.cfg.bursts, self.cfg.burst, self.cfg.reset_gap);
                }
                if !i.reset && self.oob.done(now) {
                    self.enter(St::AwaitCominit, now);
                }
            }
            St::AwaitCominit => {
                if i.rx_reset_init {
                    self.enter(St::AwaitNoCominit, now);
                }
            }
            St::AwaitNoCominit => {
                if !i.rx_reset_init {
                    self.enter(St::Calibrate, now);
                    self.enter(St::Comwake, now);
                }
            }
            St::Calibrate => self.enter(St::Comwake, now),
            St::Comwake => {
                if self.oob.done(now) {
                    self.wake_idle_until = self.oob.end() + IDLE_AFTER_WAKE;
                    if now >= self.wake_idle_until {
                        self.enter(St::AwaitComwake, now);
                    }
                }
            }
            St::AwaitComwake => {
                if i.rx_wake {
                    self.enter(St::AwaitNoComwake, now);
                } else if self.resume_pending && now - self.t_enter >= RETRY_INTERVAL_MIN {
                    self.enter(St::Comwake, now);
                }
            }
            St::AwaitNoComwake => {
                if !i.rx_wake {
                    self.enter(St::AwaitAlign, now);
                }
            }
            St::AwaitAlign if now - self.t_enter < self.cfg.start_delay => {}
            St::AwaitAlign => {
                if let Some(s) = i.rx_align {
                    if self.cfg.rsn && self.negotiated.is_none() && s < self.cfg.max {
                        self.enter(St::Reset, now);
                    } else {
                        self.speed = s;
                        self.enter(St::AdjustSpeed, now);
                    }
                } else if now - self.t_enter >= self.cfg.align_wait {
                    self.enter(St::Reset, now);
                }
            }
            St::AdjustSpeed => {
                if now - self.t_enter >= self.cfg.adjust {
                    self.enter(St::SendAlign, now);
                }
            }
            St::SendAlign => {
                if i.rx_prims >= 3 {
                    self.negotiated = Some(self.speed);
                    self.resume_pending = false;
                    self.enter(St::Ready, now);
                }
            }
            St::Ready => {
                if i.partial {
                    self.enter(St::Partial, now);
                } else if i.slumber {
                    self.enter(St::Slumber, now);
                }
            }
            St::Partial | St::Slumber => {
                self.resume_pending = true;
                if i.rx_wake {
                    self.wake_seen = true;
                }
                if !self.waking && (i.rx_wake || !(i.partial || i.slumber)) {
                    self.waking = true;
                    self.t_enter = now;
                }
                let exit = if self.st == St::Partial { self.cfg.exit_partial } else { self.cfg.exit_slumber };
                if self.st == St::Partial && i.slumber && !i.partial {
                    self.st = St::Slumber;
                } else if !(i.partial || i.slumber) && (self.wake_seen || (self.waking && now - self.t_enter >= exit)) {
                    if self.wake_seen && !i.rx_wake {
                        self.wake_seen = false;
                        self.enter(St::AwaitAlign, now);
                    } else if self.wake_seen {
                        self.wake_seen = false;
                        self.enter(St::AwaitNoComwake, now);
                    } else {
                        self.enter(St::Comwake, now);
                    }
                }
            }
            St::DevSleep | St::ReduceSpeed | St::Error => {}
        }
        let _ = self.solicited;
        let tx = match self.st {
            St::Reset | St::Comwake => {
                if self.oob.level(now) {
                    Tx::Burst
                } else {
                    Tx::Idle
                }
            }
            St::AwaitCominit if self.cfg.junk_after_reset && now - self.t_enter < 40_000 => Tx::D102(Speed::G1),
            St::AwaitAlign => {
                if now - self.t_enter >= self.cfg.start_delay {
                    Tx::D102(Speed::G1)
                } else {
                    Tx::Idle
                }
            }
            St::SendAlign => Tx::Align(self.speed),
            St::Ready => Tx::Link(self.speed),
            _ => Tx::Idle,
        };
        PhyOut { tx, phyrdy: self.st == St::Ready, speed: self.speed }
    }
}

/// The device Phy (DP1 - DP11).
#[derive(Clone, Debug)]
pub struct DevPhy {
    pub cfg: PhyCfg,
    pub st: St,
    t_enter: Ps,
    oob: OobTx,
    speed: Speed,
    por: bool,
    wake_seen: bool,
    waking: bool,
    pub negotiated: Option<Speed>,
    t_idle_from: Ps,
    started: bool,
    /// The reset that forces DR_Reset has not gone yet (set while COMRESET is detected).
    in_reset: bool,
    resume: bool,
}

impl DevPhy {
    pub fn new(cfg: PhyCfg) -> DevPhy {
        DevPhy { cfg, st: St::Reset, t_enter: 0, oob: OobTx::default(), speed: cfg.max, por: true, wake_seen: false, waking: false, negotiated: None, t_idle_from: 0, started: false, in_reset: true, resume: false }
    }

    fn enter(&mut self, st: St, now: Ps) {
        self.st = st;
        self.t_enter = now;
        self.waking = false;
        match st {
            St::Reset => {
                self.por = true;
                self.resume = false;
                self.speed = self.cfg.max;
            }
            St::Comwake => {
                self.oob.sched = signal_bursts(Oob::ComWake, now, self.cfg.bursts, self.cfg.burst, self.cfg.wake_gap);
            }
            St::SendAlign => {
                self.t_idle_from = now;
            }
            _ => {}
        }
    }

    /// COMINIT: six bursts of the COMRESET / COMINIT kind starting at `t`.
    fn cominit(&mut self, t: Ps) {
        self.oob.sched = signal_bursts(Oob::ResetInit, t, self.cfg.bursts, self.cfg.burst, self.cfg.reset_gap);
    }

    pub fn poll(&mut self, now: Ps, i: &PhyIn) -> PhyOut {
        if !self.started {
            self.started = true;
            self.enter(St::Reset, now);
        }
        // reception of COMRESET is a hardware reset in every state (8.4.3)
        if (i.rx_reset_init || i.reset) && self.st != St::Reset {
            self.enter(St::Reset, now);
            self.in_reset = true;
        }
        match self.st {
            St::Reset => {
                if i.rx_reset_init || i.reset {
                    self.in_reset = true;
                    self.t_enter = now;
                } else if self.in_reset {
                    // the reset is negated: COMINIT follows (DP2 b: within 10 ms)
                    self.in_reset = false;
                    self.t_enter = now;
                } else if now - self.t_enter >= self.cfg.cominit_delay {
                    self.cominit(now);
                    self.st = St::AwaitComwake;
                    self.t_enter = now;
                }
            }
            St::AwaitComwake => {
                if i.rx_wake && self.oob.done(now) {
                    self.enter(St::AwaitNoComwake, now);
                }
            }
            St::AwaitNoComwake => {
                if !i.rx_wake {
                    if self.por {
                        self.enter(St::Calibrate, now);
                        self.enter(St::Comwake, now);
                    } else {
                        self.enter(St::Comwake, now);
                    }
                }
            }
            St::Comwake => {
                if self.oob.done(now) {
                    let go = if self.cfg.early_align { self.oob.end() + 100_000 } else { self.oob.end() + IDLE_AFTER_WAKE + self.cfg.start_delay };
                    if now >= go {
                        if self.resume && !self.cfg.wake_speed_max {
                            self.speed = self.negotiated.unwrap_or(self.cfg.max);
                        } else {
                            self.speed = self.cfg.max;
                        }
                        self.enter(St::SendAlign, now);
                    }
                }
            }
            St::SendAlign => {
                if i.rx_align == Some(self.speed) {
                    self.negotiated = Some(self.speed);
                    self.por = false;
                    self.resume = false;
                    self.enter(St::Ready, now);
                } else if now - self.t_idle_from >= self.cfg.align_dwell {
                    match (self.resume && !self.cfg.wake_speed_max, self.speed.lower()) {
                        (false, Some(_)) => self.enter(St::ReduceSpeed, now),
                        _ => self.enter(St::Error, now),
                    }
                }
            }
            St::ReduceSpeed => {
                if now - self.t_enter >= self.cfg.adjust {
                    self.speed = self.speed.lower().unwrap_or(Speed::G1);
                    if self.cfg.skip_speed {
                        self.speed = Speed::G1;
                    }
                    self.enter(St::SendAlign, now);
                }
            }
            St::Ready => {
                if i.partial {
                    self.enter(St::Partial, now);
                } else if i.slumber {
                    self.enter(St::Slumber, now);
                } else if i.devslp {
                    self.enter(St::DevSleep, now);
                }
            }
            St::Partial | St::Slumber => {
                self.resume = true;
                if i.rx_wake {
                    self.wake_seen = true;
                }
                if !self.waking && (i.rx_wake || !(i.partial || i.slumber)) {
                    self.waking = true;
                    self.t_enter = now;
                }
                let exit = if self.st == St::Partial { self.cfg.exit_partial } else { self.cfg.exit_slumber };
                if self.st == St::Partial && i.slumber && !i.partial {
                    self.st = St::Slumber;
                } else if !(i.partial || i.slumber) && self.waking && now - self.t_enter >= exit {
                    if self.wake_seen && !i.rx_wake {
                        self.wake_seen = false;
                        self.por = false;
                        self.enter(St::Comwake, now);
                    } else if self.wake_seen {
                        self.por = false;
                        self.wake_seen = false;
                        self.enter(St::AwaitNoComwake, now);
                    } else {
                        self.enter(St::Comwake, now);
                    }
                }
            }
            St::DevSleep => {
                if !i.devslp && now - self.t_enter >= self.cfg.exit_devsleep {
                    // DevSleep_to_ReducedPwrState is not supported here: the device resumes in DR_Reset (8.5.1.2 b)
                    self.enter(St::Reset, now);
                    self.in_reset = false;
                }
            }
            St::Error => {
                if self.resume {
                    self.enter(St::Comwake, now);
                }
            }
            St::AwaitCominit | St::AwaitNoCominit | St::Calibrate | St::AwaitAlign | St::AdjustSpeed => {}
        }
        let tx = match self.st {
            St::AwaitComwake | St::Comwake => {
                if self.oob.level(now) {
                    Tx::Burst
                } else {
                    Tx::Idle
                }
            }
            St::SendAlign => {
                if now >= self.t_idle_from {
                    Tx::Align(self.speed)
                } else {
                    Tx::Idle
                }
            }
            St::Ready => Tx::Link(self.speed),
            _ => Tx::Idle,
        };
        PhyOut { tx, phyrdy: self.st == St::Ready, speed: self.speed }
    }
}
