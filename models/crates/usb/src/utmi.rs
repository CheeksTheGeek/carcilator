// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! UTMI / UTMI+ (Level 0, peripheral side) pin-level models: the interface signal structs, the interface checker ([`UtmiChecker`]),
//! the PHY + host model ([`UtmiBench`]: the link under test talks UTMI to it; behind the PHY sits the async host controller of
//! [`crate::host`] on the checked line), and a Rust reference link ([`RustLink`]: the packet-level [`Device`] behind a UTMI
//! interface, the oracle for the PHY model and for the RTL device controller).
//!
//! Sources: UTMI 1.05 (primary) for the signals, data path and timing budgets; the UTMI+ additions (2-bit XcvrSelect, OpMode 10 chirp
//! use, speed negotiation as seen at the pins) from the USB3500 datasheet (secondary). See `docs/ref/usb2/README.md` section 5.
//! Everything the sources leave to the implementation (PHY delays) is "defined here" (README 7.8).

use crate::Ps;
use crate::bus::{Bus, RxMsg, TxReq};
use crate::checker::{Checker, CheckerCfg};
use crate::device::Device;
use crate::line::{self, Edge, Line, Speed, Src, TxOpts};
use crate::pkt::{Packet, Parsed, Pid, parse};
use crate::utmi_rules::UtmiRule;
use periph::Violation;
use std::collections::VecDeque;
use std::future::{Future, poll_fn};
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Waker};

/// X flags of [`UtmiIn::x`]: which input groups carried X / Z bits when sampled.
pub const X_TXVALID: u8 = 1;
pub const X_TXVALIDH: u8 = 2;
pub const X_DATA: u8 = 4;
pub const X_CTRL: u8 = 8;

/// Link-to-PHY signals sampled at a rising CLK edge.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct UtmiIn {
    pub reset: bool,
    /// UTMI+ XcvrSelect[1:0]: 0 HS, 1 FS, 2 LS, 3 LS on FS.
    pub xcvr: u8,
    /// TermSelect: 0 HS termination, 1 FS termination.
    pub term: bool,
    pub suspend_m: bool,
    /// OpMode[1:0]: 0 normal, 1 non-driving, 2 disable bit stuffing and NRZI.
    pub opmode: u8,
    pub tx_valid: bool,
    pub tx_valid_h: bool,
    pub data_in: u16,
    /// DataBus16_8.
    pub width16: bool,
    /// X / Z flags (`X_*`).
    pub x: u8,
}

/// PHY-to-link signals presented during a CLK cycle.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct UtmiOut {
    pub data_out: u16,
    pub rx_valid: bool,
    pub rx_valid_h: bool,
    pub rx_active: bool,
    pub rx_error: bool,
    pub tx_ready: bool,
    /// LineState[1:0]: 0 SE0, 1 J, 2 K, 3 SE1.
    pub line_state: u8,
}

pub const LS_SE0: u8 = 0;
pub const LS_J: u8 = 1;
pub const LS_K: u8 = 2;

fn clk_hz(width16: bool) -> u64 {
    if width16 { 30_000_000 } else { 60_000_000 }
}

fn cyc_ps(c: u64, width16: bool) -> Ps {
    (u128::from(c) * 1_000_000_000_000 / u128::from(clk_hz(width16))) as Ps
}

fn ps_cyc_ceil(t: Ps, width16: bool) -> u64 {
    (u128::from(t) * u128::from(clk_hz(width16))).div_ceil(1_000_000_000_000) as u64
}

// -------------------------------------------------------------------------------------------------------------------------------
// the interface checker
// -------------------------------------------------------------------------------------------------------------------------------

/// Checks the UTMI pins cycle by cycle (rules `UTMI-U*`).
pub struct UtmiChecker {
    v: Vec<Violation<UtmiRule>>,
    prev: Option<(UtmiIn, UtmiOut)>,
    width16: Option<bool>,
    rx_fell: Option<u64>,
    bad_combo: u32,
    cyc: u64,
}

impl Default for UtmiChecker {
    fn default() -> Self {
        UtmiChecker::new()
    }
}

impl UtmiChecker {
    pub fn new() -> UtmiChecker {
        UtmiChecker { v: Vec::new(), prev: None, width16: None, rx_fell: None, bad_combo: 0, cyc: 0 }
    }

    pub fn violations(&self) -> &[Violation<UtmiRule>] {
        &self.v
    }

    pub fn rules(&self) -> Vec<UtmiRule> {
        let mut r: Vec<UtmiRule> = self.v.iter().map(|x| x.rule).collect();
        r.sort();
        r.dedup();
        r
    }

    fn viol(&mut self, rule: UtmiRule, msg: String) {
        let t = cyc_ps(self.cyc, self.width16.unwrap_or(false));
        self.v.push(Violation { rule, t, msg });
    }

