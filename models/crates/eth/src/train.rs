// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! 10GBASE-KR link training (IEEE 802.3-2022 Clause 72.6.10): the 548-octet training frame (Figure 72-2: the frame marker 0xFFFF0000, a coefficient update field and a status
//! report field of 16 cells each, sent as differential Manchester code at 8 UI per cell, and a training pattern of PRBS11 over 4094 bits plus two zeros), the field encodings
//! (Tables 72-4 and 72-5), the coefficient update process (Figure 72-6), the frame lock diagram (Figure 72-4) and the training diagram (Figure 72-5).
//! `TrainChecker` judges the frames of one direction (rules ETH-R1 .. R5), `HandshakeChecker` the coefficient update request / status protocol of a link (R6, R7), and
//! `FrameLock` / `TrainFsm` the lock and training diagrams (R8, R9).
//!
//! Bits are one per UI (10.3125 GBd), the first transmitted first.
#![allow(clippy::collapsible_if, clippy::needless_range_loop, clippy::type_complexity, clippy::too_many_arguments, clippy::manual_memcpy)]

use crate::mutation::lim;
use crate::rules::{Log, TrainRule};
use periph::{MS, Ps};

/// UI per training frame: 548 octets of 8 UI.
pub const FRAME_UI: usize = 4384;
pub const MARKER_UI: usize = 32;
pub const CELL_UI: usize = 8;
pub const CELLS: usize = 16;
pub const PATTERN_UI: usize = 4096;
/// The coefficient: the three taps k = -1, 0, +1 of Tables 72-4 / 72-5 are fields 0..2 (bits 1:0, 3:2, 5:4).
pub const TAPS: usize = 3;

/// The 32 bits of the frame marker 0xFFFF0000, ones first.
pub fn marker() -> Vec<u8> {
    (0..32).map(|i| u8::from(i < 16)).collect()
}

/// The PRBS11 sequence of 1 + x^9 + x^11 (Figure 72-3): out(n) = out(n - 9) ^ out(n - 11); 4094 bits from the seed (11 bits, not all zero), then two zeros.
pub fn pattern(seed: u16) -> Vec<u8> {
    let mut v: Vec<u8> = (0..11).map(|i| (seed >> i & 1) as u8).collect();
    while v.len() < 4094 {
        let n = v.len();
        v.push(v[n - 9] ^ v[n - 11]);
    }
    v.extend([0, 0]);
    v
}

/// A coefficient update field (Table 72-4), as sent: cell 15 first.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CoeffUpdate {
    pub preset: bool,
    pub init: bool,
    /// per tap (k = -1, 0, +1): 0 hold, 1 increment, 2 decrement, 3 reserved
    pub tap: [u8; 3],
    /// reserved cells 15:14 and 11:6, which must be zero
    pub reserved: u16,
}

impl CoeffUpdate {
    pub fn cells(&self) -> u16 {
        let mut c = self.reserved & 0xCFC0;
        c |= u16::from(self.preset) << 13 | u16::from(self.init) << 12;
        for k in 0..3 {
            c |= u16::from(self.tap[k] & 3) << (2 * k);
        }
        c
    }
    pub fn from_cells(c: u16) -> CoeffUpdate {
        CoeffUpdate { preset: c >> 13 & 1 == 1, init: c >> 12 & 1 == 1, tap: [(c & 3) as u8, (c >> 2 & 3) as u8, (c >> 4 & 3) as u8], reserved: c & 0xCFC0 }
    }
    pub fn requests(&self) -> bool {
        self.preset || self.init || self.tap.iter().any(|&t| t != 0)
    }
}

/// A status report field (Table 72-5).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Status {
    pub rx_ready: bool,
    /// per tap: 0 not_updated, 1 updated, 2 minimum, 3 maximum
    pub tap: [u8; 3],
    pub reserved: u16,
}

