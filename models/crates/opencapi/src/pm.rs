// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! DL 3.1 dynamic lane power down (DL 2.0 section 7, 7.1, 7.2) and recalibration (7.3) as run by one endpoint: the message sequences of the power management message
//! (Table 5-3) and of Recal Info (Table 4-3), the dead cycles, the wake / ready handshake, the quick retraining and the periodic one lane at a time recalibration. The
//! host initiates every width change and every recalibration; the device follows.
//!
//! What the specification fixes: the legal width transitions (Figure 7-1), the message codes of both examples, "dead cycles" of one flit time at x4 width (7.2 Note 1: a
//! 64-byte flit is 8 cycles of 640 ps = 5120 ps there) after the switch message, retraining with two matching deskew patterns after a wake (7.1 step 12), recalibration of
//! the lanes 0 .. 7 (x4 OL: 0, 2, 5, 7) with Recal Info 10 / 11 used alternately, 01 from the host while the next lane is lane 0, 00 otherwise, no width change during a
//! recalibration and no recalibration during a width change (7.3). What it leaves open and is defined here: lane power-up time (`wake`), the time a lane takes to recalibrate
//! (`cal`), how many flits carry a switch message (one idle flit), and that the flit timing of the model stays that of a x8 link (the lane layer of `phy.rs` is where widths
//! differ).

use crate::flit::SLOT_PS;
use periph::Ps;

/// Dead cycles after a switch message: the time one flit takes at x4 width (7.2 Note 1): 8 cycles of 640 ps.
pub const DEAD_PS: Ps = 5120;
/// Slots of arbitrary content a transmitter sends as dead cycles (5120 ps = two x8 flit slots).
pub const DEAD_SLOTS: u8 = (DEAD_PS / SLOT_PS) as u8;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Width {
    Quarter = 1,
    Half = 2,
    Full = 3,
}

impl Width {
    pub fn code(self) -> u8 {
        self as u8
    }
    pub fn from_code(c: u8) -> Option<Width> {
        match c {
            1 => Some(Width::Quarter),
            2 => Some(Width::Half),
            3 => Some(Width::Full),
            _ => None,
        }
    }
    /// The legal transitions of Figure 7-1: full to half, half to quarter, quarter to half, half to full.
    pub fn legal(self, to: Width) -> bool {
        matches!((self, to), (Width::Full, Width::Half) | (Width::Half, Width::Quarter) | (Width::Quarter, Width::Half) | (Width::Half, Width::Full))
    }
}

/// The message of a switch (narrower: 1000 full to half, 1001 half to quarter) or a wake (wider: 0100 quarter to half, 0101 half to full) towards `to`.
pub fn proc_code(from: Width, to: Width) -> u8 {
    match (from, to) {
        (Width::Full, Width::Half) => 8,
        (Width::Half, Width::Quarter) => 9,
        (Width::Quarter, Width::Half) => 4,
        _ => 5,
    }
}

/// The ready message that answers a wake message (0110 / 0111).
pub fn ready_code(wake: u8) -> u8 {
    wake + 2
}

