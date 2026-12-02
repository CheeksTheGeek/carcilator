// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The USB 2.0 protocol checker: line level (edges: SYNC, rate, stuffing, EOP, inter-packet delay, reset / chirp / resume timing),
//! packet level (PID, CRC, lengths, directions) and transaction level (handshakes, data toggle, control stage, descriptors).
//! Every violation carries its own rule ID (`docs/ref/usb2/rules.md`).
//!
//! Input: line edges `(t, Line, Src)` in time order (`Checker::line`), where `Src` is whoever drives the line. The checker finds
//! packets itself; a packet that has any line-level or packet-level defect is "ignored by the receiver" (8.7.1) and does not move
//! the transaction state, as a real receiver would see it.

use crate::Ps;
use crate::desc::{EpDesc, EpType, Setup, dtype, parse_endpoints, req};
use crate::line::{Line, PacketDecoder, RxPacket, Speed, Src};
use crate::pkt::{Group, Packet, Parsed, Pid, parse};
use crate::rev::{Ecn, Rev};
use crate::rules::Rule;
use periph::Violation;
use std::collections::HashMap;

const US: Ps = 1_000_000;
const MS: Ps = 1_000_000_000;

/// Checker configuration.
#[derive(Clone, Debug)]
pub struct CheckerCfg {
    pub speed: Speed,
    /// The address of the one device the checker follows (0 until SET_ADDRESS completes).
    pub dev_addr: u8,
    /// Endpoints known in advance (otherwise learned from the configuration descriptor the device returns).
    pub eps: Vec<EpDesc>,
    /// A low-speed device behind a full-speed hub: downstream LS packets need PRE (8.6.5).
    pub ls_via_hub: bool,
    /// Allowed rate error in ppm over the SYNC pattern (defined here: HS 500, FS 2500, LS 15000 when `None`).
    pub rate_tol_ppm: Option<f64>,
    /// The errata / ECNs the checker holds the bus to (default: all, `docs/ref/usb2/versions.md`).
    pub rev: Rev,
    /// The device is a directly connected inbox native eUSB2 device (bcdUSB 0220H is allowed, Double Isochronous IN ECN).
    pub eusb2_native: bool,
}

impl CheckerCfg {
    pub fn new(speed: Speed) -> CheckerCfg {
        CheckerCfg { speed, dev_addr: 0, eps: Vec::new(), ls_via_hub: false, rate_tol_ppm: None, rev: Rev::LATEST, eusb2_native: false }
    }
}

#[derive(Clone, Copy, Debug)]
struct Prev {
    src: Src,
    end: Ps,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    In,
    Out,
    Setup,
    Ping,
}

#[derive(Clone, Debug)]
struct Cur {
    kind: Kind,
    ep: u8,
    /// Data packet of this transaction (PID bit, payload) once seen.
    data: Option<(bool, Vec<u8>)>,
}

#[derive(Clone, Copy, Debug)]
struct Pend {
    responder: Src,
    since: Ps,
    rule: Rule,
}

#[derive(Clone, Copy, Debug, Default)]
struct Tog {
    last: Option<bool>,
    acked: bool,
}