    /// One rising CLK edge: the inputs sampled at it, and the PHY outputs that were presented during the cycle ending at it.
    pub fn sample(&mut self, i: &UtmiIn, o: &UtmiOut) {
        self.cyc += 1;
        if i.reset {
            self.width16 = Some(i.width16);
            self.prev = None;
            self.bad_combo = 0;
            self.rx_fell = None;
            return;
        }
        if self.width16.is_none() {
            self.width16 = Some(i.width16);
        }
        if self.width16 != Some(i.width16) {
            self.viol(UtmiRule::BusWidthChange, format!("DataBus16_8 is {} outside reset", i.width16));
            self.width16 = Some(i.width16);
        }
        let w16 = i.width16;
        if i.x & (X_TXVALID | X_CTRL) != 0 || (i.x & X_DATA != 0 && i.tx_valid) || (w16 && i.x & X_TXVALIDH != 0) {
            self.viol(UtmiRule::TxUnknown, format!("X/Z on a link output (flags {:#x})", i.x));
        }
        if let Some((pi, po)) = self.prev {
            if pi.tx_valid && !po.tx_ready && i.tx_valid && (i.data_in != pi.data_in || (w16 && i.tx_valid_h != pi.tx_valid_h)) {
                self.viol(UtmiRule::TxHold, format!("DataIn changed from {:#x} to {:#x} while TXReady was low", pi.data_in, i.data_in));
            }
            if i.tx_valid && !pi.tx_valid && o.rx_active {
                self.viol(UtmiRule::TxWhileRx, "TXValid rose while RXActive was high".into());
            }
            if i.opmode != pi.opmode && (i.tx_valid || pi.tx_valid || o.rx_active) && !(i.opmode == 2 && pi.tx_valid && i.tx_valid) {
                self.viol(UtmiRule::OpModeBusy, format!("OpMode {} to {} during activity", pi.opmode, i.opmode));
            }
            if po.rx_error && o.rx_valid {
                self.viol(UtmiRule::RxErrorValid, "RXValid high the cycle after RXError".into());
            }
            if po.rx_active && !o.rx_active {
                self.rx_fell = Some(self.cyc);
            }
            if !po.rx_active
                && o.rx_active
                && let Some(f) = self.rx_fell
            {
                let min = if i.xcvr == 0 { 1 } else { 4 };
                if self.cyc - f < min {
                    self.viol(UtmiRule::RxActiveGap, format!("RXActive negated for {} CLK between packets", self.cyc - f));
                }
            }
        }
        if i.tx_valid && !i.suspend_m {
            self.viol(UtmiRule::TxWhileSuspend, "TXValid while SuspendM is low".into());
        }
        let valid = i.opmode == 1
            || matches!((i.xcvr, i.term), (0, false) | (1, true) | (2, true) | (3, true))
            || ((i.xcvr, i.term) == (0, true) && i.opmode == 2);
        if valid {
            self.bad_combo = 0;
        } else {
            self.bad_combo += 1;
            if self.bad_combo == 2 {
                self.viol(UtmiRule::XcvrTermInvalid, format!("XcvrSelect {} TermSelect {} OpMode {}", i.xcvr, u8::from(i.term), i.opmode));
            }
        }
        if w16 && ((i.tx_valid_h && !i.tx_valid) || (o.rx_valid_h && !o.rx_valid)) {
            self.viol(UtmiRule::ValidHWithoutValid, "high-byte valid without the low-byte valid".into());
        }
        if o.rx_valid && !o.rx_active {
            self.viol(UtmiRule::RxValidOutsidePacket, "RXValid while RXActive is low".into());
        }
        self.prev = Some((*i, *o));
    }
}

// -------------------------------------------------------------------------------------------------------------------------------
// shared state between the PHY and the host's bus port
// -------------------------------------------------------------------------------------------------------------------------------

pub(crate) struct Shared {
    pub(crate) now: Ps,
    pub(crate) speed: Speed,
    pub(crate) line_now: Line,
    pub(crate) line_seen: Line,
    pub(crate) tx_req: Option<TxReq>,
    pub(crate) tx_end: Option<Ps>,
    pub(crate) drive_req: Option<Line>,
    pub(crate) set_speed_req: Option<Speed>,
    pub(crate) eop_req: bool,
    pub(crate) last_tx_end: Ps,
    pub(crate) last_activity: Ps,
    pub(crate) rx_msgs: VecDeque<RxMsg>,
    pub(crate) dev_sop: Option<Ps>,
    /// Violations the host program found outside the bus (transfer log), merged into the checker at the end.
    pub(crate) reported: Vec<Violation<crate::Rule>>,
}

impl Shared {
    pub(crate) fn new() -> Shared {
        Shared {
            now: 0,
            speed: Speed::Fs,
            line_now: Line::J,
            line_seen: Line::J,
            tx_req: None,
            tx_end: None,
            drive_req: None,
            set_speed_req: None,
            eop_req: false,
            last_tx_end: 0,
            last_activity: 0,
            rx_msgs: VecDeque::new(),
            dev_sop: None,
            reported: Vec::new(),
        }
    }
}

/// The host's [`Bus`] on the UTMI PHY: every call is a future that pends until the simulated clock has advanced far enough.
pub struct PhyBus {
    pub(crate) sh: Arc<Mutex<Shared>>,
}

impl Bus for PhyBus {
    fn report(&mut self, v: Vec<Violation<crate::Rule>>) {
        self.sh.lock().unwrap().reported.extend(v);
    }

    fn now(&self) -> Ps {
        self.sh.lock().unwrap().now
    }

    fn speed(&self) -> Speed {
        self.sh.lock().unwrap().speed
    }

    async fn send(&mut self, req: TxReq) -> Ps {
        {
            let mut s = self.sh.lock().unwrap();
            s.tx_req = Some(req);
            s.tx_end = None;
        }
        let sh = self.sh.clone();
        poll_fn(move |_| {
            let s = sh.lock().unwrap();
            match s.tx_end {
                Some(e) if s.now >= e => Poll::Ready(e),
                _ => Poll::Pending,
            }
        })
        .await
    }

