// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! A Serial ATA endpoint at the pins of the Carcilator testbench, and the tap that feeds the rule checker from those pins.
//!
//! The testbench clock is one OOB unit interval, [`CLK_PS`] (666.67 ps rounded to 667 ps, defined here). Each direction of the cable has the pins of
//! [`Pins`]: `burst` (an OOB burst is on the line), `mode` (0 idle, 1 D10.2, 2 ALIGNP stream, 3 Link words), `spd` (1 to 3) and, for one clock in 40 / 20 / 10
//! (Gen1 / Gen2 / Gen3 Dword time), `dwv` with `sym` = the four 10-bit characters of a Dword (character 0 in bits 9:0, `a` in bit 9 of each).

use crate::checker::{CheckCfg, Checker};
use crate::code::*;
use crate::device::Device;
use crate::fis::Dir;
use crate::host::Host;
use crate::oob::*;
use crate::phy::*;
use crate::Ps;

/// One OOB unit interval, the clock of the pin level models.
pub const CLK_PS: Ps = 667;

/// The pins of one direction of the cable.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Pins {
    pub burst: bool,
    pub dwv: bool,
    pub sym: [u16; 4],
    pub mode: u8,
    pub spd: u8,
}

impl Pins {
    /// `sym` packed into 40 bits (character 0 in bits 9:0).
    pub fn sym40(&self) -> u64 {
        self.sym.iter().enumerate().fold(0, |a, (i, c)| a | u64::from(*c) << (10 * i))
    }
    pub fn from_sym40(v: u64) -> [u16; 4] {
        [(v & 0x3FF) as u16, (v >> 10 & 0x3FF) as u16, (v >> 20 & 0x3FF) as u16, (v >> 30 & 0x3FF) as u16]
    }
}

fn mode_of(t: Tx) -> u8 {
    match t {
        Tx::Idle | Tx::Burst => 0,
        Tx::D102(_) => 1,
        Tx::Align(_) => 2,
        Tx::Link(_) => 3,
    }
}

fn speed_of(t: Tx, last: Speed) -> Speed {
    match t {
        Tx::D102(s) | Tx::Align(s) | Tx::Link(s) => s,
        _ => last,
    }
}

/// The node behind the Phy.
pub enum Node {
    Host(Box<Host>),
    Dev(Box<Device>),
}

enum PhyK {
    H(HostPhy),
    D(DevPhy),
}

/// One end of the cable.
pub struct Endpoint {
    phy: PhyK,
    pub node: Node,
    max: Speed,
    det_reset: Detector,
    det_wake: Detector,
    prev_burst: bool,
    enc: Enc,
    dec: Dec,
    last_tx: Tx,
    tx_since_clk: u64,
    clk: u64,
    last_rx: Option<Dword>,
    rx_prims: u32,
    rx_seen: u32,
    out: PhyOut,
    /// Host: hold the reset request until this time. Device: power-on reset.
    pub reset_until: Ps,
    /// DEVSLP as the host drives it (the sideband signal of the cable, 8.5): both ends see it; the Session sets it.
    pub devslp: bool,
    /// PHYRDY seen last clock.
    was_ready: bool,
    pub speed_up: Option<Speed>,
}

impl Endpoint {
    pub fn host(cfg: PhyCfg, host: Host) -> Endpoint {
        Endpoint::new(PhyK::H(HostPhy::new(cfg)), Node::Host(Box::new(host)), cfg.max)
    }

    pub fn device(cfg: PhyCfg, dev: Device) -> Endpoint {
        Endpoint::new(PhyK::D(DevPhy::new(cfg)), Node::Dev(Box::new(dev)), cfg.max)
    }

