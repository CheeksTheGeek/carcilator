// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The model-to-model bus: the host model and the device model joined by a timed line ([`Wire`]) with the protocol checker on it, at
//! low, full or high speed. Every [`Bus`] call completes at once, so a host future runs to completion in one poll ([`block_on`]).

use crate::Ps;
use crate::bus::{Bus, RxMsg, TxReq};
use crate::checker::CheckerCfg;
use crate::device::Device;
use crate::line::{Line, Speed, Src, TxOpts};
use crate::pkt::{Packet, Parsed, Pid, parse};
use crate::wire::Wire;
use std::future::Future;
use std::pin::pin;
use std::task::{Context, Poll, Waker};

const US: Ps = 1_000_000;

/// Run a future that never pends (every [`LineBus`] call completes at once).
pub fn block_on<F: Future>(f: F) -> F::Output {
    let mut f = pin!(f);
    let mut cx = Context::from_waker(Waker::noop());
    for _ in 0..1_000_000 {
        if let Poll::Ready(v) = f.as_mut().poll(&mut cx) {
            return v;
        }
    }
    panic!("block_on: the future kept pending on a bus that never pends");
}

/// What the attached device is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DevKind {
    Ls,
    Fs,
    /// A device that answers the chirp handshake (and runs at full speed if the host does not chirp).
    HsCapable,
}

/// Device-side line behaviour during reset (7.1.7.5) as parameters.
#[derive(Clone, Copy, Debug)]
pub struct DevLineCfg {
    /// Chirp K starts this long after the start of reset (the spec allows up to 3 ms from FS; defined here: 120 us).
    pub chirp_start: Ps,
    /// Chirp K length (1.0 ms minimum, ends by 7.0 ms; defined here: 1.5 ms).
    pub chirp_len: Ps,
    /// From the high-speed state a bus reset looks like idle: the device reverts to full speed after this much idle (3.0 .. 3.125 ms,
    /// TWTREV) and starts its chirp `chirp_start` later.
    pub hs_revert: Ps,
}

impl Default for DevLineCfg {
    fn default() -> DevLineCfg {
        DevLineCfg { chirp_start: 120 * US, chirp_len: 1_500 * US, hs_revert: 3_100 * US }
    }
}

/// Host-side defects of the bus model (for the negative tests of the host rules).
#[derive(Clone, Copy, Debug, Default)]
pub struct HostFaults {
    /// Do not send PRE before low-speed packets.
    pub no_preamble: bool,
}

/// Host and device on a checked line.
pub struct LineBus {
    pub wire: Wire,
    pub dev: Device,
    pub kind: DevKind,
    pub ls_via_hub: bool,
    pub dev_line: DevLineCfg,
    pub host_faults: HostFaults,
    /// Remote wakeup: the device starts resume K after this much idle (>= 5 ms) and drives it for `wake_len` (1 - 15 ms).
    pub wake_idle: Ps,
    pub wake_len: Ps,
    now: Ps,
    speed: Speed,
    last_tx_end: Ps,
    pend: Option<RxMsg>,
    host_drive: Line,
    in_reset: bool,
    reset_t0: Ps,
    chirp: Option<(Ps, Ps)>,
    chirp_fed: (bool, bool),
    host_chirps: Vec<Line>,
    hs_detected: bool,
    /// A device-driven resume K (remote wakeup): start, end, fed to the checker (start, end).
    wake: Option<(Ps, Ps, bool, bool)>,
}

impl LineBus {
    pub fn new(dev: Device, kind: DevKind) -> LineBus {
        let ls_via_hub = false;
        let mut cfg = CheckerCfg::new(Speed::Fs);
        cfg.ls_via_hub = ls_via_hub;
        LineBus {
            wire: Wire::new(cfg),
            dev,
            kind,
            ls_via_hub,
            dev_line: DevLineCfg::default(),
            host_faults: HostFaults::default(),
            wake_idle: 6_100 * US,
            wake_len: 3_000 * US,
            now: 0,
            speed: Speed::Fs,
            last_tx_end: 0,
            pend: None,
            host_drive: Line::J,
            in_reset: false,
            reset_t0: 0,
            chirp: None,
            chirp_fed: (false, false),
            host_chirps: Vec::new(),
            hs_detected: false,
            wake: None,
        }
    }

    /// Schedule remote-wakeup signalling by the device: K from `at` for `dur` (7.1.7.7: 1 .. 15 ms, only after 5 ms of idle).
    pub fn schedule_wake(&mut self, at: Ps, dur: Ps) {
        self.wake = Some((at, at + dur, false, false));
    }