    async fn recv(&mut self, timeout_bits: f64) -> Option<RxMsg> {
        let sh = self.sh.clone();
        let deadline = {
            let s = sh.lock().unwrap();
            s.last_tx_end + s.speed.bits_f(timeout_bits)
        };
        poll_fn(move |_| {
            let mut s = sh.lock().unwrap();
            let now = s.now;
            if let Some(m) = s.rx_msgs.front() {
                if m.sop >= deadline && now >= deadline {
                    s.rx_msgs.clear();
                    return Poll::Ready(None);
                }
                if now >= m.end {
                    return Poll::Ready(s.rx_msgs.pop_front());
                }
                return Poll::Pending;
            }
            if let Some(sop) = s.dev_sop
                && (sop < deadline || now < deadline)
            {
                return Poll::Pending;
            }
            if now >= deadline { Poll::Ready(None) } else { Poll::Pending }
        })
        .await
    }

    async fn idle_bits(&mut self, bits: f64) {
        let sh = self.sh.clone();
        poll_fn(move |_| {
            let s = sh.lock().unwrap();
            let t = s.last_activity + s.speed.bits_f(bits);
            if s.now >= t { Poll::Ready(()) } else { Poll::Pending }
        })
        .await
    }

    async fn sleep_until(&mut self, t: Ps) {
        let sh = self.sh.clone();
        poll_fn(move |_| if sh.lock().unwrap().now >= t { Poll::Ready(()) } else { Poll::Pending }).await
    }

    async fn drive(&mut self, st: Line) {
        self.sh.lock().unwrap().drive_req = Some(st);
        // applied by the PHY at the end of this clock: the next poll sees the effect (speed after the end of reset)
        let sh = self.sh.clone();
        poll_fn(move |_| if sh.lock().unwrap().drive_req.is_none() { Poll::Ready(()) } else { Poll::Pending }).await
    }

    async fn drive_resume_eop(&mut self) {
        self.sh.lock().unwrap().eop_req = true;
        let sh = self.sh.clone();
        poll_fn(move |_| if sh.lock().unwrap().eop_req { Poll::Pending } else { Poll::Ready(()) }).await
    }

    fn line(&self) -> Line {
        self.sh.lock().unwrap().line_now
    }

    async fn line_change(&mut self, t: Ps) -> Option<Line> {
        let sh = self.sh.clone();
        poll_fn(move |_| {
            let mut s = sh.lock().unwrap();
            if s.line_now != s.line_seen {
                s.line_seen = s.line_now;
                return Poll::Ready(Some(s.line_now));
            }
            if s.now >= t { Poll::Ready(None) } else { Poll::Pending }
        })
        .await
    }

    async fn set_speed(&mut self, s: Speed) {
        self.sh.lock().unwrap().set_speed_req = Some(s);
    }
}

// -------------------------------------------------------------------------------------------------------------------------------
// PHY
// -------------------------------------------------------------------------------------------------------------------------------

/// PHY delays (defined here, README 7.8): HS TX start 2 CLKs (8-16 bit times, UTMI Table 4), FS TX start 2 CLKs (1-10); RXActive rises
/// 3 CLKs after the SYNC ends; it falls 4 CLKs (HS, UTMI Table 5: 3-8) or 2 CLKs (FS: <= 2) after the end of the packet.
#[derive(Clone, Copy, Debug)]
pub struct PhyCfg {
    pub width16: bool,
    pub tx_start_clks: u64,
    pub rx_start_extra: u64,
}

impl Default for PhyCfg {
    fn default() -> PhyCfg {
        PhyCfg { width16: false, tx_start_clks: 2, rx_start_extra: 3 }
    }
}

struct RxPlan {
    edges: Vec<Edge>,
    bytes: Vec<u8>,
    byte_cyc: Vec<u64>,
    rise: u64,
    fall: u64,
    next: usize,
    speed: Speed,
    end: Ps,
}

struct TxState {
    bytes: Vec<u8>,
    t0: Ps,
    /// queued bits in 1/40 bit units
    queued: i64,
    ones: u32,
    chirp: bool,
}

/// The PHY and the line, with the host model behind it.
pub struct Phy {
    pub cfg: PhyCfg,
    cyc: u64,
    out: UtmiOut,
    sh: Arc<Mutex<Shared>>,
    host_drive: Line,
    in_reset: bool,
    dev_chirp: bool,
    speed: Speed,
    plan: Option<RxPlan>,
    next_plan: Option<RxPlan>,
    tx: Option<TxState>,
    last_in: UtmiIn,
    pub chk: Checker,
    pub uchk: UtmiChecker,
    last_end: Ps,
    pub log: Vec<String>,
}

fn units_per_clk(speed: Speed, w16: bool) -> i64 {
    let base = match speed {
        Speed::Hs => 320,
        Speed::Fs => 8,
        Speed::Ls => 1,
    };
    if w16 { base * 2 } else { base }
}

impl Phy {
    fn new(cfg: PhyCfg, sh: Arc<Mutex<Shared>>, chk: Checker) -> Phy {
        Phy {
            cfg,
            cyc: 0,
            out: UtmiOut { tx_ready: true, line_state: LS_J, ..Default::default() },
            sh,
            host_drive: Line::J,
            in_reset: false,
            dev_chirp: false,
            speed: Speed::Fs,
            plan: None,
            next_plan: None,
            tx: None,
            last_in: UtmiIn { xcvr: 1, term: true, suspend_m: true, ..Default::default() },
            chk,
            uchk: UtmiChecker::new(),
            last_end: 0,
            log: Vec::new(),
        }
    }

    fn w16(&self) -> bool {
        self.cfg.width16
    }

    fn resolved(&self) -> Line {
        // the link's K (chirp, or resume signalling after a suspend) wins over the host's SE0 / idle
        if self.dev_chirp && matches!(self.host_drive, Line::Se0 | Line::J | Line::Idle) { Line::K } else { self.host_drive }
    }

