// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Power states and the wake from the SLEEP state (rules `DP-W1` .. `DP-W5`, `DP-R11`; DP2 5.1.5, 5.2.5, 5.2.5.1.1, 3.6.10, Table 2-189 (00600h), 2-193 (02211h), 2-198 (F0005h)).
//!
//! The DPTX puts the DPRX (and the LTTPRs, which snoop the write) in a power-saving state by writing 010b (D3) or 101b (D3, AUX block fully powered) to SET_POWER_STATE (00600h bits 2:0)
//! and wakes it with a write of 001b, which "a DPRX in a power-saving state may not reply to": the DPTX retries it until the wake timeout expires (5.1.5, 5.2.5). The timeout is
//! 1 ms (5.2.5.1.1: "unless the request for the extended timeout is granted by the upstream DP device, the DP Sink device shall wake up within 1 ms") or the extended timeout the DPRX
//! requested in 02211h (00h 1 ms, 01h 20 ms, 02h 40 ms, 03h 60 ms, 04h 80 ms, 05h 100 ms) and the DPTX granted in 00119h bit 0; the LTTPRs of the chain request `F0005h` x 10 ms
//! (cumulative, at most five units each) and are granted by writing F0005h bit 7. With several devices the DPTX "shall constantly retry the AUX transaction, up to the extended
//! timeout being requested and granted for the LTTPRs and DP Sink device" (3.6.10.3): the window is the sum of the granted timeouts (the sum is defined here).

use crate::aux::{Rep, Req};
use crate::lttpr::CAP;
use crate::mutation::limu;
use crate::rules::Rule;

const MS: u64 = 1_000_000_000;

/// Address of PHY_REPEATER_EXTENDED_WAKE_TIMEOUT (F0005h).
pub const LT_WAKE: u32 = CAP + 5;
/// SET_POWER & SET_DP_PWR_VOLTAGE, EXTENDED_DPRX_SLEEP_WAKE_TIMEOUT_GRANT and _REQUEST.
pub const SET_POWER: u32 = 0x600;
pub const WAKE_GRANT: u32 = 0x119;
pub const WAKE_REQ: u32 = 0x2211;

/// The extended DPRX wake timeout of a 02211h value in ms (Table 2-193), `None` for a reserved value.
pub fn dprx_timeout_ms(code: u8) -> Option<u64> {
    match code {
        0 => Some(1),
        1 => Some(20),
        2 => Some(40),
        3 => Some(60),
        4 => Some(80),
        5 => Some(100),
        _ => None,
    }
}

/// The 02211h code that covers `us` microseconds (the minimum timeout the device can support).
pub fn dprx_code_for_us(us: u64) -> u8 {
    match us {
        0..=1000 => 0,
        1001..=20_000 => 1,
        20_001..=40_000 => 2,
        40_001..=60_000 => 3,
        60_001..=80_000 => 4,
        _ => 5,
    }
}

struct Wake {
    t0: u64,
    last: u64,
    answered: bool,
    window: u64,
}

#[derive(Default)]
pub struct PwrChk {
    pub viol: Vec<(Rule, String)>,
    /// The power-saving state the DPRX was put in (2: D3, 5: D3 with the AUX block powered) by an acknowledged write.
    asleep: Option<u8>,
    wake: Option<Wake>,
    dprx_req: Option<u8>,
    dprx_grant: bool,
    lt_req: Option<u8>,
    lt_grant: bool,
    lttprs: usize,
    /// Wake writes acknowledged, and whether the main link still has to be retrained after the last one.
    pub wakes: u64,
    pub awaiting_train: bool,
    pub trainings_at_wake: u64,
    run: u64,
}

impl PwrChk {
    pub fn new() -> PwrChk {
        PwrChk::default()
    }

    fn v(&mut self, r: Rule, m: impl Into<String>) {
        self.viol.push((r, m.into()));
    }

    /// The number of LTTPRs the DPTX learnt of (PHY_REPEATER_CNT).
    pub fn set_lttprs(&mut self, n: usize) {
        self.lttprs = n;
    }

    /// The link went away: the power state and the grants are reset (00119h "shall be cleared to 00h when ... an upstream device disconnect occurs").
    pub fn reset(&mut self) {
        let (wakes, awaiting, at) = (self.wakes, self.awaiting_train, self.trainings_at_wake);
        *self = PwrChk { lttprs: self.lttprs, wakes, awaiting_train: awaiting, trainings_at_wake: at, ..Default::default() };
    }

    /// The wake timeout in ps for a wake that starts now.
    fn window(&self) -> u64 {
        if self.asleep == Some(5) {
            return 0;
        }
        let base = limu("W_base_ms", 1) * MS;
        let dprx = if self.dprx_grant { self.dprx_req.and_then(dprx_timeout_ms).map_or(base, |m| m * MS) } else { base };
        let lt = if self.lt_grant { u64::from(self.lt_req.unwrap_or(0) & 0x7f) * limu("W_unit_ms", 10) * MS } else { 0 };
        dprx.max(base) + lt
    }

    fn is_wake_write(req: &Req) -> bool {
        req.is_native() && req.is_write() && req.addr == SET_POWER && req.data.first().is_some_and(|b| b & 7 == 1)
    }

