// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The host model on the D+ / D- pins of a full-speed device: a line-level PHY for a device under test that has no UTMI or ULPI side
//! (three FPGA pins and a pull-up, the circuit of a bit-banged USB device core).
//!
//! [`PinBench`] is clocked like [`crate::utmi::UtmiBench`] (one call per rising edge of the device's clock, 60 MHz: five clocks per
//! full-speed bit time; defined here), but at the pin level: the host's packets are encoded to NRZI / bit-stuffed line edges
//! ([`crate::line::encode`]), driven as `(oe, dp, dn)` and sampled back; the device's packets are rebuilt from the sampled `(dp, dn)`
//! edges with [`crate::line::PacketDecoder`] (SYNC, NRZI, bit stuffing and EOP are decoded from the pins, not handed over as bytes).
//! The same USB 2.0 checker as on the UTMI link sees every edge of both sides. The host program is the same `Bus` future
//! ([`crate::utmi::PhyBus`]) that runs over the UTMI PHY, so the host model and the class drivers run unchanged.
//!
//! Pin conventions (USB 2.0 7.1.7.3, 7.1.7.4.1): J is D+ high and D- low, K the opposite, SE0 both low. While the host releases the
//! line (`oe` low) the testbench resolves it (a device pull-up on D+ gives J, nobody driving and no pull-up gives SE0); an SE1 or
//! unknown level on a line nobody drives is counted in [`PinBench::bad_levels`]. Everything the sources leave to the implementation
//! (the 60 MHz sampling clock, the one-bit J the host drives after EOP before it releases the line) is "defined here".

use crate::Ps;
use crate::bus::RxMsg;
use crate::checker::{Checker, CheckerCfg};
use crate::line::{Line, PacketDecoder, Speed, Src, encode};
use crate::pkt::{Pid, parse};
use crate::utmi::{HostProgram, PhyBus, Shared};
use periph::Violation;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Waker};

/// The device clock the pins are sampled with: 60 MHz (defined here; five clocks per full-speed bit).
pub const PIN_CLK_HZ: u64 = 60_000_000;
/// A line edge scheduled at most this much after a clock edge is in force at that edge (the 1 ps roundings of the bit times).
const TOL: Ps = 1_000;

/// Time of the `c`-th rising clock edge in ps.
pub fn pin_cyc_ps(c: u64) -> Ps {
    (u128::from(c) * 1_000_000_000_000 / u128::from(PIN_CLK_HZ)) as Ps
}

/// The first clock edge at or after `t`.
fn cyc_at_or_after(t: Ps) -> u64 {
    let mut c = (u128::from(t) * u128::from(PIN_CLK_HZ)).div_ceil(1_000_000_000_000) as u64;
    while c > 0 && pin_cyc_ps(c - 1) >= t {
        c -= 1;
    }
    while pin_cyc_ps(c) < t {
        c += 1;
    }
    c
}

/// The pins as the device drives them (what the bench samples at a clock edge).
#[derive(Clone, Copy, Debug, Default)]
pub struct PinIn {
    /// The device clock is in reset: the host program does not run.
    pub reset: bool,
    pub dp: bool,
    pub dn: bool,
    /// The sampled D+ or D- is X or Z.
    pub x: bool,
}

/// What the host drives from the next clock on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PinOut {
    /// The host drives D+ and D-; low: it has released the line.
    pub oe: bool,
    pub dp: bool,
    pub dn: bool,
}

fn level(dp: bool, dn: bool) -> Option<Line> {
    match (dp, dn) {
        (true, false) => Some(Line::J),
        (false, true) => Some(Line::K),
        (false, false) => Some(Line::Se0),
        (true, true) => None,
    }
}

fn pins_of(l: Line) -> PinOut {
    match l {
        Line::J | Line::Idle => PinOut { oe: true, dp: true, dn: false },
        Line::K => PinOut { oe: true, dp: false, dn: true },
        Line::Se0 => PinOut { oe: true, dp: false, dn: false },
    }
}

/// A device packet being rebuilt from the sampled edges.
struct RxPkt {
    dec: PacketDecoder,
    /// The last sampled level (an SE0 followed by J ends the packet).
    last: Line,
}