    /// Is the link in the high-speed configuration (HS transceiver, HS termination)? Then the bus idle reads SE0.
    fn link_hs(&self) -> bool {
        self.last_in.xcvr == 0 && !self.last_in.term
    }

    fn idle_line(&self) -> Line {
        if self.speed == Speed::Hs { Line::Idle } else { Line::J }
    }

    fn line_code(&self, l: Line) -> u8 {
        match l {
            Line::J => LS_J,
            Line::K => LS_K,
            Line::Se0 => LS_SE0,
            Line::Idle => {
                // high-speed idle reads SE0 while the link has the HS termination; a link that reverted to full speed (suspend) sees J
                if self.speed == Speed::Hs && self.link_hs() {
                    LS_SE0
                } else {
                    LS_J
                }
            }
        }
    }

    fn set_line_now(&mut self) {
        let l = self.resolved();
        self.sh.lock().unwrap().line_now = l;
    }

    fn plan_for(&self, req: &TxReq, sop: Ps) -> RxPlan {
        let sp = self.speed;
        let w = line::encode(sp, sop, &req.bytes, req.bytes.first() == Some(&Pid::Sof.byte()), &req.opts);
        let sync = if sp == Speed::Hs { 32 } else { 8 };
        // completion bit index of each byte in the stuffed stream
        let mut done = Vec::new();
        let mut idx = sync;
        let mut ones = 1u32;
        for &b in &req.bytes {
            for k in 0..8 {
                if (b >> k) & 1 == 1 {
                    ones += 1;
                    idx += 1;
                    if ones == 6 {
                        if k != 7 {
                            idx += 1;
                        }
                        ones = 0;
                    }
                } else {
                    ones = 0;
                    idx += 1;
                }
            }
            done.push(idx);
        }
        let w16 = self.w16();
        let rise = ps_cyc_ceil(sop + sp.bits_ps(sync), w16) + self.cfg.rx_start_extra;
        let mut byte_cyc: Vec<u64> = Vec::new();
        let mut prev = rise;
        let per = if w16 { 2 } else { 1 };
        for chunk in done.chunks(per) {
            // a word (16-bit mode) is delivered when its last byte has arrived
            let last = *chunk.last().unwrap_or(&0);
            let c = (ps_cyc_ceil(sop + sp.bits_ps(last), w16) + 1).max(prev + 1);
            for _ in chunk {
                byte_cyc.push(c);
            }
            prev = c;
        }
        // HS: 4 CLKs at 60 MHz, 2 at 30 MHz (UTMI: 3-8 and 2-6 CLKs); FS: 2 CLKs
        let tail = if sp == Speed::Hs && !w16 { 4 } else { 2 };
        let fall = (prev + 1).max(ps_cyc_ceil(w.end, w16) + tail);
        RxPlan { edges: w.edges, bytes: req.bytes.clone(), byte_cyc, rise, fall, next: 0, speed: sp, end: w.end }
    }

    fn rx_outputs(&mut self, c: u64) -> (bool, bool, bool, u16) {
        let w16 = self.w16();
        if self.plan.as_ref().is_some_and(|p| c >= p.fall) {
            self.plan = self.next_plan.take();
        }
        let Some(p) = &mut self.plan else { return (false, false, false, 0) };
        let active = c >= p.rise && c < p.fall;
        let mut valid = false;
        let mut valid_h = false;
        let mut data = 0u16;
        if p.next < p.bytes.len() && p.byte_cyc[p.next] <= c {
            data = u16::from(p.bytes[p.next]);
            p.next += 1;
            valid = true;
            if w16 && p.next < p.bytes.len() && p.byte_cyc[p.next] <= c {
                data |= u16::from(p.bytes[p.next]) << 8;
                p.next += 1;
                valid_h = true;
            }
        }
        (active, valid, valid_h, data)
    }

    fn fs_line_at(&self, t: Ps) -> u8 {
        if let Some(p) = &self.plan
            && p.speed != Speed::Hs
        {
            let mut st = Line::J;
            for (et, es) in &p.edges {
                if *et <= t {
                    st = *es;
                } else {
                    break;
                }
            }
            if t < p.end + 1 {
                return self.line_code(st);
            }
        }
        LS_J
    }