    fn new(phy: PhyK, node: Node, max: Speed) -> Endpoint {
        Endpoint {
            phy,
            node,
            max,
            det_reset: Detector::new(Oob::ResetInit, false),
            det_wake: Detector::new(Oob::ComWake, false),
            prev_burst: false,
            enc: Enc::default(),
            dec: Dec::default(),
            last_tx: Tx::Idle,
            tx_since_clk: 0,
            clk: 0,
            last_rx: None,
            rx_prims: 0,
            rx_seen: 0,
            out: PhyOut { tx: Tx::Idle, phyrdy: false, speed: Speed::G1 },
            reset_until: 0,
            devslp: false,
            was_ready: false,
            speed_up: None,
        }
    }

    pub fn host_mut(&mut self) -> Option<&mut Host> {
        match &mut self.node {
            Node::Host(h) => Some(h),
            _ => None,
        }
    }

    pub fn dev_mut(&mut self) -> Option<&mut Device> {
        match &mut self.node {
            Node::Dev(d) => Some(d),
            _ => None,
        }
    }

    /// The Phy state name (for traces and assertions).
    /// DevSleep_to_ReducedPwrState is supported by this end (8.5.1.2 c); the device also advertises it in IDENTIFY word 77 bit 7.
    pub fn set_devsleep_reduced(&mut self, on: bool) {
        match (&mut self.phy, &mut self.node) {
            (PhyK::H(p), _) => p.cfg.devsleep_reduced = on,
            (PhyK::D(p), Node::Dev(d)) => {
                p.cfg.devsleep_reduced = on;
                d.cfg.devsleep_reduced = on;
                d.build_identify();
            }
            _ => {}
        }
    }

    pub fn phy_state(&self) -> St {
        match &self.phy {
            PhyK::H(p) => p.st,
            PhyK::D(p) => p.st,
        }
    }

    pub fn phyrdy(&self) -> bool {
        self.out.phyrdy
    }

    pub fn negotiated(&self) -> Option<Speed> {
        match &self.phy {
            PhyK::H(p) => p.negotiated,
            PhyK::D(p) => p.negotiated,
        }
    }

    fn link_quiescent(&self) -> bool {
        match &self.node {
            Node::Host(h) => h.link.quiescent(),
            Node::Dev(d) => d.link.quiescent(),
        }
    }

    /// The Transport layer of this end asks to leave Partial / Slumber (9.6.5 LPM: the Link layer goes to WakeUp, the Phy sends COMWAKE).
    pub fn wake(&mut self) {
        match &mut self.node {
            Node::Host(h) => h.link.wakeup(),
            Node::Dev(d) => d.link.wakeup(),
        }
    }