impl Status {
    pub fn cells(&self) -> u16 {
        let mut c = self.reserved & 0x7FC0;
        c |= u16::from(self.rx_ready) << 15;
        for k in 0..3 {
            c |= u16::from(self.tap[k] & 3) << (2 * k);
        }
        c
    }
    pub fn from_cells(c: u16) -> Status {
        Status { rx_ready: c >> 15 & 1 == 1, tap: [(c & 3) as u8, (c >> 2 & 3) as u8, (c >> 4 & 3) as u8], reserved: c & 0x7FC0 }
    }
}

/// The control channel as DME: 16 cells (cell 15 first) as 128 UI, starting from `level` (the level before the first cell boundary); returns the bits and the final level.
pub fn dme(cells: u16, mut level: u8) -> (Vec<u8>, u8) {
    let mut v = Vec::with_capacity(CELLS * CELL_UI);
    for i in (0..CELLS).rev() {
        level ^= 1; // a transition at the cell boundary
        v.extend(std::iter::repeat_n(level, CELL_UI / 2));
        if cells >> i & 1 == 1 {
            level ^= 1; // a mid-cell transition is a one
        }
        v.extend(std::iter::repeat_n(level, CELL_UI / 2));
    }
    (v, level)
}

/// A complete training frame: marker, coefficient update, status report, pattern.
pub fn frame(cu: u16, st: u16, level: u8, seed: u16) -> Vec<u8> {
    let mut v = marker();
    let (a, l) = dme(cu, level);
    v.extend(a);
    let (b, _) = dme(st, l);
    v.extend(b);
    v.extend(pattern(seed));
    debug_assert_eq!(v.len(), FRAME_UI);
    v
}

/// The coefficient update state diagram of one tap (Figure 72-6): `request` is the received request (0 hold, 1 inc, 2 dec), the coefficient has `min .. max`.
#[derive(Clone, Debug)]
pub struct TapFsm {
    pub coeff: i32,
    pub min: i32,
    pub max: i32,
    pub status: u8,
}

impl TapFsm {
    pub fn new(coeff: i32, min: i32, max: i32) -> TapFsm {
        TapFsm { coeff, min, max, status: 0 }
    }
    /// One frame's request; returns the status to report in the next frame.
    pub fn frame(&mut self, req: u8, preset: bool, init: bool, preset_val: i32, init_val: i32) -> u8 {
        if self.status == 0 {
            if preset {
                self.coeff = preset_val;
                self.status = 1;
            } else if init {
                self.coeff = init_val;
                self.status = 1;
            } else if req == 1 || req == 2 {
                let new = self.coeff + if req == 1 { 1 } else { -1 };
                if new >= self.max {
                    self.coeff = self.max;
                    self.status = 3;
                } else if new <= self.min {
                    self.coeff = self.min;
                    self.status = 2;
                } else {
                    self.coeff = new;
                    self.status = 1;
                }
            }
        } else if req == 0 && !preset && !init {
            self.status = 0; // hold: back to NOT_UPDATED
        }
        self.status
    }
}

/// One training frame as received, with the position in the stream.
#[derive(Clone, Debug)]
pub struct Parsed {
    pub cu: CoeffUpdate,
    pub st: Status,
    pub coding_ok: bool,
}

/// Judges the training frames of one direction. `frame` is called with the 4384 bits of one frame (aligned at the marker).
pub struct TrainChecker {
    pub log: Log<TrainRule>,
    pub frames: u64,
    pub parsed: Vec<Parsed>,
}

impl Default for TrainChecker {
    fn default() -> Self {
        TrainChecker::new()
    }
}

impl TrainChecker {
    pub fn new() -> TrainChecker {
        TrainChecker { log: Log::default(), frames: 0, parsed: Vec::new() }
    }