    /// One rising CLK edge with the link's inputs; returns the outputs presented in the next cycle.
    fn edge(&mut self, i: &UtmiIn) -> UtmiOut {
        let w16 = self.w16();
        let t_now = cyc_ps(self.cyc, w16);
        self.uchk.sample(i, &self.out);
        let was = self.last_in;
        self.last_in = *i;
        if i.reset {
            self.tx = None;
            self.dev_chirp = false;
            self.set_line_now();
        }
        // ---- link transmit
        if !i.reset {
            if i.tx_valid && self.out.tx_ready {
                let bytes_in: Vec<u8> = if w16 && i.tx_valid_h { vec![i.data_in as u8, (i.data_in >> 8) as u8] } else { vec![i.data_in as u8] };
                if self.tx.is_none() {
                    let chirp = i.opmode == 2;
                    let t0 = t_now + cyc_ps(if w16 { (self.cfg.tx_start_clks / 2).max(1) } else { self.cfg.tx_start_clks }, w16);
                    let sync = if self.speed == Speed::Hs { 32 } else { 8 };
                    self.tx = Some(TxState { bytes: Vec::new(), t0, queued: if chirp { 0 } else { sync * 40 }, ones: 1, chirp });
                    if chirp {
                        self.dev_chirp = true;
                        if self.host_drive != Line::K {
                            self.chk.line(t_now, Line::K, Src::Device);
                        }
                        self.set_line_now();
                    } else {
                        self.sh.lock().unwrap().dev_sop = Some(t0);
                    }
                }
                let chirp_tx = self.tx.as_ref().is_some_and(|t| t.chirp);
                let tx = self.tx.as_mut();
                if let Some(tx) = tx
                    && !chirp_tx
                {
                    for b in bytes_in {
                        tx.bytes.push(b);
                        for k in 0..8 {
                            if (b >> k) & 1 == 1 {
                                tx.ones += 1;
                                tx.queued += 40;
                                if tx.ones == 6 {
                                    tx.queued += 40;
                                    tx.ones = 0;
                                }
                            } else {
                                tx.ones = 0;
                                tx.queued += 40;
                            }
                        }
                    }
                }
            }
            if !i.tx_valid && self.tx.is_some() && was.tx_valid {
                self.finish_tx(t_now);
            }
        }
        // ---- the PHY drains its serializer
        if let Some(tx) = &mut self.tx {
            tx.queued = (tx.queued - units_per_clk(self.speed, w16)).max(0);
        }
        // ---- host side (polled by the bench after this returns); outputs for the next cycle
        let next = self.cyc + 1;
        let (active, valid, valid_h, data) = self.rx_outputs(next);
        let ls = if active && self.speed == Speed::Hs {
            LS_J
        } else if self.plan.is_some() && self.speed != Speed::Hs {
            self.fs_line_at(cyc_ps(next, w16).saturating_sub(cyc_ps(2, w16)))
        } else {
            self.line_code(self.resolved())
        };
        let ready = match &self.tx {
            Some(tx) => tx.chirp || tx.queued <= 8 * 40,
            None => true,
        };
        let o = UtmiOut { data_out: data, rx_valid: valid, rx_valid_h: valid_h, rx_active: active, rx_error: false, tx_ready: ready, line_state: ls };
        self.cyc += 1;
        self.out = o;
        o
    }

    fn finish_tx(&mut self, t_now: Ps) {
        let tx = self.tx.take().unwrap_or(TxState { bytes: vec![], t0: 0, queued: 0, ones: 0, chirp: false });
        if tx.chirp {
            self.dev_chirp = false;
            // a host that took over the K keeps the line: the checker saw its K already
            if self.host_drive != Line::K {
                let l = self.resolved();
                self.chk.line(t_now, l, Src::Host);
            }
            self.set_line_now();
            return;
        }
        let sp = self.speed;
        let is_sof = tx.bytes.first() == Some(&Pid::Sof.byte());
        let sop = tx.t0;
        let w = line::encode(sp, sop, &tx.bytes, is_sof, &TxOpts::default());
        // the PHY must not start before the bus is quiet
        for (t, st) in &w.edges {
            self.chk.line(*t, *st, Src::Device);
        }
        self.last_end = self.last_end.max(w.end);
        self.log.push(format!("dev {:?} sop={} end={}", parse(&tx.bytes), sop, w.end));
        let mut s = self.sh.lock().unwrap();
        s.dev_sop = None;
        s.last_activity = s.last_activity.max(w.end);
        s.rx_msgs.push_back(RxMsg { parsed: parse(&tx.bytes), bytes: tx.bytes.clone(), sop, end: w.end, line_error: false });
    }

    /// Apply what the host asked for in this cycle.
    fn apply_host(&mut self) {
        let w16 = self.w16();
        let t_now = cyc_ps(self.cyc, w16);
        let (req, drive, spd, eop) = {
            let mut s = self.sh.lock().unwrap();
            (s.tx_req.take(), s.drive_req.take(), s.set_speed_req.take(), std::mem::take(&mut s.eop_req))
        };
        if eop {
            // the end of resume: SE0 without a bus reset
            self.host_drive = Line::Se0;
            self.chk.line(t_now, Line::Se0, Src::Host);
            self.set_line_now();
        }
        if let Some(sp) = spd {
            self.speed = sp;
            self.chk.set_speed(sp);
            self.sh.lock().unwrap().speed = sp;
        }
        if let Some(st) = drive {
            self.drive(st, t_now);
        }
        if let Some(r) = req {
            let gap = self.speed.bits_f(r.gap_bits);
            let sop = (self.last_end + gap).max(t_now);
            let plan = self.plan_for(&r, sop);
            for (t, st) in &plan.edges {
                self.chk.line(*t, *st, Src::Host);
            }
            let end = plan.end;
            self.last_end = end;
            self.log.push(format!("host {} sop={} end={}", r.note, sop, end));
            let mut s = self.sh.lock().unwrap();
            s.tx_end = Some(end);
            s.last_tx_end = end;
            s.last_activity = s.last_activity.max(end);
            drop(s);
            if self.plan.is_some() {
                self.next_plan = Some(plan);
            } else {
                self.plan = Some(plan);
            }
        }
    }

    fn drive(&mut self, st: Line, t: Ps) {
        match st {
            Line::Se0 => {
                if !self.in_reset {
                    self.in_reset = true;
                    self.speed = Speed::Fs;
                    self.chk.set_speed(Speed::Fs);
                    self.sh.lock().unwrap().speed = Speed::Fs;
                }
                self.host_drive = Line::Se0;
                self.chk.line(t, Line::Se0, Src::Host);
            }
            Line::K | Line::J => {
                self.host_drive = st;
                self.chk.line(t, st, Src::Host);
            }
            Line::Idle => {
                let mut reset_ended = false;
                if self.in_reset {
                    self.in_reset = false;
                    // the end of reset: the link has chosen HS (HS transceiver, HS termination) or stayed at FS
                    let sp = if self.last_in.xcvr == 0 && !self.last_in.term { Speed::Hs } else if self.last_in.xcvr == 2 { Speed::Ls } else { Speed::Fs };
                    self.speed = sp;
                    self.sh.lock().unwrap().speed = sp;
                    self.last_end = t;
                    self.sh.lock().unwrap().last_activity = t;
                    reset_ended = true;
                }
                self.host_drive = self.idle_line();
                let l = self.idle_line();
                // the end of the reset's SE0 reaches the checker first (it evaluates the reset when the SE0 ends), then the new speed
                self.chk.line(t, l, Src::Host);
                if reset_ended {
                    let sp = self.speed;
                    self.chk.set_speed(sp);
                }
            }
        }
        self.set_line_now();
    }
}

