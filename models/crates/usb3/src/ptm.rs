// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Precision Time Measurement (USB 3.2 8.4.8): the Link Delay Measurement (LDM) Requester and Responder state machines (Figures 8-14, 8-15), the LDM LMP (Table 8-11), the
//! link delay formula (8.4.8.4.1), the device's bus interval boundary calculation from a received ITP (8.4.8.5) and the hub's ITP regeneration (8.4.8.7). Times are picoseconds
//! at the interface; PTM counts in `tIsochTimestampGranularity` = 8 ns (Table 8-36: tIsochTimestampGranularity 8 ns, 7500 units per 125 us bus interval).

use crate::hdr::Lmp;

/// tIsochTimestampGranularity (ps).
pub const GRAN_PS: u64 = 8_000;
/// A bus interval in PTM clock units (the PTM Delta Counter is modulus 7500, 8.4.8.1).
pub const BUS_INTERVAL_UNITS: i64 = 7500;
/// The PTM Bus Interval Counter is modulus 16k (8.4.8.1).
pub const BIC_MOD: u32 = 16384;
/// tLDMRequestTimeout (Table 8-36): a Requester times a previously sent LDM Request out after 125 us; tLDMResponseDelay: a Responder drops a response it could not form within 125 us;
/// tLDMResponseTime: first framing symbol of the TS Response within 3 us of the last framing symbol of the TS Request.
pub const T_LDM_REQUEST_TIMEOUT_PS: u64 = 125_000_000;
pub const T_LDM_RESPONSE_DELAY_PS: u64 = 125_000_000;
pub const T_LDM_RESPONSE_TIME_PS: u64 = 3_000_000;
/// tLMPTransmissionDelay: the default LMP transmission delay the software assumes (40 ns).
pub const T_LMP_TX_DELAY_PS: i64 = 40_000;

/// LDM LMP types (Table 8-11, DW0 bits 11:9).
pub const LDM_TS_REQUEST: u8 = 0;
pub const LDM_TS_RESPONSE: u8 = 1;

impl Lmp {
    /// An LDM LMP (Table 8-11): SubType Precision Time Measurement, LDM type (DW0 11:9), LDM sequence number (DW0 13:12), Response Delay (DW1 13:0, tIsochTimestampGranularity units).
    pub fn ldm(kind: u8, seq: u8, delay: u16) -> Lmp {
        Lmp { sub: crate::hdr::LMP_PTM, w0: (u32::from(kind) & 7) | ((u32::from(seq) & 3) << 3), dw1: u32::from(delay) & 0x3fff, dw2: 0 }
    }
    /// The fields of an LDM LMP: (type, sequence number, response delay) and whether every reserved bit is zero.
    pub fn ldm_fields(&self) -> (u8, u8, u16, bool) {
        let reserved_ok = self.w0 >> 5 == 0 && self.dw1 >> 14 == 0 && self.dw2 == 0;
        ((self.w0 & 7) as u8, ((self.w0 >> 3) & 3) as u8, (self.dw1 & 0x3fff) as u16, reserved_ok)
    }
}

/// The LMP Transmission Time of the link (8.4.8.4.1): 200 UI at Gen 1x1 (40 ns), 20 ns at Gen 1x2, 165 UI = 16.5 ns at Gen 2x1, 8.25 ns at Gen 2x2 (UI nominal 200 ps / 100 ps).
pub fn lmp_tx_time_ps(gen2: bool, x2: bool) -> i64 {
    match (gen2, x2) {
        (false, false) => 40_000,
        (false, true) => 20_000,
        (true, false) => 16_500,
        (true, true) => 8_250,
    }
}

/// The LDM Link Delay (ps), 8.4.8.4.1: with LDM Valid zero `LMP Transmission Time - tLMPTransmissionDelay`; with LDM Valid one `((t4 - t1) - Response Delay) / 2 + LMP
/// Transmission Time - tLMPTransmissionDelay`. All times are in ps (the Response Delay already converted from granularity units).
pub fn link_delay_ps(valid: bool, t1: u64, t4: u64, response_delay_ps: u64, lmp_tx_ps: i64) -> i64 {
    if !valid {
        return lmp_tx_ps - T_LMP_TX_DELAY_PS;
    }
    let rt = t4 as i64 - t1 as i64 - response_delay_ps as i64;
    rt / 2 + lmp_tx_ps - T_LMP_TX_DELAY_PS
}