    /// Judge the last wake attempt when it was not answered and a new request (or the end of the run) arrives at `t`.
    fn judge_open(&mut self, t: u64, next_is_retry: bool) {
        let Some(w) = self.wake.take() else { return };
        if w.answered {
            return;
        }
        if t != u64::MAX && !next_is_retry && t < w.t0 + w.window {
            self.v(Rule::WakeRetry, format!("another transaction {} us after the first wake write, the wake timeout is {} us", (t - w.t0) / 1_000_000, w.window / 1_000_000));
        }
        if w.last >= w.t0 + w.window {
            self.v(Rule::WakeLatency, format!("wake write at {} us after the first one not answered, the wake timeout is {} us", (w.last - w.t0) / 1_000_000, w.window / 1_000_000));
        }
        if next_is_retry {
            self.wake = Some(Wake { answered: true, ..w });
        }
    }

    /// A request of the DPTX that parsed, starting at `t`.
    pub fn request(&mut self, req: &Req, t: u64) {
        if !req.is_native() {
            return;
        }
        let retry = Self::is_wake_write(req);
        self.judge_open(t, retry);
        if req.is_write() {
            if req.addr <= SET_POWER && req.addr + req.data.len() as u32 > SET_POWER {
                let b = req.data[(SET_POWER - req.addr) as usize];
                if !matches!(b & 7, 1 | 2 | 5) || b & 0x18 != 0 {
                    self.v(Rule::PowerStateValue, format!("SET_POWER & SET_DP_PWR_VOLTAGE written with {b:02x}"));
                }
            }
            let g = |a: u32| req.addr <= a && req.addr + req.data.len() as u32 > a;
            if g(WAKE_GRANT) && req.data[(WAKE_GRANT - req.addr) as usize] & 1 != 0 && self.dprx_req.is_none_or(|r| r == 0) {
                self.v(Rule::WakeGrant, "DPRX_SLEEP_WAKE_TIMEOUT_PERIOD_GRANTED written before a non-zero EXTENDED_DPRX_SLEEP_WAKE_TIMEOUT_REQUEST was read");
            }
            if g(LT_WAKE) && req.data[(LT_WAKE - req.addr) as usize] & 0x80 != 0 && self.lt_req.is_none_or(|r| r & 0x7f == 0) {
                self.v(Rule::WakeGrant, "EXTENDED_WAKE_TIMEOUT_GRANT written before a non-zero EXTENDED_WAKE_TIMEOUT_REQUEST was read");
            }
        }
        if retry && self.asleep.is_some() {
            match self.wake.as_mut() {
                Some(w) => {
                    w.last = t;
                    w.answered = false;
                }
                None => {
                    let window = self.window();
                    self.wake = Some(Wake { t0: t, last: t, answered: false, window });
                }
            }
        }
    }

    /// An answered native transaction.
    pub fn reply(&mut self, req: &Req, rep: &Rep) {
        if !req.is_native() || rep.native != 0 {
            return;
        }
        let g = |a: u32| req.addr <= a && req.addr + req.count() as u32 > a;
        if req.is_read() {
            if g(WAKE_REQ) && let Some(&b) = rep.data.get((WAKE_REQ - req.addr) as usize) {
                self.dprx_req = Some(b);
            }
            if g(LT_WAKE) && let Some(&b) = rep.data.get((LT_WAKE - req.addr) as usize) {
                self.lt_req = Some(b & 0x7f);
                let max = limu("R_wake_units", 5) * self.lttprs as u64;
                if u64::from(b & 0x7f) > max {
                    self.v(Rule::LttprWakeRequest, format!("EXTENDED_WAKE_TIMEOUT_REQUEST {} for {} LTTPRs (at most {max})", b & 0x7f, self.lttprs));
                }
            }
            return;
        }
        if !req.is_write() {
            return;
        }
        if g(WAKE_GRANT) {
            self.dprx_grant = req.data[(WAKE_GRANT - req.addr) as usize] & 1 != 0;
        }
        if g(LT_WAKE) {
            self.lt_grant = req.data[(LT_WAKE - req.addr) as usize] & 0x80 != 0;
        }
        if g(SET_POWER) {
            let b = req.data[(SET_POWER - req.addr) as usize];
            match b & 7 {
                2 | 5 => {
                    self.asleep = Some(b & 7);
                    self.wake = None;
                }
                1 => {
                    if self.asleep.take().is_some() {
                        self.wakes += 1;
                        self.awaiting_train = true;
                        self.run = 0;
                    }
                    if let Some(w) = self.wake.as_mut() {
                        w.answered = true;
                    }
                }
                _ => {}
            }
        }
    }

    /// The end of the run (or of a sequence): an unanswered last wake attempt is judged.
    pub fn end(&mut self) {
        self.judge_open(u64::MAX, true);
    }

    /// A main-link symbol cycle with the Idle Pattern / video (`normal`) or a training pattern: after a wake the link must be retrained before it carries a stream (DP-W5).
    pub fn link_cycle(&mut self, normal: bool, trained_since: bool) {
        if !self.awaiting_train {
            return;
        }
        if trained_since {
            self.awaiting_train = false;
            return;
        }
        if normal {
            self.run += 1;
            if self.run == limu("W_run", 64) {
                self.v(Rule::LinkAfterWake, "the main link carries the Idle Pattern / video after the wake without a link training");
            }
        } else {
            self.run = 0;
        }
    }
}