// -------------------------------------------------------------------------------------------------------------------------------
// the bench: PHY + host future
// -------------------------------------------------------------------------------------------------------------------------------

/// What a host program reports at the end.
pub type HostProgram = Pin<Box<dyn Future<Output = Result<String, String>> + Send>>;

/// The PHY + the host running `program`, clocked once per rising CLK edge. This is what the Carcilator foreign module wraps.
pub struct UtmiBench {
    pub phy: Phy,
    sh: Arc<Mutex<Shared>>,
    program: Option<HostProgram>,
    /// `Some` once the host program ended: Ok(summary) or Err(failure).
    pub result: Option<Result<String, String>>,
}

impl UtmiBench {
    /// `make` receives the bus port and returns the host program (typically `enumerate`, transfers, checks).
    pub fn new(cfg: PhyCfg, chk_cfg: CheckerCfg, make: impl FnOnce(PhyBus) -> HostProgram) -> UtmiBench {
        let sh = Arc::new(Mutex::new(Shared::new()));
        let program = make(PhyBus { sh: sh.clone() });
        UtmiBench { phy: Phy::new(cfg, sh.clone(), Checker::new(chk_cfg)), sh, program: Some(program), result: None }
    }

    pub fn cycles(&self) -> u64 {
        self.phy.cyc
    }

    pub fn protocol_violations(&self) -> &[Violation<crate::Rule>] {
        self.phy.chk.violations()
    }

    pub fn utmi_violations(&self) -> &[Violation<UtmiRule>] {
        self.phy.uchk.violations()
    }

    /// One rising CLK edge. `i` are the link outputs sampled at the edge; returns the PHY outputs for the next cycle.
    pub fn clock(&mut self, i: &UtmiIn) -> UtmiOut {
        let w16 = self.phy.w16();
        let mut o = self.phy.edge(i);
        // the host runs at the time of the next cycle (the edge has happened; `o` is being decided)
        self.sh.lock().unwrap().now = cyc_ps(self.phy.cyc, w16);
        // the host program waits while the link is held in reset (its first poll is the first cycle after reset)
        if !i.reset
            && let Some(p) = &mut self.program
        {
            let mut cx = Context::from_waker(Waker::noop());
            if let Poll::Ready(r) = p.as_mut().poll(&mut cx) {
                self.result = Some(r);
                self.program = None;
            }
        }
        let had_plan = self.phy.plan.is_some();
        self.phy.apply_host();
        let next = self.phy.cyc;
        if !had_plan && self.phy.plan.is_some() {
            // the host started a packet this cycle
            let (a, v, vh, d) = self.phy.rx_outputs(next);
            o.rx_active = a;
            o.rx_valid = v;
            o.rx_valid_h = vh;
            o.data_out = d;
        }
        if self.phy.tx.is_none() {
            o.tx_ready = true;
        }
        o.line_state = if self.phy.plan.as_ref().is_some_and(|p| p.speed == Speed::Hs) && o.rx_active {
            LS_J
        } else if self.phy.plan.is_some() && self.phy.speed != Speed::Hs {
            self.phy.fs_line_at(cyc_ps(next, w16).saturating_sub(cyc_ps(2, w16)))
        } else {
            self.phy.line_code(self.phy.resolved())
        };
        self.phy.out = o;
        o
    }

    pub fn finish(&mut self) {
        let (t, rep) = {
            let mut s = self.sh.lock().unwrap();
            (s.now, std::mem::take(&mut s.reported))
        };
        self.phy.chk.extend_violations(rep);
        self.phy.chk.finish(t);
    }
}

// -------------------------------------------------------------------------------------------------------------------------------
// a Rust reference link: the packet-level device behind a UTMI interface
// -------------------------------------------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LinkPhase {
    /// FS idle / operating.
    Fs,
    /// SE0 seen; counting.
    Se0Count,
    /// Waiting before the chirp.
    ChirpWait,
    /// Transmitting the chirp K.
    Chirp,
    /// Listening for the host chirp.
    Listen,
    Hs,
    /// Waiting for the end of a reset the link will not answer.
    WaitEnd,
    /// Suspended (SuspendM low).
    Susp,
    /// Remote wakeup: the link drives K.
    Wake,
    /// Waiting for the end of a resume.
    Rsm,
}