/// ps to PTM clock units (rounded to nearest; **defined here**, the specification does not state the rounding of the link delay).
pub fn units(ps: i64) -> i64 {
    if ps >= 0 { (ps + GRAN_PS as i64 / 2) / GRAN_PS as i64 } else { -((-ps + GRAN_PS as i64 / 2) / GRAN_PS as i64) }
}

/// The device's PTM counters when an ITP is received (8.4.8.5): `Some((PTM Delta Counter, PTM Bus Interval Counter))` at tITUFP, or `None` when Delta (RxITP) >= 7500 (the device
/// ignores the ITP). `isoch_delay` is the SET_ISOCH_DELAY value and `link_delay` the LDM Link Delay in units; `delta` / `bic` / `corr` are the fields of the received ITP.
pub fn device_counters(isoch_delay: i64, link_delay: i64, delta: i64, bic: u32, corr: i64) -> Option<(u32, u32)> {
    if delta >= BUS_INTERVAL_UNITS {
        return None;
    }
    let d = (isoch_delay + link_delay + delta - corr).rem_euclid(BUS_INTERVAL_UNITS) as u32;
    // ROUNDDOWN toward zero of (link delay + delta) / 7500
    let carry = (link_delay + delta) / BUS_INTERVAL_UNITS;
    let b = (i64::from(bic) + carry).rem_euclid(i64::from(BIC_MOD)) as u32;
    Some((d, b))
}

/// A PTM hub's regenerated ITP (8.4.8.7): `(Delta (TxITP), Correction (TxITP))` from the LDM Link Delay, Delta (RxITP), the ITP Delay Counter (time the ITP waited in the hub),
/// wHubDelay and Correction (RxITP), all in units. A negative Delta (tITPDFP) gives Delta (TxITP) zero and a correction of its magnitude; 7500 or more gives 7500.
pub fn hub_regenerate(link_delay: i64, delta_rx: i64, delay_counter: i64, w_hub_delay: i64, corr_rx: i64) -> (i64, i64) {
    let d = link_delay + delta_rx + (delay_counter - w_hub_delay) - corr_rx;
    if d >= BUS_INTERVAL_UNITS {
        (BUS_INTERVAL_UNITS, 0)
    } else if d < 0 {
        (0, -d)
    } else {
        (d, 0)
    }
}

/// LDM Requester states (Figure 8-14).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReqState {
    Disabled,
    InitRequest,
    InitResponse,
    TsRequest,
    TsResponse,
}

/// The LDM Requester (the upstream facing port, 8.4.8.3.1). `trigger` is the Trigger Event: it returns the TS Request LMP to send and records t1 (the time the last symbol of the
/// request was transmitted); `response` takes a TS Response (and its LCW Delayed bit); `tick` times a request out.
#[derive(Clone, Debug)]
pub struct Requester {
    pub state: ReqState,
    pub ldm_valid: bool,
    /// Init Response Timeout Counter (0..3).
    pub init_timeouts: u8,
    /// LDM sequence number of the next Request (incremented on each Exchange, 2 bits).
    pub seq: u8,
    t1: u64,
    sent_at: u64,
    pub link_delay_ps: i64,
    pub lmp_tx_ps: i64,
    pub exchanges: u32,
}

