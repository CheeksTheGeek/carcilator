// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The FRL rule checker. It is fed three streams in time order:
//! * [`Checker::chars`]: the 18 bit characters of every lane, one call per character period (in the data phase through [`FrlRx`]: framing, packets, Reed-Solomon, lane
//!   lock, character errors; in the training phase through the pattern checker),
//! * [`Checker::access`]: every SCDC access ([`Access`]: the Source's reads and writes, the Sink's own updates),
//! * [`Checker::tx`]: what the transmitter announces ([`TxAct`]: pattern starts, TxFFE changes, FRL start / stop),
//!
//! and [`Checker::tick`] says that time has passed (deadlines are judged there). Every numeric limit goes through [`crate::mutation::lim`] (times in ps) and every report
//! through [`crate::mutation::enabled`]. One defect gives one rule: the packet rules are judged on data after RS correction and are skipped for a Super Block that has an
//! uncorrectable RS block (that is rule R1).

use super::c16b18b::{self, Dec, Enc, Sym};
use super::ced::Counters;
use super::lanes::{LaneLock, Lanes, SB_PAYLOAD};
use super::packet::{self, Blank, GUARD_BYTES, ty};
use super::rules::Rule;
use super::stream::{Ev, FrlRx, SbEv};
use super::train::{self, Access, LFSR_PERIOD, TxAct, Who, ltp, st};
use crate::mutation::{enabled, lim};
use crate::scdc::{off, upd};
use crate::{MS, Ps, Violation};

#[derive(Clone, Debug)]
pub struct CheckCfg {
    /// Lanes of the data phase until a `FrlGaps` announcement says otherwise.
    pub lanes: Lanes,
    /// One character period in ps (the lock latency is a number of them).
    pub char_ps: Ps,
    /// HCactivebytes: the bytes of one line of active video after the guard band (3 per Tri-Byte for uncompressed video); `None`: not known, the line length rules are off.
    pub hc_bytes: Option<usize>,
    /// Start in the data phase (the framing tests); otherwise the data phase starts with a `FrlGaps` announcement.
    pub data: bool,
    /// Time scale of a testbench that runs the SCDC timers faster: every time limit of the training rules is divided by it (1: the specification's times).
    pub scale: u64,
}

impl CheckCfg {
    pub fn new(lanes: Lanes) -> CheckCfg {
        CheckCfg { lanes, char_ps: 1500, hc_bytes: None, data: true, scale: 1 }
    }
}

/// Expected characters of the LFSR patterns, per pattern 5 .. 8.
fn lfsr_seq(pat: u8) -> &'static Vec<u16> {
    use std::sync::OnceLock;
    static S: OnceLock<[Vec<u16>; 4]> = OnceLock::new();
    &S.get_or_init(|| std::array::from_fn(|k| train::lfsr_values(5 + k as u8, LFSR_PERIOD - 4)))[(pat - 5) as usize]
}

/// The expected character of pattern `pat` at position `idx` of its period, as a decoded value: `Some(Dec)` for LTP5 .. 8, the raw word for LTP1 .. 4.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Want {
    Raw(Enc),
    Dec(Dec),
}

fn want(pat: u8, idx: usize) -> Want {
    match pat {
        ltp::ALL_ONES => Want::Raw(0x3FFFF),
        ltp::ALL_ZEROS => Want::Raw(0),
        ltp::NYQUIST => Want::Raw(0x15555),
        ltp::TXFFE => {
            let mut c = 0u32;
            for b in 0..18 {
                c = c << 1 | u32::from((idx * 18 + b) % 256 >= 128);
            }
            Want::Raw(c)
        }
        _ => {
            let k = idx % LFSR_PERIOD;
            if k < 4 { Want::Dec(Dec::Sr) } else { Want::Dec(Dec::Data(lfsr_seq(pat)[k - 4])) }
        }
    }
}