    /// One clock: `rx` is what the other end drove in the previous clock.
    pub fn step(&mut self, now: Ps, rx: &Pins) -> Pins {
        self.clk += 1;
        // OOB detectors
        if rx.burst && !self.prev_burst {
            self.det_reset.rise(now);
            self.det_wake.rise(now);
        } else if !rx.burst && self.prev_burst {
            self.det_reset.fall(now);
            self.det_wake.fall(now);
        }
        if !rx.burst {
            self.det_reset.idle(now);
            self.det_wake.idle(now);
        }
        self.prev_burst = rx.burst;
        // received Dwords
        if rx.dwv && rx.mode == 3 {
            let (w, e) = self.dec.dword(rx.sym);
            let rxw = if e.is_some() { Dword { v: 0, k: 0xF } } else { w };
            self.last_rx = Some(rxw);
            match classify(rxw) {
                Rx::Prim(Prim::Align) => {}
                Rx::Prim(_) => self.rx_prims += 1,
                _ => self.rx_prims = 0,
            }
            self.rx_seen += 1;
        } else if rx.mode != 3 {
            self.rx_prims = 0;
            self.last_rx = None;
            self.dec = Dec::default();
        }
        let rx_spd = match rx.spd {
            1 => Speed::G1,
            2 => Speed::G2,
            _ => Speed::G3,
        };
        // a COMWAKE from the far end wakes this end's Link layer as well (9.6.5: the Phy leaves Partial / Slumber when the Link layer releases the request)
        if self.det_wake.asserted && self.link_quiescent() && self.phy_state() != St::DevSleep {
            self.wake();
        }
        let inp = PhyIn {
            reset: now < self.reset_until,
            rx_reset_init: self.det_reset.asserted,
            rx_wake: self.det_wake.asserted,
            rx_align: if rx.mode == 2 && rx_spd <= self.max { Some(rx_spd) } else { None },
            rx_prims: if rx.mode == 3 && rx_spd <= self.max { self.rx_prims } else { 0 },
            partial: match &self.node {
                Node::Host(h) => h.link.partial,
                Node::Dev(d) => d.link.partial,
            },
            slumber: match &self.node {
                Node::Host(h) => h.link.slumber,
                Node::Dev(d) => d.link.slumber,
            },
            devslp: self.devslp,
            devsleep_enabled: match &self.node {
                Node::Host(_) => false,
                Node::Dev(d) => d.devsleep_enabled(),
            },
        };
        let before = match &self.phy {
            PhyK::H(p) => p.st,
            PhyK::D(p) => p.st,
        };
        let out = match &mut self.phy {
            PhyK::H(p) => p.poll(now, &inp),
            PhyK::D(p) => p.poll(now, &inp),
        };
        let after = match &self.phy {
            PhyK::H(p) => p.st,
            PhyK::D(p) => p.st,
        };
        // a host Phy that was powered down in DevSleep comes back with the layers above it reset
        if before == St::DevSleep && !matches!(after, St::DevSleep | St::Partial | St::Slumber) {
            if let Node::Host(h) = &mut self.node {
                h.comreset();
            }
        }
        // a reset of the Phy is a reset of the node above (COMRESET sent / received)
        if after == St::Reset && before != St::Reset {
            match &mut self.node {
                Node::Host(h) => h.comreset(),
                Node::Dev(d) => d.reset(),
            }
        }
        self.out = out;
        if out.tx != self.last_tx {
            self.last_tx = out.tx;
            self.tx_since_clk = self.clk;
            if !matches!(out.tx, Tx::Link(_)) {
                self.enc = Enc::default();
            }
        }
        let mut pins = Pins { burst: out.tx == Tx::Burst, dwv: false, sym: [0; 4], mode: mode_of(out.tx), spd: speed_of(out.tx, out.speed) as u8 };
        // a Dword every 40 / 20 / 10 clocks while a stream is on the line
        let per = match speed_of(out.tx, out.speed) {
            Speed::G1 => 40,
            Speed::G2 => 20,
            Speed::G3 => 10,
        };
        let on_stream = matches!(out.tx, Tx::D102(_) | Tx::Align(_) | Tx::Link(_));
        if on_stream && (self.clk - self.tx_since_clk) % per == 0 {
            let w = match out.tx {
                Tx::D102(_) => Dword::data(0x4A4A_4A4A),
                Tx::Align(_) => Prim::Align.dword(),
                _ => {
                    let rxw = if self.rx_seen > 0 { self.last_rx.take().unwrap_or_else(|| Prim::Align.dword()) } else { Prim::Align.dword() };
                    let ready = out.phyrdy;
                    if let (true, Tx::Link(s)) = (!self.was_ready, out.tx) {
                        if let Node::Dev(d) = &mut self.node {
                            d.speed = s;
                            d.build_identify();
                        }
                    }
                    match &mut self.node {
                        Node::Host(h) => h.step(rxw, ready),
                        Node::Dev(d) => d.step(rxw, ready),
                    }
                }
            };
            pins.dwv = true;
            pins.sym = self.enc.dword(w);
        }
        // in Partial / Slumber no word is on the line, but the Link layer still runs: ChkPhyRdy -> NoCommPower -> WakeUp
        if !on_stream && !out.phyrdy && self.link_quiescent() && self.clk % 40 == 0 {
            let idle = Prim::Align.dword();
            match &mut self.node {
                Node::Host(h) => {
                    h.step(idle, false);
                }
                Node::Dev(d) => {
                    d.step(idle, false);
                }
            }
        }
        self.was_ready = out.phyrdy;
        pins
    }
}