/// The width a procedure message leads to.
pub fn target_of(code: u8) -> Option<Width> {
    match code {
        8 | 4 => Some(Width::Half),
        9 => Some(Width::Quarter),
        5 => Some(Width::Full),
        _ => None,
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum St {
    Idle,
    /// a switch message is to go out in the next idle flit
    Switch(Width),
    /// dead cycles: `left` slots of arbitrary content to send, then the width is `to`
    Dead(u8, Width),
    /// host: wake message sent at `since`; the device answered / is ready
    Wake { to: Width, since: Ps, ready: bool },
    /// device: wake message echoed at `since`; ready message sent when `ready`
    WakeDev { to: Width, since: Ps, ready: bool },
    /// the retraining that completes a wake runs
    Retrain(Width),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Rc {
    Idle,
    /// host: 10 / 11 sent, waiting for the device's echo
    Wait(u8),
    /// host: the device echoed; recalibrating its receiver until `until`
    Cal(u8, Ps),
    /// device: recalibrating until `until` with `val` echoed
    DevCal(u8, Ps),
    /// device: finished, waits for the host's 00 / 01
    DevDone,
}

#[derive(Clone, Debug)]
pub struct PmCfg {
    pub host: bool,
    pub enabled: bool,
    /// lane power-up time (defined here)
    pub wake: Ps,
    /// time one lane takes to recalibrate its receiver (defined here)
    pub cal: Ps,
    /// time between two recalibration requests (the host's timer); `None`: recalibration is off
    pub period: Option<Ps>,
    /// x4 OL link: the order is 0, 2, 5, 7 (four lanes)
    pub x4ol: bool,
}

impl PmCfg {
    pub fn new(host: bool) -> PmCfg {
        PmCfg { host, enabled: false, wake: 400 * SLOT_PS, cal: 100 * SLOT_PS, period: None, x4ol: false }
    }
}

pub struct Pm {
    pub cfg: PmCfg,
    pub width: Width,
    st: St,
    rc: Rc,
    req: Option<Width>,
    /// the last message received from the remote side
    pub rx_pm: u8,
    pub rx_recal: u8,
    /// beats of the remote dead cycles start at `rx_dead_from` and end at `rx_dead_until`
    pub rx_dead_from: Ps,
    pub rx_dead_until: Ps,
    /// retraining needs two deskew markers instead of eight
    pub quick: bool,
    pub next_cal: Ps,
    /// completed recalibrations (the lane to calibrate next is `done % lanes`)
    pub done: u32,
    flip: bool,
    pub n_dead: u32,
    pub n_width: u32,
    pub n_recal: u32,
    /// deliberate defects of the model (fault knobs): 1 no alternation of Recal Info, 2 wrong idle value, 3 recalibration during a wake, 5 device starts a switch, 6 device does not answer
    pub bug: u8,
}

impl Pm {
    pub fn new(cfg: PmCfg) -> Pm {
        let next_cal = cfg.period.unwrap_or(0);
        Pm { cfg, width: Width::Full, st: St::Idle, rc: Rc::Idle, req: None, rx_pm: 0, rx_recal: 0, rx_dead_from: 0, rx_dead_until: 0, quick: false, next_cal, done: 0, flip: false, n_dead: 0, n_width: 0, n_recal: 0, bug: 0 }
    }

    pub fn lanes(&self) -> u32 {
        if self.cfg.x4ol { 4 } else { 8 }
    }

    pub fn in_proc(&self) -> bool {
        self.st != St::Idle
    }

    pub fn in_recal(&self) -> bool {
        self.rc != Rc::Idle && self.rc != Rc::DevDone
    }

    /// The TL asks for a width (host only). Illegal requests and requests during a procedure or a recalibration are ignored (Figure 7-1, 7.3).
    pub fn request(&mut self, to: Width) -> bool {
        if !self.cfg.enabled || !self.cfg.host || self.st != St::Idle || self.in_recal() || !self.width.legal(to) || self.req.is_some() {
            return false;
        }
        self.req = Some(to);
        true
    }

    /// The power management message of a flit that is not an idle flit: the running width (or the handshake message of a wake in progress).
    pub fn msg(&self) -> u8 {
        if !self.cfg.enabled {
            return 0;
        }
        match self.st {
            St::Wake { to, .. } => proc_code(self.width, to),
            St::WakeDev { to, ready, .. } => {
                let w = proc_code(self.width, to);
                if ready { ready_code(w) } else { w }
            }
            _ => self.width.code(),
        }
    }

    /// The message of an idle flit: a pending switch message goes out here, once.
    pub fn idle_msg(&mut self) -> u8 {
        if let St::Switch(to) = self.st {
            let c = proc_code(self.width, to);
            self.st = St::Dead(DEAD_SLOTS, to);
            self.n_dead += 1;
            return c;
        }
        self.msg()
    }

    /// Recal Info of a flit.
    pub fn recal_msg(&self) -> u8 {
        if !self.cfg.enabled || self.cfg.period.is_none() {
            return 0;
        }
        match self.rc {
            Rc::Idle | Rc::DevDone => {
                let v = if self.cfg.host && self.done % self.lanes() == 0 { 1 } else { 0 };
                if self.bug == 2 { v ^ 1 } else { v }
            }
            Rc::Wait(v) | Rc::Cal(v, _) => v,
            Rc::DevCal(v, until) => {
                let _ = until;
                v
            }
        }
    }

    pub fn in_dead(&self) -> bool {
        matches!(self.st, St::Dead(..))
    }

    /// True while the transmitter is to send dead cycles: one slot of arbitrary content per call.
    pub fn take_dead(&mut self) -> bool {
        if let St::Dead(left, to) = self.st {
            if left > 1 {
                self.st = St::Dead(left - 1, to);
            } else {
                self.st = St::Idle;
                self.width = to;
                self.n_width += 1;
            }
            return true;
        }
        false
    }

    /// The remote's message, from an idle or replay flit with a good CRC that started at `t`.
    pub fn on_rx(&mut self, t: Ps, pm: u8, recal: u8) {
        if !self.cfg.enabled {
            return;
        }
        self.rx_pm = pm;
        self.rx_recal = recal;
        if matches!(pm, 8 | 9) {
            self.rx_dead_from = t + SLOT_PS;
            self.rx_dead_until = self.rx_dead_from + DEAD_PS;
        }
        if !self.cfg.host && self.st == St::Idle && !self.in_recal() && self.bug != 6 {
            if matches!(pm, 8 | 9) {
                if let Some(to) = target_of(pm) {
                    self.st = St::Switch(to);
                }
            } else if matches!(pm, 4 | 5) {
                if let Some(to) = target_of(pm) {
                    self.st = St::WakeDev { to, since: t, ready: false };
                }
            }
        }
        if self.cfg.host
            && let St::Wake { to, since, .. } = self.st
            && pm == ready_code(proc_code(self.width, to))
        {
            self.st = St::Wake { to, since, ready: true };
        }
        // recalibration
        if self.cfg.host {
            match self.rc {
                Rc::Wait(v) if recal == v => self.rc = Rc::Cal(v, t + self.cfg.cal),
                _ => {}
            }
        } else {
            match self.rc {
                Rc::Idle if matches!(recal, 2 | 3) && self.st == St::Idle => self.rc = Rc::DevCal(recal, t + self.cfg.cal),
                Rc::DevDone if matches!(recal, 0 | 1) => self.rc = Rc::Idle,
                _ => {}
            }
        }
    }

    /// Advance the timers at the start of a beat in the run state. Returns true when the endpoint starts the retraining that completes a wake.
    pub fn tick(&mut self, t: Ps) -> bool {
        if !self.cfg.enabled {
            return false;
        }
        let mut retrain = false;
        if self.cfg.host && self.st == St::Idle && !self.in_recal() && self.rx_pm == self.width.code() {
            if let Some(to) = self.req.take() {
                if proc_code(self.width, to) >= 8 {
                    self.st = St::Switch(to);
                } else {
                    self.st = St::Wake { to, since: t, ready: false };
                }
            }
        }
        if !self.cfg.host && self.bug == 5 && self.st == St::Idle && self.width == Width::Full {
            self.st = St::Switch(Width::Half);
        }
        match self.st {
            St::Wake { to, since, ready } if ready && t >= since + self.cfg.wake => {
                self.st = St::Retrain(to);
                self.quick = true;
                retrain = true;
            }
            St::WakeDev { to, since, ready: false } if t >= since + self.cfg.wake => {
                // ready: the host's retraining follows, with two matching deskew markers (7.1 step 12)
                self.st = St::WakeDev { to, since, ready: true };
                self.quick = true;
            }
            _ => {}
        }
        // recalibration
        if let Some(period) = self.cfg.period {
            if self.cfg.host {
                match self.rc {
                    Rc::Idle if t >= self.next_cal && (self.st == St::Idle && self.rx_pm == self.width.code() || self.bug == 3) => {
                        let v = if self.flip { 3 } else { 2 };
                        if self.bug != 1 {
                            self.flip = !self.flip;
                        }
                        self.rc = Rc::Wait(v);
                    }
                    Rc::Cal(_, until) if t >= until && self.rx_recal == 0 => {
                        self.rc = Rc::Idle;
                        self.done += 1;
                        self.n_recal += 1;
                        self.next_cal = t + period;
                    }
                    _ => {}
                }
            } else if let Rc::DevCal(_, until) = self.rc
                && t >= until
            {
                self.rc = Rc::DevDone;
                self.n_recal += 1;
            }
        }
        retrain
    }

    /// The link reached the run state after a training.
    pub fn trained(&mut self) {
        self.quick = false;
        match self.st {
            St::Retrain(to) | St::WakeDev { to, ready: true, .. } => {
                self.width = to;
                self.st = St::Idle;
                self.n_width += 1;
            }
            _ => {}
        }
    }

    /// A retraining that is not part of a wake: the lanes come up at full width (7).
    pub fn on_retrain(&mut self) {
        let wake = matches!(self.st, St::Retrain(_) | St::WakeDev { ready: true, .. });
        if !wake {
            self.st = St::Idle;
            self.width = Width::Full;
            self.rc = Rc::Idle;
        }
    }

    pub fn desk_need(&self, normal: u32) -> u32 {
        if self.quick { 2 } else { normal }
    }
}