impl Tog {
    fn expected(self) -> bool {
        match self.last {
            None => false,
            Some(l) => {
                if self.acked {
                    !l
                } else {
                    l
                }
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    Data,
    Status,
    Done,
}

#[derive(Clone, Debug)]
struct Ctl {
    setup: Setup,
    stage: Stage,
    bytes: Vec<u8>,
    out_len: usize,
}

/// The checker.
pub struct Checker {
    cfg: CheckerCfg,
    speed: Speed,
    v: Vec<Violation<Rule>>,
    // line state
    cur_state: Line,
    cur_t: Ps,
    cur_src: Src,
    pk: Option<PacketDecoder>,
    in_reset: bool,
    reset_t0: Ps,
    dev_chirp: Option<(Ps, Ps)>,
    host_chirps: Vec<(Ps, Ps)>,
    resume_pending: bool,
    idle_since: Ps,
    quiet: Option<(Ps, Rule)>,
    prev: Option<Prev>,
    prev_pre_end: Option<Ps>,
    last_sof: Option<(Ps, u16, u32)>,
    // transaction state
    dev_addr: u8,
    cur: Option<Cur>,
    pend: Option<Pend>,
    tog: HashMap<(u8, bool), Tog>,
    eps: HashMap<(u8, bool), EpDesc>,
    /// Endpoints (number, direction IN) of every interface setting (interface, alternate setting) of the configuration read.
    if_eps: HashMap<(u8, u8), Vec<(u8, bool)>>,
    ctl: Option<Ctl>,
    mps0: usize,
    /// Number of packets seen (a sanity statistic).
    pub packets: u64,
    /// Number of transactions that completed with ACK from either side.
    pub acked: u64,
    /// Resume signalling segments evaluated by rules USB-L17 / L18 / L19 (a rule that never ran proves nothing).
    pub resumes_host: u32,
    pub resumes_dev: u32,
    /// The idle time (ps) before the last device-driven resume K, as rule USB-L19 measured it.
    pub wake_idle_ps: Option<Ps>,
    /// high-speed SOFs seen (the microframe clock of the NAK-rate rule USB-X11)
    uframes: u64,
    nak_last: HashMap<u8, u64>,
    bcd_usb: Option<u16>,
    dev_class: Option<[u8; 3]>,
}

impl Checker {
    pub fn new(cfg: CheckerCfg) -> Checker {
        let speed = cfg.speed;
        let mut c = Checker {
            speed,
            v: Vec::new(),
            cur_state: if speed == Speed::Hs { Line::Idle } else { Line::J },
            cur_t: 0,
            cur_src: Src::Host,
            pk: None,
            in_reset: false,
            reset_t0: 0,
            dev_chirp: None,
            host_chirps: Vec::new(),
            resume_pending: false,
            idle_since: 0,
            quiet: None,
            prev: None,
            prev_pre_end: None,
            last_sof: None,
            dev_addr: cfg.dev_addr,
            cur: None,
            pend: None,
            tog: HashMap::new(),
            eps: HashMap::new(),
            if_eps: HashMap::new(),
            ctl: None,
            mps0: 0,
            packets: 0,
            acked: 0,
            resumes_host: 0,
            resumes_dev: 0,
            wake_idle_ps: None,
            uframes: 0,
            nak_last: HashMap::new(),
            bcd_usb: None,
            dev_class: None,
            cfg,
        };
        for e in c.cfg.eps.clone() {
            c.eps.insert((e.number(), e.is_in()), e);
        }
        c
    }

    pub fn violations(&self) -> &[Violation<Rule>] {
        &self.v
    }

    /// Add violations found outside the bus (the host's transfer log, `usb::xfer::check`).
    pub fn extend_violations(&mut self, v: Vec<Violation<Rule>>) {
        self.v.extend(v);
    }

    pub fn rules(&self) -> Vec<Rule> {
        let mut r: Vec<Rule> = self.v.iter().map(|x| x.rule).collect();
        r.sort();
        r.dedup();
        r
    }

    pub fn speed(&self) -> Speed {
        self.speed
    }

    /// The bus changed signalling speed (after the chirp handshake, or between a PRE packet and a low-speed packet).
    pub fn set_speed(&mut self, s: Speed) {
        self.speed = s;
        if self.pk.is_none() && !self.in_reset {
            self.cur_state = if s == Speed::Hs { Line::Idle } else { Line::J };
        }
    }

    fn viol(&mut self, rule: Rule, t: Ps, msg: String) {
        self.v.push(Violation { rule, t, msg });
    }

    // ------------------------------------------------------------------------------------------------------------------
    // line level
    // ------------------------------------------------------------------------------------------------------------------

    /// One line-state change at time `t` driven by `src`.
    pub fn line(&mut self, t: Ps, st: Line, src: Src) {
        let (prev_st, prev_t, prev_src) = (self.cur_state, self.cur_t, self.cur_src);
        self.on_segment(prev_st, prev_t, t, prev_src, st);
        self.step_packet(prev_st, prev_t, t, st, src);
        self.cur_state = st;
        self.cur_t = t;
        self.cur_src = src;
    }

    fn step_packet(&mut self, prev_st: Line, prev_t: Ps, t: Ps, st: Line, src: Src) {
        let sp = self.speed;
        match self.pk.take() {
            None => {
                if self.in_reset {
                    return;
                }
                let start = match sp {
                    Speed::Hs => prev_st == Line::Idle && matches!(st, Line::J | Line::K),
                    _ => prev_st == Line::J && st == Line::K,
                };
                if start {
                    self.pk = Some(PacketDecoder::new(sp, src, (t, st)));
                }
            }
            Some(mut d) => {
                let dt = t - prev_t;
                let long = sp != Speed::Hs && prev_st != Line::Se0 && dt > sp.bits_ps(32);
                let long_hs = sp == Speed::Hs && matches!(prev_st, Line::J | Line::K) && dt > sp.bits_ps(48);
                if long || long_hs {
                    return; // not a packet: a resume, chirp or other long state
                }
                d.push((t, st));
                let done = match sp {
                    Speed::Hs => st == Line::Idle,
                    _ => prev_st == Line::Se0 && st == Line::J,
                };
                if done {
                    let rx = d.finish(None);
                    self.on_packet(rx);
                } else {
                    self.pk = Some(d);
                }
            }
        }
    }

    fn quiet_until(&mut self, t: Ps, rule: Rule) {
        self.quiet = Some((t + 10 * MS, rule));
    }

    fn on_segment(&mut self, state: Line, t0: Ps, t1: Ps, src: Src, next: Line) {
        let dur = t1 - t0;
        match state {
            Line::Se0 => {
                if dur >= 2_500_000 || self.in_reset {
                    if !self.in_reset {
                        self.in_reset = true;
                        self.reset_t0 = t0;
                        self.dev_chirp = None;
                        self.host_chirps.clear();
                        self.pk = None;
                    }
                    if next != Line::K {
                        self.end_reset(t1);
                    }
                } else if self.resume_pending {
                    self.resume_pending = false;
                    self.quiet_until(t1, Rule::ResumeRecovery);
                    self.idle_since = t1;
                }
            }
            Line::K | Line::J if self.in_reset => {
                if state == Line::K && self.dev_chirp.is_none() && src == Src::Device {
                    self.dev_chirp = Some((t0, t1));
                } else {
                    if !(40 * US..=60 * US).contains(&dur) {
                        self.viol(Rule::HostChirpWidth, t0, format!("host chirp {state:?} lasts {dur} ps"));
                    }
                    self.host_chirps.push((t0, t1));
                }
            }
            Line::K if dur >= 20 * US => {
                // resume signalling (K) after suspend: no packet has a K state this long (the longest is a 7-bit run)
                self.pk = None;
                match src {
                    Src::Host => {
                        self.resumes_host += 1;
                        if dur < 20 * MS {
                            self.viol(Rule::ResumeHost, t0, format!("host resume lasts {dur} ps"));
                        }
                    }
                    Src::Device => {
                        self.resumes_dev += 1;
                        if !(MS..=15 * MS).contains(&dur) {
                            self.viol(Rule::ResumeDevice, t0, format!("device resume lasts {dur} ps"));
                        }
                        self.wake_idle_ps = Some(t0.saturating_sub(self.idle_since));
                        if t0.saturating_sub(self.idle_since) < 5 * MS {
                            self.viol(Rule::WakeIdle, t0, format!("device resume after {} ps idle", t0.saturating_sub(self.idle_since)));
                        }
                    }
                }
                if next == Line::Se0 {
                    self.resume_pending = true;
                } else if next != Line::K {
                    // (K to K is the host taking over the device's resume: the recovery interval starts when the signalling ends)
                    self.quiet_until(t1, Rule::ResumeRecovery);
                    self.idle_since = t1;
                }
            }
            Line::J if dur >= MS => {
                self.pk = None;
            }
            _ => {}
        }
    }

    fn end_reset(&mut self, t_end: Ps) {
        self.in_reset = false;
        let len = t_end - self.reset_t0;
        let t0 = self.reset_t0;
        if len < 10 * MS {
            self.viol(Rule::ResetLength, t_end, format!("reset lasts {len} ps"));
        }
        if let Some((a, b)) = self.dev_chirp {
            if b - a < MS {
                self.viol(Rule::DeviceChirp, a, format!("device chirp K lasts {} ps", b - a));
            }
            if b - t0 > 7 * MS {
                self.viol(Rule::DeviceChirp, b, format!("device chirp ends {} ps after reset start", b - t0));
            }
            if let (Some(&(h0, _)), Some(&(_, h1))) = (self.host_chirps.first(), self.host_chirps.last()) {
                if h0 - b > 100 * US {
                    self.viol(Rule::HostChirpStart, h0, format!("host chirp starts {} ps after the device chirp", h0 - b));
                }
                let before_end = t_end - h1;
                if !(100 * US..=500 * US).contains(&before_end) {
                    self.viol(Rule::HostChirpEnd, h1, format!("host chirp ends {before_end} ps before the end of reset"));
                }
            }
        }
        // the device is in its default state again: address 0, data toggles initialised, no control transfer in flight
        self.dev_addr = 0;
        self.tog.clear();
        self.ctl = None;
        // a bus reset restarts the host's frame timer: no phase relation to the SOFs before it
        self.last_sof = None;
        self.quiet_until(t_end, Rule::ResetRecovery);
        self.idle_since = t_end;
        self.prev = None;
        self.cur = None;
        self.pend = None;
    }

    // ------------------------------------------------------------------------------------------------------------------
    // packet level
    // ------------------------------------------------------------------------------------------------------------------

    fn on_packet(&mut self, rx: RxPacket) {
        self.packets += 1;
        let sp = rx.speed;
        let sop = rx.sop;
        let mut defect = false;
        if !rx.sync_ok {
            self.viol(Rule::Sync, sop, "SYNC pattern wrong".into());
            defect = true;
        }
        let nominal = sp.bits_ps(1) as f64;
        if let Some(m) = rx.measured_bit_ps {
            let tol = self.cfg.rate_tol_ppm.unwrap_or(match sp {
                Speed::Hs => 500.0,
                Speed::Fs => 2500.0,
                Speed::Ls => 15000.0,
            });
            let ppm = (m / nominal - 1.0).abs() * 1e6;
            if ppm > tol {
                self.viol(Rule::DataRate, sop, format!("bit time {m:.1} ps is {ppm:.0} ppm off {nominal:.1} ps"));
            }
        }
        if rx.stuff_error {
            self.viol(Rule::BitStuff, sop, "more than six consecutive ones".into());
            defect = true;
        }
        if rx.partial_byte {
            self.viol(Rule::ByteAlign, sop, "packet is not a whole number of bytes".into());
            defect = true;
        }
        let is_sof = rx.bytes.first() == Some(&Pid::Sof.byte());
        if sp == Speed::Hs {
            let want = if is_sof { 40 } else { 8 };
            if rx.eop_syms != want {
                self.viol(Rule::HsEop, rx.end, format!("HS EOP is {} symbols, expected {want}", rx.eop_syms));
            }
        } else {
            let (lo, hi) = if sp == Speed::Fs { (160_000, 175_000) } else { (1_250_000, 1_500_000) };
            // a 2-bit SE0 is 166.7 ns (FS) / 1.333 us (LS); allow the rounding of the ps time base (1 ps)
            if rx.se0_ps + 1 < lo || rx.se0_ps > hi + 1 {
                self.viol(Rule::FsEop, rx.end, format!("SE0 of the EOP lasts {} ps", rx.se0_ps));
            }
        }
        // inter-packet delay
        if let Some(p) = self.prev {
            let gap = sop.saturating_sub(p.end);
            if sp == Speed::Hs && p.src == Src::Host && rx.src == Src::Host {
                if gap + 1 < sp.bits_ps(88) {
                    self.viol(Rule::IpdHostPair, sop, format!("host packets {gap} ps apart"));
                }
            } else if !(sp == Speed::Ls && self.prev_pre_end.is_some()) {
                // (the gap between PRE and a low-speed packet is the hub setup interval of rule USB-P12)
                let min = if sp == Speed::Hs { sp.bits_ps(8) } else { sp.bits_ps(2) };
                if gap + 1 < min {
                    self.viol(Rule::IpdMin, sop, format!("inter-packet delay {gap} ps"));
                }
            }
        }
        if let Some((until, rule)) = self.quiet
            && rx.src == Src::Host
            && !is_sof
            && sop < until
        {
            self.viol(rule, sop, format!("host packet {} ps before the recovery interval ends", until - sop));
        }
        if is_sof && rx.src == Src::Host {
            self.check_sof_interval(&rx);
        }
        // PRE
        let first = rx.bytes.first().copied();
        let pid = first.filter(|b| b & 0xF == (!b >> 4) & 0xF).map(|b| Pid::from_nibble(b & 0xF));
        if self.cfg.ls_via_hub && sp == Speed::Ls && rx.src == Src::Host {
            match self.prev_pre_end {
                None => self.viol(Rule::PreambleMissing, sop, "low-speed packet without PRE".into()),
                Some(e) => {
                    if sop.saturating_sub(e) < Speed::Fs.bits_ps(4) {
                        self.viol(Rule::PreambleGap, sop, format!("hub setup interval {} ps", sop.saturating_sub(e)));
                    }
                }
            }
        }
        self.prev_pre_end = if pid == Some(Pid::Pre) && sp == Speed::Fs && rx.src == Src::Host { Some(rx.end) } else { None };
        self.prev = Some(Prev { src: rx.src, end: rx.end });
        self.idle_since = rx.end;
        // PID level
        let parsed = parse(&rx.bytes);
        match &parsed {
            Parsed::PidCheck | Parsed::Empty => {
                self.viol(Rule::PidCheck, sop, "PID check bits are not the complement".into());
                defect = true;
            }
            Parsed::TokenLength(n) => {
                self.viol(Rule::TokenLength, sop, format!("token packet of {n} bytes"));
                defect = true;
            }
            Parsed::BadCrc5(p) => {
                self.viol(Rule::Crc5, sop, format!("{} CRC5 wrong", p.name()));
                defect = true;
            }
            Parsed::HandshakeLength(n) => {
                self.viol(Rule::HandshakeLength, sop, format!("handshake packet of {n} bytes"));
                defect = true;
            }
            Parsed::DataLength(n) => {
                self.viol(Rule::DataLength, sop, format!("data packet of {n} bytes"));
                defect = true;
            }
            Parsed::BadCrc16(p) => {
                self.viol(Rule::Crc16, sop, format!("{} CRC16 wrong", p.name()));
                defect = true;
            }
            Parsed::Unsupported(_) | Parsed::Ok(_) => {}
        }
        if let Some(p) = pid {
            if p.hs_only() && sp != Speed::Hs {
                self.viol(Rule::PidSpeed, sop, format!("{} at {}", p.name(), sp.name()));
            }
            if rx.src == Src::Device && (p.is_token() || p == Pid::Split) {
                self.viol(Rule::TokenFromDevice, sop, format!("device sent {}", p.name()));
            }
            if rx.src == Src::Host && matches!(p, Pid::Nak | Pid::Stall | Pid::Nyet) {
                self.viol(Rule::HostNakStall, sop, format!("host sent {}", p.name()));
            }
            if p.group() == Group::Data && rx.bytes.len() >= 3 {
                let len = rx.bytes.len() - 3;
                let mut limit = sp.max_payload();
                if let Some(c) = &self.cur
                    && let Some(e) = self.eps.get(&(c.ep, c.kind == Kind::In))
                {
                    limit = limit.min(usize::from(e.max_packet & 0x7FF));
                } else if let Some(c) = &self.cur
                    && c.ep == 0
                    && self.mps0 != 0
                {
                    limit = limit.min(self.mps0);
                }
                if len > limit {
                    self.viol(Rule::MaxPayload, sop, format!("{len} byte payload, limit {limit}"));
                }
            }
        }
        if pid == Some(Pid::Pre) && !defect {
            return; // a PRE packet is addressed to the hub, not part of a transaction
        }
        match parsed {
            Parsed::Ok(pkt) if !defect => self.txn_packet(pkt, &rx),
            _ => self.txn_corrupt(&rx),
        }
    }

    fn check_sof_interval(&mut self, rx: &RxPacket) {
        let frame = match parse(&rx.bytes) {
            Parsed::Ok(Packet::Sof { frame }) => Some(frame),
            _ => None,
        };
        let sp = rx.speed;
        if sp == Speed::Hs {
            self.uframes += 1;
        }
        let nominal = if sp == Speed::Hs { 125 * US } else { MS };
        let tol = if sp == Speed::Hs { 62_500 } else { 500_000 };
        if let Some((t_prev, f_prev, run)) = self.last_sof {
            let dt = rx.sop - t_prev;
            if dt >= nominal + nominal / 2 && self.cfg.rev.has(Ecn::PhaseLockedSof) {
                // a gap (a selective suspend): the host kept its frame timer running, so the SOFs after it are phase-locked to those
                // before it (Phase-locked SOFs ECN, 7.1.7.7 / 10.2.3): the gap is a whole number of intervals
                let k = (dt + nominal / 2) / nominal;
                let dev = dt.abs_diff(k * nominal);
                if dev > tol * k {
                    self.viol(Rule::SofInterval, rx.sop, format!("SOF after a gap of {dt} ps is {dev} ps off the frame grid of the SOFs before the gap"));
                }
            }
            if dt < nominal + nominal / 2 && dt.abs_diff(nominal) > tol {
                self.viol(Rule::SofInterval, rx.sop, format!("SOF interval {dt} ps"));
            }
            if let Some(f) = frame {
                let ok = if sp == Speed::Hs {
                    if run >= 8 { f == (f_prev + 1) & 0x7FF } else { f == f_prev || f == (f_prev + 1) & 0x7FF }
                } else {
                    f == (f_prev + 1) & 0x7FF
                };
                // an interval of a missed SOF (two intervals) cannot be judged
                if !ok && dt < nominal + nominal / 2 {
                    self.viol(Rule::SofNumber, rx.sop, format!("frame {f} after {f_prev} (run {run})"));
                }
                let new_run = if f == f_prev { run + 1 } else { 1 };
                self.last_sof = Some((rx.sop, f, new_run));
                return;
            }
        }
        if let Some(f) = frame {
            self.last_sof = Some((rx.sop, f, 1));
        }
    }

    // ------------------------------------------------------------------------------------------------------------------
    // transaction level
    // ------------------------------------------------------------------------------------------------------------------

    fn window(&self) -> Ps {
        if self.speed == Speed::Hs { Speed::Hs.bits_ps(816) } else { self.speed.bits_ps(18) }
    }

    fn min_wait(&self) -> Ps {
        if self.speed == Speed::Hs { Speed::Hs.bits_ps(736) } else { self.speed.bits_ps(18) }
    }

    /// Settle the pending response expectation against a packet that starts at `sop` from `src`. Returns true if it is a response.
    fn resolve_pending(&mut self, src: Src, sop: Ps) -> bool {
        let Some(p) = self.pend.take() else { return false };
        let gap = sop.saturating_sub(p.since);
        let win = self.window();
        if src == p.responder && gap < win {
            let sp = self.speed;
            let max = if sp == Speed::Hs {
                sp.bits_ps(192)
            } else if src == Src::Device {
                sp.bits_ps(13) / 2
            } else {
                sp.bits_ps(15) / 2
            };
            if gap > max {
                self.viol(Rule::IpdResponse, sop, format!("response {gap} ps after the packet (limit {max} ps)"));
            }
            true
        } else {
            if gap >= win {
                self.viol(p.rule, sop, format!("no response within {win} ps (next packet after {gap} ps)"));
            } else if src == Src::Host && gap < self.min_wait() {
                self.viol(Rule::HostGaveUp, sop, format!("host sent a packet {gap} ps after one that expects a response"));
            }
            false
        }
    }

    /// Call at the end of the run to settle an outstanding response expectation.
    pub fn finish(&mut self, t: Ps) {
        if let Some(p) = self.pend.take()
            && t.saturating_sub(p.since) >= self.window()
        {
            self.viol(p.rule, t, "no response before the end of the run".into());
        }
    }

    fn txn_corrupt(&mut self, rx: &RxPacket) {
        // a corrupted packet from the expected responder still is a response (it started); anything else drops the transaction
        self.resolve_pending(rx.src, rx.sop);
        self.cur = None;
    }

    fn ep_type(&self, ep: u8, dir_in: bool) -> EpType {
        if ep == 0 {
            return EpType::Control;
        }
        self.eps.get(&(ep, dir_in)).map(|e| e.ty).unwrap_or(EpType::Bulk)
    }

    fn txn_packet(&mut self, pkt: Packet, rx: &RxPacket) {
        let (sop, end, src) = (rx.sop, rx.end, rx.src);
        self.resolve_pending(src, sop);
        match pkt {
            Packet::Sof { .. } => {}
            Packet::Token { pid, addr, ep } => {
                if addr != self.dev_addr || src != Src::Host {
                    self.cur = None;
                    return;
                }
                let kind = match pid {
                    Pid::In => Kind::In,
                    Pid::Out => Kind::Out,
                    Pid::Setup => Kind::Setup,
                    Pid::Ping => Kind::Ping,
                    _ => {
                        self.cur = None;
                        return;
                    }
                };
                self.cur = Some(Cur { kind, ep, data: None });
                match kind {
                    Kind::In => self.pend = Some(Pend { responder: Src::Device, since: end, rule: Rule::MissingData }),
                    Kind::Ping => self.pend = Some(Pend { responder: Src::Device, since: end, rule: Rule::MissingHandshake }),
                    _ => {}
                }
            }
            Packet::Data { pid, data } => {
                let Some(mut c) = self.cur.take() else { return };
                let bit = pid == Pid::Data1;
                match (c.kind, src) {
                    (Kind::Setup, Src::Host) | (Kind::Out, Src::Host) if c.data.is_none() => {
                        self.host_data(&c, pid, bit, &data, rx);
                        c.data = Some((bit, data));
                        self.cur = Some(c);
                    }
                    (Kind::In, Src::Device) if c.data.is_none() => {
                        self.device_data(&c, pid, bit, &data, rx);
                        c.data = Some((bit, data));
                        self.cur = Some(c);
                    }
                    _ => {}
                }
            }
            Packet::Handshake(h) => {
                let Some(c) = self.cur.take() else { return };
                self.handshake(&c, h, src, sop);
            }
        }
    }

    fn toggle_check(&mut self, ep: u8, dir_in: bool, bit: bool, t: Ps) {
        let st = self.tog.entry((ep, dir_in)).or_default();
        let exp = st.expected();
        if bit != exp {
            let m = format!("ep {ep} {} data PID DATA{} where DATA{} is due", if dir_in { "IN" } else { "OUT" }, u8::from(bit), u8::from(exp));
            self.viol(Rule::DataToggle, t, m);
        }
        let st = self.tog.entry((ep, dir_in)).or_default();
        st.last = Some(bit);
        st.acked = false;
    }

    fn host_data(&mut self, c: &Cur, pid: Pid, bit: bool, data: &[u8], rx: &RxPacket) {
        let (ep, end, sop) = (c.ep, rx.end, rx.sop);
        if c.kind == Kind::Setup {
            if pid != Pid::Data0 || data.len() != 8 {
                self.viol(Rule::SetupData, sop, format!("SETUP data {} len {}", pid.name(), data.len()));
            }
            // a SETUP initialises both sequence bits: the data stage starts with DATA1 (8.6.1)
            for dir in [false, true] {
                self.tog.insert((ep, dir), Tog { last: Some(false), acked: true });
            }
            if let Some(s) = Setup::parse(data) {
                if s.b_request == req::SET_ADDRESS && s.kind() == 0 && (s.w_length != 0 || s.w_value > 127 || s.w_index != 0) {
                    self.viol(Rule::SetAddressStatus, sop, format!("SET_ADDRESS {s:?}"));
                }
                if s.b_request == req::SET_INTERFACE && s.kind() == 0 && (s.bm_request_type != 0x01 || s.w_length != 0 || s.w_value > 255 || s.w_index > 255) {
                    self.viol(Rule::SetInterfaceRequest, sop, format!("SET_INTERFACE {s:?}"));
                }
                self.ctl = Some(Ctl { setup: s, stage: if s.w_length == 0 { Stage::Status } else { Stage::Data }, bytes: Vec::new(), out_len: 0 });
            }
            self.pend = Some(Pend { responder: Src::Device, since: end, rule: Rule::MissingHandshake });
            return;
        }
        let ty = self.ep_type(ep, false);
        if ty == EpType::Isochronous {
            if self.speed == Speed::Fs && pid != Pid::Data0 {
                self.viol(Rule::IsoPid, sop, format!("FS isochronous OUT data {}", pid.name()));
            }
            return;
        }
        if ep == 0 {
            self.status_check(false, pid, data.len(), sop);
        }
        self.toggle_check(ep, false, bit, sop);
        self.pend = Some(Pend { responder: Src::Device, since: end, rule: Rule::MissingHandshake });
    }

    fn device_data(&mut self, c: &Cur, pid: Pid, bit: bool, data: &[u8], rx: &RxPacket) {
        let (ep, end, sop) = (c.ep, rx.end, rx.sop);
        let ty = self.ep_type(ep, true);
        if ty == EpType::Isochronous {
            if self.speed == Speed::Fs && pid != Pid::Data0 {
                self.viol(Rule::IsoPid, sop, format!("FS isochronous IN data {}", pid.name()));
            }
            return;
        }
        if ep == 0 {
            self.status_check(true, pid, data.len(), sop);
            if let Some(ctl) = &self.ctl
                && ctl.stage == Stage::Data
                && ctl.setup.dir_in()
                && ctl.setup.b_request == req::GET_DESCRIPTOR
                && ctl.bytes.len() + data.len() > usize::from(ctl.setup.w_length)
            {
                self.viol(Rule::GetDescriptorLength, sop, format!("{} bytes returned for wLength {}", ctl.bytes.len() + data.len(), ctl.setup.w_length));
            }
        }
        self.toggle_check(ep, true, bit, sop);
        self.pend = Some(Pend { responder: Src::Host, since: end, rule: Rule::HostNoAck });
    }

    /// X10: a control status stage packet is a zero-length DATA1.
    fn status_check(&mut self, dir_in: bool, pid: Pid, len: usize, t: Ps) {
        let Some(ctl) = &self.ctl else { return };
        let data_dir_in = ctl.setup.dir_in();
        let is_status = match ctl.stage {
            Stage::Done => false,
            Stage::Status => dir_in == (ctl.setup.w_length == 0 || !data_dir_in),
            Stage::Data => dir_in != data_dir_in,
        };
        if is_status && (len != 0 || pid != Pid::Data1) {
            self.viol(Rule::StatusStage, t, format!("status stage {} len {len}", pid.name()));
        }
    }

    fn handshake(&mut self, c: &Cur, h: Pid, src: Src, t: Ps) {
        let ty = self.ep_type(c.ep, c.kind == Kind::In);
        let iso = ty == EpType::Isochronous;
        let hs = self.speed == Speed::Hs;
        match (c.kind, src) {
            (Kind::Out | Kind::Setup, Src::Device) if c.data.is_some() => {
                if iso {
                    self.viol(Rule::IsoHandshake, t, format!("{} after isochronous OUT data", h.name()));
                    return;
                }
                if c.kind == Kind::Setup {
                    if h != Pid::Ack {
                        self.viol(Rule::SetupHandshake, t, format!("{} to SETUP data", h.name()));
                    }
                } else {
                    // NYET belongs to high-speed bulk and control OUT endpoints (8.5.1, 8.5.2); an interrupt endpoint answers ACK / NAK / STALL (8.5.4)
                    let ok = matches!(h, Pid::Ack | Pid::Nak | Pid::Stall) || (hs && h == Pid::Nyet && ty != EpType::Interrupt);
                    if !ok {
                        self.viol(Rule::HandshakeKind, t, format!("{} after OUT data", h.name()));
                    }
                    if h == Pid::Nak && hs {
                        self.nak_rate(c.ep, t);
                    }
                }
                if matches!(h, Pid::Ack | Pid::Nyet) {
                    self.acked += 1;
                    self.tog.entry((c.ep, false)).or_default().acked = true;
                    self.data_acked(c, false);
                }
            }
            (Kind::Ping, Src::Device) => {
                // 8.5.1: "a NAK or an ACK handshake"; the errata of 2000-12-07 add STALL (8.5.1, 8.5.1.1)
                let stall_ok = self.cfg.rev.has(Ecn::Errata2000);
                if !(matches!(h, Pid::Ack | Pid::Nak) || (stall_ok && h == Pid::Stall)) {
                    self.viol(Rule::HandshakeKind, t, format!("{} after PING", h.name()));
                }
                // before the errata every NAK counted against the NAK rate, a NAK to a PING included
                if h == Pid::Nak && !self.cfg.rev.has(Ecn::Errata2000) {
                    self.nak_rate(c.ep, t);
                }
            }
            (Kind::In, Src::Device) if c.data.is_none() => {
                if !matches!(h, Pid::Nak | Pid::Stall) {
                    self.viol(Rule::HandshakeKind, t, format!("{} to an IN token", h.name()));
                }
            }
            (Kind::In, Src::Host) if c.data.is_some() => {
                if iso {
                    self.viol(Rule::IsoHandshake, t, format!("{} after isochronous IN data", h.name()));
                    return;
                }
                if h != Pid::Ack {
                    self.viol(Rule::HandshakeKind, t, format!("host answered IN data with {}", h.name()));
                } else {
                    self.acked += 1;
                    self.tog.entry((c.ep, true)).or_default().acked = true;
                    self.data_acked(c, true);
                }
            }
            _ => {}
        }
    }

    /// Rule USB-X11: a high-speed bulk / control OUT endpoint NAKs at most once per bInterval microframes; bInterval 0 says it never NAKs
    /// (8.5.1.1, Table 9-13 with the errata of 2000-12-07 and 2002-05-28). Windows are sliding, counted in SOFs ("defined here").
    fn nak_rate(&mut self, ep: u8, t: Ps) {
        let Some(e) = self.eps.get(&(ep, false)) else { return };
        if !matches!(e.ty, EpType::Bulk | EpType::Control) {
            return;
        }
        let b = u64::from(e.interval);
        let now = self.uframes;
        if b == 0 {
            self.viol(Rule::NakRate, t, format!("ep {ep} NAKs although its bInterval 0 says it never does"));
        } else if let Some(&last) = self.nak_last.get(&ep)
            && now - last < b
        {
            self.viol(Rule::NakRate, t, format!("ep {ep} NAKs twice within {} microframes (bInterval {b})", now - last));
        }
        self.nak_last.insert(ep, now);
    }

    /// Control-transfer bookkeeping when a data packet of endpoint 0 was acknowledged.
    fn data_acked(&mut self, c: &Cur, dir_in: bool) {
        if c.ep != 0 {
            return;
        }
        let Some((_, data)) = &c.data else { return };
        if c.kind == Kind::Setup {
            return;
        }
        let data = data.clone();
        let mps0 = if self.mps0 == 0 { 8 } else { self.mps0 };
        let Some(mut ctl) = self.ctl.take() else { return };
        let data_dir_in = ctl.setup.dir_in();
        match ctl.stage {
            Stage::Data if dir_in == data_dir_in => {
                if dir_in {
                    ctl.bytes.extend_from_slice(&data);
                } else {
                    ctl.out_len += data.len();
                }
                let total = if dir_in { ctl.bytes.len() } else { ctl.out_len };
                if total >= usize::from(ctl.setup.w_length) || data.len() < mps0 {
                    ctl.stage = Stage::Status;
                    if dir_in && ctl.setup.b_request == req::GET_DESCRIPTOR {
                        let (s, b) = (ctl.setup, ctl.bytes.clone());
                        self.check_descriptor(&s, &b);
                    }
                }
            }
            Stage::Data | Stage::Status => {
                // a status packet: the transfer is over
                if ctl.stage == Stage::Data && dir_in && ctl.setup.b_request == req::GET_DESCRIPTOR {
                    // early status of a read: the descriptor is whatever came
                }
                self.finish_control(&ctl);
                ctl.stage = Stage::Done;
            }
            Stage::Done => {}
        }
        self.ctl = Some(ctl);
    }

    fn finish_control(&mut self, ctl: &Ctl) {
        let s = ctl.setup;
        if s.kind() != 0 {
            return;
        }
        match s.b_request {
            req::SET_ADDRESS => self.dev_addr = (s.w_value & 0x7F) as u8,
            req::SET_CONFIGURATION => {
                self.tog.retain(|(ep, _), _| *ep == 0);
            }
            req::SET_INTERFACE => {
                // 9.1.1.5: the data toggles of the endpoints of that interface (setting) are initialised, those of other interfaces
                // continue; before the configuration was read every endpoint is taken as affected
                let key = ((s.w_index & 0xFF) as u8, (s.w_value & 0xFF) as u8);
                match self.if_eps.get(&key).cloned() {
                    Some(eps) => {
                        for (ep, dir_in) in eps {
                            self.tog.remove(&(ep, dir_in));
                        }
                    }
                    None => self.tog.retain(|(ep, _), _| *ep == 0),
                }
            }
            req::CLEAR_FEATURE if s.recipient() == 2 && s.w_value == 0 => {
                let ep = (s.w_index & 0xF) as u8;
                let dir_in = s.w_index & 0x80 != 0;
                self.tog.remove(&(ep, dir_in));
            }
            _ => {}
        }
    }

    /// Rule USB-D6: the bcdUSB the device reports (9.6.1; errata 2002-05-28; LPM ECN; Double Isochronous IN ECN; USB CV TD 9.1).
    ///
    /// Observable and required: the field is BCD; a device that operates at high speed reports 2.0 (9.6.1); from the errata on, the
    /// value is one the specification defines (CV 1.2.3 / 1.2.4: major 01H with minor 00H, 01H or 10H, or major 02H). The errata of
    /// 2002-05-28 say a device "designed to" 2.0 should report 0200H even when full-speed only; which specification a full-speed
    /// device was designed to is not observable, and a USB 1.1 value (0100H / 0101H / 0110H) is accepted by CV TD 9.1, so 0110H is
    /// not flagged on a full- or low-speed bus.
    fn check_bcd(&mut self, bcd: u16, t: Ps) {
        let r = self.cfg.rev;
        let is_bcd = (0..4).all(|i| (bcd >> (4 * i)) & 0xF <= 9);
        let v2 = match bcd {
            0x0200 => true,
            0x0201 | 0x0210 => r.has(Ecn::Lpm),
            0x0220 => r.has(Ecn::DoubleIsoIn) && self.cfg.eusb2_native,
            _ => false,
        };
        let msg = if !is_bcd {
            Some("is not a BCD number (9.6.1: 0xJJMN)")
        } else if self.speed == Speed::Hs && !v2 {
            Some("on a high-speed device (9.6.1: 0200H; CV 1.2.10: major 02H)")
        } else if self.speed != Speed::Hs && r.has(Ecn::Errata2002) && !v2 && !matches!(bcd, 0x0100 | 0x0101 | 0x0110) {
            Some("is not a version a full- / low-speed device reports (CV 1.2.3 / 1.2.4)")
        } else {
            None
        };
        if let Some(m) = msg {
            self.viol(Rule::BcdUsb, t, format!("bcdUSB {bcd:#06x} {m}"));
        }
    }

    fn check_descriptor(&mut self, s: &Setup, d: &[u8]) {
        // bytes beyond wLength are rule USB-D4's business: the descriptor rules look at the part that was asked for
        let d = &d[..d.len().min(usize::from(s.w_length))];
        let ty = (s.w_value >> 8) as u8;
        let t = self.cur_t;
        match ty {
            dtype::DEVICE if d.len() >= 8 => {
                let mps = usize::from(d[7]);
                if d[0] != 18 || d[1] != dtype::DEVICE || ![8, 16, 32, 64].contains(&mps) || (self.speed == Speed::Hs && mps != 64) {
                    self.viol(Rule::DeviceDescriptor, t, format!("device descriptor bLength {} type {} bMaxPacketSize0 {}", d[0], d[1], mps));
                }
                self.mps0 = mps;
                if d.len() >= 4 {
                    let bcd = u16::from(d[2]) | (u16::from(d[3]) << 8);
                    self.bcd_usb = Some(bcd);
                    self.check_bcd(bcd, t);
                }
                if d.len() >= 8 {
                    self.dev_class = Some([d[4], d[5], d[6]]);
                }
                if d.len() >= 18 && d.len() != 18 {
                    self.viol(Rule::DeviceDescriptor, t, format!("device descriptor of {} bytes", d.len()));
                }
            }
            dtype::STRING if d.len() >= 2 && d.len() == usize::from(d[0]) && self.cfg.rev.has(Ecn::Unicode) => {
                // UTF-16LE (Unicode ECN): bLength = 2 + 2n and well-formed surrogate pairs
                let units: Vec<u16> = d[2..].chunks(2).map(|c| u16::from(c[0]) | (u16::from(*c.get(1).unwrap_or(&0)) << 8)).collect();
                let odd = !d.len().is_multiple_of(2);
                let bad_ty = d[1] != dtype::STRING;
                let bad_sur = char::decode_utf16(units.iter().copied()).any(|r| r.is_err());
                if odd || bad_ty || bad_sur {
                    self.viol(Rule::StringDescriptor, t, format!("string descriptor bLength {} type {}: odd length {odd}, bad type {bad_ty}, unpaired surrogate {bad_sur}", d[0], d[1]));
                }
            }
            dtype::DEVICE_QUALIFIER | dtype::OTHER_SPEED if d.len() >= 4 && self.cfg.rev.has(Ecn::Errata2002) => {
                // 9.6.1 / 9.6.2: a version below 2.0 answers these requests with a request error; a qualifier carries 2.0 itself
                // (CV 1.2.120: its bcdUSB high byte is not 00H / 01H; TD 9.18: it is 02H)
                if let Some(b) = self.bcd_usb
                    && b < 0x0200
                {
                    self.viol(Rule::BcdUsb, t, format!("a device with bcdUSB {b:#06x} answered a device_qualifier / other_speed request (9.6.1: request error)"));
                } else if ty == dtype::DEVICE_QUALIFIER && d[3] != 0x02 {
                    self.viol(Rule::BcdUsb, t, format!("device_qualifier bcdUSB high byte {:#04x} is not 02H (CV TD 9.18)", d[3]));
                }
            }
            dtype::BOS if d.len() >= 5 && self.cfg.rev.has(Ecn::Lpm) => {
                // a device that returns a BOS descriptor reports bcdUSB 0201H or more (LPM ECN, section 3)
                if let Some(b) = self.bcd_usb
                    && b < 0x0201
                {
                    self.viol(Rule::BcdUsb, t, format!("BOS descriptor returned by a device with bcdUSB {b:#06x}"));
                }
            }
            dtype::CONFIGURATION if d.len() >= 9 => {
                let total = usize::from(d[2]) | (usize::from(d[3]) << 8);
                if d[0] != 9 || d[1] != dtype::CONFIGURATION {
                    self.viol(Rule::ConfigTotalLength, t, format!("configuration descriptor bLength {} type {}", d[0], d[1]));
                }
                if d.len() >= 8 && (d[7] & 0x80 == 0 || d[7] & 0x1F != 0) {
                    self.viol(Rule::ConfigTotalLength, t, format!("configuration bmAttributes {:#04x}: D7 must be set, D4..0 clear", d[7]));
                }
                let expect = total.min(usize::from(s.w_length));
                if d.len() != expect {
                    self.viol(Rule::ConfigTotalLength, t, format!("wTotalLength {total}, wLength {}, {} bytes returned", s.w_length, d.len()));
                } else if d.len() == total {
                    // the whole set: walk it
                    let mut i = 0;
                    let mut ok = true;
                    while i < d.len() {
                        let l = usize::from(d[i]);
                        if l < 2 || i + l > d.len() {
                            ok = false;
                            break;
                        }
                        i += l;
                    }
                    if !ok || i != total {
                        self.viol(Rule::ConfigTotalLength, t, format!("the descriptors do not add up to wTotalLength {total}"));
                    }
                    if let Some(settings) = crate::desc::parse_interfaces(d) {
                        self.if_eps.clear();
                        for (iface, alt, eps) in settings {
                            let v: Vec<(u8, bool)> = eps.iter().map(|e| (e.number(), e.is_in())).collect();
                            self.if_eps.entry((iface, alt)).or_default().extend(v);
                        }
                    }
                    if let Some(eps) = parse_endpoints(d) {
                        let mut j = 0;
                        let mut alt = 0u8;
                        while j < d.len() {
                            let l = usize::from(d[j]);
                            if d[j + 1] == dtype::INTERFACE && l >= 4 {
                                alt = d[j + 3];
                            }
                            if d[j + 1] == dtype::IAD && self.cfg.rev.has(Ecn::Iad) {
                                let bad_cls = self.dev_class.is_some_and(|c| c != [0xEF, 0x02, 0x01]);
                                if l != 8 || d[j + 3] == 0 || bad_cls {
                                    self.viol(Rule::IadDescriptor, t, format!("interface association descriptor bLength {l} bInterfaceCount {} device class {:02x?}", d.get(j + 3).unwrap_or(&0), self.dev_class));
                                }
                            }
                            if d[j + 1] == dtype::ENDPOINT {
                                if (l != 7 && !(l == 9 && matches!(d.get(j + 3).map(|a| a & 3), Some(1 | 2)))) || d[j + 2] & 0x70 != 0 {
                                    self.viol(Rule::EndpointDescriptor, t, format!("endpoint descriptor bLength {l} address {:#x}", d[j + 2]));
                                } else if let Some(m) = ep_desc_defect(&d[j..j + 7], self.speed, alt) {
                                    self.viol(Rule::EndpointDescriptor, t, format!("endpoint {:#x}: {m}", d[j + 2]));
                                }
                            }
                            j += l.max(2);
                        }
                        for e in eps {
                            self.eps.insert((e.number(), e.is_in()), e);
                        }
                    }
                }
            }
            _ => {}
        }
    }
}

/// Table 9-13 / 9-14 and 5.6.3 checks of one 7-byte endpoint descriptor read at `speed`, in alternate setting `alt`.
fn ep_desc_defect(d: &[u8], speed: Speed, alt: u8) -> Option<String> {
    let (attr, mps, itv) = (d[3], u16::from(d[4]) | (u16::from(d[5]) << 8), d[6]);
    let ty = EpType::from_bits(attr);
    if ty != EpType::Isochronous && attr & 0x3C != 0 {
        return Some(format!("bmAttributes {attr:#04x}: bits 5..2 are reserved except for isochronous endpoints"));
    }
    if attr & 0xC0 != 0 {
        return Some(format!("bmAttributes {attr:#04x}: bits 7..6 are reserved"));
    }
    if ty == EpType::Isochronous && (attr >> 4) & 3 == 3 {
        return Some(format!("bmAttributes {attr:#04x}: usage type 11 is reserved"));
    }
    if mps & 0xE000 != 0 {
        return Some(format!("wMaxPacketSize {mps:#06x}: bits 15..13 are reserved"));
    }
    let mult = (mps >> 11) & 3;
    let size = mps & 0x7FF;
    if mult != 0 {
        let ok_ty = matches!(ty, EpType::Isochronous | EpType::Interrupt);
        let ok_size = (mult == 1 && (513..=1024).contains(&size)) || (mult == 2 && (683..=1024).contains(&size));
        if speed != Speed::Hs || !ok_ty || !ok_size {
            return Some(format!("wMaxPacketSize {mps:#06x}: additional transactions only for high-speed isochronous / interrupt endpoints with a size from Table 9-14"));
        }
    }
    match ty {
        EpType::Isochronous if speed != Speed::Ls && !(1..=16).contains(&itv) => return Some(format!("isochronous bInterval {itv} is not 1..16")),
        EpType::Interrupt if speed == Speed::Hs && !(1..=16).contains(&itv) => return Some(format!("high-speed interrupt bInterval {itv} is not 1..16")),
        EpType::Interrupt if speed != Speed::Hs && itv == 0 => return Some("full-/low-speed interrupt bInterval is 0 (1..255)".into()),
        _ => {}
    }
    if ty == EpType::Isochronous && alt == 0 && size != 0 {
        return Some(format!("isochronous endpoint with wMaxPacketSize {size} in the default alternate setting (5.6.3)"));
    }
    None
}