    pub fn frame(&mut self, t: Ps, bits: &[u8]) -> Parsed {
        assert_eq!(bits.len(), FRAME_UI);
        self.frames += 1;
        if bits[..MARKER_UI] != marker()[..] {
            self.log.report(TrainRule::FrameMarker, t, "the frame does not start with the marker 0xFFFF0000".into());
        }
        // control channel: 32 cells
        let mut cells = [0u16; 2];
        let mut coding_ok = true;
        // the transitions at the cell boundaries inside the control channel; the first cell follows the marker (no transition is required there)
        let mut prev: Option<u8> = None;
        for ch in 0..2 {
            for i in 0..CELLS {
                let o = MARKER_UI + (ch * CELLS + i) * CELL_UI;
                let (a, b) = (bits[o], bits[o + CELL_UI / 2]);
                let first_half_ok = bits[o..o + CELL_UI / 2].iter().all(|&x| x == a);
                let second_half_ok = bits[o + CELL_UI / 2..o + CELL_UI].iter().all(|&x| x == b);
                let boundary_ok = prev.is_none_or(|p| p != a);
                if !(first_half_ok && second_half_ok && boundary_ok) {
                    coding_ok = false;
                }
                let one = a != b;
                cells[ch] |= u16::from(one) << (CELLS - 1 - i);
                prev = Some(b);
            }
        }
        if !coding_ok {
            self.log.report(TrainRule::DmeCoding, t, "the control channel breaks the rules of differential Manchester encoding (a transition at each cell boundary, a mid-cell transition for one)".into());
        }
        let cu = CoeffUpdate::from_cells(cells[0]);
        let st = Status::from_cells(cells[1]);
        if coding_ok {
            self.fields(t, &cu, &st);
        }
        // pattern
        let p = &bits[MARKER_UI + 2 * CELLS * CELL_UI..];
        let ok = p[..4094].iter().all(|&x| x <= 1) && p[4094] == 0 && p[4095] == 0 && p[11..4094].iter().enumerate().all(|(n, &b)| b == p[n + 2] ^ p[n]) && (0..2047).all(|n| p[n] == p[n + 2047]) && p[..11].contains(&1);
        if !ok {
            self.log.report(TrainRule::Pattern, t, "the training pattern is not 4094 bits of PRBS11 (1 + x^9 + x^11) followed by two zeros".into());
        }
        let r = Parsed { cu, st, coding_ok };
        self.parsed.push(r.clone());
        r
    }

    fn fields(&mut self, t: Ps, cu: &CoeffUpdate, st: &Status) {
        if cu.reserved != 0 || cu.tap.contains(&3) || (cu.preset && (cu.init || cu.tap.iter().any(|&x| x != 0))) || (cu.init && cu.tap.iter().any(|&x| x != 0)) {
            self.log.report(TrainRule::UpdateField, t, format!("coefficient update field {:04X}: reserved cells set, a reserved code, or preset / initialize combined with another request", cu.cells()));
        }
        if st.reserved != 0 {
            self.log.report(TrainRule::StatusField, t, format!("status report field {:04X}: reserved cells 14:6 are not zero", st.cells()));
        }
    }
}

/// The request / status protocol of the coefficient update process, one call per frame pair: `req` is the request field sent by one end and `status` the status field the
/// other end sent in its frame at the same position (processing time: the status that answers a request appears within `RESPONSE_FRAMES` frames, defined here).
pub const RESPONSE_FRAMES: u32 = 2;

pub struct HandshakeChecker {
    pub log: Log<TrainRule>,
    /// per tap: frames since the request was first sent / since the request ended
    waiting: [u32; 3],
    clearing: [u32; 3],
    prev_req: [u8; 3],
    prev_status: [u8; 3],
    prev_preset: bool,
    prev_init: bool,
    pub handshakes: u64,
}

impl Default for HandshakeChecker {
    fn default() -> Self {
        HandshakeChecker::new()
    }
}

impl HandshakeChecker {
    pub fn new() -> HandshakeChecker {
        HandshakeChecker { log: Log::default(), waiting: [0; 3], clearing: [0; 3], prev_req: [0; 3], prev_status: [0; 3], prev_preset: false, prev_init: false, handshakes: 0 }
    }

