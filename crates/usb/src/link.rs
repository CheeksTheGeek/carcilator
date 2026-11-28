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
}

impl Default for DevLineCfg {
    fn default() -> DevLineCfg {
        DevLineCfg { chirp_start: 120 * US, chirp_len: 1_500 * US }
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
        }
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
        self.host_drive
    }

    fn next_dev_event(&self) -> Option<Ps> {
        let (a, b) = self.chirp?;
        if !self.chirp_fed.0 {
            Some(a)
        } else if !self.chirp_fed.1 {
            Some(b)
        } else {
            None
        }
    }

    /// Feed the device's scheduled line events up to `t` to the checker.
    fn advance(&mut self, t: Ps) {
        while let Some(e) = self.next_dev_event() {
            if e > t {
                break;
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
        self.pend = self.dev.rx(&parsed).map(|r| {
            let bytes = r.pkt.to_bytes_with(r.fault);
            let (s, e) = self.wire.send_bytes(Src::Device, &bytes, r.delay_bits, &TxOpts::default(), &format!("{} [dev]", r.pkt.describe()));
            RxMsg { parsed: parse(&bytes), bytes, sop: s, end: e, line_error: false }
        });
        end
    }

    async fn recv(&mut self, timeout_bits: f64) -> Option<RxMsg> {
        let deadline = self.last_tx_end + (self.speed.bits_ps(1000) as f64 * timeout_bits / 1000.0) as Ps;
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

    async fn idle_bits(&mut self, bits: f64) {
        let t = self.wire.last_end + (self.speed.bits_ps(1000) as f64 * bits / 1000.0) as Ps;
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
                    self.chirp = (self.kind == DevKind::HsCapable).then(|| (t + self.dev_line.chirp_start, t + self.dev_line.chirp_start + self.dev_line.chirp_len));
                    self.chirp_fed = (false, false);
                }
                self.host_drive = Line::Se0;
                self.wire.t = self.wire.t.max(t);
                self.wire.chk.line(t, Line::Se0, Src::Host);
            }
            Line::K | Line::J => {
                self.host_drive = st;
                self.wire.chk.line(t, st, Src::Host);
                self.host_chirps.push(st);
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
                    self.wire.set_speed(self.speed);
                    self.dev.bus_reset(self.speed);
                    let l = self.idle_line();
                    self.wire.chk.line(t, l, Src::Host);
                    self.wire.last_end = t;
                    self.wire.t = self.wire.t.max(t);
                } else {
                    self.host_drive = self.idle_line();
                }
            }
        }
    }

    fn line(&self) -> Line {
        self.resolved(self.now)
    }

    async fn line_change(&mut self, t: Ps) -> Option<Line> {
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