impl Requester {
    /// A Requester in LDM Disabled; `enable` is SET_FEATURE(LDM_ENABLE) (or power-up: the Init Request state is the initial state, 8.4.8.3.1.1).
    pub fn new(lmp_tx_ps: i64) -> Requester {
        Requester { state: ReqState::Disabled, ldm_valid: false, init_timeouts: 0, seq: 0, t1: 0, sent_at: 0, link_delay_ps: 0, lmp_tx_ps, exchanges: 0 }
    }
    pub fn enable(&mut self) {
        if self.state == ReqState::Disabled {
            self.state = ReqState::InitRequest;
            self.init_timeouts = 0;
        }
    }
    /// CLEAR_FEATURE(LDM_ENABLE): any state to LDM Disabled.
    pub fn disable(&mut self) {
        self.state = ReqState::Disabled;
        self.ldm_valid = false;
    }
    /// A Trigger Event at time `now` (ps): the Request to send, if the state takes one.
    pub fn trigger(&mut self, now: u64) -> Option<Lmp> {
        match self.state {
            ReqState::InitRequest => {
                self.state = ReqState::InitResponse;
                self.init_timeouts += 1;
            }
            ReqState::TsRequest => self.state = ReqState::TsResponse,
            _ => return None,
        }
        self.t1 = now;
        self.sent_at = now;
        let l = Lmp::ldm(LDM_TS_REQUEST, self.seq, 0);
        self.seq = (self.seq + 1) & 3;
        Some(l)
    }
    /// A TS Response LMP received at `now` (ps; t4) with the LCW Delayed bit `dl`. Returns true when the Exchange gave a link delay; a delayed response invalidates the
    /// exchange and the caller issues the next Trigger Event at once (8.4.8.3.1.2, 8.4.8.3.1.4).
    pub fn response(&mut self, l: &Lmp, dl: bool, now: u64) -> bool {
        if !matches!(self.state, ReqState::InitResponse | ReqState::TsResponse) {
            return false;
        }
        let (kind, _seq, delay, _) = l.ldm_fields();
        if kind != LDM_TS_RESPONSE {
            return false;
        }
        self.state = ReqState::TsRequest;
        if dl {
            return false;
        }
        // 8.4.8.4.1: with LDM Valid zero (the first Exchange: the Requester sets LDM Valid when it has calculated) the Link Delay is the nominal `LMP Transmission Time -
        // tLMPTransmissionDelay`; every later Exchange gives the measured one
        self.link_delay_ps = link_delay_ps(self.ldm_valid, self.t1, now, u64::from(delay) * GRAN_PS, self.lmp_tx_ps);
        self.ldm_valid = true;
        self.exchanges += 1;
        true
    }
    /// Time passes: a request unanswered for tLDMRequestTimeout goes back to Init Request (three Init timeouts: LDM Disabled).
    pub fn tick(&mut self, now: u64) {
        if !matches!(self.state, ReqState::InitResponse | ReqState::TsResponse) || now < self.sent_at + T_LDM_REQUEST_TIMEOUT_PS {
            return;
        }
        match self.state {
            ReqState::InitResponse if self.init_timeouts >= 3 => {
                self.state = ReqState::Disabled;
                self.ldm_valid = false;
            }
            ReqState::InitResponse | ReqState::TsResponse => self.state = ReqState::InitRequest,
            _ => {}
        }
    }
}

/// LDM Responder states (Figure 8-15).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RespState {
    Disabled,
    TsRequest,
    TsResponse,
}

/// The LDM Responder (the downstream facing port, 8.4.8.3.2): a TS Request records t2 and the next opportunity (Trigger Event) answers with the Response Delay t3 - t2 unless it is
/// tLDMResponseDelay or more (then the response is dropped).
#[derive(Clone, Debug)]
pub struct Responder {
    pub state: RespState,
    t2: u64,
    seq: u8,
    pub answered: u32,
    pub dropped: u32,
}

impl Responder {
    pub fn new() -> Responder {
        Responder { state: RespState::Disabled, t2: 0, seq: 0, answered: 0, dropped: 0 }
    }
    /// LDM Enabled = 1 / 0.
    pub fn enable(&mut self, on: bool) {
        self.state = if on { RespState::TsRequest } else { RespState::Disabled };
    }
    /// A TS Request received at `now` (ps; t2).
    pub fn request(&mut self, l: &Lmp, now: u64) {
        let (kind, seq, _, _) = l.ldm_fields();
        if self.state == RespState::TsRequest && kind == LDM_TS_REQUEST {
            self.t2 = now;
            self.seq = seq;
            self.state = RespState::TsResponse;
        }
    }
    /// A Trigger Event at `now` (ps; t3): the TS Response to send, or none (nothing to answer, or the response was too late).
    pub fn trigger(&mut self, now: u64) -> Option<Lmp> {
        if self.state != RespState::TsResponse {
            return None;
        }
        self.state = RespState::TsRequest;
        let d = now.saturating_sub(self.t2);
        if d >= T_LDM_RESPONSE_DELAY_PS {
            self.dropped += 1;
            return None;
        }
        self.answered += 1;
        Some(Lmp::ldm(LDM_TS_RESPONSE, self.seq, (d / GRAN_PS) as u16))
    }
}

impl Default for Responder {
    fn default() -> Self {
        Responder::new()
    }
}