/// The pin PHY + the host running a program, clocked once per rising device clock edge. This is what the Carcilator foreign module wraps.
pub struct PinBench {
    sh: Arc<Mutex<Shared>>,
    program: Option<HostProgram>,
    /// `Some` once the host program ended: Ok(summary) or Err(failure).
    pub result: Option<Result<String, String>>,
    pub chk: Checker,
    cyc: u64,
    /// What the host drives now (`None`: released) and what it will drive: (time, state or release).
    cur: Option<Line>,
    pending: VecDeque<(Ps, Option<Line>)>,
    /// The end of the last packet on the line, either side.
    last_end: Ps,
    in_reset: bool,
    rx: Option<RxPkt>,
    /// Samples of SE1 / X on a line nobody drives, and the first one's time.
    pub bad_levels: u64,
    pub first_bad: Option<Ps>,
    /// Packets rebuilt from the pins, with a line coding defect.
    pub rx_line_errors: u64,
    pub rx_packets: u64,
    pub tx_packets: u64,
    /// The packets on the line, host (H) and device (D), with the time of the SYNC: the first [`LOG_MAX`] (a trace for the foreign module).
    pub log: Vec<String>,
}

/// Packets kept in [`PinBench::log`].
pub const LOG_MAX: usize = 4000;

impl PinBench {
    /// `make` receives the bus port and returns the host program (typically `enumerate`, transfers, checks).
    pub fn new(chk_cfg: CheckerCfg, make: impl FnOnce(PhyBus) -> HostProgram) -> PinBench {
        let sh = Arc::new(Mutex::new(Shared::new()));
        let program = make(PhyBus { sh: sh.clone() });
        PinBench {
            sh,
            program: Some(program),
            result: None,
            chk: Checker::new(chk_cfg),
            cyc: 0,
            cur: None,
            pending: VecDeque::new(),
            last_end: 0,
            in_reset: false,
            rx: None,
            bad_levels: 0,
            first_bad: None,
            rx_line_errors: 0,
            rx_packets: 0,
            tx_packets: 0,
            log: Vec::new(),
        }
    }

    pub fn cycles(&self) -> u64 {
        self.cyc
    }