/// A UTMI link around the [`Device`] model: the reference for the PHY model and for the RTL device controller.
pub struct RustLink {
    pub dev: Device,
    pub width16: bool,
    phase: LinkPhase,
    cnt: u64,
    rx_buf: Vec<u8>,
    rx_prev_active: bool,
    tx_bytes: VecDeque<u8>,
    tx_wait: i64,
    tx_on: bool,
    tx_presented: bool,
    presented_h: bool,
    /// Packets received / replies queued (statistics).
    pub rx_count: u64,
    pub reply_count: u64,
    pub last_rx: Vec<u8>,
    pub rx_hist: Vec<Vec<u8>>,
    xcvr: u8,
    term: bool,
    opmode: u8,
    seg_state: u8,
    seg_len: u64,
    chirp_seq: Vec<u8>,
    hs: bool,
    suspend_m: bool,
    /// CLKs of bus idle (J at full speed, SE0 at high speed, nothing received or transmitted).
    idle: u64,
    /// CLKs after the revert to full speed during which the line state still shows the high-speed idle (the idle count is held).
    settle: u32,
    /// Counts the resumes and wake-ups the link went through (statistics).
    pub suspends: u32,
    pub wakeups: u32,
    /// Remote wakeup after this many us of idle (6000; below 5000 breaks rule USB-L19) and K for `wake_len_us` (3000; outside 1000 .. 15000 breaks USB-L18).
    pub wake_idle_us: u64,
    pub wake_len_us: u64,
}

impl RustLink {
    pub fn new(dev: Device, width16: bool) -> RustLink {
        RustLink {
            dev,
            width16,
            phase: LinkPhase::Fs,
            cnt: 0,
            rx_buf: Vec::new(),
            rx_prev_active: false,
            tx_bytes: VecDeque::new(),
            tx_wait: 0,
            tx_on: false,
            tx_presented: false,
            presented_h: false,
            rx_count: 0,
            reply_count: 0,
            last_rx: Vec::new(),
            rx_hist: Vec::new(),
            xcvr: 1,
            term: true,
            opmode: 0,
            seg_state: 99,
            seg_len: 0,
            chirp_seq: Vec::new(),
            hs: false,
            suspend_m: true,
            idle: 0,
            settle: 0,
            suspends: 0,
            wakeups: 0,
            wake_idle_us: 6_000,
            wake_len_us: 3_000,
        }
    }

    /// CLKs in `us` microseconds.
    fn us(&self, us: u64) -> u64 {
        us * if self.width16 { 30 } else { 60 }
    }