    /// Low-speed device behind a full-speed hub: downstream packets are preceded by PRE (8.6.5).
    pub fn with_ls_hub(mut self) -> LineBus {
        self.ls_via_hub = true;
        self.wire.chk = crate::checker::Checker::new({
            let mut c = CheckerCfg::new(Speed::Fs);
            c.ls_via_hub = true;
            c
        });
        self
    }

    pub fn violations(&self) -> &[periph::Violation<crate::Rule>] {
        self.wire.chk.violations()
    }

    fn resolved(&self, t: Ps) -> Line {
        if let Some((a, b)) = self.chirp
            && t >= a
            && t < b
            && self.host_drive == Line::Se0
        {
            return Line::K;
        }
        if let Some((a, b, _, _)) = self.wake
            && t >= a
            && t < b
            && self.host_drive != Line::K
        {
            return Line::K;
        }
        self.host_drive
    }

    fn next_dev_event(&self) -> Option<Ps> {
        let chirp = self.chirp.and_then(|(a, b)| {
            if !self.chirp_fed.0 {
                Some(a)
            } else if !self.chirp_fed.1 {
                Some(b)
            } else {
                None
            }
        });
        let wake = self.wake.and_then(|(a, b, f0, f1)| if !f0 { Some(a) } else if !f1 { Some(b) } else { None });
        match (chirp, wake) {
            (Some(c), Some(w)) => Some(c.min(w)),
            (c, w) => c.or(w),
        }
    }

    /// A device that was armed for remote wakeup (vendor request 0x13, DEVICE_REMOTE_WAKEUP enabled) drives resume K once the bus
    /// has been idle for 6.1 ms (TWTRSM >= 5 ms), for 3 ms; evaluated whenever time is about to pass beyond that point.
    fn maybe_wake(&mut self, t: Ps) {
        let at = self.wire.last_end + self.wake_idle;
        if self.dev.wake_armed && self.dev.remote_wakeup && self.wake.is_none_or(|(_, _, f0, f1)| f0 && f1) && t > at {
            self.dev.wake_armed = false;
            self.wake = Some((at, at + self.wake_len, false, false));
        }
    }

    /// Feed the device's scheduled line events up to `t` to the checker.
    fn advance(&mut self, t: Ps) {
        self.maybe_wake(t);
        while let Some(e) = self.next_dev_event() {
            if e > t {
                break;
            }
            if let Some((a, b, f0, f1)) = self.wake
                && ((!f0 && a == e) || (f0 && !f1 && b == e))
            {
                // the device's resume K: it starts (the line goes K) and ends (the host's K, or idle, takes over)
                self.wire.t = self.wire.t.max(e);
                if !f0 {
                    self.wake = Some((a, b, true, f1));
                    if self.host_drive != Line::K {
                        self.wire.chk.line(a, Line::K, Src::Device);
                    }
                } else {
                    self.wake = Some((a, b, f0, true));
                    if self.host_drive != Line::K {
                        let l = self.idle_line();
                        self.wire.chk.line(b, l, Src::Device);
                    }
                }
                continue;
            }
            let (a, b) = self.chirp.unwrap_or((0, 0));
            self.wire.t = self.wire.t.max(e);
            if !self.chirp_fed.0 {
                self.chirp_fed.0 = true;
                self.wire.chk.line(a, Line::K, Src::Device);
            } else {
                self.chirp_fed.1 = true;
                self.wire.chk.line(b, Line::Se0, Src::Device);
            }
        }
        self.now = self.now.max(t);
    }

    fn idle_line(&self) -> Line {
        if self.speed == Speed::Hs { Line::Idle } else { Line::J }
    }
}

impl Bus for LineBus {
    fn now(&self) -> Ps {
        self.now
    }

    fn speed(&self) -> Speed {
        self.speed
    }

    async fn send(&mut self, req: TxReq) -> Ps {
        self.advance(self.now);
        self.wire.t = self.wire.t.max(self.now);
        let mut gap = req.gap_bits;
        if self.speed == Speed::Ls && self.ls_via_hub && !self.host_faults.no_preamble {
            // PRE at full speed, then the hub setup interval of at least four FS bit times, then the packet at low speed
            self.wire.set_speed(Speed::Fs);
            self.wire.send(Src::Host, &Packet::Handshake(Pid::Pre), gap.max(4.0));
            self.wire.set_speed(Speed::Ls);
            gap = 2.0;
        }
        let (_sop, end) = self.wire.send_bytes(Src::Host, &req.bytes, gap, &req.opts, &req.note);
        self.now = end;
        self.last_tx_end = end;
        let line_bad = req.opts.skip_stuff || req.opts.bad_sync || req.opts.drop_bit || req.opts.drop_bit;
        let parsed = if line_bad { Parsed::Empty } else { parse(&req.bytes) };
        self.dev.now = end;
        self.pend = self.dev.rx(&parsed).map(|r| {
            let bytes = r.pkt.to_bytes_with(r.fault);
            let (s, e) = self.wire.send_bytes(Src::Device, &bytes, r.delay_bits, &TxOpts::default(), &format!("{} [dev]", r.pkt.describe()));
            RxMsg { parsed: parse(&bytes), bytes, sop: s, end: e, line_error: false }
        });
        end
    }