    pub fn protocol_violations(&self) -> &[Violation<crate::Rule>] {
        self.chk.violations()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Shared> {
        self.sh.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// One rising clock edge. `i` are the device's pins sampled at the edge; returns what the host drives for the next cycle.
    pub fn clock(&mut self, i: &PinIn) -> PinOut {
        let t = pin_cyc_ps(self.cyc);
        self.cyc += 1;
        let now = pin_cyc_ps(self.cyc);
        if i.reset {
            // the device is in reset: the host has not started
            self.lock().now = now;
            return self.out_at(now);
        }
        self.sample(i, t);
        self.lock().now = now;
        if let Some(p) = &mut self.program {
            let mut cx = Context::from_waker(Waker::noop());
            if let Poll::Ready(r) = p.as_mut().poll(&mut cx) {
                self.result = Some(r);
                self.program = None;
            }
        }
        self.apply_host(now);
        self.out_at(now)
    }

    /// The pins for the sample at `now`: every scheduled change up to `now` is in force.
    fn out_at(&mut self, now: Ps) -> PinOut {
        while let Some(&(t, st)) = self.pending.front() {
            if t > now + TOL {
                break;
            }
            self.cur = st;
            self.pending.pop_front();
        }
        self.cur.map_or(PinOut::default(), pins_of)
    }

    /// Take a sample of the pins at time `t` (the line as the previous clock's `out_at` left it).
    fn sample(&mut self, i: &PinIn, t: Ps) {
        if self.cur.is_some() {
            // the host drives: the sample is its own state (a conflict would be an unknown level)
            if i.x {
                self.note_bad(t);
            }
            self.lock().line_now = self.cur.unwrap_or(Line::J);
            return;
        }
        let Some(l) = (if i.x { None } else { level(i.dp, i.dn) }) else {
            self.note_bad(t);
            return;
        };
        self.lock().line_now = l;
        match self.rx.take() {
            None => {
                if l == Line::K {
                    self.chk.line(t, l, Src::Device);
                    self.rx = Some(RxPkt { dec: PacketDecoder::new(Speed::Fs, Src::Device, (t, l)), last: l });
                    let mut s = self.lock();
                    s.dev_sop = Some(t);
                    s.last_activity = t;
                }
            }
            Some(mut r) => {
                if l == r.last {
                    self.rx = Some(r);
                    return;
                }
                r.dec.push((t, l));
                self.chk.line(t, l, Src::Device);
                if r.last == Line::Se0 && l == Line::J {
                    self.rx = Some(r);
                    self.finish_rx(t);
                } else {
                    r.last = l;
                    self.rx = Some(r);
                }
            }
        }
    }

    fn note_bad(&mut self, t: Ps) {
        self.bad_levels += 1;
        self.first_bad.get_or_insert(t);
    }

    fn finish_rx(&mut self, t: Ps) {
        let Some(r) = self.rx.take() else { return };
        let p = r.dec.finish(None);
        let bad = p.stuff_error || !p.sync_ok || p.partial_byte || !p.eop_seen;
        self.rx_packets += 1;
        if self.log.len() < LOG_MAX {
            self.log.push(format!("D t={} len={} {:02x?}{}", p.sop, p.bytes.len(), p.bytes.iter().take(12).collect::<Vec<_>>(), if bad { " LINE-ERROR" } else { "" }));
        }
        if bad {
            self.rx_line_errors += 1;
        }
        self.last_end = self.last_end.max(t);
        let mut s = self.lock();
        s.dev_sop = None;
        s.last_activity = s.last_activity.max(t);
        s.rx_msgs.push_back(RxMsg { parsed: parse(&p.bytes), bytes: p.bytes, sop: p.sop, end: t, line_error: bad });
    }

    /// Apply what the host asked for in this cycle.
    fn apply_host(&mut self, now: Ps) {
        let (req, drive, spd, eop) = {
            let mut s = self.lock();
            (s.tx_req.take(), s.drive_req.take(), s.set_speed_req.take(), std::mem::take(&mut s.eop_req))
        };
        let floor = self.pending.back().map_or(now, |p| p.0.max(now));
        if eop {
            // the end of resume: SE0 without a bus reset
            self.pending.push_back((floor, Some(Line::Se0)));
            self.chk.line(floor, Line::Se0, Src::Host);
        }
        if let Some(sp) = spd {
            // a full-speed device: the bus stays at full speed
            self.chk.set_speed(Speed::Fs);
            self.lock().speed = Speed::Fs;
            let _ = sp;
        }
        if let Some(st) = drive {
            self.drive(st, floor);
        }
        if let Some(r) = req {
            let gap = Speed::Fs.bits_f(r.gap_bits);
            let want = (self.last_end + gap).max(floor);
            let sop = pin_cyc_ps(cyc_at_or_after(want));
            let is_sof = r.bytes.first() == Some(&Pid::Sof.byte());
            let w = encode(Speed::Fs, sop, &r.bytes, is_sof, &r.opts);
            for (t, st) in &w.edges {
                self.chk.line(*t, *st, Src::Host);
                self.pending.push_back((*t, Some(*st)));
            }
            // one bit time of J after EOP, then the host releases the line (defined here)
            let rel = w.end + Speed::Fs.bits_ps(1);
            self.pending.push_back((rel, None));
            self.last_end = w.end;
            self.tx_packets += 1;
            if self.log.len() < LOG_MAX {
                self.log.push(format!("H t={} {}", sop, r.note));
            }
            let mut s = self.lock();
            s.tx_end = Some(w.end);
            s.last_tx_end = w.end;
            s.last_activity = s.last_activity.max(w.end);
        }
    }

    fn drive(&mut self, st: Line, t: Ps) {
        match st {
            Line::Se0 => {
                if !self.in_reset {
                    self.in_reset = true;
                    self.chk.set_speed(Speed::Fs);
                    self.lock().speed = Speed::Fs;
                }
                self.pending.push_back((t, Some(Line::Se0)));
                self.chk.line(t, Line::Se0, Src::Host);
            }
            Line::K | Line::J => {
                self.pending.push_back((t, Some(st)));
                self.chk.line(t, st, Src::Host);
            }
            Line::Idle => {
                if self.in_reset {
                    self.in_reset = false;
                    self.last_end = t;
                    self.lock().last_activity = t;
                }
                self.pending.push_back((t, None));
                self.chk.line(t, Line::J, Src::Host);
                if self.chk.speed() != Speed::Fs {
                    self.chk.set_speed(Speed::Fs);
                }
            }
        }
    }

    /// The end of the run: the transfer-log violations the host program reported join the checker's, the checker is finished.
    pub fn finish(&mut self) {
        let (t, rep) = {
            let mut s = self.lock();
            (s.now, std::mem::take(&mut s.reported))
        };
        self.chk.extend_violations(rep);
        self.chk.finish(t);
    }
}