    /// One frame of requests by an end and the status the partner reports in the same frame period.
    pub fn frame(&mut self, t: Ps, cu: &CoeffUpdate, status: &Status) {
        let resp = lim("R6.frames", RESPONSE_FRAMES as i64) as u32;
        for k in 0..3 {
            let req = cu.tap[k];
            let st = status.tap[k];
            // R7: a new request only after the status of the tap reverted to not_updated
            if req != 0 && self.prev_req[k] == 0 && st != 0 {
                self.log.report(TrainRule::RequestSequence, t, format!("tap {k}: a new request is sent while the status is not not_updated"));
            }
            if req != 0 && self.prev_req[k] != 0 && req != self.prev_req[k] && self.prev_status[k] == 0 {
                self.log.report(TrainRule::RequestSequence, t, format!("tap {k}: the request changes before a status answered it"));
            }
            // R6: the request persists until the status is updated / minimum / maximum, then returns to hold; the status is reverted once the request is hold
            if req != 0 {
                if st != 0 {
                    // answered: the request has to end in the next frame
                    self.waiting[k] = 0;
                } else {
                    self.waiting[k] += 1;
                    if self.waiting[k] > resp + 1 {
                        self.log.report(TrainRule::Handshake, t, format!("tap {k}: a request stays unanswered for {} frames", self.waiting[k]));
                        self.waiting[k] = 0;
                    }
                }
                self.clearing[k] = 0;
            } else {
                if self.prev_req[k] != 0 && self.prev_status[k] == 0 && st == 0 {
                    self.log.report(TrainRule::Handshake, t, format!("tap {k}: the request ended before a status answered it"));
                }
                self.waiting[k] = 0;
                if st != 0 {
                    self.clearing[k] += 1;
                    if self.clearing[k] > resp {
                        self.log.report(TrainRule::Handshake, t, format!("tap {k}: the status stays {st} for {} frames after the request ended", self.clearing[k]));
                        self.clearing[k] = 0;
                    }
                } else {
                    if self.prev_status[k] != 0 {
                        self.handshakes += 1;
                    }
                    self.clearing[k] = 0;
                }
            }
            self.prev_req[k] = req;
            self.prev_status[k] = st;
        }
        // preset / initialize: sent only when all status fields are not_updated, until updated / maximum, then dropped
        for (what, now, was) in [("preset", cu.preset, &mut self.prev_preset), ("initialize", cu.init, &mut self.prev_init)] {
            if now && !*was && status.tap.iter().any(|&s| s != 0) {
                self.log.report(TrainRule::RequestSequence, t, format!("{what} sent while a status is not not_updated"));
            }
            *was = now;
        }
    }
}

/// Frame lock (Figure 72-4): 2 good markers lock, 5 bad ones in lock slip (a bad marker while not locked slips at once).
#[derive(Clone, Debug, Default)]
pub struct FrameLock {
    pub frame_lock: bool,
    good: u32,
    bad: u32,
}

impl FrameLock {
    /// One marker test; returns true when the diagram enters SLIP.
    pub fn marker(&mut self, valid: bool) -> bool {
        if valid {
            self.good += 1;
            self.bad = 0;
            if self.good >= lim("R8.good", 2) as u32 {
                self.frame_lock = true;
            }
            false
        } else {
            self.bad += 1;
            self.good = 0;
            if self.bad >= lim("R8.bad", 5) as u32 || !self.frame_lock {
                self.frame_lock = false;
                self.bad = 0;
                true
            } else {
                false
            }
        }
    }
}

/// States of the training diagram (Figure 72-5).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrainState {
    Initialize,
    SendTraining,
    TrainLocal,
    TrainRemote,
    LinkReady,
    SendData,
    Failure,
}

/// The training state diagram with its timers: max_wait_timer 500 ms +- 1 % (the model uses 500 ms), wait_timer 100 .. 300 frames (the model uses the value given).
#[derive(Clone, Debug)]
pub struct TrainFsm {
    pub state: TrainState,
    started: Ps,
    wait_frames: u32,
    frames_left: u32,
    /// the model's terminal count of max_wait_timer in percent of 500 ms (100: the nominal value; `TrainJudge` uses 99, the earliest of the +- 1 % window)
    pub timer_pct: i64,
}