fn matches(w: Want, c: Enc) -> bool {
    match w {
        Want::Raw(r) => c == r,
        Want::Dec(d) => c16b18b::decode(c) == d,
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct LaneTrain {
    cur: Option<(u8, usize)>,
    pending: Option<u8>,
}

#[derive(Debug)]
pub struct Checker {
    pub cfg: CheckCfg,
    pub violations: Vec<Violation<Rule>>,
    // ---- phases and the data path
    data: bool,
    rx: Option<FrlRx>,
    gate_video: bool,
    train: [LaneTrain; 4],
    // framing state
    ssb_run: Option<u32>,
    line: Vec<u8>,
    line_open: bool,
    guard_checked: bool,
    prev_blank: Option<(bool, bool, u8, u8)>,
    /// A Super Block was lost (uncorrectable): the line / control run it belonged to is not judged until the next Video Blanking packet.
    lost: bool,
    // counters / sink registers
    counters: Counters,
    rs_started_at: Option<Ps>,
    four_lane: bool,
    snap: Option<([u8; 11], Ps, u8)>,
    ref_locked: [bool; 4],
    lock_bit: [bool; 4],
    lock_wait: [Option<Ps>; 4],
    unlock_wait: [Option<Ps>; 4],
    sink_regs: [u8; 256],
    // ---- training
    rate: u8,
    ffe_levels: u8,
    t3: Option<Ps>,
    timer_fired: bool,
    last_ready: bool,
    poll_since: Option<Ps>,
    pending_read: Option<Ps>,
    req: [u8; 4],
    req_seen: [bool; 2],
    all_zero_read: bool,
    fallback_from: Option<u8>,
    ffe: [u8; 4],
    ffe_pending: [bool; 4],
    declared: [u8; 4],
    no_timeout: bool,
    resp_deadline: Option<Ps>,
    start_deadline: Option<Ps>,
    frl_start_read: Option<Ps>,
    in_p: bool,
    end_t: Ps,
}

impl Checker {
    pub fn new(cfg: CheckCfg) -> Checker {
        let data = cfg.data;
        let rx = data.then(|| FrlRx::new(cfg.lanes));
        let four = cfg.lanes == Lanes::L4;
        Checker {
            cfg,
            violations: Vec::new(),
            data,
            rx,
            gate_video: false,
            train: [LaneTrain::default(); 4],
            ssb_run: None,
            line: Vec::new(),
            line_open: false,
            guard_checked: false,
            prev_blank: None,
            lost: false,
            counters: Counters::new(),
            rs_started_at: None,
            four_lane: four,
            snap: None,
            ref_locked: [false; 4],
            lock_bit: [false; 4],
            lock_wait: [None; 4],
            unlock_wait: [None; 4],
            sink_regs: [0; 256],
            rate: 0,
            ffe_levels: 0,
            t3: None,
            timer_fired: false,
            last_ready: false,
            poll_since: None,
            pending_read: None,
            req: [0; 4],
            req_seen: [false; 2],
            all_zero_read: false,
            fallback_from: None,
            ffe: [0; 4],
            ffe_pending: [false; 4],
            declared: [0; 4],
            no_timeout: false,
            resp_deadline: None,
            start_deadline: None,
            frl_start_read: None,
            in_p: false,
            end_t: 0,
        }
    }

    fn report(&mut self, t: Ps, rule: Rule, msg: String) {
        if enabled(rule.id()) {
            self.violations.push(Violation { rule, t, msg });
        }
    }

    pub fn rules(&self) -> Vec<&'static str> {
        let mut v: Vec<&'static str> = self.violations.iter().map(|x| x.rule.id()).collect();
        v.sort_unstable();
        v.dedup();
        v
    }

    fn lanes_n(&self) -> usize {
        self.cfg.lanes.n()
    }

    /// SB period in ps: (periods + the marker period) character periods.
    fn sb_ps(&self) -> Ps {
        (self.cfg.lanes.periods() as Ps + 1) * self.cfg.char_ps
    }

    // ---- characters -------------------------------------------------------------------------------------------------------------------------------------------

    /// One character period: `encs[lane]`.
    pub fn chars(&mut self, t: Ps, encs: &[Enc]) {
        self.tick(t);
        if self.data {
            let evs = match self.rx.as_mut() {
                Some(rx) => rx.step(t, encs),
                None => return,
            };
            for e in evs {
                match e {
                    Ev::Lock { t, lane, locked } => self.on_lock(t, lane, locked),
                    Ev::Ced { lane, .. } => self.counters.error(lane),
                    Ev::StrayMarker { t, .. } => self.report(t, Rule::MarkerSpacing, "an SSB / SR character in the middle of a Super Block".into()),
                    Ev::Sb(sb) => self.on_sb(t, &sb),
                }
            }
        } else {
            for (l, &c) in encs.iter().enumerate().take(4) {
                self.train_char(t, l, c);
            }
        }
    }

    fn train_char(&mut self, t: Ps, l: usize, c: Enc) {
        let mut lt = self.train[l];
        if let Some(p) = lt.pending {
            // the declared pattern starts at its first character (Sequence 1: the first of the four SR characters)
            if matches(want(p, 0), c) {
                lt.cur = Some((p, 1));
                lt.pending = None;
                self.train[l] = lt;
                return;
            }
        }
        if let Some((p, i)) = lt.cur {
            if !matches(want(p, i), c) {
                self.report(t, Rule::LtpContent, format!("lane {l}: pattern LTP{p} character {i} is wrong"));
                lt.cur = None; // one report per pattern start
            } else {
                lt.cur = Some((p, i + 1));
            }
        }
        self.train[l] = lt;
    }

    fn on_lock(&mut self, t: Ps, lane: usize, locked: bool) {
        self.ref_locked[lane] = locked;
        let lat = lim("V21.lock_latency_ps", self.sb_ps() as i64) as Ps;
        if locked {
            self.counters.start_lane(lane);
            self.lock_wait[lane] = Some(t + lat);
            self.unlock_wait[lane] = None;
        } else {
            self.unlock_wait[lane] = Some(t + lat);
            self.lock_wait[lane] = None;
        }
    }

    fn on_sb(&mut self, t: Ps, sb: &SbEv) {
        let n = self.lanes_n();
        if self.rs_started_at.is_none() {
            self.rs_started_at = Some(t);
            self.counters.start_rs();
        }
        self.counters.correction(sb.rs.corrected);
        // markers
        let present: Vec<Sym> = sb.markers.iter().flatten().copied().collect();
        if !present.is_empty() && (present.len() != n || present.iter().any(|k| *k != present[0])) {
            self.report(sb.t, Rule::MarkerLanes, format!("markers on {} of {n} lanes / of different kinds", present.len()));
        } else if present.is_empty() {
            self.report(sb.t, Rule::MarkerSpacing, "no SSB / SR character where the Super Block starts".into());
        }
        if let Some(&k) = present.first() {
            let limit = lim("V21.ssb_run", 32) as u32;
            match (k, self.ssb_run) {
                (Sym::Sr, Some(run)) => {
                    if run != limit {
                        self.report(sb.t, Rule::MarkerSchedule, format!("SR after {run} SSB, 32 required"));
                    }
                    self.ssb_run = Some(0);
                }
                (Sym::Sr, None) => self.ssb_run = Some(0),
                (Sym::Ssb, Some(run)) => {
                    if run >= limit {
                        self.report(sb.t, Rule::MarkerSchedule, format!("SSB number {} in a row, the SR is due", run + 1));
                    }
                    self.ssb_run = Some(run + 1);
                }
                (Sym::Ssb, None) => {}
                _ => {}
            }
        }
        if sb.rs.uncorrectable {
            self.report(sb.t, Rule::RsUncorrectable, "a Reed-Solomon block has more than 2 symbol errors".into());
            // the content of this Super Block is lost: whatever line or control run it was part of is not judged; the next Video Blanking packet resynchronises
            self.lost = true;
            self.line_open = false;
            self.prev_blank = None;
            return;
        }
        // packets (after RS correction)
        let pkts = packet::parse_payload(&sb.rs.payload);
        let sum: usize = pkts.iter().map(|p| p.len.max(1)).sum();
        if sum != lim("V21.sb_sum", SB_PAYLOAD as i64) as usize {
            self.report(sb.t, Rule::SuperBlockSum, format!("the Map Lengths of the Super Block add up to {sum}, not 2008 (a packet spans the end)"));
        }
        let mut non_gap = false;
        for p in &pkts {
            if p.spans {
                continue;
            }
            if !matches!(p.ty, ty::GAP | ty::ACTIVE | ty::BLANK) {
                self.report(sb.t, Rule::MapType, format!("Map Type {} is reserved", p.ty));
                continue;
            }
            if p.ty == ty::GAP {
                if p.len != lim("V21.gap_len", 1) as usize {
                    self.report(sb.t, Rule::GapLength, format!("Gap Map Length {}", p.len));
                }
                continue;
            }
            non_gap = true;
            if p.len < lim("V21.min_len", 2) as usize || p.len > lim("V21.max_len", 1023) as usize {
                self.report(sb.t, Rule::PacketLength, format!("Map Length {}", p.len));
                continue;
            }
            if p.ty == ty::ACTIVE {
                self.active(sb.t, &p.data);
            } else {
                self.blank(sb.t, &p.data);
            }
        }
        if non_gap && self.gate_video {
            let ok = self.frl_start_read.is_some_and(|r| r <= sb.t);
            if !ok {
                self.report(sb.t, Rule::FrlStartOrder, "a packet other than Gap before FRL_start was read as 1".into());
            }
        }
    }

    fn active(&mut self, t: Ps, data: &[u16]) {
        if self.lost {
            return;
        }
        if !self.line_open {
            self.line_open = true;
            self.line.clear();
            self.guard_checked = false;
        }
        for w in data {
            self.line.push(*w as u8);
            self.line.push((*w >> 8) as u8);
        }
        if !self.guard_checked && self.line.len() >= 6 {
            self.guard_checked = true;
            if self.line[..6] != GUARD_BYTES {
                self.report(t, Rule::GuardBand, format!("the line starts with {:02X?}", &self.line[..6]));
            }
        }
        self.prev_blank = None;
    }

    fn end_line(&mut self, t: Ps) {
        if !self.line_open {
            return;
        }
        self.line_open = false;
        let Some(h) = self.cfg.hc_bytes else { return };
        let have = self.line.len();
        let (tri, frl) = packet::padding(h);
        let need = 6 + h;
        let full = need + tri + frl;
        if have < need {
            self.report(t, Rule::BlankingEarly, format!("a Video Blanking packet after {} of {need} bytes of the line", have));
        } else if have != full || self.line[need..].iter().any(|b| *b != 0) {
            self.report(t, Rule::ZeroPadding, format!("{} bytes where {full} are required with zero padding", have));
        }
    }

    fn blank(&mut self, t: Ps, data: &[u16]) {
        if self.lost {
            self.lost = false;
            self.line_open = false;
            self.prev_blank = None;
        } else {
            self.end_line(t);
        }
        let mut bad = false;
        for &w in data {
            match packet::parse_blank(w) {
                None => bad = true,
                Some(Blank::Ctl { hs, vs, ctl, rc }) => {
                    if let Some((phs, pvs, pctl, prc)) = self.prev_blank
                        && (phs, pvs, pctl) == (hs, vs, ctl) && i64::from(prc) < lim("V21.rc_max", 7) {
                            self.report(t, Rule::RepeatCount, format!("RC = {prc} is followed by the same control character"));
                        }
                    self.prev_blank = Some((hs, vs, ctl, rc));
                }
                Some(_) => self.prev_blank = None,
            }
        }
        if bad {
            self.report(t, Rule::BlankingChar, "a blanking character breaks Table 6-37".into());
        }
    }

    // ---- SCDC accesses ----------------------------------------------------------------------------------------------------------------------------------------

    pub fn access(&mut self, a: Access) {
        self.tick(a.t);
        match (a.who, a.write) {
            (Who::Source, true) => self.source_write(a),
            (Who::Source, false) => self.source_read(a),
            (Who::Sink, _) => self.sink_set(a),
        }
    }

    fn active_lanes(&self) -> usize {
        match train::lanes_of(self.rate) {
            0 => self.lanes_n(),
            n => n,
        }
    }

    fn source_write(&mut self, a: Access) {
        let t = a.t;
        match a.off {
            off::CONFIG_1 => {
                let (rate, ffe) = (a.val & 0xF, a.val >> 4);
                if rate > lim("V21.rate_max", 6) as u8 || ffe > lim("V21.ffe_max", 3) as u8 {
                    self.report(t, Rule::RateValue, format!("FRL_Rate {rate}, FFE_Levels {ffe}"));
                }
                if rate > 0 && !self.last_ready {
                    self.report(t, Rule::ReadyFirst, "FRL_Rate written before FLT_ready was read as 1".into());
                }
                if let Some(old) = self.fallback_from.take()
                    && rate != 0 && rate >= old {
                        self.report(t, Rule::RateFallback, format!("FRL_Rate {rate} written after a request to leave rate {old}"));
                    }
                self.rate = rate;
                self.ffe_levels = ffe;
                self.ffe = [0; 4];
                self.ffe_pending = [false; 4];
                self.declared = [0; 4];
                self.req = [0; 4];
                self.req_seen = [false; 2];
                self.pending_read = None;
                self.all_zero_read = false;
                self.in_p = false;
                self.last_ready = rate > 0 && self.last_ready;
                if rate > 0 {
                    self.t3 = Some(t);
                    self.timer_fired = false;
                    self.poll_since = Some(t);
                    self.resp_deadline = Some(t + lim("V21.respond_ps", (10 * MS / self.cfg.scale) as i64) as Ps);
                    self.cfg.lanes = Lanes::from_n(train::lanes_of(rate).max(3));
                    self.four_lane = rate >= 3;
                } else {
                    self.t3 = None;
                    self.poll_since = None;
                    self.resp_deadline = None;
                }
            }
            off::UPDATE_0 => {
                let v = a.val;
                self.sink_regs[off::UPDATE_0 as usize] &= !(v & upd::ALL);
                if v & upd::FLT_UPDATE != 0 {
                    if let Some(tr) = self.pending_read.take() {
                        let _ = tr;
                    }
                    self.at_clear(t);
                }
            }
            _ => {}
        }
    }

    /// The Source cleared FLT_update.
    fn at_clear(&mut self, t: Ps) {
        let lanes = self.active_lanes();
        // each lane transmits what the Sink requested
        for l in 0..lanes {
            let r = self.req[l];
            let honoured = match r {
                ltp::NYQUIST if !self.no_timeout => true,
                1..=8 => self.declared[l] == r,
                _ => true,
            };
            if !honoured {
                self.report(t, Rule::LtpRequest, format!("lane {l} requested LTP{r} but sends {}", self.declared[l]));
            }
            if self.ffe_pending[l] {
                self.ffe_pending[l] = false;
                self.report(t, Rule::FfeStep, format!("lane {l}: TxFFE update request not applied"));
            }
        }
        if self.all_zero_read {
            // training finished: the Sink enters LTS:P now
            self.all_zero_read = false;
            self.in_p = true;
            self.poll_since = Some(t);
            self.start_deadline = Some(t + lim("V21.sink_start_ps", (200 * MS / self.cfg.scale) as i64) as Ps);
        }
        self.req = [0; 4];
        self.req_seen = [false; 2];
    }

    fn source_read(&mut self, a: Access) {
        let t = a.t;
        match a.off {
            off::STATUS_0 => self.last_ready = a.val & st::FLT_READY != 0,
            off::UPDATE_0 => {
                self.poll_since = Some(t);
                if a.val & upd::FRL_START != 0 && self.in_p && self.frl_start_read.is_none() {
                    self.frl_start_read = Some(t);
                }
                if a.val & upd::FLT_UPDATE != 0 && self.pending_read.is_none() {
                    self.pending_read = Some(t);
                    self.req_seen = [false; 2];
                }
            }
            off::STATUS_1 | off::STATUS_2 => {
                let lo = usize::from(a.off == off::STATUS_2) * 2;
                self.req[lo] = a.val & 0xF;
                self.req[lo + 1] = a.val >> 4;
                self.req_seen[usize::from(a.off == off::STATUS_2)] = true;
                if self.pending_read.is_some() && self.req_seen[0] && (self.req_seen[1] || self.active_lanes() <= 2) {
                    self.process_requests(t);
                }
            }
            0x50..=0x5A => self.read_ced(a),
            _ => {}
        }
    }

    fn process_requests(&mut self, t: Ps) {
        let lanes = self.active_lanes();
        let req: Vec<u8> = self.req[..lanes].to_vec();
        self.req_seen = [false; 2];
        if req.iter().all(|&r| r == 0) {
            self.all_zero_read = true;
            self.t3 = None; // EXIT to LTS:P
            return;
        }
        if req.iter().all(|&r| r == ltp::RATE_CHANGE) {
            self.fallback_from = Some(self.rate);
            return;
        }
        for (l, &r) in req.iter().enumerate() {
            if r == ltp::FFE_UPDATE && self.ffe[l] < self.ffe_levels {
                self.ffe_pending[l] = true;
            }
        }
        let _ = t;
    }

    fn sink_set(&mut self, a: Access) {
        let t = a.t;
        let prev = self.sink_regs[a.off as usize];
        let new = a.val;
        self.sink_regs[a.off as usize] = new;
        match a.off {
            off::UPDATE_0 => {
                let newly = new & !prev;
                if newly & upd::FLT_UPDATE != 0 {
                    self.resp_deadline = None;
                }
                if newly & (upd::FRL_START | upd::FLT_UPDATE) != 0 {
                    self.start_deadline = None;
                }
            }
            off::STATUS_0 => {
                for l in 0..4 {
                    let m = st::LOCKED[l];
                    if new & m != 0 && prev & m == 0 {
                        self.lock_bit[l] = true;
                        self.lock_wait[l] = None;
                        if !self.ref_locked[l] {
                            self.report(t, Rule::LockEarly, format!("lane {l} locked bit set before the lane locked"));
                        }
                    }
                    if new & m == 0 && prev & m != 0 {
                        self.lock_bit[l] = false;
                        self.unlock_wait[l] = None;
                    }
                }
            }
            off::SOURCE_TEST => self.no_timeout = new & train::FLT_NO_TIMEOUT != 0,
            _ => {}
        }
    }

    fn read_ced(&mut self, a: Access) {
        // a new snapshot starts with the first byte of a transaction: an offset that does not follow the previous one, or a long pause
        let new_snap = match self.snap {
            Some((_, st, last)) => a.off <= last || a.t > st + 5 * MS / self.cfg.scale,
            None => true,
        };
        if new_snap {
            let regs = self.counters.read(self.four_lane);
            self.snap = Some((regs, a.t, a.off));
        }
        let (regs, st, _) = self.snap.unwrap();
        self.snap = Some((regs, st, a.off));
        let idx = match a.off {
            0x50..=0x56 => (a.off - 0x50) as usize,
            0x57..=0x5A => (a.off - 0x50) as usize,
            _ => return,
        };
        let want = regs[idx];
        let (is_ced, is_rs) = (matches!(a.off, 0x50..=0x55 | 0x57 | 0x58), matches!(a.off, 0x59 | 0x5A));
        let lanes4 = self.four_lane;
        if is_ced && (a.off < 0x57 || lanes4) && a.val != want {
            self.report(a.t, Rule::CedCount, format!("SCDC {:#04x} reads {:#04x}, expected {:#04x}", a.off, a.val, want));
        }
        if a.off == 0x56 && a.val != want {
            self.report(a.t, Rule::CedCount, format!("checksum reads {:#04x}, expected {:#04x}", a.val, want));
        }
        if a.off == 0x59 && a.val != want {
            self.report(a.t, Rule::RsccCount, format!("RSCC low byte {:#04x}, expected {:#04x}", a.val, want));
        }
        if a.off == 0x5A {
            if a.val & 0x7F != want & 0x7F {
                self.report(a.t, Rule::RsccCount, format!("RSCC high byte {:#04x}, expected {:#04x}", a.val & 0x7F, want & 0x7F));
            }
            let slack = lim("V21.rs_valid_ps", 0);
            let valid = a.val & 0x80 != 0;
            let started = self.rs_started_at;
            let wrong = match started {
                Some(s) => !valid && a.t as i64 > s as i64 + slack || valid && a.t < s,
                None => valid,
            };
            if wrong {
                self.report(a.t, Rule::RsccValid, format!("RS_C_Valid reads {valid}, RS started at {started:?}"));
            }
        }
        let _ = is_rs;
    }

    // ---- transmitter announcements ----------------------------------------------------------------------------------------------------------------------------

    pub fn tx(&mut self, t: Ps, act: TxAct) {
        self.tick(t);
        match act {
            TxAct::FrlGaps { rate } => {
                let lanes = Lanes::from_n(train::lanes_of(rate).max(3));
                self.cfg.lanes = lanes;
                self.four_lane = lanes == Lanes::L4;
                self.data = true;
                self.rx = Some(FrlRx::new(lanes));
                self.gate_video = true;
                self.ssb_run = None;
                self.line_open = false;
                self.frl_start_read = None;
                self.in_p = true;
                self.ref_locked = [false; 4];
                if self.cfg.scale == 1 {
                    self.cfg.char_ps = super::char_period_ps(rate).unwrap_or(self.cfg.char_ps);
                }
            }
            TxAct::Stop | TxAct::Tmds => {
                // the markers are gone: a lane that was locked must report it lost after 2 missed Super Block periods plus the latency (defined here)
                let lat = lim("V21.lock_latency_ps", self.sb_ps() as i64) as Ps;
                for l in 0..4 {
                    if self.ref_locked[l] {
                        self.ref_locked[l] = false;
                        self.unlock_wait[l] = Some(t + 2 * self.sb_ps() + lat);
                    }
                }
                self.data = false;
                self.rx = None;
                self.train = [LaneTrain::default(); 4];
                self.in_p = false;
            }
            TxAct::Ltp { lane, pat } => {
                self.data = false;
                if pat == ltp::NYQUIST && !self.no_timeout {
                    self.report(t, Rule::LtpIgnored, format!("LTP3 transmitted on lane {lane}"));
                }
                self.declared[lane] = pat;
                self.train[lane].pending = Some(pat);
            }
            TxAct::Ffe { lane, level } => {
                let ok = if level == 0 {
                    true
                } else {
                    self.ffe_pending[lane] && level == self.ffe[lane] + 1 && level <= self.ffe_levels
                };
                if !ok {
                    self.report(t, Rule::FfeStep, format!("lane {lane}: TxFFE {} -> {level} (FFE_Levels {})", self.ffe[lane], self.ffe_levels));
                }
                self.ffe[lane] = level;
                self.ffe_pending[lane] = false;
            }
            TxAct::Video => {}
        }
    }

    // ---- time -------------------------------------------------------------------------------------------------------------------------------------------------

    /// Time has advanced to `t`: judge the deadlines that passed.
    pub fn tick(&mut self, t: Ps) {
        self.end_t = self.end_t.max(t);
        if let Some(t3) = self.t3
            && !self.timer_fired && !self.no_timeout && t > t3 + lim("V21.flt_ps", (train::TFLT_PS / self.cfg.scale) as i64) as Ps {
                self.timer_fired = true;
                self.report(t, Rule::FltTimer, "the Source stayed in LTS:3 for more than tFLT".into());
            }
        if let Some(s) = self.poll_since
            && (self.t3.is_some() || self.in_p && self.frl_start_read.is_none()) && t > s + lim("V21.poll_ps", (train::POLL_PS / self.cfg.scale) as i64) as Ps {
                self.poll_since = None;
                self.report(t, Rule::FltPoll, "the update flags were not read within 2 ms".into());
            }
        if let Some(r) = self.pending_read
            && t > r + lim("V21.clear_ps", (train::CLEAR_PS / self.cfg.scale) as i64) as Ps {
                self.pending_read = None;
                self.report(t, Rule::FltClear, "FLT_update was not cleared within 10 ms".into());
            }
        if let Some(d) = self.resp_deadline
            && t > d {
                self.resp_deadline = None;
                self.report(t, Rule::SinkResponse, "the Sink did not set FLT_update within 10 ms of the FRL_Rate write".into());
            }
        if let Some(d) = self.start_deadline
            && t > d {
                self.start_deadline = None;
                self.report(t, Rule::SinkStart, "the Sink set neither FRL_start nor FLT_update within tFLT of LTS:P".into());
            }
        for l in 0..4 {
            if let Some(d) = self.lock_wait[l]
                && t > d {
                    self.lock_wait[l] = None;
                    if !self.lock_bit[l] {
                        self.report(t, Rule::LockLate, format!("lane {l} locked but its locked bit is not set"));
                    }
                }
            if let Some(d) = self.unlock_wait[l]
                && t > d {
                    self.unlock_wait[l] = None;
                    if self.lock_bit[l] {
                        self.report(t, Rule::LockStuck, format!("lane {l} lost lock but its locked bit is still set"));
                    }
                }
        }
    }

    /// The end of the run at time `t`.
    pub fn finish(&mut self, t: Ps) {
        self.tick(t);
    }

    /// The reference lock state of a lane (for the Sink under test to compare with).
    pub fn lane_locked(&self, lane: usize) -> bool {
        self.ref_locked[lane]
    }
}

/// A pure reference of the lock rule for the tests: the lock state after a pattern of marker / no marker periods.
pub fn reference_lock(lanes: Lanes, pattern: &[bool]) -> bool {
    let mut l = LaneLock::new(lanes);
    pattern.iter().fold(false, |_, &m| l.step(m))
}