    async fn recv(&mut self, timeout_bits: f64) -> Option<RxMsg> {
        let deadline = self.last_tx_end + self.speed.bits_f(timeout_bits);
        match self.pend.take() {
            Some(m) if m.sop < deadline => {
                self.now = m.end;
                Some(m)
            }
            Some(_) => {
                // a response after the host gave up: it is on the wire, the host does not see it
                self.now = deadline.max(self.now);
                None
            }
            None => {
                self.now = deadline.max(self.now);
                None
            }
        }
    }

    fn report(&mut self, v: Vec<periph::Violation<crate::Rule>>) {
        self.wire.chk.extend_violations(v);
    }

    async fn idle_bits(&mut self, bits: f64) {
        let t = self.wire.last_end + self.speed.bits_f(bits);
        self.now = self.now.max(t);
    }

    async fn sleep_until(&mut self, t: Ps) {
        self.advance(t);
    }

    async fn drive(&mut self, st: Line) {
        self.advance(self.now);
        let t = self.now;
        match st {
            Line::Se0 => {
                if !self.in_reset {
                    // the start of reset: the device starts its HS detection handshake after TFILTSE0
                    self.in_reset = true;
                    self.reset_t0 = t;
                    self.host_chirps.clear();
                    self.hs_detected = false;
                    self.wire.set_speed(Speed::Fs);
                    self.speed = Speed::Fs;
                    // from the high-speed state the device first notices the idle, reverts to full speed and only then chirps
                    let was_hs = self.speed == Speed::Hs;
                    let start = t + self.dev_line.chirp_start + if was_hs { self.dev_line.hs_revert } else { 0 };
                    self.chirp = (self.kind == DevKind::HsCapable).then(|| (start, start + self.dev_line.chirp_len));
                    self.chirp_fed = (false, false);
                }
                self.host_drive = Line::Se0;
                self.wire.t = self.wire.t.max(t);
                self.wire.chk.line(t, Line::Se0, Src::Host);
            }
            Line::K | Line::J => {
                self.host_drive = st;
                self.wire.chk.line(t, st, Src::Host);
                if self.in_reset {
                    self.host_chirps.push(st);
                }
                // the device needs K-J-K-J-K-J (7.1.7.5 step 8)
                let n = self.host_chirps.len();
                if n >= 6 && self.chirp.is_some() && self.host_chirps[n - 6..].iter().enumerate().all(|(i, l)| *l == if i % 2 == 0 { Line::K } else { Line::J }) {
                    self.hs_detected = true;
                }
            }
            Line::Idle => {
                if self.in_reset {
                    // the end of reset: both sides settle on the negotiated speed
                    self.in_reset = false;
                    self.speed = match self.kind {
                        DevKind::Ls => Speed::Ls,
                        DevKind::Fs => Speed::Fs,
                        DevKind::HsCapable => {
                            if self.hs_detected { Speed::Hs } else { Speed::Fs }
                        }
                    };
                    self.chirp = None;
                    self.host_drive = self.idle_line();
                    // the end of the reset's SE0 reaches the checker first (it evaluates the reset when the SE0 ends), then the new speed
                    let l = self.idle_line();
                    self.wire.chk.line(t, l, Src::Host);
                    self.wire.set_speed(self.speed);
                    self.dev.bus_reset(self.speed);
                    self.wire.last_end = t;
                    self.wire.t = self.wire.t.max(t);
                } else {
                    self.host_drive = self.idle_line();
                    let l = self.idle_line();
                    self.wire.chk.line(t, l, Src::Host);
                    self.wire.last_end = t;
                    self.wire.t = self.wire.t.max(t);
                }
            }
        }
    }

    async fn drive_resume_eop(&mut self) {
        self.advance(self.now);
        let t = self.now;
        self.host_drive = Line::Se0;
        self.wire.t = self.wire.t.max(t);
        self.wire.chk.line(t, Line::Se0, Src::Host);
    }

    fn line(&self) -> Line {
        self.resolved(self.now)
    }

    async fn line_change(&mut self, t: Ps) -> Option<Line> {
        self.maybe_wake(t);
        match self.next_dev_event() {
            Some(e) if e <= t => {
                self.advance(e);
                self.now = e;
                Some(self.resolved(e))
            }
            _ => {
                self.advance(t);
                None
            }
        }
    }

    async fn set_speed(&mut self, s: Speed) {
        self.speed = s;
        self.wire.set_speed(s);
    }
}