impl TrainFsm {
    pub fn new(wait_frames: u32) -> TrainFsm {
        TrainFsm { state: TrainState::Initialize, started: 0, wait_frames: wait_frames.clamp(100, 300), frames_left: 0, timer_pct: 100 }
    }

    /// `enable`: mr_training_enable; `frame_lock`, `rx_trained`, `remote_ready` are the inputs; `frame`: a training frame was sent in this step.
    pub fn step(&mut self, t: Ps, enable: bool, frame_lock: bool, rx_trained: bool, remote_ready: bool, frame: bool) {
        use TrainState::*;
        let maxwait = lim("R9.maxwait", 500 * MS as i64 * self.timer_pct / 100) as u64;
        let expired = t - self.started >= maxwait;
        match self.state {
            Initialize => {
                if enable {
                    self.state = SendTraining;
                }
            }
            SendTraining => {
                if expired {
                    self.state = Failure;
                } else if frame_lock {
                    self.state = TrainLocal;
                }
            }
            TrainLocal => {
                if expired || !frame_lock {
                    self.state = if expired { Failure } else { SendTraining };
                } else if rx_trained {
                    self.state = TrainRemote;
                }
            }
            TrainRemote => {
                if expired {
                    self.state = Failure;
                } else if !frame_lock || !rx_trained {
                    self.state = SendTraining;
                } else if remote_ready {
                    self.state = LinkReady;
                    self.frames_left = self.wait_frames;
                }
            }
            LinkReady => {
                if frame && self.frames_left > 0 {
                    self.frames_left -= 1;
                }
                if self.frames_left == 0 {
                    self.state = SendData;
                }
            }
            SendData | Failure => {}
        }
    }
}

/// Compares a receiver's frame_lock with the frame lock diagram (ETH-R8) and a PMD's training state with the training diagram (ETH-R9).
pub struct TrainJudge {
    pub log: Log<TrainRule>,
    pub lock: FrameLock,
    pub fsm: TrainFsm,
}

impl TrainJudge {
    pub fn new(wait_frames: u32) -> TrainJudge {
        TrainJudge { log: Log::default(), lock: FrameLock::default(), fsm: TrainFsm { timer_pct: 99, ..TrainFsm::new(wait_frames) } }
    }

    /// One marker test and the frame_lock the receiver reports after it.
    pub fn marker(&mut self, t: Ps, valid: bool, dut_lock: bool) {
        self.lock.marker(valid);
        if self.lock.frame_lock != dut_lock {
            self.log.report(TrainRule::FrameLock, t, format!("frame_lock {dut_lock} reported, the diagram says {}", self.lock.frame_lock));
        }
    }

    /// One evaluation of the training diagram and the state the PMD reports. max_wait_timer is 500 ms +- 1 % (72.6.10.3.2): the model leaves for TRAINING_FAILURE at the earliest
    /// terminal count (495 ms), the PMD may follow up to the latest (505 ms).
    #[allow(clippy::too_many_arguments)]
    pub fn step(&mut self, t: Ps, enable: bool, frame_lock: bool, rx_trained: bool, remote_ready: bool, frame: bool, dut: TrainState) {
        let mut next = self.fsm.clone();
        next.step(t, enable, frame_lock, rx_trained, remote_ready, frame);
        if next.state == dut {
            self.fsm = next;
            return;
        }
        let hi = lim("R9.maxwait_hi", 505 * MS as i64) as u64;
        if dut == self.fsm.state && next.state == TrainState::Failure && t - self.fsm.started < hi {
            return;
        }
        self.log.report(TrainRule::Training, t, format!("the PMD is in {dut:?}, the diagram is in {:?} (next {:?})", self.fsm.state, next.state));
        self.fsm.state = dut;
    }
}