    /// One CLK edge: the PHY outputs presented in the cycle that just ended; returns the link outputs for the next cycle.
    pub fn clock(&mut self, o: &UtmiOut) -> UtmiIn {
        let hs_capable = self.dev.hs_capable;
        // ---- receive
        if o.rx_active {
            if o.rx_valid {
                self.rx_buf.push(o.data_out as u8);
                if self.width16 && o.rx_valid_h {
                    self.rx_buf.push((o.data_out >> 8) as u8);
                }
            }
        } else if self.rx_prev_active {
            let p = parse(&self.rx_buf);
            self.rx_count += 1;
            self.last_rx = std::mem::take(&mut self.rx_buf);
            self.rx_hist.push(self.last_rx.clone());
            if self.rx_hist.len() > 6 {
                self.rx_hist.remove(0);
            }
            if let Some(r) = self.dev.rx(&p) {
                self.reply_count += 1;
                let bytes = r.pkt.to_bytes_with(r.fault);
                self.tx_bytes = bytes.into();
                // wait before transmitting: FS 12 CLKs (wire gap about 3 bit times), HS 4 CLKs (about 80 bit times)
                self.tx_wait = (if self.hs { 2 } else { 12 }) / if self.width16 { 2 } else { 1 } - i64::from(self.hs && self.width16);
            }
        }
        self.rx_prev_active = o.rx_active;
        // ---- line state tracking for reset detection and the chirp handshake
        if o.line_state == self.seg_state {
            self.seg_len += 1;
        } else {
            if self.phase == LinkPhase::Listen && self.seg_len >= 100 && (self.seg_state == LS_K || self.seg_state == LS_J) {
                self.chirp_seq.push(self.seg_state);
            }
            self.seg_state = o.line_state;
            self.seg_len = 1;
        }
        match self.phase {
            LinkPhase::Fs | LinkPhase::Hs => {
                // 2.5 us of SE0 in FS mode is a reset (200 CLKs); in HS mode reset looks like idle and is not handled here (3 ms rule)
                if self.phase == LinkPhase::Fs && o.line_state == LS_SE0 && self.seg_len >= 200 && !o.rx_active {
                    self.phase = LinkPhase::Se0Count;
                    self.cnt = 0;
                    self.hs = false;
                    self.dev.bus_reset(Speed::Fs);
                    self.tx_bytes.clear();
                    self.idle = 0;
                } else if self.phase == LinkPhase::Fs && self.idle >= self.us(3_100) {
                    // 3.1 ms of idle at full speed: suspend
                    self.suspend_m = false;
                    self.suspends += 1;
                    self.phase = LinkPhase::Susp;
                } else if self.phase == LinkPhase::Hs && self.idle >= self.us(3_100) {
                    // the high-speed idle that lasted 3.1 ms: revert to full speed and look at the line 100 us later (7.1.7.6)
                    self.xcvr = 1;
                    self.term = true;
                    self.phase = LinkPhase::Fs;
                    self.seg_len = 0;
                    self.idle = self.us(3_100) - self.us(100);
                    self.settle = 8;
                }
            }
            LinkPhase::Se0Count => {
                if !hs_capable {
                    if o.line_state != LS_SE0 {
                        self.phase = LinkPhase::Fs;
                    }
                } else {
                    self.cnt += 1;
                    if self.cnt >= 7_200 {
                        // 120 us after the reset was recognised: the chirp
                        self.xcvr = 0;
                        self.term = true;
                        self.opmode = 2;
                        self.phase = LinkPhase::ChirpWait;
                        self.cnt = 0;
                    }
                }
            }
            LinkPhase::ChirpWait => {
                self.cnt += 1;
                if self.cnt == 2 {
                    self.tx_on = true;
                    self.phase = LinkPhase::Chirp;
                    self.cnt = 0;
                }
            }
            LinkPhase::Chirp => {
                self.cnt += 1;
                if self.cnt >= 90_000 {
                    // 1.5 ms (66000 CLKs are the minimum, 1 ms)
                    self.tx_on = false;
                    self.phase = LinkPhase::Listen;
                    self.cnt = 0;
                    self.chirp_seq.clear();
                    self.seg_state = 99;
                }
            }
            LinkPhase::Listen => {
                self.cnt += 1;
                let n = self.chirp_seq.len();
                let ok = n >= 6 && self.chirp_seq[n - 6..].iter().enumerate().all(|(i, s)| *s == if i % 2 == 0 { LS_K } else { LS_J });
                if ok {
                    self.term = false;
                    self.opmode = 0;
                    self.phase = LinkPhase::Hs;
                    self.hs = true;
                    self.dev.bus_reset(Speed::Hs);
                } else if self.cnt >= 120_000 {
                    // no host chirp: back to full speed
                    self.xcvr = 1;
                    self.term = true;
                    self.opmode = 0;
                    self.hs = false;
                    self.cnt = 0;
                    self.phase = LinkPhase::WaitEnd;
                }
            }
            LinkPhase::WaitEnd => {
                if o.line_state != LS_SE0 {
                    self.phase = LinkPhase::Fs;
                    self.idle = 0;
                }
            }
            LinkPhase::Susp => {
                if self.dev.wake_armed && self.dev.remote_wakeup && self.idle >= self.us(self.wake_idle_us) {
                    self.phase = LinkPhase::Wake;
                    self.cnt = 0;
                } else if o.line_state == LS_K && self.seg_len >= self.us(2) {
                    self.suspend_m = true;
                    self.phase = LinkPhase::Rsm;
                    self.cnt = 0;
                } else if o.line_state == LS_SE0 && self.seg_len >= self.us(3) {
                    self.suspend_m = true;
                    self.phase = LinkPhase::Fs;
                }
            }
            LinkPhase::Wake => {
                self.cnt += 1;
                let len = self.us(self.wake_len_us);
                if self.cnt == 1 {
                    self.suspend_m = true;
                    self.xcvr = 0;
                    self.term = true;
                    self.opmode = 2;
                    self.wakeups += 1;
                }
                self.tx_on = self.cnt >= 3 && self.cnt < len;
                if self.cnt >= len + 2 {
                    self.opmode = 0;
                    self.xcvr = 1;
                    self.dev.wake_armed = false;
                    self.phase = LinkPhase::Rsm;
                    self.cnt = 0;
                }
            }
            LinkPhase::Rsm => {
                self.cnt += 1;
                if o.line_state != LS_K && self.cnt >= 4 {
                    self.idle = 0;
                    if self.hs {
                        self.xcvr = 0;
                        self.term = false;
                        self.phase = LinkPhase::Hs;
                    } else {
                        self.phase = LinkPhase::Fs;
                    }
                }
            }
        }
        let tx_busy = self.tx_on || !self.tx_bytes.is_empty() || self.tx_presented;
        let idle_line = match self.phase {
            LinkPhase::Hs => o.line_state == LS_SE0,
            LinkPhase::Fs | LinkPhase::Susp => o.line_state == LS_J,
            _ => false,
        };
        if self.settle > 0 {
            self.settle -= 1;
        } else if idle_line && !o.rx_active && !tx_busy {
            self.idle += 1;
        } else {
            self.idle = 0;
        }
        if self.phase == LinkPhase::Se0Count && !self.dev.hs_capable && o.line_state != LS_SE0 {
            self.phase = LinkPhase::Fs;
        }
        // ---- transmit
        let mut data = 0u16;
        let mut valid_h = false;
        let mut tx_valid = false;
        if matches!(self.phase, LinkPhase::Chirp | LinkPhase::ChirpWait | LinkPhase::Wake) {
            tx_valid = self.tx_on;
        } else {
            // the bytes presented in the cycle that ended were taken if TXReady was high
            if self.tx_presented && o.tx_ready {
                self.tx_bytes.pop_front();
                if self.presented_h {
                    self.tx_bytes.pop_front();
                }
            }
            if !self.tx_bytes.is_empty() && !o.rx_active {
                if self.tx_presented {
                    tx_valid = true;
                } else if self.tx_wait > 0 {
                    self.tx_wait -= 1;
                } else {
                    tx_valid = true;
                }
            }
            if tx_valid {
                data = u16::from(self.tx_bytes[0]);
                if self.width16
                    && let Some(&h) = self.tx_bytes.get(1)
                {
                    data |= u16::from(h) << 8;
                    valid_h = true;
                }
            }
            self.tx_presented = tx_valid;
            self.presented_h = valid_h;
        }
        let tx_valid_out = tx_valid;
        UtmiIn {
            reset: false,
            xcvr: self.xcvr,
            term: self.term,
            suspend_m: self.suspend_m,
            opmode: self.opmode,
            tx_valid: tx_valid_out,
            tx_valid_h: valid_h && tx_valid_out,
            data_in: data,
            width16: self.width16,
            x: 0,
        }
    }

    pub fn is_hs(&self) -> bool {
        self.hs
    }
}

/// Convenience: the CheckerCfg for a device at `addr` (the host assigns it) on the UTMI bench.
pub fn bench_checker_cfg() -> CheckerCfg {
    CheckerCfg::new(Speed::Fs)
}

/// A packet's bytes as the link sees them on RX: re-export for tests.
pub fn parsed_of(bytes: &[u8]) -> Parsed {
    parse(bytes)
}

/// Build a handshake packet value (test helper).
pub fn ack() -> Packet {
    Packet::Handshake(Pid::Ack)
}