/// Feeds the checker from the pins of both directions, at the clock of the testbench.
pub struct Tap {
    pub chk: Checker,
    burst0: [Ps; 2],
    prev: [Pins; 2],
    started: [bool; 2],
    /// `(time, direction, what)` of every primitive, when asked for (debugging a fault run).
    pub trace: Option<Vec<(Ps, usize, String)>>,
}

impl Tap {
    pub fn new(cfg: CheckCfg) -> Tap {
        Tap { chk: Checker::new(cfg), burst0: [0; 2], prev: [Pins::default(); 2], started: [false; 2], trace: None }
    }

    fn one(&mut self, i: usize, dir: Dir, now: Ps, p: &Pins) {
        let q = self.prev[i];
        if p.burst && !q.burst {
            self.burst0[i] = now;
        } else if !p.burst && q.burst {
            self.chk.burst(dir, self.burst0[i], now);
        }
        let to_tx = |m: u8, s: u8| {
            let sp = match s {
                1 => Speed::G1,
                2 => Speed::G2,
                _ => Speed::G3,
            };
            match m {
                1 => Tx::D102(sp),
                2 => Tx::Align(sp),
                3 => Tx::Link(sp),
                _ => Tx::Idle,
            }
        };
        if !self.started[i] || (p.mode, p.spd) != (q.mode, q.spd) {
            self.started[i] = true;
            if !p.burst {
                self.chk.tx(dir, now, to_tx(p.mode, p.spd));
            }
        }
        if p.dwv && p.mode == 3 {
            if let Some(t) = &mut self.trace {
                let mut d = Dec::default();
                let (w, _) = d.dword(p.sym);
                let s = match classify(w) {
                    Rx::Prim(x) => x.name().to_string(),
                    Rx::Data(_) => "data".into(),
                    Rx::Bad => "BAD".into(),
                };
                t.push((now, i, s));
            }
            self.chk.sym(dir, now, p.sym);
        }
        self.prev[i] = *p;
    }

    /// One clock of both directions.
    pub fn clock(&mut self, now: Ps, h2d: &Pins, d2h: &Pins) {
        self.one(0, Dir::H2D, now, h2d);
        self.one(1, Dir::D2H, now, d2h);
    }
}

/// A host endpoint and a device endpoint on one cable with the rule checker on the pins.
pub struct Session {
    pub host: Endpoint,
    pub dev: Endpoint,
    pub tap: Tap,
    pub now: Ps,
    /// A defect of the wire: changes the pins of a direction before the other end and the checker see them.
    pub wire: Option<crate::faults::Wire>,
    h2d: Pins,
    d2h: Pins,
    /// The level of the DEVSLP sideband signal (host to device).
    devslp: bool,
}

impl Session {
    pub fn new(host: Endpoint, dev: Endpoint, cfg: CheckCfg) -> Session {
        Session { host, dev, tap: Tap::new(cfg), now: 0, wire: None, h2d: Pins::default(), d2h: Pins::default(), devslp: false }
    }

    pub fn clock(&mut self) {
        let mut h = self.host.step(self.now, &self.d2h);
        let mut d = self.dev.step(self.now, &self.h2d);
        if let Some(w) = self.wire {
            w(self.now, 0, &mut h);
            w(self.now, 1, &mut d);
        }
        self.tap.clock(self.now, &h, &d);
        self.h2d = h;
        self.d2h = d;
        self.now += CLK_PS;
    }

    /// The host drives the DEVSLP sideband signal to `level` now (8.5.1.1): both Phys and the checker see the edge.
    pub fn set_devslp(&mut self, level: bool) {
        if level != self.devslp {
            self.devslp = level;
            self.host.devslp = level;
            self.dev.devslp = level;
            self.tap.chk.devslp(self.now, level);
        }
    }

    pub fn run_until(&mut self, t: Ps) {
        while self.now < t {
            self.clock();
        }
    }

    pub fn finish(&mut self) {
        let t = self.now;
        self.tap.chk.finish(t);
    }
}
