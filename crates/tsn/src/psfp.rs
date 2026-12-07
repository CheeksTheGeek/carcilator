// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Per-Stream Filtering and Policing of IEEE Std 802.1Q-2022 8.6.5.2 .. 8.6.5.5 and 8.6.10: the stream filter table (lowest matching identifier, wildcards), maximum SDU size filtering,
//! stream gates with their control lists (SetGateAndIPV, IntervalOctetMax, IntervalOctetsLeft), permanent frame discarding, flow meters, the counters, and the judge
//! [`PsfpChecker`] (`TSN-F*`).
//!
//! The flow meter algorithm of 8.6.5.5 is the MEF 10.3 bandwidth profile algorithm, which is not part of IEEE 802.1Q and is not in the specification set of this library: the two
//! token buckets below (committed and excess, coupling flag, color-blind and color-aware) are written from the description in 8.6.5.5 plus the general MEF structure and are
//! marked "defined here" in `docs/ref/tsn/README.md`. Credit is held in 10^-12 bit units (a rate in bits per second times a time in picoseconds).

use crate::mutation::lim;
use crate::rules::{Log, PsfpRule};
use periph::Ps;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SgOp {
    pub open: bool,
    /// None: the null IPV (the frame's priority is used)
    pub ipv: Option<u8>,
    pub interval_ns: u64,
    /// IntervalOctetMax: None = unlimited
    pub octet_max: Option<u32>,
}

#[derive(Clone, Debug)]
pub struct StreamGate {
    pub base: Ps,
    pub cycle: Ps,
    pub ops: Vec<SgOp>,
    pub admin_open: bool,
    pub closed_due_invalid_rx_enable: bool,
    pub closed_due_octets_enable: bool,
    pub closed_due_invalid_rx: bool,
    pub closed_due_octets: bool,
    left: Option<(u64, usize, i64)>, // (cycle index, op index, octets left; -1 = unlimited)
}

impl StreamGate {
    pub fn new(base: Ps, cycle: Ps, ops: Vec<SgOp>) -> StreamGate {
        StreamGate { base, cycle, ops, admin_open: true, closed_due_invalid_rx_enable: false, closed_due_octets_enable: false, closed_due_invalid_rx: false, closed_due_octets: false, left: None }
    }
    /// The operation executing at `t`: (cycle index, operation index).
    pub fn op_at(&self, t: Ps) -> Option<(u64, usize)> {
        if t < self.base || self.cycle == 0 || self.ops.is_empty() {
            return None;
        }
        let k = (t - self.base) / self.cycle;
        let off = (t - self.base) % self.cycle;
        let mut acc: Ps = 0;
        let mut cur = 0;
        for (i, o) in self.ops.iter().enumerate() {
            if acc > off {
                break;
            }
            cur = i;
            acc += (if o.interval_ns == 0 { 1 } else { o.interval_ns }) * 1000;
        }
        Some((k, cur))
    }
    /// Operational stream gate state and IPV specification at `t`.
    pub fn state_at(&self, t: Ps) -> (bool, Option<u8>) {
        match self.op_at(t) {
            Some((_, i)) => (self.ops[i].open, self.ops[i].ipv),
            None => (self.admin_open, None),
        }
    }
}

#[derive(Clone, Debug)]
pub struct FlowMeter {
    pub cir_bps: u64,
    pub cbs_octets: u64,
    pub eir_bps: u64,
    pub ebs_octets: u64,
    pub coupling: bool,
    pub color_aware: bool,
    pub drop_on_yellow: bool,
    pub mark_all_red_enable: bool,
    pub mark_all_red: bool,
    c: i128,
    e: i128,
    last: Ps,
}

impl FlowMeter {
    pub fn new(cir_bps: u64, cbs_octets: u64, eir_bps: u64, ebs_octets: u64) -> FlowMeter {
        let mut m = FlowMeter { cir_bps, cbs_octets, eir_bps, ebs_octets, coupling: false, color_aware: false, drop_on_yellow: false, mark_all_red_enable: false, mark_all_red: false, c: 0, e: 0, last: 0 };
        m.c = m.cap_c();
        m.e = m.cap_e();
        m
    }
    fn cap_c(&self) -> i128 {
        i128::from(self.cbs_octets) * 8_000_000_000_000
    }
    fn cap_e(&self) -> i128 {
        i128::from(self.ebs_octets) * 8_000_000_000_000
    }
    /// Refill to time `t`, with coupling (overflow of the committed bucket goes to the excess bucket).
    fn refill(&mut self, t: Ps) {
        let dt = i128::from(t.saturating_sub(self.last));
        self.last = t.max(self.last);
        let mut c = self.c + i128::from(self.cir_bps) * dt;
        let over = (c - self.cap_c()).max(0);
        c -= over;
        let mut e = self.e + i128::from(self.eir_bps) * dt;
        if self.coupling {
            e += over;
        }
        self.c = c;
        self.e = e.min(self.cap_e());
    }
    /// Meter a frame of `len` octets arriving at `t` with input color `yellow_in` (color-aware): Green, Yellow or Red.
    pub fn meter(&mut self, t: Ps, len: u32, yellow_in: bool) -> Color {
        self.refill(t);
        let need = i128::from(lim("F6.len", i64::from(len))) * 8_000_000_000_000;
        if self.mark_all_red_enable && self.mark_all_red {
            return Color::Red;
        }
        let col = if !(self.color_aware && yellow_in) && self.c >= need {
            self.c -= need;
            Color::Green
        } else if self.e >= need {
            self.e -= need;
            Color::Yellow
        } else {
            Color::Red
        };
        if col == Color::Red && self.mark_all_red_enable {
            self.mark_all_red = true;
        }
        col
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Color {
    Green,
    Yellow,
    Red,
}

#[derive(Clone, Debug)]
pub struct StreamFilter {
    pub stream_handle: Option<u32>,
    pub priority: Option<u8>,
    /// 0 disables maximum SDU size filtering
    pub max_sdu: u32,
    pub block_oversize_enable: bool,
    pub blocked_oversize: bool,
    pub gate: usize,
    pub meter: Option<usize>,
    pub matching: u64,
    pub passing_sdu: u64,
    pub not_passing_sdu: u64,
    pub passing_frame: u64,
    pub not_passing_frame: u64,
    pub red: u64,
}

impl StreamFilter {
    pub fn new(handle: Option<u32>, priority: Option<u8>, gate: usize) -> StreamFilter {
        StreamFilter { stream_handle: handle, priority, max_sdu: 0, block_oversize_enable: false, blocked_oversize: false, gate, meter: None, matching: 0, passing_sdu: 0, not_passing_sdu: 0, passing_frame: 0, not_passing_frame: 0, red: 0 }
    }
}

/// Why a frame was discarded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Drop {
    Oversize,
    OversizeBlocked,
    GateClosed,
    GateClosedPermanent,
    OctetsExceeded,
    OctetsPermanent,
    MeterRed,
    MeterYellow,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decision {
    /// queued: the IPV used to select the queue (None: the priority), drop_eligible set by a yellow flow meter
    Pass { ipv: Option<u8>, de: bool },
    Discard(Drop),
}

#[derive(Clone, Debug, Default)]
pub struct Psfp {
    pub filters: Vec<StreamFilter>,
    pub gates: Vec<StreamGate>,
    pub meters: Vec<FlowMeter>,
    /// frames matching no filter: queued untouched (8.6.5.2 a)
    pub unmatched: u64,
}

impl Psfp {
    /// Process a received frame: `len` is the mac_service_data_unit size used for the SDU filter and the octet budget; `meter_len` the length the meter counts (DA .. FCS, defined here).
    pub fn frame(&mut self, t: Ps, handle: u32, prio: u8, sdu: u32, meter_len: u32, yellow_in: bool) -> Decision {
        let Some(fi) = self.filters.iter().position(|f| f.stream_handle.is_none_or(|h| h == handle) && f.priority.is_none_or(|p| p == prio)) else {
            self.unmatched += 1;
            return Decision::Pass { ipv: None, de: false };
        };
        self.filters[fi].matching += 1;
        // maximum SDU size (8.6.5.3.1)
        let f = &mut self.filters[fi];
        if f.blocked_oversize {
            f.not_passing_sdu += 1;
            return Decision::Discard(Drop::OversizeBlocked);
        }
        if f.max_sdu > 0 && i64::from(sdu) > lim("F2.max", i64::from(f.max_sdu)) {
            f.not_passing_sdu += 1;
            if f.block_oversize_enable {
                f.blocked_oversize = true;
            }
            return Decision::Discard(Drop::Oversize);
        }
        f.passing_sdu += 1;
        // stream gate (8.6.5.4, 8.6.10)
        let gi = self.filters[fi].gate;
        let g = &mut self.gates[gi];
        let (open, ipv) = g.state_at(t);
        let mut drop: Option<Drop> = None;
        if g.closed_due_invalid_rx_enable && g.closed_due_invalid_rx {
            drop = Some(Drop::GateClosedPermanent);
        } else if g.closed_due_octets_enable && g.closed_due_octets {
            drop = Some(Drop::OctetsPermanent);
        } else if !open {
            drop = Some(Drop::GateClosed);
            if g.closed_due_invalid_rx_enable {
                g.closed_due_invalid_rx = true;
            }
        } else if let Some((k, i)) = g.op_at(t) {
            // IntervalOctetsLeft is reset to IntervalOctetMax when an operation starts (8.6.10.8)
            let fresh = !matches!(g.left, Some((kk, ii, _)) if kk == k && ii == i);
            if fresh {
                g.left = Some((k, i, g.ops[i].octet_max.map_or(-1, i64::from)));
            }
            let (_, _, left) = g.left.unwrap();
            if left >= 0 {
                if i64::from(sdu) > left {
                    drop = Some(Drop::OctetsExceeded);
                    if g.closed_due_octets_enable {
                        g.closed_due_octets = true;
                    }
                } else {
                    g.left = Some((k, i, left - i64::from(sdu)));
                }
            }
        }
        if let Some(d) = drop {
            self.filters[fi].not_passing_frame += 1;
            return Decision::Discard(d);
        }
        self.filters[fi].passing_frame += 1;
        // flow meter (8.6.5.5)
        let mut de = false;
        if let Some(mi) = self.filters[fi].meter {
            let m = &mut self.meters[mi];
            match m.meter(t, meter_len, yellow_in) {
                Color::Green => {}
                Color::Yellow => {
                    if m.drop_on_yellow {
                        self.filters[fi].red += 1;
                        return Decision::Discard(Drop::MeterYellow);
                    }
                    de = true;
                }
                Color::Red => {
                    self.filters[fi].red += 1;
                    return Decision::Discard(Drop::MeterRed);
                }
            }
        }
        Decision::Pass { ipv, de }
    }
}

/// The judge: the same frames go to a reference [`Psfp`] built from the configuration, and the decisions and counters the design reports are compared.
pub struct PsfpChecker {
    pub model: Psfp,
    pub log: Log<PsfpRule>,
    pub frames: u64,
}

impl PsfpChecker {
    pub fn new(model: Psfp) -> PsfpChecker {
        PsfpChecker { model, log: Log::default(), frames: 0 }
    }

    /// A frame arrives at `t`; `dut` is what the design did with it.
    pub fn frame(&mut self, t: Ps, handle: u32, prio: u8, sdu: u32, meter_len: u32, yellow_in: bool, dut: Decision) {
        self.frames += 1;
        let want = self.model.frame(t, handle, prio, sdu, meter_len, yellow_in);
        if want == dut {
            return;
        }
        let rule = match (want, dut) {
            (Decision::Discard(d), Decision::Pass { .. }) => rule_of(d),
            (Decision::Pass { .. }, Decision::Discard(_)) => PsfpRule::Pass,
            (Decision::Pass { ipv: a, .. }, Decision::Pass { ipv: b, de: _ }) if a != b => PsfpRule::Ipv,
            (Decision::Pass { .. }, Decision::Pass { .. }) => PsfpRule::MeterColor,
            (Decision::Discard(a), Decision::Discard(b)) => {
                // discarded either way: the reason decides which element misbehaved: report the reference's element
                let _ = b;
                rule_of(a)
            }
        };
        self.log.report(rule, t, format!("stream {handle} priority {prio} sdu {sdu}: the reference decides {want:?}, the design {dut:?}"));
    }

    /// The counters of filter `i` the design reports: matching, passing SDU, not passing SDU, passing frame, not passing frame, red (`TSN-F8`).
    pub fn counters(&mut self, t: Ps, i: usize, dut: [u64; 6]) {
        let f = &self.model.filters[i];
        let want = [f.matching, f.passing_sdu, f.not_passing_sdu, f.passing_frame, f.not_passing_frame, f.red];
        if dut != want {
            self.log.report(PsfpRule::Counters, t, format!("filter {i}: the design counts {dut:?}, the reference {want:?}"));
        }
    }
}

fn rule_of(d: Drop) -> PsfpRule {
    match d {
        Drop::Oversize | Drop::OversizeBlocked => PsfpRule::MaxSdu,
        Drop::GateClosed => PsfpRule::GateClosed,
        Drop::OctetsExceeded => PsfpRule::OctetsLeft,
        Drop::GateClosedPermanent | Drop::OctetsPermanent => PsfpRule::Permanent,
        Drop::MeterRed | Drop::MeterYellow => PsfpRule::MeterColor,
    }
}
